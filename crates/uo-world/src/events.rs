//! What one subsystem does that others answer to: the queue of domain events, and the ordered
//! list of the subsystems that hear them.
//!
//! Whoever did something says so with [`ShardState::publish`] and names nobody. [`Listeners`] is
//! the only place that knows every subsystem that answers. To add one, implement [`Listener`]
//! beside the subsystem it belongs to and add its line here.
//!
//! The order is always the same: events are heard in the order they were published, each by every
//! listener from the first to the last, and what a listener publishes waits behind what was
//! already said. The queue is empty again before the tick is logged, so every command an event
//! leads to is in the op-log of the tick it happened in, and no event is ever lost to a restart.

use std::collections::VecDeque;

use uo_types::{Point3D, Serial};

use crate::state::ShardState;
use crate::{collapse, law};

/// Something that happened, as whoever did it tells it. It is never stored: what it leads to is,
/// as commands (RFC-0008).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DomainEvent {
    /// `doer` struck a wall of a building of the city that nobody had struck yet.
    CityWallStruck { doer: Serial },
    /// Walls that bore others went down in the building `structure`.
    BearingWallsBroke {
        structure: Serial,
        /// The walls that broke, by serial.
        walls: Vec<Serial>,
        /// Where it came from.
        at: Point3D,
        /// How many tiles from `at` it is heard.
        heard_within: u16,
    },
}

/// A subsystem that answers to what others did.
pub(crate) trait Listener {
    /// Answers to `event`, if it is of any concern to this subsystem.
    async fn hear(shard: &mut ShardState, event: &DomainEvent);
}

/// The end of a list: nobody.
impl Listener for () {
    async fn hear(_: &mut ShardState, _: &DomainEvent) {}
}

impl<First: Listener, Rest: Listener> Listener for (First, Rest) {
    async fn hear(shard: &mut ShardState, event: &DomainEvent) {
        First::hear(shard, event).await;
        Rest::hear(shard, event).await;
    }
}

/// Everyone who hears of what happened, in the order they do.
pub(crate) type Listeners =
    crate::interactions::in_order![law::JudgeVandals, collapse::BringDownUnsupported];

/// What was published and not heard yet, oldest first.
#[derive(Debug, Default)]
pub(crate) struct DomainEvents(VecDeque<DomainEvent>);

impl ShardState {
    /// Says that `event` happened, for whoever it concerns to answer: once what is being done now
    /// is done, in this same tick.
    pub(crate) fn publish(&mut self, event: DomainEvent) {
        self.domain_events.0.push_back(event);
    }

    /// Has `L` hear everything published so far, and what that leads it to publish.
    pub(crate) async fn deliver_events_to<L: Listener>(&mut self) {
        while let Some(event) = self.domain_events.0.pop_front() {
            L::hear(self, &event).await;
        }
    }

    /// Has the shard's own [`Listeners`] hear everything published so far.
    pub(crate) async fn deliver_events(&mut self) {
        self.deliver_events_to::<Listeners>().await;
    }

    /// What was published and not heard yet, oldest first.
    #[cfg(test)]
    pub(crate) fn unheard_events(&self) -> Vec<DomainEvent> {
        self.domain_events.0.iter().cloned().collect()
    }
}
