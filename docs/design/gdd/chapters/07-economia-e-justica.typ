#import "../theme.typ": *
#import "../components.typ": *

#let data = toml("../data.toml")

= Economia de Pedras, Justiça e Governança

#epigraph[
  Uma pedra que não pesa na mochila não é moeda: é um número. Em Rafdonia, toda
  riqueza tem massa, dono, rastro e um caminho de volta ao Labirinto.
]

Em um sandbox persistente, economia e justiça não são acessórios de balanceamento:
são o *tecido que força cooperação, conflito e histórias*. A `RFC-0033` troca o ouro
genérico de UO por *Pedras Mágicas* extraídas do Labirinto e coloca a lei de Rafdonia
atrás de uma fronteira epistêmica: dentro do Labirinto, só vale o que pode ser provado.

== Fluxo Econômico de Pedras Mágicas (`RFC-0033 §3`, §7)

#economy-flow-diagram()

O desenho segue a disciplina clássica de *faucets & sinks* (fontes e drenos) de MMOs
persistentes, com uma diferença: cada fonte e cada dreno é uma entidade ou relação
do mundo, nunca um contador global.

#table(
  columns: (2.6cm, 1fr, 1.15fr),
  table.header([Grau da pedra], [Equivalência aproximada], [Origem típica]),
  [`MagicStone { grade: 9 }`], [\~20 pedras comuns], [Espécies-base do 1º andar (goblin, gnomo, ghoul, lobo-lâmina)],
  [`MagicStone { grade: 8 }`], [\~100 pedras comuns], [Encontros de elite (Deathfiend, grau 8)],
  [`MagicStone { grade: 7 }`], [\~500 pedras comuns], [Andares profundos, Fendas e Guardiões],
)

- *Peso é atrito deliberado:* pedras pesam na mochila (herdando peso, pilhas e fadiga
  da `RFC-0025`). Voltar carregado pelo Portal ou pelo 2º andar é uma decisão logística
  — e um alvo para saqueadores da maré Vermelha.
- *Casa de Câmbio converte massa em liquidez:* troca pedras por crédito bancário e
  graus maiores por menores, cobrando taxa. É um NPC de função institucional (frente 7),
  não um menu mágico.
- *Custódia física:* banco e cofres `iron_lockbox` protegem contra fogo, miasma e furto
  (o Experimento 0001 mediu a diferença: o ramo blindado preservou `1.800 gp` de crédito
  e `800` de riqueza; o exposto perdeu tudo).
- *Dívida e crédito são relações:* `(A, Owes, B)` respaldada por contrato físico permite
  fianças, empréstimos de expedição e inadimplência emergente sem "sistema bancário
  central" codificado.

=== Drenos e Controle de Inflação

#table(
  columns: (3.1cm, 1fr, 2.4cm),
  table.header([Dreno], [Mecânica], [Fonte]),
  [*Templo*], [Recupera 1 carga de desmaio imediatamente ou remove uma essência (`RemoveEssence { temple_fee }`), cobrando em pedras.], [`RFC-0033 §6`],
  [*Imposto anual*], [Taxa fixa (\~2–3 expedições do 1º andar) a cada ano in-game (= 30 dias reais), só para exploradores ativos; graça de 2,5 dias reais; inadimplência gradual via `Owes` + `ClaimRecord`, nunca perda de personagem.], [`§9` · OQ-7],
  [*Corrosão*], [Itens expostos no Perímetro Cinza sofrem dano determinístico via `chemistry.rs`.], [`§1` · `RFC-0009`],
  [*Reset de andar*], [Corpos e itens deixados nos andares 1–5 somem na expulsão do ciclo.], [`§1` · `§2.2`],
  [*Permadead*], [Equipamento do morto fica no mundo — saqueado por outros ou perdido no reset.], [`§6.3`],
)

#editorial-note("Hipótese de balanceamento a validar", [
  A saúde econômica será lida pela razão *pedras emitidas ÷ pedras drenadas* por ciclo
  mensal (2,5 dias reais). O alvo inicial é uma razão levemente acima de 1 nas primeiras
  semanas (crescimento) convergindo para \~1 após o primeiro imposto anual. Os números
  são calibrados na Fase 1 a partir do op-log, não fixados aqui (ver Cap. X).
], color: brass)

== Lei, Notoriedade e Isolamento Epistêmico

A justiça clássica do UO (notoriedade por observador e guardas, `RFC-0027`) continua
viva — mas *apenas em Rafdonia* (frente 11 adaptada). No Labirinto não há vigilância
automática: o crime só existe para a cidade quando alguém o prova (*Invariante 5* da
`RFC-0033`).

#table(
  columns: (2.6cm, 1.3fr, 1.25fr),
  table.header([Camada], [Em Rafdonia (Faceta 0)], [No Labirinto (Facetas 1..10 e Fendas)]),
  [*Estatuto*], [Computado por observador: assassino (vermelho), criminoso e atacável (cinza), inocente (azul).], [Sem mudança automática de notoriedade global; reputação é relação `Opinion` entre testemunhas.],
  [*Execução*], [Regiões protegidas; dizer `"guards"` invoca um guarda que abate criminosos.], [Nenhum guarda. Party, contratos e medo de retaliação são a única lei.],
  [*Prova*], [Testemunho direto de guardas e cidadãos.], [`ClaimRecord`, testemunha viva ou transcrição de `FragmentStone`.],
  [*Risco típico*], [Furto de cofre, falsificação de selos, sonegação.], [Saque de `Downed`, `ExecuteDowned`, emboscada no Portal Vermelho.],
)

=== Pedra-Fragmento: Forense sobre o Op-Log

A `FragmentStone` transforma o op-log da `RFC-0008` em um *verbo diegético*: o jogador
aponta a pedra para um lugar e um momento passados e vê uma projeção somente-leitura
do que aconteceu ali.

- `InspectFragmentStone { mobile, stone, target_tick, radius }` consome 1 carga e lê
  `uo-db` dentro da janela `lookback_ticks` da pedra — nunca o estado vivo do Flecs.
- O resultado é uma *transcrição física* (item) que pode ser levada à Guilda ou ao
  tribunal da Coroa, copiada, roubada ou destruída.
- A pedra não revela intenções nem pensamentos de mentes: apenas fatos observáveis
  (posições, golpes, trocas de posse) — preservando o mistério social.

== Postura contra Automação Opaca e Griefing

Um problema crônico de shards de UO é a corrida armamentista de scripts de cliente.
O *notatree-uo* adota uma fronteira clara (`RFC-0017 §4`):

- *Sem scripts ou auto-loot nos clientes oficiais:* macros úteis vêm da UI orientada
  pelo servidor (`ui_tree`).
- *Automação pertence a agentes visíveis:* pelo barramento CLI/MCP, com *rate limit*,
  orçamento e registro no op-log — sujeitos às mesmas regras dos humanos.
- *Desenho econômico antes de detecção:* clientes vanilla com Razor não são caçados;
  o valor real vem de *decisão, risco e colaboração* (janelas de portal, cargas de
  desmaio, peso das pedras), não de cliques repetidos.
- *Defesas de conta e de instituição:* Argon2id + `login_guard`, cofres físicos, curva
  de escrutínio de selos e auditoria histórica completa.

#editorial-note("Lição da pesquisa em governança", [
  Análises de regras comunitárias em servidores de sandbox mostram que normas se sustentam
  quando *as próprias regras são legíveis, visíveis e aplicadas socialmente*. Por isso
  contratos, impostos, leis e punições do *notatree-uo* são entidades públicas no mundo —
  nunca apenas um manual externo.
], color: lapis)
