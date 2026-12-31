# RFC-0057: Linha de RFCs Dungeon and Stone (Arquivo Deokhu): Arquitetura, Convergências e Mapa de Impacto (pt-BR)

- **Status:** Accepted (2026-12-30; suggested 2026-12-26)
- **Emendas:** nenhuma por si só. Cada RFC filha traz as suas em `Amends:`, e a matriz abaixo cobre as 23 RFCs que elas mudam
- **Owner:** `docs/rfcs/` (coordenação da linha `0057`–`0064`); cada RFC filha nomeia suas crates donas
- **Depends on:** [RFC-0001](0001-ecsr-not-a-tree-architecture.md) (ECSR sem árvores OOP), [RFC-0006](0006-design-pillars.md) (pilares A1–B6), [RFC-0008](0008-op-log-ledger.md) (op-log determinístico), [RFC-0053](0053-a-name-is-only-text.md) (`RuleKey`), [RFC-0055](0055-world-data-out-of-the-binary.md) (dados fora do binário), [RFC-0056](0056-documentation-that-writes-itself.md) (documentação gerada)
- **Fonte de referência:** `Deokhu - Surviving the Game as a Barbarian Archive (EN).epub` (e datasets traduzidos `translated/*.json` do mesmo acervo) e [dungeon-and-stone-compendium.md](../design/dungeon-and-stone-compendium.md)

## Contexto

O `dss` já adota *Dungeon and Stone* (*Surviving the Game as a Barbarian*) como referência de gameplay desde a [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md), e o [compêndio de mecânicas](../design/dungeon-and-stone-compendium.md) reúne fatos iniciais pesquisados na novel e em wikis. Contudo, muitas decisões implementadas até aqui ficaram provisórias ou herdaram estruturas clássicas de Ultima Online (atributos `STR/DEX/INT`, 3 raças UO, 4 patamares de metal, moeda plana, apenas andares 1 e 2, essências simplificadas).

O arquivo offline **Deokhu** (`Deokhu - Surviving the Game as a Barbarian Archive (EN).epub`) consolida o universo mecânico da obra em escala completa e estruturada:

| Dataset do Acervo Deokhu | Registros | Papel na Linha `0057`–`0064` |
| :--- | ---: | :--- |
| `world.json` (`13-world.xhtml`) | 14 seções | Regras centrais de Labirinto, Graus, Atributos, Essências, Raças, Distritos, Economia, Tempo ([0058](0058-three-pillar-stats-substats-and-countdown.md)–[0064](0064-raphdonia-districts-economy-and-polities.md)) |
| `status.json` (`02-status.xhtml`) | 20 checkpoints | Calibração de `Physical`/`Mental`/`Supernatural`, `ItemLevel` e `CombatIndex` ([0058](0058-three-pillar-stats-substats-and-countdown.md)) |
| `essences.json` (`06-essences.xhtml`) | 166 essências | Graus 9–0, cores, guardiões, senhores, síntese e customização ([0059](0059-essence-system-grades-colors-and-synthesis.md)) |
| `skills.json` (`08-skills.xhtml`) | 578 registros | Feitiços/tradições como perícias e fronteira com habilidades de essência ([0061](0061-magic-traditions-professions-and-ability-layer.md)) |
| `equipment.json` (`07-equipment.xhtml`) | 65 itens + 6 patamares + 2 sets | Patamares materiais, Itens Numerados, conjuntos, `ItemLevel` ([0062](0062-six-material-tiers-numbers-items-and-resonance.md)) |
| `monsters.json` (`05-monsters.xhtml`) | 229 monstros | Categorias (`field`, `boss`, `riftBoss`, `elite`, `layerLord`, `deity`) e graus 9–0 ([0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)) |
| `labyrinth.json` (`09-labyrinth.xhtml`) | 11 andares (1–10 + B1) | Arquétipos de andar, `FieldEffect`s e reset cíclico vs. contínuo ([0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)) |
| `cracks.json` (`10-cracks.xhtml`) | 25 Fendas | Abertura natural/forçada, variantes, modos competitivos/PvP ([0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)) |
| `hidden_pieces.json` (`11-hidden-pieces.xhtml`) | 31 peças/gatilhos | Gatilhos, áreas ocultas, batismos e maravilhas ([0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)) |
| `achievements.json` (`12-achievements.xhtml`) | 63 registros | Conquistas permanentes, bênçãos, descobertas míticas e títulos ([0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)) |
| `characters.json` / `relations.json` / `board.json` | 94 / 28 / 36 | Facções, regras de `Threat Value`, dicas de exploração e economia ([0058](0058-three-pillar-stats-substats-and-countdown.md), [0064](0064-raphdonia-districts-economy-and-polities.md)) |

