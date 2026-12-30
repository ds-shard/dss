<!-- Gerado por `cargo xtask docs` a partir do jogo (crates/uo-world/src/reference/). Não edite à mão. -->

# Ficar vivo

Ataduras, poções, comida, peso e o que volta com o tempo.

## Ataduras

| Em quem | Quanto demora |
| --- | --- |
| em você, com Destreza 50 | 13,6 s |
| em você, com Destreza 100 | 10,6 s |
| em outro, com Destreza 50 | 4 s |
| em outro, com Destreza 100 | 3 s |

Primeiros Socorros decide se dá certo, e ela e Diagnóstico Médico quanto cura. Em animais e monstros, são Veterinária e Bestiário: Feras. Com as duas a partir de 60, a atadura também pode curar veneno. Ela levanta quem desmaiou. Fique a até 1 tile do paciente.

## Poções

É preciso uma mão livre.

| Poção | O que faz |
| --- | --- |
| heal potion | cura 6 a 20 de vida; espere 10 s até a próxima |
| refresh potion | devolve 25% do fôlego |
| cure potion | cura veneno, conforme a força dele: fraco 100%, comum 75%, forte 50%, mortal 15%, letal 0% |
| greater cure potion | cura veneno, conforme a força dele: fraco 100%, comum 100%, forte 100%, mortal 75%, letal 25% |

As da alquimia estão em [Ofícios](crafting.md).

## Comida

Você está cheio com 20 e perde 1 a cada 5 min no mundo. Comer também devolve um pouco de fôlego.

| Comida | Enche |
| --- | --- |
| apple | 1 |
| bread loaf | 3 |
| cooked bird | 5 |

## O que volta com o tempo

- **Vida:** 1 a cada 11 s.
- **Fôlego:** 1 a cada 7 s.
- **Mana:** 1 a cada 7 s ou menos: Inteligência e Meditação & Fluxo Arcano apressam.

## Peso

Passou do que aguenta, cada passo custa fôlego, e o dobro correndo.

| Força | Aguenta, em stones |
| --- | --- |
| 25 | 127 |
| 50 | 215 |
| 75 | 302 |
| 100 | 390 |

A mochila leva no máximo 550 stones, e a de um animal de carga, 1600.

No menu de um corpo ou de um baú, "Pegar tudo" põe na mochila um item a cada 0,5 s, e deixa o que não cabe e o que faria você passar do que aguenta.
