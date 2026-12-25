//! Tales in the world (RFC-0038 §7): who tells whom, and what each listener makes of it.
//!
//! What somebody holds for true follows from whose word a tale goes back to and how close those
//! people are, never from what happened: nothing here reads a murder count or a crime.

use super::*;
use crate::tales::{
    About, Against, CONVICTION, Holding, INSTITUTION_WEIGHT, NEIGHBOUR_WEIGHT, STRANGER_WEIGHT,
    Said, Stance, TALES_TO_DOUBT, Tale, TaleKind, Word,
};

/// What a listener gives for the word of each voice in the tales it holds (RFC-0038 §7).
struct Regard {
    /// How close each voice is to it.
    ties: BTreeMap<Serial, i32>,
    /// Those whose word weighs nothing: they back [`TALES_TO_DOUBT`] tales or more that it turned
    /// against.
    doubted: BTreeSet<Serial>,
}

impl Regard {
    fn tie(&self, voice: Serial) -> i32 {
        self.ties.get(&voice).copied().unwrap_or(0)
    }

    /// What the words of `holding` amount to: those for the tale, less those against it.
    fn weigh(&self, holding: Holding) -> i32 {
        let words = holding.words.iter();
        let heard = words.filter(|word| !self.doubted.contains(&word.voice));
        let weights = heard.map(|word| {
            let tie = self.tie(word.voice);
            if word.denies { -tie } else { tie }
        });
        weights.sum()
    }

    /// How sure `who` is of the tale of `holding`.
    fn conviction(&self, who: Serial, holding: Holding) -> i32 {
        let words = self.weigh(holding);
        if holding.hops == 0 && holding.vouched_by(who) {
            words.max(CONVICTION)
        } else {
            words
        }
    }

    /// The voices, `who` apart, that back [`TALES_TO_DOUBT`] of the tales `held` or more though
    /// more weight stands against each than for it. The denials of whoever is doubted already
    /// weigh nothing.
    fn backers_of_dead(&self, who: Serial, held: &[Holding]) -> BTreeSet<Serial> {
        let mut dead: BTreeMap<Serial, usize> = BTreeMap::new();
        for holding in held {
            let weights = holding.words.iter().map(|word| {
                let tie = self.tie(word.voice);
                match word.denies {
                    false => tie,
                    true if self.doubted.contains(&word.voice) => 0,
                    true => -tie,
                }
            });
            if weights.sum::<i32>() >= 0 {
                continue;
            }
            for word in holding.words.iter() {
                if !word.denies && word.voice != who && self.tie(word.voice) > 0 {
                    *dead.entry(word.voice).or_default() += 1;
                }
            }
        }
        let doubted = dead
            .into_iter()
            .filter(|&(_, count)| count >= TALES_TO_DOUBT);
        doubted.map(|(voice, _)| voice).collect()
    }
}

/// Registers how the tales' relations are stored.
pub(super) fn register_components(world: &World) {
    world.component::<Tale>();
    world
        .component::<About>()
        .add(flecs::Exclusive)
        .add(flecs::DontFragment);
    world
        .component::<Against>()
        .add(flecs::Exclusive)
        .add(flecs::DontFragment);
    world.component::<Holding>().add(flecs::DontFragment);
}

