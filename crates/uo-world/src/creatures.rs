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

use std::collections::{BTreeMap, VecDeque};

use uo_data::ClientData;
use uo_ecsr::{Creature, EcsrWorld, GameCommand};
use uo_types::{Direction, Facet, Point3D, Serial};

/// A spawn rule: keep `count` creatures of one kind wandering within `range` tiles of `home`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatureSpawn {
    /// Name shown when one is clicked (`"a rabbit"`).
    pub name: String,
    /// Body graphic (`0x00CD` is a rabbit).
    pub body: u16,
    /// Body hue (`0` keeps the body's own colours).
    pub hue: u16,
    /// Facet of the home tile.
    pub facet: Facet,
    /// Tile the creatures wander around. With terrain, Z is snapped to the highest standable
    /// surface of each tile a creature appears on.
    pub home: Point3D,
    /// How far from `home` they appear and wander, in tiles (Chebyshev).
    pub range: u8,
    /// How many the rule keeps alive.
    pub count: u16,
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
/// Most paths searched in one tick, so a crowd waking up together cannot stall the loop.
pub(crate) const MAX_SEARCHES_PER_TICK: usize = 4;
/// Node budget of one wander path search (about 1 ms on Felucca); a goal further than that
/// is given up and the creature rests instead.
pub(crate) const WANDER_PATH_NODES: usize = 256;
/// Node budget of the check that a new creature's tile can be walked to from its home.
const SPAWN_PATH_NODES: usize = 128;
/// Most creatures spawned in one tick, each with one path check: a boot or a large refill is
/// spread over the next ticks instead of holding up player commands.
pub(crate) const MAX_SPAWNS_PER_TICK: usize = 8;
/// A creature rests between `REST_MIN` and `REST_MIN + REST_SPAN - 1` ticks between walks.
const REST_MIN: u64 = 20;
const REST_SPAN: u64 = 80;

/// What one creature is doing, as far as the planner is concerned.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Plan {
    /// Resting until the tick `until`, then it picks a new place to walk to.
    Resting { until: u64 },
    /// Walking: the steps still to take, and the tick of the next one.
    Walking {
        steps: VecDeque<Direction>,
        next: u64,
    },
}

/// The wander planner: one [`Plan`] per creature it has seen.
#[derive(Debug, Default)]
pub(crate) struct Wander {
    plans: BTreeMap<Serial, Plan>,
}

