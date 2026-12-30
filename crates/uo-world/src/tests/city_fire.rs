//! Fire in the houses of the city (RFC-0067 §7), lit by matter that burns and by nothing else: what
//! it wakes, what it warns, what it takes down, and what a restart in its middle leaves.

use uo_data::rafdonia::{Building, wall_material};
use uo_ecsr::{StimulusKind, Structure, StructureCmd, WallPortalState};

use super::floor1::{replays, ticks};
use super::portals::{ANN, BOB, plaza, run, sent};
use super::*;
use crate::breaches::MENDED_AFTER;
use crate::collapse::PendingCollapse;
use crate::rafdonia_structures::{burns, convert_rafdonia_building, extent, room_name};

const HERE: Facet = Facet::Felucca;

/// Ann in the ground floor of a house, and Bob in the street.
struct Scene {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    ann: Serial,
    nth: usize,
    /// A tile of the room Ann is in, a step from her.
    hearth: Point3D,
}

/// Whether every wall of `building` burns, or none does.
fn all_of(building: &Building, wood: bool) -> bool {
    let mut walls = building.storeys().flat_map(|plan| &plan.walls);
    walls.all(|wall| burns(wall.material) == wood)
}

async fn in_a_house(wood: bool, storeys: usize) -> Result<Scene, String> {
    let (land, island) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
    let (mut state, rx, ann, _) = plaza().await?;
    let homes = island.buildings().iter().enumerate();
    let (nth, hearth, at) = homes
        .filter(|(_, it)| it.kind.is_home() && it.storeys().count() == storeys)
        .filter(|(_, it)| all_of(it, wood))
        .find_map(|(nth, it)| {
            let clear = |x: u16, y: u16| land.rest_z(HERE, x, y, 0).ok().flatten() == Some(0);
            let &[west, north, east, south] = it.plan.rooms.first()?.floor.first()?;
            let mut tiles = (north..=south).flat_map(|y| (west..east).map(move |x| (x, y)));
            let (x, y) = tiles.find(|&(x, y)| clear(x, y) && clear(x + 1, y))?;
            Some((nth, Point3D::new(x, y, 0), Point3D::new(x + 1, y, 0)))
        })
        .ok_or("no such house")?;
    state.config.terrain = Some(land);
    state.config.rafdonia = Some(island);
    state.config.live_map = true;
    state.config.labyrinth = None;
    state.breaches = None;
    state.burnt_houses = None;
    state.open_doors = None;
    let go = GameCommand::Teleport {
        mobile: ann,
        facet: HERE,
        to: at,
    };
    run(&mut state, go)?;
    ticks(&mut state, 1).await;
    Ok(Scene {
        state,
        rx,
        ann,
        nth,
        hearth,
    })
}

impl Scene {
    /// Sets a chest alight at `at`.
    fn light(&mut self, at: Point3D) -> Result<Serial, String> {
        let chest = GameCommand::SpawnItem {
            item_type: "oak_chest".to_string(),
            facet: HERE,
            at,
            amount: 1,
            hue: None,
        };
        let chest = run(&mut self.state, chest)?.ok_or("a chest")?;
        let tick = self.state.tick;
        let spark = GameCommand::ApplyStimulus {
            facet: HERE,
            at,
            radius: 0,
            target: Some(chest),
            kind: StimulusKind::Thermal,
            intensity: 1_000,
            tick,
        };
        run(&mut self.state, spark)?;
        Ok(chest)
    }

    fn house(&self) -> Option<Structure> {
        let serial = self.state.world.structures_on_map().first().copied()?;
        self.state.world.structure(serial)
    }
}

/// What a fire leaves: how much is left of each wall, and where walls of the map are down.
type Ruin = (Vec<u32>, Vec<(u16, u16, i8)>);

impl Scene {
    fn ruin(&self) -> Result<Ruin, String> {
        let house = self.house().ok_or("no house")?;
        let walls = house.walls.iter().map(|it| it.wall.hp).collect();
        let down = self.state.breaches.iter().flatten().map(|(&at, _)| at);
        Ok((walls, down.collect()))
    }

    /// How many statics of walls stand in the storeys of the house.
    fn standing(&self) -> Result<usize, String> {
        let island = self.state.config.rafdonia.as_deref().ok_or("an island")?;
        let land = self.state.config.terrain.as_deref().ok_or("a land")?;
        let (west, north, east, south) = extent(&island.buildings()[self.nth]);
        let mut count = 0;
        for (x, y) in (north..=south).flat_map(|y| (west..=east).map(move |x| (x, y))) {
            let there = land.statics(HERE, x, y).map_err(|e| e.to_string())?;
            let walls = there.iter().filter(|it| wall_material(it.id).is_some());
            count += walls.count();
        }
        Ok(count)
    }

