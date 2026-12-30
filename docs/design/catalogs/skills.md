<!-- Gerado por `cargo xtask tables` a partir de data/skills.toml. Não edite à mão. -->

# Skills

Tabelas geradas de [`data/skills.toml`](../../../data/skills.toml), o dono destes números. Para mudar um valor, edite lá e rode `cargo xtask tables`.

**Provisório:** o catálogo inteiro ainda está marcado como provisório.

O porquê do catálogo e as regras de ganho estão na [RFC-0046](../../rfcs/0046-original-skills-catalog.md). Em cada domínio, um tronco vem em negrito e as especialidades dele logo abaixo, com ↳. "Aproveita" é a skill que empresta parte do seu valor a esta.

## Resumo

| Domínio | Troncos | Especialidades | Total | Com regra | Só constante | Motor |
| --- | --- | --- | --- | --- | --- | --- |
| Combate Corpo a Corpo & Técnicas | 12 | 18 | 30 | 11 | 1 | `combat` |
| Combate à Distância & Cerco | 3 | 10 | 13 | 0 | 1 | `combat_ranged` |
| Corpo, Mobilidade & Resistências | 11 | 12 | 23 | 0 | 0 | `body_movement_resists` |
| Sentidos, Furtividade & Submundo | 11 | 11 | 22 | 1 | 0 | `senses_stealth` |
| Essências & Devir-Monstro | 7 | 11 | 18 | 0 | 0 | `essences` |
| Tradições Mágicas, Fé & Mundo Espelho | 13 | 13 | 26 | 1 | 0 | `magic_mirror` |
| Labirinto, Sobrevivência & Bestiário | 10 | 17 | 27 | 1 | 0 | `labyrinth_survival` |
| Coleta, Metalurgia & Engenharia | 10 | 19 | 29 | 5 | 0 | `gathering_crafting` |
| Alquimia, Química Material & Medicina | 8 | 15 | 23 | 3 | 0 | `chemistry_medicine` |
| Fauna, Montarias & Logística | 5 | 7 | 12 | 2 | 0 | `fauna_logistics` |
| Forense, Erudição & Línguas | 8 | 9 | 17 | 0 | 0 | `forensics_lore` |
| Política, Direito, Economia & Artes | 11 | 11 | 22 | 0 | 0 | `social_politics` |
| **Todos** | 109 | 153 | 262 | 24 | 2 |  |

## Por motor

| Motor | Com regra | Só constante | Total |
| --- | --- | --- | --- |
| `body_movement_resists` | 0 | 0 | 23 |
| `chemistry_medicine` | 3 | 0 | 23 |
| `combat` | 11 | 1 | 30 |
| `combat_ranged` | 0 | 1 | 13 |
| `essences` | 0 | 0 | 18 |
| `fauna_logistics` | 2 | 0 | 12 |
| `forensics_lore` | 0 | 0 | 17 |
| `gathering_crafting` | 5 | 0 | 29 |
| `labyrinth_survival` | 1 | 0 | 27 |
| `magic_mirror` | 1 | 0 | 26 |
| `senses_stealth` | 1 | 0 | 22 |
| `social_politics` | 0 | 0 | 22 |
| **Todos** | 24 | 2 | 262 |

## Combate Corpo a Corpo & Técnicas

| Id | Skill | Atributo | Dificuldade | Uso | Regra | Aproveita | Papel |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | **Espadas 1M** | DES | média | passiva | Sim |  | Corte, precisão e cadência com espadas de uma mão |
| 1 | ↳ Espadas de Duas Mãos | FOR | média | passiva | Só constante (`ESPADAS_2M`) | Espadas 1M 50% | Golpes amplos e alavanca com montantes e espadões |
| 2 | ↳ Sabres & Rapieiras | DES | média | passiva | — | Espadas 1M 50% | Estocadas rápidas, fintas e duelos de precisão |
| 19 | ↳ Golpe Preciso | DES | difícil | ativa | — | Adagas & Lâminas Curtas 35% | Mira em frestas de armadura e pontos vitais |
| 20 | ↳ Combate com Duas Armas | DES | difícil | passiva | — | Adagas & Lâminas Curtas 40% | Coordenação ofensiva e defensiva com arma secundária |
| 3 | **Adagas & Lâminas Curtas** | DES | fácil | passiva | Sim | Espadas 1M 40% | Ataques velozes e combate em curta distância |
| 4 | **Machados 1M** | FOR | média | passiva | Sim |  | Corte pesado e abertura de escudos com machados curtos |
| 5 | ↳ Machados Pesados | FOR | média | passiva | Sim | Machados 1M 50% | Assinatura bárbara: alto impacto e destruição de guarda |
| 17 | ↳ Quebra de Guarda | FOR | difícil | ativa | — | Maças 35% | Abre a defesa de alvos em postura ou com escudo |
| 6 | **Maças** | FOR | média | passiva | Sim |  | Impacto contundente eficaz contra armaduras rígidas |
| 7 | ↳ Martelos de Guerra | FOR | média | passiva | Sim | Maças 50% | Choque cinético elevado e desgaste estrutural de placas |
| 8 | **Lanças** | DES | média | passiva | Sim |  | Alcance frontal e controle de corredor com hastes leves |
| 9 | ↳ Alabardas & Hastes | FOR | difícil | passiva | Sim | Lanças 45% | Controle de distância, varredura e perfuração de montarias |
| 10 | ↳ Cajados de Combate | DES | média | passiva | Sim | Lanças 40% | Defesa e impacto ágil com bordões e varas reforçadas |
| 11 | ↳ Chicotes & Correntes | DES | difícil | passiva | — |  | Enrosco, alcance irregular e controle de membros |
| 21 | ↳ Combate Montado | DES | difícil | passiva | — |  | Estabilidade, investida e mira sobre montarias |
| 12 | **Escudo & Bloqueio** | DES | fácil | passiva | — |  | Bloqueio ativo e mitigação direcional com escudos |
| 22 | ↳ Combate em Formação | INT | média | passiva | — |  | Bônus coordenado em passagens estreitas e linha de party |
| 25 | ↳ Postura Defensiva | DES | média | ativa | — | Aparar com Arma 40% | Retenção de terreno e absorção de empurrão (Shove) |
| 13 | **Aparar com Arma** | DES | média | passiva | — |  | Desvio defensivo usando a própria arma equipada |
| 18 | ↳ Desarme | DES | difícil | ativa | — | Luta Livre & Agarrão 35% | Retira ou desloca a arma empunhada pelo adversário |
| 14 | **Esquiva & Jogo de Pernas** | DES | média | passiva | — |  | Redução de acerto conforme carga e terreno |
| 15 | **Briga** | DES | fácil | passiva | Sim |  | Combate desarmado rápido e golpes improvisados |
| 250 | ↳ Armas Improvisadas | DES | fácil | passiva | — | Briga 50%, Maças 40% | Combate com cadeiras, garrafas, tochas, ferramentas e objetos do cenário (DCC) |
| 16 | **Luta Livre & Agarrão** | FOR | média | ativa | — | Briga 45% | Imobilização, queda e disputa física de BodyScale (Grapple) |
| 23 | **Grito de Guerra & Provocação** | VON | média | ativa | — |  | Pressão moral e redirecionamento de ameaça (Taunt) |
| 24 | ↳ Fúria Controlada | VON | difícil | ativa | — |  | Troca cautela defensiva por potência física temporária |
| 26 | **Tática de Combate** | INT | difícil | passiva | Sim |  | Leitura de flancos, terreno e priorização de alvos |
| 27 | ↳ Estratégia de Expedição | INT | muito difícil | passiva | — | Tática de Combate 50% | Planejamento de grupos, cercos e incursões em múltiplos andares |
| 251 | ↳ Improviso sob Crise & Evasão Tática | INT | difícil | ativa | — | Tática de Combate 50%, Esquiva & Jogo de Pernas 40% | Leitura de rotas de fuga, quebra de cerco e sobrevivência em encontros desiguais (DCC / D&S) |

