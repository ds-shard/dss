# RFC-0018: Minds Off the Tick — Tiered AI Actors, Wake-Ups and Dense Relations

- **Status:** Accepted (2026-12-22)
- **Owner:** `uo-ecsr` (`Mind`, relation storage), `uo-world` (wake queue, digests, mind commands), `uo-mind` (the broker)
- **Depends on:** [RFC-0006](0006-design-pillars.md) pillars A5, B5 and B6, [RFC-0008](0008-op-log-ledger.md) (commands, causality, replay), [RFC-0011](0011-confidence-gated-swarm-routing.md) (Jev as a calibrated decision source)
- **Origin:** Owner's long-term target (2026-12-11)

## Context

The owner's target shard holds about **100 players online and about 1,100 mobiles**, of which about **200 make routine calls to decision models**: Jev for typed tactical decisions, ML models to re-evaluate a position, LLMs to recompute macro-strategies and the day's activities. Some mobiles chronicle what happens on the shard.

Every player and mobile builds relations, and there are relations of relations: economies, groups, collectives. A mobile here carries far more relations than in a classic emulator.

Two facts set the shape of the design:

1. **The world is small for Flecs; the models are slow.** The shard thread runs a 50 ms tick (`ShardConfig::tick_interval`). A Jev answer takes a network round trip; an LLM answer takes from one to tens of seconds and costs per token. A tick that waits on a model stops the shard.
2. **Replay must never call a model.** RFC-0008 invariant 2 re-runs logged commands on the same build. A model's answer is not reproducible, so it must enter the world only as a logged command.

Pillar B6 already fixes the interface: minds read an observation digest and write through the same command bus as players. This RFC decides how minds are tiered, woken, fed, budgeted and stored.

## Decision

### 1. Four layers decide, and tiers say how often each may

Settled by the owner on 2026-12-26. A mind decides with four layers, each dearer than the one below:

| Layer | What it is | Where it runs |
| :--- | :--- | :--- |
| 1. Rules | deterministic rules: what a mind may do at all, and what it always does | the shard, on the tick |
| 2. Neuro-symbolic tools | utility AI, schedulers and the other AI craft of role-playing games and simulators: what is worth doing now, and when to look | the shard, on the tick |
| 3. Jev | a call for one typed choice | the broker (§4), off the tick |
| 4. LLM | a call for words or a plan | the broker (§4), off the tick |

- **Layers 3 and 4 work apart from each other**, and each builds on the two below: rules write the options a model may take, utility puts them in order, and when no answer comes utility's choice stands.
- **For now only layers 1 and 2 decide.** No model is asked on a shard unless its config says so, and no real one exists yet. All a mind does must therefore make sense with these two alone.
- **Layer 2 is legible and repeatable:** worths are whole numbers, dice are a hash of who, whom and the tick, and the causal record keeps every option's odds and the reasons for the one taken.

What each tier means in the game, and how promotion works as a story, is design and lives in [the social world](../design/social-world.md); this section owns only the engineering. A mind is a `Mind { tier, plan_due_tick }` component on a mobile (or on a collective entity, see §6). Tiers, with the owner's budgets per budget window:

| Tier | Examples | Wakes on | Models | Budget per mind |
| :--- | :--- | :--- | :--- | :--- |
| `Inert` | a common animal, a static guard | never | rules only | none |
| `Common` | most townsfolk | an extraordinary event only | one Jev decision | very rare, capped per shard |
| `Notable` | named NPCs, merchants, captains | relevant events | Jev | about 1 Jev call |
| `Prominent` | the 3 or 4 heroes, active crises (a goblinoid invasion, a polluting miasma) | events and their own cadence | Jev, ML, LLM for plans | about 20 Jev calls, plus LLM replans |
| `Slow` | gods, the grand plan of a crisis | their cadence, from aggregated factors | anything, including LLM | rich access, but a grand replan about once a month |
| `Chronicler` | shard chroniclers | new history in the op-log | LLM | per chronicle entry |

- **Promotion and demotion are commands** (`GameCommand::SetMindTier`), logged like any other, so the op-log explains why a goblin became a warlord (B5). A `Common` mind that meets an extraordinary event may be promoted.
- Budgets are per mind and per tier, and the shard also has a total cap per window and per provider.
- `Slow` minds think from aggregates (§6), not from raw events, so their rare replans cost one large call, not a stream of small ones.

### 2. Wake-ups, not polling

No mind is asked "did anything change?" every tick. A mind thinks when something marks it:

