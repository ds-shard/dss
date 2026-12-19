#import "../theme.typ": *
#import "../components.typ": *

= Geografia de Rafdonia e Terreno Vivo

#epigraph[
  Um mapa imenso e vazio dilui o encontro. Um atol cercado de cinzas obriga cada
  mercador, explorador e espírito a cruzar as mesmas pontes.
]

== Topologia Compacta do Mundo (`RFC-0033 §1`)

A `RFC-0033` abandona o plano de emular Felucca inteira (`29 milhões` de tiles) em favor
de *facetas compactas e de alta densidade*. O ganho é duplo: cada distrito e estrada passa
a carregar história vivida por jogadores próximos, e o terreno vivo cabe inteiro em
poucos megabytes dentro do orçamento determinístico de `50 ms`.

#rafdonia-atoll-diagram()

=== Faceta 0 — Ilha / Atol de Rafdonia (`2400×2400`)

- *Núcleo murado (Distritos 1–13, \~`1200×1200` no centro):* traçado inspirado na
  silhueta do *Recife* (`OQ-2`): cidade plana de rios, canais e ilhas ligadas por pontes,
  que separam os distritos e viram passagens obrigatórias e pontos de disputa. Coração cívico e protegido onde guardas e notoriedade
  operam. Abriga as *Praças Dimensionais* (sede dos portais), a *Guilda dos Exploradores*,
  a *Casa de Câmbio*, a *Torre dos Magos*, os *Templos*, as *Estalagens* e as oficinas de
  artífices.
- *Anel silvestre e humanoide:* faixa intermediária que circunda as muralhas com
  assentamentos menores de monstros humanoides, ruínas, recursos de coleta (mineração,
  lenha e ervas) e fauna domável — em especial montarias e bestas de carga (*pack animals*).
- *Perímetro Cinza (`WitchMiasma` — Bioma Actante, `RFC-0009`):* anel externo da ilha,
  incluindo *Bipron* (zona de exílio). Com `2400×2400` tiles, toda a malha de células
  `8×8` soma *`90.000` células (\~11 MB de RAM)*, ainda folgada para a simulação contínua
  do bioma no orçamento do tick.

#editorial-note("Corte visual discreto do Perímetro Cinza", [
  Ao atravessar uma célula cujo campo satisfaz `miasma >= MIASMA_GREY_THRESHOLD`, o
  servidor projeta o estado visual cinza (filtro de dessaturação/morte do ClassicUO ou
  LUT dedicada no `notatree-cuo`) acompanhado de redução de luz (`0x4E`). Simultaneamente,
  itens expostos sem proteção sofrem *corrosão determinística* via `chemistry.rs` —
  conectando atmosfera, estética e risco material sem exceções roteirizadas.
], color: miasma)

=== Facetas 1..10 — Andares do Labirinto

O Labirinto se distribui em facetas verticais com duas naturezas temporais distintas:

- *Andares 1–5 (efêmeros por ciclo):* ao expirar a janela de expulsão, todos os
  sobreviventes retornam à Praça Dimensional de Rafdonia e a faceta é reiniciada —
  limpando terreno procedural, marcas e cadáveres não resgatados.
- *Andares 6+ (tempo contínuo):* operam sem reinício cíclico. `TerrainMark`s,
  cicatrizes de batalha e estruturas construídas persistem entre expedições, criando uma
  arqueologia real nas profundezas.

=== Facetas Efêmeras — Fendas (*Rifts*)

Instâncias transitórias criadas sob demanda por abertura natural ou oferenda no monumento
central — como a *Cidadela Sangrenta* planejada para a Fase 2. Fecham-se assim que o
*Guardião* é derrotado ou quando expira a janela de expulsão do andar de origem, podendo
conceder *Essências de Guardião* (Arco-Íris).

== Estratos do Terreno Vivo (`RFC-0009`)

A simulação nunca instancia uma entidade por tile. Como sintetizado na Prancha II,
regras lêem *células, biomas e marcas*, enquanto o tile enviado ao cliente é projeção
pura, descartável e reconstruível:

#terrain-layers-diagram()

#table(
  columns: (2.3cm, 1fr, 2.9cm, 2.1cm),
  table.header([Camada], [Papel na simulação], [Granularidade · Cadência], [No op-log?]),
  [*Base*], [Geração procedural semeada ou arquivos MUL/UOP (`TerrainSource`).], [Bloco 8×8 tiles], [Não (seed)],
  [*Autorado*], [Edições manuais de designers (CentrED\# / UOMapWeaver).], [Bloco 8×8 tiles], [Sim (fatos)],
  [*Célula*], [Patch climático com campos contínuos (umidade, fertilidade, miasma).], [8×8 ou 16×16 · 60 s], [Derivado\*],
  [*Bioma*], [Actante que agrupa células (`InBiome`), incluindo `WitchMiasma`.], [10 min (12.000 ticks)], [Sim (fatos)],
  [*Marca*], [Rastro esparso de um feito (cinzas, sal, trincheira, resíduo).], [Máscara exata por tile], [Sim (fatos)],
  [*Tiles*], [Saída pura de `project_block` enviada via `0x3F` ou *field stream*.], [Bloco 8×8 tiles], [Não (derivado)],
)

#text(size: 7.9pt, style: "italic", fill: muted)[
  \*Registrar cada atualização contínua de célula produziria volume proibitivo em disco.
  Apenas transições discretas (mudança de bioma, criação ou remoção de marcas e comandos
  climáticos) viram fatos; campos contínuos derivam de checkpoints a cada 10 minutos.
]

== Infraestrutura Ambiental já na `main`

O estudo proposto `0024-a-world-to-walk.md` (presente em `main@2168c1f` — ver nota de
colisão de numeração no Capítulo XI) entregou a base técnica reutilizável de atmosfera,
viagem e portas no cliente ClassicUO:

- *Luz global e pessoal (`0x4F` · `0x4E`)* e *estação configurável (`0xBC`)*, fixada em
  verão por padrão até que `project_block` preserve a leitura de terreno em outras estações.
- *Música regional (`0x6D`)* disparada ao cruzar fronteiras e *clima (`0x65`)* calculado
  como função determinística do tick (3 frentes fixas e 15 tempestades móveis nas facetas
  clássicas de teste).
- *Portas, teleporters e moongates:* leitura compilada e somente-leitura para portas que
  fecham em `20 s` (`#126`), teleporters de escadas/entradas (`#127`) e moongates com gump
  `0xB1` (`#135`), prontos para serem reaproveitados na migração para Rafdonia e para os
  Portais Azul e Vermelho.
