//! What a player sees of a fire (RFC-0067, amendment 7): a flame on each tile where something
//! burns, and smoke at the open doorways and the holes of a house whose air is bad.
//!
//! A flame is a thing of the screen alone: an item (`0xF3`) with a serial of [`FLAME_SERIALS`] that
//! the world does not have, taken away with a `0x1D`. A click on one meets nothing, and a lift is
//! refused with the flame shown again, for the client may have taken it off the ground. A target on one is a target on what burns there ([`ShardState::behind_the_flame`]).
//!
//! A fire is seen whichever way one looks, for its light and its noise tell of it, but not through
//! what hides a person (`field_of_view.rs`). Whoever is in range looks once in a round, all of them
//! in turns, so that what a tick costs does not grow with the fires or with the players: see
//! [`LINES_PER_TICK`]. Nothing here is saved or logged.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use uo_net::SessionId;
use uo_protocol::{EffectKind, GroundItem, ServerPacket, VisualEffect, WorldItemLayout};
use uo_types::{Facet, Point3D, Serial};

use crate::DEFAULT_AOI_RANGE;
use crate::field_of_view::open_between;
use crate::state::ShardState;
use crate::targeting::{Picked, TARGET_TIMEOUT_TICKS};

/// The first serial of a flame. The world hands out item serials upward from `0x4000_0000` and
/// never gets here; the boxes of trades begin where the flames end.
const FLAME_SERIALS: u32 = 0x7D00_0000;
/// How many serials flames have, before they are used again.
const FLAMES: u32 = 0x0100_0000;
const _: () = assert!(FLAME_SERIALS + FLAMES <= crate::trade::FIRST_SERIAL);

/// The art of a flame, the fire field: it gives light, and one walks through it.
const FLAME_GRAPHIC: u16 = 0x398C;
/// The art of a puff of smoke.
const SMOKE_GRAPHIC: u16 = 0x3728;
/// How long a puff lasts, in frames of 50 ms.
const PUFF_FRAMES: u8 = 20;

/// Ticks between two looks at what burns.
const LISTED_EVERY: u64 = 5;
/// Ticks between two looks of the same player: 1 s. More while others wait for their turn, fewer
/// when something new catches fire.
pub(crate) const ROUND: u64 = 20;
/// Ticks between two puffs from the same doorway, on one screen.
const PUFF_EVERY: u64 = 2 * ROUND;
/// How many places all players together look at in a tick.
pub(crate) const LINES_PER_TICK: usize = 64;
/// How many flames one screen has, the nearest.
pub(crate) const FLAMES_ON_SCREEN: usize = 32;
/// How many puffs one screen gets at once, the nearest.
pub(crate) const PUFFS_AT_ONCE: usize = 8;

type Place = (Facet, u16, u16, i8);

/// Every flame there is, and who has which on the screen.
#[derive(Debug, Default)]
pub(crate) struct FireSight {
    flames: BTreeMap<Place, Flame>,
    /// Where each of those is, by its serial.
    places: BTreeMap<Serial, Place>,
    /// How many serials were handed out.
    handed_out: u32,
    /// Where smoke comes out of a house, as of the start of the round.
    outlets: Vec<(Facet, Point3D)>,
    screens: BTreeMap<SessionId, Screen>,
    /// Who has yet to look in this round.
    waiting: VecDeque<SessionId>,
    next_round: u64,
}

#[derive(Debug)]
struct Flame {
    serial: Serial,
    /// When it went out. It is known for as long as a target cursor may still name it.
    out_since: Option<u64>,
}

/// What of the fires one client draws.
#[derive(Debug)]
struct Screen {
    /// Whose screen it is, and of which map: another one begins empty.
    of: (Serial, Facet),
    /// The flames on it, and since when each is out of sight, if it is.
    flames: BTreeMap<Serial, Option<u64>>,
    /// The next puffs are due at this tick.
    puffs_at: u64,
}

