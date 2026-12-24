# RFC-0046: Catálogo Próprio de Skills (100 Skills, GURPS + D&S + UO)

- **Status:** Proposed (2026-12-24)
- **Amends:** [RFC-0015](0015-skills.md) §1–§5 (catálogo próprio de 100 skills no lugar das 58 do UO; fim do `SKILL_TOTAL_CAP`; projeção dirigida pelo servidor), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §7 (substituição das skills clássicas por catálogo declarativo)
- **Owner:** `uo-types`, `uo-ecsr`, `uo-world`, `uo-db`, `dss-client`
- **Depends on:** [RFC-0006](0006-design-pillars.md), [RFC-0008](0008-op-log-ledger.md), [RFC-0010](0010-server-driven-ui-and-client-fork.md), [RFC-0015](0015-skills.md), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md), [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md), [RFC-0042](0042-the-only-client-is-dss-client.md)

## Contexto

A [RFC-0015](0015-skills.md) manteve inicialmente as **58 skills fixas do Ultima Online (OSI)** (`SKILL_COUNT = 58`), um teto global fixo (`SKILL_TOTAL_CAP = 700.0`) e a janela clássica alimentada pelo pacote `0x3A`, indexado diretamente na tabela `skills.mul` do cliente EA. As PRs `#344` (*Anatomy* e *Evaluating Intelligence*), `#345` (*Stealth* e *Detecting Hidden*) e `#349` (*Arms Lore*) continuavam reproduzindo esse catálogo legado e foram fechadas em 2026-12-24.

Como o único cliente-alvo é o `dss-client` ([RFC-0042](0042-the-only-client-is-dss-client.md)), não há motivo técnico para permanecer preso às 58 linhas de `skills.mul`.

## Decisões do Dono (2026-12-24)

1. **Inspiração tripla (GURPS + *Dungeon and Stone / Surviving the Game as a Barbarian* + Ultima Online):**
   - **GURPS:** amplitude de vida real, investigação, influência social, atributo-base (`FOR`/`DES`/`INT`/`VON`), **dificuldade por skill** (`F` Fácil, `M` Média, `D` Difícil, `MD` Muito Difícil) e **defaults / sinergias** entre skills irmãs (ex.: *Espadas* dá piso parcial em *Adagas*; *Manha & Submundo* dá sinergia com *Contrabando* e *Detectar Mentiras*).
   - ***Dungeon and Stone*:** Rafdonia, Labirinto de dois portais, Essências (devir-monstro), Bestiário, Fendas, Escolas da Torre, Templo, Tradições Élfica/Fada/Anã, Submundo/Bipron e Ontologia Plana.
   - **Ultima Online:** ganho orgânico e tátil por uso contínuo e artesanato sandbox.
2. **Sem teto global (`SKILL_TOTAL_CAP` abolido):** substitui o teto arbitrário de `700.0` (RFC-0015 §5) por **curva de dificuldade (`F`/`M`/`D`/`MD`) + decaimento suave por desuso acima de um piso de maestria + especialização orgânica** (tempo de prática e sinergia com Essências). O que o personagem aprendeu abaixo do piso não evapora; manter maestria alta (`> 70.0` provisório) exige prática contínua, e reaprender algo já dominado antes recupera mais rápido. Locks (`Up`/`Down`/`Locked`) seguem disponíveis apenas como escolha do jogador de não treinar ou esquecer, nunca como imposição de teto global.
3. **Combate e Magia separados:** armas separam *Adagas & Lâminas Curtas* de *Espadas* e *Escudo & Bloqueio* de *Aparar com Arma*. A magia da Torre é dividida em escolas próprias (*Taumatologia*, *Fogo & Relâmpago*, *Gelo & Terra*, *Abjuração & Selos*, *Espaço & Invocação*) ao lado de *Magia de Espírito (Elfos)*, *Ilusão & Encantamento (Fadas)*, *Fé & Ritos do Templo*, *Inscrição Rúnica* e *Mundo Espelho*.
4. **Resistências treináveis por exposição/uso:** *Tolerância à Dor & Firmeza*, *Resistência a Venenos*, *Resistência ao Miasma* e *Vontade & Resistência Mental* sobem organicamente ao enfrentar esses efeitos.
5. **Lacunas de Rafdonia preenchidas e ofícios enxugados:** inclui *Natação*, *Condução de Barcos*, *Pesca*, *Etiqueta & Nobreza*, *Arqueologia, História & Heráldica*, *Furto & Punga*, *Liderança* e *Música & Jogos de Taverna*; ofícios enxugados de 19 para 12 skills coesas (sem redundâncias como *Reparo* separado de *Têmpera* ou *Óleos* separado de *Sais*).

