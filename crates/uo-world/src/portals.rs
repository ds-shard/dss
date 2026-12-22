//! The Labyrinth on the shard (RFC-0033 §2.2): a new cycle opens on the plaza whenever none is
//! running, a player who steps onto an open portal goes down to the first floor, and the
//! players the first floor's expulsion sends back are shown arriving. Every change is a logged
//! command (`StartLabyrinthCycle`, `EnterPortal`, `ExpelFloor`); the planners keep nothing.

use std::collections::BTreeSet;

use uo_ecsr::{GameCommand, MobileSnapshot};
use uo_net::SessionId;
use uo_types::{Facet, Point3D, Serial};

use crate::creatures::mix;
use crate::floor1::FLOOR1_HOME;
use crate::state::ShardState;

/// How far from the floor-1 home a player arrives (`random_arrival`), in tiles.
const ARRIVAL_SPREAD: u16 = 8;
/// How many tiles are tried for one the player can stand on.
const ARRIVAL_DRAWS: u64 = 32;

/// A player about to be moved, as it stood: its session, its place and what it saw.
pub(crate) struct Leaving {
    session: SessionId,
    serial: Serial,
    from: (Facet, Point3D),
    in_view: BTreeSet<Serial>,
    items: BTreeSet<Serial>,
}

impl ShardState {
    /// Whether Britannia's public moongates and teleporters stand in this world. A shard that
    /// plays the Labyrinth borrows a map of Britannia for its first floor, not the ways out of
    /// it (RFC-0033 §2.2: nobody leaves but by the floor's end).
    pub(crate) fn britannia_travels(&self) -> bool {
        self.config.labyrinth.is_none()
    }

    /// Opens the next cycle when the shard has a plaza and no cycle runs, shows its portals to
    /// whoever is near, and tells the players in the world that the Blue portal stands open.
    pub(crate) async fn run_labyrinth(&mut self) {
        let Some(plaza) = self.config.labyrinth else {
            return;
        };
        if self.world.active_cycle().is_some() {
            return;
        }
        let next = self
            .world
            .labyrinth_cycles()
            .into_iter()
            .map(|(_, cycle)| cycle.cycle_id)
            .max()
            .unwrap_or(0)
            + 1;
        let opened = self.apply_command(GameCommand::StartLabyrinthCycle {
            cycle_id: next,
            plaza: plaza.facet,
            blue_at: plaza.blue_at,
            red_at: plaza.red_at,
        });
        if opened.is_ok() {
            for (gate, _) in self.world.portal_gates() {
                self.announce_item(gate).await;
            }
            let players: Vec<Serial> = self.serial_to_session.keys().copied().collect();
            for player in players {
                self.tell_mobile(
                    player,
                    "The Blue portal to the Labyrinth opens on the plaza.",
                )
                .await;
            }
        }
    }

    /// A player's accepted step onto an open portal: it goes down to the first floor, near its
    /// home. Returns whether it went.
    pub(crate) async fn take_portal(
        &mut self,
        session: SessionId,
        serial: Serial,
        snapshot: &MobileSnapshot,
        in_view_before: &BTreeSet<Serial>,
        items_before: &BTreeSet<Serial>,
    ) -> bool {
        let Some(portal) = self
            .world
            .items_in_range(snapshot.facet, snapshot.pos, 0)
            .into_iter()
            .find(|&item| self.world.portal_gate(item).is_some_and(|gate| gate.open))
        else {
            return false;
        };
        let dest_pos = self.arrival(serial);
        let from = Some((snapshot.facet, snapshot.pos));
        if self
            .apply_command(GameCommand::EnterPortal {
                mobile: serial,
                portal,
                dest_pos,
            })
            .is_err()
        {
            return false;
        }
        self.show_arrival(session, serial, from, in_view_before, items_before)
            .await;
        self.tell_mobile(serial, "You step through the portal into the Labyrinth.")
            .await;
        self.count_residence(serial).await;
        true
    }

    /// Where `mobile` arrives on the first floor: a tile it can stand on near [`FLOOR1_HOME`],
    /// drawn from this tick, or its home when [`ARRIVAL_DRAWS`] draws find none.
    fn arrival(&self, mobile: Serial) -> Point3D {
        let spread = i32::from(ARRIVAL_SPREAD);
        let near = |base: u16, bits: u64| {
            let delta = i32::try_from(bits % u64::from(2 * ARRIVAL_SPREAD + 1)).unwrap_or(0);
            u16::try_from((i32::from(base) + delta - spread).max(0)).unwrap_or(base)
        };
        let Some(floor) = uo_ecsr::floor_facet(1) else {
            return FLOOR1_HOME;
        };
        (0..ARRIVAL_DRAWS)
            .find_map(|draw| {
                let roll = mix(u64::from(mobile.raw()) ^ mix(self.tick ^ draw));
                let (x, y) = (near(FLOOR1_HOME.x, roll), near(FLOOR1_HOME.y, roll >> 16));
                let z = match self.config.terrain.as_deref() {
                    Some(terrain) => terrain.walk_height(floor, x, y, FLOOR1_HOME.z).ok()?,
                    None => Some(FLOOR1_HOME.z),
                };
                z.map(|z| Point3D::new(x, y, z))
            })
            .unwrap_or(FLOOR1_HOME)
    }

    /// The portals that stand now, with where they stand.
    pub(crate) fn portals_standing(&self) -> Vec<(Serial, Facet, Point3D)> {
        self.world
            .portal_gates()
            .into_iter()
            .filter_map(|(gate, _)| {
                let ground = self.world.ground_item(gate).ok()?;
                Some((gate, ground.facet, ground.pos))
            })
            .collect()
    }

    /// Takes the portals of `stood` that are gone from the world off the screens around them.
    pub(crate) async fn hide_fallen_portals(&self, stood: Vec<(Serial, Facet, Point3D)>) {
        for (gate, facet, pos) in stood {
            if !self.world.contains(gate) {
                self.remove_ground_item_from_view(facet, pos, gate).await;
            }
        }
    }

    /// The players with a session standing on `facet`, as they stand before a move.
    pub(crate) fn players_on(&self, facet: Facet) -> Vec<Leaving> {
        self.serial_to_session
            .iter()
            .filter_map(|(&serial, &session)| {
                let before = self.world.mobile_snapshot(serial).ok()?;
                (before.facet == facet).then(|| Leaving {
                    session,
                    serial,
                    from: (before.facet, before.pos),
                    in_view: self.others_in_view(&before),
                    items: self.items_in_view(&before),
                })
            })
            .collect()
    }

    /// Shows a player the floor's expulsion moved where it arrives. What it was casting ends
    /// with the floor, as its fights do (`EcsrWorld::expel_floor`).
    pub(crate) async fn show_expelled(&mut self, leaving: Leaving) {
        let moved = self
            .world
            .mobile_snapshot(leaving.serial)
            .is_ok_and(|now| (now.facet, now.pos) != leaving.from);
        if !moved {
            return;
        }
        self.interrupt_execution(leaving.serial).await;
        self.show_arrival(
            leaving.session,
            leaving.serial,
            Some(leaving.from),
            &leaving.in_view,
            &leaving.items,
        )
        .await;
        self.tell_mobile(
            leaving.serial,
            "The first floor closes, and the Labyrinth casts you back to the plaza.",
        )
        .await;
    }
}
