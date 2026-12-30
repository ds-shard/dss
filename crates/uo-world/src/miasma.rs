//! The witch's miasma on Rafdonia (RFC-0033 §1) and in the Labyrinth's flooded tunnels
//! (RFC-0040 §2): a player standing in the grey sees the world dimmed.
//!
//! The island ([`uo_data::RafdoniaTerrain`]) says how thick the miasma is over each 8x8 cell;
//! from [`MIASMA_GREY_THRESHOLD`] up the cell is grey. In a tunnel the floor's plan says it
//! ([`EcsrWorld::is_flooded`]). Whether a player is in the grey is read from them and where it
//! stands, never stored, so nothing here is saved or logged (like the sky, RFC-0024 §2).
//!
//! The dimming rides on the global light `0x4F`: in the grey a player sees at least
//! [`MIASMA_LIGHT`], whatever the hour. ClassicUO draws `max(personal, 32 - global)`, so a
//! personal light `0x4E` can only brighten; on entering the grey the shard puts the player's
//! personal light back to that of the place ([`personal_light`]), so nothing else it carries lifts
//! the gloom. The light of the Labyrinth's floors is too faint to: it only keeps their night from
//! being darker still.
//!
//! The grey itself is drawn by the client: a session that negotiated
//! [`Capabilities::MIASMA_GREY`] is told of every change with [`ServerPacket::MiasmaGrey`]
//! (RFC-0017 §3). It starts out of the grey, so a player who logs in outside it is told nothing.
//! Every other client sees only the dimming.

use uo_data::BlockPos;
pub(crate) use uo_data::rafdonia::MIASMA_GREY_THRESHOLD;
use uo_ecsr::{EcsrWorld, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{Capabilities, Facet, Point3D, Serial};

use crate::alchemy::is_shielded;
use crate::config::ShardConfig;
use crate::sky::personal_light;
use crate::state::ShardState;

/// The darkest the global light gets kept in the grey: a dusk at noon, darker than
/// any night ([`crate::sky::NIGHT_LIGHT`]).
pub(crate) const MIASMA_LIGHT: u8 = 20;

/// Whether `pos` of `facet` lies in a grey cell of the island the shard runs, if any, or in a
/// flooded tunnel. The island is mounted on facet 0 ([`Facet::Felucca`]).
pub(crate) fn grey_at(config: &ShardConfig, world: &EcsrWorld, facet: Facet, pos: Point3D) -> bool {
    let on_the_island = config.rafdonia.as_ref().is_some_and(|island| {
        facet == Facet::Felucca
            && island.cell_miasma(BlockPos::of_tile(pos.x, pos.y)) >= MIASMA_GREY_THRESHOLD
    });
    on_the_island || world.is_flooded(facet, pos)
}

/// Whether the grey dims what `who` sees, standing at `pos` of `facet`: it does not when an
/// antidote shields it.
pub(crate) fn greys(
    config: &ShardConfig,
    world: &EcsrWorld,
    tick: u64,
    who: Serial,
    (facet, pos): (Facet, Point3D),
) -> bool {
    !is_shielded(world, who, tick) && grey_at(config, world, facet, pos)
}

/// The global light a player sees: `level` dimmed to at least [`MIASMA_LIGHT`] in the grey.
pub(crate) fn dim(level: u8, grey: bool) -> u8 {
    if grey { level.max(MIASMA_LIGHT) } else { level }
}

impl ShardState {
    /// Notes whether `snapshot` stands in the grey for `session`, tells the client when that
    /// changed and, when it has just walked in, puts its personal light back to the place's. Returns
    /// whether it is in the grey.
    /// Players protected by a Miasma Antidote (RFC-0033 §7 front 15) are shielded from dimming
    /// while `self.tick < until_tick`.
    pub(crate) async fn note_miasma(
        &mut self,
        session: SessionId,
        snapshot: &MobileSnapshot,
    ) -> bool {
        let grey = greys(
            &self.config,
            &self.world,
            self.tick,
            snapshot.serial,
            (snapshot.facet, snapshot.pos),
        );
        let Some(state) = self.sessions.get_mut(&session) else {
            return grey;
        };
        let changed = grey != state.grey;
        state.grey = grey;
        // A client with no global light yet is just entering the world, which told it its
        // personal light already.
        if changed && grey && state.light.is_some() {
            let personal = personal_light(snapshot.facet);
            state.personal_light = personal;
            self.send_personal_light(session, snapshot.serial, personal)
                .await;
        }
        if changed {
            self.tell_miasma(session).await;
        }
        grey
    }

    /// Tells `session` whether its player stands in the grey, if it negotiated
    /// [`Capabilities::MIASMA_GREY`].
    pub(crate) async fn tell_miasma(&self, session: SessionId) {
        if let Some(state) = self.sessions.get(&session)
            && state.capabilities.contains(Capabilities::MIASMA_GREY)
        {
            let grey = state.grey;
            self.send_packet(session, ServerPacket::MiasmaGrey { grey })
                .await;
        }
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
        const { assert!(MIASMA_LIGHT > crate::sky::NIGHT_LIGHT) };
        let carried = crate::sky::darkness(MIASMA_LIGHT, crate::sky::FLOOR_PERSONAL_LIGHT);
        assert_eq!(carried, MIASMA_LIGHT, "a floor's light does not lift it");
    }

    #[test]
    fn without_an_island_nothing_is_grey() {
        let config = ShardConfig::default();
        let world = EcsrWorld::new();
        let at = Point3D::new(10, 10, 0);
        assert!(!grey_at(&config, &world, Facet::Felucca, at));
    }
}