- **The tick's own facts.** `EcsrWorld::drain_facts` hands the shard loop every fact of the tick. The mind scheduler in `uo-world` reads that stream and wakes the minds it concerns: a hostile entered range (grid diff), an ally or leader died, a relation to it changed, its crisis changed stage. Today `build_world` turns fact recording on only when a database is configured, and `take_logged_facts` drops facts about guest mobiles before logging. So minds turn recording on whether or not the shard persists, and the scheduler reads each drained batch before that filter; persistence still logs only the filtered facts.
- **Flecs observers and custom events** for in-world signals that are not facts (for example a perceived fight nearby). An observer only appends `(mind, reason)` to the in-memory wake queue.
- **Cadence.** `plan_due_tick` wakes `Prominent` and `Slow` minds on schedule.

Rules for observers and wake hooks: they never mutate the world, never do I/O and never call a model. The wake queue is not world state: nothing in the world depends on it except through logged commands, so it is neither snapshotted nor replayed. Several wakes of one mind before it is served coalesce into one entry, and the queue never grows without bound: at most one entry per mind, each holding one count per reason kind (a fixed set) and the newest tick and the few most notable subjects per kind (capped, oldest dropped). The digest reads that summary, not a list of every event.

### 3. Digests are plain data copied off the world

When a woken mind is served, the shard thread builds an `ObservationDigest`: plain, `Serial`-addressed data (no Flecs ids), bounded in size so it fits the tier's token budget:

- the mind itself (position, vitals, plan, tier);
- what it perceives, from the spatial grid;
- its strongest relations (top *k* by weight, §6) and the aggregates of the collectives it belongs to;
- the recent facts that concern it, with their causes.

`World` is `!Send`, so the digest is copied out and the broker never touches Flecs.

### 4. The broker runs beside the shard, never inside it

A new crate, `uo-mind` (tokio, no `flecs_ecs`), receives digests through a channel and owns:

- **Providers** behind one model-agnostic trait: `Jev`, `Ml`, `Llm`, `Rules`. Releases are pinned and named, as in RFC-0011, so calibration and cost accrue on a fixed model.
- **Queues per tier with priorities**, one request in flight per mind, timeouts and per-provider concurrency limits.
- **Budgets as hard caps per window.** An exhausted budget degrades the request (LLM to Jev, Jev to `Rules`); it never blocks the tick and never queues without bound.
- **Fallbacks** when a provider is down: the same degradation path.

