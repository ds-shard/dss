//! What an account keeps of its explorers dead for good (RFC-0033 §6.3): their epitaphs and the
//! species they knew.

use std::collections::BTreeSet;

use super::*;
use crate::components::Epitaph;

impl EcsrWorld {
    /// Every epitaph of `account`'s explorers, in the order they were written.
    #[must_use]
    pub fn epitaphs_of(&self, account: u64) -> Vec<(Serial, Epitaph)> {
        let mut out = Vec::new();
        self.queries.epitaphs.each(|(serial, epitaph)| {
            if epitaph.account == account {
                out.push((serial.0, epitaph.clone()));
            }
        });
        out.sort_by_key(|(serial, epitaph)| (epitaph.died_tick, *serial));
        out
    }

    /// The species `mobile` knows, by prefab name: those it killed and, when an account plays
    /// it, those any character of the account killed, its explorers dead for good included.
    #[must_use]
    pub fn species_known_to(&self, mobile: Serial) -> Vec<String> {
        let mut knowers = vec![mobile];
        if let Some(PlayerCharacter { account, .. }) = self.player_character(mobile) {
            let characters = self.characters_of(account);
            knowers.extend(characters.into_iter().map(|(_, character)| character));
            let fallen = self.epitaphs_of(account);
            knowers.extend(fallen.into_iter().map(|(epitaph, _)| epitaph));
        }
        let known: BTreeSet<String> = knowers
            .into_iter()
            .flat_map(|knower| self.species_killed_by(knower))
            .collect();
        known.into_iter().collect()
    }

    /// The species `knower`, a mobile or an epitaph, has a kill of. A kill counted before first
    /// kills were recorded is one all the same.
    fn species_killed_by(&self, knower: Serial) -> BTreeSet<String> {
        let Ok(id) = self.lookup_id(knower) else {
            return BTreeSet::new();
        };
        let firsts = self.species_targets(id, RelationKind::FirstKill);
        let counts = self.species_kill_counts(knower).unwrap_or_default();
        let firsts = firsts.into_iter().map(|(name, _)| name);
        firsts
            .chain(counts.into_iter().map(|(name, _)| name))
            .collect()
    }

