//! The Labyrinth's second floor (RFC-0033 §2.2): the first floor's ways down, and the floor's
//! own expulsion three hours into the cycle, an hour after the first floor's. Its land and its
//! places are in `wilds.rs` (RFC-0045 §2).
//!
//! The floor has no creatures yet. Nothing here is saved: the ways down are logged commands
//! (`StandDescent`), and the expulsion follows from the floor's rule.

use uo_ecsr::{GameCommand, PortalKind};
use uo_types::{Facet, Serial};

use crate::state::ShardState;
use crate::wilds;

/// What a player hears on the first floor when the ways down open.
pub(crate) const DESCENTS_OPEN: &str = "The ways down to the second floor open.";

impl ShardState {
    /// Stands the ways down of the cycle that started at `start_tick` on the first floor.
    pub(crate) fn stand_descents(&mut self, start_tick: u64) {
        for at in wilds::ways_down(start_tick) {
            // The command fails with no cycle or off the floor; neither changes anything.
            let _ = self.apply_command(GameCommand::StandDescent { at });
        }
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
            let returning = self.explorers_inside(facet);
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
                self.cast_out_pets(facet, plaza.facet, plaza.blue_at).await;
                self.welcome_back(returning).await;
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
