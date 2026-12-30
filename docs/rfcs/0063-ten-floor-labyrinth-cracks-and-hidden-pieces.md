# RFC-0063: Labirinto em Dez Andares (+ B1), Fendas, Efeitos de Campo, Peças Ocultas e Conquistas (pt-BR)

- **Status:** Accepted (2026-12-30; suggested 2026-12-26)
- **Amends:** [RFC-0019](0019-creatures-that-wander.md) §1 e §3, [RFC-0020](0020-reflexes.md) §5, [RFC-0024](0024-a-world-to-walk.md) §2 e §3, [RFC-0030](0030-secure-trade-and-parties.md) §3, [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §2 e §3.3, [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §1–§3, [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §6, [RFC-0045](0045-labyrinth-floor-size-nests-and-exits.md) §2 e §3
- **Owner:** `uo-data` (manifestos de andares, Fendas, `FieldEffect`s, peças ocultas e conquistas), `uo-world` (geração por arquétipo, ciclo de Fendas, rolagem/leilão de saque, rastreador de conquistas), `uo-ecsr` (`FieldEffect`, `CrackInstance`, `FloorLordLock`, `HiddenPieceState`, `AchievementRecord`), `uo-db` (`CommandKind`s e estado contínuo dos andares 6+)
- **Depends on:** [RFC-0057](0057-dungeon-and-stone-canon-roadmap.md), [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md), [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md), [RFC-0061](0061-magic-traditions-professions-and-ability-layer.md), [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md), [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md), [RFC-0045](0045-labyrinth-floor-size-nests-and-exits.md), [RFC-0048](0048-story-sifting-for-the-chronicler.md), [RFC-0008](0008-op-log-ledger.md), [RFC-0053](0053-a-name-is-only-text.md), [RFC-0055](0055-world-data-out-of-the-binary.md)
- **Fonte de referência:** `Deokhu - Surviving the Game as a Barbarian Archive (EN).epub` (`05-monsters.xhtml`, `09-labyrinth.xhtml`, `10-cracks.xhtml`, `11-hidden-pieces.xhtml`, `12-achievements.xhtml`, `13-world.xhtml`) e [dungeon-and-stone-compendium.md](../design/dungeon-and-stone-compendium.md)

## Contexto

O `dss` já possui geração declarativa determinística ([RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md)), o ciclo de dois portais do 1º andar ([RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §2) e o dimensionamento/ninhos dos andares 1 e 2 ([RFC-0045](0045-labyrinth-floor-size-nests-and-exits.md)). Entretanto, o Labirinto de *Dungeon and Stone* se estende por **10 andares mais o Subsolo B1**, alternando entre **reset cíclico** (andares 1–5) e **tempo contínuo persistente** (andares 6–10 e B1), além de **25 Fendas**, **Efeitos de Campo (`FieldEffect`)**, **229 monstros em 6 categorias**, **31 Peças Ocultas** e **63 Conquistas/Batismos**.

Por decisão do dono (2026-12-26), o 1º andar **preserva os dois portais (Azul primário e Vermelho tardio) com ciclo acelerado** ([RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §2) e o mapa `2048×2048` com ninhos ([RFC-0045](0045-labyrinth-floor-size-nests-and-exits.md)), escalando as janelas nos andares superiores.

## Proposta

### 1. Arquitetura dos 10 Andares (+ B1) sobre a `RFC-0040`

Cada andar é um manifesto declarativo em `data/labyrinth/` que escolhe um arquétipo de síntese, regime temporal (`CyclicReset` vs. `Continuous`), janelas de abertura/expulsão e lista de `FieldEffect`s:

#### Andares 1 a 5 — Regime `CyclicReset` (terreno e estado reiniciam a cada ciclo)

| Andar | Nome | Arquétipo & Mecânicas Principais (`labyrinth.json`) |
| :---: | :--- | :--- |
| **1º** | **Caverna de Cristal** | **Preserva `RFC-0033 §2` (portais Azul/Vermelho) e `RFC-0045` (`2048×2048`, ninhos).** 4 direções com ecologias próprias + monumento central; **4 Fendas** (Cidadela Sangrenta, Caverna Glacial, Mina Verde, Tumba de Aço) e variantes abissais de fim de ciclo (**Berzak**). |
| **2º** | **Quatro Campos** | 4 regiões: **Floresta dos Goblins** (8 estelas — abrir 1 petrifica as outras 7), **Terra dos Mortos** (sem armadilhas; **Cavaleiro da Morte** surge no Dia 7), **Deserto Rochoso** (escuridão severa e **Verme da Morte**), **Covil das Feras** (cânion, armadilhas e bota oculta). |
| **3º** | **Caminho do Peregrino** | Convergência de múltiplos campos + **Floresta da Bruxa** ao redor do portal do 4º andar (desorientação, bússola falha; **Olho da Bruxa** surge às `12 h` e atinge estágio 5 às `84 h`; **Cabana da Bruxa** abriga até **5 pessoas por 8 h**, extensível por `+8 h` sacrificando um cadáver na lareira). |
| **4º** | **Torre do Céu** | **Novo arquétipo vertical:** **100 estágios** ligados por **4 escadas** — *Coragem* (monstros aleatórios, `4 h`), *Sabedoria* (pula 5 estágios com armadilhas), *Paciência* (mais difícil, baú de recompensa) e *Destino* (`< 5%`; 3 seguidas abrem campo oculto). Portal fecha em **`~5 min`** após a 1ª entrada. |
| **5º** | **Grande Espelho** (*Great Demon Realm*) | Mundo aberto para caçadas de clãs; acampamento inicial seguro; **respawn de monstros por espelhos**; zonas com `[Ember Brand]` (custo de recursos `×1,5`) e `[Earthbound Spirit]`. |

#### Andares 6 a 10 + B1 — Regime `Continuous` (tempo contínuo; marcas e estruturas persistem)

| Andar | Nome | Arquétipo & Mecânicas Principais (`labyrinth.json`) |
| :---: | :--- | :--- |
| **6º** | **Grande Mar** | **Arquétipo náutico:** exige profissão **Navegador** ([RFC-0061](0061-magic-traditions-professions-and-ability-layer.md)) e embarcação; ilhas-chave **Raimia** (inicial/estaleiro), **Pione**, **Parune**, **Arta**, Ilha do Tesouro (Mimics que dropam *Numbers*, [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md)) e Ilha da Caveira. |
| **7º** | **Rota Dupla** | Escolha entre **Continente Sombrio** (sem cura e `DivinePower` bloqueado) ou **Rocha de Gelo** (`[Frozen World]` desativa `SpatialBag`, `[Starvation]` reduz comida a `1/3`, `[Festering Cold]` e **Olho da Geleira** com inversão de cura). |
| **8º** | **Terra da Aurora** | **Hub seguro** sem monstros de campo; mantém **loop infinito de Fendas** abertas (vencer a Fenda libera passagem para o 9º andar ou retorno ao 8º). Início das Profundezas. |
| **9º** | **Túmulo das Estrelas** | Meteoros letais e raios geradores de Gigazerios; campos `[Venomous Lava Field]`, `[Dreamscape Waterfall]` e `[Dragonbone Mountain · Dragon's Curse]`; **Porta dos Espíritos** e **Terra Primordial**. |
| **10º** | **Abismo** | **Portão do Abismo** exige os **6 Tesouros da Criação** em ordem estrita; ladrilhos-armadilha de morte imediata ao redor do portão. |
| **B1** | **Arquivo de Registros** | Entrada pelo monumento do 1º andar com **3 Fragmentos Sem Nome**; **limite de 60 pessoas**; **ciclo de 50 dias** com estação de chuva de monstros (dias 14–21); **Mar Prateado** (itens perdidos); **Fábrica 3-slots** de Essência Personalizada ([RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §3) e vila dos Nativos de B1 ([RFC-0060](0060-six-races-and-divergent-growth-systems.md)). |

### 2. Categorias de Monstros (`monsters.json`, 229 registros)

Cada espécie em `data/monsters.toml` declara `grade: u8` (`9..=0`) e `category`:
- **`field`:** fauna regular do andar (respawn normal ou por espelho no 5º).
- **`elite`:** variantes aprimoradas e abissais de fim de ciclo (ex.: Berzak no 1º andar).
- **`boss`:** chefes de campo ou temporizados (ex.: Cavaleiro da Morte no Dia 7, Verme da Morte).
- **`riftBoss`:** Guardiões de Fenda (fonte exclusiva de Essência de Guardião `Rainbow` e *Numbers*).
- **`layerLord`:** **Senhor de Andar** (Grau `1`; requer pedido formal de subjugação; a **1ª derrota de um `layerLord` desbloqueia a abertura de Fendas** naquele andar; dropa Essência de Senhor de Andar irremovível, [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §3).
- **`deity`:** entidades supremas de fim de jogo/eventos míticos.

### 3. Colapso Dimensional (*Dimensional Collapse*)

Evento raríssimo de mundo (configurável por probabilidade/agendamento de evento no op-log):
- Ladrilhos do andar transformam-se em **portais aleatórios** que deslocam grupos para outros andares.
- O evento alterna ondas de distorção com **janelas de calma de 8 horas** (tempo de jogo), registradas deterministicamente no op-log.

### 4. Fendas (*Cracks / Rifts*, `cracks.json` — 25 catalogadas)

Masmorras instanciadas com dificuldade equivalente a `andar + 1` e barreira fechada até a derrota do Guardião (generalizando a saída da Cidadela Sangrenta em [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §6):

- **Abertura natural vs. forçada:**
  - *Natural:* só ocorre **após o Dia 3** do ciclo do andar, com recarga de **2 a 8 ciclos** (parametrizável por Fenda em `data/cracks.toml`), precedida por **tremores** anunciados em todo o andar.
  - *Forçada:* oferenda de Pedra Mágica específica no monumento (ex.: 4 Fendas do 1º andar); bloqueada enquanto a Fenda estiver em recarga mínima.
- **Variantes raras:** cada Fenda pode rolar variante alternativa no comando de criação (ex.: *Cidadela Sangrenta* — Cavaleiro Blatter → **Duque Vampiro Cambormier**; *Caverna Glacial* — Tirano Tarunbas → **Fera Corrompida Kirdwi**).
- **Encontros especiais:** chefes **multi-fase** e **chefes duplos** (ex.: *Tumba de Gelo Podre*).
- **Modos competitivos e Battle Royale:**
  - *Competitivas:* múltiplas parties disputam a mesma sala do chefe (ex.: **Templo Branco** no 3º andar; **Floresta dos Doppelgängers** no 4º com penalidade `[Distrust]` e pedras da verdade).
  - *PvP Battle Royale:* **Ilha do Paraíso** (5º andar, entrada individual até 30 pessoas, 3 rotas de vitória: sobreviver 10 dias, último sobrevivente ou limpar a `[Suspicious Cave]`).
- **Divisão de saque em grupo ([RFC-0030](0030-secure-trade-and-parties.md) §3):**
  - **Dados de disputa de saque (*Loot Roll*):** rolagem determinística registrada em `GameCommand` quando múltiplos membros reivindicam o mesmo item.
  - **Leilão / Dívida de Essência:** membros da party podem dar lances ou registrar dívida formal de essência para pagar o valor de cota aos demais na volta à cidade.

### 5. Efeitos de Campo (`FieldEffect`)

Modificadores ambientais declarados nos manifestos TOML (por andar, região, Fenda ou evento) e aplicados como componentes composáveis no ECSR:
- Exemplos canônicos: `[Ember Brand]` (custo de recurso `×1,5`), `[Earthbound Spirit]`, `[Frozen World]` (bloqueia `SpatialBag`), `[Starvation]` (saciedade `1/3`), `[Festering Cold]`, `[Distrust]`, `[Venomous Lava Field]`, `[Dreamscape Waterfall]`, `[Dragon's Curse]`, bloqueio de `DivinePower`/cura (Continente Sombrio) e absorção de luz (reduz raio de visão a `~10 m`).

### 6. Peças Ocultas (`hidden_pieces.json`, 31) e Conquistas (`achievements.json`, 63)

- **Peças Ocultas, Gatilhos e Maravilhas (`data/hidden_pieces.toml`):** gatilhos determinísticos ligados a interações, itens, ordem de alavancas ou `Perception` (ex.: *Necronomicon*, *Lágrima da Deusa*, *Labirinto de Larkaz*, *Trace of Frozen Life*, peça oculta de Gnome Tree).
- **Conquistas, Batismos, Títulos e Bênçãos (`data/achievements.toml`):**
  - *Gatilhos de sobrevivência e marco:* sobreviver com **`HP < 2%`** e **`HP < 0,1%`**, sobreviver ao **`Countdown`** ([RFC-0058](0058-three-pillar-stats-substats-and-countdown.md)), 1ª morte de jogador, 1ª morte de aliado, 1ª derrota de `layerLord` (todos mineráveis também pelo Cronista via [RFC-0048](0048-story-sifting-for-the-chronicler.md)).
  - *Consumíveis únicos de resistência:* *Líquido Mercurial* (`+3` MR), *Bênção de Ferro* (`+3` PR), *Quartzo de Goblin* (`+3` resistência a veneno) — não acumuláveis — e *Pedras de Selo* (até 5).
  - *Batismos:* 1ª entrada no **5º andar** (`+20` `SoulPower`), **8º andar** (`+50` `SoulPower`) e **Porta dos Espíritos** (9º andar).
  - *Descobertas Míticas:* bônus permanentes escalonados (`+10` / `+20` / `+30`) registrados no op-log.

### 7. Modelo ECSR e Comandos Op-Log

- **Componentes:** `FloorRegime`, `FieldEffect(BTreeSet<FieldEffectId>)`, `CrackInstance { rule_key, variant, opened_tick, guardian_dead }`, `FloorLordUnlock`, `HiddenPieceState`, `AchievementRecord(BTreeSet<RuleKey>)`.
- **Comandos op-log:** `OpenCrack`, `CompleteCrack`, `TriggerDimensionalCollapse`, `ResolveLootRoll`, `RecordEssenceDebt`, `TriggerHiddenPiece`, `GrantAchievement`.

## Impacto em RFCs Existentes

- **[RFC-0019](0019-creatures-that-wander.md) §1 e §3:** adiciona graus `9..=0`, 6 categorias de monstro, respawn de espelho e spawns temporizados (Dia 7).
- **[RFC-0020](0020-reflexes.md) §5:** comportamento de variantes abissais de fim de ciclo (Berzak) e chefes multi-fase.
- **[RFC-0024](0024-a-world-to-walk.md) §2 e §3:** dilatação temporal por andar e `FieldEffect`s declarativos por região.
- **[RFC-0030](0030-secure-trade-and-parties.md) §3:** dados de saque, leilão/dívida de essência e pareamento em Fendas.
- **[RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §2 e §3.3:** preserva os 2 portais no 1º andar e encaixa os demais andares/Fendas acima dele.
- **[RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §1–§3:** adiciona arquétipos Torre (4º), Grande Mar (6º), Rota Dupla (7º), Hub (8º), regime `Continuous` (6+) e seções `field_effects` / `hidden_pieces`.
- **[RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §6:** generaliza a barreira e saída da Cidadela Sangrenta para todas as 25 Fendas.
- **[RFC-0045](0045-labyrinth-floor-size-nests-and-exits.md) §2 e §3:** integra 4 Fendas + Berzak no 1º andar e as 4 regiões canônicas no 2º andar preservando `2048×2048` e ninhos.

## Invariantes

1. **Separação de regime temporal:** andares 1–5 reiniciam completamente ao fim do ciclo; andares 6–10 e B1 persistem estado entre aberturas no SQLite/op-log.
2. **Nenhuma Fenda sem `RuleKey` e sem variante determinística:** variante rara, abertura natural e dados de saque são decididos no `GameCommand`, nunca re-sorteados no replay.
3. **`FieldEffect`s são puramente declarativos:** nenhum efeito de andar fica *hardcoded* por número de mapa; tudo é lido de `data/labyrinth/*.toml`.
4. **Conquistas e consumíveis únicos são idempotentes:** `GrantAchievement` verifica `AchievementRecord` para impedir acúmulo indevido de bônus únicos.

## Alternativas Rejeitadas

- **Aplicar reset mensal também nos andares 6–10 e B1:** destruiria a identidade das Profundezas (construção de navios no 6º, marcas persistentes, ciclo de 50 dias do B1).
- **Substituir os dois portais (Azul/Vermelho) do 1º andar por abertura mensal única em tempo real:** rejeitado pelo dono (2026-12-26); o ciclo acelerado é pilar da dinâmica MMO do `dss`.
- **Hardcodar cada uma das 25 Fendas em Rust:** violaria `RFC-0040` e `RFC-0055`, impedindo autoria declarativa e documentação automática (`RFC-0056`).

## Questões em Aberto

> Aceita em 2026-12-30 com estas escolhas ainda abertas. Quem for implementar pergunta ao dono antes, e a resposta entra aqui.

- Qual escala de compressão temporal aplicar às janelas dos andares 2–7 no MMO (mantendo a proporção relativa `168 h → 240 h → 15 d → 23 d → 30 d → 60 d → 75 d` sobre o ciclo acelerado do 1º andar)?
- Na Ilha do Paraíso (5º andar, PvP Battle Royale), qual mínimo de participantes dispara a instância em períodos de baixa população do shard?
- O desbloqueio de Fendas pela 1ª derrota do `layerLord` vale permanentemente para o shard inteiro ou reinicia por temporada?
