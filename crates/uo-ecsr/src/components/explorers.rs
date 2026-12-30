//! Dungeon and Stone: explorers, knockouts and permadeath (RFC-0033 §3, §6).

use flecs_ecs::prelude::*;
use uo_types::{Facet, Point3D, Serial};

/// Knockout charges a new explorer starts with and can hold (RFC-0033 §6): three falls are
/// survived, the fourth is permanent.
pub const KNOCKOUT_CHARGES_DEFAULT: u8 = 3;

/// How long a knocked-out mobile stays down before it may wake by itself: 45 s at 20 Hz
/// (RFC-0033 §6.1).
pub const DOWNED_TICKS: u64 = 900;

/// How long a downed victim cannot be executed again after an execution: 24 real hours at
/// 20 Hz (RFC-0033 §6.1), so one body cannot be drained of several charges in a row.
pub const EXECUTE_COOLDOWN_TICKS: u64 = 1_728_000;

/// An explorer's Dungeon-and-Stone progression and safety net (RFC-0033 §3.1). Instance-only;
/// a mobile without it reads as [`ExplorerProgress::NEW`], and the first change stores it.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExplorerProgress {
    /// Explorer level: sets how many essences it can hold.
    pub level: u8,
    /// Experience from first kills of a species and achievements.
    pub xp: u32,
    /// Soul power left to pay for absorbed essences.
    pub soul_power: u16,
    /// Most soul power it can have.
    pub soul_power_max: u16,
    /// Falls it can still survive; at `0` the next fall is permanent.
    pub knockout_charges: u8,
    /// Most knockout charges it can hold.
    pub knockout_max: u8,
    /// Charges the temple has given back so far: each one doubles the next fee
    /// ([`temple_fee`]).
    pub temple_recoveries: u16,
    /// Essences the temple has taken out so far: each one doubles the fee of the next
    /// ([`temple_fee`]), apart from that of the charges (RFC-0043 §1).
    pub essences_removed: u16,
    /// Labyrinth cycles it went into through a plaza portal: its residence years, for the
    /// annual tax (RFC-0033 §9).
    pub cycles_entered: u32,
    /// What [`Self::cycles_entered`] was when it last fell; 0 when it never did.
    pub fell_in_cycle: u32,
}

impl ExplorerProgress {
    /// A new explorer: level 1, no experience, the soul power of its level
    /// ([`soul_power_for_level`]) and full knockout charges.
    pub const NEW: Self = Self {
        level: 1,
        xp: 0,
        soul_power: soul_power_for_level(1),
        soul_power_max: soul_power_for_level(1),
        knockout_charges: KNOCKOUT_CHARGES_DEFAULT,
        knockout_max: KNOCKOUT_CHARGES_DEFAULT,
        temple_recoveries: 0,
        essences_removed: 0,
        cycles_entered: 0,
        fell_in_cycle: 0,
    };

    /// How many cycles in a row it went through with no fall, up to the last one it entered.
    #[must_use]
    pub const fn cycles_unfallen(self) -> u32 {
        self.cycles_entered.saturating_sub(self.fell_in_cycle)
    }

    /// Adds `xp` (saturating) and raises the level to what the experience is worth: the most
    /// soul power grows with it, and the explorer has the difference to spend at once.
    #[must_use]
    pub(crate) fn earning(mut self, xp: u32) -> Self {
        self.xp = self.xp.saturating_add(xp);
        while self.level < u8::MAX && self.xp >= xp_for_level(self.level + 1) {
            self.level += 1;
            let most = soul_power_for_level(self.level).max(self.soul_power_max);
            self.soul_power += most - self.soul_power_max;
            self.soul_power_max = most;
        }
        self
    }
}