> **Nota metodológica sobre fontes.** O arquivo Deokhu mistura cânone da novel (citado por `epNNN`), registros do fan-game (ex.: `15-stats.xhtml`, *Explorer Statistics*) e lacunas admitidas pelo próprio autor (já listadas em [dungeon-and-stone-compendium.md](../design/dungeon-and-stone-compendium.md)). Em caso de conflito interno — como pequenas divergências de `CombatIndex` em `ep034`–`ep100`, ou o preço da 1ª marca espiritual (550 mil no Namu vs. 800 mil no cap. 21) — a implementação no `dss` adota a fórmula/regra explícita definida em `data/*.toml` e nunca copia contradições literalmente.

Esta RFC é o mapa mestre da linha `0057`–`0064`. Todas nasceram em `Suggested`, em 2026-12-26, e o dono aceitou as oito em 2026-12-30. No mesmo dia as RFCs que elas mudam receberam o seu `Amended by:`. Nada disto está feito no código ainda, e cada RFC lista as escolhas que continuam abertas.

## Proposta

### 1. Estrutura da Linha de RFCs (`0057`–`0064`)

```mermaid
flowchart TD
    R57["RFC-0057: Roadmap D&S (Deokhu)<br/>Convergências + Matriz das 56 RFCs"]
    R58["RFC-0058: 3 Pilares, Subatributos,<br/>Valores Negativos e Countdown na 4ª Queda"]
    R59["RFC-0059: Essências Plenas<br/>Graus 9–0, Cores, Guardiões, Síntese e Grau"]
    R60["RFC-0060: 6 Raças e Sistemas Próprios<br/>Aura, Marcas, Feras, Floração, Bênção, Dragão"]
    R61["RFC-0061: Feitiços como Perícias,<br/>Tradições Mágicas, Profissões e Distorção"]
    R62["RFC-0062: 6 Patamares Materiais,<br/>Numbers, Talismãs, Bolsas Espaciais e Sets"]
    R63["RFC-0063: Labirinto 10 Andares (+ B1),<br/>Fendas, Efeitos de Campo, Peças e Conquistas"]
    R64["RFC-0064: Rafdonia (14 Distritos),<br/>Economia Graduada, Nobreza e Facções"]

    R57 --> R58
    R57 --> R59
    R57 --> R60
    R57 --> R61
    R57 --> R62
    R57 --> R63
    R57 --> R64

    R58 --> R59
    R58 --> R60
    R58 --> R62
    R59 --> R61
    R59 --> R63
    R60 --> R61
    R60 --> R64
    R62 --> R63
    R63 --> R64
```

### 2. Contrato: Cânone Deokhu vs. Adaptações MMO Preservadas

Por decisão do dono (2026-12-26), o `dss` **não** vira um clone single-player da novel. O alinhamento ao Deokhu preserva explicitamente as adaptações MMO já consolidadas:

