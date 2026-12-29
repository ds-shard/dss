//! Cycle 16 (RFC-0065 §5, issue #523): the compiler's static map of each of the five blueprints
//! is walked from the street to every room of every storey by the same step rules the game uses,
//! with the ground at Z 0, 10 and 40.

use std::collections::BTreeMap;
use std::path::Path;

use dss_bim_compiler::{Blueprint, BuildingMap, Library, MaterialArt, map};
use uo_data::{ClientData, FacetImages, TileFlags};
use uo_types::{Facet, Point3D};

const W: usize = 64;
const H: usize = 64;
/// Local tile origin inside the synthetic facet.
const OX: i32 = 20;
const OY: i32 = 20;

fn art_flags(library: &Library) -> BTreeMap<u16, (u64, u8)> {
    let mut found = BTreeMap::new();
    let wall = (TileFlags::IMPASSABLE | TileFlags::WALL).bits();
    let floor = TileFlags::SURFACE.bits();
    for art in library.projection.materials.values() {
        match art {
            MaterialArt::Wall {
                south,
                corner,
                east,
                post,
                window_south,
                window_east,
            } => {
                for id in [south, corner, east, post, window_south, window_east] {
                    found.insert(*id, (wall, 20));
                }
            }
            MaterialArt::Roof {
                north,
                east,
                south,
                west,
                ridge_ns,
                ridge_ew,
            } => {
                for id in [north, east, south, west, ridge_ns, ridge_ew] {
                    found.insert(*id, (floor, 0));
                }
            }
        }
    }
    for floors in library.projection.floors.values() {
        for &id in floors.ground.iter().chain(&floors.upper) {
            found.insert(id, (floor, 0));
        }
    }
    if let Some(stairs) = &library.projection.stairs {
        found.insert(stairs.block, (floor, 5));
        let step = (TileFlags::SURFACE | TileFlags::BRIDGE).bits();
        for id in [stairs.north, stairs.west, stairs.south, stairs.east] {
            found.insert(id, (step, 5));
        }
    }
    found
}

/// A modern 64-bit-flags `tiledata.mul` with land tile 3 walkable and the given statics.
fn tiledata(flags: &BTreeMap<u16, (u64, u8)>) -> Vec<u8> {
    const LAND_GROUPS: usize = 512;
    const LAND_RECORD: usize = 8 + 2 + 20;
    const STATIC_RECORD: usize = 8 + 13 + 20;
    let mut out = vec![0u8; LAND_GROUPS * (4 + 32 * LAND_RECORD)];
    let max_id = flags.keys().copied().max().unwrap_or(0);
    let groups = usize::from(max_id) / 32 + 1;
    let base = out.len();
    out.resize(base + groups * (4 + 32 * STATIC_RECORD), 0);
    for (&id, &(bits, height)) in flags {
        let at = base
            + usize::from(id) / 32 * (4 + 32 * STATIC_RECORD)
            + 4
            + usize::from(id) % 32 * STATIC_RECORD;
        out[at..at + 8].copy_from_slice(&bits.to_le_bytes());
        out[at + 20] = height;
    }
    out
}

fn facet_images(plan: &BuildingMap, ground: i8) -> Result<FacetImages, String> {
    let mut map_bytes = Vec::new();
    for _bx in 0..W / 8 {
        for _by in 0..H / 8 {
            map_bytes.extend_from_slice(&[0u8; 4]);
            for _ in 0..64 {
                map_bytes.extend_from_slice(&3u16.to_le_bytes());
                map_bytes.push(ground as u8);
            }
        }
    }
    let blocks = (W / 8) * (H / 8);
    let mut buckets: Vec<Vec<[u8; 7]>> = vec![Vec::new(); blocks];
    for piece in &plan.statics {
        let x = OX + piece.at[0];
        let y = OY + piece.at[1];
        if !(0..W as i32).contains(&x) || !(0..H as i32).contains(&y) {
            return Err(format!("static {:?} is off the synthetic map", piece));
        }
        let z = i32::from(ground) + i32::from(piece.z);
        let z = i8::try_from(z).map_err(|_| format!("static z {z} does not fit i8"))?;
        let block = (x as usize / 8) * (H / 8) + y as usize / 8;
        let mut record = [0u8; 7];
        record[0..2].copy_from_slice(&piece.id.to_le_bytes());
        record[2] = (x as usize % 8) as u8;
        record[3] = (y as usize % 8) as u8;
        record[4] = z as u8;
        record[5..7].copy_from_slice(&piece.hue.to_le_bytes());
        buckets[block].push(record);
    }
    let mut staidx = Vec::new();
    let mut statics = Vec::new();
    for records in &buckets {
        if records.is_empty() {
            staidx.extend_from_slice(&u32::MAX.to_le_bytes());
            staidx.extend_from_slice(&0u32.to_le_bytes());
            staidx.extend_from_slice(&0u32.to_le_bytes());
        } else {
            let lookup = u32::try_from(statics.len()).map_err(|_| "statics too large")?;
            let length = u32::try_from(records.len() * 7).map_err(|_| "static block too large")?;
            staidx.extend_from_slice(&lookup.to_le_bytes());
            staidx.extend_from_slice(&length.to_le_bytes());
            staidx.extend_from_slice(&0u32.to_le_bytes());
            for record in records {
                statics.extend_from_slice(record);
            }
        }
    }
    Ok(FacetImages {
        facet: Facet::Felucca,
        width: W as u16,
        height: H as u16,
        map: map_bytes,
        staidx,
        statics,
    })
}

