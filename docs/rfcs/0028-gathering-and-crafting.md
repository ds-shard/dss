# RFC-0028: Gathering and Crafting

- **Status:** Accepted (2026-12-19; proposed 2026-12-18)
- **Amended by:** [RFC-0044](0044-tier-ore-in-veins-and-bodies.md) §2 to §4 and §7 (§1 and §2: ore is also dug out of the veins a Labyrinth cycle lays, whose units are world state; §4: a forge also makes steel, of iron ingots), [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §1 and §6 (§1 to §6: six material tiers, Magic Water in the upper ones, and recipes learnt from the parts of monsters)
- **Owner:** `uo-world` (`harvest.rs`: tools, tiles, banks, the timed swing; `crafting.rs`: the craft menu; `data/recipes.toml`, read by `recipes.rs`: what each craft makes; `smelting.rs`: ore into ingots; `blacksmithy.rs`: the smith's anvil and forge; `alchemy.rs`: the draughts), `uo-ecsr` (`Gather`, `Craft`), `uo-db` (their payloads), `uo-protocol` (`0xB1`)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0015 §5 (skill gains), RFC-0021 (item types), RFC-0025 (stacks, weight), `docs/design/basic-uo-parity.md` front 15 and front 8 (the target cursor)

## Context

A classic shard's economy starts with players who dig ore and chop trees, and turn them into things others use. The shard already has skills that gain with use, item types, stacks, weight and a target cursor; it has no resource in the world and nothing that makes an item.

## Decision

> Amended by [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §1 and §6 (§1 to §6), accepted 2026-12-30, not built yet: six material tiers, Magic Water in the upper ones, and recipes learnt from the parts of monsters.

### 1. Gathering

A tool asks for a target (`0x6C`, neutral, ground allowed) when double-clicked: a pickaxe or a shovel digs ore, an axe (hatchet, axe, double, battle, large battle, two-handed, executioner's) chops wood. An axe works only from the hands ("The axe must be equipped for any serious wood chopping."), a pickaxe also from the pack. What the tile picked gives goes by its graphic, ModernUO's lists:

- **ore** from mountain and cave land tiles and cave floor statics `0x053B..=0x054F`;
- **wood** from tree statics.

> Amended by [RFC-0044](0044-tier-ore-in-veins-and-bodies.md): the same tools dig a vein, an item a Labyrinth cycle lays, for the ore of its metal. Which metal a rock holds is in [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.3.

ClassicUO sends no graphic for land, so a land tile is looked up in the map: without client data only statics can be gathered from. With it, a static must stand on the tile picked. The tile must be within 2 tiles.

**Banks.** Each resource keeps a bank per block of tiles (ore 8×8 holding 10 to 34 units, wood 4×3 holding 20 to 45), rolled when first touched. The first take sets when the bank fills again (ore 10 to 20 minutes, wood 20 to 30), as ModernUO's `HarvestBank`. Banks are the shard's memory, like vendor stock (RFC-0026 §4): never saved, never logged; a restart fills them.

**The swing.** The player swings (action 11 for ore, 13 for wood, a mining or chopping sound) and the work is done 1.6 s later (32 ticks). One player gathers once at a time. When it is done the player must still be alive, have the tool and stand within reach, and the bank still hold enough; then the skill (Mining or Lumberjacking) is checked with the chance growing from 0.0 to sure at 100.0, and gains as any use (RFC-0015 §5).

### 2. The units gathered

A success gives one iron ore or ten logs. They join a stack of their type in the backpack when the type stacks (tile data, RFC-0025 §1), else make a new one, through one logged `GameCommand::Gather { mobile, item_type, amount, into, joins, at }` (op-log code 240). The shard picked the stack or the spot, so the command neither looks nor rolls: it checks that the player lives, carries `into` and `joins`, and that `joins` is a stack of the same type and plain hue with room. A backpack that would go past 550 stones loses the units ("Your backpack is full, so the ore you mined is lost."). Iron ore (`IronOre`, `0x19B9`, 12 stones) and logs (`Log`, `0x1BDD`, 2 stones) are built-in item types, defined the first time they are needed unless the configuration defines them.

A new character with Mining finds a pickaxe in its pack, one with Lumberjacking a hatchet, as ModernUO gives them (it puts the hatchet in the hands; here the player equips it).

### 3. Crafting

**The menu.** Double-clicking a carpentry tool the player carries (saw, dovetail saw, the planes, draw knife, froe, inshave, scorp) opens ModernUO's craft gump (`0xDD`, 530×437): the categories on the left, the items of the one picked on the right, a notice area, EXIT and MAKE LAST. Names are the client's clilocs. Buttons keep ModernUO's ids (`1 + kind + index × 7`: kind 0 a category, 1 an item, 6 the menu's own). The client answers with `0xB1`; the shard keeps which menu each session has open and ignores an answer to any other. Any reply button closes the gump in the client, so the shard sends it again after every answer but EXIT.

**The recipes.** Carpentry before Age of Shadows, the items made of logs alone, in plain wood (ModernUO `DefCarpentry`): barrel staves and lid; foot stool, stool, chairs, bench, thrones, nightstand, tables; wooden box, crates, wooden chest; shepherd's crook, quarter staff, gnarled staff, wooden shield. Each needs a range of Carpentry and a number of logs from anywhere in the backpack. The items are built-in item types like ore and logs; their graphics make the containers open, and the staves and shield fight, as the existing tables say.

**The craft.** Below the item's lowest skill the notice says so, as it does when the logs are too few. Otherwise the saw sounds and the craft is done 1.25 s later (25 ticks). The chance is a half at the lowest skill and grows to sure at the highest (ModernUO's `GetChanceAtMin` of 0.5), rolled from the crafter and the tick; the skill gains as any use. A success uses up the logs and puts the item in the backpack; a failure loses half of them, at least one ("You failed to create the item, and some of your materials are lost."). Both are one logged `GameCommand::Craft { mobile, used, made }` (op-log code 241): units leave the piles the shard picked, a pile used up whole is gone, and `made`, on a success, is units of one item type in a container the crafter carries, joining a stack of theirs the shard named or making a new one (one unit for a made item; more for smelted ingots). An item that would take the backpack past 550 stones is not made and nothing is lost. A new character with Carpentry starts with a saw.

### 4. Smelting

> Amended by [RFC-0044](0044-tier-ore-in-veins-and-bodies.md) §7: a forge also makes steel, of iron ingots.

Double-clicking ore the player carries asks for a target ("Select the forge on which to smelt the ore, or another pile of ore with which to combine it."). Picking a forge within 2 tiles, an item or a static of a forge's graphic (the forge `0x0FB1`, the large forges' parts `0x197A..=0x19A9`, `0x2DD8`; a static must stand on the tile when the shard has the map), checks Mining from 25.0 to sure at 75.0 (ModernUO's iron difficulty of 50, give or take 25), and gains as any use. A success turns the whole pile into iron ingots in the backpack: two a large ore, one a medium, one for two small (ModernUO `Ore.cs`); a failure burns half the pile away, so a lone ore is lost (ModernUO keeps it as a smaller ore, a graphic the shard does not track). Smelting takes no time. Either is one logged `Craft`: the ore leaves its pile and the ingots, on a success, join a stack of ingots in the backpack or make a new one. An ingot weighs a tenth of a stone, rounded up per pile, as gold weighs a fiftieth.

### 5. Blacksmithy

A smith's hammer, tongs or sledge hammer the player carries opens the same craft menu with ModernUO's blacksmithy (`DefBlacksmithy` before Age of Shadows, iron ingots only): ringmail, chainmail, platemail, helmets, shields, and the bladed, axe, polearm and bashing weapons the weapon table knows (the war mace waits for its row). The menu opens only within 2 tiles of an anvil and a forge, items or statics ("You must be near an anvil and a forge to smith items."), and both are checked again when the craft starts and ends. The hammer sounds, the craft takes the same 1.25 s, and the chance starts at none at the item's lowest skill (ModernUO's `GetChanceAtMin` of 0.0), so the lowest skills below zero let a novice try a buckler or a dagger. A success uses the ingots and puts the item in the backpack; a failure loses half of them, through the same `Craft`. Carpentry and blacksmithy share one menu, each with its own table in `data/recipes.toml`; make last remembers each craft apart. A new character with Blacksmithy starts with a smith's hammer.

### 6. Alchemy

*Added 2026-12-24.* A mortar and pestle (`MortarPestle`, `0x0E9B`) the player carries opens the same menu, with ModernUO's title and grinding sound, on Rafdonia's two draughts: Magic Water and the miasma antidote. They have no cliloc, so the menu writes their names itself, with what each takes. The skill is `alquimia_agua_magica` ([RFC-0046](0046-original-skills-catalog.md)); the chance is a half at a draught's lowest skill, as in carpentry, and a failure loses half the reagent, at least one unit. A recipe may name its own reagent in place of its craft's one resource. Bottles stack in the backpack where the client's tile data says they do. A new character with Alchemy starts with a mortar and pestle. Which reagents, how many and from what skill are provisional numbers of [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §3.3.

## Invariants

1. A tool gathers only what its tile gives, within reach, from a bank that holds enough (`a_miner_digs_ore_and_a_lumberjack_chops_logs_into_the_backpack`, `ore_lies_in_mountains_and_caves_and_wood_in_trees`).
2. A bank empties and fills again only after its wait (`a_bank_empties_and_fills_again_after_its_wait`).
3. Gathered units join only a carried stack of their type and hue with room, or make a new one, and a replay re-runs the logged `Gather` without rolling (`gathered_units_join_a_carried_stack_of_their_type_or_make_a_new_one`, the op-log round trip).
4. A craft uses up only carried piles that hold the units and makes at most one item in a carried container, all or nothing (`a_crafter_uses_up_its_logs_and_makes_one_item_all_or_nothing`).
5. A craft's units join only a carried stack of their type and plain hue that the craft does not also use up (`smelted_ingots_join_a_carried_stack_or_start_one`).
6. Ore becomes ingots only at a forge in reach (`a_miner_smelts_ore_into_ingots_at_a_forge`, `a_large_ore_gives_two_ingots_and_small_ore_one_for_two`).
7. A smith crafts only by an anvil and a forge in reach, and what it makes is armor, a shield or a weapon the shard knows (`a_smith_makes_a_dagger_from_ingots_at_an_anvil_and_a_forge`, `what_a_smith_makes_is_armor_a_shield_or_a_weapon_the_shard_knows`).
8. The menu answers only the session that has it open; too little skill or wood changes nothing; a craft that succeeds makes the item after its time (`a_carpenter_makes_a_stool_from_logs_through_the_craft_menu`, `the_chance_is_a_half_at_the_lowest_skill_and_sure_at_the_highest`).
9. A draught takes only its own reagent, from the skill it asks, and alchemy can be learned from zero (`an_alchemist_brews_magic_water_from_two_magic_stones`, `an_antidote_needs_an_adept_and_shields_who_drinks_it`, `a_novice_learns_alchemy_on_magic_water`).

## Alternatives rejected

- **Banks as world state.** Every harvest and refill would be a logged change to numbers no player sees; ModernUO keeps them out of its saves too.
- **Gathering as `SpawnItemIn` plus a merge.** Two commands for one act, and the op-log would not say that the ore was dug.

## Follow-ups

- ~~Colored ores by vein and skill~~ (RFC-0033 §3.3 and [RFC-0044](0044-tier-ore-in-veins-and-bodies.md)); colored woods, granite, sand, and Felucca's double harvest.
- Tools that wear out (`UsesRemaining`), and a hatchet equipped at character creation.
- Fishing; skinning and carving corpses with a blade.
- Items that do not fit dropped at the player's feet, as ModernUO's `PlaceAtFeetIfFull`.
- Boards, exceptional quality and the maker's mark, colored woods, the item details page, LAST TEN, more pages, and items that need other resources (kegs, instruments, cloth).
- The classic potions (heal, refresh, cure) on the alchemist's menu, and bottles to fill.
- Tailoring, tinkering and the other craft skills on the same menu; colored metals, repairs, smelting items back, the war mace.
- Combining two piles of ore, and ore smelted from the ground beside the player.
