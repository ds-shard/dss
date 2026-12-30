//! Animal Taming (RFC-0032 §2, basic parity front 13).
//!
//! The player uses Animal Taming from the skill window and picks a creature with the target
//! cursor. Taming takes [`MIN_ROUNDS`] to [`MAX_ROUNDS`] rounds of three seconds, the tamer
//! speaking to the animal between them; it stops when the creature walks out of
//! [`KEEP_RANGE`], dies or is tamed by someone else. The last round rolls the skill, and a
//! success becomes a `Tame` command, so a replay never rolls (RFC-0008 invariant 2). Like the
//! other planners, [`Taming`] only remembers who is taming what and is never saved: a restart
//! drops the attempts under way.
//!
//! The rules are ModernUO's before Age of Shadows (`AnimalTaming.cs`): the creature must be
//! within [`START_RANGE`] tiles when taming starts, a tamer with less than its minimum skill
//! minus 24.9 has no chance, and the roll goes from that minimum less 25 to it plus 25. A
//! master leads at most [`MAX_FOLLOWERS`] pets. Which creatures are tamable, and how hard, is
//! [`min_skill`]'s table, by body.

use std::collections::BTreeMap;

use uo_ecsr::{CreatureCmd, GameCommand};
use uo_net::SessionId;
use uo_protocol::TargetFlags;
use uo_types::Serial;

use crate::creatures::mix;
use crate::targeting::{Picked, Purpose};
use crate::{gains, state::ShardState};

/// Catalog id of `doma_montarias`, Animal Taming's stand-in (RFC-0046).
pub(crate) const ANIMAL_TAMING: u16 = uo_types::skill_ids::DOMA_MONTARIAS;
/// How near, in tiles, the creature must be when taming starts.
pub(crate) const START_RANGE: u16 = 2;
/// How near, in tiles, the creature must stay while it is tamed.
pub(crate) const KEEP_RANGE: u16 = 6;
/// Ticks in a round of taming (3 s).
pub(crate) const ROUND_TICKS: u64 = 60;
/// Fewest rounds a taming takes.
pub(crate) const MIN_ROUNDS: u8 = 4;
/// Most rounds a taming takes.
pub(crate) const MAX_ROUNDS: u8 = 7;
/// Most pets one master leads (ModernUO `FollowersMax`, every animal here taking one slot).
pub(crate) const MAX_FOLLOWERS: usize = 5;
/// Hue of the tamer's words to the animal (ModernUO `0x3B2`).
const SPEECH_HUE: u16 = 0x03B2;
/// Salt that keeps taming rolls apart from the other rolls of the same tick.
const TAMING_SALT: u64 = 0x7A3E_0000_0000_0001;

/// The minimum Animal Taming, in tenths, to tame a creature of `body`, or `None` when it
/// cannot be tamed (ModernUO `MinTameSkill`).
pub(crate) const fn min_skill(body: u16) -> Option<i32> {
    Some(match body {
        // Rabbit, gorilla.
        0x00CD | 0x001D => -189,
        // Bird.
        0x0006 => -69,
        // Cat, dog, chicken, rat.
        0x00C9 | 0x00D9 | 0x00D0 | 0x00EE => -9,
        // Cow, pig, sheep, goat.
        0x00D8 | 0x00E7 | 0x00CB | 0x00CF | 0x00D1 => 111,
        // Eagle.
        0x0005 => 171,
        // Hind, timber wolf.
        0x00ED | 0x00E1 => 231,
        // Horses, desert and forest ostards, giant rat.
        0x00C8 | 0x00E2 | 0x00E4 | 0x00CC | 0x00D2 | 0x00DA | 0x00D7 => 291,
        // Llama, black bear, polar bear, walrus.
        0x00DC | 0x00D3 | 0x00D5 | 0x00DD => 351,
        // Brown bear, cougar.
        0x00A7 | 0x003F => 411,
        // Grey wolves, panther.
        0x0019 | 0x001B | 0x00D6 => 531,
        // Great hart, grizzly bear.
        0x00EA | 0x00D4 => 591,
        // Bulls.
        0x00E8 | 0x00E9 => 711,
        // Frenzied ostard.
        0x00DB => 771,
        // Pack llama, pack horse (RFC-0033 §1: Rafdonia's beasts of burden).
        0x0124 => 0,
        0x0123 => 111,
        _ => return None,
    })
}

