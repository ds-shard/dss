//! The witch's miasma on Rafdonia (RFC-0033 §1): a player standing in a grey cell sees the
//! world dimmed.
//!
//! The island ([`uo_data::RafdoniaTerrain`]) says how thick the miasma is over each 8x8 cell;
//! from [`MIASMA_GREY_THRESHOLD`] up the cell is grey. Whether a player is in the grey is read
//! from the island and where it stands, never stored in the world, so nothing here is saved
//! or logged (like the sky, RFC-0024 §2).
//!
//! The dimming rides on the global light `0x4F`: in the grey a player sees at least
//! [`MIASMA_LIGHT`], whatever the hour. ClassicUO draws `max(personal, 32 - global)`, so a
//! personal light `0x4E` can only brighten; on entering the grey the shard puts the player's
//! personal light back to 0, so nothing it carries lifts the gloom. The grey colour filter
//! itself needs a client-side filter and a packet of its own (a follow-up with
//! `notatree-cuo`); stock clients see only the dimming.

use uo_data::BlockPos;
pub(crate) use uo_data::rafdonia::MIASMA_GREY_THRESHOLD;
use uo_ecsr::MobileSnapshot;
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{Facet, Point3D};

use crate::config::ShardConfig;
use crate::state::ShardState;

/// The darkest the global light gets kept in the grey: a dusk at noon, still short of a
/// dungeon's [`crate::sky::DUNGEON_LIGHT`].
pub(crate) const MIASMA_LIGHT: u8 = 20;

/// Whether `pos` of `facet` lies in a grey cell of the island the shard runs, if any. The
/// island is mounted on facet 0 ([`Facet::Felucca`]).
pub(crate) fn grey_at(config: &ShardConfig, facet: Facet, pos: Point3D) -> bool {
    config.rafdonia.as_ref().is_some_and(|island| {
        facet == Facet::Felucca
            && island.cell_miasma(BlockPos::of_tile(pos.x, pos.y)) >= MIASMA_GREY_THRESHOLD
    })
}

/// The global light a player sees: `level` dimmed to at least [`MIASMA_LIGHT`] in the grey.
pub(crate) fn dim(level: u8, grey: bool) -> u8 {
    if grey { level.max(MIASMA_LIGHT) } else { level }
}

impl ShardState {
    /// Notes whether `snapshot` stands in the grey for `session` and, when it has just walked
    /// in, puts its personal light back to 0. Returns whether it is in the grey.
    /// Players protected by a Miasma Antidote (RFC-0033 §7 front 15) are shielded from dimming
    /// while `self.tick < until_tick`.
    pub(crate) async fn note_miasma(
        &mut self,
        session: SessionId,
        snapshot: &MobileSnapshot,
    ) -> bool {
        let protected = self.has_miasma_protection(snapshot.serial, self.tick);
        let grey = !protected && grey_at(&self.config, snapshot.facet, snapshot.pos);
        let Some(state) = self.sessions.get_mut(&session) else {
            return grey;
        };
        let entered = grey && !state.grey;
        state.grey = grey;
        if entered {
            self.send_packet(
                session,
                ServerPacket::PersonalLight {
                    serial: snapshot.serial,
                    level: 0,
                },
            )
            .await;
        }
        grey
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grey_dims_but_never_brightens() {
        assert_eq!(dim(0, false), 0);
        assert_eq!(dim(0, true), MIASMA_LIGHT);
        assert_eq!(dim(26, true), 26, "a darker light stays");
        const { assert!(MIASMA_LIGHT < crate::sky::DUNGEON_LIGHT) };
    }

    #[test]
    fn without_an_island_nothing_is_grey() {
        let config = ShardConfig::default();
        assert!(!grey_at(&config, Facet::Felucca, Point3D::new(10, 10, 0)));
    }
}
