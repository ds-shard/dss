# RFC-0008: Op-Log Ledger — Tick-Stamped Commands, Facts and Checkpoints

- **Status:** Accepted (2026-12-09)
- **Amended by:** [RFC-0055](0055-world-data-out-of-the-binary.md) (invariant 2: command replay also needs the world content the log recorded; proposed)
- **Owner:** `uo-world` (tick loop, command intake), `uo-ecsr` (fact emission), `uo-db` (storage)
- **Origin:** Design pillar B3 (RFC-0006): lossless deep-time history on an op-log, `WorldSnapshot` as checkpoint
- **Depends on:** RFC-0001 (ECSR), RFC-0006 (pillars A5, B3, B5, B6)

## Context

RFC-0006 settles that history is an append-only op-log with `WorldSnapshot` checkpoints. None of it exists yet. Today (2026-12-09):

1. **Persistence is whole-world snapshots only.** `ShardState::save_world` writes a full `WorldSnapshot` on each autosave and on shutdown. A crash loses everything since the last autosave, and no history survives.
2. **Inputs are applied at arrival time, not at tick boundaries.** The shard loop's `tokio::select!` handles each `NetEvent` the moment it arrives, interleaved with `progress()` ticks. `select!` without `biased;` polls ready branches in random order. The order of world mutations therefore depends on scheduler timing and a random number, and nothing records it.
3. **No tick counter exists.** `dt_secs` is constant (good), but ticks are not numbered, so no mutation can be stamped with *when* it happened in simulation time. `MissedTickBehavior::Skip` silently drops ticks under load.
4. **`HashMap` iteration is currently harmless.** Every simulation-visible iteration (`snapshot()` sorts prefabs, factions and serials) is sorted, or its order does not matter (`online` set, `sync_grid` into `BTreeMap` cells). This is true by convention, not enforced.
5. **`EcsrWorld` is already a choke point.** All world mutations go through `&mut self` methods (`spawn_*`, `despawn`, `move_mobile`, `put_in_container`, `lift_item`, …) and address entities by `Serial`, never by Flecs `Entity`.

## Decision

### 1. The tick number is the simulation clock

