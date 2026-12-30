<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# uo-ecsr

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

Entity-Component-System-Relationship ("Not-a-Tree") RPG world backed by Flecs v4 (`flecs_ecs`).

## Files

| File | What it is |
| --- | --- |
| [`chemistry.rs`](../../../crates/uo-ecsr/src/chemistry.rs) | Multiplicative material physics & forensic terrain marks ([RFC-0006](../../rfcs/0006-design-pillars.md) Pillar B1, [RFC-0009](../../rfcs/0009-terrain-cells-biomes.md)). |
| [`chemistry/burns.rs`](../../../crates/uo-ecsr/src/chemistry/burns.rs) | Burns: what the heat of burning matter does to the bodies near it ([RFC-0067](../../rfcs/0067-one-language-for-places.md), Emenda 4). |
| [`command.rs`](../../../crates/uo-ecsr/src/command.rs) | Commands: the world-changing intents the shard loop applies at tick boundaries ([RFC-0008](../../rfcs/0008-op-log-ledger.md)). |
| [`command/combat.rs`](../../../crates/uo-ecsr/src/command/combat.rs) | The commands of fighting ([RFC-0023](../../rfcs/0023-combat-and-death.md)), poison ([RFC-0029](../../rfcs/0029-poison-and-paralysis.md)) and lying knocked out ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6). |
| [`command/creature.rs`](../../../crates/uo-ecsr/src/command/creature.rs) | The commands on creatures and townspeople ([RFC-0019](../../rfcs/0019-creatures-that-wander.md), [RFC-0026](../../rfcs/0026-people-and-vendors.md)), and on pets, mounts and stables ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md)). |
| [`command/economy.rs`](../../../crates/uo-ecsr/src/command/economy.rs) | The commands of the economy: vendors ([RFC-0026](../../rfcs/0026-people-and-vendors.md)), gathering and crafts ([RFC-0028](../../rfcs/0028-gathering-and-crafting.md)), trade between players ([RFC-0030](../../rfcs/0030-secure-trade-and-parties.md)), taxes and repairs ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md)). |
| [`command/labyrinth.rs`](../../../crates/uo-ecsr/src/command/labyrinth.rs) | The commands of the Labyrinth: its cycles, floors, gates and rifts ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1–3). |
| [`command/litter.rs`](../../../crates/uo-ecsr/src/command/litter.rs) | The commands on what players leave on the ground ([RFC-0021](../../rfcs/0021-items-on-the-ground.md) §6). |
| [`command/physical.rs`](../../../crates/uo-ecsr/src/command/physical.rs) | What `GameCommand::PerformAction` does: the physical verbs ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §3). |
| [`command/structure.rs`](../../../crates/uo-ecsr/src/command/structure.rs) | The commands on buildings of rooms ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4), and the first domain of `GameCommand` with an enum of its own: what `uo-db` stores of them is in its `oplog/structures.rs`, and what they do to the world in `uo-world`'s `structures.rs`. |
| [`components.rs`](../../../crates/uo-ecsr/src/components.rs) | Flecs v4 components and Entity-Entity relationship markers for `dss`. |
| [`components/essences.rs`](../../../crates/uo-ecsr/src/components/essences.rs) | Dungeon and Stone: essences and stones ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3). |
| [`components/explorers.rs`](../../../crates/uo-ecsr/src/components/explorers.rs) | Dungeon and Stone: explorers, knockouts and permadeath ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3, §6). |
| [`components/floor_plan.rs`](../../../crates/uo-ecsr/src/components/floor_plan.rs) | The plan of a floor ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1): chambers and the openings between them. Each is a non-wire entity with a `Name` and an `(InFacet, _)` pair, and `(Space, ConnectedVia, Opening)` is the graph. |
| [`components/labyrinth.rs`](../../../crates/uo-ecsr/src/components/labyrinth.rs) | Dungeon and Stone: the Labyrinth's cycle and its portals ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2–3). |
| [`components/litter.rs`](../../../crates/uo-ecsr/src/components/litter.rs) | What a player leaves on the ground ([RFC-0021](../../rfcs/0021-items-on-the-ground.md) §6). |
| [`components/structures.rs`](../../../crates/uo-ecsr/src/components/structures.rs) | A building of rooms, alive in the world ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). The building, its cells, its walls and its portals are non-wire entities: `(cell \| wall \| portal, PartOfStructure, building)`, `(cell, BoundedBy, wall)`, `(portal, HostedIn, wall)` and `(portal, Connects, cell)` are the graph that sound, smoke and steps travel. |
| [`fact.rs`](../../../crates/uo-ecsr/src/fact.rs) | Facts: the semantic state changes an `EcsrWorld` makes, recorded for the op-log ([RFC-0008](../../rfcs/0008-op-log-ledger.md)). |
| [`lib.rs`](../../../crates/uo-ecsr/src/lib.rs) | Entity-Component-System-Relationship ("Not-a-Tree") RPG world backed by Flecs v4 (`flecs_ecs`). |
| [`snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs) | Lossless, wire-free, serde-free snapshot of an `EcsrWorld`. |
| [`spatial.rs`](../../../crates/uo-ecsr/src/spatial.rs) | 16x16-tile spatial grid: the index behind range and area-of-interest queries. |
| [`spatial_query.rs`](../../../crates/uo-ecsr/src/spatial_query.rs) | Domain port for read-only spatial queries over standing structures. |
| [`tales.rs`](../../../crates/uo-ecsr/src/tales.rs) | Tales ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md) §7): what people say, kept apart from what happened. A tale is an entity that names no deed, so nothing can check it; what a listener makes of one follows from whose word it goes back to. |
| [`visibility.rs`](../../../crates/uo-ecsr/src/visibility.rs) | Per-session known-set differ used to drive area-of-interest updates. |
| [`world/atmosphere.rs`](../../../crates/uo-ecsr/src/world/atmosphere.rs) | Smoke, heat and fire in the rooms of a building ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4): injecting them, spreading them through portals and walls, settling back to ambient air, and flammable walls catching fire. |
| [`world/barriers.rs`](../../../crates/uo-ecsr/src/world/barriers.rs) | What stands in the way ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1): fallen rock, a barricade. Each piece is an item on a tile of its own, made of something, so whatever breaks matter clears the way (`EcsrWorld::apply_stimulus`). |
| [`world/body_scale.rs`](../../../crates/uo-ecsr/src/world/body_scale.rs) | Body scale and narrow-passage rules ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §1, [RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md)). |
| [`world/characters.rs`](../../../crates/uo-ecsr/src/world/characters.rs) | Player characters ([RFC-0012](../../rfcs/0012-accounts-and-characters.md)): spawning, logging in and out, deleting. |
| [`world/chronicle.rs`](../../../crates/uo-ecsr/src/world/chronicle.rs) | Chronicle books: what the chronicler writes into the world. |
| [`world/combat.rs`](../../../crates/uo-ecsr/src/world/combat.rs) | Combat and death ([RFC-0023](../../rfcs/0023-combat-and-death.md)): hostility, combatants, hits and vitals, death, corpses, murders and poison. |
| [`world/creatures.rs`](../../../crates/uo-ecsr/src/world/creatures.rs) | Creatures, pets and mounts ([RFC-0019](../../rfcs/0019-creatures-that-wander.md), [RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md)). |
| [`world/documents.rs`](../../../crates/uo-ecsr/src/world/documents.rs) | Documents and claims: issuing, sealing, forging and inspecting physical proofs. |
| [`world/doors.rs`](../../../crates/uo-ecsr/src/world/doors.rs) | Doors ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1). A leaf that is shut is a barrier in its doorway (`super::barriers`), so nobody passes it or sees past it, and whatever breaks matter breaks it. One that is open leans aside and is in nobody's way. |
| [`world/drag.rs`](../../../crates/uo-ecsr/src/world/drag.rs) | Dragging ([RFC-0021](../../rfcs/0021-items-on-the-ground.md)): lifting an item into a player's hand and dropping it on the ground, in a container, on a stack or on the body. |
| [`world/economy.rs`](../../../crates/uo-ecsr/src/world/economy.rs) | Exchanges: vendors, crafting, gathering and secure trades. |
| [`world/entities.rs`](../../../crates/uo-ecsr/src/world/entities.rs) | Entity plumbing every domain builds on: lookups, spawning and despawning entities, components and `(Relationship, Target)` pairs, and the spatial grid's sync. |
| [`world/epitaphs.rs`](../../../crates/uo-ecsr/src/world/epitaphs.rs) | What an account keeps of its explorers dead for good ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.3): their epitaphs and the species they knew. |
| [`world/essences.rs`](../../../crates/uo-ecsr/src/world/essences.rs) | Essences and stones ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3): the essences creatures leave behind, the explorers who absorb and tame them, and the magic and fragment stones. |
| [`world/explorers.rs`](../../../crates/uo-ecsr/src/world/explorers.rs) | Explorers ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3, §6): Dungeon-and-Stone progression, the three knockout charges, `Downed`, `Permadead`, the execution cooldown, and first kills per species. |
| [`world/floor_plan.rs`](../../../crates/uo-ecsr/src/world/floor_plan.rs) | The plan of a floor, alive in the world ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1): its chambers, its openings and `(Space, ConnectedVia, Opening)`, and how a sound finds its way through them ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §2). |
| [`world/grapple.rs`](../../../crates/uo-ecsr/src/world/grapple.rs) | `Grapple` ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §3): one mobile holds another where it stands. |
| [`world/items.rs`](../../../crates/uo-ecsr/src/world/items.rs) | Items ([RFC-0021](../../rfcs/0021-items-on-the-ground.md)): spawning them, where they are (ground, container, worn), stacks and amounts. |
| [`world/labyrinth.rs`](../../../crates/uo-ecsr/src/world/labyrinth.rs) | The Labyrinth's cycle ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2–3): the cycle itself, the Blue and Red portals on the Dimensional Plaza, the rule of each floor, and how each explorer came in. |
| [`world/litter.rs`](../../../crates/uo-ecsr/src/world/litter.rs) | What players leave on the ground ([RFC-0021](../../rfcs/0021-items-on-the-ground.md) §6): the time each thing has left, in the order they are due, and what is kept for good. |
| [`world/miasma.rs`](../../../crates/uo-ecsr/src/world/miasma.rs) | The witch's miasma ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §7 front 15): the antidote that keeps it off a mobile. Where the air is grey and what it does is the shard's to say. |
| [`world/minds.rs`](../../../crates/uo-ecsr/src/world/minds.rs) | Minds ([RFC-0018](../../rfcs/0018-minds-off-the-tick.md)): which entities think, and at what tier. |
| [`world/mirror.rs`](../../../crates/uo-ecsr/src/world/mirror.rs) | The Mirror World: spirits, entanglement and resonance. |
| [`world/mobiles.rs`](../../../crates/uo-ecsr/src/world/mobiles.rs) | Mobiles: bodies, stats, position and movement, view queries, war mode, hiding and hunger. |
| [`world/mod.rs`](../../../crates/uo-ecsr/src/world/mod.rs) | Flecs v4 world wrapper implementing Not-a-Tree relational RPG operations and Serial indexing. |
| [`world/observers.rs`](../../../crates/uo-ecsr/src/world/observers.rs) | Observers that keep derived indexes current ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §4.2). |
| [`world/persistence.rs`](../../../crates/uo-ecsr/src/world/persistence.rs) | Snapshots: the lossless `WorldSnapshot` a world saves to and loads from. |
| [`world/physical_verbs.rs`](../../../crates/uo-ecsr/src/world/physical_verbs.rs) | Universal physical verbs: `Throw`, `Shove`, `Scrutinize`, `Leap` and `Taunt` ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §3). |
| [`world/prefabs.rs`](../../../crates/uo-ecsr/src/world/prefabs.rs) | Prefabs and item types ([RFC-0021](../../rfcs/0021-items-on-the-ground.md)): `IsA` templates the shard defines from its config. |
| [`world/queries.rs`](../../../crates/uo-ecsr/src/world/queries.rs) | Queries built once, when the world is made ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §4.1). |
| [`world/repairs.rs`](../../../crates/uo-ecsr/src/world/repairs.rs) | What a blacksmith does to worn metal gear ([RFC-0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) §4): its lost integrity comes back for magic stones, in one step. |
| [`world/rests.rs`](../../../crates/uo-ecsr/src/world/rests.rs) | Rests at an inn ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.2). An explorer's `InnRest` is world state, as the hours it has rested are hours its player spent: a restart keeps them, and so does logging out, which only pauses the rest. How long a rest takes, where one rests and what it gives back are the shard's rules. |
| [`world/skills.rs`](../../../crates/uo-ecsr/src/world/skills.rs) | Skills and stats ([RFC-0015](../../rfcs/0015-skills.md)): values, locks and gains. |
| [`world/social.rs`](../../../crates/uo-ecsr/src/world/social.rs) | Social relations ([RFC-0006](../../rfcs/0006-design-pillars.md)): factions, collectives, crises, knowledge, opinions, debts and renown. |
| [`world/stables.rs`](../../../crates/uo-ecsr/src/world/stables.rs) | Stables and pets' names ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §5 and §6). |
| [`world/structures.rs`](../../../crates/uo-ecsr/src/world/structures.rs) | Buildings of rooms in the world ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4): raising one from its compiled plan, working its doors, breaking its walls, and what its graph of rooms and portals lets through. |
| [`world/structures/index.rs`](../../../crates/uo-ecsr/src/world/structures/index.rs) | Observer-maintained BIM-lite footprint and room occupancy spatial index ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md)). |
| [`world/systems.rs`](../../../crates/uo-ecsr/src/world/systems.rs) | Flecs systems that plan without mutating ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §4.3, the planner-in-ECS pattern). |
| [`world/tales.rs`](../../../crates/uo-ecsr/src/world/tales.rs) | Tales in the world ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md) §7): who tells whom, and what each listener makes of it. |
| [`world/taxes.rs`](../../../crates/uo-ecsr/src/world/taxes.rs) | The annual residence tax ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §9): the Crown assesses each explorer once a residence year, and the debt is a `(Owes, polity)` pair paid down in magic stones. |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `chemistry.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_ELECTRIC_HOPS` | `16` | Maximum Chebyshev hops an electric chain may propagate in a single discharge. |
| `MIN_ELECTRIC_ARC_ENERGY` | `50` | Minimum electrical energy required to jump to an adjacent tile. |
| `MIN_CONDUCTIVE_TILE` | `250` | Minimum tile conductance (`0..=1000`) needed to sustain onward electric propagation. |
| `MAX_CONTAINMENT_DEPTH` | `32` | Maximum containment hops when walking `ContainedIn` ancestors. |
| `IGNITION_SCORE_THRESHOLD` | `90` | Multiplicative threshold above which heated flammable matter ignites. |
| `HEAT_REACH` | `1` | How many tiles away the heat of what burns still reaches. |
| `HEAT_HEIGHT` | `10` | How far up and down it does not reach any more, nor does water that is thrown: half a storey, which is 20 high ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §3). So what burns on a table heats what lies on the floor by it, and nothing on the storey above. |
| `MIASMA_SPREAD_MIN_INTENSITY` | `350` | Minimum `MiasmaResidue` mark intensity required to spread to cardinal neighbor tiles. |
| `MIASMA_BITE_MIN_INTENSITY` | `200` | Minimum `MiasmaResidue` mark intensity that eats into what lies in it. |

### `chemistry/burns.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `HEAT_PER_HIT` | `50` | Heat that takes one hit from a bare body each time: a burning oak chest takes 5 on its tile and 2 beside it. |
| `MOST_HEAT` | `10 * HEAT_PER_HIT` | The most heat a body takes, however much burns around it: 10 hits each time, as in the worst air, so that 100 hits last the 10 s that [RFC-0067](../../rfcs/0067-one-language-for-places.md) gives to flee. |

### `components.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `OPINION_MIN` | `-1000` | Minimum signed opinion score (`-1000`). |
| `OPINION_MAX` | `1000` | Maximum signed opinion score (`1000`). |
| `FIXED_WEIGHT` | `255` | The `Weight` of an item that nobody can move, as the client's tiledata marks its own. |
| `HUNGER_MAX` | `20` | The most a mobile can eat: it is full (ModernUO `Mobile.Hunger`). |
| `POISON_LEVEL_MAX` | `4` | The strongest poison there is: Lethal (ModernUO `Poison.Lethal`, level 4). |
| `AMBIENT_TEMPERATURE_C` | `20` | Ambient room temperature in degrees Celsius. |
| `MATERIAL_SCALE_MAX` | `1000` | Upper bound of normalized material properties, wetness, contamination, and mark intensity. |
| `REPAIR_PER_STONE` | `50` | Integrity a blacksmith gives back for one magic stone ([RFC-0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) §4). Provisional. |

### `components/essences.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `ESSENCE_TAMING_MAX` | `1000` | Most taming progress an absorbed essence reaches ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1). |
| `GRADE_HIGHEST` | `1` | Highest grade of a creature, its essence and its stones. |
| `GRADE_LOWEST` | `10` | Lowest grade of a creature, its essence and its stones. |

### `components/explorers.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `KNOCKOUT_CHARGES_DEFAULT` | `3` | Knockout charges a new explorer starts with and can hold ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6): three falls are survived, the fourth is permanent. |
| `DOWNED_TICKS` | `900` | How long a knocked-out mobile stays down before it may wake by itself: 45 s at 20 Hz ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.1). |
| `EXECUTE_COOLDOWN_TICKS` | `1_728_000` | How long a downed victim cannot be executed again after an execution: 24 real hours at 20 Hz ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.1), so one body cannot be drained of several charges in a row. |

