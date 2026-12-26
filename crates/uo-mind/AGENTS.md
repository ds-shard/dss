# AGENTS.md — `uo-mind`

- **Role**: the broker of RFC-0018 §4. The shard sends a `Question` (what a mind sees, in words, and the options it has) and gets one `Answer` back: an option with its odds, or why nobody chose. `uo-world` writes the questions and turns answers into commands (`minds/thinkers.rs`); nothing here knows the game.
- **Never in the tick**: `spawn` runs on the runtime of whoever boots the shard, not on the shard's thread. The shard uses `try_send` and `try_recv` alone. MUST NEVER depend on `flecs_ecs` or `uo-world`.
- **A model only picks**: a provider returns an index into the options and odds that add up to `WHOLE`; anything else is a failure (`Reply::fits`). It never writes what a mind says or does.
- **Every question is answered**, once, within `BrokerConfig::patience`, whatever a provider does (fails, panics, hangs). `tests/broker.rs` holds that on a stopped clock.
- **Caps are hard** (`ledger.rs`): a call is charged before it is made, at the most tokens it may use, and gives back what it did not. One that failed or timed out stays charged, for it may have been billed. Per window: calls and tokens for each `Rung`, calls for each mind by tier.
- **The ladder**: the richest provider first. A question goes to the first rung that serves its tier and has budget, down on a failure, and is `Declined` past the last: the shard's own layers (RFC-0018 §1) decide then.
- **Before a rung that costs money**: the books are in memory, so a restart opens a new window. Keep them on disk first (RFC-0037's archive would). A key comes from the environment, and neither it nor a question goes into an error, a log line or the op-log.
- **`Simulated`** calls nobody. It is what the shard asks until the owner picks a model and its budget (RFC-0018, open questions).
- **Allowed internal deps**: `uo-types`, `uo-ecsr` (for `MindTier`).
