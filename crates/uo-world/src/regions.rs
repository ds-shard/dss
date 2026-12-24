//! Regions of the world (RFC-0024 §1): the towns and dungeons of Britannia, by name, with
//! their areas and their music. A region is read-only data, not world state: nothing saves
//! it and no command changes it. Light (dungeons are dark), music and, later, guards ask
//! which region a tile is in.
//!
//! The table is ModernUO's `Distribution/Data/regions.json`: its Felucca `TownRegion`s and
//! `DungeonRegion`s, each with the music it (or the region it sits in) plays. Trammel has the
//! same map, so it uses the same table; the other facets have no regions yet.

use uo_types::{Facet, Point3D};

use crate::state::ShardState;

/// What a region is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RegionKind {
    /// A town: lit by the time of day.
    Town,
    /// A dungeon: always dark ([`crate::sky::DUNGEON_LIGHT`]).
    Dungeon,
}

/// A rectangle of tiles, from `(x1, y1)` up to but not including `(x2, y2)`, as ModernUO's
/// `Rectangle2D` counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Area {
    x1: u16,
    y1: u16,
    x2: u16,
    y2: u16,
}

impl Area {
    pub(crate) const fn new(x1: u16, y1: u16, x2: u16, y2: u16) -> Self {
        Self { x1, y1, x2, y2 }
    }

    pub(crate) const fn contains(&self, x: u16, y: u16) -> bool {
        x >= self.x1 && x < self.x2 && y >= self.y1 && y < self.y2
    }
}

/// A named region and the tiles it covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Region {
    /// Its name (`"Britain"`).
    pub(crate) name: &'static str,
    pub(crate) kind: RegionKind,
    /// The `0x6D` music it plays (ModernUO `MusicName`), if any.
    pub(crate) music: Option<u16>,
    area: &'static [Area],
}

/// The region tile `pos` of `facet` is in, if any.
pub(crate) fn at(facet: Facet, pos: Point3D) -> Option<&'static Region> {
    match facet {
        Facet::Felucca | Facet::Trammel => BRITANNIA
            .iter()
            .find(|region| region.area.iter().any(|a| a.contains(pos.x, pos.y))),
        _ => None,
    }
}

impl ShardState {
    /// The region tile `pos` of `facet` is in, if this world is Britannia: Rafdonia and the
    /// Labyrinth have none of its towns and dungeons.
    pub(crate) fn region(&self, facet: Facet, pos: Point3D) -> Option<&'static Region> {
        at(facet, pos).filter(|_| self.is_britannia())
    }
}

