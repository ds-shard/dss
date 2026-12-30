# RFC-0068: A Carta: um Formato de Mapa que Guarda Relações, Não Imagens (pt-BR)

- **Status:** Accepted (2026-12-30)
- **Amends:** [RFC-0009](0009-terrain-cells-biomes.md) §1 e §8 (o que andar e ver leem; o pacote ao cliente), [RFC-0067](0067-one-language-for-places.md) §7 e §8 (onde a planta dorme, o que o op-log guarda)
- **Owner:** `uo-data` (`carta/`: codificador, leitor, conferência; `matter/`: o catálogo), `uo-world` (acordar, cicatriz, envio), `uo-db` (folhas guardadas por hash), `uo-protocol` (pacotes), `dss-client` (`Dss/Carta/`)
- **Depends on:** [RFC-0001](0001-ecsr-not-a-tree-architecture.md) (relações), [RFC-0006](0006-design-pillars.md) (B1 a B5), [RFC-0008](0008-op-log-ledger.md) (op-log), [RFC-0055](0055-world-data-out-of-the-binary.md) (conteúdo com hash), [RFC-0066](0066-field-of-view.md) (o cliente não recebe o que deve esconder)

## Context

Os lugares se escrevem em `data/places/` (RFC-0067). O que sai dali ainda vira `.mul`, um formato de 1997 que guarda **a imagem** do lugar: um número de arte e um Z por tile. O `.uop` é o mesmo `.mul` empacotado. Para saber se algo é parede, o shard pergunta à arte (`tiledata.mul`), e o que a parede segura, de que é feita e a que cômodo pertence se perde no caminho.

Esta RFC propõe o formato que fica entre o documento e o jogo. Ninguém o edita: ele é compilado, como um `.o`. O dono pediu que ele fosse **reproduzível e determinístico**, e isso decide a §1.

### O que foi medido

Um protótipo leu os três mapas que `uo-server --export-maps` escreve (Rafdonia, 1º e 2º andar, semente 24301), separou **matéria** (o que há ali, e em que altura) de **aparência** (qual desenho e cor) e codificou os dois em chunks de 32×32.

| Mapa | `.mul` (3 arquivos) | Matéria | Aparência | Chunks | Matérias distintas |
| :--- | ---: | ---: | ---: | ---: | ---: |
| 0, Rafdonia | 98.270 KiB | **1.645 KiB** | 11.523 KiB | 28.672 | 3.371 |
| 1, Caverna de Cristal | 93.927 KiB | **299 KiB** | 348 KiB | 28.672 | 1.356 |
| 2, 2º andar | 12.371 KiB | **613 KiB** | 1.522 KiB | 3.600 | 3.278 |

- **Em Rafdonia, 82% do que resta depois de comprimir é a arte do chão** (10.750 KiB), quase toda sorteio. A arte das peças (paredes, árvores, móveis) são 707 KiB. O mar é um tile de água sorteado entre quatro (`RafdoniaTerrain::sea`), então nenhum dos 28.672 chunks repete a aparência de outro. A matéria repete muito.
- **Ida e volta exata** nos 60.944 chunks, com a ordem das peças em cada tile. Codificar de novo o que se leu dá os mesmos bytes.
- **Mesma raiz** no mapa 2 com os chunks calculados em outra ordem, em 2 processos. Duas exportações da mesma semente são iguais byte a byte.

Limites: o protótipo é um script em Python, numa máquina só. A "matéria" dele é a classe do `tiledata` (nome, marcas, altura), não os materiais da RFC-0067, e ele não tem partes nem pares (§3).

## Decision

### 1. Reproduzível por construção

Uma carta tem dois nomes, e a diferença entre eles é o que faz a conferência valer:

| Nome | É o hash de | Responde |
| :--- | :--- | :--- |
| **Receita** | hash de cada documento, semente, eco do ciclo quando houver (a trava usa andares sem eco), tamanho da faceta, nome e versão do gerador, versão do formato | de que isto foi feito? |
| **Raiz** | o que saiu | o que isto é? |

**A mesma receita dá sempre a mesma raiz.** Se der outra, é defeito: o gerador mudou sem mudar de versão, ou algo de fora entrou na conta. Hoje isso passaria em silêncio.

**A trava.** `data/carta.lock.toml` guarda a receita e a raiz de cada lugar, e o que as artes em uso são, e um teste de `uo-data` as confere no `cargo xtask check`. `cargo xtask carta lock` escreve a trava de novo, mas **se recusa** a trocar uma raiz cuja receita não mudou: ou se sobe a versão do gerador, ou se acha o que ficou fora da receita.

