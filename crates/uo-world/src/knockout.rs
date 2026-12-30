//! Explorers fall instead of dying (RFC-0033 §6): who is enlisted, what the players see when
//! one is knocked out or falls for good, and the five-second execution a player casts over a
//! downed explorer. The rules themselves are the executors' (`command.rs`), so a replay
//! applies them from the log; the casts are planner state, never saved.

use std::collections::BTreeMap;

use uo_ecsr::{CombatCmd, GameCommand, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::{ClientPacket, LiftRejectReason, PacketReader, ServerPacket, SkillsExtClient};
use uo_types::Serial;

use crate::bodies;
use crate::combat::reach_toward;
use crate::death::Cause;
use crate::guide;
use crate::state::ShardState;
use crate::uses::BANDAGE_SOUND;

/// How long an execution is cast before it lands: 5 s at 20 Hz (RFC-0033 §6.1).
pub(crate) const EXECUTE_CAST_TICKS: u64 = 100;

/// What a player who lies knocked out hears when it tries to do something (RFC-0043 §3).
pub(crate) const KNOCKED_OUT: &str = "Você não pode fazer isso enquanto não acordar.";

/// Whether `packet` asks for what only someone on its feet does. Three go by more than their
/// kind, and are asked where they are read: a double click (looking into a bag is no deed), a
/// target (a player may still be invited to a party) and speech. A step has its own `0x21`.
fn is_a_deed(packet: &ClientPacket) -> bool {
    match packet {
        ClientPacket::AttackRequest { .. } => true,
        // The button that closes a gump is `0`.
        ClientPacket::GumpResponse { button, .. } => *button != 0,
        // Closing the buy gump sends an order with nothing past its header.
        ClientPacket::Unknown {
            packet_id: 0x3B,
            raw,
        } => raw.len() > 8,
        ClientPacket::Unknown { packet_id, .. } => matches!(packet_id, 0x07 | 0x08 | 0x13 | 0x9F),
        ClientPacket::SkillsExt(asked) => matches!(asked, SkillsExtClient::UseSkill { .. }),
        packet => packet.used_skill().is_some(),
    }
}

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

    /// Whether `session`'s player lies knocked out, and so does nothing but talk until it wakes
    /// (RFC-0043 §3). It is told so.
    pub(crate) async fn refuse_the_fallen(&self, session: SessionId) -> bool {
        let own = self.session_to_serial.get(&session);
        let fallen = own.is_some_and(|&own| self.world.downed(own).is_some());
        if fallen {
            self.tell(session, KNOCKED_OUT).await;
        }
        fallen
    }

    /// Whether `packet` is a deed of someone knocked out, refused here. What it holds on its
    /// cursor goes back where it was, and its client lets go of what it tried to lift or fight.
    pub(crate) async fn refuse_deed(&mut self, session: SessionId, packet: &ClientPacket) -> bool {
        if !is_a_deed(packet) || !self.refuse_the_fallen(session).await {
            return false;
        }
        let own = self.session_to_serial.get(&session).copied();
        match packet {
            ClientPacket::AttackRequest { .. } => {
                let combatant = Serial::ZERO;
                self.send_packet(session, ServerPacket::ChangeCombatant { combatant })
                    .await;
            }
            ClientPacket::Unknown {
                packet_id: packet_id @ (0x07 | 0x08 | 0x13),
                raw,
            } => {
                let mut r = PacketReader::new(raw);
                let (Ok(_), Ok(item), Some(own)) = (r.read_u8(), r.read_serial(), own) else {
                    return true;
                };
                let why = LiftRejectReason::CannotLift;
                if *packet_id == 0x07 {
                    self.refuse_lift(session, item, why).await;
                } else if self.world.held_item(own) == Some(item) {
                    self.return_held_item(session, own, why).await;
                } else {
                    self.show_where_it_is(session, item).await;
                }
            }
            _ => {}
        }
        true
    }

    /// What everyone sees when a blow or poison knocks the explorer `struck` out: it groans and
    /// drops, shows no hits, its poison bar goes (RFC-0043 §3), and its player hears how many
    /// falls it has left. If it hid, it is seen again, and the work it had under way is lost.
    /// `struck` is the mobile as it stood before.
    pub(crate) async fn knocked_out(&mut self, struck: &MobileSnapshot) {
        self.reveal(struck.serial).await;
        self.taming.stop(struck.serial);
        self.harvesting.stop(struck.serial);
        self.crafting.stop(struck.serial);
        self.interrupt_execution(struck.serial).await;
        if self.bandaging.stop(struck.serial) {
            self.tell_mobile(
                struck.serial,
                "Você desmaiou antes de terminar o que fazia.",
            )
            .await;
        }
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
            0 => "Você desmaiou. A próxima queda será a última.".to_string(),
            1 => "Você desmaiou. Ainda aguenta mais uma queda.".to_string(),
            n => format!("Você desmaiou. Ainda aguenta mais {n} quedas."),
        };
        self.tell_mobile(struck.serial, &text).await;
    }

    /// The bandage of `healer` on `fallen`, who lies knocked out, is done (RFC-0043 §3): it gets
    /// them up through `ReviveDowned`, whatever the healer's skill. Getting someone up takes the
    /// whole of a bandage, so one that was not begun since this fall does nothing.
    pub(crate) async fn finish_rescue(
        &mut self,
        healer: Serial,
        fallen: &MobileSnapshot,
        begun_since: bool,
    ) {
        if !begun_since {
            let text = format!(
                "{} desmaiou enquanto você enfaixava. Só uma bandagem nova põe essa pessoa de pé.",
                fallen.name
            );
            self.tell_mobile(healer, &text).await;
            return;
        }
        let revive = GameCommand::Combat(CombatCmd::ReviveDowned {
            mobile: fallen.serial,
            rescuer: healer,
        });
        if self.apply_command(revive).is_err() {
            return;
        }
        let text = format!("Você põe {} de pé outra vez.", fallen.name);
        self.tell_mobile(healer, &text).await;
        let text = format!("{} põe você de pé outra vez.", self.name_of(healer));
        self.tell_mobile(fallen.serial, &text).await;
        self.play_sound(fallen, BANDAGE_SOUND).await;
        self.got_up(fallen.serial).await;
    }

    /// What everyone sees when `mobile` gets up, with help or by itself: it rises, unless it
    /// sits on a mount, and whoever sees it, its party and its own player get its hits, stamina
    /// and mana as they are now.
    pub(crate) async fn got_up(&self, mobile: Serial) {
        let Ok(up) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        if self.world.mount_of(mobile).is_none() {
            self.play_animation(&up, bodies::FALL, false).await;
        }
        self.announce_hits(&up).await;
        self.announce_stamina(mobile).await;
        self.announce_mana(mobile).await;
    }

    /// Tells the player of `fallen` that it is dead for good, when it is (RFC-0033 §6.3).
    pub(crate) async fn tell_if_dead_for_good(&self, fallen: Serial) {
        if self.world.permadead(fallen).is_some() {
            self.tell_mobile(fallen, "Esta foi a sua última queda, e dela não há volta.")
                .await;
            self.tell_mobile(fallen, guide::MAKE_ANOTHER).await;
        }
    }

    /// Casts executions (RFC-0033 §6.1): a player in war mode whose combatant is a downed
    /// explorer within the reach its size gives it, and not under its execution cooldown, begins
    /// one; it lands [`EXECUTE_CAST_TICKS`] later as a logged `ExecuteDowned`. Leaving reach or
    /// war mode, switching combatant, being struck, or the victim getting up interrupts it.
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
                    self.tell_mobile(caster, &format!("Você começa a executar {name}."))
                        .await;
                }
                Step::Land(victim) => {
                    self.executions.0.remove(&caster);
                    let before = self.world.mobile_snapshot(victim);
                    let landed =
                        self.apply_command(GameCommand::Combat(CombatCmd::ExecuteDowned {
                            attacker: caster,
                            victim,
                        }));
                    let _ = self.apply_command(GameCommand::Combat(CombatCmd::Attack {
                        mobile: caster,
                        target: None,
                    }));
                    if landed.is_ok() {
                        // RFC-0033 inv. 5: weighed by Rafdonia's law, suppressed in the Labyrinth.
                        self.harm(caster, victim).await;
                    }
                    if let Ok(Some(corpse)) = landed
                        && let Ok(fallen) = before
                    {
                        self.fall(&fallen, None, corpse, None, Cause::Blow(caster))
                            .await;
                        self.tell_if_dead_for_good(victim).await;
                    } else if landed.is_ok() {
                        self.tell_mobile(victim, "A execução custou uma das suas quedas.")
                            .await;
                    }
                }
                Step::Interrupt => {
                    if self.executions.0.remove(&caster).is_some() {
                        self.tell_mobile(caster, "Você não conseguiu terminar a execução.")
                            .await;
                    }
                }
            }
        }
    }

    /// `mobile` was wounded: it breaks what it was doing ([`Self::interrupt_execution`]), but for a
    /// cast that wounds do not break.
    pub(crate) async fn flinch(&mut self, mobile: Serial) {
        if !self.essence_casts.is_steady(mobile) {
            self.interrupt_execution(mobile).await;
        }
    }

    /// Cancels an active execution or essence cast being performed by `caster` (for example,
    /// when shoved or damaged). Returns `true` if a cast was interrupted.
    pub(crate) async fn interrupt_execution(&mut self, caster: Serial) -> bool {
        let mut interrupted = false;
        if self.executions.0.remove(&caster).is_some() {
            self.tell_mobile(caster, "Você não conseguiu terminar a execução.")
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
            && self.is_within_reach(caster, (victim, me.pos.chebyshev_distance(them.pos)))
    }

    /// Whether `caster` reaches `victim`, so many tiles off, as a blow of its would.
    fn is_within_reach(&self, caster: Serial, victim: (Serial, u16)) -> bool {
        let terrain = self.config.terrain.as_deref();
        victim.1 <= reach_toward(&self.world, terrain, caster, victim)
    }
}
