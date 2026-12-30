//! Secure trade between two players (RFC-0030 §1–§2): the window both players drop items in,
//! tick to accept, and close to cancel.
//!
//! What a player offers stays in its own backpack in the world; the offer itself, the window
//! and the two accept boxes are the shard's, kept here and never saved or logged, as an open
//! bank box is the session's. Only the exchange both players accepted changes the world, as one
//! [`EconomyCmd::Trade`] that moves every offered item into the other player's backpack. An
//! offered item is hidden from its owner's backpack gump while the window shows it, and the two
//! trade boxes reach the clients as containers with serials from [`FIRST_SERIAL`] up, a range
//! the world's own item serials only reach after hundreds of millions of items.
//!
//! What lies in an offered container, however deep, is offered with it. None of it can be used
//! by a double click (ModernUO `Mobile.Use`, which asks `Item.InSecureTrade`) or presented as
//! evidence (`Target.Invoke`). A double click on a container there only opens it, for both
//! players (`Container.OnDoubleClickSecureTrade`, RFC-0043 §2): the partner looks, and takes
//! and puts nothing. Whatever goes in, comes out, or changes its look, place or amount
//! there clears both accept boxes, as ModernUO's `SecureTradeContainer.OnSubItemAdded` and
//! `OnSubItemRemoved` do with `ClearChecks`. That is read off the world ([`offered`]) each tick
//! and before an exchange, so a way to use an item up need not know of trades: one already under
//! way, such as a bandage cursor or crafting, may still do it, and clears the boxes.
//!
//! One departure from ModernUO: there nobody lifts anything out of a trade
//! (`SecureTradeContainer.CheckLift`). Here its owner may lift an offer, or something inside it
//! (RFC-0030 §1).

use std::collections::BTreeMap;

use tracing::debug;
use uo_ecsr::{ContainedItemSnapshot, DropTarget, EconomyCmd, EcsrWorld, GameCommand, TradeSide};
use uo_net::SessionId;
use uo_protocol::{ContainedItem, LiftRejectReason, ServerPacket, TradeAction};
use uo_types::Serial;

use crate::{
    containers::{self, ContainerGump},
    drag_drop::CONTAINER_TOO_HEAVY,
    interactions::{UseTarget, UseTargetHandler},
    state::ShardState,
    weight,
};

/// The serial of trade `0`'s first box; trade `i` has `FIRST_SERIAL + 2i` and the next one.
pub(crate) const FIRST_SERIAL: u32 = 0x7E00_0000;
/// How many trade boxes the range holds before the ids wrap around.
const BOXES: u32 = 0x0100_0000;
/// Graphic of a trade box, sent on its player (ModernUO `SecureTradeContainer`).
const BOX_GRAPHIC: u16 = 0x1E5E;
/// Width of the area of the window where a player's offers lie (ClassicUO `TradingGump`).
const BOX_WIDTH: u16 = 110;
/// Height of that area.
const BOX_HEIGHT: u16 = 80;
/// Tiles two players may stand apart to trade; farther, the trade is cancelled (ModernUO
/// `NetState.ValidateAllTrades`).
const RANGE: u16 = 2;

const ALREADY_TRADING: &str = "Você já está em uma troca com outra pessoa.";
const PARTNER_DOWN: &str = "Essa pessoa está desmaiada.";
const PARTNER_TRADING: &str = "Essa pessoa já está em outra troca.";
const TRADING_ITEM: &str = "Não dá para usar isso enquanto estiver na troca.";
const PARTNER_TOO_HEAVY: &str = "A mochila da outra pessoa não aguenta mais peso.";

/// One item a player offers, and where it lies in its box.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Offer {
    /// Spot in the box, in window pixels.
    at: (u16, u16),
    /// The item and what lies in it when the trade was last looked at ([`offered`]); anything
    /// else there now withdraws nothing but clears the accept boxes.
    seen: Vec<ContainedItemSnapshot>,
}

/// What is offered with `item`: the item itself first, then everything inside it at any depth.
fn offered(world: &EcsrWorld, item: Serial) -> Vec<ContainedItemSnapshot> {
    let mut found = Vec::new();
    let mut next = vec![item];
    while let Some(item) = next.pop() {
        found.extend(world.contained_item(item));
        next.extend(world.items_in_container(item).unwrap_or_default());
    }
    found
}

