# RFC-0046: Catálogo Próprio de Skills (80–100 Skills no Release 1)

- **Status:** Proposed (2026-12-24)
- **Amends:** [RFC-0015](0015-skills.md) §1–§5 (catálogo próprio de 80–100 skills no lugar das 58 do UO; projeção dirigida pelo servidor), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §7 (substituição das skills clássicas por catálogo declarativo)
- **Owner:** `uo-types`, `uo-ecsr`, `uo-world`, `uo-db`, `dss-client`
- **Depends on:** [RFC-0006](0006-design-pillars.md), [RFC-0008](0008-op-log-ledger.md), [RFC-0010](0010-server-driven-ui-and-client-fork.md), [RFC-0015](0015-skills.md), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md), [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md), [RFC-0042](0042-the-only-client-is-dss-client.md)

## Contexto

A [RFC-0015](0015-skills.md) manteve inicialmente as **58 skills fixas do Ultima Online (OSI)** (`SKILL_COUNT = 58`) e a janela clássica alimentada pelo pacote `0x3A`, indexado diretamente na tabela `skills.mul` do cliente EA. As PRs `#344` (*Anatomy* e *Evaluating Intelligence*), `#345` (*Stealth* e *Detecting Hidden*) e `#349` (*Arms Lore*) continuavam reproduzindo esse catálogo legado.

Em **2026-12-24**, o dono decidiu dois rumos que encerram essa reprodução direta:

1. **As skills não devem reproduzir simplesmente as skills do UO.** Cada skill precisa nascer dos pilares de `ds-shard/dss`: Rafdonia, o Labirinto de dois portais, Essências (devir-monstro), Química Material (Pilar B1), Ontologia Plana e documentos físicos (B2), Tempo Profundo e forense (B3), Mundo Espelho (B4) e Verbos Físicos ([RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md)).
2. **A lista de skills deve ter pelo menos 80–100 skills no Release 1.**

Como o único cliente-alvo é o `dss-client` ([RFC-0042](0042-the-only-client-is-dss-client.md)), não há motivo técnico para permanecer preso ao limite de 58 linhas de `skills.mul`.

## Decisão

### 1. Catálogo declarativo de skills (`data/skills.toml`)

As definições de skill deixam de ser constantes OSI espalhadas em código e passam a viver em um único catálogo declarativo `data/skills.toml`, seguindo o mesmo padrão embutido e validado em build/teste adotado para o Labirinto:

- `id: u16` — identificador numérico estável (nunca reutilizado após aceite no op-log).
- `slug: String` — chave legível e estável (ex.: `esgrima_lamina`, `doma_essencia`).
- `name: String` — nome exibido ao jogador.
- `domain: String` — uma das famílias do catálogo (para agrupamento, filtro e busca na UI).
- `kind` — `passive`, `active`, `craft`, `ritual` ou `social`.
- `verb` — verbo/gatilho associado (`PerformAction`, cursor de alvo, janela de crafting, uso contínuo em combate, leitura forense etc.), quando houver.
- `stat_weights` — pesos de ganho em `Str`, `Dex`, `Int` e `soul_power` (quando aplicável).
- `provisional` / `decided` — explicita o que ainda é rascunho de balanceamento e o que já foi decidido pelo dono.

Testes unitários validam o `data/skills.toml` real (IDs únicos, slugs únicos, domínios válidos, pesos válidos) antes que qualquer edição chegue a um shard em execução.

### 2. Desacoplamento de `SKILL_COUNT = 58` em `uo-ecsr` e `uo-db`

- O componente `Skills` deixa de armazenar um array fixo `[SkillValue; 58]` e passa a usar uma coleção ordenada `BTreeMap<u16, SkillValue>` (determinística no snapshot, no op-log e no replay; zero `HashMap`).
- Skills ausentes no mapa significam valor `0` e lock `Up`, preservando armazenamento compacto no `uo-db` (grava-se apenas o que difere do padrão).
- Hoje `GainSkill` e `SetSkillLock` carregam `skill: u8` (`crates/uo-ecsr/src/command.rs`, `crates/uo-db/src/oplog.rs`), `GainSkill` usa `lower: bool` (que reduz a primeira skill marcada `Down`) e `StartingSkillJson` também usa `skill: u8`. Na Fase B, `skill` é alargado para `u16` nos comandos, snapshots e op-log (mantendo `lower: bool` ou evoluindo-o explicitamente se necessário), preservando decodificação de logs legados da RFC-0015 (IDs `0..57`) sem quebrar `--replay-from 0`.

