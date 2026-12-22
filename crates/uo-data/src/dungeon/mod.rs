//! Declarative BIM-lite dungeon manifests and space/opening graph definitions (RFC-0040).
//!
//! Stage 1 of the three-stage dungeon pipeline parses and validates TOML floor manifests into
//! strongly typed data structures and computes a canonical, serialization-order-independent
//! [`DungeonManifest::manifest_hash`] for replay verification and auditing.

pub mod manifest;

pub use manifest::{
    CorridorGrammar, DEFAULT_ACOUSTICS_PERMILLE, DEFAULT_SOUND_TRANSMISSION_PERMILLE,
    DungeonManifest, MAX_BASE_LIGHT, MAX_NARROW_WIDTH, MAX_PERMILLE, ManifestError, OpeningKind,
    OpeningSpec, PortalSlot, ResetMode, SpaceSpec, TunnelState,
};
