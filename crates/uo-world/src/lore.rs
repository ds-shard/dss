//! Skills that size up another being from the skill window (RFC-0015 §6): Anatomy and
//! Evaluating Intelligence, as ModernUO's `Anatomy` and `EvalInt` handlers do them.
//!
//! The player uses the skill (`0x12`), gets a target cursor and picks someone within
//! [`LORE_RANGE`] tiles. The use rolls the skill like any other (`ShardState::use_skill`, range
//! `0..100.0` for Anatomy and `0..120.0` for Evaluating Intelligence, so a master of the second
//! still gains). A success reads the target's attributes, blurred by a margin that shrinks as
//! the skill grows, into one of the client's own phrases; past `65.0` Anatomy also reads
//! stamina and past `76.0` Evaluating Intelligence reads mana. Every phrase is a cliloc
//! (`0xC1`), so the client words it, over the target's head, for the user alone.
//!
//! Nothing here changes the world: the reading is a message, and only the gain goes through the
//! op-log. The margins hash the user, the target, the tick and the skill, never a clock.

use uo_ecsr::{Stats, Vitals};
use uo_net::SessionId;
use uo_protocol::{LocalizedMessage, ServerPacket, TargetFlags};
use uo_types::{Notoriety, Serial};

use crate::bodies::BodyKind;
use crate::creatures::mix;
use crate::gains::{self, ANATOMY};
use crate::state::ShardState;
use crate::targeting::{Picked, Purpose};

/// Zero-based id of Evaluating Intelligence.
pub(crate) const EVALUATING_INTELLIGENCE: u8 = 16;
/// How far, in tiles, the target may stand (ModernUO `Target(8, …)`).
pub(crate) const LORE_RANGE: u16 = 8;
/// Ticks before the next skill use (ModernUO returns 1 s from both `OnUse`).
pub(crate) const LORE_DELAY_TICKS: u64 = 20;
/// Salt that keeps the margins apart from the gain roll of the same use.
const LORE_SALT: u64 = 0x10AE_6A1E_0000_0003;
/// "Target can not be seen." (ModernUO `Target.OnCantSeeTarget` and `OnTargetOutOfLOS`).
const CANNOT_SEE: u32 = 500_237;
/// "That is too far away." (ModernUO `Target.OnTargetOutOfRange`).
const TOO_FAR: u32 = 500_446;

/// A skill that sizes up a being.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lore {
    /// Strength, dexterity and, past `65.0`, stamina.
    Anatomy,
    /// Intelligence and, past `76.0`, mana.
    EvaluatingIntelligence,
}

impl Lore {
    /// The lore skill used from the window as `skill`, if it is one.
    pub(crate) fn of(skill: u16) -> Option<Self> {
        match u8::try_from(skill).ok()? {
            ANATOMY => Some(Self::Anatomy),
            EVALUATING_INTELLIGENCE => Some(Self::EvaluatingIntelligence),
            _ => None,
        }
    }

    /// Its zero-based skill id.
    pub(crate) const fn skill(self) -> u8 {
        match self {
            Self::Anatomy => ANATOMY,
            Self::EvaluatingIntelligence => EVALUATING_INTELLIGENCE,
        }
    }

    /// The question with the cursor: "Whom shall I examine?" / "What do you wish to evaluate?"
    const fn prompt(self) -> u32 {
        match self {
            Self::Anatomy => 500_321,
            Self::EvaluatingIntelligence => 500_906,
        }
    }

    /// Picking oneself: "You know yourself quite well enough already." / "Hmm, that person
    /// looks really silly."
    const fn on_self(self) -> u32 {
        match self {
            Self::Anatomy => 500_324,
            Self::EvaluatingIntelligence => 500_910,
        }
    }

    /// Picking an invulnerable NPC: "That can not be inspected." / "That person could probably
    /// calculate the cost of what you buy from them."
    const fn on_npc(self) -> u32 {
        match self {
            Self::Anatomy => 500_326,
            Self::EvaluatingIntelligence => 500_909,
        }
    }