    /// The shard starts again: nothing is left but the world it saved, on land made anew.
    fn restart(&mut self) -> Result<(), String> {
        let (land, _) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
        let world = EcsrWorld::from_snapshot(&self.state.world.snapshot());
        self.state.world = world.map_err(|e| e.to_string())?;
        self.state.config.terrain = Some(land);
        self.state.breaches = None;
        self.state.burnt_houses = None;
        self.state.pending_collapses.clear();
        self.state.fire_warned_at.clear();
        Ok(())
    }

    fn told(&mut self, what: &str) -> bool {
        let packets = sent(&mut self.rx);
        packets
            .iter()
            .any(|(_, packet)| format!("{packet:?}").contains(what))
    }
}

/// Two chests in a small wooden house: enough to set its walls alight.
async fn ablaze() -> Result<Scene, String> {
    let mut scene = in_a_house(true, 2).await?;
    scene.light(scene.hearth)?;
    scene.light(scene.hearth)?;
    Ok(scene)
}

#[tokio::test]
async fn what_burns_in_a_wooden_house_wakes_it_and_brings_it_down() -> Result<(), String> {
    let mut scene = ablaze().await?;
    let whole = scene.standing()?;
    let session = scene.state.sessions.get_mut(&ANN).ok_or("Ann's session")?;
    session.capabilities = uo_types::Capabilities::BIM_STRUCTURES;
    assert!(!scene.state.world.has_structures(), "a quiet city has none");

    ticks(&mut scene.state, 1).await;
    assert!(scene.house().is_some(), "it wakes");
    let packets = sent(&mut scene.rx);
    assert!(
        packets
            .iter()
            .any(|(_, packet)| format!("{packet:?}").contains("Saia do prédio")),
        "whoever is inside is warned at once"
    );
    assert!(
        !packets
            .iter()
            .any(|(_, packet)| matches!(packet, ServerPacket::BimStructures(_))),
        "a client has the house from the map already"
    );

    ticks(&mut scene.state, 80).await;
    assert_eq!(scene.standing()?, whole, "there is time to flee");
    assert!(scene.ruin()?.0.iter().any(|&hp| hp < 600), "but it burns");

    ticks(&mut scene.state, 80).await;
    let (walls, down) = scene.ruin()?;
    let broken = |level: i16| {
        let house = scene.house();
        let walls = house.iter().flat_map(|it| &it.walls);
        walls
            .filter(|it| it.wall.level == level && it.wall.hp == 0)
            .count()
    };
    assert!(broken(0) > 0 && broken(1) > 0, "{walls:?}");
    assert!(down.iter().any(|at| at.2 == 0) && down.iter().any(|at| at.2 > 0));
    assert!(scene.standing()? < whole, "what fell is out of the map");
    for &(x, y, z) in &down {
        let there = scene
            .state
            .world
            .items_in_range(HERE, Point3D::new(x, y, z), 0);
        let rubble = there.into_iter().any(|item| {
            let stack = scene.state.world.item_stack(item).ok();
            let at = scene.state.world.entity_tile(item).ok();
            stack.and_then(|it| it.item_type).as_deref() == Some("WallRubble")
                && at.is_some_and(|(_, at)| at.z == z)
        });
        assert!(rubble, "rubble at {x}, {y}, {z}");
    }
    let hits = scene.state.world.vitals_of(scene.ann);
    assert!(hits.map_err(|e| e.to_string())?.hits > 0);

    // She walks where a wall was. On land that has every wall the log alone says she could.
    let land = scene.state.config.terrain.clone().ok_or("a land")?;
    let clear = |at: Point3D| land.rest_z(HERE, at.x, at.y, 0).ok().flatten() == Some(0);
    let mut steps = down.iter().filter(|at| at.2 == 0).map(|&(x, y, z)| {
        let gap = Point3D::new(x, y, z);
        (Point3D::new(x, y + 1, z), gap)
    });
    let (before, gap) = steps
        .find(|&(before, gap)| clear(before) && clear(gap))
        .ok_or("no gap")?;
    let mobile = scene.ann;
    let go = GameCommand::Teleport {
        mobile,
        facet: HERE,
        to: before,
    };
    run(&mut scene.state, go)?;
    for _ in 0..2 {
        let step = GameCommand::Move {
            mobile,
            direction: Direction::North,
            running: false,
        };
        let me = scene.state.world.mobile_snapshot(mobile);
        if me.map_err(|e| e.to_string())?.pos != gap {
            run(&mut scene.state, step)?;
        }
    }
    let me = scene.state.world.mobile_snapshot(mobile);
    assert_eq!(me.map_err(|e| e.to_string())?.pos, gap);
    let (land, _) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
    scene.state.config.terrain = Some(land);
    ticks(&mut scene.state, 1).await;
    replays(&scene.state)?;
    Ok(())
}