| Tema | Decisão | Justificativa |
| :--- | :--- | :--- |
| **Entrada no 1º andar** | **Preservado (`RFC-0033 §2`):** dois portais (Azul primário e Vermelho tardio) em ciclo acelerado de 2 h reais | Dinâmica MMO emergente entre pioneiros e retardatários/saqueadores; escalado para janelas maiores nos andares 2–5 e tempo contínuo em 6+ ([RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)). |
| **Morte e desmaio** | **Híbrido (`RFC-0033 §6` + `RFC-0058`):** manter as **3 cargas de `Downed`** e acionar a **Contagem Regressiva (`Countdown`) na 4ª queda** | Preserva resgate, Templo e execução PvP nas quedas 1–3, dando peso ao `Mental Power` e à Lucidez Terminal no limiar da morte permanente ([RFC-0058](0058-three-pillar-stats-substats-and-countdown.md)). |
| **Planta de Rafdonia** | **Preservado (`RFC-0033 §1`, `RFC-0040 §4`):** cidade fluvial inspirada no Recife | Identidade própria do shard; os 14 distritos canônicos são mapeados sobre ilhas/bairros e pontes ([RFC-0064](0064-raphdonia-districts-economy-and-polities.md)). |
| **Perícias e feitiços** | **Preservado + estendido (`RFC-0046` + `RFC-0061`):** 262 perícias contínuas por uso; **feitiços aprendíveis entram como perícias** (`layer = "specialty"`) | Evita um segundo subsistema de progressão desconectado; ativas de essência/Numbers/raça continuam presas às entidades ([RFC-0061](0061-magic-traditions-professions-and-ability-layer.md)). |
| **Doma e montarias** | **Preservado (`RFC-0032`):** doma/montarias/carga comuns separadas do Contrato de Fera Espiritual dos Homens-Fera | Mantém logística tátil UO sem diluir a mecânica exclusiva dos Homens-Fera ([RFC-0060](0060-six-races-and-divergent-growth-systems.md)). |
| **Espíritos Malignos e *Ghost Busters*** | **Retido fora de escopo (2026-12-26):** não entra nesta linha | Por decisão do dono, execução de jogadores como "espíritos malignos", Polícia Secreta anti-jogador e o espaço *Ghost Busters* / *Raphdonia Busters* aguardam decisão própria em RFC futura. |

### 3. Princípio de Dados Declarativos (`one-owner-per-fact` + `RFC-0055`)

Nenhuma RFC da linha `0057`–`0064` copia os 229 monstros, 166 essências, 578 habilidades ou 65 equipamentos em tabelas Markdown gigantes. Cada RFC define:
1. As **regras mecânicas e fórmulas** (incluindo o que difere da novel).
2. Os **componentes/relações Flecs ECSR** (sem árvores OOP, sem `HashMap`).
3. Os **`GameCommand`s** determinísticos no op-log ([RFC-0008](0008-op-log-ledger.md)).
4. O **esquema dos futuros arquivos declarativos** em `data/` (ex.: `data/stats.toml`, `data/essences.toml`, `data/races.toml`, `data/items_numbers.toml`, `data/cracks.toml`, `data/hidden_pieces.toml`, `data/achievements.toml`), em sinergia direta com a [RFC-0055](0055-world-data-out-of-the-binary.md) (dados fora do binário) e a [RFC-0056](0056-documentation-that-writes-itself.md) (geração automática dos catálogos e wiki).

### 4. Matriz Completa das 56 RFCs Existentes (`0001`–`0056`)

A tabela abaixo cobre **todas as 56 RFCs** do índice ([README.md](README.md)): **33 intactas** (nenhuma emenda prevista) e **23 emendáveis** (emendas cirúrgicas em seções específicas; **nenhuma** RFC existente é substituída por inteiro).