As regras que garantem isso:

1. **Uma só forma de escrever cada coisa.** Inteiros little-endian de largura fixa, paletas em ordem, nenhum campo opcional. O leitor codifica de novo o que leu e recusa se os bytes diferirem.
2. **O hash é dos bytes antes de comprimir.** Outra versão do zlib muda o tamanho do arquivo e nunca o nome da carta.
3. **Nada do ambiente entra:** data, caminho, nome de máquina, idioma, ordem das threads, `HashMap`, ponto flutuante.
4. **Cada chunk é função pura** da receita e da posição. Podem ser calculados em qualquer ordem e em paralelo; a raiz os soma por posição.
5. **Material vai pelo nome** (`log`, `granite`), nunca pelo número da linha. Pôr um material novo na tabela não renumera os outros.
6. **A ordem das peças num tile é conteúdo**, porque muda o desenho. É a única ordem que se guarda como veio.

O hash é SHA-256. O cliente já o tem no .NET, e o servidor ganha só o crate `sha2`.

A raiz é um hash sobre uma lista plana de chunks. Serve para conferir. Ela não diz que um chunk pertence a outro.

### 2. O chunk e suas cinco folhas

Um chunk tem 32×32 tiles: 4×4 blocos do cliente e 2×2 células da grade espacial (RFC-0035). Cada chunk tem cinco **folhas**, com hash próprio. Folhas iguais são guardadas uma vez.

**O passo 1 tem só duas: relevo e aparência.** O relevo é a altura do chão e das peças. Dizer de que cada coisa é feita ainda pede o `tiledata.mul`, que não está no git nem no CI. No passo 3 a matéria tomou o lugar do relevo (ver "O catálogo", abaixo). Os bytes de cada folha estão descritos em `crates/uo-data/src/carta/leaf.rs`, e os do arquivo em `file.rs`.

| Folha | O que tem | Quem recebe |
| :--- | :--- | :--- |
| **Matéria** | o que há em cada coluna, de baixo para cima | shard e cliente |
| **Aparência** | arte, cor e o recorte dos telhados | cliente |
| **Intensidades** | umidade, fertilidade, miasma, luz, em pontos de 8 em 8 tiles | shard; ao cliente, as que ele desenha |
| **Partes** | as coisas com nome que há ali e os tiles que ocupam | só o shard |
| **Pares** | as relações entre as partes | só o shard |

**Matéria.** Uma coluna é uma lista de estratos `(z_base, z_topo, substância, forma)`. A forma é cheia, laje, rampa, degrau, líquido ou folhagem. A substância ainda não está na folha (passo 4): a arte não a conta, porque o mesmo parapeito serve a paredes de duas madeiras, e quem sabe é o documento.

Guarda-se o que é sólido; **o vazio se calcula**, e com ele o teto de uma caverna, o vão sob uma ponte e o céu aberto. São os spans da Emenda 1 da RFC-0067 sem guardar piso e teto como dois fatos que podem discordar.

**O catálogo.** `data/matter/` diz o que cada arte é no chão, por família, em faixas de ids. O shard é o dono dele. O `tiledata.mul` é só uma das fontes para enchê-lo.

- **É maior do que o uso, de propósito.** Os geradores usam 415 artes de peça e 37 de chão. O catálogo tem 12.959 e 4.102, para que qualquer um deles escolha à vontade. São as artes que todo cliente tem (ids até `3FFF`), menos roupas, armas e portas que abrem.
- **Cresce por comando:** `cargo xtask matter add plants 4C9E-4CA0` lê a forma e a altura da instalação do cliente. Arte própria do `dss-client` entra à mão: uma linha com a forma e a altura.
- **As formas** são seis: solta, cortina (tapa a vista e deixa passar, como um arco), cheia, laje, degrau e líquido. Rampa é o próprio chão, pelos quatro cantos.
- **Uma arte que a trava não use pode entrar sem mexer na trava.** Por isso o catálogo não está na receita. A trava guarda à parte o que as artes *em uso* são, e distingue "o catálogo mudou" de "o gerador mudou calado".
- **O que não está no catálogo** (mapas de uma instalação, edições com arte de fora) segue pelo `tiledata.mul`, como antes. Uma carta não: ela recusa arte sem linha no catálogo.
- **Shard e cliente têm de concordar**, ou o passo do cliente volta atrás. `cargo xtask matter check` compara o catálogo com a instalação.

