# RFC-0050: Medir se um Coletivo Age como Um (pt-BR)

- **Status:** Proposed (2026-12-24, revista em 2026-12-25)
- **Owner:** `uo-world` (`emergence.rs`: leitura do log e medida), `uo-server` (o comando)
- **Depends on:** [RFC-0006](0006-design-pillars.md) (B2, B5), [RFC-0008](0008-op-log-ledger.md) (o op-log), [RFC-0018](0018-minds-off-the-tick.md) §6 (coletivos e seus agregados)
- **Origin:** canal Labs, cards [`rosas2020reconciling`](../research/05-info-theory-and-agency/rosas2020reconciling.md) e [`riedl2026emergent`](../research/05-info-theory-and-agency/riedl2026emergent.md); desenho em [o mundo social](../design/social-world.md) §1 e §4

## Context

O pilar B2 diz que uma guilda é um actante, e não uma lista de membros. Hoje isso é uma afirmação: nada no projeto distingue uma guilda que age como um corpo de um grupo com nome em comum. A issue [#212](https://github.com/ds-shard/dss/issues/212) prevê "emergence of new institutions" nas mentes, e quem a implementar vai precisar dizer quando uma apareceu.

Rosas e colegas (2020) propõem uma conta. Com `X_j` o que cada membro faz e `V` o que o grupo faz:

```
Ψ = I(V agora; V depois) − Σ_j I(X_j agora; V depois)
```

`Ψ > 0` quer dizer que o grupo prevê o próprio futuro melhor do que a soma do que cada membro prevê. O card do Labs sugere ler assim: guilda com `Ψ > 0` é real, grupo sorteado não.

### Essa leitura está errada, e dá para mostrar

Em 2026-12-24 simulamos quatro grupos de 8 pessoas, com 60 repetições de cada, em que sabemos a resposta. `V` é a média do grupo.

| Grupo | O que acontece nele | Ψ mediano (400 amostras) | Quantas vezes `Ψ > 0` |
| :--- | :--- | ---: | ---: |
| Sozinhos | ninguém influi em ninguém | **0,26** | **60 de 60** |
| Imitam | cada um segue a média do grupo | −0,59 | 0 de 60 |
| Mesma crise | não se falam, mas sofrem o mesmo evento | −7,20 | 0 de 60 |
| Compensam | uns cobrem os outros e o total se mantém | 0,37 | 60 de 60 |

O sinal de Ψ aprovaria oito desconhecidos e reprovaria uma guilda unida. As duas falhas têm explicação:

- A média de gente independente já prevê a si mesma melhor do que cada um a prevê. Isso basta para `Ψ > 0`.
- O que os membros têm em comum é descontado uma vez por membro. Os autores avisam disso ("double-count redundancy") e dizem que um Ψ negativo não prova nada. [Um trabalho de 2026](https://arxiv.org/abs/2601.00013) mostra que o desconto cresce com o tamanho do grupo.

Riedl (2026) contorna o problema comparando com o mesmo grupo embaralhado. É o que esta RFC adota.

### O que existe para medir

No mundo que o shard constrói (confirmado pelo dono em 2026-12-25, na linha de [o mundo social](../design/social-world.md) §1 e §4), **as pessoas mantêm opiniões umas das outras, pertencem a vários grupos ao mesmo tempo, e as cidades reúnem jogadores, NPCs e instituições** (guildas, templos, mercados, guarnições, a Coroa). O `uo-ecsr` e o op-log já suportam tudo isso — `Collective`, `CollectiveMember` não-exclusivo e `Opinion` já existem no modelo e são gravados no log (`SetSocialRelation`). Medir um grupo por vez, como se cada pessoa tivesse um só, erra num mundo assim; a §3 corrige.

- **Na fiação de hoje do shard ao vivo:** já existem a Coroa de Rafdonia (`taxes.rs`), as cidades com seus moradores de posto (`gossip.rs`, RFC-0038 §7) e todo `Strike` aceito no op-log. As opiniões ao vivo entre moradores, jogadores e instituições e o pertencimento múltiplo nas cidades ainda estão entrando no `uo-world`; os parties não são gravados (RFC-0030) e os agregados só são recalculados quando existe alguma mente.
- **Nos experimentos, já completo:** as cenas do [experimento 0001](../experiments/0001-sociotechnical-assemblages.md) já exercitam coletivos, membros múltiplos e opiniões no mesmo op-log.

## Decision

### 1. A pergunta é "diferente do acaso?", e não "maior que zero?"

O Ψ de um grupo é comparado com o de 199 versões embaralhadas dele. Em cada uma, a série de cada membro gira no tempo por um deslocamento sorteado: todos mantêm o próprio ritmo e perdem a ligação com os outros. `V` é recalculado a partir das séries giradas.

| Resultado | Veredito | Em palavras |
| :--- | :--- | :--- |
| Ψ acima de quase todos os embaralhados | **complementar** | uns cobrem os outros; o todo faz o que ninguém faz sozinho |
| Ψ abaixo de quase todos | **uníssono** | andam juntos, no mesmo rumo |
| No meio | **soma** | é só a soma das pessoas |

"Quase todos" é `p ≤ 0,005` de cada lado. Com essa regra, os mesmos grupos simulados dão:

| Grupo | 100 amostras | 400 amostras | 1.600 amostras |
| :--- | :--- | :--- | :--- |
| Sozinhos | soma 60 de 60 | soma 60 de 60 | soma 58, complementar 2 |
| Imitam | uníssono 52, soma 8 | uníssono 60 de 60 | uníssono 60 de 60 |
| Mesma crise | uníssono 60 de 60 | uníssono 60 de 60 | uníssono 60 de 60 |
| Compensam | complementar 60 de 60 | complementar 60 de 60 | complementar 60 de 60 |

### 2. Andar junto não é o mesmo que ser um grupo

A linha "Mesma crise" mostra o limite que sobra: oito vizinhos fugindo do mesmo miasma parecem uma guilda. Por isso todo **uníssono** passa por uma segunda comparação, com 99 grupos do mesmo tamanho sorteados entre quem esteve no mesmo lugar e na mesma hora. Ele só continua uníssono se o Ψ dele ficar abaixo do de todos os sorteados (`p ≤ 0,01`). Senão, o veredito vira **mesma causa**.

Simulamos também isto: 8 pessoas a medir e 80 passantes, 400 amostras, 60 repetições.

| Grupo medido | Continua uníssono |
| :--- | ---: |
| Guilda que se imita, na crise | 60 de 60 |
| Guilda que se imita, sem crise | 60 de 60 |
| Desconhecidos na mesma crise | 0 de 60 |
| Desconhecidos sem crise | 0 de 60 |

A comparação precisa de **dez passantes por membro**. Em 600 grupos de desconhecidos numa crise, 33 passaram por uníssono com três passantes por membro, 22 com cinco e 8 com dez. Com menos de dez, o relatório diz "uníssono, sem comparação".

Como uma pessoa pode pertencer a vários grupos ao mesmo tempo (por exemplo, a uma cidade, a uma guilda e a uma instituição), os passantes de um coletivo `G` são sorteados entre quem esteve no mesmo lugar e na mesma hora **sem pertencer a `G`** — mesmo que pertençam a outros grupos ou à mesma cidade. Quando `G` vive dentro de uma cidade, isso separa o que é agir como `G` do que é apenas dividir a mesma cidade com os demais. Não separa quando parte de `G` age junto por causa de *outro* grupo, e disso cuida a §3.

### 3. Vários grupos, gente diferente e instituições

Cada uma dessas três coisas engana a conta das §§1 e 2, e cada uma tem uma regra. As colunas dizem quantos de 60 grupos **de desconhecidos** saem em uníssono, com 400 e com 1.600 amostras:

| O que engana | Sem a regra | Com a regra |
| :--- | :--- | :--- |
| 4 dos 8 membros também são de uma guilda unida | 5 e 6 | 1 e 0 |
| 5 dos 8 também são da guilda | 14 e 38 | 0 e 0 |
| Uma instituição de 4 pessoas é membro, e 2 delas também | 8 e 54 | 0 e 0 |
| As 4 também são membros | 46 e 60 | 0 e 0 |
| Moradores comparados com jogadores, que sentem menos a crise | 55 e 49 | 1 e 0 |

1. **União emprestada.** Para cada outro coletivo que divide dois membros ou mais com o medido, um uníssono é refeito sem os membros em comum, e sem gente do outro entre os passantes. Se some, o veredito é **mesma causa**, com o nome do outro coletivo. Se sobram menos de 3, é "não dá para separar de" e o nome. Um grupo unido de verdade resiste: com 5 dos 8 em comum, continua uníssono em 55 de 60 com 400 amostras e em 60 de 60 com 1.600.
2. **Cada pessoa conta uma vez.** Uma instituição entra como um membro, e a série dela é a média da sua gente, sem quem já está no grupo por conta própria ou por outra instituição. Se não sobra ninguém, ela sai da conta. O mesmo vale para instituições dentro de instituições.
3. **Passantes do mesmo tipo.** Os grupos sorteados têm a mesma composição do medido: tantos jogadores, tantos moradores, e para cada instituição a média de tantos passantes quantas pessoas ela tem.

A primeira regra só vale para o uníssono. Tirar gente de um grupo em que uns cobrem os outros o desfaz, mesmo que ele seja real, então o **complementar** só ganha um aviso de quais membros são também de outro coletivo.

A terceira tem um custo: uma guilda de 8 jogadores pede 80 outros jogadores no mesmo lugar, e o shard mira uns 100 ao todo. Para guildas só de jogadores, a resposta comum será "uníssono, sem comparação".

### 4. O que se mede

Um coletivo pode misturar **jogadores, NPCs e instituições** (coletivos aninhados, B2), e o mesmo actante pode pertencer a vários coletivos ao mesmo tempo. Cada coletivo `G` é medido sobre o seu próprio conjunto de membros, com as regras da §3:

| Medida | O que cada membro faz (`X_j`) | O que o grupo faz (`V`) | Quem cobre |
| :--- | :--- | :--- | :--- |
| `lacos` | soma das opiniões dele sobre os outros membros **de `G`** | a média | jogadores, NPCs e instituições (medida principal na cidade; o experimento 0001 já grava opiniões, e o shard ao vivo entra assim que as gravar) |
| `esforco` | dano que causou na janela, dos `Strike` | a média | combatentes (jogadores e NPCs; funciona ao vivo hoje) |

`V` é sempre calculado das próprias séries, porque a conta exige que o todo dependa só das partes. O `cohesion` do componente não serve: ele mistura alianças, hostilidades e o número de membros.

- **Janelas de 15 s (provisório).** Em `esforco`, contam só as janelas em que todos os combatentes medidos estão no mundo (jogador offline não bate e geraria zeros falsos). Em `lacos`, instituições não ficam offline e as opiniões persistem no op-log, então a série corre sobre os ticks ativos do coletivo sem descartar janelas por causa de membros institucionais.
- **Pertencimento múltiplo:** entrar ou sair de *outro* grupo não quebra a série de `G`; só uma troca de membros **de `G`** encerra a série e começa outra.
- **Menos de 400 janelas, ou menos de 3 membros com séries que variam, dá "sem dados".** São 1h40 juntos. O programa diz isso em vez de arriscar um veredito.
- As séries viram postos antes da conta, para que um golpe enorme ou uma única opinião extrema não decida sozinho.

### 5. É um instrumento, e não uma regra do jogo

`uo-server --emergence <banco>` lê o op-log somente para leitura e imprime, por grupo: o veredito, Ψ, a faixa dos embaralhados e o número de janelas. Aceita um coletivo do mundo ou uma lista de personagens. A semente do embaralhamento sai no relatório.

**Nada no mundo lê o resultado.** Ele não promove mentes, não dá título e não aparece ao jogador. Se um dia aparecer, será por outra RFC, com um sinal que o jogador entenda (B5).

## Invariants

1. **A medida nunca escreve** no banco nem no mundo.
2. **O mesmo banco e a mesma semente dão o mesmo relatório.**
3. **Desconhecidos não viram coletivos:** depois das duas comparações e das regras da §3, no máximo 5% dos grupos simulados sem ligação entre si terminam em "uníssono" ou "complementar", vivam ou não a mesma crise, e pertençam ou não a outros coletivos. "Soma" e "mesma causa" são as respostas certas para eles.
4. **Falta de dados tem nome próprio** e nunca vira "soma".
5. **Ninguém conta duas vezes** na mesma medida.

## Verification

- Os grupos simulados viram testes, com as faixas das tabelas acima. Eles são mais simples do que gente jogando: provam que a conta não se engana no caso fácil, e não que acerta no difícil.
- No experimento 0001, uma guilda do cenário do miasma é medida contra grupos sorteados do mesmo distrito.
- Um grupo plantado no `HeadlessShard`, em que três combatentes se revezam para manter o dano, tem de dar "complementar" pelo `esforco`.

## Rollout

1. **Fase 1:** a conta, as duas comparações, as regras da §3 e os grupos simulados. Sem banco.
2. **Fase 2:** as séries do op-log e o comando `uo-server --emergence`, já com **`lacos` e `esforco`** (ambos leem comandos que já existem no op-log: `SetSocialRelation(Opinion)` e `Strike`). `lacos` começa pelo experimento 0001, onde a conta ainda não foi rodada, e passa a medir cidades, guildas e instituições ao vivo assim que o shard gravar opiniões; `esforco` roda ao vivo de imediato.
3. **Fase 3:** validação num log de shard ao vivo com cidades mistas (jogadores, NPCs, instituições) e pertencimento múltiplo, ajustando o tamanho da janela e o pool de passantes com dados reais.

*Sugestão de ordem:* aceitar a decisão agora e fazer as fases 1 e 2 antes da #212, para que ela não adote `Ψ > 0` e já tenha `lacos` e `esforco` prontos desde o início.

## Alternatives rejected

- **`Ψ > 0`, como no card.** Aprova desconhecidos (primeira tabela).
- **Só olhar o `cohesion`.** Diz o quanto se gostam, e não se agem juntos.
- **Corrigir o desconto repetido dentro da fórmula** (o trabalho de 2026). Pede escolher uma definição de redundância, e o custo cresce com o grupo. Comparar com embaralhados resolve o que precisamos sem essa escolha.
- **Descontar de cada série a média dos passantes**, em vez de sortear grupos deles. Num teste à parte, que não está no script, o próprio desconto liga os membros entre si, e com 1.600 amostras até desconhecidos saem em uníssono, 60 de 60.
- **Dar cada pessoa a um só grupo**, o principal dela. Evitaria a união emprestada, mas contraria o mundo: pertencer a vários é o normal.
- **Correlação média entre os membros.** Mais simples, e acharia o uníssono. Não vê o caso "compensam", o mais interessante: num grupo bem dividido, os membros parecem não ter relação.
- **Perguntar a um LLM se o grupo é unido.** Não se repete e não se confere.

## Open questions

*(Resolvido em 2026-12-25: cidades e coletivos reúnem jogadores, NPCs e instituições, com opiniões mútuas e pertencimento a vários grupos — portanto a medida cobre todos eles, no relatório offline da §5.)*

Para Clara:

1. **O que você quer reconhecer num coletivo?** *Uníssono* é a tropa que marcha junta, *complementar* é a companhia em que cada um cobre o outro. *Sugestão:* os dois contam como coletivo, com nomes diferentes.
2. **Depois de confiável, um grupo reconhecido deveria ganhar algo no mundo**, como um nome na crônica ([RFC-0018](0018-minds-off-the-tick.md) §7) ou uma mente própria?
3. **De onde vem a opinião de um jogador?** A de um morador ou de uma instituição pode ser gravada; a de um jogador está na cabeça dele. *Sugestão:* em `lacos`, os jogadores são só alvo das opiniões, e o que eles fazem conta em `esforco`. Ninguém adivinha o que um jogador sente.

## Como a simulação foi feita

[`scripts/research/emergence_null.py`](../../scripts/research/emergence_null.py) refaz todas as tabelas, com sementes fixas, em cerca de cinco minutos com 4 núcleos. Pede o `numpy` e não roda no CI.

8 membros, 200 passos descartados, ruído normal `e` de desvio 1, `m` a média do grupo no passo anterior:

- Sozinhos: `x = 0,9·x + e`
- Imitam: `x = 0,9·(0,5·x + 0,5·m) + e`
- Mesma crise: `d = 0,9·d + ruído`; `x = 0,9·x + 0,5·d + e`
- Compensam: `v = 0,9·m + 0,3·ruído`; `x = 2e − média(2e) + v`

Na segunda comparação, os 88 sofrem a mesma crise `d` (peso 0,5, ou 0 sem crise), e só a guilda se imita. Na contagem de passantes por membro, o peso é 0,8, com 300 grupos de 400 amostras e 300 de 1.600.

Na §3, quem está em dois grupos imita a média das duas médias. A crise pesa 0,8 para os moradores e 0,2 para os jogadores; sem a regra, os passantes são 80 de cada, e com ela, só os 80 moradores.

Ψ com atraso de um passo, séries convertidas em postos e depois em escores normais, informação `−½·ln(1 − r²)` em nats, 199 giros de 20 a T−20 passos.