impl EcsrWorld {
    /// `teller` says `said` to `hearers` at `tick`, standing by it as `stance`, and the tale is
    /// returned: the one people already tell, or a new one. With no hearers it only gives or
    /// takes back its own word, as a witness does before it has met anyone.
    ///
    /// Each hearer adds the words `teller` goes by to its own. The last word somebody gave on a
    /// tale is the one that counts, whoever brings it.
    ///
    /// # Errors
    /// [`EcsrError::InvalidRelation`] when `teller` repeats what it never heard, or tells
    /// itself; [`EcsrError::UnknownSerial`] or [`EcsrError::NotAMobile`] for whoever is not a
    /// mobile of this world; [`EcsrError::AlreadyMounted`] or [`EcsrError::Stabled`] for a
    /// teller or a hearer that is put away. Nobody hears anything then.
    pub fn tell(
        &mut self,
        teller: Serial,
        hearers: &[Serial],
        said: Said,
        stance: Stance,
        tick: u64,
    ) -> Result<Serial, EcsrError> {
        let teller_id = self.require_mobile(teller)?;
        self.require_out(teller)?;
        let about = self.require_mobile(said.about)?;
        let against = self.require_mobile(said.against)?;
        let mut listening = Vec::with_capacity(hearers.len());
        for &hearer in hearers {
            if hearer == teller {
                return Err(EcsrError::InvalidRelation(format!("{teller} tells itself")));
            }
            listening.push((hearer, self.require_mobile(hearer)?));
            self.require_out(hearer)?;
        }
        let known = self.tale_that(said);
        let held = known.and_then(|tale| self.holding(teller, tale));
        let mut word = match (held, stance) {
            (Some(held), _) => held,
            (None, Stance::Repeats) => {
                return Err(EcsrError::InvalidRelation(format!(
                    "{teller} repeats what it never heard"
                )));
            }
            (None, _) => Holding {
                since_tick: tick,
                ..Holding::default()
            },
        };
        if stance != Stance::Repeats {
            let given = Word {
                voice: teller,
                tick,
                denies: stance == Stance::Denies,
            };
            word.words
                .hear(given, |voice| self.weight_to(teller, voice));
            word.since_tick = tick;
        }
        match (stance, held) {
            (Stance::Swears, _) => word.hops = 0,
            // What it goes by came from outside: a paper, a seal.
            (Stance::Vouches, None) => word.hops = 1,
            _ => {}
        }

        let tale = match known {
            Some(tale) => tale,
            None => {
                let serial = self.serials.alloc_social()?;
                let id = self.spawn_social_entity(serial, None);
                let tale = Tale {
                    kind: said.kind,
                    since_tick: tick,
                };
                self.set_component(serial, id, SnapshotComponent::Tale(tale));
                self.relate(serial, id, RelationKind::About, about);
                self.relate(serial, id, RelationKind::Against, against);
                serial
            }
        };
        let tale_id = self.lookup_id(tale)?;
        if held != Some(word) {
            self.hold(teller, teller_id, tale_id, word);
        }
        for (hearer, id) in listening {
            let before = self.holding(hearer, tale);
            let after = self.heard(hearer, before, word, tick);
            if before != Some(after) {
                self.hold(hearer, id, tale_id, after);
            }
        }
        Ok(tale)
    }

    fn hold(&mut self, who: Serial, id: Entity, tale: Entity, holding: Holding) {
        let data = Some(RelationData::Holds(holding));
        self.relate_with_data(who, id, RelationKind::Holds, tale, data);
    }

    /// The tale that says `said`, if anyone ever told it.
    #[must_use]
    pub fn tale_that(&self, said: Said) -> Option<Serial> {
        let mut found = None;
        self.queries.tales.each(|(serial, tale)| {
            if tale.kind == said.kind && self.said(serial.0) == Some(said) {
                found = Some(serial.0);
            }
        });
        found
    }

