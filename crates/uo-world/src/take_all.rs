//! "Pegar tudo": emptying a corpse or a container into the backpack with one choice of its menu
//! (`context_menu.rs`).
//!
//! It is `Pegar` over and over and nothing more: each item is lifted and dropped by the same code,
//! and is looked at when its turn comes, since by then the player may have walked off, somebody
//! else may have taken it, or the law may see it otherwise. What `Pegar` would refuse is not
//! touched. Two things `Pegar` leaves to the player are refused here, because the player did not
//! point at the item: a crime outside war mode, and a load that makes every step cost stamina.
//!
//! The first item comes at once, as with `Pegar`, and each one after it takes [`BEAT`]. All of
//! them at once would be worth more in a fight than the same items one by one. What stays behind
//! is told once, at the end, with why.
//!
//! [`TakingAll`] is planner state: never saved or logged, so a restart drops it. What it moved is
//! in the op-log as the `LiftItem` and `DropItem` of any drag.

use std::collections::{BTreeMap, VecDeque};

use uo_ecsr::{DropTarget, ItemRoot, MobileSnapshot};
use uo_net::SessionId;
use uo_types::Serial;

use crate::context_menu::{Act, HANDS_FULL};
use crate::food::TICKS_PER_SECOND;
use crate::state::ShardState;
use crate::{hearsay, weight};

/// Ticks between one item and the next: half a second, what ModernUO makes a hand wait between two
/// lifts (`Mobile.ActionDelay`).
pub(crate) const BEAT: u64 = TICKS_PER_SECOND / 2;

/// Why an item stays where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Why {
    NoRoom,
    TooHeavy,
    OutOfReach,
    Crime,
}

impl Why {
    /// How the player is told, before the names of the items.
    const fn told(self) -> &'static str {
        match self {
            Self::NoRoom => "Não cabe na mochila",
            Self::TooHeavy => "Pesa demais para você",
            Self::OutOfReach => "Está fora do seu alcance",
            Self::Crime => "Seria crime pegar",
        }
    }
}

/// One container being emptied.
#[derive(Debug)]
struct Round {
    from: Serial,
    /// What was in it when the player chose, less what had its turn. What is put in later is not
    /// taken, or a chest that fills again would never be done.
    to_take: VecDeque<Serial>,
    left: Vec<(Serial, Why)>,
    /// The tick of the next item.
    next: u64,
}

/// Every container being emptied, by the player who does it. One each.
#[derive(Debug, Default)]
pub(crate) struct TakingAll {
    rounds: BTreeMap<Serial, Round>,
}

impl ShardState {
    /// What `me` could take out of `from`, one by one: nothing out of what it cannot reach into,
    /// what it carries itself (its backpack, its bank box, what it offers in a trade), or what it
    /// would be a crime to take from while it is at peace.
    pub(crate) fn takeable_in(&self, me: &MobileSnapshot, from: Serial) -> Vec<Serial> {
        if self.is_carried_by(me.serial, from)
            || self.reachable_container(me.serial, from).is_none()
            || self.leads_into_a_crime(me, from)
        {
            return Vec::new();
        }
        let mut inside = self.world.items_in_container(from).unwrap_or_default();
        inside.retain(|&item| !self.world.stays_put(item) && self.reach(me, item).is_ok());
        inside
    }

    /// Whether `container` is on `own`, its bank box included.
    fn is_carried_by(&self, own: Serial, container: Serial) -> bool {
        let root = self.world.item_root(container);
        matches!(root, Ok(ItemRoot::Worn { mobile, .. }) if mobile == own)
    }

    /// Whether to take something out of `from` would make a criminal of `me`, who is at peace.
    pub(crate) fn leads_into_a_crime(&self, me: &MobileSnapshot, from: Serial) -> bool {
        !me.war_mode && self.robbing_is_a_crime(me.serial, from)
    }

