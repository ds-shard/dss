# RFC-0030: Secure Trade and Parties

- **Status:** Accepted (2026-12-19; proposed 2026-12-18)
- **Amends:** [RFC-0016](0016-names-paperdolls-status.md) §4 and invariant 2 (party members see each other's real hits)
- **Amended by:** [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §2 and §3 (§1: both players may open an offered container; a knocked-out player does not trade; §3: a party loots the corpse of a member who lets it, and sees its members' stamina and mana), [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §3 and §4 (§3: loot dice, the auction and debt of an essence, and how a party enters a crack)
- **Owner:** `uo-world` (trade windows, `trade.rs`; parties, `party.rs`), `uo-ecsr` (`GameCommand::Trade`), `uo-protocol` (`0x6F` and `0xBF` sub `0x06` both ways), `uo-db` (`CommandKind` 250)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0025 (backpack weight limit), RFC-0026 (gold)

## Context

Two players cannot hand each other anything safely: one drops an item on the ground and hopes the other picks it up first. Basic UO has the secure trade window for that, and parties for playing together (front 14 of `docs/design/basic-uo-parity.md`). This RFC covers both.

The rules follow ModernUO's `SecureTrade`, `SecureTradeContainer`, `PlayerMobile.CheckTrade` and `Party`, and the windows follow ClassicUO's `TradingGump` and `PartyGump`.

## Decision

### 1. The trade window

**Opening.** A player opens a trade by dropping an item (`0x08`) on another player who is online, alive, on the same facet within 2 tiles, and in no other trade. A player already trading with someone else is refused ("You are already trading with someone else."), and so is a drop on a player in another trade ("That person is already involved in a trade."). The item goes back where it was lifted from.

**Offering.** The dropped item becomes an offer, as does any item the player drops in its own box of the window, on an item lying there, or on its partner again. What its owner drops in an offered container goes into the container instead (provisional, 2026-12-22: it is open on the owner's screen since RFC-0043). An offer goes into the player's own backpack in the world (`DropItem`, so the backpack weight limit of RFC-0025 §2 holds) and lies in the box at the spot it was dropped (the box is 110 by 80 pixels). Who offers what is the shard's, not the world's: nothing saves or logs it, as an open bank box is the session's. While it is offered, an item is hidden from its owner's backpack gump, cannot be used, and only its owner can lift it, which withdraws it. What lies in an offered container, at any depth, is offered with it: none of it can be double-clicked or presented as evidence, and only the owner can lift something out. A use already under way (a bandage cursor, crafting) may still use it up. A drop in the partner's box is refused.

> Amended by [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §2: a double click by either player on an offered container, or on one inside it, shows both what it holds. Nothing else in an offer can be used.

**Accepting.** Each player ticks its accept box (`0x6F` action 2). Anything offered, withdrawn, or changed (a stack whose amount moved, an item that left the backpack, anything that went into an offered container, came out of it or changed there) clears both boxes, so a player only ever accepts what the window shows. When both are ticked, the exchange is checked again: each backpack must still hold what it receives without passing 550 stones, counting what leaves it; if one would not, its player reads "That container cannot hold more weight.", the other "Their backpack cannot hold more weight.", and both boxes clear.

**The exchange.** The completed trade is one logged command, `GameCommand::Trade { first, second }` (op code 250): each side names its player, its backpack and the items it gives, and every item given goes into the other side's backpack at the spot it had, all or nothing. The world refuses it if a player is dead, a backpack is not worn by its side's player, or an item is not carried by its giver or is given twice. A replay moves the same items and never asks who offered what.

**Cancelling.** The trade is cancelled when a player closes its window (`0x6F` action 1), logs out or dies, or when the two are no longer on one facet within 2 tiles (checked every tick, as ModernUO's `ValidateAllTrades`). Nothing moves: the offers are already in their owners' backpacks and show there again.

> Amended by [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3: a player who is knocked out leaves the trade as one who dies does, and nobody opens a trade with it.

Gold from the bank (`0x6F` action 3, the ledger of newer clients) is read and ignored for now; gold coins are offered like any item.

### 2. On the wire

The two boxes are containers only the clients know, with serials from `0x7E00_0000` up (two per trade), below the vendors' display serials.

- To open: to each player, `0x25` of the partner's box on the partner and of its own box on itself (graphic `0x1E5E`), then `0x6F` action 0 (47 bytes: the partner, the player's own box, the partner's box, a flag and the partner's name in 30 Latin-1 bytes). ClassicUO draws nothing unless it already knows both boxes.
- An offer: `0x25` of the item in its owner's box, to both players. A withdrawn offer: `0x1D` to the partner (the owner's client lifted it).
- The accept boxes: `0x6F` action 2 (17 bytes), to each player for its own box, with its own state first and its partner's second.
- To close: `0x6F` action 1 to each player for its own box, and `0x1D` of both boxes, which takes what lay in them off the client; an offer that stays shows in its owner's open backpack again (`0x25`).

From the client, `0x6F` names the player's own box: action 1 cancels, action 2 carries the new state of its accept box as a `u32`, action 3 the gold and platinum offered from the bank.

### 3. Parties

> Amended by [RFC-0063](0063-ten-floor-labyrinth-cracks-and-hidden-pieces.md) §3 and §4, accepted 2026-12-30, not built yet: loot dice, the auction and debt of an essence, and how a party enters a crack.

A party is the shard's, as an open trade is: nothing saves or logs it, so it changes nothing in the world and a restart forgets it. Its first member is its leader, the others follow in the order they joined; it holds at most 6 players, counting those invited (the owner's number, 2026-12-24; ModernUO's is 10).

**Inviting.** The add button of the party gump asks the shard for a target cursor ("Who would you like to add to your party?"). Only a leader, or a player in no party, may ask; a full party is refused. The player picked must be another living player online, in no party and with no invitation pending; otherwise the leader reads why, in ModernUO's words. The invited player gets the invitation ("{leader} : You are invited to join the party. Type /accept to join or /decline to decline the offer."), the leader "You have invited them to join the party." A player has at most one invitation; it is declined after 30 seconds.

**Joining.** Accepting makes a party of the leader and the new member if the leader had none. The members read "{name} has joined the party.", the newcomer "You have been added to the party.", and every member gets the new list. A declined or expired invitation tells the leader "{name} : Does not wish to join the party.".

**Talking.** A message to the whole party (`/` in the client) goes to every member; a private one (`/name` or the gump) to its sender and the member it names. Text is trimmed and cut to 128 characters; a player in no party, or naming someone outside its party, reads "You are not in a party.".

**Leaving.** A player leaves with the gump, or the leader removes it; logging out leaves too. The one who leaves reads "You have been removed from the party.", the rest "A player has been removed from your party." and the new list. A party whose leader leaves disbands ("Your party has disbanded."), and so does one left with a single member ("The last person has left the party..."); the leader's pending invitations go with it.

**Shared health bars.** Members see each other's real hits, wherever they are, where anyone else sees hits out of 25 (RFC-0016): every `0xA1` of a member's hits also goes to the rest of its party, exact, and a status bar (`0x11`) of a member asked for by another is exact. On joining, the newcomer and each member get each other's bar.

> Amended by [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3: stamina (`0xA3`) and mana (`0xA2`) go to the party as hits do, and the loot switch below is kept for each player, from party to party, until it leaves the game. It starts off. While it is on, the law weighs no crime when the party loots that member's corpse.

Loot rights (client sub-command 6) are read and ignored: who may loot a person's corpse without committing a crime is the law's to say ([RFC-0027](0027-notoriety-and-guards.md) §3), not the party's.

On the wire, all of it is `0xBF` sub-command `0x06`. From the client: 1 add, 2 remove (a serial; zero or its own to leave), 3 private message (a member and text), 4 public message (text), 6 loot rights, 8 accept and 9 decline (the leader), text in big-endian UTF-16 ending in a zero. From the shard: 1 the member list (count and serials), 2 a removal (the one removed, then the count and serials of who remains, none on a disband), 3 a private and 4 a public message (the sender and the text), 7 an invitation (the leader).

## Invariants

1. Nothing changes hands unless both players accepted what both windows show, and then all of it does, in one logged `Trade` (`two_players_swap_gold_through_a_secure_trade`, `a_trade_swaps_what_each_side_gives_all_or_nothing`).
2. Only its owner lifts an offer, and an offer is never in two places on a client: in the window, not the backpack gump (`two_players_swap_gold_through_a_secure_trade`).
3. A cancelled trade moves nothing in the world.
4. The `Trade` payload keeps its pinned JSON shape (`command_payloads_keep_their_pinned_json_shape`), and `0x6F` encodes and decodes both ways (`secure_trade_0x6f_both_ways`).
5. A party never changes the world, and only a party member sees another player's real hits (`two_players_form_a_party_talk_and_disband`, `a_party_counts_its_invitations_and_knows_who_is_together`).
6. `0xBF` sub `0x06` encodes and decodes both ways (`party_0xbf_0x06_both_ways`).

## Alternatives rejected

- **Trade boxes as world items, as ModernUO's `SecureTradeContainer`.** Every offer and withdrawal would be logged as moves into and out of an item that exists only for the trade, and a crash mid-trade would leave items in a box nobody wears. Keeping offers in the backpack makes a cancel free and a crash harmless.
- **Logging each offer.** The op-log records world changes; an offer changes nothing until both accept.

## Follow-ups

- ~~Party loot rights, once corpses belong to someone.~~ Done in [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3.
- ~~Shared mana and stamina of party members (`0xA2`, `0xA3`).~~ Done in [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3.
- The party's map positions, for clients that draw them.
- The `/accept` and `/decline` typed as speech, for clients that send them as text.
- Gold and platinum from the bank in the window (`0x6F` actions 3 and 4).
- Letting the partner open an offered container to look inside.