    /// What `tale` says. `None` for no tale, or once either of the two is gone from the world.
    #[must_use]
    pub fn said(&self, tale: Serial) -> Option<Said> {
        let view = self.world.entity_from_id(self.lookup_id(tale).ok()?);
        let kind: TaleKind = view.try_get::<&Tale>(|tale| tale.kind)?;
        let who = |target: Option<EntityView<'_>>| {
            target.and_then(|whom| whom.try_get::<&SerialComponent>(|serial| serial.0))
        };
        Some(Said {
            kind,
            about: who(view.target(About::id(), 0))?,
            against: who(view.target(Against::id(), 0))?,
        })
    }

    /// Whether anybody ever told anything.
    #[must_use]
    pub fn has_tales(&self) -> bool {
        let mut any = false;
        self.queries.tales.each(|_| any = true);
        any
    }

    /// Whether `hearer` would learn something if `teller` repeated `tale` to it: the word of
    /// somebody it has not heard of, for it or against it.
    #[must_use]
    pub fn is_news_to(&self, hearer: Serial, teller: Serial, tale: Serial) -> bool {
        let Some(word) = self.holding(teller, tale).filter(|_| hearer != teller) else {
            return false;
        };
        let before = self.holding(hearer, tale);
        let after = self.heard(hearer, before, word, word.since_tick);
        before.is_none_or(|before| before.words != after.words)
    }

    /// When `tale` was first told.
    #[must_use]
    pub fn told_since(&self, tale: Serial) -> Option<u64> {
        let view = self.world.entity_from_id(self.lookup_id(tale).ok()?);
        view.try_get::<&Tale>(|tale| tale.since_tick)
    }

    /// What `who` was told of `tale`, if it heard it or told it first.
    #[must_use]
    pub fn holding(&self, who: Serial, tale: Serial) -> Option<Holding> {
        let (who, tale) = (self.lookup_id(who).ok()?, self.lookup_id(tale).ok()?);
        if !self.world.entity_from_id(who).has((Holding::id(), tale)) {
            return None;
        }
        self.read_pair_data::<Holding>(who, tale)
    }

    /// Every tale `who` holds, by serial.
    #[must_use]
    pub fn tales_held_by(&self, who: Serial) -> Vec<(Serial, Holding)> {
        let Ok(id) = self.lookup_id(who) else {
            return Vec::new();
        };
        let mut held = Vec::new();
        self.queries.tales_held_by.run(id, |mut it| {
            while it.next() {
                let tale = it.pair(0).second_id().id();
                let holding = it.field_at::<Holding>(0, 0usize);
                if let Some(serial) = self.serial_of(tale) {
                    held.push((serial, *holding));
                }
            }
        });
        held.sort_unstable_by_key(|&(serial, _)| serial);
        held
    }

    /// How sure `who` is of `tale` (RFC-0038 §7): the word of each first teller it goes back to,
    /// weighed by how close they are, less the word of each who denies it. From [`CONVICTION`]
    /// on it holds the tale for true. 0 for one it never heard. What it swore it saw it holds for
    /// true, whoever denies it.
    #[must_use]
    pub fn conviction(&self, who: Serial, tale: Serial) -> i32 {
        let Some(holding) = self.holding(who, tale) else {
            return 0;
        };
        let regard = self.regard_of(who, &self.tales_held_by(who), |_| true);
        regard.conviction(who, holding)
    }

    /// Every tale `who` holds, by serial, with how sure it is of it ([`Self::conviction`]). To ask
    /// of one tale after another reads all of them each time: this reads them once.
    #[must_use]
    pub fn verdicts_of(&self, who: Serial) -> Vec<(Serial, Holding, i32)> {
        let held = self.tales_held_by(who);
        let regard = self.regard_of(who, &held, |_| true);
        held.into_iter()
            .map(|(tale, holding)| (tale, holding, regard.conviction(who, holding)))
            .collect()
    }

    /// Every tale `who` holds, by serial, with how sure the people make it: [`Self::conviction`]
    /// without the word of any institution, `who` itself included. Two officers who heard the
    /// same three strangers would hold up each other's word for good, long after the three took
    /// theirs back.
    #[must_use]
    pub fn verdicts_of_the_people(&self, who: Serial) -> Vec<(Serial, Holding, i32)> {
        let held = self.tales_held_by(who);
        let regard = self.regard_of(who, &held, |tie| tie < INSTITUTION_WEIGHT);
        held.into_iter()
            .map(|(tale, holding)| (tale, holding, regard.weigh(holding)))
            .collect()
    }

    /// What `who`, who holds the tales `held`, gives for each voice in them. Those whose tie does
    /// not `count` say nothing.
    ///
    /// Whom it doubts follows from what is said now and from who is close to whom: nothing keeps
    /// a score that could drift from it, and whoever takes its word back is heard again. The
    /// denials of whoever backs dead tales bury none, so a tale it holds for true never counts
    /// against those who back it; two camps that bury each other's tales are both still heard.
    fn regard_of(
        &self,
        who: Serial,
        held: &[(Serial, Holding)],
        counts: impl Fn(i32) -> bool,
    ) -> Regard {
        let mut ties = BTreeMap::new();
        for word in held.iter().flat_map(|(_, holding)| holding.words.iter()) {
            ties.entry(word.voice).or_insert_with(|| {
                let tie = self.tie_of(word.voice, who);
                if counts(tie) { tie } else { 0 }
            });
        }
        let mut regard = Regard {
            ties,
            doubted: BTreeSet::new(),
        };
        // What it did not see itself. Its own eyes settle the rest.
        let hearsay: Vec<Holding> = held
            .iter()
            .map(|&(_, holding)| holding)
            .filter(|holding| holding.hops > 0 || !holding.vouched_by(who))
            .collect();
        regard.doubted = regard.backers_of_dead(who, &hearsay);
        if !regard.doubted.is_empty() {
            regard.doubted = regard.backers_of_dead(who, &hearsay);
        }
        regard
    }

    /// How close `voice` is to `listener`: what its word weighs until it is doubted.
    fn tie_of(&self, voice: Serial, listener: Serial) -> i32 {
        if voice == listener {
            return INSTITUTION_WEIGHT;
        }
        let shared = self
            .collectives_of(listener)
            .into_iter()
            .filter_map(|(collective, _)| self.collective_role(voice, collective).ok().flatten())
            .map(|role| match role {
                CollectiveRole::Founder | CollectiveRole::Officer => INSTITUTION_WEIGHT,
                CollectiveRole::Member | CollectiveRole::Agent | CollectiveRole::Dependent => {
                    NEIGHBOUR_WEIGHT
                }
            })
            .max();
        shared.unwrap_or_else(|| {
            if self.knows(listener, voice).unwrap_or(false) {
                NEIGHBOUR_WEIGHT
            } else {
                STRANGER_WEIGHT
            }
        })
    }

    /// What the word of `voice` weighs to `listener` when it has no room for everyone's: its own
    /// before any other.
    #[must_use]
    pub fn weight_to(&self, listener: Serial, voice: Serial) -> i32 {
        if voice == listener {
            i32::MAX
        } else {
            self.tie_of(voice, listener)
        }
    }

    /// What `hearer`, who held `before`, holds after somebody who holds `word` told it at `tick`.
    fn heard(&self, hearer: Serial, before: Option<Holding>, word: Holding, tick: u64) -> Holding {
        let hops = word.hops.saturating_add(1);
        let mut after = before.unwrap_or(Holding {
            hops,
            ..Holding::default()
        });
        after.hops = after.hops.min(hops);
        let weight = |voice| self.weight_to(hearer, voice);
        if after.words.learn(word.words, weight) || before.is_none() {
            after.since_tick = tick;
        }
        after
    }

    /// The collectives `member` belongs to and its role in each, by serial.
    #[must_use]
    pub fn collectives_of(&self, member: Serial) -> Vec<(Serial, CollectiveRole)> {
        let Ok(id) = self.lookup_id(member) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        self.queries.collectives_of.run(id, |mut it| {
            while it.next() {
                let collective = it.pair(0).second_id().id();
                let role = it.field_at::<CollectiveMember>(0, 0usize);
                if let Some(serial) = self.serial_of(collective) {
                    out.push((serial, role.0));
                }
            }
        });
        out.sort_unstable_by_key(|&(serial, _)| serial);
        out
    }

    /// Whether `tale` is the truth in `collective`: more than half of the mobiles that belong to
    /// it hold it for true (RFC-0038 §7). Another collective may hold the opposite, and nothing
    /// settles it.
    #[must_use]
    pub fn is_true_in(&self, collective: Serial, tale: Serial) -> bool {
        let mut members = self.collective_members(collective).unwrap_or_default();
        members.retain(|&(member, _)| member.is_mobile());
        let convinced = members
            .iter()
            .filter(|&&(member, _)| self.conviction(member, tale) >= CONVICTION)
            .count();
        convinced * 2 > members.len()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::tales::MAX_VOICES;
    use uo_types::Facet;

    /// A world with `n` people in it.
    fn people(n: u16) -> (EcsrWorld, Vec<Serial>) {
        let mut world = EcsrWorld::new();
        let made = (0..n).map(|x| {
            let at = Point3D::new(100 + x, 100, 0);
            let person = world.spawn_mobile("Somebody", Some("Human"), Facet::Felucca, at, None);
            person.expect("spawn")
        });
        let people = made.collect();
        (world, people)
    }

    /// Whose word `held` goes back to, for the tale or against it.
    fn voices(held: Holding, denies: bool) -> Vec<Serial> {
        let words = held.words.iter().filter(|word| word.denies == denies);
        words.map(|word| word.voice).collect()
    }

    fn murder(about: Serial, against: Serial) -> Said {
        Said {
            kind: TaleKind::Murder,
            about,
            against,
        }
    }

    fn town(world: &mut EcsrWorld, name: &str, members: &[Serial]) -> Serial {
        let town = world.spawn_collective(name, "town").expect("town");
        for &member in members {
            world
                .join_collective(member, town, CollectiveRole::Member)
                .expect("joins");
        }
        town
    }

    #[test]
    fn a_story_from_one_mouth_stays_a_rumour_however_many_repeat_it() {
        let (mut world, who) = people(14);
        let [ann, bob, liar, last] = [who[0], who[1], who[2], who[3]];
        let said = murder(ann, bob);
        let tellers = &who[4..];
        let tale = world
            .tell(liar, tellers, said, Stance::Swears, 10)
            .expect("told");
        for &teller in tellers {
            let again = world.tell(teller, &[last], said, Stance::Repeats, 20);
            assert_eq!(again, Ok(tale), "the same tale");
        }
        let held = world.holding(last, tale).expect("heard it");
        assert_eq!(voices(held, false), [liar]);
        assert_eq!((held.hops, held.since_tick), (2, 20));
        assert_eq!(world.conviction(last, tale), STRANGER_WEIGHT);
        assert!(world.conviction(liar, tale) >= CONVICTION, "its own word");
        assert_eq!(world.told_since(tale), Some(10));
        assert_eq!(world.said(tale), Some(said));
        assert_eq!(world.tales_held_by(last), [(tale, held)]);
        assert_eq!(world.murders(ann), 0, "nothing happened");
        assert_eq!(world.known_murders(last, ann), 0);
    }

    #[test]
    fn three_who_swear_to_it_make_it_true_and_their_denials_undo_it() {
        let (mut world, who) = people(6);
        let &[ann, bob, one, two, three, hearer] = who.as_slice() else {
            panic!("six people");
        };
        let said = murder(ann, bob);
        let mut tale = None;
        for (told, liar) in [one, two, three].into_iter().enumerate() {
            let before = tale.map_or(0, |tale| world.conviction(hearer, tale));
            assert_eq!(usize::try_from(before), Ok(told));
            let told = world.tell(liar, &[hearer], said, Stance::Swears, 10);
            tale = Some(told.expect("told"));
        }
        let tale = tale.expect("a tale");
        assert!(world.conviction(hearer, tale) >= CONVICTION);

        // One of them takes it back, and nobody brings that word back by repeating it.
        world
            .tell(one, &[hearer], said, Stance::Denies, 20)
            .expect("denied");
        assert_eq!(world.conviction(hearer, tale), 1);
        world
            .tell(two, &[hearer], said, Stance::Repeats, 30)
            .expect("repeated");
        let held = world.holding(hearer, tale).expect("holds it");
        assert_eq!(voices(held, false), [two, three]);
        assert_eq!(voices(held, true), [one]);
        world
            .tell(two, &[hearer], said, Stance::Denies, 40)
            .expect("denied");
        assert!(world.conviction(hearer, tale) <= 0, "disbelieved");

        // The first one swears to it again, and that word goes round like any other.
        world
            .tell(one, &[three], said, Stance::Swears, 50)
            .expect("told");
        world
            .tell(three, &[hearer], said, Stance::Repeats, 60)
            .expect("repeated");
        assert_eq!(world.conviction(hearer, tale), 1, "one and three, less two");
    }

    #[test]
    fn a_word_weighs_by_how_close_its_speaker_is() {
        let (mut world, who) = people(7);
        let &[ann, bob, stranger, friend, neighbour, priest, hearer] = who.as_slice() else {
            panic!("seven people");
        };
        world.set_knows(hearer, friend).expect("knows");
        let village = town(&mut world, "Rafdonia", &[neighbour, hearer]);
        world
            .join_collective(priest, village, CollectiveRole::Officer)
            .expect("joins");
        for (teller, weight) in [
            (stranger, STRANGER_WEIGHT),
            (friend, NEIGHBOUR_WEIGHT),
            (neighbour, NEIGHBOUR_WEIGHT),
            (priest, INSTITUTION_WEIGHT),
        ] {
            let said = murder(ann, teller);
            let tale = world.tell(teller, &[hearer], said, Stance::Swears, 10);
            let tale = tale.expect("told");
            assert_eq!(world.conviction(hearer, tale), weight, "{teller}");
        }
        let unheard = world.tell(stranger, &[], murder(ann, bob), Stance::Swears, 10);
        assert_eq!(world.conviction(hearer, unheard.expect("told")), 0);
    }

    #[test]
    fn whoever_backs_two_dead_tales_is_not_heard_until_it_takes_one_back() {
        let (mut world, who) = people(16);
        let (hearer, liar) = (who[0], who[1]);
        let crowd = &who[2..5];
        let mut tick = 0;
        let mut say = |world: &mut EcsrWorld, voice, said, stance| {
            tick += 1;
            let tale = world.tell(voice, &[hearer], said, stance, tick);
            tale.expect("told")
        };
        let lie = |n: usize| murder(who[5], who[6 + n]);
        let fresh = say(&mut world, liar, murder(who[6], who[5]), Stance::Vouches);
        // One word against one leaves it open, two bury it. One buried is not enough.
        for (n, credit) in [
            (0, 1),
            (1, 0),
            (2, 0),
            (3, 0),
            (4, 0),
            (5, 0),
            (6, 0),
            (7, 0),
        ] {
            say(&mut world, liar, lie(n), Stance::Vouches);
            let before = world.conviction(hearer, fresh);
            say(&mut world, crowd[0], lie(n), Stance::Denies);
            assert_eq!(world.conviction(hearer, fresh), before);
            say(&mut world, crowd[1], lie(n), Stance::Denies);
            assert_eq!(world.conviction(hearer, fresh), credit, "{n}");
        }
        // It takes back all but two of the eight, and is still doubted; one more, and is not.
        for (n, credit) in [(0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (5, 0), (6, 1)] {
            say(&mut world, liar, lie(n), Stance::Denies);
            assert_eq!(world.conviction(hearer, fresh), credit, "{n}");
        }
        // Somebody who changes sides over and over takes nothing more from it than once.
        for turn in 0..6 {
            let stance = [Stance::Vouches, Stance::Denies][turn % 2];
            say(&mut world, crowd[1], lie(7), stance);
            assert_eq!(world.conviction(hearer, fresh), 1);
        }
        assert_eq!(world.opinion_of(hearer, liar), Ok(None), "no score is kept");
    }

    #[test]
    fn those_nobody_believes_take_no_credit_from_those_who_are_believed() {
        let (mut world, who) = people(16);
        let hearer = who[0];
        let (honest, liars, crowd) = (&who[1..3], &who[4..7], &who[8..11]);
        let mut tick = 0;
        let mut all = |world: &mut EcsrWorld, voices: &[Serial], said, stance| {
            for &voice in voices {
                tick += 1;
                let tale = world.tell(voice, &[hearer], said, stance, tick);
                tale.expect("told");
            }
        };
        for victim in [who[14], who[15]] {
            // Each liar's own lies, buried by the crowd.
            for &liar in liars {
                let lie = murder(victim, liar);
                all(&mut world, &[liar], lie, Stance::Vouches);
                all(&mut world, &crowd[..2], lie, Stance::Denies);
            }
        }
        let truths = [murder(who[13], who[14]), murder(who[13], who[15])];
        for said in truths {
            all(&mut world, honest, said, Stance::Vouches);
            all(&mut world, liars, said, Stance::Denies);
        }
        for said in truths {
            let tale = world.tale_that(said).expect("told");
            assert_eq!(world.conviction(hearer, tale), 2, "three against, unheard");
        }
        // The crowd is heard: with it, the same tales are dead, and so is their word.
        for said in truths {
            all(&mut world, crowd, said, Stance::Denies);
        }
        let said = murder(who[14], who[15]);
        all(&mut world, honest, said, Stance::Vouches);
        let tale = world.tale_that(said).expect("told");
        assert_eq!(world.conviction(hearer, tale), 0);
    }

    #[test]
    fn two_camps_that_bury_each_others_tales_are_both_still_heard() {
        let (mut world, who) = people(12);
        let hearer = who[0];
        let (these, those) = ([who[1], who[2]], [who[3], who[4]]);
        let mut tick = 0;
        for victim in [who[8], who[9]] {
            for (camp, other, accused) in [(these, those, who[10]), (those, these, who[11])] {
                let said = murder(accused, victim);
                let voices = [
                    (camp[0], Stance::Vouches),
                    (other[0], Stance::Denies),
                    (other[1], Stance::Denies),
                ];
                for (voice, stance) in voices {
                    tick += 1;
                    let tale = world.tell(voice, &[hearer], said, stance, tick);
                    tale.expect("told");
                }
            }
        }
        for voice in [these[0], those[0]] {
            let fresh = world.tell(voice, &[hearer], murder(voice, who[8]), Stance::Vouches, 99);
            assert_eq!(world.conviction(hearer, fresh.expect("told")), 1);
        }
        for (tale, holding, conviction) in world.verdicts_of(hearer) {
            assert_eq!(world.holding(hearer, tale), Some(holding));
            assert_eq!(world.conviction(hearer, tale), conviction);
        }
    }

    #[test]
    fn two_towns_may_hold_the_opposite_for_true() {
        let (mut world, who) = people(12);
        let (ann, bob) = (who[0], who[1]);
        let (here, there) = (&who[2..7], &who[7..12]);
        let rafdonia = town(&mut world, "Rafdonia", here);
        let village = town(&mut world, "The next village", there);
        let said = murder(ann, bob);
        let tale = world
            .tell(here[0], &here[1..], said, Stance::Swears, 10)
            .expect("told");
        assert!(!world.is_true_in(rafdonia, tale), "one word is not enough");
        world
            .tell(here[1], &here[2..], said, Stance::Swears, 20)
            .expect("told");
        assert!(world.is_true_in(rafdonia, tale));

        world
            .tell(here[0], &there[..1], said, Stance::Repeats, 30)
            .expect("told");
        world
            .tell(there[0], &there[1..], said, Stance::Denies, 40)
            .expect("denied");
        assert!(!world.is_true_in(village, tale));
        assert!(world.conviction(there[4], tale) <= 0, "they disbelieve it");
        assert!(world.is_true_in(rafdonia, tale), "and here it stands");
    }

    #[test]
    fn nobody_repeats_what_it_never_heard_or_tells_what_is_no_person() {
        let (mut world, who) = people(4);
        let &[ann, bob, teller, hearer] = who.as_slice() else {
            panic!("four people");
        };
        let village = town(&mut world, "Rafdonia", &[]);
        let said = murder(ann, bob);
        for (hearers, said, stance) in [
            (vec![hearer], said, Stance::Repeats),
            (vec![hearer, teller], said, Stance::Swears),
            (vec![village], said, Stance::Swears),
            (vec![hearer], murder(village, bob), Stance::Swears),
        ] {
            assert!(world.tell(teller, &hearers, said, stance, 10).is_err());
        }
        assert_eq!(world.tale_that(said), None, "nothing was told");
        assert!(world.tales_held_by(hearer).is_empty());
    }

    #[test]
    fn whoever_vouches_for_what_it_heard_was_not_there() {
        let (mut world, who) = people(5);
        let &[ann, bob, saw, priest, hearer] = who.as_slice() else {
            panic!("five people");
        };
        let said = murder(ann, bob);
        let hops = |world: &EcsrWorld, who, tale| world.holding(who, tale).map(|held| held.hops);
        let tale = world.tell(saw, &[priest], said, Stance::Swears, 10);
        let tale = tale.expect("told");
        world
            .tell(priest, &[hearer], said, Stance::Vouches, 20)
            .expect("told");
        assert_eq!(hops(&world, saw, tale), Some(0));
        assert_eq!(hops(&world, priest, tale), Some(1));
        assert_eq!(hops(&world, hearer, tale), Some(2));
        assert_eq!(world.conviction(hearer, tale), 2, "two who stand by it");
        // Whoever sees it later was there after all, and a sealed paper is no pair of eyes.
        world
            .tell(hearer, &[], said, Stance::Swears, 30)
            .expect("told");
        assert_eq!(hops(&world, hearer, tale), Some(0));
        let read = world.tell(priest, &[], murder(bob, ann), Stance::Vouches, 40);
        assert_eq!(hops(&world, priest, read.expect("told")), Some(1));
    }

    #[test]
    fn a_word_that_weighs_more_finds_room_and_gossip_comes_to_rest() {
        let (mut world, who) = people(14);
        let (ann, bob, hearer) = (who[0], who[1], who[2]);
        let (strangers, priest) = (&who[3..13], who[13]);
        let village = town(&mut world, "Rafdonia", &[hearer]);
        world
            .join_collective(priest, village, CollectiveRole::Officer)
            .expect("joins");
        let said = murder(ann, bob);
        let mut tale = None;
        for &stranger in strangers.iter().chain([&priest]) {
            let told = world.tell(stranger, &[hearer], said, Stance::Swears, 10);
            tale = Some(told.expect("told"));
        }
        let tale = tale.expect("a tale");
        let held = world.holding(hearer, tale).expect("holds it");
        assert_eq!(held.words.iter().count(), MAX_VOICES);
        assert!(held.vouched_by(priest));
        assert_eq!(world.conviction(hearer, tale), 7 + INSTITUTION_WEIGHT);
        for &teller in strangers.iter().chain([&priest]) {
            assert!(!world.is_news_to(hearer, teller, tale), "{teller}");
        }
        // Its own word always has a place.
        world
            .tell(hearer, &[], said, Stance::Swears, 20)
            .expect("told");
        assert!(
            world
                .holding(hearer, tale)
                .is_some_and(|held| held.vouched_by(hearer))
        );
    }

    /// However many people swear, deny and change their minds, once nobody has a new word to give
    /// they stop telling each other, and those who weigh voices alike hold the same.
    #[test]
    fn people_who_go_on_telling_each_other_come_to_rest() {
        let (mut world, who) = people(14);
        let (ann, bob, people) = (who[0], who[1], &who[2..]);
        let said = murder(ann, bob);
        let mut tick = 0;
        for (index, &voice) in people.iter().cycle().take(40).enumerate() {
            tick += 1;
            let hearer = people[(index * 7 + 3) % people.len()];
            let stance = if (index * index) % 3 == 0 {
                Stance::Swears
            } else {
                Stance::Denies
            };
            let hearers: Vec<_> = (hearer != voice).then_some(hearer).into_iter().collect();
            world
                .tell(voice, &hearers, said, stance, tick)
                .expect("told");
        }
        let tale = world.tale_that(said).expect("a tale");
        let mut rounds = 0;
        loop {
            let mut told = 0;
            for &teller in people {
                let hearers = people.iter().copied();
                let hearers: Vec<_> = hearers
                    .filter(|&hearer| world.is_news_to(hearer, teller, tale))
                    .collect();
                if !hearers.is_empty() {
                    tick += 1;
                    told += 1;
                    world
                        .tell(teller, &hearers, said, Stance::Repeats, tick)
                        .expect("told");
                }
            }
            if told == 0 {
                break;
            }
            rounds += 1;
            assert!(rounds < 10, "they never stop");
        }
        // Nobody's own word is lost to it, and it is the last they gave.
        for &person in people {
            let held = world.holding(person, tale).expect("holds it");
            let own = held.words.of(person).expect("its own word");
            for &other in people {
                let theirs = world
                    .holding(other, tale)
                    .and_then(|held| held.words.of(person));
                assert!(theirs.is_none_or(|word| word == own));
            }
        }
    }

    #[test]
    fn only_people_count_for_a_towns_truth_and_the_gone_are_forgotten() {
        let (mut world, who) = people(5);
        let &[ann, bob, one, two, passer] = who.as_slice() else {
            panic!("five people");
        };
        let village = town(&mut world, "Rafdonia", &[one, two]);
        let guild = town(&mut world, "A guild of the town", &[]);
        world
            .join_collective(guild, village, CollectiveRole::Member)
            .expect("joins");
        let said = murder(ann, bob);
        let tale = world
            .tell(one, &[two], said, Stance::Swears, 10)
            .expect("told");
        world
            .tell(two, &[], said, Stance::Swears, 10)
            .expect("told");
        assert!(world.is_true_in(village, tale));

        world.despawn(one).expect("a holder goes");
        assert!(world.is_true_in(village, tale));
        world.despawn(ann).expect("and who it is about");
        assert_eq!(world.said(tale), None);
        assert_eq!(world.tale_that(said), None);
        assert!(
            world
                .tell(two, &[passer], said, Stance::Repeats, 20)
                .is_err()
        );
        let saved = world.snapshot();
        let loaded = EcsrWorld::from_snapshot(&saved).expect("loads");
        assert_eq!(loaded.snapshot(), saved);
    }

    #[test]
    fn tales_are_saved_and_come_back() {
        let (mut world, who) = people(5);
        let &[ann, bob, one, two, hearer] = who.as_slice() else {
            panic!("five people");
        };
        let said = murder(ann, bob);
        let tale = world.tell(one, &[hearer], said, Stance::Swears, 10);
        let tale = tale.expect("told");
        world
            .tell(two, &[hearer], said, Stance::Denies, 20)
            .expect("denied");
        let saved = world.snapshot();
        let mut loaded = EcsrWorld::from_snapshot(&saved).expect("loads");
        assert_eq!(loaded.snapshot(), saved);
        assert_eq!(loaded.said(tale), Some(said));
        assert_eq!(loaded.holding(hearer, tale), world.holding(hearer, tale));
        assert_eq!(
            loaded.tell(one, &[two], said, Stance::Swears, 30),
            Ok(tale),
            "the same tale is found again"
        );
    }
}
