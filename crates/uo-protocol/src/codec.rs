//! Safe big-endian / mixed-endian binary reader and writer for UO packets.

use std::net::Ipv4Addr;
use thiserror::Error;
use uo_types::{MAX_PACKET_SIZE, Serial};

/// Errors produced when decoding or encoding a UO wire packet.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    /// Packet buffer ended before the expected field could be read.
    #[error("unexpected EOF in packet (needed {needed} bytes, remaining {remaining})")]
    UnexpectedEof {
        /// Bytes required by the field.
        needed: usize,
        /// Bytes remaining in the slice.
        remaining: usize,
    },
    /// Packet ID byte did not match the expected packet type.
    #[error("unexpected packet id 0x{found:02X} (expected 0x{expected:02X})")]
    UnexpectedPacketId {
        /// Expected packet ID.
        expected: u8,
        /// Actual packet ID found on the wire.
        found: u8,
    },
    /// Dynamic packet length header was `< 3` or did not match frame size.
    #[error("invalid dynamic packet length {length}")]
    InvalidDynamicLength {
        /// Raw length value from bytes `[1..3]`.
        length: usize,
    },
    /// Packet exceeds the 16-bit UO wire limit (`65_535` bytes).
    #[error("packet exceeds maximum UO wire length ({len} > {MAX_PACKET_SIZE})")]
    PacketTooLarge {
        /// Attempted packet byte length.
        len: usize,
    },
    /// Invalid or corrupt compressed payload (e.g., zlib inside `0xDD`).
    #[error("invalid compressed packet payload: {0}")]
    InvalidCompression(String),
    /// A field holds a value its wire form cannot carry or that the protocol does not define.
    #[error("{field} out of range: 0x{value:X}")]
    FieldOutOfRange {
        /// Which field.
        field: &'static str,
        /// The offending value.
        value: u32,
    },
}

/// Zero-copy, bounds-checked binary reader over a single UO packet frame.
#[derive(Debug, Clone)]
pub struct PacketReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> PacketReader<'a> {
    /// Wraps `buf` starting at byte offset 0.
    #[must_use]
    pub const fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    /// Number of unread bytes remaining.
    #[must_use]
    pub const fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    /// Current cursor position.
    #[must_use]
    pub const fn position(&self) -> usize {
        self.pos
    }

    /// Reads an exact slice of `len` bytes.
    pub fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], ProtocolError> {
        let rem = self.remaining();
        if rem < len {
            return Err(ProtocolError::UnexpectedEof {
                needed: len,
                remaining: rem,
            });
        }
        let slice = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }

    /// Skips `len` bytes safely.
    pub fn skip(&mut self, len: usize) -> Result<(), ProtocolError> {
        let _ = self.read_bytes(len)?;
        Ok(())
    }

    /// Reads an unsigned byte.
    pub fn read_u8(&mut self) -> Result<u8, ProtocolError> {
        Ok(self.read_bytes(1)?[0])
    }

    /// Reads a signed byte (`i8`, used for UO Z coordinates).
    pub fn read_i8(&mut self) -> Result<i8, ProtocolError> {
        Ok(self.read_u8()? as i8)
    }

    /// Reads a big-endian `u16`.
    pub fn read_u16_be(&mut self) -> Result<u16, ProtocolError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    /// Reads a big-endian `i16`.
    pub fn read_i16_be(&mut self) -> Result<i16, ProtocolError> {
        let b = self.read_bytes(2)?;
        Ok(i16::from_be_bytes([b[0], b[1]]))
    }

    /// Reads a big-endian `u32`.
    pub fn read_u32_be(&mut self) -> Result<u32, ProtocolError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Reads a big-endian `i32`.
    pub fn read_i32_be(&mut self) -> Result<i32, ProtocolError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Reads a little-endian `u32`.
    pub fn read_u32_le(&mut self) -> Result<u32, ProtocolError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Reads a big-endian 32-bit UO [`Serial`].
    pub fn read_serial(&mut self) -> Result<Serial, ProtocolError> {
        Ok(Serial::new(self.read_u32_be()?))
    }

    /// Reads a fixed-width Latin-1 field, stopping at the first NUL byte.
    pub fn read_latin1_fixed(&mut self, len: usize) -> Result<String, ProtocolError> {
        let raw = self.read_bytes(len)?;
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        Ok(raw[..end].iter().map(|&b| char::from(b)).collect())
    }

    /// Reads a NUL-terminated UTF-8 / ASCII string consuming remaining bytes up to NUL (or EOF).
    pub fn read_utf8_null(&mut self) -> String {
        let start = self.pos;
        let rem = &self.buf[start..];
        let (slice, advance) = match rem.iter().position(|&b| b == 0) {
            Some(nul) => (&rem[..nul], nul + 1),
            None => (rem, rem.len()),
        };
        self.pos += advance;
        String::from_utf8_lossy(slice).into_owned()
    }

    /// Reads a NUL-terminated Big-Endian UTF-16 string (`0xAD` standard speech, `0xAE`).
    pub fn read_utf16_be_null(&mut self) -> String {
        let mut units = Vec::new();
        while self.remaining() >= 2 {
            let b0 = self.buf[self.pos];
            let b1 = self.buf[self.pos + 1];
            self.pos += 2;
            let unit = u16::from_be_bytes([b0, b1]);
            if unit == 0 {
                break;
            }
            units.push(unit);
        }
        String::from_utf16_lossy(&units)
    }

    /// Reads a normal-order IPv4 address (`[a, b, c, d]`, used in `0x8C`).
    pub fn read_ipv4_normal(&mut self) -> Result<Ipv4Addr, ProtocolError> {
        let b = self.read_bytes(4)?;
        Ok(Ipv4Addr::new(b[0], b[1], b[2], b[3]))
    }

    /// Reads a reversed-octet IPv4 address (`[d, c, b, a]`, used in `0xA8`).
    pub fn read_ipv4_reversed(&mut self) -> Result<Ipv4Addr, ProtocolError> {
        let b = self.read_bytes(4)?;
        Ok(Ipv4Addr::new(b[3], b[2], b[1], b[0]))
    }
}

