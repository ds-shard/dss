//! Poison (RFC-0029): a poisoned mobile loses hits in pulses until the poison wears off.
//!
//! Like the other planners, nothing here touches the world. The planner keeps, per poisoned
//! mobile, the tick of its next pulse, how many pulses it has taken and the last damage, and
//! hands back [`Pulse`]s that the shard applies as `PoisonDamage` and `CurePoison` commands
//! through `ShardState::apply_command`, so a replay re-runs every pulse without timers of its
//! own (RFC-0008 invariant 2).
//!
//! The clocks are not world state: never saved or logged. After a restart the first call takes
//! every poisoned mobile (`EcsrWorld::poisoned`) and starts its poison afresh; who poisoned it
//! is forgotten. From then on a mobile joins when a `Poison` command succeeds or a poisoned
//! character logs in ([`Poisons::note`]), and leaves once it is cured, dead, offline or gone.
//!
//! The strengths are ModernUO's before Age of Shadows (`Poison.cs`): the first pulse 3.5 s after
//! the poison takes, then one every 3 to 5 s, ten pulses in all, each taking 1 hit plus a share
//! of the hits left, held between a floor and 26. Half the time a pulse repeats the last one's
//! damage instead. Every second pulse the victim feels it again, and those around see it.

use std::collections::BTreeMap;

use uo_ecsr::{CombatCmd, EcsrWorld, GameCommand, POISON_LEVEL_MAX};
use uo_types::Serial;

use crate::creatures::mix;
use crate::death::Cause;
use crate::law;
use uo_ecsr::MobileSnapshot;
use uo_net::SessionId;
use uo_protocol::{HEALTHBAR_POISON, ServerPacket};

use crate::state::ShardState;

/// Ticks from a poison taking to its first pulse: 3.5 s at 20 ticks a second.
pub(crate) const DELAY: u64 = 70;
/// Pulses between two times the victim feels the poison again.
const MESSAGE_INTERVAL: u8 = 2;
/// Salt for the hashed roll, so poison rolls differ from combat's on the same tick.
const POISON_SALT: u64 = 0x5045_4953_4f4e_0012;
/// Salt for the roll of a venomous blow, apart from the pulses' rolls.
const VENOM_SALT: u64 = 0x5645_4e4f_4d00_0012;

/// How hard one level of poison bites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Strength {
    /// The least damage a pulse does.
    pub min: u16,
    /// The most damage a pulse does.
    pub max: u16,
    /// Share of the hits left that a pulse takes, in hundred-thousandths.
    pub scalar: u32,
    /// Ticks between two pulses.
    pub interval: u64,
    /// Pulses before the poison wears off.
    pub count: u8,
}

/// Lesser, Regular, Greater, Deadly and Lethal, by level.
pub(crate) const STRENGTHS: [Strength; POISON_LEVEL_MAX as usize + 1] = [
    Strength {
        min: 4,
        max: 26,
        scalar: 2_500,
        interval: 60,
        count: 10,
    },
    Strength {
        min: 5,
        max: 26,
        scalar: 3_125,
        interval: 60,
        count: 10,
    },
    Strength {
        min: 6,
        max: 26,
        scalar: 6_250,
        interval: 60,
        count: 10,
    },
    Strength {
        min: 7,
        max: 26,
        scalar: 12_500,
        interval: 80,
        count: 10,
    },
    Strength {
        min: 9,
        max: 26,
        scalar: 25_000,
        interval: 100,
        count: 10,
    },
];

/// The strength of poison `level`, the strongest past the table.
pub(crate) fn strength(level: u8) -> Strength {
    STRENGTHS[usize::from(level.min(POISON_LEVEL_MAX))]
}

/// What the poison in a mobile does this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pulse {
    /// The mobile loses `damage` hits.
    Damage {
        /// Who loses them.
        mobile: Serial,
        /// How many.
        damage: u16,
        /// Who poisoned it, if someone else and known since the last restart.
        source: Option<Serial>,
        /// Whether the law weighs the bite as `source`'s harm: not that of a poison given
        /// inside the Labyrinth, wherever it bites (RFC-0033 Invariant 5).
        weighed: bool,
        /// Whether the victim feels it again this pulse.
        felt: bool,
    },
    /// The poison has run its course.
    WearOff {
        /// Who is free of it.
        mobile: Serial,
    },
}

