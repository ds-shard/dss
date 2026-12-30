# Architecture RFCs — `dss`

> **Rules live in `AGENTS.md`. Rationale lives here.**
> World design (what the game is: protagonism, crises, collectives) lives in [`docs/design/`](../design/README.md).

RFCs record *why* a non-obvious design decision was made, what alternatives were rejected, and what invariants must hold.
If a PR alters behavior pinned by an RFC, the PR MUST update the RFC in the same commit/PR.

## Status, supersession and numbers

- **Status** is the owner's word, written on an RFC's first lines and in the index: **Accepted** (the owner accepted the decision; its *Rollout* and *Follow-ups* say what is built), **Proposed** (written before or with its implementation, not yet accepted) or **Suggested** (a study or a direction for discussion; no PR may cite it as a decision). A whole RFC that a newer one replaces becomes **Superseded**.
- **A decision that replaces an older one is marked on both sides, in the same PR.** The newer RFC's header says `Supersedes:` (the whole older RFC) or `Amends:` (named sections of it; the rest stands), and the older RFC's header says `Superseded by:` or `Amended by:` with the same sections. The replaced text stays where it was, under a one-line note naming the newer RFC, so the history can be read. A follow-up that is done is struck through and names the RFC that did it.
- **Numbers are never reused or skipped.** A new RFC takes the highest number in the index plus one. A number claimed by an open PR is held by an index row with no file, with the status `Reserved (PR #N)`, until that PR lands and replaces the row with its own.
- **Small decisions get short RFCs too.** A choice with a real alternative (which crate, which cell size, which default) is an RFC of a page or less: Context, Decision, Consequences, Alternatives rejected. It takes the next number like any other.
- `cargo xtask guards` checks all of this (`rfc-index-guard`): one file and one row per number, no number skipped without a reservation, rows in order with the status of their files, and supersession headers that name each other back.

## Index