/// A restart while it burns, while its upper storey is about to fall, and once all is calm: the
/// ruin is the one of a shard that never stopped.
#[tokio::test]
async fn a_restart_in_the_middle_of_a_fire_leaves_the_same_ruin() -> Result<(), String> {
    const TO_THE_END: u64 = 260;
    let mut scene = ablaze().await?;
    let mut falling = None;
    for tick in 1..=TO_THE_END {
        ticks(&mut scene.state, 1).await;
        if falling.is_none() && !scene.state.pending_collapses.is_empty() {
            falling = Some(tick + 5);
        }
    }
    let ruin = scene.ruin()?;
    assert!(ruin.0.contains(&0) && !ruin.1.is_empty());

    for stop in [30, falling.ok_or("nothing fell")?, 200] {
        let mut scene = ablaze().await?;
        ticks(&mut scene.state, stop).await;
        let warned = !scene.state.pending_collapses.is_empty();
        assert_eq!(warned, Some(stop) == falling, "stopped at {stop}");
        scene.restart()?;
        ticks(&mut scene.state, TO_THE_END + 40 - stop).await;
        assert_eq!(scene.ruin()?, ruin, "stopped at {stop}");
    }
    Ok(())
}

#[tokio::test]
async fn a_stone_house_fills_with_smoke_and_does_not_burn() -> Result<(), String> {
    let mut scene = in_a_house(false, 2).await?;
    let whole = scene.standing()?;
    scene.light(scene.hearth)?;
    scene.light(scene.hearth)?;
    ticks(&mut scene.state, 1).await;
    let house = scene.house().ok_or("it does not wake")?;
    assert!(house.cells.iter().any(|it| it.atmosphere.smoke > 0));
    ticks(&mut scene.state, 100).await;
    let house = scene.house().ok_or("it sleeps with smoke in it")?;
    assert!(house.walls.iter().all(|it| it.wall.hp == it.wall.max_hp));

    // Once the air is clear nothing of it is left in the world.
    for _ in 0..600 {
        ticks(&mut scene.state, 1).await;
        if !scene.state.world.has_structures() {
            assert_eq!(scene.standing()?, whole);
            assert!(scene.house().is_none());
            replays(&scene.state)?;
            return Ok(());
        }
    }
    Err("it never sleeps again".to_string())
}

/// A fire in the street reaches the room behind a wall that burns, and no other.
#[tokio::test]
async fn a_fire_against_a_wall_wakes_the_house_only_if_the_wall_burns() -> Result<(), String> {
    for wood in [true, false] {
        let mut scene = in_a_house(wood, 2).await?;
        let island = scene.state.config.rafdonia.clone().ok_or("an island")?;
        let inside = |x: u16, y: u16| {
            let mut near = island.buildings().iter().filter(|it| {
                let (west, north, east, south) = extent(it);
                (west..=east).contains(&x) && (north..=south).contains(&y)
            });
            near.next().is_some()
        };
        let beside = |wall: &uo_data::rafdonia::Wall| {
            let (x, y) = wall.from;
            let tiles = (x.saturating_sub(1)..=x + 1)
                .flat_map(|x| (y.saturating_sub(1)..=y + 1).map(move |y| (x, y)));
            tiles.into_iter().find(|&(x, y)| !inside(x, y))
        };
        let walls = &island.buildings()[scene.nth].plan.walls;
        let (x, y) = walls.iter().find_map(beside).ok_or("a street")?;
        scene.light(Point3D::new(x, y, 0))?;
        ticks(&mut scene.state, 3).await;
        assert_eq!(scene.house().is_some(), wood, "at {x}, {y}");
    }
    Ok(())
}