| RFC | Título (resumo) | Destino | Seções / Observações | RFC(s) da Linha |
| :--- | :--- | :--- | :--- | :--- |
| [0001](0001-ecsr-not-a-tree-architecture.md) | ECSR Flecs v4 ("Not-a-Tree") | **Não muda** | Fundação reforçada: tudo entra como componentes e relações | — |
| [0002](0002-uo-network-protocol-quirks.md) | Rede UO e quirks | **Não muda** | Camada de transporte agnóstica de gameplay | — |
| [0003](0003-agent-governance-and-land.md) | Governança e `land` | **Não muda** | Processo de engenharia inalterado | — |
| [0004](0004-client-gameplay-wire-couplings.md) | Fronteira gameplay ↔ fio | **Não muda** | Fronteira de projeção preservada | — |
| [0005](0005-pol-lessons-for-rhizomatic-ecsr.md) | Lições do POL | **Não muda** | Estudo de base preservado | — |
| [0006](0006-design-pillars.md) | Pilares A1–B6 | **Não muda** | Reforçada (B1 química, B2 politias planas, B3 tempo profundo, B5 IA legível, B6 headless) | — |
| [0007](0007-autonomous-agent-swarm.md) | Swarm de agentes | **Não muda** | Processo de engenharia inalterado | — |
| [0008](0008-op-log-ledger.md) | Op-Log Ledger | **Não muda** | Todos os novos `GameCommand`s entram no mesmo log | — |
| [0009](0009-terrain-cells-biomes.md) | Células, biomas e marcas | **Não muda** | Base espacial para andares 6+ contínuos e `FieldEffect`s | — |
| [0010](0010-server-driven-ui-and-client-fork.md) | UI dirigida pelo servidor | **Não muda** | Projeta 3 pilares, `Countdown`, Essências, Relíquias e Fendas via `ui_tree` | — |
| [0011](0011-confidence-gated-swarm-routing.md) | Roteamento de swarm | **Não muda** | Processo de engenharia inalterado | — |
| [0012](0012-accounts-and-characters.md) | Contas e personagens | **Não muda** | 5 vagas; morte permanente libera vaga preservando epitáfio/bestiário | — |
| [0013](0013-character-creation.md) | Criação de personagem | **Emendável** | §2: 3 raças UO e soma 80/90 → 6 raças D&S e perfil em 3 pilares | [0058](0058-three-pillar-stats-substats-and-countdown.md), [0060](0060-six-races-and-divergent-growth-systems.md) |
| [0014](0014-mobiles-in-view.md) | Móbiles em vista | **Não muda** | Silhueta/visão já delegada à `RFC-0041` | — |
| [0015](0015-skills.md) | Skills e ganho de stats | **Emendável** | §5: ganho de `STR/DEX/INT` → 3 pilares e subatributos com coeficientes (skills seguem `0046`) | [0058](0058-three-pillar-stats-substats-and-countdown.md) |
| [0016](0016-names-paperdolls-status.md) | Nomes, paperdolls e status | **Emendável** | §4: status projeta 3 pilares, `IL`, `CombatIndex`, Grau 9→1, `Soul Power`, `Countdown`, Valores Negativos | [0058](0058-three-pillar-stats-substats-and-countdown.md), [0059](0059-essence-system-grades-colors-and-synthesis.md) |
| [0017](0017-shard-client.md) | Cliente do shard | **Não muda** | Capacidades `0xBF 0x4E54` já comportam novas projeções | — |
| [0018](0018-minds-off-the-tick.md) | Mentes fora do tick | **Não muda** | Executa as facções de Rafdonia como coletivos `Slow`/`Prominent` | — |
| [0019](0019-creatures-that-wander.md) | Criaturas e spawn | **Emendável** | §1, §3: grau 9→0, categorias (`field`/`boss`/`riftBoss`/`elite`/`layerLord`/`deity`), respawn de espelho e gatilhos temporizados | [0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) |
| [0020](0020-reflexes.md) | Reflexos | **Emendável** | §5: comportamento de variantes abissais de fim de ciclo (Berzak) e gatilhos de área/dia | [0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) |
| [0021](0021-items-on-the-ground.md) | Itens no chão | **Não muda** | Semântica de `0xF3` e `ItemType` preservada | — |
| [0022](0022-performance-pipeline.md) | Pipeline de performance | **Não muda** | Cenários podem crescer depois, sem alterar contrato | — |
| [0023](0023-combat-and-death.md) | Combate e morte | **Emendável** | §3, §6, §8–§10: subatributos/limiares/Aura, `Countdown` na 4ª queda, regeneração por `Natural Regeneration`/`Soul Regeneration`, saque graduado/Distorção/Numbers | [0058](0058-three-pillar-stats-substats-and-countdown.md), [0060](0060-six-races-and-divergent-growth-systems.md), [0062](0062-six-material-tiers-numbers-items-and-resonance.md) |
| [0024](0024-a-world-to-walk.md) | Mundo para andar | **Emendável** | §2, §3: dilatação temporal por andar e `FieldEffect`s declarativos | [0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) |
| [0025](0025-gold-stacks-weight-bank.md) | Ouro, pilhas, peso e banco | **Emendável** | §2, §3: Pedras Mágicas graduadas (9→1) e Bolsas Espaciais Expansíveis (LIFO vs. individual) | [0062](0062-six-material-tiers-numbers-items-and-resonance.md), [0064](0064-raphdonia-districts-economy-and-polities.md) |
| [0026](0026-people-and-vendors.md) | NPCs e vendedores | **Emendável** | §1–§5: Câmbio por grau, Leilão do Céu, Oficial da Guilda, Xamã Bárbaro, Bispo, Alquimista, Mercado Negro | [0059](0059-essence-system-grades-colors-and-synthesis.md), [0060](0060-six-races-and-divergent-growth-systems.md), [0064](0064-raphdonia-districts-economy-and-polities.md) |
| [0027](0027-notoriety-and-guards.md) | Notoriedade e guardas | **Emendável** | §1–§6: Lei Nobre, duelos legais, Orbes Gravadores e Magia da Verdade para denúncia do Labirinto, Juramento do Explorador | [0064](0064-raphdonia-districts-economy-and-polities.md) |
| [0028](0028-gathering-and-crafting.md) | Coleta e fabricação | **Emendável** | §1–§6: 6 patamares materiais, Água Mágica obrigatória, forja de `Arc`, bônus anão e receitas por partes de monstro | [0062](0062-six-material-tiers-numbers-items-and-resonance.md) |
| [0029](0029-poison-and-paralysis.md) | Veneno e paralisia | **Emendável** | §2, §5, §6: limiares de subatributos (`Physical >= 300`, `MR >= 400`, `>= 15` maldições) e efeito no `Countdown` | [0058](0058-three-pillar-stats-substats-and-countdown.md) |
| [0030](0030-secure-trade-and-parties.md) | Troca segura e grupos | **Emendável** | §1, §3: dados de saque, leilão/dívida de essência, limites de expedição (4+/30), pareamento em Fendas | [0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) |
| [0031](0031-fine-movement-and-pathfinding.md) | Movimento fino (Suggested) | **Não muda** | Estudo independente | — |
| [0032](0032-taming-pets-and-mounts.md) | Doma, pets e montarias | **Emendável** | §1, §4: fronteira explícita com Contrato de Fera Espiritual dos Homens-Fera | [0060](0060-six-races-and-divergent-growth-systems.md) |
| [0033](0033-rafdonia-labyrinth-vertical-slice.md) | Vertical Slice Rafdonia | **Emendável** | §1, §2, §3.1, §3.3, §6, §7, §9 (preserva §2 Azul/Vermelho, §4 Flecs, §5 Mentes, §8 e `FragmentStone`) | [0057](0057-dungeon-and-stone-canon-roadmap.md)–[0064](0064-raphdonia-districts-economy-and-polities.md) |
| [0034](0034-flecs-rust-fork.md) | Fork `flecs_ecs` | **Não muda** | Infraestrutura ECS inalterada | — |
| [0035](0035-spatial-grid-cells.md) | Grid espacial 16×16 | **Não muda** | Indexação espacial inalterada | — |
| [0036](0036-clients-served.md) | Clientes desde 7.0.18 | **Não muda** | Contrato de versão mínima inalterado | — |
| [0037](0037-answer-archive-and-borrowed-minds.md) | Arquivo de respostas IA | **Não muda** | Suporta custo das mentes de facção | — |
| [0038](0038-knowledge-gossip-and-names.md) | Conhecimento, boato e nomes | **Emendável** | §6–§7: Orbes Gravadores e Magia da Verdade como testemunho forte; *sem* Espíritos Malignos (retido) | [0064](0064-raphdonia-districts-economy-and-polities.md) |
| [0039](0039-github-projects-issue-workflow.md) | Fluxo GitHub Projects | **Não muda** | Processo de issues inalterado | — |
| [0040](0040-declarative-dungeons-and-procedural-regeneration.md) | Dungeons declarativas | **Emendável** | §1–§4: arquétipos Torre (4º), Grande Mar (6º), Rotas Duplas (7º), Hub (8º), contínuo 6+, `field_effects` e `hidden_pieces`; 14 distritos em `city.toml` | [0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md), [0064](0064-raphdonia-districts-economy-and-polities.md) |
| [0041](0041-embodied-senses-scale-and-physical-verbs.md) | Escala, sentidos e verbos | **Emendável** | §1, §2: `BodyScale` das 6 raças D&S e `Senses` derivados dos subatributos Mentais | [0058](0058-three-pillar-stats-substats-and-countdown.md), [0060](0060-six-races-and-divergent-growth-systems.md) |
| [0042](0042-the-only-client-is-dss-client.md) | Único cliente é `dss-client` | **Não muda** | Permite UI própria sem piso clássico | — |
| [0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) | Ferreiro, Templo, quedas, Cidadela | **Emendável** | §1 (sacrifício de Guardião), §3 (`Countdown` na 4ª queda), §4 (Numbers indestrutíveis), §6 (saída genérica de Fendas) | [0058](0058-three-pillar-stats-substats-and-countdown.md), [0059](0059-essence-system-grades-colors-and-synthesis.md), [0062](0062-six-material-tiers-numbers-items-and-resonance.md), [0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) |
| [0044](0044-tier-ore-in-veins-and-bodies.md) | Minérios de patamar | **Emendável** | §1–§7: expansão de 4 para 6 patamares materiais (Pedra da Lua, Adamantium, Mystium, Arc) | [0062](0062-six-material-tiers-numbers-items-and-resonance.md) |
| [0045](0045-labyrinth-floor-size-nests-and-exits.md) | Tamanho andares 1–2 e ninhos | **Emendável** | §2, §3: 4 Fendas do 1º + Berzak; mecânicas das 4 regiões do 2º (8 estelas, Cavaleiro da Morte Dia 7), mantendo tamanhos e ninhos | [0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) |
| [0046](0046-original-skills-catalog.md) | Catálogo de 262 perícias | **Emendável** | Esquema e Fase D: mapeia `base_attr` aos 3 pilares e incorpora feitiços aprendíveis como `layer = "specialty"` | [0058](0058-three-pillar-stats-substats-and-countdown.md), [0061](0061-magic-traditions-professions-and-ability-layer.md) |
| [0047](0047-headless-client-core-and-dynamapper-renderer.md) | Core headless `anima-client` | **Não muda** | Evolução de cliente independente | — |
| [0048](0048-story-sifting-for-the-chronicler.md) | Story sifting do Cronista | **Não muda** | Minera conquistas, mortes em `Countdown` e Fendas direto do op-log | — |
| [0049](0049-seeded-crash-simulation.md) | Quedas simuladas do op-log | **Não muda** | Teste de robustez inalterado | — |
| [0050](0050-measuring-collective-emergence.md) | Medir emergência coletiva | **Não muda** | Avalia as facções de Rafdonia ([0064](0064-raphdonia-districts-economy-and-polities.md)) | — |
| [0051](0051-threat-and-how-creatures-fight.md) | Ameaça e combate de mobs | **Emendável** | §1, §2: fontes de Ameaça do Deokhu (Marca estágio 3, `[Wild Burst]` ×3, `--ização`, aparar, redução de companheiros) e ligação com `CombatIndex` | [0058](0058-three-pillar-stats-substats-and-countdown.md), [0060](0060-six-races-and-divergent-growth-systems.md) |
| [0052](0052-one-request-one-rule.md) | Um pedido, uma regra | **Não muda** | Novos NPCs usam o mesmo despachante de pedidos | — |
| [0053](0053-a-name-is-only-text.md) | `RuleKey` | **Não muda** | Chave estável ideal para monstros, essências, Numbers e Fendas | — |
| [0054](0054-audit-control-system.md) | Controle de auditoria | **Não muda** | Governança inalterada | — |
| [0055](0055-world-data-out-of-the-binary.md) | Dados do mundo fora do binário | **Não muda** | **Sinergia direta:** sustenta `data/*.toml` fora do binário | — |
| [0056](0056-documentation-that-writes-itself.md) | Documentação que se escreve | **Não muda** | **Sinergia direta:** gera catálogos/wiki a partir dos novos `data/*.toml` | — |

