//! Creatures the shard plays by itself (RFC-0019): spawn rules that keep their numbers up, and
//! wandering that walks each creature around its home with the A* of `uo-data`.
//!
//! Nothing here touches the world directly. The spawner and the wander planner only *decide*:
//! they hand back [`GameCommand`]s (`SpawnCreature`, `Move`) that the shard applies through
//! `ShardState::apply_command`, so every creature that appears and every step it takes is in
//! the op-log like a player's, and the command replay re-runs it (RFC-0008 invariant 2).
//!
//! The planner's own state (where each creature is walking to, how long it rests) is not world
//! state: it is never saved or logged, and a restart simply starts every creature resting. It
//! is still deterministic for a given world and tick, because its only randomness is a hash of
//! the creature's serial and the tick.
//!
//! The spawner leaves the Labyrinth's floors alone: their creatures rise with each cycle, and
//! their dead stay dead until the next (RFC-0043 §5, `floor1.rs`, `floor2.rs`).
//!
//! Reflexes (RFC-0020) are the first wake-ups of RFC-0018 §2: when a player and a timid
//! creature come within [`FLEE_RANGE`] of each other, the shard marks the creature in the
//! planner's wake queue ([`Wander::startle`]); the next tick the planner serves the wake by
//! running the creature away. Nothing polls for players: a wake only comes from a move or an
//! entry the shard already handles.

use std::collections::{BTreeMap, VecDeque};

use crate::doors::way_round;
use crate::state::ShardState;
use crate::{floor1, npcs, pets};
use uo_data::ClientData;
use uo_ecsr::{
    CombatCmd, Creature, CreatureCmd, CreatureStats, EcsrWorld, GameCommand, MobileSnapshot,
    RuleKey, Temper,
};
use uo_net::SessionId;
use uo_types::{Direction, Facet, Point3D, Serial};

/// A spawn rule: keep `count` creatures of one kind wandering within `range` tiles of `home`. On
/// the Labyrinth's floors they rise `count` strong with each cycle instead, and none comes
/// back before the next (RFC-0043 §5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatureSpawn {
    /// Name shown when one is clicked (`"a rabbit"`). Text only: no rule reads it.
    pub name: String,
    /// The species, by the key every rule knows it by (`"rabbit"`, RFC-0053). Two rules may share
    /// one, unless they share their home too.
    pub key: RuleKey,
    /// Body graphic (`0x00CD` is a rabbit).
    pub body: u16,
    /// Body hue (`0` keeps the body's own colours).
    pub hue: u16,
    /// How the creatures react to a player coming near (RFC-0020).
    pub temper: Temper,
    /// Facet of the home tile.
    pub facet: Facet,
    /// Tile the creatures wander around. With terrain, Z is snapped to the highest standable
    /// surface of each tile a creature appears on.
    pub home: Point3D,
    /// How far from `home` they appear and wander, in tiles (Chebyshev).
    pub range: u8,
    /// How many the rule keeps alive.
    pub count: u16,
    /// What the corpse of one of its creatures holds, rolled when it dies (RFC-0023 §8).
    pub loot: Vec<crate::Loot>,
    /// What each one is made of: hits, attributes, damage and skills (RFC-0023 §11). `None`
    /// keeps a mobile's defaults (100 hits, attributes of 50, fists, no skills).
    pub stats: Option<CreatureStats>,
    /// The poison level its blows carry (0 lesser to 4 lethal, RFC-0029 §6): half the blows
    /// that land poison the one struck. `None` for a creature whose blows carry no poison.
    pub poison: Option<u8>,
}

/// A creature moves only while a player is within this many tiles of it: a few tiles past the
/// view range, so one that walks into view is already moving, and the rest of the world costs
/// no path searches and no op-log rows.
pub(crate) const WAKE_RANGE: u16 = crate::DEFAULT_AOI_RANGE + 6;
/// How often the spawner tops the rules up, in ticks (10 s at 20 Hz). It also runs on the
/// first tick after boot.
pub(crate) const SPAWN_PERIOD: u64 = 200;
/// Ticks between two steps of a walking creature: 400 ms a tile, a player's walking pace.
pub(crate) const STEP_PERIOD: u64 = 8;
/// From how far, in tiles, an errand is a long one.
const LONG_WAY: u16 = 12;
/// Most paths searched in one tick, so a crowd waking up together cannot stall the loop.
pub(crate) const MAX_SEARCHES_PER_TICK: usize = 4;
/// Node budget of one wander path search (about 1 ms on Felucca); a goal further than that
/// is given up and the creature rests instead.
pub(crate) const WANDER_PATH_NODES: usize = 256;
/// Node budget of the path of one who goes somewhere on purpose (`routines.rs`), which is a few
/// times a day: across the plaza and round what stands on it.
pub(crate) const ERRAND_PATH_NODES: usize = 2_048;
/// Node budget of the check that a new creature's tile can be walked to from its home.
const SPAWN_PATH_NODES: usize = 1_024;
/// Tiles tried for one of those: most are walked to at once, and a cycle's births must not stall
/// the tick.
const SPAWN_TRIES: usize = 6;
/// Tiles drawn for one a creature can stand on, where it rises and where it wanders to: rock and
/// water fill half of some chambers.
const TILE_DRAWS: u64 = 16;
/// A goal no further than this is taken before any other: past it a search seldom gets round the
/// walls between.
const NEAR_GOAL: u16 = 32;
/// Most creatures spawned in one tick, each with one path check: a boot or a large refill is
/// spread over the next ticks instead of holding up player commands.
pub(crate) const MAX_SPAWNS_PER_TICK: usize = 8;
/// A timid creature runs from a player who comes this close, in tiles (Chebyshev).
pub(crate) const FLEE_RANGE: u16 = 4;
/// An aggressive creature attacks a living player who comes this close, in tiles (Chebyshev).
/// Inside [`crate::combat::CHASE_RANGE`], so the creature chases what it picks.
pub(crate) const AGGRO_RANGE: u16 = 8;
/// How far a fleeing creature aims to get from where it was startled, in tiles. It may run
/// this far past its home range; once it has rested it wanders back.
const FLEE_DISTANCE: i32 = 6;
/// Ticks between two steps of a running creature: 200 ms a tile, a player's running pace.
pub(crate) const RUN_PERIOD: u64 = 4;
/// A creature rests between `REST_MIN` and `REST_MIN + REST_SPAN - 1` ticks between walks.
const REST_MIN: u64 = 20;
const REST_SPAN: u64 = 80;
/// Ticks before a creature that went to see what made a sound heeds another: one second.
pub(crate) const LISTEN_PERIOD: u64 = 20;

/// What one creature is doing, as far as the planner is concerned.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Plan {
    /// Resting until the tick `until`, then it picks a new place to walk to.
    Resting { until: u64 },
    /// Walking (or running, when fleeing): the steps still to take, and the tick of the next
    /// one.
    Walking {
        steps: VecDeque<Direction>,
        next: u64,
        running: bool,
    },
}

/// One step the planner wants taken this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Step {
    /// The creature that steps.
    pub mobile: Serial,
    /// Where it steps to.
    pub direction: Direction,
    /// Whether it runs (it is fleeing).
    pub running: bool,
}

/// The wander planner: one [`Plan`] per creature it has seen, and the wake queues of the
/// creatures startled (RFC-0020) or that heard something (RFC-0041 §2) since it last ran. A
/// queue holds one entry per creature, the newest player that startled it or the newest sound,
/// so it never grows past the number of creatures.
#[derive(Debug, Default)]
pub(crate) struct Wander {
    plans: BTreeMap<Serial, Plan>,
    startled: BTreeMap<Serial, Serial>,
    heard: BTreeMap<Serial, Point3D>,
    /// The tick from which each creature that went after a sound heeds another.
    listens: BTreeMap<Serial, u64>,
    /// Where those who spend a part of the day elsewhere keep to, and how far they wander from
    /// there, in place of their home (`routines.rs`).
    kept: BTreeMap<Serial, (Point3D, u8)>,
}

