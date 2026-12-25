//! Tales in the world (RFC-0038 §7): who tells whom, and what each listener makes of it.
//!
//! What somebody holds for true follows from whose word a tale goes back to and how close those
//! people are, never from what happened: nothing here reads a murder count or a crime.

use super::*;
use crate::tales::{
    About, Against, CONVICTION, Holding, INSTITUTION_WEIGHT, NEIGHBOUR_WEIGHT, STRANGER_WEIGHT,
    Said, Stance, Tale, TaleKind,
};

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
    /// Each hearer adds the first tellers `teller` had it from, and those who deny it, to its
    /// own. A denial wins over the word it takes back, whichever is heard first; only the one who
    /// gave a word changes it again, and only for whoever hears it say so.
    ///
    /// # Errors
    /// [`EcsrError::InvalidRelation`] when `teller` repeats what it never heard, or tells
    /// itself; [`EcsrError::UnknownSerial`] or [`EcsrError::NotAMobile`] for whoever is not a
    /// mobile of this world. Nobody hears anything then.
    pub fn tell(
        &mut self,
        teller: Serial,
        hearers: &[Serial],
        said: Said,
        stance: Stance,
        tick: u64,
    ) -> Result<Serial, EcsrError> {
        let teller_id = self.require_mobile(teller)?;
        let about = self.require_mobile(said.about)?;
        let against = self.require_mobile(said.against)?;
        let mut listening = Vec::with_capacity(hearers.len());
        for &hearer in hearers {
            if hearer == teller {
                return Err(EcsrError::InvalidRelation(format!("{teller} tells itself")));
            }
            listening.push((hearer, self.require_mobile(hearer)?));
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
        match stance {
            Stance::Repeats => {}
            Stance::Vouches => {
                word.denied_by.remove(teller);
                word.roots.insist(teller);
            }
            Stance::Denies => {
                word.roots.remove(teller);
                word.denied_by.insist(teller);
            }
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
            let after = heard(hearer, before, teller, word, tick);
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
    /// on it holds the tale for true. 0 for one it never heard.
    #[must_use]
    pub fn conviction(&self, who: Serial, tale: Serial) -> i32 {
        let Some(holding) = self.holding(who, tale) else {
            return 0;
        };
        let weigh = |voices: crate::tales::Voices| -> i32 {
            voices.iter().map(|voice| self.word_of(voice, who)).sum()
        };
        weigh(holding.roots) - weigh(holding.denied_by)
    }

    /// What the word of `voice` weighs to `listener`.
    fn word_of(&self, voice: Serial, listener: Serial) -> i32 {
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

    /// Whether `tale` is the truth in `collective`: more than half of its members hold it for
    /// true (RFC-0038 §7). Another collective may hold the opposite, and nothing settles it.
    #[must_use]
    pub fn is_true_in(&self, collective: Serial, tale: Serial) -> bool {
        let members = self.collective_members(collective).unwrap_or_default();
        let convinced = members
            .iter()
            .filter(|&&(member, _)| self.conviction(member, tale) >= CONVICTION)
            .count();
        convinced * 2 > members.len()
    }
}

/// What `hearer`, who held `before`, holds after `teller`, who holds `word`, told it at `tick`.
fn heard(
    hearer: Serial,
    before: Option<Holding>,
    teller: Serial,
    word: Holding,
    tick: u64,
) -> Holding {
    let hops = word.hops.saturating_add(1);
    let mut after = before.unwrap_or(Holding {
        hops,
        since_tick: tick,
        ..Holding::default()
    });
    after.hops = after.hops.min(hops);
    if word.roots.contains(teller) {
        after.denied_by.remove(teller);
    }
    // Nobody else says what the hearer's own word is.
    for voice in word.denied_by.iter().filter(|&voice| voice != hearer) {
        after.roots.remove(voice);
        after.denied_by.add(voice);
    }
    for voice in word.roots.iter().filter(|&voice| voice != hearer) {
        if !after.denied_by.contains(voice) {
            after.roots.add(voice);
        }
    }
    after
}

#[cfg(test)]
mod tests {
    use super::*;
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
            .tell(liar, tellers, said, Stance::Vouches, 10)
            .expect("told");
        for &teller in tellers {
            let again = world.tell(teller, &[last], said, Stance::Repeats, 20);
            assert_eq!(again, Ok(tale), "the same tale");
        }
        let held = world.holding(last, tale).expect("heard it");
        assert_eq!(held.roots.iter().collect::<Vec<_>>(), [liar]);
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
            let told = world.tell(liar, &[hearer], said, Stance::Vouches, 10);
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
        assert_eq!(held.roots.iter().collect::<Vec<_>>(), [two, three]);
        assert_eq!(held.denied_by.iter().collect::<Vec<_>>(), [one]);
        world
            .tell(two, &[hearer], said, Stance::Denies, 40)
            .expect("denied");
        assert!(world.conviction(hearer, tale) <= 0, "disbelieved");

        // The first one swears to it again: heard from others that changes nothing, and from
        // its own mouth it does. Nobody else says what its own word is.
        world
            .tell(one, &[three], said, Stance::Vouches, 50)
            .expect("told");
        world
            .tell(three, &[hearer], said, Stance::Repeats, 60)
            .expect("repeated");
        assert!(world.conviction(hearer, tale) <= 0);
        world
            .tell(hearer, &[one], said, Stance::Repeats, 70)
            .expect("repeated");
        let own = world.holding(one, tale).expect("holds it");
        assert!(own.roots.contains(one) && !own.denied_by.contains(one));
        world
            .tell(one, &[hearer], said, Stance::Vouches, 80)
            .expect("told");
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
            let tale = world.tell(teller, &[hearer], said, Stance::Vouches, 10);
            let tale = tale.expect("told");
            assert_eq!(world.conviction(hearer, tale), weight, "{teller}");
        }
        let unheard = world.tell(stranger, &[], murder(ann, bob), Stance::Vouches, 10);
        assert_eq!(world.conviction(hearer, unheard.expect("told")), 0);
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
            .tell(here[0], &here[1..], said, Stance::Vouches, 10)
            .expect("told");
        assert!(!world.is_true_in(rafdonia, tale), "one word is not enough");
        world
            .tell(here[1], &here[2..], said, Stance::Vouches, 20)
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
            (vec![hearer, teller], said, Stance::Vouches),
            (vec![village], said, Stance::Vouches),
            (vec![hearer], murder(village, bob), Stance::Vouches),
        ] {
            assert!(world.tell(teller, &hearers, said, stance, 10).is_err());
        }
        assert_eq!(world.tale_that(said), None, "nothing was told");
        assert!(world.tales_held_by(hearer).is_empty());
    }

    #[test]
    fn tales_are_saved_and_come_back() {
        let (mut world, who) = people(5);
        let &[ann, bob, one, two, hearer] = who.as_slice() else {
            panic!("five people");
        };
        let said = murder(ann, bob);
        let tale = world.tell(one, &[hearer], said, Stance::Vouches, 10);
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
            loaded.tell(one, &[two], said, Stance::Vouches, 30),
            Ok(tale),
            "the same tale is found again"
        );
    }
}
