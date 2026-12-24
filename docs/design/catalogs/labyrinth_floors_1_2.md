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

| Criatura | Onde | Quantas | Vida | For / Des / Int | Dano | Skills | Índole | Essência | Saque | Arte | Situação |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **goblin**<br>a goblin | andar, ninho `goblin_pack` | 80 | 40 | 40 / 30 / 15 | 3 a 7 | táticas 50<br>luta corporal 50 | agressiva | essência verde do goblin | pedra mágica: 1 a 3<br>`SteelOre`: 1 a 2 (10%)<br>orelha de goblin (25%) | `0x0011` | provisório |
| **gnomo**<br>a gnome | andar, ninho `gnome_conclave` | 60 | 25 | 20 / 40 / 30 | 2 a 5 | táticas 35<br>luta corporal 35 | calma | essência amarela do gnomo | pedra mágica: 1 a 2<br>`SteelOre`: 1 a 2 (10%)<br>barba de gnomo (25%) | `0x0033` | provisório |
| **ghoul**<br>a ghoul | andar, ninho `ghoul_brood` | 48 | 60 | 55 / 25 / 10 | 5 a 10 | táticas 55<br>luta corporal 55 | agressiva | essência preta do ghoul | pedra mágica: 2 a 4<br>`SteelOre`: 1 a 2 (10%)<br>osso de ghoul (25%) | `0x0099` | provisório |
| **lobo-lâmina**<br>a blade wolf | andar, ninho `bladewolf_pack` | 40 | 70 | 60 / 70 / 20 | 6 a 12 | táticas 60<br>luta corporal 70 | agressiva | essência branca do lobo-lâmina | pedra mágica: 3 a 5<br>`SteelOre`: 1 a 2 (10%)<br>presa de lobo-lâmina (25%) | `0x00E1` | provisório |
| **o Deathfiend (guardião do 1º andar)**<br>the Deathfiend | andar | 1 | 400 | 150 / 80 / 80 | 15 a 25 | táticas 90<br>luta corporal 90 | agressiva | essência vermelha do Deathfiend | pedra mágica: 40 a 60<br>`LythiniumOre`: 2 a 4<br>chifre do Deathfiend | `0x0009` | provisório |
| **cavaleiro de sangue**<br>a blood knight | Cidadela Sangrenta, até 6 tiles do meio | 6 | 80 | 60 / 50 / 20 | 6 a 12 | táticas 70<br>luta corporal 70 | agressiva |  |  | `0x0039`, cor `0x0021` | provisório; decidido: quantas, vida |
| **o Castelão Sangrento (guardião da Cidadela)**<br>the Bloody Castellan | Cidadela Sangrenta, até 6 tiles do meio | 1 | 600 | 200 / 90 / 90 | 18 a 30 | táticas 95<br>luta corporal 95 | agressiva | Essência de Guardião do Castelão Sangrento | `MithrilOre`: 2 a 4 | `0x0018`, cor `0x0021` | provisório; decidido: quantas, vida, essência, saque |

### Essências

| Essência | Id | De quem | Cor | Grau | Guardião | Custo de alma | Poder passivo | Poderes ativos | Arte | Situação |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **essência verde do goblin** | `Essence_Goblin_Green` | goblin | verde | 9 |  | 3 | 1 | 1 |  | provisório |
| **essência amarela do gnomo** | `Essence_Gnome_Yellow` | gnomo | amarela | 9 |  | 2 | 2 | 2 |  | provisório |
| **essência preta do ghoul** | `Essence_Ghoul_Black` | ghoul | preta | 9 |  | 5 | 3 | 3 |  | provisório |
| **essência branca do lobo-lâmina** | `Essence_BladeWolf_White` | lobo-lâmina | branca | 9 |  | 6 | 4 | 4 |  | provisório |
| **essência vermelha do Deathfiend** | `Essence_Deathfiend_Red` | o Deathfiend (guardião do 1º andar) | vermelha | 8 | sim | 12 | 5 | 5 |  | provisório |
| **Essência de Guardião do Castelão Sangrento** | `Essence_Castellan_Red` | o Castelão Sangrento (guardião da Cidadela) | vermelha | 7 | sim | 20 | 0 | 6 | cor `0x0021` | provisório; decidido: grau |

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

