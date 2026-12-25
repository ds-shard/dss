//! The blacksmith (RFC-0043 §4): a player says "repair" near one and picks a piece of metal gear
//! it wears or carries, and all the integrity it lost comes back for magic stones, as one logged
//! `RepairGear`. Gear that wore to nothing is gone, and no smith brings it back.
//!
//! The word, the range and the price (`uo_ecsr::repair_fee`) are provisional.

use uo_ecsr::GameCommand;
use uo_net::SessionId;
use uo_protocol::TargetFlags;
use uo_types::Serial;

use crate::npcs::{self, NpcRole};
use crate::state::ShardState;
use crate::targeting::{Picked, Purpose};
use crate::words::{self, Word};

/// How near the blacksmith a player must be, to ask and to hand the gear over.
pub(crate) const BLACKSMITH_RANGE: u16 = 4;

impl ShardState {
    /// "consertar" said near a blacksmith: it asks what to mend, with a target cursor.
    pub(crate) async fn hear_blacksmith(&mut self, session: SessionId, mobile: Serial, text: &str) {
        if !words::says(text, Word::Repair) || !self.by_a_blacksmith(mobile) {
            return;
        }
        self.ask_target(session, Purpose::Repair, TargetFlags::Neutral, false)
            .await;
        self.system_message(session, "What would you have the blacksmith mend?")
            .await;
    }

    /// The `0x6C` pick for [`Purpose::Repair`].
    pub(crate) async fn repair_target(&mut self, session: SessionId, picked: Picked) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        let answer = match picked {
            _ if !self.by_a_blacksmith(mobile) => {
                "The blacksmith cannot take it from you there.".to_string()
            }
            Picked::Object(item) if self.carries(mobile, item) && self.in_bank(item).is_none() => {
                if !self.usable_outside_trade(session, item).await {
                    return;
                }
                self.mend(mobile, item).await
            }
            _ => "The blacksmith mends only what you wear or carry.".to_string(),
        };
        self.system_message(session, &answer).await;
    }

    /// Mends `item` for `mobile`, which carries it, if it can and has the stones. Returns what
    /// the blacksmith answers.
    async fn mend(&mut self, mobile: Serial, item: Serial) -> String {
        let fee = match self.world.metal_wear(item) {
            // Not metal, or plain gear, which has no material and never wears.
            None => return "The blacksmith finds nothing to mend there.".to_string(),
            Some(0) => return "That needs no mending.".to_string(),
            Some(lost) => uo_ecsr::repair_fee(lost),
        };
        let price = match fee {
            1 => "1 magic stone".to_string(),
            _ => format!("{fee} magic stones"),
        };
        let stones = self.stones_for(mobile, fee);
        if stones.amount < fee {
            return format!("The blacksmith asks {price} to mend that.");
        }
        let name = self
            .world
            .entity_name(item)
            .unwrap_or_else(|| "gear".to_string());
        let repair = GameCommand::RepairGear {
            mobile,
            item,
            cost_stones: fee,
            paid: stones.paid.clone(),
        };
        if self.apply_command(repair).is_err() {
            return "The blacksmith cannot mend that now.".to_string();
        }
        // With what is left of each pile goes the status, whose damage and armor count the gear.
        self.show_stones_paid(mobile, &stones).await;
        format!("You pay {price}, and your {name} is as good as new.")
    }

    /// Whether `mobile`, alive and on its feet, stands by a blacksmith.
    fn by_a_blacksmith(&self, mobile: Serial) -> bool {
        self.world.dead(mobile).is_none()
            && self.world.downed(mobile).is_none()
            && self.world.mobile_snapshot(mobile).is_ok_and(|me| {
                let role = NpcRole::Blacksmith;
                let npcs = &self.config.npcs;
                !npcs::near(&self.world, npcs, role, me.facet, me.pos, BLACKSMITH_RANGE).is_empty()
            })
    }
}
