# RFC-0048: Ameaça e Como as Criaturas Lutam (pt-BR)

- **Status:** Proposed (2026-12-24)
- **Amends:** [RFC-0020](0020-reflexes.md) §5 (a criatura agressiva acordada escolhe entre quem ela vê, não o último que chegou), [RFC-0023](0023-combat-and-death.md) §4 (a criatura que luta pode trocar de alvo, e a que perde o alvo procura outro)
- **Owner:** `uo-world` (`threat.rs`, `fight_numbers.rs`, `combat.rs`)
- **Depends on:** RFC-0008 (op-log), RFC-0020 (reflexos), RFC-0023 (combate), RFC-0033 §5 (camada 0: combate síncrono), RFC-0041 §3 (`Taunt`, `Grapple`)

## Context

O dono pediu em 2026-12-24: "Comece a implementação do combate dos npcs; deve ser fluido e natural; inimigos e players devem ter um stat de Ameaça (para os mobs decidirem quem irão priorizar, além de outros fatores possíveis [como ser um spellcaster p. ex]".

Até aqui uma criatura atacava o último jogador que chegou perto, ficava nele até o fim, não importava quem a ferisse, e quando ele caía ficava parada até alguém se mexer. `Taunt` era a única coisa que a fazia mudar de alvo.

São do dono o stat, que ele exista dos dois lados e que o conjurador conte. O resto é **provisório**, escolhido ao implementar, e pode mudar sem outra RFC. Todos os números estão em `crates/uo-world/src/fight_numbers.rs`.

## Decision

### 1. Ameaça é um stat de todo móbile, lido e nunca guardado

`threat_of(mobile)` diz o quanto alguém é perigoso, com a mesma conta para jogador, criatura e animal de estimação:

- **golpes:** o dano que dá em 10 s, pela arma, perícia, Tactics, Força e velocidade;
- **magia:** o dano de 2 conjurações da melhor essência que ainda tem poder de alma para usar;
- **corpo:** 1 ponto a cada 10 pontos de vida máximos e 1 a cada 4 de armadura.

Alguém novo de mãos vazias fica perto de 15; um mestre de alabarda em placas passa de 100. Como vem do que a pessoa é e veste, a Ameaça muda na hora em que ela troca de arma, e nada precisa ser salvo nem migrado. Ela não segue nenhum id de perícia do catálogo da [RFC-0046](0046-original-skills-catalog.md) além do da arma empunhada.

Quem examina alguém (`scrutinize`, RFC-0041 §3) lê a Ameaça dele, a própria inclusive.

### 2. O que mais pesa na escolha

A criatura quer mais quem tem mais pontos:

| Fator | Pontos |
| :--- | :--- |
| Ameaça | o stat |
| Rancor | 2 por 1% da vida dela que a pessoa tirou, 60 por uma provocação, 15 por um agarrão; some em 20 s se nada o alimenta |
| Curar o alvo dela | metade do que os mesmos pontos de vida valeriam em dano |
| Ter conjurado nos últimos 10 s | até 40, conforme a astúcia |
| Estar quase caindo (menos de 30% da vida) | até 20, conforme a astúcia |
| Distância | −8 por tile |
| Aglomeração | −12 por criatura já naquele alvo além da terceira |

A **astúcia** vem da Inteligência (2% por ponto, de 20% a 100%): um ghoul vai em quem o fere, e o Castelão vai no conjurador e no curandeiro que derruba o grupo.

### 3. Quem pode ser alvo

- Uma criatura **agressiva** escolhe entre os jogadores a até 8 tiles e quem mais ela tem rancor a até 12. Uma **calma** só briga com quem lhe deu motivo.
- Ela não ataca quem não vê: atrás de parede, escondido, desmaiado, morto ou fora do jogo.
- Guardas, animais tímidos e animais com dono não escolhem: vão em quem foram mandados ou não lutam. Um animal que guarda o dono ataca, de quem luta com ele, quem tem mais Ameaça.

### 4. Quando ela troca

- Duas vezes por segundo, cada criatura em seu próprio tick, ela procura alguém que valha 15 pontos a mais que o alvo atual. Quem trocou fica no novo alvo por 2 s, para não ficar indo e voltando.
- Quem é provocado (`Taunt`) fica em quem provocou por 6 s, façam os outros o que fizerem.
- Quando o alvo cai, some ou foge, ela pega o próximo no mesmo instante.

## Invariants

1. A Ameaça é uma leitura do mundo: não é salva, não é comando e não entra no op-log. O que a criatura decide com ela é um `Attack`, então o replay nunca a calcula.
2. O rancor é estado do planejador, como os tempos de golpe (RFC-0023 §3): um reinício o esquece.
3. O custo por tick segue as criaturas que lutam, nunca as que existem.

## Alternatives rejected

- **Um componente `Threat` salvo:** seria a segunda cópia do que a arma, as perícias e a vida já dizem, e teria de ser refeito a cada mudança delas.
- **Só uma tabela de dano por criatura, como nos MMOs:** faz do dano o único motivo. O dono pediu um stat da pessoa e outros fatores.
- **Sortear o alvo:** troca de alvo sem motivo que o jogador possa ler parece defeito.

## Follow-ups

- Criaturas que conjuram: nenhuma conjura hoje, então o fator de conjurador só pesa contra jogadores.
- Facções de criaturas que lutam entre si: a Ameaça delas já serve para isso.
