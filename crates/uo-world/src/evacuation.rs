//! The people of the city leave a building that burns, and call out (RFC-0067, Emenda 6).
//!
//! It starts from the buildings whose air is bad, never from the people: only whoever is in one or
//! by it is looked at. Each runs out by the nearest way that is free, through doors as on any other
//! walk, stays away until the air is calm, and then goes back to what the hour asks
//! (`routines.rs`). A plain rule, with no mind behind it.
//!
//! They run whether or not a player looks on, by logged steps. Who fled and where to is planner
//! state: it is never saved. After a restart whoever is still in there runs again, and whoever
//! lives there and stands by it goes on waiting.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use uo_data::StepOutcome;
use uo_ecsr::{
    GameCommand, HEAT_WARNING_MILLI_C, SMOKE_WARNING_THRESHOLD, Structure, StructurePortal, Temper,
    WallPortalKind,
};
use uo_types::{Facet, Point3D, Serial, TileRect};

use crate::creatures::{ERRAND_PATH_NODES, mix, snapped};
use crate::doors;
use crate::routines::way;
use crate::state::ShardState;

/// How often the burning buildings are looked at, and who is by them: a second.
const LOOK_TICKS: u64 = 20;
/// How near a burning building is too near, in tiles from its walls.
const TOO_NEAR: u16 = 3;
/// How far from its walls whoever fled waits.
const WAITS_AT: u16 = TOO_NEAR + 2;
/// How far up and down what burns bars a way: what lies on the next storey does not.
const FLAME_HEIGHT: u8 = 10;
/// The places tried for one who runs, at most.
const PLACES: usize = 4;
/// How near what burns a way may pass, in tiles, from the best to the worst: clear of its heat,
/// beside it, and through it when there is no other.
const CLEARANCES: [Option<u16>; 3] = [Some(1), Some(0), None];
/// Ticks between two calls about one fire: three seconds.
const CALLS_EVERY: u64 = 60;

/// What is called out on the way.
const CALLS: [&str; 4] = [
    "Fogo! Fogo! Saiam da casa!",
    "Acordem! Tem fogo na casa!",
    "Fumaça! Todo mundo para fora!",
    "Socorro! A casa está pegando fogo!",
];

/// A building with a room of bad air, until the air is calm again.
#[derive(Debug)]
struct Blaze {
    facet: Facet,
    /// The tiles it takes up.
    footprint: TileRect,
    /// Z of its ground floor.
    ground: i8,
    /// Where one gets out of its ground floor.
    ways_out: Vec<Point3D>,
    /// From when somebody may call out about it again.
    next_call: u64,
}

impl Blaze {
    fn new(house: &Structure) -> Self {
        let ways_out = house.portals.iter();
        Self {
            facet: house.facet,
            footprint: house.root.footprint,
            ground: house.root.origin.z,
            ways_out: ways_out.filter_map(|it| way_out(house, it)).collect(),
            next_call: 0,
        }
    }

    /// The tiles within `by` of its walls, and its own.
    fn around(&self, by: u16) -> TileRect {
        let it = self.footprint;
        TileRect::new(
            it.min_x.saturating_sub(by),
            it.min_y.saturating_sub(by),
            it.max_x.saturating_add(by),
            it.max_y.saturating_add(by),
        )
    }

    /// Whether `at` is in it, or too near to it.
    fn threatens(&self, facet: Facet, at: Point3D) -> bool {
        facet == self.facet && self.around(TOO_NEAR).contains(at.x, at.y)
    }

    fn middle(&self) -> Point3D {
        let it = self.footprint;
        Point3D::new(
            it.min_x.midpoint(it.max_x),
            it.min_y.midpoint(it.max_y),
            self.ground,
        )
    }

    /// Every other tile round it where one waits.
    fn ring(&self) -> Vec<(u16, u16)> {
        let it = self.around(WAITS_AT);
        let across = (it.min_x..=it.max_x).step_by(2);
        let across = across.flat_map(|x| [(x, it.min_y), (x, it.max_y)]);
        let down = (it.min_y..=it.max_y).step_by(2);
        let down = down.flat_map(|y| [(it.min_x, y), (it.max_x, y)]);
        across.chain(down).collect()
    }
}

/// The tile of `portal`, if one walks out of the ground floor of `house` through it.
fn way_out(house: &Structure, portal: &StructurePortal) -> Option<Point3D> {
    let wall = house.walls.iter().find(|it| it.serial == portal.wall)?.wall;
    let walked = portal.portal.kind != WallPortalKind::Window;
    if !walked || portal.cells.len() != 1 || wall.level != 0 {
        return None;
    }
    let [from, to] = [wall.p0_q, wall.p1_q];
    let lasts = (to[0] - from[0]).abs().max((to[1] - from[1]).abs()).max(1);
    let along = i32::from(portal.portal.offset_q) + i32::from(portal.portal.width_q) / 2;
    let tile =
        |axis: usize| u16::try_from((from[axis] + (to[axis] - from[axis]) * along / lasts) / 4);
    Some(Point3D::new(
        tile(0).ok()?,
        tile(1).ok()?,
        house.root.origin.z,
    ))
}

