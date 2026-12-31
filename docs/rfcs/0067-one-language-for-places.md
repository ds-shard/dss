# RFC-0067: Uma Linguagem para Prédios, Andares e Paisagem (pt-BR)

- **Status:** Proposed (2026-12-28)
- **Amends:** [RFC-0065](0065-parametric-bim-lite-buildings.md) §1, §2, §3, §8, "A decisão que fica para o dono" e a Emenda 1 (o prédio intacto é mapa; o vivo só sobe quando algo acontece; o blueprint paramétrico sai), [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §1 e §4 (a forma dos arquivos de andar, de cidade e de paisagem)
- **Amended by:** [RFC-0068](0068-the-carta-map-format.md) §7 e §8 (onde a planta dorme; o que o op-log guarda)
- **Owner:** `uo-data` (a linguagem, o leitor, a planta e os geradores), `uo-world` (quebra, desabamento, prédio que acorda), `data/places/` (os documentos)
- **Depends on:** [RFC-0008](0008-op-log-ledger.md) (op-log e replay), [RFC-0009](0009-terrain-cells-biomes.md) (o tile é projeção), [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) (síntese determinística), [RFC-0055](0055-world-data-out-of-the-binary.md) (conteúdo com hash no op-log, a partir do ciclo 19)

> Código citado em `ddc0654` (main de 2026-12-28).

## Context

A decisão de quem é dono do shard, em 2026-12-28:

1. **Uma linguagem só** descreve tudo: prédios, cidade, dungeons e paisagem.
2. **O prédio intacto é imagem parada no mapa.** Ninguém o recalcula a cada tick nem o remonta a cada login.
3. **A sustentação não se perde.** Paredes caem e prédios desabam, também por causa indireta: a bomba que alguém jogou ao lado, o fogo, a fumaça.

Hoje há seis formas de escrever um lugar, com seis leitores:

| Arquivo | O que descreve | Medida |
| :--- | :--- | :--- |
| `blueprints/buildings/*.toml` (5) | prédio, por eixos e fórmulas | 250 mm |
| `data/rafdonia/city.toml` | prédio, por desenho; e como um bairro se enche de casas | tile |
| `data/rafdonia/chart.toml` | ruas, canais, pontes e bairros | tile |
| `data/rafdonia/wilds.toml` | morros, rios, mangues e estradas | tile |
| `data/floors/floor1_…`, `bloody_citadel` | andar cavado na rocha | tile |
| `data/floors/floor2_open_lands.toml` | andar de chão aberto | tile |

Elas usam a mesma palavra para coisas diferentes. `height` é profundidade em tiles num andar, e altitude num morro. E contam o mesmo fato de jeitos diferentes. Uma parede de toras é madeira que aguenta 700 para quem a golpeia (`breaches.rs`), e pedra que aguenta 2.400 quando o prédio sobe vivo (`rafdonia_structures.rs`).

**Fora desta linguagem:** criaturas, itens, preços, perícias, nomes de gente e regras. Isso é conteúdo, e quem trata dele é a RFC-0055.

## Decision

### 1. Três documentos, um vocabulário, um leitor

Todo lugar é um arquivo TOML em `data/places/` que começa igual:

```toml
[document]
format = 1
kind = "building"        # ou "floor", ou "landscape"
id = "aurora_house"
name = "Sobrado da Aurora"
```

| Tipo | Descreve | Só dele |
| :--- | :--- | :--- |
| `building` (prédio) | cômodos, paredes, portas, escadas, móveis | o desenho, uma letra por tile |
| `floor` (andar de dungeon) | salas fixas e o que as liga | como se renova, e como o gerador cava o resto |
| `landscape` (paisagem) | morros, águas, solos, caminhos, bairros | linhas e contornos; não tem parede |

Um leitor só (`uo_data::places`) lê os três, confere o que é comum a todos e entrega cada um ao seu gerador. **Os geradores continuam três.** Uma casa, uma caverna e uma ilha nascem de contas diferentes, e juntá-las não economizaria nada.

### 2. As palavras

| Palavra | No arquivo | O que é |
| :--- | :--- | :--- |
| Espaço | `spaces` | Um lugar com nome onde se está: cômodo, salão, clareira |
| Parede | *(não se escreve)* | O que separa dois espaços, ou um espaço de fora. Nasce da fronteira entre eles e é uma só para os dois |
| Vão | letra no desenho | Um furo **numa parede**: porta, janela ou arco |
| Passagem | `passages`, `ways` | Um lugar **por onde se vai**, com comprimento: túnel, trilha, rua, estrada, ponte |
| Pavimento | `storeys` | Cada nível de um prédio |
| Andar | `kind = "floor"` | Um andar da dungeon. Pavimento de casa nunca se chama andar aqui |
| Material | `material`, `walls`, `roof` | O nome de uma linha da tabela de materiais (§4) |
| Região | `regions` | Um pedaço de chão com nome e caráter: bairro, floresta, deserto |

O vão e a passagem ficam separados porque são coisas diferentes: um túnel tem espaço dentro, desaba e alaga; uma porta, não. A `Opening` da RFC-0040 §1 já era uma passagem, e passa a se chamar assim.

**Medidas**, iguais nos três:

- **No chão, tiles inteiros.** `at = [x, y]` é o canto noroeste, `size = [largura, profundidade]`, e o `y` cresce para o sul. Um vão tem um ou mais tiles inteiros. Isso resolve pela raiz o arco que se desenha com 2 tiles e deixa passar 1 (issue 523).
- **Para cima, Z.** `z` é onde o chão está e `height` é sempre altura.
- **O que é fração vai em milésimos**, com `_permille` no nome. Não há número com vírgula.
- **Uma forma é uma faixa** (`line` com `width`) **ou uma mancha** (`outline`).

### 3. Prédio

O prédio se escreve como o Sobrado da Aurora já se escreve: um desenho por pavimento, que se confere com os olhos na revisão.

```toml
[building]
use = "house"
walls = "plaster"
roof = "tile"

[[storeys]]
spaces = { 1 = "hall", 2 = "study", 3 = "kitchen" }
plan = """
###############
#k.k.k#o..s.gx#
#.....#.......#
#..2..#...3...#
#w....#....t..#
#c....#....q..#
###+######+####
#f...........n#
#......q......#
#..1...t......#
#......q.....p#
#n...>>>>....u#
##+############
"""
```

- O alfabeto é o de `city.toml`, com dois sinais a mais: `=` é janela e `/` é arco, sem folha. Um desenho sem nenhum `=` recebe as janelas pela regra da cidade, como hoje.
- `inner_walls` dá outro material às paredes de dentro. `open_air = [n]` diz que o espaço `n` não tem telhado ou é um alpendre.
- **Todo pavimento tem 20 de Z**, a altura da parede do jogo clássico e a que os 1.941 prédios da cidade já usam. Um salão alto, como o do templo, ocupa dois.
- O prédio não diz onde fica. Quem o põe num lugar é a paisagem (§6), então o mesmo desenho serve à cidade, à estrada e à dungeon.
- Um prédio que não caiba abaixo do teto do mapa (Z 127) é recusado ao ser posto, com a razão.

**O que se perde:** a parede fina, a porta mais estreita que um tile e as fórmulas do blueprint (`hall_width_q` de 16 a 32). As fórmulas não fazem falta hoje: só os guards e os testes compilam um blueprint fora dos valores padrão. Quem dá variedade à cidade é o gerador dela.

### 4. Uma tabela de materiais

`data/places/materials.toml` tem uma linha por material, e é o único lugar que diz:

- quanto a parede aguenta e quanto queima;
- se ela **segura** o que está em cima, e quantos tiles o telhado ou o piso vence sem apoio;
- quanto som e calor deixa passar;
- quanto de visão, som, fumaça e calor passa por porta, barricada, janela, arco e escada (`[openings]`);
- que peças do cliente a desenham.

Saem de cena a lista de paredes de `art.rs`, os números de `breaches.rs`, os de `rafdonia_structures.rs`, as `[assemblies]` repetidas em cada blueprint, `blueprints/profiles/` e `projection.toml`. Onde eles discordam, **vale o número de `breaches.rs`**, que é o que o jogador já encontra na cidade.

### 5. Andar

```toml
[floor]
size = [2048, 2048]
ground = "rock"          # rocha com espaços cavados; "open" é chão aberto
renews = "cycle"         # quando o ciclo vira; "slowly", aos poucos

[[passages]]
id = "east_grate_run"
from = "monument_hall"
to = "bladewolf_gate"
kind = "grate"           # o que há nela: tunnel, trail, door, grate, breakable_wall
material = "iron"
width = 6
sound_permille = 900
states = ["open", "collapsed"]
```

Os dois formatos de andar viram um. `ground` diz se o gerador cava salas na rocha ou limpa clareiras no mato, e a trilha do 2º andar é uma passagem como o túnel do 1º. `[[portals]]` marca os pontos de portal e `[tunnels]` diz como o gerador cava o que ninguém escreveu. No chão aberto, `[[regions]]` diz de que é cada trecho, de oeste a leste (floresta, cânion, cemitério, deserto). `owner`, num espaço, diz de quem é o ninho. As regras da RFC-0040 não mudam: o que está escrito fica onde está, e a semente muda só o resto.

### 6. Paisagem

```toml
[landscape]
size = [2400, 2400]

[[hills]]
name = "Olinda"
height = 34
width = 170
line = [[1540, 250], [1650, 330]]

[[waters]]
kind = "river"           # river, canal, basin, pond
name = "Tejipió"
width = 14
line = [[150, 1700], [270, 1690], [400, 1660]]
```

`grounds` são os solos (mangue, areia, recife, alagado, cemitério, forte), `ways` são estradas, ruas e pontes, e `regions` são os bairros. O traçado da cidade e a ilha em volta são dois documentos deste tipo.

- `[[buildings]]` põe um prédio: `document = "aurora_house"`, e ou `region = "boa_vista"`, para a cidade escolher a quadra, ou `at` e `front`, para um ponto exato.
- `[fills.*]` diz como uma região se enche de casas (tamanho das quadras, paredes, telhados, peso dos usos). São os `[characters]` de hoje.
- A ordem no arquivo não importa. O que fica por cima do quê é regra do gerador.

A costa, as árvores e as pedras continuam sendo da semente, e o tile continua sendo só projeção (RFC-0009).

### 7. A planta: o que sai do documento

> Emendada por [RFC-0068](0068-the-carta-map-format.md) §3 e §4: a planta dorme na carta, como partes e pares, e uma parte acorda quando algo a atinge. Ainda não foi feito (passo 4 dela); até lá vale o texto abaixo.

O documento de um prédio, ou o gerador da cidade, produz uma **planta**: espaços, paredes, vãos, materiais, escadas e o que cada parede segura. É a `BuildingPlan` de hoje, com material e apoio. Ela não vive no mundo e não gasta tick. Dela saem três coisas:

| Sai | Quando | Quem usa |
| :--- | :--- | :--- |
| **O mapa**: peças paradas (*statics*) e folhas de porta | ao erguer o prédio, uma vez | quem anda, quem olha, o cliente |
| **A resposta "o que esta parede segurava?"** | quando uma parede quebra | a quebra e o desabamento |
| **O prédio vivo**: ar, calor e som por cômodo | só enquanto há fogo ou fumaça nele | o incêndio |

Por isso a imagem é parada e o prédio ainda cai. A imagem não sabe de nada; a planta sabe, e só é consultada quando algo acontece.

**Prédio dormindo.** É só mapa. A porta é uma folha, como na cidade.

**Prédio atingido.** Todo dano entra pela mesma porta, venha de onde vier:

| Causa | O que faz com a parede |
| :--- | :--- |
| Golpe | gasta a parede em que se bateu |
| Bomba, magia | gasta **todas** as paredes ao alcance, menos quanto mais longe; ninguém precisa mirar nelas |
| Fogo | gasta a parede de material que queima, enquanto queima |
| Escombro | gasta a do vizinho em que cai |
| Fumaça | não gasta parede nenhuma: passa de cômodo a cômodo e faz mal a quem está dentro |

Parede que chega a zero sai do mapa e deixa entulho. Aí a planta diz o que ela segurava. Se o apoio que resta não basta, há um aviso curto e o trecho cai, de cima para baixo, com quem estiver em cima. Contas e números são do ciclo 20.

**Prédio acordado.** Fogo ou fumaça erguem o prédio vivo a partir da planta e do estrago que já existe. Quando acaba, o prédio intacto some; o que sofreu estrago fica, parado, até os pedreiros o consertarem (Emenda 2).

- **A parede que está de pé continua sendo do mapa**, também com o prédio acordado. Quem barra passo e vista é o mapa; o prédio vivo só calcula ar, calor e som. Cada tile que cai sai do mapa na mesma hora, como `breaches.rs` já faz, e a vista abre ali. Assim nenhuma parede existe em dois lugares.
- **A folha da porta é a dona do estado dela.** O prédio vivo lê se está aberta.

### 8. O que o op-log guarda

> Emendada por [RFC-0068](0068-the-carta-map-format.md) §6: o op-log cita a carta pela raiz, e o banco guarda as folhas. Ainda não foi feito (passo 2 dela).

Nunca a planta inteira. Um prédio posto é uma linha: o hash do documento, o lugar e para que lado olha. Um andar é o hash, a semente e o estado. Um desabamento é uma linha com o que caiu. O resto se recalcula.

O hash é do **sentido** do documento: mudar um comentário ou a ordem das linhas não o muda. Para reabrir um log antigo é preciso ter o documento antigo, e é a RFC-0055 (passo 3) que o guarda no banco. **O ciclo 19 depende disso**, e um ciclo aberto termina com a planta com que começou.

Esse é o hash que o op-log cita. A tabela `place_documents` guarda cada documento sob outro, o do **texto**: dois textos de mesmo sentido podem ter sintaxes diferentes, e o ciclo precisa do que o seu build sabe ler.

### 9. O que o leitor confere

Recusa o documento inteiro, com o arquivo, o lugar e a razão:

- **Em todos:** palavra que não conhece, nome repetido, nome citado que não existe, algo fora dos limites, medida quebrada.
- **Prédio:** espaço aonde não se chega da rua, parede que não separa nada, janela tapada por outra parede, escada que não encosta no pavimento de cima, tile em branco, piso ou telhado sem apoio.
- **Andar:** sala isolada, subida mais íngreme que um passo, ponto de portal fora do espaço dele.
- **Paisagem:** contorno com menos de três pontos, morro íngreme demais para subir, ponte sem duas margens, prédio que não cabe.

Os guards da RFC-0065 §6 que ainda fazem sentido viram estes. A lista de documentos é fixa no código, sem descoberta automática (RFC-0055).

No ciclo 15 três coisas ainda não são conferidas, porque dependem de peças de outros ciclos: até onde um piso ou telhado vai sem apoio (pede `materials.toml`, ciclo 16), as `[fills.*]` (ciclo 23, com a cidade; até lá o leitor as recusa) e a altura do prédio no mapa, que só se sabe ao pô-lo no terreno (ciclo 17). Hoje todo pavimento cobre o de baixo por inteiro, então nenhum fica no ar.

### 10. O que acontece com cada arquivo

| Hoje | Vira | Ciclo |
| :--- | :--- | ---: |
| 5 blueprints, `profiles/`, `projection.toml`, SVGs | 5 `building` redesenhados em tiles e `materials.toml` | 16 |
| `[[drawn]]` de `city.toml` | `building` | 18 |
| `floor1_crystal_cavern`, `bloody_citadel`, `floor2_open_lands` | `floor` | 19 |
| `chart.toml`, `wilds.toml` | `landscape` | 23 |
| bairros e caráter de `city.toml` | `regions` e `fills` da paisagem da cidade | 23 |
| nomes de gente, moradores e ofícios de `city.toml` | conteúdo da RFC-0055 | fora |

Cada arquivo troca de forma num PR em que um teste prova que o mundo sai igual ao de antes, em várias sementes, e só então o leitor antigo sai. Os 5 blueprints são a exceção: hoje nenhum está num mapa, e eles mudam de medida.

## O que esta RFC corrige na RFC-0065

A escolha que ela deixou aberta não foi por nenhuma das três opções como estavam escritas. **Da 3** vem a base: o compilador gera o que a cidade já usa, e o jogador vê. **Da 2** vem o alcance: um modelo só, para tudo. **Da 1** nada fica. O prédio vivo da §4 continua, só para quando há fogo ou fumaça.

A Emenda 1 mandava medir antes de migrar a cidade inteira como prédio vivo. A medida nunca foi registrada. Feita agora, numa máquina de nuvem de 4 núcleos e **não na `metis`**, ela reprova em memória e em incêndio:

| Meta da Emenda 1 | Limite | Medido |
| :--- | ---: | ---: |
| Memória | 256 MiB | 617 a 619 MiB com a cidade; 282 com 1.900 blueprints |
| Banco | 64 MiB | 34 a 56 MiB; com o WAL, 67 a 112 |
| Tick parado, p99 | 500 µs | perto de 0 |
| Tick com 20 incêndios, p99 | 5.000 µs | 7.700 a 17.600 |

A ilha inteira, com a mesma cidade como mapa, ocupa 39 MiB, e um passo com a vista leva 1,5 µs contra 680 a 960.

Também não valem mais, na RFC-0065:

- "paridade funcional superior" (Emenda 1): faltam quebrar a parede com ferramenta, os pedreiros, a porta que fecha sozinha e subir de pavimento;
- a cidade "pode subir" como prédio vivo: na ordem em que o servidor liga, sobem 70 de 1.941, porque as portas já estão no lugar;
- a §8, escrita antes de as paredes barrarem e de o cliente receber o prédio.

## Invariants

1. Um lugar é escrito num documento só, e um leitor só o lê.
2. O mesmo documento e a mesma semente dão o mesmo mapa, tile por tile, em qualquer máquina. Só inteiros.
3. Prédio em que nada acontece não gasta tick e não tem entidades próprias além das folhas de porta.
4. Parede de pé está no mapa; parede caída, não. Nunca nos dois estados.
5. Um vão tem um estado, o da folha.
6. O que uma parede segura vem da planta e da tabela de materiais. Ninguém o escreve à mão.
7. O op-log não guarda planta.
8. Um número de material tem um lugar só.

## Consequences

- Quem sabe ler um documento sabe ler os três, e um prédio novo é um desenho que qualquer um confere.
- A cidade continua custando o que custa hoje. O custo do prédio vivo aparece só onde há incêndio.
- Perdem-se a parede fina e o prédio por fórmula.
- `blueprints/` acaba, e `dss-bim-compiler` acaba quando os guards e o leitor dele tiverem passado para `uo-data`.
- Os 5 blueprints ficam mais baixos: de 3 a 4 metros de pé-direito para o de uma casa da cidade. Com isso a issue 132 do dss-client (vão entre os pavimentos) deixa de existir em prédio parado.

## Alternatives rejected

- **Duas linguagens, uma para prédio e outra para mapa.** A cidade é as duas coisas, e a fronteira passaria no meio dela.
- **Um documento só, sem tipos.** Tudo seria opcional, e o leitor não saberia o que cobrar.
- **Escrever tudo por eixos e milímetros, como o blueprint.** Guarda a parede fina, que o mapa não sabe mostrar, e ninguém enxerga a casa lendo o arquivo.
- **Todo prédio vivo o tempo todo.** Medido acima: 16 vezes a memória.
- **Só mapa, sem planta.** É o mais barato, mas a imagem não sabe o que segura o quê, e nada desaba.
- **Pavimento mais alto, com peças de parede empilhadas.** Mantém os 3 metros dos blueprints, mas a cidade, as escadas e a regra de quem está em qual pavimento contam com 20.
- **Tiled, CentrED ou MapWeaver como formato.** Guardam tiles, não cômodos nem apoio. Servem para olhar e, um dia, para importar.

## Rollout

| Ciclo | O que entra | Pronto quando |
| ---: | :--- | :--- |
| 15 | Esta RFC, o leitor dos três tipos | um exemplo real de cada tipo é lido e conferido |
| 16 | Prédio vira mapa, `materials.toml`, os 5 redesenhados | um teste vai da rua a cada cômodo |
| 17 | O primeiro prédio num servidor comum | alguém entra, sobe e volta |
| 18 | A cidade | peças e portas iguais às de hoje, em várias sementes |
| 19 | As dungeons (depende da RFC-0055, passo 3) | chão idêntico; reiniciar no meio do ciclo não muda nada |
| 20 | Desabamento e bomba | uma bomba ao lado derruba um trecho, e a ruína é a mesma ao religar |
| 21 | Acordar e dormir | 20 incêndios dentro das metas, medidos na `metis` |
| 22 | Fogo seguro no jogo | há tempo de fugir; casa de madeira queimada desaba |
| 23 | Paisagem e ferramentas | não sobra leitor antigo; a ilha sai idêntica |

### Emenda 1 (2026-12-28) — Spans verticais, sustentação fora de prédios, dissipação ao ar livre e drenagem D8

Em vez de uma RFC concorrente (`GeoBIM-lite`), quatro capacidades que faltavam entram como extensão direta desta RFC — preservando 100% o modelo de **mapa estático por padrão + acorda sob demanda** e **tiles inteiros**:

1. **Spans verticais em masmorra aberta (`floor` / `landscape`):** guardar no mapa estático colunas com múltiplos spans inteiros `(floor_z, ceiling_z: Option<i8>, surface)` (estilo `CompactHeightfield`), sem criar entidade no Flecs enquanto estiver intacto. Destrava pontes naturais sobre cânions e cavernas em vários níveis com o mesmo custo baixo de memória do mapa parado.
2. **Sustentação (`Supports`) fora de prédios (Ciclo 20):** usar a mesma consulta sob demanda da planta em quebra/desabamento para pilares de ponte natural e arcos de caverna — acordando no Flecs apenas o subgrafo estrutural do trecho atingido.
3. **Dissipação de fumaça/calor para o ar livre (`ceiling_z == None`, Ciclos 21–22):** quando um incêndio acorda um prédio e encontra uma janela quebrada ou breach dando para fora, tratar o tile externo como um sumidouro efêmero com dissipação alta (sem acordar o bairro/distrito inteiro no Flecs), voltando a dormir assim que a pluma zera.
4. **Drenagem D8 inteira no gerador `landscape` (Ciclo 23):** rodar o cálculo de escoamento D8 apenas na geração offline de `data/places/` para derivar riachos, vaus e pântanos deterministicamente, gravando só o tile final no mapa estático (custo zero no runtime).

### Emenda 2 (2026-12-29) — O fogo chega às casas da cidade

Até aqui só um teste acordava um prédio. Agora o que queima no mundo (a química do servidor) acorda a casa de Rafdonia em que está, ou a casa em cuja parede encosta, se essa parede queima (`crates/uo-world/src/city_fire.rs`).

1. **Quem lembra o estrago é o prédio.** A §7 dizia que o prédio vivo some quando o fogo acaba. Isso vale para o que saiu inteiro. O que perdeu parede, ou parte dela, fica no mundo até os pedreiros o consertarem: é ele que sabe, também depois de um restart, o que sobrou de cada parede. Com o ar calmo ele não entra em conta nenhuma do tick, e a invariante 3 continua valendo para prédio em que nada aconteceu.
2. **Uma parede leva pelo menos 5 s para queimar inteira**, por mais quente que esteja. Sem esse piso, uma casa pequena acabava em menos de um segundo, e o ciclo 22 pede tempo de fugir.
3. **Casas vizinhas dividem a parede do mapa**, então duas delas podem estar acordadas uma ao lado da outra. Prédio que traz as próprias paredes continua sem dividir chão com ninguém.
4. **O trabalho tem teto por tick:** uma casa acorda e poucas paredes saem do mapa em cada um. Numa rua inteira em chamas, o resto espera a vez, e o calor de quem espera fica guardado. Guarda-se até um segundo dele, e a casa que não pode acordar, porque um prédio com paredes próprias está no lugar, perde a vez por 5 s e não segura as outras (issue #707). Com 20 casas de madeira ardendo e 19 em ruína, o tick na `metis` ficou em 2,0 ms no meio e 3,7 ms no p99, contra a meta de 5.
5. **Só onde o cliente recebe o mapa do servidor** (`live_map`). Em outro lugar o jogador continuaria vendo a parede que caiu, então nada queima.

O que ainda falta: nada no jogo acende o primeiro fogo, e qual coisa pode fazê-lo é decisão do dono. A folha da porta fica de pé numa parede que queimou, e o piso fica quando as paredes do pavimento caem. Um buraco aberto com ferramenta não deixa a fumaça sair.

### Emenda 3 (2026-12-30) — Fumaça, calor e queda acabam como um golpe

Até aqui a fumaça, o calor e a queda de um pavimento só baixavam os pontos de vida: quem chegava a zero ficava de pé, sem desmaiar nem morrer, e o jogador não era avisado de nada (issue #637).

1. **Quem perde o último ponto cai como cairia por um golpe ou por veneno:** o explorador desmaia e gasta uma carga, ou morre de vez se não tem nenhuma (RFC-0033 §6, RFC-0043 §3). Os outros morrem e deixam o corpo. Ninguém leva a culpa nem o mérito.
2. **Quem está desmaiado não perde mais nada na fumaça**, como já é com golpes. Mas acordar ou ser levantado ali dentro é voltar a respirar a mesma fumaça, com um ponto de vida, e cair outra vez gasta outra carga. Resgatar é tirar a pessoa de lá.
3. **Quem cai de um pavimento chega ao chão antes do dano**, então o corpo fica embaixo, e o jogador se vê lá.
4. **O comando é `Hurt` (273).** O `ApplyAtmosphereHazard` (388) fica para os logs antigos, que se repetem como foram.

### Emenda 4 (2026-12-30) — A chama fere quem está perto

Até aqui o calor do que queima só chegava às coisas: dava para ficar de pé sobre um baú em chamas, na rua, sem perder nada (issue #641).

1. **Uma regra para todos os corpos,** jogador ou criatura, seja de quem for o fogo. O calor chega ao corpo como chega às coisas: inteiro no mesmo tile, metade no tile ao lado, nada a dois. Não passa de um pavimento a outro, nem por parede ou porta fechada, nem para o corpo nem para as coisas (issue #679): dentro de uma casa, quem leva o fogo para cima é o ar e a parede que queima.
2. **Cada 50 de calor tiram um ponto por segundo.** Um baú de carvalho tira 5 de quem está em cima e 2 de quem está ao lado. Vários fogos se somam até 10 por segundo, o mesmo teto do pior ar de um cômodo, para que 100 pontos durem os 10 s de fuga do ciclo 22.
3. **Ninguém paga duas vezes.** A chama cobra no mesmo tick em que o ar do cômodo cobra, e vale só o pior dos dois.
4. **O que se veste protege pelo material,** como um baú protege o que guarda, mas só a parte do corpo que cobre (a "regra dos nove" das queimaduras). Peça quebrada, ou sem material conhecido, não protege.
5. **O comando é o mesmo `Hurt` (273),** e quem perde o último ponto cai como na Emenda 3.

Como a cobrança é uma vez por segundo, quem atravessa um fogo pequeno correndo pode passar entre duas delas. O ar já é assim.

### Emenda 6 (2026-12-30) — Quem mora na cidade foge do fogo e avisa

Até aqui um morador cuja casa queimava seguia a rotina da hora, e dormia na fumaça (issue #642).

1. **Uma regra simples, sem modelo.** Um cômodo com ar ruim, pelo mesmo limite do aviso "Saia do prédio!", alarma o prédio. Quem está nele ou a até 3 tiles sai correndo, mesmo que nenhum jogador veja. Só vale para gente que o shard conduz, que não luta nem segue ordens de alguém. A conta parte dos prédios que queimam, nunca dos moradores.
2. **Sai pelo caminho livre mais perto,** com os passos e as portas da rotina. Primeiro procura um caminho longe do calor do que queima, depois um que só não pise no fogo, e atravessa o fogo só se não houver outro.
3. **Espera na rua até o ar acalmar e nada mais estar para cair.** Depois volta ao que a hora pede, mesmo que a casa tenha perdido paredes: o piso e o telhado ficam.
4. **Avisa em voz alta,** no alcance da fala: cada um grita no máximo uma vez ao fugir e outra já na rua, onde diz para que lado é o fogo, e sobre cada prédio há no máximo um aviso a cada 3 s.
5. **A lista de quem fugiu não é gravada.** Os passos vão para o op-log como os da rotina. Depois de um reinício, quem ainda está lá dentro foge de novo, e quem mora ali e está por perto continua esperando até o ar acalmar de todo.

Fogo na rua, sem prédio com ar ruim, ainda não assusta ninguém. Os moradores continuam invulneráveis ([RFC-0026](0026-people-and-vendors.md)): a fumaça não os fere, e eles fogem assim mesmo.

## Follow-ups

- Tranca, barricada e placa de prédio desenhado ainda não têm letra. Entram no ciclo 23.
- Só casa e loja de 7 a 25 tiles se desenham hoje. O templo e a guarita pedem mais usos (ciclo 16).
- A RFC da vista e esta combinam numa regra só: a parede de pé tapa pelo mapa, com o prédio dormindo ou acordado (§7). Quando as duas estiverem no repositório, uma cita a outra.
- Um editor que mostre o desenho enquanto se escreve pode vir depois. O atlas já mostra a planta.