    /// Writes the epitaph of `mobile`, killed at tick `now` by `cause`, when an account plays it:
    /// a guest and a creature leave none. Only a wild creature is named as the killer: a person
    /// is the law's business, and so is a person's pet, whose name its master chose.
    pub(super) fn write_epitaph(
        &mut self,
        mobile: Serial,
        now: u64,
        cause: Option<Serial>,
    ) -> Result<(), EcsrError> {
        let Some(character) = self.player_character(mobile) else {
            return Ok(());
        };
        let fallen = self.mobile_snapshot(mobile)?;
        let progress = self.explorer_progress(mobile)?;
        let killer = cause.filter(|&killer| {
            self.creature(killer).is_some() && self.controlled_by(killer).is_none()
        });
        let epitaph = Epitaph {
            account: character.account,
            name: fallen.name,
            level: progress.level,
            cycles_entered: progress.cycles_entered,
            died_tick: now,
            facet: fallen.facet,
            at: fallen.pos,
            killer: killer.and_then(|killer| self.entity_name(killer)),
        };
        let known = self.species_killed_by(mobile);
        let serial = self.serials.alloc_social()?;
        let id = self.spawn_social_entity(serial, None);
        self.set_component(serial, id, SnapshotComponent::Epitaph(epitaph));
        for species in known {
            let species = self.require_species(&species)?;
            self.relate(serial, id, RelationKind::FirstKill, species);
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::components::{Creature, ExplorerProgress, Temper};
    use crate::world::KnockoutOutcome;

    const AT: Point3D = Point3D::new(100, 100, 0);

    fn world() -> EcsrWorld {
        let mut world = EcsrWorld::new();
        for species in ["Goblin", "Ghoul", "Gnome"] {
            world.define_item_type(species, &[]).expect("a species");
        }
        world.set_fact_recording(true);
        world
    }

    fn explorer(world: &mut EcsrWorld, account: u64, slot: u8, name: &str) -> Serial {
        let explorer = world
            .spawn_character(account, slot, name, Facet::Trammel, AT)
            .expect("a character");
        world.enlist_explorer(explorer).expect("an explorer");
        explorer
    }

    /// Fells `mobile` for good at tick 90, struck by `killer`.
    fn fell(world: &mut EcsrWorld, mobile: Serial, killer: Option<Serial>) {
        for tick in 0..90 {
            let out = world.knock_out(mobile, killer, tick, tick);
            match out.expect("a fall") {
                KnockoutOutcome::Downed { .. } => {
                    world.revive_downed(mobile, mobile, tick).expect("it wakes");
                }
                KnockoutOutcome::Permadead => return,
            }
        }
    }

    #[test]
    fn an_account_remembers_whoever_died_for_good_and_what_they_knew() {
        let mut world = world();
        let before = world.snapshot();
        let ann = explorer(&mut world, 7, 0, "Ann");
        let bob = explorer(&mut world, 8, 0, "Bob");
        let ghoul = world
            .spawn_mobile("a ghoul", None, Facet::Trammel, AT, Some(0x99))
            .expect("a ghoul");
        let wild = Creature {
            home: AT,
            range: 4,
            temper: Temper::Aggressive,
            damage: None,
        };
        world.set_creature(ghoul, wild).expect("a creature");
        world.record_first_kill(ann, "Goblin", 5).expect("a kill");
        world.count_species_kill(ann, "Ghoul").expect("an old kill");
        world.record_first_kill(bob, "Gnome", 1).expect("a kill");
        assert_eq!(world.epitaphs_of(7), []);

        fell(&mut world, ann, Some(ghoul));
        let epitaphs = world.epitaphs_of(7);
        let [(_, epitaph)] = &epitaphs[..] else {
            panic!("one epitaph, not {epitaphs:?}");
        };
        assert_eq!(
            *epitaph,
            Epitaph {
                account: 7,
                name: "Ann".to_string(),
                level: 2,
                cycles_entered: 0,
                died_tick: 3,
                facet: Facet::Trammel,
                at: AT,
                killer: Some("a ghoul".to_string()),
            }
        );

        // Her player frees the slot and plays another, who knows what she did and has nothing.
        world.delete_character(ann).expect("deleted");
        let eve = explorer(&mut world, 7, 0, "Eve");
        assert_eq!(world.species_known_to(eve), ["Ghoul", "Goblin"]);
        assert_eq!(world.first_kills(eve), Ok(Vec::new()));
        assert_eq!(world.explorer_progress(eve), Ok(ExplorerProgress::NEW));
        assert_eq!(world.species_known_to(bob), ["Gnome"], "another account");
        assert_eq!(world.epitaphs_of(7), epitaphs, "it outlives her");

        // Whoever Bob and Cid die by the hand of, or by whose pet, their epitaphs say no name.
        fell(&mut world, bob, Some(eve));
        let cid = explorer(&mut world, 8, 1, "Cid");
        world.tame(ghoul, eve).expect("a pet");
        world.rename_pet(eve, ghoul, "Ann").expect("a name");
        fell(&mut world, cid, Some(ghoul));
        let killers: Vec<_> = world
            .epitaphs_of(8)
            .into_iter()
            .map(|e| e.1.killer)
            .collect();
        assert_eq!(killers, [None, None]);

        let restored = EcsrWorld::from_snapshot(&world.snapshot()).expect("restore");
        assert_eq!(restored.epitaphs_of(7), epitaphs);
        assert_eq!(restored.species_known_to(eve), ["Ghoul", "Goblin"]);
        let mut replayed = EcsrWorld::from_snapshot(&before).expect("restore");
        for fact in world.drain_facts() {
            replayed.apply_fact(&fact).expect("apply");
        }
        assert_eq!(replayed.snapshot(), world.snapshot());
        assert_eq!(replayed.species_known_to(eve), ["Ghoul", "Goblin"]);
    }

    #[test]
    fn a_guest_leaves_no_epitaph() {
        let mut world = world();
        let guest = world
            .spawn_mobile("Guest", Some("Human"), Facet::Trammel, AT, None)
            .expect("a guest");
        world.enlist_explorer(guest).expect("an explorer");
        fell(&mut world, guest, None);
        assert!(world.permadead(guest).is_some());
        assert_eq!(world.epitaphs_of(0), []);
    }

    #[test]
    fn experience_raises_the_level_and_the_soul_power_with_it() {
        let mut world = world();
        let ann = explorer(&mut world, 7, 0, "Ann");
        let at = |world: &EcsrWorld| {
            let now = world.explorer_progress(ann).expect("progress");
            (now.level, now.xp, now.soul_power, now.soul_power_max)
        };
        assert_eq!(world.award_xp(ann, 4), Ok(4));
        assert_eq!(at(&world), (1, 4, 15, 15));
        assert_eq!(world.award_xp(ann, 1), Ok(5));
        assert_eq!(at(&world), (2, 5, 20, 20));
        assert_eq!(world.award_xp(ann, 25), Ok(30), "two levels at once");
        assert_eq!(at(&world), (4, 30, 30, 30));
        assert_eq!(world.award_xp(ann, u32::MAX), Ok(u32::MAX));
        assert_eq!(at(&world).0, u8::MAX);
    }

    #[test]
    fn a_run_of_cycles_ends_with_a_fall() {
        let entered = |cycles_entered, fell_in_cycle| {
            let progress = ExplorerProgress {
                cycles_entered,
                fell_in_cycle,
                ..ExplorerProgress::NEW
            };
            progress.cycles_unfallen()
        };
        assert_eq!(entered(3, 0), 3, "never fell");
        assert_eq!(entered(3, 3), 0, "fell in this one, or since");
        assert_eq!(entered(5, 3), 2);
        let mut world = world();
        let ann = explorer(&mut world, 7, 0, "Ann");
        let id = world.lookup_id(ann).expect("Ann");
        let progress = ExplorerProgress {
            cycles_entered: 4,
            ..ExplorerProgress::NEW
        };
        world.set_component(ann, id, SnapshotComponent::ExplorerProgress(progress));
        world.knock_out(ann, None, 0, 0).expect("a fall");
        let now = world.explorer_progress(ann).expect("progress");
        assert_eq!((now.fell_in_cycle, now.cycles_unfallen()), (4, 0));
    }
}