impl FireSight {
    /// Whether nothing burns or smokes, and every screen knows.
    fn is_idle(&self) -> bool {
        self.outlets.is_empty()
            && self.screens.values().all(|it| it.flames.is_empty())
            && self.flames.values().all(|it| it.out_since.is_some())
    }

    /// Something burns at each of `burning` and nowhere else. A new flame calls the next round: a
    /// chest alone is ashes in two seconds.
    fn list(&mut self, burning: &BTreeSet<Place>, tick: u64) {
        for (place, flame) in &mut self.flames {
            if burning.contains(place) {
                flame.out_since = None;
            } else {
                flame.out_since.get_or_insert(tick);
            }
        }
        self.flames.retain(|_, flame| {
            let known = |since: u64| tick.saturating_sub(since) <= TARGET_TIMEOUT_TICKS;
            let known = flame.out_since.is_none_or(known);
            if !known {
                self.places.remove(&flame.serial);
            }
            known
        });
        for &place in burning {
            if self.flames.contains_key(&place) {
                continue;
            }
            let serial = loop {
                let serial = Serial(FLAME_SERIALS + self.handed_out % FLAMES);
                self.handed_out = self.handed_out.wrapping_add(1);
                if !self.places.contains_key(&serial) {
                    break serial;
                }
            };
            self.next_round = tick;
            self.places.insert(serial, place);
            let out_since = None;
            self.flames.insert(place, Flame { serial, out_since });
        }
    }

    /// Whether whoever stands at `at` on `facet` may have the flame `serial` on the screen.
    fn is_near(&self, serial: Serial, (facet, at): (Facet, Point3D)) -> bool {
        let place = self.places.get(&serial);
        let burns = place.and_then(|place| self.flames.get(place));
        burns.is_some_and(|it| it.out_since.is_none())
            && place.is_some_and(|&(on, x, y, z)| {
                on == facet && Point3D::new(x, y, z).chebyshev_distance(at) <= DEFAULT_AOI_RANGE
            })
    }

    /// The packet that draws `serial`, if it is a flame that the client of `session` draws.
    pub(crate) fn on_screen(&self, session: SessionId, serial: Serial) -> Option<ServerPacket> {
        let screen = self.screens.get(&session)?;
        let drawn = screen.flames.contains_key(&serial);
        let &(_, x, y, z) = self.places.get(&serial).filter(|_| drawn)?;
        Some(flame_at(serial, Point3D::new(x, y, z)))
    }

    /// The `most` of `places` on `facet` nearest to `at`, of those in range.
    fn nearest<T: Ord + Copy>(
        places: impl Iterator<Item = (Facet, Point3D, T)>,
        (facet, at): (Facet, Point3D),
        most: usize,
    ) -> Vec<(Point3D, T)> {
        let mut near: Vec<(u16, T, Point3D)> = places
            .filter(|&(on, ..)| on == facet)
            .map(|(_, place, what)| (place.chebyshev_distance(at), what, place))
            .filter(|&(away, ..)| away <= DEFAULT_AOI_RANGE)
            .collect();
        near.sort_unstable_by_key(|&(away, what, _)| (away, what));
        near.truncate(most);
        near.into_iter().map(|(_, what, at)| (at, what)).collect()
    }
}

