# RFC-0065: Edificações Paramétricas BIM-Lite (`dss-bim`) (pt-BR)

- **Status:** Accepted (2026-12-30; proposed 2026-12-27)
- **Amended by:** [RFC-0067](0067-one-language-for-places.md) §1, §2, §3, §8, "A decisão que fica para o dono" e a Emenda 1 (o prédio intacto é mapa; o vivo só sobe quando algo acontece; o blueprint paramétrico sai)
- **Owner:** `dss-bim-compiler` (blueprint, `.dssbim`, planta em SVG, os oito guards), `uo-ecsr` (componentes, relações, propagação), `uo-db` (comandos 380–389), `uo-world` (carregador e tick), `blueprints/` (os dados)
- **Depends on:** [RFC-0001](0001-ecsr-not-a-tree-architecture.md) (relações, não árvore), [RFC-0008](0008-op-log-ledger.md) (comandos, fatos, replay), [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) (planta dos andares e dos prédios da cidade), [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) (som por mil, verbos físicos)

> Aceita em 2026-12-30, já emendada. O que ainda vale é o prédio vivo do §4 (componentes, relações e comandos), que sobe só quando há fogo ou fumaça. O blueprint, o compilador `dss-bim-compiler`, o `.dssbim` e os guards do §6 saíram com o PR #545, e os prédios se escrevem em `data/places/` ([RFC-0067](0067-one-language-for-places.md) §3 e §10).

## Context

Um prédio do shard é hoje um desenho com colisão. A cidade de Rafdonia já sabe um pouco mais: a RFC-0040 §4 dá a cada prédio uma planta de cômodos, paredes e vãos (`BuildingPlan`) e uma folha a cada porta (`Door`). Mas essa planta serve para sintetizar e desenhar a cidade. Ela não vive no mundo, não diz de que uma parede é feita, quanto ela aguenta nem quanto som, fumaça e calor passam por ela.

Falta uma fonte única da verdade para um prédio que:

1. **se escreve uma vez**, como parâmetros e cômodos, sem ninguém posicionar parede por parede;
2. **se simula**: o mesmo grafo que o servidor guarda é o que o som, a fumaça e os passos percorrem, e um buraco na parede muda esse grafo;
3. **se confere sozinha**: um cômodo sem porta ou uma porta onde ninguém passa não chega ao jogo.

**Não são objetivos:** importar ou exportar IFC4/STEP no servidor, resolver restrições com Z3 ou SolveSpace, geometria curva, análise estrutural por elementos finitos.

## Decision

### 1. Dois passos: compilar fora, hidratar dentro

> Emendada por [RFC-0067](0067-one-language-for-places.md) §7: a planta vira mapa ao erguer o prédio. As entidades do §4 só sobem enquanto há fogo ou fumaça nele.

`dss-bim-compile` lê um blueprint em TOML e produz um `.dssbim`: células, paredes e portais já resolvidos, em bytes que terminam no BLAKE3 de tudo o que veio antes. O servidor nunca lê o TOML. `uo_world::raise_building` transforma os bytes no comando `RaiseStructure`, que leva a planta inteira. O replay não precisa do blueprint nem do `.dssbim`.

### 2. A grade

> Emendada por [RFC-0067](0067-one-language-for-places.md) §2 e §3: a planta passa a tile inteiro, e todo pavimento tem 20 de Z.

- **Planta:** `Q` = 250 mm, um quarto de tile, em `i32`.
- **Pisos e pés-direitos:** passos de 500 mm.
- **Parede:** nasce da aresta entre duas células e é **uma só** para as duas. A espessura, de até 250 mm, se divide pelos dois lados do eixo.
- **Só inteiros.** O que passa por uma parede ou folha é **por mil**, como o som da RFC-0041 §2, e não `f32`: o replay da RFC-0008 compara o mundo bit a bit. Os decimais do TOML são lidos do texto para milésimos, sem passar por ponto flutuante. Decibéis viram fator de alcance por uma tabela.