**Conferência:** 33 RFCs intactas + 23 RFCs emendáveis = **56 RFCs**.

## Impacto em RFCs Existentes

Por si só, esta RFC guarda-chuva não altera nenhuma regra em execução. Ao aceitar qualquer RFC filha (`0058`–`0064`), a PR correspondente deve (feito em 2026-12-30, para as sete de uma vez):
1. Promover a RFC filha para `Proposed`/`Accepted`.
2. Adicionar `Amends:` nela e `Amended by:` simétrico nos cabeçalhos das RFCs impactadas listadas na matriz acima (`xtask/src/rfcs.rs` valida essa simetria).
3. Atualizar `docs/design/basic-uo-parity.md` e os catálogos gerados (`cargo xtask docs`).

## Invariantes

1. **Zero árvores OOP:** nenhum sistema das RFCs `0058`–`0064` introduz `enum ItemKind` monolítico ou herança de classes; tudo é entidade + componente + relação Flecs ([RFC-0001](0001-ecsr-not-a-tree-architecture.md)).
2. **Determinismo total:** zero `HashMap`/`HashSet` em `uo-ecsr`/`uo-world`; toda rolagem (cor de essência, variante de Fenda, dado de saque, trava de vaga em perda de nível) viaja no `GameCommand` do op-log ([RFC-0008](0008-op-log-ledger.md)).
3. **Chaves estáveis (`RuleKey`):** monstros, essências, Numbers, Fendas e peças ocultas são identificados por `RuleKey` ([RFC-0053](0053-a-name-is-only-text.md)), nunca por nome traduzido.
4. **Dono único dos dados:** catálogos massivos vivem em `data/` (RFC-0055), gerando Markdown/wiki automaticamente ([RFC-0056](0056-documentation-that-writes-itself.md)).
5. **Simetria de emenda:** nenhuma RFC `Suggested` altera cabeçalhos `Accepted` antes de decisão explícita do dono.

