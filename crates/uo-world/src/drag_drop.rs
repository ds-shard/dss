//! Dragging and dropping (RFC-0021): lifting items, dropping them on the ground, in
//! containers or on stacks, and wearing them.

use tracing::debug;
use uo_data::TileFlags;
use uo_ecsr::{ClaimControl, DragCmd, DropTarget, GameCommand, ItemRoot, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::{LiftRejectReason, PacketReader, ServerPacket};
use uo_types::{Layer, Point3D, Serial};

use crate::chemistry::Place;
use crate::state::ShardState;
use crate::{DEFAULT_AOI_RANGE, ITEM_REACH, weapons, weight};

/// What a player reads when a drop would put more in a backpack than it holds (cliloc 1080016).
pub(crate) const CONTAINER_TOO_HEAVY: &str = "That container cannot hold more weight.";

/// What a player reads when what it would take off, to wear something else, does not come off.
const STAYS_ON: &str = "Você não consegue tirar o que está usando no lugar.";

/// And when it has nowhere to put that.
const NO_PACK: &str = "Você não tem mochila para guardar o que está usando no lugar.";

/// And when its backpack would not bear that.
const PACK_TOO_HEAVY: &str = "Sua mochila não aguenta o peso do que você está usando no lugar.";

impl ShardState {
    /// `0x07`: lifts an item within reach (see [`Self::reach`]) onto the player's cursor, or
    /// refuses it with `0x27`. Who saw it on the ground or worn is sent `0x1D`.
    pub(crate) async fn handle_lift_request(&mut self, session: SessionId, raw: &[u8]) {
        let mut r = PacketReader::new(raw);
        let Ok(0x07) = r.read_u8() else {
            return;
        };
        let Ok(item) = r.read_serial() else {
            return;
        };
        let Ok(amount) = r.read_u16_be() else {
            return;
        };
        self.lift(session, item, amount).await;
    }

    /// Lifts `amount` of `item` onto the cursor of `session`'s player, or refuses it.
    pub(crate) async fn lift(&mut self, session: SessionId, item: Serial, amount: u16) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        let Ok(actor) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        if self.world.held_item(mobile).is_some() {
            self.refuse_lift(session, item, LiftRejectReason::AlreadyHolding)
                .await;
            return;
        }
        let from = match self.reach(&actor, item) {
            Ok(from) => from,
            Err(reason) => {
                debug!(?session, %item, ?reason, "0x07 lift refused");
                self.refuse_lift(session, item, reason).await;
                return;
            }
        };
        if !self.lift_from_trade(mobile, item).await {
            self.refuse_lift(session, item, LiftRejectReason::NotYours)
                .await;
            return;
        }
        let prior_container = self.world.contained_item(item).ok();
        let carried_before = weight::carried(&self.world, mobile);
        let worn_by_corpse = prior_container.as_ref().is_some_and(|contained| {
            self.world
                .corpse_clothing(contained.container)
                .is_ok_and(|clothing| clothing.iter().any(|&(worn, _)| worn == item))
        });
        // Only a stack splits: a partial lift of anything else takes it whole (RFC-0025 §1).
        let amount = self
            .world
            .item_stack(item)
            .is_ok_and(|stack| self.stackable(stack.graphic))
            .then_some(amount);
        let Ok(remainder) = self.apply_command(GameCommand::LiftItem {
            mobile,
            item,
            amount,
        }) else {
            self.refuse_lift(session, item, LiftRejectReason::CannotLift)
                .await;
            return;
        };
        if let Some(contained) = prior_container {
            self.hide_from_container(session, contained.container, item)
                .await;
            if let Some(left) = remainder {
                self.show_in_container(contained.container, left).await;
            }
            if worn_by_corpse {
                self.undress_corpse(Some(session), contained.container, item)
                    .await;
            }
        } else if let Some(left) = remainder {
            self.announce_item(left).await;
        }
        if let ClaimControl::OnGround {
            via_container: Some(container),
            ..
        } = from
        {
            self.took_from(mobile, container).await;
        }
        match from {
            ClaimControl::OnGround {
                facet,
                pos,
                via_container: None,
            } => self.remove_ground_item_from_view(facet, pos, item).await,
            ClaimControl::PossessedBy {
                via_container: None,
                ..
            } => {
                self.remove_from_viewers_of(&actor, item).await;
                // Taking off a weapon or armor changes the damage and armor on the status bar.
                self.send_status(session, mobile, mobile).await;
                return;
            }
            _ => {}
        }
        if weight::carried(&self.world, mobile) != carried_before {
            self.send_status(session, mobile, mobile).await;
        }
    }

    /// The law weighs that `taker` took something out of `container`, which lies on the ground:
    /// it may be a corpse.
    pub(crate) async fn took_from(&mut self, taker: Serial, container: Serial) {
        let corpse = self.outermost_container(container);
        let (world, parties, tick) = (&self.world, &self.parties, self.tick);
        if let Some(act) = self.law.loot(world, parties, taker, corpse, tick) {
            self.after_act(taker, act, None).await;
        }
    }

    /// Where `item` is, if `actor` may lift it from there or drop into it: on the ground (or
    /// in a container on the ground) within [`ITEM_REACH`] tiles on the same facet, or worn or
    /// carried by `actor` itself. Never from another mobile, or from anyone's cursor.
    pub(crate) fn reach(
        &self,
        actor: &MobileSnapshot,
        item: Serial,
    ) -> Result<ClaimControl, LiftRejectReason> {
        match self.world.effective_claim_holder(item) {
            Ok(at @ ClaimControl::OnGround { facet, pos, .. }) => {
                if facet == actor.facet && actor.pos.chebyshev_distance(pos) <= ITEM_REACH {
                    Ok(at)
                } else {
                    Err(LiftRejectReason::OutOfRange)
                }
            }
            Ok(at @ ClaimControl::PossessedBy { mobile, .. }) if mobile == actor.serial => {
                match self.in_bank(item) {
                    // The bank box itself never moves; what is in it, only while it is open.
                    Some((_, bank)) if bank == item => Err(LiftRejectReason::CannotLift),
                    Some(_) if !self.bank_is_open(mobile) => Err(LiftRejectReason::OutOfRange),
                    _ => Ok(at),
                }
            }
            Ok(
                at @ ClaimControl::PossessedBy {
                    mobile: wearer,
                    via_container: Some(_),
                },
            ) if self.carries_for(actor.serial, wearer) => Ok(at),
            Ok(ClaimControl::PossessedBy { .. }) => Err(LiftRejectReason::NotYours),
            Ok(ClaimControl::HeldOnCursor { .. } | ClaimControl::Unplaced) | Err(_) => {
                Err(LiftRejectReason::CannotLift)
            }
        }
    }

    /// `0x27` for a lift of `item`, then where it is.
    pub(crate) async fn refuse_lift(
        &mut self,
        session: SessionId,
        item: Serial,
        reason: LiftRejectReason,
    ) {
        self.send_packet(session, ServerPacket::LiftReject { reason })
            .await;
        self.show_where_it_is(session, item).await;
    }

    /// A refused drop: the client is told (`0x27`), the item goes back where it was lifted from
    /// (or to the holder's feet if that place is gone) and everyone who sees it there is shown it.
    pub(crate) async fn return_held_item(
        &mut self,
        session: SessionId,
        mobile: Serial,
        reason: LiftRejectReason,
    ) {
        self.send_packet(session, ServerPacket::LiftReject { reason })
            .await;
        let Some(item) = self.world.held_item(mobile) else {
            return;
        };
        if self
            .apply_command(GameCommand::ReturnHeldItem { mobile })
            .is_err()
        {
            return;
        }
        self.show_where_it_is(session, item).await;
        self.show_put_back(item, Some(session)).await;
        if matches!(self.where_is(item), Some(Place::Worn(_))) {
            self.send_status(session, mobile, mobile).await;
        }
    }

    /// Shows `item`, which left a cursor for where it was lifted, to everyone who sees it there
    /// but `except`.
    pub(crate) async fn show_put_back(&mut self, item: Serial, except: Option<SessionId>) {
        match self.where_is(item) {
            Some(Place::Ground(..)) => self.announce_item_except(item, except).await,
            Some(Place::Worn(wearer)) => self.show_worn_item_except(wearer, item, except).await,
            Some(Place::Inside(container)) => {
                self.show_in_container_except(container, item, except).await;
            }
            Some(Place::Held(_)) | None => {}
        }
    }

    /// Makes `session`'s client draw `item` where it is, or nowhere when its player does not see
    /// it there. For what its cursor let go of: on a `0x27` dss-client puts that back by itself,
    /// where it lifted it, as it was then and on the map it draws now
    /// (`PacketHandlers.DenyMoveItem`).
    ///
    /// Alone, it answers a drop of what is not on the cursor: a drag that was let go before its
    /// refusal came, or an item that burned or that a ghost let go of. A `0x27` then would take
    /// off the client's cursor whatever the player has lifted since, which the shard holds.
    pub(crate) async fn show_where_it_is(&mut self, session: SessionId, item: Serial) {
        // What another player offers in a trade window stays where it is.
        if self.trades.offered_by(item).is_some() {
            return;
        }
        let shown = match self
            .where_is(item)
            .filter(|_| self.has_in_view(session, item))
        {
            Some(Place::Ground(..)) => {
                // At once, however much this tick has shown: until then the client draws it
                // where it put it back.
                self.send_world_item(session, item).await;
                return;
            }
            Some(Place::Worn(wearer)) => self.worn_packet(wearer, item).into_iter().collect(),
            // Even out of reach: its window stays on the screen until it is opened again.
            Some(Place::Inside(container))
                if self
                    .sessions
                    .get(&session)
                    .is_some_and(|state| state.open_containers.contains(&container)) =>
            {
                self.contained_packets(container, item)
            }
            Some(Place::Inside(_) | Place::Held(_)) | None => Vec::new(),
        };
        if shown.is_empty() {
            self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                .await;
        }
        for packet in shown {
            self.send_packet(session, packet).await;
        }
    }

    /// Where clients show `item`.
    pub(crate) fn where_is(&self, item: Serial) -> Option<Place> {
        let root = self.world.item_root(item).ok()?;
        self.place_of(item, root)
    }

    /// Whether `session`'s player has in view the tile that `item` is on, or makes out the mobile
    /// that wears it, itself or in a container.
    fn has_in_view(&self, session: SessionId, item: Serial) -> bool {
        match self.world.item_root(item) {
            Ok(ItemRoot::Ground { facet, pos, .. }) => self
                .session_to_serial
                .get(&session)
                .and_then(|&own| self.world.mobile_snapshot(own).ok())
                .is_some_and(|me| {
                    me.facet == facet && me.pos.chebyshev_distance(pos) <= DEFAULT_AOI_RANGE
                }),
            Ok(ItemRoot::Worn { mobile, .. }) => self
                .visible_to(session, mobile)
                .is_some_and(|(own, wearer)| self.makes_out(own, &wearer)),
            Ok(ItemRoot::Held { .. } | ItemRoot::Nowhere) | Err(_) => false,
        }
    }

    /// `0x08`: drops the held item on the ground or into a container, within [`ITEM_REACH`].
    /// The ground is `0xFFFFFFFF`, as the game window sends it, or `0`, as ClassicUO's
    /// `GameActions.DropItem` callers that name no container do (RunUO reads both as ground). A refused drop sends the item back (`0x27`); an accepted one is
    /// confirmed with `0x29`.
    pub(crate) async fn handle_drop_request(&mut self, session: SessionId, raw: &[u8]) {
        let mut r = PacketReader::new(raw);
        let Ok(0x08) = r.read_u8() else {
            return;
        };
        let Ok(item) = r.read_serial() else {
            return;
        };
        let (Ok(x), Ok(y), Ok(z)) = (r.read_u16_be(), r.read_u16_be(), r.read_i8()) else {
            return;
        };
        // The grid index in the container gump.
        if r.read_u8().is_err() {
            return;
        }
        let Ok(target_serial) = r.read_serial() else {
            return;
        };
        self.drop_held(session, item, Point3D::new(x, y, z), target_serial)
            .await;
    }

    /// Drops `item`, which `session`'s player holds, at `at` on `target_serial`: the ground, a
    /// container, a stack or a mobile, which for the player itself is its backpack.
    pub(crate) async fn drop_held(
        &mut self,
        session: SessionId,
        item: Serial,
        at: Point3D,
        target_serial: Serial,
    ) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        let Ok(actor) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let Point3D { x, y, z } = at;
        if self.world.held_item(mobile) != Some(item) {
            debug!(?session, %item, "0x08 drop of an item not on the cursor refused");
            self.show_where_it_is(session, item).await;
            return;
        }
        if self
            .drop_into_trade(session, mobile, item, target_serial, (x, y))
            .await
        {
            return;
        }
        let target = if target_serial == Serial::MINUS_ONE || target_serial.raw() == 0 {
            self.ground_drop(&actor, x, y, z)
        } else if target_serial.is_mobile() && target_serial != mobile {
            self.pack_drop_target(mobile, target_serial)
                .ok_or(LiftRejectReason::OutOfRange)
        } else {
            self.container_drop_target(mobile, target_serial, Point3D::new(x, y, 0))
                .ok_or(LiftRejectReason::OutOfRange)
        };
        let stack = (target_serial != Serial::MINUS_ONE && target_serial.raw() != 0)
            .then(|| self.stack_drop_target(&actor, item, target_serial, (x, y)))
            .flatten();
        let target = match stack.map_or(target, Ok) {
            Ok(target) => target,
            Err(reason) => {
                debug!(?session, %item, ?reason, "0x08 drop refused");
                self.return_held_item(session, mobile, reason).await;
                return;
            }
        };
        if self.overfills_backpack(mobile, item, &target) {
            debug!(?session, %item, "0x08 drop refused: the backpack is full");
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
        match target {
            DropTarget::Ground { .. } => self.announce_item(item).await,
            DropTarget::Container { container, .. } => {
                self.show_in_container(container, item).await;
            }
            DropTarget::Stack { stack } => {
                // The held item joined the stack and is gone; the stack shows its new amount.
                self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                    .await;
                match self.world.contained_item(stack) {
                    Ok(contained) => self.show_in_container(contained.container, stack).await,
                    Err(_) => self.announce_item(stack).await,
                }
            }
        }
        if weight::carried(&self.world, mobile) != carried_before {
            self.send_status(session, mobile, mobile).await;
        }
        self.send_packet(session, ServerPacket::DropAck).await;
    }

    /// Whether dropping `item` at `target` would put more than [`weight::BACKPACK_MAX_WEIGHT`]
    /// stones in `mobile`'s own backpack (RFC-0025 §2), or more than
    /// [`crate::packs::PACK_MAX_WEIGHT`] in its pack animal's pack. Other containers hold any
    /// weight.
    pub(crate) fn overfills_backpack(
        &self,
        mobile: Serial,
        item: Serial,
        target: &DropTarget,
    ) -> bool {
        let inside = match *target {
            DropTarget::Container { container, .. } => container,
            DropTarget::Stack { stack } => stack,
            DropTarget::Ground { .. } => return false,
        };
        let Ok(ItemRoot::Worn {
            item: pack,
            mobile: wearer,
        }) = self.world.item_root(inside)
        else {
            return false;
        };
        let is_backpack = self
            .world
            .equipped_items(mobile)
            .unwrap_or_default()
            .contains(&(pack, Layer::Backpack));
        let held = weight::contents_weight(&self.world, pack) + weight::load(&self.world, item);
        if wearer != mobile && self.carries_for(mobile, wearer) {
            return held > crate::packs::PACK_MAX_WEIGHT;
        }
        wearer == mobile && is_backpack && held > weight::BACKPACK_MAX_WEIGHT
    }

    /// The ground tile a drop at `(x, y, z)` lands on: within [`ITEM_REACH`] of `actor`, and with
    /// terrain on the tile's highest standable surface (a tile with none refuses the drop).
    pub(crate) fn ground_drop(
        &self,
        actor: &MobileSnapshot,
        x: u16,
        y: u16,
        z: i8,
    ) -> Result<DropTarget, LiftRejectReason> {
        let at = Point3D::new(x, y, z);
        if actor.pos.chebyshev_distance(at) > ITEM_REACH {
            return Err(LiftRejectReason::OutOfRange);
        }
        let z = match self.config.terrain.as_deref() {
            Some(data) => match data.rest_z(actor.facet, x, y, actor.pos.z) {
                Ok(Some(top)) => top,
                Ok(None) | Err(_) => return Err(LiftRejectReason::CannotLift),
            },
            None => z,
        };
        Ok(DropTarget::Ground {
            facet: actor.facet,
            pos: Point3D::new(x, y, z),
        })
    }

    /// `0x13`: wears the item on the player's cursor, as ClassicUO sends it when the item is
    /// dropped on the paperdoll. Only the player dresses themselves; a refusal sends `0x27` and
    /// puts the item back. Everyone who sees the player gets `0x2E`, and the player gets `0x29`,
    /// which also lets ClassicUO forget the item it was holding.
    pub(crate) async fn handle_equip_request(&mut self, session: SessionId, raw: &[u8]) {
        let mut r = PacketReader::new(raw);
        let Ok(0x13) = r.read_u8() else {
            return;
        };
        let (Ok(item), Ok(layer), Ok(wearer)) = (r.read_serial(), r.read_u8(), r.read_serial())
        else {
            return;
        };
        self.wear_held(session, item, layer, wearer).await;
    }

    /// Puts `item`, which `session`'s player holds, on its own `layer`, as a client numbers them.
    /// What it wears in the way ([`weapons::in_the_way`]) goes into its backpack in the same act;
    /// if that cannot be, nothing moves, and the player reads why.
    pub(crate) async fn wear_held(
        &mut self,
        session: SessionId,
        item: Serial,
        layer: u8,
        wearer: Serial,
    ) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        if self.world.held_item(mobile) != Some(item) {
            debug!(?session, %item, "0x13 equip of an item not on the cursor refused");
            self.show_where_it_is(session, item).await;
            return;
        }
        // ClassicUO sends `0` (or the player) when the item is dropped on its own paperdoll.
        let wearer = if wearer.raw() == 0 { mobile } else { wearer };
        let layer = if wearer == mobile {
            self.wear_layer(item, layer)
        } else {
            Err(LiftRejectReason::NotYours)
        };
        let layer = match layer {
            Ok(layer) => layer,
            Err(reason) => {
                debug!(?session, %item, ?reason, "0x13 equip refused");
                self.return_held_item(session, mobile, reason).await;
                return;
            }
        };
        let Ok(actor) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let off = weapons::in_the_way(&self.world, mobile, item, layer);
        let pack = self.worn_backpack(mobile);
        let refusal = self.why_it_stays_on(pack, &off);
        let command = if off.is_empty() {
            GameCommand::EquipItem {
                mobile,
                item,
                wearer,
                layer,
            }
        } else {
            GameCommand::Drag(DragCmd::SwapWorn {
                mobile,
                item,
                layer,
                off: off.clone(),
            })
        };
        if refusal.is_some() || self.apply_command(command).is_err() {
            self.return_held_item(session, mobile, LiftRejectReason::CannotLift)
                .await;
            if !off.is_empty() {
                self.tell(session, refusal.unwrap_or(STAYS_ON)).await;
            }
            return;
        }
        // Off the body on every screen before the other goes on it: a client keeps both else.
        for &old in &off {
            self.remove_from_viewers_of(&actor, old).await;
            if let Some(pack) = pack {
                self.show_in_container(pack, old).await;
            }
        }
        self.show_worn_item(wearer, item).await;
        // What it wields and wears shows on its status bar (damage range, armor rating).
        self.send_status(session, mobile, mobile).await;
        self.send_packet(session, ServerPacket::DropAck).await;
    }

    /// Why `off`, which a player wears, cannot all go into its backpack `pack`, if it cannot.
    fn why_it_stays_on(&self, pack: Option<Serial>, off: &[Serial]) -> Option<&'static str> {
        if off.is_empty() {
            return None;
        }
        let Some(pack) = pack else {
            return Some(NO_PACK);
        };
        if off
            .iter()
            .any(|&old| old == pack || self.world.stays_put(old))
        {
            return Some(STAYS_ON);
        }
        let put_away: u32 = off.iter().map(|&old| weight::load(&self.world, old)).sum();
        let inside = weight::contents_weight(&self.world, pack) + put_away;
        (inside > weight::BACKPACK_MAX_WEIGHT).then_some(PACK_TOO_HEAVY)
    }

    /// The layer an item may be worn on. The client's choice is taken when it names a layer
    /// a player dresses (not hair, beard, mount or bank box); with tile data loaded, the item
    /// must also be wearable there, as its tile data says.
    pub(crate) fn wear_layer(&self, item: Serial, raw: u8) -> Result<Layer, LiftRejectReason> {
        let layer = Layer::from_wire(raw)
            .filter(|layer| {
                !matches!(
                    layer,
                    Layer::Hair
                        | Layer::FacialHair
                        | Layer::Mount
                        | Layer::ShopBuy
                        | Layer::ShopResale
                        | Layer::ShopSell
                        | Layer::Bank
                )
            })
            .ok_or(LiftRejectReason::CannotLift)?;
        if let Some(data) = self.config.terrain.as_deref() {
            let graphic = self
                .world
                .item_graphic(item)
                .map_err(|_| LiftRejectReason::CannotLift)?;
            let wearable = data.tiledata().static_tile(graphic).is_some_and(|tile| {
                tile.flags.contains(TileFlags::WEARABLE) && tile.quality == raw
            });
            if !wearable {
                return Err(LiftRejectReason::CannotLift);
            }
        }
        Ok(layer)
    }

    /// The container at the top of the chain that holds `container`, or itself.
    pub(crate) fn outermost_container(&self, container: Serial) -> Serial {
        let mut top = container;
        for _ in 0..64 {
            match self.world.contained_item(top) {
                Ok(contained) => top = contained.container,
                Err(_) => break,
            }
        }
        top
    }
}
