#import "../theme.typ": *
#import "../components.typ": *

#let data = toml("../data.toml")

= Combate, Permadeath, Essências e Física

#epigraph[
  A maestria vertical vem do gesto repetido — a espada, a doma, a forja.
  A identidade horizontal vem das essências que você ousa absorver.
]

== Química Material e Patamares de Equipamento

Seguindo o pilar *B1*, *não há branches item-vs-item*. Todo item herda propriedades
ortogonais (`MaterialProps` via `flecs::IsA`) e mantém estado mutável próprio
(`MaterialState`). Calor, umidade, eletricidade, impacto cinético e *miasma* operam por
matemática inteira determinística, com blindagem física via `ContainedIn`.

- *Patamares materiais (`RFC-0033 §7`):* armas e armaduras progridem ao longo de quatro
  ligas integradas às propriedades materiais — *Aço → Lythinium → Irídio → Mithril* —
  refletindo não apenas dano ou AR, mas resistência a corrosão e estímulos físicos.
- *Recipientes e custódia:* pergaminhos (`parchment`: escrituras, contratos, livros) e
  selos de cera (`wax_seal`) degradam quando expostos; `oak_chest` atenua choques
  moderados e `iron_lockbox` preserva seu interior intacto mesmo sob incêndio `Thermal=500`.

== Combate Tátil e Luz no Labirinto (`RFC-0023` · `RFC-0033`)

A base de combate preserva o peso físico pré-AOS do Ultima Online — sem pausa tática e
com rolagens feitas pelo *planner* (o comando `Strike` carrega o dano já rolado para
replays determinísticos):

- *Alcance e cadência:* relação exclusiva `(Targeting, target)`, alcance corpo a corpo
  de `1 tile` (Chebyshev), atraso `300000 / ((stamina + 100) × speed)` ticks a `20 Hz`
  (mãos nuas: speed `50`, `1,5 s` com `100` stamina, `3,0 s` sem stamina).
- *Acerto e defesa:* chance `(atk + 50) / (2 × (def + 50))` (mín. `2%`), armas com sons
  próprios, armadura absorvendo dano e regeneração de HP, Stamina e *SoulPower* restrita
  a quem está abaixo do máximo.
- *Atmosfera tática:* no Labirinto, a luz pessoal (`0x4E`) limita-se a *`10 tiles`*,
  valorizando posicionamento, emboscadas e percepção sonora.
- *Estados mantidos:* *veneno* (goblins), *limiar de Corpo* (basiliscos) e *paralisia*
  (Golem de Pedra) seguem centrais para o equilíbrio dos andares.

== Bolsa de Segurança (`Downed`) e Morte Permanente (`§6`)

A `RFC-0033` *corta definitivamente a ressurreição gratuita em Ankh* (`RFC-0023 §6`).
Em seu lugar entra uma tensão dramática graduada em três cargas regeneráveis:

#essence-permadeath-diagram()

1. *Queda com `knockout_charges > 0`:* o golpe letal reduz as cargas (`3 → 2 → 1`) e aplica
   `Downed { since_tick, wake_tick: now + 900 }` (*`45 s`* desacordado). Criaturas comuns
   perdem o `Targeting` sobre alvos caídos (exceto variantes predadoras e chefes).
2. *Risco PvP sobre o corpo caído:* saqueadores podem abrir a mochila de um personagem
   `Downed` ou iniciar `ExecuteDowned` — golpe de misericórdia com *cast interrompível
   de `5 s`* que drena *exatamente `1`* carga (em `0`, aplica `Permadead`). Cada vítima
   tem *cooldown individual* entre execuções, contra drenagem em sequência (`OQ-3`).
3. *Recuperação exclusivamente em Rafdonia:* cargas nunca regeneram no Labirinto. Em
   terra firme, recupera-se `1` carga descansando na *Estalagem* (`1 dia in-game = 2 h`
   reais) ou imediatamente no *Templo*, mediante taxa em *Pedras Mágicas* (dreno econômico).
4. *Quarta queda (`knockout_charges == 0`):* aplica-se *`Permadead`*. Cadáver e bens
   permanecem no mundo (saqueáveis ou apagados no reset do andar). O personagem entra no
   arquivo histórico do `Chronicler`, e o jogador cria um novo explorador (mantendo ou
   não o Bestiário da conta — `OQ-4`).

== Progressão Híbrida e Essências (*Devir-Monstro*)

O crescimento do personagem articula *proficiência contínua* (UO) e *transformação
horizontal* (Dungeon and Stone):

- *Skills contínuas por uso (maestria vertical):* preservam a cadência clássica em
  décimos com travas (`Up`, `Down`, `Locked`), somando duas novas perícias previstas pela
  RFC-0033: *`Essence Taming`* (acelera a doma de essências absorvidas) e *`Harvesting`*.
- *Nível e vagas de essência (`ExplorerProgress`):* XP de nível provém de *`FirstKill`*
  (primeira morte de cada espécie, relação `DontFragment`) e de *Feitos*
  (`AwardAchievement`), nunca de *farm* infinito de um único monstro. O nível define o
  limite de vagas de essência; o recurso *`SoulPower`* alimenta as ativas.
- *Curva de ressonância de drop:* a relação `SpeciesKills(u32)` registra quantas vezes o
  explorador abateu cada espécie, alimentando o Bestiário e elevando gradualmente a chance
  de cair uma essência:
  $ P(n) = p_0 dot (1 + n / K) $
- *Doma e remoção:* toda essência absorvida (`AbsorbedEssence`) começa com
  `taming_progress` em `0..=1000`, acelerado por *Essence Taming*. Cada uma concede
  `1` passiva e até `4` ativas (essências comuns habilitam `1`; apenas *Arco-Íris* de
  Guardião habilita as `4`). Remover uma essência exige ritual e taxa no *Templo*
  (`RemoveEssence`).

#table(
  columns: (2.8cm, 1fr),
  table.header([Cor da essência], [Papel no catálogo (`RFC-0033 §3`)]),
  ..data.essences_colors.rows.map(c => (
    box(inset: 0pt)[
      #box(width: 7pt, height: 7pt, radius: 1pt, fill: rgb(c.swatch), stroke: 0.6pt + rgb(c.stroke), baseline: 0.6pt)
      #h(6pt)#strong(c.name)
    ],
    c.role,
  )).flatten(),
)

== Magia Redefinida (corte dos 8 círculos OSI)

Os oito círculos clássicos de magia da OSI são *substituídos* (`RFC-0033 §7`, frente 9).
A infraestrutura técnica de conjuração — tempo de cast, interrupção por dano, consumo de
recurso e efeitos visuais `0x70`/`0xC0` — é integralmente reaproveitada para três
sistemas coerentes com o mundo: *Ativas de Essência*, *Magia de Espírito (Elfos)* e
*Feitiços da Torre*.

== Bestiário do 1º Andar e Ecologia da Ilha

O vertical slice troca o elenco disperso de Felucca por um recorte coeso de espécies,
todas capazes de gerar `FirstKill`, `SpeciesKills`, Pedras e essências:

#table(
  columns: (3.3cm, 3.3cm, 1fr),
  table.header([Espécie], [Habitat], [Papel e propriedades]),
  ..data.bestiary_f1.rows.map(b => (
    [*#b.name*],
    b.where,
    b.traits,
  )).flatten(),
)