### 3. Projeção no fio dirigida pelo servidor (fim da dependência de `skills.mul`)

- Em vez de depender das 58 entradas fixas do `skills.mul`, a janela de skills do `dss-client` é dirigida pelo servidor:
  - Preferencialmente via `ui_tree` ([RFC-0010](0010-server-driven-ui-and-client-fork.md) §2), permitindo busca, categorias por domínio, filtros (ativas/passivas/em treino), sinergias com Essências e descrições reais;
  - Ou, enquanto o renderer completo de `ui_tree` evolui, por um pacote capability-gated reaproveitando a bit **3 (`skills_ext`)** já reservada em `0xBF 0x4E54` (`crates/uo-types/src/capabilities.rs` e [RFC-0017](0017-shard-client.md) §3), eliminando a criação de uma bit duplicada.
- Clientes que não anunciam a bit (`uo-smoke`, `uo-bench`, clientes de teste) continuam recebendo `0x3A` apenas para o subconjunto compatível (`id < 58`), sem risco de misframing.

### 4. Catálogo inicial provisório — 90 skills em 10 domínios

> **Provisório (2026-12-24):** todos os nomes, IDs, divisões e papéis abaixo são rascunho para revisão e corte/ajuste do dono antes de congelar o `data/skills.toml`. A meta do Release 1 é **80–100 skills** (90 nesta proposta).

#### 4.1 Combate Tátil & Posturas (12)

| ID | Skill | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- |
| 0 | Esgrima de Lâmina | passive | Uso de espadas e adagas; corte, precisão e velocidade de golpe |
| 1 | Contusão & Impacto | passive | Maças e martelos; desgaste de armadura e choque cinético |
| 2 | Armas de Haste | passive | Lanças e alabardas; controle de alcance e pressão em corredor |
| 3 | Arquearia & Bestas | passive | Ataques à distância, tiro em arco e penetração |
| 4 | Arremesso Tátil (`Throw`) | active | Alcance, peso máximo e precisão ao lançar itens e corpos leves (RFC-0041) |
| 5 | Luta Corporal & Agarrão (`Grapple`) | active | Desarmado, imobilização e disputa de `BodyScale` / vigor |
| 6 | Aparar & Escudo | passive | Bloqueio ativo e mitigação direcional com escudos |
| 7 | Quebra de Guarda | active | Abertura de defesa e aumento de dano em alvos abalados ou em fuga |
| 8 | Esquiva & Jogo de Pernas | passive | Redução de acerto recebido conforme peso carregado e terreno |
| 9 | Combate Montado | passive | Estabilidade e precisão ao lutar sobre montarias |
| 10 | Postura & Pressão (`Taunt` / Shove) | active | Controle de ameaça, empurrão físico e sustentação de linha (RFC-0041) |
| 11 | Tática de Formação | passive | Bônus coordenado em party e posicionamento em passagens estreitas |

#### 4.2 Corpo, Sentidos & Furtividade (9)

| ID | Skill | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- |
| 12 | Percepção Visual (`R_sharp`) | passive | Alcance de silhueta nítida e identificação de alvos sob baixa luz (RFC-0041) |
| 13 | Escuta & Rastreio Acústico (`NoiseImpulse`) | passive | Detecção de passos, combates e ecos atrás de paredes e túneis |
| 14 | Ocultação nas Sombras | active | Esconder-se usando luz local (`0x4E`), cobertura e distância |
| 15 | Passo Silencioso | passive | Deslocamento oculto reduzindo ruído emitido por tile |
| 16 | Vigor & Limiar de Corpo | passive | Reserva de estamina, resistência a derrubada e tolerância a carga |
| 17 | Tolerância a Toxinas | passive | Redução de gravidade e duração de venenos comuns e peçonhas |
| 18 | Resistência ao Miasma | passive | Desacelera corrosão e fadiga dentro do `WitchMiasma` (RFC-0033 §1) |
| 19 | Salto & Acrobacia (`Leap`) | active | Salto sobre fendas/obstáculos respeitando Z e pé-direito (RFC-0041) |
| 20 | Acampamento Seguro (`Camp`) | active | Monta zonas seguras de logout exigidas nos andares 4+ (RFC-0041) |

