# RFC-0043: Ferreiro, Templo, Trocas, Quedas e a Saída da Cidadela

- **Status:** Accepted (2026-12-22)
- **Amends:** [RFC-0019](0019-creatures-that-wander.md) §3 (num andar do Labirinto, o spawner não repõe ninguém), [RFC-0027](0027-notoriety-and-guards.md) §3 (o grupo saqueia sem crime quem deixou), [RFC-0029](0029-poison-and-paralysis.md) §2 (o veneno que zera os pontos de vida de um explorador o desmaia), [RFC-0030](0030-secure-trade-and-parties.md) §1 e §3 (um recipiente oferecido pode ser aberto; quem desmaia sai da troca; o grupo saqueia quem deixou e vê o vigor e a mana dos seus), [RFC-0032](0032-taming-pets-and-mounts.md) §3 (um desmaiado não dá ordem a bicho, e bicho nenhum ataca um desmaiado), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.3 e §6 (criaturas do andar só no início do ciclo; a cidadela termina com um portal de saída; toda queda é desmaio)
- **Amended by:** [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §5 (§3: sem carga, a queda abre a contagem regressiva em vez da morte na hora), [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §3 e §4 (§1: a essência de senhor de andar não sai, e a de guardião pode ser sacrificada), [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §2 (§4: o ferreiro não mexe na integridade de peça indestrutível), [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §4 (§6: a barreira e a saída da cidadela valem para todas as fendas)
- **Owner:** `uo-world` (`inn_temple.rs`, `trade.rs`, `poison.rs`, `rift.rs`, `portals.rs`, `creatures.rs`, `chemistry.rs` e o ofício do ferreiro), `uo-ecsr` (comandos e componentes), `uo-db` (códigos novos)
- **Depends on:** RFC-0008 (op-log), RFC-0026 (moradores), RFC-0033 (o Labirinto, as cargas e as Pedras Mágicas)

## Context

O dono respondeu em 2026-12-22 às perguntas de jogo que travavam #269, #273 e #276, e às que ficaram abertas depois do 1º andar e da Cidadela Sangrenta. Esta RFC guarda as respostas. O que ele não disse, e foi preciso escolher para implementar, está marcado como **provisório** e pode mudar sem outra RFC.

## Decision

> Emendada por [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §5 (§3), aceita em 2026-12-30, ainda não feita: sem carga, a queda abre a contagem regressiva em vez da morte na hora.

> Emendada por [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §3 e §4 (§1), aceita em 2026-12-30, ainda não feita: a essência de senhor de andar não sai, e a de guardião pode ser sacrificada.

> Emendada por [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §2 (§4), aceita em 2026-12-30, ainda não feita: o ferreiro não mexe na integridade de peça indestrutível.

> Emendada por [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §4 (§6), aceita em 2026-12-30, ainda não feita: a barreira e a saída da cidadela valem para todas as fendas.

1. **O Templo tira uma essência e a destrói.** O preço é o da recuperação de carga: `100 × 2^N` Pedras Mágicas. O poder de alma que ela custava volta; a essência não.
   - Provisório: `N` conta as essências que o Templo já tirou daquele explorador, à parte das cargas recuperadas (`temple_recoveries`). Um serviço não encarece o outro.
   - Provisório: o explorador diz "remove" a até 4 tiles de um sacerdote e ouve o preço e o que pode ser tirado. A essência só sai quando ele diz também o número que usa para conjurá-la ("remove 0"), para ninguém a perder por uma palavra solta.
2. **Um recipiente oferecido numa troca pode ser aberto pelos dois.** O duplo clique de qualquer um dos dois mostra a ambos o que há nele, e em um recipiente dentro dele. Continua valendo que só o dono tira algo de lá, que nada ali pode ser usado, e que uma mudança lá dentro limpa as duas caixas de aceite.
3. **Qualquer ponto de vida zerado é desmaio.** Um explorador que chega a 0 cai como na RFC-0033 §6, seja a causa um golpe, veneno ou outra: gasta uma carga e fica `Downed`, ou, sem carga, morre de vez. Quem desmaia deixa de estar envenenado. Quem o envenenou, se for conhecido, é a causa da queda.
   - Provisório: enquanto está desmaiado, o explorador não recupera vida, vigor nem mana, não usa bandagem, poção nem comida, e nenhum golpe, conjuração ou cura o atinge. Só a execução, um resgate ou o relógio mudam isso.
   - Provisório: ele também não faz mais nada que peça estar de pé: pegar ou largar um item, vestir, comprar, vender, trocar, fabricar, coletar, domar, montar ou desmontar, abrir a carga do seu animal, se esconder, usar uma porta ou um portal. Ele ouve por quê. Continua falando, inclusive com o grupo e para chamar os guardas, e pode olhar a mochila; mas nem os moradores nem os bichos dele obedecem ao que diz.
   - Provisório: ao cair, ele perde o que estava fazendo (domar, coletar, fabricar, aplicar uma bandagem, conjurar uma essência, executar alguém), a troca aberta se cancela, e quem estava escondido aparece. O que estava na mão continua lá até ele tentar largar, sair do jogo ou morrer de vez; aí volta para onde estava (o que saiu da mochila vai para o cadáver com o resto dela).
   - Provisório: um bicho de estimação não ataca um desmaiado. A ordem é recusada e a lei não a pesa contra o dono.
   - **Resgate.** Uma bandagem aplicada em quem está desmaiado o levanta, como quando o relógio o acorda.
     - Provisório: ele se levanta com 1 ponto de vida.
     - Provisório: qualquer jogador pode resgatar qualquer um, do mesmo grupo ou não.
     - Provisório: o alcance (1 tile) e o tempo (3 a 5 s, pela destreza) são os de qualquer bandagem em outra pessoa. Ela se gasta ao começar.
     - Provisório: o resgate nunca falha. Não há sorteio, não pede perícia e não a treina; um golpe em quem resgata não o atrapalha, a menos que o derrube.
     - Provisório: o resgate se perde se, no fim, quem resgata não está mais ao lado, morreu, desmaiou ou saiu do jogo, ou se o desmaiado foi levado para longe, morreu de vez ou saiu do jogo. Uma execução que só tira uma carga não o interrompe.
     - Provisório: só vale a bandagem começada depois da queda. A que já estava em curso quando o paciente caiu não o levanta.
     - Provisório: se ele já está de pé quando a bandagem termina (o relógio o acordou, ou outro chegou antes), ela o cura como qualquer bandagem.
   - **Saque pelo grupo** (provisório). Quem liga no cliente a opção de deixar o grupo saqueá-lo pode ter o cadáver aberto pelos companheiros sem que a lei pese isso como crime. A opção começa desligada e vale, em qualquer grupo em que ele entre, até ele a desligar ou sair do jogo, porque é assim que o cliente a lembra. O cadáver de uma criatura já é de quem chegar primeiro, em qualquer lugar, e nos andares do Labirinto a lei não pesa saque nenhum (RFC-0033, invariante 5); nada disso muda.
4. **O ferreiro conserta.** Um morador com o papel `blacksmith` devolve toda a integridade a uma peça de metal gasta que o jogador veste ou carrega. O que já quebrou não volta.
   - Provisório: o jogador diz "consertar" a até 4 tiles dele e escolhe a peça com o cursor. O ferreiro diz o preço e não cobra nada ainda: escolher a mesma peça de novo é aceitar (#452).
   - Provisório: custa 1 Pedra Mágica por 50 pontos de integridade devolvidos, arredondado para cima (aço inteiro 7, mitril 19).
   - O conserto feito por um jogador com Blacksmithy fica para depois (RFC-0028, *Follow-ups*).
5. **Num andar do Labirinto, criatura só nasce com uma instância nova.** As criaturas do andar surgem quando o ciclo começa, e as do ciclo anterior que sobraram soltas vão embora. As mortas não voltam até o ciclo seguinte, então as Pedras Mágicas de um ciclo têm fim. As da cidadela surgem quando a fenda abre, como já era. Rafdonia não muda.
6. **A cidadela termina com um portal de saída.** Quando o Castellan cai, a fenda fecha para quem está fora, e abre um portal na cidadela que leva ao monumento. Quem está no monumento vê a outra ponta do portal, mas não entra por ela.
   - Ninguém mais é mandado de volta quando a essência é guardada ou se desfaz: cada um sai quando quiser. A expulsão do andar leva quem ficou.
   - Provisório: o portal dura até a expulsão do andar ou a próxima oferenda. O monumento continua a recusar oferenda enquanto houver alguém na cidadela.
   - Provisório: quem saiu do jogo dentro da cidadela não segura o monumento. Volta para onde estava enquanto a fenda ou o portal de saída daquela oferenda estiver aberto. A oferenda seguinte, que leva o portal, põe junto do monumento quem estiver fora do jogo lá dentro, esteja bem, desmaiado ou morto, com os animais que o seguem. Se antes disso o andar fechar, volta na praça, como todos (#309).
7. **A marca que a química deixa no chão aparece na hora** para quem está perto: cinza, queimado, poça, óleo e sal. Antes, só a via quem saía e voltava. O resíduo de miasma fica de fora, porque se espalha e some em menos de um segundo. É uma escolha técnica (#280), não do dono.

O custo de 20 de alma da Essência de Guardião fica acima dos 15 de um explorador de nível 1 de propósito. O valor exato ainda não importa.

## Consequences

- Um op-log gravado antes traz mortes por veneno, essências tiradas por outro preço e criaturas que voltavam durante o ciclo. A restauração de um mundo usa os fatos e não muda. O replay de comandos tem de aceitar os comandos antigos ou dizer onde diverge; cada PR diz qual dos dois.
- As Pedras Mágicas de um ciclo passam a ser um bolo finito que os exploradores disputam. O preço do Templo, do ferreiro, do imposto e da oferenda (200) saem dele.
- Um andar limpo fica vazio até o ciclo seguinte.

## Alternatives rejected

- **Devolver a essência tirada.** O explorador trocaria de essência conforme a ocasião, e a escolha de absorver deixaria de pesar.
- **Mandar todos de volta quando a essência é guardada, ou em 5 minutos** (o que havia, provisório). Quem pega a essência decidiria a hora dos outros.
- **Limitar as Pedras Mágicas por explorador.** Exige contar por pessoa; um ciclo com fim já limita.
