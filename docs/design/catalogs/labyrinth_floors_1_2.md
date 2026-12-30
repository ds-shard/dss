<!-- Gerado por `cargo xtask tables` a partir de data/labyrinth/floors_1_2.toml. Não edite à mão. -->

# Labirinto: 1º e 2º andar

Tabelas geradas de [`data/labyrinth/floors_1_2.toml`](../../../data/labyrinth/floors_1_2.toml), o dono destes números. Para mudar um valor, edite lá e rode `cargo xtask tables`.

O cabeçalho do arquivo diz o que já está em jogo e o que é só catálogo; as regras estão na [RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md). Na coluna "Situação", **provisório** é o que ainda pode mudar, e "decidido" lista os campos que não mudam mais.

## Pedra Mágica

| Item | Tipo | Grau | Peso | Arte | Situação |
| --- | --- | --- | --- | --- | --- |
| **pedra mágica**<br>magic stone | `MagicStone` | 9 | 0 | `0x0F10` | provisório |

## 1º andar

### Criaturas

| Criatura | Chave | Onde | Quantas | Vida | For / Des / Int | Dano | Skills | Índole | Essência | Saque | Arte | Situação | Outros campos |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **goblin**<br>a goblin | `goblin` | andar, ninho `goblin_pack` | 80 | 40 | 40 / 30 / 15 | 3 a 7 | táticas 50<br>luta corporal 50 | agressiva | essência verde do goblin | pedra mágica: 1 a 3<br>`IronOre`: 1 a 2 (10%)<br>orelha de goblin (25%) | `0x0011` | provisório | leads\_to = "forest" |
| **gnomo**<br>a gnome | `gnome` | andar, ninho `gnome_conclave` | 60 | 25 | 20 / 40 / 30 | 2 a 5 | táticas 35<br>luta corporal 35 | calma | essência amarela do gnomo | pedra mágica: 1 a 2<br>`IronOre`: 1 a 2 (10%)<br>barba de gnomo (25%) | `0x0033` | provisório | leads\_to = "desert" |
| **ghoul**<br>a ghoul | `ghoul` | andar, ninho `ghoul_brood` | 48 | 60 | 55 / 25 / 10 | 5 a 10 | táticas 55<br>luta corporal 55 | agressiva | essência preta do ghoul | pedra mágica: 2 a 4<br>`IronOre`: 1 a 2 (10%)<br>osso de ghoul (25%) | `0x0099` | provisório | leads\_to = "dead"; role = "echo" |
| **lobo-lâmina**<br>a blade wolf | `blade_wolf` | andar, ninho `bladewolf_pack` | 40 | 70 | 60 / 70 / 20 | 6 a 12 | táticas 60<br>luta corporal 70 | agressiva | essência branca do lobo-lâmina | pedra mágica: 3 a 5<br>`IronOre`: 1 a 2 (10%)<br>presa de lobo-lâmina (25%) | `0x00E1` | provisório | leads\_to = "beasts" |
| **o Deathfiend (guardião do 1º andar)**<br>the Deathfiend | `deathfiend` | andar | 1 | 400 | 150 / 80 / 80 | 15 a 25 | táticas 90<br>luta corporal 90 | agressiva | essência vermelha do Deathfiend | pedra mágica: 40 a 60<br>`LythiniumOre`: 2 a 4<br>chifre do Deathfiend | `0x0009` | provisório |  |
| **cavaleiro de sangue**<br>a blood knight | `blood_knight` | Cidadela Sangrenta, até 6 tiles do meio | 6 | 80 | 60 / 50 / 20 | 6 a 12 | táticas 70<br>luta corporal 70 | agressiva |  |  | `0x0039`, cor `0x0021` | provisório; decidido: quantas, vida |  |
| **o Castelão Sangrento (guardião da Cidadela)**<br>the Bloody Castellan | `bloody_castellan` | Cidadela Sangrenta, até 6 tiles do meio | 1 | 600 | 200 / 90 / 90 | 18 a 30 | táticas 95<br>luta corporal 95 | agressiva | Essência de Guardião do Castelão Sangrento | `MithrilOre`: 2 a 4 | `0x0018`, cor `0x0021` | provisório; decidido: quantas, vida, essência, saque | role = "rift\_guardian" |

### Essências

| Essência | Id | De quem | Cor | Grau | Guardião | Custo de alma | Poder passivo | Poderes ativos | Tamanho do corpo | Arte | Situação |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **essência verde do goblin** | `Essence_Goblin_Green` | goblin | verde | 9 |  | 3 | 1 | 1 | -10% |  | provisório |
| **essência amarela do gnomo** | `Essence_Gnome_Yellow` | gnomo | amarela | 9 |  | 2 | 2 | 2 | -30% |  | provisório |
| **essência preta do ghoul** | `Essence_Ghoul_Black` | ghoul | preta | 9 |  | 5 | 3 | 3 |  |  | provisório |
| **essência branca do lobo-lâmina** | `Essence_BladeWolf_White` | lobo-lâmina | branca | 9 |  | 6 | 4 | 4 |  |  | provisório |
| **essência vermelha do Deathfiend** | `Essence_Deathfiend_Red` | o Deathfiend (guardião do 1º andar) | vermelha | 8 | sim | 12 | 5 | 5 | +15% |  | provisório |
| **Essência de Guardião do Castelão Sangrento** | `Essence_Castellan_Red` | o Castelão Sangrento (guardião da Cidadela) | vermelha | 7 | sim | 20 | 0 | 6 | +25% | cor `0x0021` | provisório; decidido: grau |

