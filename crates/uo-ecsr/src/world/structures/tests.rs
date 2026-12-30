//! Tests for buildings of rooms, walls, portals, atmosphere and multi-storey stairs.

use super::*;
use crate::command::{CombatCmd, GameCommand};
use crate::components::{
    AMBIENT_HEAT_MILLI_C, AMBIENT_TEMPERATURE_C, MaterialState, PlannedCell, PlannedWall,
    StimulusKind,
};

const LAND: Facet = Facet::Trammel;
const LEAF: Permeability = Permeability {
    sight: 0,
    sound: 200,
    gas: 50,
    heat: 300,
};

fn room(name: &str, key: u64, min_q: [i32; 2], max_q: [i32; 2]) -> PlannedCell {
    let area = (max_q[0] - min_q[0]) * (max_q[1] - min_q[1]);
    PlannedCell {
        key,
        name: name.to_owned(),
        cell: SpaceCell {
            min_q,
            max_q,
            clear_height_mm: 2_500,
            volume_dm3: u32::try_from(area).expect("an area") * 156,
            playable: true,
            ..SpaceCell::default()
        },
    }
}

fn wall(key: u64, p0_q: [i32; 2], p1_q: [i32; 2], cells: &[u16]) -> PlannedWall {
    PlannedWall {
        key,
        wall: BoundarySegment {
            p0_q,
            p1_q,
            thickness_mm: 200,
            height_mm: 2_500,
            hp: 100,
            max_hp: 100,
            through: Permeability {
                sound: 20,
                ..Permeability::default()
            },
            ..BoundarySegment::default()
        },
        cells: cells.to_vec(),
    }
}

fn door(name: &str, key: u64, wall: u16, offset_q: u16) -> PlannedPortal {
    PlannedPortal {
        key,
        name: name.to_owned(),
        wall,
        portal: WallPortal {
            offset_q,
            width_q: 4,
            head_mm: 2_100,
            state: WallPortalState::Closed,
            leaf: LEAF,
            ..WallPortal::default()
        },
    }
}

/// A hall to the west, a bedroom to the east, a door between them and one to outside.
fn house() -> StructurePlan {
    StructurePlan {
        blueprint: "house".to_owned(),
        blueprint_hash: [7; 32],
        cells: vec![
            room("hall", 1, [0, 0], [20, 16]),
            room("bedroom", 2, [20, 0], [32, 16]),
        ],
        walls: vec![
            wall(3, [0, 0], [20, 0], &[0]),
            wall(4, [20, 0], [20, 16], &[0, 1]),
            wall(5, [32, 0], [32, 16], &[1]),
        ],
        portals: vec![door("front", 6, 0, 2), door("inner", 7, 1, 2)],
        walls_on_map: false,
        stairs: Vec::new(),
    }
}

fn raised(rotation: u8) -> (EcsrWorld, Serial) {
    let mut world = EcsrWorld::new();
    let at = Point3D::new(100, 100, 0);
    let house = world.raise_structure(LAND, at, rotation, &house());
    (world, house.expect("a house"))
}

fn read(world: &EcsrWorld, house: Serial) -> Structure {
    world.structure(house).expect("a house")
}

fn cell(it: &Structure, name: &str) -> Serial {
    it.cell(name).expect("a cell").serial
}

#[test]
fn a_house_goes_up_whole_and_comes_back_whole() {
    let (world, serial) = raised(0);
    let house = read(&world, serial);
    assert_eq!((house.cells.len(), house.walls.len()), (2, 3));
    assert_eq!(house.root.footprint, TileRect::new(100, 100, 107, 103));
    assert_eq!(house.cell("hall").expect("hall").cell.min_q, [400, 400]);
    let (hall, bedroom) = (cell(&house, "hall"), cell(&house, "bedroom"));
    assert_eq!(house.portal("front").expect("front").cells, [hall]);
    assert_eq!(house.portal("inner").expect("inner").cells, [hall, bedroom]);
    assert_eq!(house.walls[1].cells, [hall, bedroom]);
    assert_eq!(
        house.portal("inner").expect("inner").wall,
        house.walls[1].serial
    );
    let restored = EcsrWorld::from_snapshot(&world.snapshot()).expect("restored");
    assert_eq!(restored.structures(), vec![house]);
}

