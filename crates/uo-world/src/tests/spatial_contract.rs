//! Reusable contract tests for [`SpatialQuery`], a mock-based consumer test proving
//! `uo-world` subsystems do not require `EcsrWorld`, and an architectural regression guard.

use std::fs;
use std::path::Path;

use uo_ecsr::{
    BoundarySegment, EcsrWorld, Enclosure, Permeability, PlannedCell, PlannedPortal, PlannedStair,
    PlannedWall, SpaceCell, SpatialPortal, StructurePlan, VerticalLink, WallPortal,
    WallPortalState,
};
use uo_types::{Direction, Facet, Point3D, Serial};

use crate::spatial::SpatialQuery;
use crate::weather;

const LEAF: Permeability = Permeability {
    sight: 0,
    sound: 200,
    gas: 50,
    heat: 300,
};

struct RoomContractFixture {
    facet: Facet,
    inside_door: Point3D,
    outside_door: Point3D,
    inside_wall: Point3D,
    outside_wall: Point3D,
    stair_from: Option<Point3D>,
    stair_to: Option<Point3D>,
}

/// Contract that every [`SpatialQuery`] implementation must satisfy when no structures exist.
fn assert_empty_spatial_contract<S: SpatialQuery>(spatial: &S, facet: Facet) {
    let a = Point3D::new(100, 100, 0);
    let b = Point3D::new(101, 100, 0);
    assert!(!spatial.has_structures());
    assert_eq!(spatial.sight_between(facet, a, b), 1_000);
    assert!(!spatial.blocks_sight(facet, a, b));
    assert_eq!(spatial.sound_between(facet, a, b), None);
    assert_eq!(spatial.enclosure_at(facet, a), None);
    assert!(!spatial.blocks_step(facet, a, b, false));
    assert!(!spatial.blocks_step(facet, a, b, true));
    assert_eq!(spatial.portal_between(facet, a, b), None);
    assert_eq!(spatial.closed_door_between(facet, a, b), None);
    assert_eq!(spatial.vertical_transition_at(facet, a), None);
}

/// Contract that every [`SpatialQuery`] implementation must satisfy for an enclosed room with a
/// closed door, a solid wall, and an optional vertical transition (stair).
fn assert_room_spatial_contract<S: SpatialQuery>(
    spatial: &S,
    f: &RoomContractFixture,
) -> Result<(), String> {
    assert!(spatial.has_structures());
    assert_eq!(
        spatial.enclosure_at(f.facet, f.inside_door),
        Some(Enclosure::Indoor)
    );
    assert_eq!(spatial.enclosure_at(f.facet, f.outside_wall), None);

    // Solid wall blocks movement (even for ghosts) and sight.
    assert!(spatial.blocks_step(f.facet, f.outside_wall, f.inside_wall, false));
    assert!(spatial.blocks_step(f.facet, f.outside_wall, f.inside_wall, true));
    assert_eq!(
        spatial.sight_between(f.facet, f.outside_wall, f.inside_wall),
        0
    );
    assert!(spatial.blocks_sight(f.facet, f.outside_wall, f.inside_wall));

    // Closed door blocks living actors, lets ghosts pass, and exposes its leaf metadata.
    assert!(spatial.blocks_step(f.facet, f.outside_door, f.inside_door, false));
    assert!(!spatial.blocks_step(f.facet, f.outside_door, f.inside_door, true));
    let portal = spatial
        .portal_between(f.facet, f.outside_door, f.inside_door)
        .ok_or("closed door portal between outside_door and inside_door")?;
    assert!(portal.has_leaf);
    assert!(portal.is_closed_door);
    assert_eq!(
        spatial.closed_door_between(f.facet, f.outside_door, f.inside_door),
        Some(portal.serial)
    );

    // Sound between inside and outside is attenuated by the structure.
    let sound = spatial
        .sound_between(f.facet, f.inside_wall, f.outside_wall)
        .ok_or("sound between inside and outside must be reported by structure")?;
    assert!(sound < 1_000, "expected attenuated sound, got {sound}");

    if let (Some(from), Some(to)) = (f.stair_from, f.stair_to) {
        assert_eq!(spatial.vertical_transition_at(f.facet, from), Some(to));
    }
    Ok(())
}

