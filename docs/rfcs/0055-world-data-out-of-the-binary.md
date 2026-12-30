# RFC-0055: Os Dados do Mundo Fora do Binário (pt-BR)

- **Status:** Accepted (2026-12-28)
- **Amends:** [RFC-0008](0008-op-log-ledger.md) invariante 2 ("o mesmo build" passa a ser "o mesmo código e o conteúdo que o log registrou")
- **Owner:** `uo-world` (`content/`, o valor `Content`), `uo-server` (de onde ele vem), `uo-db` (o conteúdo guardado com o mundo)
- **Depends on:** [RFC-0021](0021-items-on-the-ground.md) (tipos de item), [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) (planta dos andares), [RFC-0046](0046-original-skills-catalog.md) (perícias), [RFC-0053](0053-a-name-is-only-text.md) (chaves)

> Linhas de código citadas em `31ad7b0` (main de 2026-12-26). `uw/` abrevia `crates/uo-world/src/`.

## Context

Mudar um preço da praça ou a vida de um goblin é mudar o servidor: editar, recompilar, passar pelo CI e trocar o binário. O dado e o código estão presos de seis maneiras diferentes, e cada uma pede um remédio diferente.

### Onde estão presos

| # | Como | Evidência | O que custa hoje |
| :--- | :--- | :--- | :--- |
| 1 | **TOML compilado no binário.** Os cinco arquivos de `data/` (5.657 linhas) entram por `include_str!` em `uo-world`. | `uw/catalog.rs:33`, `uw/skills_catalog.rs:14`, `uw/cavern.rs:19`, `uw/floor1.rs:61`, `uw/wilds.rs:21` | Trocar um número recompila `uo-world` (cerca de 90 mil linhas, com os testes) e quem depende dele: `uo-server`, `uo-bench`, `uo-smoke`. |
| 2 | **Tabelas escritas em Rust.** Umas 36 tabelas de quatro linhas ou mais, cerca de 1.100 linhas, só em `uo-world`; a maior parte é dado do mundo. | Praça: `uw/plaza.rs:25-168`. Metais: `uw/metal_tiers.rs:49`. Veios: `uw/veins.rs:30`. Armas e armaduras: `uw/weapons.rs:159`, `uw/armor.rs:56`. Receitas: `uw/crafting.rs:225`, `uw/blacksmithy.rs:123`, `uw/alchemy.rs:92`. Rebanhos: `uw/fauna.rs:37`. Queda de essência: `uw/floor1.rs:49-53` | O mesmo, e ninguém confere nem gera tabela de leitura delas. O próprio catálogo lista o que ficou "em outro lugar do código" (`data/labyrinth/floors_1_2.toml`, cabeçalho). |
| 3 | **Um conteúdo por processo.** Globais preguiçosas, lidas de qualquer lugar. | `uw/catalog.rs:43`, `uw/cavern.rs:68`, `uw/wilds.rs:38,48`, `uw/floor1.rs:356`, `uw/skills_catalog.rs:191`, `uw/skills_ext.rs:227` | Nenhum teste de jogo roda com outro conteúdo: cerca de um terço dos arquivos de teste de `uw/tests/` usa o mundo de verdade. O erro também varia: o catálogo derruba o processo, a planta ruim vira listas vazias. |
| 4 | **Código que conhece uma entrada pelo nome.** | `uw/rift.rs:73-77` (o cavaleiro, o castelão, a essência dele), `uw/floor1.rs:349` (o ghoul do eco), `uw/wilds.rs:26` (que povo leva a que região) | Trocar o guardião ou acrescentar uma quinta região exige mudar Rust. |
| 5 | **O mundo salvo guarda uma cópia, ou nenhuma referência.** | Ver abaixo | Uma mudança pode não chegar ao mundo salvo, ou mudar o que não devia. |
| 6 | **O replay lê o conteúdo do binário.** | `uw/command.rs:199,213,227` (a perícia existe?), `uw/replay.rs:275,384` e `uw/floor1.rs:207` (cava o 1º andar de novo) | Um log só repete com o conteúdo que o escreveu, e nada no log diz qual era. |

### Dois defeitos que o acoplamento já esconde

