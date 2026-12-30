//! Buildings of rooms on a headless shard (RFC-0065 §7): what is heard and smelt in the bedroom of
//! the stone cottage while its door is open, shut, and beside a hole in the partition.

use std::path::Path;

use dss_bim_compiler::{Blueprint, Library, snapshot};
use uo_ecsr::{
    AMBIENT_HEAT_MILLI_C, Enclosure, Structure, StructureCell, StructureCmd, WallPortalKind,
    WallPortalState,
};

use super::*;
use uo_net::SessionId;

use crate::doors;
use crate::noise::{NoiseImpulse, hearers};
use crate::physical_verbs::in_sight;
use crate::{HeadlessShard, StructurePlacement, raise_building};

const AT: Point3D = Point3D::new(1_000, 1_000, 0);
/// Steps the smoke of a fire has to get about.
const STEPS: usize = 20;
const SMOKE: u64 = 1_000_000;

/// The cottage as the compiler leaves it on disk.
fn cottage() -> Result<Vec<u8>, String> {
    let blueprints = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../blueprints");
    let library = Library::open(&blueprints)?;
    let source = blueprints.join("buildings/stone_cottage_v1.toml");
    let source = std::fs::read_to_string(source).map_err(|err| err.to_string())?;
    let source = Blueprint::parse(&source).map_err(|err| err.to_string())?;
    let compiled = library.compile(&source, &BTreeMap::new(), 7)?;
    let building = compiled.building.ok_or("the cottage does not compile")?;
    Ok(snapshot::encode(&building))
}

fn shard(db_path: Option<std::path::PathBuf>) -> Result<HeadlessShard, String> {
    let config = ShardConfig {
        db_path,
        ..ShardConfig::default()
    };
    HeadlessShard::open(config).map_err(|err| err.to_string())
}

fn raise(shard: &mut HeadlessShard) -> Result<Serial, String> {
    let command = raise_building(&cottage()?, Facet::Trammel, AT, 0);
    let command = command.map_err(|err| err.to_string())?;
    let raised = shard.apply_command(command);
    raised
        .map_err(|err| format!("{err:?}"))?
        .ok_or_else(|| "no building".to_owned())
}

fn read(shard: &HeadlessShard, serial: Serial) -> Result<Structure, String> {
    let structure = shard.world().structure(serial);
    structure.ok_or_else(|| "no building".to_owned())
}

fn set(shard: &mut HeadlessShard, portal: Serial, state: WallPortalState) -> Result<(), String> {
    let command = GameCommand::Structure(StructureCmd::SetWallPortal { portal, state });
    let set = shard.apply_command(command);
    set.map(|_| ()).map_err(|err| format!("{err:?}"))
}

/// What is left in the bedroom of a sound made in the hall, per mille, and how much of the smoke
/// of a fire in the hall gets there in [`STEPS`] steps.
fn in_the_bedroom(house: &Structure) -> Result<(u16, u64), String> {
    let hall = house.cell("hall").ok_or("a hall")?.serial;
    let bedroom = house.cell("bedroom").ok_or("a bedroom")?.serial;
    let mut smoke = BTreeMap::from([(hall, SMOKE)]);
    for _ in 0..STEPS {
        house.spread_gas(&mut smoke);
    }
    let sound = house.sound_between(Some(hall), Some(bedroom));
    Ok((sound, smoke.get(&bedroom).copied().unwrap_or_default()))
}