#[test]
fn the_street_reaches_every_room_of_every_blueprint_at_ground_0_10_40() -> Result<(), String> {
    let blueprints = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../blueprints");
    let library = Library::open(&blueprints)?;
    let flags = art_flags(&library);
    let tiledata = tiledata(&flags);
    let mut paths: Vec<_> = std::fs::read_dir(blueprints.join("buildings"))
        .map_err(|err| err.to_string())?
        .map(|entry| entry.map(|it| it.path()).map_err(|err| err.to_string()))
        .collect::<Result<_, _>>()?;
    paths.retain(|path| path.extension().is_some_and(|ext| ext == "toml"));
    paths.sort();
    assert_eq!(paths.len(), 5, "the catalogue has five blueprints");
    for path in paths {
        let text = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
        let source = Blueprint::parse(&text).map_err(|err| err.to_string())?;
        let compiled = library.compile(&source, &BTreeMap::new(), 0)?;
        let building = compiled
            .sound()
            .map_err(|findings| format!("{:?}", findings))?;
        let plan = map::project(&building, &library.projection).map_err(|err| err.to_string())?;
        for ground in [0i8, 10, 40] {
            let images = facet_images(&plan, ground)?;
            let data =
                ClientData::from_memory(&tiledata, vec![images]).map_err(|err| err.to_string())?;
            let street = Point3D::new((OX - 2) as u16, (OY + 2) as u16, ground);
            assert!(
                data.top_z(Facet::Felucca, street.x, street.y)
                    .map_err(|err| err.to_string())?
                    .is_some(),
                "{}: the street at {street:?} is not standable",
                building.id
            );
            for (nth, cell) in building.cells.iter().enumerate() {
                let room = &plan.rooms[nth];
                assert_eq!(room.cell, cell.id);
                let z = i32::from(ground) + cell.floor_z_mm / 100;
                let target_z = i8::try_from(z).map_err(|_| format!("target z {z}"))?;
                let mut reached = false;
                for tile in room.tiles.tiles() {
                    let wx = u16::try_from(OX + tile[0]).map_err(|_| "x off map")?;
                    let wy = u16::try_from(OY + tile[1]).map_err(|_| "y off map")?;
                    let rest = data
                        .rest_z(Facet::Felucca, wx, wy, target_z)
                        .map_err(|err| err.to_string())?;
                    if rest != Some(target_z) {
                        continue;
                    }
                    let path = data
                        .find_path(
                            Facet::Felucca,
                            street,
                            Point3D::new(wx, wy, target_z),
                            16_384,
                        )
                        .map_err(|err| err.to_string())?;
                    if path.is_some() {
                        reached = true;
                        break;
                    }
                }
                if !reached {
                    return Err(format!(
                        "{} at ground Z {ground}: no way from the street to cell/{} (storey {})",
                        building.id, cell.id, cell.level
                    ));
                }
            }
        }
    }
    Ok(())
}

fn materials_flags(materials: &uo_data::places::Materials) -> BTreeMap<u16, (u64, u8)> {
    let mut found = BTreeMap::new();
    let wall = (TileFlags::IMPASSABLE | TileFlags::WALL).bits();
    let floor = TileFlags::SURFACE.bits();
    for entry in materials.walls.values() {
        for id in [
            entry.south,
            entry.corner,
            entry.east,
            entry.post,
            entry.window_south,
            entry.window_east,
        ]
        .into_iter()
        .chain(entry.parapet)
        {
            found.insert(id, (wall, 20));
        }
    }
    for entry in materials.roofs.values() {
        for id in [
            entry.north,
            entry.east,
            entry.south,
            entry.west,
            entry.ridge_ns,
            entry.ridge_ew,
        ] {
            found.insert(id, (floor, 0));
        }
    }
    for &id in materials
        .floors
        .ground
        .iter()
        .chain(&materials.floors.upper)
    {
        found.insert(id, (floor, 0));
    }
    found.insert(materials.stairs.block, (floor, 5));
    let step = (TileFlags::SURFACE | TileFlags::BRIDGE).bits();
    for id in [
        materials.stairs.north,
        materials.stairs.west,
        materials.stairs.south,
        materials.stairs.east,
    ] {
        found.insert(id, (step, 5));
    }
    found
}

