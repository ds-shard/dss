//! What [`GameCommand::PerformAction`](super::GameCommand::PerformAction) does: the physical verbs
//! (RFC-0041 §3).

use uo_types::{Direction, Point3D, Serial};

/// Physical verb action, which the actor of the command does (RFC-0041 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalAction {
    /// Throws an item or light mobile toward `dest`, emitting `StimulusKind::Kinetic` on landing.
    Throw {
        /// Item or mobile serial being thrown.
        target: Serial,
        /// Requested landing tile.
        dest: Point3D,
    },
    /// Shoves `target` one tile in `direction`, interrupting any active cast.
    Shove {
        /// Mobile serial being shoved.
        target: Serial,
        /// Push direction.
        direction: Direction,
    },
    /// Focused perceptual inspection of `target` within range and line of sight.
    Scrutinize {
        /// Item or mobile serial being inspected.
        target: Serial,
    },
    /// The actor leaps to `dest` over what lies between.
    Leap {
        /// Tile it leaps to; terrain decides the Z.
        dest: Point3D,
    },
    /// The creature `target` turns on the actor, whomever it was fighting.
    Taunt {
        /// Creature serial being provoked.
        target: Serial,
    },
    /// The actor takes hold of `target`, which cannot leave its tile until let go.
    Grapple {
        /// Mobile serial being held.
        target: Serial,
    },
    /// The actor lets go of whom it holds, by choice or out of breath.
    LetGo,
}