### 3. O blueprint

> Emendada por [RFC-0067](0067-one-language-for-places.md) §3: um prédio é um desenho de uma letra por tile, sem fórmulas.

`blueprints/buildings/<id>.toml` tem parâmetros com faixa, valores derivados deles, eixos, camadas construtivas, um pavimento, células e portais. Um portal diz **que duas células ele liga e em que eixo**, nunca uma coordenada solta. `blueprints/profiles/` tem as folhas de cada perfil de material, e `blueprints/projection.toml` diz o que o cliente sabe desenhar. O SVG ao lado de cada blueprint é gerado e vai no repositório, para a revisão ver a planta.

A chave de cada parte é o começo do BLAKE3 de `(blueprint, semente, caminho)`: a mesma em qualquer mundo.

### 4. No mundo

| Componente | O que é |
| :--- | :--- |
| `StructureRoot` | O prédio: hash do blueprint, origem, quartos de volta, tiles que ocupa |
| `BlueprintKey` | A chave da parte no blueprint |
| `SpaceCell` | Cômodo ou pátio: limites, piso, pé-direito, volume, `Enclosure`, `cutaway_group` |
| `BoundarySegment` | Parede: extremos, espessura, altura, camada, `hp`, o que passa por ela |
| `WallPortal` | Porta, janela, arco ou brecha: posição na parede, `WallPortalState`, o que passa pela folha fechada |
| `AirtightDirty` | Marca do cômodo cuja parede mudou |

`(parte, PartOfStructure, prédio)`, `(célula, BoundedBy, parede)`, `(portal, HostedIn, parede)` e `(portal, Connects, célula)`. Um portal com um só `Connects` dá para fora. As três últimas são `DontFragment`: o grafo não parte tabelas.

| Código | Comando | O que faz |
| ---: | :--- | :--- |
| 380 | `RaiseStructure` | Põe o prédio de pé, com zero a três quartos de volta. Recusa inteiro o que não fecha, sai do mapa, cai sobre outro prédio ou sobre uma porta da cidade |
| 381 | `SetWallPortal` | Abre, fecha, tranca ou barra. **Só o estado muda** |
| 382 | `StrikeWall` | Tira `hp`. Em zero, abre uma `Breach` no maior trecho livre da parede; se não cabe uma pessoa ao lado das portas, elas caem junto (`Destroyed`) |
| 383 | `SettleAir` | No tick seguinte, refaz `Enclosure`: `Indoor` vira `SemiOpen` se há buraco para fora (direto ou por outro cômodo já aberto), e volta a `Indoor` quando todas as paredes do perímetro estão íntegras e sem buracos |
| 384 | `RepairWall` | Restaura `hp` até `max_hp`. Ao completar uma parede rompida, remove suas brechas (`Breach`), restaura portais caídos (`Destroyed`) e marca os cômodos vizinhos com `AirtightDirty` |
| 385 | `DemolishStructure` | Despawna o prédio e todos os seus portais, paredes e células em ordem determinística, liberando o terreno |

- **A permeabilidade não é guardada.** `WallPortal::permeability` a calcula do estado, então as duas não podem discordar: tudo passa se está aberto ou destruído, o que a folha deixa se está fechado ou trancado, metade disso se está barrado.
- **Uma brecha entre dois cômodos fechados não os abre ao tempo.** Os dois continuam `Indoor`; o que muda é o que passa de um para o outro.
- **Som:** `Structure::sound_between` acha o caminho que mais deixa passar, por portais e pelas próprias paredes. O som entra de fora e sai para fora, mas não contorna o prédio.
- **Fumaça e gás:** `Structure::spread_gas` dá um passo de troca por área aberta e volume. Entre cômodos nada se perde; o que sai, saiu.

### 5. O compilador

```sh
cargo run -p dss-bim-compiler -- blueprints/buildings/stone_cottage_v1.toml --out cottage.dssbim --emit-map cottage.dssmap --emit-svg cottage.svg
```

