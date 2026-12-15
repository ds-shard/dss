# Research index

Master table of the vault. One row per Paper Card; `bib/references.bib` holds the citation data and is the source of truth for it.
`python3 scripts/research/fetch_papers.py --check-vault` checks that every row has a bib entry, a card, a year of 2020 or later and a DOI or URL.

Status: `seed` (not read yet), `triaged` (pass 1 done), `experiment-candidate` (worth a headless experiment), `rejected` (RFC-0006 rules it out).

| Pillar | Cards |
| --- | --- |
| [01-procedural-worlds](01-procedural-worlds/) Procedural worlds | 5 |
| [02-ecsr-and-deep-time](02-ecsr-and-deep-time/) ECSR and deep time | 8 |
| [03-material-physics](03-material-physics/) Material physics | 4 |
| [04-assemblages-and-rp](04-assemblages-and-rp/) Assemblages and RP | 6 |
| [05-info-theory-and-agency](05-info-theory-and-agency/) Info theory and agency | 7 |
| [06-minds-and-sifting](06-minds-and-sifting/) Minds and sifting | 9 |

| citekey | year | venue | pillar | status | one-line takeaway |
| --- | --- | --- | --- | --- | --- |
| [`khalifa2020pcgrl`](01-procedural-worlds/khalifa2020pcgrl.md) | 2020 | AIIDE | 01 | triaged | Level design as a Markov decision process: an RL agent edits a tile map until it is playable, then can generate new maps fast. |
| [`karth2021wavefunctioncollapse`](01-procedural-worlds/karth2021wavefunctioncollapse.md) | 2021 | IEEE ToG | 01 | triaged | WFC is constraint propagation over local adjacency patterns learned from an example; the paper formalises it and places it in PCG and ML. |
| [`earle2022illuminating`](01-procedural-worlds/earle2022illuminating.md) | 2022 | GECCO | 01 | triaged | Neural cellular automata trained with MAP-Elites give a whole archive of diverse level generators instead of one. |
| [`zhang2023arbitrarily`](01-procedural-worlds/zhang2023arbitrarily.md) | 2023 | NeurIPS | 01 | experiment-candidate | Train NCA generators with quality-diversity on small maps, then grow them to arbitrarily large maps with the same regular patterns. |
| [`todd2023level`](01-procedural-worlds/todd2023level.md) | 2023 | FDG | 01 | triaged | Fine-tuned language models can emit playable Sokoban levels; novelty and playability rise with data and prompting control. |
| [`zhou2021foundationdb`](02-ecsr-and-deep-time/zhou2021foundationdb.md) | 2021 | SIGMOD | 02 | experiment-candidate | FoundationDB's correctness rests on deterministic simulation testing: the whole cluster runs in one thread with simulated network, disk and clocks, so any failure replays from a seed. |
| [`budiu2023dbsp`](02-ecsr-and-deep-time/budiu2023dbsp.md) | 2023 | VLDB | 02 | experiment-candidate | DBSP turns any query over streams of changes into an incremental one with a small algebra: integrate, differentiate, delay. |
| [`gentle2025collaborative`](02-ecsr-and-deep-time/gentle2025collaborative.md) | 2025 | EuroSys | 02 | triaged | Eg-walker stores an event graph of edits and builds CRDT state only transiently when merging concurrent branches, so the log stays small and loads fast. |
| [`tasnim2026essence`](02-ecsr-and-deep-time/tasnim2026essence.md) | 2026 | ACM SAC | 02 | triaged | A formal model of archetype ECS (entity creation, composition, systems, archetype migration) plus a benchmark showing why archetype layouts win. |
| [`aotani2026commit`](02-ecsr-and-deep-time/aotani2026commit.md) | 2026 | PACMPL | 02 | triaged | A calculus for what observers of an ECS may see when structural changes are batched per commit window, with schedule independence proved in Rocq. |
| [`martingrise2026scenario`](02-ecsr-and-deep-time/martingrise2026scenario.md) | 2026 | IEEE GEM | 02 | triaged | Three ECS game servers (Unity DOTS, Unreal MASS, a Rust/Bevy server) differ in energy cost by scenario size, so the server engine can be chosen per scenario. |
| [`tasnim2026semantics`](02-ecsr-and-deep-time/tasnim2026semantics.md) | 2026 | ACM SIGAPP ACR | 02 | triaged | The journal version of the archetype ECS formalisation, adding deferred structural mutation and a GPU-resident variant. |
| [`sharma2026verifying`](02-ecsr-and-deep-time/sharma2026verifying.md) | 2026 | arXiv | 02 | triaged | Write an executable workload that asserts end-to-end properties instead of a formal spec; proving it never fails covers every interleaving and failure. |
| [`hu2020difftaichi`](03-material-physics/hu2020difftaichi.md) | 2020 | ICLR | 03 | rejected | A differentiable physical simulation language: write the simulator once and get gradients through thousands of time steps. |
| [`xue2023phy`](03-material-physics/xue2023phy.md) | 2023 | Nat. Mach. Intell. | 03 | triaged | Phy-Q measures physical reasoning as generalisation across 15 physical scenarios in a physics game, comparable between agents and humans. |
| [`hafner2022benchmarking`](03-material-physics/hafner2022benchmarking.md) | 2022 | ICLR | 03 | triaged | Crafter: an open-world survival benchmark whose score is the geometric mean of 22 achievement success rates, exposing broad capability instead of one return. |
| [`devlin2021probabilistic`](03-material-physics/devlin2021probabilistic.md) | 2021 | Comput. Games J. | 03 | experiment-candidate | Falling sand as a 2x2 block cellular automaton where only the toppling of stacked grains is random with probability p; p above 0.5 looks granular, p at or below 0.5 looks like a viscous fluid. |
| [`zheng2022ai`](04-assemblages-and-rp/zheng2022ai.md) | 2022 | Sci. Adv. | 04 | triaged | Two-level deep RL: worker agents learn to earn and trade while a planner learns tax schedules, trading off equality and productivity. |
| [`koster2022spurious`](04-assemblages-and-rp/koster2022spurious.md) | 2022 | PNAS | 04 | triaged | Arbitrary 'silly rules' that agents enforce with sanctions make groups learn compliance and enforcement faster, which helps them keep the rules that matter. |
| [`leibo2021scalable`](04-assemblages-and-rp/leibo2021scalable.md) | 2021 | ICML | 04 | triaged | Melting Pot evaluates multi-agent learning by generalisation to new co-players in many social-dilemma substrates. |
| [`jagannath2022beyond`](04-assemblages-and-rp/jagannath2022beyond.md) | 2022 | PACM HCI | 04 | triaged | Player-written server rules shape the culture of a community; a mixed-methods study of 1,920 rules across 60 Minecraft servers. |
| [`park2023generative`](04-assemblages-and-rp/park2023generative.md) | 2023 | UIST | 04 | triaged | LLM agents with a memory stream, reflection and planning produce believable daily life and emergent social events in a small town. |
| [`babitz2025how`](04-assemblages-and-rp/babitz2025how.md) | 2025 | Psychol. Rev. | 04 | triaged | Norms emerge when others also critique our actions: an actor-critic learner whose critic signal comes partly from other people reproduces real norm dynamics. |
| [`rosas2020reconciling`](05-info-theory-and-agency/rosas2020reconciling.md) | 2020 | PLoS Comput. Biol. | 05 | experiment-candidate | A practical, data-driven test for causal emergence: a macro variable is emergent when it predicts its own future better than the parts do. |
| [`heins2022pymdp`](05-info-theory-and-agency/heins2022pymdp.md) | 2022 | JOSS | 05 | triaged | A reference implementation of discrete active inference: generative models as matrices, actions chosen by expected free energy. |
| [`volpi2020goal`](05-info-theory-and-agency/volpi2020goal.md) | 2020 | IEEE TCDS | 05 | triaged | Combines empowerment (keeping options open) with task reward so an agent pursues goals while staying in high-control states. |
| [`aubret2023information`](05-info-theory-and-agency/aubret2023information.md) | 2023 | Entropy | 05 | triaged | A survey that organises intrinsic motivation in RL by information-theoretic quantities: surprise, novelty and skill learning. |
| [`villalobosarias2025minding`](05-info-theory-and-agency/villalobosarias2025minding.md) | 2025 | AIIDE | 05 | triaged | Intrinsic motivation changes how agents play, not only how fast they learn; reward matching can curb reward hacking. |
| [`riedl2026emergent`](05-info-theory-and-agency/riedl2026emergent.md) | 2026 | ICLR | 05 | triaged | An information-theoretic test of whether a group of LLM agents is an integrated collective, separating real cross-agent synergy from temporal coupling. |
| [`pitliya2026theory`](05-info-theory-and-agency/pitliya2026theory.md) | 2026 | CCIS | 05 | seed | Not read yet: by its title, active-inference agents that model other agents' beliefs in order to cooperate. |
| [`kreminski2021winnow`](06-minds-and-sifting/kreminski2021winnow.md) | 2021 | AIIDE | 06 | experiment-candidate | Winnow is a small query language for story sifting that matches patterns incrementally as events arrive, keeping partial matches alive. |
| [`kreminski2022select`](06-minds-and-sifting/kreminski2022select.md) | 2022 | ICIDS | 06 | triaged | Rank sifted story matches by how statistically unexpected they are, so rare event combinations surface first. |
| [`leong2022automated`](06-minds-and-sifting/leong2022automated.md) | 2022 | AAMAS | 06 | experiment-candidate | Sift stories by shape: track pairwise relationship scores over time and find arcs that match a sketched query arc with dynamic time warping. |
| [`clothier2023awash`](06-minds-and-sifting/clothier2023awash.md) | 2023 | ICIDS | 06 | triaged | Find stories while they are still forming and let a drama manager help them finish; the authors report more complete stories without harming the feel of emergent narrative. |
| [`lyu2026narrative`](06-minds-and-sifting/lyu2026narrative.md) | 2026 | IEEE CoG | 06 | triaged | Use composable sifting patterns to steer an emergent simulation toward stories, increasing their number while keeping emergence. |
| [`deo2024shepherd`](06-minds-and-sifting/deo2024shepherd.md) | 2024 | AIIDE | 06 | triaged | A drama manager that uses incremental story sifting to nudge fully autonomous characters toward narratively interesting choices, with no human in the loop. |
| [`lyu2025stories`](06-minds-and-sifting/lyu2025stories.md) | 2025 | FDG | 06 | triaged | Composable sifting patterns: higher-level stories are built from lower-level matched events, with an incremental sifter that curates compound events. |
| [`belbute2026plot`](06-minds-and-sifting/belbute2026plot.md) | 2026 | IEEE CoG | 06 | triaged | Find salient events without hand-written patterns by clustering log entries with Normalized Compression Distance, then narrate the survivors with an LLM. |
| [`ma2026dune`](06-minds-and-sifting/ma2026dune.md) | 2026 | arXiv | 06 | triaged | When an agent's stored fact changes, conclusions and plans derived from it must change too; treat them as materialised views over a dependency graph. |
