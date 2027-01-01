# RFC-0011: Confidence-Gated Routing of Flash Worker Swarms

- **Status:** Accepted (2026-12-30; proposed 2026-12-10)
- **Owner:** Root workspace (`xtask/src/swarm.rs`, `scripts/agent/deepseek`, `.agents/guides/parallel-agents.md`)
- **Extends:** [RFC-0007](0007-autonomous-agent-swarm.md) (external workers)
- **Depends on:** [RFC-0006](0006-design-pillars.md) pillars A5 (AI, ML and JEV as first-class actors) and B5 (legible causality)

## Context

RFC-0007 added DeepSeek workers so the lead can fan out many slices cheaply. Each dispatch still needs a decision the lead makes by gut feel:

1. **Which model?** `deepseek-flash` is the cheapest, `deepseek-v4-pro` costs more, and a Claude `crate-worker` costs far more than either.
2. **How many attempts?** Flash attempts are cheap enough to run several in parallel and keep the best. That is only worth it when one attempt is unlikely to pass.
3. **When to give up and escalate?** A slice that failed twice on flash should not get a third flash attempt by default.

Answering these well needs a calibrated estimate of "will this worker solve this slice". Pillar A5 already commits the project to decision models (LLMs, ML, JEV) whose interfaces stay model-agnostic. The swarm is a low-risk place to build that interface first. Every outcome is checkable: the gate is green or red, and the PR lands or does not.

## Decision

### 1. Confidence is a Beta belief, not a number

A decision model states its confidence that worker model `m` passes slice `t` as **Beta(α, β) pseudo-counts**, never as a bare probability. The mean is the confidence. The strength `α + β` says how much evidence backs it. A model that says "0.9" after one observation and one that says "0.9" after 200 are then visibly different, and combining sources is plain addition.

### 2. The default estimator learns from a local ledger

`cargo xtask swarm record <branch> <model> pass|fail` appends one outcome to `.claude/swarm-ledger.tsv` in the shared root (git-ignored, append-only, one line per attempt). A *pass* means the worker's commits landed without code written by the lead (follow-ups through the same worker are allowed). A *fail* means the attempt was red at the gate, discarded, rewritten by the lead, or escalated.

The estimator pools three levels. Each level's posterior is shrunk to a fixed strength and becomes the next level's prior:

| Level | Data | Shrunk to |
| :--- | :--- | :--- |
| Model | policy prior + outcomes in other buckets | 4 pseudo-observations |
| Bucket `<area>:<type>` (from `<type>/<area>-<topic>`) | outcomes on other tasks in the bucket | 2 pseudo-observations |
| Task (branch, with `-tryN` attempts folded in) | outcomes on this task | — |

The task level is weak on purpose. Difficulty varies far more between slices than between buckets, so a failed attempt on *this* slice predicts the next attempt better than a sibling's failure does. A unit test pins this ordering.

### 3. Routing minimises expected cost over an escalation ladder

For every candidate (model `m`, `n` parallel attempts, `n ≤ 4` because about five builders fit on one machine):

```
cost(m, n) = n·(c_m + gate) + (1 − P)·review + P·(round + escalation)
P          = E[(1 − p)^n] = Π_{i<n} (β + i) / (α + β + i)
```

`P` is the exact chance, under the Beta belief, that all `n` attempts fail. It is larger than `(1 − mean)^n` because the attempts share one unknown rate. This correlation is what keeps the router from betting on many attempts of a model it knows little about. `escalation` is the cheapest expected cost among stronger models (Claude escalates to the owner), so the ladder is costed from the top down. Costs are in units of lead attention, and they are policy assumptions, set in code and owner-tunable:

| flash | pro | claude | gate re-run | review | extra round | owner |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 3 | 25 | 0.5 | 4 | 6 | 100 |

With an empty ledger the router sends 3 parallel flash attempts. After a dozen flash failures in a bucket it moves to pro. Flash still remains a cheap gamble at 1/25 of Claude's cost, until failures *on the task itself* push the slice up to Claude. Once Claude has failed a task, or when every worker option costs at least the owner handoff, the router stops and hands the slice back to the owner instead of naming another worker; it prints every candidate it weighed either way.

### 4. External decision models earn their weight

`swarm route <branch> --source jev --evidence flash=8:1 --evidence pro=5:2` adds an external model's pseudo-counts at the task level. Each route records both the combined prediction and the ledger-alone prediction. `swarm calibrate` joins every outcome to the latest route of its task and model that precedes it in the ledger (position, not the one-second timestamp, orders a route recorded in the same second), then reports per source:

- the Brier score against the base-rate predictor and against the ledger alone on the same slices, and
- a five-bin reliability table.

A source is **calibrated** after 30 joined pairs, if its Brier score beats both. Until then its evidence is scaled down to at most 2 pseudo-observations per worker model: an uncalibrated model counts for no more than two observed attempts on the slice. Because the task level is weak, that can still tip a close call. In a uo-net bucket whose only record is a dozen flash failures, `--evidence flash=30:0` from an uncalibrated source moves the route from 2 × pro back to 3 × flash. It cannot outweigh failures already recorded on the slice itself, and the cost of a wrong tip is bounded by §5. This is how an ML classifier or an LLM judge joins the swarm: it emits Beta pseudo-counts for the slice and is promoted mechanically once it beats the ledger.

