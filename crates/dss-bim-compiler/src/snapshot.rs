//! `.dssbim`: a compiled building in bytes (RFC-0065 §5). Little-endian, every list and text with
//! its length first, and the BLAKE3 of all of it at the end. The same building gives the same
//! bytes, so that hash names the building.

use thiserror::Error;

use crate::building::{
    Building, Cell, Enclosure, Portal, PortalKind, PortalState, StairLink, Transmission, Wall,
};

const MAGIC: &[u8; 6] = b"DSSBIM";
/// The current version of the format (v2 adds vertical `stairs` links; v3 adds the material
/// profile whose floor art the compiler uses when projecting the building onto the map).
pub const VERSION: u16 = 3;
const HASH: usize = 32;

/// Why bytes are no building.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SnapshotError {
    /// They are something else, or of another version.
    #[error("no .dssbim of version {VERSION}")]
    Format,
    /// They are not what the hash at their end was made of.
    #[error("its bytes are not those its hash is of")]
    Damaged,
    /// They end too soon, go on too long, or hold a value there is not.
    #[error("{0}")]
    Content(&'static str),
}

/// The building in bytes.
#[must_use]
pub fn encode(it: &Building) -> Vec<u8> {
    let mut out = Out(MAGIC.to_vec());
    out.bytes(&VERSION.to_le_bytes());
    out.text(&it.id);
    out.text(&it.profile);
    out.bytes(&it.seed.to_le_bytes());
    out.list(&it.params, |out, (name, value)| {
        out.text(name);
        out.bytes(&value.to_le_bytes());
    });
    out.list(&it.assemblies, |out, (number, name)| {
        out.bytes(&number.to_le_bytes());
        out.text(name);
    });
    out.list(&it.cells, |out, cell| {
        out.text(&cell.id);
        out.bytes(&cell.key.to_le_bytes());
        out.bytes(&cell.level.to_le_bytes());
        out.point(cell.min_q);
        out.point(cell.max_q);
        out.bytes(&cell.floor_z_mm.to_le_bytes());
        out.bytes(&cell.clear_height_mm.to_le_bytes());
        out.bytes(&cell.volume_dm3.to_le_bytes());
        out.0.push(match cell.enclosure {
            Enclosure::Indoor => 0,
            Enclosure::SemiOpen => 1,
            Enclosure::Outdoor => 2,
        });
        out.0.push(cell.playable.into());
        out.maybe(cell.cover);
        out.bytes(&cell.cutaway_group.to_le_bytes());
        out.list(&cell.tags, |out, tag| out.text(tag));
    });
    out.list(&it.walls, |out, wall| {
        out.bytes(&wall.key.to_le_bytes());
        out.bytes(&wall.level.to_le_bytes());
        out.point(wall.p0_q);
        out.point(wall.p1_q);
        out.bytes(&wall.thickness_mm.to_le_bytes());
        out.bytes(&wall.height_mm.to_le_bytes());
        out.bytes(&wall.assembly.to_le_bytes());
        out.bytes(&wall.max_hp.to_le_bytes());
        out.0.push(wall.load_bearing.into());
        out.bytes(&wall.flammability.to_le_bytes());
        out.through(wall.through);
        wall.sides.iter().for_each(|&side| out.maybe(side));
    });
    out.list(&it.portals, |out, portal| {
        out.text(&portal.id);
        out.bytes(&portal.key.to_le_bytes());
        out.bytes(&portal.wall.to_le_bytes());
        portal.sides.iter().for_each(|&side| out.maybe(side));
        out.bytes(&portal.offset_q.to_le_bytes());
        out.bytes(&portal.width_q.to_le_bytes());
        out.bytes(&portal.sill_mm.to_le_bytes());
        out.bytes(&portal.head_mm.to_le_bytes());
        out.0.push(match portal.kind {
            PortalKind::Door => 0,
            PortalKind::Window => 1,
            PortalKind::Archway => 2,
        });
        out.0.push(match portal.state {
            PortalState::Open => 0,
            PortalState::Closed => 1,
            PortalState::Locked => 2,
            PortalState::Barricaded => 3,
        });
        out.through(portal.leaf);
        out.text(&portal.material);
    });
    out.list(&it.stairs, |out, stair| {
        out.text(&stair.id);
        out.bytes(&stair.key.to_le_bytes());
        out.bytes(&stair.from_cell.to_le_bytes());
        out.bytes(&stair.to_cell.to_le_bytes());
        out.bytes(&stair.width_q.to_le_bytes());
        out.bytes(&stair.clear_height_mm.to_le_bytes());
        out.through(stair.through);
    });
    let hash = blake3::hash(&out.0);
    out.bytes(hash.as_bytes());
    out.0
}

