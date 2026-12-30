//! Holes in the walls of the city's buildings (RFC-0040 §4): a tool brings a wall down tile by
//! tile, and masons put it up again.
//!
//! The plan of a building is what it is to be. Here is where what stands differs from it. A wall is
//! a static of the map until somebody strikes it. From then on that tile of it is a piece of a
//! barrier (`rubble.rs`), with matter to break, and the static is gone from the land clients are
//! sent (`live_map.rs`). When it breaks, rubble lies there. After [`MENDED_AFTER`] ticks the
//! static is back as the plan has it, as soon as nobody stands in the hole.
//!
//! The pieces and the rubble are items, and all that is kept: a shard that starts takes out the
//! statics where they lie.

use std::collections::{BTreeMap, BTreeSet};

use uo_data::rafdonia::{STOREY, wall_material};
use uo_data::{BlockPos, ClientData, DataError, StaticTile};
use uo_ecsr::{EcsrWorld, FIXED_WEIGHT, GameCommand, MaterialProps};
use uo_types::{Facet, Point3D, Serial};

use crate::events::DomainEvent;
use crate::items::ItemType;
use crate::state::ShardState;

/// The facet the city stands on.
pub(crate) const CITY: Facet = Facet::Felucca;
/// Item types of a struck tile of a wall, by what it is built of, softest first.
const WOODEN_WALL: &str = "WoodenWall";
const PLASTER_WALL: &str = "PlasterWall";
const STONE_WALL: &str = "StoneWall";
/// Item type of what is left of one that broke.
const RUBBLE: &str = "WallRubble";
/// Ticks from the first blow until masons have put a wall up again: a day of the world.
pub(crate) const MENDED_AFTER: u64 = 24 * 6_000;
/// Ticks between two looks at the holes.
const LOOK_TICKS: u64 = 5;

/// A tile of a wall that was struck.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Breach {
    /// The statics that stood there.
    was: Vec<StaticTile>,
    /// The piece that still stands there, or the rubble.
    item: Serial,
    /// Whether it broke.
    open: bool,
    /// When it is mended.
    until: u64,
}

/// The tiles of walls that were struck, by the floor they stand on.
pub(crate) type Breaches = BTreeMap<(u16, u16, i8), Breach>;

/// The type of a struck wall of `material`, as `city.toml` calls it.
fn type_of(material: &str) -> &'static str {
    match material {
        "dark_wood" | "light_wood" | "log" => WOODEN_WALL,
        "plaster" | "timbered" => PLASTER_WALL,
        _ => STONE_WALL,
    }
}

/// The type of a piece of a wall, and what it is made of.
pub(crate) fn builtin_wall(item_type: &str) -> Option<(ItemType, MaterialProps)> {
    let stone = MaterialProps {
        flammability: 0,
        conductivity: 60,
        brittleness: 250,
        buoyancy: 0,
        porosity: 150,
        thermal_resistance: 950,
        max_integrity: 1_000,
    };
    let (name, graphic, props) = match item_type {
        WOODEN_WALL => (
            "a wooden wall",
            0x0007,
            MaterialProps {
                flammability: 700,
                conductivity: 20,
                buoyancy: 650,
                thermal_resistance: 200,
                max_integrity: 700,
                ..stone
            },
        ),
        PLASTER_WALL => (
            "a plaster wall",
            0x0136,
            MaterialProps {
                brittleness: 500,
                max_integrity: 800,
                ..stone
            },
        ),
        STONE_WALL => ("a stone wall", 0x001C, stone),
        _ => return None,
    };
    let piece = ItemType {
        item_type: item_type.to_string(),
        name: name.to_string(),
        graphic,
        hue: 0,
        weight: FIXED_WEIGHT,
    };
    Some((piece, props))
}

/// The type of what a broken wall leaves, which one walks over.
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    (item_type == RUBBLE).then(|| ItemType {
        item_type: RUBBLE.to_string(),
        name: "rubble".to_string(),
        // Loose rocks, low enough to step on.
        graphic: 0x1363,
        hue: 0,
        weight: FIXED_WEIGHT,
    })
}

/// Where walls of the city are down: the floor each stood on.
pub(crate) type Holes = BTreeSet<(u16, u16, i8)>;

/// Every piece of a wall of the city and all rubble, and whether it is rubble.
fn lying(world: &EcsrWorld) -> Vec<(Serial, Point3D, bool)> {
    let items = world.items_in_range(CITY, Point3D::new(0, 0, 0), u16::MAX);
    let lying = items.into_iter().filter_map(|item| {
        let rubble = is_wall(world, item)?;
        Some((item, world.entity_tile(item).ok()?.1, rubble))
    });
    lying.collect()
}

/// Whether `item` is rubble, if it is that or a piece of a wall.
fn is_wall(world: &EcsrWorld, item: Serial) -> Option<bool> {
    let item_type = world.item_stack(item).ok()?.item_type?;
    let rubble = item_type == RUBBLE;
    (rubble || builtin_wall(&item_type).is_some()).then_some(rubble)
}