- `uo-world` keeps `tick: u64`, starting at the checkpoint's tick (0 for a new world). Simulation time is `tick × tick_interval`, never wall time. `dt_secs` stays a constant.
- **Wall-clock pacing stays a tokio interval.** Falling behind wall time is allowed and costs nothing for replay, because replay never reads the clock. The loop catches up by running up to `max_catch_up_ticks` (default 5) back-to-back ticks when late; beyond that it skips (tokio's `Burst` has no cap, so the loop counts this itself). The skip is logged as a `TimeSkip { ticks }` record so wall-to-sim drift is auditable.
- The shard loop's `select!` becomes `biased;` with the order shutdown → tick → events → autosave.

### 2. Inputs are queued and applied at tick boundaries

- An arriving `NetEvent` is appended to an **inbox** (Phase 1 queues every `NetEvent` as is; Phase 3 translates world-changing ones into `GameCommand`s) with a monotonically increasing `seq: u64`. Arrival order is the one non-deterministic input. Recording it makes everything downstream deterministic.
- At each tick: drain the inbox in `seq` order, apply each command, then `progress(dt)`, then flush records.
- Connection plumbing (ping, seed, auth relay, Huffman toggling) is not a command and is not logged. It does not change world state.
- Latency cost: at most one tick (50 ms). Walk acks (`0x22`) are sent when the move is applied. Client-side prediction already absorbs this.

### 3. Two record kinds in one append-only log

| Record | Written when | Content | Replayed by |
| :--- | :--- | :--- | :--- |
| `Command` | a queued command is applied | `tick`, `seq`, `actor: Serial` (or system id), payload (`GameCommand`), result (`Ok` / error code) | the simulation (re-executing game code) |
| `Fact` | `EcsrWorld` mutates | `tick`, `seq`, `cause: Option<command seq>`, op: `Spawn`, `Despawn`, `SetComponent`, `RemoveComponent`, `AddRelation`, `RemoveRelation`, `DefineFaction`, `ReserveSerial`, `DefinePrefab` (RFC-0021), with targets as `Serial`, faction name or prefab name | a plain fact applier, with no game code |

- **Facts are the source of truth for state.** Recovery and rewind replay facts. This stays valid across code changes, because the replay contains no rules.
- **Commands are the source of truth for causality.** They answer "why did this happen" (pillar B5) and support deterministic reproduction of bugs on the same build.
- Facts are emitted inside `EcsrWorld` mutators into an internal buffer, drained by `uo-world` per tick. `uo-ecsr` stays free of I/O and `uo-db`.
- Any Flecs system that mutates state inside `progress()` MUST emit facts through the same buffer. A system whose output is a pure function of tick and logged state MAY skip logging, but must be marked as derived.
- Facts never contain Flecs `Entity` ids. `Serial` is the persistent id. Faction and prefab entities are addressed by name, as `WorldSnapshot` already does.

### 4. Storage in `uo-db`

- New migration: `ops(id INTEGER PRIMARY KEY, branch INTEGER NOT NULL DEFAULT 0, tick INTEGER NOT NULL, seq INTEGER NOT NULL, kind INTEGER NOT NULL, cause INTEGER, payload BLOB NOT NULL)` plus `checkpoints(id, branch, tick, last_op_id, snapshot)`. Component payloads reuse the snapshot encoding, so there is one encoder.
- One SQLite transaction per tick batch, written by the single shard-thread writer (the `uo-db` rule stays). WAL mode lets **sidecar readers** (inspector, MCP observation digests, analytics, replay tools) open the DB read-only and follow the log live. No second writer process exists.
- Autosave turns into a **checkpoint**: snapshot plus `last_op_id`. Checkpoints are an optimisation. The log alone is the history.
- Recovery = load the newest checkpoint, then apply facts with `id > last_op_id`. Work lost on a crash shrinks from one autosave interval to one tick batch.
- A tick batch's cost depends on the batch, never on the length of the log. The head it reads first (`MAX(id)`, `MAX(tick)` of the branch's ops and checkpoints) is the last entry of an index (schema v8). Before that index, `MAX(id)` read every op of the branch: under RFC-0022's `shard` scenario the append grew from 2.5 ms to 23 ms a tick within 90 s of play, and the per-tick writes themselves cost about 1.5 ms. The commit stays on the shard thread at SQLite's default `synchronous = FULL`: `NORMAL` saved about 0.2 ms a tick there, not worth letting a power cut take back committed ticks.

### 5. Rewind and branching (deferred, but the schema is ready now)

- `branch` and checkpoint parentage form the Timeline DAG from RFC-0006 B3. Rewinding to tick *t* = nearest checkpoint ≤ *t*, then facts up to *t*. Every checkpoint keeps a copy of its world (`checkpoint_worlds`, phase 4), so this works for any tick after the oldest kept copy, not only after the newest checkpoint. Forking = new `branch` id whose parent is `(branch, op id)` (`branches`, phase 4b); the parent is the branch that holds tick *t*, so a branch's history reaches back through its ancestors. `timeline` records the branch the shard writes, and only the shard process forks or switches, at boot.
- Retention target is ≥ 1 week of live history (B3). Compaction (dropping facts older than a kept checkpoint) is a later decision, recorded here when made.

## Invariants (to become tests and guards)

1. **Fact replay round-trip:** checkpoint *N* + facts until checkpoint *N+1* reproduces snapshot *N+1* exactly (`uo-ecsr` `tests/fact_replay.rs`), and the world rebuilt at any tick *t* from any kept checkpoint ≤ *t* is the world the shard would have saved at *t* (`uo-world` `history::tests`). "The same world" means the same snapshot, the same answer from every read query and the same spatial grid (`EcsrWorld::query_view`); `uo-world` `equivalence` plays random games with checkpoints and crashes and holds recovery, command replay, every past tick and a restored snapshot to it.
2. **Command determinism:** recorded commands replayed on the same build from the same checkpoint produce a byte-identical fact stream (`uo-world` `replay::tests`, and `uo-server --replay` on a real database).
   > [RFC-0055](0055-world-data-out-of-the-binary.md) proposes to amend this: "the same build" becomes the same code with the content the log recorded.
