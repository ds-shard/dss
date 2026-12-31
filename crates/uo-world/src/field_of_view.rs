//! Whom a player sees by where it looks and by what stands between (RFC-0066).
//!
//! A player sees who is before it, in a cone of 144 degrees ([`CONE_COS2`]), and who is so near
//! that it notices them all around, its back included. A wall, a heap or a shut door hides both.
//! Whoever it does not see is not on its client's screen: the shard takes them away (`0x1D`), says
//! nothing more of them, and shows them again (`0x78`) when they come into sight. How far off
//! somebody is made out is `senses.rs`'s matter; whether they are seen at all is this file's.
//!
//! Only while [`ShardConfig::field_of_view`] is on. Every number here is provisional.
//!
//! [`ShardConfig::field_of_view`]: crate::ShardConfig::field_of_view

use std::collections::{BTreeMap, BTreeSet};

use uo_data::{ClientData, SeenBlocks};
use uo_ecsr::{EcsrWorld, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{Capabilities, Direction, Facet, Point3D, Serial};

use crate::DEFAULT_AOI_RANGE;
use crate::spatial::SpatialQuery;
use crate::state::ShardState;

/// How wide one sees, in degrees: Project Zomboid's for a rested person by day.
const CONE_DEGREES: u16 = 144;
/// [`CONE_DEGREES`] as the squared cosine of half of it, per mille, for the simulation has only
/// integers.
const CONE_COS2: i64 = 95;
/// Twice how far, in tiles, one notices somebody whatever way one looks: 3.5 tiles.
const NEAR_TWICE: u8 = 7;
/// [`NEAR_TWICE`] for somebody already on the screen, who has to go a tile further to leave it:
/// whoever paces along the edge does not blink.
const NEAR_TWICE_KEPT: u8 = 9;

/// Whether one who looks `facing` has a place `(dx, dy)` tiles off before its eyes. One `kept` on
/// the screen stays until it is no longer in the half of the world one looks at.
fn before_the_eyes(facing: Direction, (dx, dy): (i64, i64), kept: bool) -> bool {
    let (fx, fy) = facing.delta();
    let (fx, fy) = (i64::from(fx), i64::from(fy));
    let along = fx * dx + fy * dy;
    if kept {
        return along >= 0;
    }
    // cos² of the angle between the two, without a root or a fraction.
    along > 0 && along * along * 1_000 >= CONE_COS2 * (fx * fx + fy * fy) * (dx * dx + dy * dy)
}

/// Whether a place `(dx, dy)` tiles off is so near that one notices who is there.
fn noticed(dx: i64, dy: i64, kept: bool) -> bool {
    let twice = i64::from(if kept { NEAR_TWICE_KEPT } else { NEAR_TWICE });
    4 * (dx * dx + dy * dy) <= twice * twice
}

/// Whether one who stands at `from` and looks `facing` would see somebody at `to`, were nothing
/// between them.
fn looks_at(from: Point3D, facing: Direction, to: Point3D, kept: bool) -> bool {
    let dx = i64::from(to.x) - i64::from(from.x);
    let dy = i64::from(to.y) - i64::from(from.y);
    noticed(dx, dy, kept) || before_the_eyes(facing, (dx, dy), kept)
}

/// Whether nothing hides `to` from `from`: no wall of the map or its statics, no heap or shut door,
/// and no wall of a building that stands in the world (RFC-0065), which hides only while it
/// stands. What lets some sight through, such as a window, hides nobody here: `senses.rs` makes a
/// shape of whoever is too far behind it. Smoke will be one more factor of the same kind.
///
/// It is one answer for both ends: whoever is hidden from me by a wall, I am hidden from by it.
fn open_between(
    world: &EcsrWorld,
    terrain: Option<&ClientData>,
    seen: &mut SeenBlocks,
    facet: Facet,
    (from, to): (Point3D, Point3D),
) -> bool {
    let (from, to) = ends_of(from, to);
    // A tile the map cannot be read at hides nobody: better too many shown than a foe lost.
    let past_the_map = |terrain: &ClientData| {
        let see = terrain.mobiles_see_among(seen, facet, from, to);
        see.unwrap_or(true)
    };
    // The map first: its walls stop most lines, and early, while the others are asked all along.
    terrain.is_none_or(past_the_map)
        && !world.barrier_between(facet, from, to)
        && !world.blocks_sight(facet, from, to)
}

/// The two ends of the line between `a` and `b`, in the same order whichever is named first.
fn ends_of(a: Point3D, b: Point3D) -> (Point3D, Point3D) {
    let order = |at: Point3D| (at.x, at.y, at.z);
    if order(a) <= order(b) { (a, b) } else { (b, a) }
}

/// A line of [`open_between`], by its facet and its ends in order.
type Line = (u8, (u16, u16, i8), (u16, u16, i8));

/// The lines looked along while one move or one door is shown, and whether each is open.
///
/// In a crowd the line is most of what sight costs (issue #621). A step asks each one twice, whether
/// the others see who took it and whether it sees them, and all of them meet at its feet. Nothing
/// that stands changes while it is shown, and only so long is anything kept: from [`Self::keep`] to
/// [`Self::forget`].
#[derive(Debug, Default)]
pub(crate) struct Lines {
    kept: bool,
    known: BTreeMap<Line, bool>,
    blocks: SeenBlocks,
}

impl Lines {
    /// From now on the lines are kept.
    pub(crate) fn keep(&mut self) {
        self.forget();
        self.kept = true;
    }

    /// Forgets them all and keeps none.
    pub(crate) fn forget(&mut self) {
        *self = Self::default();
    }

    /// Whether the line between `a` and `b` is [`open_between`] them.
    fn open(
        &mut self,
        world: &EcsrWorld,
        terrain: Option<&ClientData>,
        facet: Facet,
        (a, b): (Point3D, Point3D),
    ) -> bool {
        if !self.kept {
            return open_between(world, terrain, &mut SeenBlocks::default(), facet, (a, b));
        }
        let (a, b) = ends_of(a, b);
        let line = (facet.id(), (a.x, a.y, a.z), (b.x, b.y, b.z));
        let blocks = &mut self.blocks;
        *self
            .known
            .entry(line)
            .or_insert_with(|| open_between(world, terrain, blocks, facet, (a, b)))
    }
}

/// What became of somebody in a player's view, by what its client was shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sight {
    /// It was on the screen and stays there; or the shard hides nobody.
    Kept,
    /// It comes into sight.
    Found,
    /// It was on the screen and is out of sight now.
    Lost,
    /// It was not on the screen and is not seen.
    Unseen,
}

