//! POL-style protocol-phase packet allowlists (RFC-0005 §1.2, `MessageTypeFilter`).
//!
//! Each [`ProtocolState`] accepts only the client opcodes that are legal in that phase.
//! [`crate::NetStateMachine`] consults [`phase_allowlist`] for every framed client packet:
//!
//! - **Pre-seed** ([`ProtocolState::AwaitingSeed`]): `0xEF` or a raw 4-byte seed. A raw seed is
//!   not an opcode, so this phase is enforced by the seed parser, not by the bitset.
//! - **Login** ([`ProtocolState::LoginAwaitingAccount`]): exactly `0x80` (strict: anything else
//!   disconnects, because encryption detection runs on these raw 62 bytes).
//! - **Login, server select** ([`ProtocolState::LoginAwaitingServerSelect`]): `0xA0` plus the
//!   pre-auth chatter real clients emit (`0x73`, `0xA4`, `0xD9`, `0xE1`, `0xE4`, `0xF1`).
//! - **After relay / game login** ([`ProtocolState::GameAwaitingLogin`]): `0x91`, or `0x80` for
//!   legacy `< 6.0.5.0` clients (strict).
//! - **In game** ([`ProtocolState::InGame`], post-`0x91`, includes character select): the
//!   generous standard client set; login-only opcodes (`0x80`, `0x91`, `0xA0`, `0xEF`) and
//!   server-only opcodes are dropped and counted.

use crate::state::ProtocolState;

/// Default number of dropped out-of-phase packets tolerated before the session is disconnected.
pub const DEFAULT_MAX_PHASE_VIOLATIONS: u32 = 5;

/// Constant-time 256-bit set of allowed client packet IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketAllowlist {
    bits: [u64; 4],
}

impl PacketAllowlist {
    /// Builds an allowlist from a slice of packet IDs (usable in `const` context).
    #[must_use]
    pub const fn from_ids(ids: &[u8]) -> Self {
        let mut bits = [0u64; 4];
        let mut i = 0;
        while i < ids.len() {
            let id = ids[i] as usize;
            bits[id >> 6] |= 1u64 << (id & 63);
            i += 1;
        }
        Self { bits }
    }

    /// Returns `true` if `packet_id` is legal in this phase.
    #[must_use]
    pub const fn allows(self, packet_id: u8) -> bool {
        let id = packet_id as usize;
        self.bits[id >> 6] & (1u64 << (id & 63)) != 0
    }

    /// Number of allowed packet IDs.
    #[must_use]
    pub const fn len(self) -> u32 {
        self.bits[0].count_ones()
            + self.bits[1].count_ones()
            + self.bits[2].count_ones()
            + self.bits[3].count_ones()
    }

    /// Returns `true` if no packet ID is allowed.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }
}

/// Pre-seed phase: only the 21-byte `0xEF` extended seed is an opcode (raw seeds are not).
pub const PRE_SEED_ALLOWLIST: PacketAllowlist = PacketAllowlist::from_ids(&[0xEF]);

/// Login phase awaiting `0x80` Account Login.
pub const LOGIN_ACCOUNT_ALLOWLIST: PacketAllowlist = PacketAllowlist::from_ids(&[0x80]);

/// Login phase awaiting `0xA0` Select Server (plus tolerated pre-auth client chatter).
pub const LOGIN_SERVER_SELECT_ALLOWLIST: PacketAllowlist =
    PacketAllowlist::from_ids(&[0xA0, 0x73, 0xA4, 0xD9, 0xE1, 0xE4, 0xF1]);

/// Game connection after the raw 4-byte seed: `0x91` (or legacy `0x80`).
pub const GAME_LOGIN_ALLOWLIST: PacketAllowlist = PacketAllowlist::from_ids(&[0x91, 0x80]);