/// One player of a trade.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Side {
    mobile: Serial,
    offers: BTreeMap<Serial, Offer>,
    accepted: bool,
}

impl Side {
    const fn new(mobile: Serial) -> Self {
        Self {
            mobile,
            offers: BTreeMap::new(),
            accepted: false,
        }
    }
}

/// An open trade window: the player who opened it first, its partner second.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Trade {
    sides: [Side; 2],
}

/// The trades open on the shard. Not world state: never saved or logged.
#[derive(Debug, Default)]
pub(crate) struct Trades {
    open: BTreeMap<u32, Trade>,
    next: u32,
}

impl Trades {
    /// The box of `side` (0 or 1) of trade `id`.
    fn container(id: u32, side: usize) -> Serial {
        Serial::new(FIRST_SERIAL + id * 2 + u32::from(side == 1))
    }

    /// The trade and side whose box is `container`.
    fn by_container(&self, container: Serial) -> Option<(u32, usize)> {
        let raw = container.raw().checked_sub(FIRST_SERIAL)?;
        let id = raw / 2;
        self.open
            .contains_key(&id)
            .then_some((id, usize::from(raw % 2 == 1)))
    }

    /// The trade `mobile` is in, and its side.
    fn of(&self, mobile: Serial) -> Option<(u32, usize)> {
        self.open.iter().find_map(|(&id, trade)| {
            trade
                .sides
                .iter()
                .position(|side| side.mobile == mobile)
                .map(|side| (id, side))
        })
    }

    /// The player offering `item`, if it lies in a trade window itself (not in a container that
    /// does, see [`ShardState::in_trade`]).
    pub(crate) fn offered_by(&self, item: Serial) -> Option<Serial> {
        self.open
            .values()
            .flat_map(|trade| &trade.sides)
            .find(|side| side.offers.contains_key(&item))
            .map(|side| side.mobile)
    }

    /// Whether `item` lies in the window of the trade `mobile` is in, whoever offers it.
    pub(crate) fn shows(&self, mobile: Serial, item: Serial) -> bool {
        let trade = self.of(mobile).and_then(|(id, _)| self.open.get(&id));
        trade.is_some_and(|trade| trade.sides.iter().any(|s| s.offers.contains_key(&item)))
    }

    fn open(&mut self, first: Serial, second: Serial) -> u32 {
        let mut id = self.next;
        while self.open.contains_key(&id) {
            id = (id + 1) % BOXES;
        }
        self.next = (id + 1) % BOXES;
        self.open.insert(
            id,
            Trade {
                sides: [Side::new(first), Side::new(second)],
            },
        );
        id
    }
}

/// Something offered in a trade: looked into, never used.
pub(crate) struct LookIntoOffer;

impl UseTargetHandler for LookIntoOffer {
    async fn use_target(shard: &mut ShardState, it: UseTarget) -> bool {
        shard.open_offered(it.session, it.target).await
    }
}

impl ShardState {
    /// Sessions of trade `id`'s two players, in side order.
    fn trade_sessions(&self, id: u32) -> Vec<SessionId> {
        self.trades.open.get(&id).map_or_else(Vec::new, |trade| {
            trade
                .sides
                .iter()
                .filter_map(|side| self.serial_to_session.get(&side.mobile).copied())
                .collect()
        })
    }

