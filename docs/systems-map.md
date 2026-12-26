# Systems Map

A study map of every system in the shard, broken down into subsystems and then into their parts: what each stores, how it decides, when it runs, what it sends, how it is kept and replayed, what is missing, and what is still yours to decide.

- **Snapshot:** `main` at `06edf97`, 2026-12-17. The code owns every value quoted here (named in `code` with its file); when this map and the code disagree, the code is right. Rationale lives in the RFCs it links, world design in [`docs/design/`](design/README.md).
- **Not a decision record.** "To decide" lists open choices; nothing in this file settles them.

Each leaf uses the same fields:

| Field | Meaning |
| :--- | :--- |
| **Now** | What exists today |
| **Stores** | The state it keeps, and where |
| **Decides** | The rule or algorithm |
| **Timing** | When it runs, how often, with what budget |
| **Wire** | Packets it reads or sends |
| **Kept** | Saved, logged, replayed, or only in memory |
| **Gaps** | What is missing or known to be simplified |
| **To decide** | Questions to settle about what it should be |

## Overview

```
0  Runtime spine ........ tick loop, events, commands, facts, determinism
1  Network & sessions ... transport, handshake, crypto, framing, capabilities, session state
2  Accounts & characters  accounts, login guard, slots, creation, deletion, guests, online state
3  World model (ECSR) ... entities, serials, components, relations, prefabs, queries, snapshots
4  Space & terrain ...... facets, client data, terrain sources, walk physics, line of sight, terrain cells
5  Movement ............. position & facing, player steps, creature steps, turning, speed
6  Pathfinding .......... A*, its callers and budgets, chase, flee, wander goals
7  Perception & AOI ..... spatial grid, view range, who sees whom, wake ranges, speech range
8  Creatures ............ spawning, wandering, tempers & reflexes, sleeping
9  Minds ................ tiers, wake queue, digests, providers, budgets, actions, chronicler
10 Combat & death ....... war mode, targets, swings, hit & damage, weapons, armor, bodies, death, corpses, loot, resurrection
11 Character stats ...... stats, vitals, regeneration, skills, gains, status, notoriety
12 Items ................ item types, placements, ground items, containers, lift/drop/equip, claims, documents
13 Materials & chemistry  material properties, state, stimuli, terrain marks, mirror spirits
14 Social world ......... relations, collectives, crises
15 Speech ............... unicode speech
16 Persistence & time ... SQLite, snapshots, op-log, checkpoints, recovery, replay, rewind, branches, retention
17 Observability & perf . metrics, perf pipeline, bots, smoke
18 Operation & config ... uo-server, config file, seed accounts
19 Not built yet ........ parity fronts still open
```

---

## 0. Runtime spine

### 0.1 Tick loop

- **Now:** One single-threaded shard loop in `uo-world` (`ShardState::run_tick`, `crates/uo-world/src/lib.rs`).
- **Timing:** Fixed `ShardConfig::tick_interval` (default 50 ms, 20 Hz). When it falls behind wall time it runs up to `max_catch_up_ticks` back to back, then skips and logs the rest (RFC-0008 §1).
- **Decides (order inside a tick):** apply queued events in arrival order → items (`run_items`) → creatures (`run_creatures`) → combat (`run_combat`) → regeneration (`run_regen`) → chemistry (`run_chemistry`) → minds (`run_minds`) → Flecs `progress` → tick + 1 → write the op-log batch (`flush_tick`). Each phase is timed as a named metric (RFC-0022).
- **To decide:** whether planners keep running every tick or move to their own cadences; whether some phases move off the tick (RFC-0018).

### 0.2 Events, commands and facts

- **Now:** Network packets and password checks arrive as `ShardEvent`s in a queue and are applied only at tick boundaries. Every change to the world goes through a `GameCommand` (`crates/uo-ecsr/src/command.rs`, executed by `crates/uo-world/src/command.rs`). Each `EcsrWorld` mutator emits `Fact`s (`crates/uo-ecsr/src/fact.rs`).
- **Command kinds (51):** world entry and exit, `Move`, character create/delete, login/logout, skill locks and gains, stat gains, creature and item spawning, item types, worn items, war mode, `Attack`, `Strike`, `Resurrect`, `Regenerate`, `DecayCorpse`, `SpawnItemIn`, lift/drop/return/equip, mirror spirits and entanglement, stimuli and the chemistry tick, terrain marks, material prefabs, collectives, crises, social relations, minds (`AssignMind`, `SetMindTier`, `MindAct`), chronicles, and documents (issue, seal, forge, break seal, destroy, verify claim).
- **Fact kinds (10):** `Spawn`, `SpawnSocial`, `Despawn`, `SetComponent`, `RemoveComponent`, `AddRelation`, `RemoveRelation`, `DefineFaction`, `DefinePrefab`, `ReserveSerial`.
- **Kept:** Facts are the source of truth for state, commands for causality (RFC-0008). A fact names the command that caused it.
- **To decide:** which new mechanics need new command kinds, and which reuse existing ones.

### 0.3 Determinism rules