/// Where each of `players` in the game stands.
pub(crate) fn places_of(
    world: &EcsrWorld,
    players: &BTreeMap<Serial, SessionId>,
) -> Vec<(Facet, Point3D)> {
    let players = players.keys();
    players
        .filter_map(|&player| world.entity_placement(player))
        .collect()
}

/// Whether a creature at `pos` is played: one of the players at `places` ([`places_of`]) is
/// within [`WAKE_RANGE`] of it. It is asked of every creature each tick, and players are few: to
/// ask the spatial index took most of a tick of a shard whose creatures sleep.
pub(crate) fn is_awake(places: &[(Facet, Point3D)], facet: Facet, pos: Point3D) -> bool {
    places
        .iter()
        .any(|&(there, at)| there == facet && at.chebyshev_distance(pos) <= WAKE_RANGE)
}

impl Wander {
    /// The steps due at `tick`, one per creature at most, by ascending serial.
    ///
    /// `awake` says whether a creature is near enough to a player to be worth moving; a
    /// creature nobody can see keeps its plan and waits. Resting creatures whose rest is over
    /// pick a goal within their range and search a path to it, at most
    /// [`MAX_SEARCHES_PER_TICK`] of them per tick (the others try again next tick).
    ///
    /// Startled creatures are served first, sharing that search budget: one still within
    /// [`FLEE_RANGE`] of the player that startled it runs to the tile around it furthest from
    /// that player. A wake the budget leaves unserved waits for the next tick; a stale one
    /// (the player went away or is gone) is dropped. Then come those that heard something: each
    /// walks to where the sound came from.
    pub(crate) fn due_steps(
        &mut self,
        world: &EcsrWorld,
        terrain: Option<&ClientData>,
        tick: u64,
        awake: impl Fn(Facet, Point3D) -> bool,
    ) -> Vec<Step> {
        // A tamed creature goes where its master sends it (RFC-0032): the pet planner moves it.
        let creatures: Vec<_> = world
            .creatures()
            .into_iter()
            .filter(|(serial, _)| world.controlled_by(*serial).is_none())
            .collect();
        let alive = |serial: &Serial| creatures.binary_search_by_key(serial, |(s, _)| *s).is_ok();
        self.plans.retain(|serial, _| alive(serial));
        self.startled.retain(|serial, _| alive(serial));
        self.heard.retain(|serial, _| alive(serial));
        self.kept.retain(|serial, _| alive(serial));
        self.listens
            .retain(|serial, from| alive(serial) && tick < *from);
        let mut searches = 0;
        self.serve_wakes(world, &creatures, terrain, tick, &mut searches);
        self.go_and_see(world, terrain, tick, &mut searches);
        let mut due = Vec::new();
        for (serial, creature) in creatures {
            // Most sleep, and where one is costs far less to ask than all it is.
            let placed = world.entity_placement(serial);
            if !placed.is_some_and(|(facet, at)| awake(facet, at)) {
                continue;
            }
            let Ok(snapshot) = world.mobile_snapshot(serial) else {
                continue;
            };
            if world.combatant(serial).is_some() {
                // Fighting (RFC-0023): the combat planner moves it. Once the fight is over it
                // rests, then picks a new goal near home.
                self.plans.insert(
                    serial,
                    Plan::Resting {
                        until: tick + rest(serial, tick),
                    },
                );
                continue;
            }
            let plan = self.plans.entry(serial).or_insert_with(|| Plan::Resting {
                until: tick + rest(serial, tick),
            });
            if let Plan::Resting { until } = *plan {
                if tick < until || searches >= MAX_SEARCHES_PER_TICK {
                    continue;
                }
                let kept = self.kept.get(&serial).copied();
                // A long errand is all the searching of its tick.
                let far =
                    kept.is_some_and(|(to, _)| to.chebyshev_distance(snapshot.pos) > LONG_WAY);
                searches += if far { MAX_SEARCHES_PER_TICK } else { 1 };
                let around = kept.unwrap_or((creature.home, creature.range));
                let goal = wander_goal(
                    serial,
                    tick,
                    (around, snapshot.pos),
                    snapshot.facet,
                    terrain,
                );
                let way = (snapshot.pos, goal);
                let walker = (snapshot.facet, Some(serial));
                let steps = match (kept, terrain) {
                    (Some(_), Some(data)) => way_round(world, data, walker, way, ERRAND_PATH_NODES),
                    _ => walk(world, terrain, walker, way),
                };
                *plan = match steps {
                    Some(steps) if !steps.is_empty() => Plan::Walking {
                        steps: steps.into(),
                        next: tick,
                        running: false,
                    },
                    _ => Plan::Resting {
                        until: tick + rest(serial, tick),
                    },
                };
            }
            if let Plan::Walking {
                steps,
                next,
                running,
            } = plan
                && tick >= *next
            {
                match steps.pop_front() {
                    Some(direction) => {
                        *next = tick + if *running { RUN_PERIOD } else { STEP_PERIOD };
                        due.push(Step {
                            mobile: serial,
                            direction,
                            running: *running,
                        });
                    }
                    None => {
                        *plan = Plan::Resting {
                            until: tick + rest(serial, tick),
                        };
                    }
                }
            }
        }
        due
    }

    /// Serves the queued wakes by ascending serial, before any ordinary wander search, so a
    /// startled creature never waits behind creatures that are only wandering. Each path
    /// search counts against `searches`: a wake still queued when the budget runs out waits
    /// for the next tick. A stale wake (the player went away, logged out or is gone) is
    /// dropped; so is one none of whose flight goals the budget left could reach.
    fn serve_wakes(
        &mut self,
        world: &EcsrWorld,
        creatures: &[(Serial, Creature)],
        terrain: Option<&ClientData>,
        tick: u64,
        searches: &mut usize,
    ) {
        while *searches < MAX_SEARCHES_PER_TICK {
            let Some((serial, threat)) = self.startled.pop_first() else {
                break;
            };
            let Ok(index) = creatures.binary_search_by_key(&serial, |(s, _)| *s) else {
                continue;
            };
            let Ok(snapshot) = world.mobile_snapshot(serial) else {
                continue;
            };
            let Some(from) = threat_near(world, threat, snapshot.facet, snapshot.pos) else {
                continue;
            };
            let goals = flee_goals(
                &creatures[index].1,
                snapshot.facet,
                snapshot.pos,
                from,
                terrain,
            );
            for goal in goals {
                if *searches == MAX_SEARCHES_PER_TICK {
                    break;
                }
                *searches += 1;
                let walker = (snapshot.facet, Some(serial));
                let flight = walk(world, terrain, walker, (snapshot.pos, goal))
                    .filter(|steps| !steps.is_empty());
                if let Some(steps) = flight {
                    self.plans.insert(
                        serial,
                        Plan::Walking {
                            steps: steps.into(),
                            next: tick,
                            running: true,
                        },
                    );
                    break;
                }
            }
        }
    }

