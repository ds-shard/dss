//! What tells an explorer where the Labyrinth stands and what the plaza is for (RFC-0033 §2.2),
//! so nobody waits by a shut portal without knowing for what.
//!
//! Whoever enters the world hears the hour of the Labyrinth, and `[labyrinth` tells it again, in
//! a window that keeps it up to date where the client draws them ([`ShardState::labyrinth_page`]).
//! Everyone hears the Red portal open, as they hear the Blue one, and whoever is on a floor is
//! warned before it casts them out. "help" said by someone on the plaza is answered with what
//! that person does and the words it listens to.
//!
//! All of it reads the world and changes nothing: no command, nothing logged.

use uo_ecsr::PortalKind;
use uo_protocol::{UiNode, UiWidget};
use uo_types::{Facet, Serial};

use crate::food::TICKS_PER_SECOND;
use crate::npcs::{self, NpcRole};
use crate::state::ShardState;

/// The button on the Labyrinth's page that answers as `[progress` does.
pub(crate) const HOW_I_STAND: u16 = 40;

/// Ticks in a minute, at 20 a second.
const MINUTE: u64 = 1_200;
/// How long before a floor closes whoever is on it is warned, in minutes.
const WARNINGS: [u64; 3] = [10, 5, 1];
/// How near someone must be to be the one asked for "help".
const HELP_RANGE: u16 = 4;

/// What the player of an explorer who is dead for good hears, as it falls and whenever it comes
/// back (RFC-0033 §6.3).
pub(crate) const MAKE_ANOTHER: &str = "Log out and make another explorer: your account \
     remembers every creature this one knew.";

/// Whole minutes left of `ticks`, never fewer than are left.
fn minutes(ticks: u64) -> String {
    match ticks.div_ceil(MINUTE) {
        1 => "1 minute".to_string(),
        n => format!("{n} minutes"),
    }
}

/// What someone with `role` does for explorers, in its own words.
pub(crate) const fn offers(role: NpcRole) -> &'static str {
    match role {
        NpcRole::Banker => "Say \"bank\" and I open thy box, \"balance\" and I tell thy gold.",
        NpcRole::Vendor => "Say \"buy\" and see my wares.",
        NpcRole::Healer => "I bring ghosts that come to me back to life.",
        NpcRole::Innkeeper => {
            "Say \"rest\" and stay by me two hours: thou shalt survive one fall more, for free."
        }
        NpcRole::Priest => {
            "Say \"recover\" to survive one fall more, or \"remove\" to lose an essence. The \
             temple asks for magic stones."
        }
        NpcRole::TaxCollector => {
            "Say \"tax\" and I tell what thou owest the Crown, \"pay tax\" and I take it in \
             magic stones."
        }
        NpcRole::ExchangeBroker => {
            "Say \"exchange\" and I give thee gold for all the magic stones thou carriest."
        }
        NpcRole::GuildOfficer => "Bring me \"evidence\" of a crime.",
        NpcRole::Blacksmith => {
            "Say \"repair\" and I mend thy worn metal for magic stones. The anvil and the forge \
             are free to use."
        }
        NpcRole::Stablemaster => {
            "Say \"stable\" and I keep thy beast for magic stones, \"claim\" and thou hast it back."
        }
    }
}

impl ShardState {
    /// What hour of the Labyrinth it is, for someone on the plaza: which portal stands open and
    /// until when, or which opens next. `None` when the shard plays no Labyrinth or no cycle
    /// runs.
    fn hour_of_the_portals(&self) -> Option<String> {
        let (_, cycle) = self.world.active_cycle()?;
        let now = self.tick;
        let gates = self.world.portal_gates().into_iter().map(|(_, gate)| gate);
        let mut gates: Vec<_> = gates
            .filter_map(|gate| match gate.kind {
                PortalKind::Blue => Some(("Blue", gate)),
                PortalKind::Red => Some(("Red", gate)),
                _ => None,
            })
            .collect();
        gates.sort_by_key(|(_, gate)| gate.opens_tick);
        if let Some((name, gate)) = gates.iter().find(|(_, gate)| gate.open) {
            return Some(format!(
                "The {name} portal to the Labyrinth stands open on the plaza for {} more. The \
                 first floor casts everyone back here in {}.",
                minutes(gate.closes_tick.saturating_sub(now)),
                minutes(cycle.floor1_expulsion_tick.saturating_sub(now))
            ));
        }
        let next = gates.iter().find(|(_, gate)| gate.opens_tick > now);
        let (name, at) = next.map_or(("Blue", cycle.floor1_expulsion_tick), |(name, gate)| {
            (name, gate.opens_tick)
        });
        Some(format!(
            "The Labyrinth is shut. The {name} portal opens on the plaza in {}.",
            minutes(at.saturating_sub(now))
        ))
    }

    /// The hour of the Labyrinth for someone on `facet`: how long its floor stays open, or how
    /// the portals stand.
    pub(crate) fn labyrinth_hour(&self, facet: Facet) -> Option<String> {
        let rules = self.world.floor_rules().into_iter().map(|(_, rule)| rule);
        let mut here = rules.filter(|rule| uo_ecsr::floor_facet(rule.floor_number) == Some(facet));
        here.next().map_or_else(
            || self.hour_of_the_portals(),
            |rule| {
                Some(format!(
                    "Floor {} of the Labyrinth casts everyone back to the plaza in {}.",
                    rule.floor_number,
                    minutes(rule.expulsion_tick.saturating_sub(self.tick))
                ))
            },
        )
    }

