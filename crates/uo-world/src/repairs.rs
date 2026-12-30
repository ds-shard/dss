//! The blacksmith (RFC-0043 §4): a player says "consertar" near one and picks a piece of metal gear
//! it wears or carries. The blacksmith names its price and waits: picking the same piece again
//! accepts it, and all the integrity the piece lost comes back for magic stones, as one logged
//! `RepairGear`. Gear that wore to nothing is gone, and no smith brings it back.
//!
//! The price hangs on the piece, so the word alone cannot tell it, as it does for whoever takes a
//! [`Want`](crate::requests::Want): whatever is said, nothing is taken before the price was heard.
//!
//! The word, the range and the price (`uo_ecsr::repair_fee`) are provisional.

use uo_ecsr::{EconomyCmd, GameCommand};
use uo_net::SessionId;
use uo_protocol::TargetFlags;
use uo_types::Serial;

use crate::ledger::EconomyLedger;
use crate::requests::Request;
use crate::state::ShardState;
use crate::targeting::{Picked, Purpose};

/// How near the blacksmith a player must be, to ask and to hand the gear over.
pub(crate) const BLACKSMITH_RANGE: u16 = 4;

/// What a blacksmith asked, in magic stones, to mend a piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Quote {
    item: Serial,
    fee: u32,
}

impl ShardState {
    /// A blacksmith asks what to mend, with a target cursor.
    pub(crate) async fn ask_what_to_mend(&mut self, session: SessionId) {
        self.ask_target(
            session,
            Purpose::Repair { quoted: None },
            TargetFlags::Neutral,
            false,
        )
        .await;
        self.system_message(session, "O que o ferreiro deve consertar?")
            .await;
    }

    /// The `0x6C` pick for [`Purpose::Repair`], `quoted` being the price the player was told last.
    pub(crate) async fn repair_target(
        &mut self,
        session: SessionId,
        quoted: Option<Quote>,
        picked: Picked,
    ) {
        let Some(&mobile) = self.session_to_serial.get(&session) else {
            return;
        };
        let answer = match picked {
            _ if self.still_does(mobile, &Request::Repair, None).is_none() => {
                "O ferreiro não alcança a peça daí.".to_string()
            }
            Picked::Object(item) if self.carries(mobile, item) && self.in_bank(item).is_none() => {
                if !self.usable_outside_trade(session, item).await {
                    return;
                }
                self.mend(session, mobile, item, quoted).await
            }
            _ => "O ferreiro só conserta o que você veste ou carrega.".to_string(),
        };
        self.system_message(session, &answer).await;
    }

    /// Mends `item` for `mobile`, which carries it, if it can, has the stones and accepted the
    /// price: when `quoted` is not what it costs now, the blacksmith names that and asks again.
    /// Returns what the blacksmith answers.
    async fn mend(
        &mut self,
        session: SessionId,
        mobile: Serial,
        item: Serial,
        quoted: Option<Quote>,
    ) -> String {
        let fee = match self.world.metal_wear(item) {
            // Not metal, or plain gear, which has no material and never wears.
            None => return "O ferreiro não vê o que consertar aí.".to_string(),
            Some(0) => return "Isso não precisa de conserto.".to_string(),
            Some(lost) => uo_ecsr::repair_fee(lost),
        };
        let price = match fee {
            1 => "1 pedra mágica".to_string(),
            _ => format!("{fee} pedras mágicas"),
        };
        let stones = self.ledger().stones_for(mobile, fee);
        if stones.amount < fee {
            return format!(
                "O ferreiro pede {price} para consertar isso, e você não tem o bastante."
            );
        }
        let name = self
            .world
            .entity_name(item)
            .unwrap_or_else(|| "a peça".to_string());
        let quote = Quote { item, fee };
        if quoted != Some(quote) {
            let quoted = Some(quote);
            self.ask_target(
                session,
                Purpose::Repair { quoted },
                TargetFlags::Neutral,
                false,
            )
            .await;
            return format!(
                "O ferreiro pede {price} para consertar {name}. Escolha a mesma peça de novo para \
                 aceitar."
            );
        }
        let repair = GameCommand::Economy(EconomyCmd::RepairGear {
            mobile,
            item,
            cost_stones: fee,
            paid: stones.paid.clone(),
        });
        if self.apply_command(repair).is_err() {
            return "O ferreiro não consegue consertar isso agora.".to_string();
        }
        // With what is left of each pile goes the status, whose damage and armor count the gear.
        self.show_stones_paid(mobile, &stones).await;
        format!("Você paga {price}, e {name} sai da forja sem um arranhão.")
    }
}