    /// Sends whoever heard something to where it came from, by ascending serial, one path search
    /// each out of `searches`. One that went after another sound less than [`LISTEN_PERIOD`]
    /// ago waits; one that has somebody to fight by now, is running away or finds no way there
    /// forgets it.
    fn go_and_see(
        &mut self,
        world: &EcsrWorld,
        terrain: Option<&ClientData>,
        tick: u64,
        searches: &mut usize,
    ) {
        let ready = self.heard.keys().copied();
        let ready: Vec<Serial> = ready
            .filter(|serial| !self.listens.contains_key(serial))
            .collect();
        for serial in ready {
            if *searches == MAX_SEARCHES_PER_TICK {
                break;
            }
            let Some(at) = self.heard.remove(&serial) else {
                continue;
            };
            let Ok(snapshot) = world.mobile_snapshot(serial) else {
                continue;
            };
            // One already walking keeps its pace.
            let next = match self.plans.get(&serial) {
                Some(Plan::Walking { running: true, .. }) => continue,
                Some(Plan::Walking { next, .. }) => tick.max(*next),
                _ => tick,
            };
            if world.combatant(serial).is_some() {
                continue;
            }
            *searches += 1;
            self.listens.insert(serial, tick + LISTEN_PERIOD);
            let walker = (snapshot.facet, Some(serial));
            let way = walk(world, terrain, walker, (snapshot.pos, at));
            if let Some(steps) = way.filter(|steps| !steps.is_empty()) {
                let plan = Plan::Walking {
                    steps: steps.into(),
                    next,
                    running: false,
                };
                self.plans.insert(serial, plan);
            }
        }
    }

    /// The world refused a step of `mobile` (terrain changed, or it is no longer there): it
    /// gives up its walk and rests.
    pub(crate) fn refused(&mut self, mobile: Serial, tick: u64) {
        self.plans.insert(
            mobile,
            Plan::Resting {
                until: tick + rest(mobile, tick),
            },
        );
    }

    /// A player (`threat`) came within [`FLEE_RANGE`] of `creature`: queue a wake for the
    /// next tick. A creature already running away keeps running; a newer threat replaces an
    /// older one that is not served yet.
    pub(crate) fn startle(&mut self, creature: Serial, threat: Serial) {
        if !matches!(
            self.plans.get(&creature),
            Some(Plan::Walking { running: true, .. })
        ) {
            self.startled.insert(creature, threat);
        }
    }

    /// `creature` heard something at `at`: it goes to see on the next tick. A newer sound
    /// replaces an older one that is not served yet.
    pub(crate) fn hear(&mut self, creature: Serial, at: Point3D) {
        self.heard.insert(creature, at);
    }

    /// Has `mobile` keep within `range` tiles of `at` from `tick` on, in place of its home. It sets
    /// out at once.
    pub(crate) fn keep_to(&mut self, mobile: Serial, at: Point3D, range: u8, tick: u64) {
        self.kept.insert(mobile, (at, range));
        self.plans.insert(mobile, Plan::Resting { until: tick });
    }

    /// Has `mobile` run along `steps` to `at` from `tick` on, and keep near it.
    pub(crate) fn run_to(&mut self, mobile: Serial, at: Point3D, steps: Vec<Direction>, tick: u64) {
        self.kept.insert(mobile, (at, 1));
        let steps = steps.into();
        // One already walking keeps its pace.
        let next = match self.plans.get(&mobile) {
            Some(Plan::Walking { next, .. }) => tick.max(*next),
            _ => tick,
        };
        let plan = Plan::Walking {
            steps,
            next,
            running: true,
        };
        self.plans.insert(mobile, plan);
    }

    /// Has `mobile` keep to its home again.
    pub(crate) fn let_go(&mut self, mobile: Serial, tick: u64) {
        self.kept.remove(&mobile);
        self.refused(mobile, tick);
    }

    /// The steps `mobile` has yet to take, if it is walking somewhere.
    pub(crate) fn steps_left(&self, mobile: Serial) -> Option<&VecDeque<Direction>> {
        match self.plans.get(&mobile) {
            Some(Plan::Walking { steps, .. }) if !steps.is_empty() => Some(steps),
            _ => None,
        }
    }

    /// Whether `mobile` is walking somewhere now.
    #[cfg(test)]
    pub(crate) fn is_walking(&self, mobile: Serial) -> bool {
        matches!(self.plans.get(&mobile), Some(Plan::Walking { .. }))
    }

    /// Whether `mobile` heard something it has not gone after yet.
    #[cfg(test)]
    pub(crate) fn has_heard(&self, mobile: Serial) -> bool {
        self.heard.contains_key(&mobile)
    }

    /// Whether `mobile` is running away now.
    #[cfg(test)]
    pub(crate) fn is_fleeing(&self, mobile: Serial) -> bool {
        matches!(
            self.plans.get(&mobile),
            Some(Plan::Walking { running: true, .. })
        )
    }
}

/// The timid creatures startled because `mover` moved or appeared, each with the player that
/// startled it: when `mover` is a player, every timid creature within [`FLEE_RANGE`]; when it
/// is a timid creature, itself and the nearest player in that range. `is_player` tells players
/// from the other mobiles.
pub(crate) fn startled_by(
    world: &EcsrWorld,
    mover: Serial,
    is_player: impl Fn(Serial) -> bool,
) -> Vec<(Serial, Serial)> {
    let Ok(snapshot) = world.mobile_snapshot(mover) else {
        return Vec::new();
    };
    let timid = |serial: Serial| {
        world
            .creature(serial)
            .is_some_and(|creature| creature.temper == Temper::Timid)
            && world.controlled_by(serial).is_none()
    };
    let near = world
        .mobiles_in_range(snapshot.facet, snapshot.pos, FLEE_RANGE)
        .into_iter()
        .filter(|&other| other != mover);
    if is_player(mover) {
        near.filter(|&other| timid(other))
            .map(|creature| (creature, mover))
            .collect()
    } else if timid(mover) {
        near.filter(|&other| is_player(other))
            .filter_map(|player| {
                let pos = world.mobile_snapshot(player).ok()?.pos;
                Some((pos.chebyshev_distance(snapshot.pos), player))
            })
            .min()
            .map(|(_, player)| vec![(mover, player)])
            .unwrap_or_default()
    } else {
        Vec::new()
    }
}

/// The aggressive creatures provoked because `mover` moved or appeared (RFC-0020 §5), each with
/// the player it goes for: when `mover` is a living player, every aggressive creature within
/// [`AGGRO_RANGE`] that has no combatant; when it is an aggressive creature with no combatant,
/// itself and the nearest living player in that range (lowest serial on a tie). `is_player`
/// tells players from the other mobiles, and `sees` who has nothing in the way of whom: a
/// creature goes for nobody behind a wall. A ghost or a player knocked out provokes nobody.
pub(crate) fn provoked_by(
    world: &EcsrWorld,
    mover: Serial,
    is_player: impl Fn(Serial) -> bool,
    sees: impl Fn(Serial, Serial) -> bool,
) -> Vec<(Serial, Serial)> {
    let Ok(snapshot) = world.mobile_snapshot(mover) else {
        return Vec::new();
    };
    let idle_aggressive = |serial: Serial| {
        world
            .creature(serial)
            .is_some_and(|creature| creature.temper == Temper::Aggressive)
            && world.combatant(serial).is_none()
            && world.controlled_by(serial).is_none()
    };
    let prey = |serial: Serial| {
        is_player(serial) && world.dead(serial).is_none() && world.downed(serial).is_none()
    };
    let near = world
        .mobiles_in_range(snapshot.facet, snapshot.pos, AGGRO_RANGE)
        .into_iter()
        .filter(|&other| other != mover);
    if is_player(mover) {
        if !prey(mover) {
            return Vec::new();
        }
        near.filter(|&other| idle_aggressive(other) && sees(other, mover))
            .map(|creature| (creature, mover))
            .collect()
    } else if idle_aggressive(mover) {
        let mut players: Vec<(u16, Serial)> = near
            .filter(|&other| prey(other))
            .filter_map(|player| {
                let pos = world.mobile_snapshot(player).ok()?.pos;
                Some((pos.chebyshev_distance(snapshot.pos), player))
            })
            .collect();
        players.sort_unstable();
        let nearest = players.into_iter().find(|&(_, player)| sees(mover, player));
        nearest
            .map(|(_, player)| (mover, player))
            .into_iter()
            .collect()
    } else {
        Vec::new()
    }
}