O Z é `i16` no arquivo. `Point3D`, os pacotes e o cliente usam `i8`, então o leitor da v1 recusa o que passar de −128 a 127. Alargar o jogo é outra RFC; o formato só não será o motivo de adiá-la.

**Intensidades** são o estado inicial das células da RFC-0009, não o corrente.

### 3. Partes e pares: o grafo do Flecs, dormindo

Esta é a folha que nenhum formato de mapa tem. Uma **parte** é um actante em potência: parede, cômodo, túnel, pilar, veio, bioma. Um **par** é o mesmo `(Relação, Alvo)` do Flecs, com o nome de `RelationKind`:

```text
partes
  7f3a…  wall   log       tiles {(4,2) (5,2) (6,2)}  z 0..20
  91c0…  wall   log       tiles {(4,2) (5,2) (6,2)}  z 20..40
  02de…  space            tiles {…}                  z 0..20
  b8e1…  biome            tiles {…}
pares
  7f3a…  Supports   91c0…
  02de…  BoundedBy  7f3a…
  02de…  Connects   55aa… @ (31,8)      # parte de outro chunk
```

- **A chave é o hash de (documento, caminho no documento)**, mais a semente para o que o gerador inventou. A mesma parede tem a mesma chave em qualquer máquina e em qualquer ciclo.
- **Não há `region_id`.** Um tile está ao mesmo tempo num cômodo, num bairro, num bioma e no alcance de um sino. Um campo por tile obrigaria a escolher um deles e desenharia uma árvore. Só é exclusiva a relação que no Flecs já é, como `InBiome`, e quem confere é o compilador.
- **O par atravessa chunks.** Fica escrito nas duas pontas, e o compilador recusa uma ponta sem a outra. Assim se entra no grafo por qualquer lugar.
- **Não entram dono, lei, facção nem território.** São fatos do mundo, com um documento que se rouba e se falsifica (B2). A escritura aponta para a chave `7f3a…`. Se a casa cai, a escritura continua, e passa a ser a escritura de uma ruína.

`uo-data` não conhece `uo-ecsr`: lê os nomes como texto, e `uo-world` recusa no boot o que `RelationKind` não tiver.

### 4. Acordar

Enquanto nada acontece, uma parte não é entidade e não gasta tick. Quando algo a atinge:

1. O dano aponta um tile e um Z. A matéria diz o estrato; as partes, a chave.
2. O shard segue os pares que aquele acontecimento pede: `Supports` para queda, `Connects` e `BoundedBy` para fumaça e som. Há um teto de partes por tick; o resto espera o seguinte.
3. As partes alcançadas viram entidades **em ordem de chave**, e daí saem os seriais. A mesma carta com o mesmo golpe acorda o mesmo grafo.
4. Quando o caso acaba, as entidades somem e fica a **cicatriz**.

### 5. Cicatriz: o mapa nunca se edita

A carta é imutável. O que muda por cima dela é uma lista de cicatrizes, cada uma um fato do op-log: que parte, que tiles, o que ficou no lugar e o hash da matéria antes e depois.

O cliente recebe a cicatriz, aplica e compara o hash. Se não bater, pede o chunk. Hoje uma parede que cai manda o bloco 8×8 inteiro, que nos blocos cheios da cidade tem em média 917 bytes. A cicatriz deve ficar em torno de 80, quase tudo hash (estimativa).

### 6. Tempo

- **`LayCarta { facet, receita, raiz }`** entra no op-log quando uma faceta ganha carta. O banco guarda as folhas por hash.
- **O replay lê a carta guardada**, não a gera de novo. Um log antigo repete mesmo depois de o gerador mudar, e um ciclo aberto termina no chão em que começou. É o que o ciclo 19 da RFC-0067 precisa.
- **Voltar no tempo é trocar de raiz.** Dois ramos da linha do tempo dividem as folhas iguais.
- **Custo:** um ciclo do 1º andar são 647 KiB. Com um ciclo a cada 2 horas, uma semana de histórico dá uns 53 MB. Uma folha que nenhum ciclo, checkpoint ou mapa guardado cita pode sair.

### 7. No fio

Bit de capacidade **13** (`carta`), `0xBF` `0x4E5E`. Os dois estão livres hoje.

1. O shard **anuncia** os hashes públicos dos chunks ao alcance do jogador (48 tiles, como hoje).
2. O cliente **pede** os que não tem. O shard só responde o que anunciou àquela sessão.
3. O shard **manda** as folhas; o cliente confere o hash e guarda.

Hoje é ao contrário: o shard pergunta, o cliente responde com um hash de 16 bits, e uma mudança em cada 65 mil passa sem ser notada.

