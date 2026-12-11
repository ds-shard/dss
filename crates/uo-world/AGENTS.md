# AGENTS.md — `uo-world`

- **Single-threaded deterministic simulation**:
  - Own the `EcsrWorld` exclusively inside the shard loop thread/task; communicate with `uo-net` strictly via `NetEvent` and `NetCommand` channels. `spawn_shard` loads the snapshot on the caller and builds the world on the shard thread (`World` is `!Send`).
  - Never expose raw Flecs entities or TCP sockets across the public boundary.
- **Tick discipline (RFC-0008 §1–2)**: `NetEvent`s only enter `ShardState::inbox` (stamped with an arrival `seq`); the world changes only inside `run_tick`, which applies the inbox in `seq` order and then calls `progress` with the constant `dt`. `ShardState::tick` is the simulation clock; wall time never reaches the simulation. The loop's `select!` is `biased;`. Falling behind is caught up for at most `max_catch_up_ticks` ticks, then skipped with a `warn!`.
- **Session & Auth invariants**:
  - Track `ClientVersion` from `0xEF` / `0xBD` and carry it across the `0x8C` -> `0x91` relay via one-time `auth_id` tokens (forbidding `0x0000_0000`, `0xFFFF_FFFF`, and `0xEFxx_xxxx`).
  - Own per-session wire `MoveSequence` tracking (`255 -> 1` wrap) inside `SessionState` — never leak wire sequence state into `uo-ecsr`; atomically reset `expected_move_seq = 0` whenever sending `0x20` DrawGamePlayer or `0x21` MoveReject.
  - Honor `ClientVersion::extended_supported_features()` (`0xB9` 3 vs 5 bytes) and `ClientVersion::new_character_list()` (`0xA9` legacy vs 7.0.13.0+ layout).
  - Maintain bi-directional `SessionId <-> Serial` bindings; always despawn attached mobiles and broadcast `0x1D` RemoveEntity on `NetEvent::Disconnected`.
- **UO Wire & ECSR parity**:
  - Spawn players inheriting `"Human"` prefab via Flecs `IsA` at Felucca `(1495, 1629, 10)`.
  - Validate `0x02` sequence in `uo-world` and delegate spatial turn/step execution to `EcsrWorld::move_mobile`, sending `0x22` + AOI `0x77` on accept and `0x21` on reject.
  - Broadcast `0xAD` speech as `0xAE` UnicodeMessage to nearby mobiles including the speaker.
- **Terrain authority**: with `ShardConfig::terrain` set, a *step* (facing already matches) is resolved by `uo_data::ClientData::resolve_step`; blocked steps and diagonal slides are answered with `0x21` (never silently relocate the client). Turns never touch terrain. Spawn Z snaps to `top_z`.
- **Persistence (RFC-0008 op-log)**: the DB opens in `spawn_shard` (bad path = boot error). Boot restores the newest checkpoint and replays the facts logged after it; a new database gets a tick-0 checkpoint first. Fact recording is on whenever a DB is set: `run_tick` drains the facts and appends them with the tick number at its end, and nothing else may write `ops` (invariant 5: the `WorldDb` lives only in `ShardState`). Autosave (every `autosave_interval`) and shutdown write `save_checkpoint` at the current tick. A failed append falls back to a checkpoint; if that fails too, appends stop (`log_broken`) until a checkpoint is written, so the log never has a gap. Online player mobiles are excluded from saves, and facts touching them (`session_mobiles`) are not logged, until characters are bound to accounts by an ECSR relation (follow-up).
