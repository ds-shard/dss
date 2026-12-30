//! Context menus (`0xBF` `0x13` to `0x15`, RFC-0010 §3): what a player can do with what it points
//! at, and doing it.
//!
//! A menu is a list of [`Act`]s, worked out from the world when it is asked for and again when one
//! is picked, so a pick does nothing that was not on offer at that moment. An act is no new power.
//! What one asks of somebody, of a pet or of the shard is a [`Request`] of the one pointed at
//! (RFC-0052); the rest goes to the system that does it for a double click, a drag or a target. The
//! menu only says that it can be done, to who did not know the word.
//!
//! An act that waits only for the player to come nearer, or to have a hand free, is on the menu in
//! grey. What its character could not tell is not on it: a shape in the dark (`senses.rs`) offers
//! what any shape does.
//!
//! To a client that draws them in words the menu also hints which act one key does. That one never
//! spends, hurts or breaks a law ([`Act::is_harmless`]), but for striking at whoever is after the
//! player.

use uo_ecsr::{
    CORPSE_GRAPHIC, ItemRoot, MobileSnapshot, PortalKind, SCRUTINIZE_MAX_RANGE, TAUNT_RANGE,
    Temper, mount_item,
};
use uo_net::SessionId;
use uo_protocol::{Hint, LiftRejectReason, Menu, MenuEntry, PartyRequest, ServerPacket};
use uo_types::{Capabilities, Layer, Notoriety, Point3D, Serial};

use crate::ITEM_REACH;
use crate::food::Potion;
use crate::harvest::{self, Resource};
use crate::npcs::NpcRole;
use crate::pets::Spoken;
use crate::requests::{Request, Want};
use crate::state::ShardState;
use crate::status::has_paperdoll;
use crate::targeting::Picked;
use crate::uses::{self, ItemUse};
use crate::windows::Window;
use crate::{containers, doors, gains, guards, healing, mounts, npcs, packs, taming};

/// What a player reads when it picks what is there no more, or in grey.
const NOT_NOW: &str = "Agora não dá para fazer isso.";
/// What a player reads when it would take something with something else in its hand.
pub(crate) const HANDS_FULL: &str = "Você já está segurando alguma coisa.";

/// What a player reads who would strike a vein with no pickaxe.
const NO_PICK: &str = "Você precisa de uma picareta ou de uma pá na mochila.";
/// How many containers deep in the backpack a tool or a bandage is still at hand.
const POCKETS: usize = 3;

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
        pub(crate) const ACTS: &[(Act, &str, Option<u32>)] = &[
            $((Act::$act, $text, acts!(@cliloc $($cliloc)?)),)+
        ];
    };
    (@cliloc $cliloc:literal) => { Some($cliloc) };
    (@cliloc) => { None };
}