**Partes, pares, receita, semente, raiz e os hashes das folhas reservadas nunca saem do shard.** Uma passagem oculta (RFC-0063) é uma parede comum na matéria e só é passagem nos pares. O gerador é público, então quem tiver a semente tem o andar inteiro.

Como a folha guardada nunca muda, vários clientes podem dividir uma pasta. Acabam as cópias de uns 240 MB por cliente (`OwnCopy.cs`).

### 8. O mapa dentro do jogo

As mesmas peças dão o item de Cartografia de [`ideas.md`](../design/ideas.md). Um mapa desenhado é uma lista de hashes de folhas públicas e os tiles que o autor viu:

- **Fica velho sozinho.** Ele cita a folha do dia em que foi feito. Se a ponte caiu, o mapa ainda a mostra.
- **Copia-se, junta-se, rasga-se:** são operações sobre a lista.
- **Falsifica-se:** a folha falsa é uma folha como outra. Só indo lá se descobre.
- **A memória de um personagem é a mesma lista**, e responde ao "já explorado" que a RFC-0066 deixou para depois.

### 9. A aparência vira receita

Quase todo o peso é sorteio da arte do chão. No fim, a folha de aparência pode dizer "água, variante pela regra 3" e só listar as exceções. Shard e cliente calculam a mesma função inteira, conferida pelos mesmos vetores de teste, como a RFC-0009 §8.2 já previa. A semente da arte é outra, sorteada à parte, porque o cliente a recebe.

O **Mundo Espelho** (B4) usa o mesmo caminho: uma função pura sobre a matéria de outra carta, que troca substâncias, e pares `EntangledWith` pelas mesmas chaves. Não se guarda um segundo mundo.

## Latour e Deleuze, no que mudam o formato

Cada conceito entrou porque obriga a uma escolha que se pode testar:

| Conceito | O que obriga | O teste |
| :--- | :--- | :--- |
| **Mapa, não decalque** (*Mil platôs*) | guarda-se matéria e relação; a imagem se deriva | apagar a aparência não muda um passo nem uma vista |
| **Conexão e heterogeneidade** (rizoma) | o par liga parte, bioma ou documento, através de chunks, sem parte-raiz | acordar por qualquer ponta dá o mesmo grafo |
| **Virtual e atual** | o grafo dorme na folha e se atualiza no acontecimento | faceta parada: zero entidades além das portas |
| **Extenso e intenso** | estrato tem borda; umidade tem gradiente. São folhas separadas | — |
| **Caixa-preta** (Latour) | a casa inteira é uma coisa só até quebrar | uma parede quebrada acorda só o que dependia dela |
| **Móvel imutável** (Latour) | a folha viaja, não muda, se compara e se combina | mesmo hash no banco, no fio e no item |
| **Referência circulante** (Latour) | do tile se volta ao documento, passo a passo | `carta explain x y` diz estrato, parte, linha do TOML e fatos |
| **Oligóptico** (Latour) | ninguém recebe o mapa todo | o cliente só pede o que foi anunciado |

A origem de cada parte fica **fora** do hash, num arquivo ao lado: dois caminhos que dão a mesma parede dão a mesma folha.

E onde o formato não é rizomático: a grade de 32×32 estria o espaço, e a raiz é uma raiz. São da conferência e do transporte, e nenhuma regra do jogo as lê.

## O que muda na análise que deu origem a isto

| A análise propunha | Aqui | Por quê |
| :--- | :--- | :--- |
| zstd | zlib | zstd economiza de 6% a 12% e pede dependência nova dos dois lados; `flate2` e .NET já têm zlib |
| `region_id` e `place_id` por chunk | partes e pares | um campo só por tile é uma árvore |
| hash do chunk | hash por folha, antes de comprimir | o do chunk comprimido muda com a biblioteca, e um só hash revelaria segredos |
| Z em `i16` resolve a altura | só no arquivo | o jogo todo ainda é `i8` |
| `.dssmap` | `.carta` | a RFC-0065 já usou `.dssmap` para outra coisa |

## Invariants

1. A mesma receita dá a mesma raiz, em qualquer máquina, ordem ou número de threads.
2. Há uma só sequência de bytes para cada folha, e o leitor recusa as outras.
3. Nenhuma regra do jogo lê a aparência.
4. Uma carta não muda. O estado do chão é a carta mais as cicatrizes, na ordem do op-log.
5. Um par está nas duas pontas ou em nenhuma.
6. O que é reservado não vai ao cliente, nem o hash.
7. Ninguém edita uma carta. A fonte é `data/places/`.

