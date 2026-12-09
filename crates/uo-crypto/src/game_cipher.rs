//! Ultima Online game-phase stream encryption (Twofish + MD5).
//!
//! Ported from ModernUO `Network/Encryption/GameEncryption.cs` and cross-checked against
//! ClassicUO's client-side `Network/Encryption/TwofishBehaviour.cs` and `MD5Behaviour.cs`.
//! It applies to game-server traffic only: the client stream starting with the 65-byte `0x91`
//! Game Server Login and everything after it, in both directions.
//!
//! # Wire facts (RFC-0002 §5, §9)
//!
//! - The 128-bit Twofish key is the 32-bit connection seed (the game-server AuthID sent as the
//!   raw 4-byte seed), repeated four times.
//! - UO loads both key words and block words **big-endian**, the opposite of the byte order used
//!   by the Twofish test vectors (and by the `twofish` crate). This module reverses every 4-byte
//!   key word and block word around the crate so it computes ModernUO's and ClassicUO's exact
//!   block function.
//! - A 256-byte cipher table starts as the identity `[0..=255]` and is then encrypted in place,
//!   16 bytes at a time, with Twofish. This step is called a *refresh*.
//! - **Client -> Server** ([`GameCipher::decrypt_client`]): every byte is XORed with the cipher
//!   table; after 256 bytes the table is refreshed again (re-encrypted in place) and the XOR
//!   restarts at index 0.
//! - **Server -> Client** ([`GameCipher::encrypt_server`]): every byte is XORed with the MD5
//!   digest of the **first** cipher table, cycling over the 16 digest bytes. The digest is never
//!   recomputed, even after client-stream refreshes.
//! - Both directions are plain XOR keystreams, so encrypting and decrypting are the same
//!   operation and the two streams advance independently.
//!
//! With Huffman compression enabled (`S -> C`, after `0x91`), compress FIRST and then encrypt
//! (RFC-0002 §5). That ordering lives in `uo-net`; this module is a pure byte transform.

use md5::{Digest, Md5};
use twofish::Twofish;
use twofish::cipher::generic_array::GenericArray;
use twofish::cipher::{BlockEncrypt, KeyInit};

/// Size in bytes of the Twofish-encrypted XOR table driving the `C -> S` stream.
pub const CIPHER_TABLE_SIZE: usize = 256;

/// Size in bytes of the MD5-derived key driving the `S -> C` stream.
pub const XOR_KEY_SIZE: usize = 16;

/// Total size in bytes of the `0x91` Game Server Login packet probed by [`GameCipher::try_detect`].
pub const GAME_LOGIN_LENGTH: usize = 65;

/// Packet ID of the `0x91` Game Server Login packet.
const GAME_LOGIN_PACKET_ID: u8 = 0x91;

/// Twofish block size in bytes.
const BLOCK_SIZE: usize = 16;

/// Stateful Twofish + MD5 game stream cipher for one connection.
///
/// The client (`C -> S`) and server (`S -> C`) keystreams have independent positions and both
/// advance only when used. Create one cipher per connection and keep it for the whole session.
#[derive(Debug, Clone)]
pub struct GameCipher {
    twofish: Twofish,
    /// Current `C -> S` XOR table (the identity table encrypted `n` times with Twofish).
    cipher_table: [u8; CIPHER_TABLE_SIZE],
    /// MD5 of the first cipher table; the `S -> C` XOR key.
    xor_key: [u8; XOR_KEY_SIZE],
    /// Index in `cipher_table` of the next `C -> S` byte (`0..=256`).
    recv_pos: usize,
    /// Index in `xor_key` of the next `S -> C` byte (`0..16`).
    send_pos: u8,
}

impl GameCipher {
    /// Creates a cipher for a connection keyed by its 32-bit seed, with both streams at byte 0.
    #[must_use]
    pub fn new(seed: u32) -> Self {
        // UO builds the 128-bit key by repeating the big-endian seed four times.
        let seed_bytes = seed.to_be_bytes();
        let mut key = [0u8; 16];
        for (i, byte) in key.iter_mut().enumerate() {
            *byte = seed_bytes[i % 4];
        }

        // UO loads key words big-endian and the `twofish` crate little-endian: hand the crate
        // the key with every 4-byte word reversed so both compute the same key schedule.
        swap_word_bytes(&mut key);

        let mut cipher = Self {
            twofish: twofish_128(&key),
            cipher_table: std::array::from_fn(|i| i as u8),
            xor_key: [0; XOR_KEY_SIZE],
            recv_pos: 0,
            send_pos: 0,
        };
        cipher.refresh_cipher_table();
        cipher.xor_key = md5_digest(&cipher.cipher_table);
        cipher
    }

