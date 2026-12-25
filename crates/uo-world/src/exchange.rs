//! Rafdonia's Exchange House NPC (RFC-0033 §3.1, §7 front 6): converts `MagicStone` stacks in
//! a speaker's backpack into gold coins through logged [`GameCommand::Sell`] commands.
//!
//! Stone exchange rates follow RFC-0033 §3.1:
//! - Grade 9: 20 gold per stone
//! - Grade 8: 100 gold per stone
//! - Grade 7: 500 gold per stone
//!
//! Other grades are not exchanged (`None`). All mutations go through logged `GameCommand`s
//! (`DefineItemType` when gold is not yet defined, and `Sell` for the atomic swap).

use std::collections::BTreeSet;

use tracing::warn;
use uo_ecsr::{EcsrWorld, GameCommand, MAX_STACK, NewStack, SnapshotComponent, UnitsTaken};
use uo_types::{Point3D, Serial};

use crate::containers;
use crate::loot::{GOLD, gold_coin};
use crate::npcs::{self, NpcRole};
use crate::state::ShardState;
use crate::weight;
use crate::words::{self, Word};

/// How near an `ExchangeBroker` a player must stand to exchange stones.
pub(crate) const EXCHANGE_RANGE: u16 = 4;

/// Gold awarded per magic stone of `grade` (RFC-0033 §3.1), or `None` for grades without an
/// exchange rate.
#[must_use]
pub(crate) const fn gold_for_grade(grade: u8) -> Option<u32> {
    match grade {
        9 => Some(20),
        8 => Some(100),
        7 => Some(500),
        _ => None,
    }
}

/// Reads the `MagicStone` grade of `item` from its prefab definition, if `item` is a magic
/// stone.
pub(crate) fn stone_grade(world: &EcsrWorld, item: Serial) -> Option<u8> {
    if !world.is_magic_stone(item) {
        return None;
    }
    let stack = world.item_stack(item).ok()?;
    let item_type = stack.item_type.as_deref()?;
    world
        .prefab_definition(item_type)?
        .into_iter()
        .find_map(|component| match component {
            SnapshotComponent::MagicStone(stone) => Some(stone.grade),
            _ => None,
        })
}

/// Splits `gold` into stacks that each fit inside [`MAX_STACK`].
pub(crate) fn gold_stacks(mut gold: u32, at: Point3D) -> Vec<NewStack> {
    let mut stacks = Vec::new();
    let max = u32::from(MAX_STACK);
    while gold > 0 {
        let take = gold.min(max);
        let amount = u16::try_from(take).unwrap_or(MAX_STACK);
        stacks.push(NewStack {
            item_type: GOLD.to_string(),
            amount,
            at,
        });
        gold -= take;
    }
    stacks
}

/// How an order to exchange may name what is exchanged, as [`words::plain`] writes it.
const STONES: &[&str] = &[
    "pedra", "pedras", "magica", "magicas", "ouro", "stone", "stones", "magic", "gold", "for",
];

impl ShardState {
    /// Handles `"trocar"` spoken within [`EXCHANGE_RANGE`] tiles of an
    /// [`NpcRole::ExchangeBroker`]: converts exchangeable `MagicStone` stacks in the speaker's
    /// backpack into gold coins via a single logged [`GameCommand::Sell`]. Asked about it, the
    /// broker only says what it would give.
    pub(crate) async fn hear_exchange(&mut self, mobile: Serial, text: &str) {
        if !words::says(text, Word::Exchange) {
            return;
        }
        if self.world.dead(mobile).is_some() || self.world.downed(mobile).is_some() {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let Some(&broker) = npcs::near(
            &self.world,
            &self.config.npcs,
            NpcRole::ExchangeBroker,
            me.facet,
            me.pos,
            EXCHANGE_RANGE,
        )
        .first() else {
            return;
        };
        let Some(pack) = self.worn_backpack(mobile) else {
            self.npc_say(broker, "Thou hast no backpack to hold thy gold.")
                .await;
            return;
        };

        let mut sold = Vec::new();
        let mut touched = Vec::new();
        let mut total_stones: u32 = 0;
        let mut total_gold: u32 = 0;
        for (pile, units) in weight::stone_piles(&self.world, pack) {
            let Some(rate) = stone_grade(&self.world, pile).and_then(gold_for_grade) else {
                continue;
            };
            sold.push(UnitsTaken {
                pile,
                amount: units,
            });
            if let Ok(contained) = self.world.contained_item(pile) {
                touched.push((pile, contained.container));
            }
            total_stones = total_stones.saturating_add(u32::from(units));
            total_gold = total_gold.saturating_add(u32::from(units).saturating_mul(rate));
        }
        if sold.is_empty() || total_gold == 0 {
            self.npc_say(broker, "Thou hast no magic stones to exchange.")
                .await;
            return;
        }
        let plural = if total_stones == 1 { "" } else { "s" };
        // It takes every stone at once: only a line that says nothing else is the order for it.
        if words::asks(text) || !words::only_says(text, Word::Exchange, STONES) {
            let offer = format!(
                "I give {total_gold} gold for thy {total_stones} magic stone{plural}. Say \
                 \"exchange\"."
            );
            self.npc_say(broker, &offer).await;
            return;
        }

        if !self.world.is_item_type(GOLD) {
            let coin = gold_coin();
            if let Err(err) = self.apply_command(GameCommand::DefineItemType {
                item_type: coin.item_type,
                name: coin.name,
                graphic: coin.graphic,
                hue: coin.hue,
                weight: coin.weight,
            }) {
                warn!(%broker, ?err, "could not define gold coin for exchange");
                return;
            }
        }

        let before: BTreeSet<Serial> = self
            .world
            .items_in_container(pack)
            .unwrap_or_default()
            .into_iter()
            .collect();
        let spot = Serial::new(mobile.raw() ^ (self.tick as u32));
        let at = containers::gump_of(containers::BACKPACK)
            .map_or(Point3D::new(44, 65, 0), |gump| gump.default_spot(spot));
        let paid = gold_stacks(total_gold, at);
        if let Err(err) = self.apply_command(GameCommand::Sell {
            seller: mobile,
            vendor: broker,
            sold,
            into: pack,
            paid,
        }) {
            warn!(%mobile, %broker, ?err, "magic stone exchange failed");
            return;
        }

        self.show_units_used(&touched).await;
        let new_gold: Vec<Serial> = self
            .world
            .items_in_container(pack)
            .unwrap_or_default()
            .into_iter()
            .filter(|item| !before.contains(item))
            .collect();
        for item in new_gold {
            self.show_in_container(pack, item).await;
        }
        if let Some(&session) = self.serial_to_session.get(&mobile) {
            self.send_status(session, mobile, mobile).await;
        }
        self.npc_say(
            broker,
            &format!("I exchange {total_stones} magic stone{plural} for {total_gold} gold."),
        )
        .await;
    }
}
