//! What a player asks for, however it asks (RFC-0052).
//!
//! A line said aloud and a button of a window only say which [`Request`] is made, and so does
//! whatever else a client may ask with. [`ShardState::ask`] is the one place that decides whether
//! anybody hears it: who does that, how near, and whether the one who asks is fit to. What the
//! service then costs and does is in the file of whoever gives it, which checks none of that.

use uo_types::Serial;

use crate::npcs::{self, NpcRole};
use crate::pets::Spoken;
use crate::physical_verbs::SpokenVerb;
use crate::state::ShardState;
use crate::windows::Window;
use crate::words::{self, Word};
use crate::{essences, exchange, gossip, guide, inn_temple, law, pets};
use crate::{physical_verbs, repairs, rift, stables, taxes, vendors};

/// Whether a player wants what it asks about, or only to know what it costs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Want {
    Price,
    Deal,
}

/// Something a player asks of the shard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Request {
    /// To see what the shard keeps of its explorer, or of the Labyrinth.
    Show(Window),
    /// To cast the essence it holds in `slot`, by its power number `active`.
    Cast { slot: usize, active: u8 },
    /// To do something with its own body.
    Perform(SpokenVerb),
    /// Its pets to obey: all of them in earshot, or the ones `named`.
    Order {
        named: Option<String>,
        order: Spoken,
    },
    /// A banker to open its bank box.
    OpenBank,
    /// A banker to tell the gold in it.
    TellBalance,
    /// A vendor to show its wares.
    Buy,
    /// A vendor to make an offer for what it carries.
    Sell,
    /// A guard or a guild officer to hear a charge.
    Accuse,
    /// The exchange broker to give gold for its magic stones.
    Exchange(Want),
    /// The priest to mend its soul.
    Recover(Want),
    /// The priest to take out the essence in this slot, or to tell which it could.
    Remove(Option<usize>),
    /// The blacksmith to mend its gear.
    Repair,
    /// The stablemaster to keep a pet.
    Stable(Want),
    /// The stablemaster to give back its pets, or the ones `named`.
    Claim { named: Option<String> },
    /// The innkeeper to give it a room.
    Rest,
    /// The Crown's collector to tell what it owes, or to take it.
    Tax(Want),
    /// The monument to take its offering.
    Offer(Want),
    /// The nearest of the townsfolk to tell a tale.
    News,
    /// Whoever keeps a post to say what it does.
    Help,
    /// The nearest of the townsfolk to tell where whoever `line` names is.
    Where { line: String },
}

/// Whoever or whatever does what is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keeper {
    /// The one who asks, its essences or its pets.
    Itself,
    /// Somebody the shard plays.
    Person(Serial),
    /// The monument by which a rift opens.
    Monument,
}

impl Request {
    /// What a line said aloud asks for: often nothing, now and then two things.
    pub(crate) fn said(text: &str) -> Vec<Self> {
        let says = |word| words::says(text, word);
        let asks = words::asks(text);
        // Whoever takes stones for a word tells its price at all but the plain order.
        let want = |word, of| match words::orders(text, word, of) {
            true => Want::Deal,
            false => Want::Price,
        };
        let mut asked = Vec::new();
        if says(Word::Bank) {
            asked.push(Self::OpenBank);
        }
        if says(Word::Balance) {
            asked.push(Self::TellBalance);
        }
        if says(Word::Buy) {
            asked.push(Self::Buy);
        }
        if let Some((slot, active)) = essences::parse_essence_speech(text) {
            asked.push(Self::Cast { slot, active });
        }
        if says(Word::Evidence) {
            asked.push(Self::Accuse);
        }
        if says(Word::Exchange) {
            asked.push(Self::Exchange(want(Word::Exchange, exchange::STONES)));
        }
        if says(Word::Sell) {
            asked.push(Self::Sell);
        }
        if let Some((named, order)) = pets::parse_order(text) {
            asked.push(Self::Order { named, order });
        }
        if let Some(verb) = physical_verbs::parse_speech(text) {
            asked.push(Self::Perform(verb));
        }
        if says(Word::Recover) {
            asked.push(Self::Recover(want(Word::Recover, inn_temple::SOUL)));
        } else if says(Word::Remove) {
            let slot = inn_temple::slot_said(text).filter(|_| !asks);
            asked.push(Self::Remove(slot));
        }
        if says(Word::Repair) {
            asked.push(Self::Repair);
        }
        if asks && (says(Word::Stable) || says(Word::Claim)) {
            asked.push(Self::Stable(Want::Price));
        } else if says(Word::Stable) {
            asked.push(Self::Stable(Want::Deal));
        } else if says(Word::Claim) {
            let named = stables::pet_named(text);
            asked.push(Self::Claim { named });
        }
        if says(Word::Rest) {
            asked.push(Self::Rest);
        }
        if says(Word::Tax) {
            asked.push(Self::Tax(want(Word::Pay, taxes::DUES)));
        }
        if says(Word::Offer) {
            asked.push(Self::Offer(want(Word::Offer, rift::OFFERED)));
        }
        if says(Word::News) {
            asked.push(Self::News);
        }
        if says(Word::Help) {
            asked.push(Self::Help);
        }
        if says(Word::Where) {
            let line = text.to_string();
            asked.push(Self::Where { line });
        }
        asked
    }

