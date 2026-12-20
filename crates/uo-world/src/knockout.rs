//! Explorers fall instead of dying (RFC-0033 §6): who is enlisted, and what the players see
//! when one is knocked out or falls for good. The rule itself is the `Strike` executor's
//! (`command.rs`), so a replay applies it from the log.

use uo_ecsr::{GameCommand, MobileSnapshot};
use uo_types::Serial;

use crate::bodies;
use crate::state::ShardState;

impl ShardState {
    /// Enlists `mobile` as an explorer when the shard plays by RFC-0033 §6
    /// ([`crate::ShardConfig::explorers`]) and it is not one yet; a ghost or a mobile dead for
    /// good is left as it is.
    pub(crate) fn enlist_explorer(&mut self, mobile: Serial) {
        if !self.config.explorers
            || self.world.is_explorer(mobile)
            || self.world.dead(mobile).is_some()
        {
            return;
        }
        let _ = self.apply_command(GameCommand::EnlistExplorer { mobile });
    }

    /// What everyone sees when a blow knocks the explorer `struck` out: it groans and drops,
    /// shows no hits, and its player hears how many falls it has left.
    pub(crate) async fn knocked_out(&self, struck: &MobileSnapshot) {
        let roll = crate::creatures::mix(u64::from(struck.serial.raw()) ^ self.tick);
        if let Some(sound) = bodies::death_sound(struck.body, roll) {
            self.play_sound(struck, sound).await;
        }
        self.animate(struck, bodies::hurt(struck.body)).await;
        self.announce_hits(struck).await;
        let charges = self
            .world
            .explorer_progress(struck.serial)
            .map(|progress| progress.knockout_charges)
            .unwrap_or_default();
        let text = match charges {
            0 => "You are knocked out. One more fall will be your last.".to_string(),
            1 => "You are knocked out. You can survive one more fall.".to_string(),
            n => format!("You are knocked out. You can survive {n} more falls."),
        };
        self.tell_mobile(struck.serial, &text).await;
    }

    /// Tells the player of `fallen` that it is dead for good, when it is (RFC-0033 §6.3).
    pub(crate) async fn tell_if_dead_for_good(&self, fallen: Serial) {
        if self.world.permadead(fallen).is_some() {
            self.tell_mobile(
                fallen,
                "You have fallen for the last time. This explorer is gone for good.",
            )
            .await;
        }
    }
}