    /// The page of the Labyrinth's hours for someone on `facet` (`windows.rs`): when each portal
    /// of the plaza opens or closes, when the floor they stand on, or else the first, casts
    /// everyone out, and a button. `None` when no cycle runs.
    pub(crate) fn labyrinth_page(&self, facet: Facet) -> Option<UiNode> {
        let (_, cycle) = self.world.active_cycle()?;
        let now = self.tick;
        let text = |id, text: String| UiNode {
            id,
            widget: UiWidget::Text(text),
        };
        // A line and, if something comes, how long until then.
        let line = |id: u16, what: String, comes: Option<u64>| {
            let mut held = vec![text(id + 1, what)];
            if let Some(tick) = comes {
                let seconds = tick.saturating_sub(now).div_ceil(TICKS_PER_SECOND);
                let seconds = u32::try_from(seconds).unwrap_or(u32::MAX);
                held.push(UiNode {
                    id: id + 2,
                    widget: UiWidget::Countdown { seconds },
                });
            }
            UiNode {
                id,
                widget: UiWidget::Row(held),
            }
        };
        let mut held = Vec::new();
        for (kind, id, name) in [(PortalKind::Blue, 10, "Blue"), (PortalKind::Red, 20, "Red")] {
            let gates = self.world.portal_gates().into_iter();
            let mut gates = gates.map(|(_, gate)| gate).filter(|gate| gate.kind == kind);
            let Some(gate) = gates.next() else {
                continue;
            };
            let (what, comes) = if gate.open {
                ("closes in", Some(gate.closes_tick))
            } else if gate.opens_tick > now {
                ("opens in", Some(gate.opens_tick))
            } else if kind == PortalKind::Blue {
                // The next cycle starts as this one's first floor closes, with this portal.
                ("opens in", Some(cycle.floor1_expulsion_tick))
            } else {
                ("is shut until the next cycle", None)
            };
            held.push(line(id, format!("The {name} portal {what}"), comes));
        }
        let rules: Vec<_> = self.world.floor_rules().into_iter().collect();
        let rule = |floor: Facet| {
            let mut rules = rules.iter().map(|(_, rule)| rule);
            rules.find(|rule| uo_ecsr::floor_facet(rule.floor_number) == Some(floor))
        };
        let first = || uo_ecsr::floor_facet(1).and_then(rule);
        if let Some(rule) = rule(facet).or_else(first) {
            let what = format!("Floor {} casts everyone out in", rule.floor_number);
            held.push(line(30, what, Some(rule.expulsion_tick)));
        }
        held.push(UiNode {
            id: HOW_I_STAND,
            widget: UiWidget::Button("How I stand".to_string()),
        });
        Some(UiNode {
            id: 1,
            widget: UiWidget::Column(held),
        })
    }

    /// What whoever comes into the world hears of the Labyrinth.
    pub(crate) async fn tell_the_hour(&self, mobile: Serial, facet: Facet) {
        if self.world.permadead(mobile).is_some() {
            self.tell_mobile(mobile, MAKE_ANOTHER).await;
            return;
        }
        let Some(hour) = self.labyrinth_hour(facet) else {
            return;
        };
        self.tell_mobile(mobile, &hour).await;
        if self.config.npcs.iter().any(|npc| npc.facet == facet) {
            self.tell_mobile(
                mobile,
                "Say \"help\" by anyone who keeps a post here to hear what they do. Type \
                 [labyrinth to hear the hour of the portals, [progress to see how you stand.",
            )
            .await;
        }
    }

    /// Tells everyone in the world that the Red portal opens, on the tick it does, and warns
    /// whoever is on a floor that is about to close ([`WARNINGS`]).
    pub(crate) async fn run_guide(&self) {
        if self.config.labyrinth.is_none() {
            return;
        }
        let gates = self.world.portal_gates().into_iter();
        if gates
            .map(|(_, gate)| gate)
            .any(|gate| gate.kind == PortalKind::Red && gate.opens_tick == self.tick)
        {
            for &player in self.serial_to_session.keys() {
                self.tell_mobile(
                    player,
                    "The Red portal to the Labyrinth opens on the plaza.",
                )
                .await;
            }
        }
        for (_, rule) in self.world.floor_rules() {
            let left = rule.expulsion_tick.saturating_sub(self.tick);
            if !WARNINGS.iter().any(|&warning| warning * MINUTE == left) {
                continue;
            }
            let Some(floor) = uo_ecsr::floor_facet(rule.floor_number) else {
                continue;
            };
            for player in self.players_on(floor) {
                self.tell_mobile(
                    player.serial(),
                    &format!(
                        "Floor {} of the Labyrinth closes in {}.",
                        rule.floor_number,
                        minutes(left)
                    ),
                )
                .await;
            }
        }
    }

    /// "help" said by `mobile`: whoever keeps the nearest post within [`HELP_RANGE`] tells it,
    /// and nobody else, what it does.
    pub(crate) async fn hear_help(&mut self, mobile: Serial, text: &str) {
        if !npcs::says(text, "help") {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let near = self
            .world
            .mobiles_in_range(me.facet, me.pos, HELP_RANGE)
            .into_iter()
            .filter_map(|other| {
                let role = npcs::rule_of(&self.world, &self.config.npcs, other)?.role?;
                let at = self.world.mobile_snapshot(other).ok()?.pos;
                Some((at.chebyshev_distance(me.pos), other, role))
            })
            .min_by_key(|&(distance, other, _)| (distance, other));
        if let (Some((_, other, role)), Some(&session)) =
            (near, self.serial_to_session.get(&mobile))
        {
            self.say_to(session, other, offers(role)).await;
        }
    }
}