/// Where `threat` stands, if it is still in the world on `facet` within [`FLEE_RANGE`] of
/// `pos`: a wake whose player went away, logged out (an offline character keeps its place but
/// leaves the spatial grid) or is gone is stale and dropped.
fn threat_near(world: &EcsrWorld, threat: Serial, facet: Facet, pos: Point3D) -> Option<Point3D> {
    if !world
        .mobiles_in_range(facet, pos, FLEE_RANGE)
        .contains(&threat)
    {
        return None;
    }
    Some(world.mobile_snapshot(threat).ok()?.pos)
}

/// Where a creature at `pos` may run to from a player at `from`, best first: of the eight tiles
/// [`FLEE_DISTANCE`] away in each direction, kept within its home range plus that distance and
/// inside the facet, those further from the player than `pos` is, furthest first (direction
/// order on a tie, duplicates dropped). The caller tries them in turn until one is reachable.
/// Empty when none is further: the creature is cornered.
fn flee_goals(
    creature: &Creature,
    facet: Facet,
    pos: Point3D,
    from: Point3D,
    terrain: Option<&ClientData>,
) -> Vec<Point3D> {
    let leash = i32::from(creature.range) + FLEE_DISTANCE;
    let (width, height) = facet.dimensions();
    let keep = |v: i32, home: u16, size: u16| {
        v.clamp(i32::from(home) - leash, i32::from(home) + leash)
            .clamp(0, i32::from(size) - 1) as u16
    };
    let now = pos.chebyshev_distance(from);
    let mut goals = [
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
    ]
    .into_iter()
    .map(|(dx, dy)| {
        let x = keep(
            i32::from(pos.x) + dx * FLEE_DISTANCE,
            creature.home.x,
            width,
        );
        let y = keep(
            i32::from(pos.y) + dy * FLEE_DISTANCE,
            creature.home.y,
            height,
        );
        snapped(terrain, facet, Point3D::new(x, y, pos.z))
    })
    .filter(|goal| goal.chebyshev_distance(from) > now)
    .fold(Vec::new(), |mut goals: Vec<Point3D>, goal| {
        if !goals.contains(&goal) {
            goals.push(goal);
        }
        goals
    });
    goals.sort_by_key(|goal| std::cmp::Reverse(goal.chebyshev_distance(from)));
    goals
}

/// The commands that take `step.mobile` one step towards `step.direction`: a turn first when
/// it faces elsewhere (a [`GameCommand::Move`] only turns a mobile that faces another way),
/// then the step, running when it flees. Whoever is held (RFC-0041 §3) only turns, so that the
/// log does not fill with steps that are refused.
pub(crate) fn step_commands(world: &EcsrWorld, step: Step) -> Vec<GameCommand> {
    let Step {
        mobile,
        direction,
        running,
    } = step;
    let step = GameCommand::Move {
        mobile,
        direction,
        running,
    };
    match world.mobile_snapshot(mobile) {
        Ok(snapshot) if snapshot.held && snapshot.direction == direction => Vec::new(),
        Ok(snapshot) if snapshot.held => vec![step],
        Ok(snapshot) if snapshot.direction != direction => vec![step.clone(), step],
        _ => vec![step],
    }
}

impl CreatureSpawn {
    /// Whether `mobile`, a `creature`, is one of this rule's: they share their key, facet and home
    /// tile (RFC-0053). Its name, its body and what it is made of may have changed since.
    pub(crate) fn owns(&self, creature: &Creature, mobile: &MobileSnapshot) -> bool {
        (creature.home.x, creature.home.y) == (self.home.x, self.home.y)
            && mobile.facet == self.facet
            && mobile.rule_key.as_ref() == Some(&self.key)
    }
}

/// The [`CreatureCmd::SpawnCreature`]s that bring every rule back to its count at `tick`.
///
/// A rule counts the creatures that are its own ([`CreatureSpawn::owns`]), so giving a rule another
/// key or home leaves the creatures of the old one where they are. Each new one
/// appears on a tile picked within the rule's range and the facet, Z-snapped to terrain, or on
/// the home tile when that tile cannot be walked to from home. A rule whose home has no place
/// to stand spawns nothing and is reported.
///
/// At most [`MAX_SPAWNS_PER_TICK`] commands come back; the second value is `true` when rules
/// are still short after them, so the shard calls again on the next tick.
pub(crate) fn spawn_commands<'a>(
    world: &EcsrWorld,
    terrain: Option<&ClientData>,
    rules: impl IntoIterator<Item = &'a CreatureSpawn>,
    tick: u64,
) -> (Vec<GameCommand>, bool) {
    let living: Vec<_> = world
        .creatures()
        .into_iter()
        // A tamed creature left its rule (RFC-0032): the rule spawns another in its place.
        .filter(|(serial, _)| world.controlled_by(*serial).is_none())
        .filter_map(|(serial, creature)| Some((creature, world.mobile_snapshot(serial).ok()?)))
        .collect();
    let mut commands = Vec::new();
    for (index, rule) in rules.into_iter().enumerate() {
        let Some(home) = standable_home(terrain, rule) else {
            continue;
        };
        let alive = living
            .iter()
            .filter(|(creature, mobile)| rule.owns(creature, mobile))
            .count();
        for k in alive..usize::from(rule.count) {
            if commands.len() == MAX_SPAWNS_PER_TICK {
                return (commands, true);
            }
            let seed = mix(mix(tick) ^ ((index as u64) << 32) ^ k as u64);
            commands.push(birth(world, terrain, rule, home, seed));
        }
    }
    (commands, false)
}

/// The home of `rule`, Z-snapped to terrain, or `None`, reported, when it has no place to stand.
pub(crate) fn standable_home(
    terrain: Option<&ClientData>,
    rule: &CreatureSpawn,
) -> Option<Point3D> {
    if let Some(data) = terrain
        && !matches!(
            data.top_z(rule.facet, rule.home.x, rule.home.y),
            Ok(Some(_))
        )
    {
        tracing::warn!(
            creature = %rule.name,
            facet = ?rule.facet,
            x = rule.home.x,
            y = rule.home.y,
            "creature home has no place to stand; nothing spawned"
        );
        return None;
    }
    Some(snapped(terrain, rule.facet, rule.home))
}

/// The [`CreatureCmd::SpawnCreature`] of one creature of `rule`, whose [`standable_home`] is
/// `home`: on a tile within the rule's range picked by `seed`, or on the home tile when
/// none of those drawn can be walked to from home.
pub(crate) fn birth(
    world: &EcsrWorld,
    terrain: Option<&ClientData>,
    rule: &CreatureSpawn,
    home: Point3D,
    seed: u64,
) -> GameCommand {
    let drawn = standable(terrain, rule.facet, (home, rule.range), seed);
    let mut drawn = drawn.take(SPAWN_TRIES);
    let at = match terrain {
        Some(data) => drawn.find(|&at| {
            way_round(
                world,
                data,
                (rule.facet, None),
                (home, at),
                SPAWN_PATH_NODES,
            )
            .is_some()
        }),
        None => drawn.next(),
    }
    .unwrap_or(home);
    GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: rule.name.clone(),
        key: Some(rule.key.clone()),
        body: rule.body,
        hue: rule.hue,
        facet: rule.facet,
        at,
        home,
        range: rule.range,
        temper: rule.temper,
        stats: rule.stats.clone(),
    })
}

