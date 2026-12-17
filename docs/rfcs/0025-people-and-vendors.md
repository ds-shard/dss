# RFC-0025: People the Shard Plays: Bankers and Vendors

- **Status:** Proposed (2026-12-17)
- **Owner:** `uo-ecsr` (`SpawnNpc`, `set_notoriety`, invulnerable mobiles), `uo-world` (`[[npcs]]` rules, roles, keywords), `uo-db` (the `SpawnNpc` payload), `uo-server` (the `[[npcs]]` table)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0019 (creatures, wandering), RFC-0023 (combat), RFC-0024 §3 (the bank box), `docs/design/basic-uo-parity.md` front 7

## Context

A classic shard's towns are full of people who do things for players: bankers keep their gold, vendors buy and sell, healers bring ghosts back. The shard so far plays only creatures (RFC-0019), which have a body, a name and a temper, wear nothing, and can be killed. The bank box (RFC-0024 §3) needs a banker to open it, and vendors need someone to stand at the counter.

## Decision

### 1. People

A person the shard plays (an NPC) is a creature that wanders like a calm one and, unlike a creature:

- **wears clothes.** `GameCommand::SpawnNpc` carries its outfit, one item a layer, and gives the items in the same command, so a replay dresses it the same way. Without an outfit in the config a person gets ModernUO's vendor clothes: hair, a fancy shirt, long pants (a skirt for a woman) and shoes.
- **has a title.** It is part of the name the client shows (`"Ada the banker"`); the config's `title` defaults to the role's.
- **cannot be harmed.** It is spawned with yellow notoriety (`Notoriety::Invulnerable`). `set_combatant` refuses it as a target and a blow (`Strike`) at it is refused, so nobody can fight it. Old op-logs never held such a mobile, so the rule changes no replay.

`[[npcs]]` in the shard config lists them: `name`, `title`, `role`, `body` (`0x0190` a man by default, `0x0191` a woman), skin `hue`, `facet`, `x`, `y`, `z` (snapped to terrain), `range` (default 2) and `outfit`. Each rule keeps one person at its post: when no living NPC with its name and facet has its post as home, the spawner, which already tops creature rules up every 10 s, spawns one there.

**Roles are config, not world state.** What a person does for players is found from its rule: the shard looks the NPC up by name, facet and home tile, the way the creature spawner counts its creatures (RFC-0019). Changing a role in the config changes what the person does at once, with no command and nothing in a checkpoint.

### 2. Keywords

A player's speech is heard by people with a role within their range. A keyword counts only as a word of its own, in any case ("Bank!" says "bank", "banker" does not). The client's own keyword ids (`0xAD`'s keyword list) are not used: they come only from clients with the speech table, and the text is always there.

### 3. Bankers

`role = "banker"`: "bank" within 12 tiles opens the player's bank box and "balance" has the banker say what gold is in it (RFC-0024 §3). The nearest banker answers.

## Invariants

1. A person wears its outfit from the command that spawns it, and a replay dresses it the same (`a_banker_keeps_the_gold_of_a_player_in_its_bank_box`, the `SpawnNpc` op-log round trip).
2. Nobody can make a person a combatant or strike it (`a_ghost_keeps_its_bank_box_and_a_banker_cannot_be_harmed`, `a_banker_keeps_the_gold_of_a_player_in_its_bank_box`).
3. Keywords are whole words in any case (`keywords_are_whole_words_in_any_case`).

## Alternatives rejected

- **A `Role` component in the world.** It would need a new column in checkpoints for something the config already says, and a role changed in the config would not reach people already standing.
- **Bankers as creatures with a fourth temper.** A temper is a reflex toward a player coming near (RFC-0020); clothes, a title and invulnerability are not reflexes.

## Follow-ups

- Vendors: buying (`0x74`, `0x24` gump `0x30` with `0x3C`, `0x3B`) and selling (`0x9E`, `0x9F`), with stock that restocks on a timer (this RFC, next sections).
- Healers who resurrect ghosts.
- Random names from a name list, as ModernUO picks them.