## Arquitetura Técnica

### 1. Catálogo declarativo de skills (`data/skills.toml`)

As definições deixam de ser constantes OSI espalhadas em código e vivem em um único catálogo declarativo `data/skills.toml`, embutido e validado em build/teste (mesmo padrão adotado para o Labirinto):

- `id: u16` — identificador numérico estável (nunca reutilizado após aceite no op-log).
- `slug: String` — chave legível e estável (ex.: `espadas_laminas_longas`, `doma_essencia`).
- `name: String` — nome exibido ao jogador.
- `domain: String` — família do catálogo (agrupamento, filtro e busca na UI).
- `base_attr` — atributo-base (`for` / `des` / `int` / `von`).
- `difficulty` — dificuldade GURPS (`easy` / `average` / `hard` / `very_hard`), que escala o custo/ritmo de ganho por uso.
- `defaults` — lista opcional de sinergias/defaults (`[{ from_skill, penalty_or_factor }]`) para skills irmãs.
- `kind` — `passive`, `active`, `craft`, `ritual` ou `social`.
- `verb` — verbo/gatilho associado (`PerformAction`, cursor de alvo, crafting, uso contínuo em combate, exposição ambiental, leitura forense etc.), quando houver.
- `decay_floor` / `specialization_note` — piso de retenção e regras de decaimento/reaprendizado (sem teto global).
- `provisional` / `decided` — explicita o que ainda é rascunho de balanceamento e o que já foi decidido pelo dono.

Testes unitários validam o `data/skills.toml` real (IDs únicos, slugs únicos, domínios válidos, `defaults` apontando para IDs existentes sem ciclos) antes que qualquer edição chegue a um shard em execução.

### 2. Desacoplamento de `SKILL_COUNT = 58` em `uo-ecsr` e `uo-db`

- O componente `Skills` deixa de armazenar um array fixo `[SkillValue; 58]` e passa a usar uma coleção ordenada `BTreeMap<u16, SkillValue>` (determinística no snapshot, no op-log e no replay; zero `HashMap`).
- Para sustentar decaimento suave e reaprendizado rápido sem relógio de parede, cada entrada em uso acima do piso guarda metadados determinísticos de tick (`last_used_tick: u64`, `peak_base: u16`, opcionais), e o decaimento entra apenas via comando logado (`DecaySkill` / comando determinístico na cadência do tick — nunca mutação silenciosa fora do op-log).
- Skills ausentes no mapa significam valor `0` e lock `Up`, preservando armazenamento compacto no `uo-db`.
- Hoje `GainSkill` e `SetSkillLock` carregam `skill: u8` (`crates/uo-ecsr/src/command.rs`, `crates/uo-db/src/oplog.rs`), `GainSkill` usa `lower: bool` (que reduz a primeira skill marcada `Down`) e `StartingSkillJson` também usa `skill: u8`. Na Fase B, `skill` é alargado para `u16` nos comandos, snapshots e op-log (retirando a lógica de redução forçada pelo teto global em `lower`, mantendo-a apenas para compatibilidade de logs antigos da RFC-0015 com IDs `0..57`), sem quebrar `--replay-from 0`.

### 3. Projeção no fio dirigida pelo servidor (fim da dependência de `skills.mul`)

- Em vez de depender das 58 entradas fixas do `skills.mul`, a janela de skills do `dss-client` é dirigida pelo servidor:
  - Preferencialmente via `ui_tree` ([RFC-0010](0010-server-driven-ui-and-client-fork.md) §2), permitindo busca, categorias por domínio, atributo/dificuldade, defaults ativos, status de decaimento/especialização, filtros e sinergias com Essências;
  - Ou, enquanto o renderer completo de `ui_tree` evolui, por um pacote capability-gated reaproveitando a bit **3 (`skills_ext`)** já reservada em `0xBF 0x4E54` (`crates/uo-types/src/capabilities.rs` e [RFC-0017](0017-shard-client.md) §3), eliminando a criação de uma bit duplicada.
- Clientes que não anunciam a bit (`uo-smoke`, `uo-bench`, clientes de teste) continuam recebendo `0x3A` apenas para o subconjunto compatível (`id < 58`), sem risco de misframing.

