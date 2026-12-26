<!-- Gerado por `cargo xtask docs` a partir do jogo (crates/uo-world/src/reference/). Não edite à mão. -->

# O Labirinto

Quando os portais abrem, como se sobe de nível e o que acontece com quem cai.

Entra-se pelos portais da praça. Do 1º andar só se sai descendo ou quando ele fecha e devolve todos à praça.

## O relógio de um ciclo

Um ciclo começa quando o portal Azul abre. Quando o 1º andar fecha, começa o seguinte. `[labirinto` diz a hora.

| Depois do começo | O que acontece |
| --- | --- |
| 0 s | o portal Azul abre |
| 10 min | o portal Azul fecha |
| 50 min | o portal Vermelho abre |
| 1 h | o portal Vermelho fecha |
| 1 h | abrem as descidas para o 2º andar |
| 2 h | o 1º andar fecha e devolve todos à praça |
| 3 h | o 2º andar fecha e devolve todos à praça |

As criaturas nascem com o ciclo. As que morrem só voltam no ciclo seguinte.

## Níveis

Cada nível dá lugar para mais uma essência e mais poder da alma, que paga o que se absorve e cada uso de um poder. A regra segue igual nos níveis seguintes.

| Nível | Experiência | Essências | Poder da alma |
| --- | --- | --- | --- |
| 1 | 0 | 1 | 15 |
| 2 | 5 | 2 | 20 |
| 3 | 15 | 3 | 25 |
| 4 | 30 | 4 | 30 |
| 5 | 50 | 5 | 35 |
| 6 | 75 | 6 | 40 |

### O que dá experiência

| Feito | Experiência |
| --- | --- |
| a primeira morte de cada espécie, pelo grau dela | 1 no grau 9, 2 no grau 8, 3 no grau 7 |
| voltar do primeiro ciclo | 2 |
| cada 3 ciclos seguidos sem cair | 2 |
| matar 10 da mesma espécie | 1 |
| matar 100 da mesma espécie | 2 |
| matar 1000 da mesma espécie | 3 |

A morte conta inteira para cada um do grupo que feriu a criatura com as próprias mãos.

## Cair

- Um explorador aguenta 3 quedas. A seguinte é a morte de vez, e a conta guarda o que ele descobriu.
- Quem cai fica desmaiado por 45 s, ou até alguém enfaixá-lo.
- Outro jogador pode executar quem está desmaiado: leva 5 s e gasta mais uma queda. Quem foi executado não pode ser de novo por 24 h.
- O sacerdote e o estalajadeiro devolvem quedas: veja [os serviços](town.md).