### `components/labyrinth.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BLUE_CLOSES_TICKS` | `12_000` | Ticks after a cycle's start at which the Blue portal closes: 10 minutes at 20 Hz ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2.2). |
| `RED_OPENS_TICKS` | `60_000` | Ticks after a cycle's start at which the Red portal opens: 50 minutes. |
| `RED_CLOSES_TICKS` | `72_000` | Ticks after a cycle's start at which the Red portal closes: 60 minutes. |
| `FLOOR1_EXPULSION_TICKS` | `144_000` | Ticks after a cycle's start at which the first floor closes and expels everyone on it: 120 minutes. |
| `DESCENT_OPENS_TICKS` | `72_000` | Ticks after a cycle's start at which the first floor's ways down to the second open: 60 minutes, as the Red portal closes (provisional, [RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.3). They close with the first floor. |
| `FLOOR2_EXPULSION_TICKS` | `216_000` | Ticks after a cycle's start at which the second floor closes and expels everyone on it: 180 minutes ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2.2), an hour after the first floor. |

### `components/structures.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `TILE_Q` | `4` | Quanta along the side of a tile. |
| `AMBIENT_HEAT_MILLI_C` | `20_000` | Ambient indoor air temperature in millidegrees Celsius (`20.000 °C`). |
| `IGNITION_HEAT_MILLI_C` | `250_000` | Room temperature at which flammable walls begin to char and burn (`250.000 °C`). |
| `SMOKE_HAZARD_THRESHOLD` | `5_000` | Smoke concentration at or above which living mobiles suffer suffocation damage ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) Cycle 9). |
| `SMOKE_WARNING_THRESHOLD` | `1_000` | Smoke concentration at or above which occupants are warned to flee ([RFC-0067](../../rfcs/0067-one-language-for-places.md) Cycle 22). |
| `HEAT_HAZARD_MILLI_C` | `65_000` | Room temperature (`65.0 °C`) at or above which living mobiles suffer heat damage ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) Cycle 9). |
| `HEAT_WARNING_MILLI_C` | `45_000` | Room temperature (`45.0 °C`) at or above which occupants are warned to flee ([RFC-0067](../../rfcs/0067-one-language-for-places.md) Cycle 22). |
| `ATMOSPHERE_HAZARD_INTERVAL_TICKS` | `20` | Ticks between smoke/heat hazard damage ticks (1 s at 20 TPS, [RFC-0067](../../rfcs/0067-one-language-for-places.md) Cycle 22). |
| `PASSABLE` | `(4, 1_800)` | The narrowest and the lowest way through that a person fits. |