## Combate à Distância & Cerco

| Id | Skill | Atributo | Dificuldade | Uso | Regra | Aproveita | Papel |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 28 | **Arco Curto** | DES | média | passiva | — |  | Disparos rápidos e mobilidade em corredores e floresta |
| 29 | ↳ Arco Longo | FOR | difícil | passiva | — | Arco Curto 50% | Longo alcance, alta tensão e penetração em terreno aberto |
| 32 | ↳ Funda | DES | difícil | passiva | — |  | Projéteis baratos e de impacto com pedras e bolas de metal |
| 37 | ↳ Pontaria & Tiro Preciso | DES | difícil | ativa | — | Besta Leve 40% | Disparo concentrado em alvos móveis ou parciais |
| 38 | ↳ Tiro em Movimento & Montado | DES | difícil | passiva | — | Arco Curto 45% | Disparar correndo ou em sela sem perder cadência |
| 30 | **Besta Leve** | DES | fácil | passiva | — |  | Mira estável e fácil manejo em baixa experiência |
| 31 | ↳ Besta Pesada | FOR | média | passiva | — | Besta Leve 50% | Virotes perfurantes contra placas e monstros blindados |
| 39 | ↳ Máquinas de Cerco | INT | difícil | ativa | — |  | Operação de balistas, catapultas e engenhos defensivos |
| 252 | ↳ Recarga & Cadência | DES | média | passiva | — | Besta Leve 50%, Arco Curto 40% | Velocidade de recarga de bestas, aljavas, fundas e peças sob pressão (Abiotic Factor) |
| 36 | **Arremesso Tátil de Frascos & Cargas** | DES | média | ativa | Só constante (`ARREMESSO_TATIL`) |  | Alcance e precisão ao lançar frascos, itens e corpos leves (Throw) |
| 33 | ↳ Facas de Arremesso | DES | média | ativa | — | Adagas & Lâminas Curtas 35% | Arremesso rápido e silencioso em média-curta distância |
| 34 | ↳ Machadinhas de Arremesso | FOR | média | ativa | — | Machados 1M 35% | Arremesso de alto impacto para quebrar investidas |
| 35 | ↳ Lanças de Arremesso | FOR | média | ativa | — | Lanças 40% | Azagaias e lanças leves com penetração elevada |

## Corpo, Mobilidade & Resistências

