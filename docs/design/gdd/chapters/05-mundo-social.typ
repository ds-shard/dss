#import "../theme.typ": *
#import "../components.typ": *

#let data = toml("../data.toml")

= Mundo Social, Crises e Mundo Espelho

#epigraph[
  Uma sociedade simulada ganha gravidade quando uma dívida pode ser queimada, um
  contrato falsificado pode ser auditado e um sobrevivente anônimo pode ser erguido
  ao papel de herói.
]

== Tudo Social é Entidade (Ontologia Plana — B2)

Seguindo `docs/design/social-world.md` e `RFC-0006`, nenhuma instituição, facção ou lei
vive em flag global oculta:

- *Relações são pares `DontFragment`:* `Knows`, `Opinion` (`-1000..=1000`), `Owes`,
  `TradesWith`, `FirstKill` e `SpeciesKills` conectam entidades sem fragmentar tabelas de
  arquétipo Flecs.
- *Relações de relações são entidades:* a *Coroa de Rafdonia*, a *Guilda dos
  Exploradores*, a *Torre dos Magos*, um *Templo* ou um clã são entidades próprias. Seus
  membros ligam-se a elas por papel (*fundador*, *oficial*, *recruta*), permitindo que a
  própria Guilda deva a um banco, guerreie contra um culto ou decrete tributos.
- *Direitos têm corpo físico:* escrituras, contratos, alvarás e cartas de dívida
  carregam `BackedBy` e `IssuedBy` (`AuthoritySeal`). Um selo forjado com
  `forged_quality` enfrenta a perícia `scrutiny_skill` do auditor — *a relação diz o que
  a sociedade acredita; o item é a prova*.
- *Igualdade entre jogadores e móbiles:* ambos integram os mesmos coletivos sob as mesmas
  regras. Um jogador pode servir a um oficial dirigido por IA; um móbile pode filiar-se a
  uma guilda fundada por jogadores.

== Tiers de Protagonismo e Promoção Institucional

A atenção dramática — e o orçamento de modelos — distribui-se em seis níveis. Todos os
valores de modelo e orçamento seguem a `RFC-0018`:

#table(
  columns: (2.1cm, 3.0cm, 2.1cm, 2.4cm, 1fr),
  table.header([Tier], [Quem ocupa], [Despertar], [Modelo · Orçamento], [Papel narrativo]),
  ..data.tiers.rows.map(t => (
    [*#t.tier*],
    t.who,
    t.wakes,
    [#t.models\ #text(size: 7.2pt, fill: muted, t.budget)],
    t.narrative,
  )).flatten(),
)

=== Promoção, Demoção e Emergência de Instituições (`RFC-0033 §5`)

Uma nota explícita do *owner* na `RFC-0033 §5` reforça que os tiers e as entidades macro
(Coroa, Guilda, Torre, Bioma de Miasma) *não são estáticos*: deve existir um sistema de
*promoção e demoção* e de *emergência de novas instituições e relações*. Um recruta que
abate um herói ou um grupo que se organiza durante uma crise pode ascender e fundar um
coletivo próprio; uma casa arruinada pode se dissolver. O elenco `Prominent` mantém
homeostase em torno de *`3–4` heróis*, e toda transição entra no op-log
(`SetMindTier`) com signo visível (título, rumor ou página de crônica).

== Crises como Entidades Vivas

Uma crise — invasão humanoide, avanço de `WitchMiasma`, praga, fome ou guerra sucessória
— é uma entidade com território, agentes, plano geral (`Slow`) e direção tática
(`Prominent`) enquanto escala ou está no auge:

#crisis-lifecycle-diagram()

Jogadores encerram crises por combate, contenção material (como barreiras de sal contra
miasma), sabotagem ou diplomacia. O rescaldo permanece visível em ruínas, marcas no solo
e reputações transformadas.

== O Mundo Espelho Quântico (Pilar B4)

Inspirado em *Dishonored 2* e *Outer Wilds*, uma faceta paralela congruente abriga
macro-actantes espirituais (`MirrorSpirit`). Choques violentos no plano material —
incêndios, fraudes em série ou rupturas — propagam perturbação determinística via
`EntangledWith`, deslocando um espírito entre `Latent`, `Resonant` e `Ruptured`. *Zero
arte extra:* o Espelho é distinguido no cliente por troca de paleta (LUT), contorno Sobel
e shader de cintilação de fase.

== Cenário Vertical: “Um Ciclo em Rafdonia”

Inspirado nas pranchas de cenário de *Stone Librande*, este recorte mostra como todos os
subsistemas da `RFC-0033` convergem sem uma única missão roteirizada:

#editorial-note("Sequência emergente de 1 ciclo — sem script de quest", [
  *I. Abertura Azul (`x`):* uma party de três exploradores cruza o Portal Azul para o
  1º andar munida de armas de Aço e bestas deixadas no estábulo da ilha. O registro
  `CycleEntry` grava `Blue`. Em 35 minutos abatem goblins e um *Deathfiend*, somam
  `FirstKill` e guardam *Pedras Mágicas* e uma *Essência Verde*.\
  *II. Maré Vermelha (`x + 50 min`):* um rival solitário entra pelo Portal Vermelho na
  *mesma instância*, encontra rastros frescos e embosca um membro exausto, deixando-o
  `Downed` (`3 → 2` cargas) e saqueando sua mochila. Como o Labirinto é isolado, nenhuma
  notoriedade dispara em Rafdonia.\
  *III. Retorno e Forense:* antes da expulsão (`x + 120 min`), os sobreviventes escapam
  com uma testemunha ferida. Na cidade, a Guilda financia o uso de uma *Pedra-Fragmento*
  (`FragmentStone`) sobre a janela do tick do assalto: o op-log confirma o atacante sem
  alterar o passado.\
  *IV. Desfecho e Crônica:* o conselho registra um contrato de dívida e sanção (`Owes` +
  `ClaimRecord`); o `Chronicler` transforma o incidente em livro físico — um tomo que, se
  ficar exposto fora de um `iron_lockbox`, ainda pode virar cinzas.
], color: brass)