/// Whichever way it is turned, the same door joins the same rooms at the same spot of the
/// same wall.
#[test]
fn a_house_turned_about_its_corner_is_the_same_house() {
    let footprints = [
        TileRect::new(100, 100, 107, 103),
        TileRect::new(96, 100, 99, 107),
        TileRect::new(92, 96, 99, 99),
        TileRect::new(100, 92, 103, 99),
    ];
    // Where the inner door begins and ends, turned by hand from (20, 2) and (20, 6).
    let doors = [
        [[420, 402], [420, 406]],
        [[394, 420], [398, 420]],
        [[380, 394], [380, 398]],
        [[402, 380], [406, 380]],
    ];
    for (rotation, (footprint, ends)) in (0..).zip(footprints.into_iter().zip(doors)) {
        let (world, serial) = raised(rotation);
        let house = read(&world, serial);
        assert_eq!(house.root.footprint, footprint, "{rotation}");
        let inner = house.portal("inner").expect("inner");
        let wall = house.walls.iter().find(|it| it.serial == inner.wall);
        let wall = wall.expect("its wall").wall;
        let along = |far: u16| {
            let far = i32::from(far);
            let [x, y] = wall.p0_q;
            let level = wall.p1_q[1] == y;
            if level { [x + far, y] } else { [x, y + far] }
        };
        let from = inner.portal.offset_q;
        let found = [along(from), along(from + inner.portal.width_q)];
        assert_eq!(found, ends, "{rotation}");
    }
}

#[test]
fn a_plan_that_does_not_hold_together_changes_nothing() {
    let at = Point3D::new(100, 100, 0);
    let broken: [fn(&mut StructurePlan); 9] = [
        |it| it.cells.clear(),
        |it| it.cells[0].cell.max_q = it.cells[0].cell.min_q,
        |it| it.walls[0].wall.p1_q = [20, 1],
        |it| it.walls[0].cells = vec![9],
        |it| it.walls[0].wall.through.gas = 1_001,
        |it| it.portals[0].wall = 9,
        |it| it.portals[0].portal.offset_q = 17,
        |it| it.portals[0].portal.kind = WallPortalKind::Archway,
        |it| it.portals[1].key = it.portals[0].key,
    ];
    let mut world = EcsrWorld::new();
    for (nth, spoil) in broken.into_iter().enumerate() {
        let mut plan = house();
        spoil(&mut plan);
        let refused = world.raise_structure(LAND, at, 0, &plan);
        assert!(matches!(refused, Err(EcsrError::Structure(_))), "{nth}");
    }
    assert!(world.raise_structure(LAND, at, 4, &house()).is_err());
    let corner = Point3D::new(0, 0, 0);
    assert!(world.raise_structure(LAND, corner, 1, &house()).is_err());
    assert!(world.structures().is_empty());
    world
        .raise_structure(LAND, at, 0, &house())
        .expect("a house");
    let beside = Point3D::new(107, 103, 0);
    assert!(world.raise_structure(LAND, beside, 0, &house()).is_err());
    let clear = Point3D::new(108, 100, 0);
    world
        .raise_structure(LAND, clear, 0, &house())
        .expect("next door");
    assert!(world.raise_structure(Facet::Malas, at, 0, &house()).is_ok());
}

#[test]
fn a_door_changes_what_it_lets_through_and_nothing_else() {
    let (mut world, serial) = raised(0);
    let before = read(&world, serial);
    let (hall, bedroom) = (cell(&before, "hall"), cell(&before, "bedroom"));
    let door = before.portal("inner").expect("inner").serial;
    let heard = |world: &EcsrWorld| read(world, serial).sound_between(Some(hall), Some(bedroom));
    assert_eq!(heard(&world), 200);
    for (state, left) in [
        (WallPortalState::Open, 1_000),
        (WallPortalState::Locked, 200),
        (WallPortalState::Barricaded, 100),
    ] {
        world.set_wall_portal(door, state).expect("it moves");
        assert_eq!(heard(&world), left, "{state:?}");
        assert!(world.set_wall_portal(door, state).is_err(), "again");
    }
    let destroyed = WallPortalState::Destroyed;
    assert!(world.set_wall_portal(door, destroyed).is_err());
    assert!(!world.air_is_unsettled());
    let outside = read(&world, serial).sound_between(None, Some(hall));
    assert_eq!(outside, 200, "through the front door");
}

#[test]
fn a_wall_broken_through_between_rooms_leaves_both_indoors() {
    let (mut world, serial) = raised(0);
    let before = read(&world, serial);
    let inner = before.walls[1].serial;
    assert_eq!(world.strike_wall(inner, 60).expect("a blow"), None);
    assert!(world.strike_wall(inner, 0).is_err());
    let breach = world.strike_wall(inner, 60).expect("a blow");
    let breach = breach.expect("a breach");
    assert!(world.strike_wall(inner, 1).is_err(), "once");

    let after = read(&world, serial);
    let hole = after.portal("breach").expect("a breach");
    assert_eq!(hole.serial, breach);
    assert_eq!((hole.portal.offset_q, hole.portal.width_q), (8, 6));
    assert!(hole.portal.passable());
    assert_eq!(hole.cells, after.walls[1].cells);
    assert!(after.cells.iter().all(|it| it.dirty));
    assert!(
        world
            .set_wall_portal(breach, WallPortalState::Closed)
            .is_err()
    );

    assert!(world.air_is_unsettled());
    world.settle_air().expect("the air settles");
    assert!(!world.air_is_unsettled());
    assert!(world.settle_air().is_err(), "nothing left to settle");
    let after = read(&world, serial);
    let indoor = |it: &StructureCell| it.cell.enclosure == Enclosure::Indoor && !it.dirty;
    assert!(after.cells.iter().all(indoor));

    // The weather comes in through the outer wall, and through that hole to the hall.
    world
        .strike_wall(after.walls[2].serial, 100)
        .expect("a blow");
    world.settle_air().expect("the air settles");
    let after = read(&world, serial);
    let open = |it: &StructureCell| it.cell.enclosure == Enclosure::SemiOpen;
    assert!(after.cells.iter().all(open));
}