/// Where walls of the city are down in `world`.
pub(crate) fn holes(world: &EcsrWorld) -> Holes {
    let lying = lying(world).into_iter();
    lying.map(|(_, at, _)| (at.x, at.y, at.z)).collect()
}

/// Where `command` takes a wall out of the land, or puts one back into it, and which of the two.
/// Told before it is done: with that the log alone says how the land stood at any time.
pub(crate) fn hole_of(world: &EcsrWorld, command: &GameCommand) -> Option<((u16, u16, i8), bool)> {
    let (at, open) = match command {
        GameCommand::RaiseBarrier {
            item_type,
            facet: CITY,
            tiles,
        } if builtin_wall(item_type).is_some() => (tiles.first()?.0, true),
        GameCommand::SpawnItem {
            item_type,
            facet: CITY,
            at,
            ..
        } if item_type == RUBBLE => (*at, true),
        GameCommand::ClearAway { item } => {
            is_wall(world, *item)?;
            (world.entity_tile(*item).ok()?.1, false)
        }
        _ => return None,
    };
    Some(((at.x, at.y, at.z), open))
}

/// `land` as it was loaded, but for the walls that stood at `holes`; `None` when that is `land`
/// itself.
pub(crate) fn with_holes(
    land: &ClientData,
    holes: &Holes,
) -> Result<Option<ClientData>, DataError> {
    if land.dimensions(CITY).is_none() || holes.is_empty() && !land.is_edited(CITY)? {
        return Ok(None);
    }
    let holed = land.with_unedited(CITY)?;
    for &(x, y, z) in holes {
        holed.remove_statics(CITY, x, y, |tile| stands_on(tile, z))?;
    }
    Ok(Some(holed))
}

impl ShardState {
    /// The floor of the storey whose wall `graphic` at `pos` is, if that is a wall of a building of
    /// the city that a tool can bring down. A client that is not told of the land it walks on would
    /// go on seeing the wall, so without that none is.
    pub(crate) fn wall_of_the_city(
        &self,
        facet: Facet,
        pos: Point3D,
        graphic: u16,
    ) -> Option<Point3D> {
        if !self.config.live_map || facet != CITY {
            return None;
        }
        wall_material(graphic)?;
        let (terrain, island) = (
            self.config.terrain.as_deref()?,
            self.config.rafdonia.as_deref()?,
        );
        let there = terrain.statics(facet, pos.x, pos.y).ok()?;
        let wall = |tile: &&StaticTile| tile.id == graphic && tile.z == pos.z;
        let storey = there.iter().find(wall)?.z.div_euclid(STOREY);
        let of_it = island.buildings().iter().any(|it| {
            let (west, north, east, south) = it.bounds;
            (west..=east).contains(&pos.x)
                && (north..=south).contains(&pos.y)
                && usize::try_from(storey).is_ok_and(|storey| storey < it.storeys().count())
        });
        of_it.then(|| Point3D::new(pos.x, pos.y, storey * STOREY))
    }

    /// `own` strikes the wall that stands on `floor` for the first time: the piece of a barrier it
    /// is from now on. What people make of that is for others ([`DomainEvent::CityWallStruck`]).
    pub(crate) async fn loosen_wall(&mut self, own: Serial, floor: Point3D) -> Option<Serial> {
        self.know_breaches();
        let terrain = self.config.terrain.clone()?;
        let walls = terrain.statics(CITY, floor.x, floor.y).ok()?;
        let first = walls.iter().find(|tile| stands_on(tile, floor.z))?;
        let (graphic, item_type) = (first.id, type_of(wall_material(first.id)?));
        if !self.ensure_builtin_type(item_type) {
            return None;
        }
        let raised = self.apply_command(GameCommand::RaiseBarrier {
            item_type: item_type.to_string(),
            facet: CITY,
            tiles: vec![(floor, graphic)],
        });
        raised.ok()?;
        let mut there = self.world.items_in_range(CITY, floor, 0).into_iter();
        let item = there.find(|&item| self.barrier(item) == Some((CITY, floor)))?;
        self.take_out(floor, item, false);
        self.announce_item(item).await;
        self.publish(DomainEvent::CityWallStruck { doer: own });
        Some(item)
    }

    /// The wall that stands on `floor`, or the piece that was left of it, falls: rubble lies there
    /// until masons put it up again. Nothing happens where none stands.
    pub(crate) async fn bring_down_wall(&mut self, floor: Point3D) {
        self.know_breaches();
        let place = (floor.x, floor.y, floor.z);
        let known = self.breaches.as_ref().and_then(|it| it.get(&place));
        let piece = known.map(|it| (it.item, it.open));
        let stands = match piece {
            Some((_, open)) => !open,
            None => self.config.terrain.as_deref().is_some_and(|land| {
                let there = land.statics(CITY, floor.x, floor.y);
                there.is_ok_and(|it| it.iter().any(|tile| stands_on(tile, floor.z)))
            }),
        };
        if !stands || !self.ensure_builtin_type(RUBBLE) {
            return;
        }
        if let Some((piece, _)) = piece
            && self
                .apply_command(GameCommand::ClearAway { item: piece })
                .is_ok()
        {
            self.remove_ground_item_from_view(CITY, floor, piece).await;
        }
        let rubble = self.apply_command(GameCommand::SpawnItem {
            item_type: RUBBLE.to_string(),
            facet: CITY,
            at: floor,
            amount: 1,
            hue: None,
        });
        let Ok(Some(rubble)) = rubble else {
            return;
        };
        let until = self.tick + MENDED_AFTER;
        let known = self.breaches.as_mut();
        if let Some(breach) = known.and_then(|it| it.get_mut(&place)) {
            (breach.item, breach.open, breach.until) = (rubble, true, until);
        } else {
            self.take_out(floor, rubble, true);
        }
        self.announce_item(rubble).await;
    }

