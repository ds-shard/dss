# RFC-0014: Mobiles in View and What They Wear

- **Status:** Accepted (2026-12-11)
- **Amended by:** [RFC-0023](0023-combat-and-death.md) §6 (invariant 2: the living see a ghost only while it is in war mode), [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §2 (§1 and §2: who is far off in the dark comes as a black shape without clothes, and comes again when it is made out), [RFC-0066](0066-field-of-view.md) (§2 and invariant 1: with `field_of_view` on, being in range is not enough to be shown)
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

> Amended by [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §2: seeing has a sharp range inside the view range, and it shrinks in the dark. Beyond it a mobile is sent as a shape, and who crosses the line is sent again (`0x78`).
>
> Amended by [RFC-0066](0066-field-of-view.md), for a shard with `field_of_view` on: of those in the view range, a player is shown only whom it looks at or is close to, with nothing in the way.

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

> Invariant 2 is amended by [RFC-0023](0023-combat-and-death.md) §6, and by Hiding (#128, which has no RFC): the living see a ghost only while it is in war mode, and nobody else sees a hidden mobile. The range is still the same both ways; who is shown is no longer always mutual.

## Follow-ups

- ~~Send `0x78` again when what a mobile wears changes, once equipping and unequipping exist.~~ A worn item now reaches everyone who sees the wearer as `0x2E`, and one taken off as `0x1D` (#78).
- ~~Names over heads (`0x98` / single click), status bars and paperdolls of other players.~~ [RFC-0016](0016-names-paperdolls-status.md).
- ~~Ground items in view (`0xF3` / `0x1A`), which follow the same enter and leave rules.~~ [RFC-0021](0021-items-on-the-ground.md).