/// `pos` with Z on the surface of its tile it rests on ([`ClientData::rest_z`]), when terrain is
/// loaded and the tile has one.
pub(crate) fn snapped(terrain: Option<&ClientData>, facet: Facet, pos: Point3D) -> Point3D {
    let z = terrain
        .and_then(|data| data.rest_z(facet, pos.x, pos.y, pos.z).ok().flatten())
        .unwrap_or(pos.z);
    Point3D::new(pos.x, pos.y, z)
}

/// The tiles drawn by `seed` within `range` of `home` that something can stand on, in the order
/// they are drawn; the first of them on a flat world.
fn standable(
    terrain: Option<&ClientData>,
    facet: Facet,
    (home, range): (Point3D, u8),
    seed: u64,
) -> impl Iterator<Item = Point3D> {
    (0..TILE_DRAWS).filter_map(move |draw| {
        let seed = if draw == 0 { seed } else { mix(seed ^ draw) };
        let at = offset(home, range, facet, seed);
        let Some(data) = terrain else {
            return Some(at);
        };
        // As high as home if it can be, so that nobody goes to a roof.
        let near = data.walk_height(facet, at.x, at.y, home.z).ok().flatten();
        let z = near.or_else(|| data.top_z(facet, at.x, at.y).ok().flatten())?;
        Some(Point3D::new(at.x, at.y, z))
    })
}

/// Where `serial`, at `from`, walks to when its rest ends at `tick`: a tile within `range` of
/// `home`, near it if it draws one.
fn wander_goal(
    serial: Serial,
    tick: u64,
    (around, from): ((Point3D, u8), Point3D),
    facet: Facet,
    terrain: Option<&ClientData>,
) -> Point3D {
    let seed = mix(u64::from(serial.raw()) ^ mix(tick));
    let mut drawn = standable(terrain, facet, around, seed).peekable();
    let first = drawn.peek().copied().unwrap_or(from);
    if terrain.is_none() {
        return first;
    }
    drawn
        .find(|at| at.chebyshev_distance(from) <= NEAR_GOAL)
        .unwrap_or(first)
}

/// The directions that walk from `from` to `goal`: with terrain, a path round what is in the way;
/// a straight line on the flat world. `None` when terrain has no way there within the budget.
fn walk(
    world: &EcsrWorld,
    terrain: Option<&ClientData>,
    walker: (Facet, Option<Serial>),
    (from, goal): (Point3D, Point3D),
) -> Option<Vec<Direction>> {
    match terrain {
        Some(data) => way_round(world, data, walker, (from, goal), WANDER_PATH_NODES),
        None => Some(straight_line(from, goal)),
    }
}

/// Diagonal steps first, then straight ones: the shortest walk on an open plane.
fn straight_line(from: Point3D, goal: Point3D) -> Vec<Direction> {
    let (mut x, mut y) = (i32::from(from.x), i32::from(from.y));
    let (gx, gy) = (i32::from(goal.x), i32::from(goal.y));
    let mut steps = Vec::new();
    while (x, y) != (gx, gy) {
        let (dx, dy) = ((gx - x).signum(), (gy - y).signum());
        let Some(direction) = direction_of(dx, dy) else {
            break;
        };
        steps.push(direction);
        x += dx;
        y += dy;
    }
    steps
}

/// The direction of a one-tile step `(dx, dy)`, each in `-1..=1`.
pub(crate) const fn direction_of(dx: i32, dy: i32) -> Option<Direction> {
    Some(match (dx, dy) {
        (0, -1) => Direction::North,
        (1, -1) => Direction::Right,
        (1, 0) => Direction::East,
        (1, 1) => Direction::Down,
        (0, 1) => Direction::South,
        (-1, 1) => Direction::Left,
        (-1, 0) => Direction::West,
        (-1, -1) => Direction::Up,
        _ => return None,
    })
}

/// A tile within `range` of `center` (Chebyshev) picked by `seed`, kept inside `facet`'s
/// tiles (clamped at its edges, never wrapped).
pub(crate) fn offset(center: Point3D, range: u8, facet: Facet, seed: u64) -> Point3D {
    let span = 2 * u64::from(range) + 1;
    let pick = |bits: u64| -> i32 { (bits % span) as i32 - i32::from(range) };
    let (width, height) = facet.dimensions();
    let clamp = |v: i32, size: u16| v.clamp(0, i32::from(size) - 1) as u16;
    let x = clamp(i32::from(center.x) + pick(seed), width);
    let y = clamp(i32::from(center.y) + pick(seed >> 32), height);
    Point3D::new(x, y, center.z)
}

/// How long `serial` rests when it starts resting at `tick`.
fn rest(serial: Serial, tick: u64) -> u64 {
    REST_MIN + mix(u64::from(serial.raw()).rotate_left(17) ^ tick) % REST_SPAN
}