### Itens

| Item | Tipo | Cai de | Peso | Arte | Situação |
| --- | --- | --- | --- | --- | --- |
| **orelha de goblin**<br>goblin ear | `GoblinEar` | goblin | 1 | `0x0F87`, cor `0x0044` | provisório |
| **barba de gnomo**<br>gnome beard | `GnomeBeard` | gnomo | 1 | `0x0DF8`, cor `0x0035` | provisório |
| **osso de ghoul**<br>ghoul bone | `GhoulBone` | ghoul | 1 | `0x0F7E`, cor `0x0455` | provisório |
| **presa de lobo-lâmina**<br>blade wolf fang | `BladeWolfFang` | lobo-lâmina | 1 | `0x0F80`, cor `0x0481` | provisório |
| **chifre do Deathfiend**<br>Deathfiend horn | `DeathfiendHorn` | o Deathfiend (guardião do 1º andar) | 2 | `0x0F80`, cor `0x0026` | provisório |

### Artefatos

| Artefato | Tipo | Cai de | Chance | Efeito | Peso | Arte | Situação |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **Coroa do Deathfiend**<br>the Deathfiend's crown | `Artifact_DeathfiendCrown` | o Deathfiend (guardião do 1º andar) | 2% | Enquanto vestida, +1 vaga de essência além das do nível. | 3 | `0x1F0B`, cor `0x0026` | provisório |
| **Lanterna de Cristal**<br>crystal lantern | `Artifact_CrystalLantern` | ghoul | 0,1% | Na mão, ilumina 10 tiles em volta e segura o filtro cinza do miasma. | 2 | `0x0A15`, cor `0x0480` | provisório |
| **Selo de Sangue do Castelão**<br>the Castellan's bloodseal | `Artifact_CastellanBloodseal` | o Castelão Sangrento (guardião da Cidadela) | 5% | Enquanto no dedo, cada golpe que acerta devolve 5% do dano em vida. | 1 | `0x108A`, cor `0x0021` | provisório |

## 2º andar

### Criaturas

| Criatura | Chave | Onde | Quantas | Vida | For / Des / Int | Dano | Skills | Índole | Veneno | Essência | Saque | Arte | Situação |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **goblin espadachim**<br>a goblin swordsman | `goblin_swordsman` | andar, ninho `goblin_swordsmen` | 36 | 90 | 90 / 80 / 30 | 6 a 14 | táticas 70<br>luta corporal 70 | agressiva | comum | essência verde do goblin espadachim | pedra mágica: 3 a 6<br>orelha de goblin espadachim (25%) | `0x0007` | provisório |
| **hobgoblin**<br>a hobgoblin | `hobgoblin` | andar, ninho `hobgoblins` | 21 | 140 | 160 / 45 / 30 | 9 a 16 | táticas 80<br>luta corporal 75 | agressiva |  | essência vermelha do hobgoblin | pedra mágica: 6 a 10<br>couro de hobgoblin (25%) | `0x008A` | provisório |
| **lobo-lâmina gigante**<br>a dire blade wolf | `dire_blade_wolf` | andar, ninho `dire_bladewolves` | 36 | 100 | 100 / 70 / 30 | 7 a 13 | táticas 65<br>luta corporal 75 | agressiva |  | essência branca do lobo-lâmina gigante | pedra mágica: 4 a 7<br>presa de lobo-lâmina gigante (25%) | `0x0017` | provisório |
| **tigre-dentes-de-sabre**<br>a sabertooth tiger | `sabertooth_tiger` | andar, ninho `sabertooths` | 21 | 160 | 140 / 60 / 30 | 10 a 18 | táticas 75<br>luta corporal 80 | agressiva |  | essência amarela do tigre-dentes-de-sabre | pedra mágica: 7 a 12<br>dente-de-sabre (25%) | `0x00D6`, cor `0x0035` | provisório |
| **esqueleto guerreiro**<br>a skeleton warrior | `skeleton_warrior` | andar, ninho `skeleton_warriors` | 42 | 80 | 70 / 60 / 20 | 6 a 13 | táticas 65<br>luta corporal 65 | agressiva |  | essência branca do esqueleto guerreiro | pedra mágica: 3 a 6<br>crânio de esqueleto guerreiro (25%) | `0x0038` | provisório |
| **ghoul ancião**<br>an elder ghoul | `elder_ghoul` | andar, ninho `elder_ghouls` | 21 | 110 | 100 / 45 / 15 | 8 a 15 | táticas 70<br>luta corporal 70 | agressiva |  | essência preta do ghoul ancião | pedra mágica: 5 a 8<br>garra de ghoul ancião (25%) | `0x0099`, cor `0x0455` | provisório |
| **kobold**<br>a kobold | `kobold` | andar, ninho `kobolds` | 36 | 70 | 60 / 90 / 40 | 5 a 11 | táticas 60<br>luta corporal 65 | agressiva |  | essência verde do kobold | pedra mágica: 3 a 5<br>orelha de kobold (25%) | `0x002A` | provisório |
| **golem de pedra**<br>a stone golem | `stone_golem` | andar, ninho `stone_golems` | 15 | 200 | 180 / 35 / 10 | 12 a 20 | táticas 80<br>luta corporal 80 | agressiva |  | essência azul do golem de pedra | pedra mágica: 8 a 14<br>núcleo de golem de pedra (25%) | `0x000E` | provisório |
| **o Dullahan (guardião do 2º andar)**<br>the Dullahan | `dullahan` | andar, ninho `dullahan` | 1 | 900 | 250 / 90 / 60 | 20 a 34 | táticas 100<br>luta corporal 100 | agressiva |  | essência preta do Dullahan | pedra mágica: 120 a 180<br>lasca da armadura do Dullahan | `0x001F`, cor `0x0455` | provisório |