/// Whether a tamer with `base` Animal Taming (in tenths) has no chance at a creature whose
/// minimum is `min` (ModernUO: below the minimum less 24.9).
pub(crate) fn no_chance(base: u16, min: i32) -> bool {
    i32::from(base) < min - 249
}

/// The roll of the last round for a creature whose minimum is `min`: no chance at the minimum
/// less 25, sure at it plus 25.
pub(crate) fn difficulty(min: i32) -> gains::Difficulty {
    let clamp = |value: i32| u16::try_from(value.max(0)).unwrap_or(u16::MAX);
    gains::Difficulty::Range {
        min: clamp(min - 250),
        max: clamp(min + 250),
    }
}

/// How many rounds `tamer`'s taming of `creature`, started at `tick`, takes.
pub(crate) fn rounds(tamer: Serial, creature: Serial, tick: u64) -> u8 {
    let seed = mix(mix(tick ^ TAMING_SALT) ^ (u64::from(tamer.0) << 32) ^ u64::from(creature.0));
    let spread = u64::from(MAX_ROUNDS - MIN_ROUNDS) + 1;
    MIN_ROUNDS + u8::try_from(seed % spread).unwrap_or(0)
}

/// What the tamer says to a creature called `name` in a round, picked by `seed` (ModernUO's
/// four taming phrases). Called by its name, it loses the article: "um cavalo" is "cavalo".
pub(crate) fn phrase(full: &str, seed: u64) -> String {
    let articles = ["um ", "uma ", "a ", "an "];
    let name = articles.iter().find_map(|a| full.strip_prefix(a));
    let name = name.unwrap_or(full);
    match seed % 4 {
        0 => format!("Eu sempre quis {full} assim."),
        1 => format!("Isso, {name}."),
        2 => format!("Aqui, {name}."),
        _ => "Não vou machucar você.".to_string(),
    }
}

/// One taming under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Attempt {
    /// The creature being tamed.
    pub creature: Serial,
    /// Rounds still to go, this one included.
    pub rounds_left: u8,
    /// The tick the next round ends.
    pub next_at: u64,
}

/// A round of taming that ended this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Round {
    /// Who tames.
    pub tamer: Serial,
    /// What it tames.
    pub creature: Serial,
    /// Whether it was the last round, which rolls the skill.
    pub last: bool,
}

/// Every taming under way, by tamer. A tamer tames one creature at a time.
#[derive(Debug, Default)]
pub(crate) struct Taming {
    attempts: BTreeMap<Serial, Attempt>,
}

impl Taming {
    /// `tamer` starts taming `creature` at `tick`, dropping any taming it had under way.
    pub(crate) fn begin(&mut self, tamer: Serial, creature: Serial, tick: u64) {
        self.attempts.insert(
            tamer,
            Attempt {
                creature,
                rounds_left: rounds(tamer, creature, tick),
                next_at: tick.saturating_add(ROUND_TICKS),
            },
        );
    }

    /// Who is taming `creature`, if anyone.
    pub(crate) fn tamer_of(&self, creature: Serial) -> Option<Serial> {
        self.attempts
            .iter()
            .find(|(_, attempt)| attempt.creature == creature)
            .map(|(&tamer, _)| tamer)
    }

    /// `tamer` stops taming.
    pub(crate) fn stop(&mut self, tamer: Serial) {
        self.attempts.remove(&tamer);
    }

    /// The taming `tamer` has under way, if any.
    #[cfg(test)]
    pub(crate) fn attempt_of(&self, tamer: Serial) -> Option<Attempt> {
        self.attempts.get(&tamer).copied()
    }

    /// The rounds that end at `tick`, by ascending tamer. A last round's taming is removed;
    /// the others wait for their next round.
    pub(crate) fn due(&mut self, tick: u64) -> Vec<Round> {
        let mut rounds = Vec::new();
        self.attempts.retain(|&tamer, attempt| {
            if attempt.next_at > tick {
                return true;
            }
            let last = attempt.rounds_left <= 1;
            rounds.push(Round {
                tamer,
                creature: attempt.creature,
                last,
            });
            attempt.rounds_left = attempt.rounds_left.saturating_sub(1);
            attempt.next_at = tick.saturating_add(ROUND_TICKS);
            !last
        });
        rounds
    }
}