## Catálogo Inicial — 100 Skills em 11 Domínios (`0..99`)

> **Status dos números:** a arquitetura (GURPS + D&S + UO, 100 skills, sem teto global, combate/magia separados, resistências treináveis) reflete as decisões do dono de 2026-12-24; os pesos finos de ganho, `defaults` exatos e o piso de decaimento (`70.0` provisório) ficam para calibração no `data/skills.toml`.

### 1. Combate Corpo a Corpo & Posturas (13)

| ID | Skill | Atrib./Dif. | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- | :--- |
| 0 | Espadas & Lâminas Longas | DES/M | passive | Corte, precisão e velocidade com espadas e lâminas longas |
| 1 | Adagas & Lâminas Curtas | DES/F | passive | Ataques rápidos, estocadas e combate próximo (default parcial de Espadas) |
| 2 | Machados & Armas Pesadas | FOR/M | passive | Alto impacto e assinatura bárbara |
| 3 | Maças & Martelos | FOR/M | passive | Dano contra armadura, choque cinético e atordoamento |
| 4 | Lanças & Armas de Haste | DES/M | passive | Alcance e controle de corredor |
| 5 | Escudo & Bloqueio | DES/F | passive | Bloqueio ativo e mitigação direcional (GURPS *Shield*) |
| 6 | Aparar com Arma | DES/M | passive | Desvio defensivo usando a própria arma equipada |
| 7 | Briga | DES/F | passive | Combate desarmado rápido e golpes sujos |
| 8 | Luta Livre & Agarrão | FOR/M | active | Imobilização, queda e disputa física (`Grapple`, `BodyScale`) |
| 9 | Esquiva & Jogo de Pernas | DES/M | passive | Redução de acerto conforme peso carregado e terreno |
| 10 | Combate Montado | DES/D | passive | Estabilidade e precisão ao lutar sobre montarias |
| 11 | Grito de Guerra & Provocação | VON/M | active | Agressividade, pressão psicológica e controle de ameaça (`Taunt`) |
| 12 | Tática & Formação | INT/D | passive | Coordenação de party e posicionamento em passagens estreitas |

### 2. Combate à Distância & Arremesso (3)

| ID | Skill | Atrib./Dif. | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- | :--- |
| 13 | Arco | DES/M | passive | Disparo à distância com arcos e tiro em arco |
| 14 | Besta | DES/F | passive | Disparo preciso de alta penetração e recarga tática |
| 15 | Arremesso Tátil | DES/M | active | Alcance e precisão ao lançar armas, frascos e corpos leves (`Throw`, RFC-0041) |

### 3. Corpo, Movimento & Resistências (10)

| ID | Skill | Atrib./Dif. | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- | :--- |
| 16 | Atletismo & Corrida | FOR/F | passive | Velocidade sustentada, fôlego e desempenho físico |
| 17 | Escalada | DES/M | passive | Desníveis acentuados, muros e encostas |
| 18 | Salto & Acrobacia | DES/D | active | Salto sobre vãos e obstáculos respeitando Z e pé-direito (`Leap`, RFC-0041) |
| 19 | Natação | FOR/F | passive | Travessia de rios, canais de Rafdonia e costa |
| 20 | Força de Carga | FOR/M | passive | Limite de peso e arrastar corpos/caídos (GURPS *Lifting*) |
| 21 | Tolerância à Dor & Firmeza | VON/D | passive | Treinada por dano sofrido; segura consciência antes de `Downed` |
| 22 | Resistência a Venenos | FOR/M | passive | Treinada por exposição; reduz gravidade e duração de toxinas |
| 23 | Resistência ao Miasma | VON/D | passive | Treinada no `WitchMiasma` / Bipron; desacelera corrosão e fadiga |
| 24 | Escapismo | DES/D | active | Soltar-se de *Grapple*, redes e amarras |
| 25 | Acampamento Profundo | INT/F | active | Monta zonas seguras de logout exigidas nos andares 4+ (`Camp`, RFC-0041) |

### 4. Sentidos, Furtividade & Ladinagem (10)