/// Where a player stands and which way it looks.
struct Eyes {
    viewer: Serial,
    facet: Facet,
    pos: Point3D,
    facing: Direction,
    /// A ghost sees everyone.
    dead: bool,
}

impl ShardState {
    /// Whether the client of `viewer` has `target`, which is in its view range, on the screen.
    /// Always so when the shard hides nobody, and for one with no client.
    pub(crate) fn is_shown(&self, viewer: Serial, target: Serial) -> bool {
        !self.config.field_of_view
            || viewer == target
            || self
                .serial_to_session
                .get(&viewer)
                .and_then(|session| self.sessions.get(session))
                .is_none_or(|state| state.in_sight.contains(&target))
    }

    /// The eyes of `viewer`, or `None` when it is no mobile of the world.
    fn eyes_of(&self, viewer: Serial) -> Option<Eyes> {
        let (facet, pos, facing) = self.world.stance(viewer)?;
        Some(Eyes {
            viewer,
            facet,
            pos,
            facing,
            dead: self.world.dead(viewer).is_some(),
        })
    }

    /// Whether `eyes` see `target`, which stands at `at` and is on their client's screen when
    /// `kept`. One always sees oneself, one's party and one's pets, and a ghost sees everyone
    /// (RFC-0023 §6).
    fn has_in_sight(&mut self, eyes: &Eyes, target: Serial, at: Point3D, kept: bool) -> bool {
        // The line is the dear part, so it comes last.
        let (world, terrain) = (&self.world, self.config.terrain.as_deref());
        let lines = &mut self.lines;
        let mut looked_at = || {
            looks_at(eyes.pos, eyes.facing, at, kept)
                && lines.open(world, terrain, eyes.facet, (eyes.pos, at))
        };
        eyes.viewer == target
            || eyes.dead
            || looked_at()
            || self.parties.together(eyes.viewer, target)
            || self.world.controlled_by(target) == Some(eyes.viewer)
    }