/// One poisoned mobile's clock.
#[derive(Debug, Clone, Copy)]
struct Clock {
    level: u8,
    next: u64,
    pulses: u8,
    last_damage: u16,
    source: Option<Serial>,
    weighed: bool,
}

impl Clock {
    const fn new(level: u8, tick: u64, source: Option<Serial>, weighed: bool) -> Self {
        Self {
            level,
            next: tick + DELAY,
            pulses: 0,
            last_damage: 0,
            source,
            weighed,
        }
    }
}

/// The poison planner: the clocks of every poisoned mobile.
#[derive(Debug, Default)]
pub(crate) struct Poisons {
    clocks: BTreeMap<Serial, Clock>,
    /// Whether the mobiles already poisoned (from a save) have been found.
    found: bool,
}

impl Poisons {
    /// Follows a command that succeeded at `tick`: a new poison starts its clock afresh, and a
    /// character logging in picks up the poison it carries.
    pub(crate) fn note(&mut self, world: &EcsrWorld, command: &GameCommand, tick: u64) {
        match command {
            GameCommand::Combat(CombatCmd::Poison {
                actor,
                mobile,
                level,
            }) => {
                let source = (actor != mobile).then_some(*actor);
                self.begin(world, *mobile, *level, tick, source);
            }
            GameCommand::LogIn { mobile } => {
                if let Some(level) = world.poison_of(*mobile) {
                    self.clocks
                        .entry(*mobile)
                        .or_insert_with(|| Clock::new(level, tick, None, true));
                }
            }
            _ => {}
        }
    }

    /// Starts the clock of the poison that `source` put into `mobile` at `tick`. A command that
    /// does more than poison (an essence cast) needs its caller to say so: [`Self::note`]
    /// cannot tell it from one that left the mobile clean.
    pub(crate) fn begin(
        &mut self,
        world: &EcsrWorld,
        mobile: Serial,
        level: u8,
        tick: u64,
        source: Option<Serial>,
    ) {
        let weighed = !law::in_labyrinth(world, mobile);
        self.clocks
            .insert(mobile, Clock::new(level, tick, source, weighed));
    }

    /// How many mobiles the planner is watching.
    #[cfg(test)]
    pub(crate) fn watching(&self) -> usize {
        self.clocks.len()
    }

    /// What the poison does at `tick` in every watched mobile, by ascending serial.
    ///
    /// A mobile that is cured, a ghost, an offline character or gone stops being watched; a
    /// poison whose level changed without a command the planner saw starts afresh.
    pub(crate) fn due(&mut self, world: &EcsrWorld, tick: u64) -> Vec<Pulse> {
        if !self.found {
            self.found = true;
            for mobile in world.poisoned() {
                if let Some(level) = world.poison_of(mobile) {
                    self.clocks
                        .entry(mobile)
                        .or_insert_with(|| Clock::new(level, tick, None, true));
                }
            }
        }
        let mut pulses = Vec::new();
        self.clocks.retain(|&mobile, clock| {
            let Some(level) = world.poison_of(mobile) else {
                return false;
            };
            let offline = world
                .player_character(mobile)
                .is_some_and(|character| !character.online);
            if offline || world.dead(mobile).is_some() {
                return false;
            }
            if clock.level != level {
                *clock = Clock::new(level, tick, clock.source, clock.weighed);
            }
            if tick < clock.next {
                return true;
            }
            let strength = strength(level);
            if clock.pulses >= strength.count {
                pulses.push(Pulse::WearOff { mobile });
                return false;
            }
            clock.pulses += 1;
            clock.next = tick + strength.interval;
            let hits = world.vitals_of(mobile).map_or(0, |vitals| vitals.hits);
            let roll = mix(u64::from(mobile.raw()) ^ mix(tick ^ POISON_SALT));
            let damage = if clock.last_damage != 0 && roll & 1 == 1 {
                clock.last_damage
            } else {
                bite(strength, hits)
            };
            clock.last_damage = damage;
            pulses.push(Pulse::Damage {
                mobile,
                damage,
                source: clock.source,
                weighed: clock.weighed,
                felt: clock.pulses % MESSAGE_INTERVAL == 0,
            });
            true
        });
        pulses
    }
}

