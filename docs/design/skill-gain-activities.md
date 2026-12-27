# Atividades de Ganho de Perícia (Especificação Isolável para Testes)

> **Status:** Proposta de design (PR)
> **Referências:** [`docs/rfcs/0046-original-skills-catalog.md`](../rfcs/0046-original-skills-catalog.md), [`docs/rfcs/0015-skills.md`](../rfcs/0015-skills.md), [`docs/design/catalogs/skills.md`](catalogs/skills.md)
> **Cobertura:** 262 perícias (`0..=261` — 109 troncos + 153 especialidades) distribuídas nos 12 motores sistêmicos.

## Objetivo e critérios de isolamento

Este documento propõe **3 atividades específicas e isoláveis** para cada uma das 262 perícias do catálogo da RFC-0046, pensadas para disparar tentativas de ganho (`GainSkill`) e permitir validação determinística em testes automatizados (unitários ou de integração no loop de 20 Hz).

Cada atividade foi estruturada segundo três critérios:

1. **Gatilho único e observável:** vincula-se a um comando, verbo físico, interação de ofício, evento de combate/ambiente ou teste resistido bem definido.
2. **Cenário mínimo reproduzível:** pode ser isolada em um mundo sintético pequeno (ator + alvo/objeto/tile) sem depender da simulação inteira de Rafdonia ou do Labirinto.
3. **Compatibilidade com a curva de ganho:** pressupõe desafio compatível com o nível atual da perícia (respeitando dificuldade `fácil`/`média`/`difícil`/`muito difícil`, locks `Up`/`Down`/`Locked` e reaprendizado abaixo de `peak_base`).

## Índice dos 12 domínios

| # | Domínio | Motor | Perícias |
|---:|---|---|---:|
| 1 | Combate Corpo a Corpo & Técnicas | `combat` | 30 |
| 2 | Combate à Distância & Cerco | `combat_ranged` | 13 |
| 3 | Corpo, Mobilidade & Resistências | `body_movement_resists` | 23 |
| 4 | Sentidos, Furtividade & Submundo | `senses_stealth` | 22 |
| 5 | Essências & Devir-Monstro | `essences` | 18 |
| 6 | Tradições Mágicas, Fé & Mundo Espelho | `magic_mirror` | 26 |
| 7 | Labirinto, Sobrevivência & Bestiário | `labyrinth_survival` | 27 |
| 8 | Coleta, Metalurgia & Engenharia | `gathering_crafting` | 29 |
| 9 | Alquimia, Química Material & Medicina | `chemistry_medicine` | 23 |
| 10 | Fauna, Montarias & Logística | `fauna_logistics` | 12 |
| 11 | Forense, Erudição & Línguas | `forensics_lore` | 17 |
| 12 | Política, Direito, Economia & Artes | `social_politics` | 22 |

## 1. Combate Corpo a Corpo & Técnicas (`combat`)

- **`0` — Espadas 1M** *(DES · média · passiva)*
  1. Desferir golpe corpo a corpo com espada de uma mão equipada contra alvo válido (dummy ou criatura) no alcance da arma.
  2. Acertar ataque com espada 1M contra oponente com defesa ativa (bloqueio ou esquiva), disparando resolução de acerto.
  3. Executar contra-ataque com espada 1M na janela de resposta após aparar ou esquivar de um golpe.
  - `↳` **`1` — Espadas de Duas Mãos** *(FOR · média · passiva)*
    1. Desferir golpe pesado com espada de duas mãos contra alvo válido no alcance estendido da arma.
    2. Acertar golpe em arco (cleave) com espada 2M atingindo dois alvos adjacentes simultaneamente.
    3. Aplicar dano contundente/cortante de espada 2M contra alvo equipado com armadura média ou pesada.
  - `↳` **`2` — Sabres & Rapieiras** *(DES · média · passiva)*
    1. Desferir estocada rápida com rapieira ou sabre contra alvo válido em alcance curto.
    2. Acertar ataque de estocada em janela de abertura após esquiva lateral ou passo de recuo.
    3. Atingir ponto desprotegido de alvo com armadura leve/média usando arma perfurante de lâmina fina.
  - `↳` **`19` — Golpe Preciso** *(DES · difícil · ativa)*
    1. Acionar habilidade ativa de golpe preciso mirando zona específica (ex.: braço ou articulação) contra alvo em combate.
    2. Acertar golpe preciso em alvo com alta taxa de esquiva ou armadura de placas para contornar redução de dano.
    3. Interromper ação canalizada de um alvo com acerto de golpe preciso bem-sucedido.
  - `↳` **`20` — Combate com Duas Armas** *(DES · difícil · passiva)*
    1. Executar ataque combinado (mão principal + mão secundária) com duas armas compatíveis equipadas contra alvo válido.
    2. Acertar golpe da mão secundária sem perder a cadência dentro do mesmo ciclo de combate.
    3. Desviar golpe com a arma secundária e responder com ataque da mão principal no mesmo engajamento.
- **`3` — Adagas & Lâminas Curtas** *(DES · fácil · passiva)*
  1. Desferir ataque corpo a corpo em alcance mínimo com adaga ou faca contra alvo válido.
  2. Acertar ataque surpresa ou pelas costas com lâmina curta contra alvo desprevenido.
  3. Executar sequência rápida de dois golpes curtos com adaga em combate fechado ou durante agarrão.
- **`4` — Machados 1M** *(FOR · média · passiva)*
  1. Desferir golpe com machado de uma mão contra alvo válido em alcance corpo a corpo.
  2. Aplicar golpe de machado 1M contra alvo empunhando escudo de madeira, testando impacto na guarda.
  3. Causar dano cortante profundo com machado 1M contra alvo sem armadura de placas.
  - `↳` **`5` — Machados Pesados** *(FOR · média · passiva)*
    1. Executar golpe carregado com machado de duas mãos contra alvo válido.
    2. Acertar golpe de machado pesado contra alvo com armadura pesada ou estrutura destrutível (barricada/porta).
    3. Quebrar o equilíbrio ou reduzir a postura de um alvo com golpe pesado de machado.
  - `↳` **`17` — Quebra de Guarda** *(FOR · difícil · ativa)*
    1. Acionar habilidade ativa de quebra de guarda contra alvo em postura defensiva ou bloqueando com escudo.
    2. Aplicar quebra de guarda com sucesso, removendo o estado de bloqueio e abrindo janela de vulnerabilidade no alvo.
    3. Tentar quebra de guarda contra oponente com bloqueio equivalente ou superior (teste resistido de FOR vs. guarda).
- **`6` — Maças** *(FOR · média · passiva)*
  1. Desferir golpe contundente com maça de uma mão contra alvo válido.
  2. Acertar golpe de maça contra alvo vestindo armadura rígida (malha ou placas), verificando penetração por impacto.
  3. Aplicar dano de atordoamento/fadiga de stamina em alvo com golpe direto de maça.
  - `↳` **`7` — Martelos de Guerra** *(FOR · média · passiva)*
    1. Desferir golpe pesado com martelo de guerra contra alvo equipado com armadura de placas.
    2. Causar dano estrutural com martelo de guerra contra construto, escudo rígido ou obstáculo sólido.
    3. Acertar golpe carregado de martelo de guerra provocando recuo ou desequilíbrio no alvo.
- **`8` — Lanças** *(DES · média · passiva)*
  1. Desferir estocada com lança mantendo distância de 2 tiles contra alvo válido.
  2. Acertar estocada de interceptação contra inimigo que entra no alcance da lança.
  3. Manter ataque de lança contra alvo em terreno estreito (corredor de 1 tile) sem sofrer penalidade de espaço.
  - `↳` **`9` — Alabardas & Hastes** *(FOR · difícil · passiva)*
    1. Alternar entre golpe cortante e estocada com arma de haste contra alvo a distância estendida.
    2. Interceptar investida de alvo montado ou em corrida usando arma de haste preparada.
    3. Acertar manobra de enganchamento ou derrubada com alabarda contra alvo adjacente.
  - `↳` **`10` — Cajados de Combate** *(DES · média · passiva)*
    1. Desferir golpe duplo ou varredura com cajado de combate contra alvo válido.
    2. Usar o cajado para manter distância (empurrão/recuo) durante troca corpo a corpo.
    3. Acertar golpe contundente não letal com cajado de combate contra alvo humanoide.
  - `↳` **`11` — Chicotes & Correntes** *(DES · difícil · passiva)*
    1. Desferir golpe a média distância (2–3 tiles) com chicote ou corrente contra alvo válido.
    2. Tentar enroscar perna ou braço de um alvo usando chicote/corrente em combate.
    3. Aplicar estalo de interrupção com chicote contra alvo tentando conjurar ou recarregar.
  - `↳` **`21` — Combate Montado** *(DES · difícil · passiva)*
    1. Acertar golpe corpo a corpo estando montado em criatura em movimento contra alvo no solo.
    2. Executar investida montada com lança ou arma de haste em linha reta contra alvo válido.
    3. Defender-se ou manter acerto durante troca de golpes montado contra outro combatente montado.
- **`12` — Escudo & Bloqueio** *(DES · fácil · passiva)*
  1. Bloquear ataque corpo a corpo inimigo com escudo equipado, absorvendo dano na resolução do golpe.
  2. Bloquear projétil (flecha ou virote) vindo do arco frontal com escudo levantado.
  3. Resistir a golpe pesado sem sofrer quebra de postura ao aparar com escudo.
  - `↳` **`22` — Combate em Formação** *(INT · média · passiva)*
    1. Bloquear ou atacar mantendo adjacência com pelo menos um aliado em linha de escudos (bônus de formação ativo).
    2. Executar troca de linha ou avanço sincronizado com aliado adjacente sob pressão de inimigos.
    3. Cobrir flanco de aliado engajado, absorvendo ou interceptando ataque direcionado ao companheiro.
  - `↳` **`25` — Postura Defensiva** *(DES · média · ativa)*
    1. Ativar postura defensiva e sobreviver a uma sequência de golpes inimigos dentro da duração da postura.
    2. Reduzir dano recebido de ataque crítico ou pesado enquanto mantém postura defensiva ativa.
    3. Manter postura defensiva ao recuar taticamente de múltiplos atacantes sem sofrer ataque de oportunidade.
- **`13` — Aparar com Arma** *(DES · média · passiva)*
  1. Aparar ataque corpo a corpo inimigo usando apenas a arma equipada (sem escudo).
  2. Aparar golpe de arma mais pesada redirecionando o impacto sem sofrer dano pleno.
  3. Executar aparo bem-sucedido seguido de janela de iniciativa contra o atacante.
  - `↳` **`18` — Desarme** *(DES · difícil · ativa)*
    1. Acionar manobra ativa de desarme contra oponente armado em alcance corpo a corpo.
    2. Remover com sucesso a arma da mão principal de um alvo, fazendo-a cair no tile adjacente.
    3. Executar tentativa de desarme após aparo bem-sucedido (janela de vantagem).
- **`14` — Esquiva & Jogo de Pernas** *(DES · média · passiva)*
  1. Esquivar completamente de um ataque corpo a corpo inimigo estando com carga leve ou média.
  2. Executar passo lateral ou recuo que tira o personagem da área de efeito de um golpe telegrafado.
  3. Esquivar de dois ataques consecutivos dentro da mesma janela de combate sem usar escudo.
- **`15` — Briga** *(DES · fácil · passiva)*
  1. Desferir soco ou chute desarmado contra alvo válido (dummy ou oponente).
  2. Acertar sequência de golpes desarmados contra alvo também desarmado ou em combate de taverna.
  3. Aplicar golpe de impacto curto (cotovelada/joelhada) durante engajamento próximo.
  - `↳` **`250` — Armas Improvisadas** *(DES · fácil · passiva)*
    1. Equipar objeto cotidiano (cadeira, garrafa, tocha, pá) e acertar golpe corpo a corpo em alvo válido.
    2. Bloquear ou desviar ataque usando objeto improvisado na mão secundária.
    3. Causar dano ou atordoamento ao quebrar um objeto improvisado frágil sobre um alvo.
- **`16` — Luta Livre & Agarrão** *(FOR · média · ativa)*
  1. Executar o verbo físico `Grapple` contra alvo humanoide adjacente e vencer o teste inicial de agarrão.
  2. Manter controle de agarrão durante um ciclo enquanto o alvo tenta se soltar.
  3. Executar derrubada ou empurrão (`Shove`) a partir de um estado de agarrão estabelecido.