| Id | Skill | Atributo | Dificuldade | Uso | Regra | Aproveita | Papel |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 40 | **Atletismo** | FOR | fácil | passiva | — |  | Base física de deslocamento, fôlego e impulsão |
| 41 | ↳ Corrida de Fundo | FOR | fácil | passiva | — | Atletismo 50% | Sustentação de corrida e fuga prolongada |
| 51 | ↳ Marcha Forçada | FOR | média | passiva | — | Corrida de Fundo 45% | Sustenta passo acelerado com carga em longas distâncias |
| 42 | **Escalada** | DES | média | passiva | — | Atletismo 35% | Subida e travessia de encostas, ruínas e muralhas |
| 43 | **Salto & Acrobacia** | DES | difícil | ativa | — | Atletismo 35% | Salto sobre vãos e obstáculos respeitando Z (Leap) |
| 44 | ↳ Queda Segura | DES | média | passiva | — | Salto & Acrobacia 45% | Rolamento e redução de dano por quedas |
| 47 | ↳ Equilíbrio | DES | média | passiva | — | Esquiva & Jogo de Pernas 35% | Estabilidade em pontes estreitas, gelo e terreno instável |
| 45 | **Natação** | FOR | fácil | passiva | — |  | Deslocamento em rios, canais de Rafdonia e costa |
| 46 | ↳ Mergulho & Apneia | FOR | média | passiva | — | Natação 50% | Fôlego submerso e busca em águas profundas |
| 48 | **Força de Carga** | FOR | média | passiva | — | Atletismo 40% | Capacidade de peso e arrastar corpos/caídos (Lifting) |
| 49 | **Escapismo** | DES | difícil | ativa | — | Luta Livre & Agarrão 30% | Soltar-se de Grapple, redes, cordas e amarras |
| 52 | **Acampamento Profundo** | INT | fácil | ativa | — |  | Monta zonas seguras de logout exigidas nos andares 4+ (Camp) |
| 53 | **Tolerância à Dor & Firmeza** | VON | difícil | passiva | — |  | Treinada por dano sofrido; segura consciência antes de Downed |
| 50 | ↳ Vigília & Resistência ao Sono | VON | média | passiva | — |  | Mantém atenção e desempenho em guardas e expedições longas |
| 56 | ↳ Resistência ao Calor | FOR | média | passiva | — |  | Reduz desgaste por fogo, forjas e áreas vulcânicas |
| 57 | ↳ Resistência ao Frio | FOR | média | passiva | — |  | Mitiga lentidão e dano em cavernas e zonas glaciais |
| 58 | ↳ Resistência à Paralisia | VON | difícil | passiva | — |  | Encurta travamentos físicos e efeitos petrificantes |
| 59 | ↳ Controle de Sangramento | FOR | média | passiva | — |  | Reduz perda contínua de vida em ferimentos abertos |
| 60 | ↳ Resistência a Impacto | FOR | difícil | passiva | — | Força de Carga 35% | Reduz atordoamento e deslocamento por choque/empurrão |
| 54 | **Resistência a Venenos** | FOR | média | passiva | — |  | Treinada por exposição; reduz gravidade e duração de toxinas |
| 55 | **Resistência ao Miasma** | VON | difícil | passiva | — |  | Treinada no WitchMiasma e Bipron; desacelera corrosão |
| 61 | ↳ Condicionamento em Profundidade | VON | difícil | passiva | — | Acampamento Profundo 40% | Adaptação física e mental aos andares profundos do Labirinto |
| 253 | **Tolerância ao Álcool & Bebida** | FOR | fácil | passiva | — | Resistência a Venenos 35% | Resistência a embriaguez e ressaca, bônus sociais em taverna e gestão de vício (KCDII) |

## Sentidos, Furtividade & Submundo

| Id | Skill | Atributo | Dificuldade | Uso | Regra | Aproveita | Papel |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 62 | **Furtividade nas Sombras** | DES | média | ativa | Sim |  | Ocultação visual aproveitando luz local e cobertura |
| 63 | ↳ Passo Silencioso | DES | média | passiva | — | Furtividade nas Sombras 45% | Reduz NoiseImpulse emitido ao andar ou correr agachado |
| 64 | **Seguir & Espreitar** | INT | média | ativa | — | Furtividade nas Sombras 35% | Acompanhar alvos na cidade ou no andar sem ser notado (Shadowing) |
| 65 | **Observação Visual** | INT | média | ativa | — |  | Amplia alcance de R\_sharp e percepção de alvos ocultos |
| 66 | ↳ Busca & Revista | INT | média | ativa | — | Observação Visual 45% | Localiza fundos falsos, itens escondidos e portas secretas |
| 82 | ↳ Reconhecimento de Saqueadores | INT | média | passiva | — | Manha & Submundo — Rafdonia 40% | Detecta emboscadas e padrões de PKs / retardatários vermelhos |
| 67 | **Escuta & Rastreio Acústico** | INT | média | passiva | — |  | Interpreta NoiseImpulse atrás de paredes e túneis |
| 68 | **Rastreamento em Selva & Caverna** | INT | média | ativa | — |  | Lê pegadas, sangue e TerrainMark fora da cidade |
| 69 | ↳ Rastreamento Urbano | INT | média | ativa | — | Rastreamento em Selva & Caverna 40% | Segue rastros, testemunhas e rotas pelos canais e becos |
| 70 | **Detecção & Desarme de Armadilhas** | INT | média | ativa | — | Observação Visual 30% | Identifica e neutraliza gatilhos mecânicos e mágicos |
| 71 | ↳ Construção de Armadilhas | INT | difícil | ofício | — | Detecção & Desarme de Armadilhas 45% | Monta laços, dardos e armadilhas com materiais do Pillar B1 |
| 72 | **Arrombamento de Fechaduras** | DES | média | ativa | — |  | Abre portas e fechaduras simples sem chave |
| 73 | ↳ Arrombamento de Cofres | DES | difícil | ativa | — | Arrombamento de Fechaduras 50% | Lida com cofres reforçados e trancas complexas (iron\_lockbox) |
| 74 | **Furto & Punga** | DES | difícil | ativa | — |  | Subtrações discretas sujeitas à lei e testemunhas de Rafdonia |
| 75 | ↳ Prestidigitação | DES | difícil | ativa | — | Furto & Punga 45% | Troca rápida de objetos, dados, chaves e documentos na mão |
| 76 | **Disfarce** | INT | média | ativa | — |  | Oculta identidade, aparência e fama contra autoridades |
| 77 | ↳ Atuação & Mimetismo | INT | média | social | — | Disfarce 40% | Sustenta personagens, vozes e posturas sociais convincentes |
| 78 | **Contrabando** | INT | média | ativa | — |  | Esconde cargas, essências e bens de inspeções e impostos |
| 83 | ↳ Avaliação de Mercado Negro | INT | média | social | — | Contrabando 45% | Precifica bens roubados, essências ilegais e relíquias proibidas |
| 79 | **Manha & Submundo — Rafdonia** | INT | média | social | — |  | Contatos, becos, receptadores e boatos criminais dos 13 distritos |
| 80 | ↳ Submundo de Bipron (Exílio) | INT | difícil | social | — | Manha & Submundo — Rafdonia 50% | Sobrevivência social e comércio ilícito na zona de exílio |
| 81 | ↳ Jogos de Azar & Apostas | INT | fácil | social | — |  | Leitura de probabilidades e blefes em tavernas e covis |

