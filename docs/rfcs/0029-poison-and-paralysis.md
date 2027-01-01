# RFC-0029: Poison and Paralysis

- **Status:** Accepted (2026-12-19; proposed 2026-12-18)
- **Amends:** [RFC-0019](0019-creatures-that-wander.md) §3 (a spawn rule may name the poison its creatures carry)
- **Amended by:** [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1 (no built-in creatures), [RFC-0036](0036-clients-served.md) §1 (the shard serves clients from 7.0.18, so poison is shown only with `0x17`), [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3 (§2: poison knocks an explorer out, as a blow does), [RFC-0053](0053-a-name-is-only-text.md) §6 (§5: a potion's strength goes by its item type), [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §3 (§2, §5 and §6: resistance goes by thresholds, and poison weighs on the countdown)
- **Owner:** `uo-world` (the poison planner, potions, bars and flags in packets), `uo-ecsr` (`Poisoned`, `Poison`, `PoisonDamage`, `CurePoison`), `uo-db` (storage, `CommandKind` 270 to 272), `uo-protocol` (`0x17`)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0014 (mobiles in view), RFC-0023 (combat, death, regeneration), RFC-0027 (the law)

## Context

Front 12 of `docs/design/basic-uo-parity.md` asks for the two states basic UO puts on a mobile: poison, which takes hits over time and turns the health bar green, and paralysis, which holds a mobile in place. Nothing in the shard had either: a mobile was hurt only by a blow, and its bar had one color.

The rules follow ModernUO before Age of Shadows (`Poison.cs`, `Mobile.ApplyPoison`, `BaseCurePotion.cs`, `BasePoisonPotion.cs`). Poison comes first; paralysis follows in its own change and adds its section here.

## Decision

### 1. Poison is world state

`Poisoned { level }` is an instance-only component on a mobile: saved, logged as facts and rewound. Levels run from 0 to 4 (`POISON_LEVEL_MAX`): Lesser, Regular, Greater, Deadly, Lethal. It changes only through three commands, all applied by `ShardState::apply_command` and replayed by the command replay:

- `Poison { actor, mobile, level }` (`CommandKind` 270) poisons a living mobile. It is refused past Lethal, for a ghost, and when a poison as strong or stronger is already in it (ModernUO's `HigherPoisonActive`); a stronger one replaces a weaker one. Its actor is `actor`, which is `mobile` when it poisons itself.
- `PoisonDamage { mobile, damage }` (271) takes `damage` hits from a poisoned, living mobile, and kills it when none are left, like `Strike`. Its actor is `mobile`. The damage was rolled before the command, so a replay never rolls.
- `CurePoison { actor, mobile }` (272) removes the poison. It is refused when there is none or `actor` is a ghost. A poison that runs its course is cured by its victim (`actor == mobile`).

Death cures: `kill` removes `Poisoned` from a ghost, and a creature's whole entity goes.

### 2. The poison planner

> Amended by [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §3, accepted 2026-12-30, not built yet: resistance goes by thresholds, and poison weighs on the countdown.

`poison::Poisons` keeps, per poisoned mobile, the tick of its next pulse, how many pulses it took, the last damage and who poisoned it. Like RFC-0023's regeneration, it is never saved or logged: after a restart the first tick takes every poisoned mobile (`EcsrWorld::poisoned`) and starts its poison afresh, forgetting who poisoned it. A mobile joins when `Poison` succeeds or a poisoned character logs in, and leaves when it is cured, dead, offline or gone. Each tick walks the poisoned mobiles only.

| Level | Damage | Share of hits left | Interval |
| --- | --- | --- | --- |
| 0 Lesser | 4 to 26 | 2.5% | 3 s |
| 1 Regular | 5 to 26 | 3.125% | 3 s |
| 2 Greater | 6 to 26 | 6.25% | 3 s |
| 3 Deadly | 7 to 26 | 12.5% | 4 s |
| 4 Lethal | 9 to 26 | 25% | 5 s |

The first pulse comes 3.5 s after the poison takes; there are ten pulses, then the poison wears off (`CurePoison`, "The poison seems to have worn off."). A pulse takes 1 plus the share of the hits left, held to the range; half the time it repeats the last pulse's damage instead, as ModernUO does before AOS. The roll hashes the serial and the tick with a salt of its own.

A pulse is shown like a blow: `0x0B` to the victim's player and to whoever poisoned it, `0xA1` to everyone who sees the victim, a bandage on the victim slips, and an essence cast or an execution it had under way is interrupted. A pulse that kills is a death like any other (the same `fall` as a blow: loot, the law, `0xAF`). Whoever poisoned someone else attacks them in the law's eyes (RFC-0027 `harm`) when the poison takes and on every pulse, so poisoning an innocent is a crime and a poisoning that kills can be a murder.

> Amended by [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3: a pulse that leaves an explorer with no hits knocks it out, and the poison ends there. It dies only with no knockout charge left.

### 3. What the victim feels

When a poison takes, and every second pulse after, the victim's player reads over its head what it feels and those around read how it looks (`0xAE`, regular, hue `0x21`, ModernUO's clilocs 1042857 to 1042866 written out), from "* You feel a bit nauseous *" and "* Ann looks ill. *" for Lesser to "* You are in extreme pain, and require immediate aid! *" and "* Ann begins to spasm uncontrollably. *" for Lethal.

### 4. The green bar

Clients before `7.0.0.0` read poison from mobile flag `0x04` (`MobileFlags::with_poisoned`); from `7.0.0.0` that bit means flying, and they read it from `0x17` Healthbar, color `1`, value the level plus one (`0` clears it). So `mobile_flags` takes the viewer's client version, every `0x20`, `0x77` and `0x78` carries the bit for older clients, and a poisoned mobile's `0x20` and `0x78` are followed by `0x17` for newer ones. When the poison takes, wears off, is cured or dies with its mobile, `show_poison` tells everyone who sees it: `0x17` for newer clients, the flags again for older ones (`0x20` to its own player, `0x77` to the others).

> Amended by [RFC-0036](0036-clients-served.md) §1: the shard serves clients from 7.0.18 only, so it never sets the poison flag. `mobile_flags` takes no version, and `show_poison` sends `0x17` to everyone who sees the mobile, itself included.

### 5. Poison and cure potions

> Amended by [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §3, accepted 2026-12-30, not built yet: resistance goes by thresholds, and poison weighs on the countdown.

Both kinds share one graphic across strengths (cure `0x0F07`, poison `0x0F0A`), so the strength goes by the first word of the item's name, as the client shows it: "lesser", "greater", "deadly", or none for the regular one. Drinking needs a free hand, like the other potions.

> Amended by [RFC-0053](0053-a-name-is-only-text.md) §6: the strength goes by what the item type starts with (`Lesser`, `Greater`, `Deadly`), never by the name.

- A poison potion is drunk and poisons its drinker at its strength (lesser 0, regular 1, greater 2, deadly 3), through `Poison` with the drinker as actor. The bottle is used even when a stronger poison refuses it.
- A cure potion is refused with "You are not poisoned." when there is nothing to cure. Otherwise the bottle is used and it cures by ModernUO's chances, rolled before the command: "You feel cured of poison!" and sound `0x1E0`, or "That potion was not strong enough to cure your ailment!".

| Cure | Lesser | Regular | Greater | Deadly | Lethal |
| --- | --- | --- | --- | --- | --- |
| Lesser | 75% | 50% | 15% | never | never |
| Regular | always | 75% | 50% | 15% | never |
| Greater | always | always | always | 75% | 25% |

### 6. Venomous creatures

> Amended by [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §3, accepted 2026-12-30, not built yet: resistance goes by thresholds, and poison weighs on the countdown.

A spawn rule may name the poison its creatures' blows carry (`CreatureSpawn::poison`, `poison = "regular"` in a `[[creatures]]` table, from `"lesser"` to `"lethal"`). Half the blows such a creature lands on a living mobile poison it at that level, through `Poison` with the creature as actor, as ModernUO's `HitPoison` with a `HitPoisonChance` of 0.5 before Age of Shadows. The roll is hashed from the creature and the tick, never kept. The rule is found as the loot finds it (by home, temper, facet, name and body), so a config change reaches creatures already in the world. A blow that kills leaves no poison.

The built-in creatures get a giant spider among the skeletons and zombies of Britain's graveyard, made like ModernUO's `GiantSpider` (53 hits, 5 to 17 damage, Wrestling 57.5) with regular poison.

> Amended by [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1: there are no built-in creatures any more. The example config has the spider.

### 7. Bandages that cure

A bandage on a poisoned patient cures instead of healing, as ModernUO's `BandageContext` before Age of Shadows: the patient may be bandaged unhurt, and when the work is done the healer hears "You finish applying the bandages." and the bandage cures, through `CurePoison` with the healer as actor, only when the healer has 60 of both skills (Healing and Anatomy on people, Veterinary and Animal Lore on the rest), with a chance of `(primary - 30) / 50`, less 10 % a poison level and 2 % a slip. A cure tells the healer "You have cured the target of all poisons!" ("You have been cured of all poisons." on oneself) and the patient "You have been cured of all poisons."; a failure "You have failed to cure your target!". It heals no hits either way, and the healer's skills may rise as on any bandage.

## Invariants

1. Poison changes the world only through `Poison`, `PoisonDamage` and `CurePoison`, applied by `apply_command` and replayed by the command replay; the planner and the potions only decide what those commands carry.
2. The planner's work each tick is proportional to the poisoned mobiles, never to the mobiles in the world.
3. A client is never sent poison in mobile flag `0x04` from `7.0.0.0` on, where the bit means flying.
4. A ghost is never poisoned.

## Alternatives rejected

- **Saving the pulse clock.** It would log a fact every pulse for a state that lasts under a minute; the level, which matters, is saved, and a restart only restarts the clock.
- **One item graphic per strength.** The classic art has one bottle per kind; the name is what the player reads, so the shard reads it too.
- **Rolling the cure inside `CurePoison`.** Commands never roll (RFC-0008 invariant 2); the potion rolls and the command carries only the cure.

## Follow-ups

- Poison from poisoned weapons, the Poisoning skill, and the Cure and Arch Cure spells (front 9).
- Magery's poison spell.
- The particle effects of a cure (`0x373A`) once effects (`0x70`, `0xC0`) exist.
- Whether a pulse reveals a hidden victim, now that Hiding is on `main` (#128).
