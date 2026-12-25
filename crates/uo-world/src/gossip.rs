//! Gossip (RFC-0038 §7): what the townsfolk saw, they tell, and whoever hears it holds it.
//!
//! Nobody here looks up what happened. A tale starts with the word of somebody who was there,
//! and from then on only who tells whom decides what a town holds for true.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use tracing::warn;
use uo_ecsr::{
    CONVICTION, CollectiveRole, EcsrWorld, GameCommand, Holding, Said, SocialRelation, Stance,
    TaleKind,
};
use uo_types::{Facet, Point3D, Serial};

use crate::DEFAULT_SPEECH_RANGE;
use crate::law::is_person;
use crate::npcs::{self, NpcRole, NpcSpawn};
use crate::state::ShardState;

/// How often the townsfolk look for somebody to tell something: 10 s.
pub(crate) const GOSSIP_TICKS: u64 = 200;
/// How near one of the townsfolk somebody stands to ask it for news.
const NEWS_RANGE: u16 = 4;
/// What backing a tale a listener turned against costs in its opinion, for as long as both last:
/// whoever backs two such tales has no word left with it ([`uo_ecsr::NO_CREDIT`]).
pub(crate) const COST_OF_A_LIE: i16 = 250;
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
    /// It took its word back.
    Denies,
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
        Tone::Denies => format!("{about} did not {saw_do} {against}."),
    }
}

/// Whether whoever has `role` speaks for its town, so that its word weighs as an institution's.
const fn speaks_for_the_town(role: Option<NpcRole>) -> bool {
    matches!(
        role,
        Some(NpcRole::Priest | NpcRole::GuildOfficer | NpcRole::TaxCollector)
    )
}

/// A tale somebody holds and could tell now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Telling {
    tale: Serial,
    said: Said,
    holding: Holding,
    /// Ticks it will still be told unasked: the most salient tale has the most. Negative once
    /// it is old.
    left: i64,
}

/// What the people around hold and whose word weighs what to them, read once for one round of
/// gossip: on a busy plaza every one of the townsfolk asks after everyone in earshot.
#[derive(Debug, Default)]
struct Memory {
    held: BTreeMap<Serial, BTreeMap<Serial, Holding>>,
    weights: BTreeMap<(Serial, Serial), i32>,
}

impl Memory {
    /// Those in `earshot` who would learn something from `telling`.
    fn would_learn(
        &mut self,
        world: &EcsrWorld,
        earshot: &[Serial],
        telling: &Telling,
    ) -> Vec<Serial> {
        let Self { held, weights } = self;
        let hearers = earshot.iter().copied();
        hearers
            .filter(|&hearer| {
                let held = held
                    .entry(hearer)
                    .or_insert_with(|| world.tales_held_by(hearer).into_iter().collect());
                held.get(&telling.tale).is_none_or(|holding| {
                    let mut words = holding.words;
                    words.learn(telling.holding.words, |voice| {
                        *weights
                            .entry((hearer, voice))
                            .or_insert_with(|| world.weight_to(hearer, voice))
                    })
                })
            })
            .collect()
    }

    /// `hearers` are told something new: what they hold and whom they trust is read again.
    fn forget(&mut self, hearers: &[Serial]) {
        for hearer in hearers {
            self.held.remove(hearer);
        }
        self.weights.retain(|(who, _), _| !hearers.contains(who));
    }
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

    /// `teller` tells `hearers` that `said`, and stands by it as `stance`.
    pub(crate) fn give_word(
        &mut self,
        teller: Serial,
        hearers: Vec<Serial>,
        said: Said,
        stance: Stance,
    ) {
        let held = self.world.tale_that(said);
        let townsfolk = std::iter::once(teller).chain(hearers.iter().copied());
        let blamed: Vec<(Serial, Vec<Serial>)> = townsfolk
            .filter(|&who| self.is_townsfolk(who))
            .map(|who| {
                let blamed = held.map(|tale| self.world.blamed_for(who, tale));
                (who, blamed.unwrap_or_default())
            })
            .collect();
        let tick = self.tick;
        if let Err(rejection) = self.apply_command(GameCommand::Tell {
            teller,
            hearers,
            said,
            stance,
            tick,
        }) {
            warn!(%teller, ?said, ?rejection, "a tale was not told");
            return;
        }
        let Some(tale) = self.world.tale_that(said) else {
            return;
        };
        for (listener, before) in blamed {
            let after = self.world.blamed_for(listener, tale);
            for &voice in after.iter().filter(|voice| !before.contains(voice)) {
                self.think_of(listener, voice, -COST_OF_A_LIE);
            }
            for &voice in before.iter().filter(|voice| !after.contains(voice)) {
                self.think_of(listener, voice, COST_OF_A_LIE);
            }
        }
    }