### 4a. Jev, the first external source

[Jev](https://docs.typesafe.ai/introduction) (TypeSafe) is a *System One* model. It writes no text. It answers typed questions (Choice, Score, Noul) with probability distributions trained for calibrated decisions. `scripts/agent/jev <task-file>` asks one **Choice** question: *the cheapest tier (`flash`, `pro`, `claude`, `none`) whose change would pass the gate and review without the lead rewriting it*. It prints `--source <jev-release> --tiers flash=p,pro=p,claude=p,none=p` for `swarm route`.

- **One question, every tier.** A stronger tier is assumed to pass whenever a weaker one would, so `P(m passes)` is the cumulative probability up to `m`. Each tier then becomes `k·p : k·(1 − p)` pseudo-counts (`--strength`, default 8, capped at 2 until calibrated).
- **Probabilities, not `confidence`.** Jev's `confidence` measures how concentrated the answer is, not whether it is right (its docs say so). The router reads `probabilities`, as Jev's docs advise for gating on a Choice.
- **Pinned release, calibration per release.** Jev's answers can change between releases, so the script pins `jev-1.14.0` (`JEV_MODEL` overrides it) instead of following `jev-latest`, and names the source after the release that answered. Trust accrues on one fixed model; an upgrade is a deliberate edit that starts a new source, capped until it earns its own 30 outcomes. All releases cost the same ($0.042 per million input tokens, output free, 2026-12-10), so price never decides the version.
- **Calibration is checked here, not assumed.** Jev's calibration holds across groups of predictions and was trained on general decisions, not on predicting coding agents. `swarm calibrate` measures it on this repository's outcomes before it gets full weight.
- **Data egress.** The task file goes to `api.typesafe.ai`. Accepted by the owner (2026-12-10) on the same terms as DeepSeek (RFC-0007): never for tasks with secrets. The owner's TypeSafe key comes from `TYPESAFE_API_KEY` and is never written to the repository or the ledger.
- **First live call** (2026-12-10, `jev-1.14.0`): issue #19, a one-line `AGENTS.md` fix, came back `flash` 0.93, `pro` 0.02, `claude` 0.04, `none` 0.01. Capped, this moved the route from 3 × flash (p 0.50) to 2 × flash (p 0.72).

### 5. Confidence never weakens a gate

Confidence chooses the worker model, the number of attempts, and the escalation step. Nothing else. It never skips `cargo xtask check`, the lead's re-run of it, a `boundary-reviewer` or `wire-verifier` round, or the rule that only the lead pushes. A wrong route costs a wasted cheap attempt or an unnecessary Claude run. It never costs a bad merge.

### 6. Legible decisions

`swarm route` prints every candidate it weighed (α, β, chance that all attempts fail, cost) and one line naming the chosen route and why. With `--record` it appends that decision to the ledger. This is pillar B5 applied to the swarm: the causal log entry exists before the work starts.

## Alternatives rejected

- **A fixed rule ("flash first, pro on failure, Claude on second failure").** It ignores what the ledger learns about buckets and cannot use an external model at all.
- **A single confidence threshold on a point estimate.** It treats "0.7 from 3 outcomes" like "0.7 from 300", and it gives no principled answer for *how many* parallel attempts to run.
- **Counting best-of-n attempts as independent.** `1 − (1 − p̄)^n` overstates the gain of more attempts. Ten flash attempts would look nearly certain on a bucket the ledger has barely seen.
- **Letting high confidence skip review.** Rejected by invariant: review depth is fixed by what changed (packets get `wire-verifier`), never by how sure a model was.
- **A committed ledger.** Every outcome would need a PR. The ledger is local operational data, like `.claude/worktrees/`.

## Consequences

- The lead runs `swarm route --record` before each dispatch and `swarm record` after each attempt. Neither command touches the network or the GitHub API.
- Priors and costs are guesses until the ledger has data. `swarm calibrate` makes it visible when the ledger alone is still no better than the base rate.
- Parallel attempts use branches `<branch>-try2 … -tryN`, each with its own worktree and OpenCode session. Only the kept attempt becomes the PR; the others are removed with `scripts/agent/wt --rm`.
- Green attempts that were not kept are not recorded, because nobody reviewed them, while every red attempt is. The per-attempt pass rate is therefore biased low. This is accepted on purpose: the bias pushes routes toward stronger tiers, never toward a weaker gate.

## Open questions

> Accepted on 2026-12-30 with these still open. Whoever builds one of them asks the owner first, and the answer goes here.

- More Jev questions in the same call: a Noul *"the task states a checkable acceptance test"* as a dispatch gate, or a Score of the expected review rounds. Each needs its own calibration source before it steers anything.
- Task features beyond the branch name (files touched, diff size of similar landed PRs) for an ML estimator, through `--evidence`.
- Measured costs (wall time, API spend, review rounds) could replace the policy table once the ledger records them.