`--param nome=valor` e `--seed n` dão outra casa do mesmo blueprint.

O mesmo `Blueprint` compilado vira também o mapa estático: `map::project` (e `--emit-map`) lê a planta e a tabela de arte de `blueprints/projection.toml` (`[materials]`, `[floors]` e `[stairs]`) e produz o `.dssmap`, com os statics clássicos (piso, parede, telhado e degraus), as folhas de porta como objetos e o grafo de cômodos (células, vãos e escadas) com o lugar de cada peça. A projeção é determinística e recusa plano fora da grade de tiles inteiros.

### 6. Os guards

`cargo xtask guards` compila cada blueprint nos valores padrão e nos cantos das suas faixas:

| Guard | Recusa |
| :--- | :--- |
| `bim::dag_integrity` | parâmetro sem valor, conta que dá volta |
| `bim::quantization_contract` | medida fora da grade |
| `bim::tile_grid` | parede, cômodo ou vão fora da grade de tiles inteiros (`TILE_Q = 4 Q`); portas, arcos e janelas precisam de largura múltipla de 4 Q e início em borda de tile (`início da parede + offset_q` múltiplo de 4 Q), com a medida atual e a regra na mensagem |
| `bim::cell_airtightness` | cômodo fechado sem parede em toda a volta ou sem cobertura |
| `bim::navigation_clearance` | passagem com menos de 800 mm livres de largura ou 2.000 mm de altura |
| `bim::reachability` | cômodo jogável a que não se chega de fora |
| `bim::clash_and_support` | células ou portais sobrepostos, vão maior do que a cobertura aguenta |
| `bim::projection_parity` | camada ou encontro de paredes que o cliente não sabe desenhar |
| `bim::hermetic_determinism` | dois resultados do mesmo blueprint, ou um SVG que não é o dele |

O exemplo errado (`tests/fixtures/sealed_room_and_narrow_door.toml`) tem um quarto lacrado e uma porta estreita, e um teste exige que os guards o acusem. Os fixtures `tests/fixtures/door_one_and_half_tiles.toml` e `tests/fixtures/door_off_tile_start.toml` exercitam o `bim::tile_grid`: porta de 1,5 m (6 Q) e porta desalinhada (início em 3 Q) são recusadas com a medida e a regra (`issue #523`).

### 7. O que a v1 prova

Um teste num shard headless compila `stone_cottage_v1`, ergue o chalé, faz barulho e fumaça no salão e mede no quarto (fumaça: 1.000.000 de unidades, 20 passos):

| Entre o salão e o quarto | Som que resta (por mil) | Fumaça que chegou |
| :--- | ---: | ---: |
| Porta fechada | 200 | 15.684 |
| Porta aberta | 1.000 | 225.914 |
| Porta fechada e brecha na divisória | 1.000 | 282.935 |

Depois ele abre a parede de fora, vê os dois cômodos virarem `SemiOpen` no tick seguinte e repete o op-log inteiro, que dá o mesmo mundo.

### 8. O que a v1 ainda não faz

> Corrigida em 2026-12-28 pela [RFC-0067](0067-one-language-for-places.md): esta lista é de antes dos Ciclos 1 a 13. Desde então as paredes barram passo e vista, o cliente recebe o prédio, há segundo pavimento e incêndio, e o `uo-world` ergue prédios ao ligar. O `uo-server` ainda não passa essa configuração, então nenhum servidor de verdade tem um prédio destes. A ação de conserto ainda não chega ao jogador.

