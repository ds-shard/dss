//! Component JSON for buildings of rooms and their parts (RFC-0065 §4). The op-log writes a plan
//! with the same shapes.

use serde::{Deserialize, Serialize};
use uo_ecsr::{
    AirtightDirty, BlueprintKey, BoundarySegment, CellAtmosphere, Enclosure, Permeability,
    SpaceCell, StructureRoot, VerticalLink, WallPortal, WallPortalKind, WallPortalState,
};
use uo_types::{Point3D, TileRect};

use super::ComponentJson;
use crate::error::DbError;

/// `{"blueprint_hash": "00…", "origin": [10, 20, 0], "rotation": 1, "footprint": [10, 20, 17, 23]}`:
/// the hash as 64 hexadecimal digits, the footprint by its west, north, east and south edge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StructureRootJson {
    blueprint_hash: String,
    origin: (u16, u16, i8),
    rotation: u8,
    footprint: [u16; 4],
    /// Written only when it is so: a building that keeps its own walls is stored as it always was.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    walls_on_map: bool,
}

/// `{"key": "00000000000000ff"}`: 16 hexadecimal digits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BlueprintKeyJson {
    key: String,
}

/// `{"level": 0, "min_q": [0, 0], "max_q": [20, 16], "floor_z_mm": 0, "clear_height_mm": 2500,
/// "volume_dm3": 50000, "enclosure": "indoor", "playable": true, "cutaway_group": 1}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SpaceCellJson {
    level: i16,
    min_q: [i32; 2],
    max_q: [i32; 2],
    floor_z_mm: i32,
    clear_height_mm: u32,
    volume_dm3: u32,
    enclosure: String,
    playable: bool,
    cutaway_group: u16,
}

/// `{"level": 0, "p0_q": [0, 0], "p1_q": [20, 0], "thickness_mm": 200, "height_mm": 2500,
/// "assembly": 1, "hp": 500, "max_hp": 600, "load_bearing": true, "flammability": 700,
/// "through": [0, 125, 0, 100]}`: what goes through is sight, sound, gas and heat, per mille.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BoundarySegmentJson {
    level: i16,
    p0_q: [i32; 2],
    p1_q: [i32; 2],
    thickness_mm: u16,
    height_mm: u32,
    assembly: u16,
    hp: u32,
    max_hp: u32,
    load_bearing: bool,
    flammability: u16,
    through: [u16; 4],
}

/// `{"offset_q": 4, "width_q": 4, "sill_mm": 0, "head_mm": 2100, "kind": "door",
/// "state": "open", "leaf": [0, 200, 50, 300]}`: what the leaf leaves of sight, sound, gas and
/// heat, per mille.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WallPortalJson {
    offset_q: u16,
    width_q: u16,
    sill_mm: u16,
    head_mm: u16,
    kind: String,
    state: String,
    leaf: [u16; 4],
}

/// `{}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AirtightDirtyJson {}

/// `{"smoke": 1200, "heat_milli_c": 85000}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CellAtmosphereJson {
    smoke: u32,
    heat_milli_c: i32,
}

/// `{"width_q": 4, "clear_height_mm": 3000, "through": [600, 850, 800, 800]}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VerticalLinkJson {
    width_q: u16,
    clear_height_mm: u32,
    through: [u16; 4],
}

/// A blueprint's hash as 64 hexadecimal digits.
pub(crate) fn hash_text(hash: &[u8; 32]) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn parse_hash(text: &str, context: &str) -> Result<[u8; 32], DbError> {
    let mut hash = [0; 32];
    let digits = text.len() == 64 && text.bytes().all(|it| it.is_ascii_hexdigit());
    for (nth, byte) in hash.iter_mut().enumerate() {
        let read = text
            .get(nth * 2..nth * 2 + 2)
            .and_then(|it| u8::from_str_radix(it, 16).ok());
        *byte = match read {
            Some(read) if digits => read,
            _ => {
                let why = format_args!("{text:?} is no BLAKE3 hash");
                return Err(DbError::invalid(context, why));
            }
        };
    }
    Ok(hash)
}

/// A [`BlueprintKey`] as 16 hexadecimal digits.
pub(crate) fn key_text(key: u64) -> String {
    format!("{key:016x}")
}