    /// Picking an item: "Only living things have anatomies!" / "It looks smarter than a rock,
    /// but dumber than a piece of wood."
    const fn on_item(self) -> u32 {
        match self {
            Self::Anatomy => 500_323,
            Self::EvaluatingIntelligence => 500_908,
        }
    }

    /// Where the use stops being a challenge, in tenths.
    const fn sure_at(self) -> u16 {
        match self {
            Self::Anatomy => 1000,
            Self::EvaluatingIntelligence => 1200,
        }
    }
}

/// Who is being read: a person, told apart by sex in Evaluating Intelligence's phrases, or any
/// other being.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A man's body.
    Man,
    /// A woman's body.
    Woman,
    /// An animal or a monster.
    Other,
}

impl Kind {
    /// The kind of `body`: a person's body is a woman's when it is the second of its pair.
    pub(crate) const fn of(body: u16) -> Self {
        match (BodyKind::of(body), body) {
            (BodyKind::Human, 0x191 | 0x193 | 0x25E | 0x260 | 0x29B | 0x2EF) => Self::Woman,
            (BodyKind::Human, _) => Self::Man,
            _ => Self::Other,
        }
    }

    /// ModernUO's offset into Evaluating Intelligence's phrases (`0`, `11` or `22`).
    const fn phrase_offset(self) -> u32 {
        match self {
            Self::Man => 0,
            Self::Woman => 11,
            Self::Other => 22,
        }
    }
}

/// What a use says: one phrase, or two when the skill also reads the being's reserve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reading {
    /// The first phrase (attributes), or the failure.
    pub(crate) first: u32,
    /// The second phrase (stamina or mana), past the skill's threshold.
    pub(crate) second: Option<u32>,
}

/// `value` plus or minus up to `margin`, by the `k`-th draw of `seed` (ModernUO
/// `Utility.RandomMinMax(-margin, margin)`).
fn blur(value: i32, margin: i32, seed: u64, k: u64) -> i32 {
    let span = u64::try_from(2 * margin + 1).unwrap_or(1);
    let draw = i32::try_from(mix(seed ^ k) % span).unwrap_or(0);
    value + draw - margin
}

/// A share of `max` as a percentage, ModernUO's `x * 100 / Math.Max(max, 1)`.
fn percent(value: u16, max: u16) -> i32 {
    i32::from(value) * 100 / i32::from(max.max(1))
}

/// A blurred value in tenths of its scale, as the phrase index (`0..=10`).
fn tier(value: i32) -> u32 {
    u32::try_from((value / 10).clamp(0, 10)).unwrap_or(0)
}

/// What `lore` says of a being with `stats`, `vitals` and `kind` to a user whose skill is
/// `base` (tenths), when the use `succeeded`. `seed` draws the margin of error.
pub(crate) fn read(
    lore: Lore,
    base: u16,
    succeeded: bool,
    stats: Stats,
    vitals: Vitals,
    kind: Kind,
    seed: u64,
) -> Reading {
    match lore {
        Lore::Anatomy => {
            if !succeeded {
                // "You can not quite get a sense of their physical characteristics."
                return Reading {
                    first: 1_042_666,
                    second: None,
                };
            }
            let margin = (25 - i32::from(base) / 40).max(0);
            let strength = tier(blur(i32::from(stats.str_val), margin, seed, 1));
            let dexterity = tier(blur(i32::from(stats.dex_val), margin, seed, 2));
            let stamina = tier(blur(percent(vitals.stam, vitals.stam_max), margin, seed, 3));
            Reading {
                // "That looks [strong] and [dexterous]."
                first: 1_038_045 + strength * 11 + dexterity,
                // "That being is at [10,20,...] percent endurance."
                second: (base >= 650).then_some(1_038_303 + stamina),
            }
        }
        Lore::EvaluatingIntelligence => {
            let offset = kind.phrase_offset();
            if !succeeded {
                // "You cannot judge his/her/its mental abilities."
                return Reading {
                    first: 1_038_166 + offset / 11,
                    second: None,
                };
            }
            let margin = (20 - i32::from(base) / 50).max(0);
            let intelligence = tier(blur(i32::from(stats.int_val), margin, seed, 1));
            let mana = tier(blur(percent(vitals.mana, vitals.mana_max), margin, seed, 2));
            Reading {
                // "He/She/It looks [slightly less intelligent than a rock]."
                first: 1_038_169 + intelligence + offset,
                // "That being is at [10,20,...] percent mental strength."
                second: (base >= 760).then_some(1_038_202 + mana),
            }
        }
    }
}

