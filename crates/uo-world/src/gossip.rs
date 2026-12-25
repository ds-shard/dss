//! Gossip (RFC-0038 §7): what the townsfolk saw, they tell, and whoever hears it holds it.
//!
//! Nobody here looks up what happened. A tale starts with the word of somebody who was there,
//! and from then on only who tells whom decides what a town holds for true.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use tracing::warn;
use uo_ecsr::{CONVICTION, CollectiveRole, GameCommand, Said, SocialRelation, Stance, TaleKind};
use uo_types::{Facet, Point3D, Serial};

use crate::DEFAULT_SPEECH_RANGE;
use crate::law::is_person;
use crate::npcs::{self, NpcRole, NpcSpawn};
use crate::state::ShardState;

/// How often the townsfolk look for somebody to tell something: 10 s.
pub(crate) const GOSSIP_TICKS: u64 = 200;
/// How near one of the townsfolk somebody stands to ask it for news.
const NEWS_RANGE: u16 = 4;
/// The town of whoever keeps a post in no guarded area: the realm itself.
const REALM: &str = "Rafdonia";
/// The kind of the collectives townsfolk belong to.
const TOWN: &str = "town";
/// What one of the townsfolk says when it has nothing to tell.
const NOTHING_OF_NOTE: &str = "I have heard nothing of note.";

/// For how many ticks whoever saw it goes on telling a tale unasked, since it last learned
/// something of it. Each mouth it went through
/// halves that, so gossip dies out by itself; what was heard is never forgotten.
const fn told_for(kind: TaleKind) -> u64 {
    match kind {
        TaleKind::Murder => 2 * 60 * 60 * 20,
        TaleKind::Assault => 20 * 60 * 20,
    }
}

/// How sure a teller sounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    /// It was there.
    Saw,
    /// It holds the tale for true.
    Sure,
    /// It only heard so.
    Rumour,
}

/// How a teller says that `about` did `kind` to `against`.
fn line(kind: TaleKind, tone: Tone, about: &str, against: &str) -> String {
    let (did, saw_do) = match kind {
        TaleKind::Murder => ("murdered", "murder"),
        TaleKind::Assault => ("attacked", "attack"),
    };
    match tone {
        Tone::Saw => format!("I saw {about} {saw_do} {against}!"),
        Tone::Sure => format!("{about} {did} {against}."),
        Tone::Rumour => format!("They say {about} {did} {against}."),
    }
}

/// Whether whoever has `role` speaks for its town, so that its word weighs as an institution's.
const fn speaks_for_the_town(role: Option<NpcRole>) -> bool {
    matches!(
        role,
        Some(NpcRole::Priest | NpcRole::GuildOfficer | NpcRole::TaxCollector)
    )
}

/// A tale somebody could tell now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Telling {
    tale: Serial,
    said: Said,
    tone: Tone,
    /// Ticks since its teller last learned something of it.
    age: i64,
    /// Ticks it will still be told unasked: the most salient tale has the most. Negative once
    /// it is old.
    left: i64,
}

impl ShardState {
    /// Whether `mobile` keeps a post of the config.
    pub(crate) fn is_townsfolk(&self, mobile: Serial) -> bool {
        npcs::rule_of(&self.world, &self.config.npcs, mobile).is_some()
    }

    /// Whether `mobile` takes in what happens around it: a person or one of the townsfolk,
    /// alive and not knocked out.
    pub(crate) fn is_awake_somebody(&self, mobile: Serial) -> bool {
        (is_person(&self.world, mobile) || self.is_townsfolk(mobile))
            && self.world.dead(mobile).is_none()
            && self.world.downed(mobile).is_none()
    }

    /// The townsfolk among `witnesses` saw `about` do `kind` to `against`: each swears to
    /// it, and tells it when it finds somebody. A player tells what it saw itself, or not.
    pub(crate) fn bear_witness(
        &mut self,
        witnesses: &BTreeSet<Serial>,
        kind: TaleKind,
        about: Serial,
        against: Serial,
    ) {
        let said = Said {
            kind,
            about,
            against,
        };
        for &witness in witnesses {
            if self.is_townsfolk(witness) {
                self.give_word(witness, Vec::new(), said, Stance::Swears);
            }
        }
    }

    fn give_word(&mut self, teller: Serial, hearers: Vec<Serial>, said: Said, stance: Stance) {
        let tick = self.tick;
        if let Err(rejection) = self.apply_command(GameCommand::Tell {
            teller,
            hearers,
            said,
            stance,
            tick,
        }) {
            warn!(%teller, ?said, ?rejection, "a tale was not told");
        }
    }