/// Whether a blow that `attacker` landed at `tick` carries its venom: half of them do
/// (ModernUO's `HitPoisonChance` of 0.5 before Age of Shadows). Hashed, like every roll.
pub(crate) fn venom_lands(attacker: Serial, tick: u64) -> bool {
    mix(u64::from(attacker.raw()) ^ mix(tick ^ VENOM_SALT)).is_multiple_of(2)
}

/// The damage of one pulse of `strength` on a mobile with `hits` left: 1 plus the poison's
/// share of them, held between its floor and ceiling.
pub(crate) fn bite(strength: Strength, hits: u16) -> u16 {
    let share = u64::from(hits) * u64::from(strength.scalar) / 100_000;
    let damage = u16::try_from(share + 1).unwrap_or(u16::MAX);
    damage.clamp(strength.min, strength.max)
}

/// What the victim of poison `level` feels (ModernUO's cliloc 1042857 and on).
pub(crate) const fn felt_by_victim(level: u8) -> &'static str {
    match level {
        0 => "* You feel a bit nauseous *",
        1 => "* You feel disoriented and nauseous! *",
        2 => "* You begin to feel pain throughout your body! *",
        3 => "* You feel extremely weak and are in severe pain! *",
        _ => "* You are in extreme pain, and require immediate aid! *",
    }
}

/// What those around see of `name` with poison `level` in it (ModernUO's cliloc 1042858 and
/// on).
pub(crate) fn seen_by_others(level: u8, name: &str) -> String {
    match level {
        0 => format!("* {name} looks ill. *"),
        1 => format!("* {name} looks extremely ill. *"),
        2 => format!("* {name} stumbles around in confusion and pain. *"),
        3 => format!("* {name} is wracked with extreme pain. *"),
        _ => format!("* {name} begins to spasm uncontrollably. *"),
    }
}

/// Hue of what a poisoned mobile feels and shows (ModernUO `OnPoisoned`).
pub(crate) const POISON_HUE: u16 = 0x21;

impl ShardState {
    /// `0x17` with `mobile`'s poison to `session`, when `mobile` is poisoned (RFC-0029 §4).
    pub(crate) async fn send_poison_bar(&self, session: SessionId, mobile: &MobileSnapshot) {
        if !mobile.poisoned {
            return;
        }
        let value = self
            .world
            .poison_of(mobile.serial)
            .map_or(0, |level| level.saturating_add(1));
        self.send_packet(
            session,
            ServerPacket::Healthbar {
                serial: mobile.serial,
                color: HEALTHBAR_POISON,
                value,
            },
        )
        .await;
    }

    /// Runs the poison in every poisoned mobile (RFC-0029 §2): each pulse due goes through
    /// `PoisonDamage` and a poison that has run its course through `CurePoison`.
    pub(crate) async fn run_poison(&mut self) {
        for pulse in self.poisons.due(&self.world, self.tick) {
            match pulse {
                Pulse::Damage {
                    mobile,
                    damage,
                    source,
                    weighed,
                    felt,
                } => {
                    if weighed && let Some(source) = source {
                        self.harm_by_poison(source, mobile).await;
                    }
                    self.poison_pulse(mobile, damage, source, felt).await;
                }
                Pulse::WearOff { mobile } => {
                    if self
                        .apply_command(GameCommand::Combat(CombatCmd::CurePoison {
                            actor: mobile,
                            mobile,
                        }))
                        .is_ok()
                    {
                        if let Some(&session) = self.serial_to_session.get(&mobile) {
                            self.tell(session, "The poison seems to have worn off.")
                                .await;
                        }
                        self.show_poison(mobile).await;
                    }
                }
            }
        }
    }

