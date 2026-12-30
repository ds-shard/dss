//! The commands of dragging and wearing things (RFC-0021). Lifting, dropping and equipping are
//! older than the domains and still stand in [`GameCommand`] itself.

use super::*;

/// What a player does with the things at hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DragCmd {
    /// A mobile wears the item on its cursor, and what it wears in the way goes into its
    /// backpack: both, or neither. The shard decided what is in the way, so a replay does not.
    SwapWorn {
        /// Mobile that dresses itself.
        mobile: Serial,
        /// Item on its cursor.
        item: Serial,
        /// Layer the item goes on.
        layer: Layer,
        /// What it takes off.
        off: Vec<Serial>,
    },
}

impl DragCmd {
    /// The mobile that issued the command: see [`GameCommand::actor`].
    #[must_use]
    pub const fn actor(&self) -> Option<Serial> {
        match self {
            Self::SwapWorn { mobile, .. } => Some(*mobile),
        }
    }
}
