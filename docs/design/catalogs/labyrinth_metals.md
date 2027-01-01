<!-- Gerado por `cargo xtask tables` a partir de data/labyrinth/metals.toml. Não edite à mão. -->

# Labirinto: os metais

Tabelas geradas de [`data/labyrinth/metals.toml`](../../../data/labyrinth/metals.toml), o dono destes números. Para mudar um valor, edite lá e rode `cargo xtask tables`.

As regras estão na [RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) e na [RFC-0044](../../rfcs/0044-tier-ore-in-veins-and-bodies.md).

## Os patamares

| Metal | Chave | Cor | Skill | Inflamável | Conduz | Quebradiço | Boia | Poroso | Isola do calor | Desgaste que aguenta |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **aço** | `steel` | `0x0455` | 20 a 70 | 0 | 850 | 200 | 60 | 20 | 780 | 350 |
| **lythinium** | `lythinium` | `0x0482` | 45 a 90 | 0 | 900 | 140 | 120 | 10 | 860 | 520 |
| **irídio** | `iridium` | `0x048E` | 70 a 105 | 0 | 940 | 90 | 40 | 5 | 930 | 720 |
| **mithril** | `mithril` | `0x0481` | 85 a 120 | 0 | 980 | 40 | 240 | 0 | 990 | 950 |

## A rocha e os veios do 1º andar

Cada ciclo põe 4 veios, dos metais da rocha menos o ferro.

| Metal | Da rocha | Minério num veio do ciclo |
| --- | --- | --- |
| **ferro** | 70% |  |
| **lythinium** | 25% | 3 a 5 |
| **irídio** | 5% | 2 a 3 |

## A liga do aço

Lingotes de ferro em cada lingote de aço: 2. Toras: 1.

## A chance de uma essência cair

Começa em 1% na primeira morte da espécie, dobra depois de 20 e nunca passa de 5%. A essência some do chão depois de 6000 ticks, vinte por segundo.
