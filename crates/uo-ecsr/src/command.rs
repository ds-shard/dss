//! Commands: the world-changing intents the shard loop applies at tick boundaries (RFC-0008).
//!
//! A [`GameCommand`] is what a player (or, later, the system) asked the world to do. The shard
//! loop (`uo-world`) turns client packets into commands, applies them in arrival order and logs
//! each one with its outcome, so the op-log can answer why a [`Fact`](crate::Fact) happened.
//! Facts are the source of truth for state; commands are the source of truth for causality.
//!
//! Commands address mobiles by [`Serial`] and never carry a Flecs `Entity` id or a network
//! session. Connection plumbing (ping, seed, auth relay) is not a command.

use uo_types::{Direction, Serial};

/// A world-changing intent, applied at a tick boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameCommand {
    /// A character enters the world as a new player mobile at the shard's spawn point.
    EnterWorld {
        /// Character name shown to other players.
        name: String,
    },
    /// A player mobile leaves the world and is despawned.
    LeaveWorld {
        /// The mobile that leaves.
        mobile: Serial,
    },
    /// A mobile turns to `direction`, or steps that way if it already faces it.
    Move {
        /// The mobile that moves.
        mobile: Serial,
        /// Requested facing or step direction.
        direction: Direction,
        /// Whether the client asked to run.
        running: bool,
    },
    /// An account creates a player character, offline at the shard's spawn point.
    CreateCharacter {
        /// The account that owns it.
        account: u64,
        /// Character slot on that account.
        slot: u8,
        /// Character name shown to other players.
        name: String,
    },
    /// A player character comes into the world, where it was when it logged out.
    LogIn {
        /// The character.
        mobile: Serial,
    },
    /// A player character leaves the world and stays saved, offline, where it stood.
    LogOut {
        /// The character.
        mobile: Serial,
    },
    /// A mobile enters or leaves war mode.
    SetWarMode {
        /// The mobile whose war mode changes.
        mobile: Serial,
        /// The requested war mode.
        war_mode: bool,
    },
}

impl GameCommand {
    /// The mobile that issued the command, or `None` when it has none yet
    /// ([`GameCommand::EnterWorld`] and [`GameCommand::CreateCharacter`] create their mobile).
    #[must_use]
    pub const fn actor(&self) -> Option<Serial> {
        match self {
            Self::EnterWorld { .. } | Self::CreateCharacter { .. } => None,
            Self::LeaveWorld { mobile }
            | Self::LogIn { mobile }
            | Self::LogOut { mobile }
            | Self::Move { mobile, .. }
            | Self::SetWarMode { mobile, .. } => Some(*mobile),
        }
    }
}

/// Why the world refused a [`GameCommand`]. A refused command changes nothing, but is still
/// logged: a rejection is causality too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CommandRejection {
    /// Terrain blocks the step.
    Blocked,
    /// The world rejected the change (for example, the mobile is not in the world).
    Failed,
}

impl CommandRejection {
    /// Every rejection, in declaration order.
    pub const ALL: [Self; 2] = [Self::Blocked, Self::Failed];

    /// Stable storage code.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Blocked => "blocked",
            Self::Failed => "failed",
        }
    }

    /// Parses a code written by [`CommandRejection::as_str`].
    #[must_use]
    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actor_is_the_mobile_that_acts() {
        let mobile = Serial::new(7);
        assert_eq!(
            GameCommand::EnterWorld {
                name: "Ann".to_string()
            }
            .actor(),
            None
        );
        assert_eq!(GameCommand::LeaveWorld { mobile }.actor(), Some(mobile));
        assert_eq!(
            GameCommand::Move {
                mobile,
                direction: Direction::East,
                running: true
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::SetWarMode {
                mobile,
                war_mode: true
            }
            .actor(),
            Some(mobile)
        );
    }

    #[test]
    fn rejection_codes_round_trip() {
        for rejection in CommandRejection::ALL {
            assert_eq!(CommandRejection::parse(rejection.as_str()), Some(rejection));
        }
        assert_eq!(CommandRejection::parse("ok"), None);
    }
}
