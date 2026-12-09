//! Pure, socket-free Ultima Online per-connection protocol state machine.
//!
//! Models every verified ModernUO / ClassicUO / POL wire quirk deterministically:
//! - 21-byte `0xEF` extended seed vs. raw 4-byte seed
//! - Legacy `< 6.0.5.0` 4-byte seed followed by `0x80` vs. game relay 4-byte AuthID followed by `0x91`
//! - ClassicUO / Orion same-socket reset after `0x8C` relay
//! - Automatic Login XOR encryption detection (`EncryptionPolicy`)
//! - Version-calibrated `PacketLengthTable` updates on `0xEF` and `0xBD`
//! - `S -> C` Huffman compression activated exclusively on `0x91` Game Server Login
//! - Game-phase Twofish/MD5 encryption auto-detection on `0x91` ([`GameCipher`]): `C -> S`
//!   bytes are decrypted BEFORE framing, `S -> C` bytes are encrypted AFTER Huffman compression
//! - POL-style per-phase packet allowlists ([`crate::phase`]) with a violation budget

use bytes::{Buf, BytesMut};
use thiserror::Error;
use uo_crypto::game_cipher::{GAME_LOGIN_LENGTH, GameCipher};
use uo_crypto::login_cipher::{
    LoginCipher, looks_like_unencrypted_game_login, looks_like_unencrypted_login,
};
use uo_crypto::{EncryptionPolicy, huffman};
use uo_protocol::{
    ClientPacket, ProtocolError, ServerPacket, decode_client_packet, encode_server_packet,
};
use uo_types::packet_table::{PacketLength, PacketLengthTable};
use uo_types::{ClientVersion, MAX_PACKET_SIZE};

use crate::phase::{DEFAULT_MAX_PHASE_VIOLATIONS, phase_allowlist};

/// Maximum queued unread bytes per connection before disconnecting (anti-OOM ratchet).
pub const MAX_RECV_BUFFER: usize = MAX_PACKET_SIZE * 2;

/// Connection phase in the Ultima Online handshake & gameplay lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolState {
    /// Fresh TCP connection waiting for either 21-byte `0xEF` or raw 4-byte seed.
    AwaitingSeed,
    /// Login connection waiting for 62-byte `0x80` Account Login.
    LoginAwaitingAccount,
    /// Login connection authenticated; waiting for 3-byte `0xA0` Select Server.
    LoginAwaitingServerSelect,
    /// `0x8C` relay has been sent; client may disconnect OR reuse the same socket (ClassicUO/Orion quirk).
    LoginRelaySent,
    /// Raw 4-byte seed received; waiting for either `0x91` (Game Login) or `0x80` (legacy Login).
    GameAwaitingLogin,
    /// Game session authenticated (`0x91` accepted); `S -> C` Huffman compression is active.
    InGame,
}

/// Errors terminating a client connection safely.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum NetError {
    /// Client sent forbidden zero seed (`0x0000_0000`).
    #[error("client sent null seed 0x00000000")]
    NullSeed,
    /// Client exceeded the per-connection receive buffer cap.
    #[error("receive buffer overflow ({bytes} > {MAX_RECV_BUFFER})")]
    RecvBufferOverflow {
        /// Attempted buffer length.
        bytes: usize,
    },
    /// Dynamic packet reported length `< 3` (corrupt framing / DoS attempt).
    #[error("invalid dynamic packet length {length} for packet 0x{packet_id:02X}")]
    InvalidDynamicLength {
        /// Packet ID.
        packet_id: u8,
        /// Invalid wire length.
        length: usize,
    },
    /// Packet arrived in a forbidden handshake state.
    #[error("unexpected packet 0x{packet_id:02X} in state {state:?}")]
    UnexpectedPacketForState {
        /// Packet ID.
        packet_id: u8,
        /// Current protocol state.
        state: ProtocolState,
    },
    /// Client encryption did not satisfy server's [`EncryptionPolicy`].
    #[error("connection rejected by encryption policy ({policy:?})")]
    EncryptionPolicyRejected {
        /// Active server policy.
        policy: EncryptionPolicy,
    },
    /// Client exhausted its budget of dropped out-of-phase packets.
    #[error("too many out-of-phase packets ({violations}) in state {state:?}")]
    PhaseViolationLimit {
        /// State in which the limit was reached.
        state: ProtocolState,
        /// Total dropped packets.
        violations: u32,
    },
    /// Failed to decode a framed packet.
    #[error("protocol codec error: {0}")]
    Protocol(#[from] ProtocolError),
}

