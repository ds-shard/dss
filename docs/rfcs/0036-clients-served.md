# RFC-0036: The Shard Serves ClassicUO and GUO, from Client 7.0.18

- **Status:** Accepted (2026-12-19)
- **Amends:** [RFC-0002](0002-uo-network-protocol-quirks.md) facts 2 and 9 (a raw seed followed by `0x80` is refused; unencrypted clients only), [RFC-0013](0013-character-creation.md) §2 (no client older than 7.0.18 reaches character creation; races are read as from 7.0.0), [RFC-0021](0021-items-on-the-ground.md) §5 (ground items are always a 26-byte `0xF3`), [RFC-0029](0029-poison-and-paralysis.md) §4 (poison is shown only with `0x17`), [RFC-0010](0010-server-driven-ui-and-client-fork.md) §1 and invariant 4, [RFC-0017](0017-shard-client.md) §1 and invariant 2 (CrossUO is no longer a client kept playable)
- **Amended by:** [RFC-0042](0042-the-only-client-is-dss-client.md) (§4: ClassicUO and its forks are no longer kept playable)
- **Owner:** `uo-net` (`MIN_CLIENT_VERSION`, `NetConfig::encryption_policy`)
- **Depends on:** RFC-0002 (handshake and encryption), RFC-0013 (character creation), RFC-0017 (the shard client)

## Context

The shard admitted any client. Under `EncryptionPolicy::Auto` the official client's encrypted `0x80` got through the login server, and its game login was then refused at `0x91`, because the game cipher is not wired in. There was no oldest version either. From 7.0.16, ClassicUO sends character creation as `0xF8` with four skills (`OutgoingPackets.cs`). Below 7.0.18, though, it sizes that packet at 104 bytes (`PacketsTable.cs`), and the shard frames `0xF8` at 106. A 7.0.16 or 7.0.17 client would therefore be misframed when it made a character.

The clients the project plays with are ClassicUO and its forks (`notatree-cuo`, Navrey) and GUO (`notatree-guo`, RFC-0017). All of them run unencrypted and report 7.0.100 or newer. So does the headless tester Anima, at 7.0.102.3.

## Decision

1. **The oldest client is 7.0.18.0** (`uo_net::MIN_CLIENT_VERSION`). `uo-net` refuses a connection whose `0xEF` seed, or a later `0xBD`, reports an older version (`NetError::ClientTooOld`). A raw 4-byte seed followed by `0x80` is a login from a client older than 6.0.5.0, which sends no `0xEF`, so it is refused as well (`NetError::LegacyLogin`). A raw seed followed by `0x91` is still a game login.
2. **Only unencrypted clients are served.** `NetConfig` defaults to `EncryptionPolicy::UnencryptedOnly`, so the official client is refused at its first `0x80` instead of after the relay.
3. **A refused client is disconnected.** As with the encryption policy, the connection closes and the shard logs why. No `0x82` is sent first, because only clients the project does not use ever reach this.

4. **No other client is kept playable.** The shard cannot tell clients apart by name, so "ClassicUO and GUO" is enforced as "unencrypted, from 7.0.18". Any other client that meets both still connects, for example CrossUO with `--nocrypt` and a recent client version, but nothing is tested or kept working for it. The vanilla clients RFC-0010 and RFC-0017 keep playable are ClassicUO and its forks (TazUO, Navrey).

   > Amended by [RFC-0042](0042-the-only-client-is-dss-client.md): the only client kept playable is `dss-client`.

## Consequences

- The `0x00` at 104 bytes and the 7.0.16/7.0.17 case of RFC-0013 §2 never reach the shard. `uo-protocol` still decodes them, because it is a codec for any version.
- The shard keeps no branches for clients older than 7.0.18 (#175). It always sends the 5-byte `0xB9`, the 7.0.13 `0xA9`, ground items as a 26-byte `0xF3` (RFC-0021 §5), container items with their grid index, and `0x29` after a drop. Poison goes only in `0x17` (RFC-0029 §4), and races are read as clients from 7.0.0 count them (RFC-0013 §2). Among served clients only `0x78`'s item hues still depend on the version (from 7.0.33.1, RFC-0014).
- The login cipher stays in `uo-crypto`. Its encrypted path stays reachable only under `EncryptionPolicy::Auto` or `EncryptedOnly`, and no shard config selects either.
- `uo-smoke`, `uo-bench` and the tests already speak 7.0.103.2, unencrypted.

## Alternatives rejected

- **Supporting 7.0.16 and 7.0.17 by framing their `0xF8` at 104 bytes:** it serves clients nobody here uses.
- **Keeping `Auto`:** the official client could log in but never enter the world, and the refusal came only after the relay.
- **Explaining the refusal with `0x82`:** `0x82` has no reason for an outdated or encrypted client, and no client the project uses would ever see it.