pub(crate) fn parse_key(text: &str, context: &str) -> Result<u64, DbError> {
    u64::from_str_radix(text, 16)
        .ok()
        .filter(|&key| key_text(key) == text)
        .ok_or_else(|| DbError::invalid(context, format_args!("{text:?} is no blueprint key")))
}

/// Reads a code, or says what it was meant to be.
pub(crate) fn code<T>(
    what: &str,
    text: &str,
    read: Option<T>,
    context: &str,
) -> Result<T, DbError> {
    read.ok_or_else(|| DbError::invalid(context, format_args!("{text:?} is no {what}")))
}

const fn per_mille(it: Permeability) -> [u16; 4] {
    [it.sight, it.sound, it.gas, it.heat]
}

const fn permeability([sight, sound, gas, heat]: [u16; 4]) -> Permeability {
    Permeability {
        sight,
        sound,
        gas,
        heat,
    }
}

impl ComponentJson for StructureRootJson {
    type Domain = StructureRoot;

    fn from_domain(value: &StructureRoot) -> Self {
        Self {
            blueprint_hash: hash_text(&value.blueprint_hash),
            origin: (value.origin.x, value.origin.y, value.origin.z),
            rotation: value.rotation,
            footprint: value.footprint.edges(),
            walls_on_map: value.walls_on_map,
        }
    }

    fn into_domain(self, context: &str) -> Result<StructureRoot, DbError> {
        let (x, y, z) = self.origin;
        let footprint = TileRect::from_edges(self.footprint)
            .ok_or_else(|| DbError::invalid(context, "a footprint the wrong way round"))?;
        Ok(StructureRoot {
            blueprint_hash: parse_hash(&self.blueprint_hash, context)?,
            origin: Point3D::new(x, y, z),
            rotation: self.rotation,
            footprint,
            walls_on_map: self.walls_on_map,
        })
    }
}

impl ComponentJson for BlueprintKeyJson {
    type Domain = BlueprintKey;

    fn from_domain(value: &BlueprintKey) -> Self {
        Self {
            key: key_text(value.0),
        }
    }

    fn into_domain(self, context: &str) -> Result<BlueprintKey, DbError> {
        parse_key(&self.key, context).map(BlueprintKey)
    }
}

impl ComponentJson for SpaceCellJson {
    type Domain = SpaceCell;

    fn from_domain(value: &SpaceCell) -> Self {
        Self {
            level: value.level,
            min_q: value.min_q,
            max_q: value.max_q,
            floor_z_mm: value.floor_z_mm,
            clear_height_mm: value.clear_height_mm,
            volume_dm3: value.volume_dm3,
            enclosure: value.enclosure.as_str().to_owned(),
            playable: value.playable,
            cutaway_group: value.cutaway_group,
        }
    }

    fn into_domain(self, context: &str) -> Result<SpaceCell, DbError> {
        let enclosure = Enclosure::parse(&self.enclosure);
        Ok(SpaceCell {
            level: self.level,
            min_q: self.min_q,
            max_q: self.max_q,
            floor_z_mm: self.floor_z_mm,
            clear_height_mm: self.clear_height_mm,
            volume_dm3: self.volume_dm3,
            enclosure: code("enclosure", &self.enclosure, enclosure, context)?,
            playable: self.playable,
            cutaway_group: self.cutaway_group,
        })
    }
}

impl ComponentJson for BoundarySegmentJson {
    type Domain = BoundarySegment;

    fn from_domain(value: &BoundarySegment) -> Self {
        Self {
            level: value.level,
            p0_q: value.p0_q,
            p1_q: value.p1_q,
            thickness_mm: value.thickness_mm,
            height_mm: value.height_mm,
            assembly: value.assembly,
            hp: value.hp,
            max_hp: value.max_hp,
            load_bearing: value.load_bearing,
            flammability: value.flammability,
            through: per_mille(value.through),
        }
    }