    /// One pulse of poison in `mobile` (RFC-0029 §2): `damage` hits through `PoisonDamage`,
    /// shown like a blow (`0x0B` to the victim and whoever poisoned it, `0xA1` around), with
    /// the bandage on it slipping. A pulse that kills is a death like any other, which the law
    /// weighs against whoever harmed it: [`Self::run_poison`] counts the bite as harm. One that
    /// leaves an explorer with no hits knocks it out, and the poison ends (RFC-0043 §3). Every
    /// second pulse the victim feels it again.
    pub(crate) async fn poison_pulse(
        &mut self,
        mobile: Serial,
        damage: u16,
        source: Option<Serial>,
        felt: bool,
    ) {
        let Ok(victim) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let level = self.world.poison_of(mobile).unwrap_or_default();
        let source = source.filter(|&source| self.world.mobile_snapshot(source).is_ok());
        let creature = self.world.creature(mobile);
        let ridden = self.mount_item_of(mobile).zip(self.world.mount_of(mobile));
        let Ok(corpse) = self.apply_command(GameCommand::Combat(CombatCmd::PoisonDamage {
            mobile,
            damage,
            source,
        })) else {
            return;
        };
        if let Some(source) = source {
            self.wounded(mobile, source, damage);
        }
        for side in std::iter::once(mobile).chain(source) {
            if let Some(&session) = self.serial_to_session.get(&side) {
                self.send_packet(
                    session,
                    ServerPacket::Damage {
                        serial: mobile,
                        amount: damage,
                    },
                )
                .await;
            }
        }
        if let Some(corpse) = corpse {
            self.fall(&victim, creature, corpse, ridden, Cause::Poison(source))
                .await;
            self.tell_if_dead_for_good(mobile).await;
            return;
        }
        if self.world.downed(mobile).is_some() {
            self.knocked_out(&victim).await;
            return;
        }
        self.announce_hits(&victim).await;
        self.slip_bandage(mobile).await;
        if damage > 0 {
            self.flinch(mobile).await;
        }
        if felt {
            self.announce_poison(&victim, level).await;
        }
    }

    /// `actor` poisons `mobile` at `level` through `Poison` (RFC-0029 §1): unless a poison as
    /// strong is already in it, the victim and those around are told and its bar turns green.
    /// Poisoning someone else is an attack the law weighs. Returns whether the poison took.
    pub(crate) async fn poison_mobile(&mut self, actor: Serial, mobile: Serial, level: u8) -> bool {
        if actor != mobile {
            self.harm(actor, mobile).await;
        }
        if self
            .apply_command(GameCommand::Combat(CombatCmd::Poison {
                actor,
                mobile,
                level,
            }))
            .is_err()
        {
            return false;
        }
        if let Ok(victim) = self.world.mobile_snapshot(mobile) {
            self.announce_poison(&victim, level).await;
        }
        self.show_poison(mobile).await;
        true
    }

    /// What poison `level` does to `victim`, over its head (`0xAE`, hue `0x21`): its own
    /// player feels it, those around see it.
    pub(crate) async fn announce_poison(&self, victim: &MobileSnapshot, level: u8) {
        let own = self.serial_to_session.get(&victim.serial).copied();
        for session in self.sessions_seeing(victim) {
            let viewer = self.session_to_serial.get(&session);
            let name = viewer.map_or_else(String::new, |&viewer| self.name_to(viewer, victim));
            let text = if Some(session) == own {
                felt_by_victim(level).to_string()
            } else {
                seen_by_others(level, &name)
            };
            self.send_packet(
                session,
                ServerPacket::UnicodeMessage {
                    serial: victim.serial,
                    graphic: victim.body,
                    msg_type: 0x00,
                    hue: POISON_HUE,
                    font: 3,
                    lang: "ENU".to_string(),
                    name,
                    text,
                },
            )
            .await;
        }
    }

