# RFC-0041: Escala Corporal, Sentidos Autoritativos e Verbos Físicos Universais (pt-BR)

* **Status:** Accepted (2026-12-21)

* **Amends:** [RFC-0014](0014-mobiles-in-view.md) §1 e §2 (quem está longe, no escuro, chega como silhueta), [RFC-0016](0016-names-paperdolls-status.md) §2 e §3 (a silhueta não tem nome nem paperdoll)

* **Amended by:** [RFC-0066](0066-field-of-view.md) (§2: com `field_of_view` ligado, quem não é visto não chega nem como silhueta), [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §1 (§2: os sentidos leem subatributos), [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §6 (§1: o tamanho que cada essência dá vai para `data/essences.toml`), [RFC-0060](0060-six-races-and-divergent-growth-systems.md) §1 (§1: os tamanhos passam a ser os das seis raças)

* **Owner:** `uo-types`, `uo-protocol`, `uo-ecsr`, `uo-world`, `dss-client`

* **Depends on:** RFC-0001 (ECSR), RFC-0004 (projeção cliente/servidor), RFC-0008 (op-log e replay), RFC-0017 (cliente do shard e capacidades), RFC-0018 (mentes e `ObservationDigest`), RFC-0033 (Rafdonia e Labirinto), RFC-0040 (`NarrowPassage` declarativo)

## Context

Em *Dungeon and Stone* e no núcleo tátil de Ultima Online, tamanho físico, percepção imperfeita e interações corporais criam identidade de classe e tensão tática sem recorrer a árvores de habilidades rígidas ou à duplicação massiva de sprites MUL/UOP.

Este documento fixa três contratos transversais entre servidor (`ds-shard/dss`) e cliente (`ds-shard/dss-client`): escala corporal, sentidos filtrados no servidor e verbos físicos universais.

## Decision

### 1. Escala Corporal (`BodyScale`) sem Duplicar Sprites

> Emendada por [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §6, aceita em 2026-12-30, ainda não feita: o tamanho que cada essência dá vai para `data/essences.toml`.

> Emendada por [RFC-0060](0060-six-races-and-divergent-growth-systems.md) §1, aceita em 2026-12-30, ainda não feita: os tamanhos passam a ser os das seis raças.

* **Componente:** `BodyScale(u16)` no intervalo `50..=250` (percentual; padrão `100`), persistido em `WorldSnapshot` e no op-log (`uo-db`).
* **Projeção de rede (capability-gated):** a negociação de capacidade permanece em `0xBF 0x4E54` (bit **8**, `BODY_SCALE`, RFC-0017); as atualizações por móbile trafegam em **`0xBF 0x4E55`** (`BODY_SCALE_SUBCOMMAND`, 11 bytes BE: `serial: 4B`, `scale_pct: 2B`). Clientes clássicos sem o bit continuam funcionando sem alteração.
* **Cliente (`dss-client`):** escala o corpo do móbile e todos os layers vestíveis a partir do **pivô nos pés**, usando shader *sharp bilinear* em escalas fracionárias.
* **Regras autoritativas no servidor:** o peso do corpo cresce com o quadrado de `BodyScale` e o ruído (§2), em proporção direta. O alcance corpo a corpo e a `NarrowPassage` (1–2 tiles, RFC-0040) dependem da categoria abaixo. Além do tile vizinho, o golpe só alcança quem está à vista: um braço longo não atravessa parede. Quem cresce dentro de uma passagem estreita continua a andar nela e consegue sair.
* **Onde há passagens:** quando um ciclo começa e as do 1º andar mudam, o shard marca as novas (`SetNarrowPassages`, código 352, logo depois de `StartLabyrinthCycle`). O gigante que esbarra numa delas lê uma vez que é grande demais para passar. Um mundo salvo no meio de um ciclo por uma versão anterior só as tem a partir do próximo.
* **Categorias de tamanho (decisão do dono de 2026-12-24: várias; os limites são provisórios):**

  | Categoria (`SizeCategory`) | `BodyScale` | Alcance corpo a corpo | Passa por `NarrowPassage` |
  | :--- | :--- | :--- | :--- |
  | Miúdo (`Tiny`) | 50–74 | 1 | sim |
  | Pequeno (`Small`) | 75–90 | 1 | sim |
  | Médio (`Medium`) | 91–110 | 1 | sim |
  | Grande (`Large`) | 111–135 | 1 | sim |
  | Gigante (`Giant`) | 136–185 | 2 | não |
  | Colossal (`Colossal`) | 186–250 | 3 | não |

* **De onde vem o tamanho (decisão do dono de 2026-12-24):** qualquer um pode ser grande ou pequeno, pela raça, pelas essências ou por magia.
  * Raça: o corpo de cada raça tem um tamanho próprio (`appearance::racial_size`). Provisório: humano 100, elfo 95, gárgula 120.
  * Essências: cada essência absorvida soma ou tira o seu `size` (`data/labyrinth/floors_1_2.toml`, valores provisórios). A do golem de pedra soma 40 e faz de um humano um gigante. O corpo volta ao que era quando o templo a remove.
  * `ShardState::settle_size` recalcula o total quando o personagem entra no mundo, absorve ou perde uma essência, e grava `SetBodyScale`. Quem absorve ou perde uma essência lê quando muda de categoria.
  * Magia: entra com as escolas de magia, que ainda não existem.

### 2. Sentidos Autoritativos (`Senses`, `NoiseImpulse`, `SensoryCondition`)

> Emendada por [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §1, aceita em 2026-12-30, ainda não feita: os sentidos leem subatributos.

> Alterada pela [RFC-0066](0066-field-of-view.md): antes da nitidez vem a pergunta se a pessoa é vista, pelo cone, pela distância e pelo que está no meio.

O servidor é a única fonte de verdade do que cada ator (jogador ou mente IA) percebe:

* **Visão dividida:** `Senses` separa Alcance ($R_{\max}$) de Nitidez ($R_{\text{sharp}}$). Entre $R_{\text{sharp}}$ e $R_{\max}$, o servidor projeta **silhuetas mascaradas** — nunca enviando detalhes reais para clientes modificados esconderem ou filtrarem depois.
  * Provisório (2026-12-25): a nitidez vem da luz que se tem (`crates/uo-world/src/senses.rs`). De dia ela cobre os 36 tiles da visão; à noite, 24; no cinza do miasma, 16, a menos que se esteja protegido dele; na noite dos andares do Labirinto, 10, que é até onde alcança a luz que cada um leva (RFC-0024 §2). Ainda não há `Senses` por raça ou essência.
  * De uma silhueta vê-se onde está, para onde anda, o corpo, o tamanho, o quanto está ferida e a montaria, tudo em preto. O nome (lê-se "a shape"), a roupa, as armas, a cor da lei e o paperdoll o servidor não manda, nem quem fala quando ela fala.
  * Cada um sempre reconhece a si mesmo, os do seu grupo e os seus bichos.
  * Quem só viu a silhueta de quem cometeu um crime não sabe quem foi (RFC-0038 §6). A vítima sabe.
  * Limite conhecido: o `Serial` da silhueta é o mesmo de sempre, e um cliente modificado liga a silhueta a quem já viu de perto. O corpo de quem morre longe, no escuro, ainda mostra o nome e a roupa.
* **Audição (`NoiseImpulse`):** acopla marcha (`Sneak`/`Walk`/`Run`), peso carregado e `BodyScale` à propagação acústica.
  * Provisório (2026-12-24): quem anda é ouvido a 4 tiles e quem corre ou salta, a 10. Carga cheia soma até 4. O total é multiplicado por `BodyScale` e não passa de 16. Quem dá passos furtivos não faz barulho, nem um fantasma.
  * Sem linha reta até quem ouve, o som dá a volta pelo grafo da RFC-0040 §2, e a distância cai para a parte que a passagem deixa: a acústica da sala (`acoustics_permille`), quando os dois estão nela; a do túnel, da porta ou da grade (`sound_transmission_permille`), quando há uma só passagem entre eles; o produto das duas, entre dois túneis que se cruzam ou dão na mesma sala. Mais longe que isso, é rocha, e nada se ouve.
  * Provisório: uma pilha que fecha a passagem de lado a lado corta pela metade o que ela deixa passar, esteja ou não na linha reta entre os dois. Aberta uma trilha por ela, o som volta a passar inteiro. Onde não há planta (cidades, campo), qualquer obstáculo corta a distância pela metade.
  * Provisório: uma criatura agressiva sem luta que ouve alguém que não vê anda até de onde veio o som, a até 16 tiles do seu território, e ataca quem encontrar (RFC-0020 §5). Ela atende a um som por segundo.
* **Condições sensoriais anti-tédio (`SensoryCondition`):** `Blinded` e `Deafened` são efeitos muito raros, só de magias ou habilidades de nível alto (decisão do dono, 2026-12-25).
  * `Blinded`: bloqueia projeção visual, mas ativa *pings* acústicos diegéticos.
  * `Deafened`: suprime pacotes de som (`0x54`) e fala acima de `3` tiles, preservando gestos/fala próxima em `≤ 3` tiles.
  * `Dazzled`, `Disoriented` e `Concussed`: degradam temporariamente nitidez, orientação ou estabilidade tática.
* **Paridade com IA:** o mesmo filtro sensorial alimenta o `ObservationDigest` entregue às mentes em `uo-mind` (RFC-0018), garantindo simetria epistêmica entre jogadores e NPCs.

### 3. Sete Verbos Físicos Universais (`GameCommand::PerformAction`)

Todas as manobras físicas passam por um único comando logado no op-log (RFC-0008):

* **Fase A (prioridade inicial):**
  * `Throw`: arremessa itens ou móbiles leves (como goblins) conforme `Strength`, `Body`, `BodyScale` e skill `Throwing` (`uo_types::skill_id("Throwing")`) contra `Weight` do alvo; dispara o existente `StimulusKind::Kinetic` em `chemistry.rs` (não há `StimulusKind::Impact`).
  * `Shove`: empurrão direcional com deslocamento e interrupção de cast.
  * `Scrutinize`: inspeção perceptiva focada dentro de alcance e LOS.
* **Fase B:**
  * `Grapple`: imobilização/agarrão condicionado por `BodyScale` e vigor.
    * Provisório: agarra quem está ao alcance do corpo a corpo e à vista, a pé, e não é mais forte (`Strength` × `BodyScale`). Não falha. Não funciona com guarda, com quem ninguém pode ferir nem com quem está caído. Cada um está num agarrão só por vez.
    * Provisório: quem está preso não anda nem salta, mas luta, conjura e empurra. Uma criatura presa ainda vira; um jogador não, porque o `dss-client` não pede passo nenhum enquanto está preso. O agarrão interrompe o que ele estava conjurando.
    * Provisório: custa 15 de vigor ao agarrar e até 8 por segundo, menos quanto mais fraco for o preso. Acaba quando falta vigor, quando quem agarra diz `let go`, ou quando um dos dois sai do tile (um empurrão basta), cai, monta ou sai do jogo.
    * Provisório: vale como ataque para a lei (RFC-0027), e a criatura agarrada que não foge nem está em outra luta revida.
  * `Leap`: salto sobre obstáculos ou brechas validado contra `walk Z` e folga vertical.
    * Provisório: 2 ou 3 tiles, a 5 de vigor por tile; montado ou sobrecarregado (RFC-0025 §2), ninguém salta. Um gigante não salta por cima de uma `NarrowPassage`.
    * Provisório: passa por cima de água, de buraco e do que tem até 10 de altura (cerca, mesa). Parede, janela e quina param o salto, que cai numa superfície a até um passo de altura de onde saiu.
    * Provisório: vale como um passo para o que há no tile de chegada (um portal), e quem salta escondido aparece.
  * `Taunt`: redirecionamento de ameaça/postura nos reflexos de combate.
    * Provisório: a criatura provocada, a até 8 tiles e à vista, larga quem estiver atacando e ataca quem a provocou. Custa 10 de vigor e não falha. Quem provoca escondido aparece.
    * Provisório: não funciona com pessoa, morador, guarda, animal domado nem criatura que foge.
  * `Camp`: montagem de acampamento seguro para logout obrigatório em andares profundos (`4+`).

## Invariants

1. **Anti-cheat epistêmico:** informação suprimida por `Senses` ou `SensoryCondition` jamais sai no fio TCP nem entra no `ObservationDigest`.
2. **Retrocompatibilidade por capacidade:** recursos de renderização (`BodyScale`, efeitos visuais de sentidos) ficam desligados até o bit de capacidade ser negociado em `0xBF 0x4E54`.
3. **Determinismo total:** física de `Throw`, bloqueio de `NarrowPassage`, atenuação de `NoiseImpulse` e durações de `SensoryCondition` são determinísticos e reproduzíveis via `--replay-from 0`.

## Consequences

* Raças e transformações de essência ganham diferença corporal real em combate, furtividade e travessia de túneis sem custo de arte adicional.
* Debuffs sensoriais criam leitura tática distinta em vez de travar o jogador em tela preta/silêncio absoluto.
* `Throw` conecta combate físico diretamente ao motor químico (`chemistry.rs`), evitando ramos especiais item-vs-item.

## Alternatives rejected

* **Filtragem apenas no cliente:** permite trapaça trivial e diverge do `ObservationDigest` das mentes IA.
* **Duplicação de sprites por tamanho:** inviável para a escala `50..=250%` sobre assets MUL/UOP clássicos.
* **Um comando e sistema isolado por habilidade:** fragmenta o op-log e impede reuso físico via `chemistry.rs`.
