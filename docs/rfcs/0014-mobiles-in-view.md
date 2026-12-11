# RFC-0014: Mobiles in View and What They Wear

- **Status:** Accepted (2026-12-11)
- **Owner:** `uo-world` (view enter and leave), `uo-protocol` (`0x78`)
- **Depends on:** RFC-0013 (character creation), RFC-0012 (accounts and characters)

## Context

Characters have worn hair and clothes since RFC-0013, but only their owner saw them, through `0x2E`. The shard never sent `0x78` (Mobile Incoming), and the client ignores `0x77` (Mobile Moving) for a mobile it does not know. So other players were invisible: a player saw another one only as speech, and never what they wore.

## Decision

### 1. `0x78` Mobile Incoming

- `ServerPacket::MobileIncoming` carries the mobile (serial, body, position, facing, hue, flags, notoriety) and the items it wears, then a `0` serial that ends the list.
- Clients from `7.0.33.1` on (`ClientVersion::new_mobile_incoming`) read a hue after every item. Older clients read one only when the item graphic has bit `0x8000` set; the shard sets that bit, and writes the hue, only for an item whose hue is not `0`. An item graphic that already has bit `0x8000` cannot be sent and is left out of the packet.
- The format follows the session that receives the packet, not the mobile in it.

### 2. Who sees whom

The view range is `DEFAULT_AOI_RANGE` (18 tiles, Chebyshev), the same for both sides, so seeing is mutual.

- **Entering the world**: after its own `0x2E` items and before `0x55`, the newcomer gets one `0x78` for each mobile in view. After the welcome text, each player in view gets one `0x78` for the newcomer.
- **Moving**: the shard compares who was in view before the step with who is in view after it.
  - Still in view: those players get `0x77`, as before.
  - Newly in view: the mover gets `0x78` for each, and each of them that is a player gets `0x78` for the mover.
  - No longer in view: the mover gets `0x1D` for each, and each of them that is a player gets `0x1D` for the mover.
- **Leaving the game**: players in view get `0x1D`, as before.
- **A guest picking a character again**: the guest gets a new mobile, so players in view get `0x1D` for the old one before the new one enters as above.

A turn changes no position, so it changes no one's view and only sends `0x77`.

## Invariants

1. A player who can see a mobile has had its `0x78` since it last came into view.
2. Seeing is mutual: the shard never shows A to B without showing B to A.

## Follow-ups

- Send `0x78` again when what a mobile wears changes, once equipping and unequipping exist.
- Names over heads (`0x98` / single click), status bars and paperdolls of other players.
- Ground items in view (`0xF3` / `0x1A`), which follow the same enter and leave rules.
