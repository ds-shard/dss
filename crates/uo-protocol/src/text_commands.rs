//! What the client asks for with a `0x12` text command.

use crate::packets::ClientPacket;

/// `0x12` command type of a skill used from the skill window or a macro: the text is the
/// zero-based skill id, a space and `0` (`"21 0"` for Hiding).
pub const TEXT_COMMAND_USE_SKILL: u8 = 0x24;
/// `0x12` command type of the client's own "open door", from a macro or as it walks into one: the
/// door is the one before the player.
pub const TEXT_COMMAND_OPEN_DOOR: u8 = 0x58;

impl ClientPacket {
    /// The zero-based skill a `0x12` "use skill" command asks for, if this is one with a
    /// readable id.
    #[must_use]
    pub fn used_skill(&self) -> Option<u16> {
        match self {
            Self::TextCommand { kind, text } if *kind == TEXT_COMMAND_USE_SKILL => {
                text.split_whitespace().next()?.parse().ok()
            }
            _ => None,
        }
    }

    /// Whether this is a `0x12` "open door" command.
    #[must_use]
    pub const fn opens_door(&self) -> bool {
        matches!(self, Self::TextCommand { kind, .. } if *kind == TEXT_COMMAND_OPEN_DOOR)
    }
}