#[tokio::test]
async fn sound_and_smoke_reach_the_bedroom_by_the_door_and_by_the_hole() -> Result<(), String> {
    let (dir, path) = temp_db("structures")?;
    let mut shard = shard(Some(path))?;
    let cottage = raise(&mut shard)?;
    shard.step_default_tick().await;

    let house = read(&shard, cottage)?;
    let door = house.portal("bedroom_door").ok_or("a door")?;
    let (door, partition) = (door.serial, door.wall);
    let shut = WallPortalState::Closed;
    if door_state(&house)? != shut {
        set(&mut shard, door, shut)?;
    }
    let closed = in_the_bedroom(&read(&shard, cottage)?)?;
    set(&mut shard, door, WallPortalState::Open)?;
    let open = in_the_bedroom(&read(&shard, cottage)?)?;
    set(&mut shard, door, shut)?;
    assert_eq!(in_the_bedroom(&read(&shard, cottage)?)?, closed);

    // A shut door leaves a fifth of the sound and lets little smoke by; an open one, all of the
    // sound and fourteen times the smoke.
    assert_eq!(closed, (200, 15_684));
    assert_eq!(open, (1_000, 225_914));

    // Blow by blow, the partition holds until it does not.
    let wall = house.walls.iter().find(|it| it.serial == partition);
    let hp = wall.ok_or("a partition")?.wall.hp;
    let strike = |damage| {
        GameCommand::Structure(StructureCmd::StrikeWall {
            wall: partition,
            damage,
        })
    };
    let struck = shard.apply_command(strike(hp - 1));
    assert_eq!(struck, Ok(None));
    assert_eq!(in_the_bedroom(&read(&shard, cottage)?)?, closed, "cracked");
    let breach = shard.apply_command(strike(1));
    let breach = breach.map_err(|err| format!("{err:?}"))?;
    let house = read(&shard, cottage)?;
    let hole = house.portals.iter().find(|it| Some(it.serial) == breach);
    let hole = hole.ok_or("a breach")?;
    assert_eq!(hole.portal.kind, WallPortalKind::Breach);
    assert_eq!((hole.wall, hole.cells.len()), (partition, 2));
    assert_eq!(door_state(&house)?, shut, "the door is still shut");
    let breached = in_the_bedroom(&house)?;
    assert_eq!(breached, (1_000, 282_935), "wider than the door");

    // The next tick settles the air: both rooms are still indoors.
    assert!(house.cells.iter().any(|it| it.dirty));
    shard.step_default_tick().await;
    let house = read(&shard, cottage)?;
    let indoor = |it: &StructureCell| !it.dirty && it.cell.enclosure == Enclosure::Indoor;
    assert!(house.cells.iter().all(indoor));

    // A hole in an outer wall lets the weather into the bedroom, and by the partition the hall.
    let bedroom = house.cell("bedroom").ok_or("a bedroom")?.serial;
    let outer = house.walls.iter().find(|it| it.cells == [bedroom]);
    let command = GameCommand::Structure(StructureCmd::StrikeWall {
        wall: outer.ok_or("an outer wall")?.serial,
        damage: u32::MAX,
    });
    assert!(shard.apply_command(command).is_ok_and(|it| it.is_some()));
    shard.step_default_tick().await;
    let house = read(&shard, cottage)?;
    let open = |it: &StructureCell| !it.dirty && it.cell.enclosure == Enclosure::SemiOpen;
    assert!(house.cells.iter().all(open), "{:?}", house.cells);

    // The op-log alone tells the same story, with no blueprint at hand.
    shard.step_default_tick().await;
    let commands = floor1::replays(&shard.state)?;
    assert!(commands >= 8, "{commands}");
    drop(shard);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

fn door_state(house: &Structure) -> Result<WallPortalState, String> {
    let door = house.portal("bedroom_door").ok_or("a door")?;
    Ok(door.portal.state)
}

#[tokio::test]
async fn the_shard_raises_what_the_compiler_worked_out() -> Result<(), String> {
    let mut shard = shard(None)?;
    let serial = raise(&mut shard)?;
    let house = read(&shard, serial)?;
    let bytes = cottage()?;
    let built = snapshot::decode(&bytes).map_err(|err| err.to_string())?;
    assert_eq!(house.blueprint, built.id);
    assert_eq!(
        house.root.blueprint_hash,
        snapshot::hash(&bytes).map_err(|err| err.to_string())?
    );
    assert_eq!(house.cells.len(), built.cells.len());
    assert_eq!(house.walls.len(), built.walls.len());
    assert_eq!(house.portals.len(), built.portals.len());
    let far = [i32::from(AT.x) * 4, i32::from(AT.y) * 4];
    for cell in &built.cells {
        let raised = house.cell(&cell.id).ok_or("a cell")?;
        let min_q = [cell.min_q[0] + far[0], cell.min_q[1] + far[1]];
        assert_eq!(raised.cell.min_q, min_q, "{}", cell.id);
        assert_eq!(raised.cell.volume_dm3, cell.volume_dm3);
    }

    // Nothing changes while no wall does, and there is no room for a second one there.
    let before = shard.world().snapshot();
    let again = raise_building(&bytes, Facet::Trammel, AT, 2).map_err(|err| err.to_string())?;
    assert!(shard.apply_command(again).is_ok(), "back to back");
    assert_ne!(shard.world().snapshot(), before);
    assert!(raise(&mut shard).is_err());

    let mut damaged = bytes;
    damaged[20] ^= 1;
    assert!(raise_building(&damaged, Facet::Trammel, AT, 0).is_err());
    Ok(())
}

#[tokio::test]
async fn a_breached_wall_can_be_repaired_and_a_building_demolished_and_replayed()
-> Result<(), String> {
    let (dir, path) = temp_db("structures-lifecycle")?;
    let mut shard = shard(Some(path))?;
    let cottage = raise(&mut shard)?;
    shard.step_default_tick().await;

    let house = read(&shard, cottage)?;
    let bedroom = house.cell("bedroom").ok_or("a bedroom")?.serial;
    let outer = house
        .walls
        .iter()
        .find(|it| it.cells == [bedroom])
        .ok_or("an outer wall")?;
    let (outer_serial, max_hp) = (outer.serial, outer.wall.max_hp);

    // Breach bedroom's outer wall -> bedroom becomes SemiOpen while hall remains Indoor.
    shard
        .apply_command(GameCommand::Structure(StructureCmd::StrikeWall {
            wall: outer_serial,
            damage: max_hp,
        }))
        .map_err(|err| format!("{err:?}"))?;
    shard.step_default_tick().await;
    let mid = read(&shard, cottage)?;
    assert_eq!(
        mid.cell("bedroom").ok_or("a bedroom")?.cell.enclosure,
        Enclosure::SemiOpen
    );
    assert_eq!(
        mid.cell("hall").ok_or("a hall")?.cell.enclosure,
        Enclosure::Indoor
    );

    // Repair outer wall back to full hp -> breach removed, rooms return to Indoor on next tick.
    shard
        .apply_command(GameCommand::Structure(StructureCmd::RepairWall {
            wall: outer_serial,
            amount: max_hp,
        }))
        .map_err(|err| format!("{err:?}"))?;
    shard.step_default_tick().await;
    let house = read(&shard, cottage)?;
    assert!(
        house
            .cells
            .iter()
            .all(|it| !it.dirty && it.cell.enclosure == Enclosure::Indoor)
    );
    assert!(
        !house
            .portals
            .iter()
            .any(|it| it.portal.kind == WallPortalKind::Breach)
    );

    // Demolish structure -> footprint becomes available again, and full op-log replays cleanly.
    shard
        .apply_command(GameCommand::Structure(StructureCmd::DemolishStructure {
            structure: cottage,
        }))
        .map_err(|err| format!("{err:?}"))?;
    assert!(shard.world().structure(cottage).is_none());
    let rebuilt = raise(&mut shard)?;
    assert!(shard.world().structure(rebuilt).is_some());

    shard.step_default_tick().await;
    let commands = floor1::replays(&shard.state)?;
    assert!(commands >= 7, "{commands}");
    drop(shard);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[tokio::test]
async fn movement_and_sight_respect_cottage_walls_doors_windows_and_breaches() -> Result<(), String>
{
    let mut shard = shard(None)?;
    let cottage = raise(&mut shard)?;
    let house = read(&shard, cottage)?;
    let front_door = house.portal("front_door").ok_or("front_door")?.serial;
    let window = house
        .portal("hall_south_window")
        .ok_or("hall_south_window")?
        .serial;
    let bedroom_door = house.portal("bedroom_door").ok_or("bedroom_door")?.serial;

    // Spawn Ann outside front_door (1001, 999) and Bob inside the hall (1001, 1000).
    let ann = shard
        .apply_command(GameCommand::EnterWorld {
            name: "Ann".to_owned(),
        })
        .map_err(|err| format!("{err:?}"))?
        .ok_or("ann")?;
    let bob = shard
        .apply_command(GameCommand::EnterWorld {
            name: "Bob".to_owned(),
        })
        .map_err(|err| format!("{err:?}"))?
        .ok_or("bob")?;
    let place = |shard: &mut HeadlessShard, mobile, x, y| -> Result<(), String> {
        shard
            .apply_command(GameCommand::Teleport {
                mobile,
                facet: Facet::Trammel,
                to: Point3D::new(x, y, 0),
            })
            .map(|_| ())
            .map_err(|err| format!("{err:?}"))
    };
    let step = |shard: &mut HeadlessShard, mobile, direction| {
        // Turn first (unless already facing it), then step.
        let facing = shard
            .world()
            .mobile_snapshot(mobile)
            .map(|me| me.direction)
            .ok();
        if facing != Some(direction) {
            let _ = shard.apply_command(GameCommand::Move {
                mobile,
                direction,
                running: false,
            });
        }
        shard.apply_command(GameCommand::Move {
            mobile,
            direction,
            running: false,
        })
    };

    // 1. Solid north wall at x=1000 blocks movement and sight.
    place(&mut shard, ann, 1_000, 999)?;
    place(&mut shard, bob, 1_000, 1_000)?;
    assert!(step(&mut shard, ann, Direction::South).is_err());
    assert!(in_sight(shard.world(), None, ann, bob).is_err());
    let bob_snap = shard
        .world()
        .mobile_snapshot(bob)
        .map_err(|err| err.to_string())?;
    assert!(!shard.state.makes_out(ann, &bob_snap));

    // 2. Closed front_door at x=1001 blocks both movement and sight; opening it clears both.
    place(&mut shard, ann, 1_001, 999)?;
    place(&mut shard, bob, 1_001, 1_000)?;
    assert!(step(&mut shard, ann, Direction::South).is_err());
    assert!(in_sight(shard.world(), None, ann, bob).is_err());

    set(&mut shard, front_door, WallPortalState::Open)?;
    assert!(in_sight(shard.world(), None, ann, bob).is_ok());
    let bob_snap = shard
        .world()
        .mobile_snapshot(bob)
        .map_err(|err| err.to_string())?;
    assert!(shard.state.makes_out(ann, &bob_snap));
    assert!(step(&mut shard, ann, Direction::South).is_ok());
    assert_eq!(
        shard
            .world()
            .mobile_snapshot(ann)
            .map_err(|err| err.to_string())?
            .pos,
        Point3D::new(1_001, 1_000, 0)
    );

    // 3. Open hall_south_window at x=1003 lets sight through, blocks movement; closing shutters blocks sight.
    place(&mut shard, ann, 1_003, 999)?;
    place(&mut shard, bob, 1_003, 1_000)?;
    assert!(step(&mut shard, ann, Direction::South).is_err());
    assert!(in_sight(shard.world(), None, ann, bob).is_ok());
    set(&mut shard, window, WallPortalState::Closed)?;
    assert!(in_sight(shard.world(), None, ann, bob).is_err());

    // 4. Bedroom partition: closing bedroom_door blocks movement and sight across x=1004 -> 1005.
    place(&mut shard, ann, 1_004, 1_001)?;
    place(&mut shard, bob, 1_005, 1_001)?;
    assert!(in_sight(shard.world(), None, ann, bob).is_ok());
    set(&mut shard, bedroom_door, WallPortalState::Closed)?;
    assert!(in_sight(shard.world(), None, ann, bob).is_err());
    assert!(step(&mut shard, ann, Direction::East).is_err());
    Ok(())
}

#[tokio::test]
async fn a_wolf_in_the_bedroom_hears_steps_through_the_partition_according_to_door_state()
-> Result<(), String> {
    let mut shard = shard(None)?;
    let cottage = raise(&mut shard)?;
    let house = read(&shard, cottage)?;
    let door = house.portal("bedroom_door").ok_or("bedroom_door")?;
    let (bedroom_door, partition) = (door.serial, door.wall);

    // Maker in hall (1002, 1000) and aggressive wolf in bedroom (1006, 1000): 4 tiles apart across
    // the solid part of the timber partition, out of the line of the door and of the breach.
    let ann = shard
        .apply_command(GameCommand::EnterWorld {
            name: "Ann".to_owned(),
        })
        .map_err(|err| format!("{err:?}"))?
        .ok_or("ann")?;
    let maker_pos = Point3D::new(1_002, 1_000, 0);
    let wolf_pos = Point3D::new(1_006, 1_000, 0);
    shard
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet: Facet::Trammel,
            to: maker_pos,
        })
        .map_err(|err| format!("{err:?}"))?;
    let wolf = shard
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a wolf".to_owned(),
            key: None,
            body: 0x00E1,
            hue: 0,
            facet: Facet::Trammel,
            at: wolf_pos,
            home: wolf_pos,
            range: 4,
            temper: Temper::Aggressive,
            stats: None,
        }))
        .map_err(|err| format!("{err:?}"))?
        .ok_or("wolf")?;

    let running_step = NoiseImpulse {
        facet: Facet::Trammel,
        at: maker_pos,
        reach: 10,
    };

    // With bedroom_door closed, sound transmission is 200/1000 -> effective reach 2 < 4 tiles.
    set(&mut shard, bedroom_door, WallPortalState::Closed)?;
    assert_eq!(hearers(shard.world(), None, running_step, ann), vec![]);

    // With bedroom_door open, sound goes round at 1000/1000 -> effective reach 10 >= 4 tiles.
    set(&mut shard, bedroom_door, WallPortalState::Open)?;
    assert_eq!(hearers(shard.world(), None, running_step, ann), vec![wolf]);

    // Closing the door muffles it again, and breaching the partition lets full sound through.
    set(&mut shard, bedroom_door, WallPortalState::Closed)?;
    assert_eq!(hearers(shard.world(), None, running_step, ann), vec![]);
    shard
        .apply_command(GameCommand::Structure(StructureCmd::StrikeWall {
            wall: partition,
            damage: u32::MAX,
        }))
        .map_err(|err| format!("{err:?}"))?;
    assert_eq!(hearers(shard.world(), None, running_step, ann), vec![wolf]);
    Ok(())
}