    /// A `0x08` drop that belongs to a trade: on a player (opening a trade with it, or offering
    /// in the one open with it), in a trade box, or on an item lying in one. A drop of its owner
    /// in an offered container is none: the item goes into the container. Returns whether the
    /// drop was a trade's, handled here whether it was taken or refused.
    pub(crate) async fn drop_into_trade(
        &mut self,
        session: SessionId,
        mobile: Serial,
        item: Serial,
        target: Serial,
        spot: (u16, u16),
    ) -> bool {
        let (id, side) = if let Some(at) = self.trades.by_container(target) {
            at
        } else if let Some(owner) = self.trades.offered_by(target) {
            if owner == mobile && self.reachable_container(mobile, target).is_some() {
                return false;
            }
            match self.trades.of(owner) {
                Some(at) => at,
                None => return false,
            }
        } else if target != mobile && self.serial_to_session.contains_key(&target) {
            match self.trades.of(mobile) {
                Some((id, side)) if self.trades.open[&id].sides[1 - side].mobile == target => {
                    (id, side)
                }
                Some(_) => {
                    self.return_held_item(session, mobile, LiftRejectReason::CannotLift)
                        .await;
                    self.system_message(session, ALREADY_TRADING).await;
                    return true;
                }
                None => match self.start_trade(session, mobile, target).await {
                    Some(id) => (id, 0),
                    None => {
                        self.return_held_item(session, mobile, LiftRejectReason::CannotLift)
                            .await;
                        return true;
                    }
                },
            }
        } else {
            return false;
        };
        if self.trades.open[&id].sides[side].mobile != mobile {
            debug!(?session, %item, %target, "0x08 drop in the partner's trade box refused");
            self.return_held_item(session, mobile, LiftRejectReason::NotYours)
                .await;
            return true;
        }
        self.offer(session, mobile, item, (id, side), spot).await;
        true
    }

    /// Opens a trade between `mobile` and `partner` if both may trade: on their feet, on one facet
    /// within [`RANGE`] tiles, and neither trading already. Sends both their windows.
    async fn start_trade(
        &mut self,
        session: SessionId,
        mobile: Serial,
        partner: Serial,
    ) -> Option<u32> {
        let (Ok(me), Ok(them)) = (
            self.world.mobile_snapshot(mobile),
            self.world.mobile_snapshot(partner),
        ) else {
            return None;
        };
        if self.world.downed(partner).is_some() {
            self.system_message(session, PARTNER_DOWN).await;
            return None;
        }
        if self.world.dead(mobile).is_some()
            || self.world.dead(partner).is_some()
            || me.facet != them.facet
            || me.pos.chebyshev_distance(them.pos) > RANGE
        {
            return None;
        }
        if self.trades.of(partner).is_some() {
            self.system_message(session, PARTNER_TRADING).await;
            return None;
        }
        let id = self.trades.open(mobile, partner);
        for (side, who, other) in [(0, &me, &them), (1, &them, &me)] {
            let Some(&to) = self.serial_to_session.get(&who.serial) else {
                continue;
            };
            let mine = Trades::container(id, side);
            let theirs = Trades::container(id, 1 - side);
            for (container, owner) in [(theirs, other.serial), (mine, who.serial)] {
                let item = ContainedItem {
                    serial: container,
                    graphic: BOX_GRAPHIC,
                    amount: 1,
                    x: 0,
                    y: 0,
                    grid_index: 0,
                    container: owner,
                    hue: 0,
                };
                self.send_packet(to, ServerPacket::ContainerItem { item, grid: true })
                    .await;
            }
            self.send_packet(
                to,
                ServerPacket::TradeOpen {
                    partner: other.serial,
                    mine,
                    theirs,
                    name: other.name.clone(),
                },
            )
            .await;
        }
        debug!(%mobile, %partner, id, "secure trade opened");
        Some(id)
    }

    /// Puts the held `item` in `mobile`'s backpack as an offer in its box of the trade `at`,
    /// shows it in both windows and clears both accept boxes.
    async fn offer(
        &mut self,
        session: SessionId,
        mobile: Serial,
        item: Serial,
        (id, side): (u32, usize),
        (x, y): (u16, u16),
    ) {
        let Some((pack, _)) = self.backpack_of(mobile) else {
            self.return_held_item(session, mobile, LiftRejectReason::CannotLift)
                .await;
            return;
        };
        let target = DropTarget::Container {
            container: pack,
            pos: None,
        };
        if self.overfills_backpack(mobile, item, &target) {
            self.return_held_item(session, mobile, LiftRejectReason::CannotLift)
                .await;
            self.system_message(session, CONTAINER_TOO_HEAVY).await;
            return;
        }
        let carried_before = weight::carried(&self.world, mobile);
        if self
            .apply_command(GameCommand::DropItem {
                mobile,
                item,
                target,
            })
            .is_err()
        {
            self.return_held_item(session, mobile, LiftRejectReason::CannotLift)
                .await;
            return;
        }
        let seen = offered(&self.world, item);
        if let Some(trade) = self.trades.open.get_mut(&id) {
            trade.sides[side].offers.insert(
                item,
                Offer {
                    at: (x.min(BOX_WIDTH), y.min(BOX_HEIGHT)),
                    seen,
                },
            );
        }
        self.show_offer(id, side, item).await;
        self.clear_accepts(id).await;
        if weight::carried(&self.world, mobile) != carried_before {
            self.send_status(session, mobile, mobile).await;
        }
        self.send_packet(session, ServerPacket::DropAck).await;
    }

