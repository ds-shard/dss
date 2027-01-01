# RFC-0061: Feitiços como Perícias, Tradições Mágicas, Profissões e Magia de Distorção (pt-BR)

- **Status:** Accepted (2026-12-30; suggested 2026-12-26)
- **Amends:** [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §7 frente 9, [RFC-0046](0046-original-skills-catalog.md) (esquema de `data/skills.toml` e Fase D)
- **Owner:** `uo-types` (IDs de tradição, pool de recurso e grau de feitiço), `uo-ecsr` (`SpellCast`, `ResourcePools`, `TraditionExclusion`), `uo-world` (resolução de conjuração, interrupção, integração com `chemistry.rs`, Magia de Distorção), `uo-db` (`CommandKind`s)
- **Depends on:** [RFC-0057](0057-dungeon-and-stone-canon-roadmap.md), [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md), [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md), [RFC-0060](0060-six-races-and-divergent-growth-systems.md), [RFC-0046](0046-original-skills-catalog.md), [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md), [RFC-0008](0008-op-log-ledger.md), [RFC-0053](0053-a-name-is-only-text.md), [RFC-0055](0055-world-data-out-of-the-binary.md)
- **Fonte de referência:** `Deokhu - Surviving the Game as a Barbarian Archive (EN).epub` (`08-skills.xhtml`, `13-world.xhtml` *Magic & Professions*) e [dungeon-and-stone-compendium.md](../design/dungeon-and-stone-compendium.md)

## Contexto

A [RFC-0046](0046-original-skills-catalog.md) consolidou o catálogo próprio de **262 perícias** em duas camadas (`trunk` e `specialty`, estilo GURPS, sem teto global), já reservando o domínio `magia_fe_mundo_espelho` (IDs `102`–`127`). Entretanto, a conjuração de feitiços e o ecossistema de tradições mágicas de *Dungeon and Stone* ainda ficaram em aberto (frente 9 da [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §7).

No arquivo Deokhu (`skills.json`), há **578 registros** distribuídos entre Magia da Torre (134), Magia Negra (51), Poder Divino (45), Xamanismo (9), Magia Antiga (1), habilidades de Essência, efeitos de Itens Numerados e traços raciais. Sem uma fronteira arquitetural explícita, o `dss` correria o risco de criar um segundo subsistema de progressão desconectado das perícias ou de misturar habilidades permanentes aprendidas com poderes acoplados a essências e relíquias.

Por decisão do dono (2026-12-26), **todos os feitiços aprendíveis são modelados como perícias `layer = "specialty"` em `data/skills.toml`**, sob os troncos já existentes da [RFC-0046](0046-original-skills-catalog.md), preservando uma fronteira rígida com Essências, Itens Numerados e traços raciais.

## Proposta

### 1. Feitiços Aprendíveis como `layer = "specialty"` (`RFC-0046`)

Feitiços aprendíveis das tradições canônicas — **Magia da Torre** (Grau `9` → `0`), **Poder Divino** (*Divine Power*), **Magia Negra / Karui**, **Xamanismo** (*Shamanism*), **Magia Antiga** (*Ancient Magic*), **Magia de Espírito** (*Spirit Magic*) e **Magia de Distorção** (*Distortion Magic*) — entram em `data/skills.toml` como entradas **`layer = "specialty"`** vinculadas aos troncos e especialidades já definidos em `magia_fe_mundo_espelho`:

| Tradição / Eixo D&S | Troncos Existentes (`data/skills.toml`) | Especialidades-Base Existentes |
| :--- | :--- | :--- |
| **Magia da Torre (Elemental & Geral)** | `102 taumatologia_torre`, `103 escola_fogo`, `104 escola_relampago`, `105 escola_gelo`, `106 escola_terra`, `107 escola_abjuracao`, `109 escola_espaco_portais`, `110 escola_invocacao` | `108 escola_selos_barreiras`, `112 contramagia_dissipacao`, `113 meditacao_fluxo` |
| **Magia Negra / Karui & Maldições** | `102 taumatologia_torre` *(ou tronco dedicado na Fase D)* | `111 escola_sangue_ossos` |
| **Magia de Espírito & Fadas** | `114 espirito_fogo`, `118 ilusao_fadas` | `115 espirito_agua`, `116 espirito_vento`, `117 espirito_terra`, `119 encantamento_fadas` |
| **Poder Divino / Igreja** | `120 fe_bencaos_templo` | `121 purificacao_exorcismo`, `122 ritos_desmaio_alma` |
| **Runas & Artífices** | `123 inscricao_runica_armas` | `124 inscricao_runica_mecanismos` |
| **Magia de Distorção & Véu** | `125 ancoragem_espelho` | `126 ressonancia_fase`, `127 travessia_veu` |

Cada feitiço herda integralmente as regras da [RFC-0046](0046-original-skills-catalog.md): dificuldade (`average` / `hard` / `very_hard`, equivalentes a `M`/`D`/`MD`), grafo acíclico de pré-requisitos e `defaults`, ganho contínuo por uso e estudo, e ausência de teto global.

#### Metadados Opcionais de Conjuração em `data/skills.toml`

O esquema de `[[skills]]` recebe um bloco opcional `[skills.cast]` (presente apenas em perícias conjuráveis; zero impacto nas demais 262 perícias):

```toml
[skills.cast]
spell_grade = 5                  # Option<u8>: 9 (mais simples) até 0 (único/mítico)
resource_pool = "mana"           # "mana" | "divine_power" | "soul_power" | "aura" | "vigor"
resource_cost = 45               # custo base em pontos inteiros
cast_ticks = 40                  # duração em ticks (20 Hz -> 2,0 s)
interruptible = true             # se dano/empurrão/silêncio cancela a conjuração
tradition = "tower_ostrin"       # RuleKey da escola/tradição
requires_exclusion = true        # true para Mago da Torre / Sacerdote (proíbe absorver Essências)
```

### 2. Fronteira Rígida da Camada de Habilidades

Para não misturar conhecimento aprendido com poderes acoplados a objetos/entidades, o `dss` separa estritamente quatro fontes:

| Fonte de Habilidade | Onde Vive no ECSR | Persiste se o Item/Essência Sair? | Vira Perícia em `data/skills.toml`? |
| :--- | :--- | :--- | :--- |
| **Feitiços aprendíveis** (Torre, Divino, Negra, Xamanismo, Antiga, Espírito, Distorção) | `SkillSheet` (`layer = "specialty"`) | Sim (conhecimento permanente do ator) | **Sim** |
| **Ativas e passivas de Essências** | Entidade da essência ligada por `(Actor, AbsorbedEssence, Essence)` ([RFC-0059](0059-essence-system-grades-colors-and-synthesis.md)) | Não (perde-se ao remover no Templo ou selar) | **Não** |
| **Efeitos ativos de Itens Numerados** | Entidade do item equipado ([RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md)) | Não (perde-se ao desequipar/perder) | **Não** |
| **Traços raciais inatos** (Língua Dracônica, Autoridades de Fera Espiritual, `[Wild Burst]` de Marca) | Componentes raciais ([RFC-0060](0060-six-races-and-divergent-growth-systems.md)) | Vinculado à raça/contrato/marca | **Não** |

### 3. Pools de Recursos Separados

Em vez de colapsar toda energia em um único `MP`, cada móbile expõe pools independentes (derivados de `SubStats` da [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) e estado da tradição):

- **`Mana`:** usado por Magia da Torre, Magia Antiga, Magia Negra e Magia de Distorção; escala com `ManaSensitivity` e `Supernatural`.
- **`DivinePower`:** usado por Sacerdotes e Paladinos da Igreja das Três Divindades; bloqueado em zonas profanas como o Continente Sombrio do 7º andar ([RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)).
- **`SoulPower`:** usado por **ativas de Essências** ([RFC-0059](0059-essence-system-grades-colors-and-synthesis.md)) e habilidades de alma; regenera via `SoulRegeneration`.
- **`Aura`:** recurso exclusivo de Cavaleiros Humanos despertos ([RFC-0060](0060-six-races-and-divergent-growth-systems.md) §2).
- **`Vigor`:** recurso físico de manobras marciais, corrida, bloqueio e habilidades de esforço corporal ([RFC-0058](0058-three-pillar-stats-substats-and-countdown.md)).

### 4. Torre dos Magos (6 Escolas) e Profissões

No cânone do Deokhu, magos são recurso estratégico de Rafdonia ("a profissão mais forte, no nome e na prática") e precisam comprovar competência para entrar no Labirinto.

- **As 6 Escolas da Torre dos Magos (*Mage Tower*):**
  1. **Altemion:** pesquisa e formulação de feitiços novos.
  2. **Taruthein:** magia dimensional e sustentação de passagens.
  3. **Dertha & Jakad:** *Portão Dimensional* (*Dimensional Gate*, grau `4+`, capacidade de até **30 pessoas** — define o teto operacional de expedições nos andares altos; desativado em versão aprimorada do 7º andar em diante).
  4. **Sperris:** magia espacial aplicada e instrução de portais/bolsas espaciais ([RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md)).
  5. **Ostrin:** magia de registro e reconstrução (ex.: *Memória da Terra*, grau `5`, usada em investigação/rastreamento).
  6. **Renman:** maldições e magia sombria controlada (liderada pelo Mestre da Torre; interage diretamente com `CurseStack` da [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §2).
- **Exclusividade de Mago/Sacerdote (`TraditionExclusion`):** adotar o caminho da Torre ou o sacerdócio aplica `TraditionExclusion`, impedindo absorver Essências ([RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §2). Magos continuam podendo **capturar** essências em tubos de ensaio para pesquisa e comércio.
- **Igreja das Três Divindades / Reatlas:**
  - Sacerdotes fornecem cura, purificação de maldições, e — no grau de Bispo ou Santo — remoção e sacrifício de Essências ([RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §4).
  - **Paladinos:** desbloqueiam novos poderes divinos por **mérito público** concedido via rito de oração pela hierarquia da Igreja (registrado por comando op-log `GrantPaladinPower`).
- **Outras Profissões de Expedição:** **Alquimistas** (transmutação de Pedras Mágicas e preparo de Água Mágica/elixires, [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md)), **Xamãs Bárbaros** (Marcas Espirituais e feitiços xamânicos), **Batedores** (detecção de armadilhas e reconhecimento) e **Navegadores** (obrigatórios no 6º andar Grande Mar, [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)).

### 5. Magia de Distorção (*Distortion Magic*)

Mecânica central do Deokhu para cruzar a barreira dimensional do Labirinto:
- **Extração de não-itens:** no Labirinto, apenas entidades classificadas como `Item` atravessam o retorno à cidade; **cadáveres, órgãos intactos e materiais brutos não-itens** exigem conjuração de Magia de Distorção para serem preservados e extraídos.
- **Dilema Fora dos Muros ([RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §4):** ao abater criaturas fora das muralhas de Rafdonia, aplicar Magia de Distorção destrói o cadáver e força a liberação da Essência; abster-se preserva o cadáver para saque de Itens Numerados.
- **Peças Ocultas:** certos itens/vestígios de andares profundos só podem ser colhidos via Distorção (ex.: *Trace of Frozen Life* no 7º andar Rocha de Gelo, [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)).

### 6. Química Ambiental (B1) e Interrupção de Conjuração

- **Integração com `chemistry.rs` (Pilar B1, [RFC-0006](0006-design-pillars.md)):** feitiços elementais (fogo, gelo, relâmpago, terra, ácido/veneno) não aplicam apenas dano numérico; emitem estímulos no motor de química de superfícies/substâncias (ex.: relâmpago em água/metal, fogo sobre óleo/gelo, dissipação sobre névoas).
- **Interrupção determinística ([RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md), [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md)):** enquanto `SpellCast` estiver ativo (`cast_ticks > 0`) e `interruptible == true`, dano acima do limiar de concentração, `Push`/`Shove`, `Grapple`, paralisia ou silêncio cancelam o feitiço via `CancelSpellCast` no op-log, consumindo o custo parcial ou integral conforme a tradição.

### 7. Modelo ECSR e Comandos Op-Log

- **Componentes em `uo-ecsr`:** `ResourcePools { mana, divine_power, soul_power, aura, vigor }`, `TraditionExclusion(TraditionKind)`, `SpellCast { skill_id, target, started_tick, finish_tick, interruptible }`, `DistortionTarget`.
- **Comandos op-log:** `StartSpellCast`, `FinishSpellCast`, `CancelSpellCast`, `ApplyDistortion`, `SetTraditionExclusion`, `GrantPaladinPower`.

## Impacto em RFCs Existentes

- **[RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §7 frente 9:** fecha o desenho da frente de magia/conjuração com pools separados, escolas da Torre e Magia de Distorção.
- **[RFC-0046](0046-original-skills-catalog.md) (esquema e Fase D):** acrescenta o bloco opcional `[skills.cast]` em `data/skills.toml` e organiza os feitiços aprendíveis como `layer = "specialty"` sob os troncos `102`–`127`, sem alterar os 262 IDs já existentes.

## Invariantes

1. **Sistema único de progressão para feitiços aprendíveis:** nenhum feitiço aprendível vive em árvore de classes paralela; todos são `layer = "specialty"` em `data/skills.toml` com grafo de pré-requisitos acíclico.
2. **Fronteira estrita de entidades:** ativas de Essências, efeitos de Itens Numerados e traços raciais inatos nunca são copiados para `SkillSheet`.
3. **Exclusão mútua verificável:** nenhum ator com `TraditionExclusion` (Mago da Torre ou Sacerdote) pode possuir relações `(Actor, AbsorbedEssence, _)`.
4. **Conjuração determinística:** início, conclusão e interrupção de feitiços transitam por `GameCommand`s carimbados por tick (`20 Hz`), sem temporizadores fora do op-log.

## Alternativas Rejeitadas

- **Criar um catálogo paralelo de feitiços desconectado da [RFC-0046](0046-original-skills-catalog.md):** duplicaria pré-requisitos, treino por uso, projeção na UI e validação de `xtask`.
- **Unificar `Mana`, `DivinePower`, `SoulPower`, `Aura` e `Vigor` em um único `MP`:** apagaria bloqueios zonais (ex.: Continente Sombrio travando `DivinePower` sem travar `SoulPower`) e a distinção canônica entre custo de essência e custo arcano.
- **Transformar habilidades de Essência em perícias permanentes:** quebraria a regra de que remover/selar uma essência retira suas habilidades imediatamente.

## Questões em Aberto

> Aceita em 2026-12-30 com estas escolhas ainda abertas. Quem for implementar pergunta ao dono antes, e a resposta entra aqui.

- Quantos dos ~240 feitiços aprendíveis do Deokhu (`skills.json`: 134 Magia, 51 Magia Negra, 45 Divino, 9 Xamanismo, 1 Antiga) entram na primeira leva da Fase D vs. ondas por andar?
- A classe oculta *Sacerdote de Karui* ([RFC-0060](0060-six-races-and-divergent-growth-systems.md)) usa `DivinePower` profanado ou um subpool próprio ligado a sacrifícios vivos?
- O cancelamento de conjuração interrompida consome 100% do custo de recurso ou 50% (parametrizável por tradição em `data/skills.toml`)?