| ID | Skill | Atrib./Dif. | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- | :--- |
| 26 | Furtividade | DES/M | active | Ocultação visual e sonora usando luz local e cobertura |
| 27 | Seguir & Espreitar | INT/M | active | Seguir alvos e saqueadores sem ser notado (GURPS *Shadowing*) |
| 28 | Observação & Busca | INT/M | active | Alcance de `R_sharp`, itens escondidos e alvos ocultos (RFC-0041) |
| 29 | Escuta & Rastreio Acústico | INT/M | passive | Leitura de `NoiseImpulse` atrás de paredes e túneis |
| 30 | Rastreamento | INT/M | active | Pegadas, sangue e `TerrainMark` recentes |
| 31 | Armadilhas | INT/M | active | Detectar, armar e desarmar armadilhas e gatilhos |
| 32 | Arrombamento | DES/M | active | Abertura de cofres (`iron_lockbox`) e portas trancadas |
| 33 | Furto & Punga | DES/D | active | Roubo físico sujeito à lei e testemunhas de Rafdonia |
| 34 | Disfarce & Ocultação de Identidade | INT/M | active | Ocultar nome, fama e aparência contra caçadores e autoridades |
| 35 | Contrabando | INT/M | active | Ocultar cargas, essências e itens de inspeções e impostos |

### 5. Essências & Devir-Monstro (8)

| ID | Skill | Atrib./Dif. | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- | :--- |
| 36 | Doma de Essência | VON/D | passive | Acelera `taming_progress` das essências absorvidas (RFC-0033 §3.1) |
| 37 | Composição & Sinergia de Essências | INT/MD | passive | Eficiência ao combinar passivas e ativas de cores e graus distintos |
| 38 | Canalização de Alma | VON/M | passive | Reserva e regeneração de `soul_power` |
| 39 | Controle de Deriva & Sobrecarga | VON/D | passive | Reduz deriva e instabilidade de essências de alto grau |
| 40 | Ressonância de Espécie | VON/D | passive | Potencializa `FirstKill`, `SpeciesKills` e curva de drop |
| 41 | Domínio de Guardião (Arco-Íris) | VON/MD | active | Uso seguro das 4 ativas de essências `is_guardian` |
| 42 | Avaliação de Essências | INT/M | active | Identifica grau, cor, custo de alma e compatibilidade de um drop |
| 43 | Vontade & Resistência Mental | VON/D | passive | Treinada por pressão mental; mitiga medo, charme, ilusão e corrupção |

### 6. Tradições Mágicas, Escolas da Torre, Fé & Mundo Espelho (11)

| ID | Skill | Atrib./Dif. | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- | :--- |
| 44 | Taumatologia da Torre | INT/MD | passive | Teoria arcana, leitura de grimórios e análise de feitiços (GURPS *Thaumatology*) |
| 45 | Escola do Fogo & Relâmpago | INT/D | active | Feitiços ofensivos de calor, combustão e descarga elétrica (Pilar B1) |
| 46 | Escola do Gelo & Terra | INT/D | active | Controle de terreno, barreiras, frio e impacto mineral |
| 47 | Escola de Abjuração & Selos | INT/D | active | Proteções, dissipação, contramagia e selagem arcana de portas/cofres |
| 48 | Escola de Espaço & Invocação | INT/MD | active | Deslocamento espacial, portais menores e entidades invocadas |
| 49 | Magia de Espírito (Elfos) | VON/D | active | Pactos e invocações elementais/espirituais da tradição élfica |
| 50 | Ilusão & Encantamento (Fadas) | INT/D | active | Engano sensorial, luzes, auras e manipulação de percepção |
| 51 | Fé & Ritos do Templo | VON/M | ritual | Bênçãos, purificação e ritos de recuperação de carga de desmaio |
| 52 | Inscrição Rúnica | INT/MD | craft | Gravação de runas em armas, armaduras e selos (tradição Anã/Torre) |
| 53 | Ancoragem no Mundo Espelho | VON/D | passive | Afinidade e estabilidade com `MirrorSpirit` (Pilar B4) |
| 54 | Ressonância & Travessia de Véu | INT/MD | ritual | Detecção de fases (`Latent`/`Resonant`/`Manifest`) e operação no véu |

### 7. Labirinto, Navegação & Coleta (10)

