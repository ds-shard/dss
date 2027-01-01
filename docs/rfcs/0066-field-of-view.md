# RFC-0066: Campo de Visão: Só se Vê para Onde se Olha (pt-BR)

- **Status:** Accepted (2026-12-30; proposed 2026-12-28)
- **Amends:** [RFC-0014](0014-mobiles-in-view.md) §2 e invariante 1 (estar no alcance da visão não basta para ser mostrado), [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §2 (antes da nitidez vem a pergunta se a pessoa é vista), [RFC-0038](0038-knowledge-gossip-and-names.md) §6 (jogador que olha para o outro lado não é testemunha)
- **Owner:** `uo-world` (`field_of_view.rs`), `dss-client` (`Dss/Sight/`, a parte de desenhar)
- **Depends on:** [RFC-0017](0017-shard-client.md) (capacidades), [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §1 (portas e pilhas), [RFC-0065](0065-parametric-bim-lite-buildings.md) (parede de prédio vivo)

## Context

O shard manda a cada jogador todo mundo num raio de `DEFAULT_AOI_RANGE` (36 tiles): quem está às costas dele, dentro de uma casa ou atrás do muro da cidade. A RFC-0041 já faz de quem está longe, no escuro, uma silhueta, e a RFC-0065 faz o mesmo com quem está atrás de parede de prédio vivo. Ninguém deixa de aparecer.

A referência é a visão do *Project Zomboid*:

| O que o Zomboid faz | No shard, antes desta RFC |
| :--- | :--- |
| Só se vê o que está num cone à frente: 144° para quem está a pé, descansado e de dia | Não há cone |
| Em volta, a 3,5 tiles, percebe-se quem está perto, mesmo pelas costas, se nada sólido estiver no meio | Não há |
| Parede e carro tapam. Janela, não | Só parede de prédio vivo muda o desenho, e para silhueta |
| Escuro, cansaço e bebida estreitam o cone ou encurtam a percepção | O escuro encurta a nitidez |
| Quem sai da vista some aos poucos | Não há |
| O chão fora da vista escurece, e o nunca visto é preto | Não há |
| O lugar já explorado é lembrado | Não há |
| Traços mudam a visão: olho de águia abre o cone para 180°, ouvido bom leva a percepção a 6,5 tiles | Não há |

O dono já tinha anotado as duas metades disso em [`ideas.md`](../design/ideas.md) ("Fog of war"): percepção no servidor, memória do mapa por personagem.

## Decision

### 1. Quem decide o quê

| O servidor decide | O cliente desenha |
| :--- | :--- |
| Quem o jogador vê. Quem não é visto **não é mandado** | O chão mais escuro fora do cone e atrás de parede |
| O som e a voz de quem não é visto, sem nome nem lugar | Quem aparece e some aos poucos, em vez de num quadro só |
| A largura do cone e a distância da percepção | O preto do nunca visto e o cinza do já visto |

O cliente nunca recebe o que deveria esconder, então um cliente modificado não ganha nada. O chão e as paredes já estão nos arquivos dele: escurecê-los é estética.

### 2. A regra

Um jogador vê alguém que está no alcance da visão quando **uma** destas vale **e** nada tapa a linha entre os dois:

- **Cone:** a pessoa está a até 72° do rumo para onde ele olha (144° ao todo).
- **Percepção:** a pessoa está a até 3,5 tiles, em círculo, para qualquer lado.

Sempre vê a si mesmo, o seu grupo e os seus bichos, onde estiverem no alcance. Um fantasma vê todo mundo (RFC-0023 §6). Quem está escondido continua escondido.

**Não piscar.** Quem já está na tela só sai dela quando fica fora da metade da frente (90° para cada lado) e a mais de 4,5 tiles.

Os números são provisórios. A conta é inteira, sem raiz nem fração.

### 3. O que tapa a linha

A visão é pensada primeiro para o prédio intacto, que é só mapa e statics. O prédio vivo entra quando algo acontece nele.

| Tapa | De onde vem | Quando muda |
| :--- | :--- | :--- |
| Morro, parede, telhado e árvore do mapa | `ClientData::mobiles_see` (mapa e statics, já com o que o shard sobrepõe) | Quando o mapa muda |
| Pilha de pedra, barricada e porta fechada | `EcsrWorld::barrier_between` | Na hora, ao abrir ou quebrar |
| Parede e porta de prédio vivo | `structure_sight_between`, quando não passa nada | Quando a parede cai ou o portal abre |

Uma parede rompida abre a vista porque o prédio vivo responde no lugar dela. Para isso, quem acorda um prédio tem de tirar os statics dele do mapa que o shard lê; senão a parede desenhada continua tapando.

O que deixa passar **parte** da vista não esconde: encurta a nitidez, como já faz a janela de prédio vivo. A fumaça entra aí, como mais um fator por mil, quando existir.

### 4. O que o cliente recebe

| Situação | Pacote |
| :--- | :--- |
| Entra na vista | `0x78`, como quem chega |
| Anda ou vira, à vista | `0x77` |
| Sai da vista | `0x1D`, como quem vai embora |
| Anda fora da vista | nada |
| Fala fora da vista | a fala, de "a shape", sem `Serial` nem corpo |
| Luta ou faz barulho fora da vista | o som (`0x54`), sem a animação |
| Morre fora da vista | o grito e o corpo no chão |

`SessionState::in_sight` guarda quem está na tela de cada um. O shard olha de novo quando alguém anda ou vira, quando uma porta abre ou fecha, quando alguém morre ou volta à vida, e uma vez a cada 5 s, para o resto (uma pilha que cai, alguém que entra no grupo). Essa última volta é repartida pelos ticks dos 5 s, alguns jogadores em cada um: uma multidão que olhasse toda no mesmo tick o segurava (#621).

Isso serve a qualquer cliente: são os pacotes de sempre.

### 5. Ligado por padrão

`ShardConfig::field_of_view` é `true`, e `field_of_view = false` no `uo-server.toml` desliga. Desligado, o shard manda o mesmo de antes.

O dono decidiu em 2026-12-28 que a regra entra ligada, antes de medido o custo entre paredes (§ Rollout 3). Se ele pesar numa cidade cheia, a chave desliga sem mudar mais nada.

### 6. O que o cliente desenha

A capacidade é o bit **12** (`FIELD_OF_VIEW`). A um cliente que a tem, o shard com a regra ligada manda, logo depois da resposta das capacidades, `0xBF` `0x4E5C`, de 8 bytes:

| Campo | Tamanho | O quê |
| :--- | :--- | :--- |
| `cone` | `u16` BE | A largura do cone em graus, até 360. `0` é a regra desligada |
| `near` | `u8` | O raio da percepção, em meios tiles |

Hoje são sempre 144 e 7. Quando algo mudar a visão de um personagem (§ Rollout 6), o pacote vai de novo.

Com os dois números e a sua própria linha de visão sobre mapa, statics e portas, o cliente:

- escurece o chão que o personagem não vê, por baixo de nomes e falas, em 250 ms quando ele se vira;
- deixa clara até o alto a parede que se vê;
- mostra por 600 ms, onde foi visto pela última vez, quem o `0x1D` tira da vista, e o faz sumir nos 900 ms seguintes; essa lembrança não barra o caminho nem entra nas ações pelo teclado;
- não escurece nada para um fantasma.

Um cliente sem a capacidade joga do mesmo jeito, sem o chão escuro.

## Invariants

1. O jogador que tem alguém na tela recebeu o `0x78` dela desde a última vez que ela entrou na vista.
2. Com `field_of_view` ligado, posição, rumo, corpo, roupa e nome de quem não é visto não saem no fio.
3. A regra só lê o mundo. Ela escolhe pacotes, em quem se pode clicar e quem é testemunha; o que muda o mundo continua a ser um comando no op-log, e o replay não depende dela.

## Consequences

- Chegar pelas costas, emboscar atrás de uma porta e montar guarda em dupla passam a valer.
- Quem foge correndo deixa de ver quem o persegue a mais de 4,5 tiles, a menos que se vire.
- A vítima sabe quem a atacou pelas costas; quem olhava para o outro lado não é testemunha (RFC-0038 §6).
- Custa uma linha de visão por par de gente que se olha, a cada passo. O cone é conferido antes, porque é barato. O pior caso é uma multidão num campo aberto, em que todos veem quase todos:

| Todos juntos, em campo aberto (`uo-bench`, release) | Desligado | Ligado |
| :--- | ---: | ---: |
| 50 jogadores e 60 criaturas: tick médio / p99 | 3,2 / 5,4 ms | 4,7 / 8,8 ms |
| 120 jogadores e 60 criaturas: tick médio / p99 | 6,5 / 10,2 ms | 12,9 / 23,0 ms |
| 120 jogadores: thread do mundo | 12% de um núcleo | 26% de um núcleo |
| 120 jogadores: dados por jogador | 5,7 KiB/s | 4,1 KiB/s |

Entre paredes (`stand_in_land = true`, `uo-bench`, release, janela de 30 s, medição da #572):

| Entre paredes (`uo-bench`, release) | Desligado | Ligado |
| :--- | ---: | ---: |
| `floor1-nests` (100 jogadores, 16 ninhos): tick médio / p99 | 25,7 / 79,9 ms | 27,4 / 64,5 ms |
| `floor1-nests`: thread do mundo | 46,6% de um núcleo | 50,1% de um núcleo |
| `floor1-nests`: dados por jogador | 0,50 KiB/s | 0,30 KiB/s |
| `floor1-nests`: passos aceitos / criaturas lutando | 7.697 / 43,5 | 7.777 / 52,7 |

No `floor1-nests`, com os jogadores espalhados em 16 ninhos, a regra quase não pesa (+1,7 ms médio, +3,5 pontos de CPU) e reduz o tráfego em 40% (0,50 → 0,30 KiB/s).

Na cidade cheia ela passava do orçamento de 50 ms, até a #621. Mediana de três rodadas alternadas, na mesma máquina:

| `rafdonia-city` (120 jogadores, casas e paredes) | Desligado, antes | Ligado, antes | Desligado | Ligado |
| :--- | ---: | ---: | ---: | ---: |
| Tick médio / p99 | 34,3 / 88,1 ms | 97,8 / 835,6 ms | 15,1 / 24,1 ms | 28,2 / 48,1 ms |
| Ticks pulados em 30 s | 0 | 288 | 0 | 0 |
| Thread do mundo | 67% de um núcleo | 96% de um núcleo | 30% de um núcleo | 56% de um núcleo |
| Dados por jogador | 10,3 KiB/s | 4,9 KiB/s | 10,4 KiB/s | 6,2 KiB/s |
| RTT de passo p50 / p99 | 58 / 143 ms | 705 / 934 ms | 27 / 52 ms | 34 / 52 ms |

O que pesava não era só a visão. Perguntar o que alguém veste, ou o que há numa mochila, percorria o que todos no mundo vestem ou guardam. Cada passo já fazia isso, e a regra fazia de novo por cada um que entrava na vista. Agora a pergunta vai direto ao que é daquele personagem. O resto foi olhar menos: um passo pergunta cada linha uma vez para os dois lados e lê cada bloco do mapa uma vez, e a volta dos 5 s é repartida.

## Limites conhecidos

- Item no chão, corpo e porta continuam a aparecer no alcance todo, como lugares lembrados.
- Janela feita de statics tapa como parede quando o desenho dela é impassável; a de prédio vivo, não.
- As mentes (RFC-0018) e as criaturas ainda percebem em volta toda. Até isso mudar, uma mente sabe mais do que um jogador no mesmo lugar, o que a invariante 1 da RFC-0041 não quer.
- O cliente ainda não conta com a parede de prédio vivo ao escurecer o chão. E na beira do cone ou de uma parede a sua conta pode diferir da do shard num tile; quem aparece é sempre o shard quem diz.
- Um alvo já escolhido continua sendo atacado quando sai da vista.

## Rollout

1. **Servidor, ligado por padrão:** cone, percepção, paredes, voz e som. Feito.
2. **Cliente:** §6, com o chão escurecido e o aparecer e sumir aos poucos. Feito, visto com arte provisória; falta ver com a arte do jogo.
3. **Medir** entre paredes, com a chave ligada e desligada: `floor1-nests` da RFC-0022 e uma multidão na cidade. Feito (#572), e a cidade cheia corrigida até caber nos 50 ms do tick (#621).
4. **Memória do lugar explorado:** por personagem, no cliente primeiro, depois no mundo, com os mapas da Cartografia.
5. **Mentes e criaturas** pela mesma regra.
6. **O que muda a visão:** escuro, cansaço, raça, essência e perícia sobre os dois números do §2. A fumaça e o prédio que acorda entram com a parte da RFC-0065 que os traz.

## Alternatives rejected

- **Esconder só no cliente:** mais simples, e um cliente modificado vê tudo.
- **Silhueta em vez de sumir:** a silhueta conta onde a pessoa está, que é o que as costas não deveriam saber. Ela segue valendo para quem se vê longe, no escuro.
- **Cone pelo cursor do mouse:** no Zomboid quem mira vira o corpo. Aqui o rumo é um dos oito do personagem, que o servidor já conhece e os outros jogadores veem.
- **Conta com ângulo em ponto flutuante:** a regra é a mesma em inteiros.