#[test]
fn where_nobody_fits_beside_the_door_it_falls_with_the_wall() {
    let mut plan = house();
    plan.portals[1].portal.offset_q = 3;
    plan.portals[1].portal.width_q = 10;
    let mut world = EcsrWorld::new();
    let at = Point3D::new(100, 100, 0);
    let serial = world.raise_structure(LAND, at, 0, &plan).expect("a house");
    let wall = read(&world, serial).walls[1].serial;
    assert_eq!(world.strike_wall(wall, 100).expect("a blow"), None);
    let after = read(&world, serial);
    let door = after.portal("inner").expect("inner");
    assert_eq!(door.portal.state, WallPortalState::Destroyed);
    assert!(door.portal.passable());
    let open = WallPortalState::Open;
    assert!(world.set_wall_portal(door.serial, open).is_err());
}

#[test]
fn smoke_evens_out_between_rooms_and_none_is_lost() {
    let (mut world, serial) = raised(0);
    let house = read(&world, serial);
    let (hall, bedroom) = (cell(&house, "hall"), cell(&house, "bedroom"));
    let door = house.portal("inner").expect("inner").serial;
    let front = house.portal("front").expect("front").serial;
    // Only the inner door lets any through: the front one is walled up for this test.
    let sealed = |world: &EcsrWorld| {
        let mut house = read(world, serial);
        house.portals.retain(|it| it.serial != front);
        house
    };
    world
        .set_wall_portal(door, WallPortalState::Open)
        .expect("open");
    let mut smoke = BTreeMap::from([(hall, 1_000_000)]);
    let mut before = 0;
    for _ in 0..200 {
        sealed(&world).spread_gas(&mut smoke);
        assert_eq!(smoke.values().sum::<u64>(), 1_000_000);
        assert!(smoke[&bedroom] >= before, "it never goes back");
        before = smoke[&bedroom];
    }
    // The bedroom is 12 of the 32 quanta: that much of it, but for what rounding holds back.
    assert!((374_900..=375_000).contains(&before), "{before}");

    let mut smoke = BTreeMap::from([(hall, 1_000_000)]);
    world
        .set_wall_portal(front, WallPortalState::Open)
        .expect("open");
    for _ in 0..200 {
        read(&world, serial).spread_gas(&mut smoke);
    }
    assert!(smoke.values().sum::<u64>() < 100_000, "{smoke:?}");
}

#[test]
fn repairing_a_breached_wall_seals_the_hole_and_restores_indoor_enclosure() {
    let mut plan = house();
    // Give hall and bedroom a full walled perimeter so settle_air can re-seal them.
    plan.walls = vec![
        wall(3, [0, 0], [20, 0], &[0]),
        wall(4, [0, 16], [20, 16], &[0]),
        wall(5, [0, 0], [0, 16], &[0]),
        wall(6, [20, 0], [20, 16], &[0, 1]),
        wall(7, [20, 0], [32, 0], &[1]),
        wall(8, [20, 16], [32, 16], &[1]),
        wall(9, [32, 0], [32, 16], &[1]),
    ];
    plan.portals = vec![door("front", 10, 0, 2), door("inner", 11, 3, 2)];

    let mut world = EcsrWorld::new();
    let at = Point3D::new(100, 100, 0);
    let serial = world.raise_structure(LAND, at, 0, &plan).expect("a house");
    let before = read(&world, serial);
    let outer = before.walls[6].serial;

    // Break the bedroom's outer wall: bedroom opens to the weather while hall stays indoor.
    let breach = world
        .strike_wall(outer, 100)
        .expect("strike")
        .expect("a breach");
    world.settle_air().expect("settle open");
    let mid = read(&world, serial);
    assert_eq!(
        mid.cell("bedroom").expect("bedroom").cell.enclosure,
        Enclosure::SemiOpen
    );
    assert_eq!(
        mid.cell("hall").expect("hall").cell.enclosure,
        Enclosure::Indoor
    );

    // Partial repair keeps the breach until full hp is restored.
    assert!(world.repair_wall(outer, 0).is_err());
    world.repair_wall(outer, 40).expect("partial");
    assert!(!world.air_is_unsettled());
    assert!(
        read(&world, serial)
            .portals
            .iter()
            .any(|p| p.serial == breach)
    );

    // Full repair despawns the breach and marks adjacent cells dirty.
    world.repair_wall(outer, 60).expect("full");
    assert!(world.repair_wall(outer, 1).is_err(), "already whole");
    assert!(world.air_is_unsettled());
    assert!(
        !read(&world, serial)
            .portals
            .iter()
            .any(|p| p.serial == breach)
    );

    world.settle_air().expect("settle sealed");
    assert!(
        read(&world, serial)
            .cells
            .iter()
            .all(|it| it.cell.enclosure == Enclosure::Indoor && !it.dirty)
    );
}

