# RFC-0028: Gathering and Crafting

- **Status:** Proposed (2026-12-18)
- **Owner:** `uo-world` (`harvest.rs`: tools, tiles, banks, the timed swing; crafting), `uo-ecsr` (`Gather`), `uo-db` (the `Gather` payload)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0015 §5 (skill gains), RFC-0021 (item types), RFC-0025 (stacks, weight), `docs/design/basic-uo-parity.md` front 15 and front 8 (the target cursor)

## Context

A classic shard's economy starts with players who dig ore and chop trees, and turn them into things others use. The shard already has skills that gain with use, item types, stacks, weight and a target cursor; it has no resource in the world and nothing that makes an item.

## Decision

### 1. Gathering

A tool asks for a target (`0x6C`, neutral, ground allowed) when double-clicked: a pickaxe or a shovel digs ore, an axe (hatchet, axe, double, battle, large battle, two-handed, executioner's) chops wood. An axe works only from the hands ("The axe must be equipped for any serious wood chopping."), a pickaxe also from the pack. What the tile picked gives goes by its graphic, ModernUO's lists:

- **ore** from mountain and cave land tiles and cave floor statics `0x053B..=0x054F`;
- **wood** from tree statics.

ClassicUO sends no graphic for land, so a land tile is looked up in the map: without client data only statics can be gathered from. With it, a static must stand on the tile picked. The tile must be within 2 tiles.

**Banks.** Each resource keeps a bank per block of tiles (ore 8×8 holding 10 to 34 units, wood 4×3 holding 20 to 45), rolled when first touched. The first take sets when the bank fills again (ore 10 to 20 minutes, wood 20 to 30), as ModernUO's `HarvestBank`. Banks are the shard's memory, like vendor stock (RFC-0026 §4): never saved, never logged; a restart fills them.

**The swing.** The player swings (action 11 for ore, 13 for wood, a mining or chopping sound) and the work is done 1.6 s later (32 ticks). One player gathers once at a time. When it is done the player must still be alive, have the tool and stand within reach, and the bank still hold enough; then the skill (Mining or Lumberjacking) is checked with the chance growing from 0.0 to sure at 100.0, and gains as any use (RFC-0015 §5).

**The units.** A success gives one iron ore or ten logs. They join a stack of their type in the backpack when the type stacks (tile data, RFC-0025 §1), else make a new one, through one logged `GameCommand::Gather { mobile, item_type, amount, into, joins, at }` (op-log code 240). The shard picked the stack or the spot, so the command neither looks nor rolls: it checks that the player lives, carries `into` and `joins`, and that `joins` is a stack of the same type and plain hue with room. A backpack that would go past 550 stones loses the units ("Your backpack is full, so the ore you mined is lost."). Iron ore (`IronOre`, `0x19B9`, 12 stones) and logs (`Log`, `0x1BDD`, 2 stones) are built-in item types, defined the first time they are needed unless the configuration defines them.

**Starting tools.** A new character with Mining finds a pickaxe in its pack, one with Lumberjacking a hatchet, as ModernUO gives them (it puts the hatchet in the hands; here the player equips it).

### 2. Crafting

Comes in the following PRs of front 15: a tool opens the classic craft menu (the gump), a pick checks the skill against the item's range, uses up the resources and puts the item in the backpack through one logged command. Carpentry from logs first, then smelting ore at a forge and blacksmithing from ingots.

## Invariants

1. A tool gathers only what its tile gives, within reach, from a bank that holds enough (`a_miner_digs_ore_and_a_lumberjack_chops_logs_into_the_backpack`, `ore_lies_in_mountains_and_caves_and_wood_in_trees`).
2. A bank empties and fills again only after its wait (`a_bank_empties_and_fills_again_after_its_wait`).
3. Gathered units join only a carried stack of their type and hue with room, or make a new one, and a replay re-runs the logged `Gather` without rolling (`gathered_units_join_a_carried_stack_of_their_type_or_make_a_new_one`, the op-log round trip).

## Alternatives rejected

- **Banks as world state.** Every harvest and refill would be a logged change to numbers no player sees; ModernUO keeps them out of its saves too.
- **Gathering as `SpawnItemIn` plus a merge.** Two commands for one act, and the op-log would not say that the ore was dug.

## Follow-ups

- Colored ores and woods by vein and skill, granite, sand, and Felucca's double harvest.
- Tools that wear out (`UsesRemaining`), and a hatchet equipped at character creation.
- Fishing; skinning and carving corpses with a blade.
- Items that do not fit dropped at the player's feet, as ModernUO's `PlaceAtFeetIfFull`.
