//! Fire in the houses of the city (RFC-0067 §7).
//!
//! A house is map until something burns in it, or against a wall of it that burns too. Then its
//! rooms go up in the world from its plan, for their air alone (`walls_on_map`): the map goes on
//! keeping out and hiding, and the leaves in the doorways say which doors are open. Heat, smoke,
//! warnings and collapse follow the rules of every building.
//!
//! A wall that breaks leaves the map tile by tile, as one that a tool brought down (`breaches.rs`),
//! and masons put it up again. Once its air is calm a house that suffered nothing is gone from the
//! world. One that did stays until it is mended: it is what remembers the damage, also through a
//! restart, and it takes no part in a tick meanwhile.

use std::collections::{BTreeMap, BTreeSet};

use uo_data::rafdonia::{Beyond, Filling, RafdoniaTerrain, STOREY, Wall};
use uo_ecsr::{
    EcsrWorld, GameCommand, SMOKE_WARNING_THRESHOLD, Structure, StructureCmd, WallPortalState,
};
use uo_types::{Facet, Point3D, Serial};

use crate::breaches::{CITY, MENDED_AFTER};
use crate::rafdonia_structures::{
    RafdoniaStructure, WallTiles, burns, convert_rafdonia_building, extent, room_name,
};
use crate::state::ShardState;
use crate::wake_sleep::SLEEP_IDLE_TICKS;

/// By how many thousandths of a degree a unit of heat warms a cubic decimetre of air in a tick.
const HEAT_IN_AIR: u64 = 24_000_000;
/// Units of heat that come with one of smoke.
const HEAT_TO_SMOKE: u32 = 4;

/// How many houses go up in the world in one tick, and how many walls leave the map: when a whole
/// street burns the rest waits for the next tick, and none runs long (20 fires within RFC-0067's
/// 5 ms).
const HOUSES_A_TICK: usize = 1;
const WALLS_A_TICK: usize = 4;
/// How long a house that could not go up is left alone before that is tried again: 5 s.
const TRIED_AGAIN_AFTER: u64 = 100;
/// The most heat kept for a room whose house waits for its turn: what one thing gives off in a
/// second at its hottest.
const HEAT_KEPT: u32 = 20 * 450;

/// A house that burns, or did and is not mended.
#[derive(Debug)]
pub(crate) struct BurntHouse {
    /// Its place among the buildings of the city.
    nth: usize,
    /// Its rooms in the world, by name, and the air in each in cubic decimetres.
    rooms: BTreeMap<String, (Serial, u32)>,
    /// Where its walls stand, in the order of their serials.
    walls: Vec<WallTiles>,
    /// Its doors in the world, and where the leaf of each hangs.
    doors: Vec<(Serial, Point3D)>,
    /// Which of its walls are out of the map.
    down: BTreeSet<usize>,
    /// For how many ticks its air is calm.
    calm: u64,
    /// When masons have mended what did not break. What did takes as long as its rubble lies.
    until: u64,
}

/// Those houses, and where to look for more.
#[derive(Debug, Default)]
pub(crate) struct BurntHouses {
    /// By the serial of the building that stands for each in the world.
    houses: BTreeMap<Serial, BurntHouse>,
    /// The tiles each building of the city takes up, in the city's order.
    extents: Vec<(u16, u16, u16, u16)>,
    /// Heat for the rooms of houses that wait for their turn to go up.
    waiting: BTreeMap<Room, u32>,
    /// Those that could not go up, because something is in the way, and when to try again.
    barred: BTreeMap<usize, u64>,
}

/// A room of a building of the city: which building, which storey and which room of it.
type Room = (usize, usize, u8);

/// The room that what burns at `at` heats, and how much of its heat gets there: all within the
/// room, half through a wall it stands against, if that burns. `extents` are those of the buildings
/// of `island`.
fn heated(
    island: &RafdoniaTerrain,
    extents: &[(u16, u16, u16, u16)],
    at: Point3D,
    heat: u32,
) -> Option<(Room, u32)> {
    let storey = usize::try_from(at.z.div_euclid(STOREY)).ok()?;
    // Whatever stands against a wall is a tile from it.
    let within = |(west, north): (u16, u16), (east, south): (u16, u16)| {
        (west.saturating_sub(1)..=east.saturating_add(1)).contains(&at.x)
            && (north.saturating_sub(1)..=south.saturating_add(1)).contains(&at.y)
    };
    let mut beside = None;
    for (nth, (building, &(west, north, east, south))) in
        island.buildings().iter().zip(extents).enumerate()
    {
        if !within((west, north), (east, south)) {
            continue;
        }
        let Some(plan) = building.storeys().nth(storey) else {
            continue;
        };
        if let Some(room) = plan.room_at(at.x, at.y) {
            return Some(((nth, storey, room), heat));
        }
        let mut walls = plan.walls.iter();
        if beside.is_none()
            && let Some(wall) = walls.find(|it| burns(it.material) && within(it.from, it.to))
        {
            beside = Some(((nth, storey, wall.room), heat / 2));
        }
    }
    beside
}