#[tokio::test]
async fn configured_structures_raise_at_boot_idempotently_and_replay() -> Result<(), String> {
    let (dir, path) = temp_db("structures-boot")?;
    let placement = StructurePlacement::from_bytes(cottage()?, Facet::Trammel, AT, 0);
    let config = ShardConfig {
        db_path: Some(path),
        structures: vec![placement],
        ..ShardConfig::default()
    };
    let mut shard = HeadlessShard::open(config).map_err(|err| err.to_string())?;
    shard.step_default_tick().await;
    assert_eq!(shard.world().structures().len(), 1);
    assert_eq!(shard.world().structures()[0].blueprint, "stone_cottage_v1");

    // Calling boot placement again must not duplicate or fail.
    shard.state.raise_configured_structures();
    assert_eq!(shard.world().structures().len(), 1);

    let commands = floor1::replays(&shard.state)?;
    assert!(commands >= 1, "{commands}");
    drop(shard);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[tokio::test]
async fn player_and_npc_operate_wall_portals_and_strike_or_repair_walls_ahead() -> Result<(), String>
{
    let placement = StructurePlacement::from_bytes(cottage()?, Facet::Trammel, AT, 0);
    let config = ShardConfig {
        structures: vec![placement],
        ..ShardConfig::default()
    };
    let mut shard = HeadlessShard::open(config).map_err(|err| err.to_string())?;
    shard.step_default_tick().await;
    let cottage_serial = shard.world().structures()[0].serial;

    // Spawn a player bound to a session outside front_door (1001, 999), facing South.
    let ann = shard
        .apply_command(GameCommand::EnterWorld {
            name: "Ann".to_owned(),
        })
        .map_err(|err| format!("{err:?}"))?
        .ok_or("ann")?;
    let session = SessionId(42);
    shard.state.session_to_serial.insert(session, ann);
    shard.state.serial_to_session.insert(ann, session);
    shard
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet: Facet::Trammel,
            to: Point3D::new(1_001, 999, 0),
        })
        .map_err(|err| format!("{err:?}"))?;
    let _ = shard.apply_command(GameCommand::Move {
        mobile: ann,
        direction: Direction::South,
        running: false,
    });

    // Open front_door via 0x12 open_the_door_ahead, then step inside, turn North and close it.
    assert_eq!(
        read(&shard, cottage_serial)?
            .portal("front_door")
            .ok_or("front_door")?
            .portal
            .state,
        WallPortalState::Closed
    );
    shard.state.open_the_door_ahead(session).await;
    assert_eq!(
        read(&shard, cottage_serial)?
            .portal("front_door")
            .ok_or("front_door")?
            .portal
            .state,
        WallPortalState::Open
    );
    shard
        .apply_command(GameCommand::Move {
            mobile: ann,
            direction: Direction::South,
            running: false,
        })
        .map_err(|err| format!("{err:?}"))?;
    let _ = shard.apply_command(GameCommand::Move {
        mobile: ann,
        direction: Direction::North,
        running: false,
    });
    shard.state.open_the_door_ahead(session).await;
    assert_eq!(
        read(&shard, cottage_serial)?
            .portal("front_door")
            .ok_or("front_door")?
            .portal
            .state,
        WallPortalState::Closed
    );

    // Strike the north stone wall ahead from (1000, 999) facing South, then repair it back to whole.
    shard
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet: Facet::Trammel,
            to: Point3D::new(1_000, 999, 0),
        })
        .map_err(|err| format!("{err:?}"))?;
    let _ = shard.apply_command(GameCommand::Move {
        mobile: ann,
        direction: Direction::South,
        running: false,
    });
    assert!(shard.state.strike_wall_ahead(session, 5_000).await);
    assert!(
        read(&shard, cottage_serial)?
            .portals
            .iter()
            .any(|p| p.portal.kind == WallPortalKind::Breach)
    );
    assert!(shard.state.repair_wall_ahead(session, 5_000).await);
    assert!(
        !read(&shard, cottage_serial)?
            .portals
            .iter()
            .any(|p| p.portal.kind == WallPortalKind::Breach)
    );

    // Human NPC before closed bedroom_door can_step and opens it via open_the_way.
    let bedroom_door = read(&shard, cottage_serial)?
        .portal("bedroom_door")
        .ok_or("bedroom_door")?
        .serial;
    set(&mut shard, bedroom_door, WallPortalState::Closed)?;
    let npc = shard
        .apply_command(GameCommand::EnterWorld {
            name: "Townsman".to_owned(),
        })
        .map_err(|err| format!("{err:?}"))?
        .ok_or("npc")?;
    shard
        .apply_command(GameCommand::Teleport {
            mobile: npc,
            facet: Facet::Trammel,
            to: Point3D::new(1_004, 1_001, 0),
        })
        .map_err(|err| format!("{err:?}"))?;
    assert!(doors::can_step(shard.world(), npc, Direction::East));
    shard.state.open_the_way(npc, Direction::East).await;
    assert_eq!(
        read(&shard, cottage_serial)?
            .portal("bedroom_door")
            .ok_or("bedroom_door")?
            .portal
            .state,
        WallPortalState::Open
    );
    Ok(())
}

#[tokio::test]
async fn cottage_snapshot_roundtrips_over_0xbf_4e5b_protocol() -> Result<(), String> {
    let mut shard = shard(None)?;
    let serial = raise(&mut shard)?;
    let house = read(&shard, serial)?;
    let msg = crate::structures::structure_snapshot_message(&house);
    let packet = uo_protocol::ServerPacket::BimStructures(msg);
    let wire = uo_protocol::encode_server_packet(&packet).map_err(|err| err.to_string())?;
    let decoded =
        uo_protocol::decode_server_packet(&wire, uo_types::ClientVersion::DEFAULT_CLASSIC_UO)
            .map_err(|err| err.to_string())?;
    assert_eq!(decoded, packet);
    Ok(())
}

