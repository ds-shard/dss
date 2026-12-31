# RFC-0033: Vertical Slice — Ilha de Rafdonia, Labirinto de Dois Portais e ECRS Pleno

* **Status:** Accepted (2026-12-18)

* **Amends:** [RFC-0009](0009-terrain-cells-biomes.md) §3 (células de 8×8 em Rafdonia), [RFC-0020](0020-reflexes.md) §5, [RFC-0029](0029-poison-and-paralysis.md) §6 e [RFC-0032](0032-taming-pets-and-mounts.md) §4 (sem criaturas por padrão), [RFC-0023](0023-combat-and-death.md) §6 e §8 (3 cargas de desmaio e morte permanente no lugar de fantasmas ressuscitados em Ankh; Pedras e essências como saque), [RFC-0024](0024-a-world-to-walk.md) §1, §2, §5 e §6 (Rafdonia e os andares do Labirinto no lugar de Felucca e Trammel; o relógio e a luz do Labirinto; portais Azul, Vermelho e de descida), [RFC-0025](0025-gold-stacks-weight-bank.md) §3 (Pedras Mágicas como moeda; cofres físicos além do banco), [RFC-0026](0026-people-and-vendors.md) §5 (sem fantasmas, o Sacerdote do Templo recupera cargas de desmaio), [RFC-0027](0027-notoriety-and-guards.md) §3 e §5 (guardas e notoriedade automática só em Rafdonia)

