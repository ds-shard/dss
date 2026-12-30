# RFC-0045: Tamanho dos Andares 1 e 2, Ninhos da Caverna e Saída do Labirinto (pt-BR)

* **Status:** Accepted (2026-12-22; §2 e §5 em 2026-12-24)

* **Amends:** [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §2.2 (do 1º andar só se sai descendo ou na expulsão) e §3.3 (as criaturas nascem em ninhos, não em volta de um ponto), [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §1 (a Caverna de Cristal tem 2048×2048 tiles, não 512×512)
* **Amended by:** [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §1 e §4 (§2 e §3: as fendas do 1º andar e as quatro regiões do 2º, com o mesmo tamanho e os mesmos ninhos)

* **Owner:** `uo-data` (`data/floors/`, síntese), `uo-world` (`cavern.rs`: os lugares; `floor1.rs`: as criaturas; portais)

* **Depends on:** RFC-0019 (criaturas que nascem e vagam), RFC-0033 (Rafdonia e Labirinto), RFC-0040 (manifesto dos andares)

## Context

O exemplo do RFC-0040 dava 512×512 tiles ao 1º andar, e o primeiro manifesto o seguiu. Correndo a pé (200 ms por tile), isso se atravessa em 1 min 42 s, pouco para um andar que fica aberto por 2 h. As 24 criaturas provisórias do RFC-0033 §3.3 nasciam todas em volta de um ponto, o que faz fila de gente em vez de exploração. E nenhum RFC dizia se dá para sair do 1º andar antes da expulsão.

O dono do projeto decidiu em 2026-12-22 quanto tempo leva atravessar o 1º andar, quantas regiões têm os andares 1 e 2 e por onde se sai do 1º, e deixou a critério de quem implementa onde as criaturas nascem. O §5 é dele também, de 2026-12-24, e o §2 ganhou as regiões e as espécies no mesmo dia. O que está marcado como provisório foi escolhido ao implementar e pode mudar sem outro RFC.

## Decision

### 1. O 1º andar é a Caverna de Cristal: uma região só, de 5 a 10 minutos

Atravessar o andar de ponta a ponta, correndo a pé e sem obstáculos, leva **de 5 a 10 minutos**: de 1.500 a 3.000 tiles. Provisório: o andar tem **2048×2048 tiles** (6 min 50 s).

É uma região só. Provisório: as 25 câmaras do manifesto são lugares da mesma caverna, não sub-regiões, com o mesmo clima, a mesma luz do dia e as mesmas regras.

Pelos túneis, da parede oeste da câmara mais a oeste à parede leste da mais a leste, foram de 2.027 a 2.629 passos nas quatro sementes medidas (6 min 45 s a 8 min 46 s). O teste `crossing_the_cavern_takes_five_to_ten_minutes` cobra a faixa. De um canto ao canto oposto, os túneis levam cerca de 11 min. Uma montaria corre no dobro da velocidade e faz tudo na metade do tempo.

### 2. O 2º andar é uma região grande com quatro sub-regiões

> Emendada por [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §1 e §4, aceita em 2026-12-30, ainda não feita: as fendas do 1º andar e as quatro regiões do 2º, com o mesmo tamanho e os mesmos ninhos.

Elas vão da **floresta** ao **deserto**. Em 2026-12-24 o dono aprovou as quatro, de oeste a leste, o tamanho, os ninhos e quantas criaturas vivem neles, e pediu que as espécies fossem as do 2º andar de *Dungeon and Stone* (*Surviving the Game as a Barbarian*):

| Região | Terreno | Espécies (ninhos, criaturas) |
| ---- | ---- | ---- |
| **Floresta dos Goblins** | mata com clareiras | goblin espadachim (3, 36), hobgoblin (3, 21) |
| **Covil das Feras** | cânion que se ramifica | lobo-lâmina gigante (3, 36), tigre-dentes-de-sabre (3, 21) |
| **Terra dos Mortos** | cemitério e ruínas | esqueleto guerreiro (3, 42), ghoul ancião (3, 21), o Dullahan (1, guardião do andar) |
| **Deserto Rochoso** | areia e rochas | kobold (3, 36), golem de pedra (3, 15) |

* **Tamanho:** 2176×1600 tiles, 544 de largura por região. De ponta a ponta, correndo a pé, são 7 min 15 s. O cliente lê a faceta 2 com 2304×1600 tiles, e a faixa que sobra a leste fica para o salão de uma fenda.
* **É um andar aberto:** não há túneis. O mato cresce por toda parte, e trilhas limpas ligam todos os lugares. O manifesto é `data/floors/floor2_open_lands.toml`: os lugares são fixos, e a semente decide por onde as trilhas serpenteiam, os paredões e o que cresce.
* **Descidas:** quatro no 1º andar, uma para cada região. A dos goblins leva à floresta, a dos lobos-lâmina ao Covil das Feras, a dos ghouls à Terra dos Mortos e a dos gnomos ao deserto. O lado do andar em que cada uma fica é sempre o mesmo, mas o ninho, entre os quatro da espécie, é sorteado a cada ciclo. Quem desce chega num de oito pontos da região, sorteado por ciclo e por grupo, como no 1º andar.
* **Provisório:** o sorteio das descidas e das chegadas, onde cada ninho fica, as duas chegadas por região (no canto noroeste e no sudeste dela) e as trilhas.
* **Quando:** as criaturas sobem quando as descidas abrem, uma hora depois do início do ciclo, porque até então o andar ainda guarda os exploradores do ciclo anterior. O Dullahan tem um ninho só dele e nasce sempre nele. As que sobram somem com a expulsão do andar. O resto é como no 1º andar (§3).

### 3. As criaturas do 1º andar nascem em ninhos (provisório)

> Emendada por [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §1 e §4, aceita em 2026-12-30, ainda não feita: as fendas do 1º andar e as quatro regiões do 2º, com o mesmo tamanho e os mesmos ninhos.

* **Quatro ninhos por espécie, no lado dela:** goblins ao norte, lobos-lâmina a leste, ghouls ao sul e gnomos a oeste, como no RFC-0040. Três ninhos ficam na borda e um, o portão, ao lado do Salão do Monumento. Um ninho é um `Space` cujo `owner_tag` é o da espécie.
* **Nada nasce** nas quatro câmaras dos cantos, nas galerias e lagos de cristal, no Salão do Monumento ou nos túneis. As criaturas ainda podem vagar e perseguir até lá.
* **Quando:** no início do ciclo, como manda a [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §5. Cada criatura surge num tile sorteado do seu ninho, e a que morre não volta até o ciclo seguinte.
* **Quantas (como o resto do RFC-0033 §3.3):** 80 goblins, 60 gnomos, 48 ghouls e 40 lobos-lâmina, divididos por igual entre os ninhos da espécie. Com o Deathfiend são 229, cerca de um quinto dos 1.100 móbiles que o RFC-0018 prevê para o shard.
* **Quem chega** pela praça surge num lugar qualquer do andar, sorteado por ciclo e por pessoa entre todos os tiles onde se anda (o dono, 2026-12-24), fora do alcance dos ninhos (invariante 2). Um grupo tem um sorteio só, o do líder na hora de entrar no portal: companheiros, até seis (RFC-0030 §3), chegam juntos, mesmo que um entre pelo Azul e outro pelo Vermelho.
* **O Deathfiend é um só** e nasce num dos quatro ninhos grandes da borda, sorteado a cada ciclo. Saber em qual ele está é informação que se descobre, se vende ou se esconde.

### 4. Do 1º andar só se sai para baixo, e do 2º se volta ao 1º

À pergunta "dá para sair do 1º andar antes da expulsão?", o dono respondeu: "sim, pro 2º andar. não dá pra sair pra fora do labirinto".

Antes da expulsão, a única saída do 1º andar é um portal de descida para o **2º andar**. Nenhum portal, item ou lugar leva dele de volta a Rafdonia: os portais Azul e Vermelho são só de entrada. Quem está vivo volta quando o andar em que está expulsa todos, no horário do RFC-0033 §2.2. A cidadela de uma fenda conta como parte do 1º andar: dela só se volta ao monumento (RFC-0043 §6).

**Por um portal qualquer um pode fugir**, também um criminoso e quem está no meio de uma luta (o dono, 2026-12-24): nem a cor do nome nem um combate fecham um portal. O crime vai junto, como diz a RFC-0038.

**Do 2º andar se volta ao 1º pelo mesmo portal** (o dono, 2026-12-22: "sim, pelo mesmo portal"). Quem desceu pode voltar para buscar alguém ou emboscar quem ficou, e descer de novo, quantas vezes quiser:

* **A ponta de baixo** de cada descida abre com ela, uma hora depois do início do ciclo, e some com ela na expulsão do 1º andar (`x + 2h00`). Depois disso, quem está no 2º andar fica nele até a expulsão dele (`x + 3h00`).
* **Quem sobe** surge ao lado da descida daquela região no 1º andar, com seus animais. Só passa quem entrou no ciclo em curso.
* **Provisório:** há uma ponta de baixo em cada um dos oito pontos de chegada de cada região, e todas levam à mesma descida. Assim, quem desce chega sempre ao lado do portal por onde pode voltar.

Do 2º andar também não se sai para Rafdonia antes da expulsão. Para os andares de baixo, que ainda não existem, nada foi decidido.

### 5. Os mapas clássicos são só um empréstimo

Felucca, Trammel, Ilshenar, Malas e os outros não existem no jogo: ele terá um mapa próprio. Onde o shard ainda usa um deles, é para ter chão onde pisar, e nenhum lugar, nome ou medida daquele mapa é decisão de design.

## Invariants

1. De ponta a ponta, o 1º andar leva de 5 a 10 minutos correndo a pé, em linha reta e pelos túneis de oeste a leste.
2. Nenhuma chegada fica a 24 tiles ou menos de um ninho.
3. Nenhum `EnterPortal` leva do 1º ou do 2º andar a Rafdonia; só `ExpelFloor` faz isso.

## Consequences

* Ninguém sabe de antemão onde vai surgir, nem quem estará por perto: até cerca de 6 min correndo separam alguém do Monumento, e o Vermelho, 50 min depois, encontra um andar grande o bastante para não cair em cima dos pioneiros.
* Limpar o andar rende cerca de 600 Pedras Mágicas, seis vezes mais que antes dos ninhos. O imposto (250), o Templo (100, 200, 400…) e a oferenda da fenda (200) ficaram como estavam, então pesam menos.
* Quem desce pode voltar ao 1º andar enquanto ele está aberto, mas não a Rafdonia para vender o saque: carregar peso e guardar suprimentos até a expulsão do 2º andar (`x + 3h00`) viram decisão.
* A checagem de conectividade da síntese passou a consultar um índice de retângulos por área. O resultado é idêntico (`SYNTH_SCHEMA_VERSION` não muda), e a síntese do andar leva cerca de 25 ms em release. (Desde então a versão mudou por outro motivo: RFC-0040 §2.)

## Alternatives rejected

* **Esticar as 5 salas de 512×512 para 2048×2048:** corredores vazios de quase mil tiles entre uma sala e outra.
* **1536×1536** (5 min 7 s): fica na borda da faixa, e uma margem ou um recuo da parede já a descumpre. **3000×3000** (10 min) passa dela assim que há um túnel com curva.
* **Espécies misturadas pela caverna toda:** o mapa deixa de dizer aonde ir por uma essência, e a cartografia que o RFC-0040 protege perde valor.

## Rollout

1. Manifesto de 2048×2048 com 25 câmaras, 40 passagens e as chegadas nos cantos: feito com este RFC.
2. O andar sintetizado na faceta 1, no shard e nos arquivos que `--export-maps` escreve para o cliente, com o monumento, as chegadas, as descidas, os veios do RFC-0044 e as criaturas no Salão do Monumento, e a cidadela à parte: feito (`floor1::map`). Num shard que joga o Labirinto, as portas, cidades, músicas e o clima fixo de Britannia não existem. Cada ciclo cava a caverna de novo (RFC-0040 §3): as câmaras ficam onde estão e mudam por dentro, os túneis mudam (RFC-0040 §2). O comando que abre o ciclo grava a semente, e o replay cava a mesma. Num shard que não envia o chão aos clientes (`live_map = false`) ela não muda, porque eles andam nos arquivos que `--export-maps` escreveu. Um mundo salvo antes disto no meio de um ciclo guarda as posições do mapa antigo: quem estava no 1º andar acorda no vazio, e o monumento e as descidas ficam fora de alcance até a expulsão daquele ciclo (no máximo 2 h). O ciclo seguinte põe tudo no lugar novo. O eco do ciclo anterior (RFC-0040 §3) são carniçais a mais na câmara mais próxima de onde cada explorador morreu de vez: três por morte, no máximo doze por câmara, só no ciclo seguinte (provisório). Os túneis não leem o eco, porque a semente nova já os sorteia; flores-cadáver, variantes abissais e Fendas mais prováveis ainda faltam.
3. As chegadas pelo andar inteiro, os ninhos do §3 e os veios pela caverna: feito (`cavern.rs`, que lê os lugares do manifesto). As descidas ficavam no Salão do Monumento até o item 5.
4. Recusar no `uo-ecsr` um portal `Descent` cujo destino não seja um andar do Labirinto (invariante 3). As descidas existem desde o #331 (`floor2.rs`) e só levam ao 2º andar.
5. O 2º andar do §2: o manifesto e o gerador de chão aberto (`uo_data::dungeon::OpenFloor`), o andar na faceta 2 no lugar do chão emprestado e as descidas e chegadas por região (`wilds.rs`): feito. A forma do andar vem da semente do shard e ainda não muda a cada ciclo, como o RFC-0040 §3 pede. As criaturas nos ninhos, com os números do catálogo: feito (`floor2.rs`).
6. A volta do 2º ao 1º andar do §4 (`PortalKind::Ascent`): feito (`floor2.rs` e `wilds.rs`). Um mundo salvo antes disto no meio de um ciclo só ganha as pontas de baixo no ciclo seguinte.
