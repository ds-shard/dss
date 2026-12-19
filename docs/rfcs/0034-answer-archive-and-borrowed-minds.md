# RFC-0034: The Answer Archive — Keeping Every Model Call and Letting Lesser Minds Reuse It

- **Status:** Proposed (2026-12-19)
- **Owner:** the future `uo-mind` crate (archive writer, retrieval, the reuse ladder), `uo-db` (archive schema and migrations)
- **Depends on:** [RFC-0006](0006-design-pillars.md) pillars A5, B5 and B6, [RFC-0008](0008-op-log-ledger.md) (commands, causes, replay), [RFC-0011](0011-confidence-gated-swarm-routing.md) (Beta beliefs, expected-cost routing), [RFC-0018](0018-minds-off-the-tick.md) (tiers, digests, the broker, causal records)
- **Origin:** Owner's idea (2026-12-19): keep every LLM call, and later let a lesser mobile reuse old answers through Jev or a cheap flash LLM instead of calling a large LLM

## Context

RFC-0018 gives minds a broker (`uo-mind`) that sends an `ObservationDigest` to a provider (`Rules`, `Jev`, `Ml`, `Llm`) and turns the answer into a logged `GameCommand`. The command row keeps a **causal record**: provider, pinned release, question, a *hash* of the digest and a summary of the answer.

That record explains a decision. It does not keep enough to use the decision again. Three facts make that a waste:

1. **LLM answers are the expensive part of the shard.** RFC-0018's budget sketch puts Jev at about $0.05 a day. LLM replans and chronicles are "the real cost". Each one is paid once and then thrown away, except for a summary.
2. **Situations repeat.** A goblin war band meeting a caravan on a road, a merchant whose supplier died, a village facing a miasma. The thousandth case looks a lot like the first. Its answer is often good enough for the thousandth case too, once the names are swapped.
3. **Most minds are too poor to think.** `Common` minds get "one Jev decision, very rare". `Inert` minds get rules only. A hero's plan, paid for once, could shape the behaviour of a hundred villagers at nearly no cost.

Pillar A5 already splits models by role: LLMs are slow and creative, Jev answers typed questions with calibrated distributions, ML models are cheap once trained. This RFC uses that split. **LLMs generate the options, and cheaper models select among them.**

## Decision

### 1. Every model call is archived in full

The broker writes one **answer record** for every provider call that returns, and for every call that fails or times out:

| Field | Content |
| :--- | :--- |
| `answer_id` | hash of (canonical request, provider, release); the same id the causal record already carries as its digest hash, extended |
| `request` | the full `ObservationDigest` (plain, `Serial`-addressed data), the question kind and schema, the prompt template id and version |
| `provider`, `release` | as pinned in RFC-0018 §4 |
| `response` | the raw response (text, or Jev's distribution), and the parsed answer |
| `command_seq` | the op-log `seq` of the command it became, if any |
| `cost` | input and output tokens, price at call time, latency |
| `situation_key` | the canonical key of §3, and an embedding of it |
| `lineage` | `Fresh`, or `Borrowed { from: answer_id, rung }` (§4) |
| `epoch` | the rules epoch (§7) |

- **The archive is a separate SQLite file** (`answers.db`, WAL), not the world database. Its schema and migrations live in `uo-db`, next to the op-log schema; `uo-mind` writes it off the shard thread.
- **The archive is not world state.** Losing it changes cost and quality, never the world. Recovery, rewind and replay (RFC-0008) never read it.
- Payloads are compressed (zstd), and digests are stored once by hash, because many requests share one digest.

Rough size: a few thousand LLM calls a day at about 10 KiB each is tens of MiB a day before compression. This is small enough to keep for the life of a shard.

### 2. Outcomes are scored from the op-log

An archived answer is only worth reusing if it worked. An **outcome scorer** follows the op-log through the read-only WAL sidecar, the same way chroniclers do (RFC-0018 §7). For each answer that became a command, it records what followed:

- the command was rejected as stale or invalid (RFC-0018 §5): a failure;
- the plan's stated goal was reached within its horizon (target dead, goods sold, region held): a success;
- the mind died, fled or was demoted before the horizon: a failure;
- otherwise: no evidence.

Each answer holds a **Beta(α, β) belief that it works**, as in RFC-0011 §1. Success adds to α, failure to β. The belief is pooled up from the answer to its plan skeleton (§3) and then to its situation bucket, so a new answer starts from what its siblings did. Reused answers report their outcomes too, so the archive learns from every borrowing, not only from fresh calls.

Which facts count as "goal reached" depends on the question kind. Each kind declares its own scorer; a kind with no scorer is archived but never reused.

### 3. Answers are lifted to plan skeletons

A raw answer names `Serial`s: "attack 0x4001, then go to (1450, 1620)". It cannot be reused as is. After archiving, a **lifter** turns it into a **plan skeleton** with role slots bound to digest features:

```
attack <weakest hostile in range>, then retreat to <nearest ally camp>
```

- Roles come from a closed vocabulary that the digest already exposes (strongest relation, weakest hostile, nearest market, own collective, crisis origin …). A skeleton that needs a role outside the vocabulary is not reusable.
- The lifter is deterministic rules where it can be, and a flash LLM run offline in batches where it cannot. Lifting never runs on the request path.
- A skeleton is **bound** to a new digest by resolving each role. If a role does not resolve (no ally camp nearby), the skeleton does not apply.
- Speech is lifted the same way, into templates with role slots. Player-written text is never copied into a skeleton (§8).

The **situation key** is a bucketed, canonical form of the digest: mind tier and kind, biome, crisis and stage, threat level, vitals in coarse bands, and aggregates of the mind's collectives. It gives exact-match buckets. Its embedding gives similarity search within and across buckets.

### 4. The reuse ladder

When the broker serves a woken mind, it climbs a ladder from the cheapest rung up. Each rung either answers or passes the request up:

| Rung | What happens | Cost |
| :--- | :--- | :--- |
| 0. Exact hit | the same canonical request, release and epoch was answered recently; reuse its answer | a lookup |
| 1. Precedent | a skeleton from the same bucket binds, and its belief is strong and high; bind it and use it | a lookup and a bind |
| 2. Jev over precedents | the top *k* bound skeletons become the options of a typed Jev question, plus a `none of these` option; Jev returns a calibrated distribution | one Jev call |
| 3. Flash with precedents | a flash LLM gets the digest and the top *k* precedents as examples, and may adapt them | one flash call |
| 4. Fresh | the tier's full provider, as in RFC-0018 | one full call |

- **Rung 2 is the core idea.** The option space comes from past LLM answers, and Jev only selects. If `none of these` gets most of the probability mass, the situation is new, and the request goes up.
- **Choosing the rung is an expected-cost decision**, the same form as RFC-0011 §3: each rung's cost plus its chance of failure (from the Beta beliefs) times the cost of the next rung. The costs are policy constants in code, tunable by the owner.
- **Tiers cap the ladder.** A `Common` mind may climb only to rung 2, and a `Notable` mind to rung 3. `Prominent` and `Slow` minds may go to rung 4, and also go there on their own cadence, so the archive keeps getting fresh answers.
- **Budget exhaustion goes down the ladder**, not straight to `Rules`. This replaces the bare "LLM to Jev, Jev to `Rules`" degradation of RFC-0018 §4 with LLM → flash with precedents → Jev over precedents → precedent → `Rules`.
- **Exploration is on purpose.** A small fraction of requests that a lower rung could answer go one rung higher anyway, within budget, so precedents are checked against fresh answers and the library does not freeze.

### 5. Variety: borrowed answers are drawn, not picked

If every goblin facing a caravan does the same thing, the world feels dead. So:

- among precedents that apply, the broker **samples** by drawing from each one's Beta belief (Thompson sampling), not by taking the top score;
- one skeleton has a reuse cap per window and per region;
- a mind's personality components (when they exist) weight the draw.

### 6. Borrowing follows relations (optional, diegetic)

A mind may be limited to borrowing answers from minds it could plausibly have learned from: minds it `Knows`, members of its collectives, its culture, or anyone whose deed reached it as a fact or a rumour. Ideas then spread through the social graph like gossip. A war band copies a famous warlord's ambush; a village copies the neighbouring village's response to the miasma.

The search stays a lookup: the retrieval filter is the set of minds within the borrower's relations, which the digest already summarises (top *k* relations and collective aggregates). What this means in the story belongs in [the social world](../design/social-world.md) if the owner adopts it.

### 7. The causal record shows where an idea came from

The causal record of RFC-0018 §5 gains the answer's `lineage`. A borrowed command records the `answer_id` it came from and the rung that chose it. The inspector and chroniclers can then follow an idea back to the mind that first had it: "this goblin ambushed the caravan the way the warlord Grukk did at tick 1,204,330." This is pillar B5 applied to imitation.

**Epochs.** Game rules change between builds. Every record carries a rules epoch, raised by hand when a change makes old plans unsafe (new combat rules, new economy). Precedents from an older epoch are not used on rungs 0 and 1 and are shown to rungs 2 and 3 only as examples, flagged as old. A new pinned release of a provider does not change the epoch; it starts a fresh bucket of beliefs for rung 0.

### 8. Players' text and poisoning

- Digests can hold what players said. Player-authored text in the archive follows the account's retention: deleting an account or character (RFC-0012, RFC-0013) deletes or redacts its text in the archive.
- Players will try to steer minds into absurd answers so that others copy them. Only answers that became **valid commands with a scored success** can become precedents. Speech skeletons never carry player text. A skeleton whose outcomes collapse is retired, not left to decay slowly.

### 9. The archive is also a dataset

The archive is pinned, labelled data with outcomes. Offline it serves three uses that need no new storage:

- **Re-asking.** A new provider release can be evaluated by re-running archived digests in batch and comparing its answers and their scored siblings with the old ones, before the release is pinned.
- **Calibration.** Jev's rung-2 distributions can be checked against outcomes with Brier scores and reliability tables, as RFC-0011 §4 does for the swarm.
- **Distillation.** Skeleton choices with outcomes can train a small ML model (pillar A5) to act as a cheaper rung 2 for the commonest buckets.

## Invariants

1. **The archive is not world state.** Replay, recovery and rewind never read it; deleting it changes no fact.
2. **Reuse happens in the broker, off the tick.** The shard thread sees only a logged command, exactly as for a fresh answer (RFC-0018 invariants 1 and 2).
3. **Every borrowed command names its source** (`answer_id` and rung) in its causal record.
4. **Only scored successes become precedents.** An answer without an outcome scorer for its kind is archived but never reused.
5. **Bound skeletons pass the same checks as fresh answers.** The executor's precondition check and stale-command rejection apply unchanged.
6. **Player-authored text is never part of a skeleton** and follows the account's retention.

## Alternatives rejected

- **Provider-side prompt caching only:** it saves input tokens on a repeated prefix for minutes. It does not skip the call, and it does not let a cheaper model use the answer.
- **An exact-match cache only:** rich digests almost never repeat exactly, so the hit rate would be near zero beyond the `Common` tier.
- **Keeping only the causal record:** it explains a decision but cannot be re-asked, scored against siblings or used as training data.
- **Embedding similarity without lifting:** reuses an answer that names the wrong `Serial`s; the executor would reject most of them as stale, or worse, accept them against the wrong target.
- **Storing the archive in the world database:** couples the world's backups and migrations to a cache with a different size, lifetime and privacy policy.
- **Fine-tuning a model on the archive instead of retrieval:** loses the per-answer lineage that B5 asks for, and has to be redone for every rules epoch.

## Rollout

1. **Phase 0 — archive only.** Ships with RFC-0018 Phase 2 (the broker): every call is archived in full with its cost. No reuse yet. It already gives exact numbers on spend per tier and per question kind.
2. **Phase 1 — outcome scoring.** The sidecar scorer and per-answer beliefs, for the first question kinds that have a scorer.
3. **Phase 2 — rung 0.** Exact hits for `Common` digests, which bucket coarsely.
4. **Phase 3 — lifting and rung 1.** The role vocabulary, the rules lifter, situation keys and precedent binding. `Common` minds start using precedents.
5. **Phase 4 — rungs 2 and 3.** Jev over precedents and flash with precedents; the expected-cost rung choice; exploration.
6. **Phase 5 — relations and datasets.** Relation-scoped borrowing (§6), re-asking for new releases, distillation.

Each phase is measured with the RFC-0022 pipeline, and also with three numbers from the archive: hit rate per rung, spend per window, and the mean outcome of borrowed answers against fresh ones in the same buckets. A rung whose borrowed answers do clearly worse than fresh ones is turned off for that question kind.

## Open questions

- **The embedding model:** a local model (no per-call cost, no data leaves the host) or a provider's.
- **The thresholds:** how strong and how high a belief must be for rung 1, and *k* for rungs 2 and 3.
- **The role vocabulary:** which roles the digest must expose for the first question kinds.
- **Retention:** whether raw responses are kept for the life of the shard or pruned to skeletons after an epoch ends.
- **Visibility:** whether players see lineage ("learned from Grukk") in the inspector, or only staff and chroniclers.
- **Relation-scoped borrowing:** on by default, or a per-shard or per-tier option.
