# RFC-0019: Creatures That Spawn and Wander

- **Status:** Accepted (2026-12-12)
- **Owner:** `uo-world` (spawn rules, wander planner, announcing moves), `uo-ecsr` (`Creature`, `SpawnCreature`), `uo-db` (storage, `CommandKind` 109), `uo-server` (`[[creatures]]`)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0014 (mobiles in view), the A* of `uo-data` (`ClientData::find_path`)

## Context

Until now every mobile in the world was a player's: a guest that lives as long as its session, or an account's character. Nothing moved unless a client asked it to. RFC-0018 plans minds for NPCs, from the `Inert` tier (a common animal, rules only) to heroes and gods; all of them first need mobiles the shard owns and moves by itself, in a way the op-log can explain and the command replay can re-run.

## Decision

### 1. The `Creature` component

`Creature { home: Point3D, range: u8 }` marks a mobile the shard plays by itself: it wanders within `range` tiles (Chebyshev) of `home`. It is world state: saved, logged as a fact and rewound with the creature (`ComponentKind::Creature`, stored as `{"home": {"x", "y", "z"}, "range"}`). A creature has no account and no session, and is not a prefab instance: it is a plain mobile with its own body, hue and name.

### 2. Spawning is a command

`GameCommand::SpawnCreature { name, body, hue, facet, at, home, range }` (`CommandKind` 109) spawns one creature on tile `at`, Z included. The spawner settles the tile (and its Z from terrain) before it makes the command, so a replay puts the creature in the same place whatever terrain the replaying build has. Its facts (spawn, components, `InFacet`) are logged like any mobile's; it has no actor.

### 3. Spawn rules

`ShardConfig::creatures` is a list of `CreatureSpawn { name, body, hue, facet, home, range, count, loot, stats }` (`[[creatures]]` tables in `uo-server.toml`; empty by default in `ShardConfig`, while `uo-server` gives a config with no `creatures` key a few rabbits and cats near the birth tile, so a fresh shard has something to fight, RFC-0023, and aggressive skeletons and zombies far from it, RFC-0020 §5). On the first tick after boot and then every `SPAWN_PERIOD` (200 ticks, 10 s), the spawner counts the living creatures of each rule (same home tile, facet, name and body) and spawns the missing ones. Each appears on a tile picked within the rule's range and the facet's edges, Z-snapped to terrain, or on the home tile when the picked one cannot be walked to from home within a small A* budget. A rule whose home tile has no place to stand spawns nothing and logs a warning. At most `MAX_SPAWNS_PER_TICK` (8) creatures appear in one tick; a rule still short after that is topped up on the next tick, so a boot or a large refill never holds up player commands. Changing a rule leaves the creatures of the old rule in the world.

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
- Reflexes: timid creatures run from players (RFC-0020).
- Notoriety for creatures. Stats and vitals from the rule landed with RFC-0023 §9; combat and death with RFC-0023.
- Creatures blocking each other and players, and avoiding tiles another mobile stands on.
- Spawn rules stored in the world (placed by staff in game) instead of the config file.
