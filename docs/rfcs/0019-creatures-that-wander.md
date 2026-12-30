# RFC-0019: Creatures That Spawn and Wander

- **Status:** Accepted (2026-12-12)
- **Amended by:** [RFC-0020](0020-reflexes.md) §1 and §5 (a creature's `temper`, which a rule counts by; aggressive creatures in the default rules), [RFC-0023](0023-combat-and-death.md) §8 and §11 (loot; hits, stats, damage and skills from the rule), [RFC-0029](0029-poison-and-paralysis.md) §6 (a rule's poison), [RFC-0032](0032-taming-pets-and-mounts.md) §1 and §4 (a creature with a master is not counted by its rule; horses in the default rules), [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §5 (§3: a Labyrinth floor's creatures rise only as a cycle starts), [RFC-0053](0053-a-name-is-only-text.md) §3 (§3: a rule counts by key, facet and home tile), [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §2 and §3 (§1 and §3: creatures have a grade from 9 to 0 and one of six categories, and some rise only on a given day of the cycle)
- **Owner:** `uo-world` (spawn rules, wander planner, announcing moves), `uo-ecsr` (`Creature`, `SpawnCreature`), `uo-db` (storage, `CommandKind` 109), `uo-server` (`[[creatures]]`)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0014 (mobiles in view), the A* of `uo-data` (`ClientData::find_path`)

## Context

Until now every mobile in the world was a player's: a guest that lives as long as its session, or an account's character. Nothing moved unless a client asked it to. RFC-0018 plans minds for NPCs, from the `Inert` tier (a common animal, rules only) to heroes and gods; all of them first need mobiles the shard owns and moves by itself, in a way the op-log can explain and the command replay can re-run.

## Decision

### 1. The `Creature` component

> Amended by [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §2 and §3, accepted 2026-12-30, not built yet: creatures have a grade from 9 to 0 and one of six categories, and some rise only on a given day of the cycle.

`Creature { home: Point3D, range: u8 }` marks a mobile the shard plays by itself: it wanders within `range` tiles (Chebyshev) of `home`. It is world state: saved, logged as a fact and rewound with the creature (`ComponentKind::Creature`, stored as `{"home": {"x", "y", "z"}, "range"}`). A creature has no account and no session, and is not a prefab instance: it is a plain mobile with its own body, hue and name.

> Amended: `Creature` also holds a `temper` ([RFC-0020](0020-reflexes.md) §1) and the damage range of its blows ([RFC-0023](0023-combat-and-death.md) §11).

### 2. Spawning is a command

`GameCommand::SpawnCreature { name, body, hue, facet, at, home, range }` (`CommandKind` 109) spawns one creature on tile `at`, Z included. The spawner settles the tile (and its Z from terrain) before it makes the command, so a replay puts the creature in the same place whatever terrain the replaying build has. Its facts (spawn, components, `InFacet`) are logged like any mobile's; it has no actor.

### 3. Spawn rules

> Amended by [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §2 and §3, accepted 2026-12-30, not built yet: creatures have a grade from 9 to 0 and one of six categories, and some rise only on a given day of the cycle.

`ShardConfig::creatures` is a list of `CreatureSpawn { name, body, hue, facet, home, range, count, loot, stats }` (`[[creatures]]` tables in `uo-server.toml`; empty by default in `ShardConfig`, while `uo-server` gives a config with no `creatures` key a few rabbits and cats near the birth tile, so a fresh shard has something to fight, RFC-0023, and aggressive skeletons and zombies far from it, RFC-0020 §5). On the first tick after boot and then every `SPAWN_PERIOD` (200 ticks, 10 s), the spawner counts the living creatures of each rule (same home tile, facet, name and body) and spawns the missing ones. Each appears on a tile picked within the rule's range and the facet's edges, Z-snapped to terrain, or on the home tile when the picked one cannot be walked to from home within a small A* budget. A rule whose home tile has no place to stand spawns nothing and logs a warning. At most `MAX_SPAWNS_PER_TICK` (8) creatures appear in one tick; a rule still short after that is topped up on the next tick, so a boot or a large refill never holds up player commands. Changing a rule leaves the creatures of the old rule in the world.

> Amended by [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §5: on a Labyrinth floor the spawner tops nothing up; its creatures rise only as a cycle starts.

> Amended: a rule counts its creatures by home tile, temper, facet, name and body ([RFC-0020](0020-reflexes.md) §1) and leaves out a creature with a master ([RFC-0032](0032-taming-pets-and-mounts.md) §1). A rule may also hold loot and stats ([RFC-0023](0023-combat-and-death.md) §8 and §11) and a poison ([RFC-0029](0029-poison-and-paralysis.md) §6). The default rules have grown with those RFCs.

> Amended by [RFC-0053](0053-a-name-is-only-text.md) §3: a rule counts the creatures with its key, facet and home tile. The name, the body and the temper no longer tell whose they are.

### 4. Wandering

The wander planner (`creatures::Wander`) keeps one plan per creature, resting or walking. It is not world state: never saved or logged, and a restart starts every creature resting.

- A creature moves only while a player is within `WAKE_RANGE` (view range plus 6 tiles). Out there it keeps its plan and costs nothing: no path search, no op-log row.
- After a rest of 20 to 99 ticks it picks a goal within its range of home and searches a path there: `find_path` with a 256-node budget on terrain, a straight line on the flat world. No path, or none in budget, means another rest.
- At most `MAX_SEARCHES_PER_TICK` (4) searches run in one tick, so a crowd waking together never stalls the loop.
- A walking creature takes one step every `STEP_PERIOD` (8 ticks, 400 ms), a player's walking pace, as `GameCommand::Move`: a turn first when it faces elsewhere, then the step, exactly as a client's moves are applied (terrain checks included). A refused step ends the walk.
- Goals stay within range; the shortest path between two of them may cut a tile or two past it.

The planner's randomness is a hash of the serial and the tick, so the same world at the same tick plans the same walks. Replays do not depend on it: they re-run the logged `Move`s.

### 5. Players see them

Creatures sit in the spatial grid like any mobile, so a player entering the world gets a `0x78` for each one in view, and a new creature is shown to the players who have it in view. Every turn or step of a mobile, player or creature, goes through one announcement (`announce_move`): who stayed in view gets `0x77`, who came into view sees it arrive (`0x78`), who left view sees it removed (`0x1D`). A creature has no session, so it is only shown, never sent anything.

## Invariants

1. Creatures appear and move only through `SpawnCreature` and `Move` commands applied by `apply_command`; the planner and the spawner never touch the world.
2. Command replay re-runs creature commands like any other and reaches the same world (`replay::tests::creatures_spawn_and_walk_again_in_a_replay`).
3. No creature moves while no player is within `WAKE_RANGE` of it.
4. A creature never steps where a player could not (it walks through the same `resolve_step` rules).

## Alternatives rejected

- **A Flecs system that moves creatures inside `progress`.** Its steps would be facts with no command, so the op-log could not say why a rabbit moved, and the replay would have to run `progress` to reproduce them.
- **Saving walk plans in the world.** A plan is a few seconds of intent; keeping it in snapshots would grow every checkpoint for nothing a player can see.
- **Moving every creature all the time.** A thousand wandering creatures would be about 2,500 logged moves per second with nobody watching.

## Follow-ups

- Minds (RFC-0018 phase 1): the `Inert` tier is exactly this planner; higher tiers will give creatures goals other than "somewhere near home".
- ~~Reflexes: timid creatures run from players~~ ([RFC-0020](0020-reflexes.md)).
- ~~Notoriety for creatures~~ ([RFC-0027](0027-notoriety-and-guards.md) §1). Stats and vitals from the rule landed with RFC-0023 §11; combat and death with RFC-0023.
- Creatures blocking each other and players, and avoiding tiles another mobile stands on.
- Spawn rules stored in the world (placed by staff in game) instead of the config file.
