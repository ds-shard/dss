# RFC-0060: As Seis Raças de Rafdonia e Seus Sistemas Próprios de Fortalecimento (pt-BR)

- **Status:** Accepted (2026-12-30; suggested 2026-12-26)
- **Amends:** [RFC-0013](0013-character-creation.md) §2, [RFC-0023](0023-combat-and-death.md) §3 e §9, [RFC-0026](0026-people-and-vendors.md) §1, [RFC-0032](0032-taming-pets-and-mounts.md) §1 e §4, [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §9, [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §1, [RFC-0051](0051-threat-and-how-creatures-fight.md) §1
- **Owner:** `uo-types` (enum/IDs de raça), `uo-ecsr` (`Race`, `SpiritEngraving`, `SpiritBeastContract`, `SpiritBlooming`, `DragonBlessing`, `AuraState`), `uo-world` (criação, rituais, combate/bônus raciais), `uo-db` (`CommandKind`s)
- **Depends on:** [RFC-0057](0057-dungeon-and-stone-canon-roadmap.md), [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md), [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md), [RFC-0032](0032-taming-pets-and-mounts.md), [RFC-0055](0055-world-data-out-of-the-binary.md)
- **Fonte de referência:** `Deokhu - Surviving the Game as a Barbarian Archive (EN).epub` (`13-world.xhtml` *Races* & *Racial Ability Systems*, `12-achievements.xhtml` *inscription* & *blessing*) e [dungeon-and-stone-compendium.md](../design/dungeon-and-stone-compendium.md)

## Contexto

A [RFC-0013](0013-character-creation.md) §2 ainda herda as três raças do cliente Ultima Online (`human`, `elf`, `gargoyle`), enquanto a [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §1 dá a elas escalas corporais provisórias (`100`, `95`, `120`).

No arquivo Deokhu, cada raça é uma **identidade sistêmica assimétrica**, com um eixo próprio de progressão paralelo às Essências — além de regras sociais, econômicas e corporais distintas. Por decisão do dono (2026-12-26), a doma e as montarias comuns da [RFC-0032](0032-taming-pets-and-mounts.md) são **preservadas**, claramente separadas do Contrato de Fera Espiritual dos Homens-Fera.

## Proposta

### 1. As Seis Raças (+ Nativos de B1 como NPCs)

Definidas declarativamente em `data/races.toml` (sem árvores de herança; cada raça é um tag/componente + prefab `IsA` em `uo-ecsr`):

| Raça | Jogável na Criação | `BodyScale` (`RFC-0041`) | Eixo Próprio | Traços, Restrições e Impostos (`Deokhu`) |
| :--- | :--- | ---: | :--- | :--- |
| **Humano** (*Human*) | Sim | `100%` | **Aura** (Cavaleiro Lv5+) | Menor imposto base; maior reputação racial; pode ser mago, sacerdote ou cavaleiro; +20 anos de redução fiscal por filho; classe oculta Sacerdote de Karui (5º andar+). |
| **Bárbaro** (*Barbarian*) | Sim | `145%` (~3 m, *Giant*!) | **Marcas Espirituais** (*Spirit Engraving*) | Maior HP base, esqueleto robusto, mente forte, usa armadura de adamantium; **sem talento mágico e não nada**; proibido de trabalho comum na cidade; Rito de Maioridade e Herança de Alma; grito *Behel-la!*. |
| **Anão** (*Dwarf*) | Sim | `75%` (*Small*) | **Bênção dos Equipamentos** (*Blessing of Armament*) | Eficiência **`1,5×`** em Itens Numerados ([RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md)); especialização em forja/alquimia; desconto fiscal para ferreiros. |
| **Homem-Fera** (*Beastkin*) | Sim | `100%` | **Contrato de Fera Espiritual** (*Spirit Beast*) | 7 tribos (ex.: Gato Vermelho, Urso Negro, Coelho Branco); agilidade e faro elevados; empréstimo fiscal sem juros (até 2 anos). |
| **Fada / Elfo** (*Fairy / Elf*) | Sim | `90%` (*Small/Medium*) | **Magia de Espírito e Floração** (*Spirit Blooming*) | Sentidos aguçados, detecção de armadilhas, passo silencioso; afinidade com cura/natureza; tradição de sobreviver sozinho à 1ª ida; empréstimo fiscal sem juros (até 3 anos). |
| **Draconiano** (*Dragonkin*) | Não no jogo original *(configurável / NPC)* | `120%` (*Large*) | **Língua Dracônica** + **`Arc`** + **Bênçãos** | Longevidade, atributos base altos, passivo `[Medo de Dragão]`, **única raça que trabalha o metal `Arc`**; tratado como nobreza, isento de imposto; vulnerável a canela. |
| **Nativos do B1** | Não (NPC) | `145%` (~3 m) | Metalurgia/exército próprios | Pele azul; chamam a si mesmos de "humanos"; vila na Ilha dos Monstros do Subsolo B1 ([RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)). |

> **Nota sobre `BodyScale` de Bárbaros:** no Deokhu, bárbaros têm ~3 m de altura (`~145%`, categoria `Giant` na [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md)). Isso implica que bárbaros não passam por `NarrowPassage` (1–2 tiles) por padrão — uma consequência tática muito forte que precisa ser validada em testes dos túneis de `floor1_crystal_cavern.toml` (ou calibrada para `130%` `Large` na criação, subindo a `Giant` com essências/gigantificação).

### 2. Humano — Aura (`AuraState`)

- Exclusiva de humanos com talento raro (~1% no cânone; no MMO, desbloqueável a partir de **Lv5 Cavaleiro** ou via perícia/feito difícil em [RFC-0061](0061-magic-traditions-professions-and-ability-layer.md)).
- Sempre manifestada em forma de lâmina (cor própria por usuário).
- **Efeito mecânico:** ignora **`90%` da armadura** e **`90%` da resistência mágica** do alvo (aplicado no cálculo de dano/resistência de [RFC-0023](0023-combat-and-death.md) §3/§9 e consumindo recurso `Aura`).
- **Sacerdote de Karui** (classe oculta humana): requer sacrifícios vivos regulares; destravada a partir do 5º andar.

### 3. Bárbaro — Marcas Espirituais (*Spirit Engraving*)

- Aplicadas por um Xamã Bárbaro no Santuário ([RFC-0064](0064-raphdonia-districts-economy-and-polities.md)); **8 estágios** (9º+ impossível com a técnica atual dos xamãs).
- Cada estágio cobra **Pedras Mágicas crescentes + materiais** (do 6º em diante exige subprodutos de monstros Grau 5 e 4 colhidos pelo próprio bárbaro).
- **Ramificações irreversíveis:** nos estágios **3** e **6**, o jogador escolhe **1 de 3 caminhos** (fechando os demais permanentemente). Exemplo canônico (*Immortal's Engraving*, de `12-achievements.xhtml`):
  - Estágio 1: `Physical +40`.
  - Estágio 2: `Mental +30, Supernatural +60`.
  - Estágio 3 (*Alma Selvagem / Soul of the Wild*): `Physical +56, Supernatural +80`, concede `[Wild Burst]` (que também triplica `Threat`, [RFC-0051](0051-threat-and-how-creatures-fight.md)).
  - Estágio 4: `Mind +40, Supernatural +40`.
  - Estágio 5: `Mind +80`.
  - Estágio 6 (*Alma das Armas / Soul of Armament*): `Supernatural +240`, `[Wild Burst]` vira passiva, concede `[Unity]` (equipamento escala com atributos e não quebra durante gigantificação).
  - Estágio 7: `Supernatural +300` (ou `Physical +120` conforme checkpoint/fonte — valor único fixado em `data/races.toml`), cria o subatributo especial **`Restoration`** (impulsiona cura/regeneração).
  - Estágio 8: `[Wild Burst]` fere mortos-vivos; adiciona `[Weapon Devotion]` (escala com dias equipado, máximo em 1.000 dias).
- **Rito de Maioridade e Herança de Alma:** o rito marca a entrada no Labirinto; a Herança de Alma conecta-se diretamente à [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §4.

### 4. Anão — Bênção dos Equipamentos (*Blessing of Armament*)

- Passiva racial: todo **Item Numerado** equipado/usado por um anão rende **`1,5×`** em seus efeitos numéricos escaláveis ([RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md)).
- Conhecimento tradicional de pistas sobre Itens Numerados e bônus natural em forja/alquimia + desconto tributário.

### 5. Homem-Fera — Contrato de Fera Espiritual (*Spirit Beast*)

- **Separação explícita da [RFC-0032](0032-taming-pets-and-mounts.md):**
  - Doma comum (qualquer raça): usa a relação `(Animal, ControlledBy, Dono)` para montarias, cavalos/lhamas de carga e pets mundanos.
  - Contrato de Fera Espiritual (exclusivo de Homens-Fera): usa a relação dedicada `(Beastkin, SpiritBeastContract { mode, stage, growth_xp }, SpiritBeastPrefab)`.
- Requer sensibilidade a mana elevada; nem todo Homem-Fera é escolhido.
- **Três modos de contrato:** `Summon` (luta ao lado), `Empowerment` (eleva o físico e concede afinidade elemental permanente) e `Ability` (bênçãos/habilidades da fera).
- **Evolução:** alimentada por **Sangue de Fera** (*Beast's Blood*) e recompensas raras, destravando estágios de **Autoridade** (ex.: Skadia → 1º *Blessing of the Glacier*, 2º *Absolute Zero*, 3º *Soul of the Glacier*).

### 6. Fada / Elfo — Magia de Espírito e Floração (*Spirit Blooming*)

- Contratos com os **4 grandes espíritos elementais** (Fogo, Água, Vento, Terra) + raros **Luz** e **Trevas**.
- Cada espírito pode atingir o estágio autônomo (**Floração**). Florescer os 4 ativa uma capacidade especial de fim de jogo (ex.: síntese multi-elemental de flechas/feitiços).
- Contratos raríssimos com **Reis Espíritos** conferem afinidades e títulos próprios.

### 7. Draconiano — Língua Dracônica, `Arc` e Bênçãos de Dragão

- **Língua Dracônica (*Dragon Language*):** habilidade racial independente de Essências (ex.: *Silence of the Soul*, que queima `SoulPower`/MP em área gerando *Soul Exhaustion*).
- **Exclusividade metalúrgica:** única raça capaz de trabalhar o metal `Arc` (Patamar 6, produzido uma vez por ano em ritual, [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md)).
- **Bênçãos de Dragão (*Dragon's Blessing*):** outras raças podem recebê-las via afinidade e missão oculta (`DragonBlessing` component, visível em `12-achievements.xhtml`):
  - *Dragão da Terra:* `+20%` (sobe a **`+30%`** com peça oculta de Gnome Tree) em todos os atributos adicionais + estágio 2 concede `[Dragon Fear]`.
  - *Dragão do Mar:* `+100` de poder espiritual.
  - *Dragão do Vulcão:* `+30%` em todas as habilidades.

### 8. Modelo ECSR e Comandos Op-Log

- **Componentes/Relações:** `Race(RaceId)`, `KinTribe(TribeId)` (para Homens-Fera), `SpiritEngraving { stage: u8, path_s3: u8, path_s6: u8, days_equipped_map }`, `SpiritBeastContract`, `SpiritBlooming`, `DragonBlessing`, `AuraState`.
- **Comandos op-log:** `AdvanceSpiritEngraving { mobile, target_stage, branch_choice }`, `ContractSpiritBeast`, `FeedSpiritBeast`, `BloomSpirit`, `GrantDragonBlessing`, `ToggleAura`.

## Impacto em RFCs Existentes

- **[RFC-0013](0013-character-creation.md) §2:** substitui o mapeamento de 3 raças UO pelas 5 raças jogáveis D&S (mais Draconiano configurável), com aparências e trajes iniciais no `dss-client`.
- **[RFC-0023](0023-combat-and-death.md) §3 e §9:** suporta penetração de `90%` da Aura sobre armadura e resistência mágica.
- **[RFC-0026](0026-people-and-vendors.md) §1:** adiciona papel `shaman` (Santuário Bárbaro) e instrutores/anciãos raciais.
- **[RFC-0032](0032-taming-pets-and-mounts.md) §1 e §4:** documenta que `ControlledBy` permanece para fauna comum, separado de `SpiritBeastContract`.
- **[RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §9:** regras fiscais passam a ler os modificadores de `data/races.toml` ([RFC-0064](0064-raphdonia-districts-economy-and-polities.md)).
- **[RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §1:** atualiza `appearance::racial_size` para as 6 raças D&S.
- **[RFC-0051](0051-threat-and-how-creatures-fight.md) §1:** integra bônus de `Threat` vindos de `SpiritEngraving` (estágio 3 e `[Wild Burst]`).

## Invariantes

1. **Uma raça por personagem** via componente `Race`, sem herança de classe OOP.
2. **Doma comum ≠ Fera Espiritual:** `ControlledBy` ([RFC-0032](0032-taming-pets-and-mounts.md)) e `SpiritBeastContract` são relações distintas; uma fera espiritual nunca ocupa vagas de estábulo comum.
3. **Escolhas irreversíveis de Marca Espiritual:** `path_s3` e `path_s6` só mudam de `None` para `Some(branch)` uma única vez no op-log.
4. **Exclusividade de `Arc`:** receitas de `Arc` recusam atores sem `Race::Dragonkin`.

## Alternativas Rejeitadas

- **Reutilizar `gargoyle` para Bárbaros ou Draconianos no modelo lógico:** acoplaria lore e regras ao enum de 3 raças da EA em vez de usar um `RaceId` próprio (o corpo visual no `dss-client` é apenas projeção, [RFC-0004](0004-client-gameplay-wire-couplings.md)).
- **Permitir qualquer raça contratar Fera Espiritual ou usar Marcas Espirituais:** apaga a assimetria que força o jogo em grupo no Deokhu.
- **Fundir Feras Espirituais na doma comum da [RFC-0032](0032-taming-pets-and-mounts.md):** misturaria cavalos de carga e estábulo com contratos espirituais únicos e estágios de Autoridade.

## Questões em Aberto

> Aceita em 2026-12-30 com estas escolhas ainda abertas. Quem for implementar pergunta ao dono antes, e a resposta entra aqui.

- **Altura dos Bárbaros:** começar em `130%` (`Large`, passa em `NarrowPassage`) ou `145%` (`Giant`, travado em passagens de 1–2 tiles desde o dia 1)?
- **Draconianos:** mantê-los exclusivos de NPCs/nobreza (como no jogo original *Dungeon and Stone*) ou liberá-los por conquista de conta?
- **Aura humana:** taxa fixa por mérito/Lv5 ou probabilidade de despertar para preservar a raridade sem frustrar jogadores?
