//! Dungeon and Stone: essences and stones (RFC-0033 §3).

use flecs_ecs::prelude::*;

/// Most taming progress an absorbed essence reaches (RFC-0033 §3.1).
pub const ESSENCE_TAMING_MAX: u16 = 1000;
/// Highest grade of a creature, its essence and its stones.
pub const GRADE_HIGHEST: u8 = 1;
/// Lowest grade of a creature, its essence and its stones.
pub const GRADE_LOWEST: u8 = 10;

/// What a grade is worth, more the higher it is: 9 for grade 1, 1 for grade 9. Grade 10 is worth
/// the same 1, provisionally: nothing in the game has it yet.
#[must_use]
pub const fn grade_rank(grade: u8) -> u8 {
    match GRADE_LOWEST.saturating_sub(grade) {
        0 => 1,
        rank => rank,
    }
}

/// The colour of an essence (RFC-0033 §3.1): what kind of power it carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EssenceColor {
    /// White.
    White,
    /// Yellow.
    Yellow,
    /// Red.
    Red,
    /// Green.
    Green,
    /// Black.
    Black,
    /// Blue.
    Blue,
    /// Rainbow: a guardian's.
    Rainbow,
}

/// What an essence gives its explorer (RFC-0033 §3.1, devir-monstro). Shared from the
/// essence's `IsA` prefab (`Essence_Goblin_Green`) via `(OnInstantiate, Inherit)`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[flecs(traits((OnInstantiate, Inherit)))]
pub struct EssenceProps {
    /// Grade, from [`GRADE_LOWEST`] to [`GRADE_HIGHEST`].
    pub grade: u8,
    /// Its colour.
    pub color: EssenceColor,
    /// Whether it came from a guardian.
    pub is_guardian: bool,
    /// The passive it grants.
    pub passive_id: u16,
    /// The actives it grants: a common essence fills one, a rainbow guardian's all four; 0 is
    /// none.
    pub active_ids: [u16; 4],
    /// Soul power it costs to hold.
    pub soul_cost: u16,
}

/// An essence lying where its creature fell, until `expires_tick` (RFC-0033 §3.2).
/// Instance-only.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct EssenceDrop {
    /// Tick from which it fades, if it lies on the ground then.
    pub expires_tick: u64,
}

/// Non-fragmenting relation `(Explorer, AbsorbedEssence, Essence)`: the explorer holds the
/// essence and is taming it (RFC-0033 §3.1).
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AbsorbedEssence {
    /// How far the essence is tamed, `0..=`[`ESSENCE_TAMING_MAX`].
    pub taming_progress: u16,
    /// Tick it was absorbed.
    pub absorbed_tick: u64,
}

/// A magic stone, Rafdonia's money (RFC-0033 §3.1, §7 front 6). Shared from the stone's item
/// type via `(OnInstantiate, Inherit)`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[flecs(traits((OnInstantiate, Inherit)))]
pub struct MagicStone {
    /// Grade: 9 is worth about 20 stones, 8 about 100, 7 about 500.
    pub grade: u8,
}

/// A fragment stone that reads the past (RFC-0033 §3.1, Phase 2 forensics). Instance-only:
/// each stone spends its own charges.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct FragmentStone {
    /// Readings left.
    pub charges: u8,
    /// How far back a reading reaches, in ticks.
    pub lookback_ticks: u64,
}
