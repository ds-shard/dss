# Reference

What the code and the game are, written by themselves ([RFC-0056](../rfcs/0056-documentation-that-writes-itself.md)). Every page below is generated: change the code or the data and run `cargo xtask docs`. A page left behind fails CI. `cargo xtask wiki` lays them out as a site with a menu and a search box.

| Pages | What they say | Who reads them |
| :--- | :--- | :--- |
| [code/](code/README.md) | Each file of each crate in its own words, its numbers, the commands and facts of the world, and which files carry out each RFC | Who works on the code |
| [guide/](guide/README.md) | O que se aprende na praça de Rafdonia: palavras, lojas, serviços, a cidade, o Labirinto, ofícios, armas (em português) | Quem joga |
| [secrets/](secrets/README.md) | O que o jogo deixa descobrir: essências, como as criaturas lutam, onde está o metal (em português, estraga a surpresa) | Quem faz o jogo |
| [../design/catalogs/](../design/README.md) | Skills, creatures, essences, items and artifacts, laid out from `data/` | Who works on the game |

Why things are so is in the [RFCs](../rfcs/README.md), and where the game is going in [`docs/design/`](../design/README.md): both are written by hand.
