<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# uo-mind

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

The broker that asks decision models what the shard's minds do, beside the shard and never in it ([RFC-0018](../../rfcs/0018-minds-off-the-tick.md) §4).

## Files

| File | What it is |
| --- | --- |
| [`broker.rs`](../../../crates/uo-mind/src/broker.rs) | The task that takes questions, asks the providers and keeps the caps. |
| [`ledger.rs`](../../../crates/uo-mind/src/ledger.rs) | What was spent in the running window, against its hard caps ([RFC-0018](../../rfcs/0018-minds-off-the-tick.md) invariant 4). |
| [`lib.rs`](../../../crates/uo-mind/src/lib.rs) | The broker that asks decision models what the shard's minds do, beside the shard and never in it ([RFC-0018](../../rfcs/0018-minds-off-the-tick.md) §4). |
| [`provider.rs`](../../../crates/uo-mind/src/provider.rs) | What the broker needs of a decision model, whichever it is ([RFC-0018](../../rfcs/0018-minds-off-the-tick.md) §4). |
| [`simulated.rs`](../../../crates/uo-mind/src/simulated.rs) | A model that is only played: it calls nobody, costs nothing, takes as long as it is told to and picks by dice. It stands where a real one will, so that budgets, delays and what the shard does with a choice can be measured before one is paid for. |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `provider.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `WHOLE` | `10_000` | All the odds there are, in basis points. |
