# Núcleo, Rede & Cliente

> Parte do [Roadmap & Maturidade](README.md). Gerado por `cargo xtask docs` a partir de [`docs/roadmap.toml`](../../roadmap.toml).

<a id="network-protocol"></a>

## Rede & Protocolo UO

Crates donas: `uo-types`, `uo-crypto`, `uo-protocol`, `uo-net`, `uo-smoke`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Handshake, framing, tabela única de pacotes, cripto e Huffman S→C | [0002](../../rfcs/0002-uo-network-protocol-quirks.md) (Accepted), [0004](../../rfcs/0004-client-gameplay-wire-couplings.md) (Accepted), [0036](../../rfcs/0036-clients-served.md) (Accepted) | [`crates/uo-types/src/packet_table.rs`](../../../crates/uo-types/src/packet_table.rs)<br>[`crates/uo-crypto/src/huffman.rs`](../../../crates/uo-crypto/src/huffman.rs)<br>[`crates/uo-net/src/state.rs`](../../../crates/uo-net/src/state.rs)<br>[`crates/uo-net/src/server.rs`](../../../crates/uo-net/src/server.rs) |
| **PT2** | ○ Spec | Recusas do servidor marcadas para o cliente exibir perto do jogador | [0004](../../rfcs/0004-client-gameplay-wire-couplings.md) (Accepted), [0042](../../rfcs/0042-the-only-client-is-dss-client.md) (Accepted) | [#536](https://github.com/ds-shard/dss/issues/536) |
| **PT2** | ○ Spec | Streaming de fixtures distantes (0xBF 0x0089) e política UOHD (0xBF 0x0086) | [0004](../../rfcs/0004-client-gameplay-wire-couplings.md) (Accepted), [0042](../../rfcs/0042-the-only-client-is-dss-client.md) (Accepted) | [#490](https://github.com/ds-shard/dss/issues/490)<br>[#491](https://github.com/ds-shard/dss/issues/491) |
| **B3** | ○ Spec | Provas Kani para invariantes de wire-safety e limite de rajadas em áreas cheias | [0002](../../rfcs/0002-uo-network-protocol-quirks.md) (Accepted), [0004](../../rfcs/0004-client-gameplay-wire-couplings.md) (Accepted) | [#154](https://github.com/ds-shard/dss/issues/154)<br>[#317](https://github.com/ds-shard/dss/issues/317) |

<a id="accounts-sessions"></a>

## Contas, Personagens & Sessões

Crates donas: `uo-world`, `uo-db`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Contas com senha, login guard, slots, criação, exclusão e sessão persistente | [0012](../../rfcs/0012-accounts-and-characters.md) (Accepted), [0013](../../rfcs/0013-character-creation.md) (Accepted), [0014](../../rfcs/0014-mobiles-in-view.md) (Accepted), [0016](../../rfcs/0016-names-paperdolls-status.md) (Accepted) | [`crates/uo-world/src/accounts.rs`](../../../crates/uo-world/src/accounts.rs)<br>[`crates/uo-world/src/login_guard.rs`](../../../crates/uo-world/src/login_guard.rs)<br>[`crates/uo-world/src/session.rs`](../../../crates/uo-world/src/session.rs)<br>[`crates/uo-db/src/accounts.rs`](../../../crates/uo-db/src/accounts.rs) |
| **PT2** | ◐ Em voo | Localização completa em pt-BR (interface, NPCs, nomes e falas) | [0053](../../rfcs/0053-a-name-is-only-text.md) (Proposed) | [#438](https://github.com/ds-shard/dss/issues/438) |
| **PT3** | ◐ Em voo | RuleKey separando regras de nomes exibíveis *(Auditar e migrar ramos de regra restantes em uo-ecsr/uo-world para RuleKey)* | [0053](../../rfcs/0053-a-name-is-only-text.md) (Proposed) | [`crates/uo-world/src/rule_keys.rs`](../../../crates/uo-world/src/rule_keys.rs)<br>[`crates/uo-db/src/mapping/rule_keys.rs`](../../../crates/uo-db/src/mapping/rule_keys.rs)<br>[#615](https://github.com/ds-shard/dss/issues/615) |
| **B3** | · Ideia | Hardening de limites de fila, timeout de sessão e recuperação de queda para 100+ players *(Dimensionar backpressure e timeouts sob carga sintética)* | [0002](../../rfcs/0002-uo-network-protocol-quirks.md) (Accepted) | [#594](https://github.com/ds-shard/dss/issues/594) |

<a id="client-ui"></a>

## Cliente (dss-client) & UI do Servidor

Crates donas: `uo-protocol`, `uo-world`

| Estágio | Estado | Entrega | RFCs | Evidência / Issues |
| :--- | :--- | :--- | :--- | :--- |
| **PT1** | ● Pronto | Apenas dss-client suportado, capacidades e árvore UI dirigida pelo servidor | [0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) (Accepted), [0017](../../rfcs/0017-shard-client.md) (Proposed), [0042](../../rfcs/0042-the-only-client-is-dss-client.md) (Accepted) | [`crates/uo-types/src/capabilities.rs`](../../../crates/uo-types/src/capabilities.rs)<br>[`crates/uo-protocol/src/ui_tree.rs`](../../../crates/uo-protocol/src/ui_tree.rs)<br>[`crates/uo-world/src/windows.rs`](../../../crates/uo-world/src/windows.rs) |
| **PT2** | ◐ Em voo | Um pedido, uma regra (fala, menu de contexto e janela) e duração de efeitos/swings | [0052](../../rfcs/0052-one-request-one-rule.md) (Proposed) | [`crates/uo-world/src/requests.rs`](../../../crates/uo-world/src/requests.rs)<br>[`crates/uo-world/src/context_menu.rs`](../../../crates/uo-world/src/context_menu.rs)<br>[#478](https://github.com/ds-shard/dss/issues/478)<br>[#479](https://github.com/ds-shard/dss/issues/479) |
| **PT2** | ◐ Em voo | Janela forense da FragmentStone sobre ui_tree | [0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) (Accepted), [0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) (Accepted) | [#467](https://github.com/ds-shard/dss/issues/467) |
| **B3** | ○ Spec | Core headless em Rust (anima-client) e renderer UODynamapper *(Avaliação sem descarte do dss-client)* | [0047](../../rfcs/0047-headless-client-core-and-dynamapper-renderer.md) (Proposed) | [#597](https://github.com/ds-shard/dss/issues/597) |

