# RFC-0056: A Documentação que se Escreve: Código e Jogo (pt-BR)

- **Status:** Proposed (2026-12-26)
- **Owner:** `xtask` (`tables.rs`, `code_docs.rs`, `wiki.rs`), `uo-world` (`reference/`), `docs/reference/`, `docs/roadmap.toml`
- **Depends on:** [RFC-0003](0003-agent-governance-and-land.md) (guards), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) (o jogo descrito), [RFC-0053](0053-a-name-is-only-text.md) (a chave de cada criatura)

## Context

Só dois catálogos se escreviam sozinhos: as skills e os dois primeiros andares do Labirinto, tirados de `data/` por `cargo xtask tables`. O resto do que o jogo faz (o que cada essência dá, quanto custa cada serviço, que palavras a gente da praça ouve, o que cada receita pede) só existia em constantes e tabelas do código. Quem quisesse saber lia o código ou um documento escrito à mão, e esses envelhecem: `docs/systems-map.md` ainda contava 51 comandos do mundo quando já havia mais do dobro.

O dono pediu uma documentação automática, do código e do jogo.

## Decision

1. **Um comando, `cargo xtask docs`, escreve tudo.** O dono de cada fato continua onde está, e a página é só uma vista dele:

   | Página | De onde sai |
   | --- | --- |
   | `docs/design/catalogs/` | os TOML de `data/`, como antes (`cargo xtask tables` sozinho) |
   | `docs/reference/code/` | o texto do código: o `//!` de cada arquivo, as constantes com `///`, os enums do vocabulário e as citações de RFC |
   | `docs/reference/guide/` e `docs/reference/secrets/` | o jogo rodando: `uo_world::reference` lê as tabelas que o shard usa e experimenta cada essência num mundo pequeno |
   | `docs/reference/roadmap/` | `docs/roadmap.toml`, que é em parte escrito à mão (§8) |

2. **O que entra no código entra na página sem ninguém lembrar.** Arquivo, constante numérica, comando, fato, receita, mercadoria e essência novos aparecem sozinhos. Arquivo sem `//!` não passa. Onde a página precisa de uma frase que o código não tem (o que faz uma palavra, um posto, uma ordem ao bicho), a frase está num `match` sem caso geral: um tipo novo não compila até ser descrito.
3. **Página velha não passa.** `cargo xtask guards` confere os catálogos e o código (só texto, em segundos). Um teste de `uo-world` confere as páginas do jogo, e roda no `cargo test`. Os dois dizem que página mudou e que comando rodar.
4. **Guia e segredos ficam separados.** `guide/` tem o que qualquer um aprende na praça, numa loja ou num ofício. `secrets/` tem o que o jogo deixa descobrir (o que uma essência faz, como as criaturas lutam, onde está o metal), é para quem faz o jogo e avisa isso no alto.
5. **Duas PRs não brigam pela página.** Cada fato tem uma linha só, em ordem fixa, sem total nem número de linha. Se ainda assim houver conflito, fique com qualquer lado e rode o comando de novo.
6. **As páginas também são uma wiki.** `cargo xtask wiki` monta com mdBook um site com menu e busca, feito das páginas geradas e das RFCs. O site não tem texto próprio: página nova entra no menu sozinha, e link que sai dele leva ao arquivo no GitHub. O dono pediu o site em 2026-12-26. `wiki.yml` o monta a cada PR que mexe em `docs/` e só o publica quando o dono liga o GitHub Pages; até lá, nada sai do repositório.
7. **A busca é nossa, a caixa é do mdBook.** O mdBook lê tudo como inglês: corta o acento do começo da palavra e só acha "essência" escrita com acento. `xtask/src/wiki_search.js` procura com e sem acento, por palavra inteira ou parte dela, e exige todas as palavras digitadas.
8. **O estado do roadmap segue as issues.** Em `docs/roadmap.toml`, títulos, notas, RFCs e quais issues cada fatia liga são escritos à mão. `cargo xtask roadmap sync` pergunta ao GitHub e escreve só o que tira dele:
   - **`state` da fatia.** Toda issue ligada concluída: `done`. Alguma concluída, com PR aberta ou In Progress: `in_progress`. Nenhuma começada, ou fatia sem issue: fica o que está escrito. `done` com issue aberta volta a `in_progress`.
   - **O que não conta.** Issue fechada como *not planned* não está concluída. Épico não decide nada, porque nunca fecha. Decisão (`decision:`) fechada diz o que fazer, não que foi feito: sozinha não muda o estado, e o `sync` pede que alguém o escreva.
   - **`evidence` de fatia que fica `done` sem ter nenhuma.** Até quatro arquivos das PRs que fecharam as issues, código antes de documento. Sem arquivo, ou citando RFC *Suggested*, a fatia não muda e o `sync` avisa.
   - **A tabela `[github]`**, com as issues concluídas e os épicos. Dela sai a contagem de issues por estágio: a página e o seu guard leem o manifesto, nunca a rede.

   `roadmap-sync.yml` roda isso todo dia e mantém uma PR aberta com o que mudou, que pousa quando o dono quiser. Quem larga uma issue começada devolve à mão o estado da fatia.

## Invariants

- Nenhum número é escrito à mão numa página gerada nem no texto que a gera. O que o módulo tem de seu são as frases.
- O que o catálogo já diz (vida, dano, saque e arte de cada criatura) não se repete em `secrets/`, que aponta para ele.
- Todo link das páginas da wiki leva a um arquivo que existe (`wiki-guard`).
- O gerador não roda no shard e não muda o mundo.

## Limits

- `docs/systems-map.md`, as RFCs e o GDD continuam escritos à mão: dizem por quê e para onde, não quanto.
- O mapa do código traz as constantes numéricas com comentário. Números soltos no meio de uma função ficam de fora.
- Os nomes de itens e lojistas são os que o jogo mostra, hoje em inglês.

## Alternatives rejected

- **Publicar o `cargo doc`.** Continua servindo a quem abre o código, mas não serve a jogador nem mostra o que uma tabela vale, e precisa de um lugar para ficar.
- **Mover todas as regras para TOML e gerar só dele.** É mexer no jogo inteiro para documentá-lo, e regra que é conta não cabe em tabela.
- **A wiki do próprio GitHub.** É outro repositório, sem menu gerado, e aceita edição à mão, que a próxima geração apagaria.
- **Pedir a um modelo que escreva as páginas.** Não dá para conferir por igualdade, então envelhece calada.
- **Gerar na CI e commitar de volta.** Um commit que ninguém revisou, e uma PR que não mostra o que mudou no jogo. (O `sync` do §8 commita na CI, mas numa PR sua, que alguém lê.) Do jeito escolhido, mudar um número mostra a linha da página na própria PR.
