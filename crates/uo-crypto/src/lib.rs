//! Ultima Online wire compression (static Huffman) and stream encryption.
//!
//! All tables and key schedules are verified directly against ModernUO and ClassicUO.

pub mod game_cipher;
pub mod huffman;
pub mod login_cipher;

use thiserror::Error;

/// Policy governing whether encrypted and/or unencrypted UO clients are accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EncryptionPolicy {
    /// Accept unencrypted clients only (ClassicUO default `encryption = 0`).
    UnencryptedOnly,
    /// Accept encrypted clients only (unmodified OSI/EA clients).
    EncryptedOnly,
    /// Auto-detect per connection (ModernUO/POL default for broad client compatibility).
    #[default]
    Auto,
}

impl EncryptionPolicy {
    /// Returns `true` if unencrypted connections are allowed.
    #[must_use]
    pub const fn allows_unencrypted(self) -> bool {
        matches!(self, Self::UnencryptedOnly | Self::Auto)
    }

    /// Returns `true` if encrypted connections are allowed.
    #[must_use]
    pub const fn allows_encrypted(self) -> bool {
        matches!(self, Self::EncryptedOnly | Self::Auto)
    }
}

/// Errors produced by UO wire compression or encryption routines.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CryptoError {
    /// Input exceeded maximum compressible UO frame size (`> 65_535` bytes output budget).
    #[error("huffman compression buffer overflow")]
    CompressionOverflow,
    /// Decompressed output exceeded caller's maximum output buffer cap.
    #[error("huffman decompression output limit exceeded ({limit} bytes)")]
    DecompressionOverflow {
        /// Configured byte cap.
        limit: usize,
    },
    /// Stream cipher detection failed to match known UO keys.
    #[error("failed to detect client encryption scheme")]
    EncryptionDetectionFailed,
}