acts! {
    /// Looks into a container.
    Open: "Abrir", 3_000_362;
    /// Eats food.
    Eat: "Comer", 3_006_135;
    /// Drinks a potion or a draught.
    Drink: "Beber";
    /// Uses a tool, a bandage, ore or ingots.
    Use: "Usar";
    /// Absorbs an essence that lies where its creature fell.
    Absorb: "Absorver";
    /// Reads what a fragment stone holds of the past.
    ReadPast: "Ler o passado (gasta uma carga)";
    /// Puts something that lies there, or in an open container, into the backpack.
    Take: "Pegar";
    /// Takes off something worn, into the backpack.
    TakeOff: "Tirar";
    /// Wears or wields something.
    Wear: "Vestir ou empunhar";
    /// Looks at something closely (`Scrutinize`, RFC-0041 §3).
    Examine: "Examinar", 3_000_098;
    /// Opens a person's paperdoll.
    Paperdoll: "Ver", 3_006_123;
    /// Opens the player's own backpack.
    Backpack: "Abrir a mochila", 3_006_145;
    /// Gets off the mount.
    Dismount: "Descer da montaria";
    /// Rides one's own mount.
    Mount: "Montar";
    /// Opens the pack of a pack animal.
    AnimalPack: "Abrir a carga", 3_006_145;
    /// Fights somebody.
    Attack: "Atacar";
    /// Taunts a creature into fighting the player.
    Taunt: "Provocar";
    /// Takes hold of somebody.
    Grapple: "Agarrar";
    /// Pushes somebody away.
    Shove: "Empurrar";
    /// Begins to tame an animal.
    Tame: "Domar", 3_006_130;
    /// Orders a pet to follow its master.
    Follow: "Me siga", 3_006_108;
    /// Orders a pet to guard its master.
    Guard: "Me proteja", 3_006_107;
    /// Orders a pet to attack whom the player picks next.
    Kill: "Atacar alguém...", 3_006_111;
    /// Orders a pet to stay where it is.
    Stay: "Fique aqui", 3_006_114;
    /// Orders a pet to stop what it does.
    Stop: "Pare", 3_006_112;
    /// Sets a pet free.
    Release: "Libertar para sempre", 3_006_118;
    /// Invites a player to the party.
    Invite: "Convidar para o grupo", 3_000_197;
    /// Puts a player out of the party one leads.
    Expel: "Tirar do grupo", 3_000_198;
    /// Leaves the party.
    LeaveParty: "Sair do grupo";
    /// Sees what a vendor sells.
    Buy: "Comprar", 3_006_103;
    /// Sells to a vendor.
    Sell: "Vender", 3_006_104;
    /// Opens the bank box.
    Bank: "Abrir o banco", 3_006_105;
    /// Hears how much gold is in the bank box.
    Balance: "Perguntar o saldo";
    /// Rests with an innkeeper.
    Rest: "Descansar";
    /// Has a priest mend a knockout.
    Recover: "Pagar para recuperar a alma";
    /// Hears what a priest takes to mend a knockout.
    PriceToRecover: "Perguntar quanto custa recuperar a alma";
    /// Hears what a priest takes to remove an essence.
    LoseEssence: "Perguntar sobre tirar uma essência";
    /// Hears what one owes the Crown.
    HearTax: "Perguntar quanto devo";
    /// Pays the Crown.
    PayTax: "Pagar o imposto";
    /// Changes magic stones into gold.
    Exchange: "Trocar pedras mágicas por ouro";
    /// Hears what magic stones are worth.
    PriceOfStones: "Perguntar quanto valem minhas pedras";
    /// Hands in evidence of a crime.
    Evidence: "Entregar uma prova...";
    /// Has a blacksmith mend metal gear.
    Repair: "Consertar algo...";
    /// Leaves a pet with a stablemaster.
    Stable: "Guardar um animal...", 3_006_126;
    /// Hears what a stablemaster takes to keep a pet.
    PriceToStable: "Perguntar quanto custa a estadia";
    /// Takes one's pets back from a stablemaster.
    Claim: "Buscar meus animais", 3_006_127;
    /// Hears a townsperson's news (RFC-0038 §8).
    News: "Perguntar as novidades", 3_006_146;
    /// Hears what somebody the shard plays does for people.
    Help: "Perguntar o que faz";
    /// Offers magic stones to the monument that opens a rift.
    Offer: "Oferecer pedras mágicas";
    /// Hears what the monument takes.
    PriceToOffer: "Ouvir o que pede";
    /// Sees the hours of the Labyrinth.
    Hours: "Ver os horários do Labirinto";
    /// Sees how one stands as an explorer.
    Progress: "Ver meu progresso";
    /// Reads one's bestiary.
    Bestiary: "Ver meu bestiário";
    /// Reads of the dead of one's account.
    Epitaphs: "Ver meus mortos";
    /// Reads the tales one was told.
    Tales: "Ver o que me contaram";
    /// Walks into the portal that stands open on the player's own tile.
    Enter: "Entrar";
    /// Puts down at one's feet something out of the backpack.
    LayDown: "Largar no chão";
    /// Throws something where the player picks next.
    Throw: "Arremessar...";
    /// Bandages somebody hurt, or who lies knocked out, or oneself.
    Bandage: "Enfaixar";
    /// Strikes a vein or a barrier with a pickaxe.
    Mine: "Golpear com a picareta";
    /// Shuts an open door.
    Close: "Fechar";
    /// Empties a corpse or a container into the backpack (`take_all.rs`).
    TakeAll: "Pegar tudo";
}