#[rustfmt::skip]
const BRITANNIA: &[Region] = &[
    Region { name: "The Heartwood", kind: RegionKind::Town, music: Some(53) /* ElfCity */, area: &[
        Area::new(6911, 255, 7168, 512),
    ] },
    Region { name: "Sanctuary", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(6144, 0, 6399, 255),
    ] },
    Region { name: "The Painted Caves", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(6240, 850, 6315, 920),
    ] },
    Region { name: "The Prism of Light", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(6400, 0, 6621, 255),
    ] },
    Region { name: "Blighted Grove", kind: RegionKind::Dungeon, music: Some(55) /* MelisandesLair */, area: &[
        Area::new(6440, 820, 6600, 970),
    ] },
    Region { name: "The Palace of Paroxysmus", kind: RegionKind::Dungeon, music: Some(56) /* ParoxysmusLair */, area: &[
        Area::new(6191, 311, 6561, 671),
    ] },
    Region { name: "Cove", kind: RegionKind::Town, music: Some(47) /* Cove */, area: &[
        Area::new(2200, 1110, 2250, 1160),
        Area::new(2200, 1160, 2286, 1246),
    ] },
    Region { name: "Britain", kind: RegionKind::Town, music: Some(9) /* Britain1 */, area: &[
        Area::new(1416, 1498, 1740, 1777),
        Area::new(1500, 1408, 1546, 1498),
        Area::new(1385, 1538, 1416, 1777),
        Area::new(1416, 1777, 1740, 1837),
        Area::new(1385, 1777, 1416, 1907),
        Area::new(1093, 1538, 1385, 1907),
    ] },
    Region { name: "Jhelom", kind: RegionKind::Town, music: Some(12) /* Jhelom */, area: &[
        Area::new(1303, 3670, 1492, 3895),
        Area::new(1338, 3895, 1412, 3923),
        Area::new(1383, 3951, 1492, 4045),
    ] },
    Region { name: "Minoc", kind: RegionKind::Town, music: Some(16) /* Minoc */, area: &[
        Area::new(2411, 366, 2546, 607),
        Area::new(2499, 627, 2567, 690),
        Area::new(2548, 495, 2620, 550),
        Area::new(2564, 585, 2628, 646),
    ] },
    Region { name: "Ocllo", kind: RegionKind::Town, music: Some(17) /* Ocllo */, area: &[
        Area::new(3587, 2456, 3706, 2628),
        Area::new(3695, 2558, 3761, 2712),
        Area::new(3590, 2460, 3708, 2686),
        Area::new(3693, 2555, 3754, 2699),
        Area::new(3761, 2555, 3768, 2699),
    ] },
    Region { name: "Trinsic", kind: RegionKind::Town, music: Some(21) /* Trinsic */, area: &[
        Area::new(1856, 2636, 1931, 2664),
        Area::new(1816, 2664, 2099, 2895),
        Area::new(2099, 2782, 2117, 2807),
        Area::new(1970, 2895, 2017, 2927),
        Area::new(1796, 2696, 1816, 2763),
        Area::new(1800, 2796, 1816, 2848),
    ] },
    Region { name: "Vesper", kind: RegionKind::Town, music: Some(22) /* Vesper */, area: &[
        Area::new(2893, 598, 3014, 648),
        Area::new(2876, 635, 2901, 648),
        Area::new(2816, 648, 3065, 1013),
        Area::new(2734, 944, 2816, 948),
        Area::new(2728, 948, 2816, 1001),
    ] },
    Region { name: "Yew", kind: RegionKind::Town, music: Some(24) /* Yew */, area: &[
        Area::new(92, 656, 441, 881),
        Area::new(258, 746, 657, 1261),
        Area::new(92, 806, 674, 834),
        Area::new(258, 922, 699, 1229),
        Area::new(718, 874, 756, 896),
    ] },
    Region { name: "Wind", kind: RegionKind::Town, music: Some(23) /* Wind */, area: &[
        Area::new(5132, 3, 5202, 126),
        Area::new(5197, 98, 5252, 204),
        Area::new(5197, 112, 5262, 193),
        Area::new(5197, 112, 5272, 183),
        Area::new(5197, 112, 5284, 178),
        Area::new(5294, 19, 5366, 139),
        Area::new(5132, 58, 5213, 126),
        Area::new(5279, 57, 5294, 170),
        Area::new(5286, 25, 5294, 170),
    ] },
    Region { name: "Serpent's Hold", kind: RegionKind::Town, music: Some(19) /* Serpents */, area: &[
        Area::new(2868, 3324, 3073, 3519),
    ] },
    Region { name: "Skara Brae", kind: RegionKind::Town, music: Some(20) /* Skarabra */, area: &[
        Area::new(538, 2107, 688, 2297),
    ] },
    Region { name: "Nujel'm", kind: RegionKind::Town, music: Some(45) /* Nujelm */, area: &[
        Area::new(3475, 1000, 3835, 1435),
    ] },
    Region { name: "Moonglow", kind: RegionKind::Town, music: Some(48) /* Moonglow */, area: &[
        Area::new(4535, 844, 4555, 847),
        Area::new(4530, 847, 4561, 908),
        Area::new(4521, 914, 4577, 963),
        Area::new(4278, 915, 4332, 934),
        Area::new(4283, 944, 4336, 1017),
        Area::new(4377, 1015, 4436, 1052),
        Area::new(4367, 1050, 4509, 1195),
        Area::new(4539, 1036, 4566, 1054),
        Area::new(4517, 1053, 4540, 1075),
        Area::new(4389, 1198, 4436, 1237),
        Area::new(4466, 1211, 4498, 1236),
        Area::new(4700, 1108, 4717, 1126),
        Area::new(4656, 1127, 4682, 1140),
        Area::new(4678, 1162, 4703, 1187),
        Area::new(4613, 1196, 4636, 1218),
        Area::new(4646, 1212, 4660, 1229),
        Area::new(4677, 1214, 4703, 1236),
        Area::new(4622, 1316, 4644, 1340),
        Area::new(4487, 1353, 4546, 1374),
        Area::new(4477, 1374, 4546, 1409),
        Area::new(4659, 1387, 4699, 1427),
        Area::new(4549, 1482, 4578, 1509),
        Area::new(4405, 1451, 4428, 1474),
        Area::new(4483, 1468, 4504, 1481),
    ] },
    Region { name: "Magincia", kind: RegionKind::Town, music: Some(15) /* Magincia */, area: &[
        Area::new(3649, 2256, 3703, 2303),
        Area::new(3680, 2045, 3752, 2274),
        Area::new(3653, 2046, 3804, 2274),
        Area::new(3652, 2094, 3812, 2274),
    ] },
    Region { name: "Buccaneer's Den", kind: RegionKind::Town, music: Some(11) /* Bucsden */, area: &[
        Area::new(2612, 2057, 2776, 2267),
        Area::new(2604, 2065, 2612, 2254),
    ] },
    Region { name: "Covetous", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(5376, 1793, 5577, 2048),
        Area::new(5576, 1791, 5633, 2048),
    ] },
    Region { name: "Deceit", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(5122, 518, 5370, 770),
    ] },
    Region { name: "Despise", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(5377, 516, 5631, 1022),
    ] },
    Region { name: "Destard", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(5120, 770, 5371, 1028),
    ] },
    Region { name: "Hythloth", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(5898, 2, 6136, 246),
    ] },
    Region { name: "Khaldun", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(5381, 1284, 5628, 1509),
    ] },
    Region { name: "Shame", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(5377, 2, 5634, 262),
        Area::new(5635, 2, 5895, 126),
    ] },
    Region { name: "Wrong", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(5633, 511, 5886, 1021),
    ] },
    Region { name: "Terathan Keep", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(5404, 3099, 5481, 3167),
        Area::new(5120, 1530, 5374, 1788),
    ] },
    Region { name: "Fire", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(5635, 1285, 5880, 1520),
    ] },
    Region { name: "Ice", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(5668, 130, 5888, 268),
        Area::new(5800, 319, 5863, 384),
        Area::new(5654, 300, 5708, 340),
    ] },
    Region { name: "Delucia", kind: RegionKind::Town, music: None, area: &[
        Area::new(5123, 3942, 5315, 4064),
        Area::new(5147, 4064, 5272, 4084),
        Area::new(5235, 3930, 5315, 3942),
    ] },
    Region { name: "Papua", kind: RegionKind::Town, music: None, area: &[
        Area::new(5639, 3095, 5831, 3318),
        Area::new(5831, 3237, 5851, 3267),
    ] },
    Region { name: "Misc Dungeons", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(5886, 1281, 6143, 1535),
    ] },
    Region { name: "Orc Cave", kind: RegionKind::Dungeon, music: Some(26) /* Dungeon9 */, area: &[
        Area::new(5281, 1283, 5373, 1386),
        Area::new(5267, 1955, 5364, 2046),
        Area::new(5127, 1941, 5164, 2024),
    ] },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn towns_and_dungeons_are_found_by_tile() {
        let britain = at(Facet::Felucca, Point3D::new(1500, 1622, 0)).map(|r| r.name);
        assert_eq!(britain, Some("Britain"), "the birth tile is in Britain");
        let despise = at(Facet::Trammel, Point3D::new(5500, 600, 0));
        assert_eq!(
            despise.map(|r| (r.name, r.kind)),
            Some(("Despise", RegionKind::Dungeon))
        );
        assert_eq!(
            at(Facet::Felucca, Point3D::new(1000, 1000, 0)),
            None,
            "the wild"
        );
        assert_eq!(at(Facet::Ilshenar, Point3D::new(1500, 1622, 0)), None);
    }

    #[test]
    fn areas_stop_before_their_end() {
        let area = Area::new(10, 20, 12, 22);
        assert!(area.contains(10, 20) && area.contains(11, 21));
        assert!(!area.contains(12, 21) && !area.contains(11, 22));
    }

    #[test]
    fn every_region_has_a_name_and_an_area() {
        for region in BRITANNIA {
            assert!(!region.name.is_empty());
            assert!(!region.area.is_empty(), "{}", region.name);
            for area in region.area {
                assert!(area.x1 < area.x2 && area.y1 < area.y2, "{}", region.name);
            }
        }
    }
}