    /// `0x25` of an offered item in its box, to both players.
    async fn show_offer(&self, id: u32, side: usize, item: Serial) {
        let Some(at) = self
            .trades
            .open
            .get(&id)
            .and_then(|trade| trade.sides[side].offers.get(&item))
            .map(|offer| offer.at)
        else {
            return;
        };
        let Ok(stack) = self.world.item_stack(item) else {
            return;
        };
        let hue = self.world.contained_item(item).map_or(0, |held| held.hue);
        let entry = ContainedItem {
            serial: item,
            graphic: stack.graphic,
            amount: stack.amount.max(1),
            x: at.0,
            y: at.1,
            grid_index: 0,
            container: Trades::container(id, side),
            hue,
        };
        for to in self.trade_sessions(id) {
            self.send_packet(
                to,
                ServerPacket::ContainerItem {
                    item: entry,
                    grid: true,
                },
            )
            .await;
        }
    }

    /// Clears both accept boxes of trade `id` (anything offered or withdrawn does) and tells
    /// both players.
    async fn clear_accepts(&mut self, id: u32) {
        if let Some(trade) = self.trades.open.get_mut(&id) {
            for side in &mut trade.sides {
                side.accepted = false;
            }
        }
        self.send_accepts(id).await;
    }

    /// `0x6F` update of trade `id`'s accept boxes, to each player from its own side.
    async fn send_accepts(&self, id: u32) {
        let Some(trade) = self.trades.open.get(&id) else {
            return;
        };
        for side in 0..2 {
            let Some(&to) = self.serial_to_session.get(&trade.sides[side].mobile) else {
                continue;
            };
            self.send_packet(
                to,
                ServerPacket::TradeChecks {
                    container: Trades::container(id, side),
                    mine: trade.sides[side].accepted,
                    theirs: trade.sides[1 - side].accepted,
                },
            )
            .await;
        }
    }

    /// A `0x07` lift of an item `mobile` offers: the offer is withdrawn (it leaves the partner's
    /// window and the accept boxes clear) and the lift goes on from the backpack. Returns
    /// whether the lift may go on; an item another player offers is never lifted.
    pub(crate) async fn lift_from_trade(&mut self, mobile: Serial, item: Serial) -> bool {
        let Some(owner) = self.trades.offered_by(item) else {
            return true;
        };
        if owner != mobile {
            return false;
        }
        self.withdraw(mobile, item).await;
        true
    }

    /// Takes `item` out of `mobile`'s offers: gone from the partner's window, accept boxes
    /// cleared.
    async fn withdraw(&mut self, mobile: Serial, item: Serial) {
        let Some((id, side)) = self.trades.of(mobile) else {
            return;
        };
        if let Some(trade) = self.trades.open.get_mut(&id) {
            trade.sides[side].offers.remove(&item);
        }
        let partner = self.trades.open[&id].sides[1 - side].mobile;
        if let Some(&to) = self.serial_to_session.get(&partner) {
            self.send_packet(to, ServerPacket::RemoveEntity { serial: item })
                .await;
            self.shut_offer(to, item);
        }
        self.clear_accepts(id).await;
    }

    /// The trade `item` is offered in, itself or inside a container that is (ModernUO
    /// `Item.InSecureTrade`).
    pub(crate) fn in_trade(&self, item: Serial) -> Option<u32> {
        let container_of = |&item: &Serial| {
            let held = self.world.contained_item(item);
            held.ok().map(|held| held.container)
        };
        let owner = std::iter::successors(Some(item), container_of)
            .find_map(|item| self.trades.offered_by(item))?;
        self.trades.of(owner).map(|(id, _)| id)
    }

