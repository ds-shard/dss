# Experiment 0003: Minds Asked Off the Tick

What asking a model for three townsfolk costs, how late the answers come and what the tick pays
for it (RFC-0018 §4). The model is played: nobody was called and nothing was paid. The figures
are for choosing the real one and its budget, which is the owner's to do. Since then the owner
has put models off: a shard asks none unless its config says so, and utility AI decides where
this says the rules do (RFC-0018 §1).

## Reproducible Commands

```bash
cargo test -p uo-world --release --test thinking_townsfolk_experiment -- --ignored --nocapture
cargo xtask perf --base 44e8830 --head HEAD --scenario rafdonia-portal --repeat 3
```

The first runs the real shard, broker and op-log on a stopped clock, so its table is the same
every time. In each run somebody comes up to one of the three every five seconds for half an hour:
far busier than a real plaza, to reach the caps.

## How late they answer

The wait is from the tick the question leaves on to the tick the townsperson speaks. After 2 s the
rules speak instead, so nobody ever waits longer. A budget of 1,000 calls a day each, and one call
in 200 that fails:

| Model's median (p95 is three times that) | Decisions | By the model | Wait p50 | Wait p95 |
| ---: | ---: | ---: | ---: | ---: |
| 100 ms | 517 | 99 % | 100 ms | 300 ms |
| 300 ms | 481 | 99 % | 300 ms | 950 ms |
| 700 ms | 480 | 92 % | 700 ms | 1,600 ms |
| 1,000 ms | 480 | 84 % | 950 ms | 1,700 ms |
| 1,500 ms | 479 | 69 % | 1,200 ms | 1,900 ms |
| 3,000 ms | 479 | 29 % | 1,350 ms | 1,900 ms |

The shard adds nothing to the model's own time that a tick of 50 ms can show. A model with a
median of 700 ms or less decides nine times in ten; at 1.5 s three in ten of the answers paid for
come too late, and at 3 s seven in ten.

## What a budget buys

A model with a median of 300 ms, in the same half hour:

| Calls a day for each | Calls | Decisions | By the model |
| ---: | ---: | ---: | ---: |
| 1 (the default, RFC-0018) | 3 | 599 | 0.5 % |
| 5 | 15 | 597 | 2 % |
| 20 | 60 | 590 | 10 % |
| 100 | 300 | 550 | 54 % |

With one call a day, whoever comes first gets the model's choice and everybody after them the
rules'. No run made a call beyond its cap.

## What it costs

A question is about 75 tokens (300 bytes at four a token) before a provider adds its own
instructions. RFC-0018 reckoned with 2,000, which is kept here as the ceiling. The price of a day
is `calls x (tokens read x price read + tokens written x price written)`, and a month is 30 days:

| Model | Price per million, read / written | Per call | 3 calls a day | 580 (RFC-0018) | 4,000 (200 minds, 20 each) |
| :--- | :--- | ---: | ---: | ---: | ---: |
| Jev | $0.042 / free | $0.000084 | $0.01 a month | $1.46 a month | $10.08 a month |
| Claude Haiku 5.5 | $0.10 / $0.50 | $0.000225 | $0.02 a month | $3.92 a month | $27.00 a month |
| Claude Sonnet 5.6 | $2.00 / $10.00 | $0.0045 | $0.41 a month | $78.30 a month | $540.00 a month |

- **Tokens:** 2,000 read a call, and 50 written where writing is billed. A model that thinks
  before it answers writes more. At 75 tokens a call, Jev's 4,000 calls a day come to $0.38 a
  month.
- **Prices:** list prices read in December 2026; check them again before paying.
- **Delay:** none of these was called. OpenRouter showed a median of 0.07 s for Jev; the others
  must be measured with these questions before one is chosen.

## What the tick pays

100 played clients on the plaza for a minute, three runs a side on one quiet machine (median, then
the lowest and highest run):

| Metric | Before | After |
| :--- | ---: | ---: |
| `minds` phase, a tick | 1.3 us (1.2-1.4) | 15.2 us (13.6-16.9) |
| Tick, mean | 6.0 ms (5.5-6.6) | 6.2 ms (5.3-6.5) |
| Tick, p99 | 10.5 ms (10.5-11.5) | 11.5 ms (9.5-12.0) |
| Tick, longest (100 log in at once) | 241 ms (241-250) | 254 ms (252-284) |
| Commands logged | 270.4 /s | 270.7 /s |

The minds take 0.2 % of the tick, and mean and p99 stay within what one run differs from the next.
The longest tick, the one where everybody logs in, came out 5 % longer in all three runs; it is
five times the budget of a tick before this change as well.
