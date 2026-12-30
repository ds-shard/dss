//! Declarative BIM-lite dungeon manifests, deterministic synthesis, and clash detection (RFC-0040).
//!
//! Stage 1 parses and validates TOML floor manifests into strongly typed data structures and
//! computes a canonical, serialization-order-independent [`DungeonManifest::manifest_hash`].
//! Stage 2 ([`synthesize`]) materializes a bit-deterministic [`SynthesizedDungeon`] implementing
//! [`crate::TerrainSource`] with automatic BFS, walk-Z, and LOS validation. [`DungeonFacet`] lays
//! floors on a facet of the client's size. Floors under the open sky have a manifest and a
//! generator of their own ([`OpenManifest`], [`OpenFloor`]).

mod carving;
mod corridors;
mod facet;
mod heights;
mod interiors;
pub mod manifest;
mod niches;
mod open;
#[cfg(test)]
mod open_tests;
mod reach;
pub mod synth;

pub use facet::DungeonFacet;
pub use manifest::{
    CorridorGrammar, DEFAULT_ACOUSTICS_PERMILLE, DEFAULT_SOUND_TRANSMISSION_PERMILLE,
    DungeonManifest, MAX_BASE_LIGHT, MAX_NARROW_WIDTH, MAX_PERMILLE, ManifestError, OpeningKind,
    OpeningSpec, PortalSlot, ResetMode, SpaceSpec, TunnelState,
};
pub use open::{Ground, OPEN_FLOOR_VERSION, OpenFloor, OpenManifest, RegionSpec, TrailSpec};
pub use synth::{
    Corridor, CycleEchoSummary, Fall, ResolvedOpening, SYNTH_SCHEMA_VERSION, SynthError,
    SynthesizedDungeon, synthesize,
};

/// Whether one steps from one space right into the other. Neither is of no size.
pub(crate) fn touch(a: &SpaceSpec, b: &SpaceSpec) -> bool {
    heights::steps_apart(a, b) == 1
}