- **Now:** No `HashMap`/`HashSet` in `uo-ecsr` or `uo-world` (guarded by `cargo xtask guards`). Randomness is a hash of serial, tick and a per-system salt (SplitMix64 `mix` in `creatures.rs`; salts in `combat.rs`, `gains.rs`, `loot.rs`). Rolls happen once on the live shard and travel inside the command (a `Strike` carries its damage; `SpawnItemIn` carries its amount and spot), so a replay never rolls.
- **Gaps:** Planner state (wander plans, swing clocks, regen clocks, corpse decay clocks) lives only in memory. It is rebuilt after a restart, so a restart is not bit-identical to an uninterrupted run, only valid. What costs a player real time is not left there: a rest at an inn is world state (`InnRest`, RFC-0033 §6.2), and `crates/uo-world/src/tests/restarts.rs` stops the shard in each phase of the Labyrinth's cycle.
- **To decide:** whether planner state should become world state, to make restarts exact.

---

## 1. Network & sessions

### 1.1 Transport

- **Now:** `uo-net` (`crates/uo-net/src/server.rs`): tokio TCP with `TCP_NODELAY`, bounded event channel to the shard, bounded outbound queue per session (backpressure), handshake idle timeout. `NetConfig` holds bind address, encryption policy (unencrypted clients only by default, RFC-0036) and the limits.
- **To decide:** queue sizes and timeouts for the 100-player target; what happens to a session whose queue fills (drop, or disconnect).

### 1.2 Handshake state machine

- **Now:** `crates/uo-net/src/state.rs`, pure and socket-free. Handles the 21-byte `0xEF` seed and the raw 4-byte seed (a game relay AuthID, then `0x91`); refuses clients older than 7.0.18 (`MIN_CLIENT_VERSION`, RFC-0036) by their `0xEF` or `0xBD`, and a raw seed then `0x80` (a < 6.0.5.0 login); ClassicUO's same-socket reset after `0x8C`; detection of login encryption; table recalibration on `0xEF` and `0xBD`.
- **Login flow (seen by `uo-smoke`):** seed → `0x80` account login → `0xA8` server list → `0xA0` pick → `0x8C` relay with AuthID → new connection: AuthID + `0x91` → `0xB9` features + `0xA9` character list → `0x5D` pick (or `0xF8` create) → world entry (`0x1B`, `0xBF 0x08` facet, `0x20`, `0x55`, …).
- **To decide:** how strict to be with unknown AuthIDs (`dev_accept_any_auth`).

### 1.3 Crypto & compression

- **Now:** `uo-crypto`. Login XOR cipher with version-derived keys (C→S `0x80`, `0xA0` only). Game stream cipher: Twofish table XOR for C→S, MD5 of the first table for S→C. Static Huffman compression S→C only, from `0x91` on (AGENTS.md §3.4).
- **To decide:** nothing open; this is fixed by the client.

### 1.4 Framing & packet lengths

- **Now:** One table, `crates/uo-types/src/packet_table.rs`, calibrated by `ClientVersion` (`for_version` plus named constants for packets with two layouts). Dynamic lengths are rejected below 3 or above 65,535 bytes.
- **Codec:** `uo-protocol` (`codec.rs` reader/writer, `packets.rs` typed packets).
- **To decide:** how per-session layouts such as fine movement would enter the table (RFC-0031, suggested).

### 1.5 Capabilities