- **Nenhum shard ergue um prédio sozinho.** Só o comando 380 o faz, e hoje só os testes o mandam.
- **As paredes ainda não barram passo nem vista**, e nada vai ao cliente: faltam tiles, arte e pacotes. O jogador ainda não vê estes prédios.
- **Um pavimento.** `VerticalLink`, `Supports`, `StairLink` e lajes que se apoiam em paredes vêm com o segundo.
- **Ninguém guarda fumaça no mundo.** `spread_gas` é o passo; falta um incêndio que o chame a cada tick. `heat`, `sight` e `flammability` são gravados e ainda não são lidos por regra nenhuma.
- **Conserto e demolição (Ciclo 1):** `RepairWall` (384) e `DemolishStructure` (385) já existem no ECSR e no op-log; falta expor a ação de reparo/demolição ao jogador e aos NPCs pedreiros.

## A decisão que fica para o dono: dois modelos de prédio

> Decidido em 2026-12-28: [RFC-0067](0067-one-language-for-places.md). Uma linguagem só para tudo, com o prédio intacto como mapa e o vivo só quando algo acontece.

A RFC-0040 §4 já dá planta e porta aos prédios da cidade, e esta RFC dá outras às edificações de blueprint. Os dois modelos dizem coisas parecidas:

| | Cidade (RFC-0040) | Blueprint (esta RFC) |
| :--- | :--- | :--- |
| De onde vem | manifesto e semente | TOML escrito à mão ou por gerador |
| Onde vive | `BuildingPlan` em `uo-data`, dado de leitura | entidades e relações no mundo |
| Grade | tile inteiro; a parede ocupa tiles | quarto de tile; a parede é uma aresta |
| Porta | item `Door`; fechada, é uma `Barrier` que quebra | `WallPortal`, com cinco estados |
| Parede que quebra | tile a tile, com entulho, e os pedreiros a refazem | `StrikeWall` abre uma brecha; sem conserto |
| Andar de cima | sim, por escada | não |
| Som e fumaça por cômodo | não | sim |
| O jogador vê | sim | não |

Na v1 eles **não se encontram**: nenhum prédio da cidade é uma `Structure`, e `RaiseStructure` recusa um terreno onde há porta da cidade. Nenhum vão tem dois estados. Antes de o primeiro blueprint ir para o mapa, é preciso escolher:

1. **Ficam os dois, cada um com os seus prédios.** Num prédio de blueprint, a folha que o jogador vê é um `Door` que obedece ao `WallPortal`. É o mais barato. A cidade fica sem som nem fumaça por cômodo.
2. **A cidade passa para este modelo.** `BuildingPlan` vira `StructurePlan`, e `Door` passa a ser só a folha à vista em toda parte. Um modelo só, e a cidade inteira simula. São uns 1.900 prédios e 4.400 folhas de porta, com várias entidades por prédio: é preciso medir memória, tamanho do save e tick antes.
3. **Este modelo cede ao da cidade.** O compilador passa a gerar plantas da cidade, e os componentes do §4 saem. O som e a fumaça são reescritos sobre `BuildingPlan`, as folhas `Door` e as paredes quebradas do PR #500. Aproveita tudo o que a cidade já tem e o jogador já vê. Perdem-se a parede fina, a porta barrada e o vão mais estreito que um tile.

A proposta é a 1 enquanto nenhum prédio de blueprint vai para o mapa, e escolher entre a 2 e a 3 antes que o primeiro vá. O modelo da cidade já traz as escadas, os moradores e as paredes que quebram, que entraram juntos no PR #500. Nada na v1 impede nenhuma das três.

### Emenda 1 (Ciclo 7) — Decisão Formal para Rafdonia e Critérios de Escala

> Substituída pela [RFC-0067](0067-one-language-for-places.md). A medida, feita fora da `metis`, reprova a Opção 2 em memória e no tick com incêndio. A "paridade funcional superior" do item 1 não se confirmou: faltam a parede que quebra tile a tile, os pedreiros, a porta que fecha sozinha e a escada que se sobe andando.

Com a conclusão dos Ciclos 1–6 (ciclo de vida completo `380..=387`, colisão, LOS, som vivo, boot declarativo, protocolo `0xBF 0x4E5B` + projeção no `dss-client`, atmosfera/incêndio/clima e multi-pavimento v2 com `VerticalLink` e guarda vertical `Supports`), a decisão fica formalizada da seguinte forma:

