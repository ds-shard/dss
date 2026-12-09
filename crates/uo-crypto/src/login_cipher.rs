//! Ultima Online Login XOR stream cipher & version-derived key schedule.
//!
//! Ported directly from `ModernUO/Projects/Server/Network/Encryption/LoginEncryption.cs`
//! and `LoginKeys.cs`. Applies to **Client -> Server** login traffic (`0x80`, `0xA0`) only.

use uo_types::ClientVersion;

/// Pre-6.0.5 versions that do not send `0xEF` and therefore require brute-matching known keys.
const LEGACY_VERSIONS: [(u32, u32, u32); 16] = [
    (4, 0, 11),
    (5, 0, 0),
    (5, 0, 1),
    (5, 0, 2),
    (5, 0, 3),
    (5, 0, 4),
    (5, 0, 5),
    (5, 0, 6),
    (5, 0, 7),
    (5, 0, 8),
    (5, 0, 9),
    (6, 0, 0),
    (6, 0, 1),
    (6, 0, 2),
    (6, 0, 3),
    (6, 0, 4),
];

/// Derived `(key1, key2)` pair for a UO client version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoginKeys {
    /// First XOR feedback key.
    pub key1: u32,
    /// Second XOR feedback key.
    pub key2: u32,
}

impl LoginKeys {
    /// Computes the UO login encryption key pair for `version`.
    #[must_use]
    pub const fn from_version(version: ClientVersion) -> Self {
        Self::compute(version.major, version.minor, version.revision)
    }

    /// UO version-to-key derivation formula.
    #[must_use]
    pub const fn compute(major: u32, minor: u32, revision: u32) -> Self {
        let mut key1 = (major << 23) | (minor << 14) | (revision << 4);
        key1 ^= revision.wrapping_mul(revision) << 9;
        key1 ^= minor.wrapping_mul(minor);
        key1 ^= minor.wrapping_mul(11) << 24;
        key1 ^= revision.wrapping_mul(7) << 19;
        key1 ^= 0x2C13_A5FD;

        let mut key2 = (major << 22) | (revision << 13) | (minor << 3);
        key2 ^= revision.wrapping_mul(revision).wrapping_mul(3) << 10;
        key2 ^= minor.wrapping_mul(minor);
        key2 ^= minor.wrapping_mul(13) << 23;
        key2 ^= revision.wrapping_mul(7) << 18;
        key2 ^= 0xA31D_527F;

        Self { key1, key2 }
    }
}

/// Rolling XOR stream cipher used on UO login connections (`C -> S` only).
#[derive(Debug, Clone)]
pub struct LoginCipher {
    table1: u32,
    table2: u32,
    key1: u32,
    key2: u32,
}

impl LoginCipher {
    /// Initializes cipher state from the 32-bit client seed and version-derived keys.
    #[must_use]
    pub const fn new(seed: u32, keys: LoginKeys) -> Self {
        let table1 = ((!seed ^ 0x0000_1357) << 16) | ((seed ^ 0xFFFF_AAAA) & 0x0000_FFFF);
        let table2 = ((seed ^ 0x4321_0000) >> 16) | ((!seed ^ 0xABCD_FFFF) & 0xFFFF_0000);
        Self {
            table1,
            table2,
            key1: keys.key1,
            key2: keys.key2,
        }
    }

    /// Decrypts (or symmetrically encrypts) bytes in place.
    pub fn apply_in_place(&mut self, buf: &mut [u8]) {
        for byte in buf {
            *byte ^= (self.table1 & 0xFF) as u8;

            let edx = self.table2;
            let esi = self.table1 << 31;
            let mut eax = (self.table2 >> 1) | esi;
            eax ^= self.key1.wrapping_sub(1);
            let edx = edx << 31;
            eax >>= 1;

            let mut ecx = (self.table1 >> 1) | edx;
            eax |= esi;
            eax ^= self.key1;
            ecx ^= self.key2;

            self.table1 = ecx;
            self.table2 = eax;
        }
    }

    /// Attempts to detect valid UO login encryption on a 62-byte `0x80` login packet.
    ///
    /// Returns a fresh `LoginCipher` positioned at byte 0 if decryption yields a valid
    /// `0x80` packet (`buf[0] == 0x80 && buf[30] == 0x00 && buf[60] == 0x00`).
    #[must_use]
    pub fn try_detect(
        version: Option<ClientVersion>,
        seed: u32,
        encrypted_62: &[u8],
    ) -> Option<Self> {
        if encrypted_62.len() < 62 {
            return None;
        }

        if let Some(ver) = version {
            let keys = LoginKeys::from_version(ver);
            return Self::probe_keys(keys, seed, encrypted_62);
        }

        for &(major, minor, rev) in &LEGACY_VERSIONS {
            let keys = LoginKeys::compute(major, minor, rev);
            if let Some(cipher) = Self::probe_keys(keys, seed, encrypted_62) {
                return Some(cipher);
            }
        }
        None
    }

    fn probe_keys(keys: LoginKeys, seed: u32, encrypted_62: &[u8]) -> Option<Self> {
        let mut scratch = [0u8; 62];
        scratch.copy_from_slice(&encrypted_62[..62]);

        let mut test_cipher = Self::new(seed, keys);
        test_cipher.apply_in_place(&mut scratch);

        if scratch[0] == 0x80 && scratch[30] == 0x00 && scratch[60] == 0x00 {
            Some(Self::new(seed, keys))
        } else {
            None
        }
    }
}

/// Returns `true` if a 62-byte login buffer looks like an unencrypted `0x80` packet.
#[must_use]
pub fn looks_like_unencrypted_login(buf: &[u8]) -> bool {
    buf.len() >= 62 && (buf[0] == 0x80 || (buf[30] == 0x00 && buf[60] == 0x00))
}

/// Returns `true` if a 65-byte game login buffer looks like an unencrypted `0x91` packet.
#[must_use]
pub fn looks_like_unencrypted_game_login(buf: &[u8], expected_seed: u32) -> bool {
    if buf.len() < 65 {
        return false;
    }
    let auth_id = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]);
    buf[0] == 0x91 || auth_id == expected_seed
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn login_cipher_encrypt_detect_and_decrypt_roundtrip() {
        let ver = ClientVersion::new(7, 0, 103, 2);
        let seed = 0x7F00_0001;
        let keys = LoginKeys::from_version(ver);

        let mut packet = [0u8; 62];
        packet[0] = 0x80;
        packet[1..6].copy_from_slice(b"admin");
        packet[31..37].copy_from_slice(b"secret");
        let original = packet;

        let mut client_enc = LoginCipher::new(seed, keys);
        client_enc.apply_in_place(&mut packet);
        assert_ne!(packet[0], 0x80);

        let mut server_dec =
            LoginCipher::try_detect(Some(ver), seed, &packet).expect("detect encrypted login");
        server_dec.apply_in_place(&mut packet);
        assert_eq!(packet, original);
    }
}
