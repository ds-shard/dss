# RFC-0025: Gold, Stacks, Weight and the Bank

- **Status:** Proposed (2026-12-17)
- **Owner:** `uo-ecsr` (`lift_part`, `drop_item_on_stack`, `ItemStack`), `uo-world` (which graphics stack, which stack a drop joins, carried weight, the bank box), `uo-db` (the `amount` of `LiftItem` and the `Stack` drop target)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0021 (item types, `Amount`), RFC-0023 (loot fills corpses with gold), `docs/design/basic-uo-parity.md` front 6

## Context

Gold already exists as an item type with an `Amount` (RFC-0021 §2), and creatures drop it as loot (RFC-0023 §8). But a stack can only move whole: lifting part of a pile took all of it, and gold dropped next to gold lay beside it as a second pile. The status bar shows no gold and a carried weight of the body alone, and nothing stops a character from carrying a house. Vendors (front 7) and the bank need gold that splits and joins.

The client already does its part. ClassicUO asks for an amount when a stack is lifted with Shift (or always, by option), sends it in `0x07`, and draws one, a few or many coins from a gold stack's amount by itself.

## Decision

### 1. Stacks split and join

An item stacks when its graphic has the `Generic` tile data flag (ModernUO and ClassicUO read it as stackable). Without tile data the shard knows only the gold coins (`0x0EED` to `0x0EEF`).

**Splitting.** `0x07` for fewer units than a stack holds lifts that many. `GameCommand::LiftItem` carries the units asked for (`amount`, absent when the whole stack goes): the lifted item keeps its serial and goes on the cursor with those units, and a new item of the same type and hue with the rest stays where the stack was, on its tile or at its spot in its container. This is ModernUO's `LiftItemDupe`, and it is the only way that works with the client: ClassicUO's cursor keeps the serial it asked for and drops it by that serial. The shard shows the new item to whoever sees that place. A worn item is never split, and only a stackable item is: a partial lift of anything else takes it whole, as before.

**Joining.** A held stack joins another stack of the same item type and hue, at most `MAX_STACK` (60,000) units together, through `DropTarget::Stack { stack }`: the stack takes the units and the held item is despawned. The shard picks it in three cases:

- the item was dropped on a matching stack within reach (on the ground or in a container it can reach);
- it was dropped on the player, which means its backpack, and the backpack holds a matching stack (the first by serial);
- it was dropped on a container's icon (a `0x08` with spot `0xFFFF, 0xFFFF`) that holds a matching stack, as ModernUO's `Container.TryDropItem`.

A drop at a spot inside an open gump never joins, as ModernUO's `OnDragDropInto`, so a player can still keep two piles apart. Stacks on the ground never join by lying on the same tile.

The decision is made before the command (tile data is not world state), so a replay never asks tile data again (RFC-0008 invariant 2).

### 2. Carried weight

A mobile carries its body (14 stones), what it wears but its bank box, everything inside those, and the item on its cursor (ModernUO's `TotalWeight`, holding included). A pile weighs its item type's weight times its amount; gold weighs a fiftieth of a stone a coin, rounded up per pile (ModernUO's 0.02, `Math.Ceiling` per pile), so 1 to 50 coins weigh one stone. The status bar (`0x11`) shows that weight, the gold among it, and the maximum, `40 + 3.5 × Str` (ModernUO with Mondain's Legacy). It is sent again after a lift or a drop that changes either.

**Overload.** A step, not a turn, by a player carrying more than the maximum plus 4 costs `5 + over / 25` stamina, twice that running (ModernUO `WeightOverloading`, unmounted). The planner works the loss out from the world before the step and, once the step is taken, logs it as `GameCommand::Tire { mobile, stam }` (op code 119), which takes stamina floored at 0 and is refused for a ghost. A player without more stamina than the loss cannot step and reads ModernUO's line for cliloc 500109, "You are too fatigued to move, because you are carrying too much weight!" ModernUO also takes the step's cost before refusing it; here a refused step costs nothing, so a fatigued player only has to wait for stamina to come back.

**Backpack limit.** A drop into the player's own backpack, or into a container or stack inside it, is refused when the backpack's contents and the dropped item with what is inside it would weigh more than 550 stones (ModernUO `Backpack.MaxWeight`). The item goes back where it was lifted from and the player reads "That container cannot hold more weight." Other containers hold any weight for now.

Nothing limits what a player lifts: ModernUO lets a player lift anything it can reach, and the overload is what stops it from walking away with it.

## Invariants

1. A partial lift leaves the rest under a new serial in the same place, and the cursor holds the serial the client asked for (`a_partial_lift_leaves_the_rest_where_the_stack_was`, `gold_splits_on_a_partial_lift_and_joins_the_gold_in_the_backpack`).
2. A refused join leaves the item on the cursor and changes nothing (`a_dropped_stack_joins_a_stack_of_its_type_and_hue`).
3. Splits and joins replay to the same world, serials included (`split_and_joined_stacks_replay_without_divergence`).
4. A `LiftItem` that lifts a whole stack keeps the stored payload it had before stacks could split.
5. Weight and gold count only what a mobile carries: never its bank box (`weight_shows_tires_walkers_and_fills_backpacks`, `gold_weighs_a_fiftieth_of_a_stone_a_coin_rounded_up`).
6. Only a step past the allowance costs stamina, and only through a logged `Tire` (`steps_cost_stamina_only_past_the_allowance`).

## Alternatives rejected

- **Leaving the original serial in place and lifting a new item.** The client's cursor holds the serial it lifted; the drop would name an item the shard no longer has on the cursor.
- **A `Stackable` component on item types.** It would duplicate the client's own tile data in every item type and in the op-log, and drift from what the client draws.
- **Joining every matching stack dropped into a container.** It takes away the only way a player has to keep two piles apart (dropping at a spot).

## Follow-ups

- A weight limit for other containers (ModernUO's 400 stones for most) and an item count limit (125).
- The bank box and the banker (this RFC, §3, with front 7's human NPCs).
