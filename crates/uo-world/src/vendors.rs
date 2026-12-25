//! Vendors (RFC-0026 §4, §6): people the shard plays who sell wares for gold, and buy back
//! what they list.
//!
//! A player says "buy" near a vendor and gets the classic buy gump: the vendor's wares, with
//! the units it has left and their prices. The gump's order (`0x3B`) becomes one logged
//! [`GameCommand::Buy`]: the gold leaves the player's piles and the wares go into its backpack,
//! all or nothing.
//!
//! What a vendor sells comes from the shard's config, and how much it has left is the shard's,
//! not the world's: it refills every [`RESTOCK_TICKS`] and on a restart, as ModernUO's stock
//! does. The gump shows wares as items the client alone knows: three containers worn on the
//! shop layers (`0x1A` to `0x1C`) and one item a ware in the first, with serials from
//! [`DISPLAY_SERIALS`] that the world never hands out.
//!
//! A player says "sell" and gets the sell gump (`0x9E`): the items in its backpack the vendor
//! buys, with their prices. The gump's order (`0x9F`) becomes one logged
//! [`GameCommand::Sell`]: the items leave the backpack and the gold comes in.

use tracing::{debug, warn};
use uo_ecsr::{GameCommand, MAX_STACK, NewStack, SnapshotComponent, UnitsTaken};
use uo_net::SessionId;
use uo_protocol::{ContainedItem, PacketReader, ServerPacket, VendorSellOffer, VendorWare};
use uo_types::{Layer, Serial};

use crate::containers::gump_of;
use crate::loot::GOLD;
use crate::npcs::{self, NpcRole};
use crate::{state::ShardState, weight};

/// One ware a vendor sells (RFC-0026 §4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ware {
    /// Its item type (an `[[item_types]]` name).
    pub item_type: String,
    /// Price of one unit, in gold.
    pub price: u32,
    /// Units the vendor has after a restock.
    pub stock: u16,
}

/// What a vendor buys from players (RFC-0026 §6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Purchase {
    /// The item type it buys (an `[[item_types]]` name).
    pub item_type: String,
    /// What it pays for one unit, in gold (`0x9E` carries it in 16 bits).
    pub price: u16,
}

/// How far a player may be from a vendor for it to hear "buy" (ModernUO
/// `BaseVendor.HandlesOnSpeech`, 3 tiles).
pub(crate) const VENDOR_RANGE: u16 = 3;

/// How far a player may be from a vendor for an order to count (ModernUO
/// `VendorBuyReply`, 10 tiles).
const TRADE_RANGE: u16 = 10;

/// How deep the sell gump looks into a backpack's bags.
const MAX_DEPTH: usize = 32;

/// Ticks between restocks: an hour at 20 ticks a second (ModernUO `BaseVendor.RestockDelay`).
pub(crate) const RESTOCK_TICKS: u64 = 20 * 60 * 60;

/// Most wares one vendor shows: `0x74` counts them in a byte, and each vendor has 256
/// serials, three of them for its shop containers.
pub const MAX_WARES: usize = 250;

/// First serial of the items the buy gump shows: the world allocates item serials upward from
/// `0x40000000` and never reaches here. Vendor `n` of the config owns the 256 serials from
/// `DISPLAY_SERIALS + n * 0x100`.
const DISPLAY_SERIALS: u32 = 0x7F00_0000;

/// The shop containers' graphic: a backpack, which ClassicUO reads in reverse order.
const SHOP_PACK: u16 = 0x0E75;

/// The buy gump (`0x24`).
const BUY_GUMP: u16 = 0x30;

/// What a vendor has left, and when it refills.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stock {
    /// Units left of each ware, in config order.
    left: Vec<u16>,
    /// Tick of the next restock.
    restock_at: u64,
}

/// The serial of slot `slot` of the `index`th NPC of the config: slots 0 to 2 are its shop
/// containers on layers `0x1A` to `0x1C`, slot `3 + i` its `i`th ware.
fn display_serial(index: usize, slot: usize) -> Option<Serial> {
    let index = u32::try_from(index).ok().filter(|&i| i <= 0xFFFF)?;
    let slot = u32::try_from(slot).ok().filter(|&s| s <= 0xFF)?;
    Some(Serial(DISPLAY_SERIALS + index * 0x100 + slot))
}

