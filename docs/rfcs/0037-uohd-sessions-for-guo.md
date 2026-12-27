# RFC-0037: UOHD v1 Sessions for GUO, Behind One Shard-Wide Switch

- **Status:** Accepted (2026-12-19)
- **Owner:** `uo-types` (`fine`, the UOHD lengths in `packet_table.rs`), `uo-protocol` (`packets/fine.rs`), `uo-net` (`NetConfig::uohd`, client framing), `uo-world` (`fine.rs`, the walk in `movement.rs`), `uo-ecsr` and `uo-db` (`GameCommand::Step`), `uo-server` (`uohd` in `uo-server.toml`)
- **Depends on:** RFC-0002 (wire safety), RFC-0008 (op-log, replay), RFC-0036 (the clients served)
- **Amends:** [RFC-0031](0031-fine-movement-and-pathfinding.md) §1–§4 (how UOHD is offered, framed, placed and logged; the rest stays a study); [RFC-0017](0017-shard-client.md) invariants 1 and 2 (while `uohd` is on, a non-vanilla layout is sent without a capability bit and vanilla clients cannot play)

## Context

GUO (`notatree-guo`, upstream Godot-Ultima-Online PR #211) speaks UOHD v1: a 22×22 grid of fine units inside each tile, nine-byte walk requests and longer movement packets (UltimateProtocol `PROTOCOL.md` §4–§5). Its *Options → UOHD compatibility → Prefer sub-tile walking* walks in half tiles on a shard that allows it.

GUO switches its framing only when the shard sends `0xBF 0x0085` before the character list (`0xA9`), and it never replies. RFC-0031 §1 suggested sending the offer only to a client that announced capability bit 8. But the shard answers capabilities after `0xA9` (RFC-0017 §3), and stock GUO announces no such bit. A per-client offer would therefore need changes to the client and to the order of the login. The owner chose one switch for the whole shard instead.

## Decision

1. **`uohd` in `uo-server.toml`**: `"off"` (the default), `"whole-tiles"` or `"sub-tiles"` (`uo_types::UohdMode`, carried as `NetConfig::uohd`). With it on, **every** game session speaks UOHD v1, so the shard is for UOHD clients only. Vanilla ClassicUO and notatree-cuo misframe it, and the shard logs nothing to stop them.
2. **The offer.** After `0x91` and `0xB9`, and before `0xA9`, the shard sends `0xBF 0x0085` (version 1) and `0xBF 0x0086` (flags bit 0: sub-tile steps allowed). GUO then shows *Current shard: UOHD, …* and needs no `GUO_UOHD_ENDPOINT`.
3. **Framing.** Every length is a named constant in `packet_table.rs`. `PacketLengthTable::with_uohd(WireSide)` applies them per side, because `0x22` differs: the client's resync stays at 3 bytes and the server's ack grows to 5. `uo-net` frames client `0x02` at 9 bytes and the 6017+ `0x08` at 17 (the trailing spot of a drop is ignored: items land at the tile centre). The shard sends `0x20`, `0x21`, `0x22`, `0x77`, `0x78` and the High Seas `0xF3` in their UOHD forms (`ServerPacket::Fine`, which wraps the classic packet), wrapped in one place, `send_packet`. It never sends `0xFE` (RFC-0031 open question 6 stays open).
4. **Walking, as GUO predicts it** (`PlayerMobile.Walk`). A request toward a direction other than the facing only turns. Otherwise the spot moves `units` on each axis that the direction moves along, and wraps at ±11 (`uo_types::fine::fine_step`). A diagonal step can therefore cross only one tile edge. The shard accepts steps of 1 to 22 units in `sub-tiles` mode and only whole tiles in `whole-tiles` mode. The fine facing must be the even facing of the request's direction (`direction × 2`). Odd facings are refused (open question 3), so open question 4 does not arise. A refused request gets `0x21` with the authoritative spot.
5. **A spot is session state, not world state.** `ShardState::fine_spots` keeps a player's spot for the tile it was taken on. A login, a teleport or any other move leaves the player at the centre, and a disconnection forgets the spot. Nothing about sub-tiles enters ECSR or the database.
6. **Crossings are logged; the rest is not.** A step that stays inside its tile changes no world state, logs nothing, and triggers nothing that a tile entry does (teleporters, moongates, music, guards). A step that crosses an edge in the direction the player faces is the classic `GameCommand::Move`. A crossing toward another direction is the new `GameCommand::Step { mobile, toward }` (op-log code 211): one tile, terrain-resolved like a `Move` step, with facing unchanged. A replay therefore rebuilds every tile and facing (RFC-0008).
7. **Cost.** A tile crossing is a command, as before. Stamina for an overloaded walker is charged per crossing, not per fine step. A half step announces a `0x77` to those in view. Each step is therefore a packet, but only crossings reach the log.

Answers to RFC-0031's open questions, for this slice: 1, the shard-wide switch above. 2, no step timing is enforced on the shard yet, so the speed rule is not decided here. 3, odd facings are not offered. 5, creatures stay tile to tile. 7, this is implemented from the published specification and from GUO's BSD-2 client code, which was read, not copied.

## Consequences

- With `uohd` on, the only clients served are UOHD clients. This narrows RFC-0036 the way the switch is set.
- RFC-0031's footprint collision (`shapes.jsonl`, swept discs) is not built. Inside a tile nothing blocks a step, and a crossing is checked by the terrain as a tile step is.
- Other mobiles' spots are sent, but GUO draws them tile to tile.

## Alternatives rejected

- **Capability bit 8 (RFC-0031 §1).** It would need the offer moved after the capability answer, GUO's window widened from `0xA9` to world entry, and notatree-guo announcing the bit, while stock GUO stays unserved. It is kept as a follow-up.
- **A second listener port speaking UOHD.** It would need its own login relay.
- **A `SubTile` component in ECSR (RFC-0031 §3).** It would put a per-step value into snapshots, the op-log and replay, at about 3.7 log entries per tile, for a position the next login resets anyway.
- **Logging a diagonal one-edge crossing as a `Teleport`.** A teleport skips the terrain check, and it reads as travel in the log.

## Invariants

1. With `uohd` off, nothing on the wire changes.
2. Every UOHD length is a named constant in `packet_table.rs`.
3. Every tile change of a UOHD walker is a logged `Move` or `Step`; a spot inside a tile is never logged.
4. Step arithmetic is integer-only (`uo_types::fine`).

## Follow-ups

- Capability-gated offers (bit 8), so that one shard serves vanilla and UOHD clients together.
- Footprints and swept steps (RFC-0031 §3–§4), and step timing.
- Odd facings, if GUO or another client uses them.