- **`23` — Grito de Guerra & Provocação** *(VON · média · ativa)*
  1. Executar o verbo `Taunt` contra inimigo hostil dentro do raio auditivo, puxando ou alterando sua prioridade de alvo.
  2. Emitir grito de guerra no início do combate afetando o moral de aliados ou inimigos no raio.
  3. Provocar com sucesso uma criatura que estava atacando um aliado ferido, redirecionando o aggro.
  - `↳` **`24` — Fúria Controlada** *(VON · difícil · ativa)*
    1. Ativar estado de fúria controlada em combate e acertar golpes sob o efeito ativo.
    2. Encerrar a fúria controlada voluntariamente antes de atingir exaustão ou perda de controle.
    3. Manter seleção tática de alvo (não atacar aliados/alvos errados) enquanto combate sob fúria controlada.
- **`26` — Tática de Combate** *(INT · difícil · passiva)*
  1. Avaliar fraquezas ou postura de inimigo via `Scrutinize` antes ou durante o combate.
  2. Explorar bônus de flanqueamento ou terreno elevado ao atacar inimigo em posição desfavorável.
  3. Coordenar foco de ataque em alvo vulnerável com pelo menos um aliado no mesmo encontro.
  - `↳` **`27` — Estratégia de Expedição** *(INT · muito difícil · passiva)*
    1. Definir plano de rota, suprimentos e ponto de extração antes de entrar no Labirinto com um grupo.
    2. Reorganizar ordem de marcha e alocação de recursos do grupo após evento de emboscada ou perda de suprimentos.
    3. Concluir incursão de andar do Labirinto atingindo objetivo de coleta/exploração dentro da janela dos portais.
  - `↳` **`251` — Improviso sob Crise & Evasão Tática** *(INT · difícil · ativa)*
    1. Executar retirada tática bem-sucedida ao ficar cercado ou abaixo de 25% de vida sem sofrer golpe fatal.
    2. Usar elemento do ambiente (derrubar barril, fechar porta, ativar obstáculo) para cortar perseguição em combate.
    3. Acionar manobra de evasão tática para reposicionar o personagem fora de linha de visão de múltiplos perseguidores.

## 2. Combate à Distância & Cerco (`combat_ranged`)

- **`28` — Arco Curto** *(DES · média · passiva)*
  1. Disparar flecha com arco curto contra alvo válido a média distância (4–8 tiles) com linha de visão livre.
  2. Acertar dois disparos consecutivos de arco curto em cadência rápida contra alvo em combate.
  3. Acertar disparo de arco curto em espaço fechado ou corredor estreito sem penalidade de obstrução.
  - `↳` **`29` — Arco Longo** *(FOR · difícil · passiva)*
    1. Disparar flecha tensionada com arco longo contra alvo em distância longa (10+ tiles).
    2. Acertar disparo totalmente tensionado de arco longo contra alvo equipado com armadura média.
    3. Executar disparo em parábola de arco longo sobre obstáculo baixo contra alvo marcado.
  - `↳` **`32` — Funda** *(DES · difícil · passiva)*
    1. Arremessar pedra ou projétil de chumbo com funda contra alvo válido a média distância.
    2. Acertar disparo de funda contra alvo em movimento, testando cálculo de antecipação.
    3. Disparar munição improvisada (pedra comum coletada no chão) com funda acertando o alvo.
  - `↳` **`37` — Pontaria & Tiro Preciso** *(DES · difícil · ativa)*
    1. Ativar mira concentrada (tempo de visada) e acertar disparo à distância em parte específica do alvo.
    2. Acertar alvo parcialmente encoberto (meia cobertura ou baixa visibilidade) usando tiro preciso.
    3. Acertar disparo de longa distância compensando vento ou desnível de altura (Z-step).
  - `↳` **`38` — Tiro em Movimento & Montado** *(DES · difícil · passiva)*
    1. Acertar disparo com arco ou besta leve enquanto se desloca lateralmente ou recua (kiting).
    2. Acertar disparo à distância estando montado em criatura em trote ou galope.
    3. Executar disparo para trás (tiro parto) durante fuga montada contra perseguidor.
- **`30` — Besta Leve** *(DES · fácil · passiva)*
  1. Disparar virote com besta leve armada contra alvo válido em alcance efetivo.
  2. Recarregar e disparar besta leve em sequência contra alvo em combate ativo.
  3. Acertar disparo de besta leve a partir de posição agachada ou atrás de cobertura.
  - `↳` **`31` — Besta Pesada** *(FOR · média · passiva)*
    1. Armar com guincho/estribo e disparar besta pesada contra alvo válido.
    2. Acertar virote de besta pesada contra alvo com armadura de placas ou escudo pesado, testando perfuração.
    3. Acertar disparo de besta pesada em distância estendida contra alvo grande ou fortificado.
  - `↳` **`39` — Máquinas de Cerco** *(INT · difícil · ativa)*
    1. Operar balista, catapulta ou aríete para efetuar disparo ou impacto contra alvo estrutural (muralha/portão).
    2. Ajustar elevação/azimute de máquina de cerco e acertar área-alvo designada em teste de tiro.
    3. Executar ciclo completo de recarga e disparo de máquina de cerco com equipe ou sozinho.
  - `↳` **`252` — Recarga & Cadência** *(DES · média · passiva)*
    1. Completar ciclo de recarga de besta ou saque rápido de flecha sob pressão (inimigo dentro do raio de ameaça).
    2. Manter cadência contínua de 3 disparos seguidos sem interromper ou errar o ritmo de recarga.
    3. Recarregar arma à distância em movimento sem cancelar a ação de recarga.
- **`36` — Arremesso Tátil de Frascos & Cargas** *(DES · média · ativa)*
  1. Executar o verbo `Throw` com frasco alquímico (óleo, ácido ou fumaça) atingindo o tile-alvo exato.
  2. Arremessar carga em parábola sobre obstáculo ou aliado para detonar no ponto desejado sem fogo amigo.
  3. Acertar alvo móvel diretamente com frasco arremessado a média distância.
  - `↳` **`33` — Facas de Arremesso** *(DES · média · ativa)*
    1. Arremessar faca de arremesso via `Throw` contra alvo válido a curta distância (3–6 tiles).
    2. Acertar duas facas de arremesso consecutivas sem que o alvo feche distância.
    3. Interromper ação ou aplicar sangramento em alvo desprotegido com faca de arremesso.
  - `↳` **`34` — Machadinhas de Arremesso** *(FOR · média · ativa)*
    1. Arremessar machadinha balanceada via `Throw` contra alvo válido a curta/média distância.
    2. Acertar machadinha de arremesso contra escudo ou armadura leve causando impacto pesado.
    3. Executar arremesso de machadinha como abertura de engajamento antes de entrar em corpo a corpo.
  - `↳` **`35` — Lanças de Arremesso** *(FOR · média · ativa)*
    1. Arremessar azagaia ou lança curta via `Throw` contra alvo válido a média distância.
    2. Acertar lança de arremesso correndo em direção ao alvo (bônus de momento cinético).
    3. Inutilizar ou pesar o escudo de um inimigo com acerto de azagaia.

## 3. Corpo, Mobilidade & Resistências (`body_movement_resists`)

- **`40` — Atletismo** *(FOR · fácil · passiva)*
  1. Executar arranque (sprint) contínuo consumindo parcela significativa de stamina até completar distância-alvo.
  2. Executar `Shove` (empurrão físico) contra alvo ou objeto pesado em teste de força corporal.
  3. Superar obstáculo baixo de terreno em velocidade sem perder embalo.
  - `↳` **`41` — Corrida de Fundo** *(FOR · fácil · passiva)*
    1. Manter corrida sustentada por intervalo contínuo de ticks mantendo stamina acima do limiar de exaustão.
    2. Percorrer trajeto contínuo entre dois marcos distantes sem pausas prolongadas de recuperação.
    3. Recuperar ritmo respiratório após sprint mantendo deslocamento em trote.
  - `↳` **`51` — Marcha Forçada** *(FOR · média · passiva)*
    1. Caminhar em ritmo acelerado carregando peso próximo ao limite de carga por período prolongado.
    2. Sustentar deslocamento contínuo em estado de fadiga moderada sem colapsar por exaustão.
    3. Atravessar segmento de terreno difícil (lama, aclive, neve) mantendo velocidade de marcha.
- **`42` — Escalada** *(DES · média · passiva)*
  1. Escalar desnível vertical (parede, escarpa ou muralha de múltiplos Z-steps) até o topo sem cair.
  2. Escalar superfície usando corda ou pitons sob carga de equipamento.
  3. Descer desnível íngreme controladamente sem sofrer dano de queda.
- **`43` — Salto & Acrobacia** *(DES · difícil · ativa)*
  1. Executar o verbo `Leap` para transpor fosso, obstáculo ou diferença de elevação.
  2. Executar rolamento acrobático para atravessar zona de ameaça ou evitar bloqueio de caminho.
  3. Saltar de uma plataforma para outra com distância próxima ao limite de alcance do personagem.
  - `↳` **`44` — Queda Segura** *(DES · média · passiva)*
    1. Cair de altura acima do limiar de dano (ex.: ≥ 20 Z) e amortecer a aterrissagem reduzindo o dano sofrido.
    2. Executar rolamento de absorção ao cair após ser empurrado (`Shove`) de uma borda.
    3. Aterrissar em pé sem entrar em estado de derrubado após salto descendente.
  - `↳` **`47` — Equilíbrio** *(DES · média · passiva)*
    1. Atravessar viga estreita, ponte precária ou superfície escorregadia (óleo/gelo) sem cair.
    2. Resistir a efeito de derrubada ou empurrão (`Shove`) mantendo-se de pé no tile.
    3. Manter estabilidade em terreno inclinado ou convés de embarcação em movimento durante ação.
- **`45` — Natação** *(FOR · fácil · passiva)*
  1. Nadar distância contínua em água profunda sem afundar ou esgotar stamina.
  2. Nadar contra correnteza ou carregando equipamento leve/médio até a margem.
  3. Manter flutuação estável em água profunda durante intervalo definido de ticks.
  - `↳` **`46` — Mergulho & Apneia** *(FOR · média · passiva)*
    1. Submergir em água profunda e permanecer em apneia consumindo pelo menos 50% do fôlego antes de emergir.
    2. Alcançar objeto ou passagem submersa em profundidade e retornar à superfície sem dano por afogamento.
    3. Prender a respiração deliberadamente para atravessar nuvem de fumaça ou gás sem inalar.
- **`48` — Força de Carga** *(FOR · média · passiva)*
  1. Deslocar-se carregando inventário entre 75% e 100% da capacidade máxima de peso por intervalo contínuo.
  2. Erguer e transportar objeto pesado (baú, corpo estabilizado ou saca de minério) entre dois pontos.
  3. Operar em combate ou coleta sem penalidade severa enquanto acima de 80% de carga.
- **`49` — Escapismo** *(DES · difícil · ativa)*
  1. Libertar-se com sucesso de um estado de agarrão (`Grapple`) aplicado por oponente.
  2. Soltar-se de amarras, algemas ou rede usando ação ativa de escapismo.
  3. Esgueirar-se por fresta estreita ou grade danificada inacessível a movimento normal.
- **`52` — Acampamento Profundo** *(INT · fácil · ativa)*
  1. Executar o verbo `Camp` montando fogueira/abrigo seguro em zona selvagem ou andar do Labirinto.
  2. Completar ciclo de descanso em acampamento recuperando fadiga/stamina sem ser surpreendido.
  3. Ocultar vestígios e fumaça do acampamento ao acampar em área hostil.