#[test]
fn demolishing_a_building_frees_its_footprint_for_another() {
    let (mut world, serial) = raised(0);
    let at = Point3D::new(100, 100, 0);
    assert!(world.raise_structure(LAND, at, 0, &house()).is_err());
    world.demolish_structure(serial).expect("demolish");
    assert!(world.structure(serial).is_none());
    assert!(world.structures().is_empty());
    assert!(world.demolish_structure(serial).is_err());
    let rebuilt = world
        .raise_structure(LAND, at, 0, &house())
        .expect("rebuilt");
    assert!(world.structure(rebuilt).is_some());
}

#[test]
fn semi_open_porch_vents_smoke_to_outside_by_itself() {
    let mut porch = room("porch", 1, [0, 0], [16, 12]);
    porch.cell.enclosure = Enclosure::SemiOpen;
    // Only one back wall; three sides open to outside.
    let plan = StructurePlan {
        blueprint: "porch".to_owned(),
        blueprint_hash: [9; 32],
        cells: vec![porch],
        walls: vec![wall(2, [0, 0], [16, 0], &[0])],
        portals: vec![],
        walls_on_map: false,
        stairs: Vec::new(),
    };
    let mut world = EcsrWorld::new();
    let serial = world
        .raise_structure(LAND, Point3D::new(50, 50, 0), 0, &plan)
        .expect("porch");
    let built = read(&world, serial);
    let porch_id = cell(&built, "porch");
    let mut smoke = BTreeMap::from([(porch_id, 1_000_000)]);
    for _ in 0..20 {
        built.spread_gas(&mut smoke);
    }
    assert!(smoke[&porch_id] < 10_000, "porch should vent: {smoke:?}");
}