/// The ware a buy gump serial of the `index`th NPC stands for.
fn ware_of(index: usize, serial: Serial) -> Option<usize> {
    let base = display_serial(index, 0)?;
    let slot = usize::try_from(serial.0.checked_sub(base.0)?).ok()?;
    slot.checked_sub(3).filter(|_| slot <= 0xFF)
}

/// A sell gump's order: the vendor and `(item, units)` pairs, from `0x9F`.
fn parse_sale(raw: &[u8]) -> Option<(Serial, Vec<(Serial, u16)>)> {
    let mut r = PacketReader::new(raw);
    if r.read_u8().ok()? != 0x9F {
        return None;
    }
    let _len = r.read_u16_be().ok()?;
    let vendor = r.read_serial().ok()?;
    let count = r.read_u16_be().ok()?;
    let mut sale = Vec::new();
    for _ in 0..count {
        let item = r.read_serial().ok()?;
        let amount = r.read_u16_be().ok()?;
        sale.push((item, amount));
    }
    Some((vendor, sale))
}

/// A gump's order: `(display serial, units)` pairs, from `0x3B` with flag `0x02`.
fn parse_order(raw: &[u8]) -> Option<(Serial, Vec<(Serial, u16)>)> {
    let mut r = PacketReader::new(raw);
    if r.read_u8().ok()? != 0x3B {
        return None;
    }
    let len = usize::from(r.read_u16_be().ok()?);
    let vendor = r.read_serial().ok()?;
    let flag = r.read_u8().ok()?;
    let mut order = Vec::new();
    if flag == 0x02 {
        for _ in 0..len.saturating_sub(8) / 7 {
            let _layer = r.read_u8().ok()?;
            let serial = r.read_serial().ok()?;
            let amount = r.read_u16_be().ok()?;
            order.push((serial, amount));
        }
    }
    Some((vendor, order))
}

impl ShardState {
    /// The stock of the `index`th NPC, refilled when a restock is due.
    fn stock_of(&mut self, index: usize) -> &mut Stock {
        let tick = self.tick;
        let full: Vec<u16> = self.config.npcs[index]
            .sells
            .iter()
            .map(|ware| ware.stock)
            .collect();
        let stock = self.vendor_stock.entry(index).or_default();
        if tick >= stock.restock_at || stock.left.len() != full.len() {
            stock.left = full;
            stock.restock_at = tick + RESTOCK_TICKS;
        }
        stock
    }

    /// The graphic, hue and name of `item_type`, if it is an item type.
    pub(crate) fn look_of(&self, item_type: &str) -> Option<(u16, u16, String)> {
        if !self.world.is_spawnable_item(item_type) {
            return None;
        }
        let (mut graphic, mut hue, mut name) = (0, 0, item_type.to_string());
        for component in self.world.prefab_definition(item_type)? {
            match component {
                SnapshotComponent::Body(b) => graphic = b.0,
                SnapshotComponent::Hue(h) => hue = h.0,
                SnapshotComponent::Name(n) => name = n.0,
                _ => {}
            }
        }
        Some((graphic, hue, name))
    }

    /// The item type a serial of a buy gump stands for.
    pub(crate) fn ware_shown(&self, serial: Serial) -> Option<&str> {
        let index = usize::try_from(serial.0.checked_sub(DISPLAY_SERIALS)? / 0x100).ok()?;
        let ware = self
            .config
            .npcs
            .get(index)?
            .sells
            .get(ware_of(index, serial)?)?;
        Some(&ware.item_type)
    }