### `snapshot.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SNAPSHOT_FORMAT_VERSION` | `2` | Snapshot format version carried by `WorldSnapshot::format_version`. |

### `spatial.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `CELL_SIZE` | `16` | Side length, in tiles, of one `SpatialGrid` cell. |
| `BODY_HEIGHT` | `16` | How high a body stands. Two things that far apart on a tile are on two storeys: a door bars nobody on the one above it. |

### `tales.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_VOICES` | `8` | The most voices a `Holding` remembers. |
| `STRANGER_WEIGHT` | `1` | What the word of a stranger weighs. |
| `NEIGHBOUR_WEIGHT` | `2` | What the word of someone the listener knows, or shares a collective with, weighs. |
| `INSTITUTION_WEIGHT` | `3` | What the word of an institution of the listener's community weighs: whoever founded a collective they share, or is an officer of it. One's own word weighs as much. |
| `CONVICTION` | `3` | From here on a listener holds a tale for true (`crate::EcsrWorld::conviction`). |
| `TALES_TO_DOUBT` | `2` | Whoever backs this many tales a listener turned against has no word left with it. |

### `world/atmosphere.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `DRAUGHT_DM` | `5` | How far air moves through a clear hole in one step of `Structure::spread_gas`, in decimetres. |
| `MIN_HEAT_MILLI_C` | `-50_000` | Lower bound on simulated room temperature (`-50.000 °C`). |
| `MAX_HEAT_MILLI_C` | `1_000_000` | Upper bound on simulated room temperature (`1_000.000 °C`). |
| `FIRE_HEAT_CAP_MILLI_C` | `600_000` | Temperature cap reached by self-sustaining wall combustion (`600.000 °C`). |
| `BURNS_FOR` | `100` | The fewest steps a whole wall takes to burn through, however hot it is: 5 s, for whoever is inside to flee ([RFC-0067](../../rfcs/0067-one-language-for-places.md), cycle 22). |

