//! `Grapple` (RFC-0041 §3): one mobile holds another where it stands.
//!
//! A hold is the exclusive pair `(held, GrappledBy, grappler)`, so it is saved, logged and
//! replayed like any other relationship. Whoever is held turns but takes no step. The hold ends
//! as soon as either of the two leaves its tile, falls, mounts, or leaves the world
//! ([`EcsrWorld::end_holds_of`]), or when the grappler lets go. Its price in stamina is the
//! shard's to time (`uo-world`'s `grapple.rs`).

use super::*;
use crate::components::Temper;

/// Stamina a `Grapple` costs as it takes hold.
pub const GRAPPLE_STAMINA: u16 = 15;
/// Stamina each second of holding an equal costs; holding someone weaker costs less.
pub const HOLD_STAMINA: u16 = 8;

impl EcsrWorld {
    /// Who holds `mobile`, if anyone.
    #[must_use]
    pub fn grappled_by(&self, mobile: Serial) -> Option<Serial> {
        let id = self.lookup_id(mobile).ok()?;
        let grappler = self.world.entity_from_id(id).target(GrappledBy::id(), 0)?;
        self.serial_of(grappler.id())
    }

    /// Whom `mobile` holds, if anyone.
    #[must_use]
    pub fn grappling(&self, mobile: Serial) -> Option<Serial> {
        let mut holds = self.holds().into_iter();
        holds.find_map(|(held, by)| (by == mobile).then_some(held))
    }

    /// Every hold, as who is held and by whom, by the held one's serial. Costs what the number
    /// of holds does, which is almost always none.
    #[must_use]
    pub fn holds(&self) -> Vec<(Serial, Serial)> {
        let mut out = Vec::new();
        self.queries
            .grappled
            .each_entity(|_, serial| out.push(serial.0));
        out.sort_unstable();
        out.into_iter()
            .filter_map(|held| Some((held, self.grappled_by(held)?)))
            .collect()
    }

    /// How much of its strength `mobile` brings to a test of bodies: strength by body scale.
    pub(super) fn bodily_power(&self, mobile: Serial) -> Result<u32, EcsrError> {
        let strength = self
            .stats_of(mobile)?
            .map_or(super::physical_verbs::DEFAULT_STRENGTH, |s| s.str_val);
        Ok(u32::from(strength) * u32::from(self.body_scale(mobile).pct()) / 100)
    }

    /// `actor` takes hold of `target`, which stops where it is, and tires. Callers with terrain
    /// data should verify line of sight first.
    ///
    /// # Errors
    /// Rejects if `actor` cannot act, rides, is held, holds someone already or lacks the
    /// stamina, or if `target` is not another living mobile in its reach, on foot, held by nobody,
    /// that somebody could harm and no stronger than `actor`, body scale counted.
    pub fn grapple(&mut self, actor: Serial, target: Serial) -> Result<(), EcsrError> {
        self.require_acting_mobile(actor)?;
        if actor == target {
            return Err(EcsrError::SelfTarget(actor));
        }
        let id = self.require_mobile(target)?;
        let refuse = |why: &str| Err(EcsrError::InvalidFact(format!("{target} {why}")));
        if self.dead(target).is_some() {
            return Err(EcsrError::Dead(target));
        }
        if self.permadead(target).is_some() || self.downed(target).is_some() {
            return refuse("is down already");
        }
        for side in [actor, target] {
            if let Some(mount) = self.mount_of(side) {
                return Err(EcsrError::AlreadyMounted(mount));
            }
            if self.grappled_by(side).is_some() || self.grappling(side).is_some() {
                return Err(EcsrError::Grappled(side));
            }
        }
        if self.ridden_by(target).is_some() {
            return refuse("is being ridden");
        }
        let (me, foe) = (self.mobile_snapshot(actor)?, self.mobile_snapshot(target)?);
        let guard = self.creature(target).map(|c| c.temper) == Some(Temper::Guard);
        if guard || foe.notoriety == Notoriety::Invulnerable {
            return Err(EcsrError::Invulnerable(target));
        }
        let reach = u16::try_from(self.body_scale(actor).melee_reach()).unwrap_or(1);
        if me.facet != foe.facet || me.pos.chebyshev_distance(foe.pos) > reach {
            return Err(EcsrError::OutOfReach {
                attacker: actor,
                defender: target,
            });
        }
        if self.bodily_power(actor)? < self.bodily_power(target)? {
            return refuse("is too strong to hold");
        }
        self.require_stamina(actor, GRAPPLE_STAMINA)?;
        let grappler = self.lookup_id(actor)?;
        self.relate(target, id, RelationKind::GrappledBy, grappler);
        self.tire(actor, GRAPPLE_STAMINA)?;
        Ok(())
    }

