//! What a player's double click and a step or look ahead set off: the ordered handlers a
//! subsystem registers with, so that `uses.rs` and `doors.rs` name none of the others.
//!
//! [`UseTargetHandlers`] and [`AheadActionHandlers`] are the only places that know every handler.
//! Each is asked in the order listed until one says the act was its own. To add one, implement
//! the trait beside the subsystem it belongs to and add its line here.
//!
//! The lists are types, not `dyn` values: every creature's step asks the second one, and it is
//! resolved as the shard compiles, without an allocation.

use uo_net::SessionId;
use uo_types::{Direction, Serial};

use crate::state::ShardState;
use crate::{containers, doors, essences, fragment, mounts, packs, structures, trade, uses};

/// `own`, the character of `session`, double-clicked `target` (`0x06`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct UseTarget {
    pub(crate) session: SessionId,
    pub(crate) own: Serial,
    pub(crate) target: Serial,
}

/// `actor` acts on what lies one step to `way`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AheadAction {
    /// The player who asked for it with the client's own command (`0x12`), or `None` for a
    /// mobile that only wants its way clear, about to step there.
    pub(crate) session: Option<SessionId>,
    pub(crate) actor: Serial,
    pub(crate) way: Direction,
}

/// One thing a double click may do.
pub(crate) trait UseTargetHandler {
    /// Does it, if `it` is this handler's to do. Returns whether it was, done or refused; the
    /// next handler is asked only if not.
    async fn use_target(shard: &mut ShardState, it: UseTarget) -> bool;
}

/// One thing that may lie ahead of a mobile.
pub(crate) trait AheadActionHandler {
    /// Acts on it, if `it` is this handler's to do. Returns whether it was, done or refused; the
    /// next handler is asked only if not.
    async fn act_ahead(shard: &mut ShardState, it: AheadAction) -> bool;
}

/// The end of a list: nobody's.
impl UseTargetHandler for () {
    async fn use_target(_: &mut ShardState, _: UseTarget) -> bool {
        false
    }
}

impl<First: UseTargetHandler, Rest: UseTargetHandler> UseTargetHandler for (First, Rest) {
    async fn use_target(shard: &mut ShardState, it: UseTarget) -> bool {
        First::use_target(shard, it).await || Rest::use_target(shard, it).await
    }
}

/// The end of a list: nobody's.
impl AheadActionHandler for () {
    async fn act_ahead(_: &mut ShardState, _: AheadAction) -> bool {
        false
    }
}

impl<First: AheadActionHandler, Rest: AheadActionHandler> AheadActionHandler for (First, Rest) {
    async fn act_ahead(shard: &mut ShardState, it: AheadAction) -> bool {
        First::act_ahead(shard, it).await || Rest::act_ahead(shard, it).await
    }
}

/// The type of a list of handlers, asked from the first to the last.
macro_rules! in_order {
    () => { () };
    ($first:ty $(, $rest:ty)* $(,)?) => { ($first, $crate::interactions::in_order!($($rest),*)) };
}
pub(crate) use in_order;

/// What a double click may do, first come first served.
pub(crate) type UseTargetHandlers = in_order![
    // Before anything about a mount: whoever lies knocked out neither rides nor gets off.
    mounts::RefuseFallenRider,
    // Before every use of an item: what is offered in a trade is only looked at.
    trade::LookIntoOffer,
    fragment::ReadFragmentStone,
    essences::AbsorbEssence,
    doors::UseCityDoor,
    uses::UseItem,
    // Any other item, container or not: nothing below is asked about an item.
    containers::OpenContainer,
    mounts::GetOff,
    mounts::GetOn,
    packs::OpenAnimalPack,
    structures::UseWallPortal,
];

/// What may lie ahead of a mobile, first come first served.
pub(crate) type AheadActionHandlers = in_order![
    doors::OpenCityDoorAhead,
    structures::SwingWallPortalAhead,
    structures::TakeStairAhead,
];

impl ShardState {
    /// Opens what keeps `mobile`, which is about to step to `way`, from it, if it can.
    pub(crate) async fn open_the_way(&mut self, mobile: Serial, way: Direction) {
        let it = AheadAction {
            session: None,
            actor: mobile,
            way,
        };
        AheadActionHandlers::act_ahead(self, it).await;
    }

    /// The client's own command to open a door (`0x12`): acts on what `session`'s player looks
    /// at.
    pub(crate) async fn open_the_door_ahead(&mut self, session: SessionId) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        let it = AheadAction {
            session: Some(session),
            actor: own,
            way: me.direction,
        };
        AheadActionHandlers::act_ahead(self, it).await;
    }
}