### Essências

| Essência | Id | De quem | Cor | Grau | Guardião | Custo de alma | Poder passivo | Poderes ativos | Tamanho do corpo | Situação |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **essência verde do goblin espadachim** | `Essence_GoblinSwordsman_Green` | goblin espadachim | verde | 8 |  | 6 | 7 | 7 | -10% | provisório |
| **essência vermelha do hobgoblin** | `Essence_Hobgoblin_Red` | hobgoblin | vermelha | 8 |  | 8 | 8 | 8 | +15% | provisório |
| **essência branca do lobo-lâmina gigante** | `Essence_DireBladeWolf_White` | lobo-lâmina gigante | branca | 8 |  | 7 | 9 | 9 | +10% | provisório |
| **essência amarela do tigre-dentes-de-sabre** | `Essence_Sabertooth_Yellow` | tigre-dentes-de-sabre | amarela | 8 |  | 9 | 10 | 10 | +10% | provisório |
| **essência branca do esqueleto guerreiro** | `Essence_SkeletonWarrior_White` | esqueleto guerreiro | branca | 8 |  | 5 | 11 | 11 |  | provisório |
| **essência preta do ghoul ancião** | `Essence_ElderGhoul_Black` | ghoul ancião | preta | 8 |  | 8 | 12 | 12 |  | provisório |
| **essência verde do kobold** | `Essence_Kobold_Green` | kobold | verde | 8 |  | 5 | 13 | 13 | -15% | provisório |
| **essência azul do golem de pedra** | `Essence_StoneGolem_Blue` | golem de pedra | azul | 8 |  | 9 | 14 | 14 | +40% | provisório |
| **essência preta do Dullahan** | `Essence_Dullahan_Black` | o Dullahan (guardião do 2º andar) | preta | 7 | sim | 18 | 15 | 15 | +20% | provisório |

### Itens

| Item | Tipo | Cai de | Peso | Arte | Situação |
| --- | --- | --- | --- | --- | --- |
| **orelha de goblin espadachim**<br>goblin swordsman ear | `SwordsmanEar` | goblin espadachim | 1 | `0x0F87`, cor `0x0058` | provisório |
| **couro de hobgoblin**<br>hobgoblin hide | `HobgoblinHide` | hobgoblin | 3 | `0x1079`, cor `0x0026` | provisório |
| **presa de lobo-lâmina gigante**<br>dire blade wolf fang | `DireWolfFang` | lobo-lâmina gigante | 2 | `0x0F80`, cor `0x0480` | provisório |
| **dente-de-sabre**<br>sabertooth fang | `SabertoothFang` | tigre-dentes-de-sabre | 2 | `0x0F80`, cor `0x0035` | provisório |
| **crânio de esqueleto guerreiro**<br>skeleton warrior's skull | `WarriorSkull` | esqueleto guerreiro | 1 | `0x1AE0` | provisório |
| **garra de ghoul ancião**<br>elder ghoul claw | `ElderGhoulClaw` | ghoul ancião | 1 | `0x0F80`, cor `0x0455` | provisório |
| **orelha de kobold**<br>kobold ear | `KoboldEar` | kobold | 1 | `0x0F87`, cor `0x0035` | provisório |
| **núcleo de golem de pedra**<br>stone golem core | `GolemCore` | golem de pedra | 4 | `0x0F8B`, cor `0x0481` | provisório |
| **lasca da armadura do Dullahan**<br>shard of the Dullahan's armor | `DullahanPlate` | o Dullahan (guardião do 2º andar) | 3 | `0x0F8A`, cor `0x0455` | provisório |

### Artefatos

| Artefato | Tipo | Cai de | Chance | Efeito | Peso | Arte | Situação |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **Elmo Perdido do Dullahan**<br>the Dullahan's lost helm | `Artifact_DullahanHelm` | o Dullahan (guardião do 2º andar) | 3% | Enquanto na cabeça, +10 de alma máxima. | 5 | `0x1412`, cor `0x0455` | provisório |
