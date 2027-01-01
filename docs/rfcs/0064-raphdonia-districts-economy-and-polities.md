# RFC-0064: Rafdonia: Os 14 Distritos, Economia de Pedras Graduadas, Nobreza e Facções (pt-BR)

- **Status:** Accepted (2026-12-30; suggested 2026-12-26)
- **Amends:** [RFC-0025](0025-gold-stacks-weight-bank.md) §3, [RFC-0026](0026-people-and-vendors.md) §1–§5, [RFC-0027](0027-notoriety-and-guards.md) §1–§6, [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1, §3.3 e §9, [RFC-0038](0038-knowledge-gossip-and-names.md) §6–§7, [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §4
- **Amended by:** [RFC-0067](0067-one-language-for-places.md) §10 (§1 e invariante 1: os distritos se escrevem em `data/places/`; `data/rafdonia/city.toml` sai com a #570)
- **Owner:** `uo-data` (`data/rafdonia/city.toml`, tabelas de câmbio, impostos e facções), `uo-ecsr` (`MagicStoneGrade`, `TaxAccount`, `GuildRecord`, `NobleTitle`, `RecordingOrb`, `FactionMembership`), `uo-world` (acesso distrital, câmbio segregado por grau, Leilão do Céu, Lei Nobre, julgamento por Orbes/Verdade), `uo-mind` (coletivos de facção, [RFC-0018](0018-minds-off-the-tick.md), [RFC-0050](0050-measuring-collective-emergence.md)), `uo-db` (`CommandKind`s)
- **Depends on:** [RFC-0057](0057-dungeon-and-stone-canon-roadmap.md), [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md), [RFC-0060](0060-six-races-and-divergent-growth-systems.md), [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md), [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md), [RFC-0018](0018-minds-off-the-tick.md), [RFC-0038](0038-knowledge-gossip-and-names.md), [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §4, [RFC-0050](0050-measuring-collective-emergence.md), [RFC-0052](0052-one-request-one-rule.md), [RFC-0055](0055-world-data-out-of-the-binary.md)
- **Fonte de referência:** `Deokhu - Surviving the Game as a Barbarian Archive (EN).epub` (`13-world.xhtml` *Raphdonia*, *Economy*, *Guild & Nobility*, *Factions*, `17-board.xhtml`) e [dungeon-and-stone-compendium.md](../design/dungeon-and-stone-compendium.md)

## Contexto

O manifesto `data/rafdonia/city.toml` ([RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §4) já modela 13 distritos sobre a planta fluvial inspirada no Recife ([RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1), enquanto a economia atual usa contagem plana de Pedras Mágicas ([RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.3) e regras fiscais preliminares (§9).

No arquivo Deokhu, Rafdonia é uma metrópole rigidamente estratificada em **14 distritos** (incluindo o distrito de exílio Bipron e o Santuário Bárbaro), sustentada por uma **economia de Pedras Mágicas graduadas (`9→1`)**, impostos raciais e por grau, uma **Guilda dos Exploradores** com meios forenses de julgamento, **Lei Nobre** e **facções políticas** que atuam como coletivos vivos.

Por decisão do dono (2026-12-26), esta RFC **preserva a planta fluvial inspirada no Recife** (mapeando os 14 distritos sobre ilhas, bairros e pontes em `data/rafdonia/city.toml`) e **retém explicitamente fora de escopo** o eixo de Espíritos Malignos e *Ghost Busters*.

## Proposta

### 1. Os 14 Distritos (+ Santuário Bárbaro) sobre `data/rafdonia/city.toml`

> Emendada por [RFC-0067](0067-one-language-for-places.md) §10: os distritos se escrevem em `data/places/`; `data/rafdonia/city.toml` sai com a #570.

O manifesto `data/rafdonia/city.toml` passa de 13 para **14 distritos**, preservando a geografia fluvial e o gerador BIM-lite da [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §4:

| Distritos | Nome Canônico (Deokhu / `city.toml`) | Regras de Acesso, População e Serviços |
| :---: | :--- | :--- |
| **1** | **Karnon** (*Kardon*) | Capital real e alta nobreza. Entrada exige **`Reputation` alta ou título de Nobreza**. Abriga o Paço, o Templo principal e o **Leilão do Céu** (*Auction of the Sky*, dedicado a Itens Numerados, [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md)). |
| **2–5** | **Commelbi** (*Komelbi*) | Cinturão comercial, porto, pontes, ofícios e **Torre dos Magos** (sem janelas por decreto real, [RFC-0061](0061-magic-traditions-professions-and-ability-layer.md)). |
| **6** | **Gnome Tree** (*Noumtree*) | Enclave nobre sobre a terra santa Draconiana (única área de agricultura e pecuária com apoio de Elfos e Homens-Fera). Acesso restrito a nobres e autorizados, com **limite rígido de 3 escoltas** por grupo. |
| **7–13** | **Ravigion** | Abriga **~70% da população**; concentra as **Praças Dimensionais** de entrada no Labirinto, a **Biblioteca Central** (consulta de essências Grau 9 e *Compêndios*), e a **Casa de Câmbio Alminus** (com taxa fixa por busca de item). |
| **14** | **Bipron** | **Novo distrito em `city.toml`:** antiga zona de Ravigion convertida em **distrito de exílio**. Barreira da *Mãe da Proteção* danificada (exposição ao veneno da bruxa), **4 postos de ração** e **4 gangues** disputando controle de suprimentos. |
| *Enclave* | **Santuário Bárbaro** (*Sacred Ground*) | Floresta-santuário e creche coletiva; morada dos **Xamãs Bárbaros** (Marcas Espirituais e Rito de Maioridade, [RFC-0060](0060-six-races-and-divergent-growth-systems.md)). |

### 2. Economia de Pedras Mágicas Graduadas (`9→1`) e Impostos

Substitui a contagem plana de [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.3 e [RFC-0025](0025-gold-stacks-weight-bank.md) §3:

- **Pedras Mágicas Graduadas (`MagicStoneGrade`, `9..=1`):** monstros deixam pedras do seu grau; o valor em moeda-base (*Stones*) cresce exponencialmente por grau (definido em `data/economy.toml`, mantendo `Grau 9 ≈ 20` e `Grau 8 ≈ 100` como âncoras de calibração).
- **Casas de Câmbio segregadas por grau:** guichês e taxas variam conforme o **Grau de Explorador** ([RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §5); a **Casa de Câmbio Alminus** oferece busca de itens mediante taxa fixa por consulta.
- **Leilão do Céu (*Auction of the Sky*):** leilão periódico em Karnon para *Numbers* (`Single`/`Double`) e essências raras.
- **Mercado Negro por teleporte:** acesso restrito via item/convite ou contato, fora do imposto ordinário e da jurisdição direta da Guilda (com risco de fraude e retaliação).
- **Impostos Raciais e por Grau (`TaxAccount`):**
  - Cobrados periodicamente de todo residente adulto (regras declarativas em `data/economy.toml` + `data/races.toml`):
  - **Isenções:** Sacerdotes, Paladinos e **Draconianos**.
  - **Descontos:** ferreiros **Anões**, exploradores de **Grau 5 ou superior**, e redução por **natalidade** (`20 anos` para Humanos, `2 anos` para Bárbaros).
  - **Empréstimos sem juros:** até `3 anos` para **Elfos/Fadas** e até `2 anos` para **Homens-Fera**.
  - **Inadimplência:** gera mandado escalonado → **exílio para Bipron (Distrito 14)** ou **execução** em reincidência/fuga. Decisão do dono (2026-12-30): dívida de imposto pode matar o personagem, e vale esta regra, não o "nunca" da [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §9.

### 3. Guilda dos Exploradores, Clãs e Nobreza

- **Guilda dos Exploradores:**
  - Registra exploradores, calcula Grau (`9→1`), emite missões e acertos, cobra taxa de vínculo escalada por grau e mantém prisões subterrâneas.
  - **Graus de Equipe:** reconhecimento oficial a partir do **Grau 6+**.
  - **Mérito da Guilda (*Guild Merit*):** exigido para promoção do **Grau 5 em diante** e para pleitear concessões.
  - **Concessão de zonas de caça:** clãs registrados (benefícios formais a partir do Grau 4+) podem receber direitos sobre zonas do Labirinto.
  - **Juramento do Explorador:** obriga exploradores de alto grau a responder a convocações de desastre (quebra gera perda de grau/mérito e sanção legal).
- **Justiça Forense no Labirinto ([RFC-0027](0027-notoriety-and-guards.md), [RFC-0038](0038-knowledge-gossip-and-names.md)):**
  - Como saqueadores (*Looters*) agem fora da vista dos guardas da cidade, a Guilda exige o porte de **Orbes Gravadores (*Recording Orbs*)** (registram eventos do op-log no entorno do portador como testemunho) e utiliza **Magia da Verdade** em audiências para julgar denúncias de saque e assassinato no Labirinto. Decisão do dono (2026-12-31): o orbe e a magia valem só como testemunho forte, do qual ainda se pode duvidar, e nunca como prova certa; vale o invariante 7 da [RFC-0038](0038-knowledge-gossip-and-names.md).
- **Nobreza e Lei Nobre:**
  - Títulos escalonados (**Barão Honorário → Barão → Visconde → Conde+**) exigindo limiares de **`Reputation`** e **`Support`** (com raro acesso a não-humanos por feitos extraordinários).
  - **Privilégios e Lei Nobre:** acesso a Karnon e Gnome Tree, jurisdição separada da lei plebeia e **duelos legais** sancionados entre nobres; falsificar título nobre é crime capital.

### 4. Facções como Coletivos `uo-mind` (`RFC-0018`, `RFC-0050`)

Em consonância com o pilar **B2 (Politias Planas)** da [RFC-0006](0006-design-pillars.md), cada facção de Rafdonia opera como um coletivo `Slow`/`Prominent` em `uo-mind` ([RFC-0018](0018-minds-off-the-tick.md)) com métricas de emergência avaliadas pela [RFC-0050](0050-measuring-collective-emergence.md):

| Facção | Papel Sistêmico em Rafdonia e no Labirinto |
| :--- | :--- |
| **Família Real** | Governa Karnon, controla o **Tesouro Proibido de Almas** (reservas de essências e *Numbers*), concede títulos nobres e zonas de caça, e guarda segredos do Labirinto. |
| **Torre dos Magos** | Regula as 6 escolas ([RFC-0061](0061-magic-traditions-professions-and-ability-layer.md)), pesquisa essências capturadas e negocia licenças de entrada no Labirinto. |
| **Igreja das Três Divindades** | Controla templos, curas, remoção/sacrifício de essências ([RFC-0059](0059-essence-system-grades-colors-and-synthesis.md)), méritos de Paladino e alfabetização. |
| **Noark** | Facção dissidente/expedicionária ativa nos andares 7 e 8 (com regras internas próprias, como restrição de remoção de essências para caçadores de dragão). |
| **Orcules** | Organização sombria/conspiratória atuante nos bastidores políticos e no Mercado Negro. |
| **Lobo Negro / Guilda Mercante das Sombras** | Rede comercial paralela, financiamento de incursões, contratos de informação e mercado clandestino. |
| **Hirkumuta** | Sociedade sujeita a **geas de sigilo** (contrato mágico que impede vazamento de segredos sob penalidade automática no ECSR). |

### 5. Modelo ECSR e Comandos Op-Log

- **Componentes:** `DistrictAccessRule`, `MagicStoneGrade(u8)`, `TaxAccount { due_tick, debt, loan_until_tick, exiled }`, `GuildRecord { grade, merit, oath_bound, clan_id }`, `NobleTitle { rank, reputation, support }`, `RecordingOrb { entries }`, `GeasSeal`, `FactionMembership`.
- **Comandos op-log:** `ExchangeMagicStones`, `PlaceSkyAuctionBid`, `AssessTax`, `PayTax`, `EnforceTaxDefault`, `SubmitOrbEvidence`, `DeclareLegalDuel`, `GrantNobleTitle`, `DispatchFactionAction`.

## Fora de Escopo (Retido por Decisão do Dono)

Por decisão explícita do dono em **2026-12-26** (registrada também na [RFC-0057](0057-dungeon-and-stone-canon-roadmap.md) §2), os seguintes elementos do acervo Deokhu **não fazem parte desta RFC nem da linha `0057`–`0064`**:
- **Espíritos Malignos (*Evil Spirits*):** mecânicas de identificação ou execução de personagens jogadores como "espíritos malignos" possuindo nativos.
- **Polícia Secreta / Caçadores de Espíritos Malignos:** perseguição institucional anti-jogador baseada em origem de outro mundo.
- ***Ghost Busters* / *Raphdonia Busters*:** comunidade secreta de jogadores transportados, moeda paralela `GP`, pílula de acesso e poderes exclusivos (*Intenção Assassina*, *Telepatia*).

Esse eixo permanece **retido** para desenho próprio compatível com MMO em RFC futura, caso o dono decida retomá-lo.

## Impacto em RFCs Existentes

- **[RFC-0025](0025-gold-stacks-weight-bank.md) §3:** substitui moeda plana por Pedras Mágicas graduadas (`9→1`) e conversão em Casas de Câmbio.
- **[RFC-0026](0026-people-and-vendors.md) §1–§5:** adiciona papéis de Oficial da Guilda, Cambista por grau, Leiloeiro do Céu, Mercador do Mercado Negro, Alquimista e coletor fiscal (despachados via [RFC-0052](0052-one-request-one-rule.md)).
- **[RFC-0027](0027-notoriety-and-guards.md) §1–§6:** incorpora Lei Nobre, duelos legais, Juramento do Explorador e julgamento de saqueadores do Labirinto via Orbes Gravadores e Magia da Verdade.
- **[RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1, §3.3 e §9:** mantém a planta fluvial do Recife, acrescenta o 14º distrito (Bipron), gradua as pedras mágicas e especializa as regras fiscais por raça e grau.
- **[RFC-0038](0038-knowledge-gossip-and-names.md) §6–§7:** integra `RecordingOrb` e Magia da Verdade como testemunho forte sobre crimes testemunhados, do qual ainda se pode duvidar (sem introduzir Espíritos Malignos).
- **[RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §4:** estende `data/rafdonia/city.toml` de 13 para 14 distritos + enclave do Santuário Bárbaro e regras de acesso distrital.

## Invariantes

> Emendada por [RFC-0067](0067-one-language-for-places.md) §10: os distritos se escrevem em `data/places/`; `data/rafdonia/city.toml` sai com a #570.

1. **Planta fluvial preservada:** os 14 distritos e o Santuário Bárbaro são expressos declarativamente em `data/rafdonia/city.toml` sobre o gerador determinístico da [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §4.
2. **Os registros do orbe vêm do op-log:** um `RecordingOrb` referencia apenas eventos reais gravados no op-log ([RFC-0008](0008-op-log-ledger.md)), impedindo falsificação de estado no servidor. Isso diz de onde vem o registro, não quanto ele vale: numa audiência ele é testemunho (§3), e nenhuma regra consulta o op-log para decidir quem tem razão.
3. **Coletivos sem roteiro fixo:** facções operam como mentes `uo-mind` ([RFC-0018](0018-minds-off-the-tick.md)) com recursos reais e métricas observáveis ([RFC-0050](0050-measuring-collective-emergence.md)).
4. **Escopo limpo de Espíritos Malignos:** nenhuma regra, facção ou NPC desta RFC implementa caça a Espíritos Malignos ou *Ghost Busters*.

## Alternativas Rejeitadas

- **Abandonar a planta fluvial do Recife para copiar uma cidade circular sem rios:** rejeitado pelo dono (2026-12-26); a geografia fluvial dá identidade própria ao `dss` e comporta os 14 distritos naturalmente.
- **Manter moeda plana única sem Pedras Mágicas graduadas:** removeria o gradiente econômico entre andares e o papel das Casas de Câmbio segregadas por grau.
- **Incluir *Ghost Busters* e Caçadores de Espíritos Malignos já na `RFC-0064`:** rejeitado pelo dono (2026-12-26); exige desenho dedicado para não gerar perseguição assimétrica punitiva em ambiente MMO.

## Questões em Aberto

> Aceita em 2026-12-30 com estas escolhas ainda abertas. Quem for implementar pergunta ao dono antes, e a resposta entra aqui.

- Qual tabela exata de conversão em `data/economy.toml` adotar para Pedras Mágicas de **Graus 7 a 1** (o compêndio ancora apenas Grau 9 ≈ 20 e Grau 8 ≈ 100)?
- Qual janela de cobrança fiscal em tempo real no MMO (ex.: semanal ou quinzenal) equilibra pressão econômica sem punir jogadores casuais ausentes?
- Como estruturar o exílio em Bipron (Distrito 14) para ser jogável e recuperável (trabalho/quitação de dívida ou missão de anistia) em vez de um beco sem saída permanente?