/// The leaf in the doorway is the door: the house has no other state of its own.
#[tokio::test]
async fn the_doors_of_a_burning_house_stand_as_their_leaves_do() -> Result<(), String> {
    let mut scene = in_a_house(false, 2).await?;
    let island = scene.state.config.rafdonia.clone().ok_or("an island")?;
    let (west, north, east, south) = extent(&island.buildings()[scene.nth]);
    let mut doors = crate::doors::of_the_city(&island);
    doors.retain(|it| (west..=east).contains(&it.at.x) && (north..=south).contains(&it.at.y));
    scene.state.config.doors = doors;
    scene.state.open_doors = None;
    ticks(&mut scene.state, 1).await;
    scene.light(scene.hearth)?;
    ticks(&mut scene.state, 1).await;
    let house = convert_rafdonia_building(scene.nth, &island.buildings()[scene.nth]);
    let doors = house.ok_or("a plan")?.doors;
    let (nth, at) = doors
        .iter()
        .enumerate()
        .find_map(|(nth, at)| Some((nth, (*at)?)))
        .ok_or("a door")?;
    let state = |scene: &Scene| Some(scene.house()?.portals.get(nth)?.portal.state);
    assert_eq!(state(&scene), Some(WallPortalState::Closed));
    let leaf = scene.state.world.shut_door_at(HERE, at).ok_or("a leaf")?;
    for (open, stands) in [
        (true, WallPortalState::Open),
        (false, WallPortalState::Closed),
    ] {
        run(&mut scene.state, GameCommand::SetDoor { door: leaf, open })?;
        ticks(&mut scene.state, 1).await;
        assert_eq!(state(&scene), Some(stands));
    }
    replays(&scene.state)?;
    Ok(())
}

#[tokio::test]
async fn masons_mend_what_burned_and_the_house_leaves_the_world() -> Result<(), String> {
    let mut scene = ablaze().await?;
    let whole = scene.standing()?;
    ticks(&mut scene.state, 260).await;
    assert!(scene.standing()? < whole && scene.house().is_some());
    // Ann goes, for nobody builds a wall on her.
    let away = GameCommand::Teleport {
        mobile: scene.ann,
        facet: HERE,
        to: scene.state.config.spawn.1,
    };
    run(&mut scene.state, away)?;
    scene.state.tick += MENDED_AFTER;
    ticks(&mut scene.state, 10).await;
    assert_eq!(scene.standing()?, whole);
    assert!(!scene.state.world.has_structures());
    Ok(())
}

/// Clients that keep their own land would go on seeing the walls.
#[tokio::test]
async fn no_house_burns_where_clients_are_not_told_of_the_land() -> Result<(), String> {
    let mut scene = ablaze().await?;
    scene.state.config.live_map = false;
    ticks(&mut scene.state, 5).await;
    assert!(!scene.state.world.has_structures());
    assert!(!scene.told("Saia do prédio"));
    Ok(())
}

/// Whatever burns, wherever in the city, there is a plan for the house it is in, and it has the
/// rooms the house has.
#[test]
fn every_building_of_the_city_can_wake() -> Result<(), String> {
    let world = EcsrWorld::new();
    for seed in [1, 42] {
        let (_, island) = crate::stand_in_rafdonia(seed).map_err(|e| e.to_string())?;
        for (nth, building) in island.buildings().iter().enumerate() {
            let what = || format!("{:?} {nth} of seed {seed}", building.kind);
            let mut house = convert_rafdonia_building(nth, building).ok_or_else(what)?;
            house.plan.walls_on_map = true;
            world
                .check_structure(HERE, house.origin, 0, &house.plan)
                .map_err(|why| format!("{}: {why}", what()))?;
            assert_eq!(house.walls.len(), house.plan.walls.len());
            assert_eq!(house.doors.len(), house.plan.portals.len());
            for (storey, plan) in building.storeys().enumerate() {
                for room in &plan.rooms {
                    let name = room_name(storey, room.id);
                    let mut cells = house.plan.cells.iter();
                    assert!(cells.any(|it| it.name == name), "{name} of {}", what());
                }
            }
        }
    }
    Ok(())
}

