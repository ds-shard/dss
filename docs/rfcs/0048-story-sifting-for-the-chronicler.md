# RFC-0048: O Cronista Acha Histórias: Padrões Incrementais sobre o Op-Log (pt-BR)

- **Status:** Proposed (2026-12-24, revista em 2026-12-25)
- **Owner:** `uo-world` (`chronicler.rs`: o garimpo; `uo-server` só liga o sidecar), `uo-ecsr` (`RecordChronicle` e `ChronicleEntry` ganham as fontes), `data/stories.toml` (os padrões)
- **Depends on:** [RFC-0006](0006-design-pillars.md) (B3, B5, B6), [RFC-0008](0008-op-log-ledger.md) §4 (leitor ao lado do shard) e fase 4c (retenção), [RFC-0018](0018-minds-off-the-tick.md) §1 e §7 (cronistas leem o log), [RFC-0038](0038-knowledge-gossip-and-names.md) §7 (o que se conta, e o que passa por verdade; só a fase 3)
- **Origin:** canal Labs, cards [`kreminski2021winnow`](../research/06-minds-and-sifting/kreminski2021winnow.md), [`kreminski2022select`](../research/06-minds-and-sifting/kreminski2022select.md) e [`lyu2025stories`](../research/06-minds-and-sifting/lyu2025stories.md)

## Context

O RFC-0018 §7 decidiu que o cronista lê o op-log, sem tocar no mundo. Não decidiu **como ele reconhece uma história**. O código de hoje (`chronicler.rs`, commit `a9d1eb6`) tem quatro limites:

1. **Uma linha do log, uma crônica.** `observe_command` e `observe_fact` olham um op por vez: "o selo foi quebrado", "a crise mudou de estágio". O que liga dois fatos se perde. "Caio caiu para sempre" vira notícia; "Caio foi morto por alguém que ele salvou na véspera" passa em branco, embora o log tenha os dois comandos.
2. **Escolhe por limite fixo, não por interesse.** Entra o que tem intensidade ≥ 400, ou o que vem 20 ticks depois da última entrada. Num shard cheio, o cronista escreve muito e nada se destaca.
3. **Esquece onde parou.** `ChroniclerSidecar::open` começa sempre do op 0. Ligado a um shard de verdade, cada reinício escreveria de novo todos os livros da semana.
4. **Só os testes o usam.** O `uo-server` não abre o sidecar, então nenhum jogador viu uma crônica dele.

O Labirinto já grava a matéria das histórias, com quem fez e quem sofreu: `KnockoutMobile { mobile, attacker }`, `ReviveDowned { mobile, rescuer }`, `ExecuteDowned { attacker, victim }`, `Tame`, `ReleasePet`, `Trade`, `CountMurder`. Falta quem as junte.

### O que a pesquisa oferece