    /// "buy" near a vendor within [`VENDOR_RANGE`]: the nearest one opens its buy gump.
    pub(crate) async fn hear_buyer(&mut self, session: SessionId, mobile: Serial, text: &str) {
        if !npcs::says(text, "buy") || self.world.dead(mobile).is_some() {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let Some(&vendor) = npcs::near(
            &self.world,
            &self.config.npcs,
            NpcRole::Vendor,
            me.facet,
            me.pos,
            VENDOR_RANGE,
        )
        .first() else {
            return;
        };
        self.offer_wares(session, mobile, vendor).await;
    }

    /// `vendor` shows `mobile` what it sells, unless it will not deal with it.
    pub(crate) async fn offer_wares(&mut self, session: SessionId, mobile: Serial, vendor: Serial) {
        if !self.refuses_to_trade(session, vendor, mobile).await {
            self.open_buy_gump(session, vendor).await;
        }
    }

    /// Shows `vendor`'s wares to `session`'s player: its shop containers (`0x2E`), the wares in
    /// the first (`0x3C`, last first, as ModernUO sends them), their prices and names (`0x74`)
    /// and the gump (`0x24` `0x30`).
    async fn open_buy_gump(&mut self, session: SessionId, vendor: Serial) {
        let Some(index) = npcs::index_of(&self.world, &self.config.npcs, vendor) else {
            return;
        };
        // A ware of the shard's own (iron gear, bandages, potions) may be the first of its type.
        for ware in self.config.npcs[index].sells.clone() {
            self.ensure_builtin_type(&ware.item_type);
        }
        let left = self.stock_of(index).left.clone();
        let mut shown = Vec::new();
        for (i, (ware, &units)) in self.config.npcs[index].sells.iter().zip(&left).enumerate() {
            if units == 0 {
                continue;
            }
            let Some(look) = self.look_of(&ware.item_type) else {
                warn!(item_type = %ware.item_type, "a vendor sells a ware no item type names");
                continue;
            };
            if let Some(serial) = display_serial(index, 3 + i) {
                shown.push((serial, units, ware.price, look));
            }
        }
        if shown.is_empty() {
            self.say_to(session, vendor, "I have nothing to sell thee right now.")
                .await;
            return;
        }
        let packs = [Layer::ShopBuy, Layer::ShopResale, Layer::ShopSell];
        for (slot, layer) in packs.into_iter().enumerate() {
            let Some(serial) = display_serial(index, slot) else {
                return;
            };
            self.send_packet(
                session,
                ServerPacket::WornItem {
                    serial,
                    graphic: SHOP_PACK,
                    layer,
                    mobile: vendor,
                    hue: 0,
                },
            )
            .await;
        }
        let Some(container) = display_serial(index, 0) else {
            return;
        };
        let items = shown
            .iter()
            .zip(1u16..=u16::MAX)
            .rev()
            .map(
                |(&(serial, units, _, (graphic, hue, _)), x)| ContainedItem {
                    serial,
                    graphic,
                    amount: units,
                    x,
                    y: 1,
                    grid_index: 0,
                    container,
                    hue,
                },
            )
            .collect();
        let wares = shown
            .into_iter()
            .map(|(_, _, price, (_, _, name))| VendorWare { price, name })
            .collect();
        self.send_packet(
            session,
            ServerPacket::ContainerContents { items, grid: true },
        )
        .await;
        self.send_packet(session, ServerPacket::VendorBuyList { container, wares })
            .await;
        self.send_packet(
            session,
            ServerPacket::OpenContainer {
                serial: vendor,
                gump: BUY_GUMP,
                high_seas: true,
            },
        )
        .await;
        self.say_to(session, vendor, "Greetings. Have a look around.")
            .await;
    }

    /// `0x3B`: the buy gump's order. The units asked of each ware are cut to what the vendor
    /// has; the gold comes from the backpack, or else whole from the bank box; and the wares go
    /// into the backpack if it can hold them. One logged [`GameCommand::Buy`] does it all.
    pub(crate) async fn handle_buy_order(&mut self, session: SessionId, raw: &[u8]) {
        let Some(&buyer) = self.session_to_serial.get(&session) else {
            return;
        };
        let Some((vendor, order)) = parse_order(raw) else {
            return;
        };
        let Some(index) = npcs::index_of(&self.world, &self.config.npcs, vendor) else {
            debug!(?session, %vendor, "0x3B order to someone who sells nothing");
            return;
        };
        let near = match (
            self.world.mobile_snapshot(buyer),
            self.world.mobile_snapshot(vendor),
        ) {
            (Ok(me), Ok(them)) => {
                me.facet == them.facet && me.pos.chebyshev_distance(them.pos) <= TRADE_RANGE
            }
            _ => false,
        };
        if !near
            || self.world.dead(buyer).is_some()
            || order.is_empty()
            || self.refuses_to_trade(session, vendor, buyer).await
        {
            self.send_packet(session, ServerPacket::EndVendorBuy { vendor })
                .await;
            return;
        }

        let left = self.stock_of(index).left.clone();
        let mut units = vec![0u16; left.len()];
        for (serial, amount) in order {
            if let Some(i) = ware_of(index, serial).filter(|&i| i < left.len()) {
                units[i] = units[i].saturating_add(amount).min(left[i]);
            }
        }
        let sells = self.config.npcs[index].sells.clone();
        let cost: u64 = sells
            .iter()
            .zip(&units)
            .map(|(ware, &n)| u64::from(ware.price) * u64::from(n))
            .sum();
        let Some((pack, pack_graphic)) = self.backpack_of(buyer) else {
            return;
        };
        let Some(gump) = gump_of(pack_graphic) else {
            return;
        };
        let mut wares = Vec::new();
        let mut added = 0u32;
        for (ware, &n) in sells.iter().zip(&units) {
            if n == 0 {
                continue;
            }
            let Some((graphic, _, _)) = self.look_of(&ware.item_type) else {
                continue;
            };
            let per_unit = self
                .world
                .prefab_definition(&ware.item_type)
                .unwrap_or_default()
                .iter()
                .find_map(|c| match c {
                    SnapshotComponent::Weight(w) => Some(u32::from(w.0)),
                    _ => None,
                })
                .unwrap_or(0);
            added = added.saturating_add(per_unit * u32::from(n));
            let stacks: Vec<u16> = if self.stackable(graphic) {
                let mut rest = n;
                let mut stacks = Vec::new();
                while rest > 0 {
                    let take = rest.min(MAX_STACK);
                    stacks.push(take);
                    rest -= take;
                }
                stacks
            } else {
                vec![1; usize::from(n)]
            };
            for amount in stacks {
                let seed = self
                    .tick
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    .wrapping_add(wares.len() as u64 * 0x2545_F491);
                wares.push(NewStack {
                    item_type: ware.item_type.clone(),
                    amount,
                    at: gump.spot(seed),
                });
            }
        }
        if wares.is_empty() {
            self.send_packet(session, ServerPacket::EndVendorBuy { vendor })
                .await;
            return;
        }

        let Ok(cost) = u32::try_from(cost) else {
            self.say_to(session, vendor, CANNOT_AFFORD).await;
            return;
        };
        let in_pack = weight::gold_piles(&self.world, pack);
        let in_bank = self
            .bank_box_of(buyer)
            .map(|bank| weight::gold_piles(&self.world, bank))
            .unwrap_or_default();
        let total = |piles: &[(Serial, u16)]| piles.iter().map(|&(_, n)| u32::from(n)).sum::<u32>();
        let (piles, from_bank) = if total(&in_pack) >= cost {
            (in_pack, false)
        } else if total(&in_bank) >= cost {
            (in_bank, true)
        } else {
            self.say_to(session, vendor, CANNOT_AFFORD).await;
            return;
        };
        let mut paid = Vec::new();
        let mut owed = cost;
        for (pile, units) in piles {
            if owed == 0 {
                break;
            }
            let take = u16::try_from(owed.min(u32::from(units))).unwrap_or(units);
            paid.push(UnitsTaken { pile, amount: take });
            owed -= u32::from(take);
        }
        let gold_out = if from_bank {
            0
        } else {
            paid.iter()
                .map(|taken| {
                    let before = self.world.item_stack(taken.pile).ok();
                    before.map_or(0, |stack| {
                        let mut after = stack.clone();
                        after.amount = stack.amount - taken.amount;
                        weight::pile_weight(&stack)
                            - if after.amount == 0 {
                                0
                            } else {
                                weight::pile_weight(&after)
                            }
                    })
                })
                .sum()
        };
        let pack_after =
            (weight::contents_weight(&self.world, pack) + added).saturating_sub(gold_out);
        if pack_after > weight::BACKPACK_MAX_WEIGHT {
            self.say_to(session, vendor, "Thy backpack cannot hold all that.")
                .await;
            return;
        }

        let containers: Vec<(Serial, Serial)> = paid
            .iter()
            .filter_map(|taken| {
                let container = self.world.contained_item(taken.pile).ok()?.container;
                Some((taken.pile, container))
            })
            .collect();
        let before: Vec<Serial> = self.world.items_in_container(pack).unwrap_or_default();
        let bought = match self.apply_command(GameCommand::Buy {
            buyer,
            vendor,
            paid,
            into: pack,
            wares,
        }) {
            Ok(_) => self
                .world
                .items_in_container(pack)
                .unwrap_or_default()
                .into_iter()
                .filter(|item| !before.contains(item))
                .collect::<Vec<_>>(),
            Err(err) => {
                warn!(%buyer, %vendor, ?err, "a purchase failed");
                return;
            }
        };
        let stock = self.stock_of(index);
        for (left, n) in stock.left.iter_mut().zip(&units) {
            *left = left.saturating_sub(*n);
        }

        self.show_trade(containers, bought, pack).await;
        self.send_status(session, buyer, buyer).await;
        let thanks = if from_bank {
            format!(
                "The total of thy purchase is {cost} gold, which has been withdrawn from your bank account. My thanks for the patronage."
            )
        } else {
            format!("The total of thy purchase is {cost} gold. My thanks for the patronage.")
        };
        self.say_to(session, vendor, &thanks).await;
        self.send_packet(session, ServerPacket::EndVendorBuy { vendor })
            .await;
    }

    /// "sell" near a vendor within [`VENDOR_RANGE`] that buys something: the nearest one
    /// offers to buy what in the backpack it lists (`0x9E`), or says it wants nothing.
    pub(crate) async fn hear_seller(&mut self, session: SessionId, mobile: Serial, text: &str) {
        if !npcs::says(text, "sell") || self.world.dead(mobile).is_some() {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let Some(vendor) = npcs::near(
            &self.world,
            &self.config.npcs,
            NpcRole::Vendor,
            me.facet,
            me.pos,
            VENDOR_RANGE,
        )
        .into_iter()
        .find(|&vendor| {
            npcs::rule_of(&self.world, &self.config.npcs, vendor)
                .is_some_and(|npc| !npc.buys.is_empty())
        }) else {
            return;
        };
        self.offer_to_buy(session, mobile, vendor).await;
    }

    /// `vendor` offers to buy what `mobile` carries and it lists, unless it will not deal with it.
    pub(crate) async fn offer_to_buy(
        &mut self,
        session: SessionId,
        mobile: Serial,
        vendor: Serial,
    ) {
        if self.refuses_to_trade(session, vendor, mobile).await {
            return;
        }
        let offers = self.sell_offers(mobile, vendor);
        if offers.is_empty() {
            self.say_to(
                session,
                vendor,
                "You have nothing I would be interested in.",
            )
            .await;
            return;
        }
        self.send_packet(session, ServerPacket::VendorSellList { vendor, offers })
            .await;
    }

    /// The items in `mobile`'s backpack, at any depth, that `vendor` buys, with its price for
    /// one unit: at most [`MAX_WARES`], and never a container with something in it.
    fn sell_offers(&self, mobile: Serial, vendor: Serial) -> Vec<VendorSellOffer> {
        let Some(npc) = npcs::rule_of(&self.world, &self.config.npcs, vendor) else {
            return Vec::new();
        };
        let Some((pack, _)) = self.backpack_of(mobile) else {
            return Vec::new();
        };
        let mut offers = Vec::new();
        let mut stack = vec![(pack, 0usize)];
        while let Some((at, depth)) = stack.pop() {
            if depth > MAX_DEPTH {
                continue;
            }
            for item in self.world.items_in_container(at).unwrap_or_default() {
                if !self
                    .world
                    .items_in_container(item)
                    .unwrap_or_default()
                    .is_empty()
                {
                    stack.push((item, depth + 1));
                    continue;
                }
                let Ok(pile) = self.world.item_stack(item) else {
                    continue;
                };
                let Some(item_type) = pile.item_type.as_deref() else {
                    continue;
                };
                let Some(purchase) = npc.buys.iter().find(|p| p.item_type == item_type) else {
                    continue;
                };
                let name = self
                    .look_of(item_type)
                    .map_or_else(|| item_type.to_string(), |(_, _, name)| name);
                offers.push(VendorSellOffer {
                    serial: item,
                    graphic: pile.graphic,
                    hue: pile.hue,
                    amount: pile.amount.max(1),
                    price: purchase.price,
                    name,
                });
                if offers.len() == MAX_WARES {
                    return offers;
                }
            }
        }
        offers
    }

    /// `0x9F`: the sell gump's order. Each item the vendor still offers to buy, cut to the
    /// units in it, leaves the backpack; the gold comes in as stacks of at most
    /// [`MAX_STACK`]. One logged [`GameCommand::Sell`] does it all.
    pub(crate) async fn handle_sell_order(&mut self, session: SessionId, raw: &[u8]) {
        let Some(&seller) = self.session_to_serial.get(&session) else {
            return;
        };
        let Some((vendor, sale)) = parse_sale(raw) else {
            return;
        };
        let near = match (
            self.world.mobile_snapshot(seller),
            self.world.mobile_snapshot(vendor),
        ) {
            (Ok(me), Ok(them)) => {
                me.facet == them.facet && me.pos.chebyshev_distance(them.pos) <= TRADE_RANGE
            }
            _ => false,
        };
        if !near || self.world.dead(seller).is_some() {
            return;
        }
        let offers = self.sell_offers(seller, vendor);
        // Whoever keeps no shop has nothing to refuse, and says nothing of what it holds.
        if offers.is_empty() || self.refuses_to_trade(session, vendor, seller).await {
            return;
        }
        let mut sold: Vec<UnitsTaken> = Vec::new();
        let mut gold: u32 = 0;
        for (item, amount) in sale {
            if amount == 0 || sold.iter().any(|taken| taken.pile == item) {
                continue;
            }
            let Some(offer) = offers.iter().find(|offer| offer.serial == item) else {
                continue;
            };
            let amount = amount.min(offer.amount);
            gold = gold.saturating_add(u32::from(offer.price) * u32::from(amount));
            sold.push(UnitsTaken { pile: item, amount });
        }
        if sold.is_empty() {
            return;
        }
        let Some((pack, pack_graphic)) = self.backpack_of(seller) else {
            return;
        };
        let Some(gump) = gump_of(pack_graphic) else {
            return;
        };
        let mut paid = Vec::new();
        let mut rest = gold;
        while rest > 0 {
            let amount = u16::try_from(rest.min(u32::from(MAX_STACK))).unwrap_or(MAX_STACK);
            let seed = self
                .tick
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .wrapping_add(paid.len() as u64 * 0x2545_F491);
            paid.push(NewStack {
                item_type: GOLD.to_string(),
                amount,
                at: gump.spot(seed),
            });
            rest -= u32::from(amount);
        }
        let units: u32 = sold.iter().map(|taken| u32::from(taken.amount)).sum();
        let containers: Vec<(Serial, Serial)> = sold
            .iter()
            .filter_map(|taken| {
                let container = self.world.contained_item(taken.pile).ok()?.container;
                Some((taken.pile, container))
            })
            .collect();
        let before: Vec<Serial> = self.world.items_in_container(pack).unwrap_or_default();
        if let Err(err) = self.apply_command(GameCommand::Sell {
            seller,
            vendor,
            sold,
            into: pack,
            paid,
        }) {
            warn!(%seller, %vendor, ?err, "a sale failed");
            return;
        }
        let new_gold: Vec<Serial> = self
            .world
            .items_in_container(pack)
            .unwrap_or_default()
            .into_iter()
            .filter(|item| !before.contains(item))
            .collect();
        self.show_trade(containers, new_gold, pack).await;
        self.send_status(session, seller, seller).await;
        let plural = if units == 1 { "" } else { "s" };
        self.say_to(
            session,
            vendor,
            &format!("Thank you! I bought {units} item{plural}. Here is your {gold} gold."),
        )
        .await;
    }

    /// Shows a trade to who has the containers open: each stack taken, changed (`0x25`) or
    /// gone (`0x1D`), and each new stack in `into` (`0x25`).
    async fn show_trade(&mut self, taken: Vec<(Serial, Serial)>, new: Vec<Serial>, into: Serial) {
        for (pile, container) in taken {
            if self.world.contains(pile) {
                self.show_in_container(container, pile).await;
            } else {
                let viewers: Vec<SessionId> = self
                    .sessions
                    .iter()
                    .filter(|(_, s)| s.open_containers.contains(&container))
                    .map(|(&s, _)| s)
                    .collect();
                for viewer in viewers {
                    self.send_packet(viewer, ServerPacket::RemoveEntity { serial: pile })
                        .await;
                }
            }
        }
        for item in new {
            self.show_in_container(into, item).await;
        }
    }

    /// `mobile`'s backpack and its graphic.
    pub(crate) fn backpack_of(&self, mobile: Serial) -> Option<(Serial, u16)> {
        let (pack, _) = self
            .world
            .equipped_items(mobile)
            .ok()?
            .into_iter()
            .find(|&(_, layer)| layer == Layer::Backpack)?;
        Some((pack, self.world.item_graphic(pack).ok()?))
    }

    /// `0xAE` from `npc` to `session`'s player alone (ModernUO `SayTo`).
    pub(crate) async fn say_to(&self, session: SessionId, npc: Serial, text: &str) {
        let Ok(snapshot) = self.world.mobile_snapshot(npc) else {
            return;
        };
        let mut message = ServerPacket::UnicodeMessage {
            serial: npc,
            graphic: snapshot.body,
            msg_type: 0x00,
            hue: 0x03B2,
            font: 3,
            lang: "ENU".to_string(),
            name: snapshot.name.clone(),
            text: text.to_string(),
        };
        if let Some(&listener) = self.session_to_serial.get(&session) {
            self.name_speaker(&mut message, listener, &snapshot);
        }
        self.send_packet(session, message).await;
    }
}

/// What a vendor says to a player who cannot pay (ModernUO cliloc 500192).
const CANNOT_AFFORD: &str = "Begging thy pardon, but thou canst not afford that.";

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn display_serials_stay_out_of_the_world_and_name_their_ware() {
        assert_eq!(display_serial(0, 0), Some(Serial(0x7F00_0000)));
        assert_eq!(display_serial(0xFFFF, 0xFF), Some(Serial(0x7FFF_FFFF)));
        assert_eq!(display_serial(0x1_0000, 0), None);
        let ware = display_serial(2, 3 + 7).expect("serial");
        assert_eq!(ware_of(2, ware), Some(7));
        assert_eq!(ware_of(1, ware), None, "another vendor's ware");
        assert_eq!(ware_of(2, display_serial(2, 1).expect("pack")), None);
    }

    #[test]
    fn an_order_lists_serials_and_units() {
        let mut raw = vec![0x3B, 0x00, 22, 0x00, 0x00, 0x00, 0x42, 0x02];
        raw.extend([0x1A, 0x7F, 0x00, 0x00, 0x03, 0x00, 0x05]);
        raw.extend([0x1A, 0x7F, 0x00, 0x00, 0x04, 0x00, 0x01]);
        let (vendor, order) = parse_order(&raw).expect("order");
        assert_eq!(vendor, Serial(0x42));
        assert_eq!(
            order,
            vec![(Serial(0x7F00_0003), 5), (Serial(0x7F00_0004), 1)]
        );
        let closed = [0x3B, 0x00, 0x08, 0x00, 0x00, 0x00, 0x42, 0x00];
        assert_eq!(parse_order(&closed), Some((Serial(0x42), Vec::new())));
    }

    #[test]
    fn a_sale_lists_item_serials_and_units() {
        let mut raw = vec![0x9F, 0x00, 21, 0x00, 0x00, 0x00, 0x42, 0x00, 0x02];
        raw.extend([0x40, 0x00, 0x00, 0x07, 0x00, 0x03]);
        raw.extend([0x40, 0x00, 0x00, 0x09, 0x00, 0x01]);
        let (vendor, sale) = parse_sale(&raw).expect("sale");
        assert_eq!(vendor, Serial(0x42));
        assert_eq!(
            sale,
            vec![(Serial(0x4000_0007), 3), (Serial(0x4000_0009), 1)]
        );
        assert_eq!(parse_sale(&raw[..15]), None, "a cut sale is dropped");
    }
}