#[tokio::test]
async fn hall_fire_spreads_to_bedroom_breaches_timber_and_spares_stone() -> Result<(), String> {
    let mut shard = shard(None)?;
    let serial = raise(&mut shard)?;
    let before = read(&shard, serial)?;
    let hall = before.cell("hall").ok_or("hall")?.serial;
    let bedroom = before.cell("bedroom").ok_or("bedroom")?.serial;

    assert!(
        !shard.world().has_active_atmosphere(),
        "fresh building starts quiet with zero tick writes"
    );

    shard
        .apply_command(GameCommand::Structure(StructureCmd::InjectCellAtmosphere {
            cell: hall,
            smoke_delta: 20_000,
            heat_delta_milli_c: 400_000,
        }))
        .map_err(|err| format!("{err:?}"))?;
    assert!(shard.world().has_active_atmosphere());

    // The partition stands for 5 s, however hot the hall is.
    for _ in 0..105 {
        shard.state.run_structures();
    }

    let after = read(&shard, serial)?;
    let timber = after
        .walls
        .iter()
        .find(|w| w.wall.flammability > 0)
        .ok_or("int_timber_partition")?;
    assert_eq!(timber.wall.hp, 0, "int_timber_partition burns through");
    assert!(
        after
            .portals
            .iter()
            .any(|p| p.wall == timber.serial && p.portal.kind == WallPortalKind::Breach),
        "burned timber partition leaves a breach"
    );

    let stone_walls: Vec<_> = after
        .walls
        .iter()
        .filter(|w| w.wall.flammability == 0)
        .collect();
    assert!(!stone_walls.is_empty());
    for stone in stone_walls {
        assert_eq!(
            stone.wall.hp, stone.wall.max_hp,
            "ext_stone_wall resists fire untouched"
        );
    }

    let bed = after
        .cells
        .iter()
        .find(|c| c.serial == bedroom)
        .ok_or("bedroom")?;
    assert!(bed.atmosphere.smoke > 0, "smoke propagated to bedroom");
    assert!(
        bed.atmosphere.heat_milli_c > AMBIENT_HEAT_MILLI_C,
        "heat propagated to bedroom"
    );
    Ok(())
}

#[tokio::test]
async fn weather_respects_enclosure_across_breach_and_repair() -> Result<(), String> {
    let mut shard = shard(None)?;
    let origin = Point3D::new(3_570, 2_055, 0);
    let command =
        raise_building(&cottage()?, Facet::Felucca, origin, 0).map_err(|err| err.to_string())?;
    let serial = shard
        .apply_command(command)
        .map_err(|err| format!("{err:?}"))?
        .ok_or("raised cottage on Felucca")?;

    let hall_tile = Point3D::new(origin.x + 2, origin.y + 2, 0);
    let rain_tick = (0_u64..6_000)
        .map(|step| step * crate::weather::STAGE_TICKS)
        .find(|&tick| {
            crate::weather::at(tick, Facet::Felucca, hall_tile).is_some_and(|w| w.density > 0)
        })
        .ok_or("expected a storm over hall_tile")?;

    let raw = crate::weather::at(rain_tick, Facet::Felucca, hall_tile).ok_or("raw weather")?;
    assert!(
        crate::weather::effective_at(shard.world(), rain_tick, Facet::Felucca, hall_tile).is_none(),
        "intact Indoor hall shelters from rain"
    );

    let house = read(&shard, serial)?;
    let hall = house.cell("hall").ok_or("hall")?.serial;
    let ext_wall = house
        .walls
        .iter()
        .find(|w| w.cells == vec![hall])
        .ok_or("exterior hall wall")?
        .serial;

    shard
        .apply_command(GameCommand::Structure(StructureCmd::StrikeWall {
            wall: ext_wall,
            damage: 5_000,
        }))
        .map_err(|err| format!("{err:?}"))?;
    shard.state.run_structures();
    assert_eq!(
        read(&shard, serial)?
            .cell("hall")
            .ok_or("hall")?
            .cell
            .enclosure,
        Enclosure::SemiOpen
    );

    let breached =
        crate::weather::effective_at(shard.world(), rain_tick, Facet::Felucca, hall_tile)
            .ok_or("rain should enter SemiOpen hall after exterior breach")?;
    assert!(breached.density > 0 && breached.density < raw.density);

    shard
        .apply_command(GameCommand::Structure(StructureCmd::RepairWall {
            wall: ext_wall,
            amount: 5_000,
        }))
        .map_err(|err| format!("{err:?}"))?;
    shard.state.run_structures();
    assert_eq!(
        read(&shard, serial)?
            .cell("hall")
            .ok_or("hall")?
            .cell
            .enclosure,
        Enclosure::Indoor
    );
    assert!(
        crate::weather::effective_at(shard.world(), rain_tick, Facet::Felucca, hall_tile).is_none(),
        "repaired Indoor hall keeps rain out again"
    );
    Ok(())
}

#[tokio::test]
async fn two_storey_house_propagates_sound_smoke_and_heat_across_stairs() -> Result<(), String> {
    let blueprints = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../blueprints");
    let library = Library::open(&blueprints)?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dss-bim-compiler/tests/fixtures/two_storey_house_v2.toml");
    let source = std::fs::read_to_string(fixture).map_err(|err| err.to_string())?;
    let parsed = Blueprint::parse(&source).map_err(|err| err.to_string())?;
    let compiled = library.compile(&parsed, &BTreeMap::new(), 11)?;
    let building = compiled
        .building
        .ok_or("two-storey house failed to compile")?;
    let bytes = snapshot::encode(&building);

    let mut shard = shard(None)?;
    let command = raise_building(&bytes, Facet::Trammel, Point3D::new(1_200, 1_200, 0), 0)
        .map_err(|err| err.to_string())?;
    let serial = shard
        .apply_command(command)
        .map_err(|err| format!("{err:?}"))?
        .ok_or("raised two-storey house")?;

    let before = read(&shard, serial)?;
    assert_eq!(before.stairs.len(), 1);
    let hall = before.cell("hall").ok_or("hall")?.serial;
    let upper = before.cell("upper_hall").ok_or("upper_hall")?.serial;

    // Sound travels vertically through the stairwell between ground and upper hall.
    let sound = before.sound_between(Some(hall), Some(upper));
    assert!(
        sound >= 800,
        "expected stairwell sound transmission, got {sound}"
    );

    // Smoke and heat injected on the ground floor rise into the upper storey through the stair.
    shard
        .apply_command(GameCommand::Structure(StructureCmd::InjectCellAtmosphere {
            cell: hall,
            smoke_delta: 10_000,
            heat_delta_milli_c: 120_000,
        }))
        .map_err(|err| format!("{err:?}"))?;
    for _ in 0..4 {
        shard.state.run_structures();
    }

    let after = read(&shard, serial)?;
    let upper_cell = after
        .cells
        .iter()
        .find(|c| c.serial == upper)
        .ok_or("upper_hall")?;
    assert!(
        upper_cell.atmosphere.smoke > 0,
        "smoke should travel up the stairwell"
    );
    assert!(
        upper_cell.atmosphere.heat_milli_c > AMBIENT_HEAT_MILLI_C,
        "heat should travel up the stairwell"
    );
    Ok(())
}