**As built (Phase 2).** What crosses the channel is a question, not the digest itself: the shard puts the digest into words and lists what the mind may do, and a provider picks from the list with odds. So a model can do nothing the shard did not offer, every provider answers the same form (Jev's *Choice*), and the words of the world stay the shard's. No name or line of a player goes into a question, because whoever serves the model reads it. The lower layers are not providers of the broker: it declines, with the reason, and the shard goes by its own choice on the world as it stands then.

### 5. Answers come back as logged commands

An answer becomes a `GameCommand` (new mind variants, such as setting a plan or choosing an action), pushed into the shard inbox like a player's packet and applied at a tick boundary.

- The command carries `based_on_tick`, the tick of its digest. The executor re-checks its preconditions against the current world (target still alive, still in range) and rejects a stale command with a `CommandRejection`, logged as such.
- The command row stores a **causal record**: provider, pinned release, question, a hash of the digest and the answer's distribution or summary. Every AI decision is thus legible (B5), and the chronicler and inspector can show why it happened.
- Replay (RFC-0008 invariant 2) re-runs the logged command, never the model.

### 6. Dense relations do not fragment the world

In Flecs every distinct `(Relation, target)` pair on an entity normally creates a new archetype table. Social and economic relations have many targets per mobile, so they would split the world into tens of thousands of tables.

A measurement on the fork's main (`76d6504`, release build, 2026-12-12): 1,100 entities with 30 random `(Knows, target)` pairs each.

| Storage | Tables | Insert | 200 "who knows X" queries | 200 "whom does X know" scans |
| :--- | ---: | ---: | ---: | ---: |
| fragmenting (default) | 347 → 32,464 | 211 ms | 0.90 ms | 0.27 ms |
| `DontFragment` | 348 → 348 | 9.5 ms | 0.16 ms | 0.08 ms |

So:

- **Structural relations with one or few targets stay fragmenting**: `InFacet`, `ContainedIn`, `EquippedBy`, `HeldBy`, `Targeting`. Queries filter on them and they rarely change.
- **Many-target social and economic relations are `DontFragment`** (knows, opinion, owes, trades with, member of a collective), with their weight as pair data (`(Opinion, target)` holding a score).
- **Relations of relations are entities.** A guild, a market, a crisis or a collective is an entity (B2), and relations about it are ordinary pairs on it. There is no hypergraph.
- **Aggregates are computed on cadence**, by systems, and cached as components on the collective (cohesion, wealth, threat). `Slow` minds and digests read these instead of walking the graph.

Before a relation becomes `DontFragment`, its traits (`Exclusive`, `Symmetric`) and the snapshot and fact code are checked against it, because not every trait combination is supported.

### 7. Chroniclers read the log, not the world

Chroniclers are `uo-mind` clients that follow the op-log through the read-only WAL sidecar RFC-0008 §4 already allows. They never load the shard thread. A chronicle that should exist in the world (a book, a herald's proclamation) is written back through a command.

## Budget sketch

An illustration of the owner's budgets, assuming the window is one real day, 20 `Prominent` minds and 180 `Notable` ones:

- Jev: 20 × 20 + 180 × 1 = 580 calls a day. With a 2,000-token digest that is about 1.2 million input tokens; at Jev's price on 2026-12-10 ($0.042 per million input tokens, output free) it costs about $0.05 a day.
- LLM replans of `Prominent` and `Slow` minds and chronicle entries are the real cost and are capped by tokens per window, per model.

## Invariants

1. **The tick never waits on a mind.** No model call, network I/O or blocking channel receive runs on the shard thread.
2. **Replay never calls a model.** A mind changes the world only through logged commands.
3. **Every mind command carries its causal record** (provider, release, question, digest hash).
4. **Budgets are hard caps.** Exhaustion degrades a request to a cheaper provider; it never blocks and never grows a queue without bound.
5. **Wake hooks are pure.** Observers and the scheduler never mutate the world or do I/O.
6. **The wake queue is bounded:** one entry per mind, with a fixed-size summary of its reasons.

## Alternatives rejected

- **Calling models from systems or observers:** stops the tick for seconds and breaks replay.
- **Polling every mind each tick:** 1,100 mostly idle checks per tick to find a few wakes.
- **Fragmenting pairs for every relation:** about thirty thousand tables at this scale, measured above.
- **A separate graph database for social relations:** a second source of truth outside the op-log, which then needs its own replay and rewind.
- **Moving to ModernUO or POL for the AI work:** both can call models asynchronously, but neither has logged commands with causes, replay or a timeline. Those would have to be built on an object model that was not designed for them. The real cost of staying here is game content, not performance.

## Rollout

1. **Phase 0 — relation storage:** pick the first many-target relations, mark them `DontFragment`, and add a test that fails if building the reference world of §6 grows the table count beyond a bound.
2. **Phase 1 — minds without models:** `Mind` and tiers, the wake queue fed by the fact stream and by observers, digest building, and the `Rules` provider only. Tests cover coalescing, cadence and stale-command rejection.
3. **Phase 2 — the broker and Jev:** the `uo-mind` crate (catalog row and `AGENTS.md` in the same PR), budgets, timeouts, degradation, mind commands with causal records in the op-log.
   - **Built:** the broker, with a played model in Jev's place, and the first minds of the live shard: three `Notable` townsfolk of Rafdonia's plaza, who decide what to do about a player who comes near (`MindAction::Address`). Cost and delay are measured in [experiment 0003](../experiments/0003-minds-asked-off-the-tick.md).
   - **Built since, layers 1 and 2:** those three decide by utility AI (`minds/utility.rs`), with no model asked: what a visitor needs from them (a fall not yet mended, no weapon in hand), a wound, how soon a portal opens or closes, how long the two have not met, and how many just spoke to the visitor.
   - **Built since, in layer 2:** the day of the townsfolk (`routines.rs`). Every ten seconds a scheduler weighs, for each of the plaza's ten, what the hour asks against keeping the post: a meal at the inn, the evening there with the others, where tales go round, and the night by the plaza's edge, a little off the clock for each on each day. The innkeeper works late, sees to the shops in the afternoon and sleeps from 3 to 9. While a portal to the Labyrinth stands open, and a minute before, the post outweighs the hour, for explorers come and go then. Rules come first: nobody leaves whoever waits at its post, for up to an hour of the world, and an innkeeper never leaves a guest who rests. They serve wherever they stand, asleep or not, and any of them tells where another is ("onde está o ferreiro?"). They walk while a player may see it and are simply there otherwise, always by logged commands. Off on a `[test]` shard. The hours and places are provisional.
   - **Left in layer 2:** more of the townsfolk deciding by utility what to say, and routines for people outside the plaza.
   - **Left in layers 3 and 4, when the owner wants them:** a provider that asks Jev, once the owner picks the model and its budget, with the books kept on disk before it is paid for. Minds decided on the tick (crises, heroes, the `jev-sim` of the experiments) still go by `MindProvider`.
4. **Phase 3 — LLM plans:** replans for `Prominent` minds and the monthly cadence of `Slow` minds from aggregates.
5. **Phase 4 — chroniclers:** WAL sidecar readers that write chronicle entries.

## Open questions

- **The budget window:** the owner's figures (about 20, about 1, almost never) need a unit of time. This RFC, and the shard, assume one real day until the owner says otherwise.
- **How long is a game day and a game month**, for cadences.
- **Which LLM** and its token cap per window.
- **Who decides promotions:** a rule, a Jev question, or both.
- **Fairness under load:** if many `Prominent` minds wake together, whether the queue orders by tier, by wait time or by the size of the event.
