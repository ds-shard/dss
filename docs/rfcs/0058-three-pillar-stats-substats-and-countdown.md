# RFC-0058: Atributos em Três Pilares, Subatributos com Coeficientes, Valores Negativos e Contagem Regressiva na Quarta Queda (pt-BR)

- **Status:** Accepted (2026-12-30; suggested 2026-12-26)
- **Amends:** [RFC-0013](0013-character-creation.md) §2, [RFC-0015](0015-skills.md) §5, [RFC-0016](0016-names-paperdolls-status.md) §4, [RFC-0023](0023-combat-and-death.md) §3, §6 e §10, [RFC-0029](0029-poison-and-paralysis.md) §2, §5 e §6, [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.1 e §6, [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §2, [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3, [RFC-0046](0046-original-skills-catalog.md) (`base_attr`), [RFC-0051](0051-threat-and-how-creatures-fight.md) §1 e §2
- **Owner:** `uo-types` (IDs de pilar e subatributo), `uo-ecsr` (`SubStats`, `Countdown`, `Satiety`, `CurseStack`), `uo-world` (fórmulas derivadas, limiares, `Countdown`, `Threat`, projeção de status), `uo-db` (serialização determinística e `CommandKind`s)
- **Depends on:** [RFC-0057](0057-dungeon-and-stone-canon-roadmap.md), [RFC-0008](0008-op-log-ledger.md), [RFC-0023](0023-combat-and-death.md), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §6, [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3, [RFC-0055](0055-world-data-out-of-the-binary.md)
- **Fonte de referência:** `Deokhu - Surviving the Game as a Barbarian Archive (EN).epub` (`02-status.xhtml`, `13-world.xhtml` *Stat System*, `17-board.xhtml` *Threat Value*) e [dungeon-and-stone-compendium.md](../design/dungeon-and-stone-compendium.md)

## Contexto

O `dss` ainda opera com o trio clássico de UO (`STR`/`DEX`/`INT`, soma `80`/`90` na criação em [RFC-0013](0013-character-creation.md)) e com morte permanente instantânea quando as 3 cargas de desmaio chegam a `0` ([RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §6).

No arquivo Deokhu, o coração tático de *Dungeon and Stone* ("o combate neste jogo não se faz simplesmente com HP e MP") vem de três mecanismos acoplados:
1. **Três atributos-pilar** (`Physical`, `Mental`, `Supernatural`) somados a partir de **subatributos com coeficientes fixos**, mais `ItemLevel` (`IL`) e `CombatIndex`.
2. **Valores Negativos** (coeficiente negativo) distintos de **Valores de Enfraquecimento** (`-` em atributo positivo), além de **limiares qualitativos** (*breakpoints*) que mudam regras em vez de apenas somar percentuais.
3. **Contagem Regressiva (`Countdown`)** ao atingir `0%` HP, drenando Poder Mental até a morte ou recuperação.

Por decisão do dono (2026-12-26), esta RFC adota o **modelo híbrido**: mantém intactas as **3 cargas de desmaio (`Downed`)** para as quedas 1–3 e introduz a **Contagem Regressiva na 4ª queda** (`knockout_charges == 0`).

## Proposta

### 1. Três Pilares e Subatributos com Coeficientes

Em vez de guardar `Physical`, `Mental` e `Supernatural` como contadores soltos, cada móbile guarda um mapa ordenado esparso de subatributos (`BTreeMap<SubStatId, i32>`, zero `HashMap`), e os três pilares são **derivados**:

```text
pillar_value(p) = sum(value(s) * coeff(s) for s in substats where pillar(s) == p)
```

Os coeficientes em pontos fixos (ex.: décimos ou milésimos inteiros, `i32`/`i64`, sem ponto flutuante no caminho determinístico conforme [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §2) vivem exclusivamente em `data/stats.toml`:

| Pilar | Exemplos de Subatributos (`Deokhu 13-world.xhtml`) | Coeficientes / Notas Notáveis |
| :--- | :--- | :--- |
| **`Physical`** (Físico) | `Strength` (peso/ataque físico), `PhysicalResistance`, `BoneStrength`, `NaturalRegeneration`, `Flexibility` (esquiva/crítico), `Weight`, `MuscleMass`, `Endurance`, `Appetite`, `PainTolerance`, `CuttingPower`, `JumpingPower`, `Adaptability`, `Absorption` | `NaturalRegeneration` costuma vir em valores altos nas essências; `Endurance` / `PainTolerance` ligam-se a resistências treináveis ([RFC-0046](0046-original-skills-catalog.md)). |
| **`Mental`** (Mental) | `Vigor` (estamina), `MentalPower` (duração do `Countdown`), `FightingSpirit`, `Vision` (alcance de visão/tiro), `FieldOfView`, `Hearing`, `Smell`, `Perception`, `Cognition`, `SixthSense`, `Precision`, `Control`, `MentalResistance` | Alimenta diretamente `Senses` (`R_max`, `R_sharp`, audição) da [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §2. |
| **`Supernatural`** (Sobrenatural) | `SoulPower` (recurso de ativas de essência), `SoulRegeneration`, `MagicResistance`, `ManaSensitivity`, `Dexterity` (no sentido arcano do Deokhu), `Luck`, `Restoration` (criado no estágio 7 da Marca Espiritual), `Fire/Cold/Lightning/Earth/Dark/Holy/PoisonResistance` | `MagicResistance` tem coeficiente **`3.0`** (alto impacto no pilar); `Dexterity` exemplifica coeficiente **`0.5`** no Deokhu (`ep463`). |

*Observação de fonte:* `Supernatural` aparece na tradução do Deokhu tanto como nome do pilar quanto para referir "habilidades especiais". No código do `dss`, o pilar chama-se `Pillar::Supernatural` (e a nomenclatura de habilidades fica em [RFC-0061](0061-magic-traditions-professions-and-ability-layer.md)).

### 2. Valores Negativos vs. Enfraquecimento (e Inversão)

Seguindo `ep463` do Deokhu:

- **Valor Negativo (*Penalty Stat*, `coeff < 0` ou `coeff == 0` marcado como penalidade):** subatributos intrinsecamente nocivos cuja soma positiva **reduz** o pilar (ou gera penalidade comportamental). Exemplos canônicos: `Impulse` (reduz `Mental`), `Distrust`, `Deficiency`, `Possessiveness` (`coeff == 0`).
- **Valor de Enfraquecimento (*Weakening Value*):** sinal negativo (`-`) aplicado a um subatributo normal de coeficiente positivo — ex.: `Control -30` (efeito colateral de habilidade) ou `Cognition -20` (Essência do Ogro).
- **Hook de Amplificação/Inversão:** o cálculo derivado aceita modificadores registrados via componente/relação (ex.: a passiva *Negative Value Amplification* da Essência do Caos, que dobra todos os valores negativos do portador e soma aos três pilares proporcionalmente ao acréscimo).
- **Regras de `Luck` negativo e maldições:** `CurseStack` acompanha maldições ativas; acumular **`>= 15` maldições** não curadas aplica declínio físico permanente (registrado como comando no op-log, nunca mutação silenciosa).

### 3. Limiares Qualitativos (*Breakpoints*)

Declarados em `data/stats.toml` para eliminar ramos ad-hoc espalhados:

| Condição (Deokhu) | Efeito Qualitativo |
| :--- | :--- |
| `MagicResistance >= 400` (`ep209`) | Imunidade a habilidades do tipo supressão (*suppression-type*) |
| `Physical >= 300` | Reduz pela metade o efeito de venenos severos como o de basilisco |
| `PhysicalResistance` em `70 / 350 / 750 / 1500` | Marcos evolutivos de passivas reativas (ex.: *Casca Evolutiva* de Vol-Herchan) |
| `CurseStack >= 15` | Declínio físico permanente enquanto persistir |
| `EarthDragonBlessing` ([RFC-0060](0060-six-races-and-divergent-growth-systems.md)) | Multiplicador percentual (`+20%` → `+30%`) sobre todos os bônus adicionais de subatributos |

### 4. `ItemLevel`, `CombatIndex` e Acoplamento com `Threat` (`RFC-0051`)

Conferido contra `status.json` do Deokhu:
- `ep002`: `P=25, M=35, S=1, IL=24` → `61 + 0.25 × 24 = 67` (**exato**).
- `ep139~152`: `P=555, M=198, S=188, IL=98` → `941 + 24.5 = 965.5` (**exato**).
- `ep166~187`: `P=560, M=213, S=191, IL=3068` → `964 + 767 = 1731` (**exato**).
- `ep446~450`: `P=1390.55, M=521.3, S=2197.65, IL=7980` → `4109.5 + 1995 = 6104.5` (**exato**).
*(Checkpoints intermediários `ep034`–`ep100` apresentam desvio de 3–4 pontos no texto original da novel; a fórmula canônica é fixa.)*

```text
CombatIndex = Physical + Mental + Supernatural + (ItemLevel / 4)
```

`ItemLevel` é a soma de `item_level` de todas as peças equipadas ([RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md)). Em `uo-world/src/threat.rs` ([RFC-0051](0051-threat-and-how-creatures-fight.md)):
- `threat_of(mobile)` preserva o cálculo dinâmico (nunca salvo), incorporando `CombatIndex` como base comparativa e suportando modificadores aditivos/multiplicativos de `Deokhu 17-board.xhtml`:
  - bônus fixo de Marcas Espirituais (ex.: estágio 3 da Marca do Imortal);
  - multiplicador `×3` durante `[Wild Burst]`;
  - bônus fixo por habilidades de provocação/presença (`--ização`) e pequeno ganho ao aparar (*parry*);
  - fator de redução de ameaça para companheiros NPC / aliados.

### 5. Híbrido: 3 Cargas de `Downed` + Contagem Regressiva (`Countdown`) na 4ª Queda

Decisão explícita do dono (2026-12-26) sobre a tensão entre [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §6 e o Deokhu:

1. **Quedas 1, 2 e 3 (`knockout_charges > 0`):** **inalteradas**. Seguem exatamente [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §6 e [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3 (`Downed` por 45 s, resgate por bandagem com 1 HP, execução PvP drena 1 carga com cooldown de 24 h reais, recuperação na Estalagem ou no Templo).
2. **4ª Queda (`knockout_charges == 0`):** quando um golpe, veneno ou execução zera o HP de um explorador sem cargas restantes, **não** aplica `Permadead` instantaneamente. Em vez disso, aplica o componente:

```rust
pub struct Countdown {
    pub started_tick: u64,
    pub mental_power_remaining: u32, // inicializado com subatributo MentalPower * scale
    pub drain_per_second: u32,       // padrão Deokhu: 3 (ep035)
    pub healing_sealed: bool,        // ex.: batalha contra Olho Maligno (ep762)
}
```

- **Tempo Dourado (*Golden Time*):** `MentalPower / 3` segundos (ex.: `46` → `15 s`, `496` → `165 s`, `~650` → `216 s` no Deokhu). Penalidades em `MentalPower` (como `-150` da Essência de Tetracea) encurtam diretamente esse prazo.
- **Lucidez Terminal (*Terminal Lucidity*):** diferente de `Downed` (em que o jogador não age), durante `Countdown` o explorador **permanece agindo em estado crítico** (corpo mais leve, luta desesperada para tomar poção, receber cura ou fugir).
- **Saídas de `Countdown`:**
  - Recuperar `HP >= 1%` encerra `Countdown` (remove componente, **mantém `knockout_charges == 0`** — a próxima queda sem recuperação no Templo/Estalagem reinicia novo `Countdown`).
  - `mental_power_remaining == 0` (ou dano extra que zere o Poder Mental restante, se houver regra de execução) aplica `Permadead` e grava o `Epitaph`.
- **Interações de sistema:** efeitos que selam autocura (`healing_sealed = true`) e passivas reativas a `Countdown` (ex.: `[Deny]` de Tetracea: eleva `NaturalRegeneration` em função de `Mental` durante `Countdown`, encerrando-o ao atingir `10%` HP).
- **Determinismo:** a drenagem entra como comando periódico/limite `DrainCountdown` / `ExpireCountdown` gerado pelo planner do tick (`20 Hz`), nunca usando relógio de parede.

### 6. Saciedade e Água (Somente no Labirinto)

Seguindo `13-world.xhtml`: componentes `Satiety` e `Hydration` ficam **ativos apenas nas facetas do Labirinto** (e desativados na cidade de Rafdonia). Efeitos de campo ([RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)) podem multiplicar a taxa de consumo (ex.: `[Starvation]` no 7º andar Rocha de Gelo reduz eficácia de comida a `1/3`).

### 7. Modelo ECSR e Comandos Op-Log

- **Componentes em `uo-ecsr`:** `SubStats { entries: BTreeMap<SubStatId, i32> }`, `DerivedPillars` (cache efêmero opcional, recomputado após mutação), `ItemLevel(u32)`, `Countdown`, `Satiety`, `CurseStack`.
- **Comandos logados (`GameCommand`):** `AdjustSubStat`, `SetCurseStack`, `StartCountdown { mobile, mental_power, drain_per_second, healing_sealed }`, `EndCountdown { mobile, survived }`, `UpdateSatiety`.
- **Mapeamento de `base_attr` em [RFC-0046](0046-original-skills-catalog.md):** `FOR`/`DES`/`INT`/`VON` passam a referenciar subatributos/pilares correspondentes (`FOR` → `Strength`/`Physical`, `DES` → `Flexibility`/`Precision`, `INT` → `Cognition`/`Supernatural`, `VON` → `MentalPower`/`Mental`), sem quebrar os IDs `0..=261`.

## Impacto em RFCs Existentes

- **[RFC-0013](0013-character-creation.md) §2:** substitui atributos iniciais `10..=60` (soma 80/90) pelo perfil inicial de subatributos da raça ([RFC-0060](0060-six-races-and-divergent-growth-systems.md)).
- **[RFC-0015](0015-skills.md) §5:** substitui ganhos de `STR/DEX/INT` por evolução nos 3 pilares/subatributos (as perícias permanecem na [RFC-0046](0046-original-skills-catalog.md)).
- **[RFC-0016](0016-names-paperdolls-status.md) §4:** a janela/barra de status projeta `Physical`, `Mental`, `Supernatural`, `ItemLevel`, `CombatIndex`, `Countdown` e Valores Negativos via `ui_tree` ([RFC-0010](0010-server-driven-ui-and-client-fork.md)).
- **[RFC-0023](0023-combat-and-death.md) §3, §6 e §10:** dano, evasão, crítico e regeneração passam a ler subatributos (`Strength`, `Flexibility`, `NaturalRegeneration`, `SoulRegeneration`); §6 adiciona `Countdown` na 4ª queda.
- **[RFC-0029](0029-poison-and-paralysis.md) §2, §5 e §6:** limiares qualitativos de resistência (`Physical >= 300`, `MR >= 400`, `CurseStack >= 15`) e efeito no `Countdown`.
- **[RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.1 e §6:** `ExplorerProgress` integra os 3 pilares; §6 ganha `Countdown` após as 3 cargas de `Downed`.
- **[RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §2:** `Senses` lê `Vision`, `FieldOfView`, `Hearing`, `Perception` e `SixthSense` de `SubStats`.
- **[RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3:** exceção explícita à regra de que "toda queda desmaia" — com `0` cargas, inicia `Countdown` em vez de `Permadead` imediato.
- **[RFC-0046](0046-original-skills-catalog.md):** mapeamento explícito de `base_attr` aos 3 pilares/subatributos.
- **[RFC-0051](0051-threat-and-how-creatures-fight.md) §1 e §2:** adiciona modificadores de `Threat` (Marca estágio 3, `[Wild Burst]`, aparar, companheiros) e ligação com `CombatIndex`.

## Invariantes

1. **Pilares derivados, nunca duplicados:** `Physical`, `Mental` e `Supernatural` não são salvos como fonte primária no SQLite; sempre derivam de `SubStats` + modificadores ativos + `data/stats.toml`.
2. **Aritmética inteira determinística:** coeficientes e `CombatIndex` usam inteiros/ponto fixo (`i32`/`i64`) no núcleo `uo-ecsr`/`uo-world`, evitando deriva de ponto flutuante em replay ([RFC-0008](0008-op-log-ledger.md), [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §2).
3. **Contagem Regressiva só na 4ª queda:** enquanto `knockout_charges > 0`, o comportamento de `Downed` da [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §6 permanece intocado.
4. **Valores Negativos nunca são confundidos com Enfraquecimento:** o esquema de `data/stats.toml` distingue explicitamente `sign = "negative"` (coeficiente `< 0`) de penalidades (`-X`) sobre stats positivos.

## Alternativas Rejeitadas

- **Substituir imediatamente as 3 cargas de `Downed` por `Countdown` já na 1ª queda:** rejeitado pelo dono (2026-12-26); o híbrido preserva o valor social do resgate e do Templo nas quedas 1–3.
- **Manter apenas `STR/DEX/INT` com multiplicadores escondidos:** não expressa a granularidade de builds do Deokhu (ex.: `MagicResistance` coef. `3.0`, `BoneStrength`, `Restoration`, `MentalPower` para `Countdown`, Valores Negativos).
- **Usar ponto flutuante (`f64`) para coeficientes e `CombatIndex`:** quebra a promessa de determinismo bit-idêntico entre plataformas.

## Questões em Aberto

> Aceita em 2026-12-30 com estas escolhas ainda abertas. Quem for implementar pergunta ao dono antes, e a resposta entra aqui.

- Qual escala de ponto fixo usar em `data/stats.toml` (ex.: `1/100` para representar `0.5`, `3.0` e frações como `1390.55` sem perda)?
- Durante `Countdown`, golpes adicionais recebidos podem drenar `MentalPower` extra (encurtando o tempo) ou apenas manter o relógio correndo em `drain_per_second = 3`?
- Quais subatributos mínimos são enviados no pacote compacto de status legado para clientes de teste (`uo-smoke`, `uo-bench`)?