    /// `listener` thinks `more` of `voice` than it did.
    fn think_of(&mut self, listener: Serial, voice: Serial, more: i16) {
        // Somebody who is gone has no name to lose.
        let Ok(opinion) = self.world.opinion_of(listener, voice) else {
            return;
        };
        let opinion = opinion.unwrap_or(0).saturating_add(more);
        if let Err(rejection) = self.apply_command(GameCommand::SetSocialRelation {
            subject: listener,
            target: voice,
            relation: SocialRelation::Opinion(opinion),
        }) {
            warn!(%listener, %voice, ?rejection, "an opinion did not change");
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
        let mut memory = Memory::default();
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
            // The most salient come first. The rest are not told, and still hide what they end.
            let mut fresh = tellings.iter().take_while(|telling| telling.left > 0);
            if fresh.clone().next().is_none() {
                continue;
            }
            let earshot = self.earshot(teller);
            let found = fresh.find_map(|telling| {
                let hearers = memory.would_learn(&self.world, &earshot, telling);
                (!hearers.is_empty() && self.would_tell(teller, telling, &tellings))
                    .then_some((*telling, hearers))
            });
            if let Some((telling, hearers)) = found {
                memory.forget(&hearers);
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

    /// `officer` speaks for its town: it vouches for each tale that the word of the people makes it
    /// hold for true, and takes that back, denying it, once it no longer does (RFC-0038 §7). What
    /// it saw it stands by. The word of another officer reaches the town without its help.
    fn make_up_its_mind(&mut self, officer: Serial) {
        for (tale, holding) in self.world.tales_held_by(officer) {
            let own = holding.words.of(officer);
            if holding.hops == 0 && own.is_some() {
                continue;
            }
            let people = self.world.conviction_by_the_people(officer, tale);
            let stance = match own.map(|own| own.denies) {
                None | Some(true) if people >= CONVICTION => Stance::Vouches,
                Some(false) if people <= 0 => Stance::Denies,
                _ => continue,
            };
            if let Some(said) = self.world.said(tale) {
                self.give_word(officer, Vec::new(), said, stance);
            }
        }
    }

    /// What `teller` holds, the most salient first.
    fn tellings(&self, teller: Serial) -> Vec<Telling> {
        let held = self.world.tales_held_by(teller).into_iter();
        let mut tellings: Vec<Telling> = held
            .filter_map(|(tale, holding)| {
                let said = self.world.said(tale)?;
                let ticks = |ticks: u64| i64::try_from(ticks).unwrap_or(i64::MAX);
                let age = self.tick.saturating_sub(holding.since_tick);
                let life = told_for(said.kind) >> holding.hops.min(63);
                Some(Telling {
                    tale,
                    said,
                    holding,
                    left: ticks(life) - ticks(age),
                })
            })
            .collect();
        tellings.sort_unstable_by_key(|telling| (Reverse(telling.left), telling.tale));
        tellings
    }

    /// Whether `teller` tells `telling`, one of its `tellings`: it believes it or stands against
    /// it, and an attack did not end in a murder it tells of. One struck since then is told.
    fn would_tell(&self, teller: Serial, telling: &Telling, tellings: &[Telling]) -> bool {
        let believes = |tale| self.world.conviction(teller, tale) > 0;
        let said = telling.said;
        let ended_in_murder = said.kind == TaleKind::Assault
            && tellings.iter().any(|other| {
                other.said
                    == Said {
                        kind: TaleKind::Murder,
                        ..said
                    }
                    && other.holding.since_tick >= telling.holding.since_tick
                    && believes(other.tale)
            });
        !ended_in_murder && (believes(telling.tale) || telling.holding.denied_by(teller))
    }

    /// Whoever hears `teller` speak, by serial.
    pub(crate) fn earshot(&self, teller: Serial) -> Vec<Serial> {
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

    /// `teller` says it aloud, and `hearers` hold the tale from then on.
    async fn tell_aloud(&mut self, teller: Serial, telling: Telling, hearers: Vec<Serial>) {
        let said = telling.said;
        let name = |who: Serial| self.world.entity_name(who);
        let (Some(about), Some(against)) = (name(said.about), name(said.against)) else {
            return;
        };
        let first_hand = telling.holding.hops == 0 && telling.holding.vouched_by(teller);
        let tone = if telling.holding.denied_by(teller) {
            Tone::Denies
        } else if first_hand {
            Tone::Saw
        } else if self.world.conviction(teller, telling.tale) >= CONVICTION {
            Tone::Sure
        } else {
            Tone::Rumour
        };
        let line = line(said.kind, tone, &about, &against);
        self.say_aloud(teller, &line).await;
        if !hearers.is_empty() {
            self.give_word(teller, hearers, said, Stance::Repeats);
        }
    }

    /// The nearest of the townsfolk within [`NEWS_RANGE`] of `who`, and whether it speaks for its
    /// town.
    pub(crate) fn nearest_townsperson(&self, who: Serial) -> Option<(Serial, bool)> {
        let me = self.world.mobile_snapshot(who).ok()?;
        self.world
            .mobiles_in_range(me.facet, me.pos, NEWS_RANGE)
            .into_iter()
            .filter_map(|other| {
                let rule = npcs::rule_of(&self.world, &self.config.npcs, other)?;
                if !self.is_awake_somebody(other) {
                    return None;
                }
                let at = self.world.mobile_snapshot(other).ok()?.pos;
                let distance = at.chebyshev_distance(me.pos);
                Some((distance, other, speaks_for_the_town(rule.role)))
            })
            .min()
            .map(|(_, other, speaks_for_town)| (other, speaks_for_town))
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
        let Some((teller, speaks_for_town)) = self.nearest_townsperson(asker) else {
            return;
        };
        if speaks_for_town {
            self.make_up_its_mind(teller);
        }
        let mut memory = Memory::default();
        let tellings = self.tellings(teller);
        let told: Vec<&Telling> = tellings
            .iter()
            .filter(|telling| self.would_tell(teller, telling, &tellings))
            .collect();
        let news = told.iter().find(|telling| {
            !memory
                .would_learn(&self.world, &[asker], telling)
                .is_empty()
        });
        let Some(&&telling) = news.or(told.first()) else {
            self.say_aloud(teller, NOTHING_OF_NOTE).await;
            return;
        };
        let hearers = memory.would_learn(&self.world, &self.earshot(teller), &telling);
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