impl Act {
    /// Its number on the wire: from 1, by its place in [`ACTS`].
    pub(crate) fn index(self) -> u16 {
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

    /// Whether one key may do it with no second thought: it uses nothing up, costs nothing, hurts
    /// nobody, breaks no law and undoes nothing. What asks for a target first is that far harmless.
    const fn is_harmless(self) -> bool {
        match self {
            Self::Open
            | Self::Close
            | Self::Use
            | Self::Take
            | Self::TakeOff
            | Self::Wear
            | Self::Examine
            | Self::Paperdoll
            | Self::Backpack
            | Self::Dismount
            | Self::Mount
            | Self::AnimalPack
            | Self::Follow
            | Self::Guard
            | Self::Kill
            | Self::Stay
            | Self::Stop
            | Self::Invite
            | Self::Buy
            | Self::Sell
            | Self::Bank
            | Self::Balance
            | Self::Rest
            | Self::PriceToRecover
            | Self::LoseEssence
            | Self::HearTax
            | Self::PriceOfStones
            | Self::Evidence
            | Self::Repair
            | Self::PriceToStable
            | Self::Claim
            | Self::News
            | Self::Help
            | Self::PriceToOffer
            | Self::Hours
            | Self::Progress
            | Self::Bestiary
            | Self::Epitaphs
            | Self::Tales
            | Self::Enter
            | Self::Mine => true,
            Self::Eat
            | Self::Drink
            | Self::Absorb
            | Self::ReadPast
            | Self::Attack
            | Self::Taunt
            | Self::Grapple
            | Self::Shove
            | Self::Tame
            | Self::Release
            | Self::Expel
            | Self::LeaveParty
            | Self::Recover
            | Self::PayTax
            | Self::Exchange
            | Self::Stable
            | Self::Offer
            | Self::LayDown
            | Self::Throw
            | Self::Bandage
            | Self::TakeAll => false,
        }
    }

    /// Whether whoever it is done to may take it as an attack.
    const fn is_hostile(self) -> bool {
        matches!(
            self,
            Self::Attack | Self::Taunt | Self::Grapple | Self::Shove
        )
    }

    /// How near one must stand to do it, in tiles, when that is what matters.
    fn reach(self) -> Option<u16> {
        match self {
            Self::Open => Some(containers::REACH),
            Self::Close => Some(doors::REACH),
            Self::Eat | Self::Drink | Self::Use => Some(uses::USE_REACH),
            Self::Absorb
            | Self::ReadPast
            | Self::Take
            | Self::TakeAll
            | Self::Wear
            | Self::AnimalPack => Some(ITEM_REACH),
            Self::Examine => Some(SCRUTINIZE_MAX_RANGE),
            Self::Mount => Some(mounts::MOUNT_RANGE),
            Self::Taunt => Some(TAUNT_RANGE),
            // A big body reaches farther than this, and none less.
            Self::Grapple | Self::Shove | Self::Throw => Some(1),
            Self::Tame => Some(taming::START_RANGE),
            Self::Bandage => Some(healing::BANDAGE_RANGE),
            Self::Mine => Some(Resource::Ore.definition().max_range),
            Self::Enter => Some(0),
            _ => self.request().and_then(|request| request.reach()),
        }
    }

    /// What it asks for, when it is one of the things a player also says aloud (RFC-0052).
    pub(crate) const fn request(self) -> Option<Request> {
        Some(match self {
            Self::Follow => told(Spoken::FollowMe),
            Self::Guard => told(Spoken::Guard),
            Self::Kill => told(Spoken::Attack),
            Self::Stay => told(Spoken::Stay),
            Self::Stop => told(Spoken::Stop),
            Self::Release => told(Spoken::Release),
            Self::Buy => Request::Buy,
            Self::Sell => Request::Sell,
            Self::Bank => Request::OpenBank,
            Self::Balance => Request::TellBalance,
            Self::Rest => Request::Rest,
            Self::Recover => Request::Recover(Want::Deal),
            Self::PriceToRecover => Request::Recover(Want::Price),
            Self::LoseEssence => Request::Remove(None),
            Self::HearTax => Request::Tax(Want::Price),
            Self::PayTax => Request::Tax(Want::Deal),
            Self::Exchange => Request::Exchange(Want::Deal),
            Self::PriceOfStones => Request::Exchange(Want::Price),
            Self::Evidence => Request::Accuse,
            Self::Repair => Request::Repair,
            Self::Stable => Request::Stable(Want::Deal),
            Self::PriceToStable => Request::Stable(Want::Price),
            Self::Claim => Request::Claim { named: None },
            Self::News => Request::News,
            Self::Help => Request::Help,
            Self::Offer => Request::Offer(Want::Deal),
            Self::PriceToOffer => Request::Offer(Want::Price),
            Self::Hours => Request::Show(Window::Labyrinth),
            Self::Progress => Request::Show(Window::Progress),
            Self::Bestiary => Request::Show(Window::Bestiary),
            Self::Epitaphs => Request::Show(Window::Epitaphs),
            Self::Tales => Request::Show(Window::Tales),
            _ => return None,
        })
    }
}

/// An order to the pet pointed at.
const fn told(order: Spoken) -> Request {
    Request::Order { named: None, order }
}

/// What may be asked of somebody the shard plays, in the order a menu lists it.
const SERVICES: [Act; 19] = [
    Act::Buy,
    Act::Sell,
    Act::Bank,
    Act::Balance,
    Act::Rest,
    Act::Recover,
    Act::PriceToRecover,
    Act::LoseEssence,
    Act::HearTax,
    Act::PayTax,
    Act::Exchange,
    Act::PriceOfStones,
    Act::Evidence,
    Act::Repair,
    Act::Stable,
    Act::PriceToStable,
    Act::Claim,
    Act::News,
    Act::Help,
];
/// What may be asked of a pet.
const ORDERS: [Act; 6] = [
    Act::Follow,
    Act::Guard,
    Act::Kill,
    Act::Stay,
    Act::Stop,
    Act::Release,
];
/// What the shard keeps for an explorer to read.
const RECORDS: [Act; 5] = [
    Act::Progress,
    Act::Hours,
    Act::Bestiary,
    Act::Tales,
    Act::Epitaphs,
];

/// Whether an act on a menu can be done now, and what it waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum When {
    Now,
    /// Once the player stands nearer; nothing else is in the way.
    Nearer,
    /// Once something else changes: a free hand, a foot on the ground.
    Later,
}

