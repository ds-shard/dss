//! How a creature moves in a fight (RFC-0051 §5): after its foe, around what stands between
//! them, beside the others that are on it already, and away when it loses its nerve.
//!
//! Like the rest of combat this only decides. It asks which of the eight steps the body can take
//! (`CommandRules::open_ways`' question, with where each lands), so no step it wants is refused,
//! and hands back a [`Step`] that the shard applies as a logged `Move`. What it remembers is
//! planner state: never saved.
//!
//! A step straight towards the foe is tried first and costs no search. Only where no step brings
//! it nearer does a creature search a way (A*), [`CHASE_SEARCHES`] of all of them a tick.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use uo_data::ClientData;
use uo_ecsr::{EcsrWorld, MobileSnapshot, Temper};
use uo_types::{Direction, Facet, Point3D, Serial};

use crate::combat::toward;
use crate::creatures::{STEP_PERIOD, Step, mix};
use crate::doors::{bars, can_step, opens_doors, way_round};
use crate::fight_numbers::*;
use crate::threat::threat_of;

/// Salt that keeps these rolls apart from the other planners'.
const FOOTWORK_SALT: u64 = 0xF007_0000_0000_0001;
/// Two mobiles this far apart in height are on different floors.
const FLOOR_HEIGHT: i32 = 16;

/// Bodies that never lose their nerve: the undead and the demons.
const FEARLESS: [u16; 9] = [
    0x0003, 0x0009, 0x0018, 0x001A, 0x0032, 0x0038, 0x0039, 0x0099, 0x009A,
];

/// What one fighting creature remembers of its feet.
#[derive(Debug, Default)]
struct Feet {
    /// When it steps next.
    next: u64,
    /// The way it found around something, and where it leads.
    way: VecDeque<Direction>,
    leads_to: Point3D,
    /// When it may search again, and how many searches found nothing.
    search_from: u64,
    lost: u8,
    /// Turns it waited for others to make room.
    waited: u8,
    /// Until when it runs away, and whether it does because it cannot reach its foe.
    runs_until: Option<u64>,
    hopeless: bool,
}

impl Feet {
    /// Takes the first step of `way`, which leads to `foe`, and keeps the rest. With somebody on
    /// that tile it keeps it all for later.
    fn set_out(
        &mut self,
        ground: &mut Ground<'_>,
        me: &MobileSnapshot,
        foe: Point3D,
        way: VecDeque<Direction>,
        ways: &[(Direction, Point3D)],
    ) -> Option<Step> {
        self.way = way;
        self.leads_to = foe;
        let &first = self.way.front()?;
        let taken = ground.taken(me, me.pos, 1);
        let &way = ways.iter().find(|&&(way, lands)| {
            way == first && !taken.iter().any(|&(spot, _)| same_spot(spot, lands))
        })?;
        self.way.pop_front();
        Some(ground.take(me, way, true))
    }
}

/// The feet of every creature that fights.
#[derive(Debug, Default)]
pub(crate) struct Footwork {
    feet: BTreeMap<Serial, Feet>,
    /// Until when each creature that weighed running keeps its nerve.
    nerve: BTreeMap<Serial, u64>,
}

/// The ground a fight is on this tick.
pub(crate) struct Ground<'a> {
    pub world: &'a EcsrWorld,
    pub terrain: Option<&'a ClientData>,
    pub tick: u64,
    /// Path searches left this tick.
    pub searches: usize,
    /// The tiles steps of this tick lead to, taken as if whoever steps there already stood on
    /// them: the steps are applied only once all of them are decided.
    claimed: Vec<(Facet, Point3D)>,
}

impl<'a> Ground<'a> {
    pub(crate) const fn new(
        world: &'a EcsrWorld,
        terrain: Option<&'a ClientData>,
        tick: u64,
    ) -> Self {
        Self {
            world,
            terrain,
            tick,
            searches: CHASE_SEARCHES,
            claimed: Vec::new(),
        }
    }

    /// Where each step `me` can take lands.
    fn ways(&self, me: &MobileSnapshot) -> Vec<(Direction, Point3D)> {
        let mut ways = self.ways_from(me.facet, me.pos);
        ways.retain(|&(way, _)| can_step(self.world, me.serial, way));
        ways
    }

