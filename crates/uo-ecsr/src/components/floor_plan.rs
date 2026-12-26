//! The plan of a floor (RFC-0040 §1): chambers and the openings between them. Each is a non-wire
//! entity with a `Name` and an `(InFacet, _)` pair, and `(Space, ConnectedVia, Opening)` is the
//! graph.

use flecs_ecs::prelude::*;
use uo_types::TileRect;

/// A chamber.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    /// Its floor.
    pub area: TileRect,
    /// What is left of a sound in it that cannot go straight, per mille.
    pub sound_permille: u16,
}

/// A way out of a chamber: a tunnel, a door, a grate.
#[derive(Component, Debug, Default, Clone, PartialEq, Eq)]
pub struct Opening {
    /// Its floor, in pieces.
    pub corridor: Vec<TileRect>,
    /// What is left of a sound that goes through it, per mille.
    pub sound_permille: u16,
    /// Whether miasma fills it.
    pub flooded: bool,
}

/// `(Space, ConnectedVia, Opening)`: one steps from the chamber into the opening.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct ConnectedVia;

/// What a floor consists of, each with its name.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FloorPlan {
    /// Its chambers.
    pub spaces: Vec<(String, Space)>,
    /// What joins them.
    pub openings: Vec<(String, Opening)>,
}