#[tokio::test]
async fn rafdonia_city_buildings_convert_and_raise_with_vertical_propagation() -> Result<(), String>
{
    let terrain = uo_data::rafdonia::RafdoniaTerrain::new(0, 6_144, 4_096)
        .map_err(|e| format!("rafdonia terrain: {e}"))?;
    let buildings = terrain.buildings();
    assert!(
        buildings.len() >= 100,
        "expected Rafdonia city buildings, got {}",
        buildings.len()
    );

    let mut city_shard = shard(None)?;
    let report =
        crate::raise_rafdonia_structures(&mut city_shard, buildings, Facet::Trammel, Some(40));
    assert!(
        report.raised >= 20,
        "expected at least 20 raised Rafdonia buildings, got {report:?}"
    );
    assert!(report.total_cells >= report.raised);
    assert!(report.total_walls >= report.raised * 4);

    // Find a multi-storey Rafdonia building with stairs and verify vertical smoke/heat transfer.
    let multi = buildings
        .iter()
        .enumerate()
        .find(|(_, b)| !b.stairs.is_empty() && !b.above.is_empty())
        .ok_or("no multi-storey building with stairs in Rafdonia")?;
    let converted = crate::convert_rafdonia_building(multi.0, multi.1)
        .ok_or("multi-storey Rafdonia building failed to convert")?;
    assert!(
        !converted.plan.stairs.is_empty(),
        "expected VerticalLink stairs on converted multi-storey Rafdonia building"
    );
    let mut isolated = shard(None)?;
    let serial = isolated
        .apply_command(GameCommand::Structure(StructureCmd::RaiseStructure {
            facet: Facet::Trammel,
            origin: converted.origin,
            rotation: 0,
            plan: converted.plan,
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("raised multi-storey Rafdonia building")?;
    let built = read(&isolated, serial)?;
    let stair = built.stairs.first().ok_or("stair")?;
    assert_eq!(stair.cells.len(), 2);
    let (ground, upper) = (stair.cells[0], stair.cells[1]);
    assert!(
        built.sound_between(Some(ground), Some(upper)) >= 800,
        "sound should propagate across Rafdonia stairwell"
    );
    isolated
        .apply_command(GameCommand::Structure(StructureCmd::InjectCellAtmosphere {
            cell: ground,
            smoke_delta: 12_000,
            heat_delta_milli_c: 120_000,
        }))
        .map_err(|e| format!("{e:?}"))?;
    for _ in 0..4 {
        isolated.state.run_structures();
    }
    let after = read(&isolated, serial)?;
    let upper_cell = after
        .cells
        .iter()
        .find(|c| c.serial == upper)
        .ok_or("upper cell")?;
    assert!(upper_cell.atmosphere.smoke > 0);
    assert!(upper_cell.atmosphere.heat_milli_c > AMBIENT_HEAT_MILLI_C);
    Ok(())
}

#[tokio::test]
async fn smoke_and_heat_in_burning_room_damage_mobile_vitals_and_stairs_resolve_3d_target()
-> Result<(), String> {
    let blueprints = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../blueprints");
    let library = Library::open(&blueprints)?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dss-bim-compiler/tests/fixtures/two_storey_house_v2.toml");
    let source = std::fs::read_to_string(fixture).map_err(|err| err.to_string())?;
    let parsed = Blueprint::parse(&source).map_err(|err| err.to_string())?;
    let compiled = library.compile(&parsed, &BTreeMap::new(), 19)?;
    let building = compiled
        .building
        .ok_or("two-storey house failed to compile")?;
    let bytes = snapshot::encode(&building);

    let mut shard = shard(None)?;
    let origin = Point3D::new(1_300, 1_300, 0);
    let command = raise_building(&bytes, Facet::Trammel, origin, 0).map_err(|e| e.to_string())?;
    let serial = shard
        .apply_command(command)
        .map_err(|err| format!("{err:?}"))?
        .ok_or("raised two-storey house")?;

    let built = read(&shard, serial)?;
    let hall = built.cell("hall").ok_or("hall")?.serial;
    let upper = built.cell("upper_hall").ok_or("upper_hall")?.serial;
    let inside_pos = Point3D::new(origin.x + 2, origin.y + 2, 0);

    // 3D stair pathfinding helper resolves the upper storey cell & elevation (3500 mm -> Z=35).
    let stairs = shard
        .world()
        .structure_stairs_at(Facet::Trammel, inside_pos);
    assert_eq!(stairs.len(), 1);
    assert_eq!(stairs[0].0, upper);
    assert_eq!(stairs[0].1.z, 35);

    // Spawn a player/mobile standing inside the hall and verify hazard damage from smoke + heat.
    let mobile = shard
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "Fire Tester".to_owned(),
            key: None,
            body: 0x0190,
            hue: 0x03EA,
            facet: Facet::Trammel,
            at: inside_pos,
            home: inside_pos,
            range: 0,
            temper: uo_ecsr::Temper::Timid,
            stats: None,
        }))
        .map_err(|err| format!("{err:?}"))?
        .ok_or("spawned mobile")?;
    let hits_before = shard
        .world()
        .vitals_of(mobile)
        .map_err(|err| format!("{err:?}"))?
        .hits;
    assert!(hits_before > 0);

    shard
        .apply_command(GameCommand::Structure(StructureCmd::InjectCellAtmosphere {
            cell: hall,
            smoke_delta: 20_000,
            heat_delta_milli_c: 150_000,
        }))
        .map_err(|err| format!("{err:?}"))?;
    shard.run_structures();

    let hits_after = shard
        .world()
        .vitals_of(mobile)
        .map_err(|err| format!("{err:?}"))?
        .hits;
    assert!(
        hits_after < hits_before,
        "expected smoke+heat hazard to reduce mobile hits ({hits_before} -> {hits_after})"
    );
    Ok(())
}

#[tokio::test]
async fn stairs_and_atmosphere_messages_roundtrip_over_0xbf_4e5b() -> Result<(), String> {
    let blueprints = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../blueprints");
    let library = Library::open(&blueprints)?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dss-bim-compiler/tests/fixtures/two_storey_house_v2.toml");
    let source = std::fs::read_to_string(fixture).map_err(|err| err.to_string())?;
    let parsed = Blueprint::parse(&source).map_err(|err| err.to_string())?;
    let compiled = library.compile(&parsed, &BTreeMap::new(), 23)?;
    let building = compiled
        .building
        .ok_or("two-storey house failed to compile")?;
    let bytes = snapshot::encode(&building);

    let mut shard = shard(None)?;
    let serial = shard
        .apply_command(
            raise_building(&bytes, Facet::Trammel, Point3D::new(1_400, 1_400, 0), 0)
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("{e:?}"))?
        .ok_or("raised two-storey house")?;

    let house = read(&shard, serial)?;
    assert!(
        crate::structures::structure_atmosphere_message(&house).is_none(),
        "quiet rooms emit no CellAtmosphere packet"
    );
    let stairs_msg = crate::structures::structure_stairs_message(&house)
        .ok_or("expected StairsSync for multi-storey house")?;
    let stairs_pkt = uo_protocol::ServerPacket::BimStructures(stairs_msg);
    let wire = uo_protocol::encode_server_packet(&stairs_pkt).map_err(|e| e.to_string())?;
    let decoded =
        uo_protocol::decode_server_packet(&wire, uo_types::ClientVersion::DEFAULT_CLASSIC_UO)
            .map_err(|e| e.to_string())?;
    assert_eq!(decoded, stairs_pkt);

    let hall = house.cell("hall").ok_or("hall")?.serial;
    shard
        .apply_command(GameCommand::Structure(StructureCmd::InjectCellAtmosphere {
            cell: hall,
            smoke_delta: 8_500,
            heat_delta_milli_c: 95_000,
        }))
        .map_err(|e| format!("{e:?}"))?;
    let hot_house = read(&shard, serial)?;
    let atmo_msg = crate::structures::structure_atmosphere_message(&hot_house)
        .ok_or("expected CellAtmosphere after smoke/heat injection")?;
    let atmo_pkt = uo_protocol::ServerPacket::BimStructures(atmo_msg);
    let wire = uo_protocol::encode_server_packet(&atmo_pkt).map_err(|e| e.to_string())?;
    let decoded =
        uo_protocol::decode_server_packet(&wire, uo_types::ClientVersion::DEFAULT_CLASSIC_UO)
            .map_err(|e| e.to_string())?;
    assert_eq!(decoded, atmo_pkt);
    Ok(())
}