- **`53` — Tolerância à Dor & Firmeza** *(VON · difícil · passiva)*
  1. Manter concentração em ação ou ataque após sofrer golpe que cause dano acima de 20% da vida máxima.
  2. Continuar agindo sem recuar ou entrar em pânico ao operar abaixo de 30% de vida.
  3. Resistir a teste de choque traumático (knockdown/stagger) causado por ferimento grave.
  - `↳` **`50` — Vigília & Resistência ao Sono** *(VON · média · passiva)*
    1. Completar turno de vigília noturna em acampamento sem perder percepção por sonolência.
    2. Resistir a penalidade de privação de sono após permanecer acordado além do ciclo normal de descanso.
    3. Resistir a efeito indutor de sono (poção, esporo ou magia) em teste de vontade.
  - `↳` **`56` — Resistência ao Calor** *(FOR · média · passiva)*
    1. Permanecer em zona de calor extremo (forja intensa, bioma vulcânico ou fogo próximo) resistindo à exaustão térmica.
    2. Resistir a dano contínuo de queimadura ou onda de calor em teste de resistência.
    3. Executar atividade física (combate ou mineração) em ambiente superaquecido sem desidratação crítica.
  - `↳` **`57` — Resistência ao Frio** *(FOR · média · passiva)*
    1. Permanecer em zona de frio extremo (nevasca, água gelada ou câmara gélida) resistindo à hipotermia.
    2. Resistir a efeito de lentidão ou congelamento causado por ambiente ou ataque de gelo.
    3. Acampar ou marchar sob temperatura negativa sem perda severa de vigor.
  - `↳` **`58` — Resistência à Paralisia** *(VON · difícil · passiva)*
    1. Passar em teste de resistência contra efeito de paralisia (veneno, magia ou choque).
    2. Reduzir a duração de um estado de paralisia ativo por meio de teste periódico de liberação.
    3. Resistir a imobilização parcial mantendo capacidade de reação mínima.
  - `↳` **`59` — Controle de Sangramento** *(FOR · média · passiva)*
    1. Passar em teste fisiológico natural para estancar ou reduzir intensidade de sangramento ativo.
    2. Sobreviver a múltiplos ticks de sangramento moderado sem entrar em estado crítico antes do tratamento.
    3. Reduzir perda de stamina associada a ferimento sangrante durante combate.
  - `↳` **`60` — Resistência a Impacto** *(FOR · difícil · passiva)*
    1. Absorver golpe contundente pesado ou onda de choque sem sofrer derrubada ou atordoamento.
    2. Resistir a empurrão (`Shove`) ou investida de criatura maior mantendo posição no tile.
    3. Reduzir dano de colisão ao ser arremessado contra parede ou obstáculo sólido.
- **`54` — Resistência a Venenos** *(FOR · média · passiva)*
  1. Passar em teste de resistência contra veneno aplicado por golpe, armadilha ou ingestão.
  2. Reduzir severidade ou duração de veneno ativo ao longo dos ticks de intoxicação.
  3. Purgar toxina residual do organismo sem uso de antídoto.
- **`55` — Resistência ao Miasma** *(VON · difícil · passiva)*
  1. Permanecer na faixa de Miasma da Bruxa (borda cinza de Rafdonia) acumulando exposição controlada sem colapso.
  2. Passar em teste de resistência contra corrupção/dreno periódico causado por bolsão de miasma denso.
  3. Atravessar barreira de miasma mantendo clareza sensorial e controle das ações.
  - `↳` **`61` — Condicionamento em Profundidade** *(VON · difícil · passiva)*
    1. Permanecer por intervalo contínuo em andar mais profundo do Labirinto sujeito à pressão ambiental.
    2. Resistir à penalidade de fadiga acelerada ou desorientação típica das camadas inferiores.
    3. Completar combate ou extração em andar profundo sem sofrer penalidade de aclimatação.
- **`253` — Tolerância ao Álcool & Bebida** *(FOR · fácil · passiva)*
  1. Consumir bebida alcoólica (cerveja, vinho ou destilado) e passar em teste para evitar embriaguez severa.
  2. Executar ação coordenada (caminhar em linha reta ou dialogar) sob efeito moderado de álcool sem penalidade crítica.
  3. Metabolizar nível de intoxicação alcoólica rapidamente durante descanso em taverna.

## 4. Sentidos, Furtividade & Submundo (`senses_stealth`)

- **`62` — Furtividade nas Sombras** *(DES · média · ativa)*
  1. Ativar ocultação em tile com baixa luminosidade ou cobertura enquanto existe observador com linha de visão próxima.
  2. Manter estado oculto quando um observador varre visualmente a área sem detectá-lo.
  3. Reentrar em furtividade após quebrar linha de visão atrás de obstáculo.
  - `↳` **`63` — Passo Silencioso** *(DES · média · passiva)*
    1. Deslocar-se em modo furtivo sobre superfície ruidosa (cascalho, madeira ou folhas) dentro do raio auditivo de um NPC sem gerar impulso sonoro detectável.
    2. Aproximar-se pelas costas de um alvo em alerta até alcance corpo a corpo sem disparar detecção acústica.
    3. Atravessar corredor patrulhado mantendo emissão de ruído abaixo do limiar de escuta do guarda.
- **`64` — Seguir & Espreitar** *(INT · média · ativa)*
  1. Acompanhar alvo móvel por múltiplos tiles mantendo distância segura sem ser notado nem perder o alvo de vista.
  2. Observar rotina de patrulha ou destino de um NPC em área urbana/labirinto a partir de ponto oculto.
  3. Retomar o acompanhamento após o alvo dobrar esquina ou mudar de ambiente.
- **`65` — Observação Visual** *(INT · média · ativa)*
  1. Executar `Scrutinize` em ambiente ou criatura para revelar detalhes ocultos, silhuetas distantes ou itens camuflados.
  2. Detectar personagem ou criatura em modo de furtividade dentro do cone de visão.
  3. Identificar anomalia visual em parede, porta secreta ou terreno antes de se aproximar.
  - `↳` **`66` — Busca & Revista** *(INT · média · ativa)*
    1. Revistar contêiner, cadáver ou cômodo encontrando compartimento falso ou item escondido.
    2. Executar busca ativa em parede ou piso suspeito revelando alavanca ou cache secreto.
    3. Inspecionar prisioneiro ou alvo imobilizado localizando arma ou item oculto.
  - `↳` **`82` — Reconhecimento de Saqueadores** *(INT · média · passiva)*
    1. Inspecionar viajante ou grupo via `Scrutinize` identificando sinais de emboscada, equipamento oculto ou marcas de saqueador.
    2. Detectar incoerência de postura ou posicionamento de emboscada antes do primeiro ataque inimigo.
    3. Identificar marcações de território ou sinais deixados por saqueadores em corredores do Labirinto.
- **`67` — Escuta & Rastreio Acústico** *(INT · média · passiva)*
  1. Detectar e localizar direção de impulso sonoro (passos, conversa ou clique mecânico) através de porta ou parede.
  2. Ouvir aproximação de criatura fora da linha de visão (atrás de esquina ou no escuro) antes do contato visual.
  3. Distinguir quantidade aproximada ou tipo de movimento a partir de ruídos em sala adjacente.
- **`68` — Rastreamento em Selva & Caverna** *(INT · média · ativa)*
  1. Ativar rastreamento em tile com pegadas recentes de criatura/jogador e identificar espécie e direção.
  2. Seguir trilha contínua de rastros através de múltiplos tiles em terreno natural ou caverna.
  3. Estimar há quanto tempo o rastro foi deixado e se o alvo está ferido ou carregado.
  - `↳` **`69` — Rastreamento Urbano** *(INT · média · ativa)*
    1. Seguir rastro de alvo em ruas pavimentadas de Rafdonia combinando marcas sutis e fluxo de multidão.
    2. Localizar rota de fuga de fugitivo em distrito urbano verificando sinais em becos e telhados.
    3. Identificar padrão de passagem recente em local movimentado (taverna, mercado ou docas).
- **`70` — Detecção & Desarme de Armadilhas** *(INT · média · ativa)*
  1. Inspecionar tile ou baú armado e detectar mecanismo de armadilha antes da ativação.
  2. Desarmar armadilha mecânica (placa de pressão, fio ou agulha) com ferramenta adequada sem dispará-la.
  3. Neutralizar gatilho de armadilha complexa recuperando parte dos componentes intactos.
  - `↳` **`71` — Construção de Armadilhas** *(INT · difícil · ofício)*
    1. Montar e instalar armadilha funcional (laço, estacas ou alarme) em um tile válido usando componentes.
    2. Ocultar armadilha instalada de modo que exija teste de percepção para ser vista.
    3. Criar armadilha com gatilho composto (ex.: fio conectado a frasco alquímico).
- **`72` — Arrombamento de Fechaduras** *(DES · média · ativa)*
  1. Usar gazua para destrancar porta ou baú com fechadura simples/média sem quebrar a ferramenta.
  2. Abrir fechadura sob pressão de tempo ou baixa luminosidade.
  3. Destrancar fechadura trancada silenciosamente sem emitir impulso sonoro alto.
  - `↳` **`73` — Arrombamento de Cofres** *(DES · difícil · ativa)*
    1. Manipular mecanismo multipino ou combinação de cofre reforçado até sua abertura.
    2. Identificar tipo de trava de segurança ou contra-medida em cofre antes de forçar a abertura.
    3. Abrir cofre de alta complexidade sem acionar trava secundária ou armadilha integrada.
- **`74` — Furto & Punga** *(DES · difícil · ativa)*
  1. Subtrair item leve do inventário/bolso de alvo distraído sem disparar alerta.
  2. Plantar objeto pequeno (bilhete, frasco ou marca) no bolso de um alvo sem ser notado.
  3. Furtar chave ou bolsa de alvo em movimento durante aglomeração urbana.
  - `↳` **`75` — Prestidigitação** *(DES · difícil · ativa)*
    1. Ocultar objeto pequeno (adaga, chave ou dado) na palma/manga durante revista ou observação direta.
    2. Trocar objeto sobre mesa ou balcão por réplica sem que o observador perceba.
    3. Manipular dados ou cartas em mesa de jogo sem ser flagrado por observação visual.
- **`76` — Disfarce** *(INT · média · ativa)*
  1. Aplicar kit de disfarce e vestimentas para alterar identidade aparente e passar por verificação visual de guarda.
  2. Disfarçar traços físicos ou insígnias de facção para transitar em distrito hostil.
  3. Remover ou trocar rapidamente de disfarce fora da linha de visão durante perseguição.
  - `↳` **`77` — Atuação & Mimetismo** *(INT · média · social)*
    1. Sustentar papel social compatível com o disfarce em interação dialogada com NPC sem levantar suspeita.
    2. Imitar sotaque, jargão ou postura de profissão/classe específica durante abordagem.
    3. Fingir ferimento, embriaguez ou pânico para desviar atenção de observadores.
- **`78` — Contrabando** *(INT · média · ativa)*
  1. Ocultar mercadoria restrita em compartimento falso de carga ou bagagem e passar por inspeção de portão.
  2. Transportar item ilícito entre distritos ou através de posto de controle evitando apreensão.
  3. Entregar lote contrabandeado em ponto morto (dead drop) sem expor identidade.
  - `↳` **`83` — Avaliação de Mercado Negro** *(INT · média · social)*
    1. Avaliar valor ilícito e risco de revenda de item roubado, essência restrita ou artefato sem procedência.
    2. Identificar receptador adequado ou canal seguro para escoar mercadoria marcada.
    3. Detectar falsificação ou item rastreável ofertado em negociação clandestina.
- **`79` — Manha & Submundo — Rafdonia** *(INT · média · social)*
  1. Coletar boato ou contato clandestino em distrito marginal de Rafdonia usando jargão local.
  2. Negociar passagem segura ou informação sobre facções do submundo sem provocar hostilidade.
  3. Reconhecer símbolos de gangues, zonas de proteção ou códigos de taverna em Rafdonia.
  - `↳` **`80` — Submundo de Bipron (Exílio)** *(INT · difícil · social)*
    1. Identificar códigos, contatos ou rotas clandestinas ligadas aos exilados de Bipron.
    2. Negociar informação, abrigo ou mercadoria com agente ligado ao circuito de Bipron.
    3. Reconhecer falsificações, passaportes ou senhas usadas por exilados.
  - `↳` **`81` — Jogos de Azar & Apostas** *(INT · fácil · social)*
    1. Participar de rodada de jogo de dados ou cartas em taverna calculando probabilidades e vencendo aposta.
    2. Identificar padrão de aposta ou blefe de adversário em mesa de jogo.
    3. Estruturar aposta lateral ou bolão de evento com margem favorável.

## 5. Essências & Devir-Monstro (`essences`)

- **`84` — Doma de Essência** *(VON · difícil · passiva)*
  1. Absorver uma nova essência de monstro em slot disponível passando no teste inicial de assimilação.
  2. Estabilizar essência recém-absorvida durante os primeiros ciclos de uso sem rejeição.
  3. Reprimir impulso instintivo de essência incompatível durante combate ou estresse.
  - `↳` **`93` — Domínio de Ativas** *(VON · difícil · passiva)*
    1. Acionar habilidade ativa proveniente de essência equipada em alvo válido durante combate.
    2. Encadear uso de ativa de essência respeitando tempo de recarga e custo de alma sem falha de execução.
    3. Usar ativa de essência sob pressão de dano ou controle de grupo sem interrupção.