/// SplitMix64's finaliser: a well-spread hash, so creatures that share a tick do not move in
/// step with each other.
pub(crate) const fn mix(value: u64) -> u64 {
    let mut z = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl ShardState {
    /// Plays the creatures for one tick (RFC-0019): tops the spawn rules up every
    /// [`SPAWN_PERIOD`] ticks (a few per tick while a rule is short; the rules of the
    /// Labyrinth's floors wait for a cycle, RFC-0043 §5), then takes the steps the wander
    /// planner has due. Both go through [`Self::apply_command`], so they are logged and replayed
    /// like a player's, and players in view are shown what changed.
    pub(crate) async fn run_creatures(&mut self) {
        let tick = self.tick;
        let terrain = self.config.terrain.clone();
        if !self.config.npcs.is_empty() && tick >= self.next_spawn_check {
            for command in npcs::spawn_commands(&self.world, terrain.as_deref(), &self.config.npcs)
            {
                if let Ok(Some(npc)) = self.apply_command(command) {
                    self.announce_arrival(npc).await;
                }
            }
            if self.config.creatures.is_empty() {
                self.next_spawn_check = tick + SPAWN_PERIOD;
            }
        }
        if !self.config.creatures.is_empty() && tick >= self.next_spawn_check {
            let rules = &self.config.creatures;
            let kept = rules
                .iter()
                .filter(|rule| !floor1::rises_with_a_cycle(&self.config, rule));
            let (spawns, more) = spawn_commands(&self.world, terrain.as_deref(), kept, tick);
            self.next_spawn_check = if more { tick + 1 } else { tick + SPAWN_PERIOD };
            for command in spawns {
                if let Ok(Some(creature)) = self.apply_command(command) {
                    self.announce_arrival(creature).await;
                }
            }
        }
        let due = {
            let world = &self.world;
            let players = places_of(world, &self.serial_to_session);
            let on_the_run = self.on_the_run();
            self.wander
                .due_steps(world, terrain.as_deref(), tick, |facet, pos| {
                    is_awake(&players, facet, pos) || on_the_run.contains(&(facet, pos))
                })
        };
        for step in due {
            let mobile = step.mobile;
            let in_view_before = self
                .world
                .mobile_snapshot(mobile)
                .map(|before| self.others_in_view(&before))
                .unwrap_or_default();
            self.open_the_way(mobile, step.direction).await;
            for command in step_commands(&self.world, step) {
                if self.apply_command(command).is_err() {
                    self.wander.refused(mobile, tick);
                    break;
                }
            }
            self.announce_move(mobile, &in_view_before).await;
        }
        for step in self.pets.due(&self.world, tick) {
            let mobile = step.mobile;
            let in_view_before = self
                .world
                .mobile_snapshot(mobile)
                .map(|before| self.others_in_view(&before))
                .unwrap_or_default();
            self.open_the_way(mobile, step.direction).await;
            for command in step_commands(&self.world, step) {
                if self.apply_command(command).is_err() {
                    break;
                }
            }
            self.announce_move(mobile, &in_view_before).await;
        }
        for (pet, foe) in pets::guard_attacks(&self.config.content, &self.world) {
            let _ = self.apply_command(GameCommand::Combat(CombatCmd::Attack {
                mobile: pet,
                target: Some(foe),
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rabbits(count: u16) -> CreatureSpawn {
        CreatureSpawn {
            name: "a rabbit".to_string(),
            key: RuleKey::of("rabbit"),
            body: 0x00CD,
            hue: 0,
            temper: Temper::Calm,
            facet: Facet::Felucca,
            home: Point3D::new(100, 100, 0),
            range: 5,
            count,
            loot: Vec::new(),
            stats: None,
            poison: None,
        }
    }

    fn timid_rabbits(count: u16) -> CreatureSpawn {
        CreatureSpawn {
            key: RuleKey::of("timid_rabbit"),
            temper: Temper::Timid,
            ..rabbits(count)
        }
    }

    /// Applies `commands` the way the shard does, through `command::execute`.
    fn apply(world: &mut EcsrWorld, commands: &[GameCommand]) -> Vec<Serial> {
        let rules = crate::command::CommandRules {
            terrain: None,
            spawn: (Facet::Felucca, Point3D::new(1, 1, 0)),
            tick: 0,
            content: crate::Content::test_embedded(),
        };
        commands
            .iter()
            .filter_map(|command| {
                crate::command::execute(world, rules, command)
                    .ok()
                    .flatten()
            })
            .collect()
    }

    /// Spawns what `rules` are missing at tick 0.
    fn spawn(world: &mut EcsrWorld, rules: &[CreatureSpawn]) -> Vec<Serial> {
        let (commands, _) = spawn_commands(world, None, rules, 0);
        apply(world, &commands)
    }

    #[test]
    fn the_spawner_tops_each_rule_up_to_its_count() -> Result<(), String> {
        let mut world = EcsrWorld::new();
        let rule = rabbits(3);
        let (first, more) = spawn_commands(&world, None, std::slice::from_ref(&rule), 0);
        assert!(!more);
        assert_eq!(first.len(), 3);
        let spawned = apply(&mut world, &first);
        assert_eq!(spawned.len(), 3);
        for &serial in &spawned {
            let snapshot = world.mobile_snapshot(serial).map_err(|e| e.to_string())?;
            assert_eq!(
                (snapshot.name.as_str(), snapshot.body),
                ("a rabbit", 0x00CD)
            );
            assert!(snapshot.pos.chebyshev_distance(rule.home) <= 5);
            assert_eq!(
                world.creature(serial),
                Some(Creature {
                    home: rule.home,
                    range: 5,
                    temper: Temper::Calm,
                    damage: None,
                })
            );
        }
        assert!(
            spawn_commands(&world, None, std::slice::from_ref(&rule), 1)
                .0
                .is_empty(),
            "a full rule spawns nothing"
        );

        world.despawn(spawned[1]).map_err(|e| e.to_string())?;
        let (again, _) = spawn_commands(&world, None, std::slice::from_ref(&rule), 2);
        assert_eq!(again.len(), 1, "one died, one comes back");

        let other = CreatureSpawn {
            name: "a bird".to_string(),
            key: RuleKey::of("bird"),
            body: 0x0006,
            ..rabbits(2)
        };
        assert_eq!(
            spawn_commands(&world, None, &[rule, other], 3).0.len(),
            3,
            "a rule only counts its own kind"
        );
        Ok(())
    }

    #[test]
    fn a_large_rule_is_spawned_a_few_per_tick() {
        let mut world = EcsrWorld::new();
        let rules = [rabbits(20)];
        let mut counts = Vec::new();
        for tick in 0..4 {
            let (commands, more) = spawn_commands(&world, None, &rules, tick);
            counts.push((commands.len(), more));
            apply(&mut world, &commands);
        }
        assert_eq!(counts, [(8, true), (8, true), (4, false), (0, false)]);
    }

    #[test]
    fn spawning_is_the_same_for_the_same_tick() {
        let world = EcsrWorld::new();
        let rules = [rabbits(4)];
        assert_eq!(
            spawn_commands(&world, None, &rules, 7),
            spawn_commands(&world, None, &rules, 7)
        );
    }

    #[test]
    fn creatures_rest_then_walk_one_tile_per_step_period_within_range() -> Result<(), String> {
        let mut world = EcsrWorld::new();
        let rule = rabbits(2);
        let spawned = spawn(&mut world, &[rule]);
        let player = world
            .spawn_mobile("Ann", None, Facet::Felucca, Point3D::new(1, 1, 0), None)
            .map_err(|e| e.to_string())?;
        let mut wander = Wander::default();
        let mut steps_by: BTreeMap<Serial, Vec<u64>> = BTreeMap::new();
        for tick in 0..2_000 {
            for step in wander.due_steps(&world, None, tick, |_, _| true) {
                let mobile = step.mobile;
                assert_ne!(mobile, player, "players are never moved");
                assert!(!step.running, "nobody startled them");
                let before = world
                    .mobile_snapshot(mobile)
                    .map_err(|e| e.to_string())?
                    .pos;
                let commands = step_commands(&world, step);
                apply(&mut world, &commands);
                let after = world
                    .mobile_snapshot(mobile)
                    .map_err(|e| e.to_string())?
                    .pos;
                assert_eq!(after.chebyshev_distance(before), 1, "one tile per step");
                steps_by.entry(mobile).or_default().push(tick);
                let pos = world
                    .mobile_snapshot(mobile)
                    .map_err(|e| e.to_string())?
                    .pos;
                assert!(
                    pos.chebyshev_distance(rule_home()) <= 5,
                    "{mobile} wandered off to {pos:?}"
                );
            }
        }
        for serial in spawned {
            let ticks = steps_by.get(&serial).ok_or("every creature walked")?;
            assert!(ticks.len() > 20, "{serial} took only {} steps", ticks.len());
            assert!(
                ticks.windows(2).all(|w| w[1] - w[0] >= STEP_PERIOD),
                "never faster than a walk"
            );
            assert!(
                ticks[0] >= REST_MIN,
                "a creature rests before its first walk"
            );
        }
        Ok(())
    }

    fn rule_home() -> Point3D {
        rabbits(0).home
    }

    #[test]
    fn nobody_near_means_nobody_moves() {
        let mut world = EcsrWorld::new();
        spawn(&mut world, &[rabbits(3)]);
        let mut wander = Wander::default();
        for tick in 0..500 {
            assert!(
                wander
                    .due_steps(&world, None, tick, |_, _| false)
                    .is_empty()
            );
        }
    }

    #[test]
    fn a_crowd_waking_together_searches_a_few_paths_a_tick() {
        let mut world = EcsrWorld::new();
        let spawned = spawn(&mut world, &[rabbits(40)]);
        let mut wander = Wander::default();
        // Everyone is seen first at tick 0 and rests at least REST_MIN ticks.
        assert!(wander.due_steps(&world, None, 0, |_, _| true).is_empty());
        let late = REST_MIN + REST_SPAN;
        let started = wander.due_steps(&world, None, late, |_, _| true).len();
        assert!(
            started <= MAX_SEARCHES_PER_TICK,
            "{started} searches in one tick"
        );
        for tick in late + 1..late + 40 {
            wander.due_steps(&world, None, tick, |_, _| true);
        }
        assert!(
            spawned.iter().filter(|s| wander.is_walking(**s)).count() > MAX_SEARCHES_PER_TICK,
            "the others got their turn on the next ticks"
        );
    }

    #[test]
    fn a_refused_step_ends_the_walk() {
        let mut world = EcsrWorld::new();
        let spawned = spawn(&mut world, &[rabbits(1)]);
        let mut wander = Wander::default();
        let mut tick = 0;
        while !wander.is_walking(spawned[0]) {
            wander.due_steps(&world, None, tick, |_, _| true);
            tick += 1;
            assert!(tick < 1_000, "it never started walking");
        }
        wander.refused(spawned[0], tick);
        assert!(!wander.is_walking(spawned[0]));
    }

    /// Steps `wander` from `from` until (excluded) `to`, applying every step; returns the
    /// steps taken.
    fn play(world: &mut EcsrWorld, wander: &mut Wander, from: u64, to: u64) -> Vec<(u64, Step)> {
        let mut taken = Vec::new();
        for tick in from..to {
            for step in wander.due_steps(world, None, tick, |_, _| true) {
                let commands = step_commands(world, step);
                apply(world, &commands);
                taken.push((tick, step));
            }
        }
        taken
    }

    #[test]
    fn a_player_coming_near_startles_only_timid_creatures() -> Result<(), String> {
        let mut world = EcsrWorld::new();
        let home = rule_home();
        let timid = spawn(&mut world, &[timid_rabbits(1)])[0];
        let calm = spawn(&mut world, &[rabbits(1)])[0];
        let near = Point3D::new(home.x + 2, home.y, 0);
        world
            .set_mobile_position(timid, Facet::Felucca, home)
            .map_err(|e| e.to_string())?;
        world
            .set_mobile_position(calm, Facet::Felucca, home)
            .map_err(|e| e.to_string())?;
        let ann = world
            .spawn_mobile("Ann", None, Facet::Felucca, near, None)
            .map_err(|e| e.to_string())?;
        let is_player = |serial| serial == ann;

        assert_eq!(startled_by(&world, ann, is_player), vec![(timid, ann)]);
        assert_eq!(
            startled_by(&world, timid, is_player),
            vec![(timid, ann)],
            "a timid creature that walks up to a player is startled too"
        );
        assert!(startled_by(&world, calm, is_player).is_empty());

        let far = world
            .spawn_mobile(
                "Bo",
                None,
                Facet::Felucca,
                Point3D::new(home.x + 20, home.y, 0),
                None,
            )
            .map_err(|e| e.to_string())?;
        assert!(startled_by(&world, far, |serial| serial == far).is_empty());
        Ok(())
    }

    #[test]
    fn a_living_player_coming_near_provokes_only_idle_aggressive_creatures() -> Result<(), String> {
        let mut world = EcsrWorld::new();
        let home = rule_home();
        let fierce = CreatureSpawn {
            name: "a skeleton".to_string(),
            key: RuleKey::of("skeleton"),
            body: 50,
            temper: Temper::Aggressive,
            ..rabbits(1)
        };
        let skeleton = spawn(&mut world, &[fierce])[0];
        let timid = spawn(&mut world, &[timid_rabbits(1)])[0];
        for mobile in [skeleton, timid] {
            world
                .set_mobile_position(mobile, Facet::Felucca, home)
                .map_err(|e| e.to_string())?;
        }
        let spawn_at = |world: &mut EcsrWorld, name: &str, dx: u16| {
            world
                .spawn_mobile(
                    name,
                    None,
                    Facet::Felucca,
                    Point3D::new(home.x + dx, home.y, 0),
                    None,
                )
                .map_err(|e| e.to_string())
        };
        let ann = spawn_at(&mut world, "Ann", AGGRO_RANGE)?;
        let bo = spawn_at(&mut world, "Bo", 3)?;
        let far = spawn_at(&mut world, "Cy", AGGRO_RANGE + 1)?;
        let players = [ann, bo, far];
        let is_player = |serial| players.contains(&serial);

        assert_eq!(
            provoked_by(&world, ann, is_player, |_, _| true),
            vec![(skeleton, ann)]
        );
        assert!(provoked_by(&world, far, is_player, |_, _| true).is_empty());
        assert_eq!(
            provoked_by(&world, skeleton, is_player, |_, _| true),
            vec![(skeleton, bo)],
            "an aggressive creature that moves goes for the nearest player"
        );
        assert!(provoked_by(&world, timid, is_player, |_, _| true).is_empty());

        world
            .knock_out(bo, None, 0, 900)
            .map_err(|e| e.to_string())?;
        assert!(provoked_by(&world, bo, is_player, |_, _| true).is_empty());
        assert_eq!(
            provoked_by(&world, skeleton, is_player, |_, _| true),
            vec![(skeleton, ann)],
            "someone knocked out is passed over"
        );
        world.revive_downed(bo, ann, 1).map_err(|e| e.to_string())?;

        world.kill(bo).map_err(|e| e.to_string())?;
        assert!(
            provoked_by(&world, bo, is_player, |_, _| true).is_empty(),
            "a ghost provokes nobody"
        );
        assert_eq!(
            provoked_by(&world, skeleton, is_player, |_, _| true),
            vec![(skeleton, ann)],
            "and is never picked"
        );

        world
            .set_combatant(skeleton, Some(ann))
            .map_err(|e| e.to_string())?;
        assert!(
            provoked_by(&world, ann, is_player, |_, _| true).is_empty(),
            "a creature already fighting is not provoked again"
        );
        Ok(())
    }

    #[test]
    fn a_tamed_creature_leaves_its_rule_and_minds_only_its_master() -> Result<(), String> {
        let mut world = EcsrWorld::new();
        let home = rule_home();
        let fierce = CreatureSpawn {
            name: "a grey wolf".to_string(),
            key: RuleKey::of("grey_wolf"),
            body: 0x0019,
            temper: Temper::Aggressive,
            ..rabbits(1)
        };
        let wolf = spawn(&mut world, std::slice::from_ref(&fierce))[0];
        let rabbit = spawn(&mut world, &[timid_rabbits(1)])[0];
        let ann = world
            .spawn_mobile("Ann", None, Facet::Felucca, home, None)
            .map_err(|e| e.to_string())?;
        for mobile in [wolf, rabbit] {
            world
                .set_mobile_position(mobile, Facet::Felucca, home)
                .map_err(|e| e.to_string())?;
            world.tame(mobile, ann).map_err(|e| e.to_string())?;
        }
        let is_player = |serial| serial == ann;
        assert!(provoked_by(&world, ann, is_player, |_, _| true).is_empty());
        assert!(provoked_by(&world, wolf, is_player, |_, _| true).is_empty());
        assert!(startled_by(&world, ann, is_player).is_empty());
        assert!(startled_by(&world, rabbit, is_player).is_empty());

        let (again, _) = spawn_commands(&world, None, &[fierce, timid_rabbits(1)], 0);
        assert_eq!(again.len(), 2, "each rule spawns one in its pet's place");

        let mut wander = Wander::default();
        for tick in 0..2_000 {
            assert!(
                wander.due_steps(&world, None, tick, |_, _| true).is_empty(),
                "a pet never wanders"
            );
        }
        Ok(())
    }

    #[test]
    fn a_startled_creature_runs_away_then_rests_and_wanders_home() -> Result<(), String> {
        let mut world = EcsrWorld::new();
        let home = rule_home();
        let rabbit = spawn(&mut world, &[timid_rabbits(1)])[0];
        world
            .set_mobile_position(rabbit, Facet::Felucca, home)
            .map_err(|e| e.to_string())?;
        let ann = world
            .spawn_mobile(
                "Ann",
                None,
                Facet::Felucca,
                Point3D::new(home.x + 2, home.y, 0),
                None,
            )
            .map_err(|e| e.to_string())?;
        let mut wander = Wander::default();
        play(&mut world, &mut wander, 0, 1);
        for (creature, threat) in startled_by(&world, ann, |serial| serial == ann) {
            wander.startle(creature, threat);
        }
        let run = play(&mut world, &mut wander, 1, 40);
        assert!(wander.is_walking(rabbit) || !run.is_empty());
        let running: Vec<_> = run.iter().filter(|(_, step)| step.running).collect();
        assert_eq!(
            running.len(),
            usize::try_from(FLEE_DISTANCE).map_err(|e| e.to_string())?,
            "it runs the whole flee distance"
        );
        assert!(
            running.windows(2).all(|w| w[1].0 - w[0].0 == RUN_PERIOD),
            "at a run"
        );
        let after = world
            .mobile_snapshot(rabbit)
            .map_err(|e| e.to_string())?
            .pos;
        assert_eq!(
            after.chebyshev_distance(Point3D::new(home.x + 2, home.y, 0)),
            8,
            "straight away from Ann"
        );
        assert!(!wander.is_fleeing(rabbit));

        play(&mut world, &mut wander, 40, 2_000);
        let back = world
            .mobile_snapshot(rabbit)
            .map_err(|e| e.to_string())?
            .pos;
        assert!(
            back.chebyshev_distance(home) <= 5,
            "it wandered back into its range, at {back:?}"
        );
        Ok(())
    }

    #[test]
    fn a_stale_wake_is_dropped_and_a_running_creature_keeps_running() -> Result<(), String> {
        let mut world = EcsrWorld::new();
        let home = rule_home();
        let rabbit = spawn(&mut world, &[timid_rabbits(1)])[0];
        world
            .set_mobile_position(rabbit, Facet::Felucca, home)
            .map_err(|e| e.to_string())?;
        let ann = world
            .spawn_mobile(
                "Ann",
                None,
                Facet::Felucca,
                Point3D::new(home.x + 3, home.y, 0),
                None,
            )
            .map_err(|e| e.to_string())?;
        let mut wander = Wander::default();
        play(&mut world, &mut wander, 0, 1);

        wander.startle(rabbit, ann);
        world
            .set_mobile_position(ann, Facet::Felucca, Point3D::new(home.x + 30, home.y, 0))
            .map_err(|e| e.to_string())?;
        play(&mut world, &mut wander, 1, 2);
        assert!(!wander.is_fleeing(rabbit), "Ann left before it noticed");

        world
            .set_mobile_position(ann, Facet::Felucca, Point3D::new(home.x + 3, home.y, 0))
            .map_err(|e| e.to_string())?;
        wander.startle(rabbit, ann);
        play(&mut world, &mut wander, 2, 3);
        assert!(wander.is_fleeing(rabbit));
        wander.startle(rabbit, ann);
        assert!(
            wander.startled.is_empty(),
            "already running, nothing queued"
        );
        Ok(())
    }

    #[test]
    fn a_wake_is_served_before_creatures_that_only_wander() -> Result<(), String> {
        let mut world = EcsrWorld::new();
        let home = rule_home();
        let calm = spawn(&mut world, &[rabbits(8)]);
        let rabbit = spawn(&mut world, &[timid_rabbits(1)])[0];
        assert!(calm.iter().all(|&serial| serial < rabbit));
        world
            .set_mobile_position(rabbit, Facet::Felucca, home)
            .map_err(|e| e.to_string())?;
        let ann = world
            .spawn_mobile(
                "Ann",
                None,
                Facet::Felucca,
                Point3D::new(home.x + 2, home.y, 0),
                None,
            )
            .map_err(|e| e.to_string())?;
        let mut wander = Wander::default();
        wander.due_steps(&world, None, 0, |_, _| true);
        wander.startle(rabbit, ann);
        // Every calm rabbit's rest is over by now, more of them than one tick's searches.
        wander.due_steps(&world, None, 100_000, |_, _| true);
        assert!(wander.is_fleeing(rabbit), "the wake went first");
        let wandering = calm.iter().filter(|&&s| wander.is_walking(s)).count();
        assert_eq!(
            wandering,
            MAX_SEARCHES_PER_TICK - 1,
            "the rest shared the budget"
        );
        Ok(())
    }

    #[test]
    fn a_wake_from_a_player_who_logged_out_is_dropped() -> Result<(), String> {
        let mut world = EcsrWorld::new();
        let home = rule_home();
        let rabbit = spawn(&mut world, &[timid_rabbits(1)])[0];
        world
            .set_mobile_position(rabbit, Facet::Felucca, home)
            .map_err(|e| e.to_string())?;
        let ann = world
            .spawn_character(
                1,
                0,
                "Ann",
                Facet::Felucca,
                Point3D::new(home.x + 2, home.y, 0),
            )
            .map_err(|e| e.to_string())?;
        world
            .set_character_online(ann, true)
            .map_err(|e| e.to_string())?;
        let mut wander = Wander::default();
        play(&mut world, &mut wander, 0, 1);

        wander.startle(rabbit, ann);
        world
            .set_character_online(ann, false)
            .map_err(|e| e.to_string())?;
        play(&mut world, &mut wander, 1, 2);
        assert!(!wander.is_fleeing(rabbit), "Ann logged out where she stood");
        assert!(wander.startled.is_empty());

        world
            .set_character_online(ann, true)
            .map_err(|e| e.to_string())?;
        wander.startle(rabbit, ann);
        play(&mut world, &mut wander, 2, 3);
        assert!(wander.is_fleeing(rabbit), "back online, she startles it");
        Ok(())
    }

    #[test]
    fn a_cornered_creature_does_not_run() {
        let creature = Creature {
            home: Point3D::new(10, 10, 0),
            range: 0,
            temper: Temper::Timid,
            damage: None,
        };
        // At the edge of its leash with the player just past it, it can only run back across
        // its home: the tiles 7 away from the player first, in direction order, then those 6
        // away, each once.
        assert_eq!(
            flee_goals(
                &creature,
                Facet::Felucca,
                Point3D::new(16, 10, 0),
                Point3D::new(17, 10, 0),
                None,
            ),
            vec![
                Point3D::new(10, 16, 0),
                Point3D::new(10, 10, 0),
                Point3D::new(10, 4, 0),
                Point3D::new(16, 4, 0),
                Point3D::new(16, 16, 0),
            ]
        );
        let pinned = Creature {
            home: Point3D::new(0, 0, 0),
            ..creature
        };
        assert_eq!(
            flee_goals(
                &pinned,
                Facet::Felucca,
                Point3D::new(0, 0, 0),
                Point3D::new(6, 6, 0),
                None,
            ),
            Vec::<Point3D>::new(),
            "in the map's corner, every tile its leash allows is as close to the player"
        );
    }

    #[test]
    fn a_straight_line_takes_the_diagonal_first() {
        assert_eq!(
            straight_line(Point3D::new(10, 10, 0), Point3D::new(13, 11, 0)),
            vec![Direction::Down, Direction::East, Direction::East]
        );
        assert!(straight_line(Point3D::new(5, 5, 0), Point3D::new(5, 5, 9)).is_empty());
    }

    #[test]
    fn offsets_stay_in_range_and_on_the_map() {
        let (width, height) = Facet::Tokuno.dimensions();
        for center in [
            Point3D::new(2, 1, 0),
            Point3D::new(width - 2, height - 1, 0),
        ] {
            for seed in 0..1_000u64 {
                let pos = offset(center, 5, Facet::Tokuno, mix(seed));
                assert!(pos.chebyshev_distance(center) <= 5);
                assert!(pos.x < width && pos.y < height, "{pos:?} is off the map");
            }
        }
    }
}