#### 4.3 Essências & Devir-Monstro (10)

| ID | Skill | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- |
| 21 | Doma de Essência (`Essence Taming`) | passive | Acelera `taming_progress` das essências absorvidas (RFC-0033 §3.1) |
| 22 | Canalização de Alma (`soul_power`) | passive | Recuperação e eficiência de gasto de `soul_power` |
| 23 | Controle de Deriva (*Drift*) | passive | Reduz chance de descontrole/deriva ao conjurar ativas de essência |
| 24 | Ressonância de Espécie | passive | Melhora curva de drop e leitura após `FirstKill` / abates repetidos |
| 25 | Sinergia Passiva | passive | Amplifica bônus de passivas de essências compatíveis em grau/cor |
| 26 | Domínio de Ativas | passive | Reduz recarga e interrupção das habilidades ativas de essência |
| 27 | Sobrecarga de Guardião | active | Uso seguro das múltiplas ativas de essências Arco-Íris (`is_guardian`) |
| 28 | Extração & Purificação | ritual | Auxilia remoção/preparo de essências e reduz desgaste ritual |
| 29 | Leitura de Essências | active | Identifica grau, cor, custo de alma e compatibilidade de um drop |
| 30 | Resistência Espiritual | passive | Mitiga efeitos mentais, medo, maldições e dano de essência |

#### 4.4 Magia de Espírito, Torre & Mundo Espelho (8)

| ID | Skill | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- |
| 31 | Conjuração da Torre | active | Feitiços estudados da Torre dos Magos (foco em controle e projeção) |
| 32 | Magia de Espírito | active | Ritos élficos e espíritos ligados ao ecossistema de Rafdonia |
| 33 | Ancoragem no Espelho (`MirrorSpirit`) | passive | Estabilidade e afinidade com entidades entrelaçadas (Pilar B4) |
| 34 | Ressonância de Fase | active | Detecta e interage com manifestações `Latent`/`Resonant`/`Manifest` |
| 35 | Rasgo & Travessia de Véu | ritual | Perturbações controladas entre plano material e faceta espelho |
| 36 | Selagem Arcana | ritual | Proteção de portas, cofres e túneis com selos energéticos |
| 37 | Dissipação & Contramagia | active | Interrompe conjurações, remove maldições e neutraliza runas |
| 38 | Meditação & Fluxo | active | Acelera recuperação de mana e foco espiritual fora de combate |

#### 4.5 Labirinto, Sobrevivência & Exploração (10)

| ID | Skill | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- |
| 39 | Cartografia de Andares | active | Registra mapas parciais e marca `portal_slots` e ninhos visitados |
| 40 | Orientação Subterrânea | passive | Percepção de direção, profundidade e tempo restante de expulsão |
| 41 | Leitura de Portais & Fendas | active | Avalia janela Azul/Vermelho, destino de descida e estado de fendas |
| 42 | Detecção de Armadilhas & Passagens | active | Revela armadilhas, `NarrowPassage` e paredes frágeis (BIM-lite) |
| 43 | Escalada & Travessia | passive | Supera desníveis acentuados e reduz penalidade de terreno irregular |
| 44 | Primeiros Socorros & Reanimação | active | Bandagens, estabilização e resgate de aliados `Downed` (RFC-0043 §3) |
| 45 | Coleta Botânica & Fungos | active | Extração de ervas, reagentes do miasma e flora subterrânea |
| 46 | Esfolamento & Anatomia de Monstros | active | Extração de partes raras de cadáveres e avaliação de fraquezas |
| 47 | Mineração de Patamares | active | Coleta de minério `Steel → Lythinium → Iridium → Mithril` (RFC-0044) |
| 48 | Corte de Madeira & Recursos | active | Extração de lenha e materiais brutos no anel silvestre |