3. **No unlogged mutation:** every `&mut self` mutator in `EcsrWorld` emits at least one fact or returns an error (a test per mutator, or a guard).
4. **Deterministic iteration in simulation crates:** `uo-ecsr` and `uo-world` must not iterate `HashMap` / `HashSet` where order can reach a fact or command. Enforced by the `sim-ordered-collections` guard in `cargo xtask guards`: those crates use `BTreeMap` / `BTreeSet` only. Flecs query order is storage order, which a restore or a replay changes, so a query that returns several entities sorts them (by serial) before anyone can act on the order. `equipped_items` broke this until the equivalence tests caught it (2026-12-14).
5. **Single writer:** only the shard loop appends to `ops` (unchanged `uo-db` rule).

## Alternatives rejected

- **Whole-world snapshots only (status quo):** loses up to one autosave interval on a crash, keeps no history, and gives no causality.
- **Command log only (classic deterministic lockstep):** compact, but a recording becomes useless as soon as game code changes, and every library must be bit-deterministic forever. It is kept as the *causality* layer, not the state layer.
- **Diffing Flecs state via observers / change detection:** records low-level component churn without intent, depends on deferred-mutation ordering, and would leak Flecs ids. Facts emitted at the `EcsrWorld` API boundary are smaller and semantic.
- **External event store (Kafka, EventStoreDB, a separate sidecar writer):** adds a process and a network hop to every tick, and breaks the single-binary, headless shard (B6). SQLite WAL already gives concurrent readers.
- **Variable timestep from measured wall time:** makes every replay depend on the host's scheduling. Rejected.

## Rollout

1. **Phase 1 — tick discipline (no storage)** *(implemented)*: tick counter, inbox with `seq`, `biased;` select, bounded burst catch-up, hash-iteration guard. Behaviour change: ≤ 1 tick input latency. The smoke test must still pass.
2. **Phase 2 — facts + checkpoints:** fact buffer in `EcsrWorld` with invariants 1 and 3 *(implemented)*; `ops` / `checkpoints` migration with `WorldDb::append_facts`, `save_checkpoint` and `load_recovery` *(implemented)*; recovery path in `uo-world` (facts flushed at the end of each tick, autosave as checkpoint, boot replays the log) and invariant 5 *(implemented)*. Facts about online player mobiles are not logged, matching snapshots, until characters are bound to accounts (done by RFC-0012: account characters are logged and saved; only guest mobiles are still left out); their spawn is logged as `ReserveSerial` (phase 4), so a world rebuilt from facts never hands their serial out again.
3. **Phase 3 — commands + causality:** `GameCommand` in `uo-ecsr` (`EnterWorld`, `LeaveWorld`, `Move`, `SetWarMode`; later RFCs add character, creature and item commands), applied by `uo-world` only through a network-free executor and logged by `WorldDb::append_tick` before the facts it caused, which store its op id in `cause` *(implemented)*; replay tool (`uo-server --replay`, `uo_world::replay_op_log`) and invariant 2 *(implemented)*. Commands about online player mobiles are logged even though their facts are not. Boot saves a checkpoint of the world it starts from, so a replay never spans a restart, and resumes at the newest tick of any op, a tick that logged only refused commands included. A shutdown checkpoints the current tick; after a crash, the trailing ticks that logged nothing are numbered again, which loses nothing because nothing happened in them.
4. **Phase 4 — timeline:**
   - **4a — kept history:** every checkpoint keeps a copy of its world; `WorldDb::load_at_tick`, `uo_world::world_at_tick` and `uo-server --at-tick` rebuild the world at any kept tick, read-only *(implemented)*. Building it showed that a session mobile's serial was never logged, so a world rebuilt across a login handed it out again: the shard now logs `ReserveSerial` in place of that spawn.
   - **4b — branches:** branch ids and forking a new branch from `(branch, op id)`, so rewinding continues on a new branch instead of erasing history. `WorldDb::fork_at` / `switch_branch` / `branches`, `ShardConfig::timeline`, and `uo-server --rewind-to`, `--branch` and `--branches` *(implemented)*. A rewind restarts the shard; doing it live is part of 4d. Only one shard writes a database at a time (`WorldDb::open_writer` holds a lock file), so a rewind cannot fork a database another shard is writing, and a rewind that fails leaves the active branch as it was.
   - **4c — retention / compaction:** every op and checkpoint world of the last 7 days is kept, so any tick of that week can be rebuilt or rewound to (B3); before that, one checkpoint world per day (the first whole one) is kept and the ops are deleted. `WorldDb::compact_history` with `Retention`, run by the shard at boot and after every autosave; `uo-server` reads `history_days` from its config file *(implemented)*. Each branch is compacted on its own clock, a per-branch horizon (`history_horizons`) is recorded before anything is deleted, and the `ops` delete trigger refuses every op past it. A compacted tick is reported as such, never rebuilt without its facts. Deleted pages are reused by SQLite; the file itself does not shrink.
   - **4d — rewind as a diegetic verb (B3):** how a rewind is triggered and shown in the game.
   - **4e — session bound:** a bound on how much one session can append to the log (deferred from phase 3: with accounts and passwords, anonymous sessions can no longer grow it). Accounts with passwords landed in RFC-0012.

