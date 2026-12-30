//! The Labyrinth's second floor (RFC-0033 §2.2): the first floor's ways down, the floor's
//! creatures, and its own expulsion three hours into the cycle, an hour after the first floor's.
//! Its land and its places are in `wilds.rs` (RFC-0045 §2).
//!
//! Its creatures rise as the ways down open and only then, because until an hour before the
//! floor still holds the last cycle's explorers. Whoever dies is not replaced before the next
//! cycle's (RFC-0043 §5), and those left go with the expulsion. Nothing here is saved: the ways
//! down are logged commands (`StandDescent`, and `StandAscent` for their lower ends), and the
//! expulsion and which creatures rise on a tick follow from the floor's rule.

use std::sync::Arc;

use uo_ecsr::{
    DESCENT_OPENS_TICKS, FLOOR2_EXPULSION_TICKS, GameCommand, LabyrinthCmd, PortalKind, floor_facet,
};
use uo_types::{Facet, Point3D, Serial};

use crate::catalog::Place;
use crate::content::Content;
use crate::creatures::CreatureSpawn;
use crate::floor1::{risen_by, rises_on, shared};
use crate::state::ShardState;

/// What a player hears on the first floor when the ways down open.
pub(crate) const DESCENTS_OPEN: &str = "As descidas para o segundo andar se abrem.";

/// The spawn rules of the floor's creatures, one for each nest, added when the shard runs
/// explorers. The guardian has a nest of its own.
pub(crate) fn creatures(content: &Content) -> Vec<CreatureSpawn> {
    let wilds = &content.plans.wilds;
    content
        .catalog
        .creatures_of(2, Place::Floor)
        .flat_map(|species| {
            let nests = species.nest.as_deref().map(|nest| wilds.nests(nest));
            let homes = nests.map(|nests| shared(species.count(), nests));
            homes
                .into_iter()
                .flatten()
                .map(move |(nest, count)| species.living_in(nest, count))
        })
        .collect()
}

impl ShardState {
    /// The creatures of the floor that rise on this tick, shown to whoever is there: a few a
    /// tick from the one after the ways down open on, which is when the cycle's rule for the
    /// floor comes to stand.
    pub(crate) async fn raise_floor2(&mut self) {
        let rule = floor_facet(2).and_then(|floor| self.world.floor_rule(floor));
        let Some((_, rule)) = rule else {
            return;
        };
        let open_for = FLOOR2_EXPULSION_TICKS - DESCENT_OPENS_TICKS;
        let opened = rule.expulsion_tick.saturating_sub(open_for);
        let Some(since) = self.tick.checked_sub(opened) else {
            return;
        };
        let rules = self.config.creatures.iter();
        let risen = risen_by(
            &self.world,
            self.config.terrain.as_deref(),
            rules.filter(|rule| rises_on(2, &self.config, rule)),
            since,
            self.tick,
        );
        self.bring(risen).await;
    }

    /// Stands the ways down of the cycle that started at `start_tick` on the first floor, and
    /// their lower ends wherever they lead to on the second (RFC-0045 §4).
    pub(crate) fn stand_descents(&mut self, start_tick: u64) {
        let content = Arc::clone(&self.config.content);
        let wilds = &content.plans.wilds;
        for at in wilds.ways_down(start_tick) {
            // The command fails with no cycle or off the floor; neither changes anything.
            let _ = self.apply_command(GameCommand::Labyrinth(LabyrinthCmd::StandDescent { at }));
        }
        for at in wilds.landings() {
            let _ = self.apply_command(GameCommand::Labyrinth(LabyrinthCmd::StandAscent { at }));
        }
    }

    /// Where the way down whose lower end stands at `end` stands on the first floor.
    pub(crate) fn way_above(&self, end: Point3D) -> Option<Point3D> {
        let ways = self.world.portals_of(PortalKind::Descent).into_iter();
        let stand = ways.filter_map(|way| Some(self.world.ground_item(way).ok()?.pos));
        self.config.content.plans.wilds.way_above(end, stand)
    }

    /// Expels the floors below the first whose hour has come back to the Blue portal's tile on
    /// the plaza, shows those it sends where they arrive, clears the floor, and lets the
    /// floor take the next cycle's explorers.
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
            .filter_map(|(_, rule)| floor_facet(rule.floor_number))
            .collect();
        for facet in due {
            let leaving = self.players_on(facet);
            let returning = self.explorers_inside(facet);
            let command = GameCommand::Labyrinth(LabyrinthCmd::ExpelFloor {
                facet,
                to_facet: plaza.facet,
                to_pos: plaza.blue_at,
            });
            if self.apply_command(command).is_ok() {
                for player in leaving {
                    self.show_moved(
                        player,
                        "O segundo andar se fecha, e o Labirinto devolve você à praça.",
                    )
                    .await;
                }
                self.cast_out_pets(facet, plaza.facet, plaza.blue_at).await;
                self.clear_floor(facet).await;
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
        let Some(floor) = floor_facet(1) else {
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