/// Somebody who ran from a building.
#[derive(Debug, Default)]
struct Flight {
    /// The ways tried since it last stood still, which say what is tried next.
    tried: usize,
    /// Whether it called out on the way.
    called: bool,
    /// Whether it told of the fire once it was out.
    told: bool,
}

/// The buildings that burn and who ran from them: planner state, never saved.
#[derive(Debug, Default)]
pub(crate) struct Evacuation {
    /// By the serial of the building.
    blazes: BTreeMap<Serial, Blaze>,
    /// Everybody who fled, with the building it fled from.
    fled: BTreeMap<Serial, (Serial, Flight)>,
    /// Who waits for a way out.
    lost: VecDeque<Serial>,
    /// Whether the buildings were looked at since the shard started.
    looked: bool,
}

impl Evacuation {
    /// Whether `mobile` ran from a fire that is not over.
    pub(crate) fn has_fled(&self, mobile: Serial) -> bool {
        self.fled.contains_key(&mobile)
    }

    /// Whether `at` is in a building that burns, or by it.
    pub(crate) fn threatens(&self, facet: Facet, at: Point3D) -> bool {
        self.blazes.values().any(|it| it.threatens(facet, at))
    }
}

impl ShardState {
    /// Sends the people near a fire away from it, and those whose fire is over back to their day.
    pub(crate) async fn run_evacuation(&mut self) {
        // What burns as the shard starts is known before anybody is sent anywhere.
        let boot = !std::mem::replace(&mut self.evacuation.looked, true);
        let quiet = self.evacuation.blazes.is_empty() && self.evacuation.fled.is_empty();
        if quiet && !self.world.has_active_atmosphere() {
            return;
        }
        if boot || self.tick.is_multiple_of(LOOK_TICKS) {
            self.know_blazes(boot);
            self.go_back_to_the_day();
            self.alarm_the_near();
            self.call_out().await;
        }
        self.find_a_way_out();
    }

    /// Where those who run from a fire are now: they do so whoever looks on.
    pub(crate) fn on_the_run(&self) -> Vec<(Facet, Point3D)> {
        let fled = self.evacuation.fled.keys();
        fled.filter(|&&who| self.wander.steps_left(who).is_some())
            .filter_map(|&who| self.world.entity_placement(who))
            .collect()
    }

    /// Notes the buildings with a room of bad air, and forgets those whose air is calm. At `boot`
    /// any smoke or heat is bad: it may be what is left of a fire that people ran from.
    fn know_blazes(&mut self, boot: bool) {
        let burning = self.world.structures_with_active_atmosphere();
        let coming_down = |it: &Serial| self.is_coming_down(*it);
        let over: Vec<Serial> = (self.evacuation.blazes.keys())
            .filter(|it| burning.binary_search(it).is_err() && !coming_down(it))
            .copied()
            .collect();
        for building in over {
            self.evacuation.blazes.remove(&building);
        }
        for building in burning {
            if self.evacuation.blazes.contains_key(&building) {
                continue;
            }
            let Some(house) = self.world.structure(building) else {
                continue;
            };
            let bad = house.cells.iter().any(|it| {
                it.atmosphere.smoke >= SMOKE_WARNING_THRESHOLD
                    || it.atmosphere.heat_milli_c >= HEAT_WARNING_MILLI_C
            });
            if bad || boot {
                let blaze = Blaze::new(&house);
                self.evacuation.blazes.insert(building, blaze);
            }
        }
    }

    /// Whoever fled from a building that burns no more goes home, and `routines.rs` says what next
    /// to whoever has a day. Whoever is gone is forgotten.
    fn go_back_to_the_day(&mut self) {
        let Evacuation { blazes, fled, .. } = &mut self.evacuation;
        let mut free = Vec::new();
        fled.retain(|&who, (from, _)| {
            let runs = blazes.contains_key(from) && self.world.contains(who);
            if !runs {
                free.push(who);
            }
            runs
        });
        for who in free {
            self.send_home(who);
        }
    }

    /// Has `who` walk home, however long the way is. It is simply there if nobody sees it.
    fn send_home(&mut self, who: Serial) {
        let (Some((facet, at)), Some(creature)) =
            (self.world.entity_placement(who), self.world.creature(who))
        else {
            return;
        };
        let home = snapped(self.config.terrain.as_deref(), facet, creature.home);
        if self.evacuation.threatens(facet, home) {
            self.wander.keep_to(who, at, 1, self.tick);
            return;
        }
        let range = creature.range;
        self.wander.keep_to(who, home, range, self.tick);
        let there = at.chebyshev_distance(home) <= u16::from(range);
        if !there && !self.is_watched(facet, at) && !self.is_watched(facet, home) {
            let go = GameCommand::Teleport {
                mobile: who,
                facet,
                to: home,
            };
            let _ = self.apply_command(go);
        }
    }