#[test]
fn walls_block_steps_until_a_door_opens_or_the_wall_breaks() {
    // Align front and inner doors to whole tiles (offset=4, width=4 -> quanta 4..8) and add an
    // open window at offset=12..16 along the front wall.
    let mut plan = house();
    plan.portals[0].portal.offset_q = 4;
    plan.portals[1].portal.offset_q = 4;
    plan.portals.push(PlannedPortal {
        key: 30,
        name: "window".to_owned(),
        wall: 0,
        portal: WallPortal {
            offset_q: 12,
            width_q: 4,
            sill_mm: 1_000,
            head_mm: 2_000,
            kind: WallPortalKind::Window,
            state: WallPortalState::Open,
            leaf: Permeability {
                sight: 0,
                sound: 150,
                gas: 50,
                heat: 100,
            },
        },
    });
    let mut world = EcsrWorld::new();
    let at = Point3D::new(100, 100, 0);
    let serial = world.raise_structure(LAND, at, 0, &plan).expect("house");
    let built = read(&world, serial);
    let front = built.portal("front").expect("front").serial;
    let inner = built.portal("inner").expect("inner").serial;
    let partition = built.walls[1].serial;

    // Solid wall at tile x=100 (centre 402): blocked.
    let ann = world
        .spawn_mobile("Ann", Some("Human"), LAND, Point3D::new(100, 99, 0), None)
        .expect("ann");
    assert!(matches!(
        world.step_target(ann, Direction::South),
        Err(EcsrError::Barred(who)) if who == ann
    ));

    // Closed front door at tile x=101 (centre 406 in [404, 408]): blocks living, lets ghost pass.
    world
        .set_mobile_position(ann, LAND, Point3D::new(101, 99, 0))
        .expect("move");
    assert!(matches!(
        world.step_target(ann, Direction::South),
        Err(EcsrError::Barred(who)) if who == ann
    ));
    assert!(world.structure_blocks_step(
        LAND,
        Point3D::new(101, 99, 0),
        Point3D::new(101, 100, 0),
        false
    ));
    assert!(!world.structure_blocks_step(
        LAND,
        Point3D::new(101, 99, 0),
        Point3D::new(101, 100, 0),
        true
    ));

    // Barricaded door blocks even ghosts.
    world
        .set_wall_portal(front, WallPortalState::Barricaded)
        .expect("barricade");
    assert!(world.structure_blocks_step(
        LAND,
        Point3D::new(101, 99, 0),
        Point3D::new(101, 100, 0),
        true
    ));

    // Opening front door lets Ann step into the hall.
    world
        .set_wall_portal(front, WallPortalState::Open)
        .expect("open");
    assert_eq!(
        world.step_target(ann, Direction::South).expect("step in"),
        Point3D::new(101, 100, 0)
    );
    assert_eq!(
        world
            .structure_cell_at(LAND, Point3D::new(101, 100, 0))
            .expect("in hall")
            .1
            .name,
        "hall"
    );

    // Open window at tile x=103 (centre 414 in [412, 416]) still blocks movement.
    world
        .set_mobile_position(ann, LAND, Point3D::new(103, 99, 0))
        .expect("window");
    assert!(matches!(
        world.step_target(ann, Direction::South),
        Err(EcsrError::Barred(_))
    ));

    // Inner door at x=420, y in [404, 408] (tile y=101, centre 406) starts closed -> blocks.
    world
        .set_mobile_position(ann, LAND, Point3D::new(104, 101, 0))
        .expect("by inner");
    assert!(world.step_target(ann, Direction::East).is_err());
    world
        .set_wall_portal(inner, WallPortalState::Open)
        .expect("open inner");
    assert_eq!(
        world
            .step_target(ann, Direction::East)
            .expect("into bedroom"),
        Point3D::new(105, 101, 0)
    );

    // Breaching the partition opens a passable hole in the widest free stretch (y in [408, 416]).
    world
        .set_wall_portal(inner, WallPortalState::Closed)
        .expect("shut inner");
    let breach = world
        .strike_wall(partition, 100)
        .expect("strike")
        .expect("breach");
    let built = read(&world, serial);
    let hole = built
        .portals
        .iter()
        .find(|p| p.serial == breach)
        .expect("hole");
    // Widest free stretch is [8, 16] (len 8), breach width 6 centred at offset 9..15 => qy 409..415.
    // Tile y=103 has centre qy=414, strictly inside (409, 415).
    assert_eq!((hole.portal.offset_q, hole.portal.width_q), (9, 6));
    world
        .set_mobile_position(ann, LAND, Point3D::new(104, 103, 0))
        .expect("by breach");
    assert_eq!(
        world
            .step_target(ann, Direction::East)
            .expect("through breach"),
        Point3D::new(105, 103, 0)
    );
}

#[test]
fn walls_and_closed_doors_block_sight_while_open_portals_and_windows_let_it_through() {
    let mut plan = house();
    plan.portals[0].portal.offset_q = 4;
    plan.portals[1].portal.offset_q = 4;
    plan.portals.push(PlannedPortal {
        key: 30,
        name: "window".to_owned(),
        wall: 0,
        portal: WallPortal {
            offset_q: 12,
            width_q: 4,
            sill_mm: 1_000,
            head_mm: 2_000,
            kind: WallPortalKind::Window,
            state: WallPortalState::Open,
            leaf: Permeability {
                sight: 0,
                sound: 150,
                gas: 50,
                heat: 100,
            },
        },
    });
    let mut world = EcsrWorld::new();
    let serial = world
        .raise_structure(LAND, Point3D::new(100, 100, 0), 0, &plan)
        .expect("house");
    let built = read(&world, serial);
    let front = built.portal("front").expect("front").serial;
    let window = built.portal("window").expect("window").serial;

    let out_door = Point3D::new(101, 99, 0);
    let in_door = Point3D::new(101, 100, 0);
    let out_win = Point3D::new(103, 99, 0);
    let in_win = Point3D::new(103, 100, 0);
    let in_bed = Point3D::new(106, 101, 0);

    // Closed front door blocks sight and barred_between reports true.
    assert_eq!(world.structure_sight_between(LAND, out_door, in_door), 0);
    assert!(world.barred_between(LAND, out_door, in_door));

    // Open window lets sight through (1_000) and barred_between reports false.
    assert_eq!(world.structure_sight_between(LAND, out_win, in_win), 1_000);
    assert!(!world.barred_between(LAND, out_win, in_win));

    // Closing the window shutter blocks sight.
    world
        .set_wall_portal(window, WallPortalState::Closed)
        .expect("close window");
    assert_eq!(world.structure_sight_between(LAND, out_win, in_win), 0);
    assert!(world.barred_between(LAND, out_win, in_win));

    // Opening front door clears sight through it.
    world
        .set_wall_portal(front, WallPortalState::Open)
        .expect("open front");
    assert_eq!(
        world.structure_sight_between(LAND, out_door, in_door),
        1_000
    );
    assert!(!world.barred_between(LAND, out_door, in_door));

    // Sound between two outdoor tiles returns None; between hall and bedroom returns Some.
    assert_eq!(world.structure_sound_between(LAND, out_door, out_win), None);
    assert_eq!(
        world.structure_sound_between(LAND, in_door, in_bed),
        Some(200)
    );
}

