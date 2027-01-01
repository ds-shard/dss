# RFC-0046: Catálogo Próprio de Skills em 2 Camadas (262 Skills, GURPS + D&S + UO + KCDII + DCC + Abiotic Factor)

- **Status:** Accepted (2026-12-24)
- **Amends:** [RFC-0015](0015-skills.md) §1–§5 (catálogo próprio de 262 skills em 2 camadas no lugar das 58 do UO; fim do `SKILL_TOTAL_CAP`; projeção dirigida pelo servidor), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §7 (substituição das skills clássicas por catálogo declarativo)
- **Amended by:** [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §1 (§2: o `base_attr` de cada perícia aponta para os pilares e subatributos), [RFC-0061](0061-magic-traditions-professions-and-ability-layer.md) §1 (§2 e Fase D: o bloco `[skills.cast]`, e feitiço que se aprende é especialidade)
- **Owner:** `uo-types`, `uo-ecsr`, `uo-world`, `uo-db`, `dss-client`
- **Depends on:** [RFC-0006](0006-design-pillars.md), [RFC-0008](0008-op-log-ledger.md), [RFC-0010](0010-server-driven-ui-and-client-fork.md), [RFC-0015](0015-skills.md), [RFC-0018](0018-minds-off-the-tick.md), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md), [RFC-0038](0038-knowledge-gossip-and-names.md), [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md), [RFC-0042](0042-the-only-client-is-dss-client.md)

## Contexto

A [RFC-0015](0015-skills.md) manteve inicialmente as **58 skills fixas do Ultima Online (OSI)** (`SKILL_COUNT = 58`), um teto global fixo (`SKILL_TOTAL_CAP = 700.0`) e a janela clássica alimentada pelo pacote `0x3A`, indexado diretamente na tabela `skills.mul` do cliente EA. As PRs `#344` (*Anatomy* e *Evaluating Intelligence*), `#345` (*Stealth* e *Detecting Hidden*) e `#349` (*Arms Lore*) continuavam reproduzindo esse catálogo legado e foram fechadas em 2026-12-24.

Como o único cliente-alvo é o `dss-client` ([RFC-0042](0042-the-only-client-is-dss-client.md)), não há motivo técnico para permanecer preso às 58 linhas de `skills.mul`.

## Decisões do Dono (2026-12-24)

1. **Inspiração sêxtupla (GURPS + *Dungeon and Stone* + Ultima Online + *Kingdom Come: Deliverance II* + *Dungeon Crawler Carl* + *Abiotic Factor*):**
   - **GURPS:** amplitude de vida real, investigação, influência social, atributo-base (`FOR`/`DES`/`INT`/`VON`), **dificuldade por skill** (`F` Fácil, `M` Média, `D` Difícil, `MD` Muito Difícil) e **defaults / sinergias** entre skills irmãs (grafo acíclico).
   - ***Dungeon and Stone*:** Rafdonia, Labirinto de dois portais, Essências (devir-monstro), Bestiário, Fendas, Escolas da Torre, Templo, Tradições Élfica/Fada/Anã, Submundo/Bipron e Ontologia Plana.
   - **Ultima Online:** ganho orgânico e tátil por uso contínuo e artesanato sandbox.
   - ***Kingdom Come: Deliverance II* (KCDII):** **marcos/perks por faixa** (`20 / 40 / 60 / 80 / 100`) com **trade-off mútuo** (escolher um marco pode excluir o oposto), tolerância ao álcool, estudo por livros e higiene/aparência/vestes reagindo no `ObservationDigest` de `uo-mind`.
   - ***Dungeon Crawler Carl* (DCC):** **evolução qualitativa por faixas + conquistas** (`RecordFirstKill`/`AwardAchievement`) despertando comportamentos novos e comentários do mundo (`uo-mind` / [RFC-0038](0038-knowledge-gossip-and-names.md)), além de armas improvisadas, improviso sob crise, teatralidade/fama e explosivos sobre Química Material B1.
   - ***Abiotic Factor*:** **XP corporificado** (andar sobrecarregado, resistir a impacto/clima/álcool, desmontar sucata, barricar corredores) e **descoberta *"Eureka"*** (manusear/desmontar um material ou enfrentar um fenômeno inédito desperta organicamente a skill em *"Minhas Skills"*).