    /// Re-encrypts the whole cipher table in place, 16 bytes at a time, and resets the
    /// `C -> S` stream position to 0.
    fn refresh_cipher_table(&mut self) {
        encrypt_table(&self.twofish, &mut self.cipher_table);
        self.recv_pos = 0;
    }

    /// Decrypts Client -> Server bytes in place (Twofish-table XOR stream).
    ///
    /// Feed the bytes of the client stream in arrival order, starting with the first byte after
    /// the raw 4-byte seed. The cipher table is re-keyed automatically every 256 bytes.
    pub fn decrypt_client(&mut self, buf: &mut [u8]) {
        let mut rest = buf;
        while !rest.is_empty() {
            if self.recv_pos >= CIPHER_TABLE_SIZE {
                self.refresh_cipher_table();
            }
            let take = (CIPHER_TABLE_SIZE - self.recv_pos).min(rest.len());
            let (chunk, tail) = rest.split_at_mut(take);
            let key = self.cipher_table.iter().skip(self.recv_pos);
            for (byte, table_byte) in chunk.iter_mut().zip(key) {
                *byte ^= table_byte;
            }
            self.recv_pos += take;
            rest = tail;
        }
    }

    /// Encrypts Server -> Client bytes in place (MD5-derived XOR stream).
    ///
    /// Call it once per contiguous run of outgoing bytes, in send order. The 16-byte key cycles
    /// continuously across calls.
    pub fn encrypt_server(&mut self, buf: &mut [u8]) {
        let key = self.xor_key.iter().cycle().skip(usize::from(self.send_pos));
        for (byte, key_byte) in buf.iter_mut().zip(key) {
            *byte ^= key_byte;
        }
        // 256 is a multiple of the 16-byte key length, so truncating the sum keeps it exact.
        self.send_pos = ((usize::from(self.send_pos) + buf.len()) & 0x0F) as u8;
    }

    /// Probes the first 65 bytes of an encrypted game login (the `0x91` packet).
    ///
    /// Returns a cipher positioned so that it continues the client stream immediately AFTER those
    /// 65 bytes (server stream at 0), or `None` when the bytes do not decrypt to a `0x91`
    /// packet (e.g. an unencrypted login or garbage). The probe never consumes the caller's
    /// bytes: the 65 login bytes must still be decrypted with a fresh cipher to recover the
    /// packet itself.
    #[must_use]
    pub fn try_detect(seed: u32, encrypted_65: &[u8]) -> Option<Self> {
        let login = encrypted_65.get(..GAME_LOGIN_LENGTH)?;

        let mut cipher = Self::new(seed);
        let mut scratch = [0u8; GAME_LOGIN_LENGTH];
        scratch.copy_from_slice(login);
        cipher.decrypt_client(&mut scratch);

        (scratch[0] == GAME_LOGIN_PACKET_ID).then_some(cipher)
    }
}

/// Builds the 128-bit Twofish engine used by UO.
///
/// `new_from_slice` only rejects key lengths outside `{16, 24, 32}`, so the fallback branch is
/// unreachable for a fixed 16-byte key; it merely avoids a panicking conversion.
fn twofish_128(key: &[u8; 16]) -> Twofish {
    match Twofish::new_from_slice(key) {
        Ok(cipher) => cipher,
        Err(_) => Twofish::new(GenericArray::from_slice(&[0u8; 32])),
    }
}

/// Reverses the byte order of every 4-byte word of a 16-byte buffer (key or block).
fn swap_word_bytes(block: &mut [u8]) {
    for word in block.as_chunks_mut::<4>().0 {
        word.reverse();
    }
}

/// Encrypts the 256-byte table in place, one 16-byte block at a time.
fn encrypt_table(twofish: &Twofish, table: &mut [u8; CIPHER_TABLE_SIZE]) {
    for block in table.as_chunks_mut::<BLOCK_SIZE>().0 {
        // UO loads every 32-bit Twofish word big-endian; the `twofish` crate loads it
        // little-endian. Reverse each 4-byte word on the way in and out so the crate computes
        // exactly the block function ModernUO and ClassicUO implement.
        swap_word_bytes(block);
        twofish.encrypt_block(GenericArray::from_mut_slice(block));
        swap_word_bytes(block);
    }
}

