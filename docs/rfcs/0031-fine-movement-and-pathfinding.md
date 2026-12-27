# RFC-0031: Fine Movement, Deterministic Steps and a Pathfinding Stack

- **Status:** Suggested. Not accepted, nothing here is decided. It records a study and a possible direction for discussion; no PR may cite it as a decision until its status changes.
- **Number:** 0031. This study landed as a second RFC-0024 (#119), beside A World to Walk, and took the number that had never been used on 2026-12-19. A citation of "RFC-0024, suggested" written before that date means this RFC.
- **Owner (if accepted):** `uo-types` (mode-selected packet lengths), `uo-protocol` (fine packet layouts), `uo-net` (framing switch), `uo-data` (footprints, swept steps, path search), `uo-ecsr` (sub-tile placement), `uo-world` (step timing, projection to vanilla sessions, mobile conflicts)
- **Depends on:** RFC-0002 (wire safety), RFC-0004 (projection boundary), RFC-0008 (op-log, replay), RFC-0009 (terrain cells), RFC-0010 (client fork, vanilla limits), RFC-0017 (capabilities), RFC-0018 (minds off the tick), RFC-0019 (creatures that wander), RFC-0022 (perf pipeline)
- **Amended by:** [RFC-0037](0037-uohd-sessions-for-guo.md) §1–§4 (UOHD v1 is offered to every session behind a shard-wide switch; spots are session state; crossings are logged as `Move` or `Step`)
- **Origin:** Owner's question about the `ultimate-dream` 16-direction, sub-tile movement plan, about spatial indexes such as H3, and about current pathfinding research (2026-12-17)

## Context

Three questions came up together.

1. **Sub-tile movement.** The `ultimate-dream` workspace (forks of ClassicUO, ServUO and ModernUO sharing [UltimateProtocol](https://github.com/ultimate-dream/UltimateProtocol)) specifies "uohd": a 22×22 fine grid inside each tile, 16 facings, and steps of 1–22 fine units. Should this shard speak it?
2. **Determinism.** This shard replays its op-log on the same build (RFC-0008). What does finer movement cost to keep reproducible?
3. **Paths.** Creatures walk with one terrain A* per mobile (`uo-data` `path.rs`): about 3 µs per expanded node, a budget of 1,024 nodes, so about 3 ms when the goal cannot be reached. RFC-0018 targets about 1,100 mobiles. What does current research offer, and does a global grid such as H3 help?

### What uohd specifies

From UltimateProtocol `PROTOCOL.md` and `shared/movement/README.md`:

- **Grid.** A position is a tile plus `sub_x, sub_y` in `-11..=+10`; `0` is the tile centre. 22 units per tile make one unit exactly one screen pixel on UO's 44×44 tile diamond.
- **Facing.** `fine_facing` is `0..16`, clockwise from north. The legacy direction is `fine_facing >> 1`, so 8-direction art and the running bit `0x80` still work.
- **Step.** A request names a facing `d` and a size `s` (1–22). Even `d` moves `s` along the legacy direction; odd `d` moves `(a + b) × s / 2` per axis, where `a` and `b` are the two neighbouring legacy directions (integer division). Defaults: player 6, precise (Alt) 2, NPC 6. A step costs `tile delay × s / 22`.
- **Collision.** A body is a disc of fine cells (`d² ≤ r(r+1)`): radius 6 on foot, 8 mounted. Item art carries footprints in `shapes.jsonl`. A step is swept: every fine point it passes is checked, and the overlap with footprints may never grow along the step (a body inside an opened door may leave it, never go deeper).
- **Creatures.** NPC routes are planned on whole tiles; an AI tile move uses a point body.
- **Wire.** Six fixed-length packets grow: `0x02` 7→9, `0x20` 19→22, `0x21` 8→11, `0x22` 3→5, `0x77` 17→20, standalone `0xF3` 26→31. `0x78` gains 3 bytes before its equipment list and `0x08` (6017+) gains 2. The server offers the layouts with `0xBF 0x0085` and the policy (fractional steps on or off) with `0xBF 0x0086`, after `0x91` and before `0xA9`. The `0x22` acknowledgement carries the server's sub-position; a mismatch with the client's prediction forces a resync.
- **Client steering.** `FineObstacleSteering` searches a short bypass around obstacles in the client only. Servers validate the resulting ordinary requests.

### Why a global grid does not help

H3, S2, A5, IGEO7 and HEALPix index the sphere. They solve spherical problems (projection distortion, pentagons, unequal areas) that a flat UO facet does not have, and they add problems:

- hexagons never align with the client's 8×8 blocks or square tiles;
- UO movement is 8-directional with diagonals costing the same as cardinals, which a hexagonal lattice cannot express;
- H3 goes through latitude/longitude and the platform's maths library in floating point, which is not reproducible across machines;
- an H3 parent only approximately contains its children, so "is this tile in this region" has no exact answer.

The ideas behind them carry over in square form: an integer cell key whose parent is a bit truncation, and compact sets of mixed-size cells (§6).

## Suggestion

### 1. Speak uohd as a capability, never by default

> Amended by [RFC-0037](0037-uohd-sessions-for-guo.md) §1–§3: the shard offers UOHD v1 to every session when `uohd` is on, with no capability bit.

RFC-0010 keeps vanilla ClassicUO, TazUO and CrossUO playable. uohd's offer needs no reply, and a uohd server uses the longer layouts on every connection; a vanilla client would misframe `0x22` and `0x77`. So:

- A session uses the fine layouts only after the client announces them. Suggested: RFC-0017 capability bit 8, `fine_move`. For the ultimate-dream ClassicUO fork, either it sends `0x4E54` with bit 8, or uohd adds a reply to `0x0085`. Which one is an open question (§9).
- The server then sends `0xBF 0x0085` (version 1) and `0xBF 0x0086` so that the fork's existing code path is reused unchanged.
- Sessions without the bit receive standard packets through the RFC-0004 projection: the tile, the legacy direction, no sub-position. A fine mobile seen by a vanilla client moves tile to tile.

### 2. Packet lengths stay in one table, selected per session

AGENTS.md §3.2 keeps every length in `crates/uo-types/src/packet_table.rs`. That table is already calibrated per `ClientVersion` (`for_version`, plus named constants such as `WORLD_ITEM_HIGH_SEAS_LENGTH`). The suggestion adds one more axis in the same file:

- named constants for each fine layout (`MOVE_REQUEST_FINE_LENGTH = 9`, `MOVE_ACK_FINE_LENGTH = 5`, …);
- `PacketLengthTable::with_fine_move(self) -> Self`, which overrides `0x02`, `0x08`, `0x20`, `0x21`, `0x22`, `0x77` and `0xF3`;
- `NetState` in `uo-net` switches its table when the capability is agreed. The client cannot send `0x02` before world entry, so no packet is in flight across the switch.

uohd's new `0xFE` physics body packet (35 bytes) needs a `wire-verifier` check against stock client usage of `0xFE` before any table entry changes.

### 3. Sub-tile placement beside the tile, not inside it

> Amended by [RFC-0037](0037-uohd-sessions-for-guo.md) §5–§6: a spot is session state in `uo-world`, not an ECSR component; footprints are not built yet.

- `uo-ecsr`: a `SubTile { x: i8, y: i8, facing: u8 }` component next to `Position`. Absent means the tile centre and `facing = direction × 2`, the same fallback uohd uses. `SpatialGrid`, area-of-interest ranges and every tile-based rule keep reading `Position` unchanged.
- `uo-data`: footprints loaded from a `shapes.jsonl` with the same format, stored as 22 rows of `u32` bitmasks per art id, and a `resolve_fine_step` that sweeps the disc point by point and then calls the existing `resolve_step` when the tile changes. Walk Z, slopes and stairs stay per tile.
- Items keep a sub-position when dropped (`0x08` fine layout). Mobiles do not persist one; teleports centre them, as in uohd.

### 4. Determinism

Every uohd movement formula is integer arithmetic, so reproducibility costs nothing at the arithmetic level. What it does require:

| Requirement | Why | Cost |
| :--- | :--- | :--- |
| `shapes.jsonl` is world input | A different footprint file replays to a different world | Its content hash goes in the op-log header, as the facet seed does |
| Shapes hash on the wire | Client prediction and server must sweep identical footprints, or every `0x22` resyncs | Two to eight bytes in the policy message; uohd's enclosure protocol already does this, its movement policy does not |
| Integer step timing | `delay × s / 22` must not become a float timer | Keep a per-mobile movement credit in units of `tick / 22`; a tile costs `delay_ticks × 22` |
| More moves in the log | With `s = 6` a tile takes about 3.7 requests; a mounted runner sends about 37 a second instead of 10 | **The main cost:** about 3.7× more op-log move commands (estimate: 0.5–1 KB/s per runner) and 3.7× more `0x77` per observer (about 0.7 KB/s before Huffman). Measure with RFC-0022 before accepting |
| Sweep CPU | At most `max(|dx|, |dy|)` points per step, each a few dozen popcounts over the disc rows | Estimated under 1 µs per step, against 3 µs per A* node: negligible |

### 5. A pathfinding stack, each stage separately landable

Each stage is integer-only, breaks ties by coordinates or serial, and is measured with `cargo xtask perf --scenario town|shard` before and after.

| Stage | What | Why |
| :--- | :--- | :--- |
| 0 | Replace the `BTreeMap` closed set in `path.rs` with dense arrays over the bounded search window, cleared by a generation stamp | Deterministic and faster than any map; the cost of determinism here becomes negative |
| 1 | Reachability labels: connected regions per terrain cell and floor, rebuilt when RFC-0009 marks a cell dirty | An unreachable goal is refused in O(1) instead of burning the 3 ms budget |
| 2 | Hierarchical search (HPA*): plan across cluster borders, refine inside clusters; clusters are the §6 cells | Long routes cost a few dozen abstract nodes; the coarse plan can be cached and computed off the tick (RFC-0018) |
| 3 | Only with fine movement: plan whole tiles, then post-process the path into 16-facing fine steps (Euclidean post-processing of grid paths, 2021; the 2ᵏ-neighbourhood results) | Creatures look natural on the fine grid without a 4×-larger search space |
| 4 | PIBT-style per-tick conflict resolution between mobiles (priority inheritance, ties by serial) | Mobiles that block each other resolve in linear time per tick; LaCAM only if jams (town gates) appear |

Candidates to evaluate, not adopt yet:

- **Jump Spanning Tree Search / Tree Cache** (SoCS 2025): near-optimal paths in under a microsecond after light preprocessing. A fit for repeated "walk back home" queries on static terrain, but terrain here changes (RFC-0009), so preprocessing must be invalidated per cell.
- **Any-angle search** (Anya, Polyanya, EPS 2022, R2 2022, Zeta*): optimal paths not limited to grid directions. Only relevant if creatures ever move freely on the fine grid instead of along tile routes.

Rejected for the tick: learned heuristics (Neural A*, TransPath, MAPF-GPT). They need model inference and are hard to make reproducible. At most they could tune heuristics offline.

### 6. Integer cell keys instead of a global grid

A `u64` key per square cell: facet bits, then the tile coordinates with x and y interleaved (Morton order; Hilbert order keeps neighbours slightly closer). One level up is a 2-bit shift, and every level aligns with 8×8 client blocks, RFC-0009 cells and the 16×16 `SpatialGrid`:

- a square region is one or a few contiguous key ranges, for `BTreeMap::range` and SQLite range scans (streaming regions, sleeping sectors, a future world split across processes);
- claims, biomes and territories can be stored as compact sorted sets of mixed-size cells, with exact union, intersection and point tests;
- HPA* clusters (§5 stage 2) are cells at one level.

`SpatialGrid` itself does not need to change: a view query of range 18 touches 9–16 cells, and key order barely matters at that size.

## Alternatives considered

- **Adopt H3 (or S2, A5, IGEO7, HEALPix) for the map.** Rejected for flat facets, see Context. IGEO7 (equal-area hexagons, 64-bit Z7 keys) or HEALPix (equal-area quadtree, cells on rings of constant latitude) only become relevant if procedural generation ever produces a spherical facet.
- **Hexagonal movement.** Rejected: the client and every UO rule assume square tiles and 8 directions.
- **Float positions and free movement.** Rejected: not reproducible across machines, and the client draws whole pixels anyway; uohd's 22-unit grid already maps one unit to one pixel.
- **uohd layouts on every connection, as uohd servers do.** Rejected: breaks vanilla clients (RFC-0010).
- **Fine pathfinding for creatures** (A* on the 22× grid with 16 neighbours). Rejected: about 484× more nodes per tile area and twice the branching, for paths that §5 stage 3 smooths almost as well.
- **Navigation meshes.** Rejected: UO walkability is tile-exact and layered by Z; a mesh adds a build step without making routes better.

## Invariants (if accepted)

1. A session uses a fine layout only after its client has announced the capability.
2. Every fine packet length is a named constant in `packet_table.rs`.
3. Fine movement is integer-only; no float enters step resolution, timing or path search.
4. The footprint file's content hash is part of the world's identity and of the movement policy on the wire.
5. Creature path search stays on whole tiles; fine movement only executes it.
6. A vanilla session never receives a sub-position.

## Open questions

1. How does the ultimate-dream client announce support: bit 8 in `0x4E54`, or a reply added to `0x0085`?
2. Keep uohd's speed rule (time depends only on `s`, so diagonals cover √2× more ground and odd facings about 1.12× more) for UO parity, or charge steps by integer Euclidean length so speed is the same in every direction?
3. Odd facings point at atan(½) ≈ 26.6° from the axis, not 22.5°, while the art assumes 22.5°. Accept, or adjust the odd step vectors?
4. An odd `s` on an odd facing truncates the minor axis (`s = 1` moves straight along an axis). Reject odd `s` on the wire?
5. Do creatures take fine steps (uohd NPC step 6) or stay tile to tile, which costs no extra packets?
6. Is `0xFE` safe to repurpose against the clients this shard supports?
7. Licensing: the ModernUO fork is GPL-3.0 and the licence of UltimateProtocol has not been checked. Implement from the specification, not by copying code, until that is settled.

## References

- UltimateProtocol: [`PROTOCOL.md`](https://github.com/ultimate-dream/UltimateProtocol/blob/HEAD/PROTOCOL.md), [`shared/movement/README.md`](https://github.com/ultimate-dream/UltimateProtocol/blob/HEAD/shared/movement/README.md)
- Carlson, Harabor, Stuckey, [*Sub-Microsecond Grid Path Planning, at What Cost?*](https://ojs.aaai.org/index.php/SOCS/article/view/35974), SoCS 2025
- Rivera, Hernández, Baier, [*Grid Pathfinding on the 2ᵏ Neighborhoods*](https://ojs.aaai.org/index.php/AAAI/article/view/10666), AAAI 2017
- [*Euclidean Distance-Optimal Post-Processing of Grid-Based Paths*](https://arxiv.org/abs/2105.03833), 2021
- Harabor, Grastien, [*An Optimal Any-Angle Pathfinding Algorithm*](https://ojs.aaai.org/index.php/ICAPS/article/download/13609/13458), ICAPS 2013; [R2](https://arxiv.org/abs/2206.14071), 2022; [EPS with compressed path databases](https://people.eng.unimelb.edu.au/pstuckey/papers/aij22.pdf), AIJ 2022
- Okumura, LaCAM (AAAI 2023), LaCAM* (IJCAI 2023); PIBT; [lifelong MAPF challenges and the 2023 League of Robot Runners](https://arxiv.org/abs/2404.16162)
- [TransPath](https://ojs.aaai.org/index.php/AAAI/article/view/26465), AAAI 2023; [MAPF-GPT](https://arxiv.org/abs/2409.00134), AAAI 2025
- [Grid-Based Path Planning Competition](https://gppc.search-conference.org/) (revived 2023)
- H3: [h3geo.org](https://h3geo.org/docs/); IGEO7/Z7: [Kmoch et al., AGILE 2025](https://agile-giss.copernicus.org/articles/6/32/2025/); [OGC API – DGGS Part 1](https://docs.ogc.org/is/21-038r1/21-038r1.pdf)