#[test]
fn fire_spreads_smoke_and_heat_ignites_timber_and_spares_stone() {
    let mut plan = house();
    // Make interior partition flammable timber (hp 600, flammability 650) and exterior walls
    // non-flammable stone (hp 2400, flammability 0).
    for w in &mut plan.walls {
        if w.cells.len() == 2 {
            w.wall.hp = 600;
            w.wall.max_hp = 600;
            w.wall.flammability = 650;
            w.wall.through.heat = 200;
        } else {
            w.wall.hp = 2_400;
            w.wall.max_hp = 2_400;
            w.wall.flammability = 0;
            w.wall.through.heat = 50;
        }
    }
    let mut world = EcsrWorld::new();
    let building = world
        .raise_structure(Facet::Trammel, Point3D::new(100, 100, 0), 0, &plan)
        .expect("raised");
    assert!(!world.has_active_atmosphere());
    assert!(world.step_structure_atmosphere().is_err());

    let before = read(&world, building);
    let hall = cell(&before, "hall");
    let bedroom = cell(&before, "bedroom");
    world
        .inject_cell_atmosphere(hall, 20_000, 400_000)
        .expect("injected fire");
    assert!(world.has_active_atmosphere());

    // However hot, a wall stands for 5 s, and what burns keeps the fire going.
    for step in 0..105 {
        if step == 50 {
            let walls = read(&world, building).walls;
            assert!(walls.iter().all(|it| it.wall.hp > 0), "no time to flee");
        }
        if !world.has_active_atmosphere() {
            break;
        }
        world.step_structure_atmosphere().expect("step");
    }

    let after = read(&world, building);
    let partition = after
        .walls
        .iter()
        .find(|w| w.cells.len() == 2)
        .expect("partition");
    assert_eq!(
        partition.wall.hp, 0,
        "flammable timber partition burns through"
    );
    assert!(
        after
            .portals
            .iter()
            .any(|p| p.wall == partition.serial && p.portal.kind == WallPortalKind::Breach),
        "burned partition opens a breach"
    );
    for ext in after.walls.iter().filter(|w| w.cells.len() == 1) {
        assert_eq!(ext.wall.hp, 2_400, "non-flammable stone wall is spared");
    }
    let bed_atmo = after
        .cells
        .iter()
        .find(|c| c.serial == bedroom)
        .expect("bedroom")
        .atmosphere;
    assert!(bed_atmo.smoke > 0, "smoke reached bedroom");
    assert!(
        bed_atmo.heat_milli_c > AMBIENT_HEAT_MILLI_C,
        "heat reached bedroom"
    );
}

#[test]
fn a_two_storey_house_only_bars_the_storey_the_step_is_on() {
    let ground = room("ground", 1, [0, 0], [16, 16]);
    let mut upper = room("upper", 2, [0, 0], [16, 16]);
    upper.cell.level = 1;
    upper.cell.floor_z_mm = 3_500;
    let mut front = door("front", 5, 0, 4);
    front.portal.state = WallPortalState::Open;
    let mut north_lower = wall(10, [0, 0], [16, 0], &[0]);
    north_lower.wall.level = 0;
    let mut north_upper = wall(11, [0, 0], [16, 0], &[1]);
    north_upper.wall.level = 1;
    let plan = StructurePlan {
        blueprint: "two_storey".to_owned(),
        blueprint_hash: [3; 32],
        cells: vec![ground, upper],
        walls: vec![north_lower, north_upper],
        portals: vec![front],
        walls_on_map: false,
        stairs: vec![crate::components::PlannedStair {
            key: 20,
            name: "stair".to_owned(),
            from_cell: 0,
            to_cell: 1,
            link: crate::VerticalLink {
                width_q: 4,
                clear_height_mm: 3_000,
                through: Permeability::CLEAR,
            },
        }],
    };
    let mut world = EcsrWorld::new();
    let at = Point3D::new(100, 100, 0);
    let serial = world.raise_structure(LAND, at, 0, &plan).expect("house");
    let built = read(&world, serial);

    // The open ground-floor door lets a step and sight through; the solid upper wall on the
    // same edge is on another storey and does not bar the ground floor.
    let outside = Point3D::new(101, 99, 0);
    let inside = Point3D::new(101, 100, 0);
    assert!(!built.blocks_step(outside, inside, false));
    assert_eq!(built.sight_between(outside, inside), 1_000);
    assert!(built.portal_between(outside, inside).is_some());

    // On the upper storey that wall has no portal and blocks both.
    let upper_out = Point3D::new(101, 99, 35);
    let upper_in = Point3D::new(101, 100, 35);
    assert!(built.blocks_step(upper_out, upper_in, false));
    assert_eq!(built.sight_between(upper_out, upper_in), 0);
    assert!(built.portal_between(upper_out, upper_in).is_none());

    // A building standing on high ground keeps its storeys and stair target relative to Z=40.
    let high_at = Point3D::new(120, 120, 40);
    let high = world
        .raise_structure(LAND, high_at, 0, &plan)
        .expect("high");
    let high_built = read(&world, high);
    let ground_pos = Point3D::new(122, 122, 40);
    assert_eq!(
        high_built.cell_at(ground_pos).expect("ground").cell.level,
        0
    );
    let stairs = world.structure_stairs_at(LAND, ground_pos);
    assert_eq!(stairs.len(), 1);
    assert_eq!(stairs[0].0, cell(&high_built, "upper"));
    assert_eq!(stairs[0].1, Point3D::new(122, 122, 75));
}

