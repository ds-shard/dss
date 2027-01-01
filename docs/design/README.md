# World Design — `dss`

> **Rules live in `AGENTS.md`. Engineering rationale lives in `docs/rfcs/`. What the world is lives here.**

Design documents describe the game itself: who acts in the world, how societies form, what a crisis is, how stories surface. They are **living documents**: they change in place as the design matures, and the owner's word settles them. They carry no code invariants; when a design choice constrains code, the RFC that implements it owns that constraint and links back here.

How the three kinds of document differ:

| Kind | Answers | Lifecycle |
| :--- | :--- | :--- |
| `AGENTS.md` | What must every change obey? | Rules, edited with the code |
| RFC (`docs/rfcs/`) | How is it built, why this way, what must hold? | Proposed, then Accepted; changed by the PR that changes the behaviour |
| Design (`docs/design/`) | What is the world, and why does it play this way? | Living; edited whenever the design moves |

An RFC here already plays the role an ADR (Architecture Decision Record) plays elsewhere: it keeps the context, the decision, the alternatives rejected and the consequences. The difference in general use is that an RFC is opened for discussion before the decision, while an ADR records one decision after it is made and is never edited, only superseded. This repository keeps one kind for both, and records the final state in the RFC.

## Index

| Document | Covers |
| :--- | :--- |
| [social-world.md](social-world.md) | Everything social as entities, tiers of protagonism, crises, collectives and chroniclers |
| [basic-uo-parity.md](basic-uo-parity.md) | What the shard still lacks to play as a basic UO, in fronts ordered by value |
| [ideas.md](ideas.md) | The owner's ideas not yet designed: monster paperdolls, items as interface, fog of war, a web of 150+ skills, weapon reach, keyboard shortcuts |
| [catalogs/skills.md](catalogs/skills.md) | As skills em tabelas, por domínio (gerado de `data/skills.toml`) |
| [catalogs/labyrinth_floors_1_2.md](catalogs/labyrinth_floors_1_2.md) | Criaturas, essências, itens e artefatos dos andares 1 e 2 em tabelas (gerado de `data/labyrinth/`) |
| [catalogs/labyrinth_metals.md](catalogs/labyrinth_metals.md) | Os metais, a rocha e os veios do 1º andar, a liga do aço e a chance de uma essência cair, em tabelas (gerado de `data/labyrinth/metals.toml`) |
| [gdd/README.md](gdd/README.md) | Documento vivo de Game Design (Typst): visão, pilares, MDA, loops, sistemas, roadmap, riscos e rastreabilidade |
| [dungeon-and-stone-compendium.md](dungeon-and-stone-compendium.md) | Referência, não decisão: as mecânicas de *Dungeon and Stone* (*Surviving the Game as a Barbarian*), com a fonte de cada fato, e a comparação com o jogo Brimir |