| ID | Skill | Atrib./Dif. | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- | :--- |
| 55 | Bestiário & Anatomia de Monstros | INT/M | active | Fraquezas, hábitos, esfolamento e extração de partes raras |
| 56 | Conhecimento do Labirinto & Fendas | INT/D | active | Portais Azul/Vermelho, padrões de andares, fendas e tempo de expulsão |
| 57 | Cartografia | INT/M | active | Mapear andares, `portal_slots`, ninhos e rotas de fuga |
| 58 | Navegação & Orientação | INT/M | passive | Orientação em cavernas, névoa, miasma e mar aberto |
| 59 | Condução de Barcos | DES/M | active | Navegação nos canais/rios de Rafdonia e costa de Bipron |
| 60 | Pesca | INT/F | active | Pesca em canais, costa e lagos subterrâneos |
| 61 | Naturalista & Coleta Botânica | INT/M | active | Ervas, fungos do miasma e ecologia (GURPS *Naturalist*) |
| 62 | Mineração de Patamares | FOR/M | active | Coleta de `Steel → Lythinium → Iridium → Mithril` (RFC-0044) |
| 63 | Corte de Madeira | FOR/F | active | Lenha e insumos brutos no anel silvestre |
| 64 | Primeiros Socorros | INT/F | active | Bandagens, estancamento e reanimação de `Downed` (RFC-0043 §3) |

### 8. Ofícios, Metalurgia & Química Material (12)

| ID | Skill | Atrib./Dif. | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- | :--- |
| 65 | Fundição & Metalurgia | INT/M | craft | Lingotes de patamar preservando `MaterialProps` |
| 66 | Ferreiro de Armas | DES/M | craft | Forja, balanceamento e afiação de armas |
| 67 | Armeiro | INT/M | craft | Forja, ajuste e reparo de armaduras e escudos (GURPS *Armoury*) |
| 68 | Carpintaria & Marcenaria | DES/F | craft | Arcos, escudos leves, mobiliário, estruturas e barcos |
| 69 | Engenharia & Demolição | INT/D | craft | Passagens destrutíveis (BIM-lite), escoras e mecanismos |
| 70 | Serralheria & Cofres | DES/M | craft | Fechaduras físicas, chaves e `iron_lockbox` |
| 71 | Lapidação & Joalheria | DES/D | craft | `MagicStone` de alto grau, engaste e artefatos |
| 72 | Alquimia | INT/MD | craft | Água Mágica, antídotos de miasma e elixires |
| 73 | Venenos & Toxinas | INT/D | craft | Extração, dosagem e aplicação segura em armas (GURPS *Poisons*) |
| 74 | Química Material & Compostos | INT/D | craft | Óleos incendiários, sais condutores e limpeza de `TerrainMark` (Pilar B1) |
| 75 | Culinária & Conservação | INT/F | craft | Rações duráveis e buffs leves de expedição |
| 76 | Curtume & Costura | DES/F | craft | Couros tratados contra miasma, bolsas, mantos e bandagens |

### 9. Fauna, Montarias & Logística (5)

| ID | Skill | Atrib./Dif. | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- | :--- |
| 77 | Manejo & Doma de Animais | INT/M | active | Doma e comando da fauna do anel silvestre (RFC-0032/0033) |
| 78 | Equitação | DES/M | passive | Cavalos, lhamas e ostards |
| 79 | Logística de Carga & Caravanas | INT/F | passive | Bestas de carga (`packs.rs`), peso e rotas de suprimento |
| 80 | Veterinária | INT/D | active | Cura e estabilização de montarias e pets |
| 81 | Trato com Homens-Fera | INT/M | social | Língua, costumes e contratos de clãs bestiais |

### 10. Investigação, Forense & Erudição (6)

| ID | Skill | Atrib./Dif. | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- | :--- |
| 82 | Leitura de Pedra-Fragmento | INT/D | active | Forense sobre o op-log (`FragmentStone`, RFC-0033 §3.3) |
| 83 | Investigação de Cena | INT/D | active | Reconstrução de combates, crimes e causas de morte (*Forensics*) |
| 84 | Caligrafia & Selos | DES/M | craft | Emissão de contratos, escrituras e `AuthoritySeal` físicos (B2) |
| 85 | Falsificação | INT/D | craft | Adulteração de `ClaimRecord` e documentos (contra-jogo forense) |
| 86 | Arqueologia, História & Heráldica | INT/M | social | Memória do `Chronicler`, ruínas, clãs nobres e artefatos antigos |
| 87 | Cirurgia & Diagnóstico | INT/MD | active | Ferimentos críticos, maldições físicas e autópsia (GURPS *Surgery*) |

### 11. Influência, Cultura, Submundo & Política (12)

