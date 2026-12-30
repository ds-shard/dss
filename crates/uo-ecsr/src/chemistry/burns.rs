//! Burns: what the heat of burning matter does to the bodies near it (RFC-0067, Emenda 4).
//!
//! One rule for every body, player or creature, whoever lit the fire. It takes its toll at the
//! same ticks as the air of a room, by the same command, and [`EcsrWorld::drain_pending_commands`]
//! keeps only the worse of the two for each body.

use std::collections::BTreeMap;

use uo_types::{Layer, Serial};

use super::{HEAT_REACH, heat_at};
use crate::command::{CombatCmd, GameCommand};
use crate::spatial::BODY_HEIGHT;
use crate::world::EcsrWorld;
use crate::world::systems::is_hazard_tick;

/// Heat that takes one hit from a bare body each time: a burning oak chest takes 5 on its tile and
/// 2 beside it.
const HEAT_PER_HIT: u32 = 50;

/// The most heat a body takes, however much burns around it: 10 hits each time, as in the worst
/// air, so that 100 hits last the 10 s that RFC-0067 gives to flee.
const MOST_HEAT: u32 = 10 * HEAT_PER_HIT;

/// How much of a body each part is, in thousandths (the "rule of nines" for burns, with the neck
/// and the hands apart), and where what covers it is worn.
const PARTS: [(u32, &[Layer]); 7] = [
    (80, &[Layer::Helm]),
    (10, &[Layer::Neck]),
    (130, &[Layer::Arms, Layer::Shirt, Layer::OuterTorso]),
    (50, &[Layer::Gloves]),
    (
        360,
        &[
            Layer::InnerTorso,
            Layer::Shirt,
            Layer::MiddleTorso,
            Layer::OuterTorso,
            Layer::Cloak,
        ],
    ),
    (300, &[Layer::Pants, Layer::OuterLegs, Layer::OuterTorso]),
    (70, &[Layer::Shoes]),
];

impl EcsrWorld {
    /// Queues the hits that whatever burns takes from the bodies near it, for the commands applied
    /// at `tick`, if that is a tick at which surroundings hurt. Changes nothing in the world.
    pub fn plan_burns(&self, tick: u64) {
        if !is_hazard_tick(tick) {
            return;
        }
        for (mobile, damage) in self.burns() {
            let hurt = GameCommand::Combat(CombatCmd::Hurt { mobile, damage });
            self.systems.plan(mobile, hurt);
        }
    }

    /// The hits that whatever burns now takes from each body, by serial. Heat reaches a body as it
    /// reaches matter: whole on the same tile, half on the next, but not on another storey.
    fn burns(&self) -> BTreeMap<Serial, u16> {
        let mut heat: BTreeMap<Serial, u32> = BTreeMap::new();
        for (facet, at, given_off) in self.burning_matter() {
            for mobile in self.grid.mobiles_in_range(facet, at, HEAT_REACH) {
                let Some((_, stands, _)) = self.stance(mobile) else {
                    continue;
                };
                if stands.z.abs_diff(at.z) < BODY_HEIGHT {
                    let reaches = heat_at(given_off, stands.chebyshev_distance(at));
                    *heat.entry(mobile).or_default() += reaches;
                }
            }
        }
        let hits = |(mobile, heat): (Serial, u32)| {
            if self.vitals_of(mobile).ok()?.hits == 0 {
                return None;
            }
            let felt = heat.min(MOST_HEAT) * self.bareness(mobile) / 1_000;
            let damage = u16::try_from(felt / HEAT_PER_HIT).ok()?;
            (damage > 0).then_some((mobile, damage))
        };
        heat.into_iter().filter_map(hits).collect()
    }

    /// How much of the heat around `mobile` gets to it through what it wears, in thousandths. Each
    /// thing worn shields the parts it covers as a container shields what it holds.
    fn bareness(&self, mobile: Serial) -> u32 {
        let worn = self.equipped_items(mobile).unwrap_or_default();
        let through = |&(part, layers): &(u32, &[Layer])| {
            let over = worn.iter().filter(|(_, layer)| layers.contains(layer));
            // In millionths of the body, for the sum to round once.
            over.fold(part * 1_000, |left, &(item, _)| {
                left * self.lets_through(item) / 1_000
            })
        };
        PARTS.iter().map(through).sum::<u32>() / 1_000
    }
}

#[cfg(test)]
mod tests;
