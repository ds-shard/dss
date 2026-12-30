//! Buckets of water, by packets (#640): where one is filled, what it puts out, and what it does not
//! reach.

use uo_data::rafdonia::is_walked_on;
use uo_ecsr::{MarkKind, MaterialState};

use super::city_fire::{Scene, in_a_house};
use super::floor1::{replays, ticks};
use super::lodes::{give, piles, said};
use super::portals::{ANN, sent};
use super::*;
use crate::bucket::{EMPTY, FULL};

const HERE: Facet = Facet::Felucca;

/// What Ann picks: a tile, with the graphic of the static there or zero for land.
type Spot = (Point3D, u16);

impl Scene {
    /// Puts `item_type` in Ann's pack.
    fn hand(&mut self, item_type: &str) -> Result<Serial, String> {
        self.state.ensure_backpack(self.ann);
        let pack = self.pack()?;
        give(&mut self.state, pack, item_type)
    }

    fn pack(&self) -> Result<Serial, String> {
        let pack = self.state.worn_backpack(self.ann);
        pack.ok_or_else(|| "a backpack".to_string())
    }

    /// The only bucket Ann has, and whether it is full.
    fn bucket(&self) -> Result<(Serial, bool), String> {
        let pack = self.pack()?;
        let of = |item_type, full| {
            let piles = piles(&self.state, pack, item_type).into_iter();
            piles.map(move |(item, _)| (item, full))
        };
        let all: Vec<_> = of(EMPTY, false).chain(of(FULL, true)).collect();
        match all[..] {
            [bucket] => Ok(bucket),
            _ => Err(format!("{all:?}")),
        }
    }

    /// Ann double-clicks her bucket and picks `at`. Returns what she hears then.
    async fn pour_at(&mut self, (at, graphic): Spot) -> Result<Vec<String>, String> {
        let (bucket, _) = self.bucket()?;
        self.state.handle_double_click(ANN, bucket, false).await;
        let packets = sent(&mut self.rx);
        let cursor = packets.iter().find_map(|(_, packet)| match packet {
            ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
            _ => None,
        });
        let answer = ClientPacket::TargetResponse {
            cursor_type: uo_protocol::TARGET_GROUND,
            cursor: cursor.ok_or("a target cursor")?,
            flags: 0,
            serial: Serial::ZERO,
            x: at.x,
            y: at.y,
            z: at.z,
            graphic,
        };
        self.state.handle_target_response(ANN, answer).await;
        Ok(said(&sent(&mut self.rx)))
    }

    /// The first tile of the city that is what `wanted` says, and a place to stand a step from it.
    fn beside(
        &self,
        wanted: impl Fn(&uo_data::ClientData, u16, u16) -> Option<Spot>,
    ) -> Result<(Spot, Point3D), String> {
        let land = self.state.config.terrain.as_deref().ok_or("a land")?;
        let island = self.state.config.rafdonia.as_deref().ok_or("an island")?;
        let around = island.buildings().iter().flat_map(|it| {
            let (west, north, east, south) = it.bounds;
            (north - 12..=south + 12)
                .flat_map(move |y| (west - 12..=east + 12).map(move |x| (x, y)))
        });
        let mut found = around.filter_map(|(x, y)| {
            let spot = wanted(land, x, y)?;
            let stand = (y - 1..=y + 1)
                .flat_map(|y| (x - 1..=x + 1).map(move |x| (x, y)))
                .find_map(|(x, y)| {
                    let z = land.rest_z(HERE, x, y, 0).ok().flatten()?;
                    (z.abs_diff(0) < 10).then_some(Point3D::new(x, y, z))
                })?;
            Some((spot, stand))
        });
        found.next().ok_or_else(|| "nowhere".to_string())
    }

    fn matter(&self, item: Serial) -> Result<MaterialState, String> {
        let state = self.state.world.material_state(item);
        state.map_err(|e| e.to_string())?.ok_or("no matter".into())
    }
}

/// A river, a canal or the sea.
fn open_water(land: &uo_data::ClientData, x: u16, y: u16) -> Option<Spot> {
    let cell = land.land(HERE, x, y).ok()?;
    let wet = land.tiledata().land(cell.id)?.flags.wet();
    wet.then_some((Point3D::new(x, y, cell.z), 0))
}

fn static_of(
    land: &uo_data::ClientData,
    (x, y): (u16, u16),
    wanted: impl Fn(u16) -> bool,
) -> Option<Spot> {
    let there = land.statics(HERE, x, y).ok()?;
    let it = there.iter().find(|it| wanted(it.id))?;
    Some((Point3D::new(x, y, it.z), it.id))
}

fn fountain(land: &uo_data::ClientData, x: u16, y: u16) -> Option<Spot> {
    let first = |id: u16| (0x1731..=0x1741).contains(&id) || (0x19C3..=0x19D3).contains(&id);
    static_of(land, (x, y), first)
}

fn floor(land: &uo_data::ClientData, x: u16, y: u16) -> Option<Spot> {
    static_of(land, (x, y), is_walked_on)
}