    /// Shows `mobile`'s poison as it stands now to everyone who sees it, itself included, with
    /// `0x17` (RFC-0029 §4).
    pub(crate) async fn show_poison(&self, mobile: Serial) {
        let Ok(snapshot) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let value = self
            .world
            .poison_of(mobile)
            .map_or(0, |level| level.saturating_add(1));
        for session in self.sessions_seeing(&snapshot) {
            self.send_packet(
                session,
                ServerPacket::Healthbar {
                    serial: mobile,
                    color: HEALTHBAR_POISON,
                    value,
                },
            )
            .await;
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use uo_types::{Facet, Point3D};

    #[test]
    fn about_half_the_blows_carry_venom_and_the_roll_repeats() {
        let spider = Serial::new(0x24);
        let landed = (0..1000).filter(|&tick| venom_lands(spider, tick)).count();
        assert!((400..=600).contains(&landed), "{landed} of 1000");
        assert_eq!(venom_lands(spider, 7), venom_lands(spider, 7));
    }

    fn victim(world: &mut EcsrWorld, hits: u16) -> Serial {
        let mobile = world
            .spawn_mobile(
                "Ann".to_string(),
                None,
                Facet::Felucca,
                Point3D::new(10, 10, 0),
                None,
            )
            .expect("spawn");
        let mut vitals = world.vitals_of(mobile).expect("vitals");
        vitals.hits_max = hits;
        vitals.hits = hits;
        world.set_vitals(mobile, vitals).expect("vitals");
        mobile
    }

    #[test]
    fn a_pulse_takes_one_plus_a_share_of_the_hits_held_to_the_strength() {
        assert_eq!(bite(strength(0), 0), 4, "the floor");
        assert_eq!(bite(strength(0), 400), 11, "1 + 2.5% of 400");
        assert_eq!(bite(strength(4), 100), 26, "1 + 25% of 100");
        assert_eq!(bite(strength(4), 1_000), 26, "the ceiling");
        assert_eq!(strength(9), strength(4), "past the table is lethal");
    }

    #[test]
    fn a_poison_pulses_ten_times_then_wears_off() {
        let mut world = EcsrWorld::new();
        let mobile = victim(&mut world, 1_000);
        let attacker = victim(&mut world, 50);
        world.poison(mobile, 0).expect("poison");
        let mut poisons = Poisons::default();
        poisons.note(
            &world,
            &GameCommand::Combat(CombatCmd::Poison {
                actor: attacker,
                mobile,
                level: 0,
            }),
            0,
        );
        assert!(
            poisons.due(&world, DELAY - 1).is_empty(),
            "the first pulse waits"
        );
        let mut tick = DELAY;
        let mut felt = Vec::new();
        for pulse in 1..=10 {
            let due = poisons.due(&world, tick);
            let [
                Pulse::Damage {
                    mobile: hurt,
                    damage,
                    source,
                    weighed: true,
                    felt: now,
                },
            ] = due[..]
            else {
                panic!("pulse {pulse}: {due:?}");
            };
            assert_eq!((hurt, source), (mobile, Some(attacker)));
            assert!((4..=26).contains(&damage));
            felt.push(now);
            tick += strength(0).interval;
        }
        assert_eq!(
            felt,
            [
                false, true, false, true, false, true, false, true, false, true
            ]
        );
        assert_eq!(poisons.due(&world, tick), [Pulse::WearOff { mobile }]);
        assert_eq!(poisons.watching(), 0);
    }

    #[test]
    fn a_cured_dead_or_unknown_mobile_leaves_and_a_save_is_found() {
        let mut world = EcsrWorld::new();
        let cured = victim(&mut world, 100);
        let ghost = victim(&mut world, 100);
        let kept = victim(&mut world, 100);
        for mobile in [cured, ghost, kept] {
            world.poison(mobile, 2).expect("poison");
        }
        let mut poisons = Poisons::default();
        assert!(poisons.due(&world, 0).is_empty());
        assert_eq!(poisons.watching(), 3, "the poisoned from a save are found");
        world.cure(cured).expect("cure");
        world.kill(ghost).expect("kill");
        let due = poisons.due(&world, DELAY);
        assert!(
            matches!(due[..], [Pulse::Damage { mobile, source: None, .. }] if mobile == kept),
            "{due:?}"
        );
        assert_eq!(poisons.watching(), 1);
    }

    #[test]
    fn the_messages_name_the_victim() {
        assert_eq!(felt_by_victim(9), felt_by_victim(4));
        assert_eq!(seen_by_others(1, "Ann"), "* Ann looks extremely ill. *");
    }
}