    /// Where each step from `at` lands, for a body nothing holds back.
    fn ways_from(&self, facet: Facet, at: Point3D) -> Vec<(Direction, Point3D)> {
        let (width, height) = facet.dimensions();
        let landed = match self.terrain {
            Some(terrain) => terrain.steps_from(facet, at).unwrap_or_default(),
            None => Direction::ALL.map(|way| Some(at.stepped(way, width, height))),
        };
        let ways = Direction::ALL.into_iter().zip(landed);
        ways.filter_map(|(way, lands)| Some((way, lands.filter(|&lands| lands != at)?)))
            .collect()
    }

    /// The shortest walk of `me` to a free tile from which it reaches `foe`, round those that
    /// stand about it, never further from the foe than a tile more than now. A small search of
    /// its own: a crowd is a few tiles across.
    fn round(
        &self,
        me: &MobileSnapshot,
        foe: Point3D,
        reach: u16,
        free: impl Fn(Point3D) -> bool,
    ) -> Option<VecDeque<Direction>> {
        let furthest = me.pos.chebyshev_distance(foe) + 1;
        let mut seen = BTreeSet::from([(me.pos.x, me.pos.y)]);
        // Each tile looked at, with the step onto it and the place of the tile it came from.
        let mut tiles: Vec<(Point3D, Option<(Direction, usize)>)> = vec![(me.pos, None)];
        let mut looked = 0;
        let opens = opens_doors(self.world, me.serial);
        while looked < tiles.len().min(CROWD_TILES) {
            let ways = if looked == 0 {
                self.ways(me)
            } else {
                self.ways_from(me.facet, tiles[looked].0)
            };
            for (way, lands) in ways {
                let far = lands.chebyshev_distance(foe);
                if far > furthest || !free(lands) || !seen.insert((lands.x, lands.y)) {
                    continue;
                }
                if bars(self.world, me.facet, lands, opens) {
                    continue;
                }
                tiles.push((lands, Some((way, looked))));
                if (1..=reach).contains(&far) {
                    let mut walk = VecDeque::new();
                    let mut at = tiles.len() - 1;
                    while let (_, Some((way, from))) = tiles[at] {
                        walk.push_front(way);
                        at = from;
                    }
                    return Some(walk);
                }
            }
            looked += 1;
        }
        None
    }

    /// The tiles within `range` of `at` that others than `me` stand on, on their feet, and
    /// whether each of them fights somebody.
    fn taken(&self, me: &MobileSnapshot, at: Point3D, range: u16) -> Vec<(Point3D, bool)> {
        self.world
            .mobiles_in_range(me.facet, at, range)
            .into_iter()
            .filter(|&other| {
                other != me.serial
                    && self.world.dead(other).is_none()
                    && self.world.downed(other).is_none()
            })
            .filter_map(|other| {
                let pos = self.world.mobile_snapshot(other).ok()?.pos;
                Some((pos, self.world.combatant(other).is_some()))
            })
            .chain(self.claimed.iter().filter_map(|&(facet, spot)| {
                (facet == me.facet && spot.chebyshev_distance(at) <= range).then_some((spot, true))
            }))
            .collect()
    }

    /// The step `me` takes to `lands`, which nobody else steps onto this tick.
    fn take(&mut self, me: &MobileSnapshot, way: (Direction, Point3D), running: bool) -> Step {
        let (direction, lands) = way;
        self.claimed.push((me.facet, lands));
        Step {
            mobile: me.serial,
            direction,
            running,
        }
    }
}

/// Whether two places are the same tile of the same floor.
fn same_spot(a: Point3D, b: Point3D) -> bool {
    (a.x, a.y) == (b.x, b.y) && (i32::from(a.z) - i32::from(b.z)).abs() < FLOOR_HEIGHT
}

/// How far apart two tiles are, squared: finer than the steps between them, so that a creature
/// rounds a foe rather than stop at its corner.
fn apart(a: Point3D, b: Point3D) -> u32 {
    let (dx, dy) = (u32::from(a.x.abs_diff(b.x)), u32::from(a.y.abs_diff(b.y)));
    dx * dx + dy * dy
}

impl Footwork {
    /// Keeps only what matters of whoever still fights, as `fighting` tells.
    pub(crate) fn retain(&mut self, tick: u64, fighting: impl Fn(&Serial) -> bool) {
        self.feet.retain(|serial, _| fighting(serial));
        self.nerve.retain(|_, &mut until| tick < until);
    }

    /// `creature` noticed somebody at `tick`. Returns the tick it acts on.
    pub(crate) fn notice(&mut self, creature: Serial, tick: u64) -> u64 {
        let [least, most] = REACTION;
        let roll = mix(u64::from(creature.raw()) ^ mix(tick ^ FOOTWORK_SALT));
        let acts = tick + least + roll % (most - least + 1);
        self.feet.entry(creature).or_default().next = acts;
        acts
    }