    /// Whether `who` runs from a fire: a person the shard plays, who fights nobody and is under
    /// nobody's orders.
    fn runs_from_fire(&self, who: Serial) -> bool {
        let creature = self.world.creature(who);
        creature.is_some_and(|it| it.temper == Temper::Calm)
            && doors::opens_doors(&self.world, who)
            && self.world.combatant(who).is_none()
            && self.world.controlled_by(who).is_none()
    }

    /// Alarms whoever is in a burning building or by it, and has whoever is still there and got
    /// stuck, or whose way burns by now, look for another way. Whoever lives there and stands where
    /// one waits does that, though it never ran, or did before the shard started.
    fn alarm_the_near(&mut self) {
        let (mut alarmed, mut waiting) = (Vec::new(), Vec::new());
        for (&building, blaze) in &self.evacuation.blazes {
            // They keep within a tile of the place they ran to.
            let zone = blaze.around(WAITS_AT + 1);
            let reach = (zone.max_x - zone.min_x).max(zone.max_y - zone.min_y) / 2 + 1;
            let near = (self.world).mobiles_in_range(blaze.facet, blaze.middle(), reach);
            for who in near {
                let Some((facet, at)) = self.world.entity_placement(who) else {
                    continue;
                };
                if !zone.contains(at.x, at.y) || !self.runs_from_fire(who) {
                    continue;
                }
                let creature = self.world.creature(who);
                if blaze.threatens(facet, at) {
                    alarmed.push((who, building));
                } else if creature.is_some_and(|it| blaze.threatens(facet, it.home)) {
                    waiting.push((who, building, at));
                }
            }
        }
        for (who, building, at) in waiting {
            if !self.evacuation.has_fled(who) {
                self.routines.forget(who);
                let flight = (building, Flight::default());
                self.evacuation.fled.insert(who, flight);
                self.wander.keep_to(who, at, 1, self.tick);
            }
        }
        let flames = self.flames();
        for (who, building) in alarmed {
            if !self.evacuation.has_fled(who) {
                self.routines.forget(who);
                let flight = (building, Flight::default());
                self.evacuation.fled.insert(who, flight);
            } else if self.has_a_clear_way(who, &flames) {
                continue;
            }
            if !self.evacuation.lost.contains(&who) {
                self.evacuation.lost.push_back(who);
            }
        }
    }

    /// Whether `who` is on its way, and nothing burns on it.
    fn has_a_clear_way(&self, who: Serial, flames: &BTreeMap<Facet, BTreeSet<Flame>>) -> bool {
        let Some(steps) = self.wander.steps_left(who) else {
            return false;
        };
        let (Some((facet, mut at)), Some(terrain)) = (
            self.world.entity_placement(who),
            self.config.terrain.as_deref(),
        ) else {
            return false;
        };
        let Some(flames) = flames.get(&facet) else {
            return true;
        };
        steps.iter().all(|&step| {
            let landed = terrain.resolve_step(facet, at, step);
            let Ok(StepOutcome::Stepped { position, .. }) = landed else {
                return false;
            };
            at = position;
            !burns_near(flames, at, 0)
        })
    }

    /// [`Self::has_a_clear_way`] past all that burns now.
    #[cfg(test)]
    pub(crate) fn runs_clear(&self, who: Serial) -> bool {
        self.has_a_clear_way(who, &self.flames())
    }

    /// Where something burns.
    fn flames(&self) -> BTreeMap<Facet, BTreeSet<Flame>> {
        let mut flames: BTreeMap<_, BTreeSet<Flame>> = BTreeMap::new();
        for (facet, at, _) in self.world.burning_matter() {
            flames.entry(facet).or_default().insert((at.x, at.y, at.z));
        }
        flames
    }

