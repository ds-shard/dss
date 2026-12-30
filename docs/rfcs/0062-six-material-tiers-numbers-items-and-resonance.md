# RFC-0062: Seis Patamares Materiais, Itens Numerados, Talismãs, Bolsas Espaciais e Ressonância de Conjuntos (pt-BR)

- **Status:** Accepted (2026-12-30; suggested 2026-12-26)
- **Amends:** [RFC-0023](0023-combat-and-death.md) §8, [RFC-0025](0025-gold-stacks-weight-bank.md) §2, [RFC-0028](0028-gathering-and-crafting.md) §1–§6, [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.3 e §7, [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §4, [RFC-0044](0044-tier-ore-in-veins-and-bodies.md) §1–§7
- **Owner:** `uo-types` (IDs de patamar material, faixa de Number e talismã), `uo-ecsr` (`MaterialTier`, `ItemLevel`, `NumberedRelic`, `SoulLink`, `Indestructible`, `TalismanSlot`, `SpatialBag`, `SetResonance`), `uo-world` (forja com Água Mágica, bônus anão `1,5×`, combate/ressonância, desativação por `FieldEffect`), `uo-db` (`CommandKind`s e registro mundial de Relíquias)
- **Depends on:** [RFC-0057](0057-dungeon-and-stone-canon-roadmap.md), [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md), [RFC-0060](0060-six-races-and-divergent-growth-systems.md), [RFC-0028](0028-gathering-and-crafting.md), [RFC-0044](0044-tier-ore-in-veins-and-bodies.md), [RFC-0008](0008-op-log-ledger.md), [RFC-0053](0053-a-name-is-only-text.md), [RFC-0055](0055-world-data-out-of-the-binary.md)
- **Fonte de referência:** `Deokhu - Surviving the Game as a Barbarian Archive (EN).epub` (`07-equipment.xhtml`, `13-world.xhtml` *Equipment & Numbers*) e [dungeon-and-stone-compendium.md](../design/dungeon-and-stone-compendium.md)

## Contexto

A [RFC-0044](0044-tier-ore-in-veins-and-bodies.md) introduziu 4 patamares de minério no Labirinto, e a [RFC-0028](0028-gathering-and-crafting.md) estruturou a coleta e fabricação básica. No arquivo Deokhu (`equipment.json`), porém, a economia de equipamento de *Dungeon and Stone* apoia-se em **6 patamares materiais**, nos **Itens Numerados (*Numbers*)** com faixas de raridade e vínculo de alma (*Soul Link*), em **12 Talismãs**, na **Ressonância de Conjuntos**, nas **Bolsas Espaciais Expansíveis** e no **`ItemLevel` (`IL`)** que alimenta diretamente o `CombatIndex` ([RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §4).

## Proposta

### 1. Seis Patamares Materiais

Expandindo os 4 patamares da [RFC-0044](0044-tier-ore-in-veins-and-bodies.md), toda arma, armadura, escudo ou componente estrutural referencia um `MaterialTier` (`1..=6`) declarado em `data/materials.toml`:

| Patamar | Materiais Canônicos (`equipment.json`) | Papel e Restrições |
| :---: | :--- | :--- |
| **1** | **Aço** / **Aço de Alta Pureza** | Base de exploradores iniciantes (andares 1–2); preço e `IL` escalam com pureza/teor de aço. |
| **2** | **Lythinium** (*Ryteanium*) / **Couro de Wyvern** / **Madeira Vermelha** | Leveza e dureza muito superiores ao aço (~2×); padrão típico a partir do 3º–4º andar. |
| **3** | **Osso de Troll** / **Irídio** / **Ayril** / **Aditium** | Equipamento intermediário-avançado e armas especializadas. |
| **4** | **Pedra da Lua** (*Moonstone*) / **Madeira Bortal** | Materiais de alta afinidade arcana/espiritual e resistência avançada. |
| **5** | **Mithril** / **Adamantium** / **Couro de Ogro** | Topo não-mítico; **Adamantium** habilita armaduras pesadas para Bárbaros ([RFC-0060](0060-six-races-and-divergent-growth-systems.md)). |
| **6** | **Mystium** / **Arc** (*Arcra*) / **Madeira da Árvore do Mundo** / **Bluestone** | Patamar supremo; **`Arc`** é exclusivo de forja Draconiana (produzido em ritual anual, [RFC-0060](0060-six-races-and-divergent-growth-systems.md) §7). |

### 2. Itens Numerados (*Numbers*) e Registro Mundial

Relíquias únicas com identidade mecânica própria, definidas em `data/items_numbers.toml` (sem `enum` monolítico; cada efeito é composto por componentes/hooks no ECSR):

| Faixa | Intervalo | Regras Estruturais |
| :--- | :--- | :--- |
| **`Single`** | `1`–`9` | Raridade máxima; circulam sobretudo no **Leilão do Céu** ([RFC-0064](0064-raphdonia-districts-economy-and-polities.md)) ou cofres da Realeza. |
| **`Double`** | `10`–`99` | Marcados com componente **`Indestructible`** por padrão (respeitado pelo ferreiro da [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §4). |
| **`Triple`** | `100`–`999` | Relíquias de médio/alto impacto; espinha dorsal de builds veteranas. |
| **`Quad`** | `1000`–`9999+` | Numerados mais comuns; ainda assim raros e superiores a equipamento mundano. |
| **`Secret`** | Sem número | Fora do registro público (Subsolo B1 ou fora dos muros de Rafdonia). |

**Exemplos de calibração do acervo Deokhu:**
- **No.3 *Aegis's Wall*** (`Single`, `IL 18600`), **No.7 *Milayel's Verdant Great Lance*** (`Single`), **No.12 *Trust*** (`Double`), **No.16 *Ebony Insignia*** (`Double`), **No.17 *Staff of the Underworld*** (`Double`), **No.18 *Crack Generator*** (`Double`), **No.19 *Igzenis Demonic Dragon Sword*** (`Double`), **No.87 *Kraul's Demon Crusher*** (`Double`, `IL 4800`, bônus massivo de armas contundentes, metade do custo de `SoulPower` e penetração de armadura), ***Crown of Agony*** (`Secret`) e ***Aegis's Dragon Armor*** (`Secret`, `IL 13600`).

**Regras operacionais de *Numbers*:**
- **Fontes exclusivas:** caem apenas de **Guardiões de Fenda** e de **Mimics da Ilha do Tesouro** (6º andar, [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)).
- **Registro Mundial / *Compêndio das Relíquias*:** cada `Number` tem `RuleKey` único ([RFC-0053](0053-a-name-is-only-text.md)); o servidor rastreia instâncias ativas e descobertas para o *Compêndio das Relíquias* (gerado/consultável em biblioteca e [RFC-0056](0056-documentation-that-writes-itself.md)).
- ***Soul Link*:** vínculo progressivo com o portador que escala efeitos numéricos do item em **`+5%` por nível, até `+50%`** (`level 0..=10`).
- **Bênção dos Equipamentos (Anões):** efeitos numéricos escaláveis de *Numbers* recebem multiplicador **`1,5×`** quando empunhados/usados por Anões ([RFC-0060](0060-six-races-and-divergent-growth-systems.md) §4).
- **`Indestructible` no Ferreiro ([RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §4):** itens com o componente `Indestructible` nunca perdem durabilidade nem aceitam sucateamento/reparo destrutivo.

### 3. Talismãs (*Talismans*)

- Catálogo declarativo com os **12 tipos canônicos** de Talismãs em `data/items_numbers.toml` (ou `data/talismans.toml`).
- **Limite estrito:** apenas **1 Talismã ativo por personagem simultaneamente** (equipar um segundo substitui o slot ou recusa até desequipar, evitando empilhamento passivo no inventário).

### 4. Ressonância de Conjuntos (*Set Resonance*)

Peças pertencentes ao mesmo conjunto declaram `set_key: RuleKey` e ativam bônus adicionais via componente `SetResonance` quando o número mínimo de peças equipadas é atingido:
- **`Aegis Relics` (2 peças — ex.: *Aegis's Wall* + *Aegis's Dragon Armor*):** concede regeneração sustentada, marca as peças como *soulbound* (não caem ao morrer enquanto o vínculo persistir) e habilita **interceptação de alvo** em combate.
- **`Necromancer Set` (2 peças):** efeito de sobrevivência/recuperação que **restaura 50% do HP** sob condição de gatilho declarada no manifesto.

### 5. Bolsas Espaciais Expansíveis (*Spatial Bags*)

Estende o inventário e o cálculo de peso da [RFC-0025](0025-gold-stacks-weight-bank.md) §2 com o componente `SpatialBag`:
- **Três encantamentos independentes** (um item pode ter 1, 2 ou os 3):
  1. **Capacidade expandida** (ex.: espaço grau 8 com >3× o volume de uma mochila extragrande).
  2. **Redução de peso** sobre o conteúdo armazenado.
  3. **Retirada individual (*Random Access*):** sem este encantamento, a bolsa opera estritamente como **pilha LIFO** (só permite retirar o último item inserido).
- **Desativação por `FieldEffect`:** efeitos ambientais como `[Frozen World]` no 7º andar (Rocha de Gelo, [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md)) bloqueiam abertura e retirada de `SpatialBag` enquanto o ator estiver na zona (itens no corpo/cinto continuam acessíveis).

### 6. `ItemLevel`, Água Mágica, Receitas por Partes e Consumíveis Especiais

- **`ItemLevel` (`IL`):** todo equipamento equipado carrega `ItemLevel(u32)` derivado de patamar, qualidade e raridade, somado no `CombatIndex = Physical + Mental + Supernatural + (ItemLevel / 4)` ([RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §4).
- **Água Mágica (*Magic Water*):** obtida dissolvendo Pedras Mágicas moídas em água; passa a ser **reagente obrigatório** nas receitas de fabricação de equipamentos mágicos e patamares superiores ([RFC-0028](0028-gathering-and-crafting.md)).
- **Receitas destravadas por partes de monstro:** abater criaturas e extrair partes específicas desbloqueia receitas de forja/alquimia associadas (via `RuleKey` no bestiário/livro de receitas).
- **Consumíveis especiais canônicos** (declarados em `data/consumables.toml`):
  - ***Goddess's Tear*** (*Lágrima da Deusa*) — peça rara de recuperação/proteção crítica.
  - ***Bênção de Lete*** (*Blessing of Lethe*) — apaga memória de NPCs/registros em janela configurável.
  - ***Pedra da Ressurreição*** (*Resurrection Stone*) — revive até 2 alvos sob condições estritas.
  - ***Gema do Equilíbrio de Essências*** (*Essence Balance Gem*) — permite trocar/preservar essência sem destruição comum ([RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §4).
  - ***Pedra de Mensagem*** (*Message Stone*) — comunicação de curto alcance (~300 m, respeitando barreiras de andar/Fenda).

### 7. Modelo ECSR e Comandos Op-Log

- **Componentes em `uo-ecsr`:** `MaterialTier(u8)`, `ItemLevel(u32)`, `NumberedRelic { number: Option<u16>, tier, rule_key }`, `SoulLink { owner, level: u8 }`, `Indestructible`, `TalismanSlot`, `SpatialBag { capacity, weight_reduction_bps, lifo_only }`, `SetResonance`.
- **Comandos op-log:** `CraftWithMagicWater`, `AdvanceSoulLink`, `EquipTalisman`, `PushSpatialBag`, `PopSpatialBag`, `ActivateRelicEffect`, `UseSpecialConsumable`.

## Impacto em RFCs Existentes

- **[RFC-0023](0023-combat-and-death.md) §8:** saque de cadáveres respeita *soulbound* (`Aegis Relics`) e regras de queda de *Numbers*.
- **[RFC-0025](0025-gold-stacks-weight-bank.md) §2:** adiciona `SpatialBag` (redução de peso, pilha LIFO vs. acesso aleatório e bloqueio por `FieldEffect`).
- **[RFC-0028](0028-gathering-and-crafting.md) §1–§6:** exige Água Mágica, amplia receitas para 6 patamares, inclui destravamento por partes de monstro e exclusividade de `Arc`.
- **[RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.3 e §7:** alinha equipamentos e itens raros ao catálogo `equipment.json`.
- **[RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §4:** ferreiro respeita o componente `Indestructible` em *Numbers* (`Double` e superiores).
- **[RFC-0044](0044-tier-ore-in-veins-and-bodies.md) §1–§7:** amplia de 4 para 6 patamares materiais (adicionando Pedra da Lua, Adamantium, Mystium e `Arc`).

## Invariantes

1. **No máximo 1 Talismã ativo** por móbile em qualquer tick.
2. **LIFO estrito sem encantamento de retirada individual:** `SpatialBag { lifo_only: true }` recusa retirada de índice diferente do topo da pilha.
3. **`FieldEffect` prevalece sobre `SpatialBag`:** em zonas com bloqueio espacial, o servidor rejeita qualquer `PushSpatialBag`/`PopSpatialBag`.
4. **`Indestructible` é invariante global:** nenhum sistema de dano, desgaste ou ferreiro pode reduzir durabilidade de entidade com `Indestructible`.
5. **Unicidade rastreável:** toda relíquia `NumberedRelic` tem `RuleKey` canônico e teto de instâncias configurável no manifesto.

## Alternativas Rejeitadas

- **Manter apenas 4 patamares de metal (`RFC-0044`) sem `Adamantium`, `Mystium` e `Arc`:** quebraria o arco de progressão dos andares 5–10 e a identidade metalúrgica de Bárbaros e Draconianos.
- **Permitir múltiplos Talismãs passivos na mochila:** transformaria o inventário em pilha de bônus passivos sem escolha tática.
- **Tratar Bolsas Espaciais como mochilas comuns com mais slots:** perderia o risco tático do modo LIFO e do bloqueio espacial na Rocha de Gelo.

## Questões em Aberto

> Aceita em 2026-12-30 com estas escolhas ainda abertas. Quem for implementar pergunta ao dono antes, e a resposta entra aqui.

- No MMO, cada Item Numerado `Single` (`1–9`) deve ser **estritamente 1 instância global por shard** (com retorno ao pool após inatividade/morte) ou permitir múltiplas instâncias raras por temporada?
- Qual taxa de avanço de *Soul Link* (`+5%`/nível até `+50%`) evita *grinding* trivial mantendo valor em combate real?
- Como a *Bênção de Lete* interage com o sistema de boatos e testemunhos da [RFC-0038](0038-knowledge-gossip-and-names.md) (apenas memória de NPCs, nunca histórico de jogadores)?