## Alternativas Rejeitadas

- **Reescrever a `RFC-0033` inteira ou marcá-la `Superseded`:** destruiria o registro das partes que continuam válidas (§2 portais Azul/Vermelho, §4 Flecs v4, §5 mentes, §8 e Pedra-Fragmento). Emendas cirúrgicas preservam a história.
- **Uma única RFC monolítica com todo o EPUB Deokhu:** ficaria impossível de revisar, aprovar por partes ou implementar por agentes em paralelo (`one issue -> one PR`).
- **Copiar tabelas de 229 monstros / 166 essências / 578 habilidades para `docs/rfcs/`:** viola `one-owner-per-fact` e desvia rapidamente dos arquivos `data/*.toml`.
- **Incluir Espíritos Malignos e *Ghost Busters* nesta onda:** retido explicitamente pelo dono até haver desenho próprio compatível com MMO.

## Rollout Sugerido

1. **Onda 0 (Fundação de dados):** concluir [RFC-0055](0055-world-data-out-of-the-binary.md) para externalizar `data/*.toml` com hash de conteúdo.
2. **Onda 1 (Núcleo do personagem):** [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) (3 pilares + `Countdown` na 4ª queda) → [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) (essências plenas + Grau 9→1).
3. **Onda 2 (Identidade e poder):** [RFC-0060](0060-six-races-and-divergent-growth-systems.md) (6 raças) → [RFC-0061](0061-magic-traditions-professions-and-ability-layer.md) (feitiços como perícias) → [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) (6 patamares + Numbers).
4. **Onda 3 (Mundo em escala):** [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) (andares 3–10 + B1, Fendas, `FieldEffect`s, peças ocultas e conquistas) → [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) (14 distritos, economia graduada, nobreza e facções).

## Questões em Aberto

> Aceita em 2026-12-30 com estas escolhas ainda abertas. Quem for implementar pergunta ao dono antes, e a resposta entra aqui.

- As oito foram aceitas sem fixar isto: definir quais valores do fan-game Deokhu (`15-stats.xhtml`) viram piso de balanceamento vs. valores próprios do `dss`.
- Definir o momento certo para abrir uma RFC separada sobre **Espíritos Malignos / *Ghost Busters* / Polícia Secreta** (retidos fora desta linha).