/// What a world says of steps and of sight is what its port says of the rooms, where no barrier
/// stands: whoever swaps the port swaps both. `walker` stands anywhere on `f.facet`.
fn assert_steps_and_sight_follow_the_port(
    world: &mut EcsrWorld,
    walker: Serial,
    f: &RoomContractFixture,
) -> Result<(), String> {
    for (outside, inside) in [
        (f.outside_door, f.inside_door),
        (f.outside_wall, f.inside_wall),
    ] {
        for (from, to) in [(outside, inside), (inside, outside)] {
            world
                .set_mobile_position(walker, f.facet, from)
                .map_err(|err| err.to_string())?;
            let (width, height) = f.facet.dimensions();
            let way = Direction::ALL
                .into_iter()
                .find(|&way| from.stepped(way, width, height) == to)
                .ok_or("a way across")?;
            let ghost = world.dead(walker).is_some();
            assert_eq!(
                world.step_target(walker, way).is_err(),
                world.blocks_step(f.facet, from, to, ghost),
                "{from:?} to {to:?}, a ghost: {ghost}"
            );
            assert_eq!(
                world.barred_between(f.facet, from, to),
                world.sight_between(f.facet, from, to) < 1_000,
                "{from:?} to {to:?}"
            );
        }
    }
    Ok(())
}

fn minimal_room(name: &str, key: u64, level: i16, floor_z_mm: i32) -> PlannedCell {
    PlannedCell {
        key,
        name: name.to_owned(),
        cell: SpaceCell {
            min_q: [0, 0],
            max_q: [16, 16],
            level,
            floor_z_mm,
            clear_height_mm: 2_500,
            volume_dm3: 16 * 16 * 156,
            playable: true,
            enclosure: Enclosure::Indoor,
            ..SpaceCell::default()
        },
    }
}