/// The experience at which an explorer reaches `level`: each level asks 5 more than the one
/// before it did, so 5 for level 2, 15 for level 3, 30 for level 4 (RFC-0033 §3.1). A
/// provisional rule, decided on 2026-12-24; change it here.
#[must_use]
pub const fn xp_for_level(level: u8) -> u32 {
    let below = level.saturating_sub(1) as u32;
    5 * below * (below + 1) / 2
}

/// The most soul power an explorer of `level` holds: `10 + 5 × level` (RFC-0033 §3.1). A
/// provisional rule, decided on 2026-12-20; change it here.
#[must_use]
pub const fn soul_power_for_level(level: u8) -> u16 {
    10 + 5 * level as u16
}

/// Magic stones the temple asks for one of its services after `earlier` ones of the same kind:
/// `100 × 2^earlier`, capped at `u32::MAX`. It gives back a knockout charge (RFC-0033 §6.2) and
/// takes an essence out (RFC-0043 §1).
#[must_use]
pub const fn temple_fee(earlier: u16) -> u32 {
    if earlier >= 25 {
        return u32::MAX;
    }
    100 << earlier
}

impl Default for ExplorerProgress {
    fn default() -> Self {
        Self::NEW
    }
}

/// A knocked-out mobile, lying on the ground since `since_tick` (RFC-0033 §6.1). It may wake
/// by itself from `wake_tick` on, or be revived earlier. Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Downed {
    /// Tick it fell.
    pub since_tick: u64,
    /// First tick it may wake by itself.
    pub wake_tick: u64,
}

/// A rest being taken by an innkeeper (RFC-0033 §6.2). Only the time in the world counts: whoever
/// logs out, by itself or because the shard stopped, keeps what it rested and goes on from there.
/// Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct InnRest {
    /// Ticks rested before `since_tick`.
    pub rested_ticks: u64,
    /// Since when it rests again, or `None` while it is logged out.
    pub since_tick: Option<u64>,
}

impl InnRest {
    /// Ticks rested in all by tick `now`.
    #[must_use]
    pub fn rested_by(self, now: u64) -> u64 {
        let running = self.since_tick.map_or(0, |since| now.saturating_sub(since));
        self.rested_ticks.saturating_add(running)
    }
}

/// What is left of an explorer of an account that died for good (RFC-0033 §6.3), on an entity of
/// its own: it outlives the character, whose slot its player may free. Its `(FirstKill, species)`
/// pairs are the species that explorer had killed. Nothing changes one once written.
/// Instance-only.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct Epitaph {
    /// The account that played it.
    pub account: u64,
    /// Its name.
    pub name: String,
    /// The level it reached.
    pub level: u8,
    /// Labyrinth cycles it went into.
    pub cycles_entered: u32,
    /// Tick it died.
    pub died_tick: u64,
    /// The facet it died on.
    pub facet: Facet,
    /// Where it died.
    pub at: Point3D,
    /// The creature that killed it, by name. `None` for whatever else: who a person that killed
    /// it was is for the law to find out (RFC-0027).
    pub killer: Option<String>,
}

/// A mobile that fell with no knockout charge left: dead for good (RFC-0033 §6.3). It is never
/// resurrected; it stays as a record. Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permadead {
    /// Tick it died.
    pub died_tick: u64,
    /// Who killed it, or `None` when nobody did.
    pub cause_serial: Option<Serial>,
}

/// A downed victim nobody may execute again before `until_tick` (RFC-0033 §6.1).
/// Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecuteCooldown {
    /// First tick it can be executed again.
    pub until_tick: u64,
}

/// Non-fragmenting tag relation `(Explorer, FirstKill, SpeciesPrefab)`: the explorer has killed
/// one of this species (RFC-0033 §3.1). The species is the `IsA` prefab its creatures share.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct FirstKill;

/// Non-fragmenting relation `(Explorer, SpeciesKills, SpeciesPrefab)` carrying how many of the
/// species the explorer has killed (RFC-0033 §3.1): the drop resonance curve and the bestiary
/// read it.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SpeciesKills(pub u32);