impl ShardState {
    /// Keeps the fires on every screen as their players see them.
    pub(crate) async fn run_fire_sight(&mut self) {
        if self.tick.is_multiple_of(LISTED_EVERY) {
            let burning = self.world.burning_matter().into_iter();
            // What burns shut away, and lets no heat out, shows no flame either.
            let burning = burning.filter(|&(.., heat)| heat > 0);
            let places = burning.map(|(facet, at, _)| (facet, at.x, at.y, at.z));
            self.fire_sight.list(&places.collect(), self.tick);
        }
        if self.fire_sight.waiting.is_empty() && self.tick >= self.fire_sight.next_round {
            self.fire_sight.next_round = self.tick.saturating_add(ROUND);
            self.fire_sight.outlets = self.smoke_outlets();
            if !self.fire_sight.is_idle() {
                self.fire_sight.waiting = self.session_to_serial.keys().copied().collect();
            }
        }
        if self.fire_sight.is_idle() {
            self.fire_sight.screens.clear();
            self.fire_sight.waiting.clear();
            return;
        }
        self.take_away_flames().await;
        let mut lines = LINES_PER_TICK;
        while let Some(&session) = self.fire_sight.waiting.front() {
            let Some(looked) = self.look_at_fires(session, lines).await else {
                break;
            };
            self.fire_sight.waiting.pop_front();
            lines -= looked;
        }
    }

    /// Takes off every screen the flames that went out or are out of range.
    async fn take_away_flames(&mut self) {
        let mut screens = std::mem::take(&mut self.fire_sight.screens);
        for (&session, screen) in &mut screens {
            let viewer = self.session_to_serial.get(&session).copied();
            let stance = viewer.and_then(|viewer| Some((viewer, self.world.stance(viewer)?)));
            let Some((viewer, (facet, at, _))) = stance else {
                screen.flames.clear();
                continue;
            };
            // A client that enters the world, or changes maps, forgets what it drew.
            if screen.of != (viewer, facet) {
                screen.flames.clear();
                screen.of = (viewer, facet);
            }
            let gone = screen.flames.keys().copied();
            let gone = gone.filter(|&it| !self.fire_sight.is_near(it, (facet, at)));
            for flame in gone.collect::<Vec<_>>() {
                self.take_flame(session, screen, flame).await;
            }
        }
        screens.retain(|session, _| self.session_to_serial.contains_key(session));
        self.fire_sight.screens = screens;
    }

    /// Takes `flame` off the `screen` of `session`, or leaves that for the next time where the
    /// client got as much as it can take in this tick.
    async fn take_flame(&mut self, session: SessionId, screen: &mut Screen, flame: Serial) {
        if self.filling.take_room(session) {
            screen.flames.remove(&flame);
            self.metrics.flames_taken_away += 1;
            self.send_packet(session, ServerPacket::RemoveEntity { serial: flame })
                .await;
        }
    }