- **`85` — Composição & Sinergia de Build** *(INT · muito difícil · passiva)*
  1. Disparar interação combinada entre duas ou mais essências equipadas em uma mesma sequência de ação.
  2. Reconfigurar conjunto de essências em slots verificando ganho líquido de sinergia sem conflito fatal.
  3. Executar combo de ativa + passiva de essências distintas produzindo efeito amplificado.
  - `↳` **`92` — Sinergia Passiva** *(VON · difícil · passiva)*
    1. Ativar condição de gatilho simultâneo de duas passivas de essência em combate ou exploração.
    2. Sustentar efeito contínuo de passiva de essência por múltiplos ciclos sem drenar estabilidade.
    3. Aproveitar limiar condicional de passiva (ex.: baixa vida ou ambiente específico) em cenário controlado.
  - `↳` **`95` — Ressonância Branca** *(VON · difícil · passiva)*
    1. Acionar efeito ou habilidade de essência de grau/cor Branca em condição de combate ou teste.
    2. Manter múltiplas essências com afinidade Branca equipadas sem penalidade de interferência.
    3. Atingir estado de ressonância amplificada usando essência Branca sob estresse.
  - `↳` **`96` — Ressonância Amarela** *(VON · difícil · passiva)*
    1. Acionar efeito ou habilidade de essência de afinidade Amarela em combate ou exploração.
    2. Combinar duas propriedades de essências Amarelas obtendo bônus de ressonância.
    3. Estabilizar oscilação energética ao usar essência Amarela em sequência.
  - `↳` **`97` — Ressonância Vermelha** *(VON · difícil · passiva)*
    1. Acionar efeito ou habilidade de essência de afinidade Vermelha durante combate ativo.
    2. Controlar pico ofensivo de essência Vermelha sem sofrer recuo ou auto-dano excessivo.
    3. Encadear ativa de essência Vermelha com ataque físico mantendo estabilidade.
  - `↳` **`98` — Ressonância Verde** *(VON · difícil · passiva)*
    1. Acionar efeito regenerativo, adaptativo ou tóxico de essência de afinidade Verde.
    2. Sustentar passiva de essência Verde em ambiente hostil (veneno, miasma ou selva).
    3. Sincronizar efeito de essência Verde com recuperação corporal em combate.
  - `↳` **`99` — Ressonância Preta** *(VON · difícil · passiva)*
    1. Acionar habilidade de essência de afinidade Preta resistindo ao custo de deriva ou corrupção.
    2. Manter controle de alvo ao utilizar efeito sombrio/maldito de essência Preta.
    3. Estabilizar canalização de essência Preta em zona de baixa luminosidade ou Mundo Espelho.
  - `↳` **`100` — Ressonância Azul** *(VON · difícil · passiva)*
    1. Acionar habilidade arcana, sensorial ou de fluxo de essência de afinidade Azul.
    2. Reduzir custo de mana/alma ao encadear efeito de essência Azul com conjuração ou medição.
    3. Sustentar campo ou aura de essência Azul durante intervalo contínuo de ticks.
- **`86` — Canalização de Alma** *(VON · média · passiva)*
  1. Consumir e regenerar energia de alma ao ativar habilidades de essência dentro do limite seguro.
  2. Transferir ou concentrar fluxo de alma para potencializar uma ativa de essência.
  3. Recuperar reserva de alma em estado de foco após esvaziamento parcial.
- **`87` — Controle de Deriva** *(VON · difícil · passiva)*
  1. Passar em teste de contenção quando o medidor de deriva (*devir-monstro*) ultrapassa um limiar de alerta.
  2. Reduzir acúmulo de deriva por meio de estabilização após uso intenso de essências.
  3. Manter comportamento racional e evitar mutação indesejada durante exposição prolongada a essências.
  - `↳` **`88` — Controle de Sobrecarga** *(VON · muito difícil · passiva)*
    1. Acionar essência acima do limite seguro de sobrecarga sobrevivendo ao pico sem colapso.
    2. Dissipar acúmulo de sobrecarga antes do estouro de dano interno.
    3. Sustentar duas ativas de alto custo simultaneamente gerenciando o calor/pressão de sobrecarga.
- **`89` — Domínio de Guardião (Arco-Íris)** *(VON · muito difícil · ativa)*
  1. Acionar habilidade ou manifestação de essência de Guardião (grau Arco-Íris) em cenário de combate.
  2. Estabilizar o custo extremo e a repercussão ambiental ao ativar poder de Guardião.
  3. Encerrar estado de manifestação de Guardião sem sofrer penalidade severa de exaustão ou deriva.
- **`90` — Avaliação de Essências** *(INT · média · ativa)*
  1. Inspecionar essência bruta ou cristalizada identificando grau, família de monstro e efeitos base.
  2. Detectar impureza, instabilidade ou risco de conflito de build em essência antes da absorção.
  3. Estimar compatibilidade entre uma essência candidata e os slots já ocupados de um personagem.
  - `↳` **`91` — Rito de Extração & Purificação** *(INT · muito difícil · ritual)*
    1. Executar ritual de extração de essência de cadáver de monstro antes da dissipação do núcleo.
    2. Purificar essência contaminada reduzindo seu fator de deriva ou instabilidade.
    3. Selar essência extraída em recipiente apropriado para transporte seguro.
  - `↳` **`101` — Ressonância de Espécie** *(VON · difícil · passiva)*
    1. Ativar bônus de afinidade utilizando duas ou mais essências da mesma linhagem/espécie de monstro.
    2. Explorar traço sensorial ou fisiológico herdado da espécie dominante da build em teste de campo.
    3. Controlar manifestação de traço de espécie sem perder compatibilidade com equipamento humano.
- **`94` — Vontade & Resistência Mental** *(VON · difícil · passiva)*
  1. Passar em teste de resistência contra medo, confusão, encanto ou ilusão mental.
  2. Quebrar efeito de controle mental ativo em teste periódico de recuperação.
  3. Manter ação planejada sob aura intimidadora de chefe ou anomalia psíquica.

## 6. Tradições Mágicas, Fé & Mundo Espelho (`magic_mirror`)

- **`102` — Taumatologia da Torre** *(INT · muito difícil · passiva)*
  1. Executar conjuração formal seguindo fórmula da Torre (gesto + sílaba + foco) sem falha de matriz.
  2. Analisar assinatura arcana de um feitiço ou artefato ativo identificando sua escola e círculo.
  3. Modular parâmetro de feitiço (alcance ou intensidade) mantendo estabilidade da fórmula.
  - `↳` **`111` — Escola de Sangue & Ossos** *(VON · muito difícil · ativa)*
    1. Conjurar feitiço de sangue/ossos pagando custo vital ou usando reagente ósseo em alvo válido.
    2. Aplicar debuff hemorrágico ou animação/estrutura óssea mantendo controle do custo de vida.
    3. Estancar ou drenar vitalidade controlada em alvo de teste sem sofrer retrocesso arcano.
  - `↳` **`113` — Meditação & Fluxo Arcano** *(VON · média · ativa)*
    1. Entrar em estado de meditação com mana abaixo de 50% e regenerar reserva de forma acelerada.
    2. Manter foco de meditação sob ruído leve ou movimento próximo sem interromper o fluxo.
    3. Equilibrar fluxo arcano logo após sequência de conjurações evitando sobrecarga mágica.
- **`103` — Escola do Fogo** *(INT · difícil · ativa)*
  1. Conjurar projétil ou labareda da Escola do Fogo atingindo alvo válido ou superfície inflamável.
  2. Aplicar combustão secundária em óleo ou material combustível usando feitiço de fogo.
  3. Controlar área de efeito ígnea sem causar dano ao próprio conjurador.
- **`104` — Escola do Relâmpago** *(INT · difícil · ativa)*
  1. Conjurar descarga elétrica da Escola do Relâmpago atingindo alvo válido.
  2. Explorar condução elétrica acertando alvo molhado, com armadura metálica ou sobre sal condutor.
  3. Encadear arco elétrico curto entre dois alvos adjacentes em cenário de teste.
- **`105` — Escola do Gelo** *(INT · difícil · ativa)*
  1. Conjurar estilhaço ou sopro da Escola do Gelo aplicando dano e lentidão a alvo válido.
  2. Congelar superfície molhada criando zona escorregadia em tile-alvo.
  3. Formar barreira ou crosta de gelo absorvendo impacto físico.
- **`106` — Escola da Terra** *(INT · difícil · ativa)*
  1. Conjurar projétil pétreo ou tremor localizado da Escola da Terra contra alvo válido.
  2. Erguer obstáculo temporário de pedra/terra bloqueando linha de visão ou passagem.
  3. Reforçar dureza de armadura ou superfície com revestimento mineral arcano.
- **`107` — Escola de Abjuração & Proteção** *(INT · difícil · ativa)*
  1. Conjurar escudo ou aura protetora em si ou aliado e absorver dano real de um ataque.
  2. Aplicar proteção elemental específica reduzindo dano recebido daquele elemento.
  3. Sustentar barreira de abjuração durante múltiplos golpes sem quebra prematura.
  - `↳` **`108` — Escola de Selos & Barreiras** *(INT · difícil · ritual)*
    1. Inscrever selo de contenção ou alarme em porta/tile que dispare corretamente na passagem de um intruso.
    2. Erguer barreira zonal que bloqueie passagem de projéteis ou criaturas por duração definida.
    3. Selar contêiner ou passagem com runa de trava arcana funcional.
  - `↳` **`112` — Contramagia & Dissipação** *(INT · difícil · ativa)*
    1. Interromper feitiço em canalização de um conjurador rival usando contramagia no tempo certo.
    2. Dissipar efeito mágico contínuo (buff, debuff ou selo) aplicado em alvo ou tile.
    3. Neutralizar zona arcana hostil restaurando o estado normal do ambiente.
- **`109` — Escola de Espaço & Portais** *(INT · muito difícil · ativa)*
  1. Executar teleporte curto (blink) para tile visível e caminhável dentro do alcance.
  2. Abrir fenda ou portal temporário ligando dois pontos válidos e atravessá-lo com entidade/item.
  3. Distorcer trajetória de projétil ou distância efetiva usando dobra espacial.
- **`110` — Escola de Invocação** *(INT · muito difícil · ativa)*
  1. Invocar entidade ou construto menor em tile livre e emitir comando básico de combate/movimento.
  2. Manter vínculo de controle da invocação durante ciclo de combate sem perda de domínio.
  3. Dispensar ou reancorar invocação antes do colapso de estabilidade.
- **`114` — Magia de Espírito — Fogo** *(VON · difícil · ativa)*
  1. Invocar favor ou chama de espírito elemental do Fogo afetando alvo ou tocha/área.
  2. Sustentar pacto momentâneo com espírito de Fogo em combate sem romper o vínculo.
  3. Canalizar calor espiritual para aquecer área ou resistir a frio intenso.
  - `↳` **`115` — Magia de Espírito — Água** *(VON · difícil · ativa)*
    1. Canalizar corrente ou jato espiritual de Água contra alvo ou para extinguir chamas em tile.
    2. Purificar porção de água contaminada ou aliviar queimadura com fluxo espiritual.
    3. Manipular umidade local para criar névoa leve ou superfície molhada.
  - `↳` **`116` — Magia de Espírito — Vento** *(VON · difícil · ativa)*
    1. Emitir rajada espiritual de Vento empurrando alvo leve ou dispersando nuvem de fumaça/gás.
    2. Desviar trajetória de projétil físico com corrente de vento ativa.
    3. Aumentar velocidade de deslocamento ou alcance de salto com impulso eólico.
  - `↳` **`117` — Magia de Espírito — Terra** *(VON · difícil · ativa)*
    1. Comandar espírito de Terra para estabilizar solo instável ou firmar postura contra derrubada.
    2. Enraizar ou reduzir mobilidade de alvo pisando em solo natural.
    3. Detectar vibrações ou cavidades próximas através do contato com a terra.
- **`118` — Ilusão Sensorial — Fadas** *(INT · difícil · ativa)*
  1. Projetar isca visual ou sonora (ilusão) que atraia ou engane a percepção de um observador.
  2. Ocultar aparência de objeto ou pequena área sob véu ilusório testado contra observação.
  3. Sustentar ilusão sensorial em movimento sem quebrar coerência perceptiva.
  - `↳` **`119` — Encantamento & Aura — Fadas** *(INT · difícil · ativa)*
    1. Aplicar aura calmante ou sedutora em alvo hostil/neutro alterando sua reação inicial.
    2. Impor hesitação ou desvio de atenção em inimigo durante combate usando encantamento feérico.
    3. Manter aura feérica ativa em interação social influenciando disposição do interlocutor.
