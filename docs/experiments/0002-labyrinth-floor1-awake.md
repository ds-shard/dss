# Experiment 0002: The Labyrinth's First Floor Awake

- **Question (issue #342):** does the shard keep its 50 ms tick (20 Hz) with a crowd fighting in the nests of the first floor, and where does the time go?
- **Answer:** yes. With 100 players and the floor's own 229 creatures the p99 tick is 21 ms (25 ms an hour later); with 997 creatures on the floor it is 20 ms. About 60 % of a tick is spent on players' steps, most of it in one lookup that can be made cheap (below).
- **Scenario:** `floor1-nests` (RFC-0022 §3), revision of the PR that adds this file.
- **Measured:** 2026-12-25 on a cloud VM: 4 vCPUs of an Intel Xeon at 2.10 GHz, 15 GiB of RAM, Linux 6.18, release build of Rust 1.99.1. The bots ran on the same four cores.

## Reproducible Commands

```bash
cargo build --release -p uo-server -p uo-bench
target/release/uo-bench run --server target/release/uo-server \
  --scenario crates/uo-bench/scenarios/floor1-nests.toml --out floor1.json
```

`cargo xtask perf --base <rev> --scenario floor1-nests` compares two revisions, both of them at or after this one.

## What Was Awake

A creature is awake when a player is within 24 tiles of it. Counted by the shard once a second (`shard.life.*`); mean over the 30 s window, then the lowest second in it. Medians of the runs.

| Scenario | Runs | Creatures at the start | Awake | Fighting | Players fighting |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `floor1-nests` | 5 | 229 | 79 (51) | 48 (32) | 58 of 100 |
| the same, 48 more goblins in each nest | 3 | 997 | 259 (196) | 183 (118) | 89 of 100 |
| `shard`, for comparison | 2 | 1,000 rabbits and cats | 974 (950) | 0 | 0 |

The whole floor is never awake at once: its nests are up to 170 tiles wide, and 100 players in sixteen of them wake some 104 of the 229 creatures at most. Then the count falls, since the swordsmen win and the dead do not rise within a cycle (RFC-0043 §5). That is why the window opens 5 s after they go down and is short.

## Ticks

Median of the runs, with their range. The budget is 50 ms.

| | `floor1-nests` | with 997 creatures | `shard` |
| :--- | ---: | ---: | ---: |
| Tick p50 | 11.0 ms (10.0–11.5) | 12.0 ms (12.0–12.0) | 11.5 ms (11.5–11.5) |
| Tick p99 | **21.0 ms** (18.9–22.0) | **20.0 ms** (20.0–22.0) | 18.4 ms (17.9–18.9) |
| Slowest tick | 24.6 ms (24.6–29.7) | 25.6 ms (25.6–246) | 24.1 ms (23.6–24.6) |
| Ticks over budget, of 600 (`shard`: 1,200) | 0 | 0 (0–2) | 0 |
| Shard thread, of one core | 23 % | 25 % | 24 % |
| Phase `events` (what players do) | 6.9 ms | 2.5 ms | 2.3 ms |
| Phase `combat` (blows, chases, casts) | 1.8 ms | 4.5 ms | 0.0 ms |
| Phase `creatures` (wandering, hearing) | 1.0 ms | 3.7 ms | 7.7 ms |
| Phase `oplog` | 1.4 ms | 1.4 ms | 2.0 ms |

With more creatures the players stand and fight instead of running, so `events` falls as `combat` rises. One run of the crowd had two ticks over budget, the slowest of 246 ms. Its `oplog` phase was the only one above the other runs' range, so the likely cause is a stall of the VM's disk under a commit; that was not looked into further.

## Where the Time Goes

`events` costs some 0.37 ms for each event, nearly all of them steps, and in a longer run it rose from 6.8 to 13 ms a tick while the events rose by some 40 %. Stack samples of the shard thread (22 busy ones, so a rough share) had 10 in `weight::carried`, which a step calls twice: for what it tires (`overload_loss`) and for how loud it is (`step_is_heard`). It weighs a backpack through `EcsrWorld::items_in_container`, a cached Flecs query with the container as its variable. Its cost seems to follow every container in the world, not what is in the one asked for, and each creature that falls leaves one more, its corpse.

A prototype, not in this revision, asks Flecs for the children of that one entity instead (`each_child_of`, in `items_in_container` and `equipped_items`). Runs alternated with those above, on the same machine:

| `floor1-nests`, 5 runs each | This revision | Prototype |
| :--- | ---: | ---: |
| Tick p50 | 11.0 ms (10.0–11.5) | 7.0 ms (6.3–7.3) |
| Tick p99 | 21.0 ms (18.9–22.0) | 11.5 ms (10.5–12.5) |
| Phase `events` | 6.9 ms (6.8–7.6) | 2.6 ms (2.4–2.8) |

Awake (78) and fighting (50) were the same. It is proposed as a change of its own, with its own tests of order and replay.

## Limits

- One virtual machine, shared with the bots. The numbers compare revisions; they do not promise a figure for the machine a shard will run on. The same binary, run again an hour later on the same machine, had a p99 of 25 ms: compare only runs that alternate, as `cargo xtask perf` does.
- Nobody has a mind (RFC-0018): the target of 200 minds among 1,000 mobiles is still unmeasured.
- The bots fight with the sword they are born with. They do not heal, loot, cast essences or ride, and no bot was knocked out in a window of `floor1-nests`.
- The land is the shard's own, walls included, on tile data made up in memory (`stand_in_land`), and the bots arrive in the nests instead of walking there (`labyrinth_landing = "nests"`). The Labyrinth's clock is the real one: `labyrinth_hurry` is off.
- The 997 creatures come from `[[creatures]]` tables added to a copy of `floor1-nests.server.toml`: 48 of `a goblin` with the catalog's body and stats around the middle of each of the sixteen nests, and a warm-up of 8 s.