| RFC | Title | Status |
| :--- | :--- | :--- |
| [0001](0001-ecsr-not-a-tree-architecture.md) | ECSR ("Not-a-Tree") Architecture with Rust + Flecs v4 | Accepted |
| [0002](0002-uo-network-protocol-quirks.md) | Ultima Online Wire Protocol Quirks & Network Stack Design | Accepted |
| [0003](0003-agent-governance-and-land.md) | Hybrid Ardia + outl.app Agent Governance & Autonomous `land` | Accepted |
| [0004](0004-client-gameplay-wire-couplings.md) | Gameplay ↔ Wire-Byte Couplings & the ECSR Projection Boundary | Accepted |
| [0005](0005-pol-lessons-for-rhizomatic-ecsr.md) | Lessons from POL Server for a Rhizomatic ECSR Shard | Proposed |
| [0006](0006-design-pillars.md) | Design Pillars: Rhizomatic Simulation, Procedural Worlds & Legible AI | Accepted |
| [0007](0007-autonomous-agent-swarm.md) | Autonomous Agent Swarm (Parallel Worktrees, Teams, Land) | Accepted |
| [0008](0008-op-log-ledger.md) | Op-Log Ledger: Tick-Stamped Commands, Facts and Checkpoints | Accepted |
| [0009](0009-terrain-cells-biomes.md) | Terrain Cells, Biomes, Marks and Tile Projection | Accepted |
| [0010](0010-server-driven-ui-and-client-fork.md) | Server-Driven UI, Authoring Tools and the Shard Client Fork | Accepted |
| [0011](0011-confidence-gated-swarm-routing.md) | Confidence-Gated Routing of Flash Worker Swarms | Proposed |
| [0012](0012-accounts-and-characters.md) | Accounts with Passwords and Characters That Stay in the World | Accepted |
| [0013](0013-character-creation.md) | Character Creation, Slots and Deletion | Accepted |
| [0014](0014-mobiles-in-view.md) | Mobiles in View and What They Wear | Accepted |
| [0015](0015-skills.md) | Skills: Starting Skills, the Skill Window, Locks and Gains of Skills and Stats | Accepted |
| [0016](0016-names-paperdolls-status.md) | Names, Paperdolls and Status Bars | Accepted |
| [0017](0017-shard-client.md) | The Shard Client: a ClassicUO Soft Fork Now, a Rust Client Next | Proposed |
| [0018](0018-minds-off-the-tick.md) | Minds Off the Tick: Tiered AI Actors, Wake-Ups and Dense Relations | Accepted |
| [0019](0019-creatures-that-wander.md) | Creatures That Spawn and Wander | Accepted |
| [0020](0020-reflexes.md) | Reflexes: Creatures That Notice Players | Accepted |
| [0021](0021-items-on-the-ground.md) | Items on the Ground | Accepted |
| [0022](0022-performance-pipeline.md) | A Performance Pipeline That Compares Two Revisions | Accepted |
| [0023](0023-combat-and-death.md) | Combat and Death | Accepted |
| [0024](0024-a-world-to-walk.md) | A World to Walk: Regions, Light, Weather, Doors and Travel | Accepted |
| [0025](0025-gold-stacks-weight-bank.md) | Gold, Stacks, Weight and the Bank | Accepted |
| [0026](0026-people-and-vendors.md) | People the Shard Plays: Bankers and Vendors | Accepted |
| [0027](0027-notoriety-and-guards.md) | Notoriety and Guards | Accepted |
| [0028](0028-gathering-and-crafting.md) | Gathering and Crafting | Accepted |
| [0029](0029-poison-and-paralysis.md) | Poison and Paralysis | Accepted |
| [0030](0030-secure-trade-and-parties.md) | Secure Trade and Parties | Accepted |
| [0031](0031-fine-movement-and-pathfinding.md) | Fine Movement, Deterministic Steps and a Pathfinding Stack | Suggested |
| [0032](0032-taming-pets-and-mounts.md) | Taming, Pets and Mounts | Accepted |
| [0033](0033-rafdonia-labyrinth-vertical-slice.md) | Vertical Slice: Rafdonia Island, the Two-Portal Labyrinth and Full ECSR (pt-BR) | Accepted |
| [0034](0034-flecs-rust-fork.md) | `flecs_ecs` from the Project's Fork of Flecs-Rust | Accepted |
| [0035](0035-spatial-grid-cells.md) | The Spatial Grid's Cells Are 16×16 Tiles | Accepted |
| [0036](0036-clients-served.md) | The Shard Serves ClassicUO and GUO, from Client 7.0.18 | Accepted |
| [0037](0037-answer-archive-and-borrowed-minds.md) | The Answer Archive: Keeping Every Model Call and Letting Lesser Minds Reuse It | Proposed |
| [0038](0038-knowledge-gossip-and-names.md) | Knowledge, Gossip, Witnessed Crime and Names You Learn | Proposed |
| [0039](0039-github-projects-issue-workflow.md) | Unified GitHub Projects v2 Workflow Across Server and Client | Accepted |
| [0040](0040-declarative-dungeons-and-procedural-regeneration.md) | Declarative Maps, Deterministic Dungeon Synthesis and Procedural Regeneration (pt-BR) | Accepted |
| [0041](0041-embodied-senses-scale-and-physical-verbs.md) | Embodied Scale, Authoritative Senses and Universal Physical Verbs (pt-BR) | Accepted |
| [0042](0042-the-only-client-is-dss-client.md) | The Only Client Is dss-client | Accepted |
| [0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) | The Smith, the Temple, Trades, Falls and the Citadel's Way Out (pt-BR) | Accepted |
| [0044](0044-tier-ore-in-veins-and-bodies.md) | Tier Ore in the Labyrinth's Veins and Bodies (pt-BR) | Accepted |
| [0045](0045-labyrinth-floor-size-nests-and-exits.md) | The Size of Floors 1 and 2, the Cavern's Nests and the Way Out of the Labyrinth (pt-BR) | Accepted |
| [0046](0046-original-skills-catalog.md) | Catálogo Próprio de Skills em 2 Camadas (262 Skills, GURPS + D&S + UO + KCDII + DCC + Abiotic Factor) (pt-BR) | Accepted |
| [0047](0047-headless-client-core-and-dynamapper-renderer.md) | Core Headless em Rust (`anima-client`) e Integração de `UODynamapper` sem Descarte do `dss-client` (pt-BR) | Proposed |
| [0048](0048-story-sifting-for-the-chronicler.md) | O Cronista Acha Histórias: Padrões Incrementais sobre o Op-Log (pt-BR) | Proposed |
| [0049](0049-seeded-crash-simulation.md) | Quedas Simuladas com Semente para o Op-Log (pt-BR) | Proposed |
| [0050](0050-measuring-collective-emergence.md) | Medir se um Coletivo Age como Um (pt-BR) | Proposed |
| [0051](0051-threat-and-how-creatures-fight.md) | Ameaça e Como as Criaturas Lutam (pt-BR) | Proposed |
| [0052](0052-one-request-one-rule.md) | Um Pedido, Uma Regra: Fala, Menu e Janela (pt-BR) | Proposed |
| [0053](0053-a-name-is-only-text.md) | A Name Is Only Text | Proposed |
| [0054](0054-audit-control-system.md) | O Controle da Auditoria: Prazos, PAINT Mensal e Quem Começa (pt-BR) | Proposed |
| [0055](0055-world-data-out-of-the-binary.md) | Os Dados do Mundo Fora do Binário (pt-BR) | Accepted |
| [0056](0056-documentation-that-writes-itself.md) | A Documentação que se Escreve: Código e Jogo (pt-BR) | Proposed |
| [0057](0057-dungeon-and-stone-canon-roadmap.md) | Linha de RFCs Dungeon and Stone (Arquivo Deokhu): Arquitetura, Convergências e Mapa de Impacto (pt-BR) | Suggested |
| [0058](0058-three-pillar-stats-substats-and-countdown.md) | Atributos em Três Pilares, Subatributos com Coeficientes, Valores Negativos e Contagem Regressiva na Quarta Queda (pt-BR) | Suggested |
| [0059](0059-essence-system-grades-colors-and-synthesis.md) | Sistema Pleno de Essências: Graus 9–0, Cores, Guardiões, Senhores de Andar, Síntese e Grau de Explorador (pt-BR) | Suggested |
| [0060](0060-six-races-and-divergent-growth-systems.md) | As Seis Raças de Rafdonia e Seus Sistemas Próprios de Fortalecimento (pt-BR) | Suggested |
| [0061](0061-magic-traditions-professions-and-ability-layer.md) | Feitiços como Perícias, Tradições Mágicas, Profissões e Magia de Distorção (pt-BR) | Suggested |
| [0062](0062-six-material-tiers-numbers-items-and-resonance.md) | Seis Patamares Materiais, Itens Numerados, Talismãs, Bolsas Espaciais e Ressonância de Conjuntos (pt-BR) | Suggested |
| [0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) | Labirinto em Dez Andares (+ B1), Fendas, Efeitos de Campo, Peças Ocultas e Conquistas (pt-BR) | Suggested |
| [0064](0064-raphdonia-districts-economy-and-polities.md) | Rafdonia: Os 14 Distritos, Economia de Pedras Graduadas, Nobreza e Facções (pt-BR) | Suggested |
| [0065](0065-parametric-bim-lite-buildings.md) | Edificações Paramétricas BIM-Lite (`dss-bim`) (pt-BR) | Proposed |
| [0066](0066-field-of-view.md) | Campo de Visão: Só se Vê para Onde se Olha (pt-BR) | Proposed |
| [0067](0067-one-language-for-places.md) | Uma Linguagem para Prédios, Andares e Paisagem (pt-BR) | Proposed |
| [0068](0068-the-carta-map-format.md) | A Carta: um Formato de Mapa que Guarda Relações, Não Imagens (pt-BR) | Accepted |