    /// Looks for a way out for the next who needs one, one search a tick: to each place where it
    /// could wait, first with the most room from what burns.
    fn find_a_way_out(&mut self) {
        let Some(terrain) = self.config.terrain.clone() else {
            self.evacuation.lost.clear();
            return;
        };
        let Some(who) = self.evacuation.lost.pop_front() else {
            return;
        };
        let Some((building, flight)) = self.evacuation.fled.get(&who) else {
            return;
        };
        let (Some(blaze), Some((facet, from))) = (
            self.evacuation.blazes.get(building),
            self.world.entity_placement(who),
        ) else {
            return;
        };
        let places = self.places_to_wait(who, blaze, from);
        let tried = flight.tried;
        let Some(&to) = places.get(tried % places.len().max(1)) else {
            return;
        };
        let clearance = CLEARANCES[(tried / places.len()).min(CLEARANCES.len() - 1)];
        let flames = self.flames().remove(&facet).unwrap_or_default();
        let burns = |at: Point3D| clearance.is_some_and(|clear| burns_near(&flames, at, clear));
        let walker = (facet, Some(who));
        let nodes = ERRAND_PATH_NODES;
        let steps = doors::way_round_but(&self.world, &terrain, walker, (from, to), nodes, burns);
        let found = steps.filter(|steps| !steps.is_empty());
        let last = tried + 1 >= places.len() * CLEARANCES.len();
        if let Some((_, flight)) = self.evacuation.fled.get_mut(&who) {
            // Whoever finds none tries again from the start at the next look.
            flight.tried = if found.is_some() || last {
                0
            } else {
                tried + 1
            };
        }
        match found {
            Some(steps) => self.wander.run_to(who, to, steps, self.tick),
            None if !last => self.evacuation.lost.push_back(who),
            None => {}
        }
    }

    /// Where `who`, at `from`, could wait for `blaze` to be over: in the street, near each way out
    /// for one who is inside, the nearest way first.
    fn places_to_wait(&self, who: Serial, blaze: &Blaze, from: Point3D) -> Vec<Point3D> {
        let inside = blaze.footprint.contains(from.x, from.y) && !blaze.ways_out.is_empty();
        let mut ways = if inside {
            blaze.ways_out.clone()
        } else {
            vec![from]
        };
        ways.sort_by_key(|it| (it.chebyshev_distance(from), it.x, it.y));
        let ring = blaze.ring();
        // Not everybody on one tile.
        let nth = usize::try_from(mix(u64::from(who.raw())) % 3).unwrap_or(0);
        let mut places = Vec::new();
        for near in ways.into_iter().take(PLACES) {
            let mut ring = ring.clone();
            ring.sort_by_key(|&(x, y)| (near.x.abs_diff(x).max(near.y.abs_diff(y)), x, y));
            let mut free = ring
                .into_iter()
                .filter_map(|(x, y)| self.waits_at(blaze, x, y));
            let first = free.next();
            let place = free.nth(nth).or(first);
            places.extend(place.filter(|it| !places.contains(it)));
        }
        places
    }

    /// The place on the tile `(x, y)` where one may wait for `blaze` to be over: outdoors, at the
    /// height of its ground floor, and by no other fire.
    fn waits_at(&self, blaze: &Blaze, x: u16, y: u16) -> Option<Point3D> {
        let terrain = self.config.terrain.as_deref()?;
        let z = terrain.rest_z(blaze.facet, x, y, blaze.ground).ok()??;
        let at = Point3D::new(x, y, z);
        let level = z.abs_diff(blaze.ground) < FLAME_HEIGHT;
        let free = level
            && !self.evacuation.threatens(blaze.facet, at)
            && self.room_of(blaze.facet, at).is_none()
            && !doors::bars(&self.world, blaze.facet, at, false);
        free.then_some(at)
    }

    /// Has one of those who fled from each building call out, if it is time: once on its way, and
    /// once from the street, where the fire is.
    async fn call_out(&mut self) {
        let mut calls = Vec::new();
        for (&who, (building, flight)) in &mut self.evacuation.fled {
            let (Some(blaze), Some((facet, at))) = (
                self.evacuation.blazes.get_mut(building),
                self.world.entity_placement(who),
            ) else {
                continue;
            };
            if blaze.next_call > self.tick {
                continue;
            }
            let line = if blaze.threatens(facet, at) {
                let nth = usize::try_from(mix(u64::from(who.raw()) ^ self.tick)).unwrap_or(0);
                let new = !std::mem::replace(&mut flight.called, true);
                new.then(|| CALLS[nth % CALLS.len()].to_string())
            } else {
                let new = !std::mem::replace(&mut flight.told, true);
                new.then(|| format!("Tem fogo {}!", way(at, blaze.middle())))
            };
            if let Some(line) = line {
                blaze.next_call = self.tick + CALLS_EVERY;
                calls.push((who, line));
            }
        }
        for (who, line) in calls {
            self.say_aloud(who, &line).await;
        }
    }
}

/// A tile on which something burns, and its Z.
type Flame = (u16, u16, i8);

/// Whether one of `flames` is within `clear` tiles of `at`, on its storey.
fn burns_near(flames: &BTreeSet<Flame>, at: Point3D, clear: u16) -> bool {
    flames.iter().any(|&(x, y, z)| {
        x.abs_diff(at.x).max(y.abs_diff(at.y)) <= clear && z.abs_diff(at.z) < FLAME_HEIGHT
    })
}