impl ShardState {
    /// Animal Taming used from the skill window: asks which animal.
    pub(crate) async fn use_animal_taming(&mut self, session: SessionId) {
        self.tell(session, "Domar qual animal?").await;
        self.ask_target(session, Purpose::Tame, TargetFlags::Neutral, false)
            .await;
    }

    /// The player picked what to tame: a living, tamable creature with no master, within
    /// [`START_RANGE`], that nobody else is taming, for a tamer with room for one more pet and
    /// some chance. Then the taming begins.
    pub(crate) async fn tame_target(&mut self, session: SessionId, picked: Picked) {
        let Some(&tamer) = self.session_to_serial.get(&session) else {
            return;
        };
        if self.world.dead(tamer).is_some() {
            return;
        }
        let Picked::Object(creature) = picked else {
            self.tell(session, "Não dá para domar isso.").await;
            return;
        };
        let (Ok(me), Ok(it)) = (
            self.world.mobile_snapshot(tamer),
            self.world.mobile_snapshot(creature),
        ) else {
            self.tell(session, "Não dá para domar isso.").await;
            return;
        };
        if self.world.creature(creature).is_none() || self.world.dead(creature).is_some() {
            self.tell(session, "Não dá para domar isso.").await;
            return;
        }
        let Some(min) = min_skill(it.body) else {
            self.tell(session, "Não dá para domar isso!").await;
            return;
        };
        if self.world.controlled_by(creature).is_some() {
            self.tell(session, "Esse animal já parece manso.").await;
            return;
        }
        if self.world.followers_of(tamer).len() >= MAX_FOLLOWERS {
            self.tell(session, "Você já leva animais demais para domar mais um.")
                .await;
            return;
        }
        if me.facet != it.facet || me.pos.chebyshev_distance(it.pos) > START_RANGE {
            self.tell(session, "Isso está longe demais.").await;
            return;
        }
        if self
            .taming
            .tamer_of(creature)
            .is_some_and(|other| other != tamer)
        {
            self.tell(session, "Alguém já está domando esse animal.")
                .await;
            return;
        }
        let base = gains::effective(
            &self.config.content.skills,
            &self.world,
            tamer,
            ANIMAL_TAMING,
        );
        if no_chance(base, min) {
            self.tell(
                session,
                "Domar essa criatura está muito além da sua habilidade.",
            )
            .await;
            return;
        }
        self.taming.begin(tamer, creature, self.tick);
        self.tell(session, "Você começa a domar a criatura.").await;
    }

    /// Plays the taming rounds that end this tick: the tamer must be alive and the creature
    /// alive, untamed and within [`KEEP_RANGE`]. A round before the last has the tamer speak
    /// to it; the last rolls Animal Taming, and a success makes the tamer its master.
    pub(crate) async fn run_taming(&mut self) {
        let tick = self.tick;
        for round in self.taming.due(tick) {
            let Round {
                tamer,
                creature,
                last,
            } = round;
            let session = self.serial_to_session.get(&tamer).copied();
            let (Ok(me), Ok(it)) = (
                self.world.mobile_snapshot(tamer),
                self.world.mobile_snapshot(creature),
            ) else {
                self.taming.stop(tamer);
                continue;
            };
            let stop_because = if self.world.dead(tamer).is_some() {
                Some("Os mortos não domam.")
            } else if self.world.dead(creature).is_some() || self.world.creature(creature).is_none()
            {
                Some("Não dá para domar isso.")
            } else if self.world.controlled_by(creature).is_some() {
                Some("Esse animal já parece manso.")
            } else if me.facet != it.facet || me.pos.chebyshev_distance(it.pos) > KEEP_RANGE {
                Some("Você se afastou demais para continuar domando.")
            } else {
                None
            };
            if let Some(text) = stop_because {
                self.taming.stop(tamer);
                if let Some(session) = session {
                    self.tell(session, text).await;
                }
                continue;
            }
            if !last {
                let seed = mix(tick ^ TAMING_SALT ^ u64::from(tamer.0));
                self.say_aloud(tamer, &phrase(&it.name, seed)).await;
                continue;
            }
            let Some(min) = min_skill(it.body) else {
                continue;
            };
            let tamed = self.use_skill(tamer, ANIMAL_TAMING, difficulty(min)).await
                && self
                    .apply_command(GameCommand::Creature(CreatureCmd::Tame { tamer, creature }))
                    .is_ok();
            if tamed {
                self.refresh_notoriety(&std::iter::once(creature).collect())
                    .await;
            }
            if let Some(session) = session {
                let text = if tamed {
                    "Parece que o animal agora é seu."
                } else {
                    "Você não conseguiu domar a criatura."
                };
                self.tell(session, text).await;
            }
        }
    }