    /// Whether `viewer` [`Self::could_see`] `target`, asked without a snapshot of one who is
    /// neither hidden nor dead: it is asked for every pair in view.
    fn is_in_the_open(&self, viewer: Serial, target: Serial) -> bool {
        (self.world.hidden(target).is_none() && self.world.dead(target).is_none())
            || self
                .world
                .mobile_snapshot(target)
                .is_ok_and(|target| self.could_see(viewer, &target))
    }

    /// Looks whether the player of `session` sees `mobile`, which is in its view range, and notes
    /// it. The caller tells the client: `0x78` when found, `0x1D` when lost.
    pub(crate) fn look(&mut self, session: SessionId, mobile: &MobileSnapshot) -> Sight {
        if !self.config.field_of_view {
            return Sight::Kept;
        }
        let viewer = self.session_to_serial.get(&session).copied();
        let eyes = viewer.and_then(|viewer| self.eyes_of(viewer));
        // One's own body never comes into sight: its client has had it since the login.
        match eyes {
            Some(eyes) if eyes.viewer != mobile.serial => {
                self.glance(session, &eyes, mobile.serial, mobile.pos)
            }
            _ => Sight::Kept,
        }
    }

    /// [`Self::look`] with the `eyes` of the player of `session`, at `target`, which stands at
    /// `at`.
    fn glance(&mut self, session: SessionId, eyes: &Eyes, target: Serial, at: Point3D) -> Sight {
        let state = self.sessions.get(&session);
        let kept = state.is_some_and(|state| state.in_sight.contains(&target));
        let seen =
            self.has_in_sight(eyes, target, at, kept) && self.is_in_the_open(eyes.viewer, target);
        if seen != kept
            && let Some(state) = self.sessions.get_mut(&session)
        {
            if seen {
                state.in_sight.insert(target);
            } else {
                state.in_sight.remove(&target);
                state.shapes.remove(&target);
            }
        }
        match (kept, seen) {
            (true, true) => Sight::Kept,
            (false, true) => Sight::Found,
            (true, false) => Sight::Lost,
            (false, false) => Sight::Unseen,
        }
    }

    /// The player `viewer` of `session` looks at everyone in `in_view`: whoever comes into sight is
    /// shown to it, and whoever is out of sight is taken off its client.
    pub(crate) async fn look_at_all(
        &mut self,
        session: SessionId,
        viewer: Serial,
        in_view: &BTreeSet<Serial>,
    ) {
        if !self.config.field_of_view {
            return;
        }
        let Some(eyes) = self.eyes_of(viewer) else {
            return;
        };
        if let Some(state) = self.sessions.get_mut(&session) {
            state.in_sight.retain(|seen| in_view.contains(seen));
        }
        for &other in in_view {
            let Some((_, at)) = self.world.entity_placement(other) else {
                continue;
            };
            match self.glance(session, &eyes, other, at) {
                Sight::Found => self.send_mobile_incoming(session, other).await,
                Sight::Lost => {
                    self.send_packet(session, ServerPacket::RemoveEntity { serial: other })
                        .await;
                }
                Sight::Kept | Sight::Unseen => {}
            }
        }
    }

    /// Takes `mobile`, which left the view range of the player of `session`, off its client
    /// (`0x1D`), unless it was never on it.
    pub(crate) async fn take_out_of_view(&mut self, session: SessionId, mobile: Serial) {
        let hides = self.config.field_of_view;
        let state = self.sessions.get_mut(&session);
        let shown = state.is_none_or(|state| state.in_sight.remove(&mobile));
        if shown || !hides {
            self.send_packet(session, ServerPacket::RemoveEntity { serial: mobile })
                .await;
        }
    }