/// More houses catch fire at once than go up in a tick: each gets its heat all the same, also once
/// what gave it has burned out.
#[tokio::test]
async fn a_whole_street_burns_though_houses_wake_a_few_at_a_time() -> Result<(), String> {
    const HOUSES: usize = 20;
    let mut scene = in_a_house(true, 2).await?;
    let island = scene.state.config.rafdonia.clone().ok_or("an island")?;
    let land = scene.state.config.terrain.clone().ok_or("a land")?;
    let hearths = island.buildings().iter().filter_map(|it| {
        let &[west, north, east, south] = it.plan.rooms.first()?.floor.first()?;
        let mut tiles = (north..=south).flat_map(|y| (west..=east).map(move |x| (x, y)));
        let clear = |&(x, y): &(u16, u16)| land.rest_z(HERE, x, y, 0).ok().flatten() == Some(0);
        let (x, y) = tiles.find(clear)?;
        (all_of(it, true) && it.storeys().count() == 2).then_some(Point3D::new(x, y, 0))
    });
    for hearth in hearths.take(HOUSES) {
        scene.light(hearth)?;
        scene.light(hearth)?;
    }
    ticks(&mut scene.state, 1).await;
    let awake = scene.state.world.structures_on_map().len();
    assert!((1..HOUSES).contains(&awake), "{awake} at once");
    ticks(&mut scene.state, 20).await;
    let warm = scene.state.world.structures_with_active_atmosphere();
    assert_eq!(warm.len(), HOUSES);
    replays(&scene.state)?;
    Ok(())
}

impl Scene {
    /// `mobile` moves to `at`, with `hits` left.
    fn put(&mut self, mobile: Serial, at: Point3D, hits: u16) -> Result<(), String> {
        let go = GameCommand::Teleport {
            mobile,
            facet: HERE,
            to: at,
        };
        run(&mut self.state, go)?;
        self.leave(mobile, hits)
    }

    /// `mobile` is left with `hits`, by a command so that the log has it.
    fn leave(&mut self, mobile: Serial, hits: u16) -> Result<(), String> {
        let lost = self.hits(mobile)?.saturating_sub(hits);
        let hurt = CombatCmd::Hurt {
            mobile,
            damage: lost,
        };
        run(&mut self.state, GameCommand::Combat(hurt)).map(|_| ())
    }

    fn hits(&self, mobile: Serial) -> Result<u16, String> {
        let vitals = self.state.world.vitals_of(mobile);
        Ok(vitals.map_err(|e| e.to_string())?.hits)
    }

    /// Nobody in particular, who is no explorer: a townsman beside the hearth.
    fn townsman(&mut self) -> Result<Serial, String> {
        let spawn = CreatureCmd::SpawnCreature {
            name: "Cid".to_string(),
            key: None,
            body: 0x0190,
            hue: 0,
            facet: HERE,
            at: self.hearth,
            home: self.hearth,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        };
        run(&mut self.state, GameCommand::Creature(spawn))?.ok_or_else(|| "Cid".to_string())
    }

    /// Ticks until `done`, for as long as a small house burns.
    async fn until(&mut self, done: impl Fn(&ShardState) -> bool) -> Result<(), String> {
        for _ in 0..200 {
            ticks(&mut self.state, 1).await;
            if done(&self.state) {
                return Ok(());
            }
        }
        Err("it never comes to that".to_string())
    }

    /// The corpses at `at`, on its floor and no other.
    fn corpses(&self, at: Point3D) -> usize {
        let there = self.state.world.items_in_range(HERE, at, 0);
        let corpse = |item: Serial| {
            let lies = self.state.world.ground_item(item);
            lies.is_ok_and(|it| it.graphic == uo_ecsr::CORPSE_GRAPHIC && it.pos.z == at.z)
        };
        there.into_iter().filter(|&item| corpse(item)).count()
    }

    /// The upper storey of the house falls at the next tick.
    fn bring_down_upstairs(&mut self) -> Result<(), String> {
        let house = self.house().ok_or("no house")?;
        let upstairs = house.walls.iter().filter(|it| it.wall.level == 1);
        let fall = PendingCollapse {
            due_tick: self.state.tick,
            facet: HERE,
            structure: house.serial,
            origin: Point3D::new(self.hearth.x, self.hearth.y, 0),
            walls_top_down: upstairs.map(|it| it.serial).collect(),
        };
        self.state.pending_collapses.push(fall);
        Ok(())
    }
}

/// How many hits `packets` tell `session` that `mobile` lost, blow by blow.
fn lost(packets: &[(SessionId, ServerPacket)], session: SessionId, mobile: Serial) -> Vec<u16> {
    let told = packets.iter().filter(|(to, _)| *to == session);
    told.filter_map(|(_, packet)| match packet {
        ServerPacket::Damage { serial, amount } if *serial == mobile => Some(*amount),
        _ => None,
    })
    .collect()
}

