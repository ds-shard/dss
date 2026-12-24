# RFC-0042: The Only Client Is dss-client

- **Status:** Accepted (2026-12-22)
- **Amends:** [RFC-0036](0036-clients-served.md) §4 (ClassicUO and its forks are no longer kept playable), [RFC-0017](0017-shard-client.md) §1, §5 and invariant 2 (one client in place of two tracks and the vanilla clients), [RFC-0010](0010-server-driven-ui-and-client-fork.md) §1 and invariant 4 (no compatibility floor for other clients), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1 (how the miasma's grey is sent)
- **Amended by:** [RFC-0047](0047-headless-client-core-and-dynamapper-renderer.md) §1 e §4 (caminho incremental de evolução do `dss-client` sem descartar o que já existe)
- **Owner:** the root `AGENTS.md` (Target Client)
- **Depends on:** RFC-0017 §3 (capability bits), RFC-0036 §1 to §3 (oldest version, encryption, refusal)

## Context

The shard promised to stay playable on ClassicUO and its forks beside its own client. Its own client is now `dss-client` ([`ds-shard/dss-client`](https://github.com/ds-shard/dss-client), called `notatree-guo` before): Godot Ultima Online (GUO) with the shard's features. It took over from `notatree-cuo`, the ClassicUO fork of RFC-0017's track A. The shard's features and its game testers live there, and each promise to another client costs a second design (a legacy version of every window), a second set of instructions and a second round of checks.

The owner decided on 2026-12-22: ClassicUO is not a target, and the only client that matters is GUO, specifically `dss-client`. That is §1; §2 to §5 say what follows from it.

## Decision

1. **`dss-client` is the only target.** A feature is done when it works there. ClassicUO, its forks (TazUO, Navrey, `notatree-cuo`) and every other client are not tested, documented or designed for, and a fault that shows only in one of them is not a bug of the shard.
2. **Nothing is done to keep others out.** RFC-0036 §1 to §3 stand: any unencrypted client from 7.0.18 may still connect.
3. **A feature may need `dss-client`.** It no longer needs a version for clients without its capability bit. The bits stay, and so does the rule that the shard never sends a packet whose bit was not announced: an older build of `dss-client`, and `uo-smoke`, `uo-bench` and the test clients, which announce nothing, must not be misframed.
4. **A window is built for what `dss-client` can draw.** Today that is the classic gumps. Once it draws the UI tree (`ui_tree`, RFC-0010 §2), a window needs no legacy gump beside it.
5. **`dss-client` is the wire reference.** What it reads and sends is the specification: `PacketHandlers.cs`, `OutgoingPackets.cs` and `PacketsTable.cs` in its `godot/GUO/src/Network/`. GUO ported them from ClassicUO, so the comments and RFCs here that cite ClassicUO's files still say where a layout comes from. Where the two differ, `dss-client` wins.

## Consequences

- The instructions for ClassicUO and Navrey leave the README, and the agent guides check packets against `dss-client` first.
- `--export-maps` no longer writes `map0LegacyMUL.uop` beside `map0.mul`: only a stock ClassicUO needed it. GUO reads an overridden `map0.mul` before its install's UOP (`MapLoader.cs`).
- The miasma's grey (RFC-0033 §1) is the shard's own packet, `0xBF 0x4E56`, behind the bit `miasma_grey`, and its darkness is the classic `0x4F`. A client without the bit gets the darkness only.
- RFC-0017's track B, a client in Rust, stays an idea: nothing is designed or kept working for it.
- Code that is there for another client stays until someone touches it. Removing it is no goal of its own, because most of it is also what GUO, a port of ClassicUO, expects.

## Alternatives rejected

- **Keeping ClassicUO as a floor:** it costs a second design for each window and feature, for clients that are no target.
- **Refusing clients that announce no bits:** it would shut out the shard's own headless tools and gain nothing.
- **Dropping the capability bits:** they are how a shard and a client of different ages meet safely.
