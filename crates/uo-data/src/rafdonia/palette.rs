//! Tile ids Rafdonia is painted with: classic client art. The walk-relevant flags in the
//! comments were checked against the 7.0.x `tiledata.mul` (`tests/real_assets.rs` checks
//! them again whenever `UO_DATA_DIR` is set); the unit tests build a tiledata with the same
//! flags.

/// Sea, canals, rivers and the moat (land, `IMPASSABLE | WET`).
pub(crate) const WATER: [u16; 4] = [0x00A8, 0x00A9, 0x00AA, 0x00AB];
/// The beach (land).
pub(crate) const SAND: [u16; 4] = [0x0016, 0x0017, 0x0018, 0x0019];
/// Meadows of the wild ring (land).
pub(crate) const GRASS: [u16; 4] = [0x0003, 0x0004, 0x0005, 0x0006];
/// Forest floor of the wild ring (land).
pub(crate) const FOREST: [u16; 4] = [0x00C4, 0x00C5, 0x00C6, 0x00C7];
/// Rocky ground of the wild ring, where boulders are mined (land).
pub(crate) const DIRT: [u16; 4] = [0x0071, 0x0072, 0x0073, 0x0074];
/// The grey ground of the miasma perimeter (land, the "cave" floor).
pub(crate) const ASH: [u16; 4] = [0x0245, 0x0246, 0x0247, 0x0248];
/// City streets inside the walls (land).
pub(crate) const COBBLES: [u16; 4] = [0x03E9, 0x03EA, 0x03EB, 0x03EC];
/// The Dimensional Plaza (land).
pub(crate) const FLAGSTONE: [u16; 4] = [0x0201, 0x0202, 0x0203, 0x0204];

/// The city wall (static, `IMPASSABLE | WALL`, height 22). One piece for every side until
/// an art pass picks oriented pieces; walking does not care.
pub(crate) const WALL: [u16; 3] = [0x0080, 0x0081, 0x0082];
/// Bridge decks (static, `SURFACE`, height 0).
pub(crate) const DECK: [u16; 4] = [0x04A9, 0x04AA, 0x04AB, 0x04AC];
/// Trees of the forests (static, `IMPASSABLE`, height 20).
pub(crate) const TREES: [u16; 4] = [0x0CCA, 0x0CCB, 0x0CCC, 0x0CCD];
/// Boulders of the rocky ground (static, `IMPASSABLE`, height 2..3).
pub(crate) const BOULDERS: [u16; 4] = [0x1363, 0x1364, 0x1365, 0x1366];
/// Herbs of the meadows: mandrake, ginseng, garlic, nightshade (static, no flags).
pub(crate) const HERBS: [u16; 4] = [0x18DF, 0x18E9, 0x18E1, 0x18E5];
/// Ruined walls in the wild ring (static, `IMPASSABLE | WALL`, height 3..5).
pub(crate) const RUINS: [u16; 4] = [0x0277, 0x0278, 0x0279, 0x027A];
/// Palms of the sands (static, `IMPASSABLE`, height 20).
pub(crate) const PALMS: [u16; 4] = [0x0C95, 0x0C95, 0x0C96, 0x0C95];
/// What grows between the trees of the mangroves (static, no flags).
pub(crate) const RUSHES: [u16; 4] = [0x0CB7, 0x0CB8, 0x0CB7, 0x0CB8];
