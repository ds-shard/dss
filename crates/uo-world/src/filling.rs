//! Views being filled (RFC-0021 §5). What lies on the ground around a player goes to its client
//! at most [`ITEMS_PER_TICK`] items a tick, nearest first: `uo-net` cuts a client with more
//! packets waiting than its queue holds, and nothing limits how many items lie in one place.
//! Never saved or logged.

use std::collections::{BTreeMap, BTreeSet};

use uo_ecsr::MobileSnapshot;
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{Point3D, Serial};

use crate::state::ShardState;
use crate::{doors, moongates};

/// Ground items one client is shown or relieved of in a tick; an item is one packet, a dressed
/// corpse three. At 20 ticks a second plain items are some 60 KB/s, which a slow line still
/// carries, and 5000 of them take two seconds.
pub(crate) const ITEMS_PER_TICK: usize = 128;

/// The clients whose screen is behind their player's view of the ground, and those shown items
/// in this tick.
#[derive(Debug, Default)]
pub(crate) struct Filling(BTreeMap<SessionId, Gap>);

/// What one client's screen lacks to be its player's view of the ground.
#[derive(Debug, Default)]
struct Gap {
    /// In view, but not drawn as it is now. Never more than what is in view.
    missing: BTreeMap<Serial, Missing>,
    /// Left behind out of view, and maybe still drawn. While there are any, no more items are
    /// drawn than are taken away, so they stay about as many as the largest view that was drawn.
    left_behind: BTreeSet<Serial>,
    /// Items sent and taken away in this tick.
    sent: usize,
}

#[derive(Debug, Clone, Copy)]
struct Missing {
    at: Point3D,
    /// The client may still draw it as it was before. An item that just appeared counts as
    /// drawn: a `0x1D` too many does nothing, one too few leaves a ghost.
    drawn: bool,
}

impl Gap {
    fn is_closed(&self) -> bool {
        self.missing.is_empty() && self.left_behind.is_empty()
    }

    fn room(&self) -> usize {
        ITEMS_PER_TICK.saturating_sub(self.sent)
    }

    fn came(&mut self, item: Serial, at: Point3D) {
        let drawn = self.left_behind.remove(&item);
        self.missing.insert(item, Missing { at, drawn });
    }

    fn went(&mut self, item: Serial) {
        if self.missing.remove(&item).is_none_or(|was| was.drawn) {
            self.left_behind.insert(item);
        }
    }

    /// Takes out what goes to the client now: the missing items nearest to `from`, and the
    /// items to take away. When both wait, each gets half of the room.
    fn next(&mut self, from: Point3D) -> (Vec<Serial>, Vec<Serial>) {
        let room = self.room();
        if room == 0 {
            return (Vec::new(), Vec::new());
        }
        let away = room
            .div_ceil(2)
            .max(room.saturating_sub(self.missing.len()))
            .min(self.left_behind.len());
        let show = (room - away).min(self.missing.len());
        let mut nearest: Vec<(u16, Serial)> = self
            .missing
            .iter()
            .map(|(&item, missing)| (missing.at.chebyshev_distance(from), item))
            .collect();
        if show < nearest.len() {
            nearest.select_nth_unstable(show);
            nearest.truncate(show);
        }
        nearest.sort_unstable();
        let nearest: Vec<Serial> = nearest.into_iter().map(|(_, item)| item).collect();
        for item in &nearest {
            self.missing.remove(item);
        }
        let away: Vec<Serial> = (0..away)
            .filter_map(|_| self.left_behind.pop_first())
            .collect();
        self.sent += nearest.len() + away.len();
        (nearest, away)
    }
}

impl Filling {
    /// Whether every screen shows its player's whole view of the ground.
    #[cfg(test)]
    pub(crate) fn is_done(&self) -> bool {
        self.0.values().all(Gap::is_closed)
    }

    /// Marks `session`'s tick budget as spent, so the next `show_ground_item` defers.
    #[cfg(test)]
    pub(crate) fn exhaust(&mut self, session: SessionId) {
        self.0.entry(session).or_default().sent = ITEMS_PER_TICK;
    }

    /// `session` is gone.
    pub(crate) fn forget(&mut self, session: SessionId) {
        self.0.remove(&session);
    }

    /// `session`'s client draws no item on the ground: it enters the world or changed maps.
    pub(crate) fn blank(&mut self, session: SessionId) {
        if let Some(gap) = self.0.get_mut(&session) {
            gap.missing.clear();
            gap.left_behind.clear();
        }
    }

    /// `item` is being sent to `session` as it is now.
    pub(crate) fn shown(&mut self, session: SessionId, item: Serial) {
        if let Some(gap) = self.0.get_mut(&session) {
            gap.missing.remove(&item);
            gap.left_behind.remove(&item);
        }
    }

