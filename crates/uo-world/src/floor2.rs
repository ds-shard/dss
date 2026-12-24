//! The Labyrinth's second floor (RFC-0033 §2.2): the first floor's ways down, where whoever
//! takes one arrives, and the floor's own expulsion three hours into the cycle, an hour after
//! the first floor's.
//!
//! **Every place here is provisional**, like the first floor's (RFC-0033 §3.3): until the
//! floors have maps of their own, the second floor borrows a spot of its facet's client map
//! (Ilshenar) and the ways down stand a short walk east and west of the first floor's home.
//! The floor has no creatures yet. Nothing here is saved: the ways down are logged commands
//! (`StandDescent`), and the expulsion follows from the floor's rule.

use uo_ecsr::{GameCommand, PortalKind};
use uo_types::{Facet, Point3D, Serial};

use crate::floor1::FLOOR1_HOME;
use crate::state::ShardState;

/// The floor-2 tile explorers arrive around: by the Compassion moongate of Ilshenar's client
/// map.
pub(crate) const FLOOR2_HOME: Point3D = Point3D::new(1215, 467, -13);

/// Where the ways down stand, from the first floor's home: 30 tiles east and 30 west.
const DESCENT_OFFSETS: [(i32, i32); 2] = [(30, 0), (-30, 0)];

/// How far from its spot a way down may move to find ground, in tiles.
const DESCENT_SEARCH: i32 = 4;

/// What a player hears on the first floor when the ways down open.
pub(crate) const DESCENTS_OPEN: &str = "The ways down to the second floor open.";

impl ShardState {
    /// Stands the running cycle's ways down on the first floor, on ground near their spots.
    pub(crate) fn stand_descents(&mut self) {
        let Some(floor) = uo_ecsr::floor_facet(1) else {
            return;
        };
        for offset in DESCENT_OFFSETS {
            let at = self.ground_near(floor, FLOOR1_HOME, offset);
            // The command fails with no cycle or off the floor; neither changes anything.
            let _ = self.apply_command(GameCommand::StandDescent { at });
        }
    }

    /// The tile at `offset` from `home` on `facet`, or the nearest with ground within
    /// [`DESCENT_SEARCH`] tiles, row by row; `home`'s height when the shard has no terrain.
    fn ground_near(&self, facet: Facet, home: Point3D, (dx, dy): (i32, i32)) -> Point3D {
        let shift = |base: u16, by: i32| u16::try_from(i32::from(base) + by).unwrap_or(base);
        let (x, y) = (shift(home.x, dx), shift(home.y, dy));
        let Some(terrain) = self.config.terrain.as_deref() else {
            return Point3D::new(x, y, home.z);
        };
        let mut tiles: Vec<(i32, i32)> = (-DESCENT_SEARCH..=DESCENT_SEARCH)
            .flat_map(|ty| (-DESCENT_SEARCH..=DESCENT_SEARCH).map(move |tx| (tx, ty)))
            .collect();
        tiles.sort_by_key(|&(tx, ty)| (tx.abs().max(ty.abs()), ty, tx));
        tiles
            .into_iter()
            .find_map(|(tx, ty)| {
                let (x, y) = (shift(x, tx), shift(y, ty));
                let z = terrain.walk_height(facet, x, y, home.z).ok()??;
                Some(Point3D::new(x, y, z))
            })
            .unwrap_or(Point3D::new(x, y, home.z))
    }

    /// Expels the floors below the first whose hour has come back to the Blue portal's tile on
    /// the plaza, shows those it sends where they arrive, and lets the floor take the next
    /// cycle's explorers.
    pub(crate) async fn run_lower_floors(&mut self) {
        let Some(plaza) = self.config.labyrinth else {
            return;
        };
        let due: Vec<Facet> = self
            .world
            .floor_rules()
            .into_iter()
            .filter(|(_, rule)| rule.floor_number >= 2)
            .filter(|(_, rule)| self.tick.saturating_add(1) >= rule.expulsion_tick)
            .filter_map(|(_, rule)| uo_ecsr::floor_facet(rule.floor_number))
            .collect();
        for facet in due {
            let leaving = self.players_on(facet);
            let command = GameCommand::ExpelFloor {
                facet,
                to_facet: plaza.facet,
                to_pos: plaza.blue_at,
            };
            if self.apply_command(command).is_ok() {
                for player in leaving {
                    self.show_moved(
                        player,
                        "The second floor closes, and the Labyrinth casts you back to the plaza.",
                    )
                    .await;
                }
            }
        }
    }

    /// Whether `portal` is a way down that stands closed: opening it opens the way to the
    /// second floor.
    pub(crate) fn is_closed_descent(&self, portal: Serial) -> bool {
        self.world
            .portal_gate(portal)
            .is_some_and(|gate| gate.kind == PortalKind::Descent && !gate.open)
    }

    /// Tells the players on the first floor that the ways down stand open, once a cycle: when
    /// the first of them opens.
    pub(crate) async fn announce_descents(&mut self) {
        let open = |state: &Self| {
            let ways = state.world.portals_of(PortalKind::Descent).into_iter();
            ways.filter(|&way| state.world.portal_gate(way).is_some_and(|gate| gate.open))
                .count()
        };
        if open(self) != 1 {
            return;
        }
        let Some(floor) = uo_ecsr::floor_facet(1) else {
            return;
        };
        let players: Vec<Serial> = self
            .players_on(floor)
            .iter()
            .map(crate::portals::Leaving::serial)
            .collect();
        for player in players {
            self.tell_mobile(player, DESCENTS_OPEN).await;
        }
    }
}