/// MD5 digest of `data` as 16 raw bytes (the same bytes as .NET `MD5.HashData`).
fn md5_digest(data: &[u8]) -> [u8; XOR_KEY_SIZE] {
    let mut hasher = Md5::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut key = [0u8; XOR_KEY_SIZE];
    key.copy_from_slice(&digest);
    key
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    /// Test-only transcription of ModernUO `TwofishEngine.cs` (which computes the same block
    /// function as ClassicUO `TwofishBehaviour.cs`, loading 32-bit words big-endian).
    ///
    /// It cross-checks the byte-order adapter wrapped around the little-endian `twofish` crate,
    /// and is itself pinned against the official Twofish-128 key schedule and test vector.
    mod reference {
        const SK_STEP: u32 = 0x0202_0202;
        const SK_BUMP: u32 = 0x0101_0101;
        const SK_ROTL: u32 = 9;
        const RS_GF_FDBK: u32 = 0x14D;
        const MDS_GF_FDBK: u32 = 0x169;

        /// Byte permutation `q0` applied by the keyed S-boxes (Twofish `t0`).
        #[rustfmt::skip]
        const P0: [u8; 256] = [
        0xA9, 0x67, 0xB3, 0xE8, 0x04, 0xFD, 0xA3, 0x76, 0x9A, 0x92, 0x80, 0x78, 0xE4, 0xDD, 0xD1, 0x38,
        0x0D, 0xC6, 0x35, 0x98, 0x18, 0xF7, 0xEC, 0x6C, 0x43, 0x75, 0x37, 0x26, 0xFA, 0x13, 0x94, 0x48,
        0xF2, 0xD0, 0x8B, 0x30, 0x84, 0x54, 0xDF, 0x23, 0x19, 0x5B, 0x3D, 0x59, 0xF3, 0xAE, 0xA2, 0x82,
        0x63, 0x01, 0x83, 0x2E, 0xD9, 0x51, 0x9B, 0x7C, 0xA6, 0xEB, 0xA5, 0xBE, 0x16, 0x0C, 0xE3, 0x61,
        0xC0, 0x8C, 0x3A, 0xF5, 0x73, 0x2C, 0x25, 0x0B, 0xBB, 0x4E, 0x89, 0x6B, 0x53, 0x6A, 0xB4, 0xF1,
        0xE1, 0xE6, 0xBD, 0x45, 0xE2, 0xF4, 0xB6, 0x66, 0xCC, 0x95, 0x03, 0x56, 0xD4, 0x1C, 0x1E, 0xD7,
        0xFB, 0xC3, 0x8E, 0xB5, 0xE9, 0xCF, 0xBF, 0xBA, 0xEA, 0x77, 0x39, 0xAF, 0x33, 0xC9, 0x62, 0x71,
        0x81, 0x79, 0x09, 0xAD, 0x24, 0xCD, 0xF9, 0xD8, 0xE5, 0xC5, 0xB9, 0x4D, 0x44, 0x08, 0x86, 0xE7,
        0xA1, 0x1D, 0xAA, 0xED, 0x06, 0x70, 0xB2, 0xD2, 0x41, 0x7B, 0xA0, 0x11, 0x31, 0xC2, 0x27, 0x90,
        0x20, 0xF6, 0x60, 0xFF, 0x96, 0x5C, 0xB1, 0xAB, 0x9E, 0x9C, 0x52, 0x1B, 0x5F, 0x93, 0x0A, 0xEF,
        0x91, 0x85, 0x49, 0xEE, 0x2D, 0x4F, 0x8F, 0x3B, 0x47, 0x87, 0x6D, 0x46, 0xD6, 0x3E, 0x69, 0x64,
        0x2A, 0xCE, 0xCB, 0x2F, 0xFC, 0x97, 0x05, 0x7A, 0xAC, 0x7F, 0xD5, 0x1A, 0x4B, 0x0E, 0xA7, 0x5A,
        0x28, 0x14, 0x3F, 0x29, 0x88, 0x3C, 0x4C, 0x02, 0xB8, 0xDA, 0xB0, 0x17, 0x55, 0x1F, 0x8A, 0x7D,
        0x57, 0xC7, 0x8D, 0x74, 0xB7, 0xC4, 0x9F, 0x72, 0x7E, 0x15, 0x22, 0x12, 0x58, 0x07, 0x99, 0x34,
        0x6E, 0x50, 0xDE, 0x68, 0x65, 0xBC, 0xDB, 0xF8, 0xC8, 0xA8, 0x2B, 0x40, 0xDC, 0xFE, 0x32, 0xA4,
        0xCA, 0x10, 0x21, 0xF0, 0xD3, 0x5D, 0x0F, 0x00, 0x6F, 0x9D, 0x36, 0x42, 0x4A, 0x5E, 0xC1, 0xE0
        ];

        /// Byte permutation `q1` applied by the keyed S-boxes (Twofish `t1`).
        #[rustfmt::skip]
        const P1: [u8; 256] = [
        0x75, 0xF3, 0xC6, 0xF4, 0xDB, 0x7B, 0xFB, 0xC8, 0x4A, 0xD3, 0xE6, 0x6B, 0x45, 0x7D, 0xE8, 0x4B,
        0xD6, 0x32, 0xD8, 0xFD, 0x37, 0x71, 0xF1, 0xE1, 0x30, 0x0F, 0xF8, 0x1B, 0x87, 0xFA, 0x06, 0x3F,
        0x5E, 0xBA, 0xAE, 0x5B, 0x8A, 0x00, 0xBC, 0x9D, 0x6D, 0xC1, 0xB1, 0x0E, 0x80, 0x5D, 0xD2, 0xD5,
        0xA0, 0x84, 0x07, 0x14, 0xB5, 0x90, 0x2C, 0xA3, 0xB2, 0x73, 0x4C, 0x54, 0x92, 0x74, 0x36, 0x51,
        0x38, 0xB0, 0xBD, 0x5A, 0xFC, 0x60, 0x62, 0x96, 0x6C, 0x42, 0xF7, 0x10, 0x7C, 0x28, 0x27, 0x8C,
        0x13, 0x95, 0x9C, 0xC7, 0x24, 0x46, 0x3B, 0x70, 0xCA, 0xE3, 0x85, 0xCB, 0x11, 0xD0, 0x93, 0xB8,
        0xA6, 0x83, 0x20, 0xFF, 0x9F, 0x77, 0xC3, 0xCC, 0x03, 0x6F, 0x08, 0xBF, 0x40, 0xE7, 0x2B, 0xE2,
        0x79, 0x0C, 0xAA, 0x82, 0x41, 0x3A, 0xEA, 0xB9, 0xE4, 0x9A, 0xA4, 0x97, 0x7E, 0xDA, 0x7A, 0x17,
        0x66, 0x94, 0xA1, 0x1D, 0x3D, 0xF0, 0xDE, 0xB3, 0x0B, 0x72, 0xA7, 0x1C, 0xEF, 0xD1, 0x53, 0x3E,
        0x8F, 0x33, 0x26, 0x5F, 0xEC, 0x76, 0x2A, 0x49, 0x81, 0x88, 0xEE, 0x21, 0xC4, 0x1A, 0xEB, 0xD9,
        0xC5, 0x39, 0x99, 0xCD, 0xAD, 0x31, 0x8B, 0x01, 0x18, 0x23, 0xDD, 0x1F, 0x4E, 0x2D, 0xF9, 0x48,
        0x4F, 0xF2, 0x65, 0x8E, 0x78, 0x5C, 0x58, 0x19, 0x8D, 0xE5, 0x98, 0x57, 0x67, 0x7F, 0x05, 0x64,
        0xAF, 0x63, 0xB6, 0xFE, 0xF5, 0xB7, 0x3C, 0xA5, 0xCE, 0xE9, 0x68, 0x44, 0xE0, 0x4D, 0x43, 0x69,
        0x29, 0x2E, 0xAC, 0x15, 0x59, 0xA8, 0x0A, 0x9E, 0x6E, 0x47, 0xDF, 0x34, 0x35, 0x6A, 0xCF, 0xDC,
        0x22, 0xC9, 0xC0, 0x9B, 0x89, 0xD4, 0xED, 0xAB, 0x12, 0xA2, 0x0D, 0x52, 0xBB, 0x02, 0x2F, 0xA9,
        0xD7, 0x61, 0x1E, 0xB4, 0x50, 0x04, 0xF6, 0xC2, 0x16, 0x25, 0x86, 0x56, 0x55, 0x09, 0xBE, 0x91
        ];

        /// Round function of a keyed S-box word: three permutation layers keyed by `(k0, k2)`
        /// followed by the MDS matrix multiply.
        fn f32(x: u32, k0: u32, k2: u32) -> u32 {
            let mut b = [x as u8, (x >> 8) as u8, (x >> 16) as u8, (x >> 24) as u8];

            b[0] = P0[usize::from(b[0])] ^ k2 as u8;
            b[1] = P1[usize::from(b[1])] ^ (k2 >> 8) as u8;
            b[2] = P0[usize::from(b[2])] ^ (k2 >> 16) as u8;
            b[3] = P1[usize::from(b[3])] ^ (k2 >> 24) as u8;

            b[0] = P0[usize::from(b[0])] ^ k0 as u8;
            b[1] = P0[usize::from(b[1])] ^ (k0 >> 8) as u8;
            b[2] = P1[usize::from(b[2])] ^ (k0 >> 16) as u8;
            b[3] = P1[usize::from(b[3])] ^ (k0 >> 24) as u8;

            mds_multiply(
                P1[usize::from(b[0])],
                P0[usize::from(b[1])],
                P1[usize::from(b[2])],
                P0[usize::from(b[3])],
            )
        }

        fn lfsr1(v: u32) -> u32 {
            v ^ lfsr4(v)
        }

        fn lfsr2(v: u32) -> u32 {
            v ^ lfsr3(v) ^ lfsr4(v)
        }

        fn lfsr3(v: u32) -> u32 {
            (v >> 1) ^ if v & 0x01 != 0 { MDS_GF_FDBK / 2 } else { 0 }
        }

        fn lfsr4(v: u32) -> u32 {
            (v >> 2)
                ^ if v & 0x02 != 0 { MDS_GF_FDBK / 2 } else { 0 }
                ^ if v & 0x01 != 0 { MDS_GF_FDBK / 4 } else { 0 }
        }

        /// MDS matrix multiply over GF(2^8) producing one output word.
        fn mds_multiply(b0: u8, b1: u8, b2: u8, b3: u8) -> u32 {
            let (b0, b1, b2, b3) = (u32::from(b0), u32::from(b1), u32::from(b2), u32::from(b3));
            let m0 = b0 ^ lfsr2(b1) ^ lfsr1(b2) ^ lfsr1(b3);
            let m1 = lfsr1(b0) ^ lfsr2(b1) ^ lfsr2(b2) ^ b3;
            let m2 = lfsr2(b0) ^ lfsr1(b1) ^ b2 ^ lfsr2(b3);
            let m3 = lfsr2(b0) ^ b1 ^ lfsr2(b2) ^ lfsr1(b3);
            m0 | (m1 << 8) | (m2 << 16) | (m3 << 24)
        }

        /// (12, 8) Reed-Solomon code over GF(256): derives one S-box key from two key words.
        fn rs_mds_encode(k0: u32, k1: u32) -> u32 {
            let mut r: u32 = 0;
            for i in 0..2 {
                r ^= if i > 0 { k0 } else { k1 };
                for _ in 0..4 {
                    let v1 = (r >> 24) as u8;
                    let v2 = u32::from(
                        ((u16::from(v1) << 1) ^ if v1 & 0x80 != 0 { RS_GF_FDBK as u16 } else { 0 })
                            & 0xFF,
                    );
                    let v3 = u32::from(
                        ((v1 >> 1) & 0x7F)
                            ^ if v1 & 1 != 0 {
                                (RS_GF_FDBK >> 1) as u8
                            } else {
                                0
                            }
                            ^ v2 as u8,
                    );
                    r = (r << 8) ^ (v3 << 24) ^ (v2 << 16) ^ (v3 << 8) ^ u32::from(v1);
                }
            }
            r
        }

        /// ModernUO `TwofishEngine`: 128-bit key schedule and block encryption.
        pub(super) struct RefTwofish {
            pub(super) sub_keys: [u32; 40],
            sbox_keys: [u32; 2],
        }

        impl RefTwofish {
            pub(super) fn new(key: &[u8; 16]) -> Self {
                let word = |i: usize| {
                    u32::from_be_bytes([key[4 * i], key[4 * i + 1], key[4 * i + 2], key[4 * i + 3]])
                };
                let (k0, k1, k2, k3) = (word(0), word(1), word(2), word(3));

                let mut sub_keys = [0u32; 40];
                for i in 0..20u32 {
                    let a = f32(i * SK_STEP, k0, k2);
                    let b = f32(i * SK_STEP + SK_BUMP, k1, k3).rotate_left(8);
                    sub_keys[(2 * i) as usize] = a.wrapping_add(b);
                    sub_keys[(2 * i + 1) as usize] =
                        a.wrapping_add(b.wrapping_mul(2)).rotate_left(SK_ROTL);
                }

                Self {
                    sub_keys,
                    sbox_keys: [rs_mds_encode(k2, k3), rs_mds_encode(k0, k1)],
                }
            }

            /// Encrypts one 16-byte block in place, loading and storing words big-endian.
            pub(super) fn encrypt_block(&self, block: &mut [u8; 16]) {
                let mut x = [0u32; 4];
                for (i, word) in x.iter_mut().enumerate() {
                    *word = u32::from_be_bytes([
                        block[4 * i],
                        block[4 * i + 1],
                        block[4 * i + 2],
                        block[4 * i + 3],
                    ]);
                }

                for (word, key) in x.iter_mut().zip(&self.sub_keys[..4]) {
                    *word ^= key;
                }

                for r in 0..16usize {
                    let t0 = f32(x[0], self.sbox_keys[0], self.sbox_keys[1]);
                    let t1 = f32(x[1].rotate_left(8), self.sbox_keys[0], self.sbox_keys[1]);

                    x[3] = x[3].rotate_left(1);
                    x[2] ^= t0.wrapping_add(t1).wrapping_add(self.sub_keys[8 + 2 * r]);
                    x[3] ^= t0
                        .wrapping_add(t1.wrapping_mul(2))
                        .wrapping_add(self.sub_keys[8 + 2 * r + 1]);
                    x[2] = x[2].rotate_right(1);

                    if r < 15 {
                        x.swap(0, 2);
                        x.swap(1, 3);
                    }
                }

                for (word, key) in x.iter_mut().zip(&self.sub_keys[4..8]) {
                    *word ^= key;
                }

                for (i, word) in x.iter().enumerate() {
                    block[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
                }
            }

            /// Encrypts a byte buffer block by block, in place.
            pub(super) fn encrypt(&self, buf: &mut [u8]) {
                for block in buf.as_chunks_mut::<16>().0 {
                    self.encrypt_block(block);
                }
            }
        }
    }

    use reference::RefTwofish;

    /// Official Twofish-128 round subkeys for an all-zero key (Twofish AES submission).
    const OFFICIAL_ZERO_KEY_SUBKEYS: [u32; 40] = [
        0x52C54DDE, 0x11F0626D, 0x7CAC9D4A, 0x4D1B4AAA, 0xB7B83A10, 0x1E7D0BEB, 0xEE9C341F,
        0xCFE14BE4, 0xF98FFEF9, 0x9C5B3C17, 0x15A48310, 0x342A4D81, 0x424D89FE, 0xC14724A7,
        0x311B834C, 0xFDE87320, 0x3302778F, 0x26CD67B4, 0x7A6C6362, 0xC2BAF60E, 0x3411B994,
        0xD972C87F, 0x84ADB1EA, 0xA7DEE434, 0x54D2960F, 0xA2F7CAA8, 0xA6B8FF8C, 0x8014C425,
        0x6A748D1C, 0xEDBAF720, 0x928EF78C, 0x0338EE13, 0x9949D6BE, 0xC8314176, 0x07C07D68,
        0xECAE7EA7, 0x1FE71844, 0x85C05C89, 0xF298311E, 0x696EA672,
    ];

    /// Official Twofish-128 ciphertext of a zero block under a zero key (little-endian words).
    const OFFICIAL_ZERO_BLOCK: [u8; 16] = [
        0x9F, 0x58, 0x9F, 0x5C, 0xF6, 0x12, 0x2C, 0x32, 0xB6, 0xBF, 0xEC, 0x2F, 0x2A, 0xE8, 0xC3,
        0x5A,
    ];

    /// Seeds covering corner cases: zero, all-ones patterns and typical AuthIDs.
    const SAMPLE_SEEDS: [u32; 8] = [
        0x0000_0000,
        0x0000_0001,
        0x0102_0304,
        0x1234_5678,
        0x7F00_0001,
        0xCAFEBABE,
        0xDEAD_BEEF,
        0xFFFF_FFFF,
    ];

    /// UO key schedule: the big-endian seed repeated four times.
    fn key_bytes(seed: u32) -> [u8; 16] {
        let mut key = [0u8; 16];
        for (i, byte) in key.iter_mut().enumerate() {
            *byte = seed.to_be_bytes()[i % 4];
        }
        key
    }

    fn md5_of(data: &[u8]) -> [u8; XOR_KEY_SIZE] {
        let mut hasher = Md5::new();
        hasher.update(data);
        let mut digest = [0u8; XOR_KEY_SIZE];
        digest.copy_from_slice(&hasher.finalize());
        digest
    }

    /// Encrypts `table` block by block with the reference engine, in place.
    fn reference_encrypt(table: &mut [u8], engine: &RefTwofish) {
        engine.encrypt(table);
    }

    #[test]
    fn reference_engine_matches_official_twofish_vectors() {
        let engine = RefTwofish::new(&[0u8; 16]);
        assert_eq!(engine.sub_keys, OFFICIAL_ZERO_KEY_SUBKEYS);

        let mut crate_block = [0u8; 16];
        twofish_128(&[0u8; 16]).encrypt_block(GenericArray::from_mut_slice(&mut crate_block));
        assert_eq!(crate_block, OFFICIAL_ZERO_BLOCK);

        // UO loads words big-endian, so the very same ciphertext appears with each 4-byte word
        // reversed.
        let mut uo_block = [0u8; 16];
        engine.encrypt_block(&mut uo_block);
        let mut expected = OFFICIAL_ZERO_BLOCK;
        swap_word_bytes(&mut expected);
        assert_eq!(uo_block, expected);
    }

    #[test]
    fn cipher_table_matches_modernuo_engine_for_every_block_and_rekey() {
        for seed in SAMPLE_SEEDS {
            let engine = RefTwofish::new(&key_bytes(seed));

            // First refresh: the identity table encrypted block by block (all 16 blocks).
            let mut first: Vec<u8> = (0..=255u8).collect();
            reference_encrypt(&mut first, &engine);

            let mut cipher = GameCipher::new(seed);
            assert_eq!(
                cipher.cipher_table.as_slice(),
                first.as_slice(),
                "seed {seed:#010x}"
            );
            assert_eq!(cipher.xor_key, md5_of(&first), "seed {seed:#010x}");
            assert_eq!(cipher.recv_pos, 0);
            assert_eq!(cipher.send_pos, 0);

            // Regression guard: UO loads KEY words big-endian as well. Handing the little-endian
            // crate the unswapped key derives a different schedule for every seed whose bytes
            // are not uniform (uniform seeds such as 0 and 0xFFFF_FFFF are swap-invariant).
            let bytes = seed.to_be_bytes();
            if bytes.iter().any(|b| *b != bytes[0]) {
                let unswapped: [u8; 16] = std::array::from_fn(|i| seed.to_be_bytes()[i % 4]);
                let mut wrong: [u8; CIPHER_TABLE_SIZE] = std::array::from_fn(|i| i as u8);
                encrypt_table(&twofish_128(&unswapped), &mut wrong);
                assert_ne!(wrong.as_slice(), first.as_slice(), "seed {seed:#010x}");
            }

            // XOR is symmetric, so decrypting zeroes yields the keystream itself.
            let mut keystream = vec![0u8; 256];
            cipher.decrypt_client(&mut keystream);
            assert_eq!(keystream, first);

            // The table is re-keyed in place exactly at each 256-byte boundary: byte 257 already
            // uses the twice-encrypted table and byte 513 the three-times-encrypted one.
            let mut second = first.clone();
            reference_encrypt(&mut second, &engine);
            let mut third = second.clone();
            reference_encrypt(&mut third, &engine);

            let mut tail = vec![0u8; 512];
            cipher.decrypt_client(&mut tail);
            assert_eq!(&tail[..256], second.as_slice(), "seed {seed:#010x}");
            assert_eq!(&tail[256..], third.as_slice(), "seed {seed:#010x}");
            assert_eq!(
                cipher.cipher_table.as_slice(),
                third.as_slice(),
                "seed {seed:#010x}"
            );

            // The server key is the digest of the FIRST table and survives every re-key.
            assert_eq!(cipher.xor_key, md5_of(&first));
        }
    }

    #[test]
    fn client_stream_roundtrip_crosses_several_table_rekeys() {
        let seed = 0x1357_2468;
        // 4 full tables plus a partial fifth one.
        let plaintext: Vec<u8> = (0..1100u32)
            .map(|i| (i.wrapping_mul(7) + i / 256) as u8)
            .collect();

        let mut wire = plaintext.clone();
        let mut client = GameCipher::new(seed);
        let mut server = GameCipher::new(seed);

        // Uneven chunks on each side simulate arbitrary TCP segmentation.
        let send_chunks = [1usize, 7, 16, 241, 256, 257, 300, 22];
        let recv_chunks = [65usize, 4, 200, 500, 331];
        let mut sent_up_to = 0;
        for &size in &send_chunks {
            let end = (sent_up_to + size).min(wire.len());
            client.decrypt_client(&mut wire[sent_up_to..end]);
            sent_up_to = end;
            if sent_up_to == wire.len() {
                break;
            }
        }
        assert_eq!(sent_up_to, wire.len());
        assert_ne!(wire, plaintext);

        let mut received_up_to = 0;
        for &size in &recv_chunks {
            let end = (received_up_to + size).min(wire.len());
            server.decrypt_client(&mut wire[received_up_to..end]);
            received_up_to = end;
            if received_up_to == wire.len() {
                break;
            }
        }
        assert_eq!(received_up_to, wire.len());
        assert_eq!(wire, plaintext);

        // Each 256-byte segment uses a different table, so the keystream is not periodic.
        let mut keystream = vec![0u8; CIPHER_TABLE_SIZE * 3];
        GameCipher::new(seed).decrypt_client(&mut keystream);
        let (a, rest) = keystream.split_at(CIPHER_TABLE_SIZE);
        let (b, c) = rest.split_at(CIPHER_TABLE_SIZE);
        assert_ne!(a, b);
        assert_ne!(b, c);
        assert_ne!(a, c);
    }

    #[test]
    fn server_stream_roundtrip_covers_all_16_key_positions() {
        let seed = 0x0BAD_F00D;
        // 131 bytes: every key offset is used several times across the 16-byte wrap.
        let plaintext: Vec<u8> = (0..131u32).map(|i| (i * 37 % 251) as u8).collect();
        let mut wire = plaintext.clone();

        let mut sender = GameCipher::new(seed);
        let mut receiver = GameCipher::new(seed);

        // Chunk lengths are pairwise distinct mod 16 so every rotation of the key is exercised.
        let chunks = [
            1usize, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17,
        ];
        let mut offset = 0;
        for &size in &chunks {
            let end = (offset + size).min(wire.len());
            sender.encrypt_server(&mut wire[offset..end]);
            offset = end;
            if offset == wire.len() {
                break;
            }
        }
        assert_eq!(offset, wire.len());
        assert_ne!(wire, plaintext);

        offset = 0;
        for &size in chunks.iter().rev() {
            let end = (offset + size).min(wire.len());
            receiver.encrypt_server(&mut wire[offset..end]);
            offset = end;
            if offset == wire.len() {
                break;
            }
        }
        assert_eq!(wire, plaintext);
        assert_eq!(sender.send_pos, receiver.send_pos);

        // The two streams are independent: the client stream was never touched.
        assert_eq!(sender.recv_pos, 0);
        assert_eq!(receiver.recv_pos, 0);
    }

    #[test]
    fn server_keystream_is_md5_of_first_table_in_wrapping_order() {
        let seed = 0x2468_ACE0;
        let cipher = GameCipher::new(seed);
        let key = cipher.xor_key;

        let mut sink = vec![0u8; 37];
        let mut server = cipher.clone();
        server.encrypt_server(&mut sink);
        for (i, byte) in sink.iter().enumerate() {
            assert_eq!(*byte, key[i % XOR_KEY_SIZE]);
        }

        // Re-keying the client table must not change the server keystream.
        let mut after_rekeys = cipher.clone();
        after_rekeys.decrypt_client(&mut vec![0u8; 800]);
        let mut sink_again = vec![0u8; 37];
        after_rekeys.encrypt_server(&mut sink_again);
        assert_eq!(sink_again, sink);

        // A clone is an independent copy: advancing it leaves the original untouched.
        let mut advanced = cipher.clone();
        advanced.encrypt_server(&mut [0u8; 5]);
        let mut resume = advanced.clone();
        let mut head = [0u8; 3];
        let mut rotated = [0u8; 16];
        resume.encrypt_server(&mut head);
        resume.encrypt_server(&mut rotated);
        assert_eq!(head, key[5..8]);
        assert_eq!(advanced.send_pos, 5);
        assert_eq!(resume.send_pos, 8);

        // `rotated` consumed key positions 8..16 then 0..8.
        let mut expected = [0u8; 16];
        expected[..8].copy_from_slice(&key[8..16]);
        expected[8..].copy_from_slice(&key[..8]);
        assert_eq!(rotated, expected);
    }

    #[test]
    fn detect_accepts_encrypted_game_login_and_rejects_garbage() {
        let seed = 0x1357_2468u32;

        // A plaintext 0x91 packet: id, auth id (the seed), 30-byte user, 30-byte password.
        let padded = |text: &[u8]| -> Vec<u8> {
            let mut field = text.to_vec();
            field.resize(30, 0);
            field
        };
        let mut login = vec![0x91];
        login.extend_from_slice(&seed.to_be_bytes());
        login.extend_from_slice(&padded(b"hero"));
        login.extend_from_slice(&padded(b"secret"));
        assert_eq!(login.len(), GAME_LOGIN_LENGTH);

        let mut client = GameCipher::new(seed);
        let mut wire = login.clone();
        client.decrypt_client(&mut wire);
        assert_ne!(wire[0], 0x91);

        // An unencrypted login does not decrypt to 0x91 (the keystream byte 0 is not zero).
        assert!(GameCipher::try_detect(seed, &login).is_none());

        let mut server = GameCipher::try_detect(seed, &wire).expect("detect encrypted 0x91");

        // The returned cipher continues the client stream right after the 65 login bytes, while
        // the server stream starts at 0.
        assert_eq!(server.recv_pos, GAME_LOGIN_LENGTH);
        assert_eq!(server.send_pos, 0);

        let tail = [0x02u8, 0x06, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x73, 0x2A];
        let mut wire_tail = tail.to_vec();
        client.decrypt_client(&mut wire_tail);
        let encrypted_tail = wire_tail.clone();
        server.decrypt_client(&mut wire_tail);
        assert_eq!(wire_tail, tail);

        // A fresh cipher that first skipped the 65 login bytes yields the same continuation.
        let mut fresh = GameCipher::new(seed);
        let mut recovered = wire.clone();
        fresh.decrypt_client(&mut recovered);
        assert_eq!(recovered, login);
        let mut via_fresh = encrypted_tail;
        fresh.decrypt_client(&mut via_fresh);
        assert_eq!(via_fresh, tail);

        // Garbage, truncated and wrongly seeded inputs are rejected.
        assert!(GameCipher::try_detect(seed, &[0xA5; GAME_LOGIN_LENGTH]).is_none());
        assert!(GameCipher::try_detect(seed, &[]).is_none());
        assert!(GameCipher::try_detect(seed, &[0x91; 21]).is_none());
        assert!(GameCipher::try_detect(seed, &wire[..GAME_LOGIN_LENGTH - 1]).is_none());
        assert!(GameCipher::try_detect(seed ^ 0x0000_0001, &wire).is_none());
    }
}
