//! What somebody makes out, and what it sees only as a shape (RFC-0041 §2, `Senses`).
//!
//! How far things look like themselves follows from the light one has: all of the view by day,
//! and less at night or in the miasma's grey. Farther off somebody is a shape: where it is, how
//! big it is, how it moves and what it rides show, and who it is, what it wears and whether it
//! is an outlaw does not. The client is never sent what its player does not make out, and a mind
//! is not told it either.
//!
//! The body of who died is a shape too, to whoever did not make out who fell, until it comes near
//! enough to look: its name and its clothes are the dead one's.

use std::collections::BTreeSet;

use uo_ecsr::{CORPSE_GRAPHIC, EcsrWorld, MindTier, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{Facet, Notoriety, Point3D, Serial};

use crate::DEFAULT_AOI_RANGE;
use crate::config::ShardConfig;
use crate::field_of_view::Sight;
use crate::miasma::{dim, greys};
use crate::minds::DigestMobile;
use crate::sky::{darkness, global_light, personal_light};
use crate::spatial::SpatialQuery;
use crate::state::ShardState;

/// The colour of a shape: black, whatever it wears.
pub(crate) const SHAPE_HUE: u16 = 0x0001;
/// What a shape is called.
pub(crate) const SHAPE_NAME: &str = "a shape";
/// How many tiles past where somebody is no longer made out a client goes on showing who it already
/// was: whoever paces along the line does not flicker.
pub(crate) const KEPT_TILES: u16 = 2;
/// How a shape stands with the law, as its viewer is told: gray, for it cannot tell.
pub(crate) const SHAPE_NOTORIETY: Notoriety = Notoriety::CanBeAttacked;

/// How far, in tiles, somebody for whom it is as dark as the global light `light` ([`darkness`])
/// makes out who is there: 36 by day, 24 at night, 16 in the grey and 10 in the night of the
/// Labyrinth's floors (provisory 2x vision range).
pub(crate) const fn sharp_range(light: u8) -> u16 {
    DEFAULT_AOI_RANGE.saturating_sub(light as u16)
}

/// How far `viewer` makes out who is there at `tick`, standing at `pos` of `facet`.
pub(crate) fn sight_of(
    config: &ShardConfig,
    world: &EcsrWorld,
    tick: u64,
    viewer: Serial,
    (facet, pos): (Facet, Point3D),
) -> u16 {
    let grey = greys(config, world, tick, viewer, (facet, pos));
    let global = dim(global_light(config.sky, tick, facet, pos), grey);
    sharp_range(darkness(global, personal_light(facet)))
}

/// How far `mind` makes out who is there. One with no body, such as a crisis, has no eyes the dark
/// could dim.
pub(crate) fn sight_of_mind(
    config: &ShardConfig,
    world: &EcsrWorld,
    tick: u64,
    mind: Serial,
) -> u16 {
    world.mobile_snapshot(mind).map_or(u16::MAX, |body| {
        sight_of(config, world, tick, mind, (body.facet, body.pos))
    })
}

impl DigestMobile {
    /// What a mind whose sight is `sharp`, `away` tiles off, is told of the mobile of `seen`: of a
    /// shape, where it is and no more. A mind has neither pets nor a party to know in the dark.
    pub(crate) fn of(world: &EcsrWorld, seen: MobileSnapshot, away: u16, sharp: u16) -> Self {
        let made_out = away <= sharp;
        let mind = world.mind(seen.serial).ok().flatten();
        let mind = mind.filter(|_| made_out);
        Self {
            serial: seen.serial,
            name: if made_out {
                seen.name
            } else {
                SHAPE_NAME.to_string()
            },
            pos: seen.pos,
            prominent: mind.is_some_and(|mind| mind.tier == MindTier::Prominent),
            minded: mind.is_some(),
        }
    }
}

impl ShardState {
    /// Whether `viewer`, who sees `target`, makes out who it is. One always knows oneself, one's
    /// pets and one's party.
    pub(crate) fn makes_out(&self, viewer: Serial, target: &MobileSnapshot) -> bool {
        self.makes_out_at(viewer, target.serial, target.pos)
    }

    /// How far `viewer` makes out who is there: by the light its client shows, or, when it has
    /// none, by the light where it stands. So whoever changes a client's light tells it before it
    /// shows it anybody (`announce_move`).
    pub(crate) fn sharp_sight(&self, viewer: Serial) -> u16 {
        let session = self.serial_to_session.get(&viewer);
        let shown = session.and_then(|session| self.sessions.get(session)?.darkness());
        shown.map_or_else(
            || {
                let place = self.world.entity_placement(viewer);
                place.map_or(0, |place| {
                    sight_of(&self.config, &self.world, self.tick, viewer, place)
                })
            },
            sharp_range,
        )
    }

    /// [`Self::makes_out`], for a `target` at `at`.
    fn makes_out_at(&self, viewer: Serial, target: Serial, at: Point3D) -> bool {
        if viewer == target {
            return true;
        }
        if !self.is_shown(viewer, target) {
            return false;
        }
        let Some((sharp, away)) = self.sharp_toward(viewer, at) else {
            return false;
        };
        let kept = || {
            let session = self.serial_to_session.get(&viewer);
            away <= sharp.saturating_add(KEPT_TILES)
                && session.is_some_and(|&session| self.is_drawn_as_itself(session, target))
        };
        sharp >= DEFAULT_AOI_RANGE
            || away <= sharp
            || kept()
            || self.parties.together(viewer, target)
            || self.world.controlled_by(target) == Some(viewer)
    }

    /// Whether the player of `session`, `viewer`, makes out whose body `corpse` is, which lies at
    /// `at`. One that was made out stays so for as long as it is in view: a body does not change.
    fn makes_out_corpse(
        &self,
        session: SessionId,
        viewer: Serial,
        corpse: Serial,
        at: Point3D,
    ) -> bool {
        self.is_drawn_as_itself(session, corpse)
            || self
                .sharp_toward(viewer, at)
                .is_some_and(|(sharp, away)| sharp >= DEFAULT_AOI_RANGE || away <= sharp)
    }

    /// Whether `item` is the body of somebody the player of `session` does not make out: it reads
    /// neither the name nor the clothes, and is sent it as a shape.
    pub(crate) fn is_a_dark_corpse(&self, session: SessionId, item: Serial) -> bool {
        let Some(&viewer) = self.session_to_serial.get(&session) else {
            return false;
        };
        let lies = self.world.ground_item(item).ok();
        lies.is_some_and(|lies| {
            lies.graphic == CORPSE_GRAPHIC
                && !self.makes_out_corpse(session, viewer, item, lies.pos)
        })
    }

    /// `mobile` fell and left `corpse`: the player of `session`, if it made out who fell, knows
    /// whose body that is, however far off.
    pub(crate) fn note_whose_body(&mut self, session: SessionId, mobile: Serial, corpse: Serial) {
        let viewer = self.session_to_serial.get(&session);
        let saw = viewer.is_some_and(|&viewer| self.is_shown(viewer, mobile));
        if saw && self.is_drawn_as_itself(session, mobile) {
            self.note_shape(session, corpse, false);
        }
    }

    /// How far `viewer` makes out who is there toward `at`, and how far off that is, in tiles.
    /// `None` when a wall lets no sight through.
    fn sharp_toward(&self, viewer: Serial, at: Point3D) -> Option<(u16, u16)> {
        let place = self.world.entity_placement(viewer);
        let through = place.map_or(1_000, |(facet, pos)| {
            self.spatial().sight_between(facet, pos, at)
        });
        if through == 0 {
            return None;
        }
        let sharp = self.sharp_sight(viewer);
        let sharp = if through == 1_000 {
            sharp
        } else {
            u16::try_from(u32::from(sharp) * u32::from(through) / 1_000).unwrap_or(0)
        };
        let away = place.map_or(u16::MAX, |(_, pos)| pos.chebyshev_distance(at));
        Some((sharp, away))
    }

    /// What `viewer` calls `target`: its name, or [`SHAPE_NAME`] when it does not make it out.
    pub(crate) fn name_to(&self, viewer: Serial, target: &MobileSnapshot) -> String {
        if self.makes_out(viewer, target) {
            target.name.clone()
        } else {
            SHAPE_NAME.to_string()
        }
    }

    /// [`Self::name_to`] by serial, or nothing when `target` is unknown.
    pub(crate) fn name_as_seen(&self, viewer: Serial, target: Serial) -> String {
        let seen = self.world.mobile_snapshot(target);
        seen.map_or_else(|_| String::new(), |seen| self.name_to(viewer, &seen))
    }

    /// Names `speaker` in `message`, which it said, as `listener` knows it: whom one does not make
    /// out it does not know by voice either, and a voice from out of sight (`field_of_view.rs`)
    /// comes from nowhere the client could point at.
    pub(crate) fn name_speaker(
        &self,
        message: &mut ServerPacket,
        listener: Serial,
        speaker: &MobileSnapshot,
    ) {
        if let ServerPacket::UnicodeMessage {
            serial,
            graphic,
            name,
            ..
        } = message
        {
            *name = self.name_to(listener, speaker);
            if !self.is_shown(listener, speaker.serial) {
                (*serial, *graphic) = (Serial::MINUS_ONE, 0xFFFF);
            }
        }
    }

    /// How `mobile` stands with the law for the player of `session`, as far as it makes it out.
    pub(crate) fn notoriety_made_out(&self, session: SessionId, mobile: Serial) -> Notoriety {
        let viewer = self.session_to_serial.get(&session).copied();
        let made_out = viewer.is_none_or(|viewer| {
            let seen = self.world.mobile_snapshot(mobile);
            seen.map_or(true, |seen| self.makes_out(viewer, &seen))
        });
        if made_out {
            self.notoriety_for(viewer, mobile)
        } else {
            SHAPE_NOTORIETY
        }
    }

    /// Whether the client of `session` last drew `it`, a mobile or a body, as a shape.
    fn is_drawn_a_shape(&self, session: SessionId, it: Serial) -> bool {
        let state = self.sessions.get(&session);
        state.is_some_and(|state| state.shapes.contains(&it))
    }

    /// Whether the client of `session` last drew `it`, a mobile or a body in view, as it is.
    fn is_drawn_as_itself(&self, session: SessionId, it: Serial) -> bool {
        let state = self.sessions.get(&session);
        state.is_some_and(|state| state.made_out.contains(&it))
    }

    /// Notes how the client of `session` is told to draw `it`, a mobile or a body.
    pub(crate) fn note_shape(&mut self, session: SessionId, it: Serial, shape: bool) {
        if let Some(state) = self.sessions.get_mut(&session) {
            let (now, before) = if shape {
                (&mut state.shapes, &mut state.made_out)
            } else {
                (&mut state.made_out, &mut state.shapes)
            };
            now.insert(it);
            before.remove(&it);
        }
    }

    /// The client of `session` no longer draws `mobile`.
    pub(crate) fn forget_shape(&mut self, session: SessionId, mobile: Serial) {
        if let Some(state) = self.sessions.get_mut(&session) {
            state.shapes.remove(&mobile);
            state.made_out.remove(&mobile);
        }
    }

    /// Draws anew the bodies that the player of `session`, `viewer`, made out by coming near, and
    /// forgets how those were drawn that are no longer in its view.
    async fn look_at_corpses(&mut self, session: SessionId, viewer: Serial) {
        let Some(state) = self.sessions.get(&session) else {
            return;
        };
        let noted = state.shapes.iter().chain(&state.made_out);
        let corpses: Vec<Serial> = noted.copied().filter(|it| it.is_item()).collect();
        let place = self.world.entity_placement(viewer);
        for corpse in corpses {
            let lies = self.world.ground_item(corpse).ok();
            let lies = lies.filter(|lies| {
                place.is_some_and(|(facet, pos)| {
                    facet == lies.facet && pos.chebyshev_distance(lies.pos) <= DEFAULT_AOI_RANGE
                })
            });
            let Some(lies) = lies else {
                self.forget_shape(session, corpse);
                continue;
            };
            if self.is_drawn_a_shape(session, corpse)
                && self.makes_out_corpse(session, viewer, corpse, lies.pos)
            {
                self.send_world_item(session, corpse).await;
            }
        }
    }

    /// Draws `mobile`, which the client of `session` had in view, anew: made out now, or a shape.
    /// The client goes on calling it what it was last told, so the name follows (`0x11`).
    async fn redraw(&mut self, session: SessionId, viewer: Serial, mobile: Serial) {
        self.send_mobile_incoming(session, mobile).await;
        self.send_status(session, viewer, mobile).await;
    }

    /// Shows a step, a turn or a change of colour of `mobile` to `viewer`, who had it in view:
    /// `0x77`, or the whole of it (`0x78`) when it came near enough to be made out, went too far or
    /// came into sight; `0x1D` when it went out of sight, and nothing while it stays there.
    pub(crate) async fn show_moving(
        &mut self,
        session: SessionId,
        viewer: Serial,
        mobile: &MobileSnapshot,
    ) {
        match self.look(session, mobile) {
            Sight::Kept => {}
            Sight::Found => return self.send_mobile_incoming(session, mobile.serial).await,
            Sight::Lost => {
                let gone = ServerPacket::RemoveEntity {
                    serial: mobile.serial,
                };
                return self.send_packet(session, gone).await;
            }
            Sight::Unseen => return,
        }
        // By day nobody is a shape when no building walls stand in the world. This is asked for
        // every viewer of every step.
        let by_day = !self.spatial().has_walls()
            && self.sessions.get(&session).is_some_and(|state| {
                let clear = |light| sharp_range(light) >= DEFAULT_AOI_RANGE;
                state.darkness().is_some_and(clear) && state.shapes.is_empty()
            });
        let shape = !by_day && !self.makes_out(viewer, mobile);
        if by_day || shape == self.is_drawn_a_shape(session, mobile.serial) {
            let moving = self.moving_packet(mobile, viewer, shape);
            self.send_packet(session, moving).await;
        } else {
            self.redraw(session, viewer, mobile.serial).await;
        }
    }

    /// Whether the player of `session`, `viewer`, makes out whoever is in view and was told so:
    /// there is nobody to draw anew.
    pub(crate) fn sees_all_clear(&self, session: SessionId, viewer: Serial) -> bool {
        !self.config.field_of_view && self.makes_all_out(session, viewer)
    }

    /// [`Self::sees_all_clear`], but for whom it does not see at all (`field_of_view.rs`).
    fn makes_all_out(&self, session: SessionId, viewer: Serial) -> bool {
        let state = self.sessions.get(&session);
        !self.spatial().has_walls()
            && state.is_none_or(|state| state.shapes.is_empty())
            && self.sharp_sight(viewer) >= DEFAULT_AOI_RANGE
    }

    /// Draws again those in `in_view` that the player of `session` now sees or makes out, or no
    /// longer does: when it moved, when its light changed, and now and then ([`Self::run_sky`]),
    /// for one who joined its party or became its pet.
    pub(crate) async fn refocus(&mut self, session: SessionId, in_view: &BTreeSet<Serial>) {
        let Some(&viewer) = self.session_to_serial.get(&session) else {
            return;
        };
        if let Some(state) = self.sessions.get_mut(&session) {
            let in_view = |it: &Serial| it.is_item() || in_view.contains(it);
            state.shapes.retain(in_view);
            state.made_out.retain(in_view);
        }
        self.look_at_corpses(session, viewer).await;
        self.look_at_all(session, viewer, in_view).await;
        if self.makes_all_out(session, viewer) {
            return;
        }
        for &other in in_view {
            if !self.is_shown(viewer, other) {
                continue;
            }
            let Some((_, at)) = self.world.entity_placement(other) else {
                continue;
            };
            let shape = !self.makes_out_at(viewer, other, at);
            if shape != self.is_drawn_a_shape(session, other) {
                self.redraw(session, viewer, other).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::miasma::MIASMA_LIGHT;
    use crate::sky::{DAY_LIGHT, MAX_LIGHT, NIGHT_LIGHT};

    #[test]
    fn one_sees_as_far_as_the_light_lets_it() {
        for (light, range) in [
            (DAY_LIGHT, DEFAULT_AOI_RANGE),
            (NIGHT_LIGHT, 24),
            (MIASMA_LIGHT, 16),
            (MAX_LIGHT, 5),
        ] {
            assert_eq!(sharp_range(light), range, "{light}");
        }
    }
}