impl BurntHouse {
    /// The `nth` building of the city, planned as `plan`, that stands in the world as `there`.
    fn new(nth: usize, plan: RafdoniaStructure, there: Structure) -> Self {
        let cells = there.cells.into_iter();
        let doors = there.portals.iter().zip(&plan.doors);
        Self {
            nth,
            rooms: cells
                .map(|it| (it.name, (it.serial, it.cell.volume_dm3.max(1))))
                .collect(),
            walls: plan.walls,
            doors: doors
                .filter_map(|(it, at)| Some((it.serial, (*at)?)))
                .collect(),
            down: BTreeSet::new(),
            calm: 0,
            until: 0,
        }
    }
}

impl BurntHouse {
    /// Adds to `outlets` where the outside `wall` of `storey` lets smoke through.
    fn leaks(&self, world: &EcsrWorld, storey: usize, wall: &Wall, outlets: &mut Vec<Point3D>) {
        let floor = i8::try_from(storey).ok();
        let Some(floor) = floor.and_then(|it| it.checked_mul(STOREY)) else {
            return;
        };
        let tiles = WallTiles {
            from: wall.from,
            to: wall.to,
            floor,
        };
        let mut fallen = self.down.iter().filter_map(|&nth| self.walls.get(nth));
        if fallen.any(|&it| it == tiles) {
            let tiles: Vec<Point3D> = tiles.tiles().collect();
            outlets.extend(tiles.get(tiles.len() / 2));
            return;
        }
        for opening in &wall.openings {
            let at = Point3D::new(opening.from.0, opening.from.1, floor);
            let open = match opening.filling {
                Filling::Nothing => true,
                Filling::Door => stands(world, at) == WallPortalState::Open,
                Filling::Window => false,
            };
            if open {
                outlets.push(at);
            }
        }
    }
}

/// How the door that hangs at `at` stands: a leaf that is gone leaves the doorway open.
fn stands(world: &EcsrWorld, at: Point3D) -> WallPortalState {
    match world.shut_door_at(CITY, at) {
        Some(_) => WallPortalState::Closed,
        None => WallPortalState::Open,
    }
}

impl ShardState {
    /// The city whose houses can burn. Where clients are not told of the land none does: they
    /// would go on seeing the walls.
    fn city_that_burns(&self) -> Option<std::sync::Arc<RafdoniaTerrain>> {
        (self.config.live_map && self.config.terrain.is_some())
            .then(|| self.config.rafdonia.clone())
            .flatten()
    }