#### 4.6 Forja, Metalurgia & Engenharia (10)

| ID | Skill | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- |
| 49 | Fundição de Patamares (`MetalTier`) | craft | Converte minério em lingotes preservando `MaterialProps` |
| 50 | Forja de Lâminas | craft | Produção de armas cortantes e perfurantes de patamar |
| 51 | Forja de Armaduras | craft | Produção de placas, malhas e escudos escalados por material |
| 52 | Manutenção & Reparo de Campo | craft | Reduz desgaste e melhora eficiência ao reparar peças metálicas |
| 53 | Têmpera & Afiação | craft | Ajusta dureza, fragilidade e integridade máxima do equipamento |
| 54 | Carpintaria & Obras | craft | Estruturas de madeira, escudos leves, mobiliário e barricadas |
| 55 | Engenharia de Passagens & Cerco | craft | Escoramento, demolição controlada e abertura de passagens (BIM-lite) |
| 56 | Serralheria & Cofres (`iron_lockbox`) | craft | Fechaduras físicas, chaves, reforço e arrombamento tátil |
| 57 | Lapidação de Pedras Mágicas | craft | Preparo e conversão de `MagicStone` de graus superiores |
| 58 | Engaste de Artefatos | craft | Combinação de partes de monstros, metais e pedras em peças únicas |

#### 4.7 Alquimia & Química Material (9)

| ID | Skill | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- |
| 59 | Alquimia de Água Mágica | craft | Poções de cura, vigor e restauração de alma |
| 60 | Formulação de Antídotos | craft | Antídotos contra venenos e `MiasmaProtection` (RFC-0033 §1) |
| 61 | Preparo de Venenos | craft | Extração e aplicação segura de toxinas em armas/reagentes |
| 62 | Óleos & Compostos Incendiários | craft | Misturas inflamáveis que interagem com `MaterialState` (Pilar B1) |
| 63 | Sais & Condutores Elétricos | craft | Soluções e reagentes que amplificam condutividade em água/metal |
| 64 | Culinária & Provisões | craft | Ração de expedição e buffs leves de recuperação |
| 65 | Neutralização & Limpeza de Marcas | active | Trata `TerrainMark`s (óleo, miasma, queimadura) no chão (RFC-0009) |
| 66 | Curtume & Couro Tratado | craft | Equipamentos leves e bolsas resistentes à umidade e miasma |
| 67 | Tecelagem Reforçada | craft | Mantos, bandagens e tecidos tratados contra calor ou frio |

#### 4.8 Fauna, Doma & Logística (6)

| ID | Skill | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- |
| 68 | Doma de Feras | active | Doma da fauna do anel silvestre de Rafdonia (RFC-0032/0033) |
| 69 | Adestramento de Guarda & Caça | passive | Obediência, alcance e eficácia tática de pets comandados |
| 70 | Equitação & Montarias | passive | Velocidade, manobra e resistência da montaria |
| 71 | Logística de Bestas de Carga | passive | Eficiência e capacidade de transporte em animais de carga (`packs.rs`) |
| 72 | Cuidado Veterinário | active | Cura e estabilização de montarias e animais feridos |
| 73 | Pactos de Homens-Fera | social | Comunicação, contratos e confiança com facções bestiais |

#### 4.9 Forense, Escriba & Memória Profunda (7)

| ID | Skill | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- |
| 74 | Leitura de Pedra-Fragmento | active | Amplia janela, raio e precisão ao ler o op-log (`FragmentStone`) |
| 75 | Caligrafia & Selos de Autoridade | craft | Emissão de contratos, escrituras e `AuthoritySeal` físicos (B2) |
| 76 | Falsificação & Adulteração | craft | Criação/alteração clandestina de `ClaimRecord` (contra-jogo forense) |
| 77 | Perícia & Autenticação | active | Verifica integridade de selos, contratos e assinatura física |
| 78 | Crônica & Arquivística | social | Registro de Feitos, livros físicos e memória do `Chronicler` |
| 79 | Cifras & Códigos | active | Redação e quebra de mensagens cifradas entre coletivos |
| 80 | Investigação de Cena & Rastros | active | Interpretação de `TerrainMark`s, sangue, cinzas e pegadas recentes |