    /// Whether `creature`, hurt as it is, runs from `foe` at `tick`: a wild one that is no guard
    /// may when it is nearly down and its foe is more of a threat than itself. It weighs that
    /// once every [`NERVE`]. `hurt` is whether it is nearly down.
    pub(crate) fn runs(
        &mut self,
        content: &crate::Content,
        world: &EcsrWorld,
        creature: Serial,
        foe: Serial,
        hurt: bool,
        tick: u64,
    ) -> bool {
        let feet = self.feet.entry(creature).or_default();
        if let Some(until) = feet.runs_until {
            if tick < until {
                return true;
            }
            feet.runs_until = None;
        }
        if !hurt || self.nerve.contains_key(&creature) {
            return false;
        }
        let guard = |c: uo_ecsr::Creature| c.temper == Temper::Guard;
        if world.creature(creature).is_none_or(guard) || world.controlled_by(creature).is_some() {
            return false;
        }
        self.nerve.insert(creature, tick + NERVE);
        let fearless = world
            .mobile_snapshot(creature)
            .is_ok_and(|snapshot| FEARLESS.contains(&snapshot.body));
        let roll = mix(u64::from(creature.raw()) ^ mix(tick ^ FOOTWORK_SALT)) % 100;
        if fearless
            || roll >= ROUT_ODDS
            || threat_of(content, world, foe) <= threat_of(content, world, creature)
        {
            return false;
        }
        feet.runs_until = Some(tick + ROUT_TICKS);
        true
    }

    /// Whether `creature` is running away at `tick`.
    pub(crate) fn is_running(&self, creature: Serial, tick: u64) -> bool {
        let runs_until = self.feet.get(&creature).and_then(|feet| feet.runs_until);
        runs_until.is_some_and(|until| tick < until)
    }

    /// Whether `creature` may step at `tick`: asked before anything is read for its step.
    pub(crate) fn is_due(&self, creature: Serial, tick: u64) -> bool {
        self.feet
            .get(&creature)
            .is_none_or(|feet| tick >= feet.next)
    }

    /// Whether `creature`, whose foe is out of its reach, found no way to it.
    pub(crate) fn is_hopeless(&self, creature: Serial) -> bool {
        self.feet.get(&creature).is_some_and(|feet| feet.hopeless)
    }

    /// `creature` has its foe in reach.
    pub(crate) fn arrived(&mut self, creature: Serial) {
        if let Some(feet) = self.feet.get_mut(&creature) {
            feet.hopeless = false;
            feet.way.clear();
        }
    }

    /// The step of `me` away from `foe`. One with nowhere to run stands and fights.
    pub(crate) fn away(
        &mut self,
        ground: &mut Ground<'_>,
        me: &MobileSnapshot,
        foe: Point3D,
    ) -> Option<Step> {
        let feet = self.feet.entry(me.serial).or_default();
        if ground.tick < feet.next {
            return None;
        }
        let taken = ground.taken(me, me.pos, 1);
        let away = ground
            .ways(me)
            .into_iter()
            .filter(|&(_, lands)| !taken.iter().any(|&(spot, _)| same_spot(spot, lands)))
            .max_by_key(|&(way, lands)| (apart(lands, foe), std::cmp::Reverse(way as u8)))
            .filter(|&(_, lands)| apart(lands, foe) > apart(me.pos, foe));
        let Some(way) = away else {
            feet.runs_until = None;
            return None;
        };
        feet.next = ground.tick + CHASE_PERIOD;
        feet.way.clear();
        Some(ground.take(me, way, true))
    }