## Como se prova

- **Raiz dourada** de Rafdonia e dos três andares, em duas ou três sementes, no `cargo xtask check` (feito no passo 1).
- **De 1 a N threads**, que pegam os chunks em qualquer ordem: mesma raiz (feito no passo 1).
- **Outra arquitetura** (ARM) contra a mesma trava, por noite: ainda por fazer.
- **Ida e volta** por `proptest` (feito no passo 1), e o leitor no fuzz antes de ler bytes da rede (passo 5).
- **Paridade:** cada passo e cada vista pela matéria iguais aos de antes, pelo `tiledata.mul`. Medido em 2026-12-30, com o código velho e o novo, sobre Rafdonia e os três andares (semente 24301): 7,4 milhões de tiles, 50 milhões de passos dados e 109 milhões de vistas livres, sem nenhuma diferença. Essa medida é da troca da fonte, antes da correção da escada logo abaixo. Ficaram de fora 63 de cada 64 tiles de mar aberto e de vazio. No CI, um teste pinta toda a arte de outra coisa e confere que ninguém anda nem vê diferente.
- **O que a troca descobriu:** o teste que sobe a cada andar da cidade usava alturas inventadas para a escada, e com as do catálogo ninguém subia. Eram dois erros antigos, que o jogo já tinha com o `tiledata.mul` de verdade:
  - A folga sobre a cabeça contava a escada pela altura inteira, e o bloco de baixo (10 de altura) trancava o degrau posto no meio dele. O cliente termina a escada na metade, onde se pisa, e o servidor agora também.
  - Forno e lareira são mais altos que um andar e saíam pelo chão do de cima, na frente de portas. A cidade agora só os põe onde não trancam ninguém lá em cima (`RAFDONIA_VERSION` 2).
- **Vetores comuns** a Rust e C#, num arquivo só.

## Alternatives rejected

- **Continuar no `.mul`.** Não guarda relação, e a física continua presa à arte.
- **Só a receita, sem guardar folhas.** É o menor, mas qualquer mudança no gerador quebra o histórico.
- **Chunk ou tile como entidade Flecs.** A RFC-0005 §4.3 e a RFC-0009 já mostraram que parte as tabelas.
- **Chunk de 16 ou de 64.** Em Rafdonia, comprimido: 16.100 KiB com 16, 12.499 com 32, 11.221 com 64. Dobrar de 32 para 64 poupa 10% e faz cada mudança valer por quatro vezes a área.
- **Protobuf, CBOR ou JSON.** Admitem mais de uma escrita para o mesmo dado, e o hash deixa de ser um nome.
- **Quadtree ou octree.** Economiza onde é uniforme, o que as folhas repetidas já fazem, e traz hierarquia ao que não tem.

## Rollout

Cada passo vale sozinho, e dá para parar em qualquer um.

| Passo | O que entra | O que já se ganha |
| ---: | :--- | :--- |
| 1 | Codificador, raiz, trava e `cargo xtask carta`, com as folhas de relevo e aparência | mudança silenciosa de gerador passa a falhar no CI |
| 2 | `LayCarta` e folhas no banco | ciclo e replay não dependem mais da versão do gerador |
| 3 | Catálogo, folha de matéria e `CartaTerrain`, atrás de `TerrainSource`; passo e vista pela matéria | andar e ver deixam de depender de `tiledata.mul` na terra do shard; o `.mul` vira exportação |
| 4 | Partes, pares, acordar e cicatriz | desabamento e incêndio (ciclos 20 a 22) leem uma fonte só |
| 5 | Bit 13 e cache no `dss-client` | fim da cópia de 240 MB e do hash de 16 bits |
| 6 | Aparência como receita, intensidades | Rafdonia perto de 2,5 MB (estimativa: a matéria mais a arte das peças) |
| 7 | Mapa como item, memória, Espelho | cartografia |

O passo 2 muda o banco, e binários anteriores deixam de abri-lo. Convém ir junto com a migração do passo 3 da RFC-0055.

## Open questions

- **Quem é dono do passo 4?** Os ciclos 20 a 23 da RFC-0067 têm trabalho em curso. Se já estiverem prontos quando isto começar, o passo 4 troca a fonte deles, não a regra.
- **Quanto custa refazer o hash de um chunk ferido**, no meio de um incêndio com muitas paredes caindo no mesmo tick? Não foi medido. Se pesar, o hash sai no fim do tick, uma vez por chunk.
- **Guardar todos os ciclos ou só os da semana?** A proposta é seguir a retenção do op-log.
