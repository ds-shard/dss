//! Getting knockout charges back in Rafdonia (RFC-0033 §6.2): a free rest at an inn, or the
//! temple's fee in magic stones. Both end in a logged `RecoverKnockoutCharge`; a rest being
//! taken is world state (`uo_ecsr`'s `InnRest`), so neither a restart nor a lost connection takes
//! away what was rested: only the explorer who walks off or falls loses it. The temple also takes
//! an absorbed essence out, and destroys it, for a fee of its own (RFC-0043 §1, a logged
//! `RemoveEssence`).
//!
//! The rest's length, the ranges and the priest's words are provisional (Clara, 2026-12-20,
//! and RFC-0043); the fee is hers (`uo_ecsr::temple_fee`).

use uo_ecsr::{GameCommand, InnRest, MobileSnapshot};
use uo_types::Serial;

use crate::essences::color_name;
use crate::guide;
use crate::npcs::{self, NpcRole};
use crate::state::ShardState;
use crate::words::{self, Word};

/// How long an explorer rests by the innkeeper for one charge: one in-game day, 2 real hours
/// at 20 Hz (RFC-0033 §6.2's example). Provisional.
pub(crate) const INN_REST_TICKS: u64 = 144_000;
/// How near the innkeeper or the priest an explorer must be.
pub(crate) const INN_TEMPLE_RANGE: u16 = 4;
/// What an order to recover may name, as `words::plain` writes it.
const SOUL: &[&str] = &["alma", "soul"];

