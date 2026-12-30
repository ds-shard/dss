# RFC-0044: O Minério dos Patamares, em Veios e em Corpos do Labirinto

- **Status:** Accepted (2026-12-23; §7 em 2026-12-24)
- **Amends:** [RFC-0028](0028-gathering-and-crafting.md) §1 e §2 (minério também sai de veios que o ciclo põe, e o que resta neles está no mundo) e §4 (na forja também se faz aço, de lingotes de ferro), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.3 (veios que vêm com o ciclo no 1º andar, e minério no saque das criaturas dele)
- **Amended by:** [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §1 e §6 (§1 a §7: de quatro para seis patamares de material)
- **Owner:** `uo-world` (`lodes.rs`: os veios do ciclo; `floor1.rs`: os números daqui; `harvest.rs`: a escavação; `loot.rs`: o saque; `alloys.rs`: o aço), `uo-ecsr` (`DecayCorpse` também recolhe um veio)
- **Depends on:** RFC-0008 (op-log), RFC-0021 (tipos de item), RFC-0028 (mineração, fundição e forja), RFC-0033 §3.3 (o metal de cada rocha e o mithril do Castellan) e §7 (os quatro metais), RFC-0043 §5 (o andar se renova com o ciclo)

## Context

Fundir e forjar aço, lythinium, irídio e mithril já funcionava, mas nenhum jogador conseguia o minério deles. O dono disse em 2026-12-23 onde ele se acha: **"em veios do labirinto e como drops, também"**. Só isso é dele.

Os números de Clara, provisórios, estão na RFC-0033 §3.3: que metal cada rocha guarda, o ferro de quem não alcança o mínimo do metal e o mithril do Castellan. Eles não bastavam no 1º andar de então, um ponto do mapa de Britain: das poucas rochas a até 40 tiles do centro, só duas foram alcançadas a pé (busca de 2026-12-23), e as duas dão ferro. Esta RFC põe veios nele e minério nos corpos. Tirando a frase do dono, que é a primeira do §1, **toda regra e todo número desta RFC é provisório**: foi escolhido para implementar e pode mudar sem outra RFC.

## Decision

> Emendada por [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §1 e §6 (§1 a §7), aceita em 2026-12-30, ainda não feita: de quatro para seis patamares de material.

1. **O minério dos patamares sai de veios do Labirinto e do corpo das criaturas de lá.** A ilha só dá ferro.
2. **O ciclo põe veios no 1º andar, como põe as criaturas** (RFC-0043 §5). O que sobrou dos veios do ciclo anterior some quando o novo começa. Um veio esgotado some e não volta até o ciclo seguinte.
   - 4 veios por ciclo. Os metais seguem a tabela da rocha do 1º andar (RFC-0033 §3.3) sem o ferro, o que hoje dá 3 de lythinium e 1 de irídio. Eram 8 quando havia 4 de aço.
   - Um veio de lythinium guarda 3 a 5 minérios e um de irídio 2 a 3.
   - Cada veio fica numa câmara só dele, sorteada a partir do tick em que o ciclo começou entre os 16 ninhos e as 4 câmaras de cristal da RFC-0045, num tile livre de outros itens e alcançável a pé desde o meio da câmara. As quatro câmaras vazias dos cantos e o Salão do Monumento não têm veio.
3. **Um veio se cava como a rocha**: a mesma ferramenta, o mesmo cursor, o mesmo golpe e o mesmo teste de Mining, um minério por acerto. Quem está abaixo do mínimo do metal tira ferro, como na rocha, e o veio perde a unidade. Ninguém consegue levantar um veio.
4. **O que resta num veio está no mundo.** O veio é um item, e a quantidade dele é o minério que resta: um reinício no meio do ciclo o encontra como estava. O banco da rocha continua fora do mundo (RFC-0028), porque enche de novo e ninguém o vê. O veio não enche, e todos veem quem chegou primeiro.
5. **As criaturas do 1º andar deixam minério no corpo**, pelo mesmo saque das Pedras Mágicas.
   - Goblin, gnomo, ghoul e lobo-lâmina têm 10% de chance de deixar 1 ou 2 minérios de ferro.
   - O Deathfiend sempre deixa 2 a 4 de lythinium.
6. **O veio é uma rocha (`0x1775`) na cor do metal**, a mesma do minério e do lingote. Um clique mostra o nome ("lythinium vein"). No tiledata do cliente a rocha não bloqueia o passo.
7. **O aço é uma liga, nunca um minério** (o dono, 2026-12-24: "aço deveria ser uma liga de metais e não um minério"). Nenhuma rocha, veio ou corpo dá aço.
   - Faz-se numa forja, com dois cliques nos lingotes de ferro: cada 2 lingotes de ferro e 1 tora da mochila, queimada até virar carvão, dão 1 lingote de aço, tantos quantos os dois permitirem. A receita é provisória.
   - Um só teste da perícia Fundição de Aço vale para o lote, de 20,0 a certo em 70,0, a faixa do aço na forja. A falha perde metade do que entrou. Abaixo de 20,0 ninguém tenta, e nada se perde.
   - Um mundo salvo antes desta regra pode ter minério e veios de aço: o minério ainda se funde, e os veios somem no ciclo seguinte.

## Consequences

- O minério dos corpos cresceu com os ninhos da RFC-0045 §3: os 228 comuns deixam cerca de 34 de ferro por ciclo, quando antes os 23 deixavam 3 ou 4.
- Os veios de um ciclo rendem cerca de 12 minérios de lythinium e 2 ou 3 de irídio.
- Uma armadura de placas de aço pede 100 lingotes: 200 de ferro e 100 toras. Quem forja precisa de um minerador e de um lenhador, e o primeiro patamar acima do ferro não depende do Labirinto.
- Um minerador fraco pode gastar em ferro um veio raro. É a regra da rocha, mas aqui o veio não enche de novo.
- Cavar grava dois comandos no op-log: `ConsumeItem` tira a unidade do veio, e `Gather` a põe na mochila. Nenhum comando novo foi criado. `DecayCorpse`, que só recolhia corpos, passa a recolher também um item de peso fixo. Um op-log gravado antes desta RFC não tem veios, e o replay dele não muda.
- Um mundo que já tem um ciclo em andamento só ganha veios no ciclo seguinte.

## Alternatives rejected

- **Aço de ferro com outro metal do jogo.** Os que existem (lythinium, irídio, mithril) são patamares acima dele, e o primeiro passaria a depender do segundo.
- **Só a rocha do mapa.** No 1º andar de então, a que se alcançava perto do centro só dava ferro. No mapa da RFC-0045, as câmaras não têm rocha, só os túneis.
- **Veios do ciclo como bancos, fora do mundo.** Um reinício encheria todos no meio do ciclo, e o cliente não teria o que mostrar.
- **Recusar quem está abaixo do mínimo**, em vez de dar ferro. Seriam duas regras para o mesmo gesto.
- **Pôr outro veio quando um se esgota.** O minério de um ciclo deixaria de ter fim.