## Open questions

- Payload encoding: reuse the snapshot's SQLite column encoding, or a compact binary such as `postcard` per op? This decides on-disk size at 20 Hz × N players. *Phase 2 decision:* JSON (UTF-8 in the `payload` BLOB), with component values in the snapshot encoding, so there is one encoder; `ops.kind` holds a fixed code per `Fact` variant. Revisit with measured sizes once `uo-world` logs real ticks.
- Checkpoint storage: phase 2 keeps only the newest world, in the relational tables; `checkpoints` rows record `tick` and `last_op_id` but no snapshot copy. *Phase 4a decision:* every checkpoint also keeps its world as one JSON document in `checkpoint_worlds` (components in the snapshot encoding, relations in the op-log encoding), deleted with its checkpoint. Checkpoints saved before this keep no copy, so history starts at the first checkpoint after the upgrade (the boot checkpoint). A checkpoint the shard saves after losing tick batches records the first lost tick (`history_gaps`), and those ticks are reported as missing rather than rebuilt without their facts. *Phase 4c decision:* copies older than the retention window are dropped except the first whole one of each day; checkpoint rows stay.
- RNG: when randomness arrives, seed it per `(tick, system)` from a world seed stored in the checkpoint, so replays reproduce it.
- Should a rejected command (for example a failed move) still be logged? *Phase 3 decision:* yes, with its `CommandRejection` code (`blocked`, `failed`). Rejections are causality too. A wire move-sequence mismatch is connection plumbing and is not a command.
- Command replay (invariant 2): the replay starts from the newest checkpoint and compares each command's outcome and caused facts with the log, stopping at the first divergence. *Phase 3 decisions:* facts no command caused are applied as logged (nothing in `progress` mutates the world yet; when a system does, the replay must run `progress` per tick too); a command by a player who was online at the checkpoint cannot be re-run, because checkpoints leave session mobiles out, so its logged facts are applied and it is reported as skipped; the replay opens the database read-only (`WorldDb::open_read_only`).
- Cause links: a fact's `cause` is the op id of its command row (not the inbox `seq`, which restarts at every boot). Command codes in `ops.kind` start at 100; the actor is the mobile the command names (`GameCommand::actor`), `None` for `EnterWorld`.