    /// `item` left the ground in `session`'s view: whether its client may draw it.
    pub(crate) fn lost(&mut self, session: SessionId, item: Serial) -> bool {
        self.0
            .get_mut(&session)
            .and_then(|gap| gap.missing.remove(&item))
            .is_none_or(|was| was.drawn)
    }

    /// `item` left the ground: the sessions that left it behind and still draw it.
    pub(crate) fn lost_behind(&mut self, item: Serial) -> Vec<SessionId> {
        self.0
            .iter_mut()
            .filter_map(|(&session, gap)| gap.left_behind.remove(&item).then_some(session))
            .collect()
    }

    /// Whether `session` may be sent one more item in this tick; if so, it is counted.
    fn take_room(&mut self, session: SessionId) -> bool {
        let gap = self.0.entry(session).or_default();
        let room = gap.room() > 0;
        gap.sent += usize::from(room);
        room
    }
}

impl ShardState {
    /// Brings a player's view of the ground up to date after it moved from where it saw
    /// `before`: items that came into view are sent, items that left it are removed (`0x1D`).
    /// What does not fit in this tick follows in the next ones ([`Self::run_filling`]).
    pub(crate) async fn refresh_items_in_view(
        &mut self,
        session: SessionId,
        before: &BTreeSet<Serial>,
        snapshot: &MobileSnapshot,
    ) {
        let now = self.items_in_view(snapshot);
        let came: Vec<Serial> = now.difference(before).copied().collect();
        let went: Vec<Serial> = before.difference(&now).copied().collect();
        if came.is_empty() && went.is_empty() {
            return;
        }
        let gap = self.filling.0.entry(session).or_default();
        if gap.is_closed() && came.len() + went.len() <= gap.room() {
            gap.sent += came.len() + went.len();
            self.send_items(session, came, went).await;
            return;
        }
        let came: Vec<(Serial, Point3D)> = came
            .into_iter()
            .filter_map(|item| Some((item, self.lies_at(item)?)))
            .collect();
        let gap = self.filling.0.entry(session).or_default();
        for item in went {
            gap.went(item);
        }
        for (item, at) in came {
            gap.came(item, at);
        }
        self.fill(session, snapshot.pos).await;
    }

    /// Shows `item`, which just appeared or changed at `at`, to a player who has it in view: at
    /// once, or with the rest of its view when this tick has shown it enough.
    pub(crate) async fn show_ground_item(&mut self, session: SessionId, item: Serial, at: Point3D) {
        if self.filling.take_room(session) {
            self.send_world_item(session, item).await;
        } else if let Some(gap) = self.filling.0.get_mut(&session) {
            // It may be a change of an item that is drawn already.
            let drawn = gap.missing.get(&item).is_none_or(|was| was.drawn);
            gap.left_behind.remove(&item);
            gap.missing.insert(item, Missing { at, drawn });
        }
    }

    /// Sends each client whose view is not whole its next items, from where its player stands
    /// now.
    pub(crate) async fn run_filling(&mut self) {
        let open: Vec<SessionId> = self
            .filling
            .0
            .iter()
            .filter(|(_, gap)| !gap.is_closed())
            .map(|(&session, _)| session)
            .collect();
        for session in open {
            let player = self.session_to_serial.get(&session);
            match player.map(|&serial| self.world.mobile_snapshot(serial)) {
                Some(Ok(player)) => self.fill(session, player.pos).await,
                Some(Err(_)) | None => self.filling.forget(session),
            }
        }
        self.filling.0.retain(|_, gap| {
            gap.sent = 0;
            !gap.is_closed()
        });
    }

    async fn fill(&mut self, session: SessionId, from: Point3D) {
        if let Some(gap) = self.filling.0.get_mut(&session) {
            let (show, away) = gap.next(from);
            self.send_items(session, show, away).await;
        }
    }

    async fn send_items(&mut self, session: SessionId, show: Vec<Serial>, away: Vec<Serial>) {
        for item in show {
            self.send_world_item(session, item).await;
        }
        for serial in away {
            self.send_packet(session, ServerPacket::RemoveEntity { serial })
                .await;
        }
    }

    /// Where an item of [`Self::items_in_view`] lies.
    fn lies_at(&self, item: Serial) -> Option<Point3D> {
        if let Some(door) = doors::index_of(item) {
            return doors::DOORS.get(door).map(|door| door.at);
        }
        if let Some(gate) = moongates::gate_of(item) {
            return gate.place().map(|(_, at)| at);
        }
        self.world.ground_item(item).ok().map(|ground| ground.pos)
    }
}