    /// `actor` lets go of whom it holds.
    ///
    /// # Errors
    /// [`EcsrError::InvalidFact`] when `actor` holds nobody.
    pub fn let_go(&mut self, actor: Serial) -> Result<(), EcsrError> {
        self.require_mobile(actor)?;
        if self.grappling(actor).is_none() {
            return Err(EcsrError::InvalidFact(format!("{actor} holds nobody")));
        }
        self.end_holds_of(actor);
        Ok(())
    }

    /// Stamina the next second costs `grappler`, who holds `held`: [`HOLD_STAMINA`] by the share
    /// of its power the held one can set against it, and never nothing.
    #[must_use]
    pub fn hold_cost(&self, grappler: Serial, held: Serial) -> u16 {
        let power = self.bodily_power(grappler).unwrap_or(0).max(1);
        let against = self.bodily_power(held).unwrap_or(0).min(power);
        let cost = (u32::from(HOLD_STAMINA) * against).div_ceil(power);
        u16::try_from(cost).unwrap_or(HOLD_STAMINA).max(1)
    }

    /// Ends the hold `mobile` is in, on either side of it.
    pub(super) fn end_holds_of(&mut self, mobile: Serial) {
        for (held, by) in self.holds() {
            if (held == mobile || by == mobile)
                && let Ok(id) = self.lookup_id(held)
            {
                self.unrelate_all(held, id, RelationKind::GrappledBy);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const AT: Point3D = Point3D::new(100, 100, 0);

    /// Two people of the same strength, side by side.
    fn pair() -> (EcsrWorld, Serial, Serial) {
        let mut world = EcsrWorld::new();
        let mut person = |name: &str, x| {
            let at = Point3D::new(x, 100, 0);
            let who = world.spawn_mobile(name, Some("Human"), Facet::Felucca, at, None);
            let who = who.expect("a person");
            world.set_actor_strength(who, 50);
            who
        };
        let (ann, bob) = (person("Ann", 100), person("Bob", 101));
        (world, ann, bob)
    }

    fn stamina(world: &EcsrWorld, who: Serial) -> u16 {
        world.vitals_of(who).expect("vitals").stam
    }

    #[test]
    fn whoever_is_held_turns_but_takes_no_step_until_let_go() {
        let (mut world, ann, bob) = pair();
        let before = stamina(&world, ann);
        world.grapple(ann, bob).expect("she takes hold");
        assert_eq!(world.grappled_by(bob), Some(ann));
        assert_eq!(world.grappling(ann), Some(bob));
        assert_eq!(world.holds(), [(bob, ann)]);
        assert_eq!(stamina(&world, ann), before - GRAPPLE_STAMINA);
        assert!(world.mobile_snapshot(bob).expect("bob").held);
        assert!(!world.mobile_snapshot(ann).expect("ann").held);

        let turned = world.move_mobile(bob, Direction::East, false);
        assert_eq!(turned.map(|b| b.pos.x), Ok(101), "he turns");
        let step = world.move_mobile(bob, Direction::East, false);
        assert_eq!(step, Err(EcsrError::Grappled(bob)));
        let leap = world.validate_leap(bob, Point3D::new(103, 100, 0));
        assert_eq!(leap, Err(EcsrError::Grappled(bob)));

        world.let_go(ann).expect("she lets go");
        assert_eq!(world.holds(), []);
        assert!(world.let_go(ann).is_err(), "she holds nobody now");
        let step = world.move_mobile(bob, Direction::East, false);
        assert_eq!(step.map(|b| b.pos.x), Ok(102));
    }

    #[test]
    fn a_hold_ends_when_either_leaves_its_tile_falls_or_goes() {
        type End = fn(&mut EcsrWorld, Serial) -> Result<(), EcsrError>;
        let ends: [(&str, End); 5] = [
            ("moved", |world, who| {
                world.set_mobile_position(who, Facet::Felucca, Point3D::new(100, 101, 0))
            }),
            ("to another facet", |world, who| {
                let at = world.mobile_snapshot(who)?.pos;
                world.set_mobile_position(who, Facet::Trammel, at)
            }),
            ("killed", |world, who| world.kill(who).map(|_| ())),
            ("gone", |world, who| world.leave_world(who)),
            ("knocked out", |world, who| {
                world.knock_out(who, None, 5, 50).map(|_| ())
            }),
        ];
        for (why, end) in ends {
            for held in [false, true] {
                let (mut world, ann, bob) = pair();
                world.grapple(ann, bob).expect("she takes hold");
                end(&mut world, if held { bob } else { ann }).expect(why);
                assert_eq!(world.holds(), [], "{why}, held: {held}");
            }
        }
        let (mut world, ann, bob) = pair();
        world.grapple(ann, bob).expect("she takes hold");
        world
            .set_mobile_position(ann, Facet::Felucca, AT)
            .expect("where she stands");
        assert_eq!(world.holds(), [(bob, ann)], "staying put changes nothing");
    }

    #[test]
    fn nobody_holds_the_stronger_the_far_the_held_or_the_harmless() {
        let (mut world, ann, bob) = pair();
        world.set_actor_strength(bob, 51);
        assert!(world.grapple(ann, bob).is_err(), "he is stronger");
        world.set_actor_strength(bob, 50);
        world.set_body_scale(bob, 110).expect("a bigger body");
        assert!(world.grapple(ann, bob).is_err(), "he is bigger");
        world.set_body_scale(bob, 100).expect("his own body");
        assert!(world.grapple(ann, ann).is_err(), "herself");
        let cid = world.spawn_mobile("Cid", Some("Human"), Facet::Felucca, AT, None);
        let cid = cid.expect("Cid");
        world.set_actor_strength(cid, 50);
        world
            .set_mobile_position(bob, Facet::Felucca, Point3D::new(102, 100, 0))
            .expect("a step away");
        assert!(world.grapple(ann, bob).is_err(), "out of reach");
        world.grapple(ann, cid).expect("she takes hold of Cid");
        assert!(world.grapple(cid, ann).is_err(), "he is held");
        world
            .set_mobile_position(bob, Facet::Felucca, Point3D::new(101, 100, 0))
            .expect("back");
        assert!(world.grapple(bob, cid).is_err(), "held already");
        assert!(world.grapple(bob, ann).is_err(), "she has her hands full");
        assert!(world.grapple(ann, bob).is_err(), "one at a time");
        world.let_go(ann).expect("she lets go");
        let spent = stamina(&world, ann) - GRAPPLE_STAMINA + 1;
        world.tire(ann, spent).expect("she tires");
        assert!(world.grapple(ann, bob).is_err(), "out of breath");
    }

    #[test]
    fn a_weaker_captive_costs_less_to_hold() {
        let (mut world, ann, bob) = pair();
        assert_eq!(world.hold_cost(ann, bob), HOLD_STAMINA);
        world.set_actor_strength(bob, 25);
        assert_eq!(world.hold_cost(ann, bob), HOLD_STAMINA / 2);
        world.set_actor_strength(bob, 1);
        assert_eq!(world.hold_cost(ann, bob), 1);
    }

    #[test]
    fn a_hold_survives_a_save_and_a_guard_is_never_held() {
        let (mut world, ann, bob) = pair();
        world.grapple(ann, bob).expect("she takes hold");
        let saved = world.snapshot();
        let restored = EcsrWorld::from_snapshot(&saved).expect("restored");
        assert_eq!(restored.holds(), [(bob, ann)]);
        assert_eq!(restored.query_view(), world.query_view());

        world.let_go(ann).expect("she lets go");
        let guard = world.spawn_mobile("a guard", Some("Human"), Facet::Felucca, AT, None);
        let guard = guard.expect("a guard");
        let post = Creature {
            home: AT,
            range: 0,
            temper: Temper::Guard,
            damage: None,
        };
        world.set_creature(guard, post).expect("a post");
        world.set_actor_strength(guard, 1);
        assert_eq!(
            world.grapple(ann, guard),
            Err(EcsrError::Invulnerable(guard))
        );
    }
}