/// The hash a `.dssbim` ends in, which names the building.
///
/// # Errors
/// The bytes are no `.dssbim`, or not whole.
pub fn hash(bytes: &[u8]) -> Result<[u8; HASH], SnapshotError> {
    whole(bytes).map(|(_, _, hash)| hash)
}

/// What comes before the hash, its format version, and the hash.
fn whole(bytes: &[u8]) -> Result<(u16, &[u8], [u8; HASH]), SnapshotError> {
    let (rest, hash) = bytes
        .split_last_chunk::<HASH>()
        .ok_or(SnapshotError::Format)?;
    let after_magic = rest.strip_prefix(MAGIC).ok_or(SnapshotError::Format)?;
    let (ver_bytes, content) = after_magic
        .split_first_chunk::<2>()
        .ok_or(SnapshotError::Format)?;
    let version = u16::from_le_bytes(*ver_bytes);
    if !(1..=VERSION).contains(&version) {
        return Err(SnapshotError::Format);
    }
    if blake3::hash(rest).as_bytes() != hash {
        return Err(SnapshotError::Damaged);
    }
    Ok((version, content, *hash))
}

/// The building `bytes` are of.
///
/// # Errors
/// The bytes are no `.dssbim`, not whole, or say what no building is.
pub fn decode(bytes: &[u8]) -> Result<Building, SnapshotError> {
    let (version, content, _) = whole(bytes)?;
    let mut from = In(content);
    let id = from.text()?;
    let profile = if version >= 3 {
        from.text()?
    } else {
        String::new()
    };
    let it = Building {
        id,
        profile,
        seed: u64::from_le_bytes(from.array()?),
        params: from.list(|from| Ok((from.text()?, i64::from_le_bytes(from.array()?))))?,
        assemblies: from.list(|from| Ok((from.u16()?, from.text()?)))?,
        cells: from.list(|from| {
            Ok(Cell {
                id: from.text()?,
                key: u64::from_le_bytes(from.array()?),
                level: i16::from_le_bytes(from.array()?),
                min_q: from.point()?,
                max_q: from.point()?,
                floor_z_mm: i32::from_le_bytes(from.array()?),
                clear_height_mm: from.u32()?,
                volume_dm3: from.u32()?,
                enclosure: match from.byte()? {
                    0 => Enclosure::Indoor,
                    1 => Enclosure::SemiOpen,
                    2 => Enclosure::Outdoor,
                    _ => return Err(SnapshotError::Content("an enclosure there is not")),
                },
                playable: from.truth()?,
                cover: from.maybe()?,
                cutaway_group: from.u16()?,
                tags: from.list(In::text)?,
            })
        })?,
        walls: from.list(|from| {
            Ok(Wall {
                key: u64::from_le_bytes(from.array()?),
                level: i16::from_le_bytes(from.array()?),
                p0_q: from.point()?,
                p1_q: from.point()?,
                thickness_mm: from.u16()?,
                height_mm: from.u32()?,
                assembly: from.u16()?,
                max_hp: from.u32()?,
                load_bearing: from.truth()?,
                flammability: from.u16()?,
                through: from.through()?,
                sides: [from.maybe()?, from.maybe()?],
            })
        })?,
        portals: from.list(|from| {
            Ok(Portal {
                id: from.text()?,
                key: u64::from_le_bytes(from.array()?),
                wall: from.u16()?,
                sides: [from.maybe()?, from.maybe()?],
                offset_q: from.u16()?,
                width_q: from.u16()?,
                sill_mm: from.u16()?,
                head_mm: from.u16()?,
                kind: match from.byte()? {
                    0 => PortalKind::Door,
                    1 => PortalKind::Window,
                    2 => PortalKind::Archway,
                    _ => return Err(SnapshotError::Content("a kind of portal there is not")),
                },
                state: match from.byte()? {
                    0 => PortalState::Open,
                    1 => PortalState::Closed,
                    2 => PortalState::Locked,
                    3 => PortalState::Barricaded,
                    _ => return Err(SnapshotError::Content("a state of a portal there is not")),
                },
                leaf: from.through()?,
                material: from.text()?,
            })
        })?,
        stairs: if version >= 2 {
            from.list(|from| {
                Ok(StairLink {
                    id: from.text()?,
                    key: u64::from_le_bytes(from.array()?),
                    from_cell: from.u16()?,
                    to_cell: from.u16()?,
                    width_q: from.u16()?,
                    clear_height_mm: from.u32()?,
                    through: from.through()?,
                })
            })?
        } else {
            Vec::new()
        },
    };
    if !from.0.is_empty() {
        return Err(SnapshotError::Content("something is left over"));
    }
    let cell = |side: &Option<u16>| side.is_none_or(|nth| usize::from(nth) < it.cells.len());
    let sides = it.walls.iter().flat_map(|wall| &wall.sides);
    let ends = it.portals.iter().flat_map(|portal| &portal.sides);
    let hosted = |portal: &Portal| usize::from(portal.wall) < it.walls.len();
    let stair_ok = |s: &StairLink| {
        usize::from(s.from_cell) < it.cells.len() && usize::from(s.to_cell) < it.cells.len()
    };
    if !sides.chain(ends).all(cell)
        || !it.portals.iter().all(hosted)
        || !it.stairs.iter().all(stair_ok)
    {
        return Err(SnapshotError::Content(
            "a part of it joins what is not there",
        ));
    }
    Ok(it)
}