- **O número novo de um item não chega ao mundo salvo.** `ensure_builtin_type` sai cedo se o tipo já existe (`uw/harvest.rs:481-484`), e a essência também só é definida uma vez (`uw/floor1.rs:558`, `uw/rift.rs:259`). Mudar o nome, a arte ou o peso de um item do catálogo só vale em mundo novo. Os `[[item_types]]` do operador não têm isso: `define_commands` redefine o que mudou (`uw/items.rs:80`).
- **A planta do andar muda com o ciclo aberto.** O ciclo guarda só a semente (`crates/uo-ecsr/src/components.rs:1734`). Ao reiniciar, `land_of` cava o andar com a planta do binário novo. Se ela mudou, criaturas, saques e jogadores salvos ficam sobre outro chão, sem aviso. A RFC-0040 (invariante 2) já pedia o `manifest_hash` no op-log; ele existe (`crates/uo-data/src/dungeon/manifest.rs:681`), mas nada fora de `uo-data` o usa.

Os dois saíram da leitura do código. Nenhum foi reproduzido com o servidor rodando.

### O que o histórico mostra

- 15 commits (sem merges) mexeram em `data/`. Em 12, Rust fora dos testes também mudou. Só três não: a planta original do 1º andar (#251) e as perícias de combate das criaturas (#388, #394), que são o caso que já funciona bem.
- Vender um almofariz na praça (#395) mudou `plaza.rs`, um teste e uma RFC. Fazer do aço uma liga (#398) mudou 19 arquivos, mas ali a regra mudou de verdade, e dado separado não teria evitado isso.

O tempo de recompilação não foi medido.

### O que já aponta o caminho

O `uo-server.toml` já traz criaturas, itens, gente e lojas de um arquivo, conferidos no boot (`crates/uo-server/src/main.rs:49-98`), e `ShardConfig` já leva tudo isso como valor. As criaturas do operador e as do catálogo até usam o mesmo leitor (`uw/creature_file.rs`). O catálogo de perícias já vai ao cliente com hash. **O servidor sabe trabalhar com dado de fora. Falta tratar o mundo dele do mesmo jeito.**

## Decision

1. **O conteúdo é um valor.** `Content` reúne catálogo, perícias, plantas, praça, metais e receitas, já conferidos. Vai em `ShardConfig` como `Arc<Content>` e chega aos comandos por `CommandRules`. Nenhuma regra o busca numa global.
2. **Quem escolhe o conteúdo é o binário, não a biblioteca.** `include_str!` sai de `uo-world` e vai para `uo-server`, como conteúdo padrão. `content_dir` no `uo-server.toml` (ou `--content <dir>`) usa uma pasta no lugar dele. A pasta é lida uma vez, no boot, com uma lista fixa de nomes de arquivo, e o shard não abre se algo nela estiver errado.
3. **O mundo salvo diz com que conteúdo roda.** Cada conteúdo tem um hash canônico. O banco guarda os arquivos por hash (cerca de 130 KB por versão), e um comando `UseContent { hash }` entra no op-log quando ele muda. O replay usa o que o log registrou, não o que o binário traz.
4. **Um ciclo termina com a planta com que começou.** `LabyrinthCycle` guarda o hash do conteúdo do ciclo, e a planta nova vale no ciclo seguinte.
5. **Mudou o dado, o mundo salvo acompanha.** No boot, tipos de item e essências diferentes do conteúdo são redefinidos por comando, como já acontece com os do operador. Vale o que a RFC-0021 decidiu: o que é do tipo muda para todos os itens dele. Isso inclui nome, arte, cor, peso e também as propriedades do metal e da essência (`MaterialProps`, `EssenceProps`, `crates/uo-ecsr/src/components.rs:1033,1825`), então uma espada de mithril já forjada muda junto. O desgaste de cada peça é dela e fica como está (Decisão 2 do dono).
6. **O dado diz o papel, e a regra procura o papel.** `role = "rift_guardian"`, `role = "echo"` e `leads_to = "forest"` ficam no TOML. A regra não conhece `bloody_castellan`.

### O que continua acoplado, de propósito

- **Regras e química.** Uma fórmula em TOML vira uma linguagem de script pior que Rust. O dado dá números, chaves e papéis, nunca condições.
- **Chaves gravadas** (`RuleKey`, tipo de item, id de perícia, código de comando). O mundo salvo depende delas, e elas nunca mudam (RFC-0053). O carregador recusa um conteúdo que perca uma perícia que o código nomeia (`skill_ids.rs`).
- **O gerador dos andares e da ilha.** Mudar o algoritmo muda o chão. `SYNTH_SCHEMA_VERSION` e os goldens continuam a acusar isso.
- **Pacotes e tamanhos.** São do protocolo, com dono em `uo-types`.
- **Limites que protegem o tick**, como `MAX_SPAWNS_PER_TICK`. O conteúdo é conferido contra eles.
- **Os textos das regras**, por enquanto (umas 400 linhas, em contagem aproximada). São outro eixo, idioma, e o trabalho de português já passa por ali.

## Estratégias comparadas

| Estratégia | Ganho | Custo | Risco | Uso aqui |
| :--- | :--- | :--- | :--- | :--- |
| A. Só levar as tabelas para TOML, ainda embutido | Um dono por número, tabelas geradas | Médio | Baixo | Passo 5, não basta sozinha: continua recompilando |
| B. Conteúdo como valor, sem globais | Testes com conteúdo próprio, base de todo o resto | Médio, muitas assinaturas | Baixo, não muda comportamento | Passo 1 |
| C. Ler de uma pasta no boot | Editar e reiniciar, sem compilar | Baixo depois de B | Alto sem D: o replay erra sem dizer por quê | Passo 4 |
| D. Hash e cópia do conteúdo no banco | Replay e reinício exatos | Migração e um comando novo | Médio, formato gravado | Passo 3, **antes** de C |
| E. Trocar com o shard no ar | Ajuste sem derrubar ninguém | Alto: cada sistema teria de aceitar a troca | Alto | Depois, se fizer falta (Decisão 1) |
| F. Conteúdo num repositório próprio | Ciclos de entrega separados | Alto | Versões que não casam | Rejeitada por ora |

## Rollout

Cada item é um PR, na ordem. Do 1 ao 3 nada muda para quem edita, mas é o que torna o 4 seguro.

| Passo | O que muda | Como conferir | Como voltar |
| :--- | :--- | :--- | :--- |
| **1a** | `Content` com catálogo e perícias, em `ShardConfig` e `CommandRules`. Saem `CATALOG`, `SkillCatalog::embedded` e o cache de `skills_ext`. | Mesmos testes, `equivalence.rs` e replay sem mudança; hash de perícias igual no fio. | Reverter: nada gravado muda. |
| **1b** | As plantas entram em `Content`. Saem `PLACES`, `LANDINGS`, `NESTS`, `ECHO_RULES`. Planta ruim impede o boot em vez de esvaziar o andar. | `manifest_hash` da caverna e goldens iguais; teste novo com planta ruim. | Reverter. |
| **2** | No boot, redefinir tipos de item e essências que mudaram (`define_commands` para todos). | Teste: salvar, mudar o nome da Pedra Mágica, reabrir, ler o novo; mudar o mithril e ver a espada já forjada mudar, com o desgaste intacto. | Reverter: o mundo fica com a última definição, que é válida. |
| **3** | Hash canônico, tabela de conteúdos no banco, `UseContent`, hash no `LabyrinthCycle`. O ciclo em curso usa a planta dele. | Teste: abrir ciclo, trocar a planta, reiniciar; o chão é o mesmo até o ciclo virar. `--replay` de um log antigo com conteúdo novo não diverge. | **É o único difícil de desfazer:** a migração faz binários anteriores recusarem o banco (`SchemaTooNew`). Guardar cópia do banco antes. |
| **4** | `content_dir`, `--content` e `--check-content <dir>`, que lista todos os erros e sai. `include_str!` sai de `uo-world`; os testes leem `data/` ao rodar. | Mudar um preço na pasta, reiniciar e comprar pelo novo, sem `cargo build`. Editar `data/` não recompila mais `uo-world`. | Tirar `content_dir`: volta ao embutido. |
| **5a** | Praça: gente, preços, estoques, bigorna, forja e rebanhos, e o que vendem as lojas da cidade, em `data/rafdonia/plaza.toml`, com os leitores que o `uo-server.toml` já usa. | No PR, um teste compara o arquivo com a tabela antiga e só então ela sai. Tester `plaza_trades`. | Reverter o PR. |
| **5b** | Metais, veios, liga e queda de essência em `data/labyrinth/metals.toml`. | Idem; `cargo xtask tables` passa a gerar a tabela. | Idem. |
| **5c** | Receitas de carpintaria, ferraria e alquimia em `data/recipes.toml`. | Idem; toda receita aponta para item e perícia que existem. | Idem. |
| **5d** | Armas, armaduras e resistência a veneno. | Idem. | Idem. |
| **6** | Papéis no lugar de nomes (`GUARDIAN`, `KNIGHT`, `ECHO_SPECIES`, `WAYS`). | Teste com um conteúdo mínimo cujo guardião tem outra chave. | Idem. |
| **7** | Os testes de regra usam um conteúdo pequeno e fixo. Os do conteúdo de verdade ficam num arquivo só e cobram faixas, não o total de 229 criaturas. Um guard conta as tabelas de dado em Rust, e o teto só desce. | Dobrar a vida do goblin não quebra teste de regra. | Tirar o guard. |

Os passos 5a a 5d não dependem um do outro. **Se parar no 4**, o Labirinto e as perícias já se ajustam sem compilar. **Se parar no 2**, um defeito real já saiu.

## Decisões do dono

O caminho acima já usa a proposta de cada uma.

1. **Até onde ir.** Proposta: parar em "editar o arquivo e reiniciar". Trocar com o shard no ar fica para depois, e então só na virada do ciclo, que é quando o Labirinto já recomeça. Querer isso já no começo muda os passos 3 e 4.
2. **Itens que os jogadores já têm.** Proposta: seguem os números novos, como a RFC-0021 já diz para os tipos. A alternativa é valer só para itens novos. Protege quem já tem a peça, mas cada ajuste cria uma versão do metal no mundo, e o passo 2 fica maior.
3. **Planta nova com um ciclo aberto.** Proposta: o ciclo acaba com a planta antiga (Decision 4). A alternativa é encerrar o ciclo no reinício. É mais simples, sem planta por ciclo, mas expulsa quem está lá dentro.

## Invariants

- Nenhuma regra lê conteúdo de uma global. Ele chega por `ShardConfig` ou `CommandRules`.
- O mesmo código com o conteúdo que o log registrou causa os mesmos fatos.
- Um conteúdo que não passa na conferência não abre o shard, e o erro diz o arquivo e a entrada.
- Um ciclo do Labirinto tem uma planta só, do começo ao fim.
- Um número do mundo tem um dono: ou está em `data/`, ou é regra.

## Alternatives rejected

- **Um crate `uo-content` agora.** Os tipos que ele leria (`CreatureStats`, `EssenceColor`, `RuleKey`) são de `uo-ecsr`, então ele traria o Flecs junto. O ganho de compilação vem de tirar o `include_str!` de `uo-world`, não de um crate a mais. Começa como módulo e sai dali se crescer.
- **Os dados no SQLite.** Mudam sem revisão, sem diff e sem CI. O banco guarda uma cópia do que rodou e nunca é o lugar onde se edita.
- **Scripts (Lua, Flecs Script).** Trariam regra para dentro do dado e outra fonte de não determinismo.
- **Repositório separado.** Já há sinal desse custo: a RFC-0053 tornou `key` obrigatória no `uo-server.toml`, e quatro testers do `dss-client` (`plaza_trades`, `expedition`, `creature_casts`, `second_floor`) ainda não a trazem. Pelo código, o servidor de hoje recusa a configuração deles.
- **Procurar arquivos sozinho na pasta.** A RFC-0040 proíbe descoberta implícita: um arquivo esquecido mudaria o mundo.

## Follow-ups

- Pôr `key` nas criaturas desses quatro testers, no `dss-client`. É independente desta RFC e pode ir já.
- `cargo xtask perf` compara dois commits: cada lado precisa ler o conteúdo do próprio commit.
- `crates/uo-data/src/rafdonia/palette.rs` e os pisos em `dungeon/synth.rs` e `open.rs` são arte escolhida dentro do gerador. Podem ir para a planta quando um terceiro andar pedir outra cara.