fn places_facet_images(
    projected: &uo_data::places::ProjectedBuilding,
    ground: i8,
) -> Result<FacetImages, String> {
    let mut map_bytes = Vec::new();
    for _bx in 0..W / 8 {
        for _by in 0..H / 8 {
            map_bytes.extend_from_slice(&[0u8; 4]);
            for _ in 0..64 {
                map_bytes.extend_from_slice(&3u16.to_le_bytes());
                map_bytes.push(ground as u8);
            }
        }
    }
    let blocks = (W / 8) * (H / 8);
    let mut buckets: Vec<Vec<[u8; 7]>> = vec![Vec::new(); blocks];
    for piece in &projected.statics {
        let x = OX + piece.at[0];
        let y = OY + piece.at[1];
        if !(0..W as i32).contains(&x) || !(0..H as i32).contains(&y) {
            return Err(format!("static {piece:?} is off the synthetic map"));
        }
        let z = i32::from(ground) + i32::from(piece.z);
        let z = i8::try_from(z).map_err(|_| format!("static z {z} does not fit i8"))?;
        let block = (x as usize / 8) * (H / 8) + y as usize / 8;
        let mut record = [0u8; 7];
        record[0..2].copy_from_slice(&piece.id.to_le_bytes());
        record[2] = (x as usize % 8) as u8;
        record[3] = (y as usize % 8) as u8;
        record[4] = z as u8;
        record[5..7].copy_from_slice(&piece.hue.to_le_bytes());
        buckets[block].push(record);
    }
    let mut staidx = Vec::new();
    let mut statics = Vec::new();
    for records in &buckets {
        if records.is_empty() {
            staidx.extend_from_slice(&u32::MAX.to_le_bytes());
            staidx.extend_from_slice(&0u32.to_le_bytes());
            staidx.extend_from_slice(&0u32.to_le_bytes());
        } else {
            let lookup = u32::try_from(statics.len()).map_err(|_| "statics too large")?;
            let length = u32::try_from(records.len() * 7).map_err(|_| "static block too large")?;
            staidx.extend_from_slice(&lookup.to_le_bytes());
            staidx.extend_from_slice(&length.to_le_bytes());
            staidx.extend_from_slice(&0u32.to_le_bytes());
            for record in records {
                statics.extend_from_slice(record);
            }
        }
    }
    Ok(FacetImages {
        facet: Facet::Felucca,
        width: W as u16,
        height: H as u16,
        map: map_bytes,
        staidx,
        statics,
    })
}

/// Converged Cycle 16 (RFC-0067 §3, §4, §7): every embedded `data/places/` building is walkable
/// from the street tile right outside its front door to every room of every storey at Z 0, 10, 40.
#[test]
fn places_buildings_are_walkable_from_street_to_every_room() -> Result<(), String> {
    let materials = uo_data::places::Materials::embedded().map_err(|err| err.to_string())?;
    let places = uo_data::places::Places::embedded().map_err(|err| err.to_string())?;
    let flags = materials_flags(&materials);
    let tiledata = tiledata(&flags);
    let mut count = 0usize;
    for place in places.iter() {
        if !matches!(place.body(), uo_data::places::Body::Building(_)) {
            continue;
        }
        count += 1;
        let projected = place.project_building(&materials, 0)?;
        for ground in [0i8, 10, 40] {
            let images = places_facet_images(&projected, ground)?;
            let data =
                ClientData::from_memory(&tiledata, vec![images]).map_err(|err| err.to_string())?;
            let street = Point3D::new(
                u16::try_from(OX + projected.step[0]).map_err(|_| "street x off map")?,
                u16::try_from(OY + projected.step[1]).map_err(|_| "street y off map")?,
                ground,
            );
            assert!(
                data.top_z(Facet::Felucca, street.x, street.y)
                    .map_err(|err| err.to_string())?
                    .is_some(),
                "{}: street at {street:?} is not standable",
                projected.id
            );
            for room in &projected.rooms {
                let target_z = i8::try_from(i32::from(ground) + i32::from(room.z))
                    .map_err(|_| format!("target z overflow for {}", projected.id))?;
                let mut reached = false;
                for tile in &room.tiles {
                    let wx = u16::try_from(OX + tile[0]).map_err(|_| "x off map")?;
                    let wy = u16::try_from(OY + tile[1]).map_err(|_| "y off map")?;
                    let rest = data
                        .rest_z(Facet::Felucca, wx, wy, target_z)
                        .map_err(|err| err.to_string())?;
                    if rest != Some(target_z) {
                        continue;
                    }
                    let path = data
                        .find_path(
                            Facet::Felucca,
                            street,
                            Point3D::new(wx, wy, target_z),
                            16_384,
                        )
                        .map_err(|err| err.to_string())?;
                    if path.is_some() {
                        reached = true;
                        break;
                    }
                }
                if !reached {
                    return Err(format!(
                        "{} at ground Z {ground}: no way from the street to room {} (storey {})",
                        projected.id, room.id, room.storey
                    ));
                }
            }
        }
    }
    assert_eq!(count, 6, "aurora_house plus the 5 redesigned buildings");
    Ok(())
}
