//! Context menus (`0xBF` `0x13` to `0x15`, RFC-0010 §3): what a player can do with what it points
//! at, and doing it.
//!
//! A menu is a list of [`Act`]s, worked out from the world when it is asked for and again when one
//! is picked, so a pick does nothing that was not on offer at that moment. An act is no new power:
//! each goes to the system that already does it for a double click, a word said aloud or a target,
//! with the same refusals, commands and messages. The menu only says that it can be done, to who
//! did not know the word.
//!
//! An act that waits only for the player to come nearer, or to have a hand free, is on the menu in
//! grey. What its character could not tell is not on it: a shape in the dark (`senses.rs`) offers
//! what any shape does.

use uo_ecsr::{
    GameCommand, ItemRoot, MobileSnapshot, PetOrder, SCRUTINIZE_MAX_RANGE, TAUNT_RANGE, mount_item,
};
use uo_net::SessionId;
use uo_protocol::{LiftRejectReason, Menu, MenuEntry, PartyRequest, ServerPacket, TargetFlags};
use uo_types::{Capabilities, Layer, Notoriety, Point3D, Serial};

use crate::food::Potion;
use crate::npcs::{self, NpcRole};
use crate::state::ShardState;
use crate::status::has_paperdoll;
use crate::targeting::{Picked, Purpose};
use crate::uses::{self, ItemUse};
use crate::{containers, exchange, gains, inn_temple, law, packs, repairs, stables};
use crate::{mounts, taming, taxes, vendors};

/// What a player reads when it picks what is there no more, or in grey.
const NOT_NOW: &str = "You cannot do that now.";
/// What a player reads when it would take something with something else in its hand.
const HANDS_FULL: &str = "You are already holding something.";