/// Post-`0x91` game phase (character select and in-world play).
///
/// Union of ModernUO's registered client handlers, ClassicUO's outgoing packets, and the
/// character-select set from RFC-0005; deliberately generous so legitimate clients never trip it.
pub const IN_GAME_ALLOWLIST: PacketAllowlist = PacketAllowlist::from_ids(&[
    0x00, // Create Character (< 7.0.18)
    0x01, // Disconnect notification
    0x02, // Move Request
    0x03, // ASCII speech
    0x04, // God mode request
    0x05, // Attack request
    0x06, // Double click
    0x07, // Pick up item
    0x08, // Drop item
    0x09, // Single click
    0x0A, // Edit (god)
    0x12, // Text command (skills/spells/actions)
    0x13, // Equip item
    0x14, // Change Z (god)
    0x22, // Move resync request
    0x2C, // Resurrection menu
    0x34, // Status / skills request
    0x3A, // Skill lock
    0x3B, // Buy items
    0x56, // Map plot
    0x5D, // Login Character
    0x66, // Book pages
    0x6C, // Target response
    0x6F, // Secure trade
    0x71, // Bulletin board
    0x72, // War mode
    0x73, // Ping
    0x75, // Rename mobile
    0x7D, // Menu response
    0x83, // Delete character
    0x8D, // KR create character
    0x93, // Book header (old)
    0x95, // Dye response
    0x98, // All names request
    0x9A, // ASCII prompt response
    0x9B, // Help request
    0x9F, // Sell list reply
    0xA4, // System info
    0xA7, // Tip request
    0xAC, // Gump text entry
    0xAD, // Unicode speech
    0xB1, // Gump response
    0xB3, // Chat text
    0xB5, // Open chat
    0xB6, // Popup help request
    0xB8, // Profile request
    0xBB, // Ultima Messenger
    0xBD, // Client version report
    0xBE, // Assist version
    0xBF, // General information
    0xC2, // Unicode prompt response
    0xC8, // View range
    0xD0, // Config file
    0xD1, // Logout request
    0xD4, // Book header (new)
    0xD6, // Mega cliloc request
    0xD7, // Encoded command
    0xD9, // Hardware info
    0xDA, // Mahjong
    0xE1, // Client type (KR/SA)
    0xE8, // Remove house tile
    0xEC, // Equip macro
    0xED, // Unequip macro
    0xF0, // Krrios client special
    0xF1, // Freeshard list / time sync
    0xF4, // Crash report
    0xF8, // Create Character (>= 7.0.18)
    0xFA, // Open UO store
    0xFB, // Update view public house contents
]);

/// Returns the client packet allowlist for `state`.
///
/// [`ProtocolState::LoginRelaySent`] maps to [`PRE_SEED_ALLOWLIST`] because the next client
/// bytes on a reused socket start a fresh seed exchange.
#[must_use]
pub const fn phase_allowlist(state: ProtocolState) -> PacketAllowlist {
    match state {
        ProtocolState::AwaitingSeed | ProtocolState::LoginRelaySent => PRE_SEED_ALLOWLIST,
        ProtocolState::LoginAwaitingAccount => LOGIN_ACCOUNT_ALLOWLIST,
        ProtocolState::LoginAwaitingServerSelect => LOGIN_SERVER_SELECT_ALLOWLIST,
        ProtocolState::GameAwaitingLogin => GAME_LOGIN_ALLOWLIST,
        ProtocolState::InGame => IN_GAME_ALLOWLIST,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_game_allowlist_covers_smoke_flow_and_rejects_login_opcodes() {
        for id in [
            0x00, 0x02, 0x06, 0x07, 0x08, 0x09, 0x13, 0x34, 0x5D, 0x72, 0x73, 0xAD, 0xBD, 0xBF,
            0xC8, 0xD7, 0xF8,
        ] {
            assert!(
                IN_GAME_ALLOWLIST.allows(id),
                "0x{id:02X} must be allowed in game"
            );
        }
        for id in [0x80, 0x91, 0xA0, 0xEF, 0x1B, 0x11, 0xFF] {
            assert!(
                !IN_GAME_ALLOWLIST.allows(id),
                "0x{id:02X} must be rejected in game"
            );
        }
    }

    #[test]
    fn handshake_allowlists_are_minimal() {
        assert_eq!(LOGIN_ACCOUNT_ALLOWLIST.len(), 1);
        assert!(LOGIN_ACCOUNT_ALLOWLIST.allows(0x80));
        assert!(GAME_LOGIN_ALLOWLIST.allows(0x91));
        assert!(!GAME_LOGIN_ALLOWLIST.allows(0x02));
        assert!(LOGIN_SERVER_SELECT_ALLOWLIST.allows(0xA0));
        assert!(!LOGIN_SERVER_SELECT_ALLOWLIST.allows(0x02));
        assert!(phase_allowlist(ProtocolState::LoginRelaySent).allows(0xEF));
        assert!(!PacketAllowlist::from_ids(&[]).allows(0x00));
        assert!(PacketAllowlist::from_ids(&[]).is_empty());
        assert!(PacketAllowlist::from_ids(&[0xFF]).allows(0xFF));
    }
}