- **`120` — Fé & Bênçãos do Templo** *(VON · média · ritual)*
  1. Realizar prece ou bênção em aliado concedendo bônus temporário de vigor, moral ou proteção.
  2. Conduzir rito devocional em altar ou acampamento restaurando estabilidade espiritual.
  3. Remover fadiga moral ou penalidade de medo de um aliado mediante bênção.
  - `↳` **`121` — Purificação & Exorcismo** *(VON · difícil · ritual)*
    1. Aplicar rito de purificação removendo maldição, corrupção ou marca profana de alvo/item.
    2. Causar dano sagrado ou expulsão a morto-vivo ou entidade espiritual hostil via exorcismo.
    3. Consagrar área pequena impedindo manifestação de corrupção durante o efeito.
  - `↳` **`122` — Ritos de Desmaio & Alma** *(VON · difícil · ritual)*
    1. Executar rito sobre personagem caído (em estado de desmaio/knockout) estabilizando ou protegendo carga de desmaio.
    2. Conduzir rito fúnebre ou apaziguamento sobre restos mortais impedindo reanimação ou eco hostil.
    3. Acelerar recuperação de choque de alma após retorno de estado crítico.
- **`123` — Inscrição Rúnica — Armas & Armaduras** *(INT · muito difícil · ofício)*
  1. Gravar runa funcional em arma ou peça de armadura compatível consumindo reagentes rúnicos.
  2. Recarregar ou reparar inscrição rúnica desgastada em equipamento existente.
  3. Combinar runa elemental com material condutor (ex.: aço ou mithril) validando ativação em teste.
  - `↳` **`124` — Inscrição Rúnica — Mecanismos & Portas** *(INT · muito difícil · ofício)*
    1. Gravar runa de trava, gatilho ou sensor em porta, cofre ou mecanismo físico.
    2. Decodificar e desativar circuito rúnico de uma porta selada sem detoná-lo.
    3. Interligar duas runas de mecanismo (sensor + atuador) em montagem de teste.
- **`125` — Ancoragem no Mundo Espelho** *(VON · difícil · passiva)*
  1. Manter estabilidade de entidade ao transitar ou permanecer no Mundo Espelho sem sofrer deslocamento involuntário.
  2. Resistir a efeito de dessincronização ou distorção sensorial provocado por anomalia espelho.
  3. Fixar âncora pessoal de retorno antes de interagir com fenômeno do Mundo Espelho.
  - `↳` **`126` — Ressonância de Fase** *(INT · difícil · ativa)*
    1. Sintonizar percepção ou objeto com a fase do Mundo Espelho para detectar entidade/estrutura fora de fase.
    2. Interagir com alvo parcialmente em fase aplicando dano ou efeito sem dissipação total.
    3. Alternar brevemente de fase para evitar efeito físico ou atravessar anomalia controlada.
  - `↳` **`127` — Travessia & Rasgo de Véu** *(INT · muito difícil · ritual)*
    1. Abrir rasgo controlado no véu entre o mundo material e o Mundo Espelho em ponto de anomalia.
    2. Conduzir travessia segura de si ou aliado através de fenda de véu sem dano de rasgo.
    3. Selar rasgo instável no véu restaurando integridade local do tile.

## 7. Labirinto, Sobrevivência & Bestiário (`labyrinth_survival`)

- **`128` — Sobrevivência em Floresta** *(INT · média · passiva)*
  1. Obter água potável, lenha seca ou abrigo improvisado em bioma florestal.
  2. Orientar-se e manter ritmo de deslocamento em mata fechada sem se perder.
  3. Identificar sinal de perigo ambiental (ninho, planta urticante ou mudança climática) na floresta.
  - `↳` **`130` — Sobrevivência no Miasma** *(INT · difícil · passiva)*
    1. Localizar bolsão de ar limpo ou rota de menor densidade dentro da zona de Miasma.
    2. Improvisar filtro respiratório ou proteção de viagem que reduza acúmulo de miasma.
    3. Atravessar trecho de miasma mantendo orientação apesar da visão reduzida (filtro cinza).
  - `↳` **`131` — Sobrevivência Costeira & Marítima** *(INT · média · passiva)*
    1. Coletar recursos costeiros (mariscos, madeira de deriva, água filtrada) em faixa litorânea.
    2. Prever variação de maré ou tempestade costeira ajustando acampamento/embarcação.
    3. Manter suprimentos secos e protegidos de salinidade em deslocamento costeiro.
- **`129` — Sobrevivência em Cavernas** *(INT · média · passiva)*
  1. Identificar risco de desabamento, gás subterrâneo ou corrente de ar em túnel de caverna.
  2. Manter orientação e economia de fonte de luz (tocha/lanterna) durante exploração subterrânea.
  3. Encontrar ponto seco e defensável para descanso em ambiente cavernoso.
  - `↳` **`132` — Sobrevivência em Ruínas** *(INT · média · passiva)*
    1. Avaliar estabilidade estrutural de piso, ponte ou teto em ruína antiga antes de cruzar.
    2. Identificar abrigo seguro, cisternas ou rotas de fuga em complexo em ruínas.
    3. Evitar contaminação ou colapso ao remover escombros de passagem bloqueada.
  - `↳` **`133` — Sobrevivência em Andares Profundos** *(INT · difícil · passiva)*
    1. Gerenciar consumo de luz, ração e calor em andar profundo do Labirinto por ciclo prolongado.
    2. Identificar microzonas seguras contra patrulhas e perigos ambientais de camadas inferiores.
    3. Planejar extração de emergência sob pressão do relógio de expulsão do Labirinto.
- **`134` — Conhecimento do Labirinto** *(INT · difícil · ativa)*
  1. Inspecionar marcação arquitetônica ou bioma do andar para identificar regras/perigos característicos do piso.
  2. Prever janela de expulsão ou comportamento de transição entre salas/andares do Labirinto.
  3. Reconhecer sala de evento especial, santuário ou zona de guardião antes da ativação.
  - `↳` **`135` — Leitura de Portais & Fendas** *(INT · difícil · ativa)*
    1. Analisar portal Azul ou Vermelho determinando janela restante de abertura e destino/andar.
    2. Distinguir fenda estável de fenda colapsando ou armadilha espacial antes de atravessar.
    3. Estimar proximidade ou direção de portal ativo a partir de leituras de fluxo do andar.
- **`136` — Cartografia de Superfície** *(INT · média · ativa)*
  1. Registrar novos chunks/setores de superfície em pergaminho de mapa usando tinta e pena.
  2. Marcar pontos de interesse (fontes, estradas, acampamentos) com coordenadas precisas em mapa existente.
  3. Copiar ou consolidar dois fragmentos de mapa de superfície sem perda de precisão.
  - `↳` **`137` — Cartografia Subterrânea** *(INT · difícil · ativa)*
    1. Mapear conjunto de salas e corredores interligados de um andar do Labirinto em pergaminho.
    2. Registrar desníveis (Z-steps), escadas e conexões de portais em mapa subterrâneo.
    3. Reconciliar mapa de incursão anterior com variações de instância do Labirinto.
- **`138` — Navegação Terrestre** *(INT · média · passiva)*
  1. Traçar e seguir rota eficiente entre dois marcos distantes sem mapa detalhado, evitando desvios.
  2. Determinar direção cardeal usando sol, estrelas ou relevo em campo aberto.
  3. Recalcular rota contornando obstáculo natural sem perder o destino.
  - `↳` **`139` — Navegação Marítima** *(INT · difícil · passiva)*
    1. Traçar curso marítimo entre dois portos ou ilhas considerando vento e correnteza.
    2. Manter rumo em alto-mar ou neblina costeira usando bússola/astrolábio.
    3. Identificar recifes, bancos de areia ou correntes perigosas antes da colisão.
- **`140` — Condução de Barcos a Remo** *(DES · fácil · ativa)*
  1. Remar embarcação pequena por distância contínua em rio ou canal sem colidir.
  2. Executar manobra de atracação ou desvio de obstáculo em correnteza.
  3. Manter velocidade de remo sustentada durante travessia cronometrada.
  - `↳` **`141` — Condução de Barcos a Vela** *(DES · média · ativa)*
    1. Ajustar velas e leme para navegar aproveitando direção do vento em trajeto aberto.
    2. Executar manobra de cambada/bordo contra o vento mantendo avanço.
    3. Controlar embarcação a vela sob rajada forte sem virar ou danificar o mastro.
- **`142` — Pesca de Rio & Canal** *(INT · fácil · ativa)*
  1. Lançar linha com vara em tile de água doce (rio/canal) e fisgar peixe com sucesso.
  2. Selecionar isca compatível com a espécie local aumentando taxa de captura em teste.
  3. Recolher peixe de porte médio sem arrebentar a linha.
  - `↳` **`143` — Pesca Marítima & Subterrânea** *(INT · média · ativa)*
    1. Pescar em água profunda costeira ou lago subterrâneo do Labirinto capturando espécime raro.
    2. Içar criatura aquática pesada ou item submerso sem perder o equipamento.
    3. Identificar cardume ativo ou ponto de pesca em água turva/subterrânea.
- **`144` — Naturalista** *(INT · média · ativa)*
  1. Inspecionar flora, fauna ou solo via `Scrutinize` identificando espécie e propriedades ecológicas.
  2. Reconhecer relação predador-presa ou nicho ambiental de uma criatura observada.
  3. Catalogar espécime desconhecido em caderno de campo gerando registro válido.
  - `↳` **`145` — Coleta Botânica** *(INT · média · ativa)*
    1. Colher erva, raiz ou flor alquímica de nó vegetal preservando integridade e qualidade do reagente.
    2. Identificar e separar planta medicinal de sósia tóxica durante coleta.
    3. Coletar semente ou muda viável de planta rara sem destruir o nó.
  - `↳` **`146` — Micologia (Fungos & Esporos)** *(INT · difícil · ativa)*
    1. Colher fungo subterrâneo ou luminescente sem disparar nuvem de esporos tóxicos.
    2. Identificar propriedades alquímicas ou venenosas de colônia de fungos em caverna.
    3. Extrair amostra pura de esporos em frasco vedado para uso em alquimia ou cultivo.
- **`147` — Esfolamento & Extração de Partes** *(DES · fácil · ativa)*
  1. Esfolar cadáver de criatura usando faca adequada obtendo couro intacto.
  2. Extrair corte de carne, ossos ou glândulas úteis sem contaminar ou rasgar o material.
  3. Coletar parte rara (presas, carapaça ou saco de veneno) intacta de monstro abatido.
  - `↳` **`148` — Bestiário: Humanoides** *(INT · média · passiva)*
    1. Executar `Scrutinize` em inimigo humanoide (goblin, orc, bandido, etc.) revelando fraquezas ou padrão tático.
    2. Identificar classe, equipamento ou hierarquia de bando humanoide antes do combate.
    3. Extrair informação anatômica/comportamental ao examinar cadáver ou acampamento humanoide.
  - `↳` **`149` — Bestiário: Feras** *(INT · média · passiva)*
    1. Examinar fera selvagem via `Scrutinize` identificando comportamento territorial, dieta ou ponto fraco.
    2. Prever ataque de bote, carga ou fuga de fera durante engajamento.
    3. Identificar espécie de fera a partir de vestígios, vocalização ou carcaça.
  - `↳` **`150` — Bestiário: Mortos-Vivos** *(INT · média · passiva)*
    1. Inspecionar morto-vivo via `Scrutinize` revelando vulnerabilidades (prata, fogo, impacto, purificação).
    2. Distinguir tipo de animação (esqueleto, zumbi, espectro) e sua fonte de vínculo.
    3. Identificar sinal de reanimação iminente em cadáver ou cripta.
  - `↳` **`151` — Bestiário: Insetoides & Peçonhentos** *(INT · média · passiva)*
    1. Examinar criatura insetoide/peçonhenta revelando tipo de veneno, carapaça ou fraqueza articular.
    2. Identificar ninho, feromônio ou comportamento de enxame antes de disparar alerta coletivo.
    3. Reconhecer glândula peçonhenta intacta durante inspeção de carcaça.
  - `↳` **`152` — Bestiário: Constructos & Golens** *(INT · difícil · passiva)*
    1. Inspecionar constructo ou golem via `Scrutinize` identificando núcleo de energia, juntas frágeis ou imunidades.
    2. Reconhecer padrão de gatilho ou diretriz de guarda de um autômato.
    3. Analisar destroços de constructo para identificar material e assinatura de fabricação.
  - `↳` **`153` — Bestiário: Demônios & Guardiões** *(INT · muito difícil · passiva)*
    1. Executar `Scrutinize` em demônio ou Guardião de andar revelando fase de ataque, resistência ou aura.
    2. Identificar assinatura de essência ou condição de invocação de entidade demoníaca.
    3. Registrar padrão de transição de fase de um Guardião durante encontro.
