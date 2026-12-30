//! The commands of fighting (RFC-0023), poison (RFC-0029) and lying knocked out (RFC-0033 §6).

use super::*;

/// A blow, a poison, or what comes of either: who fights whom, who falls and who rises.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CombatCmd {
    /// A mobile enters or leaves war mode.
    SetWarMode {
        /// The mobile whose war mode changes.
        mobile: Serial,
        /// The requested war mode.
        war_mode: bool,
    },
    /// A mobile picks the mobile it fights, its combatant, or stops fighting with `None`
    /// (RFC-0023).
    Attack {
        /// The mobile that attacks.
        mobile: Serial,
        /// Its new combatant, or `None` to clear it.
        target: Option<Serial>,
    },
    /// A blow that lands: `defender` loses `damage` hits (RFC-0023). The combat planner rolls
    /// the damage; the command carries it, so a replay never rolls.
    Strike {
        /// Who strikes.
        attacker: Serial,
        /// Who is struck.
        defender: Serial,
        /// Hits taken.
        damage: u16,
    },
    /// A ghost comes back to life near an ankh (RFC-0023): its living body returns and its
    /// hits are set to a tenth of the maximum.
    Resurrect {
        /// The ghost.
        mobile: Serial,
    },
    /// A mobile's murder count goes up by one (RFC-0027): `victim` died while `murderer`'s
    /// criminal aggression on it was fresh, and the victim reports it. The law planner decides
    /// who counts; the command carries the result, so a replay never re-decides.
    CountMurder {
        /// Who gets the count.
        murderer: Serial,
        /// Who died.
        victim: Serial,
    },
    /// `actor` poisons `mobile` at `level` (`0` Lesser to `4` Lethal, basic parity front 12): a
    /// poison potion drunk (`actor` is `mobile`), a poisonous bite. Refused for a ghost, for a
    /// level past Lethal, and when a poison as strong or stronger is already working (ModernUO
    /// `Mobile.ApplyPoison`).
    Poison {
        /// Who poisons: the drinker, the biting creature.
        actor: Serial,
        /// Who is poisoned.
        mobile: Serial,
        /// How strong the poison is.
        level: u8,
    },
    /// The poison in `mobile` hurts it for `damage` hits (basic parity front 12). The poison
    /// planner times and rolls the damage; the command carries it, so a replay never rolls. A
    /// dose that leaves no hits kills, or knocks an explorer out as a blow would (RFC-0043 §3).
    /// Refused when `mobile` is not poisoned.
    PoisonDamage {
        /// Who is hurt.
        mobile: Serial,
        /// Hits taken.
        damage: u16,
        /// Who poisoned it, if known: the cause of an explorer's last fall.
        source: Option<Serial>,
    },
    /// `mobile` loses `damage` hits to what is around it: smoke, heat, a fall from a storey that
    /// came down (RFC-0067 §7). One left with none dies, or falls if it is an explorer, as by a
    /// blow that nobody struck. Refused for whoever has no hits to lose or cannot be hurt.
    Hurt {
        /// Who is hurt.
        mobile: Serial,
        /// Hits taken.
        damage: u16,
    },
    /// `actor` takes the poison out of `mobile`: a cure potion, a bandage, the poison wearing
    /// off by itself (`actor` is `mobile`). The shard rolled whether the cure works. Refused
    /// when `mobile` is not poisoned or `actor` is a ghost or knocked out.
    CurePoison {
        /// Who cures.
        actor: Serial,
        /// Who is cured.
        mobile: Serial,
    },
    /// `mobile` falls (RFC-0033 §6.1): with a knockout charge left it spends one and lies
    /// `Downed` until `wake_tick` (the shard's rule: now + [`DOWNED_TICKS`]); with none it dies
    /// for good, `attacker` recorded as its killer. Refused for a ghost, a mobile already down
    /// or dead for good, or a `wake_tick` in the past.
    ///
    /// [`DOWNED_TICKS`]: crate::components::DOWNED_TICKS
    KnockoutMobile {
        /// Who falls.
        mobile: Serial,
        /// Who felled it, or `None` when nobody did.
        attacker: Option<Serial>,
        /// First tick it may wake by itself.
        wake_tick: u64,
    },
    /// `rescuer` gets the downed `mobile` back on its feet, or it wakes by itself (`rescuer` is
    /// `mobile`) once its wake tick has come (RFC-0033 §6.1). Refused when `mobile` is not
    /// down or `rescuer` cannot act.
    ReviveDowned {
        /// Who gets up.
        mobile: Serial,
        /// Who revives it (itself when it wakes).
        rescuer: Serial,
    },
    /// `attacker` executes the downed `victim` (RFC-0033 §6.1): exactly one knockout charge is
    /// drained and nobody may execute the victim again for [`EXECUTE_COOLDOWN_TICKS`]; a victim
    /// with no charge left dies for good. The interruptible cast before it is the shard's.
    /// Refused while the victim's cooldown runs, or when it is not down.
    ///
    /// [`EXECUTE_COOLDOWN_TICKS`]: crate::components::EXECUTE_COOLDOWN_TICKS
    ExecuteDowned {
        /// Who executes.
        attacker: Serial,
        /// Who is executed.
        victim: Serial,
    },
    /// `mobile` gets one knockout charge back (RFC-0033 §6.2): a night at an inn
    /// (`cost_stones` 0, nothing `paid`) or the temple's fee in magic stones, taken from the
    /// `paid` piles it carries. Refused when it holds every charge or cannot act, or when the
    /// fee is not [`temple_fee`] of its earlier temple recoveries or the piles do not add up
    /// to it in magic stones.
    ///
    /// [`temple_fee`]: crate::components::temple_fee
    RecoverKnockoutCharge {
        /// Who recovers.
        mobile: Serial,
        /// Magic stones paid for it.
        cost_stones: u32,
        /// The magic stone piles it pays with and the units taken from each.
        paid: Vec<UnitsTaken>,
    },
}

impl CombatCmd {
    /// The mobile that issued the command: see [`GameCommand::actor`].
    #[must_use]
    pub const fn actor(&self) -> Option<Serial> {
        match self {
            Self::SetWarMode { mobile, .. }
            | Self::Attack { mobile, .. }
            | Self::Resurrect { mobile }
            | Self::PoisonDamage { mobile, .. }
            | Self::KnockoutMobile { mobile, .. }
            | Self::RecoverKnockoutCharge { mobile, .. } => Some(*mobile),
            Self::Hurt { .. } => None,
            Self::Strike { attacker, .. } => Some(*attacker),
            Self::CountMurder { murderer, .. } => Some(*murderer),
            Self::Poison { actor, .. } | Self::CurePoison { actor, .. } => Some(*actor),
            Self::ReviveDowned { rescuer, .. } => Some(*rescuer),
            Self::ExecuteDowned { attacker, .. } => Some(*attacker),
        }
    }
}