    /// How near whoever does it must be, in tiles; `None` for what the player does itself.
    pub(crate) const fn reach(&self) -> Option<u16> {
        Some(match self {
            Self::OpenBank | Self::TellBalance => npcs::BANKER_RANGE,
            Self::Buy | Self::Sell => vendors::VENDOR_RANGE,
            Self::Accuse => law::EVIDENCE_RANGE,
            Self::Exchange(_) => exchange::EXCHANGE_RANGE,
            Self::Recover(_) | Self::Remove(_) | Self::Rest => inn_temple::INN_TEMPLE_RANGE,
            Self::Repair => repairs::BLACKSMITH_RANGE,
            Self::Stable(_) | Self::Claim { .. } => stables::STABLEMASTER_RANGE,
            Self::Tax(_) => taxes::COLLECTOR_RANGE,
            Self::Offer(_) => rift::MONUMENT_RANGE,
            Self::News | Self::Where { .. } => gossip::NEWS_RANGE,
            Self::Help => guide::HELP_RANGE,
            Self::Order { .. } => pets::ORDER_RANGE,
            Self::Show(_) | Self::Cast { .. } | Self::Perform(_) => return None,
        })
    }

    /// The post whose keeper does it, for what only one kind of post does.
    const fn role(&self) -> Option<NpcRole> {
        match self {
            Self::OpenBank | Self::TellBalance => Some(NpcRole::Banker),
            Self::Buy | Self::Sell => Some(NpcRole::Vendor),
            Self::Exchange(_) => Some(NpcRole::ExchangeBroker),
            Self::Recover(_) | Self::Remove(_) => Some(NpcRole::Priest),
            Self::Repair => Some(NpcRole::Blacksmith),
            Self::Stable(_) | Self::Claim { .. } => Some(NpcRole::Stablemaster),
            Self::Rest => Some(NpcRole::Innkeeper),
            Self::Tax(_) => Some(NpcRole::TaxCollector),
            _ => None,
        }
    }

    /// Whether only an explorer asks it.
    pub(crate) const fn is_for_explorers(&self) -> bool {
        matches!(
            self,
            Self::Recover(_) | Self::Remove(_) | Self::Rest | Self::Tax(_) | Self::Offer(_)
        )
    }
}

impl ShardState {
    /// `mobile` said `text` aloud: whatever it asks for is asked.
    pub(crate) async fn hear(&mut self, mobile: Serial, text: &str) {
        for request in Request::said(text) {
            if !self.ask(mobile, request, None).await {
                return;
            }
        }
    }

    /// The player of `mobile` asks for `request`: `of` the one it points at, or else of the
    /// nearest who does that. Nobody answers when nobody near does. `false` when someone knocked
    /// out was told that it may not (RFC-0043 §3).
    pub(crate) async fn ask(
        &mut self,
        mobile: Serial,
        request: Request,
        of: Option<Serial>,
    ) -> bool {
        let Some(&session) = self.serial_to_session.get(&mobile) else {
            return true;
        };
        // What the shard keeps of an explorer is there to read, dead or not.
        if let Request::Show(window) = request {
            self.show(mobile, window).await;
            return true;
        }
        let ghost = self.world.dead(mobile).is_some() || self.world.permadead(mobile).is_some();
        if (ghost && request != Request::Help)
            || (request.is_for_explorers() && !self.world.is_explorer(mobile))
        {
            return true;
        }
        let Some(keeper) = self.who_does(mobile, &request, of) else {
            return true;
        };
        if self.world.downed(mobile).is_some() {
            // "Help!" is a cry then, and no question.
            return request == Request::Help || !self.refuse_the_fallen(session).await;
        }
        match (request, keeper) {
            (Request::Show(_), _) => {}
            (Request::Cast { slot, active }, _) => self.cast_held(mobile, slot, active).await,
            (Request::Perform(verb), _) => self.begin_verb(session, mobile, verb).await,
            (Request::Order { named, order }, _) => {
                let pets = self.pets_told(mobile, named.as_deref(), of);
                let one = named.is_some() || of.is_some();
                self.order_pets(session, mobile, pets, one, order).await;
            }
            (Request::Offer(want), _) => self.offer_stones(mobile, want).await,
            (_, Keeper::Itself | Keeper::Monument) => {}
            (Request::OpenBank, Keeper::Person(banker)) => {
                self.open_bank(session, mobile, banker).await;
            }
            (Request::TellBalance, Keeper::Person(banker)) => {
                self.tell_balance(mobile, banker).await;
            }
            (Request::Buy, Keeper::Person(vendor)) => {
                self.show_wares(session, mobile, vendor).await;
            }
            (Request::Sell, Keeper::Person(vendor)) => {
                self.show_offers(session, mobile, vendor).await;
            }
            (Request::Accuse, Keeper::Person(_)) => self.ask_for_evidence(session).await,
            (Request::Exchange(want), Keeper::Person(broker)) => {
                self.exchange_stones(mobile, broker, want).await;
            }
            (Request::Recover(want), Keeper::Person(_)) => {
                self.recover_at_temple(mobile, want).await;
            }
            (Request::Remove(slot), Keeper::Person(_)) => {
                self.remove_at_temple(mobile, slot).await;
            }
            (Request::Repair, Keeper::Person(_)) => self.ask_what_to_mend(session).await,
            (Request::Stable(want), Keeper::Person(keeper)) => {
                self.ask_what_to_stable(session, keeper, want).await;
            }
            (Request::Claim { named }, Keeper::Person(keeper)) => {
                self.claim_pets(mobile, keeper, named.as_deref()).await;
            }
            (Request::Rest, Keeper::Person(_)) => self.take_a_room(mobile).await,
            (Request::Tax(want), Keeper::Person(_)) => self.settle_tax(mobile, want).await,
            (Request::News, Keeper::Person(teller)) => self.tell_news(mobile, teller).await,
            (Request::Help, Keeper::Person(other)) => self.tell_its_post(session, other).await,
            (Request::Where { line }, Keeper::Person(teller)) => {
                self.tell_where(teller, &line).await;
            }
        }
        true
    }

