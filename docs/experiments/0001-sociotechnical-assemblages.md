# Experiment 0001: Cross-Cutting UO RP Sociotechnical Assemblages

- **Branch / Track:** `feat/exp-sociotechnical-assemblages` (Wave 3 / Track 5, closes `#62`)
- **Integrates:** Dense social relations/collectives/crises (`#58`), minds off the tick & WAL chronicler (`#61`), physical claims & seals (`#59`), multiplicative material chemistry & forensic marks (`#60`), and Quantum Mirror spirits/entanglement (`#63`)

## Reproducible Commands

```bash
scripts/agent/run cargo test -p uo-ecsr --test dense_relations_scale -- --nocapture
scripts/agent/run cargo test -p uo-world --test sociotechnical_assemblages_experiment -- --test-threads=1 --nocapture
scripts/agent/run cargo xtask check
```

## Optimization Summary (`uo-ecsr`)

1. **`recompute_collective_aggregates` (`crates/uo-ecsr/src/world.rs`):** Replaced repeated per-collective full-world `Opinion`/`Owes`/`HostileTo`/`AlliedWith` wildcard scans and per-edge `serial_of` lookups with indexed Flecs target/subject queries over `member_ids ∪ {collective}` (`<= 256` target threshold, falling back to `Entity`-indexed wildcard scans for larger polities).
   - **Before (debug, `dense_relations_scale`, 1,128 entities, 77,006 pairs, 25 collectives):** `2440.68 ms`
   - **After (debug, `dense_relations_scale`, 1,128 entities, 77,024 snapshot pairs, 25 collectives):** `119.34 ms` (**20.45× speedup**)
2. **`social_relations_of` (`crates/uo-ecsr/src/world.rs`):** Removed the unintended `&SerialComponent` world-scan term from `collect_subject_pair_relations` (`query::<()>()` with `.set_src(subject_id)`), restoring true `O(degree(subject))` reads inside `ObservationDigest::from_world`.
   - **Scenario 2 1,137-entity shard tick latency (debug):** `mean_tick_us` dropped from `1,262,155 us` to `51,245 us` (**24.6× speedup**), `max_tick_us = 368,700 us`.

## Scenario 1: The Britain Guildhouse Arson & Counterfactual Archive

Single SQLite op-log forked at `tick = 1` via `fork_branch_at` into 3 counterfactual branches (`uo-world/tests/sociotechnical_assemblages_experiment.rs`):

| Branch | Enforceable Claims | Guild Cohesion | Guild Wealth | Forensic Marks | Mirror Spirit (`Malas`) | Chronicle Books | `replay_op_log` Divergence |
| :--- | ---: | ---: | ---: | :--- | :--- | ---: | ---: |
| Baseline (`tick=1`) | `1800 gp` | `607` | `800` | `0` | `Latent (0)` | `—` | `—` |
| **A: Exposed + Arson (`Thermal=500`)** | `0 gp` | `401` | `0` | `Ash=1, Scorch=1` | `Ruptured (950)` | `11` | `None` |
| **B: `iron_lockbox` + Arson (`Thermal=500`)** | `1800 gp` | `533` | `800` | `0` | `Latent (0)` | `—` | `None` |
| **C: Counterfeit Infiltration (No Fire)** | `—` | `—` | `—` | `0` | `Resonant (350)` | `7` | `None` |

- **Branch C counterfeit scrutiny curve** (`forged_quality ∈ {300, 650, 900}` vs Bailiff `scrutiny ∈ {200, 500, 800}`): `0/3` detected @ `200`, `1/3` @ `500`, `2/3` @ `800`.
- `world_at_tick(..., 1)` matched `fork_snapshot` on all 3 branches.

## Scenario 2: Miasma Crisis, Salt Wards & 1,100-Entity Shard Scale

1,137 entities (`100` players + `1,000` mobiles + `25` nested collectives + `3` crises + `1` chronicler + `7` district items + `1` mirror spirit; `30` dense relations/actor):

| Metric | Measured Value |
| :--- | :--- |
| Flecs archetype tables (all 5 subsystems active) | `437` (`< 600` bound) |
| `recompute_collective_aggregates` (25 collectives) | `118.03 ms` |
| Mean / Max tick duration (debug) | `51,245 us` / `368,700 us` |
| Wake coalescing ratio (`raw / coalesced`) | `65.05×` (`22,899 / 352`) |
| Peak wake queue depth (`<= mind_count`) | `99 / 1104` |
| Budget calls (`Calibrated -> Rules` degradation) | `38` calibrated, `314` degraded (`mind=44, tier=270, shard=0`) |
| `Prominent` cast homeostasis (`3..=4`) | `3` |
| WAL `ChroniclerSidecar` `causal_records_invalid` | `0` |
| **Branch A (Unwarded Miasma `850`)** | `1/7` items survived, total integrity `499`, `21` `MiasmaResidue` marks, `Divergence = None` |
| **Branch B (`SaltLine` Ward Placed Before Surge)** | `7/7` items survived, total integrity `755`, `0` `MiasmaResidue` marks, `Divergence = None` |