/// Ann fills her bucket in the canal, comes back to a wooden house where two chests burn and throws
/// it between them. They go out before any wall breaks and do not catch fire again, and the log
/// replays to the same. The walls that caught fire burn on: no water reaches them yet (#640).
#[tokio::test]
async fn a_bucket_of_water_puts_out_what_burns_before_a_wall_breaks() -> Result<(), String> {
    const THROWN_AT: u64 = 30;
    let mut scene = in_a_house(true, 2).await?;
    let home = scene.state.world.mobile_snapshot(scene.ann);
    let home = home.map_err(|e| e.to_string())?.pos;
    let empty = scene.hand(EMPTY)?;
    let lay = scene.state.world.contained_item(empty);
    let lay = lay.map_err(|e| e.to_string())?.pos;

    let (water, bank) = scene.beside(open_water)?;
    scene.put(scene.ann, bank, 100)?;
    assert_eq!(scene.pour_at(water).await?, ["Você enche o balde."]);
    let (full, is_full) = scene.bucket()?;
    assert!(is_full && !scene.state.world.contains(empty));
    let lies = scene.state.world.contained_item(full);
    assert_eq!(lies.map_err(|e| e.to_string())?.pos, lay, "where it lay");

    scene.put(scene.ann, home, 100)?;
    let across = Point3D::new(home.x + 1, home.y, home.z);
    let chests = [scene.light(scene.hearth)?, scene.light(across)?];
    ticks(&mut scene.state, THROWN_AT).await;
    for chest in chests {
        assert!(scene.matter(chest)?.ignited, "it burns");
    }
    let (walls, down) = scene.ruin()?;
    assert!(walls.iter().any(|&hp| hp < 600), "the walls caught fire");
    assert!(!walls.contains(&0) && down.is_empty(), "and stand");
    let heard = scene.pour_at((home, 0)).await?;
    assert_eq!(heard, ["Você joga a água do balde."]);
    assert!(!scene.bucket()?.1, "she has it still, empty");

    // Left alone they are ashes 90 ticks after they were lit.
    for _ in 0..200 {
        for chest in chests {
            assert!(!scene.matter(chest)?.ignited);
        }
        ticks(&mut scene.state, 1).await;
    }
    replays(&scene.state)?;
    Ok(())
}

/// Water is what the tile is: a fountain has it too, and the ground and a floor have none.
#[tokio::test]
async fn a_bucket_is_filled_where_there_is_water_and_nowhere_else() -> Result<(), String> {
    let mut scene = in_a_house(true, 2).await?;
    scene.hand(EMPTY)?;
    let grass = |land: &uo_data::ClientData, x: u16, y: u16| {
        let cell = land.land(HERE, x, y).ok()?;
        let dry = !land.tiledata().land(cell.id)?.flags.wet();
        dry.then_some((Point3D::new(x, y, cell.z), 0))
    };
    for (what, dry) in [
        ("the ground", scene.beside(grass)?),
        ("a floor", scene.beside(floor)?),
    ] {
        scene.put(scene.ann, dry.1, 100)?;
        assert_eq!(scene.pour_at(dry.0).await?, ["Não há água aí."], "{what}");
    }

    let ((at, piece), stand) = scene.beside(fountain)?;
    scene.put(scene.ann, stand, 100)?;
    let made_up = scene.pour_at((stand, piece)).await?;
    assert_eq!(made_up, ["Não há água aí."], "no fountain stands there");
    assert!(!scene.bucket()?.1);
    let away = Point3D::new(stand.x + 9, stand.y, stand.z);
    scene.put(scene.ann, away, 100)?;
    let heard = scene.pour_at((at, piece)).await?;
    assert_eq!(heard, ["Isso está longe demais."]);
    scene.put(scene.ann, stand, 100)?;
    assert_eq!(scene.pour_at((at, piece)).await?, ["Você enche o balde."]);
    assert!(scene.bucket()?.1);
    Ok(())
}

/// What is thrown too far or through a wall stays in the bucket. What lands wets the tile and those
/// beside it, a chest a step away too.
#[tokio::test]
async fn water_lands_in_sight_and_near_and_wets_what_is_beside() -> Result<(), String> {
    let mut scene = in_a_house(true, 2).await?;
    scene.hand(FULL)?;
    let hearth = scene.hearth;
    let far = Point3D::new(hearth.x + 9, hearth.y, hearth.z);
    assert_eq!(scene.pour_at((far, 0)).await?, ["Isso está longe demais."]);

    // From the street, the wall between.
    let land = scene.state.config.terrain.clone().ok_or("a land")?;
    let ring = |r: u16| {
        (hearth.y - r..=hearth.y + r)
            .flat_map(move |y| (hearth.x - r..=hearth.x + r).map(move |x| (x, y)))
    };
    let behind = ring(3).find_map(|(x, y)| {
        let z = land.rest_z(HERE, x, y, 0).ok().flatten()?;
        let at = Point3D::new(x, y, z);
        let hidden = z.abs_diff(hearth.z) < 10 && !land.mobiles_see(HERE, at, hearth).ok()?;
        hidden.then_some(at)
    });
    let me = scene.state.world.mobile_snapshot(scene.ann);
    let me = me.map_err(|e| e.to_string())?.pos;
    scene.put(scene.ann, behind.ok_or("nowhere behind a wall")?, 100)?;
    let heard = scene.pour_at((hearth, 0)).await?;
    assert_eq!(heard, ["Há algo no caminho."]);
    assert!(scene.bucket()?.1, "none of it is spilt");

    scene.put(scene.ann, me, 100)?;
    let (there, beside) = (scene.light(hearth)?, scene.light(me)?);
    scene.pour_at((hearth, 0)).await?;
    let (there, beside) = (scene.matter(there)?, scene.matter(beside)?);
    assert!(!there.ignited && !beside.ignited);
    assert!(there.wetness > beside.wetness && beside.wetness > 0);
    let marks = scene.state.world.marks_at(HERE, me);
    assert!(marks.iter().any(|(_, it)| it.mark_kind == MarkKind::Puddle));
    Ok(())
}
