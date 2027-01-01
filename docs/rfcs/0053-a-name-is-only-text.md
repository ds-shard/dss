# RFC-0053: A Name Is Only Text

- **Status:** Accepted (2026-12-30; proposed 2026-12-25)
- **Amends:** [RFC-0019](0019-creatures-that-wander.md) §3 (what a rule counts by), [RFC-0023](0023-combat-and-death.md) §8 (how a corpse finds its loot), [RFC-0026](0026-people-and-vendors.md) §1 (how a post finds who keeps it), [RFC-0029](0029-poison-and-paralysis.md) §5 (a potion's strength), [RFC-0032](0032-taming-pets-and-mounts.md) §6 (why a released pet gets its old name back)
- **Owner:** `uo-ecsr` (`RuleKey`), `uo-world` (`rule_keys.rs`, the rules that read it), `uo-db` (storage, `CommandKind` 370), `uo-server` (`key` in `uo-server.toml`)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0021 (item types), RFC-0038 (towns)

## Context

The shard told what a creature, a townsperson or a town was by the English text it showed: a goblin's loot, essence and pack, a banker's role, the guardian whose fall closes the rift, the strength of a potion and the Crown one owes tax to. #438 writes those texts in Portuguese. In a saved world each changed name would have brought a second banker to the post, left the first one deaf, and emptied the corpse of every creature already alive.

Items never had this problem but for their potions: an item is a `(IsA, item type)` and its type is an id, apart from its `Name` (RFC-0021).

## Decision

1. **A `Name` is text for people to read. No rule reads one.** What the rules know a creature, a townsperson or a collective by is a `RuleKey`: 1 to 64 lowercase ASCII letters, digits or underscores (`goblin`, `banker`, `crown`). It is a component of its own, given once and never changed (`HasRuleKey`), and it goes into the save and the op-log. A key in use is never renamed in the data either.
2. **`SpawnCreature` and `SpawnNpc` carry the key of their rule**, optional in their JSON, so older rows read as they did. `SetRuleKey { entity, key }` (`CommandKind` 370; `370..=379` reserved) gives one to what is already there: a collective the shard just made, or whoever an older save holds.
3. **A rule's creature is one with its key, facet and home tile**, for the spawner, the loot, the venom and the townsfolk's posts. Its body and temper no longer count: a rule may change them, and the creatures it already has stay its own. A species' essence, innate power, pack and the citadel's guardian go by the key alone (and where it lives, as before).
4. **Every `[[creatures]]`, `[[npcs]]` and `[[guarded]]` table and every creature of the catalog has a `key`.** A config without one is refused with the line to write. Falling back on the name would put names in saves again, and orphan whoever has one the day the key is written. Two tables may share a key, but not on the same tile.
5. **A save from before the keys gets them as the shard boots**, once, in logged `SetRuleKey`s, before any rule looks for its own. Each keyless creature is matched to the rule it lives by through facet, home tile, body and temper (a person through its post); its name decides only between rules that share all of those. So the names may have changed by then. The Crown is the one polity there is, and a town is told by where its people have their posts. Whoever lives by no rule gets no key, and is as orphaned as it was.
6. **A bottle goes by its item type.** The type of a cure or poison potion starts as ModernUO's classes do (`Lesser`, `Greater`, `Deadly`, none for the regular one), and the alchemist's draughts are `MagicWater` and `MiasmaAntidote`. Item types are already in every save, so nothing is migrated.

## Invariants

1. Changing every name in the data, in the config or in a save changes no rule: nobody comes twice, everybody serves, and the same blows leave the same loot (`tests/rule_keys.rs`).
2. A `RuleKey` is never shown to a player, and never derived from a name while the shard runs.

## What still reads text, on purpose

What a player types is matched with what players read: a pet answers to its name (RFC-0032 §3), and testimony names whoever it accuses (RFC-0038). A character is its account's, and its name only has to be free.

## Alternatives rejected

- **A table from English to Portuguese names at each comparison.** Every new text would have to be added to it, forever, or break a rule in silence.
- **The species as a prefab, `(IsA, goblin)`.** It is the closest to how items work, but instances copy or inherit what a prefab owns, so putting saved creatures under one would change what they are made of, and a townsperson is one of a kind with nothing to share. If species ever share components, the prefab can be named by the key.
- **Renaming the NPCs of a save as the shard opens it.** It hides the coupling instead of ending it.

## Follow-ups

- A creature, a person or an item type of a save keeps the text it was made with, whatever its rule calls it now. #438 has to rewrite those names, which now takes only text: who each one is no longer depends on it.