* **Amended by:** [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §4 (§1: ruas, prédios, praças e jardins dos distritos saem de um manifesto e da semente), §1 e §8 (andares 1–5 usam manifesto declarativo + síntese determinística + regeneração cíclica; Rafdonia e andares 6+ regeneram continuamente), [RFC-0042](0042-the-only-client-is-dss-client.md) (§1: como o corte visual cinza é enviado), [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §1 e §3 a §6 (§3.3 e §6: o preço de tirar uma essência, toda queda é desmaio, o ferreiro que conserta, criaturas do andar só no início do ciclo e o portal de saída da cidadela), [RFC-0044](0044-tier-ore-in-veins-and-bodies.md) §2 a §5 (§3.3: veios de minério que vêm com o ciclo e minério no saque), [RFC-0045](0045-labyrinth-floor-size-nests-and-exits.md) §2.2 (do 1º andar só se sai descendo ou na expulsão) e §3.3 (as criaturas nascem em ninhos, não em volta de um ponto), [RFC-0046](0046-original-skills-catalog.md) (§7: substituição das skills clássicas por catálogo declarativo de 250 skills em 2 camadas), [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §1 e §5 (§3.1 e §6: o progresso do explorador lê os três pilares; a quarta queda abre uma contagem regressiva), [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §1 a §4 (§3.1 e §3.3: outra curva de poder da alma, essência que dura 30 min no chão, tipos especiais e cores), [RFC-0060](0060-six-races-and-divergent-growth-systems.md) §1 (§9: o imposto lê a raça), [RFC-0061](0061-magic-traditions-professions-and-ability-layer.md) §3 a §6 (§7 (frente 9): magia com recursos separados, as escolas da Torre e a Magia de Distorção), [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §1 e §2 (§3.3 e §7: equipamento em seis patamares e itens numerados), [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §1 e §4 (§2 e §3.3: os dois portais do 1º andar ficam; os outros andares e as fendas entram acima dele), [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §1 e §2 (§1, §3.3 e §9: o 14º distrito, Pedras Mágicas por grau, imposto por raça e grau, e dívida que pode custar o personagem)

* **Owner:** `uo-ecsr` (componentes D&S, queries cacheadas, observers, `CommandQueue`), `uo-world` (ciclo de portais, desmaio/permadeath, planners síncronos, refatoração de módulos), `uo-db` (novos `CommandKind`s, leitura forense via Pedra-Fragmento), `uo-data` (ilha de Rafdonia + borda de miasma), `uo-protocol` (`0x3F` UltimaLive, filtro cinza/iluminação)

* **Depends on:** RFC-0001 (ECSR), RFC-0004 (projeção), RFC-0006 (pilares A1–B6), RFC-0008 (op-log e replay), RFC-0009 (células/biomas/marcas), RFC-0010 (UI do servidor), RFC-0015 (skills), RFC-0018 (mentes fora do tick), RFC-0023 (combate e morte)

## Context

O `dss` atingiu uma fundação jogável de emulação UO e validou em experimento (Experimento 0001) cinco pilares centrais: relações sociais `DontFragment`, química material multiplicativa, provas físicas, Mundo Espelho e replay determinístico sem divergência. Contudo, a fila atual de trabalho (`docs/design/basic-uo-parity.md`) avança em direção a um sandbox genérico de Felucca, enquanto o gameplay loop alvo combina:

1. **Rafdonia como ilha/atol compacto**, contendo distritos urbanos, enclaves de monstros humanoides, ecologia domável e uma **faixa cinza de Miasma da Bruxa** no perímetro;

2. **Loop de *Dungeon and Stone*:** ciclo mensal acelerado no Labirinto com **dois portais compartilhando a mesma instância** (Azul primário e Vermelho tardio), XP por primeira morte de espécie + Feitos, progressão horizontal por **Essências (devir-monstro)** e economia lastreada em **Pedras Mágicas** e impostos;

3. **Identidade tátil de Ultima Online:** skills contínuas por uso (feedback frequente durante o grind por essências), **montarias, taming e crafting** integrados à logística da ilha e do labirinto;

4. **Permadeath com bolsa de segurança:** 3 cargas regeneráveis de desmaio; a 4ª queda é morte permanente.

Além do alinhamento de game design, esta RFC corrige dois débitos técnicos identificados na auditoria do servidor: o subaproveitamento do runtime do Flecs v4 (queries reconstruídas *ad-hoc*, ausência de observers e sistemas) e o acúmulo de lógica em *god-files* (`uo-world/src/lib.rs` e `uo-ecsr/src/world.rs`).

## Decision

### 1. Topologia do Mundo e Faixa Cinza de Miasma

> Emendada por [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §1 e §2, aceita em 2026-12-30, ainda não feita: o 14º distrito, Pedras Mágicas por grau, e imposto por raça e grau.

O mundo abandona Felucca inteira (29 M de tiles) em favor de facetas compactas e de alta densidade:

> Decisão do dono (2026-12-25): os mapas clássicos servem só de referência e não são usados. O `uo-server` cria esta terra sempre que tem os dados do cliente, dos quais lê só o `tiledata.mul`; sem eles, o chão é plano, para testes. Quem volta de um mundo salvo em outra terra e não tem chão sob os pés entra na praça, com os seus animais.

* **Faceta 0 — Ilha/Atol de Rafdonia (`2400×2400` tiles):**

  * *Núcleo murado (Distritos 1–13, \~`1200×1200` tiles no centro da ilha):* traçado inspirado na silhueta do **Recife**: cidade plana cortada por rios e canais, com ilhas ligadas por pontes. A água separa os distritos e as pontes são passagens obrigatórias e pontos de disputa. Abriga as Praças Dimensionais, Guilda dos Exploradores, Casa de Câmbio, Torre dos Magos, Templos, Estalagens e ofícios.

    > Construído pela [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §4: `data/rafdonia/chart.toml` traz as águas, os distritos, as pontes e as ruas, decalcados da planta do Recife de 1906; `data/rafdonia/city.toml` diz para que serve cada distrito, e a semente ergue os prédios e os jardins.

  * *Anel silvestre/humanoide:* assentamentos menores de monstros humanoides, ruínas, recursos de coleta (mineração/lenha/ervas) e fauna domável (montarias e bestas de carga).

    > Relevo, rios, manguezais e estradas construídos pela [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §4: `data/rafdonia/wilds.toml`, segundo o relevo do Recife.

  * *Perímetro Cinza (`WitchMiasma` — Bioma Actante, RFC-0009):* anel externo (incluindo Bipron/zona de exílio). Com `2400×2400` tiles, a grade inteira de células 8×8 tem **90.000 células (\~11 MB de RAM)**, ainda folgada para o Terreno Vivo da RFC-0009 no orçamento de 50 ms.

  * *Corte visual discreto:* ao entrar em uma célula cujo campo `miasma >= MIASMA_GREY_THRESHOLD`, o servidor projeta o estado visual cinza (filtro de dessaturação/morte do ClassicUO ou LUT do `dss-client`) + redução de luz (`0x4E`). Itens expostos sem proteção sofrem corrosão determinística via `chemistry.rs`.

    > Alterado pela [RFC-0042](0042-the-only-client-is-dss-client.md): o servidor envia o cinza em `0xBF 0x4E56` a quem anuncia `miasma_grey`, para o `dss-client` desenhar, e a redução de luz em `0x4F`.

* **Facetas 1..10 — Andares do Labirinto:**

  * *Andares 1–5:* efêmeros por ciclo. Ao fim da janela de expulsão, todos os sobreviventes retornam à Praça Dimensional de Rafdonia e a faceta reinicia (terreno procedural/marcas/cadáveres limpos).

    > Amended by [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md): os andares 1–5 partem de um manifesto declarativo (salas-âncora, túneis alternáveis, `portal_slots`) sintetizado de forma determinística e regenerado a partir do eco do ciclo anterior no op-log; Rafdonia e andares 6+ regeneram continuamente via `Cell`/`Biome`/`TerrainMark` e `chemistry.rs`.

  * *Andares 6+:* tempo contínuo; `TerrainMark`s, cicatrizes e estruturas persistem entre ciclos.

* **Facetas Efêmeras — Fendas (Rifts):** instâncias criadas sob demanda por abertura natural ou oferenda no monumento central; fecham após derrotar o Guardião ou expulsão do andar.

### 2. Relógio Dual e Abertura em Dois Portais (Azul e Vermelho)

> Emendada por [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §1 e §4, aceita em 2026-12-30, ainda não feita: os dois portais do 1º andar ficam; os outros andares e as fendas entram acima dele.

O relógio determinístico permanece em **20 Hz** (`1 min = 1.200 ticks`; `1 h = 72.000 ticks`).

#### 2.1 Escalas de Tempo

| Domínio | Razão Real → In-Game | Ticks por Dia In-Game | Ciclo Macro | 
| ----- | ----- | ----- | ----- | 
| **Rafdonia (Ilha)** | `2 h reais = 1 dia in-game` | `144.000` | `1 mês (30d) = 60 h` (`2,5 dias reais`) · `1 ano = 720 h` (**30 dias reais**) | 
| **Labirinto** | `18 min reais = 1 dia in-game` | `21.600` | Aceleração de `6,67×` sobre a superfície | 

O imposto anual de Rafdonia vence a cada **1 ano in-game = 30 dias reais** (12 ciclos mensais completos por mês real).

#### 2.2 Cronograma de Dois Portais Compartilhando a Mesma Instância (1º Andar)

Seja $x$ o tick de abertura do ciclo na Praça Dimensional (`cycle_start_tick = x`). Ambos os portais apontam para a **mesma faceta/instância do 1º andar**:

| Marco | Tempo Relativo | Tick Relativo | Evento | Dinâmica Emergente | 
| ----- | ----- | ----- | ----- | ----- | 
| **Abertura Azul** | $x$ | `0` | Portal **Azul** (Primário) abre na Praça | Pioneiros entram com janela cheia (\~2 h), spawns intactos, corrida ao monumento central e portais do 2º andar. | 
| **Fechamento Azul** | $x + 10\text{ min}$ | `12.000` | Portal **Azul** fecha | Janela inicial encerrada; quem ficou de fora prepara suprimentos ou espera a maré tardia. | 
| **Abertura Vermelha** | $x + 50\text{ min}$ | `60.000` | Portal **Vermelho** (Tardio) abre para a **mesma instância** | Entrantes têm **1 h de desvantagem** no relógio, mas chegam em um andar já mapeado e ocupado por pioneiros cansados/carregados de saque. Permite reforços de party, atrasados e dinâmica predador/saqueador vs. pioneiro. | 
| **Fechamento Vermelho** | $x + 60\text{ min}$ | `72.000` | Portal **Vermelho** fecha | Última hora de sobrevivência, disputa por portais de descida (2º andar) e abertura de fendas. | 
| **Expulsão do 1º Andar** | $x + 120\text{ min}$ | `144.000` | 1º andar fecha e expulsa todos para Rafdonia | Quem desceu ao 2º andar continua lá (até $x + 180\text{ min}$); quem morreu deixa corpo/itens perdidos no reset do 1º andar. | 

*Regra de descida:* o tempo de expulsão de todos os andares é **ancorado no início do ciclo** (`cycle_start_tick`), igual para todos, não importa quando cada personagem desceu (1º andar: `x + 2h00`, 2º andar: `x + 3h00`, 3º andar: `x + 4h30`; andares 4+ exigem zonas de acampamento seguro para logout entre sessões). A entrada de cada personagem registra `CycleEntry { cycle_id, portal: PortalKind::Blue | PortalKind::Red, entered_tick }`, permitindo que o `Chronicler` e as mentes distingam pioneiros azuis de retardatários/caçadores vermelhos.

> Amended by [RFC-0045](0045-labyrinth-floor-size-nests-and-exits.md) §4: antes da expulsão, a única saída do 1º andar é descer ao 2º. Nenhum portal leva do Labirinto de volta a Rafdonia.

*Animais (2026-12-24):* quando um andar fecha, todo animal domado que ficou nele vai para a praça, mesmo longe do dono ou com o dono fora do jogo (`ShardState::cast_out_pets`). A briga em que ele estava fica para trás.

*O que ficou no chão (2026-12-24):* some com o ciclo, junto com cadáveres, o que eles guardam e as marcas no terreno (`ShardState::clear_floor`, um `ClearFloor` no op-log). O 2º andar é limpo quando expulsa, e o 1º, quando o ciclo seguinte abre. Ficam os portais e o que o shard fixou ali, como o monumento.

### 3. Modelo ECRS (`uo-ecsr`): Componentes, Relações e Comandos

Tudo no loop de *Dungeon and Stone* entra como entidade, componente ou relação — sem flags globais nem árvores de classe.

#### 3.1 Novos Componentes e Relações

> Emendada por [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §1 e §5, aceita em 2026-12-30, ainda não feita: o progresso do explorador lê os três pilares; a quarta queda abre uma contagem regressiva.

> Emendada por [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §1 a §4, aceita em 2026-12-30, ainda não feita: outra curva de poder da alma, essência que dura 30 min no chão, tipos especiais e cores.

```
// --- Ciclo do Labirinto e Portais ---
pub enum PortalKind { Blue, Red, Descent, Ascent, Rift }

pub struct LabyrinthCycle {
    pub cycle_id: u64,
    pub start_tick: u64,
    pub floor1_expulsion_tick: u64,
    pub active: bool,
}

pub struct PortalGate {
    pub kind: PortalKind,
    pub opens_tick: u64,
    pub closes_tick: u64,
    pub target_facet: Facet,
    pub random_arrival: bool,
}

pub struct FloorRule {
    pub floor_number: u8,
    pub resets_on_cycle: bool,
    pub expulsion_tick: u64,
}

pub struct CycleEntry {
    pub cycle_id: u64,
    pub portal: PortalKind,
    pub entered_tick: u64,
}

// --- Progressão D&S + Bolsa de Segurança (Permadeath) ---
pub struct ExplorerProgress {
    pub level: u8,              // define limite de vagas de essência
    pub xp: u32,
    pub soul_power: u16,        // paga o custo das essências absorvidas
    pub soul_power_max: u16,    // 10 + 5n, n = nível (provisório, decisão de 2026-12-20)
    pub knockout_charges: u8,   // inicia em 3; 0 -> próxima queda é Permadead
    pub knockout_max: u8,       // padrão 3
    pub temple_recoveries: u16, // cargas já devolvidas pelo Templo: dobram a próxima taxa
}

pub struct Downed {
    pub since_tick: u64,
    pub wake_tick: u64,
}

pub struct Permadead {
    pub died_tick: u64,
    pub cause_serial: Option<Serial>,
}

// Relação DontFragment: (Explorer, FirstKill, SpeciesPrefab)
pub struct FirstKill;

// Relação DontFragment com payload: (Explorer, SpeciesKills(u32), SpeciesPrefab)
// Alimenta a curva de ressonância de drop P(n) = p0 * (1 + n / K) e o Bestiário.
pub struct SpeciesKills(pub u32);

// --- Essências (Devir-Monstro) ---
pub enum EssenceColor { White, Yellow, Red, Green, Black, Blue, Rainbow }

pub struct EssenceProps {
    pub grade: u8,              // 9 (mais baixo) ..= 1 (mais alto)
    pub color: EssenceColor,
    pub is_guardian: bool,
    pub passive_id: u16,
    pub active_ids: [u16; 4],   // comum usa 1; guardião arco-íris usa todas
    pub soul_cost: u16,
}

// Relação (Explorer, AbsorbedEssence, EssenceEntity)
// A entidade EssenceEntity herda de um prefab IsA (ex.: Essence_Goblin_Green).
pub struct AbsorbedEssence {
    pub taming_progress: u16,   // 0..=1000 (doma acelerada pela skill Essence Taming)
    pub absorbed_tick: u64,
}

// --- Economia de Pedras e Forense ---
pub struct MagicStone {
    pub grade: u8,              // 9 = ~20 pedras, 8 = ~100, 7 = ~500
}

pub struct FragmentStone {
    pub charges: u8,
    pub lookback_ticks: u64,    // janela máxima de leitura no op-log
}

```

#### 3.2 Novos `GameCommand`s (todos logados no Op-Log, RFC-0008)

* **Ciclo e Portais:** `StartLabyrinthCycle`, `SetPortalState { portal, open }`, `EnterPortal { mobile, portal, dest_pos }`, `ExpelFloor { facet }`.

* **Progressão e Essências:** `RecordFirstKill { explorer, species_prefab, xp_awarded }`, `AwardAchievement { explorer, achievement_id, xp_awarded }`, `SpawnEssenceDrop { pos, facet, prefab, expires_tick }`, `AbsorbEssence { explorer, essence }`, `AdvanceEssenceTaming { explorer, essence, delta }`, `RemoveEssence { explorer, essence, temple_fee }`.

* **Desmaio e Permadeath:** `KnockoutMobile { mobile, attacker, wake_tick }`, `ReviveDowned { mobile, rescuer }`, `ExecuteDowned { attacker, victim }`, `RecoverKnockoutCharge { mobile, cost_stones }`.

* **Forense e Impostos:** `InspectFragmentStone { mobile, stone, target_tick, radius }` (gera projeção somente-leitura para a sessão a partir de `uo-db`, consumindo 1 carga da pedra), `AssessAnnualTax { polity, resident, amount }`, `PayTax { resident, polity, amount }`.

#### 3.3 Números Provisórios (2026-12-20)

> Emendada por [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §1 a §4, aceita em 2026-12-30, ainda não feita: outra curva de poder da alma, essência que dura 30 min no chão, tipos especiais e cores.

> Emendada por [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §1 e §2, aceita em 2026-12-30, ainda não feita: equipamento em seis patamares e itens numerados.

> Emendada por [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §1 e §4, aceita em 2026-12-30, ainda não feita: os dois portais do 1º andar ficam; os outros andares e as fendas entram acima dele.

> Emendada por [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §1 e §2, aceita em 2026-12-30, ainda não feita: o 14º distrito, Pedras Mágicas por grau, e imposto por raça e grau.

> Amended by [RFC-0045](0045-labyrinth-floor-size-nests-and-exits.md) §3: as criaturas do 1º andar nascem em ninhos espalhados pela caverna, 229 ao todo.

Clara pediu números provisórios para destravar o 1º andar. Os valores abaixo são só para jogar e testar. Os das criaturas, essências, partes de monstro e artefatos dos andares 1 e 2 ficam em `data/labyrinth/floors_1_2.toml` (lido por `crates/uo-world/src/catalog.rs`), que marca em cada entrada o que é provisório e o que a Clara já decidiu; a curva de queda e o tempo da essência no chão ficam em `crates/uo-world/src/floor1.rs`:

* **Curva de ressonância:** `p0 = 1%` e teto de 5% (decisão de Clara, 2026-12-20); `K = 20` (a chance dobra a cada 20 abates da espécie). Num abate dividido, vale a conta de quem, entre os que o contam, já tinha matado mais da espécie (provisório). A essência some após 5 min (6.000 ticks) contados do abate, mas só no chão: guardada ela fica (num corpo, só até ele se desfazer), e a que volta ao chão atrasada some em seguida (`FadeEssence`, código 327; provisório, 2026-12-22).
* **Criaturas do 1º andar:** goblin (40 PV), gnomo (25 PV, calmo), ghoul (60 PV), lobo-lâmina (70 PV) e o Deathfiend (400 PV, guardião). Quantas são e em que ninhos nascem está na RFC-0045 §3. As essências são de grau 9, exceto a do Deathfiend, de grau 8, e custam de 2 a 12 de alma.
  * *Como elas lutam (2026-12-24):* cada espécie tem perícia em luta corporal e em táticas, tirada da criatura mais parecida do ModernUO (`skills` no catálogo), e as da cidadela também. Sem perícia nenhuma, um novato de espada limpava um ninho de 20 goblins sem perder pontos de vida, e nem armadura, nem bandagem, nem as cargas de desmaio importavam. Agora o mesmo novato limpa o ninho com um terço da vida, cai num ninho de ghouls depois de uns 8 e perde para dois lobos-lâmina juntos. A cota de anéis da praça corta pela metade o que um lobo-lâmina tira num duelo.
  > Alterado pela [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §5: elas nascem quando o ciclo começa, e as mortas não voltam até o ciclo seguinte.
* **Absorver** (`ShardState::absorb`, 2026-12-22): o explorador dá dois cliques na essência, de onde poderia pegá-la (a até 2 tiles, também de dentro de um corpo ou recipiente, ou na mochila), e a absorve na hora (`AbsorbEssence`), sem pedir confirmação. Ele ouve a cor da essência e a palavra que a conjura ("essence 0"), ou por que não pode: longe demais, sem vaga (uma por nível), alma insuficiente, nocauteado ou morto. Tirar uma essência do corpo de um inocente é saque, como pegar qualquer item. Quem apaga o personagem perde as essências dele.
* **Catálogo dos andares 1 e 2** (`data/labyrinth/floors_1_2.toml`, 2026-12-24; tudo provisório, salvo o que a entrada marca em `decided`): além das criaturas acima e da Cidadela, cada criatura dos dois andares deixa uma parte de monstro no corpo (25%; os guardiões sempre), que por enquanto só se guarda e troca. Quatro artefatos raros dos guardiões (Coroa do Deathfiend, Lanterna de Cristal, Selo de Sangue do Castelão e Elmo Perdido do Dullahan) têm efeito só descrito em texto. Eles ainda não entram no jogo: o arquivo os lê e confere, mas nada os faz cair (#328).
* **Criaturas do 2º andar** (2026-12-24): goblin espadachim (90 PV, veneno), hobgoblin (140 PV), lobo-lâmina gigante (100 PV), tigre-dentes-de-sabre (160 PV), esqueleto guerreiro (80 PV), ghoul ancião (110 PV), kobold (70 PV), golem de pedra (200 PV) e o Dullahan (900 PV, guardião). Quantas são e em que ninhos nascem está na RFC-0045 §2. As essências são de grau 8, exceto a do Dullahan, de grau 7, e custam de 5 a 18 de alma. Os corpos trazem de 3 a 14 Pedras Mágicas, e o do Dullahan de 120 a 180: limpar o andar rende cerca de 1.500. Sobem todas quando as descidas abrem, porque até então o andar ainda guarda os exploradores do ciclo anterior; as mortas não voltam até o ciclo seguinte, e as que sobram somem com a expulsão do andar. O golem ainda não paralisa, e os arqueiros e magos goblins da obra ficam para depois.
  * *Como elas lutam (2026-12-24):* luta corporal e táticas de 60 a 80, e 100 as do Dullahan, em escala com as do 1º andar. Um explorador treinado (70 de perícia, 90 de força) com a cota de anéis da praça vence qualquer uma sozinha, menos o Dullahan, que ninguém mediu: perde de 3 (kobold, esqueleto) a 23 pontos de vida (tigre) por duelo, sem contar o veneno. Um novato sem armadura perde para o hobgoblin, o tigre e o golem na maioria das vezes.
* **Conjurar** (`ShardState::cast_held`, 2026-12-24): uma essência que fere vai no combatente de quem conjura, e só em modo de guerra e com o alvo à vista, tanto no começo quanto quando ela cai. Ao cair, o alvo tem de estar a até 8 tiles. A que cura não pede alvo nem modo de guerra. Dizer a palavra de novo durante a conjuração não a recomeça. Golpe, empurrão, arremesso, agarrão e veneno a interrompem.
* **Criaturas que conjuram** (`crates/uo-world/src/creature_casts.rs`, 2026-12-24; aprovado por Clara como números provisórios, em `fight_numbers.rs`): na luta, uma criatura do 1º andar ou da cidadela golpeia com a essência que a espécie deixa, com o mesmo dano, a até 8 tiles e só em quem ela vê (`CastInnateActive`, código 328). Ela não gasta alma nem se descontrola.

  | Quem | O que faz | Quando | Recarga |
  | :--- | :--- | :--- | :--- |
  | Goblin | 6 de dano e veneno fraco | o alvo não está envenenado | 12 s |
  | Gnomo | raio de 7 de dano | depois de provocado | 8 s |
  | Ghoul | 6 de dano, e recupera 3 | com menos de 60% da vida | 10 s |
  | Deathfiend, Castellan | 13 e 16 de dano | sempre que pode | 8 s |

  O lobo-lâmina e os cavaleiros de sangue não conjuram. Ela para e brilha na cor da essência por 1,5 s (2,5 s o Deathfiend e o Castellan) antes do golpe sair. Dano, empurrão, arremesso ou agarrão a interrompe; no Deathfiend e no Castellan, o dano não. Sair da vista ou do alcance desfaz a conjuração. A recarga conta do começo, então a interrompida se perde. No máximo duas criaturas preparam contra o mesmo alvo.
* **Espécie:** enquanto as criaturas não têm prefab de espécie, o abate é contado pelo prefab da essência (`Essence_Goblin_Green` etc.). O Castellan conta como as espécies do andar; seus cavaleiros, sem essência, não.
* **Experiência e nível** (`crates/uo-world/src/feats.rs`, 2026-12-24): o primeiro abate de cada espécie dá um valor fixo pelo grau da criatura, que vai de 1 a 10: `10 − grau`, e no mínimo 1 (goblin 1, Deathfiend 2, Castellan 3; os graus 9 e 10 valem 1). Ganham a experiência inteira, e contam o abate, todos os que feriram a criatura e estão no grupo de quem deu o golpe final (o dono, 2026-12-24); quem só assistiu, ou feriu de fora do grupo, não ganha nada. Um animal que dá o golpe final o dá pelo dono, mas ferir com o animal não ensina o dono (provisório). Uma criatura que se cura por inteiro esquece quem a feriu. O nível 2 pede 5 de experiência, o 3 pede 15, o 4 pede 30: cada nível pede 5 a mais que o anterior (`xp_for_level`). Cada nível dá mais uma vaga de essência e 5 de alma máxima, já cheios.
* **Feitos** (`AwardAchievement`): voltar do primeiro ciclo (2); cada terceiro ciclo seguido sem cair (2), que se repete; e o 10º, o 100º, o 1.000º abate de uma mesma espécie (1, 2, 3). Nenhum fica guardado: cada um decorre de uma conta (`SpeciesKills`, `cycles_entered`, `fell_in_cycle`) e é ganho no abate ou na volta que leva a conta até lá. Uma queda recomeça a sequência de ciclos. Quem foi expulso do andar deslogado também voltou.
* **O que o explorador ouve** (`crates/uo-world/src/guide.rs`, 2026-12-24): quem entra no mundo ouve qual portal está aberto e até quando, ou qual abre em seguida e em quantos minutos; quem entra num andar, em quanto tempo ele expulsa todos. `[labyrinth` repete a hora quando quiser. No cliente que desenha as janelas do shard (RFC-0010 §2), `[labyrinth` abre uma janela em vez de falar (2026-12-25): quando cada portal da praça abre ou fecha, quando o andar expulsa todos, com contagem regressiva, e um botão que responde como `[progress`. Também `[progress` (nível, poder da alma, quedas, ciclos e cada essência com quanto está domada), `[bestiary` e `[epitaphs` abrem as suas (`crates/uo-world/src/sheets.rs`), 8 linhas por página. Todos ouvem o Vermelho abrir, como já ouviam o Azul, e quem está num andar é avisado 10, 5 e 1 min antes da expulsão. Dizer "help" a até 4 tiles de alguém que tem posto na praça faz a pessoa mais próxima dizer o que faz e que palavras escuta. Quem morreu de vez ouve que pode criar outro explorador na conta. Textos e prazos são provisórios.
* **O que o jogador pergunta** (`crates/uo-world/src/bestiary.rs`): `[progress` mostra nível, alma, vagas, quedas e ciclos; `[bestiary`, uma linha por espécie conhecida (grau, pontos de vida, golpe, cor da essência, pedras, abates); `[epitaphs`, os exploradores mortos da conta; `[tales`, o que contaram ao personagem (RFC-0038 §7). Só quem pergunta vê a pergunta e a resposta. A janela de `[progress` diz de que criatura é uma essência só quando a conta conhece a espécie.
* **Pedras Mágicas no saque** (2026-12-21): todo corpo do 1º andar traz uma pilha de Pedras Mágicas de grau 9 (item `MagicStone`, sem peso por enquanto, definido por `DefineMagicStone`, código 325): goblin 1–3, gnomo 1–2, ghoul 2–4, lobo-lâmina 3–5 e Deathfiend 40–60. Limpar o andar inteiro rende cerca de 600 pedras desde que os ninhos da RFC-0045 §3 subiram a contagem (antes, cerca de 100, o preço da primeira recuperação no Templo). Nenhum preço mudou com isso. As pedras contam por unidade, qualquer que seja o grau.
  > Alterado pela [RFC-0044](0044-tier-ore-in-veins-and-bodies.md) §5: os corpos também podem trazer minério.
* **Imposto anual** (`crates/uo-world/src/taxes.rs`, 2026-12-21): 250 Pedras Mágicas por ano in-game (decisão de Clara). O ano de residência são 360 ciclos em que o explorador entrou por um portal da praça (`ExplorerProgress.cycles_entered`; 12 ciclos por dia real durante 30 dias). Ao fechar um ano, a Coroa de Rafdonia (um coletivo `polity`, criado na primeira vez) lança `AssessAnnualTax` (código 332), que soma 250 à dívida `(explorador, Owes, Coroa)`. O explorador diz "tax" a até 4 tiles do coletor (`role = "tax collector"`, Odo, 4 tiles ao norte da praça) e ouve quanto deve. Com "pay tax", paga o que puder com as pedras da mochila (`PayTax`, código 333). Uma pergunta ("do I have to pay the tax?") não paga nada, só diz o preço; vale também no templo, no câmbio e no monumento (`npcs::asks`). O prazo de graça e a inadimplência gradual do §9 ficam para depois.
* **Primeira Fenda: a Cidadela Sangrenta** (`crates/uo-world/src/rift.rs`, 2026-12-21; números de Clara). Cada ciclo põe um monumento, que ninguém move, 1 tile ao norte do centro do 1º andar. Um explorador do ciclo diz "offer" a até 3 tiles dele e entrega 200 Pedras Mágicas (`OpenRift`, código 314). Uma fenda abre 2 tiles a leste do monumento, e na cidadela sobem 6 cavaleiros de sangue (80 PV) e o guardião, o Bloody Castellan (600 PV). Só há uma fenda aberta por vez. Quando o Castellan morre, seja como for, a Essência de Guardião (`Essence_Castellan_Red`, grau 7, provisório) fica onde ele caiu e a fenda fecha (`CloseRift`, 315). Quem está na cidadela volta para o monumento assim que a essência é guardada ou absorvida, ou quando ela se desfaz (5 min), para dar tempo de pegá-la; até lá, o monumento não aceita outra oferenda (provisório, 2026-12-22). A expulsão do andar também fecha a fenda. A cidadela é um salão de 48×48 tiles, à parte da caverna na mesma faceta (`data/floors/bloody_citadel.toml`, forma provisória). A arte do monumento e dos monstros e os cavaleiros sem saque são provisórios.
  > Alterado pela [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §6: quando o Castellan cai, abre um portal que só sai da cidadela, e ninguém mais é mandado de volta.
* **Doma e montarias** (`crates/uo-world/src/fauna.rs`, 2026-12-21): no modo `--rafdonia`, cinco manadas pastam no anel selvagem, 12 tiles depois do primeiro tile selvagem em cada lado da cidade. A leste ficam 4 cavalos, ao norte 3 lhamas e a oeste 2 ostards da floresta. Ao sul ficam 2 cavalos de carga e 2 lhamas de carga, que agora entram na tabela da doma (ModernUO: 11,1 e 0,0). Todos são domáveis pela RFC-0032, e cavalo, lhama e ostard podem ser montados. Um pet que segue ou guarda o dono, a até 3 tiles dele, vai junto pelo portal Azul ou Vermelho, pela fenda e pela expulsão do andar (`Teleport` logado), como os `TeleportPets` do ModernUO. O pet que alguém segura (RFC-0041 §3) não atravessa portal nem fenda: fica onde está, seguro, e o dono é avisado (#650). A montaria já vai com o cavaleiro. Os tamanhos e lugares das manadas são provisórios. Cavalos e lhamas de carga domados levam uma bolsa (`crates/uo-world/src/packs.rs`): o dono dá dois cliques no animal a até 2 tiles e abre a bolsa, larga itens no animal ou na bolsa aberta e tira de volta; fora ele, só o grupo dele alcança (RFC-0032 §7). A bolsa aguenta até 1.600 pedras de peso (o `StrongBackpack` do ModernUO), não pesa no dono e vai para o corpo se o animal morrer.
* **Minérios de patamar** (`crates/uo-world/src/veins.rs`, 2026-12-23; números de Clara): na ilha, e só nela, os pedregulhos do chão rochoso do anel selvagem são rocha de mineração, como as montanhas e as cavernas. Cada veio (o banco de 8×8 tiles) guarda um só metal, tirado do lugar do banco, então ele é o mesmo depois de reencher e depois de reiniciar o shard. Na ilha, só ferro. Na rocha do 1º andar: ferro 70%, lythinium 25% e irídio 5%. Aço não é minério, é liga (o dono, 2026-12-24): faz-se de ferro numa forja (RFC-0044 §7). Nenhum veio tem mithril: o corpo do Castellan traz 2 a 4 minérios de mithril. Quem minera abaixo do mínimo do metal (lythinium 45, irídio 70, os mesmos da forja) tira ferro desse veio. As outras facetas seguem só com ferro, como no ModernUO. O minério de cada metal funde nos lingotes que a forja de patamares usa (PRs #222 e #255). No 1º andar, os túneis da caverna são rocha de mineração, menos os inundados de miasma; as câmaras, de laje, não são.
  > Alterado pela [RFC-0044](0044-tier-ore-in-veins-and-bodies.md) §2 a §5 e §7: no 1º andar, cada ciclo põe também veios próprios, com os metais desta tabela menos o ferro, e as criaturas deixam minério.
* **Preparo da Água Mágica e do antídoto** (`data/recipes.toml`, 2026-12-24; escolhido para implementar, a confirmar por Clara): com um pilão, pelo menu de fabricação (RFC-0028 §6). A Água Mágica é feita de Pedras Mágicas de grau 9 e o antídoto do miasma, de toras (viram carvão). Os dois usam a perícia Alquimia de Água Mágica: a Água Mágica pode ser tentada por quem está começando, e o antídoto pede mais perícia. Quantas unidades, de que perícia até qual e o que cada um faz estão em `data/recipes.toml`. A falha perde metade do reagente, e pelo menos uma unidade. A perícia própria do antídoto (`antidotos_miasma`) entra quando a especialidade herdar do tronco (RFC-0046, Fase B3), porque até lá ninguém conseguiria começar a treiná-la. As ervas do anel selvagem (§1) ainda não existem; quando existirem, podem tomar o lugar das toras.
* **Estalagem e Templo** (`crates/uo-world/src/inn_temple.rs`): o explorador diz "rest" a até 4 tiles de um estalajadeiro (`role = "innkeeper"`) e descansa por 1 dia in-game (2 h reais, 144.000 ticks) sem se afastar. Ao fim, recupera 1 carga de graça. O descanso é estado do mundo (componente `InnRest`, comando `SetResting`, código 309) e só conta o tempo dentro do jogo: quem sai, ou cai com o servidor, guarda o que já descansou e segue dali ao voltar. Só o perde quem se afasta ou desmaia (provisório). Ele diz "recover" a até 4 tiles de um sacerdote (`role = "priest"`) e paga a taxa do Templo com as Pedras Mágicas da mochila.
* **Ferreiro** (`crates/uo-world/src/repairs.rs`; regra e preço na [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §4): Brom, 4 tiles ao norte e 4 a leste da praça (lugar provisório), ouve "repair" e conserta a peça escolhida (`RepairGear`, código 334).
* **Comércio da praça** (`crates/uo-world/src/plaza.rs`, 2026-12-24): ao sul da praça ficam a corretora da Casa de Câmbio, um banqueiro e três lojas (armaduras, armas e ferramentas, suprimentos e o pilão do preparo), e ao lado do ferreiro ficam a bigorna e a forja da cidade, que ninguém move. O explorador diz "exchange" e troca as Pedras Mágicas da mochila por ouro (20 por pedra de grau 9), e diz "buy" a até 3 tiles de uma loja. Os preços são os do ModernUO. As lojas vão até a cota de malha: armadura de placas de ferro, e todo metal acima do ferro, só os jogadores ferreiros fazem. Não se vendem escudos, porque o combate ainda não os conta.
* **Estábulo** (`crates/uo-world/src/stables.rs`; regra e preço na [RFC-0032](0032-taming-pets-and-mounts.md) §5): Hugo, 4 tiles ao norte e 4 a oeste da praça (lugar provisório), ouve "stable" e "claim" e guarda os animais de quem vai ao Labirinto.
* **Pedra-Fragmento** (`crates/uo-world/src/fragment.rs`, 2026-12-21): cada explorador recebe uma ao se alistar, com 3 leituras. O jogador dá dois cliques nela na mochila e gasta 1 carga (`InspectFragmentStone`, código 330; `ChargeFragmentStone`, 331, cria ou recarrega). A leitura volta 5 min (6.000 ticks) e cobre 6 tiles em volta do leitor, no mesmo andar de um prédio (menos de 20 de altura de diferença). Ela lê o op-log e mostra só a quem leu, em até 8 linhas: ataques, golpes, essências conjuradas, empurrões, arremessos, quedas, mortes, execuções, reanimações, quem acordou, quem se escondeu, domou, absorveu essência, passou por portal, pegou ou largou item (menos o que mexeu na própria mochila ou banco; vale onde o recipiente estava na hora, não onde está agora). Cinco minutos de 100 jogadores andando levam cerca de 0,5 s para ler (medido em 2026-12-22, release), então a leitura corre fora do laço do shard, numa conexão só de leitura (`WorldDb::visit_ops_since_tick`), depois que o tick que gastou a carga é gravado; a resposta chega alguns ticks depois e só conta o que houve até o pedido. No máximo duas leituras correm ao mesmo tempo, e as outras esperam. Uma leitura que ninguém chega a ver (o jogador saiu, o log não pôde ser lido, o shard parou) devolve a carga. A leitura não entra no mundo, então o replay só refaz a carga gasta. Cada um é situado, com a faceta, pelas posições gravadas no op-log: a última antes do ato, senão o primeiro passo depois dele, senão onde está agora, se não se moveu. Quem morreu é situado pelo corpo que deixou. Quem foi levado por portal ou expulsão antes de dar um passo não é situado, para que um ato do Labirinto nunca apareça na praça; ele ainda aparece por quem golpeou. Limite conhecido: o op-log deixa de fora os fatos dos convidados (sem conta), que só aparecem por quem golpearam.
* **2º andar** (`crates/uo-world/src/floor2.rs` e `wilds.rs`, 2026-12-24). As regiões, o tamanho, os ninhos, as descidas e as chegadas estão na [RFC-0045](0045-labyrinth-floor-size-nests-and-exits.md) §2. **Provisório, a confirmar pelo dono:** a hora em que as descidas abrem (o §2.2 fala nelas tanto na abertura do Azul como na última hora). Cada ciclo põe quatro descidas no 1º andar (`StandDescent`, código 317), que abrem 1 h depois do início do ciclo (quando o Vermelho fecha) e somem com a expulsão do 1º andar. Elas levam à faceta 2, e a ponta de baixo de cada uma (`StandAscent`, código 319) leva de volta (RFC-0045 §4). A expulsão do 1º andar deixa quem desceu no 2º; o 2º expulsa todos para a praça 3 h depois do início do ciclo (216.000 ticks). Abrir a primeira descida escreve a regra do 2º andar, e a expulsão a tira. Enquanto o 2º andar guarda os exploradores do ciclo anterior, as descidas do ciclo seguinte esperam: com ciclos colados, elas abrem no tick em que o 2º andar esvazia.

### 4. Uso Pleno do Flecs v4 sem Quebrar o Determinismo

Para eliminar o overhead de queries ad-hoc e preparar o servidor para 100 jogadores + 1.100 móbiles + 16 mil células de terreno:

1. **Queries Cacheadas em `EcsrWorld`:**

   * Criar uma struct interna `CachedQueries` inicializada uma única vez em `EcsrWorld::new()`, guardando handles `Query<...>` para os caminhos quentes: `fighters` (`Targeting`), `active_chemistry` (`MaterialState`), `terrain_marks` (`TerrainMark`), `downed_mobiles` (`Downed`), `open_portals` (`PortalGate`), `collectives` (`Collective`), `minds` (`Mind`).

   * Proibir novos `.query::<...>().build()` dentro de funções chamadas por tick.

2. **Observers (`OnSet` / `OnRemove`) apenas para Índices Efêmeros:**

   * Registrar observers em `Position` e `(InFacet, Wildcard)` para atualizar `SpatialGrid` automaticamente (consolidando a promessa da RFC-0005).

   * Observers **nunca** aplicam mutações de gameplay nem escrevem fatos; apenas mantêm índices derivados ou enfileiram wake-ups no `MindScheduler`.

3. **Sistemas Flecs com `CommandQueue` (Padrão Planner-in-ECS):**

   * Registrar sistemas Flecs em fases explícitas (`PreUpdate`, `OnUpdate`) que leem tabelas cacheadas (regeneração de vitais, decaimento de cadáveres e essências no chão, acordar de `Downed`, abertura/fechamento de `PortalGate`, expulsão de `FloorRule`, passo de química).

   * Em vez de mutar componentes diretamente, esses sistemas gravam `GameCommand`s em um recurso singleton `PendingCommands` dentro do mundo Flecs.

   * Após `world.progress(dt_secs)`, o `uo-world` drena `PendingCommands` em ordem determinística (ordenada por `Serial`) e aplica cada comando via `ShardState::apply_command`. Resultado: cache-locality real do Flecs + 100% de fidelidade no replay (`--replay-from 0`).

4. **Fatiamento dos Monólitos (pré-requisito da Fase 0):**

   * Quebrar `uo-world/src/lib.rs` (8.183 linhas) em `tick.rs`, `session.rs`, `packets_in.rs`, `packets_out.rs`, `labyrinth.rs` e `permadeath.rs`.

   * Quebrar `uo-ecsr/src/world.rs` (5.920 linhas) em `queries.rs`, `spatial_ops.rs`, `social_ops.rs`, `combat_ops.rs`, `labyrinth_ops.rs` e `persistence.rs`.

### 5. Mentes Assíncronas (`uo-mind`) vs. Combate Síncrono

A arquitetura divide o comportamento de móbiles em três camadas sem sobreposição:

* **Camada 0 — Reflexos e Combate (Síncrono, 20 Hz, 0 ms de I/O):** permanece em `uo-world/src/combat.rs` e `creatures.rs`. Executa golpes, perseguição, recuo, uso de habilidades defensivas e reação imediata a dano seguindo a postura atual (`CombatStance`: `Aggressive`, `Defensive`, `Flee`, `Ambush`).

* **Camada 1 — Deliberação Tática e Social (Assíncrona via `uo-mind` / Jev / ML):** um worker Tokio separado recebe `ObservationDigest`s por canal bounded, respeita orçamento por tier (`RFC-0018`) com degradação `LLM → Jev → Rules` e devolve `GameCommand::MindAct { based_on_tick, ... }` na `inbox` do shard. Altera intenções, alianças, posturas de combate, preços ou traições — nunca trava o tick.

* **Camada 2 — Macro-Estratégia e Crônicas (Assíncrona via LLM / WAL Sidecar):** mentes `Slow` (Coroa de Rafdonia, Guilda, Torre, Bioma de Miasma) e `Chronicler` leem o op-log somente-leitura e devolvem proclamações, ajuste de impostos, estágios de crise e livros físicos.

  *obs: deve haver um sistema de promoćão e demoção dessas entidades, emergência de novas instituićões/relaćões etc.*

### \
\
6. Combate, Desmaio (3 Cargas) e Morte Permanente

> Emendada por [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §1 e §5, aceita em 2026-12-30, ainda não feita: o progresso do explorador lê os três pilares; a quarta queda abre uma contagem regressiva.

1. **Queda com `knockout_charges > 0`:**

   * `Strike` letal decrementa `knockout_charges` (`3 → 2 → 1`) e aplica `Downed { since_tick, wake_tick: now + 900 }` (45 s).

     > Alterado pela [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3: qualquer causa que zere os pontos de vida faz o mesmo, e quem desmaia deixa de estar envenenado.

   * Criaturas comuns perdem o `Targeting` sobre alvos `Downed` (salvo variantes predadoras/chefes).

   * **Risco PvP:** saqueadores podem abrir a mochila de um alvo `Downed` ou usar `ExecuteDowned` (golpe de misericórdia com cast interrompível de 5 s que drena **exatamente 1** carga de `knockout_charges`; se a vítima já está em `0`, a execução aplica `Permadead`). Cada vítima tem **cooldown individual** (`ExecuteCooldown { until_tick }`, **24 h reais** = `1.728.000` ticks): enquanto ativo, nenhum atacante pode executá-la de novo, o que impede drenar várias cargas em sequência sobre o mesmo corpo caído.

2. **Recuperação de Cargas:**

   * Não regenera no Labirinto. Em Rafdonia, recupera 1 carga descansando em Estalagem (ex.: 1 dia in-game = 2 h reais) ou imediatamente no Templo mediante taxa em Pedras (sink econômico).

   * **Taxa do Templo (decisão de 2026-12-20):** `100 × 2^N` Pedras Mágicas, com `N` = recuperações já feitas no Templo por esse explorador (`temple_recoveries`): 100, 200, 400… O descanso na Estalagem é gratuito e não conta para `N`.

3. **4ª Queda (`knockout_charges == 0`):**

   * Aplica `Permadead` em vez de virar fantasma ressuscitável em Ankh.

   * Cadáver e equipamento permanecem no mundo (saqueáveis ou perdidos no reset do andar).

   * O personagem vira registro histórico no `Chronicler` e o jogador cria um novo explorador na conta (mantendo o Bestiário/conhecimento da conta se desejado).

   * **Epitáfio (2026-12-24):** a última queda de um personagem de conta grava uma entidade `Epitaph` (conta, nome, nível, ciclos, quando, onde, e a criatura que matou), com um par `(epitáfio, FirstKill, espécie)` para cada espécie que ele abateu. Ela nunca muda e sobrevive ao personagem, cuja vaga o jogador pode liberar. Se quem matou foi uma pessoa, ou o animal de uma, o epitáfio não diz quem: isso é assunto da lei (RFC-0027). O `Chronicler` escreve um livro a partir dela.

   * **O que a conta sabe** é a união dos abates de todos os personagens dela, vivos ou com epitáfio (`EcsrWorld::species_known_to`); o novo explorador vê essas páginas no Bestiário desde o começo. A experiência não passa: ele ganha a do seu próprio primeiro abate, e a curva de drop conta só os abates dele. Um personagem apagado sem ter morrido leva o que sabia.

### 7. Reclassificação das 15 Frentes de `docs/design/basic-uo-parity.md`

> Emendada por [RFC-0061](0061-magic-traditions-professions-and-ability-layer.md) §3 a §6, aceita em 2026-12-30, ainda não feita: magia com recursos separados, as escolas da Torre e a Magia de Distorção.

> Emendada por [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §1 e §2, aceita em 2026-12-30, ainda não feita: equipamento em seis patamares e itens numerados.

Esta tabela substitui a ordem puramente OSI de `basic-uo-parity.md` pela ordem de valor do Vertical Slice D&S + UO:

| \# | Frente Original | Decisão | Papel no Vertical Slice | 
| ----- | ----- | ----- | ----- | 
| 1 | Combat feedback | **Manter (P0)** | Base tátil de combate e telegrafia de desmaio/morte. | 
| 2 | Regeneration & creature hits | **Manter (P0)** | Regeneração de HP/Stamina/SoulPower + HP/grau dos monstros. | 
| 3 | Skill and stat gains | **Adaptar (P0)** | Skills sobem por uso contínuo (maestria vertical); nível/vagas vêm de 1ª morte + Feitos. Adicionar `Essence Taming` e `Harvesting`. | 
| 4 | Weapons and armor | **Manter (P0)** | Patamares materiais (Aço → Lythinium → Irídio → Mithril) integrados a `MaterialProps`. | 
| 5 | Creatures and loot | **Adaptar (P0)** | 4 espécies do 1º andar (goblin, gnomo, ghoul, lobo-lâmina) + Deathfiend (grau 8) + fauna da ilha; drops de `MagicStone`, partes e `EssenceDrop` (curva de ressonância). | 
| 6 | Gold, bank and weight | **Adaptar (P0)** | Moeda passa a ser **Pedras** (`MagicStone` pesada na mochila → convertida na Casa de Câmbio) + cofres físicos (`iron_lockbox`) além do banco. | 
| 7 | Human NPCs and vendors | **Adaptar (P1)** | Casa de Câmbio, Oficial da Guilda, Ferreiro, Alquimista, Estalajadeiro e Sacerdote do Templo (cura de desmaio e remoção de essência). | 
| 8 | Targeting and using things | **Manter (P0)** | Necessário para ativas de essência, bandagens/reanimação de `Downed`, Pedra-Fragmento, coleta e portas/portais. | 
| 9 | Magic | **Substituir (P1)** | Cortar os 8 círculos OSI. Usar a mesma infraestrutura de cast/interrupção/efeitos (`0x70`/`0xC0`) para **Ativas de Essência**, **Magia de Espírito (Elfos)** e **Feitiços da Torre**. | 
| 10 | Doors, travel, light & weather | **Adaptar (P0)** | Priorizar **Portais Azul/Vermelho**, portas, luz local (`0x4E` = 10 tiles no labirinto) e corte do filtro cinza do Miasma. | 
| 11 | Notoriety and guards | **Adaptar (P1)** | Guardas e notoriedade ativos **apenas em Rafdonia**; dentro do Labirinto não há vigilância automática (denúncias dependem de provas físicas / Pedra-Fragmento / Gravador). | 
| 12 | States: poison & paralysis | **Manter (P1)** | Essencial para goblins (veneno), basiliscos (limiar de Corpo) e Golem de Pedra (paralisia). | 
| 13 | Mounts and taming | **Manter (P1)** | Central na ilha de Rafdonia, transporte de carga (*pack animals*), andares abertos (2º/5º) e contratos de Homens-Fera. | 
| 14 | Secure trade and parties | **Manter (P0)** | Crítico para divisão/leilão de essências, reanimação de `Downed` e expedições coordenadas. | 
| 15 | Gathering and crafting | **Manter (P1)** | Forja de patamares de metal, Alquimia (Água Mágica, antídotos de miasma, comida), Escribas (selos/livros) e cofres físicos. | 
| — | *Ressurreição em Ankh (RFC-0023 §6)* | **Cortar** | Substituída por `Downed` (3 cargas) + `Permadead` na 4ª queda. | 

### 8. Plano de Execução por Fases

* **Fase 0 — Higiene e Flecs Pleno (2 semanas):** fatiar `uo-world/src/lib.rs` e `uo-ecsr/src/world.rs`; introduzir `CachedQueries`, observers do `SpatialGrid` e `PendingCommands` em `world.progress()`; validar sem regressão via `cargo xtask perf`.

* **Fase 1 — Vertical Slice Jogável "Rafdonia + 1º Andar" (3–4 semanas):** ilha de Rafdonia (`2400×2400`, núcleo murado de \~`1200×1200`) com borda cinza de miasma; ciclo de 2 portais (Azul `x..x+10`, Vermelho `x+50..x+60`, expulsão `x+120`); 4 espécies + Deathfiend; `FirstKill` + `EssenceDrop` + `AbsorbedEssence`; `Downed` (3 cargas) + `Permadead`; skills contínuas + Casa de Câmbio + Ferreiro/Estalagem.

* **Fase 2 — Ecologia UO, Fendas e Forense (3–4 semanas):** Taming, montarias e crafting de patamares; 1ª Fenda instanciada (Cidadela Sangrenta por oferenda no monumento) com Essência de Guardião; Pedra-Fragmento de Registro lendo o op-log; imposto anual (30 dias reais) via `Owes` + `ClaimRecord`.

* **Fase 3 — `uo-mind` Assíncrono e UI Rica (contínuo):** extrair `run_minds` para o worker Tokio `uo-mind`; entregar 3 telas em `ui_tree` (`RFC-0010`): Folha de Essências/Subatributos, Cronômetro dos Portais/Leilão de Party e Crônicas/Bestiário.

### 9. Imposto Anual de Residência

> Emendada por [RFC-0060](0060-six-races-and-divergent-growth-systems.md) §1, aceita em 2026-12-30, ainda não feita: o imposto lê a raça.

> Emendada por [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §1 e §2, aceita em 2026-12-30, ainda não feita: o 14º distrito, Pedras Mágicas por grau, e imposto por raça e grau.

O imposto é uma pressão leve, não um foco do jogo:

* **Quem e quando:** cada explorador vivo deve `AssessAnnualTax` uma vez por ano in-game (30 dias reais), pago na Casa de Câmbio ou a um coletor da Coroa (`PayTax`). O ano só conta enquanto o explorador entra em ciclos: conta parada não acumula imposto.
* **Valor:** taxa fixa equivalente a \~2–3 expedições bem-sucedidas no 1º andar, sem alíquota sobre patrimônio. A mente `Slow` da Coroa pode ajustá-la dentro de ±30% conforme finanças e humor da cidade.
* **Prazo de graça:** 1 mês in-game (2,5 dias reais) após o vencimento.
* **Inadimplência gradual:** (1) a dívida vira `(Explorer, Owes, Coroa)` com contrato físico; (2) serviços da cidade (Templo, câmbio) ficam mais caros; (3) após 1 ano in-game em atraso, guardas cobram do banco via `ClaimRecord`. Nunca há perda de cargas nem de personagem.
  > Emendada por [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §2 (decisão do dono, 2026-12-30), ainda não feita: quem reincide ou foge da dívida pode ser executado, e aí o personagem se perde.

## Invariants

1. **Uma instância, dois portais:** os portais Azul (`x..x+10m`) e Vermelho (`x+50m..x+60m`) jamais criam instâncias separadas do 1º andar; ambos projetam para a mesma faceta e obedecem ao mesmo `floor1_expulsion_tick` (`x+120m`).

2. **Nenhuma mutação fora do Op-Log:** sistemas Flecs em `world.progress()` apenas leem estado e enfileiram `GameCommand`s em `PendingCommands`; observers nunca mutam estado de jogo.

3. **Combate nunca espera IA:** a Camada 0 (combate e reflexos em 20 Hz) jamais aguarda resposta de `uo-mind`; comandos assíncronos obsoletos são rejeitados via `based_on_tick`.

4. **Permadeath determinístico:** a contagem de `knockout_charges`, a entrada em `Downed` e a transição para `Permadead` são fatos logados e reproduzíveis em `--replay-from 0`.

5. **Isolamento epistêmico do Labirinto:** infrações dentro de facetas de labirinto não disparam notoriedade global em Rafdonia sem prova física (`ClaimRecord`, testemunha ou transcrição de `FragmentStone`). Um crime cometido em Rafdonia conta mesmo que a vítima morra no Labirinto, mas só sabe dele quem o viu (decisão do dono de 2026-12-24; RFC-0038 §8). A prova física também não muda a cor de ninguém: a lei passa a acusar quem ela aponta, e os guardas podem ser chamados.