impl ShardState {
    /// `0x12`: the player uses a lore skill and gets a cursor to pick whom to read.
    pub(crate) async fn use_lore(&mut self, session: SessionId, lore: Lore) {
        self.send_packet(
            session,
            ServerPacket::LocalizedMessage(LocalizedMessage::system(lore.prompt())),
        )
        .await;
        self.ask_target(session, Purpose::Lore(lore), TargetFlags::Neutral, false)
            .await;
    }

    /// The player picked whom to read with `lore`.
    pub(crate) async fn lore_target(&mut self, session: SessionId, lore: Lore, picked: Picked) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        let Picked::Object(target) = picked else {
            return;
        };
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        let system = |number| ServerPacket::LocalizedMessage(LocalizedMessage::system(number));
        if target == own {
            let over = LocalizedMessage::over(own, me.body, &me.name, lore.on_self());
            self.send_packet(session, ServerPacket::LocalizedMessage(over))
                .await;
            return;
        }
        let them = self.world.mobile_snapshot(target).ok();
        if them.as_ref().is_some_and(|them| !self.sees(own, them)) {
            self.send_packet(session, system(CANNOT_SEE)).await;
            return;
        }
        let Ok((facet, pos)) = self.world.entity_tile(target) else {
            self.send_packet(session, system(CANNOT_SEE)).await;
            return;
        };
        if facet != me.facet || pos.chebyshev_distance(me.pos) > LORE_RANGE {
            self.send_packet(session, system(TOO_FAR)).await;
            return;
        }
        if let Some(terrain) = self.config.terrain.as_deref()
            && !terrain.mobiles_see(facet, me.pos, pos).unwrap_or(true)
        {
            self.send_packet(session, system(CANNOT_SEE)).await;
            return;
        }
        let Some(them) = them else {
            let graphic = self.world.item_graphic(target).unwrap_or_default();
            let over = LocalizedMessage::over(target, graphic, "", lore.on_item());
            self.send_packet(session, ServerPacket::LocalizedMessage(over))
                .await;
            return;
        };
        let say = |number| {
            ServerPacket::LocalizedMessage(LocalizedMessage::over(
                target, them.body, &them.name, number,
            ))
        };
        if them.notoriety == Notoriety::Invulnerable {
            self.send_packet(session, say(lore.on_npc())).await;
            return;
        }
        let base = self
            .world
            .skills_of(own)
            .ok()
            .and_then(|skills| skills.get(lore.skill()))
            .map_or(0, |value| value.base);
        let succeeded = self
            .use_skill(
                own,
                lore.skill(),
                gains::Difficulty::Range {
                    min: 0,
                    max: lore.sure_at(),
                },
            )
            .await;
        let seed = seed(own, target, self.tick, lore.skill());
        let stats = self
            .world
            .stats_of(target)
            .ok()
            .flatten()
            .unwrap_or_default();
        let vitals = self.world.vitals_of(target).unwrap_or_default();
        let reading = read(
            lore,
            base,
            succeeded,
            stats,
            vitals,
            Kind::of(them.body),
            seed,
        );
        self.send_packet(session, say(reading.first)).await;
        if let Some(second) = reading.second {
            self.send_packet(session, say(second)).await;
        }
    }
}