#### 4.10 Política, Lei, Comércio & Mundo Social (9)

| ID | Skill | Tipo | Papel no jogo |
| :--- | :--- | :--- | :--- |
| 81 | Barganha & Câmbio | social | Melhores taxas em mercadores e na Casa de Câmbio de Pedras |
| 82 | Avaliação de Artefatos & Cargas | active | Estimativa de valor, pureza e estado de itens, minérios e lotes |
| 83 | Liderança de Expedição | passive | Coordenação, divisão de saque e moral de party no Labirinto |
| 84 | Retórica & Persuasão | social | Interações com NPCs de mente ativa (`Notable`/`Prominent`, RFC-0018) |
| 85 | Diplomacia de Coletivos | social | Tratados, alianças e negociação entre `Collective`s e guildas |
| 86 | Intimidação & Coerção | social | Pressão sobre testemunhas, inimigos feridos e rivais políticos |
| 87 | Espionagem & Rede de Boatos | social | Propagação, filtragem e coleta de boatos (`RFC-0038`) |
| 88 | Jurisprudência & Acusação | social | Uso legal de provas físicas em Rafdonia (denúncias e julgamentos) |
| 89 | Finanças & Tributação | social | Gestão de dívidas (`Owes`), imposto anual (`taxes.rs`) e tesouraria |

*Contagem total: `12 + 9 + 10 + 8 + 10 + 10 + 9 + 6 + 7 + 9 = 90` skills (dentro da faixa 80–100 do Release 1).*

## Invariantes

1. **Fonte única:** toda skill válida no shard existe em `data/skills.toml`; nenhum módulo espalha tabelas paralelas de nomes ou IDs OSI.
2. **IDs estáveis no op-log:** um `id: u16` publicado nunca é reaproveitado para outra skill (apenas marcado como depreciado se removido).
3. **Sem teto de 58 no núcleo:** `uo-ecsr` e `uo-db` aceitam `id: u16` arbitrário em coleção ordenada (`BTreeMap<u16, SkillValue>`), preservando replay determinístico.
4. **Projeção segura por capability:** nenhum cliente recebe pacotes de catálogo estendido sem anunciar a capability correspondente ([RFC-0042](0042-the-only-client-is-dss-client.md) §3).
5. **Escopo do Release 1:** antes do Release 1, o catálogo validado deve conter entre **80 e 100 skills** ativas ou explicitamente planejadas com dono e gatilho.

## Fases de Migração

1. **Fase A (dados):** criar `data/skills.toml` com o catálogo revisado pelo dono e parser validado em `uo-world` (sem remover `0x3A` ainda).
2. **Fase B (núcleo):** migrar `Skills` em `uo-ecsr` e `uo-db` de array fixo de 58 para `BTreeMap<u16, SkillValue>`, mantendo compatibilidade de leitura de snapshots/logs antigos.
3. **Fase C (fio e cliente):** expor o catálogo e os valores/locks via `ui_tree` ([RFC-0010](0010-server-driven-ui-and-client-fork.md)) ou pacote capability-gated no `dss-client`, removendo a dependência de `skills.mul`.
4. **Fase D (ligação por frentes):** conectar cada grupo de skills aos verbos físicos (`PerformAction`), Essências, Química Material, Labirinto e social conforme as frentes do vertical slice avançam.

## Alternativas Rejeitadas

- **Implementar primeiro as 58 skills do UO e renomeá-las depois:** desperdiça trabalho de protocolo, testes e UI em torno de `skills.mul` e acopla o design a abstrações OSI incompatíveis com Essências, Química Material e Ontologia Plana.
- **Manter apenas 20–30 skills enxutas no Release 1:** contraria a decisão explícita do dono (mínimo de 80–100 skills) e empobrece a especialização em um mundo sistêmico.