## Essências & Devir-Monstro

| Id | Skill | Atributo | Dificuldade | Uso | Regra | Aproveita | Papel |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 84 | **Doma de Essência** | VON | difícil | passiva | — |  | Acelera taming\_progress das essências absorvidas |
| 93 | ↳ Domínio de Ativas | VON | difícil | passiva | — | Canalização de Alma 35% | Reduz recarga e interrupção de ativas de essência |
| 85 | **Composição & Sinergia de Build** | INT | muito difícil | passiva | — |  | Eficiência ao combinar passivas e ativas de graus distintos |
| 92 | ↳ Sinergia Passiva | VON | difícil | passiva | — | Doma de Essência 35% | Amplifica efeitos passivos de essências alinhadas |
| 95 | ↳ Ressonância Branca | VON | difícil | passiva | — |  | Afinidade com essências EssenceColor::White |
| 96 | ↳ Ressonância Amarela | VON | difícil | passiva | — |  | Afinidade com essências EssenceColor::Yellow |
| 97 | ↳ Ressonância Vermelha | VON | difícil | passiva | — |  | Afinidade com essências EssenceColor::Red |
| 98 | ↳ Ressonância Verde | VON | difícil | passiva | — |  | Afinidade com essências EssenceColor::Green |
| 99 | ↳ Ressonância Preta | VON | difícil | passiva | — |  | Afinidade com essências EssenceColor::Black |
| 100 | ↳ Ressonância Azul | VON | difícil | passiva | — |  | Afinidade com essências EssenceColor::Blue |
| 86 | **Canalização de Alma** | VON | média | passiva | — |  | Reserva, estabilidade e regeneração de soul\_power |
| 87 | **Controle de Deriva** | VON | difícil | passiva | — | Canalização de Alma 35% | Reduz chance de deriva ao conjurar habilidades de essência |
| 88 | ↳ Controle de Sobrecarga | VON | muito difícil | passiva | — | Controle de Deriva 50% | Suporta essências de grau elevado sem colapso espiritual |
| 89 | **Domínio de Guardião (Arco-Íris)** | VON | muito difícil | ativa | — | Composição & Sinergia de Build 35% | Uso coordenado das 4 ativas de essências is\_guardian |
| 90 | **Avaliação de Essências** | INT | média | ativa | — |  | Identifica grau, cor, custo de alma e risco de um drop |
| 91 | ↳ Rito de Extração & Purificação | INT | muito difícil | ritual | — | Avaliação de Essências 40% | Prepara, limpa e reduz desgaste em remoções rituais |
| 101 | ↳ Ressonância de Espécie | VON | difícil | passiva | — | Avaliação de Essências 35% | Potencializa FirstKill, SpeciesKills e curva de drop |
| 94 | **Vontade & Resistência Mental** | VON | difícil | passiva | — |  | Treinada por pressão mental; mitiga medo, charme e corrupção |

## Tradições Mágicas, Fé & Mundo Espelho

| Id | Skill | Atributo | Dificuldade | Uso | Regra | Aproveita | Papel |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 102 | **Taumatologia da Torre** | INT | muito difícil | passiva | — |  | Teoria arcana, grimórios e análise de feitiços (Thaumatology) |
| 111 | ↳ Escola de Sangue & Ossos | VON | muito difícil | ativa | — |  | Magia proibida de vitalidade e restos mortais |
| 113 | ↳ Meditação & Fluxo Arcano | VON | média | ativa | Sim |  | Acelera recuperação de mana e foco fora de combate |
| 103 | **Escola do Fogo** | INT | difícil | ativa | — |  | Combustão e feitiços térmicos acoplados ao Pilar B1 |
| 104 | **Escola do Relâmpago** | INT | difícil | ativa | — |  | Descargas elétricas amplificadas por água e metal (Pilar B1) |
| 105 | **Escola do Gelo** | INT | difícil | ativa | — |  | Congelamento, lentidão e superfícies escorregadias |
| 106 | **Escola da Terra** | INT | difícil | ativa | — |  | Barreiras minerais, tremor e controle estrutural |
| 107 | **Escola de Abjuração & Proteção** | INT | difícil | ativa | — |  | Escudos arcanos, resistências temporárias e proteção |
| 108 | ↳ Escola de Selos & Barreiras | INT | difícil | ritual | — | Escola de Abjuração & Proteção 45% | Trancas mágicas em portas, cofres e passagens |
| 112 | ↳ Contramagia & Dissipação | INT | difícil | ativa | — | Escola de Abjuração & Proteção 40% | Interrompe conjurações e quebra encantamentos ativos |
| 109 | **Escola de Espaço & Portais** | INT | muito difícil | ativa | — | Taumatologia da Torre 35% | Deslocamento espacial curto e leitura de distorções |
| 110 | **Escola de Invocação** | INT | muito difícil | ativa | — | Taumatologia da Torre 35% | Chamamento e sustentação de construtos ou familiares |
| 114 | **Magia de Espírito — Fogo** | VON | difícil | ativa | — |  | Pactos élficos com espíritos da chama |
| 115 | ↳ Magia de Espírito — Água | VON | difícil | ativa | — |  | Pactos élficos com espíritos das marés, cura e névoa |
| 116 | ↳ Magia de Espírito — Vento | VON | difícil | ativa | — |  | Pactos élficos com rajadas, deslocamento e sons |
| 117 | ↳ Magia de Espírito — Terra | VON | difícil | ativa | — |  | Pactos élficos com raízes, pedra e firmeza |
| 118 | **Ilusão Sensorial — Fadas** | INT | difícil | ativa | — |  | Engano visual/sonoro e camuflagem feérica |
| 119 | ↳ Encantamento & Aura — Fadas | INT | difícil | ativa | — | Ilusão Sensorial — Fadas 45% | Auras sutis, luzes guias e distração sensorial |
| 120 | **Fé & Bênçãos do Templo** | VON | média | ritual | — |  | Orações, bênçãos e apoio espiritual de Rafdonia |
| 121 | ↳ Purificação & Exorcismo | VON | difícil | ritual | — | Fé & Bênçãos do Templo 45% | Remove maldições, corrupção e entidades hostis |
| 122 | ↳ Ritos de Desmaio & Alma | VON | difícil | ritual | — | Fé & Bênçãos do Templo 40% | Ritos do Templo ligados a cargas de desmaio e permadeath |
| 123 | **Inscrição Rúnica — Armas & Armaduras** | INT | muito difícil | ofício | — |  | Gravação de runas anãs/da Torre em equipamento |
| 124 | ↳ Inscrição Rúnica — Mecanismos & Portas | INT | muito difícil | ofício | — | Inscrição Rúnica — Armas & Armaduras 50% | Runas de gatilho, fechamento e proteção arquitetônica |
| 125 | **Ancoragem no Mundo Espelho** | VON | difícil | passiva | — |  | Estabilidade e afinidade com MirrorSpirit (Pilar B4) |
| 126 | ↳ Ressonância de Fase | INT | difícil | ativa | — | Ancoragem no Mundo Espelho 45% | Detecta e interage com manifestações Latent/Resonant/Manifest |
| 127 | ↳ Travessia & Rasgo de Véu | INT | muito difícil | ritual | — | Ressonância de Fase 45% | Operações rituais entre plano material e faceta espelho |

