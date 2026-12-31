//! Domain port for read-only spatial queries over standing structures.
//!
//! Whoever needs to know what a building of rooms keeps out, hides or muffles asks
//! [`SpatialQuery`] and not `EcsrWorld::structure_*`: the subsystems of `uo-world`
//! (`field_of_view`, `senses`, `weather`, `noise`, `doors`) and, in this crate,
//! [`EcsrWorld::step_target_among`] and [`EcsrWorld::barred_between_among`]. The contract stays
//! narrow so that static-map + wake-on-demand implementations (RFC-0067 §7) can replace or
//! complement live BIM structures behind it, for steps as for sight.

use uo_types::{Facet, Point3D, Serial};

use crate::components::{Enclosure, WallPortalKind, WallPortalState};
use crate::world::EcsrWorld;

/// Read-only view of a portal crossed when stepping between two adjacent tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpatialPortal {
    /// The portal.
    pub serial: Serial,
    /// How it stands.
    pub state: WallPortalState,
    /// Whether it has a leaf to open and shut.
    pub has_leaf: bool,
    /// Whether it is a door that is shut, and not locked or barred.
    pub is_closed_door: bool,
}

/// Narrow read-only spatial contract shared by whoever moves, sees or hears among
/// buildings.
pub trait SpatialQuery {
    /// Fast-path guard: `false` when no structure in the world has walls of its own, so that every
    /// other answer is that of open air. One whose walls stand on the map has none.
    fn has_walls(&self) -> bool;

    /// Permille of sight remaining between `from` and `to` (`1_000` clear, `0` blocked).
    fn sight_between(&self, facet: Facet, from: Point3D, to: Point3D) -> u16;

    /// Permille of sound reach remaining between `from` and `to` when at least one endpoint lies
    /// inside a structure (`None` when both endpoints are outside every structure).
    fn sound_between(&self, facet: Facet, from: Point3D, to: Point3D) -> Option<u16>;

    /// Enclosure classification of the room covering `pos`, or `None` in open air.
    fn enclosure_at(&self, facet: Facet, pos: Point3D) -> Option<Enclosure>;

    /// Whether a wall or impassable portal blocks stepping from `from` to `to`.
    fn blocks_step(&self, facet: Facet, from: Point3D, to: Point3D, ghost: bool) -> bool;

    /// Portal crossed when stepping from `from` to `to`, if any.
    fn portal_between(&self, facet: Facet, from: Point3D, to: Point3D) -> Option<SpatialPortal>;

    /// Destination tile of a vertical transition (e.g., stair) usable at `pos`, if any.
    fn vertical_transition_at(&self, facet: Facet, pos: Point3D) -> Option<Point3D>;

    /// Whether sight between `from` and `to` is completely blocked.
    fn blocks_sight(&self, facet: Facet, from: Point3D, to: Point3D) -> bool {
        self.sight_between(facet, from, to) == 0
    }

    /// Serial of a closed door portal crossed when stepping from `from` to `to`, if any.
    fn closed_door_between(&self, facet: Facet, from: Point3D, to: Point3D) -> Option<Serial> {
        self.portal_between(facet, from, to)
            .filter(|portal| portal.is_closed_door)
            .map(|portal| portal.serial)
    }
}

impl SpatialQuery for EcsrWorld {
    fn has_walls(&self) -> bool {
        Self::has_structure_walls(self)
    }

    fn sight_between(&self, facet: Facet, from: Point3D, to: Point3D) -> u16 {
        Self::structure_sight_between(self, facet, from, to)
    }

    fn sound_between(&self, facet: Facet, from: Point3D, to: Point3D) -> Option<u16> {
        Self::structure_sound_between(self, facet, from, to)
    }

    fn enclosure_at(&self, facet: Facet, pos: Point3D) -> Option<Enclosure> {
        Self::structure_cell_at(self, facet, pos).map(|(_, cell)| cell.cell.enclosure)
    }

    fn blocks_step(&self, facet: Facet, from: Point3D, to: Point3D, ghost: bool) -> bool {
        Self::structure_blocks_step(self, facet, from, to, ghost)
    }

    fn portal_between(&self, facet: Facet, from: Point3D, to: Point3D) -> Option<SpatialPortal> {
        Self::structure_portal_between(self, facet, from, to).map(|portal| SpatialPortal {
            serial: portal.serial,
            state: portal.portal.state,
            has_leaf: portal.portal.kind.has_leaf(),
            is_closed_door: portal.portal.kind == WallPortalKind::Door
                && portal.portal.state == WallPortalState::Closed,
        })
    }