/// An explorer sees its hits go in the smoke and falls as by a blow (RFC-0033 §6.1). The smoke
/// does nothing more to it where it lies; who gets it up in there has to take it out.
#[tokio::test]
async fn smoke_knocks_an_explorer_out_and_it_can_be_rescued() -> Result<(), String> {
    let mut scene = ablaze().await?;
    let ann = scene.ann;
    let bob = *scene.state.session_to_serial.get(&BOB).ok_or("Bob")?;
    scene.leave(ann, 8)?;
    let charges = |state: &ShardState| {
        let progress = state.world.explorer_progress(ann);
        progress.map(|it| it.knockout_charges).unwrap_or_default()
    };
    let had = charges(&scene.state);
    sent(&mut scene.rx);

    scene
        .until(|state| state.world.downed(ann).is_some())
        .await?;
    let packets = sent(&mut scene.rx);
    let blows = lost(&packets, ANN, ann);
    assert!(blows.len() > 1, "little by little: {blows:?}");
    let bar = packets.iter().any(|(to, packet)| {
        *to == ANN && matches!(packet, ServerPacket::UpdateHits { serial, .. } if *serial == ann)
    });
    assert!(bar, "she sees her bar go down");
    assert_eq!(charges(&scene.state), had - 1);
    assert!(scene.state.world.dead(ann).is_none());
    let here = scene.state.world.mobile_snapshot(ann);
    let here = here.map_err(|e| e.to_string())?.pos;
    assert_eq!(scene.corpses(here), 0);

    ticks(&mut scene.state, 60).await;
    assert!(lost(&sent(&mut scene.rx), ANN, ann).is_empty());
    assert_eq!(charges(&scene.state), had - 1, "it falls once");

    let up = CombatCmd::ReviveDowned {
        mobile: ann,
        rescuer: bob,
    };
    run(&mut scene.state, GameCommand::Combat(up))?;
    assert!(scene.state.world.downed(ann).is_none());
    assert!(scene.hits(ann)? > 0);
    // The log is written at the end of a tick.
    ticks(&mut scene.state, 1).await;
    replays(&scene.state)?;
    Ok(())
}

/// On what burns in a room full of smoke she pays for the flames or for the air, whichever is
/// worse, and never for both.
#[tokio::test]
async fn whoever_stands_in_the_flames_of_a_room_pays_once() -> Result<(), String> {
    let mut scene = ablaze().await?;
    let (ann, hearth) = (scene.ann, scene.hearth);
    scene.put(ann, hearth, 100)?;
    let mut paid = Vec::new();
    for _ in 0..4 {
        // What burned before is ash by now: a chest in flames when each toll is due.
        ticks(&mut scene.state, 15).await;
        scene.light(hearth)?;
        sent(&mut scene.rx);
        let air = scene.state.world.structure_atmosphere_hazards();
        let air = air.into_iter().find(|&(who, _)| who == ann);
        ticks(&mut scene.state, 5).await;
        let toll = lost(&sent(&mut scene.rx), ANN, ann);
        paid.push((air.map_or(0, |(_, hits)| hits), toll));
    }
    let once = |(_, toll): &(u16, Vec<u16>)| matches!(toll[..], [5..=10]);
    assert!(paid.iter().all(once), "{paid:?}");
    let both = paid.iter().any(|&(air, _)| air > 0);
    assert!(both, "the air never hurt her: {paid:?}");
    replays(&scene.state)?;
    Ok(())
}

/// Whoever is no explorer runs from the smoke, and dies of it where it got to (`evacuation.rs`).
/// Nobody killed it.
#[tokio::test]
async fn smoke_kills_whoever_is_no_explorer_and_nobody_is_to_blame() -> Result<(), String> {
    let mut scene = ablaze().await?;
    let cid = scene.townsman()?;
    scene.leave(cid, 4)?;
    let ann = scene.ann;
    let earned = |state: &ShardState| state.world.explorer_progress(ann).map(|it| it.xp);
    let before = earned(&scene.state).map_err(|e| e.to_string())?;
    sent(&mut scene.rx);
    scene
        .until(|state| state.world.vitals_of(cid).is_err())
        .await?;
    let packets = sent(&mut scene.rx);
    let body = packets.iter().find_map(|(to, packet)| match packet {
        ServerPacket::DeathAnimation { killed, corpse } if (*to, *killed) == (ANN, cid) => {
            Some(*corpse)
        }
        _ => None,
    });
    let body = body.ok_or("Ann sees it die")?;
    let (_, at) = scene.state.world.entity_placement(body).ok_or("a body")?;
    assert_ne!((at.x, at.y), (scene.hearth.x, scene.hearth.y), "it ran");
    let after = earned(&scene.state).map_err(|e| e.to_string())?;
    assert_eq!(after, before, "no kill of hers");
    replays(&scene.state)?;
    Ok(())
}