#[test]
fn small_smoke_and_heat_settle_back_to_ambient_and_detach_component() {
    let (mut world, building) = raised(0);
    let hall = cell(&read(&world, building), "hall");
    world
        .inject_cell_atmosphere(hall, 5, 1_500)
        .expect("small puff");
    assert!(world.has_active_atmosphere());
    for _ in 0..20 {
        if !world.has_active_atmosphere() {
            break;
        }
        world.step_structure_atmosphere().expect("step");
    }
    assert!(
        !world.has_active_atmosphere(),
        "quiet rooms detach CellAtmosphere so idle ticks do zero writes"
    );
}

/// RFC-0067 §7: the map keeps out, hides and muffles for a building whose walls stand on it, and
/// here are only its air and what its walls suffer.
#[test]
fn a_building_with_its_walls_on_the_map_has_air_and_bars_nothing() -> Result<(), String> {
    let at = Point3D::new(100, 100, 0);
    for walls_on_map in [false, true] {
        let mut world = EcsrWorld::new();
        // Doors a whole tile wide, so that a step goes through them.
        let plan = StructurePlan {
            walls_on_map,
            portals: vec![door("front", 6, 0, 4), door("inner", 7, 1, 4)],
            ..house()
        };
        let house = world
            .raise_structure(LAND, at, 0, &plan)
            .map_err(|err| err.to_string())?;
        assert_eq!(world.walls_on_map(house), walls_on_map);
        assert_eq!(world.has_structure_walls(), !walls_on_map);
        let mut again =
            EcsrWorld::from_snapshot(&world.snapshot()).map_err(|err| err.to_string())?;
        assert_eq!(again.has_structure_walls(), !walls_on_map);
        again
            .demolish_structure(house)
            .map_err(|err| err.to_string())?;
        assert!(!again.has_structure_walls());
        let it = world.structure(house).ok_or("no house")?;
        let feet = it.root.footprint;
        let tiles = (feet.min_x - 1..=feet.max_x + 1)
            .flat_map(|x| (feet.min_y - 1..=feet.max_y + 1).map(move |y| Point3D::new(x, y, 0)));
        let steps: Vec<_> = tiles
            .flat_map(|from| {
                let east = Point3D::new(from.x + 1, from.y, 0);
                let south = Point3D::new(from.x, from.y + 1, 0);
                [(from, east), (from, south)]
            })
            .collect();
        type Says = fn(&EcsrWorld, Point3D, Point3D) -> bool;
        let asked: [(&str, Says); 6] = [
            ("step", |it, a, b| {
                it.structure_blocks_step(LAND, a, b, false)
            }),
            ("sight", |it, a, b| {
                it.structure_sight_between(LAND, a, b) < 1_000
            }),
            ("sound", |it, a, b| {
                it.structure_sound_between(LAND, a, b).is_some()
            }),
            ("portal", |it, a, b| {
                it.structure_portal_between(LAND, a, b).is_some()
            }),
            ("wall", |it, a, b| {
                it.structure_wall_between(LAND, a, b).is_some()
            }),
            ("room", |it, a, _| it.structure_cell_at(LAND, a).is_some()),
        ];
        for (what, says) in asked {
            let any = steps.iter().any(|&(a, b)| says(&world, a, b));
            assert_eq!(any, !walls_on_map, "{what}");
        }

        // Its air is its own either way.
        let room = it.cells.first().ok_or("no room")?.serial;
        world
            .inject_cell_atmosphere(room, 500, 40_000)
            .map_err(|err| err.to_string())?;
        world
            .step_structure_atmosphere()
            .map_err(|err| err.to_string())?;
        assert_eq!(world.structures_with_active_atmosphere(), [house]);
    }
    Ok(())
}