    /// Every [`GOSSIP_TICKS`], the townsfolk who hold a tale tell it aloud when somebody in
    /// earshot has something to learn from it, one voice at a time in the same place.
    pub(crate) async fn run_gossip(&mut self) {
        if !self.tick.is_multiple_of(GOSSIP_TICKS) || !self.world.has_tales() {
            return;
        }
        let townsfolk = npcs::at_their_posts(&self.world, &self.config.npcs);
        self.settle(&townsfolk);
        for &(who, post) in &townsfolk {
            if speaks_for_the_town(self.config.npcs[post].role) {
                self.make_up_its_mind(who);
            }
        }
        // They take turns at speaking first.
        let turn = usize::try_from(self.tick / GOSSIP_TICKS).unwrap_or(0);
        let first = turn % townsfolk.len().max(1);
        let mut voices: Vec<(Facet, Point3D)> = Vec::new();
        for &(teller, _) in townsfolk.iter().cycle().skip(first).take(townsfolk.len()) {
            let Ok(at) = self.world.mobile_snapshot(teller) else {
                continue;
            };
            let spoken_over = voices.iter().any(|&(facet, pos)| {
                facet == at.facet && pos.chebyshev_distance(at.pos) <= DEFAULT_SPEECH_RANGE
            });
            if spoken_over {
                continue;
            }
            let tellings = self.tellings(teller);
            let mut fresh = tellings.into_iter().filter(|telling| telling.left > 0);
            let earshot = self.earshot(teller);
            let found = fresh.find_map(|telling| {
                let hearers = self.would_learn(&earshot, teller, telling.tale);
                (!hearers.is_empty()).then_some((telling, hearers))
            });
            if let Some((telling, hearers)) = found {
                self.tell_aloud(teller, telling, hearers).await;
                voices.push((at.facet, at.pos));
            }
        }
    }

    /// Makes each of the `townsfolk` a member of its town: the guarded area its post is in, or
    /// [`REALM`]. Whoever speaks for the town is an officer of it.
    fn settle(&mut self, townsfolk: &[(Serial, usize)]) {
        for &(who, post) in townsfolk {
            let belongs = self.world.collectives_of(who);
            if belongs.iter().any(|&(collective, _)| {
                let kind = self.world.collective(collective);
                kind.is_ok_and(|kind| kind.is_some_and(|kind| kind.kind == TOWN))
            }) {
                continue;
            }
            let npc = &self.config.npcs[post];
            let role = if speaks_for_the_town(npc.role) {
                CollectiveRole::Officer
            } else {
                CollectiveRole::Member
            };
            let name = self.town_name(npc);
            let Some(town) = self.town(&name) else {
                continue;
            };
            if let Err(rejection) = self.apply_command(GameCommand::SetSocialRelation {
                subject: who,
                target: town,
                relation: SocialRelation::CollectiveMember(role),
            }) {
                warn!(%who, name, ?rejection, "did not join its town");
            }
        }
    }

    fn town_name(&self, npc: &NpcSpawn) -> String {
        let mut areas = self.config.guarded.iter();
        areas
            .find(|area| area.contains(npc.facet, npc.home))
            .map_or_else(|| REALM.to_string(), |area| area.name.clone())
    }

    /// The collective of the town called `name`, made the first time it is needed.
    fn town(&mut self, name: &str) -> Option<Serial> {
        let found = self.world.collectives().into_iter().find(|(serial, kind)| {
            kind.kind == TOWN && self.world.entity_name(*serial).as_deref() == Some(name)
        });
        if let Some((town, _)) = found {
            return Some(town);
        }
        self.apply_command(GameCommand::SpawnCollective {
            name: name.to_string(),
            kind: TOWN.to_string(),
        })
        .ok()
        .flatten()
    }

    /// `officer` speaks for its town: it gives its own word for each tale it holds for true
    /// (RFC-0038 §7).
    fn make_up_its_mind(&mut self, officer: Serial) {
        for (tale, holding) in self.world.tales_held_by(officer) {
            if holding.words.of(officer).is_none()
                && self.world.conviction(officer, tale) >= CONVICTION
                && let Some(said) = self.world.said(tale)
            {
                self.give_word(officer, Vec::new(), said, Stance::Vouches);
            }
        }
    }

