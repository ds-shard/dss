# RFC-0040: Mapas Declarativos, Síntese Determinística e Regeneração Procedural (pt-BR)

* **Status:** Accepted (2026-12-21)

* **Amends:** [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1 e §8 (andares 1–5 usam manifesto declarativo + síntese determinística + regeneração cíclica; Rafdonia e andares 6+ regeneram continuamente; os distritos da cidade também saem de um manifesto), [RFC-0027](0027-notoriety-and-guards.md) §3 (quebrar a parede de um prédio é crime)

* **Amended by:** [RFC-0045](0045-labyrinth-floor-size-nests-and-exits.md) §1 (a Caverna de Cristal tem 2048×2048 tiles, não 512×512), [RFC-0067](0067-one-language-for-places.md) §1 e §4 (a forma dos arquivos de andar, de cidade e de paisagem), [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §1 e §5 (§1 a §3: quatro arquétipos de andar novos, tempo contínuo do 6º em diante, efeitos de campo e peças ocultas), [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §1 (§4: o 14º distrito, o Santuário Bárbaro e quem pode entrar em cada distrito)

* **Owner:** `uo-data` (manifesto TOML, síntese determinística, validação BFS/walk-Z/LOS, cidade e atlas), `uo-ecsr` e `uo-world` (resumo de ciclo do op-log, regeneração cíclica e orgânica)

* **Depends on:** RFC-0006 (pilares), RFC-0008 (op-log e replay), RFC-0009 (células/biomas/marcas), RFC-0033 (Rafdonia e Labirinto), RFC-0041 (`BodyScale` e `NarrowPassage`)

## Context

Em um MMO social inspirado em *Dungeon and Stone*, geração procedural puramente aleatória destrói cartografia e memória coletiva: ninguém consegue vender mapas confiáveis na Guilda, escrever guias do Registro das Fendas, marcar pontos de emboscada ou combinar encontros na "ponte quebrada do oeste". Além disso, geradores isométricos sem âncoras fixas multiplicam bugs de colisão, `walk Z` e linha de visão (`los.rs`).

Ao mesmo tempo, desenhar cada corredor à mão no editor não escala para um labirinto com andares mutáveis ("formato de formigueiro que muda a cada entrada", mas preservando o Monumento Central e as quatro direções cardeais).

A solução adotada é deslocar a ênfase de **geração procedural pura** para **mapas declarativos com síntese determinística e regeneração procedural**.

## Decision

> Emendada por [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §1 e §5 (§1 a §3), aceita em 2026-12-30, ainda não feita: quatro arquétipos de andar novos, tempo contínuo do 6º em diante, efeitos de campo e peças ocultas.

O pipeline de mapas e andares segue **3 estágios distintos**:

### 1. Manifesto Declarativo BIM-lite (TOML em `data/floors/`)

> Emendada por [RFC-0067](0067-one-language-for-places.md) §5: o arquivo de andar passa à linguagem comum, e a `Opening` daqui se chama passagem (`passages`).

Em vez de pintar "tiles burros" por ID gráfico, o manifesto segue uma filosofia **BIM-lite** semântica (sem o peso de IFC/Revit): o designer (humano ou agente `role:design`) declara espaços, fronteiras e aberturas com propriedades materiais e relações, editável e revisável em PR:

* **`Space` (salas-âncora e espaços nomeados, equiv. `IfcSpace`):** `monument_hall` no centro, 4 regiões cardeais (ex.: `east_bladewolves`, `west_gnomes`, `south_ghouls`, `north_goblins`), salas de Fenda e *stamps* opcionais. Cada `Space` carrega **luz base**, **acústica**, **miasma base** e **dono semântico** (`OwnedBy` um coletivo em runtime). Para o `uo-mind`, isso reduz o raciocínio espacial de ~50.000 tiles para um grafo compacto (~25 `Space`s).
* **`Opening` / `Boundary`:** túneis alternáveis, portas, grades e paredes quebráveis com `material` (mapeado para `MaterialProps` em `chemistry.rs`), `width` (`1..=2` → `NarrowPassage` para `BodyScale > 135%`), transmissão sonora (`sound_transmission_permille`) e `state_pool` (ex.: `["open", "collapsed", "flooded_miasma"]`). Se um incêndio ou `Throw` destrói uma parede de madeira, a conexão entre os dois `Space`s muda automaticamente no grafo — sem script específico.
* **Grafo de conectividade explícito (`ConnectedVia`):** habilita pathfinding hierárquico barato, propagação realista de `NoiseImpulse` (pedra abafa som; grade deixa passar) e *clash detection* automático antes da abertura do Portal Azul.
* **O que isto é no IFC e no IndoorGML (corrigido em 2026-12-26):** antes, este RFC igualava `Opening` a `IfcWall` e `IfcDoor`, e não é. No IFC, uma parede (`IfcWall`) limita um espaço (`IfcRelSpaceBoundary`), um vão (`IfcOpeningElement`) fura a parede, e uma porta ou janela preenche o vão (`IfcRelFillsElement`). A `Opening` de um andar é outra coisa: o próprio lugar por onde se passa, o `TransferSpace` do IndoorGML, entre dois `GeneralSpace` (`Space`). O `kind` diz o que preenche o vão dela. `ConnectedVia` é o grafo de conectividade do IndoorGML. Paredes, vãos e o que os preenche existem onde há prédio: §4.
* **Pontos de portal (`portal_slots`):** conjuntos de coordenadas candidatas por zona para chegada Azul/Vermelha e portais de descida.
* **Gramática de corredores:** densidade de ramificação ("formigueiro"), largura padrão (`3..=5` tiles), percentual de passagens estreitas (`NarrowPassage`), atalhos/ciclos e densidade de armadilhas.

Exemplo ilustrativo:

> Amended by [RFC-0045](0045-labyrinth-floor-size-nests-and-exits.md) §1: a Caverna de Cristal tem 2048×2048 tiles e 25 câmaras. O manifesto que vale é `data/floors/floor1_crystal_cavern.toml`; o trecho abaixo mostra só a forma.

```toml
floor_id = "crystal_cavern"
reset_mode = "cyclic_regeneration"
dimensions = [512, 512]

[spaces.monument_hall]
x = 224
y = 224
z = 0
width = 64
height = 64
base_light = 10
acoustics_permille = 700
base_miasma = 0

[[openings]]
id = "west_shortcut"
from = "west_gnomes"
to = "monument_hall"
kind = "tunnel"
material = "stone"
width = 2
sound_transmission_permille = 300
state_pool = ["open", "collapsed", "flooded_miasma"]

[[portal_slots]]
zone = "east_bladewolves"
candidates = [[312, 180, 0], [340, 215, 0], [295, 240, 0]]
```

Cada manifesto produz um `manifest_hash` canônico (independente da ordem de serialização) para auditoria e replay.

### 2. Síntese Determinística (`uo-data`)

Função pura:

```text
synthesize(manifest, cycle_seed, echo_summary) -> TerrainSource
```

* Dada a mesma tupla `(manifest_hash, cycle_seed, echo_summary)`, gera blocos `8×8` **bit-idênticos** em qualquer plataforma ou ordem de consulta, evitando gravar milhões de tiles no op-log (RFC-0008).
* Materializa os corredores em torno das salas-âncora e dá as `NarrowPassage` do andar: os tiles aos quais só corredores de largura `1..=2` levam. Onde um deles cruza uma sala ou um túnel mais largo, não há passagem estreita.
* **Um gigante não fica preso (`SYNTH_SCHEMA_VERSION = 3`):** ninguém sobe do andar antes da hora, e um gigante não passa por uma `NarrowPassage` (RFC-0041 §1). Se o sorteio desabou o último caminho largo até uma sala, a síntese reabre um túnel largo que o manifesto declare entre ela e o resto. Uma sala que o manifesto só liga por passagens estreitas fica como está: é um lugar aonde gigantes não vão.
* **Túnel desabado (`SYNTH_SCHEMA_VERSION = 4`):** um túnel `collapsed` tem o mesmo chão dos outros e desaba num trecho curto (`falls`, provisório: 3 tiles de fundura, a largura toda do túnel, o mais perto do meio que não toque outra sala ou túnel; sem lugar assim, no meio mesmo). O mapa só mostra o chão; o que barra são itens. Para a validação abaixo, o trecho conta como fechado: nenhuma sala depende de alguém abrir caminho.
  * Quando o ciclo começa, o shard põe uma peça em cada tile do trecho (`RaiseBarrier`, código 353) e tira as do ciclo anterior. A peça é um item com `Barrier` e `MaterialState`: ninguém passa por ela, enxerga através dela nem a levanta, até que ela quebre. O que se arremessa contra ela para nela e a desgasta. As criaturas dão a volta.
  * A peça segue o `material` da abertura: madeira vira destroços de porta, que queimam; o resto vira pedra, que não queima. Não há regra por item: quem quebra é a química (`chemistry.rs`).
  * Provisório: uma picareta ou um machado golpeia a peça a cada 1,6 s, com intensidade `300 + 4 × Strength`, até quebrá-la ou o jogador se afastar. Com 60 de força, uma pedra leva uns 11 s. Cada golpe é ouvido a 12 tiles (RFC-0041 §2).
  * O `kind` da abertura também conta: uma grade (`grate`) vira uma porta levadiça caída, de ferro, que leva mais golpes que a pedra; uma parede quebrável (`breakable_wall`) vira uma parede rachada, que cede com poucos.
  * Um mundo salvo no meio de um ciclo por uma versão anterior fica com esses túneis abertos até o próximo.
* **Cada sala por dentro (`SYNTH_SCHEMA_VERSION = 5`):** o `stamp` diz o que a sala é, e o nome dela sorteia uma das formas que um lugar desses toma (`interiors.rs`). Só o manifesto decide: a sala é o mesmo lugar em todo ciclo, com as mesmas paredes, os mesmos cômodos, a mesma água e as mesmas coisas pelo chão. Decisão da dona do shard em 2026-12-26 ("são iguais em todo ciclo"), para que o jogador aprenda o lugar e o mapa que ele compra continue valendo. O que muda de um ciclo para outro é o caminho cavado da boca de cada túnel até o meio, porque os túneis são outros. Trocar o nome, o tamanho ou o `stamp` de uma sala dá outra sala; mexer nas outras, não.
  * Formas: gruta larga com colunas, cavernas emendadas, cômodos redondos ligados por passagens (toca), galerias escavadas, criptas (quarteirões repartidos em salas de todo tamanho), cristas de rocha com vielas e salão construído. Cada `stamp` tem de uma a três, com chão e objetos próprios: cristais, estalagmites, cogumelos, ossos, túmulos, caixotes, braseiros. Os lagos têm água no meio, com passagens secas.
  * O que vale sempre: de cada boca de túnel se chega ao meio; o meio (12 tiles) e os lugares onde um portal pode abrir ficam livres; o que nenhum caminho alcança vira rocha. Nada do que há pelo chão encosta em parede ou em outra coisa, então nada fecha um caminho. Todo tile de chão de uma sala se alcança a pé de qualquer outro.
  * Caminhos que dão volta (`SYNTH_SCHEMA_VERSION = 6`): só se cava um caminho até o meio onde a forma não leva a ele, ou leva por mais de uma vez e meia a distância. Antes se cavava sempre, e toda sala se atravessava quase em linha reta. Medido em 400 sementes de cada `stamp`, os salões à parte: do meio a um tile qualquer, a mediana foi de 3% a 13% de volta para 3% a 30%; de uma boca a outra, de 10% a 19% para 13% a 25%.
  * Uma sala com menos de 48 tiles de lado, ou com um `stamp` que ninguém desenhou, fica vazia.
  * Um mundo salvo no meio de um ciclo por uma versão anterior acorda no chão novo: quem ficou dentro da rocha volta para a praça ao entrar, e uma criatura presa espera o próximo ciclo.
* **Túneis menos retos (`SYNTH_SCHEMA_VERSION = 5`):** um túnel de 90 tiles ou mais dobra de duas a cinco vezes, a até 14 tiles da linha entre as portas. Os largos ganham nichos e, em um de cada cinco, uma gruta que o túnel atravessa (`niches.rs`), longe de qualquer outra sala ou túnel para não abrir atalho. Atravessar o andar continua levando de 5 a 10 minutos (RFC-0045 §1): de 6 min 33 s a 9 min 19 s em 277 sementes.
* **Túnel alagado (`flooded_miasma`):** quem anda nele está no cinza do miasma, com o mesmo efeito do perímetro da ilha (RFC-0033 §1): a vista escurece e perde a cor, e o antídoto protege. O miasma não entra nas salas nem nos túneis que cruzam o alagado. Provisório: é só isso, sem dano. Um mundo salvo no meio de um ciclo por uma versão anterior só tem o cinza a partir do próximo.
* **Validação automática (*clash detection* BIM-lite) antes de abrir o Portal Azul:**
  * Conectividade por BFS sobre o grafo `ConnectedVia` entre ponto de spawn, `monument_hall` e todos os `portal_slots` ativos (nenhum `Space` isolado).
  * Consistência de luz base, `walk Z` (rampas, degraus, folga vertical) e `los.rs`.
* Em runtime, o `uo-ecsr` mantém o grafo semântico (`Space`, `Opening`/`Boundary`, `ConnectedVia`) vivo para `uo-mind`, `NoiseImpulse` e destruição física/química.
  * Quando o ciclo começa, o shard registra a planta do andar (`SetFloorPlan`, código 354): cada sala e cada túnel, com o nome, o chão e quanto deixa passar de um som. Os atalhos e tocas que a gramática abre entram também, com a transmissão padrão (500‰).
  * `(Space, ConnectedVia, Opening)` sai do próprio chão: um túnel liga todas as salas em que se entra a partir dele, mesmo as que o manifesto não cita.
  * O som já usa o grafo (RFC-0041 §2). Se um túnel está fechado não se guarda: sai das peças que ainda o barram, então quebrar uma trilha o reabre na hora. As mentes ainda não leem a planta.

#### Reprodutibilidade Funcional (modelo Nix)

A linguagem declarativa de dungeons e sua síntese comportam-se como uma **função pura e hermética** (modelo Nix):

* **Avaliação hermética:** `eval(manifest, pinned_stamps, SYNTH_SCHEMA_VERSION, cycle_seed, echo_summary) -> TerrainSource` — proibido depender de relógio ambiente, descoberta implícita de filesystem, locale, `HashMap`/`HashSet` ou ponto flutuante (`f32`/`f64`). Todo *stamp* externo entra pinado por conteúdo/hash.
* **Chave de derivação endereçada por conteúdo:** `derivation_hash = hash(SYNTH_SCHEMA_VERSION, manifest_hash, stamp_hashes, cycle_seed, echo_hash)`. As mesmas entradas produzem blocos `8×8` **bit-idênticos** em qualquer máquina ou execução.
* **Versionamento explícito do avaliador:** qualquer alteração nas regras de síntese incrementa `SYNTH_SCHEMA_VERSION` deliberadamente, para que `--replay-from 0` e auditorias detectem deriva em vez de silenciar mudanças geométricas.

### 3. Regeneração Procedural

* **Regeneração cíclica (Andares 1–5):** ao expirar o ciclo (`ExpelFloor`, `x+120m`), o servidor extrai do op-log um **resumo compacto** do ciclo $N$ (heatmap de mortes/força vital por quadrante e estado resolvido dos túneis) e o grava via `GameCommand`. No ciclo $N+1$, o par `(cycle_seed, echo_summary)` re-sorteia os corredores ao redor das âncoras, alterna o estado dos túneis e `portal_slots` e aplica o eco de força vital (mais mortos-vivos, flores-cadáver ou chance elevada de variantes abissais/Fendas onde houve mais mortes).
* **Regeneração orgânica contínua (Ilha de Rafdonia e Andares 6+):** a malha de terreno base é fixa após o boot inicial. A regeneração roda continuamente via `Cell`/`Biome`/`TerrainMark` (RFC-0009) e `chemistry.rs`: clareiras queimadas voltam a virar mata, o perímetro cinza de `WitchMiasma` avança se o círculo da cidade enfraquecer e recua quando alimentado por Pedras Mágicas, e jazidas/fauna se recompõem ecologicamente (ou colapsam sob caça predatória).

### 4. A cidade de Rafdonia (2026-12-26)

> Emendada por [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §1, aceita em 2026-12-30, ainda não feita: o 14º distrito, o Santuário Bárbaro e quem pode entrar em cada distrito.

> Emendada por [RFC-0067](0067-one-language-for-places.md) §3 e §6: os prédios desenhados, o traçado e a ilha passam à linguagem comum. O que sai deles não muda.

Pedido da dona do shard: lojas, casas, prédios públicos, praças, jardins e detalhes, "não apenas grandes caixas e corredores ligando". Os distritos eram só calçamento; agora saem do mesmo processo dos andares: arquivos que gente edita e uma síntese pura da semente.

* **O traçado é `data/rafdonia/chart.toml`, igual em toda ilha.** A dona do shard pediu que Rafdonia saísse de mapas históricos do Recife. A base é a *Planta da Cidade do Recife* de 1906, levantada para o saneamento da cidade por Sir Douglas Fox e Sócios e H. Michell Whitley, em 1:10.000 ([Museu Universo Compesa, em historiadorecife.com](https://www.historiadorecife.com/mapas/1906.html)). O arquivo foi decalcado sobre ela, a uns 2,3 m por tile, com o norte para cima, e diz em tiles:
  * o contorno de cada distrito, os canais e os viveiros (o que nenhum distrito cobre é água), as ruas, os alagados e o cemitério;
  * as 34 pontes entre distritos e os quatro portões;
  * os fortes do Brum e das Cinco Pontas, com um quartel dentro de cada um.

  O distrito 1 é Santo Antônio, com a Praça Dimensional onde é a Praça da República. São José é o 2; o Recife antigo, o 3 e o 9; a Boa Vista, o 4 e o 5; os outros estão nos comentários do arquivo. O que não é do mapa: os canais entre distritos de uma mesma margem, abertos sobre ruas e valas porque cada distrito tem de ser uma ilha (RFC-0033 §1), o muro, o fosso e os portões. A semente não muda nada disso, só o que se constrói em cada quadra.
* **A paisagem em volta é `data/rafdonia/wilds.toml`.** Também a pedido da dona do shard ("mapa geográfico para pensar a paisagem"), o anel silvestre segue o relevo do Recife: uma planície fechada ao norte, a oeste e ao sul por morros de topo plano da Formação Barreiras, cortada pelos vales do Capibaribe, do Beberibe e do Tejipió, com manguezal onde a maré chega, uma faixa de areia a leste e recifes no mar. As unidades de relevo são as de [Souza, Santos, Rocha, Silva e Corrêa, 2012](https://www.sinageo.org.br/2012/trabalhos/4/4-365-122.pdf). É um esboço e não um decalque, porque a ilha põe em 1.100 tiles o que lá ocupa uns 10 km.
  * As águas de dentro continuam do lado de fora com as mesmas margens: a bacia do Capibaribe a sudoeste, a foz do Beberibe ao norte e o ancoradouro a leste. O quadrado do muro e o fosso junto dele só se veem onde há terra dos dois lados.
  * Os morros sobem até o Z 46, mais as ondulações da semente, e descem até a margem dos rios. Neles há mais mata e pedra; na planície, mais campo.
  * De cada portão sai uma estrada de terra, e outras duas ligam a do norte, a do oeste e a do sul por trás dos morros. Onde uma estrada cruza um rio há um vau de areia. Um teste vai por elas do portão norte ao sul, pelo oeste.
  * A costa, as ruínas e onde cada árvore, pedra e erva fica continuam sendo da semente. O miasma e Bipron não mudaram.
* **O manifesto é `data/rafdonia/city.toml`.** Ele diz para que serve cada um dos treze distritos (nome, praça, prédios públicos, ofícios) e do que cada *caráter* de distrito é feito (lado das quadras, frente e fundo das casas, paredes, telhados, calçamento, peso dos usos). Nomes e números são provisórios.
* **A síntese (`uo_data::rafdonia::city`) traça o distrito inteiro de uma vez** na primeira vez que alguém pede um bloco dele, e corta os blocos `8×8` do resultado:
  1. As ruas são as do traçado, tortas como lá. A praça fica no coração do distrito, e uma faixa de 4 tiles ao longo da água fica livre. Ruas menores, da semente, cortam o que sobra até o tamanho das quadras (`parcels.rs`). O que se constrói é reto e a rua não: onde quadras mais curtas cobrem melhor o terreno, elas recuam em degraus ao longo da rua.
  2. Os prédios públicos tomam as quadras mais próximas da praça; as lojas, as casas seguintes; o resto vira jardim, feira, pátio, horta, cemitério ou casarão, pelo peso do caráter.
  3. Cada prédio é uma planta de cômodos. Paredes, portas e janelas saem da fronteira entre um cômodo e outro; telhado e andar de cima, da altura; a mobília, do uso.
* **A planta de cada prédio é um dado, não só um desenho (`plan.rs`).** `Building::plan` traz os cômodos, com o uso de cada um, as paredes de cada cômodo, com o que há do outro lado (outro cômodo, o vizinho, a rua) e o material, e os vãos de cada parede, com o que os preenche (nada, uma janela ou uma porta). São as partes e as relações do IFC (§1); os vãos por onde se passa dão o grafo do IndoorGML (`BuildingPlan::doorways`). Os testes comparam a planta com o que está de pé, tile por tile, e chegam da rua a cada cômodo pelos vãos que ela lista. Cada andar a que se sobe tem a sua planta (`Building::above`), e um teste sobe da rua a cada cômodo e desce de volta pelas regras de passo do jogo.
* **O que se atravessa não depende da arte.** A planta trata tudo o que não é piso, flor ou telhado como sólido. Da praça chega-se a pé a cada porta, a cada cômodo, a quem atende e a cada ponte, com qualquer semente (`city/tests.rs`).
* **As portas têm folha (`doors.rs`).** Cada casa, loja e prédio público tem porta para a rua, e porta no quarto, na oficina e em todo cômodo que não seja o salão, a loja ou a cozinha. São umas 5.500 folhas, umas 1.100 delas nos andares de cima. Estábulo e ferraria ficam abertos. A planta diz onde fica cada folha (`BuildingPlan::leaves`), e o shard as põe quando sobe (`HangDoors`, código 355), que também tira as que a planta não tem mais.
  * Fechada, a folha é uma barreira como as do §1: ninguém passa nem enxerga através dela, e o que quebra matéria quebra a porta. Aberta, ela encosta na parede ao lado. Uma porta quebrada volta quando o shard reinicia.
  * Um jogador a abre e a fecha com dois cliques, a até 2 tiles, ou com o comando de porta do próprio cliente (`0x12`, tipo `0x58`). Uma pessoa da cidade abre a que estiver no caminho dela (`SetDoor`, código 356). Bicho e monstro sem mãos não abrem, e procuram outro caminho. Um fantasma atravessa.
  * A porta se fecha sozinha 20 segundos depois, se ninguém estiver no vão. Ainda não há fechadura nem chave.
  * Cada folha é um item do mundo, para poder quebrar e, depois, ter dono. As cópias do mundo que o histórico guarda (RFC-0008) listam as fechadas em poucos bytes cada uma (`uo-db/src/shut_doors.rs`), e a busca de caminho no Labirinto não paga pelas portas da cidade (`SpatialGrid::bars`).
* **Quem atende.** Cada loja e prédio público tem uma pessoa, com o papel e os preços de quem faz o mesmo na Praça Dimensional (`townsfolk.rs`), e uma placa com o nome. A praça e a sua gente ficam como estavam; ela só ganhou fontes, canteiros, bancos e luz a mais de doze tiles do meio. Quem ainda não tem papel (bibliotecário, capitão da guarda, mago da torre, faroleiro, ator, banhista, almoxarife) só está lá.
* **Sobe-se ao andar de cima (`upstairs.rs`).** Todo prédio de dois andares ou mais tem uma escada de madeira para cada um deles (`Building::stairs`): quatro degraus em linha reta, de preferência encostados numa parede. Sobre os três últimos não há piso, porque é por ali que passa a cabeça de quem sobe.
  * O andar repete as paredes do térreo, para parede ficar sobre parede. Numa casa pequena em que a escada não cabe assim, o andar de cima é um cômodo só.
  * O dono da loja mora em cima dela, a estalagem tem mais quartos, o quartel tem mais camas, e guilda, paço, banco e biblioteca têm escritórios. A torre de magos tem quatro andares e o farol, cinco.
  * O templo e o teatro não têm andar de cima: o salão deles tem a altura do prédio.
  * Uma porta só barra o próprio andar. O que barra um tile vale para quem está a menos de 16 de altura dele (`Bars::at`), então quem está em cima não esbarra na porta de baixo, nem uma impede a outra de fechar.
  * As peças da escada (`0x0738` a `0x073C`) ainda não foram vistas no cliente de verdade.
* **Um prédio pode ser desenhado à mão (`[[drawn]]` em `city.toml`, `drawn.rs`).** Cada andar é um texto, uma letra por tile: `#` é parede, `+` é porta, um número diz de que cômodo é aquele piso, quatro setas são a escada, e cada móvel tem a sua letra. `rooms` diz para que serve cada cômodo.
  * O nome, o distrito, as paredes e o telhado também se escolhem. O distrito põe o prédio numa quadra livre e vira o desenho para a rua que ela tiver, então o lugar muda com a semente e o interior não.
  * Só casa e loja se desenham. Um desenho sem sentido não entra: a carga do arquivo diz o que está errado e em que tile, como uma parede que não separa nada, um cômodo sem porta ou um canto a que ninguém chega.
  * O Sobrado da Aurora, no distrito 4, é o primeiro, e serve de exemplo. O alfabeto está no próprio arquivo.
* **Quem mora na cidade.** Todo prédio tem dono, com nome e família, sorteados com a semente entre os nomes de `city.toml`. O dono de loja ou prédio público é quem atende nele. Das casas, uma parte (`residents`, em milésimos) tem o dono presente, um mobile a mais por casa.
  * O dia de cada um é uma rotina da RFC-0018 §1. O dono da loja sobe para dormir em cima dela. Quem mora numa casa dorme na própria cama das 22h às 5h, passeia na praça mais perto de manhã e, à noite, vai à taverna ou estalagem do distrito, se houver uma a até 24 tiles. As horas variam em até uma hora e meia de um para outro.
  * O caminho é a pé, pelas portas e escadas da planta. Um teste percorre o dia de todos. Quem não acha caminho espera onde está, e só é posto no lugar quando ninguém vê.
  * O atlas mostra o dono de cada prédio.
* **As paredes dos prédios quebram (`breaches.rs`).** A planta diz como o prédio deve ser, e aqui se guarda onde o que está de pé difere dela.
  * Uma picareta ou um machado apontado para uma parede a transforma, tile a tile, em algo que se gasta a cada golpe, como o que tampa um túnel (§1). Madeira e estuque cedem antes de pedra. Quebrada, a parede deixa entulho, e por ali se passa, se vê e se acha caminho.
  * Um dia do mundo depois do primeiro golpe os pedreiros a refazem como a planta manda, assim que ninguém estiver no buraco.
  * Numa área guardada isso é crime (RFC-0027 §3): quem vê fica sabendo, e pode chamar os guardas.
  * O que se guarda é a peça gasta ou o entulho, que são itens. Quem religa o shard, ou relê o registro, tira da terra as paredes onde eles estão.
  * Só vale com `live_map`, porque sem ele o cliente seguiria vendo a parede inteira. Fogo só pega numa parede de madeira que já levou um golpe. A muralha, os fortes e os telhados não quebram.
* **Quem mora na cidade conhece a planta (`bearings.rs`).** São regras sobre a planta, a camada 1 da RFC-0018, e nenhum modelo é consultado.
  * "Onde está Fulano?" responde com o cômodo: "está em casa, na sala, ao norte daqui".
  * "Onde fica a padaria?" responde com a mais perto: o nome, o lado e a distância em passos. Também vale o nome do prédio, ou o nome completo de quem mora numa casa.
  * Quem mora numa casa com cozinha cozinha nela por volta do meio-dia, e com escritório lê nele à tarde.
  * Quem entra num cômodo particular (quarto, escritório, depósito, oficina) com o dono em casa, acordado e a até 10 tiles ouve que ali só entra quem é de casa, e de novo 15 segundos depois. Não é crime. Estalagem e casa de banhos não têm cômodo particular.
* **Limites desta versão.** As portas não têm chave. Quem mora na cidade não reage a um buraco na parede. A cidade não muda de um ciclo para outro, só com a semente ou com o manifesto.
* **Um mundo salvo antes** continua valendo: quem ficou dentro de uma parede volta para a praça (`find_ground`).

### 5. O atlas (2026-12-26)

Pedido da dona do shard: "melhor exportação automática como mapa". `uo_data::atlas` desenha qualquer `TerrainSource` como PNG, de cima, com os telhados tirados ou no andar de cima, pelas cores do que cada tile é, sem a arte do cliente. `uo-world` faz com isso uma página com a cidade, os interiores, o andar de cima, a ilha e os andares, e um alfinete em cada loja, prédio público, praça e câmara.

* `uo-server --export-atlas <dir>` desenha uma vez e não precisa dos dados do cliente.
* Com `atlas = "<dir>"` na configuração, o shard desenha ao abrir e refaz o 1º andar a cada ciclo, numa thread própria: nenhum tick espera.
* Ao lado da página vai `plantas.json`, com a planta de cada prédio da cidade (§4) em coordenadas do mapa, para quem lê por programa.
* O atlas mostra tudo, ninhos inclusive. É de quem administra o shard, não dos jogadores.

### 6. Em que isto se apoia (2026-12-26)

Fontes lidas depois de pronta a primeira versão, para conferir a base. O que cada uma sustenta aqui:

* **[IFC 4.3](https://standards.buildingsmart.org/IFC/DEV/IFC4_3/HTML/lexical/IfcSpace.html)** (buildingSMART), a norma dos modelos de construção: [`IfcSpace`](https://standards.buildingsmart.org/IFC/DEV/IFC4_3/HTML/lexical/IfcSpace.html), [`IfcRelSpaceBoundary`](https://standards.buildingsmart.org/IFC/DEV/IFC4_3/HTML/lexical/IfcRelSpaceBoundary.html) e [`IfcOpeningElement`](https://standards.buildingsmart.org/IFC/DEV/IFC4_3/HTML/lexical/IfcOpeningElement.html) dão as partes da planta de um prédio (§1, §4).
* **[IndoorGML 2.0](https://docs.ogc.org/is/22-045r5/22-045r5.html)** (OGC), a norma dos espaços internos por onde se anda: células que não se sobrepõem, e um grafo de conectividade entre elas (§1).
* **Texto para uma mente ler, quando houver:** nenhuma lê a planta ainda. O que se mediu até aqui aponta para coordenadas em JSON, melhores que um mapa desenhado em letras ([Martorell, 2025](https://arxiv.org/html/2502.16690v1)); para consultar só o trecho que a pergunta pede, porque o grafo inteiro no texto não escala ([Ray e outros, 2025](https://arxiv.org/html/2510.16643v1); [SayPlan, 2023](https://proceedings.mlr.press/v229/rana23a/rana23a.pdf)); e para deixar a rota com o código, porque modelos de linguagem erram caminhos ([FloorplanQA](https://arxiv.org/html/2507.07644v3)).
* **Cavernas:** a regra de uma célula virar rocha com 5 ou mais das 9 à volta segue a de [Johnson, Yannakakis e Togelius, 2010](https://www.um.edu.mt/library/oar/bitstream/123456789/22895/1/Cellular_automata_for_real-time_generation_of.pdf).
* **Variação se mede:** gerar muitas amostras e olhar a distribuição de umas poucas medidas ([Smith e Whitehead, 2010](https://www.pcgworkshop.com/archive/smith2010analyzing.pdf)). Foi assim que se viu que as salas mudavam de forma, mas não de caminho (§2).

## Invariants

1. **Macro-cartografia preservada:** a regeneração cíclica nunca move ou apaga as salas-âncora declaradas no manifesto.
2. **Replay barato e determinístico:** apenas `(manifest_hash, cycle_seed, echo_summary)` e comandos de estado entram no op-log (RFC-0008); tiles derivados jamais inflam o SQLite.
3. **Nenhuma abertura inválida:** um andar regenerado só abre o Portal Azul depois que a validação BFS + `walk Z` + `los.rs` passar.
4. **Fronteira de camadas:** `uo-data` permanece puro (sem `tokio`, sem `flecs_ecs`, sem I/O de rede).
5. **Reprodutibilidade hermética (modelo Nix):** `derivation_hash` fixa todas as entradas (`SYNTH_SCHEMA_VERSION`, `manifest_hash`, *stamps* pinados, `cycle_seed`, `echo_hash`); nenhuma leitura ambiente altera os blocos gerados.

## Consequences

* Jogadores e a Guilda mantêm mapas confiáveis das regiões, enquanto rotas ótimas e perigos evoluem entre ciclos.
* O agente `role:design` consegue ajustar ritmo, gargalos e ecologia editando TOML revisável, sem reescrever código de gerador.
* `NarrowPassage` integra diretamente a topologia do andar com `BodyScale` (RFC-0041).

## Alternatives rejected

* **Geração procedural pura por ruído:** destrói cartografia social, memória de ciclos e multiplica falhas de `walk Z`/LOS.
* **Desenho manual integral no CentrED#:** não escala para andares mutáveis e torna a regeneração de corredores inviável.