impl Wander {
    /// The steps due at `tick`, one per creature at most, by ascending serial.
    ///
    /// `awake` says whether a creature is near enough to a player to be worth moving; a
    /// creature nobody can see keeps its plan and waits. Resting creatures whose rest is over
    /// pick a goal within their range and search a path to it, at most
    /// [`MAX_SEARCHES_PER_TICK`] of them per tick (the others try again next tick).
    pub(crate) fn due_steps(
        &mut self,
        world: &EcsrWorld,
        terrain: Option<&ClientData>,
        tick: u64,
        awake: impl Fn(Facet, Point3D) -> bool,
    ) -> Vec<(Serial, Direction)> {
        let creatures = world.creatures();
        self.plans
            .retain(|serial, _| creatures.binary_search_by_key(serial, |(s, _)| *s).is_ok());
        let mut searches = 0;
        let mut due = Vec::new();
        for (serial, creature) in creatures {
            let Ok(snapshot) = world.mobile_snapshot(serial) else {
                continue;
            };
            if !awake(snapshot.facet, snapshot.pos) {
                continue;
            }
            let plan = self.plans.entry(serial).or_insert_with(|| Plan::Resting {
                until: tick + rest(serial, tick),
            });
            if let Plan::Resting { until } = *plan {
                if tick < until || searches == MAX_SEARCHES_PER_TICK {
                    continue;
                }
                searches += 1;
                let goal = wander_goal(serial, tick, &creature, snapshot.facet, terrain);
                let steps = walk(terrain, snapshot.facet, snapshot.pos, goal);
                *plan = match steps {
                    Some(steps) if !steps.is_empty() => Plan::Walking {
                        steps: steps.into(),
                        next: tick,
                    },
                    _ => Plan::Resting {
                        until: tick + rest(serial, tick),
                    },
                };
            }
            if let Plan::Walking { steps, next } = plan
                && tick >= *next
            {
                match steps.pop_front() {
                    Some(direction) => {
                        *next = tick + STEP_PERIOD;
                        due.push((serial, direction));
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

    /// Whether `mobile` is walking somewhere now.
    #[cfg(test)]
    pub(crate) fn is_walking(&self, mobile: Serial) -> bool {
        matches!(self.plans.get(&mobile), Some(Plan::Walking { .. }))
    }
}

/// The commands that take `mobile` one step towards `direction`: a turn first when it faces
/// elsewhere (a [`GameCommand::Move`] only turns a mobile that faces another way), then the
/// step.
pub(crate) fn step_commands(
    world: &EcsrWorld,
    mobile: Serial,
    direction: Direction,
) -> Vec<GameCommand> {
    let step = GameCommand::Move {
        mobile,
        direction,
        running: false,
    };
    match world.mobile_snapshot(mobile) {
        Ok(snapshot) if snapshot.direction != direction => vec![step.clone(), step],
        _ => vec![step],
    }
}

/// The [`GameCommand::SpawnCreature`]s that bring every rule back to its count at `tick`.
///
/// A rule counts the creatures whose home tile, facet, name and body are its own, so changing
/// a rule in the config leaves the creatures of the old rule where they are. Each new one
/// appears on a tile picked within the rule's range and the facet, Z-snapped to terrain, or on
/// the home tile when that tile cannot be walked to from home. A rule whose home has no place
/// to stand spawns nothing and is reported.
///
/// At most [`MAX_SPAWNS_PER_TICK`] commands come back; the second value is `true` when rules
/// are still short after them, so the shard calls again on the next tick.
pub(crate) fn spawn_commands(
    world: &EcsrWorld,
    terrain: Option<&ClientData>,
    rules: &[CreatureSpawn],
    tick: u64,
) -> (Vec<GameCommand>, bool) {
    let living: Vec<_> = world
        .creatures()
        .into_iter()
        .filter_map(|(serial, creature)| {
            let snapshot = world.mobile_snapshot(serial).ok()?;
            Some((creature.home, snapshot.facet, snapshot.name, snapshot.body))
        })
        .collect();
    let mut commands = Vec::new();
    for (index, rule) in rules.iter().enumerate() {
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
            continue;
        }
        let home = snapped(terrain, rule.facet, rule.home);
        let alive = living
            .iter()
            .filter(|(at, facet, name, body)| {
                (at.x, at.y) == (rule.home.x, rule.home.y)
                    && *facet == rule.facet
                    && *name == rule.name
                    && *body == rule.body
            })
            .count();
        for k in alive..usize::from(rule.count) {
            if commands.len() == MAX_SPAWNS_PER_TICK {
                return (commands, true);
            }
            let seed = mix(mix(tick) ^ ((index as u64) << 32) ^ k as u64);
            let candidate = snapped(
                terrain,
                rule.facet,
                offset(home, rule.range, rule.facet, seed),
            );
            let at = match terrain {
                Some(data) => match data.find_path(rule.facet, home, candidate, SPAWN_PATH_NODES) {
                    Ok(Some(_)) => candidate,
                    _ => home,
                },
                None => candidate,
            };
            commands.push(GameCommand::SpawnCreature {
                name: rule.name.clone(),
                body: rule.body,
                hue: rule.hue,
                facet: rule.facet,
                at,
                home,
                range: rule.range,
            });
        }
    }
    (commands, false)
}

/// `pos` with Z on the highest standable surface of its tile, when terrain is loaded and the
/// tile has one.
fn snapped(terrain: Option<&ClientData>, facet: Facet, pos: Point3D) -> Point3D {
    let z = terrain
        .and_then(|data| data.top_z(facet, pos.x, pos.y).ok().flatten())
        .unwrap_or(pos.z);
    Point3D::new(pos.x, pos.y, z)
}

/// Where `serial` walks to when its rest ends at `tick`: a tile within its range of home.
fn wander_goal(
    serial: Serial,
    tick: u64,
    creature: &Creature,
    facet: Facet,
    terrain: Option<&ClientData>,
) -> Point3D {
    let seed = mix(u64::from(serial.raw()) ^ mix(tick));
    snapped(
        terrain,
        facet,
        offset(creature.home, creature.range, facet, seed),
    )
}

/// The directions that walk from `from` to `goal`: an A* path with terrain, a straight line on
/// the flat world. `None` when terrain has no way there within the budget.
fn walk(
    terrain: Option<&ClientData>,
    facet: Facet,
    from: Point3D,
    goal: Point3D,
) -> Option<Vec<Direction>> {
    match terrain {
        Some(data) => data
            .find_path(facet, from, goal, WANDER_PATH_NODES)
            .ok()
            .flatten(),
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
const fn direction_of(dx: i32, dy: i32) -> Option<Direction> {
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
fn offset(center: Point3D, range: u8, facet: Facet, seed: u64) -> Point3D {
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
const fn mix(value: u64) -> u64 {
    let mut z = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rabbits(count: u16) -> CreatureSpawn {
        CreatureSpawn {
            name: "a rabbit".to_string(),
            body: 0x00CD,
            hue: 0,
            facet: Facet::Felucca,
            home: Point3D::new(100, 100, 0),
            range: 5,
            count,
        }
    }

    /// Applies `commands` the way the shard does, through `command::execute`.
    fn apply(world: &mut EcsrWorld, commands: &[GameCommand]) -> Vec<Serial> {
        let rules = crate::command::CommandRules {
            terrain: None,
            spawn: (Facet::Felucca, Point3D::new(1, 1, 0)),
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
                    range: 5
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
            for (mobile, direction) in wander.due_steps(&world, None, tick, |_, _| true) {
                assert_ne!(mobile, player, "players are never moved");
                let before = world
                    .mobile_snapshot(mobile)
                    .map_err(|e| e.to_string())?
                    .pos;
                let commands = step_commands(&world, mobile, direction);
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
