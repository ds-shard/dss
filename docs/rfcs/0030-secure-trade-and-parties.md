# RFC-0030: Secure Trade and Parties

- **Status:** Proposed (2026-12-18)
- **Owner:** `uo-world` (trade windows, `trade.rs`), `uo-ecsr` (`GameCommand::Trade`), `uo-protocol` (`0x6F` both ways), `uo-db` (`CommandKind` 250)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0025 (backpack weight limit), RFC-0026 (gold)

## Context

Two players cannot hand each other anything safely: one drops an item on the ground and hopes the other picks it up first. Basic UO has the secure trade window for that, and parties for playing together (front 14 of `docs/design/basic-uo-parity.md`). This RFC covers the trade; parties follow in their own section, in a later change.

The rules follow ModernUO's `SecureTrade`, `SecureTradeContainer` and `PlayerMobile.CheckTrade`, and the window follows ClassicUO's `TradingGump`.

## Decision

### 1. The trade window

**Opening.** A player opens a trade by dropping an item (`0x08`) on another player who is online, alive, on the same facet within 2 tiles, and in no other trade. A player already trading with someone else is refused ("You are already trading with someone else."), and so is a drop on a player in another trade ("That person is already involved in a trade."). The item goes back where it was lifted from.

**Offering.** The dropped item becomes an offer, as does any item the player drops in its own box of the window, on an item lying there, or on its partner again. An offer goes into the player's own backpack in the world (`DropItem`, so the backpack weight limit of RFC-0025 §2 holds) and lies in the box at the spot it was dropped (the box is 110 by 80 pixels). Who offers what is the shard's, not the world's: nothing saves or logs it, as an open bank box is the session's. While it is offered, an item is hidden from its owner's backpack gump, cannot be used, and only its owner can lift it, which withdraws it. A drop in the partner's box is refused.

**Accepting.** Each player ticks its accept box (`0x6F` action 2). Anything offered, withdrawn, or changed (a stack whose amount moved, an item that left the backpack) clears both boxes, so a player only ever accepts what the window shows. When both are ticked, the exchange is checked again: each backpack must still hold what it receives without passing 550 stones, counting what leaves it; if one would not, its player reads "That container cannot hold more weight.", the other "Their backpack cannot hold more weight.", and both boxes clear.

**The exchange.** The completed trade is one logged command, `GameCommand::Trade { first, second }` (op code 250): each side names its player, its backpack and the items it gives, and every item given goes into the other side's backpack at the spot it had, all or nothing. The world refuses it if a player is dead, a backpack is not worn by its side's player, or an item is not carried by its giver or is given twice. A replay moves the same items and never asks who offered what.

**Cancelling.** The trade is cancelled when a player closes its window (`0x6F` action 1), logs out or dies, or when the two are no longer on one facet within 2 tiles (checked every tick, as ModernUO's `ValidateAllTrades`). Nothing moves: the offers are already in their owners' backpacks and show there again.

Gold from the bank (`0x6F` action 3, the ledger of newer clients) is read and ignored for now; gold coins are offered like any item.

### 2. On the wire

The two boxes are containers only the clients know, with serials from `0x7E00_0000` up (two per trade), below the vendors' display serials.

- To open: to each player, `0x25` of the partner's box on the partner and of its own box on itself (graphic `0x1E5E`), then `0x6F` action 0 (47 bytes: the partner, the player's own box, the partner's box, a flag and the partner's name in 30 Latin-1 bytes). ClassicUO draws nothing unless it already knows both boxes.
- An offer: `0x25` of the item in its owner's box, to both players. A withdrawn offer: `0x1D` to the partner (the owner's client lifted it).
- The accept boxes: `0x6F` action 2 (17 bytes), to each player for its own box, with its own state first and its partner's second.
- To close: `0x6F` action 1 to each player for its own box, and `0x1D` of both boxes, which takes what lay in them off the client; an offer that stays shows in its owner's open backpack again (`0x25`).

From the client, `0x6F` names the player's own box: action 1 cancels, action 2 carries the new state of its accept box as a `u32`, action 3 the gold and platinum offered from the bank.

## Invariants

1. Nothing changes hands unless both players accepted what both windows show, and then all of it does, in one logged `Trade` (`two_players_swap_gold_through_a_secure_trade`, `a_trade_swaps_what_each_side_gives_all_or_nothing`).
2. Only its owner lifts an offer, and an offer is never in two places on a client: in the window, not the backpack gump (`two_players_swap_gold_through_a_secure_trade`).
3. A cancelled trade moves nothing in the world.
4. The `Trade` payload keeps its pinned JSON shape (`command_payloads_keep_their_pinned_json_shape`), and `0x6F` encodes and decodes both ways (`secure_trade_0x6f_both_ways`).

## Alternatives rejected

- **Trade boxes as world items, as ModernUO's `SecureTradeContainer`.** Every offer and withdrawal would be logged as moves into and out of an item that exists only for the trade, and a crash mid-trade would leave items in a box nobody wears. Keeping offers in the backpack makes a cancel free and a crash harmless.
- **Logging each offer.** The op-log records world changes; an offer changes nothing until both accept.

## Follow-ups

- Parties: invite, accept and decline, party chat, leaving, shared health bars (`0xBF` sub `0x06`), in a section of their own.
- Gold and platinum from the bank in the window (`0x6F` actions 3 and 4).
- Letting the partner open an offered container to look inside.