## Labirinto, Sobrevivência & Bestiário

| Id | Skill | Atributo | Dificuldade | Uso | Regra | Aproveita | Papel |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 128 | **Sobrevivência em Floresta** | INT | média | passiva | — |  | Abrigo, água e perigos no anel silvestre de Rafdonia |
| 130 | ↳ Sobrevivência no Miasma | INT | difícil | passiva | — | Resistência ao Miasma 35% | Orientação e contenção de danos na faixa cinza e Bipron |
| 131 | ↳ Sobrevivência Costeira & Marítima | INT | média | passiva | — | Natação 30% | Marés, tempestades e recursos de praia e ilha |
| 129 | **Sobrevivência em Cavernas** | INT | média | passiva | — | Sobrevivência em Floresta 35% | Ar, escuridão, desmoronamento e economia de tochas |
| 132 | ↳ Sobrevivência em Ruínas | INT | média | passiva | — |  | Estruturas instáveis, poeira tóxica e armadilhas antigas |
| 133 | ↳ Sobrevivência em Andares Profundos | INT | difícil | passiva | — | Sobrevivência em Cavernas 45% | Sustentação em expedições longas nos andares 4+ |
| 134 | **Conhecimento do Labirinto** | INT | difícil | ativa | — |  | Reconhece padrões de andar, ninhos e regras de expulsão |
| 135 | ↳ Leitura de Portais & Fendas | INT | difícil | ativa | — | Conhecimento do Labirinto 45% | Avalia janelas Azul/Vermelho, descidas e fendas abertas |
| 136 | **Cartografia de Superfície** | INT | média | ativa | — |  | Mapeamento de distritos, canais e ilhas de Rafdonia |
| 137 | ↳ Cartografia Subterrânea | INT | difícil | ativa | — | Cartografia de Superfície 45% | Registra andares, portal\_slots e túneis variáveis (RFC-0040) |
| 138 | **Navegação Terrestre** | INT | média | passiva | — |  | Orientação por estrelas, relevo e marcos sem mapa |
| 139 | ↳ Navegação Marítima | INT | difícil | passiva | — | Navegação Terrestre 45% | Correntes, nevoeiro e rotas em torno do atol |
| 140 | **Condução de Barcos a Remo** | DES | fácil | ativa | — |  | Botes e barcaças nos canais e rios internos |
| 141 | ↳ Condução de Barcos a Vela | DES | média | ativa | — | Condução de Barcos a Remo 45% | Navegação costeira e embarcações médias/pesadas |
| 142 | **Pesca de Rio & Canal** | INT | fácil | ativa | — |  | Pesca artesanal nos rios e canais de Rafdonia |
| 143 | ↳ Pesca Marítima & Subterrânea | INT | média | ativa | — | Pesca de Rio & Canal 45% | Espécies raras da costa e de lagos do Labirinto |
| 144 | **Naturalista** | INT | média | ativa | — |  | Identifica flora, fauna, água potável e ciclos naturais |
| 145 | ↳ Coleta Botânica | INT | média | ativa | — | Naturalista 45% | Colheita de ervas medicinais e reagentes do anel silvestre |
| 146 | ↳ Micologia (Fungos & Esporos) | INT | difícil | ativa | — | Coleta Botânica 40% | Coleta e manejo seguro de fungos subterrâneos e do miasma |
| 147 | **Esfolamento & Extração de Partes** | DES | fácil | ativa | — |  | Extrai peles, presas, chifres e órgãos intactos de corpos |
| 148 | ↳ Bestiário: Humanoides | INT | média | passiva | — |  | Fraquezas e hábitos de goblins, gnomos, orcs e clãs hostis |
| 149 | ↳ Bestiário: Feras | INT | média | passiva | Sim |  | Comportamento de predadores, lobos-lâmina e bestas selvagens |
| 150 | ↳ Bestiário: Mortos-Vivos | INT | média | passiva | — |  | Táticas contra ghouls, esqueletos, zumbis e espectros |
| 151 | ↳ Bestiário: Insetoides & Peçonhentos | INT | média | passiva | — |  | Anatomia e toxinas de aranhas, serpentes e enxames |
| 152 | ↳ Bestiário: Constructos & Golens | INT | difícil | passiva | — |  | Pontos frágeis e núcleos de golens e guardas de pedra |
| 153 | ↳ Bestiário: Demônios & Guardiões | INT | muito difícil | passiva | — | Conhecimento do Labirinto 35% | Padrões de Deathfiends, Castellan e chefes de fenda |
| 255 | **Agricultura, Cultivo & Estufa** | INT | média | ofício | — | Naturalista 45%, Coleta Botânica 40% | Plantio, fungicultura e cultivo em canteiros ou estufas de base (Abiotic Factor) |