### `world/essences.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `ESSENCE_CAST_COOLDOWN_TICKS` | `40` | How long an explorer must wait between essence active casts: 2 seconds at 20 Hz. |
| `ESSENCE_CAST_RANGE` | `8` | Maximum range (Chebyshev tiles) of a targeted essence active. |
| `ESSENCE_CAST_TAMING_GAIN` | `50` | Default taming progress gained when casting an essence active. |

### `world/grapple.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `GRAPPLE_STAMINA` | `15` | Stamina a `Grapple` costs as it takes hold. |
| `HOLD_STAMINA` | `8` | Stamina each second of holding an equal costs; holding someone weaker costs less. |

### `world/labyrinth.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `PORTAL_GRAPHIC` | `0x0F6C` | The art of a portal: the moongate's. |
| `BLUE_PORTAL_HUE` | `0x0063` | The hue of the Blue portal. |
| `RED_PORTAL_HUE` | `0x0021` | The hue of the Red portal. |
| `DESCENT_HUE` | `0x0489` | The hue of a way down to the next floor (provisional, [RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.3). |
| `RIFT_PORTAL_HUE` | `0x0485` | The hue of a rift. |
| `RIFT_EXIT_HUE` | `0x0481` | The hue of both ends of the way out of a rift. |

### `world/mod.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_SEAL_QUALITY` | `1000` | Maximum forged seal craftsmanship quality (`0..=1000`, matching UO skill scale). |
| `CORPSE_GRAPHIC` | `0x2006` | The graphic of a corpse ([RFC-0023](../../rfcs/0023-combat-and-death.md)); its amount is the body of the mobile that fell. |
| `DEATH_ROBE_GRAPHIC` | `0x204E` | The graphic of the robe a ghost wears ([RFC-0023](../../rfcs/0023-combat-and-death.md)). |
| `GHOST_BODY_MALE` | `0x192` | The ghost body of a male character. |
| `GHOST_BODY_FEMALE` | `0x193` | The ghost body of a female character. |
| `MAX_STACK` | `60_000` | Most units one stack holds (ModernUO's `Item.MaxAmount` before it was raised past `u16`). |
| `MAX_CONTAINER_DEPTH` | `128` | Most containers walked up from an item (`ContainedIn` is acyclic; this only bounds a walk). |

### `world/physical_verbs.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BASE_MOBILE_WEIGHT` | `140` | Default mobile weight (in stones) at `BodyScale = 100%`. Scales quadratically with `BodyScale`: a `70%` goblin weighs `68`, a `100%` human `140`, and a `180%` giant `453`. |
| `THROW_BASE_RANGE` | `4` | Base throw distance in Chebyshev tiles for a `100%` actor with `0.0` Throwing skill. |
| `THROW_MAX_RANGE` | `10` | Hard upper bound on throw distance in Chebyshev tiles. |
| `SCRUTINIZE_MAX_RANGE` | `12` | Maximum Chebyshev range for `Scrutinize` (within `uo_data::MAX_LOS_RANGE`). |
| `LEAP_RANGE` | `[2, 3]` | Fewest and most Chebyshev tiles a leap covers; one is a step. |
| `LEAP_STAMINA` | `5` | Stamina a leap costs for each tile of it. |
| `TAUNT_RANGE` | `8` | Maximum Chebyshev range of a `Taunt`. |
| `TAUNT_STAMINA` | `10` | Stamina a `Taunt` costs. |
| `DEFAULT_STRENGTH` | `50` | Default strength assumed when a mobile has no `Stats` component. |

### `world/stables.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `PET_NAME_MAX` | `16` | The most letters a pet's name has (ModernUO `NameVerification.ValidatePetName`). |

### `world/structures.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `REACH_Q` | `1 << 16` | No plan reaches farther from its origin than this, in quanta: past any facet, and far from where whole numbers run out. |
| `BREACH_Q` | `(4, 6)` | The narrowest and the widest hole a broken wall gets, in quanta. |
| `BREACH_HEAD_MM` | `2_000` | How high the hole reaches, in millimetres. |

### `world/structures/index.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `STRUCTURE_CHUNK_SHIFT` | `5` | Chunk shift (`2^5 = 32` tiles) for the observer-maintained BIM-lite footprint index. |