/// Pure per-connection UO framing, encryption, and compression state machine.
#[derive(Debug)]
pub struct NetStateMachine {
    state: ProtocolState,
    policy: EncryptionPolicy,
    seed: Option<u32>,
    version: Option<ClientVersion>,
    packet_table: PacketLengthTable,
    login_cipher: Option<LoginCipher>,
    game_cipher: Option<GameCipher>,
    compression_enabled: bool,
    phase_violations: u32,
    max_phase_violations: u32,
    recv_buf: BytesMut,
}

impl NetStateMachine {
    /// Creates a fresh state machine for an accepted TCP socket.
    #[must_use]
    pub fn new(policy: EncryptionPolicy) -> Self {
        Self {
            state: ProtocolState::AwaitingSeed,
            policy,
            seed: None,
            version: None,
            packet_table: PacketLengthTable::default(),
            login_cipher: None,
            game_cipher: None,
            compression_enabled: false,
            phase_violations: 0,
            max_phase_violations: DEFAULT_MAX_PHASE_VIOLATIONS,
            recv_buf: BytesMut::with_capacity(4096),
        }
    }

    /// Sets how many dropped out-of-phase packets are tolerated before
    /// [`NetError::PhaseViolationLimit`] (minimum 1).
    #[must_use]
    pub fn with_max_phase_violations(mut self, max: u32) -> Self {
        self.max_phase_violations = max.max(1);
        self
    }

    /// Number of out-of-phase packets dropped so far on this connection.
    #[must_use]
    pub const fn phase_violations(&self) -> u32 {
        self.phase_violations
    }

    /// Returns `true` once the game connection negotiated Twofish/MD5 encryption on `0x91`.
    #[must_use]
    pub const fn game_encrypted(&self) -> bool {
        self.game_cipher.is_some()
    }

    /// Current handshake/game protocol state.
    #[must_use]
    pub const fn state(&self) -> ProtocolState {
        self.state
    }

    /// Client seed if received.
    #[must_use]
    pub const fn seed(&self) -> Option<u32> {
        self.seed
    }

    /// Detected client version (falls back to `DEFAULT_CLASSIC_UO` if not yet reported).
    #[must_use]
    pub fn client_version(&self) -> ClientVersion {
        self.version.unwrap_or(ClientVersion::DEFAULT_CLASSIC_UO)
    }

    /// Returns `true` once `S -> C` Huffman compression is active (post-`0x91`).
    #[must_use]
    pub const fn compression_enabled(&self) -> bool {
        self.compression_enabled
    }

    /// Marks that the server sent `0x8C` PlayServerRelay on a login connection.
    pub fn mark_relay_sent(&mut self) {
        self.state = ProtocolState::LoginRelaySent;
    }

    /// Encodes an outbound `ServerPacket`, applying UO `S -> C` Huffman compression
    /// automatically iff the connection has entered the post-`0x91` game phase, then (and only
    /// then) game encryption if the client negotiated it. Bytes MUST be written in call order.
    pub fn encode_outbound(&mut self, packet: &ServerPacket) -> Result<Vec<u8>, NetError> {
        let raw = encode_server_packet(packet)?;
        let mut wire = if self.compression_enabled {
            huffman::compress(&raw)
        } else {
            raw
        };
        if let Some(cipher) = self.game_cipher.as_mut() {
            cipher.encrypt_server(&mut wire);
        }
        Ok(wire)
    }

    /// ClassicUO / Orion same-socket reuse after `0x8C` (ModernUO NetState.cs:703): the next
    /// client bytes start a fresh seed exchange, so drop all per-stream crypto state.
    fn reset_after_relay(&mut self) {
        self.state = ProtocolState::AwaitingSeed;
        self.seed = None;
        self.login_cipher = None;
        self.game_cipher = None;
        self.compression_enabled = false;
    }