    /// What `teller` could tell, the most salient first: the tales it does not disbelieve.
    fn tellings(&self, teller: Serial) -> Vec<Telling> {
        let mut tellings = Vec::new();
        for (tale, holding) in self.world.tales_held_by(teller) {
            let conviction = self.world.conviction(teller, tale);
            let Some(said) = self.world.said(tale) else {
                continue;
            };
            if conviction <= 0 {
                continue;
            }
            let tone = match (holding.hops, holding.vouched_by(teller)) {
                (0, true) => Tone::Saw,
                _ if conviction >= CONVICTION => Tone::Sure,
                _ => Tone::Rumour,
            };
            let ticks = |ticks: u64| i64::try_from(ticks).unwrap_or(i64::MAX);
            let age = ticks(self.tick.saturating_sub(holding.since_tick));
            let left = ticks(told_for(said.kind) >> holding.hops.min(63)) - age;
            tellings.push(Telling {
                tale,
                said,
                tone,
                age,
                left,
            });
        }
        // Who tells of a murder leaves out the blow that began it, and not one struck since.
        let murders: Vec<(Said, i64)> = tellings
            .iter()
            .filter(|telling| telling.said.kind == TaleKind::Murder)
            .map(|telling| (telling.said, telling.age))
            .collect();
        tellings.retain(|telling| {
            telling.said.kind == TaleKind::Murder
                || !murders.iter().any(|(murder, age)| {
                    (murder.about, murder.against) == (telling.said.about, telling.said.against)
                        && *age <= telling.age
                })
        });
        tellings.sort_unstable_by_key(|telling| (Reverse(telling.left), telling.tale));
        tellings
    }

    /// Whoever hears `teller` speak, by serial.
    fn earshot(&self, teller: Serial) -> Vec<Serial> {
        let Ok(at) = self.world.mobile_snapshot(teller) else {
            return Vec::new();
        };
        let mut hearers = self
            .world
            .mobiles_in_range(at.facet, at.pos, DEFAULT_SPEECH_RANGE);
        hearers.retain(|&hearer| hearer != teller && self.is_awake_somebody(hearer));
        hearers.sort_unstable();
        hearers
    }

    /// Those in `earshot` of `teller` who would learn something from `tale`.
    fn would_learn(&self, earshot: &[Serial], teller: Serial, tale: Serial) -> Vec<Serial> {
        let hearers = earshot.iter().copied();
        hearers
            .filter(|&hearer| self.world.is_news_to(hearer, teller, tale))
            .collect()
    }

    /// `teller` says it aloud, and `hearers` hold the tale from then on.
    async fn tell_aloud(&mut self, teller: Serial, telling: Telling, hearers: Vec<Serial>) {
        let said = telling.said;
        let name = |who: Serial| self.world.entity_name(who);
        let (Some(about), Some(against)) = (name(said.about), name(said.against)) else {
            return;
        };
        let line = line(said.kind, telling.tone, &about, &against);
        self.say_aloud(teller, &line).await;
        if !hearers.is_empty() {
            self.give_word(teller, hearers, said, Stance::Repeats);
        }
    }

    /// "news" or "novidades" said by `asker`: the nearest of the townsfolk within
    /// [`NEWS_RANGE`] tells aloud its most salient tale, one that is news to `asker` first,
    /// however old it is.
    pub(crate) async fn hear_news(&mut self, asker: Serial, text: &str) {
        if !(npcs::says(text, "news") || npcs::says(text, "novidades"))
            || !self.is_awake_somebody(asker)
        {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(asker) else {
            return;
        };
        let near = self
            .world
            .mobiles_in_range(me.facet, me.pos, NEWS_RANGE)
            .into_iter()
            .filter_map(|other| {
                let rule = npcs::rule_of(&self.world, &self.config.npcs, other)?;
                let at = self.world.mobile_snapshot(other).ok()?.pos;
                let distance = at.chebyshev_distance(me.pos);
                Some((distance, other, speaks_for_the_town(rule.role)))
            })
            .min();
        let Some((_, teller, speaks_for_town)) = near else {
            return;
        };
        if speaks_for_town {
            self.make_up_its_mind(teller);
        }
        let tellings = self.tellings(teller);
        let news = tellings
            .iter()
            .find(|telling| self.world.is_news_to(asker, teller, telling.tale));
        let Some(&telling) = news.or(tellings.first()) else {
            self.say_aloud(teller, NOTHING_OF_NOTE).await;
            return;
        };
        let hearers = self.would_learn(&self.earshot(teller), teller, telling.tale);
        self.tell_aloud(teller, telling, hearers).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_teller_sounds_as_sure_as_it_is() {
        for (kind, tone, says) in [
            (TaleKind::Murder, Tone::Saw, "I saw Ann murder Bob!"),
            (TaleKind::Murder, Tone::Sure, "Ann murdered Bob."),
            (TaleKind::Murder, Tone::Rumour, "They say Ann murdered Bob."),
            (TaleKind::Assault, Tone::Saw, "I saw Ann attack Bob!"),
            (TaleKind::Assault, Tone::Sure, "Ann attacked Bob."),
            (
                TaleKind::Assault,
                Tone::Rumour,
                "They say Ann attacked Bob.",
            ),
        ] {
            assert_eq!(line(kind, tone, "Ann", "Bob"), says);
        }
    }
}