## Coleta, Metalurgia & Engenharia

| Id | Skill | Atributo | Dificuldade | Uso | Regra | Aproveita | Papel |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 154 | **Mineração Comum** | FOR | fácil | ativa | Sim |  | Extração de pedra, ferro e minerais básicos |
| 155 | ↳ Mineração de Patamares | FOR | difícil | ativa | — | Mineração Comum 50% | Extração de veios Lythinium/Iridium (RFC-0044) |
| 156 | ↳ Prospecção Geológica | INT | média | ativa | — | Mineração Comum 35% | Detecta veios ocultos e pureza de rocha subterrânea |
| 158 | ↳ Pedreiro & Alvenaria | FOR | média | ofício | — |  | Construção e reparo de muros, pontes e fundações |
| 157 | **Corte de Madeira** | FOR | fácil | ativa | Sim |  | Extração de lenha e tábuas no anel silvestre |
| 159 | **Fundição de Aço** | INT | fácil | ofício | Sim |  | Lingotes de Aço preservando MaterialProps |
| 160 | ↳ Fundição de Lythinium | INT | média | ofício | — | Fundição de Aço 50% | Lingotes de Lythinium em forja controlada |
| 161 | ↳ Fundição de Irídio | INT | difícil | ofício | — | Fundição de Lythinium 45% | Lingotes de Irídio sob alta temperatura |
| 162 | ↳ Fundição de Mithril | INT | muito difícil | ofício | — | Fundição de Irídio 45% | Lingotes de Mithril sem perda de pureza |
| 176 | ↳ Vidraçaria | DES | média | ofício | — |  | Frascos alquímicos, lentes, lanternas e recipientes |
| 163 | **Forja de Lâminas** | DES | média | ofício | Sim |  | Espadas, adagas, machados e pontas de lança |
| 164 | ↳ Forja de Armas de Impacto | FOR | média | ofício | — | Forja de Lâminas 45% | Maças, martelos e cabeças pesadas balanceadas |
| 167 | ↳ Têmpera & Afiação | INT | difícil | ofício | — | Forja de Lâminas 40% | Ajusta dureza, fragilidade e integridade máxima do metal |
| 165 | **Armeiro — Placas** | INT | difícil | ofício | — |  | Peitorais, elmos e placas articuladas |
| 166 | ↳ Armeiro — Malhas & Escudos | INT | média | ofício | — | Armeiro — Placas 45% | Cotas de malha, escudos e reforços metálicos |
| 168 | ↳ Reparo de Campo | DES | média | ofício | — | Forja de Lâminas 35% | Manutenção rápida de equipamento durante expedições |
| 169 | **Carpintaria** | DES | fácil | ofício | Sim |  | Mobiliário, escudos leves, caixas e escoras |
| 170 | ↳ Construção Naval | INT | difícil | ofício | — | Carpintaria 45% | Botes, barcaças e velas para canais e costa |
| 171 | ↳ Fabricação de Arcos & Flechas | DES | média | ofício | — | Carpintaria 40% | Arcos, bestas, flechas e virotes (Bowyer/Fletcher) |
| 177 | ↳ Cerâmica & Olaria | DES | fácil | ofício | — |  | Ânforas, cadinhos, potes de óleo e tijolos |
| 172 | **Engenharia Mecânica** | INT | difícil | ofício | — |  | Alavancas, portões, guinchos e mecanismos de sala |
| 173 | ↳ Engenharia de Cerco & Demolição | INT | difícil | ofício | — | Engenharia Mecânica 45% | Abertura controlada de passagens destrutíveis (BIM-lite) |
| 254 | ↳ Fortificação de Campo & Barricadas | INT | média | ofício | — | Carpintaria 50%, Engenharia Mecânica 40% | Construção rápida de barricadas, bloqueios de corredor e defesas de acampamento no Labirinto (Abiotic Factor) |
| 174 | **Serralheria & Fechaduras** | DES | média | ofício | — |  | Chaves, dobradiças e trancas mecânicas |
| 175 | ↳ Cofres & Blindagem | INT | difícil | ofício | — | Serralheria & Fechaduras 50% | Reforço físico e proteção de iron\_lockbox |
| 178 | **Lapidação de Pedras Mágicas** | DES | difícil | ofício | — |  | Corte e conversão de MagicStone de alto grau |
| 179 | ↳ Joalheria & Engaste de Artefatos | DES | muito difícil | ofício | — | Lapidação de Pedras Mágicas 50% | Combina partes raras, metais e pedras em artefatos únicos |
| 256 | **Desmontagem & Sucata (Salvage)** | INT | fácil | ofício | — | Engenharia Mecânica 45%, Reparo de Campo 40% | Desmontar armas, armaduras, fechaduras e constructos para recuperar ligas e peças (Abiotic Factor) |
| 257 | ↳ Gambiarra & Engenharia Improvisada | INT | difícil | ofício | — | Desmontagem & Sucata (Salvage) 50%, Engenharia Mecânica 45% | Montagem rápida de gatilhos, ferramentas e dispositivos improvisados com sucata (DCC / Abiotic Factor) |

## Alquimia, Química Material & Medicina