#[tokio::test]
async fn bim_aoi_streaming_tracks_enter_hysteresis_and_leave() -> Result<(), String> {
    let mut shard = shard(None)?;
    let house_serial = raise(&mut shard)?;

    let ann = shard
        .apply_command(GameCommand::EnterWorld {
            name: "Ann".to_owned(),
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("ann")?;
    let session = SessionId(77);
    let sess_state = crate::state::SessionState {
        capabilities: uo_types::Capabilities::BIM_STRUCTURES,
        ..Default::default()
    };
    shard.state.sessions.insert(session, sess_state);
    shard.state.session_to_serial.insert(session, ann);
    shard.state.serial_to_session.insert(ann, session);

    // 1. Start far away (100 tiles): structure must not enter known_bim_structures.
    shard
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet: Facet::Trammel,
            to: Point3D::new(AT.x + 100, AT.y, 0),
        })
        .map_err(|e| format!("{e:?}"))?;
    shard.state.sync_bim_sessions().await;
    assert!(
        !shard
            .state
            .sessions
            .get(&session)
            .ok_or("session")?
            .known_bim_structures
            .contains(&house_serial)
    );

    // 2. Move within BIM_AOI_ENTER_TILES (36 tiles): enters known set.
    shard
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet: Facet::Trammel,
            to: Point3D::new(AT.x + 20, AT.y, 0),
        })
        .map_err(|e| format!("{e:?}"))?;
    shard.state.sync_bim_sessions().await;
    assert!(
        shard
            .state
            .sessions
            .get(&session)
            .ok_or("session")?
            .known_bim_structures
            .contains(&house_serial)
    );

    // 3. Step into hysteresis band (40 tiles from east edge -> <= 44): stays streamed.
    let east = read(&shard, house_serial)?.root.footprint.max_x;
    shard
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet: Facet::Trammel,
            to: Point3D::new(east + 40, AT.y, 0),
        })
        .map_err(|e| format!("{e:?}"))?;
    shard.state.sync_bim_sessions().await;
    assert!(
        shard
            .state
            .sessions
            .get(&session)
            .ok_or("session")?
            .known_bim_structures
            .contains(&house_serial),
        "hysteresis band should retain streamed structure"
    );

    // 4. Move beyond BIM_AOI_LEAVE_TILES (> 44 tiles): evicted from known set.
    shard
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet: Facet::Trammel,
            to: Point3D::new(east + 55, AT.y, 0),
        })
        .map_err(|e| format!("{e:?}"))?;
    shard.state.sync_bim_sessions().await;
    assert!(
        !shard
            .state
            .sessions
            .get(&session)
            .ok_or("session")?
            .known_bim_structures
            .contains(&house_serial),
        "leaving hysteresis radius should evict structure"
    );
    Ok(())
}

#[tokio::test]
async fn rafdonia_bim_structures_boot_hook_raises_city_idempotently() -> Result<(), String> {
    let terrain = uo_data::rafdonia::RafdoniaTerrain::new(0, 6_144, 4_096)
        .map_err(|e| format!("rafdonia terrain: {e}"))?;
    let config = ShardConfig {
        rafdonia: Some(std::sync::Arc::new(terrain)),
        rafdonia_bim_structures: true,
        ..ShardConfig::default()
    };
    let mut shard = HeadlessShard::open(config).map_err(|e| e.to_string())?;
    shard.state.raise_configured_structures();
    let count_first = shard.world().structures().len();
    assert!(
        count_first >= 50,
        "expected Rafdonia city buildings raised at boot, got {count_first}"
    );
    assert!(
        shard
            .world()
            .structures()
            .iter()
            .all(|s| s.facet == Facet::Felucca),
        "Rafdonia buildings should be raised on Felucca (facet 0)"
    );

    // Second boot call must be completely idempotent.
    shard.state.raise_configured_structures();
    assert_eq!(shard.world().structures().len(), count_first);
    Ok(())
}

#[tokio::test]
async fn flecs_observer_structure_index_and_part_lookup_track_raise_and_demolish()
-> Result<(), String> {
    let mut shard = shard(None)?;
    let serial = raise(&mut shard)?;
    let house = read(&shard, serial)?;
    let fp = house.root.footprint;

    // Observer automatically indexed the raised building footprint on Trammel.
    assert_eq!(
        shard.world().structure_serials_in_rect(Facet::Trammel, fp),
        vec![serial]
    );
    assert!(
        shard
            .world()
            .structure_serials_in_rect(Facet::Felucca, fp)
            .is_empty()
    );

    // O(1) Flecs PartOfStructure target resolution works for cells, walls, and portals.
    let hall = house.cell("hall").ok_or("hall")?.serial;
    let wall = house.walls.first().ok_or("wall")?.serial;
    let door = house.portal("front_door").ok_or("front_door")?.serial;
    assert_eq!(shard.world().structure_serial_of_part(hall), Some(serial));
    assert_eq!(shard.world().structure_serial_of_part(wall), Some(serial));
    assert_eq!(shard.world().structure_serial_of_part(door), Some(serial));

    // Demolishing removes the building from the spatial index automatically.
    shard
        .apply_command(GameCommand::Structure(StructureCmd::DemolishStructure {
            structure: serial,
        }))
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        shard
            .world()
            .structure_serials_in_rect(Facet::Trammel, fp)
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn atmosphere_hazard_damage_replays_cleanly_from_oplog() -> Result<(), String> {
    let (dir, path) = temp_db("structures-hazard-replay")?;
    let mut shard = shard(Some(path))?;
    let serial = raise(&mut shard)?;
    let house = read(&shard, serial)?;
    let hall = house.cell("hall").ok_or("hall")?.serial;
    let inside = Point3D::new(AT.x + 1, AT.y + 1, 0);

    let victim = shard
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "Smoke Victim".to_owned(),
            key: None,
            body: 0x0190,
            hue: 0,
            facet: Facet::Trammel,
            at: inside,
            home: inside,
            range: 0,
            temper: Temper::Timid,
            stats: None,
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("victim")?;
    let hits_before = shard
        .world()
        .vitals_of(victim)
        .map_err(|e| format!("{e:?}"))?
        .hits;

    shard
        .apply_command(GameCommand::Structure(StructureCmd::InjectCellAtmosphere {
            cell: hall,
            smoke_delta: 20_000,
            heat_delta_milli_c: 150_000,
        }))
        .map_err(|e| format!("{e:?}"))?;
    shard.step_default_tick().await;

    let hits_after = shard
        .world()
        .vitals_of(victim)
        .map_err(|e| format!("{e:?}"))?
        .hits;
    assert!(hits_after < hits_before);

    // Full op-log replay (including ApplyAtmosphereHazard CommandKind 388) matches live world.
    let commands = floor1::replays(&shard.state)?;
    assert!(commands >= 4, "{commands}");
    drop(shard);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[tokio::test]
async fn flecs_supports_relation_cascades_collapse_and_observer_tracks_mobile_cell_occupancy()
-> Result<(), String> {
    let blueprints = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../blueprints");
    let library = Library::open(&blueprints)?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dss-bim-compiler/tests/fixtures/two_storey_house_v2.toml");
    let source = std::fs::read_to_string(fixture).map_err(|err| err.to_string())?;
    let parsed = Blueprint::parse(&source).map_err(|err| err.to_string())?;
    let compiled = library.compile(&parsed, &BTreeMap::new(), 31)?;
    let building = compiled
        .building
        .ok_or("two-storey house failed to compile")?;
    let bytes = snapshot::encode(&building);

    let mut shard = shard(None)?;
    let origin = Point3D::new(1_500, 1_500, 0);
    let serial = shard
        .apply_command(
            raise_building(&bytes, Facet::Trammel, origin, 0).map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("{e:?}"))?
        .ok_or("raised two-storey house")?;

    let house = read(&shard, serial)?;
    let hall = house.cell("hall").ok_or("hall")?.serial;
    let upper_hall = house.cell("upper_hall").ok_or("upper_hall")?.serial;

    // 1. Observer-maintained O(1) mobile room occupancy tracks ground vs upper storey vs outside.
    let ann = shard
        .apply_command(GameCommand::EnterWorld {
            name: "Ann".to_owned(),
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("ann")?;
    shard
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet: Facet::Trammel,
            to: Point3D::new(origin.x + 2, origin.y + 2, 0),
        })
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(shard.world().mobile_cell(ann), Some((serial, hall)));
    assert_eq!(shard.world().mobiles_in_cell(hall), vec![ann]);

    // Move to upper storey (Z=35 = 3500 mm): observer rebinds occupancy to upper_hall.
    shard
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet: Facet::Trammel,
            to: Point3D::new(origin.x + 2, origin.y + 2, 35),
        })
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(shard.world().mobile_cell(ann), Some((serial, upper_hall)));
    assert!(shard.world().mobiles_in_cell(hall).is_empty());
    assert_eq!(shard.world().mobiles_in_cell(upper_hall), vec![ann]);

    // 2. Flecs (lower_wall, Supports, upper_wall) edges exist on load-bearing walls and cascade damage.
    let supporting = house
        .walls
        .iter()
        .find(|w| w.wall.level == 0 && !shard.world().supported_walls(w.serial).is_empty())
        .ok_or("expected load-bearing ground wall with Supports target")?;
    let supported_serials = shard.world().supported_walls(supporting.serial);
    let upper_before = house
        .walls
        .iter()
        .find(|w| w.serial == supported_serials[0])
        .ok_or("supported upper wall")?
        .wall
        .hp;

    shard
        .apply_command(GameCommand::Structure(StructureCmd::StrikeWall {
            wall: supporting.serial,
            damage: supporting.wall.max_hp,
        }))
        .map_err(|e| format!("{e:?}"))?;
    let after = read(&shard, serial)?;
    let upper_after = after
        .walls
        .iter()
        .find(|w| w.serial == supported_serials[0])
        .ok_or("supported upper wall after")?
        .wall
        .hp;
    assert!(
        upper_after < upper_before,
        "breaching supporting ground wall must cascade damage to upper wall ({upper_before} -> {upper_after})"
    );
    Ok(())
}

