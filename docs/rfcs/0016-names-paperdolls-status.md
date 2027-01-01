# RFC-0016: Names, Paperdolls and Status Bars

- **Status:** Accepted (2026-12-12)
- **Amends:** [RFC-0005](0005-pol-lessons-for-rhizomatic-ecsr.md) §2.3 (another mobile's hits are sent out of 25, not out of 1000), [RFC-0015](0015-skills.md) §3 (`0x34` type `4` is answered with a status bar)
- **Amended by:** [RFC-0023](0023-combat-and-death.md) §5 and §9 (damage range and armor on the player's own bar), [RFC-0025](0025-gold-stacks-weight-bank.md) §2 (carried weight and gold), [RFC-0027](0027-notoriety-and-guards.md) §1 (a clicked mobile's name color is computed for its viewer), [RFC-0030](0030-secure-trade-and-parties.md) §3 (party members see each other's real hits), [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §2 (§2 and §3: a shape far off in the dark has no name and no paperdoll), [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §4 (§4: the status shows the three pillars, `ItemLevel`, `CombatIndex` and the countdown), [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §5 (§4: the status shows the explorer's grade and the locked essence slots), [RFC-0038](0038-knowledge-gossip-and-names.md) §4 (§2 and §3: the name and the paperdoll show what the viewer knows; not built yet)
- **Owner:** `uo-world` (who may look at what), `uo-protocol` (`0x06`, `0x09`, `0x88`, `0x11`)
- **Depends on:** RFC-0014 (mobiles in view), RFC-0015 (`0x34`)

## Context

Since RFC-0014 players see each other, but clicking another player showed no name, double-clicking opened nothing, and the status bar stayed empty: the shard ignored `0x09`, `0x06` and `0x34` type `4`. ClassicUO also asks for the player's own status right after `0x55`.

## Decision

### 1. Who may be looked at

The player's own mobile, or a mobile on the same facet within `DEFAULT_AOI_RANGE` of it, the same range that decides who appears (RFC-0014). Requests about anything else are ignored, not answered with an error.

### 2. Names (`0x09` → `0xAE`)

> Amended by [RFC-0038](0038-knowledge-gossip-and-names.md) §4, accepted 2026-12-30, not built yet: the name shown is the one the viewer knows, and a stranger reads as unknown.

> Amended by [RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §2: whoever is too far off to be made out in the dark is "a shape", here and in the bar of §4, and its paperdoll (§3) does not open.

A single click on a mobile is answered with a `0xAE` from that mobile: type `0x06` (label), font `3`, its name, in its notoriety color (ModernUO `Notoriety.Hues`: innocent `0x59`, ally `0x3F`, attackable and criminal `0x3B2`, enemy `0x90`, murderer `0x22`, invulnerable `0x35`). Titles and guild tags come later.

> Amended by [RFC-0027](0027-notoriety-and-guards.md) §1: the color is computed for the viewer (someone who attacked you is gray to you alone), not read from the mobile.

### 3. Paperdolls (`0x06` → `0x88`)

> Amended by [RFC-0038](0038-knowledge-gossip-and-names.md) §4, accepted 2026-12-30, not built yet: the name shown is the one the viewer knows, and a stranger reads as unknown.

- `0x06` with bit `0x80000000` set is the paperdoll button: it opens the player's own paperdoll whatever the rest of the serial says. Without the bit it is a double click on that serial.
- A double click on a mobile whose body has a paperdoll (the six bodies the creation screen makes) sends `0x88`: 66 bytes, the serial, 60 bytes of Latin-1 text (the name), and flags `0x01` war mode, `0x02` may take items off (only on the player's own).
- The client draws the paperdoll from the items it already knows from `0x2E` and `0x78`.

### 4. Status bars (`0x34` type `4` → `0x11`)

> Amended by [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §4, accepted 2026-12-30, not built yet: the status shows the three pillars, `ItemLevel`, `CombatIndex` and the countdown.

> Amended by [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §5, accepted 2026-12-30, not built yet: the status shows the explorer's grade and the locked essence slots.

- **The player's own bar** is status version `5` (ModernUO's Mondain's Legacy layout, 91 bytes): name, hits, then sex, the three stats, stamina, mana, gold, armor, weight, max weight, race, stat cap, followers, resistances, luck, damage and tithing.
- What the world does not model yet reads `0`: gold, armor, resistances, luck, damage, tithing, followers. Weight is the body's 14 stones; max weight is `40 + 3.5 × strength`; the stat cap is 225 and max followers 5 (ModernUO defaults).
  > Amended by [RFC-0023](0023-combat-and-death.md) §5 and §9 (damage and armor) and [RFC-0025](0025-gold-stacks-weight-bank.md) §2 (carried weight and gold): those now read what the world holds. Followers, resistances, luck and tithing still read `0`.
- **Another mobile's bar** is version `0` (43 bytes): name and hits counted out of 25, rounded up so a living mobile never reads as dead. ModernUO does the same, so players cannot read each other's real hits.

None of these change the world, so none is a `GameCommand` or goes in the op-log.

## Invariants

1. No name, paperdoll or status bar is sent for a mobile the player cannot see.
2. Only the player's own status bar carries real hits and details.

> Invariant 2 is amended by [RFC-0030](0030-secure-trade-and-parties.md) §3: party members see each other's real hits too.

## Follow-ups

- Titles and guild tags in names and paperdolls; names of items.
- Pushing `0x11` when hits, stats or mana change, instead of waiting for the client to ask.
- ~~Gold, weight from carried items, armor~~ ([RFC-0025](0025-gold-stacks-weight-bank.md) §2, [RFC-0023](0023-combat-and-death.md) §9); resistances once items have them.