| ID | Skill | Atrib./Dif. | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- | :--- |
| 88 | Diplomacia | INT/D | social | Tratados e negociação formal entre coletivos, clãs e Coroa |
| 89 | Etiqueta & Nobreza | INT/F | social | Protocolo dos distritos, guildas e tribunais de Rafdonia |
| 90 | Lábia | INT/M | social | Blefe rápido, enganar guardas e saqueadores (GURPS *Fast-Talk*) |
| 91 | Intimidação | VON/M | social | Pressão psicológica e física (escala com `BodyScale`) |
| 92 | Detectar Mentiras & Linguagem Corporal | INT/D | social | Ler blefes e intenções de jogadores e NPCs |
| 93 | Manha & Submundo | INT/M | social | Mercado negro, Bipron, saqueadores e informantes (*Streetwise*) |
| 94 | Boato & Espionagem Social | INT/M | social | Plantar e filtrar informações (`RFC-0038`) |
| 95 | Interrogatório | INT/M | social | Extrair informações de prisioneiros e alvos `Downed` |
| 96 | Comércio & Avaliação | INT/M | social | Barganha, Casa de Câmbio, avaliação de lotes e artefatos (*Merchant*) |
| 97 | Direito, Finanças & Tributação | INT/D | social | Leis de Rafdonia, provas físicas, impostos (`taxes.rs`) e dívidas (`Owes`) |
| 98 | Liderança | VON/M | social | Moral de expedição e coordenação de party/coletivos |
| 99 | Música & Jogos de Taverna | DES/F | social | Instrumentos, apostas e convívio nas estalagens de Rafdonia |

*Contagem total: `13 + 3 + 10 + 10 + 8 + 11 + 10 + 12 + 5 + 6 + 12 = 100` skills (`0..99`).*

## Invariantes

1. **Fonte única:** toda skill válida existe em `data/skills.toml`; nenhum módulo mantém tabelas paralelas de nomes ou IDs OSI.
2. **IDs estáveis no op-log:** um `id: u16` publicado nunca é reaproveitado para outra skill (apenas marcado como depreciado se removido).
3. **Sem teto de 58 e sem teto global:** `uo-ecsr` e `uo-db` aceitam `id: u16` arbitrário em `BTreeMap<u16, SkillValue>` sem `SKILL_TOTAL_CAP`; a progressão é moldada por dificuldade (`F`/`M`/`D`/`MD`), especialização e decaimento determinístico logado acima do piso.
4. **Projeção segura por capability:** nenhum cliente recebe catálogo estendido sem anunciar a bit `skills_ext` (ou `ui_tree`, conforme [RFC-0042](0042-the-only-client-is-dss-client.md) §3).
5. **Escopo do Release 1:** o catálogo validado contém entre **80 e 100 skills** (100 nesta proposta).

## Fases de Migração

1. **Fase A (dados):** criar `data/skills.toml` com as 100 skills (`base_attr`, `difficulty`, `defaults`, `decay_floor`) e parser validado em `uo-world` (sem remover `0x3A` ainda).
2. **Fase B (núcleo):** migrar `Skills` em `uo-ecsr` e `uo-db` de array fixo de 58 para `BTreeMap<u16, SkillValue>`, alargar `skill: u8 → u16`, abolir `SKILL_TOTAL_CAP` em favor de dificuldade + decaimento determinístico acima do piso e manter leitura de logs/snapshots antigos.
3. **Fase C (fio e cliente):** expor catálogo, atributo/dificuldade, defaults, locks e decaimento via `ui_tree` ([RFC-0010](0010-server-driven-ui-and-client-fork.md)) ou bit 3 `skills_ext` no `dss-client`, removendo a dependência de `skills.mul`.
4. **Fase D (ligação por frentes):** conectar cada domínio aos verbos físicos (`PerformAction`), Essências, escolas da Torre, Química Material, Labirinto e mundo social conforme as frentes do vertical slice avançam.

## Alternativas Rejeitadas

- **Implementar primeiro as 58 skills do UO e renomeá-las depois:** desperdiça trabalho de protocolo, testes e UI em torno de `skills.mul` e acopla o design a abstrações OSI incompatíveis com Essências, Química Material e Ontologia Plana.
- **Impor um teto global fixo (`700.0`):** pune roleplay e exploração orgânica; dificuldade + decaimento suave por desuso acima de um piso de maestria produz especialização mais crível e alinhada ao GURPS e ao ritmo do sandbox.
- **Manter apenas 20–30 skills enxutas no Release 1:** contraria a decisão explícita do dono (mínimo de 80–100 skills) e empobrece a especialização em um mundo sistêmico.