fn minimal_wall(
    key: u64,
    p0_q: [i32; 2],
    p1_q: [i32; 2],
    level: i16,
    cells: &[u16],
) -> PlannedWall {
    PlannedWall {
        key,
        wall: BoundarySegment {
            p0_q,
            p1_q,
            level,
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

fn minimal_two_storey_plan() -> StructurePlan {
    StructurePlan {
        blueprint: "contract_house".to_owned(),
        blueprint_hash: [42; 32],
        cells: vec![
            minimal_room("ground", 1, 0, 0),
            minimal_room("upper", 2, 1, 3_500),
        ],
        walls: vec![
            minimal_wall(3, [0, 0], [16, 0], 0, &[0]),
            minimal_wall(4, [0, 0], [16, 0], 1, &[1]),
        ],
        portals: vec![PlannedPortal {
            key: 5,
            name: "front".to_owned(),
            wall: 0,
            portal: WallPortal {
                offset_q: 4,
                width_q: 4,
                head_mm: 2_100,
                state: WallPortalState::Closed,
                leaf: LEAF,
                ..WallPortal::default()
            },
        }],
        walls_on_map: false,
        stairs: vec![PlannedStair {
            key: 6,
            name: "stair".to_owned(),
            from_cell: 0,
            to_cell: 1,
            link: VerticalLink {
                width_q: 4,
                clear_height_mm: 3_000,
                through: Permeability::CLEAR,
            },
        }],
    }
}

#[test]
fn ecsr_world_satisfies_empty_spatial_contract() {
    let world = EcsrWorld::new();
    assert_empty_spatial_contract(&world, Facet::Trammel);
}

#[test]
fn ecsr_world_satisfies_room_spatial_contract() -> Result<(), String> {
    let mut world = EcsrWorld::new();
    let origin = Point3D::new(100, 100, 0);
    let facet = Facet::Trammel;
    let structure_serial = world
        .raise_structure(facet, origin, 0, &minimal_two_storey_plan())
        .map_err(|err| format!("{err:?}"))?;

    let fixture = RoomContractFixture {
        facet,
        outside_door: Point3D::new(101, 99, 0),
        inside_door: Point3D::new(101, 100, 0),
        outside_wall: Point3D::new(103, 99, 0),
        inside_wall: Point3D::new(103, 100, 0),
        stair_from: Some(Point3D::new(102, 102, 0)),
        stair_to: Some(Point3D::new(102, 102, 35)),
    };
    assert_room_spatial_contract(&world, &fixture)?;

    let ann = world
        .spawn_mobile("Ann", Some("Human"), facet, fixture.outside_door, None)
        .map_err(|err| err.to_string())?;
    assert_steps_and_sight_follow_the_port(&mut world, ann, &fixture)?;

    // Opening the door updates step, closed-door query, and sight consistently.
    let door = world
        .structure(structure_serial)
        .ok_or("raised structure")?
        .portal("front")
        .ok_or("front door")?
        .serial;
    world
        .set_wall_portal(door, WallPortalState::Open)
        .map_err(|err| format!("{err:?}"))?;
    assert!(!world.blocks_step(facet, fixture.outside_door, fixture.inside_door, false));
    assert_eq!(
        world.closed_door_between(facet, fixture.outside_door, fixture.inside_door),
        None
    );
    assert!(world.sight_between(facet, fixture.outside_door, fixture.inside_door) > 0);
    assert_steps_and_sight_follow_the_port(&mut world, ann, &fixture)?;

    // Shut again, before a ghost.
    world
        .set_wall_portal(door, WallPortalState::Closed)
        .map_err(|err| format!("{err:?}"))?;
    world.kill(ann).map_err(|err| err.to_string())?;
    assert_steps_and_sight_follow_the_port(&mut world, ann, &fixture)?;
    Ok(())
}

struct MockSpatial {
    enclosure: Option<Enclosure>,
}

impl SpatialQuery for MockSpatial {
    fn has_structures(&self) -> bool {
        self.enclosure.is_some()
    }

    fn sight_between(&self, _facet: Facet, _from: Point3D, _to: Point3D) -> u16 {
        1_000
    }

    fn sound_between(&self, _facet: Facet, _from: Point3D, _to: Point3D) -> Option<u16> {
        None
    }

    fn enclosure_at(&self, _facet: Facet, _pos: Point3D) -> Option<Enclosure> {
        self.enclosure
    }

    fn blocks_step(&self, _facet: Facet, _from: Point3D, _to: Point3D, _ghost: bool) -> bool {
        false
    }

    fn portal_between(&self, _facet: Facet, _from: Point3D, _to: Point3D) -> Option<SpatialPortal> {
        None
    }

    fn vertical_transition_at(&self, _facet: Facet, _pos: Point3D) -> Option<Point3D> {
        None
    }
}

#[test]
fn weather_effective_at_works_with_mock_spatial() -> Result<(), String> {
    let pos = Point3D::new(3_572, 2_057, 0);
    let rain_tick = (0_u64..6_000)
        .map(|step| step * weather::STAGE_TICKS)
        .find(|&tick| weather::at(tick, Facet::Felucca, pos).is_some_and(|w| w.density > 0))
        .ok_or("expected a storm over pos")?;
    let raw = weather::at(rain_tick, Facet::Felucca, pos).ok_or("raw weather")?;

    let indoor = MockSpatial {
        enclosure: Some(Enclosure::Indoor),
    };
    let semi_open = MockSpatial {
        enclosure: Some(Enclosure::SemiOpen),
    };
    let outdoor = MockSpatial {
        enclosure: Some(Enclosure::Outdoor),
    };
    let open_air = MockSpatial { enclosure: None };

    assert_eq!(
        weather::effective_at(&indoor, rain_tick, Facet::Felucca, pos),
        None
    );
    let felt_semi = weather::effective_at(&semi_open, rain_tick, Facet::Felucca, pos)
        .ok_or("semi-open lets reduced rain in")?;
    assert_eq!(felt_semi.density, (raw.density / 2).max(1));
    assert_eq!(
        weather::effective_at(&outdoor, rain_tick, Facet::Felucca, pos),
        Some(raw)
    );
    assert_eq!(
        weather::effective_at(&open_air, rain_tick, Facet::Felucca, pos),
        Some(raw)
    );
    Ok(())
}

#[test]
fn uo_world_consumers_use_spatial_query_port() -> Result<(), String> {
    let forbidden = [
        "structure_sight_between",
        "structure_sound_between",
        "structure_blocks_step",
        "structure_cell_at",
        "structure_portal_between",
        "structure_closed_door_between",
        "structure_stairs_at",
    ];
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut violations = Vec::new();
    for entry in fs::read_dir(&src_dir).map_err(|err| err.to_string())? {
        let path = entry.map_err(|err| err.to_string())?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("rs") {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if matches!(name, "spatial.rs" | "structures.rs") {
            continue;
        }
        let text = fs::read_to_string(&path).map_err(|err| err.to_string())?;
        for (line_idx, line) in text.lines().enumerate() {
            for symbol in forbidden {
                if line.contains(symbol) {
                    violations.push(format!("{name}:{}: calls {symbol}", line_idx + 1));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "use SpatialQuery instead of calling EcsrWorld::structure_* directly:\n{}",
        violations.join("\n")
    );
    Ok(())
}