    /// Who does `request` for `mobile`, as it picks what a cursor asked for: the one it asked
    /// (`of`), or any who does that, if `mobile` still stands near.
    pub(crate) fn still_does(
        &self,
        mobile: Serial,
        request: &Request,
        of: Option<Serial>,
    ) -> Option<Serial> {
        if self.world.dead(mobile).is_some() || self.world.downed(mobile).is_some() {
            return None;
        }
        match self.who_does(mobile, request, of)? {
            Keeper::Person(person) => Some(person),
            Keeper::Itself | Keeper::Monument => None,
        }
    }

    /// Whether `of` does `request` and is near enough to hear `mobile` ask it, for a menu that
    /// shows in grey what is asked in vain.
    pub(crate) fn answers(&self, mobile: Serial, request: &Request, of: Serial) -> bool {
        self.who_does(mobile, request, Some(of)).is_some()
    }

    /// Who does what `request` asks, near enough to hear `mobile`: `of`, if that one does it, or
    /// else the nearest.
    fn who_does(&self, mobile: Serial, request: &Request, of: Option<Serial>) -> Option<Keeper> {
        match request {
            Request::Show(_) | Request::Cast { .. } | Request::Perform(_) => Some(Keeper::Itself),
            Request::Order { named, .. } => {
                let pets = self.pets_told(mobile, named.as_deref(), of);
                (!pets.is_empty()).then_some(Keeper::Itself)
            }
            Request::Offer(_) => self.by_the_monument(mobile, of).then_some(Keeper::Monument),
            _ => {
                let me = self.world.mobile_snapshot(mobile).ok()?;
                self.world
                    .mobiles_in_range(me.facet, me.pos, request.reach()?)
                    .into_iter()
                    .filter(|&other| of.is_none_or(|of| of == other))
                    .filter(|&other| self.does(other, request))
                    .filter_map(|other| {
                        let at = self.world.mobile_snapshot(other).ok()?.pos;
                        Some((at.chebyshev_distance(me.pos), other))
                    })
                    .min()
                    .map(|(_, other)| Keeper::Person(other))
            }
        }
    }

    /// Whether `other` is somebody the shard plays who does what `request` asks.
    pub(crate) fn does(&self, other: Serial, request: &Request) -> bool {
        let post = npcs::rule_of(&self.world, &self.config.npcs, other);
        match request {
            Request::Accuse => self.hears_charges(other),
            Request::News | Request::Where { .. } => {
                post.is_some() && self.is_awake_somebody(other)
            }
            Request::Help => post.is_some_and(|it| it.role.is_some()),
            Request::Sell => {
                post.is_some_and(|it| it.role == request.role() && !it.buys.is_empty())
            }
            _ => post.is_some_and(|it| it.role.is_some() && it.role == request.role()),
        }
    }

    /// The pets of `master` that hear it: `of` alone when it points at one.
    fn pets_told(&self, master: Serial, named: Option<&str>, of: Option<Serial>) -> Vec<Serial> {
        let mut pets = self.pets_hearing(master, named);
        pets.retain(|&pet| of.is_none_or(|of| of == pet));
        pets
    }
}