1. **Opção 3 rejeitada definitivamente.** O modelo `Structure` provou paridade funcional superior ao `BuildingPlan` de tile inteiro (paredes finas de 120–250 mm, 5 estados de portal, brechas reparáveis, propagação de som/fumaça/calor por cômodo e multi-pavimento com escadas), não havendo justificativa para descartar os componentes do §4.
2. **Regra de decisão objetiva entre Opção 1 (híbrido) e Opção 2 (migração total de Rafdonia):** reproduzir o benchmark de escala com:
   ```bash
   cargo run --release -p uo-bench -- bim-scale --buildings 1900 --active-fires 20 --ticks 100
   ```
   - **Aprova Opção 2 (migrar os ~1.900 prédios / ~4.400+ portais de Rafdonia para `Structure`)** se todas as 4 metas passarem no hardware alvo (`metis`):
     - Delta de `VmRSS` <= **256 MiB** (~135 KiB por prédio);
     - Tamanho do banco SQLite (op-log) <= **64 MiB**;
     - Tick ocioso (`run_structures()` com 0 incêndios) **p99 <= 500 µs** (invariante de escrita zero);
     - Tick ativo (20 prédios em incêndio simultâneo) **p99 <= 5.000 µs**.
   - **Mantém Opção 1 (híbrido)** caso qualquer meta estoure, usando `Structure` nos edifícios canônicos e marcos interativos enquanto `BuildingPlan` permanece na malha procedural de Rafdonia até otimizações de arquétipo/compartilhamento de componentes.
3. **Catálogo canônico inicial (5 blueprints validados por `cargo xtask guards`):** `stone_cottage_v1`, `blacksmith_v1`, `inn_tavern_v2` (2 pavimentos), `temple_v1` e `watchtower_gatehouse_v1` (alpendre `SemiOpen`).


### Emenda 2 (Ciclo 16) — o compilador gera mapa e statics

A mesma planta compilada produz o que se vê, o que barra e o que se simula. `map::project` gera statics clássicos (piso, paredes, cobertura e escadas) a partir da tabela de material para arte em `blueprints/projection.toml`, as folhas de porta em objetos (uma por tile inteiro do vão) e o grafo de cômodos em tiles, incluindo o lugar das escadas. Um prédio dorme como mapa e statics; desperta no BIM vivo só quando fogo, fumaça ou som pedem.

Em statics toda parede ocupa um tile inteiro e todo vão tem largura de tiles inteiros: portas, arcos e janelas exigem `width_q` múltiplo de `TILE_Q` e início (`p0` da parede + `offset_q`) múltiplo de `TILE_Q`, verificado por `bim::tile_grid`. Os cinco blueprints do catálogo foram medidos de novo na grade de tiles e os SVGs regenerados. Pelas regras de passo do jogo, um teste vai da rua a cada cômodo de cada andar dos cinco blueprints com o chão em Z 0, 10 e 40.

### Emenda 3 (Ciclo 17) — o primeiro prédio num servidor comum

O `uo-server` ganha `[[structures]]` no arquivo de configuração: `blueprint` (um TOML de `blueprints/buildings/`) ou `file` (`.dssbim`), posicionado por `facet`, `x`, `y`, `z`, `rotation` e `seed`. Um prédio cujo footprint sai do mapa ou se sobrepõe a outro configurado é recusado ao ler a configuração, com o nome, o lugar e a medida do mapa; um que encontra outra construção ou porta da cidade no boot é registrado com aviso claro e não sobe.

O passo, a vista e os portais agora consultam só as paredes do andar em que o jogador está, com o Z da origem somado ao piso do cômodo e à escada, então a taverna de dois andares pode ser atravessada no térreo e a escada leva ao quarto de cima e de volta. Um teste de ponta a ponta sobe o servidor com `stone_cottage_v1` e `inn_tavern_v2`, entra no chalé, sobe ao quarto da taverna e desce; a imagem de referência do cliente (`tests/visual/golden/bim_tavern_cycle17_f{0,1}.png`) confere a planta dos dois andares no mapa nativo.

