//! Explorers fall instead of dying (RFC-0033 §6): who is enlisted, what the players see when
//! one is knocked out or falls for good, and the five-second execution a player casts over a
//! downed explorer. The rules themselves are the executors' (`command.rs`), so a replay
//! applies them from the log; the casts are planner state, never saved.

use std::collections::BTreeMap;

use uo_ecsr::{GameCommand, MobileSnapshot};
use uo_types::Serial;

use crate::bodies;
use crate::combat::MELEE_REACH;
use crate::state::ShardState;

/// How long an execution is cast before it lands: 5 s at 20 Hz (RFC-0033 §6.1).
pub(crate) const EXECUTE_CAST_TICKS: u64 = 100;

/// One execution being cast: over whom, since when, and the caster's hits then (a blow that
/// lands on the caster interrupts it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cast {
    victim: Serial,
    since: u64,
    hits: u16,
}

/// The executions being cast, by caster.
#[derive(Debug, Default)]
pub(crate) struct Executions(BTreeMap<Serial, Cast>);

/// What a caster is doing this tick.
enum Step {
    Begin(Cast),
    Keep,
    Land(Serial),
    Interrupt,
}

impl ShardState {
    /// Enlists `mobile` as an explorer when the shard plays by RFC-0033 §6
    /// ([`crate::ShardConfig::explorers`]) and it is not one yet; a ghost or a mobile dead for
    /// good is left as it is.
    pub(crate) fn enlist_explorer(&mut self, mobile: Serial) {
        if !self.config.explorers
            || self.world.is_explorer(mobile)
            || self.world.dead(mobile).is_some()
        {
            return;
        }
        if self
            .apply_command(GameCommand::EnlistExplorer { mobile })
            .is_ok()
        {
            self.give_fragment_stone(mobile);
        }
    }

    /// What everyone sees when a blow or poison knocks the explorer `struck` out: it groans and
    /// drops, shows no hits, its poison bar goes (RFC-0043 §3), and its player hears how many
    /// falls it has left. `struck` is the mobile as it stood before.
    pub(crate) async fn knocked_out(&self, struck: &MobileSnapshot) {
        let roll = crate::creatures::mix(u64::from(struck.serial.raw()) ^ self.tick);
        if let Some(sound) = bodies::death_sound(struck.body, roll) {
            self.play_sound(struck, sound).await;
        }
        self.animate(struck, bodies::hurt(struck.body)).await;
        self.announce_hits(struck).await;
        if struck.poisoned {
            self.show_poison(struck.serial).await;
        }
        let charges = self
            .world
            .explorer_progress(struck.serial)
            .map(|progress| progress.knockout_charges)
            .unwrap_or_default();
        let text = match charges {
            0 => "You are knocked out. One more fall will be your last.".to_string(),
            1 => "You are knocked out. You can survive one more fall.".to_string(),
            n => format!("You are knocked out. You can survive {n} more falls."),
        };
        self.tell_mobile(struck.serial, &text).await;
    }

    /// Tells the player of `fallen` that it is dead for good, when it is (RFC-0033 §6.3).
    pub(crate) async fn tell_if_dead_for_good(&self, fallen: Serial) {
        if self.world.permadead(fallen).is_some() {
            self.tell_mobile(
                fallen,
                "You have fallen for the last time. This explorer is gone for good.",
            )
            .await;
        }
    }

    /// Casts executions (RFC-0033 §6.1): a player in war mode whose combatant is a downed
    /// explorer within reach, and not under its execution cooldown, begins one; it lands
    /// [`EXECUTE_CAST_TICKS`] later as a logged `ExecuteDowned`. Leaving reach or war mode,
    /// switching combatant, being struck, or the victim getting up interrupts it.
    pub(crate) async fn run_executions(&mut self) {
        let mut steps = Vec::new();
        for (caster, victim) in self.world.combatants() {
            let cast = self.executions.0.get(&caster).copied();
            let able = self.can_execute(caster, victim);
            let hits = self.world.vitals_of(caster).map(|v| v.hits).unwrap_or(0);
            let step = match (cast, able) {
                (None, true) => Step::Begin(Cast {
                    victim,
                    since: self.tick,
                    hits,
                }),
                (None, false) => continue,
                (Some(cast), true) if cast.victim == victim && hits >= cast.hits => {
                    if self.tick >= cast.since + EXECUTE_CAST_TICKS {
                        Step::Land(victim)
                    } else {
                        Step::Keep
                    }
                }
                (Some(_), _) => Step::Interrupt,
            };
            steps.push((caster, step));
        }
        // A caster that no longer fights anyone is interrupted too.
        let fighting: Vec<Serial> = steps.iter().map(|(caster, _)| *caster).collect();
        for caster in self.executions.0.keys().copied().collect::<Vec<_>>() {
            if !fighting.contains(&caster) {
                steps.push((caster, Step::Interrupt));
            }
        }
        for (caster, step) in steps {
            match step {
                Step::Keep => {}
                Step::Begin(cast) => {
                    self.executions.0.insert(caster, cast);
                    let name = self.name_of(cast.victim);
                    self.tell_mobile(caster, &format!("You begin to execute {name}."))
                        .await;
                }
                Step::Land(victim) => {
                    self.executions.0.remove(&caster);
                    let before = self.world.mobile_snapshot(victim);
                    let landed = self.apply_command(GameCommand::ExecuteDowned {
                        attacker: caster,
                        victim,
                    });
                    let _ = self.apply_command(GameCommand::Attack {
                        mobile: caster,
                        target: None,
                    });
                    if landed.is_ok() {
                        // RFC-0033 inv. 5: weighed by Rafdonia's law, suppressed in the Labyrinth.
                        self.harm(caster, victim).await;
                    }
                    if let Ok(Some(corpse)) = landed
                        && let Ok(fallen) = before
                    {
                        self.fall(&fallen, None, corpse, None, Some(caster)).await;
                        self.tell_if_dead_for_good(victim).await;
                    } else if landed.is_ok() {
                        self.tell_mobile(victim, "You have been executed and lose a fall.")
                            .await;
                    }
                }
                Step::Interrupt => {
                    if self.executions.0.remove(&caster).is_some() {
                        self.tell_mobile(caster, "Your execution is interrupted.")
                            .await;
                    }
                }
            }
        }
    }

    /// Cancels an active execution or essence cast being performed by `caster` (for example,
    /// when shoved or damaged). Returns `true` if a cast was interrupted.
    pub(crate) async fn interrupt_execution(&mut self, caster: Serial) -> bool {
        let mut interrupted = false;
        if self.executions.0.remove(&caster).is_some() {
            self.tell_mobile(caster, "Your execution is interrupted.")
                .await;
            interrupted = true;
        }
        if self.interrupt_essence_cast(caster).await {
            interrupted = true;
        }
        interrupted
    }

    /// Whether `caster` may cast an execution over `victim` now.
    fn can_execute(&self, caster: Serial, victim: Serial) -> bool {
        let (Ok(me), Ok(them)) = (
            self.world.mobile_snapshot(caster),
            self.world.mobile_snapshot(victim),
        ) else {
            return false;
        };
        self.serial_to_session.contains_key(&caster)
            && me.war_mode
            && self.world.dead(caster).is_none()
            && self.world.downed(caster).is_none()
            && self.world.downed(victim).is_some()
            && self
                .world
                .execute_cooldown(victim)
                .is_none_or(|cooldown| cooldown.until_tick <= self.tick)
            && me.facet == them.facet
            && me.pos.chebyshev_distance(them.pos) <= MELEE_REACH
    }
}
