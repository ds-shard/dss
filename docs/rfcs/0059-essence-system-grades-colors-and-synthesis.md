# RFC-0059: Sistema Pleno de Essências: Graus 9–0, Cores, Guardiões, Senhores de Andar, Síntese e Grau de Explorador (pt-BR)

- **Status:** Accepted (2026-12-30; suggested 2026-12-26)
- **Amends:** [RFC-0016](0016-names-paperdolls-status.md) §4, [RFC-0026](0026-people-and-vendors.md) §5, [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.1 e §3.3, [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §1, [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §1
- **Owner:** `uo-types` (graus, cores), `uo-ecsr` (`AbsorbedEssence`, `EssenceProps`, `SealedEssence`, `ExplorerProgress`), `uo-world` (drop, absorção, doma, remoção/sacrifício, síntese, cálculo de Grau), `uo-db` (`CommandKind`s)
- **Depends on:** [RFC-0057](0057-dungeon-and-stone-canon-roadmap.md), [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md), [RFC-0008](0008-op-log-ledger.md), [RFC-0053](0053-a-name-is-only-text.md), [RFC-0055](0055-world-data-out-of-the-binary.md)
- **Fonte de referência:** `Deokhu - Surviving the Game as a Barbarian Archive (EN).epub` (`06-essences.xhtml`, `13-world.xhtml` *Essence System* & *Grade System*) e [dungeon-and-stone-compendium.md](../design/dungeon-and-stone-compendium.md)

## Contexto

A [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.1 e §3.3 já introduziu o esqueleto das Essências no `dss` (`EssenceColor`, `EssenceProps`, `AbsorbedEssence`, `FirstKill`, `SpeciesKills`, curva de ressonância e remoção no Templo). Contudo, a implementação atual é provisória: trata apenas os graus 9–7, dá `+5` de `soul_power_max` por nível, faz a esfera sumir em `5 min`, não diferencia cores divergentes, não tem Essência de Senhor de Andar, não exclui Magos/Sacerdotes, não inclui Sacrifício, Fruto Branco nem Síntese Personalizada, e não formaliza o cálculo do **Grau de Explorador (9→1)**.

O arquivo Deokhu cataloga **166 essências** (graus `9` a `1`, além de `7` registros `Grade 0` / `????` / especiais) e fixa o conjunto completo de regras do sistema.

## Proposta

### 1. Nível, Vagas, Experiência (Mérito) e Poder da Alma

- **Vagas = Nível:** `max_essences == level` (`Lv1 = 1`, `Lv2 = 2`, ..., teto original `11` no jogo base sem modificadores, configurável até `30` em modos/eventos).
- **Perda de nível:** se um efeito/armadilha reduzir o nível, **uma vaga de essência é trancada ao acaso** (`EssenceSlotState::Locked`; a escolha sorteada viaja no `GameCommand`, nunca no replay).
- **Experiência (*Mérito*):** ganha **apenas na 1ª morte** de cada espécie (`FirstKill`) + **Feitos repetíveis** (ex.: abrir primeiro portal de um andar, `+2` XP). Subir do nível 7 ao 8 exige curva longa (referência da obra: ~6 anos médios para exploradores comuns).
- **Curva de `SoulPower` máximo por nível** (substitui o provisório `10 + 5n` da [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.1):
  - Níveis 2 a 5: **`+10` de `SoulPower` por nível** (`ep022`, `12-achievements.xhtml`).
  - Níveis 6 a 9+: **`+30` de `SoulPower` por nível** (`12-achievements.xhtml`, `13-world.xhtml`).
- **Teto de sinergia e escala:** efeitos de essências multiplicam entre si, mas subatributos sensíveis (`NaturalRegeneration`, `MagicResistance`, `PhysicalResistance`, `SoulPower`, `ManaSensitivity`) entram com valores baixos ou **tetos explícitos** em `data/essences.toml` (ex.: ativa *Frenesi do Xamã Orc* limitada a `300` de resistência física).

### 2. Absorção, Cores e Restrições

- **Permanência no ar:** após cair do monstro, a esfera flutua por **30 minutos** (ajustando os `5 min` provisórios da [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.3). Absorvida ao contato/ação direta se houver vaga, `SoulPower` e elegibilidade; caso contrário, atravessa o corpo.
- **Taxa de queda (*drop rate*):** mantém a curva de ressonância do `dss` (ou parâmetro base por grau em `data/essences.toml`: base rara `0.01%` no cânone vs. `1%–5%` ajustável para MMO; **Guardião de Fenda ~33%**).
- **Sistema de Cores:** cada espécie possui uma tabela de ativas por cor (`White`, `Yellow`, `Red`, `Green`, `Black`, `Blue`, além de `Rainbow` para Guardiões). A partir do **Grau 3**, uma mesma espécie diverge em **4 a 6+ ativas distintas** por cor — tornando a busca pela cor exata um objetivo econômico de longo prazo.
- **Duplicatas e Upgrade:** é proibido absorver duas essências da **mesma linhagem** ou com a **mesma passiva/ativa**. Exceção canônica: absorver a **Essência de Guardião** sobre a versão comum da mesma espécie **promove** a vaga de Comum → Guardião.
- **Restrição de Magos e Sacerdotes:** personagens que adotem o caminho de Mago da Torre ou Sacerdote ([RFC-0061](0061-magic-traditions-professions-and-ability-layer.md)) **não podem absorver Essências**. Magos ainda podem **capturar** essências em tubos de ensaio para pesquisa e comércio.
- **Doma (*Essence Taming*):** essências podem impor inclinações comportamentais/Valores Negativos ([RFC-0058](0058-three-pillar-stats-substats-and-countdown.md)); concentrar-se durante a adaptação acelera `taming_progress` (ligado à perícia de doma da [RFC-0046](0046-original-skills-catalog.md)).
- **Comércio por grau:** essências de **Grau 3 e superior não podem ser comercializadas livremente** nos mercados comuns (apenas por acordo/leilão restrito ou uso direto).

### 3. Tipos Especiais de Essência

| Tipo | Origem | Regra Estrutural |
| :--- | :--- | :--- |
| **Comum** (`Normal`) | Monstros de campo (Graus 9–1) | 1 passiva + 1 ativa (determinada pela cor) + bônus de `SubStats` (e `size` opcional para [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §1). |
| **Guardião** (`Guardian`) | Guardião de Fenda (~33%), cor `Rainbow` | **`1,5×` os atributos base** da versão comum; concede **todas as ativas** da espécie além da passiva. Grau 5+ = "essência de formatura" (*Endgame Essence*). |
| **Senhor de Andar** (`FloorLord`) | Senhores de Andar ([RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)) | **Limite estrito de 1 por personagem**. Grava-se fundo na alma e **não pode ser removida no Templo**. |
| **Mutante** (`Mutant`) | Monstros mutantes (exclusivo do Subsolo B1) | Mescla habilidades de múltiplas linhagens; esquema declara lista explícita de `passive_ids`/`active_ids`. |
| **Personalizada** (`Custom`, `????`) | Fábrica 3-slots na Ilha do Arco-Íris (Subsolo B1) | Três insumos: **Slot A** define `SubStats`, **Slot B** define a passiva, **Slot C** define a ativa (com cor aleatória). Força do monstro sintetizado = grau médio dos insumos `+2` (ou `+3..4` com sinergia). |

### 4. Ciclo de Vida: Templo, Fruto Branco, Herança e Fora dos Muros

- **Remoção no Templo:** apenas por sacerdote de nível de bispo (ou santo). A taxa segue a progressão dobrada já adotada na [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §1 (no Deokhu: `5 milhões` na 1ª, dobrando a cada nova remoção; valor numérico calibrado em `data/essences.toml` conforme a economia graduada da [RFC-0064](0064-raphdonia-districts-economy-and-polities.md)). A essência removida é destruída (salvo uso de peça rara como a *Gema do Equilíbrio de Essências* da [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md)).
- **Sacrifício de Essência de Guardião:** oferecer uma Essência de Guardião no Templo habilita uma **escolha entre essências de grau superior** (opção de `TempleSacrifice`, resultados sorteados e gravados no comando op-log).
- **Fruto Branco (*White Fruit*):** consumível raro que **rerrola os valores numéricos de `SubStats`** de uma essência absorvida, preservando sua passiva e ativa(s).
- **Herança de Alma (*Soul Inheritance*):** ritual exclusivo de Bárbaros ([RFC-0060](0060-six-races-and-divergent-growth-systems.md)) — transfere 1 essência após período de têmpera a um descendente; **quem transmite sempre morre** (`Permadead`). Cada receptor só pode receber 1 vez.
- **Regra de Fora dos Muros:** ao atravessar para fora das muralhas de Rafdonia em expedições externas, **1 essência aleatória é selada** (10 dias para desselar, componente `SealedEssence`). Ao abater criaturas/alvos lá fora, o explorador enfrenta o dilema: aplicar **Magia de Distorção** ([RFC-0061](0061-magic-traditions-professions-and-ability-layer.md)) destrói o cadáver e libera a essência; **não** aplicar preserva o cadáver e permite saquear Itens Numerados.
- **Viagem temporal (*Fragment Stone of Records*):** quando aplicável, apenas corpo + essências atravessam; equipamentos/itens ficam para trás (preservando a leitura forense já construída em [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.3).

### 5. Grau de Explorador (`Grade 9..=1`)

O Grau é um derivado legível pela Guilda dos Exploradores ([RFC-0064](0064-raphdonia-districts-economy-and-polities.md)), separado do `Level`:
- Calculado pela **quantidade total / média ponderada de essências gravadas na alma** (ignorando sinergia entre elas, como critica o cânone).
- Faixas: **9–7** (iniciante), **6** (intermediário; reconhecimento de grau de equipe começa aqui), **5** (avançado; redução tributária e exigência de **Mérito da Guilda** daqui para cima), **4** (elite), **3–1** (topo do mundo).
- Afeta taxas de vínculo/registro na Guilda, faixa de Casa de Câmbio e acesso a Fendas/expedições.

### 6. Modelo ECSR e Esquema `data/essences.toml`

- **Entidades & Relações:** cada essência absorvida continua sendo uma entidade ligada via `(Explorer, AbsorbedEssence { slot, taming_progress, absorbed_tick, locked, stat_roll }, EssenceEntity)`, herdando por `IsA` do prefab da espécie/cor ([RFC-0001](0001-ecsr-not-a-tree-architecture.md)).
- **`EssenceProps` expandido:** `rule_key: RuleKey` ([RFC-0053](0053-a-name-is-only-text.md)), `grade: u8` (`9..=0`), `kind` (`Normal` | `Guardian` | `FloorLord` | `Mutant` | `Custom`), `color`, `stat_bonuses: BTreeMap<SubStatId, i32>`, `stat_caps`, `passive_id`, `active_ids`, `size_delta`, `tradeable_below_grade`, `soul_cost`.
- **Comandos op-log:** `AbsorbEssence`, `UpgradeEssenceToGuardian`, `LockEssenceSlot`, `RerollEssenceStats`, `SacrificeGuardianEssence`, `SynthesizeCustomEssence`, `SealEssence`, `InheritEssence`.
- **Catálogo:** os 166 registros do Deokhu (`essences.json`) serão importados para `data/essences.toml` em PRs de conteúdo (via RFC-0055), mantendo `one-owner-per-fact`.

## Impacto em RFCs Existentes

- **[RFC-0016](0016-names-paperdolls-status.md) §4:** expõe Grau de Explorador (`9..=1`) e vagas trancadas/seladas na folha de status.
- **[RFC-0026](0026-people-and-vendors.md) §5:** sacerdote de grau bispo/santo assume remoção e sacrifício de Essência de Guardião.
- **[RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.1 e §3.3:** substitui `soul_power_max = 10 + 5n` pela curva `+10`/`+30`, estende expiração no chão para 30 min, adiciona tipos especiais (`FloorLord`, `Mutant`, `Custom`), restrição de Magos/Sacerdotes e divergência por cor.
- **[RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §1:** `size` de cada essência migra para `data/essences.toml` (mesmo contrato de `settle_size`).
- **[RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §1:** impede remoção de `FloorLord` e adiciona opção de sacrifício de Essência de Guardião.

## Invariantes

1. **Uma essência de Senhor de Andar por ator**, marcada `removable = false`.
2. **Nenhuma duplicata de linhagem/habilidade**, exceto promoção `Normal → Guardian` da mesma `RuleKey`.
3. **Magos e Sacerdotes jamais têm `(Actor, AbsorbedEssence, _)`** enquanto possuírem a marca/tradição de exclusão ([RFC-0061](0061-magic-traditions-professions-and-ability-layer.md)).
4. **Sorteios sempre no comando:** cor, atributos de `Custom`, escolha de `LockEssenceSlot` e rerrolagem do Fruto Branco são gravados no `GameCommand`, nunca re-sorteados no replay.
5. **Grau é leitura derivada:** nunca armazenado como contador desacoplado das essências absorvidas (apenas `GuildMerit` é persistido à parte).

## Alternativas Rejeitadas

- **Permitir remoção gratuita ou devolução do item da essência:** já rejeitado na [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md); elimina o peso estratégico da escolha.
- **Transformar ativas/passivas de essência em perícias permanentes da [RFC-0046](0046-original-skills-catalog.md):** mistura o que pertence ao item/essência (perde-se ao remover) com o que o personagem aprendeu permanentemente (ver [RFC-0061](0061-magic-traditions-professions-and-ability-layer.md)).
- **Manter a taxa fixa de `0.01%` da novel sem configuração:** pode gerar frustração excessiva no MMO; a taxa fica parametrizável em `data/essences.toml` preservando a curva de ressonância.

## Questões em Aberto

> Aceita em 2026-12-30 com estas escolhas ainda abertas. Quem for implementar pergunta ao dono antes, e a resposta entra aqui.

- Qual taxa base de drop usar no MMO entre `0.01%` (novel), `1%–5%` (provisório atual) ou tabela escalada por grau (ex.: Grau 9 mais comum, Grau 3 chegando a 5%)?
- O custo de remoção no Templo (`100 × 2^N` atual vs. `5M × 2^N` do Deokhu) acompanha a reescala monetária da [RFC-0064](0064-raphdonia-districts-economy-and-polities.md)?
- Essências `Grade 0` (os 7 registros especiais de `essences.json`) entram como eventos únicos de fim de jogo ou ficam reservadas?
