# RFC-0044: O Minério dos Quatro Metais, em Veios e em Corpos do Labirinto

- **Status:** Accepted (2026-12-23)
- **Amends:** [RFC-0028](0028-gathering-and-crafting.md) §1 e §2 (o minério que não é ferro sai de veios, e o que resta num veio está no mundo), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.3 (veios que vêm com o ciclo e minério no saque do 1º andar e da cidadela)
- **Owner:** `uo-world` (`veins.rs`: os veios; `floor1.rs`: todos os números; `harvest.rs`: a escavação; `loot.rs`: o saque), `uo-ecsr` (`DecayCorpse` também recolhe um veio)
- **Depends on:** RFC-0008 (op-log), RFC-0021 (tipos de item), RFC-0028 (mineração, fundição e forja), RFC-0033 §7 (os quatro metais), RFC-0043 §5 (o andar se renova com o ciclo)

## Context

Fundir e forjar aço, lythinium, irídio e mitril já funcionava, mas nenhum jogador conseguia o minério deles: a mineração só dá ferro. O dono decidiu em 2026-12-23 onde ele se acha: **"em veios do labirinto e como drops, também"**. Só isso é dele. Cada regra e número marcado como **provisório** foi escolhido para implementar e pode mudar sem outra RFC.

## Decision

1. **O minério dos quatro metais sai de veios do Labirinto e do corpo das criaturas de lá.** A mineração em Rafdonia continua a dar só ferro.
2. **Os veios vêm com o ciclo, como as criaturas do andar** (RFC-0043 §5). O que sobrou dos veios do ciclo anterior some quando o novo começa. Um veio esgotado some e não volta até o ciclo seguinte.
   - Provisório: o 1º andar recebe 6 veios de aço, com 8 a 12 minérios cada, e 2 de lythinium, com 3 a 5.
   - Provisório: irídio e mitril não têm veio no 1º andar. O mitril fica para os andares mais fundos.
   - Provisório: cada veio fica de 9 a 40 tiles do centro do andar, num tile sorteado a partir do tick em que o ciclo começou, livre de outros itens e alcançável a pé desde o centro. A distância mínima o mantém fora da área de chegada, do monumento, da fenda e dos portais.
3. **Um veio se cava como a montanha**: a mesma picareta ou pá, o mesmo cursor, o mesmo golpe de 1,6 s e um minério por acerto. Ninguém consegue levantá-lo.
   - Provisório: o teste de Mining usa a faixa de perícia do próprio metal, a mesma da fundição: aço 20 a 70, lythinium 45 a 90, irídio 70 a 105, mitril 85 a 120. Quem está abaixo do mínimo ouve que ainda não sabe cavar aquele metal, e não golpeia.
4. **O que resta num veio está no mundo.** O veio é um item, e a quantidade dele é o minério que resta: um reinício no meio do ciclo o encontra como estava. O banco do ferro continua fora do mundo (RFC-0028), porque enche de novo e ninguém o vê. O veio não enche, e todos veem quem chegou primeiro.
5. **As criaturas do Labirinto deixam minério no corpo**, pelo mesmo saque das Pedras Mágicas.
   - Provisório: goblin, gnomo, ghoul e lobo-lâmina têm 10% de chance de deixar 1 ou 2 minérios de aço.
   - Provisório: o Deathfiend sempre deixa 2 a 4 de lythinium, e o Bloody Castellan, 3 a 5 de irídio. Os cavaleiros de sangue continuam sem saque.
6. **Provisório: o veio é uma rocha (`0x1775`) na cor do metal**, a mesma do minério e do lingote. Um clique mostra o nome ("steel vein"). No tiledata do cliente a rocha não bloqueia o passo.

## Consequences

- Um ciclo rende cerca de 60 minérios de aço (120 lingotes, pouco mais que uma armadura de placas completa) e cerca de 11 de lythinium, contando o Deathfiend. O irídio só vem do Castellan.
- Cada minério pesa 12 pedras. Os 60 de aço somam 720, mais do que cabe numa mochila (550): ninguém leva tudo sozinho.
- Cavar grava dois comandos no op-log: `ConsumeItem` tira a unidade do veio, e `Gather` a põe na mochila. Nenhum comando novo foi criado. `DecayCorpse`, que só recolhia corpos, passa a recolher também um item de peso fixo. Um op-log gravado antes desta RFC não tem veios, e o replay dele não muda.
- Um mundo que já tem um ciclo em andamento só ganha veios no ciclo seguinte.

## Alternatives rejected

- **Minério colorido na rocha de Rafdonia, por sorte e perícia** (o ModernUO). A decisão do dono o põe no Labirinto.
- **Veios como bancos do shard, fora do mundo.** Um reinício encheria todos no meio do ciclo, e o cliente não teria o que mostrar.
- **Sortear de novo o lugar a cada veio esgotado.** O minério de um ciclo deixaria de ter fim.
