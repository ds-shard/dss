//! Shard client capability bits (RFC-0017 §3, RFC-0010 §2).
//!
//! The shard client announces the bits it supports once after `0x91`; the server answers with
//! the bits it will use. Both directions carry the same [`Capabilities`] set. Without an
//! announcement a session keeps every vanilla limit.

use std::fmt;

// The subcommand ID and payload length live in `packet_table` (one owner for packet framing).

/// A set of shard capability bits. Bit `n` is `1 << n`; bits without a name are kept as sent,
/// so a newer client's bits survive until the server masks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Capabilities(pub u32);

impl Capabilities {
    /// No capability: a vanilla client.
    pub const NONE: Self = Self(0);
    /// Bit 0: renders the rich UI tier (RFC-0010 §2).
    pub const UI_TREE: Self = Self(1 << 0);
    /// Bit 1: makes its copy of the shard's maps from the land `0xBF 0x4E5D` names, and not from the
    /// maps of its install (RFC-0017 §3).
    pub const MAP_DEFS: Self = Self(1 << 1);
    /// Bit 2: fetches content-addressed client-data patches.
    pub const PATCHES: Self = Self(1 << 2);
    /// Bit 3: accepts the extended skills catalog and state stream via `0xBF 0x4E57` (RFC-0046 Phase C).
    pub const SKILLS_EXT: Self = Self(1 << 3);
    /// Bit 4: accepts a view range above 18.
    pub const VIEW_EXT: Self = Self(1 << 4);
    /// Bit 5: accepts the Unicode name packets.
    pub const UNICODE_NAMES: Self = Self(1 << 5);
    /// Bit 6: exposes state and commands to a local agent (RFC-0017 §5).
    pub const AGENT_SURFACE: Self = Self(1 << 6);
    /// Bit 7: accepts more than 7 character slots.
    pub const SLOTS_EXT: Self = Self(1 << 7);
    /// Bit 8: scales mobile bodies and worn layers from the feet pivot (RFC-0041 §1).
    pub const BODY_SCALE: Self = Self(1 << 8);
    /// Bit 9: draws the world without colour in the miasma's grey (RFC-0033 §1).
    pub const MIASMA_GREY: Self = Self(1 << 9);
    /// Bit 10: draws context menus whose entries are words, `0xBF 0x4E5A` (RFC-0010 §3).
    pub const MENU_TEXT: Self = Self(1 << 10);
    /// Bit 11: draws parametric BIM-lite buildings and live deltas, `0xBF 0x4E5B` (RFC-0065 §5).
    pub const BIM_STRUCTURES: Self = Self(1 << 11);
    /// Bit 12: darkens what its player does not see, `0xBF 0x4E5C` (RFC-0066 §6).
    pub const FIELD_OF_VIEW: Self = Self(1 << 12);

    /// Every named bit with its RFC-0017 §3 name, in bit order.
    pub const NAMED: [(Self, &'static str); 13] = [
        (Self::UI_TREE, "ui_tree"),
        (Self::MAP_DEFS, "map_defs"),
        (Self::PATCHES, "patches"),
        (Self::SKILLS_EXT, "skills_ext"),
        (Self::VIEW_EXT, "view_ext"),
        (Self::UNICODE_NAMES, "unicode_names"),
        (Self::AGENT_SURFACE, "agent_surface"),
        (Self::SLOTS_EXT, "slots_ext"),
        (Self::BODY_SCALE, "body_scale"),
        (Self::MIASMA_GREY, "miasma_grey"),
        (Self::MENU_TEXT, "menu_text"),
        (Self::BIM_STRUCTURES, "bim_structures"),
        (Self::FIELD_OF_VIEW, "field_of_view"),
    ];

    /// Raw bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Whether every bit of `other` is set here.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Bits set in both sets.
    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// Bits set in either set.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether no bit is set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl fmt::Display for Capabilities {
    /// Lists the named bits, then any unnamed ones as `bitN`; `none` when empty.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return f.write_str("none");
        }
        let mut first = true;
        for n in 0..32 {
            if self.0 & (1 << n) == 0 {
                continue;
            }
            if !first {
                f.write_str(",")?;
            }
            first = false;
            match Self::NAMED.get(n) {
                Some((_, name)) => f.write_str(name)?,
                None => write!(f, "bit{n}")?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_bits_follow_rfc_0017_order() {
        for (n, (bit, _)) in Capabilities::NAMED.iter().enumerate() {
            assert_eq!(bit.bits(), 1 << n);
        }
    }

    #[test]
    fn set_operations() {
        let both = Capabilities::UI_TREE.union(Capabilities::AGENT_SURFACE);
        assert!(both.contains(Capabilities::AGENT_SURFACE));
        assert!(!both.contains(Capabilities::MAP_DEFS));
        assert_eq!(
            both.intersection(Capabilities::AGENT_SURFACE),
            Capabilities::AGENT_SURFACE
        );
        assert!(Capabilities::NONE.is_empty());
    }

    #[test]
    fn display_names_known_and_unknown_bits() {
        assert_eq!(Capabilities::NONE.to_string(), "none");
        assert_eq!(
            Capabilities(0b0100_0001 | 1 << 9 | 1 << 31).to_string(),
            "ui_tree,agent_surface,miasma_grey,bit31"
        );
    }
}