| Criatura | Onde | Quantas | Vida | For / Des / Int | Dano | Índole | Veneno | Essência | Saque | Arte | Situação |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **aranha gigante**<br>a giant spider | andar | 6 | 90 | 90 / 80 / 30 | 6 a 14 | agressiva | comum | essência verde da aranha gigante | pedra mágica: 3 a 6<br>glândula de veneno de aranha (25%) | `0x001C` | provisório |
| **harpia**<br>a harpy | andar | 6 | 70 | 60 / 90 / 40 | 5 a 11 | agressiva |  | essência amarela da harpia | pedra mágica: 3 a 5<br>pena de harpia (25%) | `0x001E` | provisório |
| **ogro**<br>an ogre | andar | 4 | 140 | 160 / 45 / 30 | 9 a 16 | agressiva |  | essência vermelha do ogro | pedra mágica: 6 a 10<br>couro de ogro (25%) | `0x0001` | provisório |
| **troll**<br>a troll | andar | 4 | 160 | 140 / 60 / 30 | 10 a 18 | agressiva |  | essência preta do troll | pedra mágica: 7 a 12<br>sangue de troll (25%) | `0x0035` | provisório |
| **serpente gigante**<br>a giant serpent | andar | 5 | 100 | 100 / 70 / 30 | 7 a 13 | agressiva |  | essência azul da serpente gigante | pedra mágica: 4 a 7<br>escama de serpente (25%) | `0x0015` | provisório |
| **o Senhor dos Ettins (guardião do 2º andar)**<br>the Ettin Warlord | andar | 1 | 900 | 250 / 90 / 60 | 20 a 34 | agressiva |  | essência branca do Senhor dos Ettins | pedra mágica: 120 a 180<br>presa do Senhor dos Ettins | `0x0012` | provisório |

### Essências

| Essência | Id | De quem | Cor | Grau | Guardião | Custo de alma | Poder passivo | Poderes ativos | Situação |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **essência verde da aranha gigante** | `Essence_GiantSpider_Green` | aranha gigante | verde | 8 |  | 6 | 7 | 7 | provisório |
| **essência amarela da harpia** | `Essence_Harpy_Yellow` | harpia | amarela | 8 |  | 5 | 8 | 8 | provisório |
| **essência vermelha do ogro** | `Essence_Ogre_Red` | ogro | vermelha | 8 |  | 8 | 9 | 9 | provisório |
| **essência preta do troll** | `Essence_Troll_Black` | troll | preta | 8 |  | 9 | 10 | 10 | provisório |
| **essência azul da serpente gigante** | `Essence_Serpent_Blue` | serpente gigante | azul | 8 |  | 7 | 11 | 11 | provisório |
| **essência branca do Senhor dos Ettins** | `Essence_EttinWarlord_White` | o Senhor dos Ettins (guardião do 2º andar) | branca | 7 | sim | 18 | 12 | 12 | provisório |

### Itens

| Item | Tipo | Cai de | Peso | Arte | Situação |
| --- | --- | --- | --- | --- | --- |
| **glândula de veneno de aranha**<br>spider venom sac | `SpiderVenomSac` | aranha gigante | 1 | `0x0F7D`, cor `0x0044` | provisório |
| **pena de harpia**<br>harpy feather | `HarpyFeather` | harpia | 1 | `0x1BD1`, cor `0x0035` | provisório |
| **couro de ogro**<br>ogre hide | `OgreHide` | ogro | 3 | `0x1079`, cor `0x0026` | provisório |
| **sangue de troll**<br>troll blood | `TrollBlood` | troll | 1 | `0x0F82`, cor `0x0455` | provisório |
| **escama de serpente**<br>serpent scale | `SerpentScale` | serpente gigante | 1 | `0x26B4`, cor `0x0058` | provisório |
| **presa do Senhor dos Ettins**<br>Ettin Warlord tusk | `EttinTusk` | o Senhor dos Ettins (guardião do 2º andar) | 3 | `0x0F80`, cor `0x0481` | provisório |

### Artefatos

| Artefato | Tipo | Cai de | Chance | Efeito | Peso | Arte | Situação |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **Torque Duplo do Senhor dos Ettins**<br>the Ettin Warlord's twin torc | `Artifact_EttinTorc` | o Senhor dos Ettins (guardião do 2º andar) | 3% | Enquanto no pescoço, +10 de alma máxima. | 1 | `0x1088`, cor `0x0481` | provisório |