- **`255` — Agricultura, Cultivo & Estufa** *(INT · média · ofício)*
  1. Preparar solo, plantar semente e irrigar canteiro ou vaso de estufa iniciando ciclo de crescimento.
  2. Tratar praga, adubar ou ajustar umidade/luz de cultivo em andamento.
  3. Colher planta cultivada no ponto ótimo de maturação obtendo rendimento e sementes.

## 8. Coleta, Metalurgia & Engenharia (`gathering_crafting`)

- **`154` — Mineração Comum** *(FOR · fácil · ativa)*
  1. Minerar veio de ferro, cobre ou pedra comum com picareta extraindo minério bruto.
  2. Escavar bloco de rocha comum sem quebrar a ferramenta por impacto inadequado.
  3. Completar extração total de um veio comum aproveitando o rendimento máximo.
  - `↳` **`155` — Mineração de Patamares** *(FOR · difícil · ativa)*
    1. Extrair minério raro de patamar (lythinium, irídio, mithril) em veio de alta dureza com picareta compatível.
    2. Conter risco de fratura ou desmoronamento ao minerar veio instável no Labirinto.
    3. Separar pepita pura de ganga durante extração em rocha profunda.
  - `↳` **`156` — Prospecção Geológica** *(INT · média · ativa)*
    1. Usar ferramenta de prospecção em tile rochoso identificando presença e tipo de veio oculto.
    2. Avaliar pureza e teor estimado de um veio antes de iniciar a escavação.
    3. Mapear direção de filão mineral a partir de amostras superficiais.
  - `↳` **`158` — Pedreiro & Alvenaria** *(FOR · média · ofício)*
    1. Talhar bloco de pedra bruta em bloco regular de construção com cinzel e marreta.
    2. Assentar segmento de muro, pilar ou piso de pedra com argamassa.
    3. Reparar seção danificada de estrutura de alvenaria restaurando integridade.
- **`157` — Corte de Madeira** *(FOR · fácil · ativa)*
  1. Abater árvore ou cortar tronco com machado de lenhador obtendo toras.
  2. Processar tora bruta em pranchas ou lenha aproveitável sem desperdício excessivo.
  3. Coletar madeira densa ou especial (carvalho antigo, madeira do Labirinto) mantendo integridade das fibras.
- **`159` — Fundição de Aço** *(INT · fácil · ofício)*
  1. Fundir minério de ferro com carvão em fornalha produzindo lingote de ferro/aço.
  2. Controlar temperatura e proporção de carbono para obter liga de aço de maior qualidade.
  3. Reciclar sucata metálica compatível em lingotes reutilizáveis.
  - `↳` **`160` — Fundição de Lythinium** *(INT · média · ofício)*
    1. Fundir minério de lythinium em fornalha adequada produzindo lingote estável.
    2. Refinar impurezas de lythinium bruto elevando a pureza da barra resultante.
    3. Preparar liga controlada de aço-lythinium sem perda de propriedades.
  - `↳` **`161` — Fundição de Irídio** *(INT · difícil · ofício)*
    1. Fundir minério de irídio em alta temperatura obtendo lingote íntegro.
    2. Controlar resfriamento de barra de irídio evitando fissuras estruturais.
    3. Ligar irídio com metal base mantendo densidade e resistência.
  - `↳` **`162` — Fundição de Mithril** *(INT · muito difícil · ofício)*
    1. Fundir minério de mithril em forja de alta capacidade sem volatilizar o metal.
    2. Purificar lingote de mithril atingindo grau próprio para forja de equipamento de elite.
    3. Estabilizar fluxo mágico-material durante vazamento de mithril no molde.
  - `↳` **`176` — Vidraçaria** *(DES · média · ofício)*
    1. Fundir areia sílica em forno soprando frascos alquímicos ou ampolas utilizáveis.
    2. Fabricar lente ou painel de vidro transparente com baixa distorção.
    3. Temperar recipiente de vidro para suportar reagentes corrosivos ou choque térmico.
- **`163` — Forja de Lâminas** *(DES · média · ofício)*
  1. Forjar lâmina (adaga, espada 1M ou sabre) em bigorna a partir de lingotes aquecidos.
  2. Equilibrar centro de massa e espiga de uma espada durante o acabamento de forja.
  3. Forjar lâmina em metal superior (lythinium/mithril) preservando propriedades do material.
  - `↳` **`164` — Forja de Armas de Impacto** *(FOR · média · ofício)*
    1. Forjar cabeça de maça, martelo de guerra ou machado pesado em bigorna.
    2. Encabar e reforçar arma de impacto garantindo durabilidade sob golpes pesados.
    3. Forjar peça maciça de impacto com metal de alta densidade (ex.: irídio).
  - `↳` **`167` — Têmpera & Afiação** *(INT · difícil · ofício)*
    1. Executar ciclo de têmpera (aquecimento + banho em óleo/água) elevando dureza/qualidade de lâmina recém-forjada.
    2. Afiar lâmina desgastada em pedra de amolar restaurando fio e bônus de corte.
    3. Executar revenimento controlado removendo fragilidade de peça superaquecida.
- **`165` — Armeiro — Placas** *(INT · difícil · ofício)*
  1. Forjar e moldar peça de armadura de placas (peitoral, elmo ou greva) em bigorna.
  2. Articular juntas e rebites de armadura de placas reduzindo penalidade de mobilidade.
  3. Reforçar placa metálica com camada adicional ou liga superior.
  - `↳` **`166` — Armeiro — Malhas & Escudos** *(INT · média · ofício)*
    1. Montar cota de malha ou coifa entrelaçando anéis metálicos forjados.
    2. Construir escudo reforçado (madeira + aro metálico + umbo) pronto para combate.
    3. Substituir elos rompidos em malha danificada restaurando integridade.
  - `↳` **`168` — Reparo de Campo** *(DES · média · ofício)*
    1. Executar reparo emergencial em arma ou armadura danificada usando kit portátil fora da forja.
    2. Restaurar durabilidade mínima de escudo rachado durante acampamento no Labirinto.
    3. Ajustar correias, cabos ou rebites soltos impedindo quebra iminente do item.
- **`169` — Carpintaria** *(DES · fácil · ofício)*
  1. Construir item simples de madeira (baú, porta, mobiliário ou cabo de ferramenta) em bancada.
  2. Encaixar junções de madeira estrutural (viga, escada ou caixa reforçada).
  3. Reparar estrutura ou objeto de madeira danificado.
  - `↳` **`170` — Construção Naval** *(INT · difícil · ofício)*
    1. Montar seção de casco, quilha ou remo reforçado para embarcação.
    2. Calafetar juntas de casco garantindo estanqueidade contra entrada de água.
    3. Reparar avaria em casco ou mastro de barco atracado.
  - `↳` **`171` — Fabricação de Arcos & Flechas** *(DES · média · ofício)*
    1. Talhar e encordoar arco curto ou arco longo a partir de madeira selecionada.
    2. Montar lote de flechas ou virotes (haste + ponta + emplumação) balanceados.
    3. Ajustar tensão de arco composto ou substituir corda desgastada.
  - `↳` **`177` — Cerâmica & Olaria** *(DES · fácil · ofício)*
    1. Modelar argila em torno/bancada formando jarro, tigela ou vaso de cultivo.
    2. Queimar peças de argila em forno cerâmico sem rachaduras.
    3. Esmaltar recipiente cerâmico para impermeabilização contra líquidos ou reagentes.
- **`172` — Engenharia Mecânica** *(INT · difícil · ofício)*
  1. Montar mecanismo funcional com engrenagens, molas ou alavancas (ex.: gatilho de besta ou relógio).
  2. Diagnosticar e consertar mecanismo travado (ponte levadiça, comporta ou autômato simples).
  3. Construir componente de precisão (roldana, válvula ou mola calibrada) em bancada.
  - `↳` **`173` — Engenharia de Cerco & Demolição** *(INT · difícil · ofício)*
    1. Montar ou calibrar máquina de cerco (balista, aríete ou catapulta) em campo.
    2. Identificar ponto estrutural frágil de muralha, pilar ou ponte para demolição eficiente.
    3. Posicionar carga ou cunha de demolição derrubando obstáculo estrutural com precisão.
  - `↳` **`254` — Fortificação de Campo & Barricadas** *(INT · média · ofício)*
    1. Erguer barricada, paliçada ou estacas defensivas em corredor/tile bloqueando avanço inimigo.
    2. Reforçar porta ou janela existente aumentando sua resistência a arrombamento.
    3. Montar posição elevada ou cobertura improvisada para defesa de acampamento.
- **`174` — Serralheria & Fechaduras** *(DES · média · ofício)*
  1. Fabricar fechadura funcional e chave correspondente em bancada.
  2. Instalar fechadura em porta ou baú sem folga estrutural.
  3. Fazer cópia funcional de chave a partir de molde ou original.
  - `↳` **`175` — Cofres & Blindagem** *(INT · difícil · ofício)*
    1. Construir cofre metálico com mecanismo multipino ou trava combinada.
    2. Instalar revestimento blindado ou contra-medida anti-arrombamento em baú/cofre.
    3. Reforçar porta de câmara-forte contra impacto e corrosão.
- **`178` — Lapidação de Pedras Mágicas** *(DES · difícil · ofício)*
  1. Lapidar gema ou pedra mágica bruta elevando sua clareza e capacidade de carga sem estilhaçá-la.
  2. Facetar pedra mágica para formato específico (foco arcano, prisma ou engaste).
  3. Avaliar plano de clivagem de cristal instável antes do corte.
  - `↳` **`179` — Joalheria & Engaste de Artefatos** *(DES · muito difícil · ofício)*
    1. Confeccionar aro, amuleto ou moldura em metal precioso com encaixe de precisão.
    2. Engastar pedra mágica lapidada em joia ou arma mantendo condução estável.
    3. Reparar engaste frouxo de artefato sem descarregar ou danificar a gema.
- **`256` — Desmontagem & Sucata (Salvage)** *(INT · fácil · ofício)*
  1. Desmontar equipamento quebrado ou obsoleto recuperando componentes úteis (metal, couro, molas).
  2. Extrair peças intactas de armadilha desarmada ou destroço de constructo.
  3. Triar pilha de sucata separando materiais reutilizáveis de rejeito.
  - `↳` **`257` — Gambiarra & Engenharia Improvisada** *(INT · difícil · ofício)*
    1. Montar ferramenta, arma ou dispositivo funcional temporário a partir de sucata heterogênea.
    2. Executar ponte/reparo improvisado em mecanismo quebrado sem a peça original, fazendo-o operar.
    3. Adaptar componente de um sistema (ex.: mola de armadilha) para substituir peça faltante em outro.

## 9. Alquimia, Química Material & Medicina (`chemistry_medicine`)

- **`180` — Alquimia de Água Mágica** *(INT · muito difícil · ofício)*
  1. Destilar e sintetizar frasco de Água Mágica (poção curativa/restauradora) em bancada alquímica.
  2. Concentrar solução de Água Mágica elevando potência sem coagular o reagente.
  3. Estabilizar frasco de Água Mágica para evitar degradação durante transporte prolongado.
  - `↳` **`181` — Antídotos de Venenos** *(INT · difícil · ofício)*
    1. Preparar antídoto específico a partir de amostra de toxina e ervas neutralizantes.
    2. Sintetizar antídoto de amplo espectro capaz de reduzir múltiplos venenos comuns.
    3. Testar eficácia de reagente neutralizante contra amostra de veneno em bancada.
  - `↳` **`182` — Antídotos de Miasma** *(INT · difícil · ofício)*
    1. Sintetizar tônico ou inalante anti-miasma que reduza acúmulo de corrupção da borda cinza.
    2. Preparar solução depurativa para limpar resíduos de miasma em personagem exposto.
    3. Refinar reagente resistente a miasma para prolongar duração do filtro protetor.
  - `↳` **`199` — Farmacologia & Herbalismo** *(INT · difícil · ofício)*
    1. Preparar cataplasma, ungüento ou infusão medicinal a partir de ervas coletadas.
    2. Formular estimulante ou analgésico controlado com dosagem segura sem efeito tóxico.
    3. Extrair princípio ativo puro de planta rara por maceração ou destilação.