    fn vertical_transition_at(&self, facet: Facet, pos: Point3D) -> Option<Point3D> {
        Self::structure_stairs_at(self, facet, pos)
            .first()
            .map(|&(_, target_pos)| target_pos)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use uo_types::Direction;

    use super::*;
    use crate::world::EcsrError;

    const LAND: Facet = Facet::Felucca;
    const HERE: Point3D = Point3D::new(100, 100, 0);
    const EAST: Point3D = Point3D::new(101, 100, 0);
    const FAR_EAST: Point3D = Point3D::new(103, 100, 0);

    /// Rooms no world holds: a wall along the west side of the column of `EAST`, with a shut door
    /// in it or none.
    struct StubRooms {
        has_door: bool,
        sight: u16,
    }

    impl StubRooms {
        fn crossed(from: Point3D, to: Point3D) -> bool {
            (from.x < EAST.x) != (to.x < EAST.x)
        }
    }

    impl SpatialQuery for StubRooms {
        fn has_walls(&self) -> bool {
            true
        }

        fn sight_between(&self, _: Facet, from: Point3D, to: Point3D) -> u16 {
            if Self::crossed(from, to) {
                self.sight
            } else {
                1_000
            }
        }

        fn sound_between(&self, _: Facet, _: Point3D, _: Point3D) -> Option<u16> {
            None
        }

        fn enclosure_at(&self, _: Facet, _: Point3D) -> Option<Enclosure> {
            None
        }

        fn blocks_step(&self, _: Facet, from: Point3D, to: Point3D, ghost: bool) -> bool {
            Self::crossed(from, to) && !(ghost && self.has_door)
        }

        fn portal_between(&self, _: Facet, _: Point3D, _: Point3D) -> Option<SpatialPortal> {
            None
        }

        fn vertical_transition_at(&self, _: Facet, _: Point3D) -> Option<Point3D> {
            None
        }
    }

    fn walker(world: &mut EcsrWorld) -> Result<Serial, String> {
        let walker = world.spawn_mobile("Ann", Some("Human"), LAND, HERE, None);
        walker.map_err(|err| err.to_string())
    }

    #[test]
    fn a_step_goes_by_the_rooms_it_is_told_of() -> Result<(), String> {
        let mut world = EcsrWorld::new();
        let ann = walker(&mut world)?;
        let wall = StubRooms {
            has_door: false,
            sight: 0,
        };
        let step =
            |world: &EcsrWorld, rooms: &StubRooms, way| world.step_target_among(rooms, ann, way);
        let barred = Err(EcsrError::Barred(ann));
        assert_eq!(step(&world, &wall, Direction::East), barred);
        assert!(step(&world, &wall, Direction::West).is_ok());
        assert_eq!(
            world.step_target(ann, Direction::East),
            Ok(EAST),
            "no room stands in the world itself"
        );

        // A ghost goes through a door, and through no wall.
        let door = StubRooms {
            has_door: true,
            ..wall
        };
        assert_eq!(step(&world, &door, Direction::East), barred);
        world.kill(ann).map_err(|err| err.to_string())?;
        assert_eq!(step(&world, &door, Direction::East), Ok(EAST));
        assert_eq!(step(&world, &wall, Direction::East), barred);
        Ok(())
    }

    #[test]
    fn sight_is_barred_by_the_rooms_it_is_told_of() {
        let world = EcsrWorld::new();
        for (sight, barred) in [(0, true), (999, true), (1_000, false)] {
            let rooms = StubRooms {
                has_door: false,
                sight,
            };
            let across = world.barred_between_among(&rooms, LAND, HERE, FAR_EAST);
            assert_eq!(across, barred, "{sight} per mille");
            assert!(!world.barred_between_among(&rooms, LAND, EAST, FAR_EAST));
        }
        assert!(!world.barred_between(LAND, HERE, FAR_EAST));
    }

    #[test]
    fn only_the_port_and_the_buildings_know_how_rooms_are_asked() -> Result<(), String> {
        let asked = [
            "structure_sight_between(",
            "structure_sound_between(",
            "structure_blocks_step(",
            "structure_portal_between(",
            "structure_stairs_at(",
        ];
        let world = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/world");
        let mut found = Vec::new();
        for entry in fs::read_dir(&world).map_err(|err| err.to_string())? {
            let path = entry.map_err(|err| err.to_string())?.path();
            let name = path.file_name().and_then(|it| it.to_str()).unwrap_or("");
            if !name.ends_with(".rs") || name == "structures.rs" {
                continue;
            }
            let text = fs::read_to_string(&path).map_err(|err| err.to_string())?;
            for (nth, line) in text.lines().enumerate() {
                let calls = asked.iter().filter(|call| line.contains(**call));
                found.extend(calls.map(|call| format!("{name}:{}: {call}", nth + 1)));
            }
        }
        assert!(
            found.is_empty(),
            "take the rooms as `&impl SpatialQuery`:\n{}",
            found.join("\n")
        );
        Ok(())
    }
}