#[tokio::test]
async fn double_click_toggles_bim_portal_and_stairs_transition_storeys() -> Result<(), String> {
    let blueprints = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../blueprints");
    let library = Library::open(&blueprints)?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dss-bim-compiler/tests/fixtures/two_storey_house_v2.toml");
    let source = std::fs::read_to_string(fixture).map_err(|err| err.to_string())?;
    let parsed = Blueprint::parse(&source).map_err(|err| err.to_string())?;
    let compiled = library.compile(&parsed, &BTreeMap::new(), 41)?;
    let building = compiled
        .building
        .ok_or("two-storey house failed to compile")?;
    let bytes = snapshot::encode(&building);

    let mut shard = shard(None)?;
    let origin = Point3D::new(1_600, 1_600, 0);
    let serial = shard
        .apply_command(
            raise_building(&bytes, Facet::Trammel, origin, 0).map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("{e:?}"))?
        .ok_or("raised two-storey house")?;

    let house = read(&shard, serial)?;
    let hall = house.cell("hall").ok_or("hall")?.serial;
    let upper_hall = house.cell("upper_hall").ok_or("upper_hall")?.serial;
    let front_door = house.portal("front_door").ok_or("front_door")?.serial;

    let ann = shard
        .apply_command(GameCommand::EnterWorld {
            name: "Ann".to_owned(),
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("ann")?;
    let session = SessionId(88);
    shard
        .state
        .sessions
        .insert(session, crate::state::SessionState::default());
    shard.state.session_to_serial.insert(session, ann);
    shard.state.serial_to_session.insert(ann, session);
    shard
        .apply_command(GameCommand::Teleport {
            mobile: ann,
            facet: Facet::Trammel,
            to: Point3D::new(origin.x + 2, origin.y + 2, 0),
        })
        .map_err(|e| format!("{e:?}"))?;

    // 1. Double-clicking the BIM front_door serial toggles its state directly.
    let before_state = read(&shard, serial)?
        .portal("front_door")
        .ok_or("front_door")?
        .portal
        .state;
    shard
        .state
        .handle_double_click(session, front_door, false)
        .await;
    let after_state = read(&shard, serial)?
        .portal("front_door")
        .ok_or("front_door")?
        .portal
        .state;
    assert_ne!(
        before_state, after_state,
        "double click must toggle BIM door"
    );

    // 2. Climbing & descending the stairwell transitions Z and observer mobile_cell occupancy.
    assert_eq!(shard.world().mobile_cell(ann), Some((serial, hall)));
    assert!(shard.state.use_stair_ahead(session).await);
    assert_eq!(shard.world().mobile_cell(ann), Some((serial, upper_hall)));
    assert_eq!(
        shard
            .world()
            .mobile_snapshot(ann)
            .map_err(|e| e.to_string())?
            .pos
            .z,
        35
    );
    assert!(shard.state.use_stair_ahead(session).await);
    assert_eq!(shard.world().mobile_cell(ann), Some((serial, hall)));
    assert_eq!(
        shard
            .world()
            .mobile_snapshot(ann)
            .map_err(|e| e.to_string())?
            .pos
            .z,
        0
    );
    Ok(())
}

/// What a `0x02` move request did: move a tile, turn in place, or bounce off a wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WalkStep {
    Moved,
    Turned,
    Blocked,
}

/// A client on the wire that keeps its own sequence, facing and predicted tile while walking.
struct Walker {
    reader: GameReader,
    seq: u8,
    facing: Direction,
    pos: Point3D,
}

impl Walker {
    fn new(reader: GameReader, pos: Point3D) -> Self {
        Self {
            reader,
            seq: 0,
            facing: Direction::North,
            pos,
        }
    }

    async fn request(&mut self, direction: Direction) -> Result<WalkStep, String> {
        let bytes = encode_client_packet(&ClientPacket::MoveRequest {
            direction,
            running: false,
            sequence: self.seq,
            fastwalk_key: 0,
        })
        .map_err(|err| err.to_string())?;
        self.reader
            .stream
            .write_all(&bytes)
            .await
            .map_err(|err| err.to_string())?;
        loop {
            match self.reader.read_packet().await? {
                ServerPacket::MoveAck { sequence, .. } if sequence == self.seq => {
                    let step = if self.facing == direction {
                        let (width, height) = Facet::Felucca.dimensions();
                        self.pos = self.pos.stepped(direction, width, height);
                        WalkStep::Moved
                    } else {
                        WalkStep::Turned
                    };
                    self.facing = direction;
                    self.seq = MoveSequence::new(self.seq).next().raw();
                    return Ok(step);
                }
                ServerPacket::MoveReject { sequence, .. } if sequence == self.seq => {
                    self.seq = 0;
                    return Ok(WalkStep::Blocked);
                }
                _ => {}
            }
        }
    }

    async fn face(&mut self, direction: Direction) -> Result<(), String> {
        if self.facing == direction {
            return Ok(());
        }
        match self.request(direction).await? {
            WalkStep::Turned => Ok(()),
            other => Err(format!("expected a turn to {direction:?}, got {other:?}")),
        }
    }

    async fn step(&mut self, direction: Direction) -> Result<bool, String> {
        self.face(direction).await?;
        match self.request(direction).await? {
            WalkStep::Moved => Ok(true),
            WalkStep::Blocked => Ok(false),
            WalkStep::Turned => Err(format!("turned twice towards {direction:?}")),
        }
    }

    async fn must_step(&mut self, direction: Direction) -> Result<(), String> {
        if self.step(direction).await? {
            Ok(())
        } else {
            Err(format!("blocked at {:?} going {direction:?}", self.pos))
        }
    }

    /// Sends the client's own `0x12` command and waits for its door or stair sound.
    async fn command_ahead(&mut self) -> Result<(), String> {
        let open = ClientPacket::TextCommand {
            kind: uo_protocol::TEXT_COMMAND_OPEN_DOOR,
            text: String::new(),
        };
        send(&mut self.reader, &open).await?;
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let ServerPacket::PlaySound { .. } = self.reader.read_packet().await? {
                    return Ok::<(), String>(());
                }
            }
        })
        .await
        .map_err(|_| format!("no sound for the command at {:?}", self.pos))??;
        Ok(())
    }
}