/// The leaves of the city hang in the doorways of its houses: only a building with doors of its
/// own keeps clear of them.
#[test]
fn a_leaf_of_the_city_is_in_the_way_of_other_doors_only() -> Result<(), String> {
    let at = Point3D::new(100, 100, 0);
    let mut world = EcsrWorld::new();
    let leaf = Door {
        at,
        graphic: 0x06B9,
        aside: (0, -1),
    };
    world
        .hang_doors("stone_pillar", LAND, &[leaf])
        .map_err(|err| err.to_string())?;
    assert!(world.raise_structure(LAND, at, 0, &house()).is_err());
    let plan = StructurePlan {
        walls_on_map: true,
        ..house()
    };
    assert!(world.raise_structure(LAND, at, 0, &plan).is_ok());
    Ok(())
}

/// Houses of a row share the tiles of the wall between them, which stands on the map: both can
/// burn at once. A building with walls of its own shares its ground with none.
#[test]
fn houses_of_a_row_go_up_beside_each_other() -> Result<(), String> {
    let at = Point3D::new(100, 100, 0);
    let on_map = StructurePlan {
        walls_on_map: true,
        ..house()
    };
    for (first, second, both) in [
        (&on_map, &on_map, true),
        (&on_map, &house(), false),
        (&house(), &on_map, false),
    ] {
        let mut world = EcsrWorld::new();
        world
            .raise_structure(LAND, at, 0, first)
            .map_err(|err| err.to_string())?;
        let beside = Point3D::new(at.x + 1, at.y, 0);
        assert_eq!(world.raise_structure(LAND, beside, 0, second).is_ok(), both);
    }
    Ok(())
}

/// The wall of a building keeps a fire's heat to its side, and so does a door while it is shut,
/// for whoever stands there as for what lies there (#679).
#[test]
fn a_wall_and_a_shut_door_keep_the_heat_in() -> Result<(), String> {
    let mut world = EcsrWorld::new();
    let plan = StructurePlan {
        portals: vec![door("front", 6, 0, 4)],
        ..house()
    };
    let raised = world.raise_structure(LAND, Point3D::new(100, 100, 0), 0, &plan);
    let house = raised.map_err(|err| err.to_string())?;
    // Behind the door and three tiles on behind the wall, each with somebody and a page outside.
    let mut outside = Vec::new();
    for x in [101, 104] {
        let (hearth, street) = (Point3D::new(x, 100, 0), Point3D::new(x, 99, 0));
        let mut lay = |what, at| {
            let item = world.spawn_ground_item(what, LAND, at, 1, None);
            item.map_err(|err| err.to_string())
        };
        let (chest, page) = (lay("oak_chest", hearth)?, lay("parchment", street)?);
        let burning = MaterialState {
            ignited: true,
            integrity: 180,
            ..MaterialState::default()
        };
        let lit = world.set_material_state(chest, burning);
        lit.map_err(|err| err.to_string())?;
        let who = world.spawn_mobile("somebody", None, LAND, street, None);
        outside.push((who.map_err(|err| err.to_string())?, page));
    }
    let [by_the_door, by_the_wall] = outside[..] else {
        return Err("two of them".to_string());
    };
    let hurt = |world: &EcsrWorld| {
        world.plan_burns(1);
        let planned = world.drain_pending_commands().into_iter();
        let hurt = planned.filter_map(|command| match command {
            GameCommand::Combat(CombatCmd::Hurt { mobile, .. }) => Some(mobile),
            _ => None,
        });
        hurt.collect::<Vec<_>>()
    };
    let step = |world: &mut EcsrWorld, tick| {
        let step = world.step_chemistry(tick);
        step.map(|_| ()).map_err(|err| err.to_string())
    };
    let warm = |world: &EcsrWorld, page| {
        let state = world.material_state(page).ok().flatten();
        state.is_none_or(|it| it.temperature > AMBIENT_TEMPERATURE_C)
    };
    step(&mut world, 1)?;
    assert!(hurt(&world).is_empty(), "all is shut");
    assert!(!warm(&world, by_the_door.1) && !warm(&world, by_the_wall.1));

    let front = read(&world, house).portal("front").ok_or("a door")?.serial;
    let open = world.set_wall_portal(front, WallPortalState::Open);
    open.map_err(|err| err.to_string())?;
    step(&mut world, 2)?;
    assert_eq!(hurt(&world), [by_the_door.0]);
    assert!(warm(&world, by_the_door.1) && !warm(&world, by_the_wall.1));

    // Nor does water thrown on either hearth get through the wall (#640).
    for x in [101, 104] {
        let hearth = Point3D::new(x, 100, 0);
        let thrown = world.apply_stimulus(LAND, hearth, 1, None, StimulusKind::Moisture, 1_000, 3);
        thrown.map_err(|err| err.to_string())?;
    }
    let wet = |page| {
        let state = world.material_state(page).ok().flatten();
        state.is_some_and(|it| it.wetness > 0)
    };
    assert!(wet(by_the_door.1) && !wet(by_the_wall.1));
    assert!(world.marks_at(LAND, Point3D::new(104, 99, 0)).is_empty());
    Ok(())
}