| Id | Skill | Atributo | Dificuldade | Uso | Regra | Aproveita | Papel |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 180 | **Alquimia de Água Mágica** | INT | muito difícil | ofício | Sim |  | Elixires, Água Mágica e restauração de vida/alma |
| 181 | ↳ Antídotos de Venenos | INT | difícil | ofício | — | Alquimia de Água Mágica 45% | Neutralizantes específicos contra peçonhas |
| 182 | ↳ Antídotos de Miasma | INT | difícil | ofício | — | Alquimia de Água Mágica 45% | Fórmulas de MiasmaProtection contra a faixa cinza |
| 199 | ↳ Farmacologia & Herbalismo | INT | difícil | ofício | — | Coleta Botânica 35% | Cataplasmas, tinturas e compostos medicinais |
| 183 | **Toxicologia & Venenos** | INT | difícil | ofício | — |  | Extração, dosagem e aplicação segura em armas (Poisons) |
| 184 | **Química Material — Óleos & Incendiários** | INT | difícil | ofício | — |  | Misturas inflamáveis para reações térmicas (Pilar B1) |
| 185 | ↳ Sais & Condutores Elétricos | INT | difícil | ofício | — | Química Material — Óleos & Incendiários 45% | Reagentes que amplificam condutividade elétrica |
| 186 | ↳ Ácidos & Corrosivos | INT | difícil | ofício | — | Química Material — Óleos & Incendiários 40% | Degradam fechaduras, armaduras e barreiras materiais |
| 187 | ↳ Fumaças & Gases | INT | difícil | ofício | — | Química Material — Óleos & Incendiários 40% | Cortinas visuais, irritantes e neblinas táticas |
| 188 | ↳ Resinas & Selantes | INT | média | ofício | — |  | Impermeabilização contra umidade, óleo e miasma |
| 189 | ↳ Neutralização de Marcas | INT | média | ativa | — |  | Remove ou atenua TerrainMark no solo (RFC-0009) |
| 258 | ↳ Explosivos & Detonadores | INT | muito difícil | ofício | — | Química Material — Óleos & Incendiários 50%, Engenharia de Cerco & Demolição 40% | Cargas, pavios, misturas reativas e detonação controlada sobre Química Material B1 (DCC) |
| 190 | **Culinária** | INT | fácil | ofício | — |  | Refeições quentes e buffs leves em estalagens/acampamento |
| 191 | ↳ Conservação & Salga | INT | fácil | ofício | — | Culinária 50% | Rações duráveis para longas incursões |
| 192 | ↳ Cervejaria & Fermentação | INT | média | ofício | — | Culinária 40% | Bebidas típicas de Rafdonia, moral e comércio de taverna |
| 193 | **Curtume** | DES | fácil | ofício | — |  | Couros curtidos e tratados contra umidade e miasma |
| 194 | **Costura & Alfaiataria** | DES | fácil | ofício | — |  | Roupas, mantos, bolsas e bandagens |
| 195 | ↳ Tecelagem Reforçada | DES | média | ofício | — | Costura & Alfaiataria 45% | Tecidos tratados contra fogo, frio e cortes leves |
| 196 | **Primeiros Socorros** | INT | fácil | ativa | Sim |  | Bandagens, estancamento e resgate de aliados Downed |
| 197 | ↳ Diagnóstico Médico | INT | difícil | ativa | Sim | Primeiros Socorros 40% | Identifica venenos, maldições e gravidade real de ferimentos |
| 200 | ↳ Tratamento de Queimaduras & Choque | INT | média | ativa | — | Primeiros Socorros 45% | Recuperação de danos térmicos e elétricos |
| 201 | ↳ Estabilização de Caídos | INT | média | ativa | — | Primeiros Socorros 50% | Segura aliados em Downed sob pressão de combate |
| 198 | **Cirurgia** | INT | muito difícil | ativa | — | Primeiros Socorros 30% | Tratamento de ferimentos críticos e extração corporal (Surgery) |

## Fauna, Montarias & Logística

| Id | Skill | Atributo | Dificuldade | Uso | Regra | Aproveita | Papel |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 202 | **Doma de Montarias** | INT | média | ativa | Sim |  | Doma cavalos, lhamas e ostards do anel silvestre |
| 203 | ↳ Doma de Feras de Combate | VON | difícil | ativa | — | Doma de Montarias 40% | Doma predadores mais agressivos e raros |
| 204 | ↳ Adestramento de Guarda | INT | média | passiva | — | Doma de Montarias 40% | Obediência defensiva e alcance de resposta de pets |
| 205 | ↳ Adestramento de Caça & Rastreio | INT | média | passiva | — | Doma de Montarias 40% | Pets que localizam rastros e atacam em matilha |
| 212 | ↳ Falcoaria & Aves Mensageiras | INT | difícil | ativa | — |  | Envio físico de mensagens e reconhecimento aéreo leve |
| 206 | **Equitação — Cavalos** | DES | média | passiva | — |  | Velocidade, curva e resistência com cavalos |
| 207 | ↳ Equitação — Lhamas & Ostards | DES | média | passiva | — | Equitação — Cavalos 50% | Condução estável em terreno rochoso ou arenoso |
| 210 | ↳ Ferrador & Arreios | DES | fácil | ofício | — |  | Ferraduras, selas e alforjes que aumentam conforto e carga |
| 208 | **Logística de Bestas de Carga** | INT | fácil | passiva | — |  | Aproveitamento de peso e organização em packs.rs |
| 209 | ↳ Gestão de Caravanas | INT | média | social | — | Logística de Bestas de Carga 45% | Escolta, rotas e transporte coletivo entre distritos |
| 211 | **Veterinária** | INT | difícil | ativa | Sim | Primeiros Socorros 35% | Cura e estabilização de montarias e animais feridos |
| 213 | **Trato & Pactos com Homens-Fera** | INT | média | social | — |  | Língua, costumes e contratos com clãs bestiais |

## Forense, Erudição & Línguas