/// The floor goes from under them: both land below, seen by whoever is there, and the fall takes
/// the last hits of each.
#[tokio::test]
async fn a_floor_that_falls_takes_the_last_hits_of_who_stood_on_it() -> Result<(), String> {
    let mut scene = ablaze().await?;
    ticks(&mut scene.state, 1).await;
    let cid = scene.townsman()?;
    let ann = scene.ann;
    let below = scene.hearth;
    let above = Point3D::new(below.x, below.y, 20);
    scene.put(ann, above, 5)?;
    scene.put(cid, above, 5)?;
    scene.bring_down_upstairs()?;
    sent(&mut scene.rx);
    ticks(&mut scene.state, 1).await;

    let packets = sent(&mut scene.rx);
    assert_eq!(lost(&packets, ANN, ann), [crate::FALL_DAMAGE_PER_STOREY]);
    let drawn = packets.iter().any(|(to, packet)| {
        *to == ANN && matches!(packet, ServerPacket::DrawGamePlayer { pos, .. } if *pos == below)
    });
    assert!(drawn, "she sees herself below");
    assert!(scene.state.world.downed(ann).is_some());
    assert!(scene.state.world.vitals_of(cid).is_err(), "Cid is dead");
    assert_eq!(scene.corpses(below), 1, "his corpse is below");
    replays(&scene.state)?;
    Ok(())
}

/// The log of a shard from before #637 took the last hits of people and left them standing: it
/// says the same when read again.
#[tokio::test]
async fn an_old_log_of_smoke_replays_as_it_was() -> Result<(), String> {
    let mut scene = in_a_house(true, 2).await?;
    let old = StructureCmd::ApplyAtmosphereHazard {
        mobile: scene.ann,
        damage: u16::MAX,
    };
    run(&mut scene.state, GameCommand::Structure(old))?;
    assert_eq!(scene.hits(scene.ann)?, 0);
    assert!(scene.state.world.downed(scene.ann).is_none());
    // The log is written at the end of a tick.
    ticks(&mut scene.state, 1).await;
    replays(&scene.state)?;
    Ok(())
}

/// A tile to light a fire on, on the ground floor of `building`.
fn hearth_of(land: &uo_data::ClientData, building: &Building) -> Option<Point3D> {
    let &[west, north, east, south] = building.plan.rooms.first()?.floor.first()?;
    let mut tiles = (north..=south).flat_map(|y| (west..=east).map(move |x| (x, y)));
    let clear = |&(x, y): &(u16, u16)| land.rest_z(HERE, x, y, 0).ok().flatten() == Some(0);
    let (x, y) = tiles.find(clear)?;
    Some(Point3D::new(x, y, 0))
}

/// Something with walls of its own stands in a burning house, which can never go up (#707): the
/// next one that burns does all the same.
#[tokio::test]
async fn a_house_that_cannot_go_up_keeps_no_other_waiting() -> Result<(), String> {
    let mut scene = in_a_house(true, 2).await?;
    let island = scene.state.config.rafdonia.clone().ok_or("an island")?;
    let land = scene.state.config.terrain.clone().ok_or("a land")?;
    let apart = |a: &Building, b: &Building| {
        let ((west, north, east, south), at) = (extent(a), extent(b));
        at.0 > east + 1 || at.2 + 1 < west || at.1 > south + 1 || at.3 + 1 < north
    };
    let all = island.buildings();
    let next = (all.iter().enumerate().skip(scene.nth + 1))
        .filter(|(_, it)| all_of(it, true) && apart(&all[scene.nth], it))
        .find_map(|(nth, it)| Some((nth, hearth_of(&land, it)?)));
    let (next, hearth) = next.ok_or("no other house")?;
    let there = |nth: usize| {
        let house = convert_rafdonia_building(nth, &all[nth]);
        house.ok_or("a plan")
    };
    let house = there(scene.nth)?;
    let in_the_way = StructureCmd::RaiseStructure {
        facet: HERE,
        origin: house.origin,
        rotation: 0,
        plan: house.plan,
    };
    // The leaves of the city would keep a building with doors of its own out.
    scene.state.config.doors = Vec::new();
    run(&mut scene.state, GameCommand::Structure(in_the_way))?;

    scene.light(scene.hearth)?;
    scene.light(hearth)?;
    ticks(&mut scene.state, 5).await;
    let origin = there(next)?.origin;
    let awake = scene.state.world.structures_on_map().into_iter();
    let awake: Vec<_> = awake
        .filter_map(|it| Some(scene.state.world.structure(it)?.root.origin))
        .collect();
    assert_eq!(awake, [origin]);
    Ok(())
}

