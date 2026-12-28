//! What the nine guards of RFC-0065 §6 find.

use std::fmt;

/// One of the guards `cargo xtask guards` runs over every blueprint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Guard {
    /// The parameters and what is derived from them have a value.
    DagIntegrity,
    /// Everything lies on the grid of 250 mm, and heights on the one of 500 mm.
    QuantizationContract,
    /// Every opening and room lies on the whole-tile grid the statics are painted on.
    TileGrid,
    /// An indoor cell is walled all round and covered.
    CellAirtightness,
    /// One fits through what one is meant to walk through.
    NavigationClearance,
    /// One reaches every playable cell from outside.
    Reachability,
    /// Nothing stands in anything else, and what lies on top is carried.
    ClashAndSupport,
    /// The client can draw all of it.
    ProjectionParity,
    /// The same blueprint gives the same bytes.
    HermeticDeterminism,
}

impl Guard {
    /// Every guard, in the order of the RFC.
    pub const ALL: [Self; 9] = [
        Self::DagIntegrity,
        Self::QuantizationContract,
        Self::TileGrid,
        Self::CellAirtightness,
        Self::NavigationClearance,
        Self::Reachability,
        Self::ClashAndSupport,
        Self::ProjectionParity,
        Self::HermeticDeterminism,
    ];

    /// Its name in the RFC and in what CI prints.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::DagIntegrity => "bim::dag_integrity",
            Self::QuantizationContract => "bim::quantization_contract",
            Self::TileGrid => "bim::tile_grid",
            Self::CellAirtightness => "bim::cell_airtightness",
            Self::NavigationClearance => "bim::navigation_clearance",
            Self::Reachability => "bim::reachability",
            Self::ClashAndSupport => "bim::clash_and_support",
            Self::ProjectionParity => "bim::projection_parity",
            Self::HermeticDeterminism => "bim::hermetic_determinism",
        }
    }
}

/// Something wrong with a blueprint.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    /// Who found it.
    pub guard: Guard,
    /// Where: `cell/hall`, `portal/front_door`, `derived/total_width_q`.
    pub place: String,
    /// What is wrong, with the numbers.
    pub why: String,
}

impl Finding {
    pub(crate) fn new(guard: Guard, place: impl Into<String>, why: impl Into<String>) -> Self {
        Self {
            guard,
            place: place.into(),
            why: why.into(),
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}: {}", self.guard.id(), self.place, self.why)
    }
}
