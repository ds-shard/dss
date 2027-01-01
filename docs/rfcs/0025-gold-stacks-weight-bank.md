# RFC-0025: Gold, Stacks, Weight and the Bank

- **Status:** Accepted (2026-12-19; proposed 2026-12-17)
- **Amends:** [RFC-0016](0016-names-paperdolls-status.md) §4 (carried weight and gold on the status bar)
- **Amended by:** [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §7 (Magic Stones are the currency; physical lockboxes beside the bank), [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §5 (§2: spatial bags lighten what they hold), [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §2 (§3: Magic Stones come in grades 9 to 1, changed at an exchange)
- **Owner:** `uo-ecsr` (`lift_part`, `drop_item_on_stack`, `ItemStack`), `uo-world` (which graphics stack, which stack a drop joins, carried weight, the bank box), `uo-db` (the `amount` of `LiftItem` and the `Stack` drop target)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0021 (item types, `Amount`), RFC-0023 (loot fills corpses with gold), RFC-0026 (bankers), `docs/design/basic-uo-parity.md` front 6

## Context

Gold already exists as an item type with an `Amount` (RFC-0021 §2), and creatures drop it as loot (RFC-0023 §8). But a stack can only move whole: lifting part of a pile took all of it, and gold dropped next to gold lay beside it as a second pile. The status bar shows no gold and a carried weight of the body alone, and nothing stops a character from carrying a house. Vendors (front 7) and the bank need gold that splits and joins.

The client already does its part. ClassicUO asks for an amount when a stack is lifted with Shift (or always, by option), sends it in `0x07`, and draws one, a few or many coins from a gold stack's amount by itself.

## Decision

### 1. Stacks split and join

An item stacks when its graphic has the `Generic` tile data flag (ModernUO and ClassicUO read it as stackable). Without tile data the shard knows only the gold coins (`0x0EED` to `0x0EEF`).

**Splitting.** `0x07` for fewer units than a stack holds lifts that many. `GameCommand::LiftItem` carries the units asked for (`amount`, absent when the whole stack goes): the lifted item keeps its serial and goes on the cursor with those units, and a new item of the same type, hue and wear with the rest stays where the stack was, on its tile or at its spot in its container. This is ModernUO's `LiftItemDupe`, and it is the only way that works with the client: ClassicUO's cursor keeps the serial it asked for and drops it by that serial. The shard shows the new item to whoever sees that place. A worn item is never split, and only a stackable item is: a partial lift of anything else takes it whole, as before.

**Joining.** A held stack joins another stack of the same item type and hue, at most `MAX_STACK` (60,000) units together, through `DropTarget::Stack { stack }`: the stack takes the units and the held item is despawned. What chemistry knows of the two (wear, wetness, heat) becomes the mean of their units, rounded down, so that a join never mends a pile; if either was on fire, all of it is. The shard picks it in three cases:

- the item was dropped on a matching stack within reach (on the ground or in a container it can reach);
- it was dropped on the player, which means its backpack, and the backpack holds a matching stack (the first by serial);
- it was dropped on a container's icon (a `0x08` with spot `0xFFFF, 0xFFFF`) that holds a matching stack, as ModernUO's `Container.TryDropItem`.

A drop at a spot inside an open gump never joins, as ModernUO's `OnDragDropInto`, so a player can still keep two piles apart. Stacks on the ground never join by lying on the same tile.

The decision is made before the command (tile data is not world state), so a replay never asks tile data again (RFC-0008 invariant 2).

### 2. Carried weight

> Amended by [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §5, accepted 2026-12-30, not built yet: spatial bags lighten what they hold.

A mobile carries its body (14 stones), what it wears but its bank box, everything inside those, and the item on its cursor (ModernUO's `TotalWeight`, holding included). A pile weighs its item type's weight times its amount; gold weighs a fiftieth of a stone a coin, rounded up per pile (ModernUO's 0.02, `Math.Ceiling` per pile), so 1 to 50 coins weigh one stone. The status bar (`0x11`) shows that weight, the gold among it, and the maximum, `40 + 3.5 × Str` (ModernUO with Mondain's Legacy). It is sent again after a lift or a drop that changes either.

**Overload.** A step, not a turn, by a player carrying more than the maximum plus 4 costs `5 + over / 25` stamina, twice that running (ModernUO `WeightOverloading`, unmounted). The planner works the loss out from the world before the step and, once the step is taken, logs it as `GameCommand::Tire { mobile, stam }` (op code 119), which takes stamina floored at 0 and is refused for a ghost. A player without more stamina than the loss cannot step and reads ModernUO's line for cliloc 500109, "You are too fatigued to move, because you are carrying too much weight!" ModernUO also takes the step's cost before refusing it; here a refused step costs nothing, so a fatigued player only has to wait for stamina to come back.

**Backpack limit.** A drop into the player's own backpack, or into a container or stack inside it, is refused when the backpack's contents and the dropped item with what is inside it would weigh more than 550 stones (ModernUO `Backpack.MaxWeight`). The item goes back where it was lifted from and the player reads "That container cannot hold more weight." Other containers hold any weight for now.

Nothing limits what a player lifts: ModernUO lets a player lift anything it can reach, and the overload is what stops it from walking away with it.

### 3. The bank box

> Amended by [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §2, accepted 2026-12-30, not built yet: Magic Stones come in grades 9 to 1, changed at an exchange.

> Amended by [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §7 (front 6): the currency becomes Magic Stones, heavy in the pack and exchanged at the Casa de Câmbio, and iron lockboxes keep valuables beside the bank. Until RFC-0033's phase 1 lands, gold coins are the currency as here.

A player's bank box is a container (`0x09AB`, gump `0x4A`) worn on the bank layer (`0x1D`), given through the op-log (`GiveWornItem`) the first time the player asks a banker (RFC-0026) for it. Saying "bank" as a word of its own, in any case, within 12 tiles of a banker opens it; "balance" has the banker say "Thy current bank balance is N gold.", counting the coins in the box and in containers inside it (ModernUO `Banker.OnSpeech`, range 12). A ghost gets neither.

Whether the box is open is the session's, not the world's: it stays open until the player walks more than 12 tiles from the banker who opened it, or that banker is gone, and the shard then removes the box from the owner's client (`0x1D`), which closes its gump. While it is closed, the box and everything in it are out of the owner's reach (lifting, dropping and opening are refused), and the box itself never moves.

Nobody else sees a bank box: `0x78` leaves it out of a mobile's items, and only the owner gets the `0x2E` that ClassicUO needs to know the box before `0x24` opens it. A dying player keeps it, as a ghost (it never goes into the corpse), and its weight and gold never count as carried (§2).

## Invariants

1. A partial lift leaves the rest under a new serial in the same place, and the cursor holds the serial the client asked for (`a_partial_lift_leaves_the_rest_where_the_stack_was`, `gold_splits_on_a_partial_lift_and_joins_the_gold_in_the_backpack`).
2. A refused join leaves the item on the cursor and changes nothing (`a_dropped_stack_joins_a_stack_of_its_type_and_hue`).
3. Splits and joins replay to the same world, serials included (`split_and_joined_stacks_replay_without_divergence`).
4. A `LiftItem` that lifts a whole stack keeps the stored payload it had before stacks could split.
5. Weight and gold count only what a mobile carries: never its bank box (`weight_shows_tires_walkers_and_fills_backpacks`, `gold_weighs_a_fiftieth_of_a_stone_a_coin_rounded_up`).
6. Only a step past the allowance costs stamina, and only through a logged `Tire` (`steps_cost_stamina_only_past_the_allowance`).
7. Only its owner sees or reaches a bank box, only near a banker, and a ghost keeps it (`a_banker_keeps_the_gold_of_a_player_in_its_bank_box`, `a_ghost_keeps_its_bank_box_and_a_banker_cannot_be_harmed`).

## Alternatives rejected

- **Leaving the original serial in place and lifting a new item.** The client's cursor holds the serial it lifted; the drop would name an item the shard no longer has on the cursor.
- **A `Stackable` component on item types.** It would duplicate the client's own tile data in every item type and in the op-log, and drift from what the client draws.
- **Joining every matching stack dropped into a container.** It takes away the only way a player has to keep two piles apart (dropping at a spot).

## Follow-ups

- A weight limit for other containers (ModernUO's 400 stones for most) and an item count limit (125).
- ~~The bank box and the banker (this RFC, §3, with front 7's human NPCs).~~ [RFC-0026](0026-people-and-vendors.md) §3.
