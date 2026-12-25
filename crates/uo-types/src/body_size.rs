//! Body sizes (RFC-0041 §1): a percentage, and the category it falls in.

/// Minimum allowed mobile body scale percentage.
pub const BODY_SCALE_MIN: u16 = 50;
/// Default (vanilla) mobile body scale percentage.
pub const BODY_SCALE_DEFAULT: u16 = 100;
/// Maximum allowed mobile body scale percentage.
pub const BODY_SCALE_MAX: u16 = 250;
/// Mobiles strictly above this scale percentage are giants (longer reach, stopped by narrow
/// passages).
pub const BODY_SCALE_GIANT_THRESHOLD: u16 = 135;
/// Mobiles strictly below this scale percentage are tiny.
pub const BODY_SCALE_TINY_THRESHOLD: u16 = 75;

/// How big a body is, in words. Each category starts where the one before it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SizeCategory {
    /// Under 75%.
    Tiny,
    /// 75% to 90%.
    Small,
    /// 91% to 110%.
    Medium,
    /// 111% to 135%.
    Large,
    /// 136% to 185%.
    Giant,
    /// Over 185%.
    Colossal,
}

impl SizeCategory {
    /// Every category, from the smallest.
    pub const ALL: [Self; 6] = [
        Self::Tiny,
        Self::Small,
        Self::Medium,
        Self::Large,
        Self::Giant,
        Self::Colossal,
    ];

    /// The category of a body scale percentage.
    #[must_use]
    pub const fn of(scale_pct: u16) -> Self {
        match scale_pct {
            0..BODY_SCALE_TINY_THRESHOLD => Self::Tiny,
            BODY_SCALE_TINY_THRESHOLD..=90 => Self::Small,
            91..=110 => Self::Medium,
            111..=BODY_SCALE_GIANT_THRESHOLD => Self::Large,
            136..=185 => Self::Giant,
            _ => Self::Colossal,
        }
    }

    /// The word a player reads for it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tiny => "tiny",
            Self::Small => "small",
            Self::Medium => "of middling size",
            Self::Large => "large",
            Self::Giant => "gigantic",
            Self::Colossal => "colossal",
        }
    }

    /// How many tiles away a body of this size strikes hand to hand.
    #[must_use]
    pub const fn melee_reach(self) -> u16 {
        match self {
            Self::Tiny | Self::Small | Self::Medium | Self::Large => 1,
            Self::Giant => 2,
            Self::Colossal => 3,
        }
    }

    /// Whether a body of this size fits a narrow passage (RFC-0040).
    #[must_use]
    pub const fn fits_narrow_passages(self) -> bool {
        !matches!(self, Self::Giant | Self::Colossal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scale_has_the_category_its_bounds_say() {
        for (scale, category) in [
            (BODY_SCALE_MIN, SizeCategory::Tiny),
            (BODY_SCALE_TINY_THRESHOLD - 1, SizeCategory::Tiny),
            (BODY_SCALE_TINY_THRESHOLD, SizeCategory::Small),
            (90, SizeCategory::Small),
            (91, SizeCategory::Medium),
            (BODY_SCALE_DEFAULT, SizeCategory::Medium),
            (110, SizeCategory::Medium),
            (111, SizeCategory::Large),
            (BODY_SCALE_GIANT_THRESHOLD, SizeCategory::Large),
            (BODY_SCALE_GIANT_THRESHOLD + 1, SizeCategory::Giant),
            (185, SizeCategory::Giant),
            (186, SizeCategory::Colossal),
            (BODY_SCALE_MAX, SizeCategory::Colossal),
        ] {
            assert_eq!(SizeCategory::of(scale), category, "{scale}");
        }
        let growing = (BODY_SCALE_MIN..=BODY_SCALE_MAX).map(SizeCategory::of);
        assert!(growing.is_sorted());
    }
}