2. **Sem teto global (`SKILL_TOTAL_CAP` abolido):** substitui o teto arbitrário de `700.0` (RFC-0015 §5) por **curva de dificuldade (`F`/`M`/`D`/`MD`) + decaimento suave por desuso acima de um piso de maestria (`70.0` provisório) + especialização orgânica**. O que o personagem aprendeu abaixo do piso não evapora; manter maestria alta exige prática contínua, e reaprender algo já dominado antes recupera mais rápido. Locks (`Up`/`Down`/`Locked`) seguem disponíveis apenas como escolha do jogador de não treinar ou esquecer, nunca como imposição de teto global.
3. **Combate e Magia separados:** armas separam espadas 1M/2M/rapieira, adagas, machados, maças/martelos, lanças/hastes, escudo e aparar com arma; magia da Torre divide-se em escolas próprias (*Taumatologia*, *Fogo*, *Relâmpago*, *Gelo*, *Terra*, *Abjuração & Proteção*, *Selos & Barreiras*, *Espaço & Portais*, *Invocação*, *Sangue & Ossos*) ao lado de *Magia de Espírito* (Elfos), *Ilusão & Encantamento* (Fadas), *Fé & Ritos do Templo*, *Inscrição Rúnica* e *Mundo Espelho*.
4. **Resistências treináveis por exposição/uso:** *Tolerância à Dor & Firmeza*, *Resistência a Venenos*, *Resistência ao Miasma*, calor, frio, paralisia, sangramento, impacto e *Vontade & Resistência Mental* sobem organicamente ao enfrentar esses efeitos.
5. **Modelo em 2 camadas com 262 skills (Opção A + extensão `250..=261`):** o dono único da tabela completa é [`data/skills.toml`](../../data/skills.toml) (`one-owner-per-fact`), evitando duplicação entre RFC e dados. Os IDs `250..=261` (KCDII, DCC e Abiotic Factor) foram anexados sem renumerar `0..=249`.
6. **Skills salvas zeradas (2026-12-24):** entre uma tabela de conversão das 58 skills OSI para o catálogo e zerar, o dono escolheu **zerar as skills salvas**. Snapshots e op-logs da era das 58 continuam legíveis, mas nenhuma skill antiga vira skill do catálogo (ver Fase B1).

## Arquitetura: 2 Camadas + Descoberta Progressiva

O risco de um catálogo de 250+ skills é criar "skills fantasma" (exigindo 250 subsistemas diferentes) ou despejar uma parede de 250 linhas zeradas na tela. A solução combina duas regras:

### 1. Troncos + Especialidades/Técnicas sobre ~12 motores sistêmicos

- **109 troncos (`layer = "trunk"`):** raízes de domínio ligadas aos 12 motores reais do shard (ver tabela de domínios abaixo).
- **153 especialidades/técnicas (`layer = "specialty"`, com `parent` apontando para um tronco):** **não exigem subsistemas Rust novos** — compartilham os mesmos 12 motores via `effective_skill(actor, skill_id)` (combinando tronco, especialidade, `defaults` GURPS e dificuldade).
- **Alavanca para IA (`uo-mind`, [RFC-0018](0018-minds-off-the-tick.md)) e boatos ([RFC-0038](0038-knowledge-gossip-and-names.md)):** skills granulares (*Submundo de Bipron*, *Etiqueta & Nobreza*, *Heráldica*, *Falsificação de Selos*, *Línguas & Dialetos*) alimentam o `ObservationDigest` das mentes (`Notable`, `Prominent`, `Slow`) gerando reações, contratos e profissões emergentes sem lógica ad-hoc por skill.

### 2. Esquema de `data/skills.toml`