    /// The houses of the city whose air is not calm yet.
    pub(crate) fn houses_awake(&self) -> impl Iterator<Item = Serial> + '_ {
        let houses = self.burnt_houses.iter().flat_map(|it| &it.houses);
        houses
            .filter(|(_, house)| house.calm < SLEEP_IDLE_TICKS)
            .map(|(&serial, _)| serial)
    }

    /// Whether some house has yet to go up for heat that reached it.
    pub(crate) fn houses_wait_for_heat(&self) -> bool {
        let mut known = self.burnt_houses.iter();
        known.any(|it| !it.waiting.is_empty())
    }

    /// Where smoke comes out into the open air: the open doorways, and the holes where a wall fell,
    /// of the rooms whose smoke is thick enough to warn of. What gets out by a window is too thin.
    pub(crate) fn smoke_outlets(&self) -> Vec<(Facet, Point3D)> {
        let known = self.burnt_houses.iter();
        let mut houses = known.flat_map(|it| it.houses.values()).peekable();
        let (Some(_), Some(island)) = (houses.peek(), self.city_that_burns()) else {
            return Vec::new();
        };
        let smoky = self.world.active_atmospheres().into_iter();
        let smoky = smoky.filter(|(_, air)| air.smoke >= SMOKE_WARNING_THRESHOLD);
        let smoky: BTreeSet<Serial> = smoky.map(|(cell, _)| cell).collect();
        let mut outlets = Vec::new();
        for house in houses {
            let building = island.buildings().get(house.nth);
            for (storey, plan) in building.iter().flat_map(|it| it.storeys()).enumerate() {
                let outside = plan.walls.iter().filter(|it| it.beyond == Beyond::Outdoors);
                for wall in outside {
                    let room = house.rooms.get(&room_name(storey, wall.room));
                    if room.is_some_and(|(cell, _)| smoky.contains(cell)) {
                        house.leaks(&self.world, storey, wall, &mut outlets);
                    }
                }
            }
        }
        outlets.into_iter().map(|at| (CITY, at)).collect()
    }

    /// Hands the heat and the smoke of whatever burns in the city to the rooms it reaches.
    pub(crate) fn heat_houses(&mut self) {
        let Some(island) = self.city_that_burns() else {
            return;
        };
        self.know_burnt_houses();
        let Some(known) = &mut self.burnt_houses else {
            return;
        };
        let mut rooms = std::mem::take(&mut known.waiting);
        for (facet, at, heat) in self.world.burning_matter() {
            if facet == CITY
                && let Some((room, heat)) = heated(&island, &known.extents, at, heat)
            {
                *rooms.entry(room).or_default() += heat;
            }
        }
        let tick = self.tick;
        known.barred.retain(|_, until| *until > tick);
        let mut tried = BTreeSet::new();
        for (room, heat) in rooms {
            let (nth, storey, name) = room;
            let mut houses = self.burnt_houses.iter().flat_map(|it| &it.houses);
            let house = match houses.find(|(_, house)| house.nth == nth) {
                Some((&serial, _)) => Some(serial),
                // There is no room for its heat: it is gone, and the turn is another's.
                None if self.is_barred(nth) => None,
                None if tried.len() < HOUSES_A_TICK => {
                    tried.insert(nth);
                    let house = self.wake_house(&island, nth);
                    if house.is_none() {
                        let known = self.burnt_houses.get_or_insert_default();
                        known.barred.insert(nth, tick + TRIED_AGAIN_AFTER);
                    }
                    house
                }
                None => {
                    let known = self.burnt_houses.get_or_insert_default();
                    known.waiting.insert(room, heat.min(HEAT_KEPT));
                    continue;
                }
            };
            let Some(&(cell, air)) = house.and_then(|house| {
                let known = self.burnt_houses.as_ref()?;
                known
                    .houses
                    .get(&house)?
                    .rooms
                    .get(&room_name(storey, name))
            }) else {
                continue;
            };
            let warmer = u64::from(heat) * HEAT_IN_AIR / u64::from(air);
            let _ =
                self.apply_command(GameCommand::Structure(StructureCmd::InjectCellAtmosphere {
                    cell,
                    smoke_delta: heat / HEAT_TO_SMOKE,
                    heat_delta_milli_c: i32::try_from(warmer).unwrap_or(i32::MAX),
                }));
        }
    }

    /// Whether the `nth` building of the city could not go up a while ago.
    fn is_barred(&self, nth: usize) -> bool {
        let mut known = self.burnt_houses.iter();
        known.any(|it| it.barred.contains_key(&nth))
    }

    /// Whether rubble, or a struck piece, lies where a wall of `house` that broke stood.
    fn lies_in_rubble(&self, house: &BurntHouse) -> bool {
        let broken = house.down.iter().filter_map(|&nth| house.walls.get(nth));
        broken.flat_map(|it| it.tiles()).any(|at| {
            let mut known = self.breaches.iter();
            known.any(|it| it.contains_key(&(at.x, at.y, at.z)))
        })
    }

    /// Raises the `nth` building of the city in the world. `None` where another building is in the
    /// way.
    fn wake_house(&mut self, island: &RafdoniaTerrain, nth: usize) -> Option<Serial> {
        let mut house = convert_rafdonia_building(nth, island.buildings().get(nth)?)?;
        house.plan.walls_on_map = true;
        for (planned, door) in house.plan.portals.iter_mut().zip(&house.doors) {
            if let Some(at) = *door {
                planned.portal.state = stands(&self.world, at);
            }
        }
        self.world
            .check_structure(CITY, house.origin, 0, &house.plan)
            .ok()?;
        let raised = self.apply_command(GameCommand::Structure(StructureCmd::RaiseStructure {
            facet: CITY,
            origin: house.origin,
            rotation: 0,
            plan: std::mem::take(&mut house.plan),
        }));
        let serial = raised.ok()??;
        let house = BurntHouse::new(nth, house, self.world.structure(serial)?);
        self.burnt_houses
            .get_or_insert_default()
            .houses
            .insert(serial, house);
        Some(serial)
    }

    /// Finds the houses that burned before the shard started, unless that was done since. Where
    /// none can burn now they go.
    fn know_burnt_houses(&mut self) {
        if self.burnt_houses.is_some() {
            return;
        }
        let island = self.city_that_burns();
        let buildings = island.iter().flat_map(|it| it.buildings());
        let mut known = BurntHouses {
            houses: BTreeMap::new(),
            extents: buildings.map(extent).collect(),
            waiting: BTreeMap::new(),
            barred: BTreeMap::new(),
        };
        let burning = self.world.structures_with_active_atmosphere();
        if self.world.has_structures() {
            for serial in self.world.structures_on_map() {
                let house = island.as_deref().and_then(|island| {
                    let stands = self.world.structure(serial)?;
                    let root = stands.root;
                    let there = island.buildings().iter().zip(&known.extents).enumerate();
                    let mut there =
                        there.filter(|(_, (_, at))| (at.0, at.1) == (root.origin.x, root.origin.y));
                    let (nth, plan) = there.find_map(|(nth, (building, _))| {
                        let plan = convert_rafdonia_building(nth, building)?;
                        (plan.plan.blueprint_hash == root.blueprint_hash).then_some((nth, plan))
                    })?;
                    let hits: Vec<u32> = stands.walls.iter().map(|it| it.wall.hp).collect();
                    let mut house = BurntHouse::new(nth, plan, stands);
                    // Where the air is calm what broke has fallen, and masons may have put it up
                    // again since: the rubble that lies there says so, and no wall falls twice.
                    if burning.binary_search(&serial).is_err() {
                        let broken = hits.iter().enumerate().filter(|&(_, &hits)| hits == 0);
                        house.down = broken.map(|(nth, _)| nth).collect();
                    }
                    Some(house)
                });
                let Some(house) = house else {
                    self.forget_house(serial);
                    continue;
                };
                known.houses.insert(serial, house);
            }
        }
        self.burnt_houses = Some(known);
    }

    fn forget_house(&mut self, structure: Serial) {
        let gone = StructureCmd::DemolishStructure { structure };
        if let Err(why) = self.apply_command(GameCommand::Structure(gone)) {
            tracing::warn!(%structure, ?why, "a burnt house stays in the world");
        }
    }

    /// Keeps the houses that burn and the map in step: their doors stand as the leaves do, the
    /// walls that broke come down, and whatever is calm and whole again is forgotten.
    pub(crate) async fn run_city_fires(&mut self) {
        self.know_burnt_houses();
        let known = self.burnt_houses.as_mut();
        let mut houses = known.map_or_else(BTreeMap::new, |it| std::mem::take(&mut it.houses));
        if houses.is_empty() {
            return;
        }
        let burning = self.world.structures_with_active_atmosphere();
        let mut forgotten = Vec::new();
        let mut fell = 0;
        for (&serial, house) in &mut houses {
            let calm = burning.binary_search(&serial).is_err() && !self.is_coming_down(serial);
            if calm && house.calm >= SLEEP_IDLE_TICKS {
                if house.until <= self.tick && !self.lies_in_rubble(house) {
                    forgotten.push(serial);
                }
                continue;
            }
            if !self.world.contains(serial) {
                forgotten.push(serial);
                continue;
            }
            self.follow_the_leaves(house);
            let stands = self.world.structure_walls(serial);
            for (nth, wall) in house.walls.iter().enumerate() {
                let broke = stands.get(nth).is_some_and(|(_, it)| it.hp == 0);
                if broke && fell < WALLS_A_TICK && house.down.insert(nth) {
                    fell += 1;
                    for floor in wall.tiles() {
                        self.bring_down_wall(floor).await;
                    }
                }
            }
            let broken = stands.iter().filter(|(_, it)| it.hp == 0).count();
            let calm = calm && house.down.len() == broken;
            house.calm = if calm { house.calm + 1 } else { 0 };
            if house.calm >= SLEEP_IDLE_TICKS {
                let cracked = stands.iter().any(|(_, it)| it.hp < it.max_hp);
                // Masons who put walls up again mend the cracked ones too.
                let mends = cracked && broken == 0;
                house.until = self.tick + if mends { MENDED_AFTER } else { 0 };
            }
        }
        for serial in forgotten {
            houses.remove(&serial);
            if self.world.contains(serial) {
                self.forget_house(serial);
            }
        }
        self.burnt_houses.get_or_insert_default().houses = houses;
    }

    /// Opens and shuts the doors of `house` as their leaves stand now.
    fn follow_the_leaves(&mut self, house: &BurntHouse) {
        for &(portal, at) in &house.doors {
            let state = stands(&self.world, at);
            let is = self.world.wall_portal_state(portal);
            if is.is_some_and(|is| is != state && is != WallPortalState::Destroyed) {
                let _ = self.apply_command(GameCommand::Structure(StructureCmd::SetWallPortal {
                    portal,
                    state,
                }));
            }
        }
    }
}