    /// Appends raw TCP bytes from the socket and extracts all complete decoded [`ClientPacket`]s.
    pub fn feed_bytes(&mut self, incoming: &[u8]) -> Result<Vec<ClientPacket>, NetError> {
        let next_len = self.recv_buf.len().saturating_add(incoming.len());
        if next_len > MAX_RECV_BUFFER {
            return Err(NetError::RecvBufferOverflow { bytes: next_len });
        }
        // Bytes arriving after the relay belong to a new stream: never run them through the
        // previous login cipher.
        if self.state == ProtocolState::LoginRelaySent && self.recv_buf.is_empty() {
            self.reset_after_relay();
        }
        let prev_len = self.recv_buf.len();
        self.recv_buf.extend_from_slice(incoming);

        // If a stream cipher is already active, decrypt newly arrived bytes in place BEFORE framing.
        if let Some(cipher) = self.login_cipher.as_mut() {
            cipher.apply_in_place(&mut self.recv_buf[prev_len..]);
        }
        if let Some(cipher) = self.game_cipher.as_mut() {
            cipher.decrypt_client(&mut self.recv_buf[prev_len..]);
        }

        let mut packets = Vec::new();
        loop {
            if self.recv_buf.is_empty() {
                break;
            }
            match self.step_frame()? {
                StepOutcome::Packet(pkt) => packets.push(pkt),
                StepOutcome::ConsumedSeed | StepOutcome::Dropped => continue,
                StepOutcome::NeedMoreData => break,
            }
        }
        Ok(packets)
    }

    fn step_frame(&mut self) -> Result<StepOutcome, NetError> {
        match self.state {
            ProtocolState::LoginRelaySent => {
                self.reset_after_relay();
                self.step_seed()
            }
            ProtocolState::AwaitingSeed => self.step_seed(),
            ProtocolState::LoginAwaitingAccount => self.step_login_account(),
            ProtocolState::LoginAwaitingServerSelect => self.step_server_select(),
            ProtocolState::GameAwaitingLogin => self.step_game_login(),
            ProtocolState::InGame => self.step_in_game(),
        }
    }

    fn step_seed(&mut self) -> Result<StepOutcome, NetError> {
        let first = self.recv_buf[0];

        // 0xEF extended seed (21 bytes) sent by ClassicUO and >= 6.0.5.0 login clients.
        // Note: a raw 4-byte AuthID could theoretically start with 0xEF; if we have exactly
        // 21+ bytes and valid version fields (major <= 10), treat as 0xEF. If the caller sent
        // 69 bytes (4-byte AuthID starting with 0xEF + 65-byte 0x91), detect 0x91 at offset 4!
        if first == 0xEF {
            if self.recv_buf.len() >= 5 && self.recv_buf[4] == 0x91 {
                return self.consume_raw_4byte_seed();
            }
            // An encrypted 0x91 hides its opcode, so also sanity-check the 0xEF version major
            // (big-endian u32 at [5..9], always <= 255 on real clients): anything larger is a
            // raw AuthID seed that merely starts with 0xEF.
            if self.recv_buf.len() >= 9
                && u32::from_be_bytes([
                    self.recv_buf[5],
                    self.recv_buf[6],
                    self.recv_buf[7],
                    self.recv_buf[8],
                ]) > 0xFF
            {
                return self.consume_raw_4byte_seed();
            }
            if self.recv_buf.len() < 21 {
                return Ok(StepOutcome::NeedMoreData);
            }
            let frame = self.recv_buf.split_to(21);
            let pkt = decode_client_packet(&frame)?;
            if let ClientPacket::SeedExtended { seed, version } = pkt {
                if seed == 0 {
                    return Err(NetError::NullSeed);
                }
                self.seed = Some(seed);
                self.version = Some(version);
                self.packet_table = PacketLengthTable::for_version(version);
                self.state = ProtocolState::LoginAwaitingAccount;
                return Ok(StepOutcome::Packet(ClientPacket::SeedExtended {
                    seed,
                    version,
                }));
            }
            unreachable!("0xEF always decodes to SeedExtended");
        }

        if self.recv_buf.len() < 4 {
            return Ok(StepOutcome::NeedMoreData);
        }
        self.consume_raw_4byte_seed()
    }