    /// `own` empties `from` into its backpack. Choosing it again, there or elsewhere, starts over
    /// with what is there now, and hurries nothing.
    pub(crate) async fn take_all(&mut self, session: SessionId, own: Serial, from: Serial) {
        if self.world.held_item(own).is_some() {
            self.tell(session, HANDS_FULL).await;
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        let under_way = self.taking_all.rounds.get(&own).map(|round| round.next);
        let next = under_way.unwrap_or(self.tick);
        let round = Round {
            from,
            to_take: self.takeable_in(&me, from).into(),
            left: Vec::new(),
            next,
        };
        self.taking_all.rounds.insert(own, round);
        if next <= self.tick {
            self.take_next(own).await;
        }
    }

    /// Whoever is emptying something takes the next item, if its time has come.
    pub(crate) async fn run_take_all(&mut self) {
        let rounds = self.taking_all.rounds.iter();
        let due: Vec<Serial> = rounds
            .filter(|(_, round)| round.next <= self.tick)
            .map(|(&own, _)| own)
            .collect();
        for own in due {
            self.take_next(own).await;
        }
    }

    /// `own` takes the next item that nothing keeps it from. Who left the game, fell or died has
    /// stopped, and so has who took the container itself: nothing stayed behind, so nothing is
    /// told.
    async fn take_next(&mut self, own: Serial) {
        let Some(mut round) = self.taking_all.rounds.remove(&own) else {
            return;
        };
        let (Some(&session), Ok(me)) = (
            self.serial_to_session.get(&own),
            self.world.mobile_snapshot(own),
        ) else {
            return;
        };
        if self.world.dead(own).is_some()
            || self.world.downed(own).is_some()
            || self.is_carried_by(own, round.from)
        {
            return;
        }
        // A hand busy with a drag of the player's own is waited for before anything is judged:
        // what it holds weighs on the player only until it is put down.
        if self.world.held_item(own).is_some() {
            round.next = self.tick + BEAT;
            self.taking_all.rounds.insert(own, round);
            return;
        }
        while let Some(item) = round.to_take.pop_front() {
            if !self.lies_in(item, round.from) {
                continue;
            }
            if let Some(why) = self.why_not_take(&me, item, round.from) {
                round.left.push((item, why));
                continue;
            }
            self.take_or_wear(session, own, item, Act::Take).await;
            break;
        }
        if round.to_take.is_empty() {
            self.tell_what_stays(session, &round).await;
        } else {
            round.next = self.tick + BEAT;
            self.taking_all.rounds.insert(own, round);
        }
    }

    /// Whether `item` is still in `container`: nobody took it.
    fn lies_in(&self, item: Serial, container: Serial) -> bool {
        let inside = self.world.contained_item(item);
        inside.is_ok_and(|inside| inside.container == container)
    }

    /// What keeps `me` from taking `item` out of `from` into its backpack.
    fn why_not_take(&self, me: &MobileSnapshot, item: Serial, from: Serial) -> Option<Why> {
        if self.reach(me, item).is_err() {
            return Some(Why::OutOfReach);
        }
        if self.leads_into_a_crime(me, from) {
            return Some(Why::Crime);
        }
        let Some(pack) = self.worn_backpack(me.serial) else {
            return Some(Why::NoRoom);
        };
        let into_the_pack = DropTarget::Container {
            container: pack,
            pos: None,
        };
        if self.overfills_backpack(me.serial, item, &into_the_pack) {
            return Some(Why::NoRoom);
        }
        let strength = self.world.stats_of(me.serial).ok().flatten()?.str_val;
        let carried = weight::carried(&self.world, me.serial).weight;
        let load = carried.saturating_add(weight::load(&self.world, item));
        weight::overload_loss(load, weight::weight_max(strength), false).map(|_| Why::TooHeavy)
    }

    /// Tells the player what stayed in the container and why, all in one line, or nothing when
    /// nothing did.
    async fn tell_what_stays(&self, session: SessionId, round: &Round) {
        let mut stays: BTreeMap<Why, Vec<(String, u32)>> = BTreeMap::new();
        for &(item, why) in &round.left {
            if !self.lies_in(item, round.from) {
                continue;
            }
            let name = self.world.entity_name(item);
            let name = name.unwrap_or_else(|| "algo sem nome".to_string());
            let units = self.world.item_stack(item).map_or(1, |pile| pile.amount);
            let units = u32::from(units.max(1));
            let named = stays.entry(why).or_default();
            match named.iter_mut().find(|(other, _)| *other == name) {
                Some((_, all)) => *all = all.saturating_add(units),
                None => named.push((name, units)),
            }
        }
        if stays.is_empty() {
            return;
        }
        let counted = |(name, units)| match units {
            1 => name,
            _ => format!("{name} ({units})"),
        };
        let reasons = stays.into_iter().map(|(why, named)| {
            let names: Vec<String> = named.into_iter().map(counted).collect();
            format!(" {}: {}.", why.told(), hearsay::some_of(&names, ""))
        });
        let line = format!("Ficou para trás.{}", reasons.collect::<String>());
        self.tell(session, line).await;
    }
}