    /// The gump of `container` if `mobile` may look inside: one in its reach, or one either
    /// player offers in the trade `mobile` is in (RFC-0043 §2).
    pub(crate) fn viewable_container(
        &self,
        mobile: Serial,
        container: Serial,
    ) -> Option<ContainerGump> {
        self.reachable_container(mobile, container).or_else(|| {
            let (trade, _) = self.trades.of(mobile)?;
            if self.in_trade(container) != Some(trade) {
                return None;
            }
            containers::gump_of(self.world.contained_item(container).ok()?.graphic)
        })
    }

    /// `0x06` on something offered in a trade: a container opens for both players of the trade
    /// (ModernUO `Container.OnDoubleClickSecureTrade`), and nothing else there is used. Returns
    /// whether it is offered, handled here either way.
    pub(crate) async fn open_offered(&mut self, session: SessionId, item: Serial) -> bool {
        let Some(id) = self.in_trade(item) else {
            return false;
        };
        let players = self.trade_sessions(id);
        let own = self.session_to_serial.get(&session);
        let opens = players.contains(&session)
            && own.is_some_and(|&own| self.viewable_container(own, item).is_some());
        if !opens {
            self.system_message(session, TRADING_ITEM).await;
            return true;
        }
        for player in players {
            self.open_container(player, item).await;
        }
        true
    }

    /// `item` left the trade window of `session`'s player, whose client shut it and everything
    /// in it: none of it is open there any more.
    fn shut_offer(&mut self, session: SessionId, item: Serial) {
        let gone: Vec<Serial> = std::iter::once(item)
            .chain(offered(&self.world, item).iter().map(|held| held.serial))
            .collect();
        if let Some(state) = self.sessions.get_mut(&session) {
            state.open_containers.retain(|open| !gone.contains(open));
        }
    }

    /// Whether `item` may be used (presented as evidence) by `session`'s player: not while it is
    /// offered in a trade, or lies in a container that is. A refused use is told why.
    pub(crate) async fn usable_outside_trade(&mut self, session: SessionId, item: Serial) -> bool {
        if self.in_trade(item).is_none() {
            return true;
        }
        self.system_message(session, TRADING_ITEM).await;
        false
    }

