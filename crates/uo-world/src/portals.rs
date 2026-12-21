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

/// A player about to be moved, as it stood: its session, its place and what it saw.
pub(crate) struct Leaving {
    session: SessionId,
    serial: Serial,
    from: (Facet, Point3D),
    in_view: BTreeSet<Serial>,
    items: BTreeSet<Serial>,
}

impl ShardState {
    /// Opens the next cycle when the shard has a plaza and no cycle runs, and tells the players
    /// in the world that the Blue portal stands open.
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
        let roll = mix(u64::from(serial.raw()) ^ self.tick);
        let spread = i32::from(ARRIVAL_SPREAD);
        let offset = |bits: u64| {
            i32::try_from(bits % u64::from(2 * ARRIVAL_SPREAD + 1)).unwrap_or(0) - spread
        };
        let along =
            |base: u16, delta: i32| u16::try_from((i32::from(base) + delta).max(0)).unwrap_or(base);
        let dest_pos = Point3D::new(
            along(FLOOR1_HOME.x, offset(roll)),
            along(FLOOR1_HOME.y, offset(roll >> 16)),
            FLOOR1_HOME.z,
        );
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

    /// Shows a player the floor's expulsion moved where it arrives.
    pub(crate) async fn show_expelled(&mut self, leaving: Leaving) {
        let moved = self
            .world
            .mobile_snapshot(leaving.serial)
            .is_ok_and(|now| (now.facet, now.pos) != leaving.from);
        if !moved {
            return;
        }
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