    fn consume_raw_4byte_seed(&mut self) -> Result<StepOutcome, NetError> {
        let raw = self.recv_buf.split_to(4);
        let seed = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]);
        if seed == 0 {
            return Err(NetError::NullSeed);
        }
        self.seed = Some(seed);
        // After a 4-byte raw seed, the client may send 0x91 (game server) OR 0x80 (legacy login).
        self.state = ProtocolState::GameAwaitingLogin;
        Ok(StepOutcome::ConsumedSeed)
    }

    fn step_login_account(&mut self) -> Result<StepOutcome, NetError> {
        if self.recv_buf.len() < 62 {
            return Ok(StepOutcome::NeedMoreData);
        }

        if looks_like_unencrypted_login(&self.recv_buf[..62]) {
            if !self.policy.allows_unencrypted() {
                return Err(NetError::EncryptionPolicyRejected {
                    policy: self.policy,
                });
            }
        } else {
            if !self.policy.allows_encrypted() {
                return Err(NetError::EncryptionPolicyRejected {
                    policy: self.policy,
                });
            }
            let seed = self.seed.unwrap_or(0);
            let mut cipher = LoginCipher::try_detect(self.version, seed, &self.recv_buf[..62])
                .ok_or(NetError::EncryptionPolicyRejected {
                    policy: self.policy,
                })?;
            // Decrypt all buffered bytes so subsequent packets (e.g. coalesced 0xA0) are plaintext.
            cipher.apply_in_place(&mut self.recv_buf);
            self.login_cipher = Some(cipher);
        }

        let frame = self.recv_buf.split_to(62);
        if frame[0] != 0x80 {
            return Err(NetError::UnexpectedPacketForState {
                packet_id: frame[0],
                state: self.state,
            });
        }
        let pkt = decode_client_packet(&frame)?;
        self.state = ProtocolState::LoginAwaitingServerSelect;
        Ok(StepOutcome::Packet(pkt))
    }

    fn step_server_select(&mut self) -> Result<StepOutcome, NetError> {
        let packet_id = self.recv_buf[0];
        let allowed = phase_allowlist(self.state).allows(packet_id);
        // POL rule (RFC-0005 §1.2): never buffer a pre-auth dynamic payload for an opcode that is
        // illegal in this phase; only fixed-length strays are framed, dropped and counted.
        if !allowed && self.packet_table.get(packet_id) == PacketLength::Dynamic {
            return Err(NetError::UnexpectedPacketForState {
                packet_id,
                state: self.state,
            });
        }
        let Some(frame) = self.take_frame(packet_id)? else {
            return Ok(StepOutcome::NeedMoreData);
        };
        if !allowed {
            return self.drop_violation();
        }
        let pkt = decode_client_packet(&frame)?;
        if packet_id == 0xA0 {
            self.state = ProtocolState::LoginRelaySent;
        }
        Ok(StepOutcome::Packet(pkt))
    }

    /// Frames one packet using the version-calibrated length table; `None` if incomplete.
    fn take_frame(&mut self, packet_id: u8) -> Result<Option<BytesMut>, NetError> {
        let needed = match self.packet_table.get(packet_id) {
            // Defensive: a zero-length table entry must still consume the opcode byte.
            PacketLength::Fixed(n) => n.max(1),
            PacketLength::Dynamic => {
                if self.recv_buf.len() < 3 {
                    return Ok(None);
                }
                let dyn_len = usize::from(u16::from_be_bytes([self.recv_buf[1], self.recv_buf[2]]));
                if dyn_len < 3 {
                    return Err(NetError::InvalidDynamicLength {
                        packet_id,
                        length: dyn_len,
                    });
                }
                dyn_len
            }
        };
        if self.recv_buf.len() < needed {
            return Ok(None);
        }
        Ok(Some(self.recv_buf.split_to(needed)))
    }

    /// Counts a dropped out-of-phase packet and disconnects once the budget is exhausted.
    fn drop_violation(&mut self) -> Result<StepOutcome, NetError> {
        self.phase_violations = self.phase_violations.saturating_add(1);
        if self.phase_violations >= self.max_phase_violations {
            return Err(NetError::PhaseViolationLimit {
                state: self.state,
                violations: self.phase_violations,
            });
        }
        Ok(StepOutcome::Dropped)
    }

    fn step_game_login(&mut self) -> Result<StepOutcome, NetError> {
        let first = self.recv_buf[0];
        let seed = self.seed.unwrap_or(0);

        if self.recv_buf.len() >= GAME_LOGIN_LENGTH {
            let head = &self.recv_buf[..GAME_LOGIN_LENGTH];
            let auth_id = u32::from_be_bytes([head[1], head[2], head[3], head[4]]);
            let strict_plain = first == 0x91 && auth_id == seed;
            let plain_legacy_login = first == 0x80 && looks_like_unencrypted_login(head);
            if !strict_plain
                && !plain_legacy_login
                && self.policy.allows_encrypted()
                && GameCipher::try_detect(seed, head).is_some()
            {
                // Twofish/MD5 game encryption: decrypt everything buffered so far (0x91 plus any
                // coalesced packets); later reads are decrypted in `feed_bytes` before framing.
                let mut cipher = GameCipher::new(seed);
                cipher.decrypt_client(&mut self.recv_buf);
                self.game_cipher = Some(cipher);
                return self.accept_game_login();
            }
        }

        // Legacy (< 6.0.5) login clients send 4-byte raw seed followed by 62-byte 0x80.
        if first == 0x80 {
            self.state = ProtocolState::LoginAwaitingAccount;
            return self.step_login_account();
        }

        if self.recv_buf.len() < 65 {
            // Check if a legacy encrypted 62-byte 0x80 arrived alone (ModernUO quirk).
            if self.recv_buf.len() == 62
                && self.policy.allows_encrypted()
                && LoginCipher::try_detect(None, self.seed.unwrap_or(0), &self.recv_buf[..62])
                    .is_some()
            {
                self.state = ProtocolState::LoginAwaitingAccount;
                return self.step_login_account();
            }
            return Ok(StepOutcome::NeedMoreData);
        }

        if !looks_like_unencrypted_game_login(&self.recv_buf[..65], seed) {
            return Err(NetError::EncryptionPolicyRejected {
                policy: self.policy,
            });
        }
        if !self.policy.allows_unencrypted() {
            return Err(NetError::EncryptionPolicyRejected {
                policy: self.policy,
            });
        }

        self.accept_game_login()
    }

    fn accept_game_login(&mut self) -> Result<StepOutcome, NetError> {
        let frame = self.recv_buf.split_to(GAME_LOGIN_LENGTH);
        if frame[0] != 0x91 {
            return Err(NetError::UnexpectedPacketForState {
                packet_id: frame[0],
                state: self.state,
            });
        }

        let pkt = decode_client_packet(&frame)?;
        // RFC-0002 hard fact: ClassicUO enables Huffman decompression on S -> C immediately
        // before sending 0x91, so every server response from this point onward MUST be compressed.
        self.compression_enabled = true;
        self.state = ProtocolState::InGame;
        Ok(StepOutcome::Packet(pkt))
    }

    fn step_in_game(&mut self) -> Result<StepOutcome, NetError> {
        let packet_id = self.recv_buf[0];
        let Some(frame) = self.take_frame(packet_id)? else {
            return Ok(StepOutcome::NeedMoreData);
        };
        if !phase_allowlist(self.state).allows(packet_id) {
            return self.drop_violation();
        }
        let pkt = decode_client_packet(&frame)?;

        // Recalibrate version-dependent packet lengths if client reported 0xBD version string.
        if let ClientPacket::ClientVersionReport { ref version } = pkt
            && let Ok(parsed) = version.parse::<ClientVersion>()
        {
            self.version = Some(parsed);
            self.packet_table = PacketLengthTable::for_version(parsed);
        }

        Ok(StepOutcome::Packet(pkt))
    }

    /// Discards any buffered bytes (used during clean shutdown).
    pub fn clear_buffers(&mut self) {
        self.recv_buf.clear();
        self.recv_buf.advance(0);
    }
}