- **Winnow (2021)** descreve uma história como uma sequência de eventos com variáveis e com o que *não* pode acontecer no meio, e a procura à medida que os eventos chegam, guardando as histórias pela metade. Lemos o [repositório](https://github.com/mkremins/winnow); o texto do artigo não abriu.
- **Lyu, Millard e Gibbins (2025)** mediram um garimpo incremental com 20 a 100 agentes: quase sempre de 350 a 450 histórias pela metade por execução, e o tempo dobra quando os agentes dobram. Só uma em cada quatro ou cinco histórias começadas termina. Não testaram muitos padrões ao mesmo tempo.
- **Select the Unexpected (2022)** ordena as histórias de um mesmo padrão pela raridade. Três leitores preferiram a escolhida à sorteada em 38 de 45 comparações (84%). É uma amostra pequena, e os autores dizem isso.

## Decision

### 1. Uma história é um padrão declarado em dados

Os padrões ficam em `data/stories.toml`, lidos e validados no boot (B6). Um padrão tem:

- **passos**, em ordem: o comando, e que papel dele é qual personagem;
- **`unless`**: o que, se acontecer entre dois passos, desfaz a história;
- **`within`**: o prazo, em ticks, do primeiro ao último passo;
- **`nameless`**: os papéis que a crônica nunca nomeia;
- **título e corpo**, com os nomes dos outros papéis.

```toml
[[story]]
id = "resgate-traido"
within = 1_728_000            # um dia, a 20 ticks por segundo
steps = [
  { command = "ReviveDowned",  rescuer = "A", mobile = "B" },
  { command = "ExecuteDowned", attacker = "B", victim = "A" },
]
nameless = ["B"]
title = "O que {A} salvou"
body  = "{A} ergueu alguém do chão. Foi essa mão que matou {A}."
```

**Quem mata uma pessoa é sempre `nameless`.** O epitáfio já faz assim: "se quem matou foi uma pessoa, ou o animal de uma, o epitáfio não diz quem: isso é assunto da lei" (RFC-0033 §6). O boot recusa um padrão que use o nome de um papel `nameless`, e um que nomeie um `attacker`, a não ser que outro passo prove que ele é um bicho (o `creature` de `Tame`).

Só contam comandos aceitos. Um padrão que cita um comando ou um papel que não existe é um erro no boot, não um silêncio. Uma tabela em código (`roles`) diz que papéis cada comando tem; um comando novo só entra em histórias quando ganha a sua linha nela.

Os três primeiros padrões, provisórios, usam só o que o shard já grava:

| Padrão | Passos |
| :--- | :--- |
| `resgate-traido` | A levanta B; B executa A |
| `vinganca` | A levanta B; X executa A; B executa X. Só A tem nome |
| `fera-solta` | T doma C; T solta C; C derruba T |

### 2. O garimpo é incremental e tem teto

- Cada op novo avança as histórias pela metade que esperam por ele. Um índice por (padrão, passo esperado, personagem) evita comparar cada op com todas.
- Uma história pela metade morre quando completa, quando o `unless` acontece ou quando o prazo vence.
- **Teto por padrão:** 4.096 pela metade (provisório). Acima dele sai a mais antiga, e `CausalAudit` conta quantas saíram. Um teto atingido é um defeito do padrão, e aparece.
- O prazo máximo é a retenção do op-log (sete dias por padrão): além dela os ops já foram apagados, e a história não teria prova.

O garimpo roda no sidecar, fora da thread do shard, e não acrescenta trabalho ao tick.

### 3. O próprio op-log lembra o que já foi contado

`RecordChronicle` e `ChronicleEntry` trocam a fonte única (`source_op_id`) por `sources: Vec<i64>`, com os ops de cada passo, mais o `story`, o `id` do padrão.

O op-log não aceita mudança em linha gravada, então o formato antigo existe para sempre e não há migração. Quem escreve usa só o novo (`"sources": [120, 4811], "story": "resgate-traido"`). Quem lê aceita os dois: sem `sources`, um `"source_op_id": 120` vira `sources: [120]`, sem `story`. Vale para o comando, para o fato e para a cópia do mundo nos checkpoints, e um teste lê, recupera e repete um banco gravado no formato antigo.

No boot, o sidecar relê o log desde o prazo mais longo, refaz as histórias pela metade e recolhe os `RecordChronicle` aceitos que encontra. Uma história com o mesmo padrão e as mesmas fontes não é escrita outra vez. Não há cursor salvo nem tabela nova.

Depois de um rewind (RFC-0008 §5), as crônicas do futuro desfeito não existem no ramo novo, e as anteriores a ele continuam valendo. Para isso o sidecar precisa ler também os ramos pais, até o ponto do fork. `ops_after` e `visit_ops_since_tick` leem hoje só o ramo ativo, então a fase 1 acrescenta essa leitura ao `uo-db`.

### 4. A raridade decide o que vira livro

O cronista não escreve na hora. Ele junta as histórias completas de um dia e escreve no máximo **três** (provisório). O dia é contado em ticks, como tudo no op-log (RFC-0008 §1): 1.728.000, que são 24 h com o shard em dia. Atraso e tempo desligado esticam o dia e não mudam a escolha. O mesmo log dá sempre os mesmos livros.

Para cada história, as propriedades são: a espécie de cada personagem, a faceta e o andar, a hora do dia, se dois papéis já apareceram juntos em outra história, e o intervalo entre os passos em quatro faixas. A nota é a média das frequências dessas propriedades entre as histórias **do mesmo padrão**, como no artigo: quanto menor, mais rara. O dia escolhe as três menores, em inteiros de base 10.000, com empate decidido pelo op mais antigo.

Um padrão com menos de 30 histórias na retenção ainda não tem estatística (os autores apontam 12 ou 13 como pouco). Enquanto isso, suas histórias entram por ordem de chegada, no máximo uma por padrão por dia.

As entradas de hoje, de um op só, viram padrões de um passo e disputam as mesmas três vagas. Os epitáfios (RFC-0033 §6) não disputam: todo morto tem o seu.

### 5. Nenhum modelo escreve nesta RFC

O texto sai do molde do padrão. Quando o `uo-mind` existir ([#212](https://github.com/ds-shard/dss/issues/212)), um LLM poderá reescrever só as escolhidas, a partir da história já achada e das fontes dela. O teto do §4 passa a ser também o teto do gasto: três chamadas por dia.

### 6. O livro não é um oráculo

Em 2026-12-25 Clara decidiu que a verdade é estrutura: o que vale num lugar vem de quem contou a quem, e nada no jogo confere um conto com o que aconteceu (RFC-0038 §7 e invariante 7). Um livro tirado do op-log faria essa conferência: bastaria ele existir para provar a morte. Por isso:

- **Fases 1 e 2** só imprimem um relatório para quem administra, que já pode ler o op-log.
- **Em mortes entre pessoas, o cronista escreve o que se conta, e não o que aconteceu, mesmo que seja mentira.** Clara decidiu em 2026-12-25. Uma morte que ninguém contou não vira livro; o epitáfio (RFC-0033 §6) continua como é, sem dizer quem matou. Esta RFC aplica a mesma regra a quem fere sem matar.
- As outras histórias, como `fera-solta`, continuam vindo do op-log.

Como isso funciona na fase 3 *(proposta)*: nos padrões com violência entre pessoas, esse passo deixa de ser o comando que feriu ou matou e passa a ser o conto (`Tale`) que o cronista tem por verdadeiro. A fonte do passo é o `Tell` que o convenceu. O livro prova que alguém contou, e não que aconteceu.

A RFC-0038 ainda cita os cronistas entre quem lê a verdade dos feitos (§2) e a contagem de mortes (§8). Para o que vira livro, vale a decisão acima, e a fase 3 ajusta essas duas linhas.

## Invariants

1. **O garimpo incremental acha o mesmo que a releitura completa** do mesmo trecho do log, enquanto o teto do §2 não descarta nada. Com descarte, ele acha um subconjunto, nunca uma história que a releitura não acharia, e o contador diz quantas saíram.
2. **Um reinício não repete nem perde** uma crônica cujas fontes ainda estão na retenção.
3. **Toda crônica aponta as suas fontes**, e cada fonte existe no log quando ela é escrita (B5).
4. **As histórias pela metade têm teto**, e passar dele é contado.
5. **O sidecar só lê o banco.** O mundo muda apenas pelo `RecordChronicle` aplicado no tick.

## Verification

- **Invariante 1:** jogos aleatórios com semente, no molde de `equivalence.rs`, comparados com um buscador ingênuo que testa todas as combinações. É o oráculo, e só existe no teste. Um caso com o teto baixado de propósito confere o subconjunto e o contador.
- **Invariante 2:** o mesmo jogo com reinícios e um rewind no meio.
- **Histórias plantadas:** um teste por padrão com a história, outro com o `unless` no meio, outro com o prazo vencido por um tick.
- **Custo:** ops por segundo do sidecar e pico de histórias pela metade no cenário `shard` do RFC-0022. O tick não pode mudar.
- **O que decide se valeu:** Clara lê, às cegas, dez pares de crônicas de uma mesma semana, a escolhida pela raridade e uma sorteada. Se preferir a escolhida em menos de sete, o §4 sai e fica a ordem de chegada.

## Rollout

1. **Fase 1:** `stories.toml`, o garimpo, os três padrões, as fontes em lista e os invariantes 1 a 4. Roda nos testes e num comando `uo-server --stories`, que lê um banco e imprime o que acharia, sem escrever no mundo.
2. **Fase 2:** a raridade do §4 no mesmo comando.
3. **Fase 3:** o `uo-server` liga o sidecar ao shard, e as crônicas viram livros. Mortes e violência entre pessoas entram pelo que se conta (§6).
4. **Depois, em outra RFC:** histórias feitas de histórias (Lyu 2025), e histórias pela metade como motivo para acordar uma mente (RFC-0018 §2).

## Alternatives rejected

- **Continuar com um `match` por op em Rust.** Cada história nova seria código com estado próprio, e a ligação entre fatos distantes continuaria de fora.
- **Consultas SQL de tempos em tempos.** Releem a semana inteira a cada volta, e "nada disso aconteceu no meio" vira uma junção difícil de ler e de testar.
- **Mandar o log do dia a um LLM.** Caro, sem garantia de fonte, e o resultado muda a cada chamada. O modelo serve para contar, não para achar.
- **Embutir o Winnow original.** É uma linguagem à parte, com sintaxe e interpretador próprios. A ideia cabe em TOML e numa máquina de estados pequena.
- **Achar arcos pela forma das opiniões** (`leong2022automated`). Precisa de um histórico de `Opinion` que o shard ao vivo ainda não produz. Pode entrar depois, como outra fonte de histórias.
- **Agrupar eventos por compressão** (`belbute2026plot`). Dispensa padrões, mas não diz por que um evento foi escolhido, o que o B5 pede.

## Open questions

*(Respondida em 2026-12-25: em mortes entre pessoas, o cronista escreve o que se conta, §6.)*

Para Clara:

1. **Uma falsificação só vira livro se alguém a denunciou, e quem mata continua sem nome?** *Sugestão:* sim às duas. O código de hoje nomearia o falsificador ("Secret Forgery Logged"). Os contos dizem em voz alta quem matou, mas o livro não diria (§1).
2. **Quem é o cronista, e onde os livros aparecem?** *Sugestão:* um personagem na praça de Rafdonia, com os livros ao lado dele.
3. **Os três padrões do §1 são as histórias que você quer ouvir primeiro?** E quais faltam?
4. **Três livros por dia** é pouco, muito ou certo?