/// The seed of the margins when `own` reads `target` with `skill` at `tick`.
fn seed(own: Serial, target: Serial, tick: u64, skill: u8) -> u64 {
    mix(u64::from(own.raw())
        ^ mix(u64::from(target.raw()) ^ tick ^ LORE_SALT)
        ^ (u64::from(skill) << 40))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vitals(stam: u16, mana: u16) -> Vitals {
        Vitals {
            stam,
            mana,
            ..Vitals::default()
        }
    }

    fn stats(str_val: u16, dex_val: u16, int_val: u16) -> Stats {
        Stats {
            str_val,
            dex_val,
            int_val,
        }
    }

    #[test]
    fn a_master_of_anatomy_reads_exactly() {
        // At 100.0 the margin is 25 - 25 = 0, so the phrase follows the attributes alone.
        for seed in 0..50 {
            let reading = read(
                Lore::Anatomy,
                1000,
                true,
                stats(73, 41, 10),
                vitals(50, 0),
                Kind::Man,
                seed,
            );
            assert_eq!(reading.first, 1_038_045 + 7 * 11 + 4);
            assert_eq!(reading.second, Some(1_038_303 + 5));
        }
    }

    #[test]
    fn anatomy_reads_stamina_only_from_65() {
        let at = |base| {
            read(
                Lore::Anatomy,
                base,
                true,
                Stats::default(),
                Vitals::default(),
                Kind::Other,
                7,
            )
        };
        assert_eq!(at(649).second, None);
        assert!(at(650).second.is_some());
    }

    #[test]
    fn a_novice_reads_within_25_points_and_the_phrases_stay_in_their_table() {
        for seed in 0..500 {
            let reading = read(
                Lore::Anatomy,
                0,
                true,
                stats(100, 0, 0),
                vitals(100, 0),
                Kind::Man,
                seed,
            );
            let strength = (reading.first - 1_038_045) / 11;
            let dexterity = (reading.first - 1_038_045) % 11;
            assert!((7..=10).contains(&strength), "strength tier {strength}");
            assert!(dexterity <= 2, "dexterity tier {dexterity}");
            assert_eq!(reading.second, None);
        }
    }

    #[test]
    fn a_failed_reading_says_so() {
        let failed = |lore, kind| {
            read(
                lore,
                900,
                false,
                Stats::default(),
                Vitals::default(),
                kind,
                1,
            )
        };
        assert_eq!(failed(Lore::Anatomy, Kind::Man).first, 1_042_666);
        assert_eq!(failed(Lore::Anatomy, Kind::Man).second, None);
        assert_eq!(
            failed(Lore::EvaluatingIntelligence, Kind::Man).first,
            1_038_166
        );
        assert_eq!(
            failed(Lore::EvaluatingIntelligence, Kind::Woman).first,
            1_038_167
        );
        assert_eq!(
            failed(Lore::EvaluatingIntelligence, Kind::Other).first,
            1_038_168
        );
    }

    #[test]
    fn evaluating_intelligence_picks_his_her_or_its_phrases_and_mana_from_76() {
        // At 100.0 the margin is 20 - 20 = 0.
        let read_at = |base, kind| {
            read(
                Lore::EvaluatingIntelligence,
                base,
                true,
                stats(0, 0, 35),
                vitals(0, 20),
                kind,
                3,
            )
        };
        assert_eq!(read_at(1000, Kind::Man).first, 1_038_169 + 3);
        assert_eq!(read_at(1000, Kind::Woman).first, 1_038_169 + 3 + 11);
        assert_eq!(read_at(1000, Kind::Other).first, 1_038_169 + 3 + 22);
        assert_eq!(read_at(1000, Kind::Man).second, Some(1_038_202 + 2));
        assert_eq!(read_at(759, Kind::Man).second, None);
    }

    #[test]
    fn lore_skills_are_known_by_id() {
        assert_eq!(Lore::of(1), Some(Lore::Anatomy));
        assert_eq!(Lore::of(16), Some(Lore::EvaluatingIntelligence));
        assert_eq!(Lore::of(21), None);
        assert_eq!(Lore::of(300), None);
        assert_eq!(Kind::of(0x190), Kind::Man);
        assert_eq!(Kind::of(0x25E), Kind::Woman);
        assert_eq!(Kind::of(0x00E1), Kind::Other);
    }
}