| Id | Skill | Atributo | Dificuldade | Uso | Regra | Aproveita | Papel |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 214 | **Leitura de Pedra-Fragmento** | INT | difícil | ativa | — |  | Amplia janela e clareza forense sobre o op-log (FragmentStone) |
| 215 | **Investigação de Cena** | INT | difícil | ativa | — |  | Reconstrução de combates, roubos e crimes (Forensics) |
| 216 | ↳ Autópsia & Patologia | INT | difícil | ativa | — | Cirurgia 35% | Identifica causa exata de morte, veneno ou arma em cadáveres |
| 221 | ↳ Perícia & Autenticação | INT | difícil | ativa | — | Caligrafia 30% | Detecta rasuras, selos falsos e tintas adulteradas |
| 217 | **Caligrafia** | DES | média | ofício | — |  | Redação clara de livros, contratos e escrituras |
| 218 | ↳ Selos de Autoridade | DES | difícil | ofício | — | Caligrafia 45% | Cunhagem e aplicação de AuthoritySeal físicos (Pilar B2) |
| 223 | ↳ Encadernação & Livros | DES | fácil | ofício | — |  | Produção física de tomos, mapas e códices duráveis |
| 219 | **Falsificação de Documentos** | INT | difícil | ofício | — | Caligrafia 35% | Adulteração clandestina de ClaimRecord (contra-jogo forense) |
| 220 | ↳ Falsificação de Selos | DES | muito difícil | ofício | — | Falsificação de Documentos 45% | Réplicas ilícitas de selos de guilda ou da Coroa |
| 222 | **Criptografia & Cifras** | INT | difícil | ativa | — |  | Redação e quebra de mensagens cifradas entre coletivos |
| 224 | **Crônica & Arquivística** | INT | média | social | — |  | Organização de registros, Feitos e memória do Chronicler |
| 225 | ↳ História de Rafdonia | INT | média | social | — |  | Eventos, tratados e crises passadas dos 13 distritos |
| 226 | ↳ Heráldica & Linhagens | INT | média | social | — |  | Brasões, casas nobres, clãs e bandeiras de coletivos |
| 227 | ↳ Arqueologia de Ruínas | INT | difícil | ativa | — |  | Interpretação de relíquias, inscrições e monumentos antigos |
| 228 | ↳ Teologia & Cultos | INT | média | social | — |  | Doutrinas do Templo, seitas de Bipron e cultos do Labirinto |
| 229 | **Línguas & Dialetos** | INT | difícil | social | — |  | Leitura e fala de élfico, anão, bestial e runas antigas |
| 259 | **Leitura & Estudo (Erudição)** | INT | média | passiva | — | História de Rafdonia 35% | Compreensão rápida de tomos, pesquisa e bônus de aprendizado por estudo (KCDII) |

## Política, Direito, Economia & Artes

| Id | Skill | Atributo | Dificuldade | Uso | Regra | Aproveita | Papel |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 230 | **Diplomacia** | INT | difícil | social | — |  | Tratados, tréguas e negociação formal entre coletivos |
| 233 | ↳ Oratória & Persuasão | VON | média | social | — | Diplomacia 40% | Discursos públicos, mobilização e reputação em praça |
| 231 | **Etiqueta & Nobreza** | INT | fácil | social | — |  | Protocolo dos distritos, guildas e tribunais de Rafdonia |
| 232 | **Lábia** | INT | média | social | — |  | Blefe rápido para enganar guardas e rivais (Fast-Talk) |
| 234 | **Intimidação** | VON | média | social | — |  | Pressão psicológica e física (escala com BodyScale) |
| 235 | **Detectar Mentiras** | INT | difícil | social | — |  | Percebe contradições e intenções falsas em negociações |
| 236 | ↳ Linguagem Corporal | INT | difícil | social | — | Detectar Mentiras 45% | Lê tensão, hesitação e preparação hostil em silêncio |
| 237 | ↳ Interrogatório | INT | média | social | — | Intimidação 35% | Extrai informações úteis de prisioneiros e alvos Downed |
| 238 | **Espionagem & Boatos** | INT | média | social | — |  | Planta, filtra e rastreia rumores sociais (RFC-0038) |
| 239 | **Comércio & Barganha** | INT | média | social | — |  | Taxas em vendedores, negociação direta e Casa de Câmbio |
| 240 | ↳ Avaliação de Pedras & Metais | INT | média | ativa | — | Comércio & Barganha 40% | Estima pureza e valor de MagicStone e lingotes de patamar |
| 241 | ↳ Avaliação de Armas & Artefatos | INT | média | ativa | — | Comércio & Barganha 40% | Estima dano, integridade e origem de equipamento e relíquias |
| 242 | ↳ Leilão & Partilha de Saque | INT | média | social | — |  | Divisão justa e lances em grupos após expedições |
| 243 | ↳ Contabilidade | INT | média | social | — |  | Livro-razão, lucros e controle de dívidas (Owes) |
| 244 | ↳ Tributação & Câmbio | INT | difícil | social | — | Contabilidade 45% | Gestão de impostos anuais (taxes.rs) e conversão de pedras |
| 245 | **Direito Criminal** | INT | difícil | social | — |  | Acusações, provas físicas e penas sob a lei de Rafdonia |
| 246 | ↳ Direito Contratual & Comercial | INT | difícil | social | — | Direito Criminal 45% | Validade de escrituras, pactos e arbitragem de disputas |
| 248 | **Liderança de Expedição** | VON | média | social | — |  | Moral, foco e coordenação de party no Labirinto |
| 247 | ↳ Administração de Coletivo & Guilda | INT | difícil | social | — | Contabilidade 35% | Gestão de cargos, cofres, regras e membros de Collective |
| 249 | **Música & Artes de Taverna** | DES | fácil | social | — |  | Instrumentos, canto e convívio nas estalagens de Rafdonia |
| 261 | ↳ Presença, Teatralidade & Fama Pública | VON | média | social | — | Música & Artes de Taverna 50%, Oratória & Persuasão 45% | Espetáculo em taverna/arena, gestão de fama na Guilda e amplificação de boatos (DCC / RFC-0038) |
| 260 | **Cuidado, Aparência & Manutenção de Vestes** | VON | fácil | passiva | — | Costura & Alfaiataria 45%, Etiqueta & Nobreza 40% | Higiene, limpeza de sangue/lama, conservação de trajes e impacto social nos NPCs (KCDII) |