enum StepOutcome {
    Packet(ClientPacket),
    ConsumedSeed,
    Dropped,
    NeedMoreData,
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use uo_crypto::huffman::HuffmanDecoder;
    use uo_crypto::login_cipher::LoginKeys;
    use uo_protocol::{decode_server_packet, encode_client_packet};
    use uo_types::{Direction, Notoriety};

    #[test]
    fn login_0xef_and_encrypted_0x80_with_1byte_tcp_segmentation() {
        let mut sm = NetStateMachine::new(EncryptionPolicy::Auto);
        let ver = ClientVersion::new(7, 0, 103, 2);
        let seed = 0x7F00_0001;

        let ef = encode_client_packet(&ClientPacket::SeedExtended { seed, version: ver })
            .expect("encode 0xEF");
        let mut login = encode_client_packet(&ClientPacket::AccountLogin {
            username: "hero".to_string(),
            password: "pass".to_string(),
            next_login_key: 0,
        })
        .expect("encode 0x80");
        let mut select =
            encode_client_packet(&ClientPacket::SelectServer { shard_index: 0 }).expect("encode");

        // Encrypt 0x80 + 0xA0 with UO LoginCipher as an unmodified OSI client would.
        let mut client_cipher = LoginCipher::new(seed, LoginKeys::from_version(ver));
        client_cipher.apply_in_place(&mut login);
        client_cipher.apply_in_place(&mut select);

        let mut stream = Vec::new();
        stream.extend_from_slice(&ef);
        stream.extend_from_slice(&login);
        stream.extend_from_slice(&select);

        let mut decoded = Vec::new();
        for b in &stream {
            decoded.extend(sm.feed_bytes(std::slice::from_ref(b)).expect("feed 1 byte"));
        }

        assert_eq!(decoded.len(), 3);
        assert!(matches!(decoded[0], ClientPacket::SeedExtended { .. }));
        assert!(matches!(
            decoded[1],
            ClientPacket::AccountLogin { ref username, .. } if username == "hero"
        ));
        assert!(matches!(
            decoded[2],
            ClientPacket::SelectServer { shard_index: 0 }
        ));
        assert!(!sm.compression_enabled());
    }