/// Writes [`Act`] from one list: its number on the wire is its place there, so a new one goes at
/// the end.
macro_rules! acts {
    ($($(#[$doc:meta])* $act:ident: $text:literal $(, $cliloc:literal)?;)+) => {
        /// Something a player can do from a menu.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum Act {
            $($(#[$doc])* $act,)+
        }

        /// Every act: what it is called, and the client's own text for it where it has one, for
        /// menus in the classic form.
        const ACTS: &[(Act, &str, Option<u32>)] = &[
            $((Act::$act, $text, acts!(@cliloc $($cliloc)?)),)+
        ];
    };
    (@cliloc $cliloc:literal) => { Some($cliloc) };
    (@cliloc) => { None };
}

acts! {
    /// Looks into a container.
    Open: "Open", 3_000_362;
    /// Eats food.
    Eat: "Eat", 3_006_135;
    /// Drinks a potion or a draught.
    Drink: "Drink";
    /// Uses a tool, a bandage, ore or ingots.
    Use: "Use";
    /// Absorbs an essence that lies where its creature fell.
    Absorb: "Absorb it";
    /// Reads what a fragment stone holds of the past.
    ReadPast: "Read the past";
    /// Puts something that lies there, or in an open container, into the backpack.
    Take: "Take it";
    /// Takes off something worn, into the backpack.
    TakeOff: "Take it off";
    /// Wears or wields something.
    Wear: "Put it on";
    /// Looks at something closely (`Scrutinize`, RFC-0041 §3).
    Examine: "Examine", 3_000_098;
    /// Opens a person's paperdoll.
    Paperdoll: "Open paperdoll", 3_006_123;
    /// Opens the player's own backpack.
    Backpack: "Open backpack", 3_006_145;
    /// Gets off the mount.
    Dismount: "Dismount";
    /// Rides one's own mount.
    Mount: "Ride it";
    /// Opens the pack of a pack animal.
    AnimalPack: "Open its pack", 3_006_145;
    /// Fights somebody.
    Attack: "Attack";
    /// Taunts a creature into fighting the player.
    Taunt: "Taunt";
    /// Takes hold of somebody.
    Grapple: "Grapple";
    /// Pushes somebody away.
    Shove: "Shove";
    /// Begins to tame an animal.
    Tame: "Tame", 3_006_130;
    /// Orders a pet to follow its master.
    Follow: "Command: follow me", 3_006_108;
    /// Orders a pet to guard its master.
    Guard: "Command: guard", 3_006_107;
    /// Orders a pet to attack whom the player picks next.
    Kill: "Command: attack", 3_006_111;
    /// Orders a pet to stay where it is.
    Stay: "Command: stay", 3_006_114;
    /// Orders a pet to stop what it does.
    Stop: "Command: stop", 3_006_112;
    /// Sets a pet free.
    Release: "Release", 3_006_118;
    /// Invites a player to the party.
    Invite: "Add to party", 3_000_197;
    /// Puts a player out of the party one leads.
    Expel: "Remove from party", 3_000_198;
    /// Leaves the party.
    LeaveParty: "Leave the party";
    /// Sees what a vendor sells.
    Buy: "Buy", 3_006_103;
    /// Sells to a vendor.
    Sell: "Sell", 3_006_104;
    /// Opens the bank box.
    Bank: "Open bank box", 3_006_105;
    /// Hears how much gold is in the bank box.
    Balance: "Ask for the balance";
    /// Rests with an innkeeper.
    Rest: "Rest here";
    /// Has a priest mend a knockout.
    Recover: "Recover from a knockout";
    /// Hears what a priest takes to remove an essence.
    LoseEssence: "Ask about removing an essence";
    /// Hears what one owes the Crown.
    HearTax: "Ask what you owe";
    /// Pays the Crown.
    PayTax: "Pay your tax";
    /// Changes magic stones into gold.
    Exchange: "Exchange magic stones";
    /// Hands in evidence of a crime.
    Evidence: "Hand in evidence";
    /// Has a blacksmith mend metal gear.
    Repair: "Have something mended";
    /// Leaves a pet with a stablemaster.
    Stable: "Stable a pet", 3_006_126;
    /// Takes one's pets back from a stablemaster.
    Claim: "Claim your pets", 3_006_127;
    /// Hears a townsperson's news (RFC-0038 §8).
    News: "Ask for news", 3_006_146;
}

impl Act {
    /// Its number on the wire: from 1, by its place in [`ACTS`].
    fn index(self) -> u16 {
        let place = ACTS.iter().position(|&(act, ..)| act == self);
        place
            .and_then(|place| u16::try_from(place + 1).ok())
            .unwrap_or(0)
    }

    /// Whether only someone on its feet does it (RFC-0043 §3). Who lies knocked out still looks
    /// into its bags and talks to its party.
    const fn is_a_deed(self) -> bool {
        !matches!(
            self,
            Self::Open
                | Self::Paperdoll
                | Self::Backpack
                | Self::Invite
                | Self::Expel
                | Self::LeaveParty
        )
    }

    /// For what is asked of somebody the shard plays: what to say to have it, and how near.
    const fn asked_of(self) -> Option<(NpcRole, &'static str, u16)> {
        Some(match self {
            Self::Bank => (NpcRole::Banker, "bank", npcs::BANKER_RANGE),
            Self::Balance => (NpcRole::Banker, "balance", npcs::BANKER_RANGE),
            Self::Rest => (NpcRole::Innkeeper, "rest", inn_temple::INN_TEMPLE_RANGE),
            Self::Recover => (NpcRole::Priest, "recover", inn_temple::INN_TEMPLE_RANGE),
            Self::LoseEssence => (NpcRole::Priest, "remove", inn_temple::INN_TEMPLE_RANGE),
            Self::HearTax => (NpcRole::TaxCollector, "tax", taxes::COLLECTOR_RANGE),
            Self::PayTax => (NpcRole::TaxCollector, "pay tax", taxes::COLLECTOR_RANGE),
            Self::Exchange => (
                NpcRole::ExchangeBroker,
                "exchange",
                exchange::EXCHANGE_RANGE,
            ),
            Self::Evidence => (NpcRole::GuildOfficer, "evidence", law::EVIDENCE_RANGE),
            Self::Repair => (NpcRole::Blacksmith, "repair", repairs::BLACKSMITH_RANGE),
            Self::Stable => (NpcRole::Stablemaster, "stable", stables::STABLEMASTER_RANGE),
            Self::Claim => (NpcRole::Stablemaster, "claim", stables::STABLEMASTER_RANGE),
            _ => return None,
        })
    }
}

/// The acts on a menu, in order, each with whether it can be done now.
type Offers = Vec<(Act, bool)>;

/// `offers` as the lines of a menu, those that `label` has something to call.
fn lines<T>(
    offers: &Offers,
    label: impl Fn(&'static str, Option<u32>) -> Option<T>,
) -> Vec<MenuEntry<T>> {
    let line = |&(offered, ready): &(Act, bool)| {
        let &(_, text, cliloc) = ACTS.iter().find(|&&(act, ..)| act == offered)?;
        Some(MenuEntry {
            index: offered.index(),
            label: label(text, cliloc)?,
            ready,
        })
    };
    offers.iter().filter_map(line).collect()
}

impl ShardState {
    /// `0xBF` `0x13`: the client asks for the menu of what its player points at. With nothing to
    /// offer there is no menu.
    pub(crate) async fn handle_menu_request(&mut self, session: SessionId, serial: Serial) {
        let offers = self.offers(session, serial);
        let in_words = self
            .sessions
            .get(&session)
            .is_some_and(|state| state.capabilities.contains(Capabilities::MENU_TEXT));
        let menu = if in_words {
            let entries = lines(&offers, |text, _| Some(text.to_string()));
            (!entries.is_empty()).then_some(ServerPacket::TextMenu(Menu { serial, entries }))
        } else {
            let entries = lines(&offers, |_, cliloc| cliloc);
            (!entries.is_empty()).then_some(ServerPacket::Menu(Menu { serial, entries }))
        };
        if let Some(menu) = menu {
            self.send_packet(session, menu).await;
        }
    }

    /// `0xBF` `0x15`: the player picked the act numbered `index` from the menu of `serial`.
    pub(crate) async fn handle_menu_pick(
        &mut self,
        session: SessionId,
        serial: Serial,
        index: u16,
    ) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        let offers = self.offers(session, serial);
        let picked = offers.iter().find(|(act, _)| act.index() == index);
        let Some(&(act, true)) = picked else {
            self.tell(session, NOT_NOW).await;
            return;
        };
        if act.is_a_deed() && self.refuse_the_fallen(session).await {
            return;
        }
        self.carry_out(session, own, serial, act).await;
    }

    /// What the player of `session` can do with `serial`; nothing with what it does not see.
    fn offers(&self, session: SessionId, serial: Serial) -> Offers {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return Vec::new();
        };
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return Vec::new();
        };
        let mut offers = if serial.is_item() {
            if !self.sees_item(session, serial) {
                return Vec::new();
            }
            self.item_offers(&me, serial)
        } else {
            match self.visible_to(session, serial) {
                Some(_) if serial == own => self.own_offers(&me),
                Some((_, seen)) => self.mobile_offers(&me, &seen),
                None => return Vec::new(),
            }
        };
        if self.world.dead(own).is_some() {
            offers.retain(|&(act, _)| act == Act::Paperdoll);
        }
        offers
    }

    /// What a player can do with an item it sees.
    fn item_offers(&self, me: &MobileSnapshot, item: Serial) -> Offers {
        let own = me.serial;
        let mut offers = Offers::new();
        let Ok(graphic) = self.world.item_graphic(item) else {
            return offers;
        };
        let root = self.world.item_root(item);
        let within_reach = self.reach(me, item).is_ok();
        if self.world.essence_drop(item).is_some() {
            offers.push((Act::Absorb, within_reach));
        } else if self.world.fragment_stone(item).is_some() {
            offers.push((Act::ReadPast, within_reach));
        } else if containers::gump_of(graphic).is_some() {
            offers.push((Act::Open, self.reachable_container(own, item).is_some()));
        } else {
            let name = self.world.entity_name(item).unwrap_or_default();
            let act = uses::use_of(graphic, &name).map(|what| match what {
                ItemUse::Food(_) => Act::Eat,
                ItemUse::Potion(
                    Potion::Heal | Potion::Refresh | Potion::Cure(_) | Potion::Poison(_),
                )
                | ItemUse::Alchemy(_) => Act::Drink,
                _ => Act::Use,
            });
            if let Some(act) = act {
                offers.push((act, self.usable_graphic(own, item).is_some()));
            }
        }
        let worn = self.world.worn_items(own).unwrap_or_default();
        if let Some(worn) = worn.iter().find(|worn| worn.serial == item) {
            if is_dress(worn.layer) {
                offers.push((Act::TakeOff, true));
            }
        } else if !self.world.stays_put(item) {
            if let Some(layer) = self.dress_layer(item, graphic) {
                let free = worn.iter().all(|worn| worn.layer != layer);
                offers.push((Act::Wear, free && within_reach));
            }
            let mine = matches!(root, Ok(ItemRoot::Worn { mobile, .. }) if mobile == own)
                && self.in_bank(item).is_none();
            let someone_elses = matches!(self.reach(me, item), Err(LiftRejectReason::NotYours));
            if !mine && !someone_elses {
                offers.push((Act::Take, within_reach));
            }
        }
        let place = match root {
            Ok(ItemRoot::Ground { pos, .. }) => pos,
            _ => me.pos,
        };
        let near = me.pos.chebyshev_distance(place) <= SCRUTINIZE_MAX_RANGE;
        offers.push((Act::Examine, near));
        offers
    }

    /// The layer `item` is worn on, by its tile data; `None` without it, or for what is no dress.
    fn dress_layer(&self, item: Serial, graphic: u16) -> Option<Layer> {
        let tiles = self.config.terrain.as_deref()?.tiledata();
        let raw = tiles.static_tile(graphic)?.quality;
        let layer = self.wear_layer(item, raw).ok()?;
        is_dress(layer).then_some(layer)
    }

    /// What a player can do with itself.
    fn own_offers(&self, me: &MobileSnapshot) -> Offers {
        let mut offers = Offers::new();
        if self.world.mount_of(me.serial).is_some() {
            offers.push((Act::Dismount, true));
        }
        if self.worn_backpack(me.serial).is_some() {
            offers.push((Act::Backpack, true));
        }
        if has_paperdoll(me.body) {
            offers.push((Act::Paperdoll, true));
        }
        if self.parties.of(me.serial).is_some() {
            offers.push((Act::LeaveParty, true));
        }
        offers
    }

    /// What a player can do with another mobile it sees.
    fn mobile_offers(&self, me: &MobileSnapshot, it: &MobileSnapshot) -> Offers {
        let (own, serial) = (me.serial, it.serial);
        let away = me.pos.chebyshev_distance(it.pos);
        let made_out = self.makes_out(own, it);
        let mut offers = Offers::new();
        let mut fair_game = !made_out;
        if made_out {
            if let Some(npc) = npcs::rule_of(&self.world, &self.config.npcs, serial) {
                offers.extend(self.npc_offers(me, serial, npc, away));
            } else if self.world.controlled_by(serial) == Some(own) {
                offers.extend(self.pet_offers(me, it, away));
            } else if self.world.creature(serial).is_some() {
                if let Some(min) = taming::min_skill(it.body)
                    && self.world.controlled_by(serial).is_none()
                    && !taming::no_chance(
                        gains::effective(&self.world, own, taming::ANIMAL_TAMING),
                        min,
                    )
                {
                    offers.push((Act::Tame, away <= taming::START_RANGE));
                }
                if packs::is_pack_animal(it.body) && self.is_led_by(own, serial) {
                    offers.push((Act::AnimalPack, self.carries_for(own, serial)));
                }
            }
            if has_paperdoll(it.body) {
                offers.push((Act::Paperdoll, true));
            }
            offers.extend(self.party_offers(own, serial));
            let notoriety = self.notoriety_for(Some(own), serial);
            // The menu leads nobody into a crime: that is still one war mode away.
            let innocent = matches!(
                notoriety,
                Notoriety::Innocent | Notoriety::Ally | Notoriety::Invulnerable
            );
            fair_game = !innocent && self.world.controlled_by(serial) != Some(own);
        }
        if fair_game && self.world.dead(serial).is_none() && self.world.downed(serial).is_none() {
            offers.push((Act::Attack, true));
            if made_out && self.world.creature(serial).is_some() {
                offers.push((Act::Taunt, away <= TAUNT_RANGE));
            }
            offers.push((Act::Grapple, away <= 1));
            offers.push((Act::Shove, away <= 1));
        }
        offers.push((Act::Examine, away <= SCRUTINIZE_MAX_RANGE));
        offers
    }

    /// What a player can ask of somebody the shard plays.
    fn npc_offers(
        &self,
        me: &MobileSnapshot,
        serial: Serial,
        npc: &npcs::NpcSpawn,
        away: u16,
    ) -> Offers {
        let explorer = self.world.is_explorer(me.serial);
        let acts: &[Act] = match npc.role {
            Some(NpcRole::Banker) => &[Act::Bank, Act::Balance],
            Some(NpcRole::Innkeeper) if explorer => &[Act::Rest],
            Some(NpcRole::Priest) if explorer => &[Act::Recover, Act::LoseEssence],
            Some(NpcRole::TaxCollector) if explorer => &[Act::HearTax, Act::PayTax],
            Some(NpcRole::ExchangeBroker) => &[Act::Exchange],
            Some(NpcRole::GuildOfficer) => &[Act::Evidence],
            Some(NpcRole::Blacksmith) => &[Act::Repair],
            Some(NpcRole::Stablemaster) => &[Act::Stable, Act::Claim],
            _ => &[],
        };
        let mut offers = Offers::new();
        for &act in acts {
            // Asked aloud, the nearest of them answers, so only that one is asked from a menu.
            let answers = act.asked_of().is_some_and(|(role, _, range)| {
                npcs::near(
                    &self.world,
                    &self.config.npcs,
                    role,
                    me.facet,
                    me.pos,
                    range,
                )
                .first()
                    == Some(&serial)
            });
            offers.push((act, answers));
        }
        if npc.role == Some(NpcRole::Vendor) {
            let near = away <= vendors::VENDOR_RANGE;
            if !npc.sells.is_empty() {
                offers.push((Act::Buy, near));
            }
            if !npc.buys.is_empty() {
                offers.push((Act::Sell, near));
            }
        }
        let teller = self.nearest_townsperson(me.serial);
        if teller.is_some_and(|(teller, _)| teller == serial) {
            offers.push((Act::News, true));
        }
        offers
    }

    /// What a player can do with its own pet.
    fn pet_offers(&self, me: &MobileSnapshot, it: &MobileSnapshot, away: u16) -> Offers {
        let hears = self.pets_hearing(me.serial, None).contains(&it.serial);
        let mut offers = Offers::new();
        if mount_item(it.body).is_some() {
            let on_foot = self.world.mount_of(me.serial).is_none();
            offers.push((Act::Mount, on_foot && away <= mounts::MOUNT_RANGE));
        }
        if packs::is_pack_animal(it.body) {
            offers.push((Act::AnimalPack, self.carries_for(me.serial, it.serial)));
        }
        for act in [
            Act::Follow,
            Act::Guard,
            Act::Kill,
            Act::Stay,
            Act::Stop,
            Act::Release,
        ] {
            offers.push((act, hears));
        }
        offers
    }

    /// What a player can do about its party with `other`.
    fn party_offers(&self, own: Serial, other: Serial) -> Offers {
        if !self.serial_to_session.contains_key(&other) || self.world.dead(other).is_some() {
            return Offers::new();
        }
        let leads = self.parties.leads(own);
        if self.parties.together(own, other) {
            return if leads {
                vec![(Act::Expel, true)]
            } else {
                Offers::new()
            };
        }
        if self.parties.of(other).is_none() && (leads || self.parties.of(own).is_none()) {
            return vec![(Act::Invite, true)];
        }
        Offers::new()
    }

    /// Has `own` do `act` to `serial`, as the double click, the word or the target that does it.
    async fn carry_out(&mut self, session: SessionId, own: Serial, serial: Serial, act: Act) {
        let picked = Picked::Object(serial);
        match act {
            Act::Open
            | Act::Eat
            | Act::Drink
            | Act::Use
            | Act::Absorb
            | Act::ReadPast
            | Act::Mount
            | Act::Dismount => self.handle_double_click(session, serial, false).await,
            Act::AnimalPack => {
                self.try_open_pack(session, own, serial).await;
            }
            Act::Backpack => {
                if let Some(pack) = self.worn_backpack(own) {
                    self.open_container(session, pack).await;
                }
            }
            Act::Paperdoll => self.open_paperdoll(session, serial).await,
            Act::Take | Act::TakeOff | Act::Wear => {
                self.take_or_wear(session, own, serial, act).await;
            }
            Act::Examine => self.scrutinize_target_pick(session, picked).await,
            Act::Attack => self.handle_attack_request(session, serial).await,
            Act::Taunt => self.taunt_target_pick(session, picked).await,
            Act::Grapple => self.grapple_target_pick(session, picked).await,
            Act::Shove => self.shove_target_pick(session, None, picked).await,
            Act::Tame => self.tame_target(session, picked).await,
            Act::Follow => self.order_pet(own, serial, PetOrder::Follow(own)),
            Act::Guard => self.order_pet(own, serial, PetOrder::Guard),
            Act::Stay => self.order_pet(own, serial, PetOrder::Stay),
            Act::Stop => self.order_pet(own, serial, PetOrder::Stop),
            Act::Kill => {
                let purpose = Purpose::PetOrder {
                    attack: true,
                    pet: Some(serial),
                };
                self.ask_target(session, purpose, TargetFlags::Harmful, false)
                    .await;
            }
            Act::Release => self.release_pets(own, vec![serial]).await,
            Act::Invite => self.party_invite_target(session, picked).await,
            Act::Expel => {
                self.handle_party_request(session, PartyRequest::Remove(serial))
                    .await;
            }
            Act::LeaveParty => {
                self.handle_party_request(session, PartyRequest::Remove(own))
                    .await;
            }
            Act::Buy => self.offer_wares(session, own, serial).await,
            Act::Sell => self.offer_to_buy(session, own, serial).await,
            Act::News => self.hear_news(own, "news").await,
            Act::Bank
            | Act::Balance
            | Act::Rest
            | Act::Recover
            | Act::LoseEssence
            | Act::HearTax
            | Act::PayTax
            | Act::Exchange
            | Act::Evidence
            | Act::Repair
            | Act::Stable
            | Act::Claim => {
                if let Some((role, word, _)) = act.asked_of() {
                    self.ask_of(session, own, role, word).await;
                }
            }
        }
    }

    /// Has whoever of `role` is nearest hear `word` from `own`, which is not said aloud.
    async fn ask_of(&mut self, session: SessionId, own: Serial, role: NpcRole, word: &str) {
        match role {
            NpcRole::Banker => self.hear(session, own, word).await,
            NpcRole::Innkeeper => self.hear_innkeeper(own, word).await,
            NpcRole::Priest => self.hear_priest(own, word).await,
            NpcRole::TaxCollector => self.hear_collector(own, word).await,
            NpcRole::ExchangeBroker => self.hear_exchange(own, word).await,
            NpcRole::GuildOfficer => self.hear_evidence(session, own, word).await,
            NpcRole::Blacksmith => self.hear_blacksmith(session, own, word).await,
            NpcRole::Stablemaster => self.hear_stablemaster(session, own, word).await,
            NpcRole::Vendor | NpcRole::Healer => {}
        }
    }

    fn order_pet(&mut self, master: Serial, pet: Serial, order: PetOrder) {
        let _ = self.apply_command(GameCommand::OrderPet { master, pet, order });
    }

    /// Lifts `item` and at once puts it where `act` says, as a drag does in two steps.
    /// The client did not lift it, so it is told that the item is gone before it is told where it
    /// went.
    async fn take_or_wear(&mut self, session: SessionId, own: Serial, item: Serial, act: Act) {
        if self.world.held_item(own).is_some() {
            self.tell(session, HANDS_FULL).await;
            return;
        }
        let layer = self
            .world
            .item_graphic(item)
            .ok()
            .and_then(|graphic| self.dress_layer(item, graphic));
        let amount = self.world.item_stack(item).map_or(1, |stack| stack.amount);
        self.lift(session, item, amount.max(1)).await;
        if self.world.held_item(own) != Some(item) {
            return;
        }
        self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
            .await;
        match layer.filter(|_| act == Act::Wear) {
            Some(layer) => self.wear_held(session, item, layer.to_wire(), own).await,
            None => {
                let anywhere = Point3D::new(0, 0, 0);
                self.drop_held(session, item, anywhere, own).await;
            }
        }
    }
}

/// Whether a player puts on and takes off what is worn on `layer`.
const fn is_dress(layer: Layer) -> bool {
    !matches!(
        layer,
        Layer::Hair
            | Layer::FacialHair
            | Layer::Backpack
            | Layer::Mount
            | Layer::Bank
            | Layer::ShopBuy
            | Layer::ShopResale
            | Layer::ShopSell
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_act_has_a_number_of_its_own() {
        for (place, &(act, text, _)) in ACTS.iter().enumerate() {
            assert_eq!(usize::from(act.index()), place + 1, "{text}");
        }
    }
}