impl ShardState {
    /// "recuperar" or "remover" said by an explorer near a priest.
    pub(crate) async fn hear_priest(&mut self, explorer: Serial, text: &str) {
        let recover = words::says(text, Word::Recover);
        if !(recover || words::says(text, Word::Remove)) || !self.world.is_explorer(explorer) {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(explorer) else {
            return;
        };
        if npcs::near(
            &self.world,
            &self.config.npcs,
            NpcRole::Priest,
            me.facet,
            me.pos,
            INN_TEMPLE_RANGE,
        )
        .is_empty()
        {
            return;
        }
        if recover {
            // "Preciso recuperar o fôlego" is no order for it.
            let orders = words::orders(text, Word::Recover, SOUL);
            self.recover_at_temple(explorer, orders).await;
        } else {
            let slot = slot_said(text).filter(|_| !words::asks(text));
            self.remove_at_temple(explorer, slot).await;
        }
    }

    /// The priest takes out the essence `explorer` holds in `slot`, the number it casts it by,
    /// and destroys it (RFC-0043 §1). With no number it only says the fee and what can be
    /// taken, so nobody loses an essence by a chance word; short of the fee, it says the fee.
    async fn remove_at_temple(&mut self, explorer: Serial, slot: Option<usize>) {
        let (Ok(progress), Ok(held)) = (
            self.world.explorer_progress(explorer),
            self.world.held_essences(explorer),
        ) else {
            return;
        };
        if held.is_empty() {
            self.tell_mobile(explorer, "The priest finds no essence in you.")
                .await;
            return;
        }
        // Two of one color are told apart by grade.
        let look = |essence| {
            let props = self.world.essence_props(essence);
            props.map_or_else(
                || "strange essence".to_string(),
                |props| {
                    format!(
                        "{} essence of grade {}",
                        color_name(props.color),
                        props.grade
                    )
                },
            )
        };
        let fee = uo_ecsr::temple_fee(progress.essences_removed);
        let Some(slot) = slot else {
            let choices: Vec<String> = held
                .iter()
                .enumerate()
                .map(|(slot, &(essence, _))| format!("\"remove {slot}\" for the {}", look(essence)))
                .collect();
            let text = format!(
                "The temple asks {fee} magic stones to take an essence out of you, and it is \
                 destroyed. Say {}.",
                choices.join(", ")
            );
            self.tell_mobile(explorer, &text).await;
            return;
        };
        let Some(&(essence, _)) = held.get(slot) else {
            self.tell_mobile(explorer, "You hold no essence in that slot.")
                .await;
            return;
        };
        let look = look(essence);
        let stones = self.stones_for(explorer, fee);
        if stones.amount < fee {
            self.tell_mobile(
                explorer,
                &format!("The temple asks {fee} magic stones to take an essence out of you."),
            )
            .await;
            return;
        }
        if self
            .apply_command(GameCommand::RemoveEssence {
                explorer,
                essence,
                temple_fee: fee,
                paid: stones.paid.clone(),
            })
            .is_ok()
        {
            self.show_stones_paid(explorer, &stones).await;
            self.tell_mobile(
                explorer,
                &format!("You pay {fee} magic stones. The {look} leaves you and is destroyed."),
            )
            .await;
            self.change_size(explorer).await;
        }
    }

    /// The priest gives a charge back: with every charge, `explorer` hears so; if it `orders`
    /// it and has the fee in magic stones, they are taken; otherwise it hears the fee.
    async fn recover_at_temple(&mut self, explorer: Serial, orders: bool) {
        let Ok(progress) = self.world.explorer_progress(explorer) else {
            return;
        };
        if progress.knockout_charges >= progress.knockout_max {
            self.tell_mobile(explorer, "The priest says your soul is whole.")
                .await;
            return;
        }
        let fee = uo_ecsr::temple_fee(progress.temple_recoveries);
        let stones = self.stones_for(explorer, fee);
        if stones.amount < fee || !orders {
            self.tell_mobile(
                explorer,
                &format!("The temple asks {fee} magic stones to mend your soul. Say \"recover\"."),
            )
            .await;
            return;
        }
        if self
            .apply_command(GameCommand::RecoverKnockoutCharge {
                mobile: explorer,
                cost_stones: fee,
                paid: stones.paid.clone(),
            })
            .is_ok()
        {
            self.show_stones_paid(explorer, &stones).await;
            self.tell_mobile(
                explorer,
                &format!("You pay {fee} magic stones and can survive one more fall."),
            )
            .await;
        }
    }

    /// "rest" said by an explorer near an innkeeper, short of a charge: it begins to rest.
    pub(crate) async fn hear_innkeeper(&mut self, explorer: Serial, text: &str) {
        if !words::says(text, Word::Rest) || !self.world.is_explorer(explorer) {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(explorer) else {
            return;
        };
        if !self.by_an_innkeeper(&me) {
            return;
        }
        if let Some(rest) = self.world.inn_rest(explorer) {
            let left = self.rest_left(rest);
            self.tell_mobile(explorer, &format!("You are resting already: {left} to go."))
                .await;
            return;
        }
        let full = self
            .world
            .explorer_progress(explorer)
            .is_ok_and(|p| p.knockout_charges >= p.knockout_max);
        if full {
            self.tell_mobile(explorer, "You are well rested already.")
                .await;
            return;
        }
        let begin = GameCommand::SetResting {
            explorer,
            resting: true,
        };
        if self.apply_command(begin).is_ok() {
            self.tell_mobile(explorer, "You take a room and begin to rest.")
                .await;
        }
    }

    /// Whether `me` stands near an innkeeper.
    fn by_an_innkeeper(&self, me: &MobileSnapshot) -> bool {
        let (facet, pos) = (me.facet, me.pos);
        let role = NpcRole::Innkeeper;
        let near = npcs::near(
            &self.world,
            &self.config.npcs,
            role,
            facet,
            pos,
            INN_TEMPLE_RANGE,
        );
        !near.is_empty()
    }

    /// How long `rest` still takes, in the words a player reads.
    fn rest_left(&self, rest: InnRest) -> String {
        let rested = rest.rested_by(self.tick.saturating_add(1));
        guide::minutes(INN_REST_TICKS.saturating_sub(rested))
    }

    /// Tells `explorer`, who has just come into the world, of the rest that waited for it.
    pub(crate) async fn go_on_resting(&self, explorer: Serial) {
        if let Some(rest) = self.world.inn_rest(explorer)
            && let Ok(me) = self.world.mobile_snapshot(explorer)
            && self.by_an_innkeeper(&me)
        {
            let left = self.rest_left(rest);
            self.tell_mobile(
                explorer,
                &format!("You go on with your rest: {left} to go."),
            )
            .await;
        }
    }

    /// Finishes the rests whose day is over and ends those whose explorer walked off or fell. One
    /// who logged out rests on when it comes back.
    pub(crate) async fn run_rests(&mut self) {
        let now = self.tick.saturating_add(1);
        for (explorer, rest) in self.world.resting() {
            if rest.since_tick.is_none() {
                continue;
            }
            let fallen =
                self.world.downed(explorer).is_some() || self.world.dead(explorer).is_some();
            let me = self.world.mobile_snapshot(explorer);
            let stays = !fallen && me.is_ok_and(|me| self.by_an_innkeeper(&me));
            if stays && rest.rested_by(now) < INN_REST_TICKS {
                continue;
            }
            let _ = self.apply_command(GameCommand::SetResting {
                explorer,
                resting: false,
            });
            if !stays {
                self.tell_mobile(explorer, "You leave the inn before you are rested.")
                    .await;
                continue;
            }
            if self
                .apply_command(GameCommand::RecoverKnockoutCharge {
                    mobile: explorer,
                    cost_stones: 0,
                    paid: Vec::new(),
                })
                .is_ok()
            {
                self.tell_mobile(explorer, "You wake rested and can survive one more fall.")
                    .await;
            }
        }
    }
}

/// The number said right after "remover", as in "quero remover 0": any other number in the line
/// names no essence.
fn slot_said(text: &str) -> Option<usize> {
    words::said_after(text, Word::Remove)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_number_right_after_remove_names_an_essence() {
        assert_eq!(slot_said("remover 0"), Some(0));
        assert_eq!(slot_said("Quero REMOVER 3, padre!"), Some(3));
        assert_eq!(slot_said("remove 0"), Some(0));
        assert_eq!(slot_said("Please REMOVE 12, father!"), Some(12));
        for said in [
            "remove",
            "in 1 hour I will remove my armor",
            "remove my 2 rings",
            "remove the 2nd",
            "remove -1",
            "0 remove",
        ] {
            assert_eq!(slot_said(said), None, "{said}");
        }
    }
}
