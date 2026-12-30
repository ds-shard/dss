# RFC-0020: Reflexes — Creatures That Notice Players

- **Status:** Accepted (2026-12-12)
- **Amends:** [RFC-0019](0019-creatures-that-wander.md) §1 and §3 (a creature's `temper`, which a rule counts by; aggressive creatures in the default rules)
- **Amended by:** [RFC-0027](0027-notoriety-and-guards.md) §7 (a fourth temper, `Guard`), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1 (no default rules), [RFC-0051](0051-threat-and-how-creatures-fight.md) §3 (whom an aggressive creature picks), [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §3 (§5: how the abyssal creatures of a cycle's end and bosses with phases behave)
- **Owner:** `uo-world` (wake queue in the wander planner, fleeing), `uo-ecsr` (`Temper`), `uo-db` (storage), `uo-server` (`temper` key)
- **Depends on:** RFC-0018 §2 (wake-ups, not polling), RFC-0019 (creatures, the wander planner)

## Context

RFC-0019 gave the shard creatures that wander, but they pay no mind to anyone: a player can walk up to a rabbit and it keeps grazing. RFC-0018 plans minds that think when something wakes them, never by polling. This RFC is the first slice of that: a rule-only reaction (the `Inert` tier's "rules only"), woken by the moves the shard already handles, so the wake-up machinery is real before any model is plugged in.

## Decision

### 1. A temper on every creature

`Creature` gains `temper: Temper`, `Calm` (the default) or `Timid`. It is world state like the rest of the component. Its JSON (`{"home", "range", "temper": "timid"}`) leaves `temper` out for a calm creature, so rows written before this RFC read as calm. `SpawnCreature` (`CommandKind` 109) carries the temper the same way. A spawn rule's temper is part of what a rule counts as its own, with home, facet, name and body.

> Amended: §5 below adds `Aggressive`, and [RFC-0027](0027-notoriety-and-guards.md) §7 adds `Guard`, which spawn rules may not use.

### 2. Wakes come from moves, not polls

When a player moves or enters the world, or a timid creature steps, the shard asks `creatures::startled_by` which timid creatures and players are now within `FLEE_RANGE` (4 tiles) of each other, through the spatial grid. Each pair goes into the planner's wake queue (`Wander::startle`). The queue follows RFC-0018 §2:

- it is not world state: never saved, logged or replayed;
- it holds at most one entry per creature (the newest player that startled it), so it is bounded by the number of creatures;
- marking a creature never touches the world.

A creature already running away is not queued again.

### 3. Serving a wake

On the next tick the planner serves every queued wake, by serial, before any creature's ordinary wander search, sharing the wander's `MAX_SEARCHES_PER_TICK` path searches; a wake the budget leaves waits a tick. A wake is stale, and dropped, when the player is gone, logged out (an offline character keeps its place but leaves the spatial grid) or no longer within `FLEE_RANGE` (RFC-0018 §5's re-check, on the planner's side).

A served wake ranks the eight tiles `FLEE_DISTANCE` (6) away in each direction, kept within the creature's home range plus that distance and inside the facet, furthest from the player first, and tries them in that order, one path search each, until one is reachable; if none is within the budget the wake is dropped. A creature with no tile further than where it stands is cornered and stays. It then runs there: one step every `RUN_PERIOD` (4 ticks, a player's running pace), each a logged `Move` with `running: true`. When the run ends it rests and its next wander goal brings it back towards home.

### 4. Nothing new in the log

Fleeing adds no command kind: the creature's steps are `Move` commands like any other, so replay re-runs them without the planner (RFC-0008 invariant 2).

### 5. Aggressive creatures (2026-12-16)

> Amended by [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §3, accepted 2026-12-30, not built yet: how the abyssal creatures of a cycle's end and bosses with phases behave.

A third temper, `Aggressive` (`"aggressive"` in config, JSON and the op-log), is the reflex combat (RFC-0023) made possible: the creature goes for a living player who comes near.

- **Wakes** come from the same moves and entries as §2: `creatures::provoked_by` pairs every aggressive creature with no combatant within `AGGRO_RANGE` (8 tiles) of a player who moved or entered, or an aggressive creature that stepped with the nearest living player in that range (lowest serial on a tie). A ghost provokes nobody and is never picked, and neither is a player behind a wall: with terrain loaded, the two must see each other (`ClientData::mobiles_see`).
- **The queue** is the combat planner's (`Combat::provoke`), with the same rules as §2: not world state, one entry per creature (the newest player), so bounded by the creatures.
- **Serving:** at the start of the next tick's combat, each queued pair is re-checked (creature still aggressive, alive and idle; player online, alive, on its facet and within `AGGRO_RANGE`) and served by a logged `Attack` command. From there the fight is RFC-0023's: the creature chases at running pace, swings, and gives up past `CHASE_RANGE` (12 tiles).
  > Amended by [RFC-0051](0051-threat-and-how-creatures-fight.md) §3: the pair only wakes the creature, which then goes for whom it wants most of those it sees.
- **Fighting back:** an aggressive creature struck while idle fights back, as a calm one does.
- **Defaults:** a shard with no `creatures` key also keeps three skeletons and two zombies in Britain's cemetery (1367, 1474), about 150 tiles from the birth tile, so nothing aggressive waits where characters are born.
  > The default rules have grown since: a giant spider joins the cemetery ([RFC-0029](0029-poison-and-paralysis.md) §6) and two calm horses wait near the birth tile ([RFC-0032](0032-taming-pets-and-mounts.md) §4).
  > Amended by [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1: there are no default rules any more. A shard plays the creatures of its own land and those its config lists.

Nothing new in the log: provoking adds no command kind.

## Alternatives rejected

- **Scanning for players near every timid creature each tick:** the polling RFC-0018 rules out, and wasted work while nobody is near.
- **A `Mind` component now:** no tier above `Inert` exists yet, so it would hold nothing. It comes with RFC-0018 phase 1, and the wake queue here is the seed of its scheduler.

## Follow-ups

- More tempers: curious (follows at a distance).
- Wakes from the tick's facts (RFC-0018 §2) once minds need more than moves.