    /// Takes the walls that stand on `floor` out of the land, `item` lying there in their place.
    fn take_out(&mut self, floor: Point3D, item: Serial, open: bool) {
        let Some(terrain) = self.config.terrain.clone() else {
            return;
        };
        let mut was = Vec::new();
        let taken = terrain.remove_statics(CITY, floor.x, floor.y, |tile| {
            let wall = stands_on(tile, floor.z);
            if wall {
                was.push(*tile);
            }
            wall
        });
        if let Err(why) = taken {
            tracing::warn!(?floor, %why, "a wall stays in the land");
            return;
        }
        self.live_land
            .change(CITY, BlockPos::of_tile(floor.x, floor.y));
        let until = self.tick + MENDED_AFTER;
        let breach = Breach {
            was,
            item,
            open,
            until,
        };
        let known = self.breaches.get_or_insert_default();
        known.insert((floor.x, floor.y, floor.z), breach);
    }

    /// Takes out the walls whose pieces or rubble lie in the city, unless that was done since the
    /// shard started. Where no client could be told, whatever lies there goes instead.
    pub(crate) fn know_breaches(&mut self) {
        if self.breaches.is_some() {
            return;
        }
        self.breaches = Some(Breaches::new());
        for (item, floor, open) in lying(&self.world) {
            if self.config.live_map && self.config.rafdonia.is_some() {
                self.take_out(floor, item, open);
            } else {
                let _ = self.apply_command(GameCommand::ClearAway { item });
            }
        }
    }

    /// Leaves rubble where a wall broke, and mends the ones whose time has come.
    pub(crate) async fn run_breaches(&mut self) {
        self.know_breaches();
        if !self.tick.is_multiple_of(LOOK_TICKS) {
            return;
        }
        let known = self.breaches.iter().flatten();
        let known: Vec<_> = known
            .map(|(&(x, y, z), it)| (Point3D::new(x, y, z), it.item, it.open, it.until))
            .collect();
        for (floor, item, open, until) in known {
            if !open && !self.world.contains(item) && self.ensure_builtin_type(RUBBLE) {
                let rubble = self.apply_command(GameCommand::SpawnItem {
                    item_type: RUBBLE.to_string(),
                    facet: CITY,
                    at: floor,
                    amount: 1,
                    hue: None,
                });
                let Ok(Some(rubble)) = rubble else {
                    continue;
                };
                self.announce_item(rubble).await;
                let known = self.breaches.as_mut();
                let place = (floor.x, floor.y, floor.z);
                if let Some(breach) = known.and_then(|it| it.get_mut(&place)) {
                    (breach.item, breach.open) = (rubble, true);
                }
            } else if until <= self.tick {
                self.rebuild(floor, item).await;
            }
        }
    }

    /// Puts the wall that stood on `floor` up again, where `item` lies now, unless somebody
    /// stands there.
    async fn rebuild(&mut self, floor: Point3D, item: Serial) {
        let Some(terrain) = self.config.terrain.clone() else {
            return;
        };
        let level = |at: Point3D| at.z.abs_diff(floor.z) < STOREY.unsigned_abs();
        let someone = self.world.mobiles_in_range(CITY, floor, 0);
        let someone = someone.into_iter().any(|who| {
            self.world
                .mobile_snapshot(who)
                .is_ok_and(|it| level(it.pos))
        });
        if someone {
            return;
        }
        // Logged: the wall is up again from here on.
        if self.apply_command(GameCommand::ClearAway { item }).is_err() {
            return;
        }
        self.remove_ground_item_from_view(CITY, floor, item).await;
        let known = self.breaches.as_mut();
        let Some(breach) = known.and_then(|it| it.remove(&(floor.x, floor.y, floor.z))) else {
            return;
        };
        for StaticTile { id, z, hue, .. } in breach.was {
            if let Err(why) = terrain.add_static(CITY, floor.x, floor.y, id, z, hue) {
                tracing::warn!(?floor, %why, "a wall is not put up again");
            }
        }
        self.live_land
            .change(CITY, BlockPos::of_tile(floor.x, floor.y));
    }
}

/// Whether `tile` is a wall of the storey whose floor is at `z`.
fn stands_on(tile: &StaticTile, z: i8) -> bool {
    wall_material(tile.id).is_some() && tile.z.div_euclid(STOREY) == z.div_euclid(STOREY)
}