    /// `0x6F` from a client: cancel, accept, or gold from the bank (not handled yet).
    pub(crate) async fn handle_trade_action(
        &mut self,
        session: SessionId,
        container: Serial,
        action: TradeAction,
    ) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        let Some((id, side)) = self.trades.by_container(container) else {
            debug!(?session, %container, "0x6F for no open trade ignored");
            return;
        };
        if self.trades.open[&id].sides[side].mobile != mobile {
            debug!(?session, %container, "0x6F for another player's trade box ignored");
            return;
        }
        match action {
            TradeAction::Cancel => self.cancel_trade(id).await,
            TradeAction::Accept(accepted) => {
                if let Some(trade) = self.trades.open.get_mut(&id) {
                    trade.sides[side].accepted = accepted;
                }
                let both = self.trades.open[&id].sides.iter().all(|s| s.accepted);
                if both {
                    self.complete_trade(id).await;
                } else {
                    self.send_accepts(id).await;
                }
            }
            TradeAction::Gold { gold, platinum } => {
                debug!(?session, gold, platinum, "0x6F gold from the bank ignored");
            }
        }
    }

    /// Both players accepted trade `id`: each gets the other's offers in its backpack if they
    /// fit, as one [`EconomyCmd::Trade`]. A backpack that would weigh too much keeps the trade
    /// open with its accept boxes cleared.
    async fn complete_trade(&mut self, id: u32) {
        self.check_trade(id).await;
        let Some(trade) = self.trades.open.get(&id).cloned() else {
            return;
        };
        if !trade.sides.iter().all(|side| side.accepted) {
            return;
        }
        let side_of = |side: &Side| {
            self.backpack_of(side.mobile).map(|(pack, _)| TradeSide {
                mobile: side.mobile,
                pack,
                gives: side.offers.keys().copied().collect(),
            })
        };
        let (Some(first), Some(second)) = (side_of(&trade.sides[0]), side_of(&trade.sides[1]))
        else {
            self.cancel_trade(id).await;
            return;
        };
        let sides = [first, second];
        let load = |world, items: &[Serial]| -> u32 {
            items.iter().map(|&item| weight::load(world, item)).sum()
        };
        for taker in 0..2 {
            let giver = 1 - taker;
            let after = weight::contents_weight(&self.world, sides[taker].pack)
                - load(&self.world, &sides[taker].gives)
                + load(&self.world, &sides[giver].gives);
            if after > weight::BACKPACK_MAX_WEIGHT {
                if let Some(&to) = self.serial_to_session.get(&sides[taker].mobile) {
                    self.system_message(to, CONTAINER_TOO_HEAVY).await;
                }
                if let Some(&to) = self.serial_to_session.get(&sides[giver].mobile) {
                    self.system_message(to, PARTNER_TOO_HEAVY).await;
                }
                self.clear_accepts(id).await;
                return;
            }
        }
        let [first, second] = sides;
        let done = self
            .apply_command(GameCommand::Economy(EconomyCmd::Trade {
                first: first.clone(),
                second: second.clone(),
            }))
            .is_ok();
        if !done {
            self.cancel_trade(id).await;
            return;
        }
        self.close_trade(id).await;
        for (giver, taker) in [(&first, &second), (&second, &first)] {
            for &item in &giver.gives {
                self.show_in_container(taker.pack, item).await;
            }
        }
        for side in [&first, &second] {
            if let Some(&to) = self.serial_to_session.get(&side.mobile) {
                self.send_status(to, side.mobile, side.mobile).await;
            }
        }
        debug!(id, first = %first.mobile, second = %second.mobile, "secure trade completed");
    }

    /// Cancels the trade `mobile` is in, if any (it logged out).
    pub(crate) async fn cancel_trade_of(&mut self, mobile: Serial) {
        if let Some((id, _)) = self.trades.of(mobile) {
            self.cancel_trade(id).await;
        }
    }

    /// Closes trade `id` with nothing exchanged: each offer shows in its owner's backpack again.
    async fn cancel_trade(&mut self, id: u32) {
        let Some(trade) = self.close_trade(id).await else {
            return;
        };
        for side in &trade.sides {
            let Some((pack, _)) = self.backpack_of(side.mobile) else {
                continue;
            };
            for &item in side.offers.keys() {
                if self
                    .world
                    .contained_item(item)
                    .is_ok_and(|held| held.container == pack)
                {
                    self.show_in_container(pack, item).await;
                }
            }
        }
        debug!(id, "secure trade cancelled");
    }

    /// Forgets trade `id` and closes both windows: `0x6F` close and `0x1D` of both boxes, which
    /// takes what lay in them off the clients and shuts the containers opened there.
    async fn close_trade(&mut self, id: u32) -> Option<Trade> {
        let sessions = self.trade_sessions(id);
        let trade = self.trades.open.remove(&id)?;
        for (side, owner) in trade.sides.iter().enumerate() {
            let Some(&to) = self.serial_to_session.get(&owner.mobile) else {
                continue;
            };
            self.send_packet(
                to,
                ServerPacket::TradeClose {
                    container: Trades::container(id, side),
                },
            )
            .await;
        }
        for to in sessions {
            for side in 0..2 {
                self.send_packet(
                    to,
                    ServerPacket::RemoveEntity {
                        serial: Trades::container(id, side),
                    },
                )
                .await;
            }
            for &item in trade.sides.iter().flat_map(|side| side.offers.keys()) {
                self.shut_offer(to, item);
            }
        }
        Some(trade)
    }

    /// Every open trade still holds (ModernUO `ValidateAllTrades`): both players online,
    /// on their feet, on one facet within [`RANGE`] tiles, or it is cancelled. An offer that left
    /// its owner's backpack is withdrawn, and one that changed is shown again; either clears the
    /// accept boxes, as a change of what lies in an offer does.
    pub(crate) async fn run_trades(&mut self) {
        let ids: Vec<u32> = self.trades.open.keys().copied().collect();
        for id in ids {
            self.check_trade(id).await;
        }
    }

    async fn check_trade(&mut self, id: u32) {
        let Some(trade) = self.trades.open.get(&id).cloned() else {
            return;
        };
        let players: Vec<_> = trade
            .sides
            .iter()
            .filter(|side| self.serial_to_session.contains_key(&side.mobile))
            .filter(|side| self.world.dead(side.mobile).is_none())
            .filter(|side| self.world.downed(side.mobile).is_none())
            .filter_map(|side| self.world.mobile_snapshot(side.mobile).ok())
            .collect();
        let together = matches!(
            players.as_slice(),
            [a, b] if a.facet == b.facet && a.pos.chebyshev_distance(b.pos) <= RANGE
        );
        if !together {
            self.cancel_trade(id).await;
            return;
        }
        let mut changed = false;
        // What lay in an offer at the last look.
        let mut before: Vec<Serial> = Vec::new();
        for (side, owner) in trade.sides.iter().enumerate() {
            let pack = self.backpack_of(owner.mobile).map(|(pack, _)| pack);
            for (&item, offer) in &owner.offers {
                let in_pack = self
                    .world
                    .contained_item(item)
                    .is_ok_and(|held| Some(held.container) == pack);
                if !in_pack {
                    before.extend(offer.seen.iter().map(|held| held.serial));
                    if let Some(trade) = self.trades.open.get_mut(&id) {
                        trade.sides[side].offers.remove(&item);
                    }
                    let partner = trade.sides[1 - side].mobile;
                    if let Some(&to) = self.serial_to_session.get(&partner) {
                        self.send_packet(to, ServerPacket::RemoveEntity { serial: item })
                            .await;
                        self.shut_offer(to, item);
                        // Dropped or thrown since the last tick, it was shown on the ground
                        // before this took it away again.
                        if self.items_in_view(&players[1 - side]).contains(&item) {
                            self.send_world_item(to, item).await;
                        }
                    }
                    changed = true;
                    continue;
                }
                let seen = offered(&self.world, item);
                if seen != offer.seen {
                    before.extend(offer.seen.iter().map(|held| held.serial));
                    let itself = seen.first() != offer.seen.first();
                    if let Some(trade) = self.trades.open.get_mut(&id)
                        && let Some(kept) = trade.sides[side].offers.get_mut(&item)
                    {
                        kept.seen = seen;
                    }
                    if itself {
                        self.show_offer(id, side, item).await;
                    }
                    changed = true;
                }
            }
        }
        if changed {
            self.shut_unseen(id, &before);
            self.clear_accepts(id).await;
        }
    }

    /// Something left an offer of trade `id`: of the containers that lay in one, `before`, those
    /// a player may no longer look into are open to it no more. Any other container it has
    /// open is none of the trade's business.
    fn shut_unseen(&mut self, id: u32, before: &[Serial]) {
        for to in self.trade_sessions(id) {
            let (Some(&own), Some(state)) =
                (self.session_to_serial.get(&to), self.sessions.get(&to))
            else {
                continue;
            };
            let kept = state
                .open_containers
                .iter()
                .copied()
                .filter(|open| {
                    !before.contains(open) || self.viewable_container(own, *open).is_some()
                })
                .collect();
            if let Some(state) = self.sessions.get_mut(&to) {
                state.open_containers = kept;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trade_boxes_pair_up_and_find_their_trade() {
        let mut trades = Trades::default();
        let (ann, bob, cid) = (Serial::new(1), Serial::new(2), Serial::new(3));
        let first = trades.open(ann, bob);
        let second = trades.open(cid, Serial::new(4));
        assert_eq!(Trades::container(first, 0), Serial::new(FIRST_SERIAL));
        assert_eq!(Trades::container(second, 1), Serial::new(FIRST_SERIAL + 3));
        assert_eq!(
            trades.by_container(Serial::new(FIRST_SERIAL + 1)),
            Some((first, 1))
        );
        assert_eq!(trades.by_container(Serial::new(FIRST_SERIAL + 8)), None);
        assert_eq!(trades.of(bob), Some((first, 1)));
        assert_eq!(trades.of(Serial::new(9)), None);
        trades.open.remove(&first);
        let third = trades.open(ann, cid);
        assert_ne!(
            third, second,
            "an open trade's boxes are never handed out twice"
        );
    }
}