    #[test]
    fn game_0x91_activates_huffman_on_outbound_packets() {
        let mut sm = NetStateMachine::new(EncryptionPolicy::UnencryptedOnly);
        let auth_id = 0xEF12_3456; // Edge case: AuthID whose first byte happens to be 0xEF!
        let login = encode_client_packet(&ClientPacket::GameServerLogin {
            auth_id,
            username: "hero".to_string(),
            password: "pass".to_string(),
        })
        .expect("encode 0x91");

        let mut wire = Vec::new();
        wire.extend_from_slice(&auth_id.to_be_bytes());
        wire.extend_from_slice(&login);

        let pkts = sm.feed_bytes(&wire).expect("feed auth + 0x91");
        assert_eq!(pkts.len(), 1);
        assert!(sm.compression_enabled());
        assert_eq!(sm.state(), ProtocolState::InGame);

        let ack = ServerPacket::MoveAck {
            sequence: 1,
            notoriety: Notoriety::Innocent,
        };
        let compressed = sm.encode_outbound(&ack).expect("compress outbound");

        let mut huff = HuffmanDecoder::new();
        let mut plain = Vec::new();
        huff.decompress(&compressed, &mut plain, 1024)
            .expect("decompress");
        assert_eq!(
            decode_server_packet(&plain, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode"),
            ack
        );
    }

    #[test]
    fn dynamic_length_below_3_is_rejected_immediately() {
        let mut sm = NetStateMachine::new(EncryptionPolicy::UnencryptedOnly);
        let auth = 0x1122_3344u32;
        let mut init = auth.to_be_bytes().to_vec();
        init.extend(
            encode_client_packet(&ClientPacket::GameServerLogin {
                auth_id: auth,
                username: "u".to_string(),
                password: "p".to_string(),
            })
            .expect("encode"),
        );
        sm.feed_bytes(&init).expect("enter game");

        // Send 0xAD (dynamic) with corrupt length = 2.
        let err = sm
            .feed_bytes(&[0xAD, 0x00, 0x02])
            .expect_err("must reject len < 3");
        assert!(matches!(
            err,
            NetError::InvalidDynamicLength {
                packet_id: 0xAD,
                length: 2
            }
        ));
    }

    #[test]
    fn coalesced_ingame_packets_decode_cleanly() {
        let mut sm = NetStateMachine::new(EncryptionPolicy::UnencryptedOnly);
        let auth = 0x0102_0304u32;
        let mut buf = auth.to_be_bytes().to_vec();
        buf.extend(
            encode_client_packet(&ClientPacket::GameServerLogin {
                auth_id: auth,
                username: "u".to_string(),
                password: "p".to_string(),
            })
            .expect("encode"),
        );
        buf.extend(encode_client_packet(&ClientPacket::Ping { sequence: 7 }).expect("ping"));
        buf.extend(
            encode_client_packet(&ClientPacket::MoveRequest {
                direction: Direction::East,
                running: true,
                sequence: 0,
                fastwalk_key: 0,
            })
            .expect("move"),
        );

        let pkts = sm.feed_bytes(&buf).expect("coalesced");
        assert_eq!(pkts.len(), 3);
        assert!(matches!(pkts[1], ClientPacket::Ping { sequence: 7 }));
        assert!(matches!(
            pkts[2],
            ClientPacket::MoveRequest {
                direction: Direction::East,
                running: true,
                sequence: 0,
                ..
            }
        ));
    }

    fn game_login_wire(auth_id: u32) -> Vec<u8> {
        encode_client_packet(&ClientPacket::GameServerLogin {
            auth_id,
            username: "hero".to_string(),
            password: "pass".to_string(),
        })
        .expect("encode 0x91")
    }

    fn enter_game_plain(sm: &mut NetStateMachine, auth: u32) {
        let mut wire = auth.to_be_bytes().to_vec();
        wire.extend(game_login_wire(auth));
        sm.feed_bytes(&wire).expect("enter game");
        assert_eq!(sm.state(), ProtocolState::InGame);
    }

    /// Runs an encrypted OSI-style game connection through the state machine. The test side
    /// plays the client: it encrypts `C -> S` with its own [`GameCipher`] and decrypts `S -> C`
    /// (decrypt THEN Huffman-decompress, mirroring the server's compress-then-encrypt).
    fn encrypted_game_session(auth_id: u32, chunk: usize) {
        let mut sm = NetStateMachine::new(EncryptionPolicy::Auto);
        let mut client = GameCipher::new(auth_id);

        let mut plain = game_login_wire(auth_id);
        plain.extend(encode_client_packet(&ClientPacket::Ping { sequence: 9 }).expect("ping"));
        plain.extend(
            encode_client_packet(&ClientPacket::MoveRequest {
                direction: Direction::North,
                running: false,
                sequence: 1,
                fastwalk_key: 0,
            })
            .expect("move"),
        );
        let mut encrypted = plain.clone();
        // XOR stream: the client "encrypts" with the same C -> S keystream the server decrypts.
        client.decrypt_client(&mut encrypted);

        let mut wire = auth_id.to_be_bytes().to_vec();
        wire.extend(&encrypted);

        let mut decoded = Vec::new();
        for part in wire.chunks(chunk) {
            decoded.extend(sm.feed_bytes(part).expect("feed encrypted stream"));
        }
        assert!(sm.game_encrypted());
        assert!(sm.compression_enabled());
        assert_eq!(sm.state(), ProtocolState::InGame);
        assert_eq!(decoded.len(), 3);
        assert!(matches!(
            decoded[0],
            ClientPacket::GameServerLogin { auth_id: a, ref username, .. }
                if a == auth_id && username == "hero"
        ));
        assert!(matches!(decoded[1], ClientPacket::Ping { sequence: 9 }));
        assert!(matches!(
            decoded[2],
            ClientPacket::MoveRequest {
                direction: Direction::North,
                sequence: 1,
                ..
            }
        ));

        // A later read continues the C -> S keystream.
        let mut later = encode_client_packet(&ClientPacket::Ping { sequence: 10 }).expect("ping");
        client.decrypt_client(&mut later);
        let pkts = sm.feed_bytes(&later).expect("later read");
        assert!(matches!(pkts[..], [ClientPacket::Ping { sequence: 10 }]));

        // S -> C: compress then encrypt, across several packets (continuous key position).
        let mut huff = HuffmanDecoder::new();
        for seq in [1u8, 2, 3] {
            let ack = ServerPacket::PingAck { sequence: seq };
            let mut wire = sm.encode_outbound(&ack).expect("encode");
            assert_ne!(
                wire,
                huffman::compress(&encode_server_packet(&ack).expect("raw"))
            );
            client.encrypt_server(&mut wire);
            let mut out = Vec::new();
            huff.decompress(&wire, &mut out, 1024).expect("decompress");
            assert_eq!(
                decode_server_packet(&out, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode"),
                ack
            );
        }
    }

    #[test]
    fn encrypted_game_client_end_to_end_coalesced() {
        encrypted_game_session(0x1234_5678, usize::MAX);
    }

    #[test]
    fn encrypted_game_client_end_to_end_byte_by_byte() {
        encrypted_game_session(0x0A0B_0C0D, 1);
    }

    #[test]
    fn encrypted_game_client_with_0xef_leading_auth_id() {
        // AuthID 0xEF.. collides with the 0xEF extended seed; the encrypted 0x91 hides its opcode,
        // so the version-major sanity check must route it to the raw-seed path.
        encrypted_game_session(0xEFAB_CDEF, 7);
    }

    #[test]
    fn unencrypted_game_login_stays_plain_under_auto() {
        let mut sm = NetStateMachine::new(EncryptionPolicy::Auto);
        enter_game_plain(&mut sm, 0x0102_0304);
        assert!(!sm.game_encrypted());
        let ack = ServerPacket::PingAck { sequence: 1 };
        let wire = sm.encode_outbound(&ack).expect("encode");
        assert_eq!(
            wire,
            huffman::compress(&encode_server_packet(&ack).expect("raw"))
        );
    }

    #[test]
    fn encrypted_only_policy_rejects_plain_game_login() {
        let mut sm = NetStateMachine::new(EncryptionPolicy::EncryptedOnly);
        let auth = 0x0102_0304u32;
        let mut wire = auth.to_be_bytes().to_vec();
        wire.extend(game_login_wire(auth));
        assert!(matches!(
            sm.feed_bytes(&wire),
            Err(NetError::EncryptionPolicyRejected { .. })
        ));
    }

    #[test]
    fn unencrypted_only_policy_rejects_encrypted_game_login() {
        let mut sm = NetStateMachine::new(EncryptionPolicy::UnencryptedOnly);
        let auth = 0x0102_0304u32;
        let mut login = game_login_wire(auth);
        GameCipher::new(auth).decrypt_client(&mut login);
        let mut wire = auth.to_be_bytes().to_vec();
        wire.extend(login);
        assert!(matches!(
            sm.feed_bytes(&wire),
            Err(NetError::EncryptionPolicyRejected { .. })
        ));
    }

    #[test]
    fn in_game_out_of_phase_packets_are_dropped_counted_then_disconnect() {
        let mut sm = NetStateMachine::new(EncryptionPolicy::UnencryptedOnly);
        enter_game_plain(&mut sm, 0x0102_0304);

        // 0x1B (server-only Login Confirm, fixed 37 bytes) and a login-only 0xA0 are illegal in game.
        let stray_1b = vec![0x1B; 0x25];
        let stray_a0 = vec![0xA0, 0x00, 0x00];
        let ping = encode_client_packet(&ClientPacket::Ping { sequence: 1 }).expect("ping");

        let mut buf = Vec::new();
        for _ in 0..2 {
            buf.extend(&stray_1b);
            buf.extend(&stray_a0);
        }
        buf.extend(&ping);
        let pkts = sm
            .feed_bytes(&buf)
            .expect("violations below the limit are dropped");
        assert!(matches!(pkts[..], [ClientPacket::Ping { sequence: 1 }]));
        assert_eq!(sm.phase_violations(), 4);

        // Legal traffic keeps flowing and never counts.
        let pkts = sm.feed_bytes(&ping).expect("legal ping");
        assert_eq!(pkts.len(), 1);
        assert_eq!(sm.phase_violations(), 4);

        // The 5th violation (DEFAULT_MAX_PHASE_VIOLATIONS) disconnects.
        assert_eq!(
            sm.feed_bytes(&stray_a0).expect_err("limit reached"),
            NetError::PhaseViolationLimit {
                state: ProtocolState::InGame,
                violations: DEFAULT_MAX_PHASE_VIOLATIONS,
            }
        );
    }

    #[test]
    fn configurable_violation_budget() {
        let mut sm =
            NetStateMachine::new(EncryptionPolicy::UnencryptedOnly).with_max_phase_violations(1);
        enter_game_plain(&mut sm, 0x0102_0304);
        assert!(matches!(
            sm.feed_bytes(&[0xA0, 0x00, 0x00]),
            Err(NetError::PhaseViolationLimit { violations: 1, .. })
        ));
    }

    #[test]
    fn server_select_phase_drops_fixed_strays_and_rejects_dynamic_ones() {
        let login_prefix = || {
            let mut sm = NetStateMachine::new(EncryptionPolicy::UnencryptedOnly);
            let ver = ClientVersion::new(7, 0, 103, 2);
            let mut wire = encode_client_packet(&ClientPacket::SeedExtended {
                seed: 0x7F00_0001,
                version: ver,
            })
            .expect("0xEF");
            wire.extend(
                encode_client_packet(&ClientPacket::AccountLogin {
                    username: "hero".to_string(),
                    password: "pass".to_string(),
                    next_login_key: 0,
                })
                .expect("0x80"),
            );
            assert_eq!(sm.feed_bytes(&wire).expect("login").len(), 2);
            assert_eq!(sm.state(), ProtocolState::LoginAwaitingServerSelect);
            sm
        };

        let mut sm = login_prefix();
        let mut buf = vec![0x02; 7]; // 0x02 Move Request (fixed 7) is illegal pre-auth.
        buf.extend(encode_client_packet(&ClientPacket::Ping { sequence: 3 }).expect("ping"));
        buf.extend(
            encode_client_packet(&ClientPacket::SelectServer { shard_index: 0 }).expect("sel"),
        );
        let pkts = sm.feed_bytes(&buf).expect("stray dropped");
        assert_eq!(pkts.len(), 2);
        assert!(matches!(pkts[0], ClientPacket::Ping { sequence: 3 }));
        assert!(matches!(
            pkts[1],
            ClientPacket::SelectServer { shard_index: 0 }
        ));
        assert_eq!(sm.phase_violations(), 1);
        assert_eq!(sm.state(), ProtocolState::LoginRelaySent);

        // Dynamic illegal opcode pre-auth: rejected before buffering its payload.
        let mut sm = login_prefix();
        assert!(matches!(
            sm.feed_bytes(&[0xAD, 0xFF, 0xFF]),
            Err(NetError::UnexpectedPacketForState {
                packet_id: 0xAD,
                ..
            })
        ));
    }
}