## Invariants

1. **O mesmo blueprint, os mesmos parâmetros e a mesma semente dão os mesmos bytes**, em qualquer máquina e em qualquer ordem das tabelas.
2. **Não há número de ponto flutuante** no compilador, no `.dssbim`, nos componentes nem na propagação.
3. **Entre duas células há uma parede por trecho**, compartilhada pelas duas.
4. **Abrir ou fechar um portal muda só `WallPortal.state`.** O que passa por ele é calculado.
5. **Uma parede rompida não recompila nada**: a brecha é um portal novo no grafo.
6. **`SettleAir` só entra no log quando uma parede mudou**: um tick parado não escreve.
7. **Um vão tem um estado.** Um prédio de blueprint não se ergue onde há uma folha da cidade.

## Consequences

- Um prédio novo é um arquivo TOML, com a planta à vista na revisão e os oito guards no CI.
- `blake3` entra como dependência, só no compilador, que `uo-world` usa para ler o `.dssbim`.
- O op-log guarda a planta inteira em cada `RaiseStructure`: alguns KB por prédio.
- Há dois modelos de prédio até o dono escolher.

## Alternatives rejected

- **Permeabilidade em `f32` como componente do portal.** Soma e produto de `f32` podem variar com a ordem e com o compilador, e o valor guardado pode discordar do estado.
- **Uma crate `dss-sim` para os componentes.** Quem guarda componentes, relações e fatos é `uo-ecsr`, e quem os muda é `uo-world`. Uma segunda casa para o estado do mundo teria o seu próprio op-log ou nenhum.
- **`Portal` e `PortalKind` como nomes.** `PortalKind` já é o dos portais do Labirinto. Daí `WallPortal`.
- **Usar `Space` e `Opening` da RFC-0040 §1.** Eles são a planta de um andar: retângulos de tiles e corredores que são lugares. Aqui o vão é um furo numa parede sem espessura de tile, e a parede tem vida própria.
- **O servidor ler o TOML.** Prenderia o replay ao compilador do dia.
- **IFC ou IndoorGML em runtime.** O modelo segue as partes deles (espaço, parede, vão, o que o preenche; célula e conectividade), não os arquivos.

## Rollout

1. **Neste PR:** o compilador, os guards, o chalé, os componentes, os comandos e o teste de propagação.
2. A escolha entre os dois modelos, acima.
3. Colisão, vista e folha à mostra; o primeiro chalé no mapa.
4. O que o cliente recebe: célula, parede, portal, número da camada e `cutaway_group`. Sprites, encontros de parede e sumiço do telhado são dele.
5. Fumaça e calor de um incêndio de verdade; o som da RFC-0041 §2 dentro de prédio.
6. Segundo pavimento.

## Follow-ups

- No chalé, `needs_hall_beam` pede uma viga acima de 14 Q, mas a cobertura declara vão de 24 Q e nada lê o valor derivado. Um dos dois números precisa mudar, ou a viga precisa existir.
- `front_door` e `hall_south_window` estão no eixo `y:1`, que é o lado **norte** no mapa do shard, onde o `y` cresce para o sul. Virar o prédio 180° (`rotation = 2`) os põe no sul.
- `shuttered_open`, do rascunho, é lido como `open`: a veneziana aberta ainda não é um estado.
- ~~Um cômodo `SemiOpen` por projeto, como um alpendre, ainda não troca ar com o lado de fora por si.~~ (Resolvido no Ciclo 1: `spread_gas` ventila o perímetro sem parede de células `SemiOpen` diretamente para fora.)
- A arte de cada camada: `blueprints/projection.toml` é a lista que o cliente precisa seguir.
