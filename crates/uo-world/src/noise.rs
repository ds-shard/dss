//! What a step sounds like, and which creatures go and see (RFC-0041 §2).
//!
//! A step is heard further the faster its maker goes, the more it carries and the bigger it is;
//! what stands between it and an ear muffles it. An aggressive creature that hears somebody it
//! does not see walks to where the sound came from, and attacks whom it finds as it would any
//! other (RFC-0020 §5). Like the other reflexes this only marks the wander planner, whose steps
//! are logged commands. Every number here is provisional.

use std::cell::LazyCell;

use uo_data::ClientData;
use uo_ecsr::{BodyScale, Creature, EcsrWorld, Temper};
use uo_types::{Facet, Point3D, Serial};

use crate::creatures::AGGRO_RANGE;
use crate::spatial::SpatialQuery;
use crate::state::ShardState;
use crate::weight;

/// The furthest any step is heard, in tiles.
const LOUDEST: u16 = 16;
/// The tiles a full load adds to a step; a lighter one adds its share.
const LOAD_TILES: u32 = 4;
/// What something in the way leaves of a sound, per mille: a heap that shuts an opening, or
/// whatever it is where no plan tells ([`EcsrWorld::sound_round`]).
const MUFFLED: u32 = 500;
/// How far past its home range a creature goes after a sound, in tiles.
const LEASH: u16 = 16;

/// How somebody moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gait {
    Sneak,
    Walk,
    Run,
}

impl Gait {
    /// The tiles a bare step of a body of the usual size is heard from.
    const fn tiles(self) -> u32 {
        match self {
            Self::Sneak => 0,
            Self::Walk => 4,
            Self::Run => 10,
        }
    }
}

/// A sound made at one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NoiseImpulse {
    pub(crate) facet: Facet,
    pub(crate) at: Point3D,
    /// How far it is heard with nothing in the way, in tiles.
    pub(crate) reach: u16,
}

/// How far a step is heard with nothing in the way, in tiles: `carried` stones out of the `most`
/// its maker can carry. Whoever sneaks makes no sound, whatever they carry.
pub(crate) fn step_reach(gait: Gait, carried: u32, most: u32, scale: BodyScale) -> u16 {
    if gait == Gait::Sneak {
        return 0;
    }
    let load = LOAD_TILES * carried.min(most) / most.max(1);
    let reach = (gait.tiles() + load) * u32::from(scale.pct()) / 100;
    u16::try_from(reach).map_or(LOUDEST, |reach| reach.min(LOUDEST))
}

/// The creatures `noise` sends to see what made it, by ascending serial: aggressive ones with
/// nobody to fight, not too far from home. Where something stands in the way, the sound goes round
/// by the floor's openings, and each leaves less of its reach. One that sees `maker` within
/// [`AGGRO_RANGE`] is after it already.
pub(crate) fn hearers(
    world: &EcsrWorld,
    terrain: Option<&ClientData>,
    noise: NoiseImpulse,
    maker: Serial,
) -> Vec<Serial> {
    let NoiseImpulse { facet, at, reach } = noise;
    if reach == 0 {
        return Vec::new();
    }
    let heaps = LazyCell::new(|| world.barriers(facet));
    // How far it is heard towards `ear`, unless nothing stands between them.
    let muffled = |ear: Point3D| {
        let structure_sound = world.sound_between(facet, at, ear);
        let barred = world.barred_between(facet, ear, at);
        let seen = |terrain: &ClientData| terrain.mobiles_see(facet, ear, at).unwrap_or(false);
        if !barred && terrain.is_none_or(seen) {
            return structure_sound
                .filter(|&left| left < 1_000)
                .map(|left| u32::from(reach) * u32::from(left) / 1_000);
        }
        let left = match structure_sound {
            Some(left) => u32::from(left),
            None => world
                .sound_round(facet, (at, ear), &heaps, MUFFLED)
                .unwrap_or(MUFFLED),
        };
        Some(u32::from(reach) * left / 1_000)
    };
    let hears = |serial: Serial| {
        let Some(creature) = world.creature(serial) else {
            return false;
        };
        let idle = creature.temper == Temper::Aggressive
            && world.combatant(serial).is_none()
            && world.controlled_by(serial).is_none();
        if !idle || !within_leash(&creature, at) {
            return false;
        }
        let Ok(ear) = world.mobile_snapshot(serial).map(|ear| ear.pos) else {
            return false;
        };
        let far = ear.chebyshev_distance(at);
        match muffled(ear) {
            None => far > AGGRO_RANGE,
            Some(reach) => u32::from(far) <= reach,
        }
    };
    let mut hearers = world.mobiles_in_range(facet, at, reach);
    hearers.retain(|&serial| serial != maker && hears(serial));
    hearers.sort_unstable();
    hearers
}

/// Whether `at` is near enough to `creature`'s home for it to go and see.
fn within_leash(creature: &Creature, at: Point3D) -> bool {
    creature.home.chebyshev_distance(at) <= u16::from(creature.range) + LEASH
}

impl ShardState {
    /// `player` took a step, `running` or not: whoever hears it goes to see on the next tick.
    /// Nobody hears a ghost.
    pub(crate) fn step_is_heard(&mut self, player: Serial, running: bool) {
        let world = &self.world;
        let Ok(snapshot) = world.mobile_snapshot(player) else {
            return;
        };
        if world.dead(player).is_some() {
            return;
        }
        let sneaks = world.hidden(player).is_some_and(|h| h.stealth_steps > 0);
        let gait = match (sneaks, running) {
            (true, _) => Gait::Sneak,
            (false, false) => Gait::Walk,
            (false, true) => Gait::Run,
        };
        let strength = world.stats_of(player).ok().flatten();
        let most = strength.map_or(0, |stats| weight::weight_max(stats.str_val));
        let carried = weight::carried(world, player).weight;
        let noise = NoiseImpulse {
            facet: snapshot.facet,
            at: snapshot.pos,
            reach: step_reach(gait, carried, most, world.body_scale(player)),
        };
        self.is_heard(noise, player);
    }

    /// `maker` made `noise`: whoever hears it goes to see on the next tick.
    pub(crate) fn is_heard(&mut self, noise: NoiseImpulse, maker: Serial) {
        for creature in hearers(&self.world, self.config.terrain.as_deref(), noise, maker) {
            self.wander.hear(creature, noise.at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_is_louder_the_faster_heavier_and_bigger_its_maker() {
        let reach = |gait, carried, scale| step_reach(gait, carried, 200, BodyScale(scale));
        assert_eq!(reach(Gait::Walk, 14, 100), 4);
        assert_eq!(reach(Gait::Run, 14, 100), 10);
        assert_eq!(reach(Gait::Run, 100, 100), 12, "half a load");
        assert_eq!(reach(Gait::Run, 200, 100), 14, "a full one");
        assert_eq!(reach(Gait::Run, 900, 100), 14, "no more than full");
        assert_eq!(reach(Gait::Run, 14, 50), 5, "a small body");
        assert_eq!(reach(Gait::Walk, 14, 200), 8, "a giant");
        assert_eq!(reach(Gait::Run, 200, 250), LOUDEST);
        assert_eq!(reach(Gait::Sneak, 200, 250), 0);
        assert_eq!(step_reach(Gait::Walk, 14, 0, BodyScale(100)), 4);
    }
}