    fn into_domain(self, _context: &str) -> Result<BoundarySegment, DbError> {
        Ok(BoundarySegment {
            level: self.level,
            p0_q: self.p0_q,
            p1_q: self.p1_q,
            thickness_mm: self.thickness_mm,
            height_mm: self.height_mm,
            assembly: self.assembly,
            hp: self.hp,
            max_hp: self.max_hp,
            load_bearing: self.load_bearing,
            flammability: self.flammability,
            through: permeability(self.through),
        })
    }
}

impl ComponentJson for WallPortalJson {
    type Domain = WallPortal;

    fn from_domain(value: &WallPortal) -> Self {
        Self {
            offset_q: value.offset_q,
            width_q: value.width_q,
            sill_mm: value.sill_mm,
            head_mm: value.head_mm,
            kind: value.kind.as_str().to_owned(),
            state: value.state.as_str().to_owned(),
            leaf: per_mille(value.leaf),
        }
    }

    fn into_domain(self, context: &str) -> Result<WallPortal, DbError> {
        let (kind, state) = (
            WallPortalKind::parse(&self.kind),
            WallPortalState::parse(&self.state),
        );
        Ok(WallPortal {
            offset_q: self.offset_q,
            width_q: self.width_q,
            sill_mm: self.sill_mm,
            head_mm: self.head_mm,
            kind: code("kind of portal", &self.kind, kind, context)?,
            state: code("state of a portal", &self.state, state, context)?,
            leaf: permeability(self.leaf),
        })
    }
}

impl ComponentJson for AirtightDirtyJson {
    type Domain = AirtightDirty;

    fn from_domain(_: &AirtightDirty) -> Self {
        Self {}
    }

    fn into_domain(self, _context: &str) -> Result<AirtightDirty, DbError> {
        Ok(AirtightDirty)
    }
}

impl ComponentJson for CellAtmosphereJson {
    type Domain = CellAtmosphere;

    fn from_domain(value: &CellAtmosphere) -> Self {
        Self {
            smoke: value.smoke,
            heat_milli_c: value.heat_milli_c,
        }
    }

    fn into_domain(self, _context: &str) -> Result<CellAtmosphere, DbError> {
        Ok(CellAtmosphere {
            smoke: self.smoke,
            heat_milli_c: self.heat_milli_c,
        })
    }
}

impl ComponentJson for VerticalLinkJson {
    type Domain = VerticalLink;

    fn from_domain(value: &VerticalLink) -> Self {
        Self {
            width_q: value.width_q,
            clear_height_mm: value.clear_height_mm,
            through: per_mille(value.through),
        }
    }

    fn into_domain(self, _context: &str) -> Result<VerticalLink, DbError> {
        Ok(VerticalLink {
            width_q: self.width_q,
            clear_height_mm: self.clear_height_mm,
            through: permeability(self.through),
        })
    }
}

