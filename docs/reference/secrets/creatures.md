<!-- Gerado por `cargo xtask docs` a partir do jogo (crates/uo-world/src/reference/). Não edite à mão. -->

# Como as criaturas lutam

Os poderes, o veneno, os ecos, a Cidadela e os bichos que se domam.

## O poder da própria essência

No 1º andar, algumas espécies usam em luta o poder da essência que deixam. A criatura para e brilha enquanto prepara; sair da vista ou do alcance dela desfaz o golpe.

| Criatura | Golpe | Quando | Prepara | De novo em | Feri-la interrompe |
| --- | --- | --- | --- | --- | --- |
| goblin | 6 de dano e veneno fraco | enquanto o alvo não tem veneno | 1,5 s | 12 s | sim |
| gnomo | 7 de dano | sempre que pode | 1,5 s | 8 s | sim |
| ghoul | 6 de dano e 3 de vida para quem usa | com menos de 60% da vida | 1,5 s | 10 s | sim |
| o Deathfiend (guardião do 1º andar) | 13 de dano | sempre que pode | 2,5 s | 8 s | não |
| o Castelão Sangrento (guardião da Cidadela) | 16 de dano | sempre que pode | 2,5 s | 8 s | não |

No máximo 2 preparam um golpe contra a mesma pessoa ao mesmo tempo.

## Em luta

- **Pedem ajuda:** ferida, a criatura chama até 3 da sua espécie a até 6 tiles.
- **Cercam:** passando de 3 contra a mesma pessoa, as outras preferem outro alvo.
- **Fogem:** com menos de 25% da vida, e contra alguém mais perigoso, correm por 2 s em 60% das vezes.
- **Provocadas:** ficam em quem as provocou por 6 s.
- **Voltam:** longe demais de casa e 5 s sem se ferir, desistem.

Todos estes números, e os outros da luta, estão em [`fight_numbers.rs`](../code/uo-world.md).

## Veneno

Metade dos golpes que acertam envenena, quando a criatura tem veneno:

- goblin espadachim: comum

| Veneno | Cada pulso tira | Um pulso a cada | Pulsos |
| --- | --- | --- | --- |
| fraco | 2,5% da vida que resta, de 4 a 26 | 3 s | 10 |
| comum | 3,12% da vida que resta, de 5 a 26 | 3 s | 10 |
| forte | 6,25% da vida que resta, de 6 a 26 | 3 s | 10 |
| mortal | 12,5% da vida que resta, de 7 a 26 | 4 s | 10 |
| letal | 25% da vida que resta, de 9 a 26 | 5 s | 10 |

O primeiro pulso vem 3,5 s depois.

## Ecos dos mortos

Onde um explorador morreu de vez no 1º andar, o ciclo seguinte traz 3 criaturas da espécie ghoul por morte, até 12 na mesma câmara.

## A Cidadela Sangrenta

Abre com uma oferenda de 200 pedras mágicas no monumento do 1º andar. Lá dentro: cavaleiro de sangue (6) e Castelão Sangrento (1). Quando o Castelão Sangrento cai, a fenda se fecha e abre a saída.

## Bichos do anel selvagem

Pastam em volta de Rafdonia. A skill é Doma de Montarias: abaixo do primeiro número não há chance, e a partir do segundo nunca falha.

| Bicho | Quantos | Vida | Dano | Skill para tentar | Nunca falha |
| --- | --- | --- | --- | --- | --- |
| cavalo | 4 | 36 | 3 a 4 | 4,1 | 54,1 |
| lhama | 3 | 21 | 3 a 5 | 10,1 | 60,1 |
| ostard da floresta | 2 | 80 | 8 a 14 | 4,1 | 54,1 |
| cavalo de carga | 2 | 70 | 5 a 11 | 0 | 36,1 |
| lhama de carga | 2 | 50 | 2 a 6 | 0 | 25 |