struct Out(Vec<u8>);

impl Out {
    fn bytes(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    fn list<T>(&mut self, items: &[T], mut each: impl FnMut(&mut Self, &T)) {
        // The schema's own limits keep every list far below this.
        let count = u32::try_from(items.len()).unwrap_or(u32::MAX);
        self.bytes(&count.to_le_bytes());
        items.iter().for_each(|item| each(self, item));
    }

    fn text(&mut self, text: &str) {
        self.list(text.as_bytes(), |out, &byte| out.0.push(byte));
    }

    fn point(&mut self, [x, y]: [i32; 2]) {
        self.bytes(&x.to_le_bytes());
        self.bytes(&y.to_le_bytes());
    }

    fn maybe(&mut self, it: Option<u16>) {
        self.0.push(it.is_some().into());
        self.bytes(&it.unwrap_or(0).to_le_bytes());
    }

    fn through(&mut self, it: Transmission) {
        for part in [it.sight, it.sound, it.gas, it.heat] {
            self.bytes(&part.to_le_bytes());
        }
    }
}

struct In<'a>(&'a [u8]);

impl In<'_> {
    fn array<const N: usize>(&mut self) -> Result<[u8; N], SnapshotError> {
        let short = SnapshotError::Content("it ends too soon");
        let (head, rest) = self.0.split_first_chunk::<N>().ok_or(short)?;
        self.0 = rest;
        Ok(*head)
    }

    fn byte(&mut self) -> Result<u8, SnapshotError> {
        self.array::<1>().map(|[byte]| byte)
    }

    fn u16(&mut self) -> Result<u16, SnapshotError> {
        self.array().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Result<u32, SnapshotError> {
        self.array().map(u32::from_le_bytes)
    }

    fn truth(&mut self) -> Result<bool, SnapshotError> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(SnapshotError::Content("neither yes nor no")),
        }
    }

    fn list<T>(
        &mut self,
        mut each: impl FnMut(&mut Self) -> Result<T, SnapshotError>,
    ) -> Result<Vec<T>, SnapshotError> {
        // Grown as it is read: a count alone reserves nothing.
        (0..self.u32()?).map(|_| each(self)).collect()
    }

    fn text(&mut self) -> Result<String, SnapshotError> {
        let bytes = self.list(Self::byte)?;
        String::from_utf8(bytes).map_err(|_| SnapshotError::Content("a text that is none"))
    }

    fn point(&mut self) -> Result<[i32; 2], SnapshotError> {
        let mut end = || self.array().map(i32::from_le_bytes);
        Ok([end()?, end()?])
    }

    fn maybe(&mut self) -> Result<Option<u16>, SnapshotError> {
        let there = self.truth()?;
        let it = self.u16()?;
        Ok(there.then_some(it))
    }

    fn through(&mut self) -> Result<Transmission, SnapshotError> {
        Ok(Transmission {
            sight: self.u16()?,
            sound: self.u16()?,
            gas: self.u16()?,
            heat: self.u16()?,
        })
    }
}