> Emendada por [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §1, aceita em 2026-12-30, ainda não feita: o `base_attr` de cada perícia aponta para os pilares e subatributos.

> Emendada por [RFC-0061](0061-magic-traditions-professions-and-ability-layer.md) §1, aceita em 2026-12-30, ainda não feita: o bloco `[skills.cast]`, e feitiço que se aprende é especialidade.

Cada entrada de `[[skills]]` em [`data/skills.toml`](../../data/skills.toml) declara:

- `id: u16` — identificador estável (`0..=261`, nunca reaproveitado após aceite no op-log).
- `slug: String` — chave única ASCII `snake_case`.
- `name: String` — nome exibido ao jogador.
- `domain: String` — um dos 12 domínios (`[[domains]]`), associado a um motor (`engine`).
- `layer` — `"trunk"` ou `"specialty"`.
- `parent` — presente apenas em `"specialty"`, referenciando um `"trunk"` existente.
- `base_attr` — `"for"` / `"des"` / `"int"` / `"von"`.
- `difficulty` — `"easy"` / `"average"` / `"hard"` / `"very_hard"` (escala ritmo de ganho).
- `kind` — `"passive"` / `"active"` / `"craft"` / `"ritual"` / `"social"`.
- `defaults` — lista opcional `{ skill, factor }` formando um **DAG acíclico** de sinergias/defaults GURPS.
- `role` — descrição curta do efeito no jogo.

Testes unitários (Fase A) validarão o `data/skills.toml` real (IDs sequenciais únicos, slugs/nomes únicos, domínios válidos, `parent` válido, `defaults` sem ciclos) antes que qualquer edição chegue a um shard em execução.

### 3. Desacoplamento de `SKILL_COUNT = 58` em `uo-ecsr` e `uo-db`

- O componente `Skills` deixa de armazenar `[SkillValue; 58]` e passa a usar **`BTreeMap<u16, SkillValue>` esparso** (determinístico no snapshot, no op-log e no replay; zero `HashMap`). Um personagem típico mantém ~20–50 entradas na RAM e no SQLite, independentemente do catálogo ter 250 ou 500 skills.
- Para decaimento suave acima do piso e reaprendizado rápido sem relógio de parede, cada entrada acima do piso guarda `last_used_tick: u64` e `peak_base: u16` opcionais; o decaimento entra exclusivamente via comando logado determinístico (`DecaySkill`).
- Hoje `GainSkill` e `SetSkillLock` carregam `skill: u8` (`crates/uo-ecsr/src/command.rs`, `crates/uo-db/src/oplog.rs`), `GainSkill` usa `lower: bool` e `StartingSkillJson` também usa `skill: u8`. Na Fase B, `skill` é alargado para `u16` nos comandos, snapshots e op-log (mantendo `lower` apenas para decodificar logs legados da RFC-0015 com IDs `0..57`), sem quebrar `--replay-from 0`.

### 4. Projeção no fio e Descoberta Progressiva na UI

- **Sem dependência de `skills.mul`:** a janela de skills do `dss-client` é dirigida pelo servidor via `ui_tree` ([RFC-0010](0010-server-driven-ui-and-client-fork.md) §2) ou, durante a transição, via bit 3 **`skills_ext`** já reservada em `0xBF 0x4E54` (`crates/uo-types/src/capabilities.rs` e [RFC-0017](0017-shard-client.md) §3). O catálogo é enviado uma vez por sessão (ou versão cacheada), seguido apenas de deltas.
- **Clientes sem a bit (`uo-smoke`, `uo-bench`, testes):** recebem `0x3A` apenas para o subconjunto compatível (`id < 58`).
- **Aba "Minhas Skills" (descoberta progressiva):** exibe **somente** as skills que o personagem escolheu, praticou ou despertou (~15–40 linhas). Uma nova skill desperta organicamente ao tentar a ação, sofrer o efeito ou estudar livro/mestre.
- **Aba "Catálogo Completo":** pesquisável e filtrável por domínio, camada (tronco/especialidade), atributo e dificuldade, exibindo defaults ativos a partir das skills já treinadas.

**Contrato `0xBF 0x4E57` (`skills_ext`, Fase C servidor implementada):**

- **C→S:** `0x01 RequestCatalog { known_hash: u32 }`, `0x02 RequestState`, `0x03 SetLock { skill: u16, lock }`, `0x04 UseSkill { skill: u16 }`.
- **S→C:** `0x00 CatalogUpToDate { catalog_hash: u32 }`, `0x01 CatalogChunk { catalog_hash, decay_floor_tenths, chunk_index, chunk_count, domains, skills }` (`<= 32 KiB`, hash FNV-1a com `0` reservado para não-cacheado, `parent_id = 0xFFFF` para `None`), `0x02 StateSnapshot { entries }` (somente entradas não-default — *"Minhas Skills"*), `0x03 StateDelta { entries }` (`11 B` por `WireSkillState`: `id, base, effective, peak_base, cap, lock`), `0x04 Usable { skills: [u16] }` (as skills para as quais `UseSkill` faz algo hoje; segue toda resposta a `RequestCatalog`, fora do hash, porque muda com o código e não com o catálogo).
- Clientes sem `Capabilities::SKILLS_EXT` permanecem em `0x3A` (`id < 58`) e têm `0xBF 0x4E57` ignorado; `0x3A` `SkillLockRequest` para `id >= 58` também é recusado sem a bit.

## Resumo dos 12 Domínios (262 Skills em `data/skills.toml`)

A lista integral com IDs `0..=261` (`250..=261` anexados para KCDII, DCC e Abiotic Factor sem renumerar `0..=249`), `parent`, `base_attr`, `difficulty`, `kind`, `defaults` e `role` vive exclusivamente em [`data/skills.toml`](../../data/skills.toml).

| # | Domínio (`slug`) | IDs base | Total | Troncos | Espec. | Motor sistêmico (`engine`) |
| :--- | :--- | :--- | ---: | ---: | ---: | :--- |
| 1 | Combate Corpo a Corpo & Técnicas (`combate_corpo_a_corpo`) | `0..=27`, `250..=251` | 30 | 12 | 18 | `combat` |
| 2 | Combate à Distância & Cerco (`combate_distancia`) | `28..=39`, `252` | 13 | 3 | 10 | `combat_ranged` |
| 3 | Corpo, Mobilidade & Resistências (`corpo_mobilidade_resistencias`) | `40..=61`, `253` | 23 | 11 | 12 | `body_movement_resists` |
| 4 | Sentidos, Furtividade & Submundo (`sentidos_furtividade_submundo`) | `62..=83` | 22 | 11 | 11 | `senses_stealth` |
| 5 | Essências & Devir-Monstro (`essencias_devir_monstro`) | `84..=101` | 18 | 7 | 11 | `essences` |
| 6 | Tradições Mágicas, Fé & Mundo Espelho (`magia_fe_mundo_espelho`) | `102..=127` | 26 | 13 | 13 | `magic_mirror` |
| 7 | Labirinto, Sobrevivência & Bestiário (`labirinto_sobrevivencia_bestiario`) | `128..=153`, `255` | 27 | 10 | 17 | `labyrinth_survival` |
| 8 | Coleta, Metalurgia & Engenharia (`coleta_metalurgia_engenharia`) | `154..=179`, `254`, `256..=257` | 29 | 10 | 19 | `gathering_crafting` |
| 9 | Alquimia, Química Material & Medicina (`alquimia_quimica_medicina`) | `180..=201`, `258` | 23 | 8 | 15 | `chemistry_medicine` |
| 10 | Fauna, Montarias & Logística (`fauna_montarias_logistica`) | `202..=213` | 12 | 5 | 7 | `fauna_logistics` |
| 11 | Forense, Erudição & Línguas (`forense_erudicao_linguas`) | `214..=229`, `259` | 17 | 8 | 9 | `forensics_lore` |
| 12 | Política, Direito, Economia & Artes (`politica_lei_economia_artes`) | `230..=249`, `260..=261` | 22 | 11 | 11 | `social_politics` |
| | **Total** | **`0..=261`** | **262** | **109** | **153** | **12 motores** |

## Invariantes

1. **Fonte única:** toda skill válida existe exclusivamente em [`data/skills.toml`](../../data/skills.toml); nenhum módulo mantém tabelas paralelas de nomes ou IDs OSI.
2. **IDs estáveis no op-log:** um `id: u16` publicado nunca é reaproveitado (apenas depreciado se removido).
3. **Sem teto de 58 e sem teto global:** `uo-ecsr` e `uo-db` usam `BTreeMap<u16, SkillValue>` esparso sem `SKILL_TOTAL_CAP`; a progressão é moldada por dificuldade (`F`/`M`/`D`/`MD`), especialização e decaimento determinístico logado acima do piso.
4. **Grafo de `defaults` acíclico:** nenhuma skill referencia a si mesma ou forma ciclo em `defaults`; toda `specialty` aponta para um `trunk` existente.
5. **Projeção segura por capability:** nenhum cliente recebe catálogo estendido sem anunciar a bit `skills_ext` (ou `ui_tree`, [RFC-0042](0042-the-only-client-is-dss-client.md) §3).

## Fases de Migração

> Emendada por [RFC-0061](0061-magic-traditions-professions-and-ability-layer.md) §1 (§2 e Fase D), aceita em 2026-12-30, ainda não feita: o bloco `[skills.cast]`, e feitiço que se aprende é especialidade.

1. **Fase A (dados — iniciada nesta RFC):** manter [`data/skills.toml`](../../data/skills.toml) revisado pelo dono e adicionar parser/validador em `uo-world` (sem remover `0x3A` ainda).
2. **Fase B (núcleo):** migrar `Skills` em `uo-ecsr` e `uo-db` de array fixo de 58 para `BTreeMap<u16, SkillValue>`, alargar `skill: u8 → u16`, implementar `effective_skill` (com `defaults`), abolir `SKILL_TOTAL_CAP` em favor de dificuldade + decaimento logado (`DecaySkill`) e preservar leitura de logs/snapshots antigos.
   - **Fase B1 (feita):** `Skills` é `BTreeMap<u16, SkillValue>` esparso e todo id de skill é `u16` do catálogo. Registros novos do op-log e snapshots nomeiam a skill por `"id"`; os antigos, por `"skill"` (id OSI `0..57`). Um snapshot antigo carrega sem as entradas `"skill"`; um registro antigo do op-log é lido como `skill_ids::legacy(n)` (`0xFF00 + n`), que não nomeia skill do catálogo: `GainSkill` e `SetSkillLock` com esse id não mudam nada e a criação ou o spawn antigos saem sem skills, de modo que `--replay-from 0` reproduz os mesmos fatos (os fatos `Skills` antigos também carregam vazios). O código usa as constantes de `uo_types::skill_ids` (conferidas contra o catálogo por teste). Enquanto a Fase C não chega, a tela de criação, a janela clássica (`0x3A`) e o uso de skill (`0x12`) falam os ids OSI: `skill_ids::from_legacy`/`to_legacy` ligam os 18 ids OSI que o código usa a uma skill do catálogo, e os demais ficam em `0.0` na janela clássica. Essa tabela é transitória e sai na Fase C. A dificuldade no ganho, o fim do `SKILL_TOTAL_CAP` e o `DecaySkill` (com `peak_base` e `last_used_tick`) vieram da #358, que entrou antes e guardava os ids clássicos como se fossem do catálogo: saves e registros gravados por ela também usam a chave `"skill"` e são lidos como os da era das 58 (zerados). Os números da #358 (ganho 1,25x/1x/0,75x/0,5x por dificuldade, 2x abaixo do pico, decaimento de 0,1 a cada 7 dias sem uso acima de 70,0) seguem provisórios. `effective_skill` nas checagens e a herança do tronco ficam para a Fase B3.
3. **Fase C (fio e cliente — lado servidor implementado em `0xBF 0x4E57`):** expor catálogo, descoberta progressiva ("Minhas Skills" vs. "Catálogo Completo"), atributo/dificuldade, defaults ativos e decaimento via bit 3 `skills_ext` (`0xBF 0x4E57`) no `dss-client` (e opcionalmente `ui_tree`, [RFC-0010](0010-server-driven-ui-and-client-fork.md)), removendo a dependência de `skills.mul`.
4. **Fase D (ligação por motores):** conectar os 12 motores sistêmicos (combate, distância, corpo/resistências, sentidos, essências, magia/espelho, labirinto/bestiário, coleta/engenharia, química B1/medicina, fauna, forense e social/política) e expor skills relevantes no `ObservationDigest` de `uo-mind`.

## Alternativas Rejeitadas

- **Implementar primeiro as 58 skills do UO e renomeá-las depois:** acopla protocolo, testes e UI a `skills.mul` e a abstrações OSI incompatíveis com Essências, Química Material e Ontologia Plana.
- **Impor um teto global fixo (`700.0`):** pune roleplay e exploração orgânica; dificuldade + decaimento suave por desuso acima de um piso de maestria produz especialização mais crível.
- **Lista plana de 250 skills sem troncos nem descoberta progressiva:** cria sobrecarga cognitiva na UI e incentiva subsistemas duplicados em vez de motores sistêmicos compartilhados.
- **Duplicar as 250 linhas em tabela Markdown dentro da RFC:** viola `one-owner-per-fact` e diverge rapidamente de `data/skills.toml`.