impl When {
    /// When `act` can be done with what is `away` tiles away, by whether it `can` be now.
    fn of(act: Act, can: bool, away: u16) -> Self {
        if can {
            Self::Now
        } else if act.reach().is_some_and(|reach| away > reach) {
            Self::Nearer
        } else {
            Self::Later
        }
    }
}

/// The acts on a menu, in order, each with when it can be done.
type Offers = Vec<(Act, When)>;

/// `offers` as the lines of a menu, those that `label` has something to call.
fn lines<T>(
    offers: &Offers,
    label: impl Fn(&'static str, Option<u32>) -> Option<T>,
    hint: impl Fn(Act, When) -> Hint,
) -> Vec<MenuEntry<T>> {
    let line = |&(offered, when): &(Act, When)| {
        let &(_, text, cliloc) = ACTS.iter().find(|&&(act, ..)| act == offered)?;
        Some(MenuEntry {
            index: offered.index(),
            label: label(text, cliloc)?,
            ready: when == When::Now,
            hint: hint(offered, when),
        })
    };
    offers.iter().filter_map(line).collect()
}

impl ShardState {
    /// `0xBF` `0x13`: the client asks for the menu of what its player points at. With nothing to
    /// offer there is no classic menu, and one in words is empty: its client asks before anybody
    /// clicks, and has to know.
    pub(crate) async fn handle_menu_request(&mut self, session: SessionId, serial: Serial) {
        let offers = self.offers(session, serial);
        let in_words = self
            .sessions
            .get(&session)
            .is_some_and(|state| state.capabilities.contains(Capabilities::MENU_TEXT));
        let menu = if in_words {
            let away = self.away_from(session, serial);
            let first = self.first_of(session, serial, &offers);
            let near = |act: Act| away.and(act.reach()).and_then(|near| near.try_into().ok());
            let hint = |act: Act, when: When| Hint {
                first: first == Some(act),
                hostile: act.is_hostile(),
                look: act == Act::Examine,
                // Nobody is sent to walk to what a walk does not help.
                reach: near(act).filter(|_| when != When::Later),
            };
            let entries = lines(&offers, |text, _| Some(text.to_string()), hint);
            Some(ServerPacket::TextMenu(Menu { serial, entries }))
        } else {
            let entries = lines(&offers, |_, cliloc| cliloc, |_, _| Hint::default());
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
        let place = usize::from(index).checked_sub(1);
        if let Some(&(act, ..)) = place.and_then(|place| ACTS.get(place))
            && let Some(request) = act.request()
        {
            // Whether anybody answers is not for a menu to say.
            self.ask(own, request, Some(serial)).await;
            return;
        }
        let offers = self.offers(session, serial);
        let picked = offers.iter().find(|(act, _)| act.index() == index);
        let Some(&(act, When::Now)) = picked else {
            // The step onto its tile already went through the portal.
            if index != Act::Enter.index() || !offers.is_empty() {
                self.tell(session, NOT_NOW).await;
            }
            return;
        };
        if act.is_a_deed() && self.refuse_the_fallen(session).await {
            return;
        }
        self.carry_out(session, own, serial, act).await;
    }

    /// How many tiles the player of `session` is from `serial`, or from what `serial` lies in;
    /// `None` of what somebody carries, and of itself.
    fn away_from(&self, session: SessionId, serial: Serial) -> Option<u16> {
        let own = *self.session_to_serial.get(&session)?;
        let me = self.world.mobile_snapshot(own).ok()?;
        let at = if serial.is_item() {
            match self.world.item_root(serial).ok()? {
                ItemRoot::Ground { pos, .. } => pos,
                _ => return None,
            }
        } else {
            let it = self.world.mobile_snapshot(serial).ok();
            it.filter(|it| it.serial != own)?.pos
        };
        Some(me.pos.chebyshev_distance(at))
    }

    /// Which of `offers` one key does with `serial`: a blow at a foe, or else the first harmless
    /// one that can be done, if need be after a walk.
    fn first_of(&self, session: SessionId, serial: Serial, offers: &Offers) -> Option<Act> {
        let own = *self.session_to_serial.get(&session)?;
        let offered = |act| offers.iter().any(|&(other, _)| other == act);
        if offered(Act::Attack) && self.is_after(own, serial) {
            return Some(Act::Attack);
        }
        let robs = offered(Act::Take) && self.taking_is_a_crime(own, serial);
        offers
            .iter()
            .filter(|&&(_, when)| when != When::Later)
            .map(|&(act, _)| act)
            .filter(|&act| act.is_harmless())
            // What lies there is picked up before it is worn.
            .filter(|&act| act != Act::Wear || !offered(Act::Take))
            .find(|&act| !matches!(act, Act::Take | Act::Wear) || !robs)
    }

    /// Whether `it` is a creature that `own` makes out, and that fights `own` or attacks on sight.
    /// A beast that grazes is no foe, though to strike it is no crime either.
    fn is_after(&self, own: Serial, it: Serial) -> bool {
        let Some(creature) = self.world.creature(it) else {
            return false;
        };
        let seen = self.world.mobile_snapshot(it);
        seen.is_ok_and(|seen| self.makes_out(own, &seen))
            && !guards::is_guard(&self.world, it)
            && self.world.controlled_by(it).is_none()
            && (creature.temper == Temper::Aggressive || self.world.combatant(it) == Some(own))
    }

    /// Whether lifting `item` from where it lies would make `own` a criminal.
    fn taking_is_a_crime(&self, own: Serial, item: Serial) -> bool {
        let Ok(inside) = self.world.contained_item(item) else {
            return false;
        };
        self.robbing_is_a_crime(own, inside.container)
    }

    /// Whether lifting anything out of `container` would make `own` a criminal.
    pub(crate) fn robbing_is_a_crime(&self, own: Serial, container: Serial) -> bool {
        let corpse = self.outermost_container(container);
        self.law
            .looting_is_a_crime(&self.world, &self.parties, own, corpse)
    }

    /// The first item of a graphic `wanted` takes that `own` has at hand: worn or wielded, or up
    /// to [`POCKETS`] containers deep in its backpack. Not what lies in the bank or in a trade.
    fn at_hand(&self, own: Serial, wanted: impl Fn(u16) -> bool) -> Option<Serial> {
        let is = |item: &Serial| {
            self.world.item_graphic(*item).is_ok_and(&wanted) && self.in_trade(*item).is_none()
        };
        let worn = self.world.worn_items(own).ok()?;
        let mut worn = worn.iter().filter(|it| it.layer != Layer::Bank);
        if let Some(it) = worn.find(|it| is(&it.serial)) {
            return Some(it.serial);
        }
        let inside = |bag: Serial| self.world.items_in_container(bag).unwrap_or_default();
        let mut deeper = inside(self.worn_backpack(own)?);
        for _ in 0..=POCKETS {
            if let Some(&found) = deeper.iter().find(|item| is(item)) {
                return Some(found);
            }
            deeper = deeper.into_iter().flat_map(inside).collect();
        }
        None
    }

    fn bandage_of(&self, own: Serial) -> Option<Serial> {
        self.at_hand(own, |graphic| {
            uses::use_of(graphic, "") == Some(ItemUse::Bandage)
        })
    }

    /// Bandaging `who`, `away` tiles away, if it is hurt and `own` has a bandage.
    fn bandage_offer(&self, own: Serial, who: Serial, away: u16) -> Option<(Act, When)> {
        let vitals = self.world.vitals_of(who).ok()?;
        let hurt = vitals.hits < vitals.hits_max
            || self.world.downed(who).is_some()
            || self.world.poison_of(who).is_some();
        let can = hurt && self.world.dead(who).is_none() && self.bandage_of(own).is_some();
        let near = away <= healing::BANDAGE_RANGE;
        can.then(|| (Act::Bandage, When::of(Act::Bandage, near, away)))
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
            offers.retain(|&(act, _)| {
                act == Act::Paperdoll || matches!(act.request(), Some(Request::Show(_)))
            });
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
        let place = match root {
            Ok(ItemRoot::Ground { pos, .. }) => pos,
            _ => me.pos,
        };
        let away = me.pos.chebyshev_distance(place);
        let at = |act: Act, can: bool| (act, When::of(act, can, away));
        if let Some(gate) = self.world.portal_gate(item) {
            if gate.open {
                offers.push(at(Act::Enter, away == 0));
            }
            if matches!(gate.kind, PortalKind::Blue | PortalKind::Red) {
                offers.push((Act::Hours, When::Now));
            }
        }
        if let Some(door) = self.world.door(item) {
            let act = if self.world.is_barrier(item) {
                Act::Open
            } else {
                Act::Close
            };
            let near = away <= doors::REACH
                && me.pos.z.abs_diff(door.at.z) < uo_data::rafdonia::STOREY.unsigned_abs();
            offers.push(at(act, near));
        }
        if self.vein(item).is_some() || self.world.is_barrier(item) {
            let near = away <= Resource::Ore.definition().max_range;
            offers.push(at(Act::Mine, near));
        }
        if self.world.essence_drop(item).is_some() {
            offers.push(at(Act::Absorb, within_reach));
        } else if self.world.fragment_stone(item).is_some() {
            offers.push(at(Act::ReadPast, within_reach));
        } else if containers::gump_of(graphic).is_some() {
            offers.push(at(Act::Open, self.reachable_container(own, item).is_some()));
            // From afar nobody can tell whether there is anything in it, and only a corpse is
            // worth the walk.
            let worth_a_walk = graphic == CORPSE_GRAPHIC
                && away > ITEM_REACH
                && !self.leads_into_a_crime(me, item);
            if worth_a_walk || !self.takeable_in(me, item).is_empty() {
                offers.push(at(Act::TakeAll, !worth_a_walk));
            }
        } else {
            let item_type = self
                .world
                .item_stack(item)
                .ok()
                .and_then(|stack| stack.item_type);
            let act = item_type
                .as_deref()
                .and_then(|kind| uses::use_of(graphic, kind))
                .map(|what| match what {
                    ItemUse::Food(_) => Act::Eat,
                    ItemUse::Potion(
                        Potion::Heal | Potion::Refresh | Potion::Cure(_) | Potion::Poison(_),
                    )
                    | ItemUse::Alchemy(_) => Act::Drink,
                    _ => Act::Use,
                });
            if let Some(act) = act {
                offers.push(at(act, self.usable_graphic(own, item).is_some()));
            }
        }
        if self.world.is_explorer(own) && self.is_the_monument(item) {
            for act in [Act::Offer, Act::PriceToOffer] {
                offers.push(at(act, self.by_the_monument(own, Some(item))));
            }
        }
        let worn = self.world.worn_items(own).unwrap_or_default();
        if let Some(worn) = worn.iter().find(|worn| worn.serial == item) {
            if is_dress(worn.layer) {
                offers.push((Act::TakeOff, When::Now));
            }
        } else if !self.world.stays_put(item) {
            let mine = matches!(root, Ok(ItemRoot::Worn { mobile, .. }) if mobile == own)
                && self.in_bank(item).is_none();
            let someone_elses = matches!(self.reach(me, item), Err(LiftRejectReason::NotYours));
            if let Some(layer) = self.dress_layer(item, graphic).filter(|_| !someone_elses) {
                let free = worn.iter().all(|worn| worn.layer != layer);
                offers.push(if free {
                    at(Act::Wear, within_reach)
                } else {
                    (Act::Wear, When::Later)
                });
            }
            if !mine && !someone_elses {
                offers.push(at(Act::Take, within_reach));
            }
            let weight = self.world.physical_weight(item);
            let light = weight.is_ok_and(|weight| weight <= self.world.throw_capacity(own));
            if mine && self.in_trade(item).is_none() {
                offers.push((Act::LayDown, When::Now));
                if light {
                    offers.push((Act::Throw, When::Now));
                }
            } else if matches!(root, Ok(ItemRoot::Ground { .. }))
                && light
                && !someone_elses
                && !self.taking_is_a_crime(own, item)
            {
                let near = away <= self.world.body_scale(own).melee_reach();
                offers.push(at(Act::Throw, near));
            }
        }
        offers.push(at(Act::Examine, away <= SCRUTINIZE_MAX_RANGE));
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
            offers.push((Act::Dismount, When::Now));
        }
        if self.worn_backpack(me.serial).is_some() {
            offers.push((Act::Backpack, When::Now));
        }
        if has_paperdoll(me.body) {
            offers.push((Act::Paperdoll, When::Now));
        }
        offers.extend(self.bandage_offer(me.serial, me.serial, 0));
        if self.parties.of(me.serial).is_some() {
            offers.push((Act::LeaveParty, When::Now));
        }
        if self.world.is_explorer(me.serial) {
            offers.extend(RECORDS.map(|act| (act, When::Now)));
        }
        offers
    }

    /// What a player can do with another mobile it sees.
    fn mobile_offers(&self, me: &MobileSnapshot, it: &MobileSnapshot) -> Offers {
        let (own, serial) = (me.serial, it.serial);
        let away = me.pos.chebyshev_distance(it.pos);
        let at = |act: Act, can: bool| (act, When::of(act, can, away));
        let made_out = self.makes_out(own, it);
        let mut offers = Offers::new();
        let mut fair_game = !made_out;
        if made_out {
            if let Some(npc) = npcs::rule_of(&self.world, &self.config.npcs, serial) {
                offers.extend(self.npc_offers(own, serial, npc, away));
            } else if self.world.controlled_by(serial) == Some(own) {
                offers.extend(self.pet_offers(me, it, away));
            } else if self.world.creature(serial).is_some() {
                if let Some(min) = taming::min_skill(it.body)
                    && self.world.controlled_by(serial).is_none()
                    && !taming::no_chance(
                        gains::effective(
                            &self.config.content.skills,
                            &self.world,
                            own,
                            taming::ANIMAL_TAMING,
                        ),
                        min,
                    )
                {
                    offers.push(at(Act::Tame, away <= taming::START_RANGE));
                }
                if packs::is_pack_animal(it.body) && self.is_led_by(own, serial) {
                    offers.push(at(Act::AnimalPack, self.carries_for(own, serial)));
                }
            }
            if has_paperdoll(it.body) {
                offers.push((Act::Paperdoll, When::Now));
            }
            offers.extend(self.bandage_offer(own, serial, away));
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
            offers.push((Act::Attack, When::Now));
            if made_out && self.world.creature(serial).is_some() {
                offers.push(at(Act::Taunt, away <= TAUNT_RANGE));
            }
            offers.push(at(Act::Grapple, away <= 1));
            offers.push(at(Act::Shove, away <= 1));
        }
        offers.push(at(Act::Examine, away <= SCRUTINIZE_MAX_RANGE));
        offers
    }

    /// What `own` can ask of somebody the shard plays.
    fn npc_offers(&self, own: Serial, serial: Serial, npc: &npcs::NpcSpawn, away: u16) -> Offers {
        let mut offers = Offers::new();
        for act in SERVICES {
            let Some(request) = act.request() else {
                continue;
            };
            // Who sells nothing says so when asked aloud; a menu need not list it.
            let has_wares = npc.role != Some(NpcRole::Vendor) || !npc.sells.is_empty();
            if self.does(serial, &request)
                && (!request.is_for_explorers() || self.world.is_explorer(own))
                && (act != Act::Buy || has_wares)
            {
                let answers = self.answers(own, &request, serial);
                offers.push((act, When::of(act, answers, away)));
            }
        }
        offers
    }

    /// What a player can do with its own pet.
    fn pet_offers(&self, me: &MobileSnapshot, it: &MobileSnapshot, away: u16) -> Offers {
        let at = |act: Act, can: bool| (act, When::of(act, can, away));
        let hears = self.pets_hearing(me.serial, None).contains(&it.serial);
        let mut offers = Offers::new();
        if mount_item(it.body).is_some() {
            let on_foot = self.world.mount_of(me.serial).is_none();
            offers.push(if on_foot {
                at(Act::Mount, away <= mounts::MOUNT_RANGE)
            } else {
                (Act::Mount, When::Later)
            });
        }
        if packs::is_pack_animal(it.body) {
            offers.push(at(Act::AnimalPack, self.carries_for(me.serial, it.serial)));
        }
        for act in ORDERS {
            offers.push(at(act, hears));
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
                vec![(Act::Expel, When::Now)]
            } else {
                Offers::new()
            };
        }
        if self.parties.of(other).is_none() && (leads || self.parties.of(own).is_none()) {
            return vec![(Act::Invite, When::Now)];
        }
        Offers::new()
    }

    /// Has `own` do `act` to `serial`, as the double click, the word or the target that does it.
    async fn carry_out(&mut self, session: SessionId, own: Serial, serial: Serial, act: Act) {
        let picked = Picked::Object(serial);
        match act {
            Act::Open
            | Act::Close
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
            Act::Take | Act::TakeOff | Act::Wear | Act::LayDown => {
                self.take_or_wear(session, own, serial, act).await;
            }
            Act::TakeAll => self.take_all(session, own, serial).await,
            Act::Examine => self.scrutinize_target_pick(session, picked).await,
            Act::Attack => {
                // Nobody strikes with its weapon lowered.
                if self.world.mobile_snapshot(own).is_ok_and(|me| !me.war_mode) {
                    self.handle_war_mode(session, true).await;
                }
                self.handle_attack_request(session, serial).await;
            }
            Act::Throw => self.throw_select_pick(session, picked).await,
            Act::Bandage => {
                if let Some(bandage) = self.bandage_of(own) {
                    self.reveal(own).await;
                    self.bandage_target(session, bandage, picked).await;
                }
            }
            Act::Mine => {
                let digs = |graphic| harvest::tool_of(graphic) == Some(Resource::Ore);
                let Some(tool) = self.at_hand(own, digs) else {
                    self.tell(session, NO_PICK).await;
                    return;
                };
                self.reveal(own).await;
                self.harvest_target(session, tool, Resource::Ore, picked)
                    .await;
            }
            Act::Enter => {
                // Whom a floor cast back stands where the next portal opens, and takes no step
                // onto it.
                if let Ok(me) = self.world.mobile_snapshot(own) {
                    let (mobiles, items) = (self.others_in_view(&me), self.items_in_view(&me));
                    self.take_portal(session, own, &me, &mobiles, &items).await;
                }
            }
            Act::Taunt => self.taunt_target_pick(session, picked).await,
            Act::Grapple => self.grapple_target_pick(session, picked).await,
            Act::Shove => self.shove_target_pick(session, None, picked).await,
            Act::Tame => self.tame_target(session, picked).await,
            Act::Invite => self.party_invite_target(session, picked).await,
            Act::Expel => {
                self.handle_party_request(session, PartyRequest::Remove(serial))
                    .await;
            }
            Act::LeaveParty => {
                self.handle_party_request(session, PartyRequest::Remove(own))
                    .await;
            }
            // What is asked for goes by `ask`, and never comes here.
            _ => debug_assert!(act.request().is_some(), "{act:?} does nothing"),
        }
    }

    /// Lifts `item` and at once puts it where `act` says, as a drag does in two steps.
    /// The client did not lift it, so it is told that the item is gone before it is told where it
    /// went.
    pub(crate) async fn take_or_wear(
        &mut self,
        session: SessionId,
        own: Serial,
        item: Serial,
        act: Act,
    ) {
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
            None if act == Act::LayDown => {
                let at = self.world.mobile_snapshot(own).map(|me| me.pos);
                self.drop_held(session, item, at.unwrap_or_default(), Serial::MINUS_ONE)
                    .await;
            }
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
