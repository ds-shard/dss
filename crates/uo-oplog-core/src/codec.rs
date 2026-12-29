//! Canonical, zero-allocation binary envelope codec for critical op-log commands.
//!
//! Command codes mirror `crates/uo-db/src/oplog/kind.rs` on-disk `ops.kind` numbers:
//! - `Move = 102`
//! - `TransferCurrency = 250` (`Trade`)
//! - `SetWallPortal = 381`
//! - `StrikeWall = 382`
//! - `ApplyAtmosphereHazard = 388`

/// Magic version byte for canonical op-log binary frames.
pub const FRAME_VERSION: u8 = 1;
/// Fixed header size: version(1) + kind(2) + tick(8) + payload_len(1) = 12 bytes.
pub const HEADER_LEN: usize = 12;
/// Trailing FNV-1a checksum length in bytes.
pub const CHECKSUM_LEN: usize = 4;
/// Maximum payload bytes for a single canonical core command frame.
pub const MAX_PAYLOAD_LEN: usize = 32;

pub const KIND_MOVE: u16 = 102;
pub const KIND_TRANSFER_CURRENCY: u16 = 250;
pub const KIND_SET_WALL_PORTAL: u16 = 381;
pub const KIND_STRIKE_WALL: u16 = 382;
pub const KIND_APPLY_ATMOSPHERE_HAZARD: u16 = 388;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecError {
    BufferTooSmall,
    Truncated,
    UnsupportedVersion(u8),
    UnknownKind(u16),
    InvalidPayloadLength { expected: usize, actual: usize },
    InvalidFieldValue,
    ChecksumMismatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreCommand {
    Move {
        mobile: u32,
        direction: u8,
        running: bool,
    },
    SetWallPortal {
        portal: u32,
        state: u8,
    },
    StrikeWall {
        wall: u32,
        damage: u32,
    },
    ApplyAtmosphereHazard {
        mobile: u32,
        damage: u16,
        smoke: u32,
        heat_milli_c: i32,
    },
    TransferCurrency {
        from: u32,
        to: u32,
        amount: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpFrame {
    pub tick: u64,
    pub command: CoreCommand,
}

impl CoreCommand {
    pub const fn kind_code(&self) -> u16 {
        match self {
            Self::Move { .. } => KIND_MOVE,
            Self::TransferCurrency { .. } => KIND_TRANSFER_CURRENCY,
            Self::SetWallPortal { .. } => KIND_SET_WALL_PORTAL,
            Self::StrikeWall { .. } => KIND_STRIKE_WALL,
            Self::ApplyAtmosphereHazard { .. } => KIND_APPLY_ATMOSPHERE_HAZARD,
        }
    }

    pub const fn payload_len(&self) -> usize {
        match self {
            Self::Move { .. } => 6,
            Self::SetWallPortal { .. } => 5,
            Self::StrikeWall { .. } => 8,
            Self::ApplyAtmosphereHazard { .. } => 14,
            Self::TransferCurrency { .. } => 12,
        }
    }
}

/// Computes a deterministic 32-bit FNV-1a checksum over `bytes`.
pub fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811C_9DC5;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u32;
        hash = hash.wrapping_mul(0x0100_0193);
        i += 1;
    }
    hash
}

/// Encodes `frame` into `out`, returning the exact byte count written.
pub fn encode_frame(frame: &OpFrame, out: &mut [u8]) -> Result<usize, CodecError> {
    if let CoreCommand::Move { direction, .. } = frame.command
        && direction > 7
    {
        return Err(CodecError::InvalidFieldValue);
    }
    if let CoreCommand::SetWallPortal { state, .. } = frame.command
        && state > 4
    {
        return Err(CodecError::InvalidFieldValue);
    }

    let payload_len = frame.command.payload_len();
    let total_len = HEADER_LEN
        .checked_add(payload_len)
        .and_then(|v| v.checked_add(CHECKSUM_LEN))
        .ok_or(CodecError::BufferTooSmall)?;

    if out.len() < total_len {
        return Err(CodecError::BufferTooSmall);
    }

    out[0] = FRAME_VERSION;
    out[1..3].copy_from_slice(&frame.command.kind_code().to_be_bytes());
    out[3..11].copy_from_slice(&frame.tick.to_be_bytes());
    out[11] = payload_len as u8;

    let payload = &mut out[HEADER_LEN..HEADER_LEN + payload_len];
    match frame.command {
        CoreCommand::Move {
            mobile,
            direction,
            running,
        } => {
            payload[0..4].copy_from_slice(&mobile.to_be_bytes());
            payload[4] = direction;
            payload[5] = u8::from(running);
        }
        CoreCommand::SetWallPortal { portal, state } => {
            payload[0..4].copy_from_slice(&portal.to_be_bytes());
            payload[4] = state;
        }
        CoreCommand::StrikeWall { wall, damage } => {
            payload[0..4].copy_from_slice(&wall.to_be_bytes());
            payload[4..8].copy_from_slice(&damage.to_be_bytes());
        }
        CoreCommand::ApplyAtmosphereHazard {
            mobile,
            damage,
            smoke,
            heat_milli_c,
        } => {
            payload[0..4].copy_from_slice(&mobile.to_be_bytes());
            payload[4..6].copy_from_slice(&damage.to_be_bytes());
            payload[6..10].copy_from_slice(&smoke.to_be_bytes());
            payload[10..14].copy_from_slice(&heat_milli_c.to_be_bytes());
        }
        CoreCommand::TransferCurrency { from, to, amount } => {
            payload[0..4].copy_from_slice(&from.to_be_bytes());
            payload[4..8].copy_from_slice(&to.to_be_bytes());
            payload[8..12].copy_from_slice(&amount.to_be_bytes());
        }
    }

    let checksum = fnv1a_32(&out[..HEADER_LEN + payload_len]);
    out[HEADER_LEN + payload_len..total_len].copy_from_slice(&checksum.to_be_bytes());
    Ok(total_len)
}

/// Decodes one canonical op-log frame from `input`, verifying length, fields, and checksum.
pub fn decode_frame(input: &[u8]) -> Result<OpFrame, CodecError> {
    if input.len() < HEADER_LEN + CHECKSUM_LEN {
        return Err(CodecError::Truncated);
    }

    let version = input[0];
    if version != FRAME_VERSION {
        return Err(CodecError::UnsupportedVersion(version));
    }

    let kind = u16::from_be_bytes([input[1], input[2]]);
    let tick = u64::from_be_bytes([
        input[3], input[4], input[5], input[6], input[7], input[8], input[9], input[10],
    ]);
    let payload_len = input[11] as usize;
    if payload_len > MAX_PAYLOAD_LEN {
        return Err(CodecError::InvalidPayloadLength {
            expected: MAX_PAYLOAD_LEN,
            actual: payload_len,
        });
    }

    let expected_total = HEADER_LEN
        .checked_add(payload_len)
        .and_then(|v| v.checked_add(CHECKSUM_LEN))
        .ok_or(CodecError::Truncated)?;
    if input.len() != expected_total {
        return Err(CodecError::Truncated);
    }

    let body = &input[..HEADER_LEN + payload_len];
    let stored_checksum = u32::from_be_bytes([
        input[HEADER_LEN + payload_len],
        input[HEADER_LEN + payload_len + 1],
        input[HEADER_LEN + payload_len + 2],
        input[HEADER_LEN + payload_len + 3],
    ]);
    if fnv1a_32(body) != stored_checksum {
        return Err(CodecError::ChecksumMismatch);
    }

    let p = &input[HEADER_LEN..HEADER_LEN + payload_len];
    let command = match kind {
        KIND_MOVE => {
            if payload_len != 6 {
                return Err(CodecError::InvalidPayloadLength {
                    expected: 6,
                    actual: payload_len,
                });
            }
            let mobile = u32::from_be_bytes([p[0], p[1], p[2], p[3]]);
            let direction = p[4];
            let running_byte = p[5];
            if direction > 7 || running_byte > 1 {
                return Err(CodecError::InvalidFieldValue);
            }
            CoreCommand::Move {
                mobile,
                direction,
                running: running_byte == 1,
            }
        }
        KIND_SET_WALL_PORTAL => {
            if payload_len != 5 {
                return Err(CodecError::InvalidPayloadLength {
                    expected: 5,
                    actual: payload_len,
                });
            }
            let portal = u32::from_be_bytes([p[0], p[1], p[2], p[3]]);
            let state = p[4];
            if state > 4 {
                return Err(CodecError::InvalidFieldValue);
            }
            CoreCommand::SetWallPortal { portal, state }
        }
        KIND_STRIKE_WALL => {
            if payload_len != 8 {
                return Err(CodecError::InvalidPayloadLength {
                    expected: 8,
                    actual: payload_len,
                });
            }
            CoreCommand::StrikeWall {
                wall: u32::from_be_bytes([p[0], p[1], p[2], p[3]]),
                damage: u32::from_be_bytes([p[4], p[5], p[6], p[7]]),
            }
        }
        KIND_APPLY_ATMOSPHERE_HAZARD => {
            if payload_len != 14 {
                return Err(CodecError::InvalidPayloadLength {
                    expected: 14,
                    actual: payload_len,
                });
            }
            CoreCommand::ApplyAtmosphereHazard {
                mobile: u32::from_be_bytes([p[0], p[1], p[2], p[3]]),
                damage: u16::from_be_bytes([p[4], p[5]]),
                smoke: u32::from_be_bytes([p[6], p[7], p[8], p[9]]),
                heat_milli_c: i32::from_be_bytes([p[10], p[11], p[12], p[13]]),
            }
        }
        KIND_TRANSFER_CURRENCY => {
            if payload_len != 12 {
                return Err(CodecError::InvalidPayloadLength {
                    expected: 12,
                    actual: payload_len,
                });
            }
            CoreCommand::TransferCurrency {
                from: u32::from_be_bytes([p[0], p[1], p[2], p[3]]),
                to: u32::from_be_bytes([p[4], p[5], p[6], p[7]]),
                amount: u32::from_be_bytes([p[8], p[9], p[10], p[11]]),
            }
        }
        other => return Err(CodecError::UnknownKind(other)),
    };

    Ok(OpFrame { tick, command })
}