/// However long a house waits for its turn to go up, it does not get all the smoke of that time in
/// one tick (#707).
#[tokio::test]
async fn a_house_that_goes_up_late_is_not_flooded_with_smoke() -> Result<(), String> {
    const HOUSES: usize = 60;
    let mut scene = in_a_house(true, 2).await?;
    let island = scene.state.config.rafdonia.clone().ok_or("an island")?;
    let land = scene.state.config.terrain.clone().ok_or("a land")?;
    let homes = island.buildings().iter().filter(|it| all_of(it, true));
    let hearths: Vec<_> = homes
        .filter_map(|it| hearth_of(&land, it))
        .take(HOUSES)
        .collect();
    for hearth in hearths {
        scene.light(hearth)?;
    }
    let (mut known, mut most) = (std::collections::BTreeSet::new(), 0);
    for _ in 0..HOUSES + 5 {
        ticks(&mut scene.state, 1).await;
        for house in scene.state.world.structures_on_map() {
            if known.insert(house) {
                let house = scene.state.world.structure(house).ok_or("a house")?;
                let smoke = house.cells.iter().map(|it| it.atmosphere.smoke).sum();
                most = most.max(smoke);
            }
        }
    }
    assert!(known.len() > HOUSES / 2, "{} went up", known.len());
    // A second's worth, and what the tick itself brings.
    assert!(most < 3_000, "{most}");
    Ok(())
}

/// Masons put the walls of the map up again one by one. A shard that starts in the middle of that,
/// or right after, knocks none of them down again (#707).
#[tokio::test]
async fn a_restart_leaves_the_walls_that_were_mended() -> Result<(), String> {
    for to_the_end in [false, true] {
        let mut scene = ablaze().await?;
        let whole = scene.standing()?;
        ticks(&mut scene.state, 260).await;
        let ruin = scene.standing()?;
        assert!(ruin < whole);
        let away = GameCommand::Teleport {
            mobile: scene.ann,
            facet: HERE,
            to: scene.state.config.spawn.1,
        };
        run(&mut scene.state, away)?;
        // To the tick at which the first wall that fell is due.
        scene.state.tick = scene.state.tick - 260 + MENDED_AFTER;
        let mut mended = ruin;
        for _ in 0..260 {
            ticks(&mut scene.state, 1).await;
            mended = scene.standing()?;
            if mended > ruin && (!to_the_end || mended == whole) {
                break;
            }
        }
        assert_eq!(mended == whole, to_the_end, "{ruin} {mended} {whole}");
        scene.restart()?;
        ticks(&mut scene.state, 40).await;
        assert_eq!(scene.standing()?, mended, "of {whole}");
    }
    Ok(())
}

/// The walls of a burnt house are those of the map: whoever looks on elsewhere goes on seeing the
/// short way (#707).
#[tokio::test]
async fn a_burnt_house_costs_nobody_the_short_way_of_sight() -> Result<(), String> {
    let mut scene = in_a_house(true, 2).await?;
    let ann = scene.ann;
    scene.state.config.field_of_view = false;
    // Far off, where no miasma dims the day.
    let island = scene.state.config.rafdonia.clone().ok_or("an island")?;
    let land = scene.state.config.terrain.clone().ok_or("a land")?;
    let homes = island.buildings().iter().rev();
    let grey = |at| crate::miasma::grey_at(&scene.state.config, &scene.state.world, HERE, at);
    let mut far = homes.filter_map(|it| hearth_of(&land, it));
    let away = far.find(|&at| !grey(at) && at.chebyshev_distance(scene.hearth) > 100);
    let away = away.ok_or("nowhere to stand")?;
    let at = scene.hits(ann)?;
    scene.put(ann, away, at)?;
    // Day at any hour, and told to her client.
    scene.state.config.sky.fixed_light = Some(crate::sky::DAY_LIGHT);
    scene.state.next_light_check = 0;
    ticks(&mut scene.state, 1).await;
    assert!(scene.state.sees_all_clear(ANN, ann));
    scene.light(scene.hearth)?;
    ticks(&mut scene.state, 2).await;
    assert!(scene.house().is_some());
    assert!(scene.state.sees_all_clear(ANN, ann));
    Ok(())
}
