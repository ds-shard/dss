# RFC-0032: Taming, Pets and Mounts

- **Status:** Accepted (2026-12-19; proposed 2026-12-18)
- **Amends:** [RFC-0019](0019-creatures-that-wander.md) §1 and §3 (a creature with a master is not counted by its rule; the default rules include horses)
- **Amended by:** [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3 (§3: someone knocked out gives no orders, and no pet attacks one)
- **Owner:** `uo-world` (taming, the pet planner, speech orders, mounting by double-click), `uo-ecsr` (`ControlledBy`, `RiddenBy`, `PetOrder`, `Tame`, `OrderPet`, `ReleasePet`, `Mount`, `Dismount`), `uo-db` (storage, `CommandKind` 220 to 224), `uo-server` (default horses)
- **Depends on:** RFC-0001 (relationships), RFC-0008 (op-log, command replay), RFC-0015 (skills and gains), RFC-0019 (creatures), RFC-0023 (combat), RFC-0027 (notoriety)

## Context

Front 13 of `docs/design/basic-uo-parity.md`: in basic UO a player tames an animal with Animal Taming, the animal follows and obeys spoken orders ("all follow me", "all kill"), and a tamed horse, llama or ostard can be ridden. Today every creature belongs to the shard: it wanders, flees or attacks by its temper (RFC-0020), and nobody can own one.

The rules follow ModernUO before Age of Shadows (`AnimalTaming.cs`, `BaseCreature.OnSpeech`, `BaseAI.DoOrder*`, `BaseMount`), without bonding, pet friends, transfers, stables, renaming or pack animals' packs.

## Decision

### 1. Ownership is a relationship

A tamed creature carries the exclusive pair `(ControlledBy, master)`, the relationship RFC-0001 already names. It is world state: saved, logged as facts and rewound. Flecs drops the pair when the master is deleted, and the creature goes wild again. A creature with a master:

- never wanders, flees or attacks by its temper (the wander planner and the reflexes skip it);
- is not counted by its spawn rule, which spawns a new one in its place;
- shows its master's notoriety to every viewer (ModernUO `MobileNotoriety`), unless it is at war with that viewer; harming it is a crime when harming its master would be, except for the master itself.

Its standing order is the instance-owned component `PetOrder`, saved with it:

| Order | What the pet does |
|---|---|
| `Follow(target)` | Walks to within one tile of `target` (its master after taming), running when four or more tiles behind; waits while `target` is offline, elsewhere or past 18 tiles. |
| `Guard` | Follows its master and attacks whoever fights its master. |
| `Attack(target)` | Fights `target` (its combatant); when the fight ends it stops. |
| `Stay` / `Stop` | Stands where it is; `Stop` also ends its fight. |

### 2. Taming

Animal Taming (skill `35`) is used from the skill window (`0x12`, RFC-0015) and asks for a target. The target must be a creature in `taming::min_skill` (a table by body with ModernUO's `MinTameSkill`), without a master, within 2 tiles, and the tamer must have at least `MinTameSkill - 24.9` and fewer than 5 pets (ModernUO `FollowersMax`, every animal here taking one control slot). One taming at a time per creature and per tamer.

Taming takes 4 to 7 rounds of 3 seconds (rolled by hashing tamer and tick). Each round the tamer says one of ModernUO's four phrases over its head; a tamer who goes more than 6 tiles away, dies, or whose creature dies or is tamed by someone else, stops. After the last round the skill is checked with `Difficulty::Range { min: MinTameSkill - 25.0, max: MinTameSkill + 25.0 }`: success applies `GameCommand::Tame { tamer, creature }` (`CommandKind` 220), which relates the pair, ends the creature's fight and sets `Follow(tamer)`; failure says "You fail to tame the creature.". The taming planner is not world state: a restart drops tamings in progress.

### 3. Orders by speech

A living master's speech orders its pets within 14 tiles (ModernUO `RangePerception`): `all ...` orders every pet, a speech starting with a pet's name orders that one. `follow me`, `come` follow the master; `guard`/`guard me` guard; `stay`, `stop` as above; `kill`/`attack` and `follow` without `me` ask for a target (`0x6C`). `release` turns the pet wild (`GameCommand::ReleasePet`, `CommandKind` 222). Each order is `GameCommand::OrderPet { master, pet, order }` (`CommandKind` 221), refused when the pet is not the master's or either is dead; `Attack` also sets the combatant (never the master) and `Stop` drops it. Ordering an attack counts for the law as the master's own attack on the target. A pet answers to its name with or without a leading `a`/`an`. There is no confirmation before release yet.

> Amended by [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3: `OrderPet` and `ReleasePet` are also refused while the master lies knocked out, and so is `Attack` on someone knocked out.

The pet planner (`pets::Pets`) walks only controlled creatures, like the combat planner walks only fighters: a pet with a `Follow` order walks after its target, and one that guards, or whose attack is over, after its master, when more than one tile away (one step every walking or running period); a guarding pet with no fight gets `Attack` on the first mobile within 10 tiles that fights its master. Steps are `Move` commands, fights are `Attack` and `Strike`, so the replay re-runs them.

### 4. Mounts

Horses, llamas and ostards are mountable (`uo_ecsr::mount_item`, ModernUO's body to mount-item table). A living master double-clicks its own mountable pet within one tile and not already riding: `GameCommand::Mount { rider, mount }` (`CommandKind` 223) relates `(mount, RiddenBy, rider)`, takes the mount out of the spatial grid (like an offline character, it keeps its place) and gives the rider a worn mount item on layer `0x19` with the mount's graphic and name. ClassicUO draws the rider mounted and moves it at riding speed. Double-clicking oneself while riding dismounts: `GameCommand::Dismount { rider }` (`CommandKind` 224) deletes the mount item, drops the pair and puts the mount on the rider's tile facing its way. A rider dismounts when it dies (`kill` first gets it off, so the mount is not left in the corpse) or is deleted; logging out keeps it mounted. While ridden, the mount cannot be a combatant, hears no orders, is not walked by the pet planner and cannot be released. The default shard spawns two calm horses near the birth tile.

## Invariants

1. Ownership, orders and riding change only through `Tame`, `OrderPet`, `ReleasePet`, `Mount` and `Dismount` (and a rider's death or deletion, which dismounts it), applied by `apply_command` and replayed by the command replay; a mount item and its `RiddenBy` pair always come and go together.
2. The pet and taming planners' work each tick is proportional to the controlled creatures and the tamings in progress, never to the creatures in the world.
3. A ridden mount is never in the spatial grid, never planned, never attacked.

## Alternatives rejected

- **A `Tamed` flag in `Creature`.** It cannot say who owns the creature, and RFC-0001 models ownership as `ControlledBy`.
- **The mount inside the mount item (`ContainedIn`), as ModernUO internalizes it.** Item code that walks contents (weight, corpses, containers) would meet a mobile; a dedicated pair keeps mobiles out of containers.
- **A mount item made up on the wire.** It needs an item serial nobody else uses; a real worn item gets one from the allocator and is saved with the rider.

## Follow-ups

- Bonding, pet friends, transfer, stables, renaming (`0x75`), and a confirmation before release. Pack animals' packs came with RFC-0033 (`packs.rs`).
- Pets that get angry while being tamed, loyalty and hunger, and pets that go wild when neglected.
- Each blow of a pet counting against its master (today only the order to attack does).
- Animal Lore gains during taming, and creatures that take several tamers to tame.