/// Safe binary writer for fixed and dynamic UO packets.
#[derive(Debug, Clone)]
pub struct PacketWriter {
    buf: Vec<u8>,
    is_dynamic: bool,
}

impl PacketWriter {
    /// Starts a fixed-length packet writer with initial capacity `cap`.
    #[must_use]
    pub fn fixed(packet_id: u8, cap: usize) -> Self {
        let mut buf = Vec::with_capacity(cap);
        buf.push(packet_id);
        Self {
            buf,
            is_dynamic: false,
        }
    }

    /// Starts a dynamic-length packet writer, reserving bytes `[1..3]` for the total `u16 BE` length.
    #[must_use]
    pub fn dynamic(packet_id: u8, cap: usize) -> Self {
        let mut buf = Vec::with_capacity(cap.max(3));
        buf.push(packet_id);
        buf.extend_from_slice(&[0u8, 0u8]);
        Self {
            buf,
            is_dynamic: true,
        }
    }

    /// Writes a single byte.
    pub fn write_u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    /// Writes a signed byte.
    pub fn write_i8(&mut self, v: i8) {
        self.buf.push(v as u8);
    }

    /// Writes a big-endian `u16`.
    pub fn write_u16_be(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    /// Writes a big-endian `i16`.
    pub fn write_i16_be(&mut self, v: i16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    /// Writes a big-endian `u32`.
    pub fn write_u32_be(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    /// Writes a big-endian `i32`.
    pub fn write_i32_be(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    /// Writes a big-endian [`Serial`].
    pub fn write_serial(&mut self, serial: Serial) {
        self.write_u32_be(serial.raw());
    }

    /// Writes raw bytes.
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Writes `count` zero bytes.
    pub fn write_zeros(&mut self, count: usize) {
        self.buf.resize(self.buf.len() + count, 0);
    }

    /// Writes a fixed-width Latin-1 field, NUL-padding or truncating to exactly `width` bytes.
    pub fn write_latin1_fixed(&mut self, text: &str, width: usize) {
        let mut written = 0;
        for ch in text.chars() {
            if written >= width {
                break;
            }
            let b = if u32::from(ch) <= 0xFF {
                ch as u8
            } else {
                b'?'
            };
            self.buf.push(b);
            written += 1;
        }
        if written < width {
            self.write_zeros(width - written);
        }
    }

    /// Writes a NUL-terminated Big-Endian UTF-16 string (`0xAE`).
    pub fn write_utf16_be_null(&mut self, text: &str) {
        for unit in text.encode_utf16() {
            self.buf.extend_from_slice(&unit.to_be_bytes());
        }
        self.buf.extend_from_slice(&[0u8, 0u8]);
    }

    /// Writes an IPv4 address in normal network octet order (`[a, b, c, d]`, used in `0x8C`).
    pub fn write_ipv4_normal(&mut self, ip: Ipv4Addr) {
        self.buf.extend_from_slice(&ip.octets());
    }

    /// Writes an IPv4 address in reversed octet order (`[d, c, b, a]`, used in `0xA8`).
    pub fn write_ipv4_reversed(&mut self, ip: Ipv4Addr) {
        let [a, b, c, d] = ip.octets();
        self.buf.extend_from_slice(&[d, c, b, a]);
    }

    /// Finalizes the packet, patching the 2-byte big-endian length header for dynamic packets.
    pub fn finish(mut self) -> Result<Vec<u8>, ProtocolError> {
        let len = self.buf.len();
        if len > MAX_PACKET_SIZE {
            return Err(ProtocolError::PacketTooLarge { len });
        }
        if self.is_dynamic {
            let [hi, lo] = (len as u16).to_be_bytes();
            self.buf[1] = hi;
            self.buf[2] = lo;
        }
        Ok(self.buf)
    }
}
