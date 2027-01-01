# RFC-0026: People the Shard Plays: Bankers and Vendors

- **Status:** Accepted (2026-12-19; proposed 2026-12-17)
- **Amends:** [RFC-0023](0023-combat-and-death.md) §6 (resurrection: a healer, besides an ankh)
- **Amended by:** [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §6 and §7 (with no ghosts, the Temple priest restores knockout charges), [RFC-0053](0053-a-name-is-only-text.md) §3 (§1: a post is found by key, facet and home tile), [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §4 (§5: a priest of the right rank takes out an essence or sacrifices a guardian's), [RFC-0060](0060-six-races-and-divergent-growth-systems.md) §3 (§1: a shaman and the elders of each race among the people), [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §2 and §3 (§1 to §5: the Guild's officer, an exchange by grade, the auctioneer, the black market and the tax collector)
- **Owner:** `uo-ecsr` (`SpawnNpc`, `Buy`, `Sell`, `vendor_exchange`, `set_notoriety`, invulnerable mobiles), `uo-world` (`[[npcs]]` rules, roles, keywords, stock, the buy and sell gumps, healing), `uo-protocol` (`0x74`, `0x3B`, `0x9E`), `uo-types` (shop layers), `uo-db` (the `SpawnNpc`, `Buy` and `Sell` payloads), `uo-server` (the `[[npcs]]` table)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0019 (creatures, wandering), RFC-0023 (combat), RFC-0025 §3 (the bank box), `docs/design/basic-uo-parity.md` front 7

## Context

A classic shard's towns are full of people who do things for players: bankers keep their gold, vendors buy and sell, healers bring ghosts back. The shard so far plays only creatures (RFC-0019), which have a body, a name and a temper, wear nothing, and can be killed. The bank box (RFC-0025 §3) needs a banker to open it, and vendors need someone to stand at the counter.

## Decision

> Amended by [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §2 and §3 (§1 to §5), accepted 2026-12-30, not built yet: the Guild's officer, an exchange by grade, the auctioneer, the black market and the tax collector.

### 1. People

> Amended by [RFC-0060](0060-six-races-and-divergent-growth-systems.md) §3, accepted 2026-12-30, not built yet: a shaman and the elders of each race among the people.

A person the shard plays (an NPC) is a creature that wanders like a calm one and, unlike a creature:

- **wears clothes.** `GameCommand::SpawnNpc` carries its outfit, one item a layer, and gives the items in the same command, so a replay dresses it the same way. Without an outfit in the config a person gets ModernUO's vendor clothes: hair, a fancy shirt, long pants (a skirt for a woman) and shoes.
- **has a title.** It is part of the name the client shows (`"Ada the banker"`); the config's `title` defaults to the role's.
- **cannot be harmed.** It is spawned with yellow notoriety (`Notoriety::Invulnerable`). `set_combatant` refuses it as a target and a blow (`Strike`) at it is refused, so nobody can fight it. Old op-logs never held such a mobile, so the rule changes no replay.

`[[npcs]]` in the shard config lists them: `name`, `title`, `role`, `body` (`0x0190` a man by default, `0x0191` a woman), skin `hue`, `facet`, `x`, `y`, `z` (snapped to terrain), `range` (default 2) and `outfit`. Each rule keeps one person at its post: when no living NPC with its name and facet has its post as home, the spawner, which already tops creature rules up every 10 s, spawns one there.

**Roles are config, not world state.** What a person does for players is found from its rule: the shard looks the NPC up by name, facet and home tile, the way the creature spawner counts its creatures (RFC-0019). Changing a role in the config changes what the person does at once, with no command and nothing in a checkpoint.

> Amended by [RFC-0053](0053-a-name-is-only-text.md) §3: a person is found by the key of its rule, its facet and its home tile, never by its name.

### 2. Keywords

A player's speech is heard by people with a role within their range. A keyword counts only as a word of its own, in any case ("Bank!" says "bank", "banker" does not). The client's own keyword ids (`0xAD`'s keyword list) are not used: they come only from clients with the speech table, and the text is always there.

### 3. Bankers

`role = "banker"`: "bank" within 12 tiles opens the player's bank box and "balance" has the banker say what gold is in it (RFC-0025 §3). The nearest banker answers.

### 4. Vendors: buying

`role = "vendor"` with `[[npcs.sells]]` wares (an item type, a price in gold, a stock): "buy" within 3 tiles (ModernUO `BaseVendor.HandlesOnSpeech`) opens the classic buy gump of the nearest vendor.

**The gump.** ClassicUO builds it from items worn by the vendor: it reads the wares from the containers on layers `0x1A` and `0x1B` (and fails if either is missing), and `0x74` names the first. So, as ModernUO's `VendorBuy` does, the shard sends the player alone: `0x2E` for three containers on layers `0x1A` to `0x1C` (`Layer::ShopBuy`, `ShopResale`, `ShopSell`), `0x3C` with one item a ware still in stock in the first (last ware first, the units left as its amount), `0x74` with the prices and names in config order (the client reads it backwards against the `0x3C`), `0x24` on the vendor with gump `0x30`, and a greeting. These items are the client's alone, never world state: vendor `n` of the config owns the 256 serials from `0x7F000000 + n * 0x100` (slots 0 to 2 its containers, `3 + i` its `i`th ware), which the world's allocator, counting up from `0x40000000`, never reaches. A vendor sells at most 250 wares.

**The order.** The gump's `0x3B` lists display serials and units. Within 10 tiles of the vendor (ModernUO `VendorBuyReply`) and alive, the player gets each ware cut to the units left. The gold comes from the piles in the backpack, at any depth, when they hold the whole price; otherwise from the bank box, when it does (ModernUO `Banker.Withdraw`); otherwise the vendor says "Begging thy pardon, but thou canst not afford that." and the gump stays open. A ware that stacks (tile data, RFC-0025 §1) comes as stacks of at most 60,000; any other as one item a unit, at spots the shard picks in the backpack's gump. An order that would put the backpack over 550 stones is refused ("Thy backpack cannot hold all that."), where ModernUO drops what does not fit at the player's feet.

All of it is one logged `GameCommand::Buy { buyer, vendor, paid: [(pile, units)], into, wares: [(item type, units, spot)] }` (op-log code 191). The shard prices the order, picks the piles and the spots before the command, so the command neither prices nor looks: it checks that every pile and the backpack are carried by the buyer (bank box included), that no pile pays more than it holds and that every ware is an item type, then takes the gold (a pile paid out whole is gone) and puts the new stacks in, all or nothing. The vendor thanks the player with the total, the status bar shows the gold left, and `0x3B` from the shard closes the gump.

**Stock is the shard's, not the world's.** What a vendor has left lives in the shard's memory, refills every hour and on a restart (ModernUO `RestockDelay`), and never enters a checkpoint or the op-log: a replay re-runs each `Buy` as logged, and the units it carries were already cut to the stock.

### 5. Healers

> Amended by [RFC-0059](0059-essence-system-grades-colors-and-synthesis.md) §4, accepted 2026-12-30, not built yet: a priest of the right rank takes out an essence or sacrifices a guardian's.

> Amended by [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §6 and §7 (front 7): with no ghosts, nobody is raised; a Temple priest restores a knockout charge for a fee in Stones. Until RFC-0033's phase 1 lands, healers raise ghosts as here.

`role = "healer"`: a ghost that walks within 4 tiles of a healer (ModernUO `BaseHealer.OnMovement`) hears "Thou art dead, but 'tis within my power to resurrect thee. Live!" and comes back to life through the same logged `Resurrect` an ankh uses (RFC-0023), shown the same way. ModernUO asks first with its resurrection gump; here the ghost walked up to be raised, as it walks up to an ankh. A healer neither looks for line of sight nor charges, and the ghost's own step is what raises it, not the healer's.

### 6. Vendors: buying from players

A vendor with `[[npcs.buys]]` (an item type and the gold it pays a unit) buys those items back. "sell" within 3 tiles opens the sell gump of the nearest vendor that buys something; when nothing in the player's backpack is wanted, the vendor says "You have nothing I would be interested in." instead.

**The gump.** `0x9E` lists the items themselves, by their world serials: every item in the backpack, at any depth, whose type the vendor buys, with its graphic, hue, amount, the price of one unit and its name (Latin-1, as in the buy gump's `0x74`). A container that holds items is never offered, so nothing is sold with what is inside it. A vendor offers to buy at most 250 items at a time.

**The sale.** The gump's `0x9F` lists `(serial, units)` pairs; ClassicUO closes the gump itself. Within 10 tiles of the vendor and alive, the player sells each item still offered once, cut to the units in it; anything else in the list is dropped. The gold, price times units, comes as gold stacks of at most 60,000 at spots in the backpack's gump. Gold is never weighed against the backpack's limit here: a coin weighs nothing a sale could matter for (RFC-0025 §2).

All of it is one logged `GameCommand::Sell { seller, vendor, sold: [(item, units)], into, paid: [(item type, units, spot)] }` (op-log code 192). `Buy` and `Sell` are the same exchange seen from the two sides, units leaving piles the player carries and new stacks arriving in the backpack, so both run one world primitive, `vendor_exchange`, with its all-or-nothing checks; they stay two commands so the op-log says which way the gold went. The vendor says "Thank you! I bought N items. Here is your G gold." and the status bar shows the new gold.

What a vendor buys is not resold (layer `0x1B` stays empty) and its stock does not grow: the items are gone from the world, as ModernUO deletes them.

## Invariants

1. A person wears its outfit from the command that spawns it, and a replay dresses it the same (`a_banker_keeps_the_gold_of_a_player_in_its_bank_box`, the `SpawnNpc` op-log round trip).
2. Nobody can make a person a combatant or strike it (`a_ghost_keeps_its_bank_box_and_a_banker_cannot_be_harmed`, `a_banker_keeps_the_gold_of_a_player_in_its_bank_box`).
3. Keywords are whole words in any case (`keywords_are_whole_words_in_any_case`).
4. A purchase takes the gold and gives the wares together or not at all, from piles the buyer carries (`a_buyer_pays_from_its_piles_and_gets_new_stacks_all_or_nothing`).
5. A vendor sells no more than it has, and only for gold the player has and to a backpack that can hold it (`a_vendor_sells_its_stock_for_gold_from_the_backpack`).
6. The buy gump's serials never name a world entity (`display_serials_stay_out_of_the_world_and_name_their_ware`).
7. Only a healer at its post raises a ghost away from an ankh, and only within 4 tiles (`a_healer_resurrects_a_ghost_nearby`).
8. A vendor buys only what it lists, each item once and never for more units than it holds, and pays the gold in the same command that takes the items (`a_vendor_sells_its_stock_for_gold_from_the_backpack`, the `Sell` op-log round trip).

## Alternatives rejected

- **A `Role` component in the world.** It would need a new column in checkpoints for something the config already says, and a role changed in the config would not reach people already standing.
- **Wares as world items in a container the vendor wears.** Stock would then be world state, every sale a change to it and every restock a logged command, for numbers ModernUO keeps out of its saves too.
- **Bankers as creatures with a fourth temper.** A temper is a reflex toward a player coming near (RFC-0020); clothes, a title and invulnerability are not reflexes.

## Follow-ups

- Vendors reselling what they bought (layer `0x1B`), and selling by dragging items onto a vendor.
- Buying by double-click (~~or context menu~~: RFC-0010 §3), and items that do not fit dropped at the player's feet.
- The resurrection gump, line of sight to the healer, and healers who heal the living for a fee.
- Random names from a name list, as ModernUO picks them.
