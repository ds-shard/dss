//! The shard's side of the [`SpatialQuery`] port (`uo-ecsr`): which implementation answers.

pub(crate) use uo_ecsr::SpatialQuery;

use crate::state::ShardState;

impl ShardState {
    /// Returns the shard's read-only spatial query port.
    pub(crate) fn spatial(&self) -> &impl SpatialQuery {
        &self.world
    }
}