## Scenario 3: Institutional Resilience Parameter Sweep (18-Run Matrix)

Deterministic `3 × 3 × 2` sweep across `Storage ∈ {Exposed, OakChest, IronLockbox} × Scrutiny ∈ {200, 500, 800} × Hazard ∈ {ThermalArson, CounterfeitWave}`:

| Storage | Scrutiny | Hazard | WealthRetained | CohesionDelta | FraudDet% | MirrorRuptures | Chronicles | Divergence |
| :--- | ---: | :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| Exposed | 200 | ThermalArson | `0gp (0%)` | `-367` | `100%` | `1` | `9` | `0` |
| Exposed | 200 | CounterfeitWave | `1500gp (100%)` | `-350` | `0%` | `1` | `9` | `0` |
| Exposed | 500 | ThermalArson | `0gp (0%)` | `-367` | `100%` | `1` | `9` | `0` |
| Exposed | 500 | CounterfeitWave | `1500gp (100%)` | `-233` | `33%` | `0` | `10` | `0` |
| Exposed | 800 | ThermalArson | `0gp (0%)` | `-367` | `100%` | `1` | `9` | `0` |
| Exposed | 800 | CounterfeitWave | `1500gp (100%)` | `-117` | `66%` | `0` | `10` | `0` |
| OakChest | 200 | ThermalArson | `1500gp (100%)` | `+0` | `100%` | `0` | `6` | `0` |
| OakChest | 200 | CounterfeitWave | `1500gp (100%)` | `-350` | `0%` | `1` | `9` | `0` |
| OakChest | 500 | ThermalArson | `1500gp (100%)` | `+0` | `100%` | `0` | `6` | `0` |
| OakChest | 500 | CounterfeitWave | `1500gp (100%)` | `-233` | `33%` | `0` | `10` | `0` |
| OakChest | 800 | ThermalArson | `1500gp (100%)` | `+0` | `100%` | `0` | `6` | `0` |
| OakChest | 800 | CounterfeitWave | `1500gp (100%)` | `-117` | `66%` | `0` | `10` | `0` |
| IronLockbox | 200 | ThermalArson | `1500gp (100%)` | `+0` | `100%` | `0` | `5` | `0` |
| IronLockbox | 200 | CounterfeitWave | `1500gp (100%)` | `-350` | `0%` | `1` | `9` | `0` |
| IronLockbox | 500 | ThermalArson | `1500gp (100%)` | `+0` | `100%` | `0` | `5` | `0` |
| IronLockbox | 500 | CounterfeitWave | `1500gp (100%)` | `-233` | `33%` | `0` | `10` | `0` |
| IronLockbox | 800 | ThermalArson | `1500gp (100%)` | `+0` | `100%` | `0` | `5` | `0` |
| IronLockbox | 800 | CounterfeitWave | `1500gp (100%)` | `-117` | `66%` | `0` | `10` | `0` |

## RFC-0006 Pillar Verification

- **A2 (Rootless ECSR) & B2 (Flat-Ontology Polities):** Physical documents (`deed`, `contract`, `charter`, `chronicle_book`), `Collective`s, `Crisis`es, `TerrainMark`s, and `MirrorSpirit`s are all peer entities linked by Flecs relations (`BackedBy`, `IssuedBy`, `ContainedIn`, `EntangledWith`, `DontFragment` social pairs); `437` Flecs tables at 1,137-entity scale.
- **B1 (Multiplicative Chemistry):** Zero item-vs-item branches; `"deed"`, `"contract"`, `"charter"`, `"chronicle_book"` inherit parchment `MaterialProps` and `"wax_seal"` inherits wax `MaterialProps`, so arson destruction vs `oak_chest`/`iron_lockbox` shielding vs `SaltLine` miasma defense emerge purely from integer math.
- **B3 (Deep Time) & B4 (Quantum Mirror):** Counterfactual branching (`fork_branch_at` / `world_at_tick`) and cross-facet `Malas` spirit resonance/rupture replay with `0` divergence across all 23 simulated branch timelines.
- **A5, B5 & B6 (Tiered Minds, Legible Causality & Single Bus):** Pure bounded `MindScheduler` wakes fold cross-assemblage summaries into `ObservationDigest::digest_hash`, emit `MindAct` + calibrated integer `CausalRecord`s, and audit cleanly via read-only WAL `ChroniclerSidecar` (`causal_records_invalid == 0`).
