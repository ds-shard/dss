# RFC-0040: Mapas Declarativos, Síntese Determinística e Regeneração Procedural (pt-BR)

* **Status:** Accepted (2026-12-21)

* **Amends:** [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1 e §8 (andares 1–5 usam manifesto declarativo + síntese determinística + regeneração cíclica; Rafdonia e andares 6+ regeneram continuamente)

* **Owner:** `uo-data` (manifesto TOML, síntese determinística, validação BFS/walk-Z/LOS), `uo-ecsr` e `uo-world` (resumo de ciclo do op-log, regeneração cíclica e orgânica)

* **Depends on:** RFC-0006 (pilares), RFC-0008 (op-log e replay), RFC-0009 (células/biomas/marcas), RFC-0033 (Rafdonia e Labirinto), RFC-0041 (`BodyScale` e `NarrowPassage`)

## Context

Em um MMO social inspirado em *Dungeon and Stone*, geração procedural puramente aleatória destrói cartografia e memória coletiva: ninguém consegue vender mapas confiáveis na Guilda, escrever guias do Registro das Fendas, marcar pontos de emboscada ou combinar encontros na "ponte quebrada do oeste". Além disso, geradores isométricos sem âncoras fixas multiplicam bugs de colisão, `walk Z` e linha de visão (`los.rs`).

Ao mesmo tempo, desenhar cada corredor à mão no editor não escala para um labirinto com andares mutáveis ("formato de formigueiro que muda a cada entrada", mas preservando o Monumento Central e as quatro direções cardeais).

A solução adotada é deslocar a ênfase de **geração procedural pura** para **mapas declarativos com síntese determinística e regeneração procedural**.

## Decision

O pipeline de mapas e andares segue **3 estágios distintos**:

### 1. Manifesto Declarativo (TOML em `data/floors/`)

O designer (humano ou agente `role:design`) declara o esqueleto macro, editável e revisável em PR:

* **Salas-âncora (nós fixos):** `monument_hall` no centro, 4 regiões cardeais (ex.: `east_bladewolves`, `west_gnomes`, `south_ghouls`, `north_goblins`), salas de Fenda e *stamps* opcionais autorados à mão.
* **Túneis alternáveis (`tunnels`):** ligações declaradas com `state_pool` (ex.: `["open", "collapsed", "flooded_miasma"]`). Desabamentos e miasma podem ser abertos em jogo via química/ferramentas.
* **Pontos de portal (`portal_slots`):** conjuntos de coordenadas candidatas por zona para chegada Azul/Vermelha e portais de descida.
* **Gramática de corredores:** densidade de ramificação ("formigueiro"), largura padrão (`3..=5` tiles), percentual de passagens estreitas (`NarrowPassage`, largura `1..=2`, bloqueando `BodyScale > 135%`), atalhos/ciclos e densidade de armadilhas.

Exemplo ilustrativo:

```toml
[floor.crystal_cavern]
reset_mode = "cyclic_regeneration"

[[floor.crystal_cavern.tunnels]]
id = "west_shortcut"
state_pool = ["open", "collapsed", "flooded_miasma"]

[[floor.crystal_cavern.portal_slots]]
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
* Materializa os corredores em torno das salas-âncora e anota metadados `NarrowPassage` para corredores de largura `1..=2`.
* **Validação automática antes de abrir o Portal Azul:**
  * Conectividade por BFS entre ponto de spawn, `monument_hall` e todos os `portal_slots` ativos.
  * Consistência de `walk Z` (rampas, degraus, folga vertical) e `los.rs`.

### 3. Regeneração Procedural

* **Regeneração cíclica (Andares 1–5):** ao expirar o ciclo (`ExpelFloor`, `x+120m`), o servidor extrai do op-log um **resumo compacto** do ciclo $N$ (heatmap de mortes/força vital por quadrante e estado resolvido dos túneis) e o grava via `GameCommand`. No ciclo $N+1$, o par `(cycle_seed, echo_summary)` re-sorteia os corredores ao redor das âncoras, alterna o estado dos túneis e `portal_slots` e aplica o eco de força vital (mais mortos-vivos, flores-cadáver ou chance elevada de variantes abissais/Fendas onde houve mais mortes).
* **Regeneração orgânica contínua (Ilha de Rafdonia e Andares 6+):** a malha de terreno base é fixa após o boot inicial. A regeneração roda continuamente via `Cell`/`Biome`/`TerrainMark` (RFC-0009) e `chemistry.rs`: clareiras queimadas voltam a virar mata, o perímetro cinza de `WitchMiasma` avança se o círculo da cidade enfraquecer e recua quando alimentado por Pedras Mágicas, e jazidas/fauna se recompõem ecologicamente (ou colapsam sob caça predatória).

## Invariants

1. **Macro-cartografia preservada:** a regeneração cíclica nunca move ou apaga as salas-âncora declaradas no manifesto.
2. **Replay barato e determinístico:** apenas `(manifest_hash, cycle_seed, echo_summary)` e comandos de estado entram no op-log (RFC-0008); tiles derivados jamais inflam o SQLite.
3. **Nenhuma abertura inválida:** um andar regenerado só abre o Portal Azul depois que a validação BFS + `walk Z` + `los.rs` passar.
4. **Fronteira de camadas:** `uo-data` permanece puro (sem `tokio`, sem `flecs_ecs`, sem I/O de rede).

## Consequences

* Jogadores e a Guilda mantêm mapas confiáveis das regiões, enquanto rotas ótimas e perigos evoluem entre ciclos.
* O agente `role:design` consegue ajustar ritmo, gargalos e ecologia editando TOML revisável, sem reescrever código de gerador.
* `NarrowPassage` integra diretamente a topologia do andar com `BodyScale` (RFC-0041).

## Alternatives rejected

* **Geração procedural pura por ruído:** destrói cartografia social, memória de ciclos e multiplica falhas de `walk Z`/LOS.
* **Desenho manual integral no CentrED#:** não escala para andares mutáveis e torna a regeneração de corredores inviável.