    /// The player of `session` looks at the fires around it, and its client is told what changed.
    /// Returns at how many places it looked, or `None` when they are more than `lines`.
    async fn look_at_fires(&mut self, session: SessionId, lines: usize) -> Option<usize> {
        let viewer = self.session_to_serial.get(&session).copied();
        let Some((viewer, (facet, at, _))) =
            viewer.and_then(|viewer| Some((viewer, self.world.stance(viewer)?)))
        else {
            return Some(0);
        };
        let sight = &self.fire_sight;
        let puffs_at = sight.screens.get(&session).map_or(0, |it| it.puffs_at);
        let puffs = if puffs_at <= self.tick {
            let outlets = sight.outlets.iter().map(|&(on, at)| (on, at, (at.x, at.y)));
            FireSight::nearest(outlets, (facet, at), PUFFS_AT_ONCE)
        } else {
            Vec::new()
        };
        let burning = sight.flames.iter();
        let burning = burning.filter(|(_, flame)| flame.out_since.is_none());
        let burning = burning.map(|(&(on, x, y, z), it)| (on, Point3D::new(x, y, z), it.serial));
        let burning = FireSight::nearest(burning, (facet, at), LINES_PER_TICK - PUFFS_AT_ONCE);
        let looked = burning.len() + puffs.len();
        if looked > lines {
            return None;
        }

        // As with people: a shard that hides nobody hides no fire, and a ghost sees them all.
        let sees_all = !self.config.field_of_view || self.world.dead(viewer).is_some();
        let terrain = self.config.terrain.as_deref();
        let sees = |to| sees_all || open_between(&self.world, terrain, facet, at, to);
        let in_sight = burning.into_iter().filter(|&(to, _)| sees(to));
        let in_sight: Vec<(Point3D, Serial)> = in_sight.take(FLAMES_ON_SCREEN).collect();
        let puffs: Vec<Point3D> = puffs.into_iter().map(|(to, _)| to).collect();
        let smokes = !puffs.is_empty();
        let puffs: Vec<Point3D> = puffs.into_iter().filter(|&to| sees(to)).collect();
        if !sees_all {
            self.metrics.fire_sight_lines += u64::try_from(looked).unwrap_or(u64::MAX);
        }

        let screen = self.fire_sight.screens.remove(&session);
        let mut screen = screen.unwrap_or_else(|| Screen {
            of: (viewer, facet),
            flames: BTreeMap::new(),
            puffs_at: 0,
        });
        // Whoever paces along the edge of a wall does not make a flame blink: it goes once no look
        // of a whole round found it.
        let mut lost = Vec::new();
        for (&flame, unseen) in &mut screen.flames {
            if in_sight.iter().any(|&(_, it)| it == flame) {
                *unseen = None;
            } else if self.tick - *unseen.get_or_insert(self.tick) >= ROUND {
                lost.push(flame);
            }
        }
        for flame in lost {
            self.take_flame(session, &mut screen, flame).await;
        }
        for (at, flame) in in_sight {
            if screen.flames.len() < FLAMES_ON_SCREEN
                && !screen.flames.contains_key(&flame)
                && self.filling.take_room(session)
            {
                screen.flames.insert(flame, None);
                self.metrics.flames_shown += 1;
                self.send_packet(session, flame_at(flame, at)).await;
            }
        }
        if smokes {
            screen.puffs_at = self.tick.saturating_add(PUFF_EVERY);
        }
        for at in puffs {
            self.metrics.smoke_puffs += 1;
            self.send_packet(session, puff_at(at)).await;
        }
        self.fire_sight.screens.insert(session, screen);
        Some(looked)
    }

    /// What a player who picked `picked` with a target cursor meant: whoever aims at a flame means
    /// what burns there, or the spot once nothing does and the cursor takes one (`ground`).
    pub(crate) fn behind_the_flame(&self, picked: Picked, ground: bool) -> Picked {
        let Picked::Object(serial) = picked else {
            return picked;
        };
        let Some(&(facet, x, y, z)) = self.fire_sight.places.get(&serial) else {
            return picked;
        };
        let pos = Point3D::new(x, y, z);
        let burns = |item: &Serial| {
            let state = self.world.material_state(*item).ok().flatten();
            state.is_some_and(|it| it.ignited)
                && self.world.ground_item(*item).is_ok_and(|it| it.pos == pos)
        };
        let mut there = self.world.items_in_range(facet, pos, 0).into_iter();
        match there.find(burns) {
            Some(item) => Picked::Object(item),
            None if ground => Picked::Ground { pos, graphic: 0 },
            None => picked,
        }
    }
}

/// The flame `serial` at `pos`. Nobody can lift it, by its flags.
fn flame_at(serial: Serial, pos: Point3D) -> ServerPacket {
    ServerPacket::WorldItem {
        item: GroundItem {
            serial,
            graphic: FLAME_GRAPHIC,
            amount: 1,
            pos,
            direction: 0,
            hue: 0,
            flags: 0,
        },
        layout: WorldItemLayout::HighSeas,
    }
}

/// A puff of smoke that rises at `at`, once.
fn puff_at(at: Point3D) -> ServerPacket {
    ServerPacket::GraphicalEffect(VisualEffect {
        kind: EffectKind::FixedPos,
        source: Serial::ZERO,
        target: Serial::ZERO,
        item_id: SMOKE_GRAPHIC,
        from: at,
        to: at,
        speed: 10,
        duration: PUFF_FRAMES,
        fixed_direction: true,
        explode: false,
    })
}