- **`183` — Toxicologia & Venenos** *(INT · difícil · ofício)*
  1. Destilar veneno funcional (paralisante, corrosivo ou letal) a partir de glândulas ou plantas tóxicas.
  2. Aplicar veneno em lâmina ou ponta de flecha sem se auto-intoxicar.
  3. Identificar composição e origem de veneno em amostra líquida ou resíduo de arma.
- **`184` — Química Material — Óleos & Incendiários** *(INT · difícil · ofício)*
  1. Sintetizar frasco de óleo inflamável ou mistura incendiária estável em bancada.
  2. Preparar óleo lubrificante ou impermeabilizante aplicado a arma/mecanismo.
  3. Formular mistura incendiária adesiva que queime mesmo em superfície úmida.
  - `↳` **`185` — Sais & Condutores Elétricos** *(INT · difícil · ofício)*
    1. Preparar solução salina ou pó condutor que amplifique condução elétrica em tile/alvo.
    2. Sintetizar composto isolante ou capacitor químico rudimentar para bancada/armadilha.
    3. Aplicar revestimento condutor em alvo ou superfície validando aumento de condução em teste.
  - `↳` **`186` — Ácidos & Corrosivos** *(INT · difícil · ofício)*
    1. Destilar frasco de ácido corrosivo capaz de degradar metal, fechadura ou armadura.
    2. Preparar solução corrosiva controlada para gravação em metal sem destruir o recipiente.
    3. Aplicar ácido sobre trava ou obstáculo metálico reduzindo sua integridade estrutural.
  - `↳` **`187` — Fumaças & Gases** *(INT · difícil · ofício)*
    1. Fabricar bomba de fumaça densa capaz de bloquear linha de visão em área-alvo.
    2. Sintetizar frasco de gás irritante ou sonífero vedado sem vazamento acidental.
    3. Calibrar tempo de dispersão e densidade de mistura fumígena em teste.
  - `↳` **`188` — Resinas & Selantes** *(INT · média · ofício)*
    1. Preparar resina adesiva ou breu selante a partir de seiva e solventes.
    2. Vedar recipiente alquímico, junta de barco ou fenda estrutural impedindo vazamento.
    3. Aplicar resina aderente em superfície/projétil para fixação ou contenção.
  - `↳` **`189` — Neutralização de Marcas** *(INT · média · ativa)*
    1. Aplicar reagente neutralizante sobre superfície coberta por óleo, ácido ou veneno limpando o tile.
    2. Desativar resíduo químico perigoso em equipamento ou pele antes de causar dano secundário.
    3. Identificar o neutralizador correto para uma marca química desconhecida e aplicá-lo com sucesso.
  - `↳` **`258` — Explosivos & Detonadores** *(INT · muito difícil · ofício)*
    1. Sintetizar carga explosiva estável (pólvora/composto reativo) em bancada sem detonação prematura.
    2. Montar detonador com pavio ou gatilho de impacto calibrado para tempo/pressão específicos.
    3. Posicionar e detonar carga controlada contra obstáculo ou alvo de teste.
- **`190` — Culinária** *(INT · fácil · ofício)*
  1. Preparar refeição quente a partir de ingredientes crus em fogueira ou fogão sem queimar.
  2. Cozinhar prato nutritivo que conceda bônus temporário de recuperação de stamina/vigor.
  3. Preparar ração completa aproveitando cortes de caça coletados em campo.
  - `↳` **`191` — Conservação & Salga** *(INT · fácil · ofício)*
    1. Salgar, defumar ou desidratar carne/peixe fresco estendendo seu prazo de validade.
    2. Preparar conserva em pote selado própria para expedições longas no Labirinto.
    3. Inspecionar estoque de alimentos separando porções deterioradas antes da contaminação.
  - `↳` **`192` — Cervejaria & Fermentação** *(INT · média · ofício)*
    1. Iniciar e concluir lote de fermentação (cerveja, hidromel ou vinho) em barril com controle de tempo.
    2. Destilar bebida forte ou álcool puro utilizável como base em alquimia e medicina.
    3. Avaliar qualidade e ponto de maturação de barril em fermentação.
- **`193` — Curtume** *(DES · fácil · ofício)*
  1. Limpar e curtir pele bruta em tina transformando-a em couro maleável utilizável.
  2. Tratar couro de criatura rara (escamoso ou resistente) preservando suas propriedades.
  3. Endurecer couro fervido/tratado para uso em peças de proteção.
- **`194` — Costura & Alfaiataria** *(DES · fácil · ofício)*
  1. Costurar peça de vestuário ou bolsa a partir de tecido ou couro curtido.
  2. Remendar roupa ou equipamento têxtil rasgado restaurando durabilidade.
  3. Confeccionar traje sob medida ou uniforme com bolsos funcionais.
  - `↳` **`195` — Tecelagem Reforçada** *(DES · média · ofício)*
    1. Produzir tecido acolchoado (gambeson) ou trama reforçada resistente a cortes.
    2. Entrelaçar fibras especiais (seda de criatura, fios metálicos) em peça de proteção leve.
    3. Reforçar forro interno de armadura reduzindo desconforto e dano por impacto.
- **`196` — Primeiros Socorros** *(INT · fácil · ativa)*
  1. Aplicar bandagem em personagem ferido estancando sangramento ativo e restaurando vida básica.
  2. Limpar e enfaixar ferimento em combate/pós-combate prevenindo infecção.
  3. Aplicar tala improvisada em membro lesionado reduzindo penalidade de movimento.
  - `↳` **`197` — Diagnóstico Médico** *(INT · difícil · ativa)*
    1. Examinar paciente via ação médica identificando condição oculta (veneno específico, doença ou fratura interna).
    2. Determinar gravidade exata de múltiplos ferimentos e priorizar ordem de tratamento (triagem).
    3. Avaliar eficácia ou contraindicação de remédio/antídoto para o quadro atual do paciente.
  - `↳` **`200` — Tratamento de Queimaduras & Choque** *(INT · média · ativa)*
    1. Tratar personagem com queimadura ativa usando compressa/ungüento reduzindo dano residual.
    2. Reverter estado de choque térmico ou choque traumático restaurando recuperação normal.
    3. Prestar atendimento pós-descarga elétrica ou explosão estabilizando sinais vitais.
  - `↳` **`201` — Estabilização de Caídos** *(INT · média · ativa)*
    1. Intervir sobre aliado em estado de desmaio/knockout interrompendo progressão de morte ou perda de carga.
    2. Reanimar aliado caído para estado consciente mínimo seguro para evacuação.
    3. Executar estabilização sob pressão de combate sem interromper o procedimento.
- **`198` — Cirurgia** *(INT · muito difícil · ativa)*
  1. Extrair projétil alojado (ponta de flecha/estilhaço) de paciente usando instrumentos cirúrgicos sem agravar sangramento.
  2. Suturar ferimento profundo ou reduzir fratura grave restaurando capacidade plena do membro.
  3. Executar intervenção cirúrgica de emergência em paciente sob risco crítico com sucesso.

## 10. Fauna, Montarias & Logística (`fauna_logistics`)

- **`202` — Doma de Montarias** *(INT · média · ativa)*
  1. Acalmar e domar criatura montável selvagem (cavalo, lhama ou ostard) até aceitar sela/comando.
  2. Reduzir agitação de montaria assustada em campo recuperando obediência.
  3. Treinar montaria recém-domada para responder ao comando básico de seguir e aguardar.
  - `↳` **`203` — Doma de Feras de Combate** *(VON · difícil · ativa)*
    1. Submeter e vincular fera agressiva (lobo, felino ou criatura de combate) mantendo controle de vontade.
    2. Manter obediência de fera domada ao comandar ataque e recuo durante combate real.
    3. Impedir que fera domada entre em frenesi ao sofrer dano pesado.
  - `↳` **`204` — Adestramento de Guarda** *(INT · média · passiva)*
    1. Instruir animal domado a patrulhar ou vigiar perímetro emitindo alerta na aproximação de intruso.
    2. Comandar animal de guarda para defender aliado ou acampamento contra agressor.
    3. Fazer animal de guarda reter intruso sem atacar aliados autorizados.
  - `↳` **`205` — Adestramento de Caça & Rastreio** *(INT · média · passiva)*
    1. Fornecer pista/odor a animal adestrado para que localize direção de presa ou alvo oculto.
    2. Coordenar perseguição com cão/fera de caça acuando presa em terreno aberto.
    3. Comandar animal de caça para recolher presa abatida ou apontar criatura camuflada.
  - `↳` **`212` — Falcoaria & Aves Mensageiras** *(INT · difícil · ativa)*
    1. Enviar ave mensageira treinada com bilhete entre dois pontos/pombais conhecidos.
    2. Lançar ave de rapina em voo de reconhecimento revelando ameaças em área aberta.
    3. Comandar ave treinada para distrair ou fustigar alvo à distância.
- **`206` — Equitação — Cavalos** *(DES · média · passiva)*
  1. Cavalgar em galope contínuo mantendo controle em curvas e terreno irregular.
  2. Saltar obstáculo baixo montado em cavalo sem desmontar involuntariamente.
  3. Manter-se na sela quando o cavalo sofre susto, impacto ou mudança brusca de direção.
  - `↳` **`207` — Equitação — Lhamas & Ostards** *(DES · média · passiva)*
    1. Conduzir lhama ou ostard por terreno acidentado, declive ou túnel largo mantendo estabilidade.
    2. Controlar arrancada rápida de ostard em perseguição ou fuga.
    3. Manter controle de lhama/ostard sob estresse ambiental (ruído ou cheiro de predador).
  - `↳` **`210` — Ferrador & Arreios** *(DES · fácil · ofício)*
    1. Forjar/ajustar ferraduras e aplicá-las em montaria melhorando tração ou velocidade.
    2. Confeccionar ou reparar sela, rédeas ou alforjes em bancada.
    3. Ajustar arreios de carga distribuindo peso corretamente para evitar fadiga no animal.
- **`208` — Logística de Bestas de Carga** *(INT · fácil · passiva)*
  1. Carregar besta de carga (mula, cavalo de carga ou lhama) até alta capacidade mantendo velocidade de marcha.
  2. Conduzir múltiplas bestas de carga em comboio por trajeto com obstáculos sem dispersão.
  3. Balancear ração, água e peso entre animais de carga durante deslocamento longo.
  - `↳` **`209` — Gestão de Caravanas** *(INT · média · social)*
    1. Organizar roteiro, escolta e manifesto de carga de uma caravana entre dois pontos comerciais.
    2. Resolver incidente logístico de rota (bloqueio, pedágio ou reposição de suprimentos) mantendo entrega no prazo.
    3. Coordenar divisão de custos e lucros de expedição comercial com condutores/escoltas.
- **`211` — Veterinária** *(INT · difícil · ativa)*
  1. Tratar ferimento ou sangramento de montaria/fera domada usando bandagem ou medicamento veterinário.
  2. Curar intoxicação, doença ou fadiga severa em animal de carga ou combate.
  3. Estabilizar animal gravemente ferido impedindo sua perda permanente.
- **`213` — Trato & Pactos com Homens-Fera** *(INT · média · social)*
  1. Conduzir abordagem pacífica com enclave ou representante Homem-Fera respeitando seus códigos culturais.
  2. Negociar troca comercial, passagem segura ou informação com Homens-Fera.
  3. Firmar ou honrar pacto de cooperação temporária com grupo de Homens-Fera.

## 11. Forense, Erudição & Línguas (`forensics_lore`)

- **`214` — Leitura de Pedra-Fragmento** *(INT · difícil · ativa)*
  1. Examinar Pedra-Fragmento ou inscrição antiga decifrando instrução, aviso ou registro de lore.
  2. Extrair pista funcional (localização, senha ou receita) de fragmento parcialmente erodido.
  3. Comparar dois fragmentos distintos reconstruindo texto contínuo.
- **`215` — Investigação de Cena** *(INT · difícil · ativa)*
  1. Examinar cena de combate ou crime coletando evidências (arma provável, direção de fuga, tempo decorrido).
  2. Reconstruir sequência de eventos a partir de múltiplos indícios em uma sala.
  3. Detectar tentativa de adulteração ou plantio de evidência em uma cena.
  - `↳` **`216` — Autópsia & Patologia** *(INT · difícil · ativa)*
    1. Examinar cadáver determinando causa exata da morte (tipo de arma, veneno, magia ou miasma).
    2. Estimar janela de tempo desde o óbito e identificar ferimentos pré ou pós-morte.
    3. Extrair amostra patológica ou resíduo de toxina de cadáver para análise posterior.
  - `↳` **`221` — Perícia & Autenticação** *(INT · difícil · ativa)*
    1. Inspecionar documento, contrato ou selo determinando se é autêntico ou falsificado.
    2. Autenticar obra de arte, relíquia ou item histórico verificando sinais de época e autoria.
    3. Identificar alteração recente de tinta, rasura ou substituição de lacre em documento.