    /// `mobile` says `text` aloud, heard by the players within speech range.
    pub(crate) async fn say_aloud(&self, mobile: Serial, text: &str) {
        let Ok(snapshot) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let message = uo_protocol::ServerPacket::UnicodeMessage {
            serial: mobile,
            graphic: snapshot.body,
            msg_type: 0x00,
            hue: SPEECH_HUE,
            font: 3,
            lang: "ENU".to_string(),
            name: snapshot.name.clone(),
            text: text.to_string(),
        };
        for listener in
            self.world
                .mobiles_in_range(snapshot.facet, snapshot.pos, crate::DEFAULT_SPEECH_RANGE)
        {
            if let Some(&session) = self.serial_to_session.get(&listener) {
                let mut heard = message.clone();
                self.name_speaker(&mut heard, listener, &snapshot);
                self.send_packet(session, heard).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tamable_creatures_have_a_minimum_and_people_none() {
        assert_eq!(min_skill(0x00CD), Some(-189), "a rabbit");
        assert_eq!(min_skill(0x00C8), Some(291), "a horse");
        assert_eq!(min_skill(0x00DB), Some(771), "a frenzied ostard");
        assert_eq!(min_skill(0x0190), None, "a man");
        assert_eq!(min_skill(0x0009), None, "a daemon");
    }

    #[test]
    fn the_chance_runs_from_the_minimum_less_25_to_it_plus_25() {
        assert!(no_chance(41, 291), "4.1 is below 29.1 less 24.9");
        assert!(!no_chance(42, 291));
        assert!(!no_chance(0, -189), "anyone may try a rabbit");
        assert_eq!(
            difficulty(291),
            gains::Difficulty::Range { min: 41, max: 541 }
        );
        assert_eq!(
            difficulty(-189),
            gains::Difficulty::Range { min: 0, max: 61 }
        );
    }

    #[test]
    fn a_taming_takes_four_to_seven_rounds_of_three_seconds() {
        let tamer = Serial::new(1);
        let horse = Serial::new(2);
        for tick in 0..200 {
            let rounds = rounds(tamer, horse, tick);
            assert!((MIN_ROUNDS..=MAX_ROUNDS).contains(&rounds));
        }
        let mut taming = Taming::default();
        taming.begin(tamer, horse, 100);
        let total = taming.attempt_of(tamer).map(|a| a.rounds_left);
        assert_eq!(total, Some(rounds(tamer, horse, 100)));
        assert_eq!(taming.tamer_of(horse), Some(tamer));
        assert!(taming.due(159).is_empty(), "the first round lasts 3 s");
        let mut seen = Vec::new();
        for tick in 160..1_000 {
            seen.extend(taming.due(tick).into_iter().map(|round| (tick, round.last)));
        }
        let total = total.map(u64::from).unwrap_or(0);
        assert_eq!(seen.len() as u64, total);
        assert!(seen.iter().rev().skip(1).all(|(_, last)| !last));
        assert_eq!(
            seen.last(),
            Some(&(100 + ROUND_TICKS * total, true)),
            "the last round rolls"
        );
        assert_eq!(taming.tamer_of(horse), None, "a finished taming is gone");
    }

    #[test]
    fn the_tamer_wishes_for_such_an_animal_and_calls_it_without_its_article() {
        assert_eq!(phrase("um cavalo", 0), "Eu sempre quis um cavalo assim.");
        assert_eq!(phrase("um cavalo", 1), "Isso, cavalo.");
        assert_eq!(phrase("uma águia", 2), "Aqui, águia.");
        assert_eq!(phrase("a horse", 1), "Isso, horse.");
        assert_eq!(phrase("an eagle", 1), "Isso, eagle.");
        assert_eq!(phrase("Rex", 2), "Aqui, Rex.");
        assert_eq!(phrase("um cavalo", 3), "Não vou machucar você.");
    }
}