#[cfg(test)]
pub(super) fn samples() -> Vec<(uo_ecsr::SnapshotComponent, &'static str)> {
    use uo_ecsr::SnapshotComponent as Stored;

    let mut blueprint_hash = [0; 32];
    blueprint_hash[0] = 0xAB;
    let portal = WallPortal {
        offset_q: 4,
        width_q: 4,
        sill_mm: 0,
        head_mm: 2_100,
        kind: WallPortalKind::Door,
        state: WallPortalState::Barricaded,
        leaf: permeability([0, 200, 50, 300]),
    };
    let mut out = vec![
        (
            Stored::StructureRoot(StructureRoot {
                blueprint_hash,
                origin: Point3D::new(10, 20, -5),
                rotation: 1,
                footprint: TileRect::new(7, 20, 10, 27),
                walls_on_map: false,
            }),
            r#"{"blueprint_hash":"ab00000000000000000000000000000000000000000000000000000000000000","origin":[10,20,-5],"rotation":1,"footprint":[7,20,10,27]}"#,
        ),
        (
            Stored::StructureRoot(StructureRoot {
                blueprint_hash,
                origin: Point3D::new(10, 20, 0),
                rotation: 0,
                footprint: TileRect::new(10, 20, 17, 23),
                walls_on_map: true,
            }),
            r#"{"blueprint_hash":"ab00000000000000000000000000000000000000000000000000000000000000","origin":[10,20,0],"rotation":0,"footprint":[10,20,17,23],"walls_on_map":true}"#,
        ),
        (
            Stored::BlueprintKey(BlueprintKey(0xF0_0000_00FF)),
            r#"{"key":"000000f0000000ff"}"#,
        ),
        (
            Stored::BoundarySegment(BoundarySegment {
                level: 0,
                p0_q: [40, 80],
                p1_q: [60, 80],
                thickness_mm: 200,
                height_mm: 2_500,
                assembly: 1,
                hp: 500,
                max_hp: 600,
                load_bearing: true,
                flammability: 700,
                through: permeability([0, 125, 0, 100]),
            }),
            r#"{"level":0,"p0_q":[40,80],"p1_q":[60,80],"thickness_mm":200,"height_mm":2500,"assembly":1,"hp":500,"max_hp":600,"load_bearing":true,"flammability":700,"through":[0,125,0,100]}"#,
        ),
        (
            Stored::WallPortal(portal),
            r#"{"offset_q":4,"width_q":4,"sill_mm":0,"head_mm":2100,"kind":"door","state":"barricaded","leaf":[0,200,50,300]}"#,
        ),
        (
            Stored::WallPortal(WallPortal {
                kind: WallPortalKind::Breach,
                state: WallPortalState::Open,
                leaf: Permeability::CLEAR,
                ..portal
            }),
            r#"{"offset_q":4,"width_q":4,"sill_mm":0,"head_mm":2100,"kind":"breach","state":"open","leaf":[1000,1000,1000,1000]}"#,
        ),
        (Stored::AirtightDirty(AirtightDirty), "{}"),
        (
            Stored::CellAtmosphere(CellAtmosphere {
                smoke: 1_200,
                heat_milli_c: 85_000,
            }),
            r#"{"smoke":1200,"heat_milli_c":85000}"#,
        ),
        (
            Stored::VerticalLink(VerticalLink {
                width_q: 4,
                clear_height_mm: 3_000,
                through: permeability([600, 850, 800, 800]),
            }),
            r#"{"width_q":4,"clear_height_mm":3000,"through":[600,850,800,800]}"#,
        ),
    ];
    let cell = |enclosure| {
        Stored::SpaceCell(SpaceCell {
            level: 0,
            min_q: [40, 80],
            max_q: [60, 96],
            floor_z_mm: 0,
            clear_height_mm: 2_500,
            volume_dm3: 50_000,
            enclosure,
            playable: true,
            cutaway_group: 1,
        })
    };
    out.push((
        cell(Enclosure::Indoor),
        r#"{"level":0,"min_q":[40,80],"max_q":[60,96],"floor_z_mm":0,"clear_height_mm":2500,"volume_dm3":50000,"enclosure":"indoor","playable":true,"cutaway_group":1}"#,
    ));
    out.push((
        cell(Enclosure::SemiOpen),
        r#"{"level":0,"min_q":[40,80],"max_q":[60,96],"floor_z_mm":0,"clear_height_mm":2500,"volume_dm3":50000,"enclosure":"semi_open","playable":true,"cutaway_group":1}"#,
    ));
    out
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_and_a_key_are_read_back_or_refused() {
        let hash = core::array::from_fn(|nth| u8::try_from(nth * 7).expect("a byte"));
        assert_eq!(parse_hash(&hash_text(&hash), "").expect("a hash"), hash);
        let long = "0".repeat(66);
        let signed = format!("+1{}", "0".repeat(62));
        for wrong in ["", "ab", &long, &signed, &"g".repeat(64), &"é".repeat(32)] {
            assert!(parse_hash(wrong, "").is_err(), "{wrong}");
        }
        assert_eq!(parse_key("00000000000000ff", "").expect("a key"), 255);
        for wrong in ["", "ff", "00000000000000FF", "+0000000000000ff"] {
            assert!(parse_key(wrong, "").is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_word_no_building_knows_is_refused() {
        let cell = SpaceCellJson {
            enclosure: "cosy".to_owned(),
            ..SpaceCellJson::from_domain(&SpaceCell::default())
        };
        assert!(cell.into_domain("a cell").is_err());
        let portal = WallPortalJson {
            state: "ajar".to_owned(),
            ..WallPortalJson::from_domain(&WallPortal::default())
        };
        assert!(portal.into_domain("a portal").is_err());
    }
}