    /// Tells the client of `session` how its player sees, so that it can darken the rest, if it
    /// negotiated [`Capabilities::FIELD_OF_VIEW`] and this shard hides anyone.
    pub(crate) async fn tell_field_of_view(&self, session: SessionId) {
        if self.config.field_of_view
            && self
                .sessions
                .get(&session)
                .is_some_and(|state| state.capabilities.contains(Capabilities::FIELD_OF_VIEW))
        {
            let packet = ServerPacket::FieldOfView {
                cone: CONE_DEGREES,
                near: NEAR_TWICE,
            };
            self.send_packet(session, packet).await;
        }
    }

    /// The players who have `at` in view look again: something there, a door or a wall, now hides
    /// what it did not, or no longer does.
    pub(crate) async fn look_again(&mut self, facet: Facet, at: Point3D) {
        if !self.config.field_of_view {
            return;
        }
        self.lines.keep();
        for viewer in self.world.mobiles_in_range(facet, at, DEFAULT_AOI_RANGE) {
            self.look_around(viewer).await;
        }
        self.lines.forget();
    }

    /// The player `viewer`, if it is one, looks again at everyone in its view.
    pub(crate) async fn look_around(&mut self, viewer: Serial) {
        if !self.config.field_of_view {
            return;
        }
        if let Some(&session) = self.serial_to_session.get(&viewer)
            && let Ok(snapshot) = self.world.mobile_snapshot(viewer)
        {
            let in_view = self.others_in_view(&snapshot);
            self.refocus(session, &in_view).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Point3D = Point3D::new(1_000, 1_000, 0);

    fn sees(facing: Direction, (dx, dy): (i32, i32), kept: bool) -> bool {
        let shifted = |from: u16, by: i32| u16::try_from(i32::from(from) + by).unwrap_or(0);
        let to = Point3D::new(shifted(HERE.x, dx), shifted(HERE.y, dy), 0);
        looks_at(HERE, facing, to, kept)
    }

    #[test]
    fn one_sees_before_it_and_not_behind_it() {
        for facing in Direction::ALL {
            let (x, y) = facing.delta();
            let ahead = |by: i32| (i32::from(x) * by, i32::from(y) * by);
            assert!(sees(facing, ahead(20), false), "{facing:?}");
            assert!(!sees(facing, ahead(-20), false), "{facing:?}");
            assert!(!sees(facing, ahead(-20), true), "{facing:?}");
        }
    }

    #[test]
    fn the_cone_is_as_wide_as_its_name_says() {
        let half = f64::from(CONE_DEGREES) / 2.0;
        for facing in Direction::ALL {
            let (x, y) = facing.delta();
            let ahead = f64::from(y).atan2(f64::from(x));
            for dx in -36..=36 {
                for dy in -36..=36 {
                    let away = f64::from(dy).atan2(f64::from(dx));
                    let off = (away - ahead).to_degrees().rem_euclid(360.0);
                    let off = off.min(360.0 - off);
                    // Within a quarter of a degree of the edge either answer will do.
                    let near = 4 * (dx * dx + dy * dy) <= 81;
                    if near || (off - half).abs() < 0.25 {
                        continue;
                    }
                    let seen = sees(facing, (dx, dy), false);
                    assert_eq!(seen, off < half, "{facing:?} ({dx}, {dy}) {off}");
                    if off < 89.0 {
                        assert!(sees(facing, (dx, dy), true), "{facing:?} ({dx}, {dy})");
                    }
                }
            }
        }
    }

    #[test]
    fn whoever_is_close_is_noticed_from_behind() {
        let north = Direction::North;
        assert!(sees(north, (0, 3), false));
        assert!(sees(north, (2, 2), false));
        assert!(!sees(north, (0, 4), false), "a step too far to be noticed");
        assert!(sees(north, (0, 4), true), "but not to be lost");
        assert!(!sees(north, (3, 3), false));
        assert!(sees(north, (3, 3), true));
        assert!(!sees(north, (0, 5), true));
    }
}