- **Now:** `crates/uo-types/src/capabilities.rs`: a `u32` bitset exchanged once after `0x91` as `0xBF 0x4E54` (RFC-0017 §3, which names the bits). The shard uses those in `SHARD_CAPABILITIES`. A client that announces nothing (the shard's headless tools) gets no answer and keeps the classic limits.
- **To decide:** which bit is next; fine movement would need one (RFC-0031).

### 1.6 Session state

- **Stores:** `session_to_serial`, `serial_to_session`, per-session `expected_move_seq`, account, client version (in `ShardState`, memory only).
- **To decide:** whether a dropped connection keeps its character in the world for a while (UO "linger") or leaves at once, as now.

---

## 2. Accounts & characters

### 2.1 Accounts and passwords

- **Now:** `uo-world/src/accounts.rs`, `uo-db/src/accounts.rs` (RFC-0012). Argon2id hashes, checked on tokio's blocking pool, never on the tick. With `auto_create_accounts`, an unknown name creates an account. Without a database, everyone is a guest whose character leaves with the session.
- **Login guard** (`login_guard.rs`, memory only, empty at each boot): at most `MAX_CHECKS_RUNNING` (4) checks at once; `MAX_FAILURES` (5) wrong passwords per account or address within `FAILURE_WINDOW` (10 min); `MAX_NEW_ACCOUNTS` (3) per address per `CREATION_WINDOW` (1 h).
- **To decide:** account recovery, roles (staff, players, agents), whether agents log in as accounts.

### 2.2 Character slots, creation, deletion

- **Now:** `CHARACTER_SLOTS` (5) in `0xA9` (RFC-0013). Creation goes through `appearance.rs`: body, hues, hair, stats and clothes are clipped to what the real creation screen could send. Starting skills from the chosen template; new fighters start with the weapon of their best fighting skill. `MAX_REFUSED_CHARACTER_REQUESTS` (3) refusals close the connection.
- **Kept:** `CreateCharacter` is logged with the settled look, so a replay builds the same character.
- **To decide:** starting kit, names policy.

### 2.3 Online state

- **Stores:** `PlayerCharacter { account, slot, online }`. An offline character keeps its `Position` but leaves the spatial grid, so nobody meets it. Characters left online are logged out at boot.
- **To decide:** whether offline characters stay physically in the world (could be robbed, found) or vanish.

---

## 3. World model (ECSR)

### 3.1 Entities and serials

- **Now:** Flecs v4 world wrapped by `EcsrWorld` (`crates/uo-ecsr/src/world.rs`). Every entity has a UO `Serial`; a `Serial ↔ Entity` index. Mobiles get serials from 1, items from `0x40000001`. Tags: `MobileTag`, `ItemTag`, `CollectiveTag`, `CrisisTag`.
- **To decide:** whether non-physical actants (collectives, crises, documents' issuers) keep consuming UO serials.

### 3.2 Components (`crates/uo-ecsr/src/components.rs`)

| Area | Components |
| :--- | :--- |
| Identity & looks | `SerialComponent`, `Name`, `Body`, `Hue` (the last three shared from prefabs until set) |
| Place | `Position(Point3D)`, `Facing { direction, running }` |
| Items | `EquipSlot(Layer)`, `LiftOrigin`, `Weight`, `Amount` |
| Character | `Stats`, `Vitals`, `WarMode { active, notoriety }`, `Skills([SkillValue; 58])`, `Dead`, `PlayerCharacter`, `Creature { home, range, temper }` |
| Materials | `MaterialProps`, `MaterialState`, `TerrainMark`, `MirrorSpirit` |
| Society | `Collective`, `Crisis`, `Mind`, `ChronicleEntry`, `ClaimRecord`, `AuthoritySeal` |

### 3.3 Relations

- **Now:** Flecs `(Relationship, Target)` pairs, never enums or class trees (AGENTS.md §3.5): `InFacet` (exclusive placement), `ContainedIn`, `EquippedBy`, `HeldBy` (cursor), `Targeting` (combatant), `HostileTo`, `AlliedWith`, `MemberOf`, `EntangledWith`, `Knows`, `Opinion(i16)`, `Owes(u32)`, `TradesWith`, `CollectiveMember(role)`, `BackedBy`, `IssuedBy`; `IsA` for prefabs.
- **To decide:** which relations should be exclusive, symmetric or carry data; how dense the social graph may get per mobile (RFC-0018 targets far more relations than a classic emulator).

### 3.4 Prefabs

- **Now:** Item types and the `Human` mobile template are prefabs; instances inherit `Name`, `Body`, `Hue`, `Weight` (`(OnInstantiate, Inherit)`, RFC-0021). An `Amount` exists only on stacks.
- **To decide:** prefab layering (a "sword" prefab under "weapon" under "metal object"?) versus flat types plus material properties.

### 3.5 Snapshots

- **Now:** `crates/uo-ecsr/src/snapshot.rs`: a lossless, ordered, serde-free `WorldSnapshot`; `uo-db` owns its JSON and table mapping.

---

## 4. Space & terrain

### 4.1 Facets and coordinates

- **Now:** `Facet` (Felucca 7168×4096, Trammel 7168×4096, Ilshenar 2304×1600, Malas 2560×2048, Tokuno 1448×1448, TerMur 1280×4096) and `Point3D { x: u16, y: u16, z: i8 }` in `uo-types`. Distances are Chebyshev (`chebyshev_distance`).
- **Since the snapshot:** the island is facet 0 (`open_rafdonia`, `crates/uo-world/src/boot.rs`). The Labyrinth's first floor is facet 1, the Crystal Cavern dug from `data/floors/`, with new tunnels and new insides to its chambers each cycle (`crates/uo-world/src/floor1.rs`, RFC-0045), with its first rift's citadel apart on the same facet (`crates/uo-world/src/rift.rs`); its second is facet 2, the open lands grown from `data/floors/` (`crates/uo-world/src/wilds.rs`).
- **Gaps:** floors 3 to 10, a new shape of the second each cycle, and more than ghouls in the echo of a cycle's deaths (RFC-0040 §3).
- **To decide:** the floors' and rifts' sizes, whether any are spherical (RFC-0031 §alternatives).

### 4.2 Client data

- **Now:** `uo-data`: UOP archives (`uop.rs`), `map*.mul` land blocks (8×8 tiles, column-major), statics (`staidx`/`statics`), `tiledata.mul` (32- or 64-bit flags, detected by size). Positional reads, block caches of `DEFAULT_BLOCK_CACHE_SIZE` (4096) blocks, zlib for UOP.
- **Gaps:** multis, art, animations, sounds and hues are not read; houses and boats do not exist.

### 4.3 Terrain sources

- **Now:** `TerrainSource` trait (`terrain.rs`): client files, the seeded integer fractal generator (`procgen.rs`, biomes from height), and copy-on-write `TerrainOverlay` edits with dirty blocks (`overlay.rs`). `writer.rs` exports any source back to client files, byte-identically, and `atlas.rs` draws any of them as pictures (RFC-0040 §5). Inside Rafdonia's walls, `rafdonia/city` lays out streets, some 2,700 furnished buildings, squares and gardens from `data/rafdonia/city.toml` and the seed (RFC-0040 §4); `townsfolk.rs` keeps its shops and public buildings.
- **Gaps:** the shard does not edit terrain at runtime yet; there are no simulated terrain cells yet, and they will be 8×8 (RFC-0033 §1, amending RFC-0009 §3).
- **Gaps in the city:** upper storeys are only seen from outside, doorways have no doors, and nobody lives in or owns the houses.
- **To decide:** how far procgen replaces authored maps.

### 4.4 Walk physics

- **Now:** `physics.rs`, a port of UOnyx's resolvers. Each tile becomes `WalkObject`s (land with its four corner heights, statics with flags `IMPASSABLE`, `SURFACE`, `BRIDGE`, `WET`). `MAX_STEP_HEIGHT` (2) climb per step without stairs; `MOBILE_HEIGHT` (16) headroom. Slopes use corner heights; bridges and stairs count half their height. A diagonal blocked at a corner may slide to the open side; the shard refuses that slide for players because the client predicted the diagonal (`command.rs` `resolve_terrain_step`).
- **Since the snapshot:** `resolve_leap` lands a leap of 2 or 3 tiles over what is no higher than `LEAP_CLEARANCE` (10) (RFC-0041 §3).
- **Gaps:** only terrain (land + statics) blocks. Mobiles and ground items never block a step.
- **To decide:** whether mobiles block each other (UO does, with exceptions for staff and ghosts); whether items like crates block; stamina cost of pushing through.

### 4.5 Line of sight

- **Now:** `los.rs`: symmetric 3D LOS (UOnyx, POL ordering), `EYE_HEIGHT` (16), `MAX_LOS_RANGE` (20).
- **Gaps:** in `uo-world` the physical verbs ask for it (`throw`, `scrutinize`, `taunt`, `grapple`), an essence cast at somebody (a creature's too), and an aggressive creature before it picks a player: blows, speech and view ignore walls.
- **To decide:** which other actions require LOS (melee, seeing hidden), and whether view itself should.

### 4.6 Terrain cells, biomes and marks (planned)

- **Now:** RFC-0009: seasons, climate and biomes as cell entities with tiles as a projection; deeds as sparse `TerrainMark`s. `TerrainMark` and the chemistry already exist (§13).
- **To decide:** everything in RFC-0009's open questions.

---

## 5. Movement

### 5.1 How a position is stored

- **Stores:** `Position(Point3D)` (tile and Z) plus the `(InFacet, facet)` pair; `Facing { direction, running }`. No sub-tile offset, no velocity.
- **Indexed:** every positioned, online entity is in `SpatialGrid` (§7.1). Items in containers or on a cursor have no position.
- **To decide:** sub-tile positions and 16 facings (RFC-0031, suggested).

### 5.2 Player steps

- **Now:** `handle_move_request` (`lib.rs`):
  1. The `0x02` sequence must equal `expected_move_seq` (wraps 255 → 1); otherwise `0x21` reject and the sequence resets to 0, as ClassicUO expects.
  2. `GameCommand::Move` runs: if the mobile already faces `direction`, terrain resolves the step (`resolve_step`, §4.4); otherwise it only turns.
  3. On success: `0x22` ack with notoriety, `0x77`/`0x78`/`0x1D` to everyone whose view changed, items entering and leaving view, resurrection if a ghost reached an ankh.
  4. `0x22` from the client (resync) is answered with `0x20` and a fresh sequence.
- **Gaps:** no speed check: the fast-walk key is ignored and there is no step timer for players, so a modified client could walk as fast as it sends. No stamina cost, no weight limit, no mobiles in the way.
- **To decide:** walk/run pacing for players (UO: 400 ms walk, 200 ms run on foot, half mounted) and how strictly to enforce it; stamina drain on running; overweight rules.

### 5.3 Creature steps

- **Now:** Creatures move through the same `GameCommand::Move` as players, built by `creatures::step_commands` (a turn first if facing elsewhere). `STEP_PERIOD` (8 ticks, 400 ms) walking, `RUN_PERIOD` (4 ticks, 200 ms) running. A refused step ends the walk and the creature rests (`Wander::refused`).
- **Kept:** every creature step is a logged command and replays.
- **To decide:** per-creature speeds (UO creatures have their own active and passive speeds).

### 5.4 Turning

- **Now:** a `Move` whose direction differs from the facing only turns (`move_mobile` in `world.rs`), the classic UO rule.

### 5.5 Fine movement (suggested)

- **Now:** nothing. RFC-0031 (Suggested) studies the ultimate-dream "uohd" 22×22 grid, 16 facings and swept footprints, and what it would cost.

---

## 6. Pathfinding

### 6.1 The search

- **Now:** `ClientData::find_path` (`crates/uo-data/src/path.rs`): A* over tiles, 8 directions, every step costs 1 (UO diagonals take as long as straight steps), Chebyshev estimate. A node is `(x, y, z)`, so a bridge and the road beneath are different places. Neighbours come from the same step rules as a real step (`Walker::steps`), and corner slides are not taken. Ties break by estimate, then coordinates. The goal counts as reached on its tile within `MOBILE_HEIGHT` of its Z.
- **Stores:** per search: `BTreeMap` cost and came-from maps and a binary heap; nothing kept between searches.
- **Timing:** about 3 µs per expanded node (release build). `DEFAULT_PATH_NODES` (1024) ≈ 3 ms when the goal is unreachable.
- **Gaps:** terrain only: mobiles and items are invisible to it. No caching, no hierarchy, no reachability pre-check, so an unreachable goal costs the whole budget.
- **To decide:** the RFC-0031 stack (dense closed set, reachability labels, HPA*, PIBT for mobile conflicts) or something else; whether paths should avoid other mobiles, doors or dangerous marks; whether minds may request long routes.

### 6.2 Who searches, with what budget

| Caller | Budget | When | Code |
| :--- | :--- | :--- | :--- |
| Wander walk to a random goal | `WANDER_PATH_NODES` (256, ~1 ms) | a rest ends | `creatures.rs` `walk` |
| Flee to the best reachable flight goal | 256 per goal tried | a startle wake is served | `creatures.rs` `serve_wakes` |
| Fight: a way round what stands between a creature and its foe | `CHASE_PATH_NODES` (512, ~1.5 ms), `CHASE_SEARCHES` (2) a tick | no step brings it nearer | `footwork.rs` `after` |
| Spawn: can the new tile be reached from home? | `SPAWN_PATH_NODES` (128) | each spawn | `creatures.rs` `spawn_commands` |
| Flat world (no terrain loaded) | none | straight line, diagonals first | `creatures.rs` `straight_line` |

- **Per-tick cap:** `MAX_SEARCHES_PER_TICK` (4) shared by wakes and wanders; the rest wait a tick.

### 6.3 Chasing

- **Now:** `footwork.rs` (RFC-0051 §5): a creature steps straight at a foe out of reach every `CHASE_PERIOD` (4 ticks) while a step brings it nearer. Where the ground stops it, it searches a way (A*); where others stand, it goes round them to a free tile beside the foe, or waits. It asks which steps its body and the terrain allow first, so none is refused. It gives up past `CHASE_RANGE` (12), when no way leads there, when the target is gone, offline or elsewhere, and `FIGHT_LEASH` (24) tiles past its home range if nobody hurts it.
- **To decide:** ranged attackers keeping distance.

### 6.4 Fleeing

- **Now:** `flee_goals`: the eight tiles `FLEE_DISTANCE` (6) away in each direction, clamped to home range + 6 and the facet, kept only if further from the threat, best first. The first reachable one is run to. A cornered creature (no further tile) stays. A fighting creature nearly down may run from its foe for 2 s, step by step (`footwork.rs` `away`, RFC-0051 §5).

### 6.5 Wander goals

- **Now:** a tile within `range` (Chebyshev) of `home`, picked by `mix(serial ^ mix(tick))`, Z snapped to the highest standable surface (`top_z`). Rest between walks: `REST_MIN` (20) to `REST_MIN + REST_SPAN − 1` (99) ticks.
- **To decide:** whether wandering follows anything (roads, water, shade, other members of a herd).

---

## 7. Perception & area of interest

### 7.1 Spatial grid

- **Now:** `SpatialGrid` (`crates/uo-ecsr/src/spatial.rs`): 16×16-tile cells (RFC-0035) keyed by `(facet, cx, cy)` in a `BTreeMap`, entries sorted by serial, kind mobile or item. Kept in sync by Flecs observers on the components that place an entity (RFC-0033 §4.2). Range queries visit only overlapping cells: `mobiles_in_range`, `items_in_range`, `entities_in_range`.
- **To decide:** integer quadtree keys for regions (RFC-0031 §6).

### 7.2 View range and who sees whom

- **Now:** `DEFAULT_AOI_RANGE` (18) for mobiles and ground items alike. `sees`: the living see a ghost only in war mode (it manifests); ghosts see everyone. `sessions_seeing` and `sessions_near` pick the receivers of each broadcast.
- **Gaps:** no LOS, no hiding or stealth, no light, no view extension (`view_ext` capability not used). `VisibilityTracker` (`visibility.rs`) exists but the shard computes view changes itself from before/after sets.
- **To decide:** larger item and light ranges (uohd sends items from 32 tiles); stealth and detection; whether minds and creatures perceive through the same rules as players.

### 7.3 Other ranges

| Range | Value | Code |
| :--- | :--- | :--- |
| Speech heard | `DEFAULT_SPEECH_RANGE` (18) | `lib.rs` |
| Lift/drop reach | `ITEM_REACH` (2) | `lib.rs` |
| Creature awake (moves only while a player is this close) | `WAKE_RANGE` (24 = view + 6) | `creatures.rs` |
| Timid creature flees | `FLEE_RANGE` (4) | `creatures.rs` |
| Aggressive creature attacks | `AGGRO_RANGE` (8) | `creatures.rs` |
| Melee | `MELEE_REACH` (1) | `combat.rs` |
| Chase given up | `CHASE_RANGE` (12) | `combat.rs` |
| Fight away from home | home range + `FIGHT_LEASH` (24) | `threat.rs` |
| Kin that hear a wounded creature | `CALL_RANGE` (6) | `threat.rs` |
| Ankh resurrects | `ANKH_RANGE` (2) | `combat.rs` |
| Mind woken by a nearby move | `WAKE_PROXIMITY_RANGE` (12) | `minds.rs` |

---

## 8. Creatures

### 8.1 Spawning

- **Now:** `CreatureSpawn` rules from config (name, body, hue, facet, home, range, count, temper, loot). Every `SPAWN_PERIOD` (200 ticks, 10 s) the spawner tops each rule up to its count, at most `MAX_SPAWNS_PER_TICK` (8) per tick. A rule counts creatures whose home, temper, facet, name and body match, so editing a rule leaves the old creatures alone. The new tile must be reachable from home (128-node check) or the creature appears at home. A home with no standable surface spawns nothing and warns. `uo-server` adds none of its own: the island brings its herds (`fauna.rs`). The Labyrinth's first floor is not topped up (RFC-0043 §5, `floor1.rs`): as a cycle starts, what the last one left loose goes and every rule of that floor rises at its full count, 8 a tick, and nobody comes back before the next cycle. The second floor fills the same way when the ways down to it open, and its own expulsion empties it (`floor2.rs`).
- **Kept:** `SpawnCreature` commands are logged; `Creature { home, range, temper }` is saved.
- **To decide:** spawn regions instead of points; respawn delays; ecology (populations that grow, migrate, starve).

### 8.2 Wandering and sleeping

- **Now:** `Wander` planner (`creatures.rs`): per creature, `Resting { until }` or `Walking { steps, next, running }`. Creatures beyond `WAKE_RANGE` of every player keep their plan and do not move, so empty regions cost nothing. A creature in combat is handed to the combat planner and rests afterwards.
- **Kept:** plans are memory only; after a restart every creature starts resting.

### 8.3 Tempers and reflexes (RFC-0020)

- **Now:** `Temper` is `Calm` (ignores players), `Timid` (flees a player within 4) or `Aggressive` (attacks a living player within 8). Wake-ups come only from moves and entries the shard already handles (`startle_near`), never from polling. One queued wake per creature, the newest threat; stale wakes are dropped. A struck calm or aggressive creature fights back (`retaliation`); a timid one keeps running. Whom a fighting creature goes for, and when it turns on someone else, follows threat, grudges and what it sees (`threat.rs`, RFC-0051).
- **To decide:** more tempers (territorial, curious, pack hunter); fear and courage as state rather than a fixed temper; how minds override reflexes.

---

## 9. Minds (RFC-0018)

### 9.1 Tiers

- **Stores:** `Mind { tier, plan_due_tick, last_wake_tick, budget_remaining, renown }`. Tiers: `Inert`, `Common`, `Notable`, `Prominent`, `Slow`, `Chronicler`.

### 9.2 Wake queue

- **Now:** `MindScheduler` (`minds.rs`): at most one coalesced entry per mind, with counts per `WakeReason`: `NearbyMove`, `SocialChange`, `CrisisShift`, `CadenceDue`, `ExtraordinaryEvent`, `ClaimAlert`, `ForensicHazard`, `MirrorShift`. Wakes come from facts; cadence wakes from `plan_due_tick`.
- **Timing:** homeostasis every `HOMEOSTASIS_PERIOD` (10 ticks); collective aggregates every `AGGREGATE_REFRESH_PERIOD` (25 ticks).

### 9.3 Observation digest

- **Now:** `ObservationDigest`: actor, tier, place, which of the eight steps its body can take, renown, budget, wake counts and subjects, nearby mobiles (up to 12) and items (up to 8) from the spatial grid, strongest relations (up to 16), forensic marks, mirror summary.

### 9.4 Providers and budgets

- **Now:** `MindProvider` trait (`decide(digest) -> MindDecision`). `RulesProvider` (deterministic, no I/O, always available) and `CalibratedChoiceProvider` (seeded, budgeted, degrades to rules). `MindBudgetConfig`: window length, per-mind, per-tier and per-shard caps.
- **Gaps:** no external model (Jev, ML, LLM) is called from the shard yet.
- **Since the snapshot:** `uo-mind` asks models off the tick, under caps for a day of calls and tokens and a wait of 2 s; past either, utility AI decides (`minds/utility.rs`). The only model is a played one, off unless the config asks for it: for now only the first two layers of RFC-0018 §1 decide, rules and utility. Three of the plaza's townsfolk (`THINKERS`, `plaza.rs`) are the live shard's first minds: they decide what to say to a player who comes within 4 tiles (`minds/thinkers.rs`; `[minds]` in the config). Nobody promotes them. All ten have a day of their own (`routines.rs`): by the hour they work, eat, sit together at the inn and sleep, and serve wherever they are.
- **To decide:** which model, its budget and the budget's window (RFC-0018, open questions).

### 9.5 Actions

- **Now:** `MindAction` through `GameCommand::MindAct`, logged with a legible `CausalRecord`: `AdjustOpinion`, `SetTrade`, `AdvanceCrisis`, `Proclaim`, `AdjustRenown`, `StepToward` (one turn or step).
- **To decide:** how a mind asks for a route (one step at a time now); which player-like actions minds get (talk, trade, fight, craft).

### 9.6 Protagonists and chronicler

- **Now:** renown drives promotion; `NOTABLE_RENOWN_THRESHOLD` (80); a cast of `PROMINENT_CAST_MIN`–`MAX` (3–4) protagonists. The chronicler (`chronicler.rs`) reads the op-log read-only and emits `RecordChronicle` commands that become readable `ChronicleEntry` items.

---

## 10. Combat & death (RFC-0023)

### 10.1 War mode and targets

- **Now:** `0x72` toggles `WarMode`; `0x05` attack sets the combatant (`Targeting` relation) through `GameCommand::Attack`. A player swings only in war mode and never chases.

### 10.2 Swings

- **Timing:** `swing_ticks(stamina, speed)` = ModernUO pre-AOS `15000 / ((stam + 100) × speed)` s at 20 Hz, slowed to half pace (`SWING_PACE_PERCENT`): bare hands every 60 ticks at 100 stamina, 120 at none.
- **Decides:** hit chance `(attack + 50) / (2 × (defend + 50))` in skill points, each side using its wielded weapon's skill, at least 2 % (`MIN_HIT_CHANCE`). Damage: weapon range × `(tactics + 50) / 100` + `strength / 25`, halved unless a person strikes a creature, then armor at the struck body part absorbs half to all of its rating, at least 1 left.
- **Wire:** `0x2F` swing to the attacker, `0x6E` animation, `0x0B` damage numbers, `0xA1` hits (exact to the defender, out of 25 to others), `0x54` sounds, flinch.
- **Kept:** `Strike` carries the rolled damage; replays never roll.

### 10.3 Weapons, armor, bodies

- **Now:** tables keyed by graphic: `weapons.rs` (classic melee weapons, pre-AOS values, `FISTS` otherwise), `armor.rs` (leather to plate and helmets, six body parts), `bodies.rs` (human, animal or monster by body range; animations; sounds from ModernUO `BaseSoundID`).
- **To decide:** materials and quality (RFC-0006 B1 says outcomes come from material properties, not item-specific branches); ranged weapons; parrying and shields.

### 10.4 Death, corpses, loot, resurrection

- **Now:** `EcsrWorld::kill`: a creature goes into its corpse whole and is despawned; anyone else becomes a ghost (body `0x192`/`0x193`, hits 0, war mode off, death robe), with what it wore (except hair and backpack) and its backpack's contents moved into the corpse. Loot rolls fill a creature's corpse via `SpawnItemIn`. Corpses decay after `CORPSE_DECAY` (6,000 ticks, 5 min). A ghost within `ANKH_RANGE` of an `ankh` item is resurrected on its next step.
- **Since the snapshot:** an explorer falls `Downed` on a knockout charge instead of dying, and dies for good without one; anybody's bandage gets it up (RFC-0033 §6, RFC-0043 §3, `crates/uo-world/src/knockout.rs`); an inn or the temple gives charges back (`inn_temple.rs`). It absorbs an essence with a double click and casts it by voice (`crates/uo-world/src/essences.rs`); the Labyrinth's creatures cast theirs in a fight (`creature_casts.rs`). A blacksmith mends worn metal gear for magic stones (RFC-0043 §4, `repairs.rs`). Said aloud, `throw`, `shove`, `scrutinize`, `leap` and `taunt` are physical verbs (RFC-0041 §3, `physical_verbs.rs`).
- **Gaps:** no resurrection spells, no insurance or bless (healers came with RFC-0026 §5, murder counts and corpse-looting crimes with RFC-0027).
- **To decide:** skill or stat loss on a fall.

---

## 11. Character stats

### 11.1 Stats and vitals

- **Stores:** `Stats { str, dex, int }` (cap `STAT_CAP` 225), `Vitals { hits, hits_max, stam, stam_max, mana, mana_max }`.
- **To decide:** how maxima derive from stats (now stored, not derived).

### 11.2 Regeneration

- **Now:** `regen.rs`, ModernUO pre-AOS rates: a hit every `HITS_PERIOD` (220 ticks, 11 s), stamina every `STAM_PERIOD` (140, 7 s), mana by Int and Meditation from 7 s down to 0.75 s. Only mobiles below max are tracked. Applied as `Regenerate` commands.

### 11.3 Skills and gains

- **Now:** 58 skills (`SKILL_COUNT`), each `{ base in tenths, lock }`, cap `SKILL_CAP` (100.0), total `SKILL_TOTAL_CAP` (700.0). `0x3A` sets locks. Gains (`gains.rs`) follow ModernUO pre-AOS `SkillCheck`: always below 10.0, then by room under the caps and difficulty; a lowered skill gives way at the total cap. Stat gains from successful uses, at most every `STAT_GAIN_DELAY` (10 min) per stat. Only players and guests gain.
- **Gaps:** only combat uses skills (weapon skill, Tactics, Anatomy, Wrestling). No skill use from the skill window, no crafting or gathering.
- **To decide:** the skill list itself (UO's 58, or the shard's own), caps, and how non-combat skills work.

### 11.4 Status and notoriety

- **Now:** `0x11` status on request and after changes (RFC-0016); `0x34` request; names and paperdolls. `Notoriety` (Innocent, Ally, CanBeAttacked, Criminal, Enemy, Murderer, Invulnerable) is computed for each viewer by the law planner (`law.rs`, RFC-0027), from what that viewer saw (RFC-0038 "Built so far"), and sent in `0x22`, `0x77`, `0x78`. Guards come when called in Rafdonia (`guards.rs`).
- **Gossip:** townsfolk who saw a crime tell it aloud to who does not know it yet, and tell their `news` to who asks (`gossip.rs`, RFC-0038 §7). Players swear, accuse and deny in the same sentences (`testimony.rs`), and a vendor refuses whoever it holds for a murderer. It changes no colour.
- **Kept:** murders each person saw (`KnownMurders`), and what each was told (`Holding`); crimes, fights and charges only in memory.

---

## 12. Items

### 12.1 Item types and placements

- **Now:** `ItemType` (name, graphic, hue, weight, extra prefab components) and `ItemPlacement` (keep one item of a type on a tile) from config (RFC-0021). Placements refilled on the spawner's cadence, at most `MAX_PLACEMENTS_PER_TICK` (32).
- **To decide:** item decay on the ground; player-built objects; which items exist at all (UO's catalogue or the shard's own).

### 12.2 Where an item is

- **Stores:** exactly one of: ground (`Position` + `InFacet`), `ContainedIn`, `EquippedBy` + `EquipSlot`, or `HeldBy` (cursor), read as `ClaimControl::{OnGround, PossessedBy, HeldOnCursor, Unplaced}`. `LiftOrigin` remembers where a lifted item came from, to roll back.

### 12.3 Containers

- **Now:** `containers.rs`: which gump a container graphic opens and where items may lie (ModernUO's `containers.cfg`). The shard issues a backpack at login to any character without one.
- **To decide:** weight and item-count limits; locks, traps, keys.

### 12.4 Lift, drop, equip

- **Now:** `0x07` lift, `0x08` drop, `0x13` equip, within `ITEM_REACH` (2). Refusals: out of range, not yours, cannot lift, a second lift while holding. Tiledata decides what can be worn on which layer. A drop out of reach puts the item back.
- **Gaps:** no stacking or splitting by amount beyond what lift sends, no trade.

### 12.5 Claims and documents

- **Now:** `ClaimRecord { subject, beneficiary, obligation_amount, label, revoked }` and `AuthoritySeal { issuer, intact, forged_quality }` on document items; commands to issue, seal, forge, break seals, destroy and verify (physical claims).
- **To decide:** what claims govern (houses, land, debts, offices), and who enforces them.

---

## 13. Materials & chemistry

- **Now:** `chemistry.rs`, integer-only, no item-versus-item branches (RFC-0006 B1). `MaterialProps` (flammability, conductivity, brittleness, buoyancy, porosity, thermal resistance, max integrity, …) and `MaterialState` (temperature, wetness, integrity, ignited, contamination). Stimuli: thermal, moisture, electric, kinetic, miasma, oil, … `StepChemistryTick` runs only while chemistry is active. Containers shield their contents. `TerrainMark`s record scorch, ash, miasma residue and similar on the ground. What a step destroys leaves the screens of whoever saw it, and what it held shows where it now lies (`uo-world` `chemistry.rs`).
- **Mirror spirits:** `MirrorSpirit` (resonance, phase, material and mirror facets, anchor strength) with `EntangledWith` across facets (RFC-0006 B4).
- **To decide:** which player actions create stimuli (fire, water, weapons); how marks fade; how much of this the client can show.

---

## 14. Social world

- **Now:** relations `Knows`, `Opinion` (−1000..1000), `Owes`, `TradesWith`, `MemberOf`, `AlliedWith`, `HostileTo`. `Collective { kind, cohesion, wealth, reputation, threat, morale, member_count }` with roles via `CollectiveMember`. `Crisis { stage: Seed → Escalation → Peak → Resolution → Aftermath, intensity, center, radius }`. World design: [`docs/design/social-world.md`](design/social-world.md).
- **To decide:** how players join and leave collectives; what a crisis does to the map and to creatures; how opinions form from events.

---

## 15. Speech

- **Now:** `0xAD` unicode speech is sent as `0xAE` to every player within `DEFAULT_SPEECH_RANGE` (18), the speaker included.
- **Gaps:** no whisper or yell ranges, no keywords, no NPC listening, no commands, no journal or logging of speech in the op-log.
- **To decide:** speech as a world event (minds hear it, chronicles record it); staff commands.

---

## 16. Persistence & time (RFC-0008)

### 16.1 Database

- **Now:** SQLite WAL (`uo-db`): `entities`, `components`, `relations`, `prefabs`, `factions` for the newest save; `accounts`; `ops` (append-only op-log); `checkpoints` and `checkpoint_worlds`; `branches`, `timeline`, `history_gaps`, `history_horizons`. Versioned migrations.

### 16.2 Op-log and checkpoints

- **Now:** each tick appends its commands (with outcomes) and the facts they caused in one transaction; a crash loses at most the running tick. Autosave every `autosave_interval` (300 s) and on shutdown; each checkpoint also keeps a JSON copy of the world.
- **Gaps:** checkpoints leave online players out; a failed write stops the log until the next checkpoint.

### 16.3 Recovery, replay, rewind

- **Now:** recovery = newest checkpoint + facts after it. Replay (`--replay`, `--replay-from`) re-runs commands and checks they cause the same facts. `world_at_tick` rebuilds any kept tick read-only. Rewinding forks a new timeline branch at a tick; nothing is erased (`--branch`).
- **Tested:** `equivalence.rs` plays random games and checks that the live world equals the recovered, replayed, rebuilt and re-snapshotted worlds.

### 16.4 Retention

- **Now:** `history_retention`: a week of whole history by default, then one checkpoint world per period; ops before the horizon are deleted.
- **To decide:** how long deep time is kept, and what players may ever see of it.

---

## 17. Observability & performance (RFC-0022)

- **Metrics:** `metrics.rs`: write-only, cumulative counters and histograms, per-phase tick times, published every `PUBLISH_EVERY_TICKS` and at shutdown.
- **Perf pipeline:** `uo-bench` bots log in, walk, wander, ping and talk; `/proc` sampling; `cargo xtask perf --base <rev>` compares two revisions under the `smoke`, `town`, `items`, `shard`, `rafdonia-portal` or `floor1-nests` scenario; the last has the Labyrinth's first floor awake and fighting.
- **Smoke:** `uo-smoke` runs the full login, movement and speech path over real TCP.

---

## 18. Operation & config

- **Now:** `uo-server` layers built-in defaults, a TOML file (`--config` or `uo-server.toml`) and CLI flags. `ShardConfig` fields: shard name, network, advertised IP, tick interval, catch-up limit, auth strictness, account auto-creation, terrain, database path, autosave interval, spawn point, timeline start, retention, creature rules, item types, item placements, seed accounts.
- **To decide:** hot reload of rules; staff tooling (RFC-0010 authoring tools).

---

## 19. Not built yet

From [`docs/design/basic-uo-parity.md`](design/basic-uo-parity.md), in its order: gold, bank and weight; human NPCs and vendors; targeting and using things; magic; doors, travel, light and weather; notoriety and guards; poison and paralysis; mounts and taming; secure trade and parties; gathering and crafting. Beyond parity: houses and multis, boats, terrain streaming to clients, fine movement (RFC-0031), the shard client (RFC-0017).