- **`217` — Caligrafia** *(DES · média · ofício)*
  1. Redigir pergaminho, carta formal ou registro legível e padronizado com pena e tinta.
  2. Transcrever texto técnico ou fórmula arcana sem erros de cópia.
  3. Produzir documento ornamentado de alto valor estético/formal.
  - `↳` **`218` — Selos de Autoridade** *(DES · difícil · ofício)*
    1. Gravar matriz de sinete ou aplicar lacre de cera oficial com selo nítido em documento.
    2. Registrar e emitir salvo-conduto ou credencial com marca de autoridade reconhecível.
    3. Verificar integridade de selo oficial intacto antes da abertura de despacho.
  - `↳` **`223` — Encadernação & Livros** *(DES · fácil · ofício)*
    1. Encadernar conjunto de pergaminhos em tomo durável com capa de couro/madeira.
    2. Restaurar páginas soltas ou capa danificada de livro antigo preservando o texto.
    3. Confeccionar grimório ou caderno de registro com papel tratado.
- **`219` — Falsificação de Documentos** *(INT · difícil · ofício)*
  1. Produzir cópia falsificada de passe, escritura ou contrato imitando caligrafia de referência.
  2. Alterar cláusula, valor ou data em documento existente sem deixar rasura visível.
  3. Fazer documento falsificado passar por inspeção rotineira de guarda ou escrivão.
  - `↳` **`220` — Falsificação de Selos** *(DES · muito difícil · ofício)*
    1. Replicar matriz de sinete a partir de impressão observada e gerar lacre falsificado.
    2. Remover e reaplicar lacre de cera original em outro documento sem fraturá-lo.
    3. Fazer selo falsificado resistir a exame visual básico de autenticidade.
- **`222` — Criptografia & Cifras** *(INT · difícil · ativa)*
  1. Cifrar mensagem com chave ou método conhecido gerando texto codificado válido.
  2. Decifrar mensagem criptografada usando chave ou análise de padrões/frequência.
  3. Detectar mensagem oculta (esteganografia ou acróstico) dentro de texto aparentemente comum.
- **`224` — Crônica & Arquivística** *(INT · média · social)*
  1. Registrar relato estruturado de evento do mundo (expedição, crise ou batalha) em arquivo/crônica.
  2. Pesquisar em biblioteca ou arquivo localizando registro específico relevante à investigação.
  3. Indexar e cruzar duas fontes documentais identificando contradição ou lacuna histórica.
  - `↳` **`225` — História de Rafdonia** *(INT · média · social)*
    1. Contextualizar monumento, distrito ou evento passado de Rafdonia em teste de conhecimento.
    2. Identificar precedente histórico relevante para disputa política ou territorial atual.
    3. Reconhecer origem e era de artefato ou edificação histórica da ilha.
  - `↳` **`226` — Heráldica & Linhagens** *(INT · média · social)*
    1. Identificar casa nobre, clã ou ordem militar a partir de brasão, estandarte ou sinete.
    2. Traçar vínculo de linhagem ou aliança entre figuras políticas durante análise social.
    3. Detectar erro heráldico ou reivindicação ilegítima de título em documento/escudo.
  - `↳` **`227` — Arqueologia de Ruínas** *(INT · difícil · ativa)*
    1. Escavar ou extrair relíquia de sítio em ruínas sem danificar o artefato.
    2. Interpretar planta arquitetônica ou função original de câmara antiga prevendo mecanismos/passagens.
    3. Datar e classificar estrato de ruína associando-o a uma civilização específica.
  - `↳` **`228` — Teologia & Cultos** *(INT · média · social)*
    1. Identificar símbolo religioso, ritual ou dogma de templo oficial ou culto clandestino.
    2. Prever protocolo adequado ou tabu ao interagir com clero ou santuário.
    3. Analisar texto litúrgico ou altar profano identificando a entidade venerada.
- **`229` — Línguas & Dialetos** *(INT · difícil · social)*
  1. Traduzir trecho escrito ou falado em idioma/dialeto estrangeiro para a língua comum.
  2. Conduzir diálogo básico com falante de outro idioma sem intérprete.
  3. Identificar origem regional de interlocutor pelo sotaque ou escolha vocabular.
- **`259` — Leitura & Estudo (Erudição)** *(INT · média · passiva)*
  1. Concluir sessão de leitura de livro técnico/tratado extraindo conhecimento ou bônus de estudo.
  2. Consultar tomo de referência antes de tarefa complexa obtendo modificador favorável.
  3. Resumir ou anotar capítulo de livro novo em caderno pessoal de estudos.

## 12. Política, Direito, Economia & Artes (`social_politics`)

- **`230` — Diplomacia** *(INT · difícil · social)*
  1. Mediar conflito entre dois NPCs ou facções reduzindo hostilidade em teste social.
  2. Negociar acordo formal (trégua, salvo-conduto ou cooperação) obtendo termos favoráveis.
  3. Desescalar abordagem hostil antes do início de combate usando proposta diplomática.
  - `↳` **`233` — Oratória & Persuasão** *(VON · média · social)*
    1. Convencer interlocutor neutro a aceitar pedido razoável ou mudar de posição em diálogo.
    2. Proferir discurso breve para pequeno grupo elevando moral ou adesão a uma causa.
    3. Sustentar argumentação persuasiva em assembleia ou audiência pública.
- **`231` — Etiqueta & Nobreza** *(INT · fácil · social)*
  1. Conduzir saudação e conversa formal em ambiente nobre ou oficial sem cometer gafe.
  2. Redigir ou responder convite/correspondência protocolar conforme a hierarquia do destinatário.
  3. Obter acesso a evento ou audiência restrita demonstrando domínio das normas de corte.
- **`232` — Lábia** *(INT · média · social)*
  1. Contar história plausível ou desculpa improvisada que convença guarda/NPC em abordagem rápida.
  2. Distrair interlocutor com conversa envolvente desviando sua atenção de outro evento.
  3. Obter informação sensível indiretamente por meio de conversa casual conduzida.
- **`234` — Intimidação** *(VON · média · social)*
  1. Coagir alvo em posição desfavorável a recuar, entregar item ou revelar informação.
  2. Projetar ameaça física ou de autoridade que force desistência de inimigo hesitante.
  3. Encerrar provocação em taverna ou rua sem precisar iniciar combate.
- **`235` — Detectar Mentiras** *(INT · difícil · social)*
  1. Identificar afirmação falsa ou omissão deliberada durante diálogo com interlocutor.
  2. Contestar inconsistência lógica em relato de testemunha ou suspeito.
  3. Detectar blefe durante negociação comercial ou acordo de risco.
  - `↳` **`236` — Linguagem Corporal** *(INT · difícil · social)*
    1. Avaliar estado emocional oculto (medo, hostilidade iminente ou nervosismo) de NPC via observação.
    2. Perceber sinal sutil de que um interlocutor está prestes a sacar arma ou fugir.
    3. Identificar comunicação silenciosa (olhares/gestos) entre dois cúmplices no ambiente.
  - `↳` **`237` — Interrogatório** *(INT · média · social)*
    1. Conduzir sessão de perguntas estruturada com suspeito detido extraindo informação verificável.
    2. Pressionar contradição em depoimento levando o interrogado a admitir fato oculto.
    3. Obter cooperação de informante relutante combinando pressão e barganha.
- **`238` — Espionagem & Boatos** *(INT · média · social)*
  1. Coletar rumor atual e acionável sobre eventos, preços ou facções em pontos de encontro.
  2. Plantar boato direcionado em rede social local alterando percepção pública sobre um alvo.
  3. Recrutar ou consultar informante obtendo relatório sobre movimentação de facção rival.
- **`239` — Comércio & Barganha** *(INT · média · social)*
  1. Negociar desconto na compra ou ágio na venda de mercadoria com mercador NPC.
  2. Fechar transação de escambo equilibrada sem uso de moeda direta.
  3. Identificar margem de arbitragem comprando item em distrito de oferta e vendendo em distrito de demanda.
  - `↳` **`240` — Avaliação de Pedras & Metais** *(INT · média · ativa)*
    1. Avaliar pureza, quilate e valor de mercado de gema ou lingote metálico.
    2. Detectar metal adulterado ou gema sintética/trincada antes da compra.
    3. Classificar lote misto de pedras brutas por faixa de valor.
  - `↳` **`241` — Avaliação de Armas & Artefatos** *(INT · média · ativa)*
    1. Inspecionar arma ou armadura estimando qualidade de forja, material e valor justo.
    2. Identificar propriedade especial, desgaste oculto ou origem de artefato antes de negociar.
    3. Distinguir réplica decorativa de peça de combate funcional.
  - `↳` **`242` — Leilão & Partilha de Saque** *(INT · média · social)*
    1. Conduzir ou participar de leilão arrematando item abaixo do valor de avaliação ou maximizando lance de venda.
    2. Calcular e executar partilha justa de saque de expedição entre membros de um grupo sem conflito.
    3. Avaliar lances concorrentes identificando blefe ou limite de orçamento em leilão.
  - `↳` **`243` — Contabilidade** *(INT · média · social)*
    1. Registrar livro-caixa de receitas, despesas e estoque de loja ou guilda fechando o balanço.
    2. Auditar livro contábil de terceiros identificando erro de lançamento ou desvio de caixa.
    3. Projetar fluxo de caixa e ponto de equilíbrio de uma operação comercial ou expedição.
  - `↳` **`244` — Tributação & Câmbio** *(INT · difícil · social)*
    1. Calcular imposto devido sobre remessa comercial ou ganho de expedição conforme alíquota local.
    2. Executar operação de câmbio entre moedas/títulos aproveitando taxa favorável sem perda.
    3. Identificar isenção legal ou enquadramento tributário reduzindo custo fiscal de operação.
- **`245` — Direito Criminal** *(INT · difícil · social)*
  1. Enquadrar infração observada segundo as leis de Rafdonia determinando pena ou procedimento aplicável.
  2. Apresentar defesa ou acusação estruturada em audiência influenciando veredito ou fiança.
  3. Contestar abordagem ou apreensão irregular invocando regra processual válida.
  - `↳` **`246` — Direito Contratual & Comercial** *(INT · difícil · social)*
    1. Redigir contrato vinculante (expedição, empréstimo ou fornecimento) com cláusulas claras de multa e entrega.
    2. Revisar contrato proposto identificando cláusula abusiva ou brecha oculta antes da assinatura.
    3. Executar cobrança formal ou arbitragem de quebra contratual perante autoridade.
- **`248` — Liderança de Expedição** *(VON · média · social)*
  1. Emitir ordem tática ou de reagrupamento para grupo de expedição sob estresse mantendo coesão.
  2. Restaurar moral de companheiro abalado após perda ou susto no Labirinto.
  3. Conduzir grupo através de decisão crítica sob limite de tempo mantendo obediência ao plano.
  - `↳` **`247` — Administração de Coletivo & Guilda** *(INT · difícil · social)*
    1. Alocar membros, tarefas e recursos de uma guilda/coletivo concluindo meta periódica.
    2. Resolver disputa interna entre membros preservando estabilidade do coletivo.
    3. Gerenciar manutenção de sede, taxas e contratos ativos da organização.
- **`249` — Música & Artes de Taverna** *(DES · fácil · social)*
  1. Executar apresentação musical ou recitação com instrumento em taverna gerando reação positiva e gorjetas.
  2. Entoar melodia cadenciada em acampamento acelerando recuperação de moral/fadiga do grupo.
  3. Acompanhar outro artista em dueto ou improvisar verso sobre evento recente.
  - `↳` **`261` — Presença, Teatralidade & Fama Pública** *(VON · média · social)*
    1. Executar entrada marcante ou anúncio público em praça/taverna elevando visibilidade e reputação.
    2. Dramatizar relato de feito no Labirinto maximizando impacto sobre plateia ou cronistas.
    3. Gerenciar postura pública durante crise ou rumor protegendo a própria fama.
- **`260` — Cuidado, Aparência & Manutenção de Vestes** *(VON · fácil · passiva)*
  1. Limpar sangue, lama ou fuligem das vestes e cuidar da aparência antes de interação social, removendo penalidade.
  2. Aplicar manutenção preventiva em traje formal ou capa preservando apresentação e bônus social.
  3. Manter asseio e postura apresentável após viagem longa garantindo boa primeira impressão.