    /// The step of `me` towards `foe`, which is out of its reach: straight at it where it can,
    /// round whoever is in the way, and by a way it searches where neither brings it nearer.
    pub(crate) fn after(
        &mut self,
        ground: &mut Ground<'_>,
        me: &MobileSnapshot,
        foe: Point3D,
        reach: u16,
    ) -> Option<Step> {
        let feet = self.feet.entry(me.serial).or_default();
        let tick = ground.tick;
        if tick < feet.next {
            return None;
        }
        feet.next = tick + CHASE_PERIOD;
        // Somebody holds it: it can only turn.
        if me.held {
            return toward(me.pos, foe).map(|direction| Step {
                mobile: me.serial,
                direction,
                running: true,
            });
        }
        let ways = ground.ways(me);
        let mut taken = ground.taken(me, me.pos, 1);
        if feet.waited >= PATIENCE {
            // Whoever is only standing there makes no room: it squeezes past. It still waits
            // behind those that fight, as in a tunnel, and never steps onto its foe.
            taken.retain(|&(spot, fights)| fights || same_spot(spot, foe));
        }
        let free = |lands: Point3D| !taken.iter().any(|&(spot, _)| same_spot(spot, lands));
        let stale = feet.leads_to.chebyshev_distance(foe) > STALE_WAY;
        if stale && tick >= feet.search_from {
            feet.way.clear();
        }
        if let Some(&next) = feet.way.front() {
            match ways.iter().find(|&&(way, _)| way == next) {
                Some(&way) if free(way.1) => {
                    feet.way.pop_front();
                    feet.waited = 0;
                    return Some(ground.take(me, way, true));
                }
                Some(_) => {}
                None => feet.way.clear(),
            }
        }
        // Whoever is as near one way as another goes its own.
        let own = mix(u64::from(me.serial.raw())) % 8;
        let here = apart(me.pos, foe);
        let by_nearest = |&(way, lands): &(Direction, Point3D)| {
            (apart(lands, foe), (u64::from(way as u8) + own) % 8)
        };
        let straight = ways
            .iter()
            .filter(|&&(_, lands)| free(lands) && apart(lands, foe) < here)
            .min_by_key(|&way| by_nearest(way));
        if feet.way.is_empty()
            && let Some(&way) = straight
        {
            feet.lost = 0;
            feet.waited = 0;
            return Some(ground.take(me, way, true));
        }
        let crowded =
            !feet.way.is_empty() || ways.iter().any(|&(_, lands)| apart(lands, foe) < here);
        if crowded {
            // Others stand where it would go: it goes round them to a tile of its own beside
            // its foe, or waits where it is while there is none.
            feet.waited = feet.waited.saturating_add(1);
            let about = me.pos.chebyshev_distance(foe) + 1;
            let mut taken = ground.taken(me, foe, about);
            if feet.waited > PATIENCE {
                taken.retain(|&(spot, fights)| fights || same_spot(spot, foe));
            }
            let free = |lands| !taken.iter().any(|&(spot, _)| same_spot(spot, lands));
            let Some(way) = ground.round(me, foe, reach, free) else {
                feet.way.clear();
                feet.next = tick + WAIT_PERIOD;
                return None;
            };
            return feet.set_out(ground, me, foe, way, &ways);
        }
        // The ground stops it. With none loaded nothing does.
        let terrain = ground.terrain?;
        if tick < feet.search_from || ground.searches == 0 {
            feet.next = tick + 1;
            return None;
        }
        ground.searches -= 1;
        feet.search_from = tick + SEARCH_PERIOD;
        let ends = (me.pos, foe);
        let walker = (me.facet, Some(me.serial));
        let found = way_round(ground.world, terrain, walker, ends, CHASE_PATH_NODES);
        let Some(way) = found.filter(|way| !way.is_empty()) else {
            feet.lost += 1;
            if feet.lost < SEARCHES {
                return None;
            }
            feet.hopeless = true;
            feet.runs_until = Some(tick + ROUT_TICKS);
            return None;
        };
        feet.lost = 0;
        feet.set_out(ground, me, foe, way.into(), &ways)
    }

    /// The step of `me`, in reach of `foe` but on the tile of somebody else, to one of its own
    /// from which it still reaches. It walks there.
    pub(crate) fn aside(
        &mut self,
        ground: &mut Ground<'_>,
        me: &MobileSnapshot,
        foe: Point3D,
        reach: u16,
    ) -> Option<Step> {
        let feet = self.feet.entry(me.serial).or_default();
        if ground.tick < feet.next || me.held {
            return None;
        }
        // It looks around once a step, not every tick it waits to strike.
        feet.next = ground.tick + STEP_PERIOD;
        let taken = ground.taken(me, me.pos, 1);
        if !taken.iter().any(|&(spot, _)| same_spot(spot, me.pos)) {
            return None;
        }
        let own = mix(u64::from(me.serial.raw())) % 8;
        let way = ground
            .ways(me)
            .into_iter()
            .filter(|&(_, lands)| {
                let far = lands.chebyshev_distance(foe);
                (1..=reach).contains(&far) && !taken.iter().any(|&(spot, _)| same_spot(spot, lands))
            })
            .min_by_key(|&(way, _)| (u64::from(way as u8) + own) % 8)?;
        Some(ground.take(me, way, false))
    }
}