/// Cycle 17: a real server boots with the configured cottage and two-storey tavern, and a
/// client walks into the cottage, up to the tavern's upper room, and back down to the ground.
#[tokio::test]
async fn a_player_enters_a_cottage_and_a_two_storey_tavern_from_the_server_config()
-> Result<(), String> {
    let blueprints = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../blueprints");
    let cottage = crate::compile_blueprint(&blueprints.join("buildings/stone_cottage_v1.toml"), 0)?;
    let tavern = crate::compile_blueprint(&blueprints.join("buildings/inn_tavern_v2.toml"), 0)?;
    let cottage_at = Point3D::new(1_000, 1_000, 0);
    let tavern_at = Point3D::new(1_012, 1_000, 0);
    let spawn = Point3D::new(cottage_at.x + 1, cottage_at.y - 1, 0);
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.spawn = (Facet::Felucca, spawn);
    cfg.structures = vec![
        StructurePlacement::from_bytes(cottage, Facet::Felucca, cottage_at, 0),
        StructurePlacement::from_bytes(tavern, Facet::Felucca, tavern_at, 0),
    ];
    let shard = spawn_shard(cfg).await.map_err(|err| err.to_string())?;
    let (reader, entry) = login_entry(
        shard.local_addr,
        "Ann",
        "pw",
        ClientVersion::DEFAULT_CLASSIC_UO,
    )
    .await?;
    assert_eq!(entry.pos, spawn);
    let mut ann = Walker::new(reader, entry.pos);

    // Cottage: open the closed front door, enter the hall, and step into the bedroom.
    ann.face(Direction::South).await?;
    ann.command_ahead().await?;
    ann.must_step(Direction::South).await?;
    for _ in 0..3 {
        ann.must_step(Direction::East).await?;
    }
    ann.must_step(Direction::South).await?;
    ann.must_step(Direction::East).await?;
    assert_eq!(ann.pos, Point3D::new(1_005, 1_001, 0));

    // Back out through the open door to the street and on to the tavern's front door.
    ann.must_step(Direction::West).await?;
    for _ in 0..3 {
        ann.must_step(Direction::West).await?;
    }
    ann.must_step(Direction::North).await?;
    ann.must_step(Direction::North).await?;
    assert_eq!(ann.pos, spawn);
    for _ in 0..12 {
        ann.must_step(Direction::East).await?;
    }
    assert_eq!(ann.pos, Point3D::new(1_013, 999, 0));

    // Tavern ground floor: open the front door and step into the taproom.
    ann.face(Direction::South).await?;
    ann.command_ahead().await?;
    ann.must_step(Direction::South).await?;
    assert_eq!(ann.pos, Point3D::new(1_013, 1_000, 0));

    // Climb the stairwell to the landing, walk to the upstairs closed door and open it.
    ann.command_ahead().await?;
    ann.pos = Point3D::new(tavern_at.x + 4, tavern_at.y + 2, 35);
    ann.must_step(Direction::North).await?;
    for _ in 0..3 {
        ann.must_step(Direction::East).await?;
    }
    assert_eq!(ann.pos, Point3D::new(1_019, 1_001, 35));
    assert!(!ann.step(Direction::East).await?, "guest_room_door is shut");
    ann.command_ahead().await?;
    ann.must_step(Direction::East).await?;
    assert_eq!(ann.pos, Point3D::new(1_020, 1_001, 35));

    // Back to the landing, close the upstairs door, descend, and pass the ground-floor kitchen
    // door on the same line: open there, whereas the shut guest door above would bar it.
    ann.must_step(Direction::West).await?;
    ann.face(Direction::East).await?;
    ann.command_ahead().await?;
    ann.face(Direction::North).await?;
    ann.command_ahead().await?;
    ann.pos = Point3D::new(tavern_at.x + 4, tavern_at.y + 2, 0);
    ann.must_step(Direction::North).await?;
    for _ in 0..3 {
        ann.must_step(Direction::East).await?;
    }
    assert_eq!(ann.pos, Point3D::new(1_019, 1_001, 0));
    ann.must_step(Direction::East).await?;
    assert_eq!(ann.pos, Point3D::new(1_020, 1_001, 0));

    shard.shutdown_and_wait().await;
    Ok(())
}

/// Converged Cycle 17 (RFC-0067 §3, §4, §7): a shard boots with `data/places/` `stone_cottage` and
/// `inn_tavern`, raises both idempotently, and a client walks into the cottage and traverses the
/// two-storey tavern.
#[tokio::test]
async fn a_player_enters_places_cottage_and_two_storey_tavern() -> Result<(), String> {
    let cottage = crate::compile_place("stone_cottage")?;
    let tavern = crate::compile_place("inn_tavern")?;
    let cottage_at = Point3D::new(1_000, 1_000, 0);
    let tavern_at = Point3D::new(1_020, 1_000, 0);
    // Right outside stone_cottage's front door at local (3, 8) south edge.
    let spawn = Point3D::new(cottage_at.x + 3, cottage_at.y + 9, 0);
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.spawn = (Facet::Felucca, spawn);
    cfg.structures = vec![
        StructurePlacement::from_plan(cottage.clone(), Facet::Felucca, cottage_at, 0),
        StructurePlacement::from_plan(tavern.clone(), Facet::Felucca, tavern_at, 0),
    ];

    // Idempotency check on HeadlessShard: calling boot twice does not duplicate structures.
    let mut headless = HeadlessShard::open(ShardConfig {
        structures: cfg.structures.clone(),
        ..ShardConfig::default()
    })
    .map_err(|err| err.to_string())?;
    headless.step_default_tick().await;
    assert_eq!(headless.world().structures().len(), 2);
    headless.step_default_tick().await;
    assert_eq!(headless.world().structures().len(), 2);

    let shard = spawn_shard(cfg).await.map_err(|err| err.to_string())?;
    let (reader, entry) = login_entry(
        shard.local_addr,
        "Bia",
        "pw",
        ClientVersion::DEFAULT_CLASSIC_UO,
    )
    .await?;
    assert_eq!(entry.pos, spawn);
    let mut bia = Walker::new(reader, entry.pos);

    // Cottage: front door is shut, open it, enter the hall, reach and open the bedroom door.
    bia.face(Direction::North).await?;
    assert!(
        !bia.step(Direction::North).await?,
        "cottage front door is shut"
    );
    bia.command_ahead().await?;
    bia.must_step(Direction::North).await?;
    assert_eq!(bia.pos, Point3D::new(1_003, 1_008, 0));
    for _ in 0..5 {
        bia.must_step(Direction::North).await?;
    }
    for _ in 0..3 {
        bia.must_step(Direction::East).await?;
    }
    assert_eq!(bia.pos, Point3D::new(1_006, 1_003, 0));
    assert!(
        !bia.step(Direction::East).await?,
        "cottage bedroom door is shut"
    );
    bia.command_ahead().await?;
    bia.must_step(Direction::East).await?;
    assert_eq!(bia.pos, Point3D::new(1_007, 1_003, 0));

    // Exit the cottage and walk over to the tavern's front door at local (3, 9) south edge.
    bia.must_step(Direction::West).await?;
    for _ in 0..3 {
        bia.must_step(Direction::West).await?;
    }
    for _ in 0..6 {
        bia.must_step(Direction::South).await?;
    }
    assert_eq!(bia.pos, spawn);
    bia.must_step(Direction::South).await?;
    for _ in 0..20 {
        bia.must_step(Direction::East).await?;
    }
    assert_eq!(bia.pos, Point3D::new(1_023, 1_010, 0));

    // Tavern ground floor: open front door and enter the hall.
    bia.face(Direction::North).await?;
    assert!(
        !bia.step(Direction::North).await?,
        "tavern front door is shut"
    );
    bia.command_ahead().await?;
    bia.must_step(Direction::North).await?;
    assert_eq!(bia.pos, Point3D::new(1_023, 1_009, 0));

    // Climb the stairwell to storey 1's hall landing (center of s1_r1 = local (8, 8) at Z = 20),
    // walk to the closed upstairs bedroom door at local (3, 5) south edge, open and enter it.
    bia.command_ahead().await?;
    bia.pos = Point3D::new(tavern_at.x + 8, tavern_at.y + 8, 20);
    for _ in 0..5 {
        bia.must_step(Direction::West).await?;
    }
    for _ in 0..2 {
        bia.must_step(Direction::North).await?;
    }
    assert_eq!(bia.pos, Point3D::new(1_023, 1_006, 20));
    assert!(
        !bia.step(Direction::North).await?,
        "tavern bedroom door is shut"
    );
    bia.command_ahead().await?;
    bia.must_step(Direction::North).await?;
    assert_eq!(bia.pos, Point3D::new(1_023, 1_005, 20));

    // Step back into the hall and descend to the ground floor (center of s0_r1 = local (6, 5)).
    bia.must_step(Direction::South).await?;
    bia.face(Direction::South).await?;
    bia.command_ahead().await?;
    bia.pos = Point3D::new(tavern_at.x + 6, tavern_at.y + 5, 0);
    bia.must_step(Direction::North).await?;

    shard.shutdown_and_wait().await;
    Ok(())
}
