//! Pure, socket-free Ultima Online per-connection protocol state machine.
//!
//! Models every verified ModernUO / ClassicUO / POL wire quirk deterministically:
//! - 21-byte `0xEF` extended seed vs. raw 4-byte seed
//! - Clients older than [`MIN_CLIENT_VERSION`] refused (RFC-0036): by their `0xEF` or `0xBD` version, or by
//!   a raw 4-byte seed followed by `0x80` (a `< 6.0.5.0` login); a raw seed followed by `0x91` is a game relay AuthID
//! - ClassicUO / Orion same-socket reset after `0x8C` relay
//! - Automatic Login XOR encryption detection (`EncryptionPolicy`)
//! - Version-calibrated `PacketLengthTable` updates on `0xEF` and `0xBD`
//! - `S -> C` Huffman compression activated exclusively on `0x91` Game Server Login

use bytes::{Buf, BytesMut};
use thiserror::Error;
use uo_crypto::login_cipher::{
    LoginCipher, looks_like_unencrypted_game_login, looks_like_unencrypted_login,
};
use uo_crypto::{EncryptionPolicy, huffman};
use uo_protocol::{
    ClientPacket, ProtocolError, ServerPacket, decode_client_packet, encode_server_packet,
};
use uo_types::UohdMode;
use uo_types::packet_table::{PacketLength, PacketLengthTable, WireSide};
use uo_types::{ClientVersion, MAX_PACKET_SIZE};

/// Maximum queued unread bytes per connection before disconnecting (anti-OOM ratchet).
pub const MAX_RECV_BUFFER: usize = MAX_PACKET_SIZE * 2;

/// The oldest client the shard serves (RFC-0036): ClassicUO and GUO from `7.0.18.0`, where
/// character creation is `0xF8` at 106 bytes. Older clients are refused at their seed.
pub const MIN_CLIENT_VERSION: ClientVersion = ClientVersion::CV_70180;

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
    /// Raw 4-byte seed received; waiting for `0x91` (Game Login). A `0x80` here is a login from a
    /// client older than `6.0.5.0`, which is refused.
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
    /// The client reported a version older than [`MIN_CLIENT_VERSION`] (RFC-0036).
    #[error("client {version} is older than {MIN_CLIENT_VERSION}, the oldest this shard serves")]
    ClientTooOld {
        /// The version the client reported in `0xEF` or `0xBD`.
        version: ClientVersion,
    },
    /// A raw seed followed by `0x80`: a login from a client older than `6.0.5.0`, which sends no
    /// `0xEF` (RFC-0036).
    #[error(
        "raw seed then 0x80: a login from a client older than 6.0.5.0, which this shard does not serve"
    )]
    LegacyLogin,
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
    uohd: UohdMode,
    login_cipher: Option<LoginCipher>,
    compression_enabled: bool,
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
            uohd: UohdMode::Off,
            login_cipher: None,
            compression_enabled: false,
            recv_buf: BytesMut::with_capacity(4096),
        }
    }

    /// Frames client packets at their UOHD v1 lengths when `mode` is on (RFC-0031 §2). Every
    /// connection is framed so, login ones included: the packets that grow (`0x02`, `0x08`)
    /// are only sent in the world.
    #[must_use]
    pub fn with_uohd(mut self, mode: UohdMode) -> Self {
        self.uohd = mode;
        self.packet_table = self.table_for(ClientVersion::DEFAULT_CLASSIC_UO);
        self
    }

    fn table_for(&self, version: ClientVersion) -> PacketLengthTable {
        let table = PacketLengthTable::for_version(version);
        if self.uohd.enabled() {
            table.with_uohd(WireSide::FromClient)
        } else {
            table
        }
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
    /// automatically iff the connection has entered the post-`0x91` game phase.
    pub fn encode_outbound(&self, packet: &ServerPacket) -> Result<Vec<u8>, NetError> {
        let raw = encode_server_packet(packet)?;
        if self.compression_enabled {
            Ok(huffman::compress(&raw))
        } else {
            Ok(raw)
        }
    }

    /// Appends raw TCP bytes from the socket and extracts all complete decoded [`ClientPacket`]s.
    pub fn feed_bytes(&mut self, incoming: &[u8]) -> Result<Vec<ClientPacket>, NetError> {
        let next_len = self.recv_buf.len().saturating_add(incoming.len());
        if next_len > MAX_RECV_BUFFER {
            return Err(NetError::RecvBufferOverflow { bytes: next_len });
        }
        let prev_len = self.recv_buf.len();
        self.recv_buf.extend_from_slice(incoming);

        // If a login stream cipher is already active, decrypt newly arrived bytes in place first.
        if let Some(cipher) = self.login_cipher.as_mut() {
            cipher.apply_in_place(&mut self.recv_buf[prev_len..]);
        }

        let mut packets = Vec::new();
        loop {
            if self.recv_buf.is_empty() {
                break;
            }
            match self.step_frame()? {
                StepOutcome::Packet(pkt) => packets.push(pkt),
                StepOutcome::ConsumedSeed => continue,
                StepOutcome::NeedMoreData => break,
            }
        }
        Ok(packets)
    }

    fn step_frame(&mut self) -> Result<StepOutcome, NetError> {
        match self.state {
            ProtocolState::LoginRelaySent => {
                // ClassicUO / Orion same-socket reuse quirk (ModernUO NetState.cs:703):
                // reset cleanly back to AwaitingSeed if client keeps writing without reconnecting.
                self.state = ProtocolState::AwaitingSeed;
                self.seed = None;
                self.login_cipher = None;
                self.compression_enabled = false;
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
            if self.recv_buf.len() < 21 {
                return Ok(StepOutcome::NeedMoreData);
            }
            let frame = self.recv_buf.split_to(21);
            let pkt = decode_client_packet(&frame)?;
            if let ClientPacket::SeedExtended { seed, version } = pkt {
                if seed == 0 {
                    return Err(NetError::NullSeed);
                }
                if version < MIN_CLIENT_VERSION {
                    return Err(NetError::ClientTooOld { version });
                }
                self.seed = Some(seed);
                self.version = Some(version);
                self.packet_table = self.table_for(version);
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
        // After a 4-byte raw seed comes 0x91 (game server); a 0x80 (legacy login) is refused.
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
        if packet_id != 0xA0 {
            return Err(NetError::UnexpectedPacketForState {
                packet_id,
                state: self.state,
            });
        }
        if self.recv_buf.len() < 3 {
            return Ok(StepOutcome::NeedMoreData);
        }
        let frame = self.recv_buf.split_to(3);
        let pkt = decode_client_packet(&frame)?;
        self.state = ProtocolState::LoginRelaySent;
        Ok(StepOutcome::Packet(pkt))
    }

    fn step_game_login(&mut self) -> Result<StepOutcome, NetError> {
        let first = self.recv_buf[0];

        // Legacy (< 6.0.5) login clients send a 4-byte raw seed followed by 62-byte 0x80; every
        // client from MIN_CLIENT_VERSION sends 0xEF instead, so this is too old (RFC-0036).
        if first == 0x80 {
            return Err(NetError::LegacyLogin);
        }

        if self.recv_buf.len() < 65 {
            // A legacy encrypted 62-byte 0x80 arriving alone (ModernUO quirk) is too old as well.
            if self.recv_buf.len() == 62
                && LoginCipher::try_detect(None, self.seed.unwrap_or(0), &self.recv_buf[..62])
                    .is_some()
            {
                return Err(NetError::LegacyLogin);
            }
            return Ok(StepOutcome::NeedMoreData);
        }

        let seed = self.seed.unwrap_or(0);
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

        let frame = self.recv_buf.split_to(65);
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
        let needed = match self.packet_table.get(packet_id) {
            PacketLength::Fixed(n) => n,
            PacketLength::Dynamic => {
                if self.recv_buf.len() < 3 {
                    return Ok(StepOutcome::NeedMoreData);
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
            return Ok(StepOutcome::NeedMoreData);
        }

        let frame = self.recv_buf.split_to(needed);
        let pkt = decode_client_packet(&frame)?;

        // Recalibrate version-dependent packet lengths if client reported 0xBD version string.
        if let ClientPacket::ClientVersionReport { ref version } = pkt
            && let Ok(parsed) = version.parse::<ClientVersion>()
        {
            if parsed < MIN_CLIENT_VERSION {
                return Err(NetError::ClientTooOld { version: parsed });
            }
            self.version = Some(parsed);
            self.packet_table = self.table_for(parsed);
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
    NeedMoreData,
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use uo_crypto::huffman::HuffmanDecoder;
    use uo_crypto::login_cipher::LoginKeys;
    use uo_protocol::{CharacterCreation, decode_server_packet, encode_client_packet};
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
    fn a_uohd_session_frames_guo_walks_resyncs_and_drops() {
        let mut sm =
            NetStateMachine::new(EncryptionPolicy::UnencryptedOnly).with_uohd(UohdMode::SubTiles);
        let auth_id = 0x0102_0304;
        let login = encode_client_packet(&ClientPacket::GameServerLogin {
            auth_id,
            username: "hero".to_string(),
            password: "pass".to_string(),
        })
        .expect("encode 0x91");
        let walk = ClientPacket::FineMoveRequest {
            direction: Direction::East,
            running: false,
            sequence: 0,
            fastwalk_key: 0,
            units: 11,
            facing: 4,
        };
        let mut wire = auth_id.to_be_bytes().to_vec();
        wire.extend_from_slice(&login);
        wire.extend_from_slice(&encode_client_packet(&walk).expect("encode 0x02"));
        // GUO's resync stays three bytes; its 6017+ drop gains a two-byte spot.
        wire.extend_from_slice(&[0x22, 0, 0]);
        let mut drop = vec![0x08; 17];
        drop[1..].fill(0);
        wire.extend_from_slice(&drop);

        let pkts = sm.feed_bytes(&wire).expect("feed");
        assert_eq!(pkts.len(), 4, "{pkts:?}");
        assert_eq!(pkts[1], walk);
        assert_eq!(pkts[2], ClientPacket::ResyncRequest);
        assert!(
            matches!(&pkts[3], ClientPacket::Unknown { packet_id: 0x08, raw } if raw.len() == 17)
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

    #[test]
    fn character_creation_frames_cleanly_between_other_packets() {
        let mut sm = NetStateMachine::new(EncryptionPolicy::UnencryptedOnly);
        let auth = 0x0506_0708u32;
        let mut buf = auth.to_be_bytes().to_vec();
        buf.extend(
            encode_client_packet(&ClientPacket::GameServerLogin {
                auth_id: auth,
                username: "u".to_string(),
                password: "p".to_string(),
            })
            .expect("encode"),
        );
        let creation = CharacterCreation {
            name: "Ann".to_string(),
            strength: 45,
            dexterity: 35,
            intelligence: 10,
            skills: vec![(1, 50), (2, 50), (3, 0), (4, 0)],
            ..CharacterCreation::default()
        };
        let f8 = encode_client_packet(&ClientPacket::CreateCharacter(creation.clone()))
            .expect("encode 0xF8");
        // The same bytes under 0x00: the form a 7.0.18.0+ connection frames as 106 bytes.
        let mut legacy = f8.clone();
        legacy[0] = 0x00;
        let ping = encode_client_packet(&ClientPacket::Ping { sequence: 7 }).expect("ping");
        for wire in [&f8, &legacy] {
            buf.extend_from_slice(wire);
            buf.extend_from_slice(&ping);
        }

        let pkts = sm.feed_bytes(&buf).expect("coalesced creation");
        assert_eq!(pkts.len(), 5);
        for i in [1, 3] {
            assert_eq!(pkts[i], ClientPacket::CreateCharacter(creation.clone()));
            assert!(matches!(pkts[i + 1], ClientPacket::Ping { sequence: 7 }));
        }
    }

    fn account_login() -> Vec<u8> {
        encode_client_packet(&ClientPacket::AccountLogin {
            username: "hero".to_string(),
            password: "pass".to_string(),
            next_login_key: 0,
        })
        .expect("encode 0x80")
    }

    /// RFC-0036: a client older than `7.0.18.0` is refused at its `0xEF` seed; `7.0.18.0` is
    /// served.
    #[test]
    fn a_client_older_than_7_0_18_is_refused_at_its_seed() {
        let seed_of = |version| {
            encode_client_packet(&ClientPacket::SeedExtended {
                seed: 0x7F00_0001,
                version,
            })
            .expect("encode 0xEF")
        };
        let version = ClientVersion::new(7, 0, 17, 0);
        let mut old = NetStateMachine::new(EncryptionPolicy::UnencryptedOnly);
        assert_eq!(
            old.feed_bytes(&seed_of(version)),
            Err(NetError::ClientTooOld { version })
        );

        let mut oldest = NetStateMachine::new(EncryptionPolicy::UnencryptedOnly);
        let pkts = oldest
            .feed_bytes(&seed_of(MIN_CLIENT_VERSION))
            .expect("7.0.18.0 is served");
        assert!(matches!(
            pkts[..],
            [ClientPacket::SeedExtended { version, .. }] if version == MIN_CLIENT_VERSION
        ));
        assert_eq!(oldest.state(), ProtocolState::LoginAwaitingAccount);
    }

    /// RFC-0036: a raw seed followed by `0x80`, plain or encrypted, is a login from a client
    /// older than `6.0.5.0`, whatever the encryption policy.
    #[test]
    fn a_raw_seed_then_0x80_is_a_legacy_login_and_is_refused() {
        let seed = 0x7F00_0001u32;
        let mut encrypted = account_login();
        LoginCipher::new(seed, LoginKeys::compute(5, 0, 0)).apply_in_place(&mut encrypted);
        for policy in [EncryptionPolicy::UnencryptedOnly, EncryptionPolicy::Auto] {
            for login in [account_login(), encrypted.clone()] {
                let mut sm = NetStateMachine::new(policy);
                let mut wire = seed.to_be_bytes().to_vec();
                wire.extend_from_slice(&login);
                assert_eq!(
                    sm.feed_bytes(&wire),
                    Err(NetError::LegacyLogin),
                    "{policy:?}"
                );
            }
        }
    }

    /// RFC-0036: a `0xBD` in game that reports a version older than `7.0.18.0` is refused.
    #[test]
    fn a_0xbd_older_than_7_0_18_is_refused_in_game() {
        let mut sm = NetStateMachine::new(EncryptionPolicy::UnencryptedOnly);
        let auth = 0x0102_0304u32;
        let mut wire = auth.to_be_bytes().to_vec();
        wire.extend(
            encode_client_packet(&ClientPacket::GameServerLogin {
                auth_id: auth,
                username: "u".to_string(),
                password: "p".to_string(),
            })
            .expect("encode 0x91"),
        );
        assert_eq!(sm.feed_bytes(&wire).expect("feed auth + 0x91").len(), 1);
        let report = |version: &str| {
            encode_client_packet(&ClientPacket::ClientVersionReport {
                version: version.to_string(),
            })
            .expect("encode 0xBD")
        };
        assert_eq!(sm.feed_bytes(&report("7.0.18.0")).map(|p| p.len()), Ok(1));
        assert_eq!(
            sm.feed_bytes(&report("7.0.17.0")),
            Err(NetError::ClientTooOld {
                version: ClientVersion::new(7, 0, 17, 0)
            })
        );
    }

    /// RFC-0036: with the default [`crate::NetConfig`], the official client's encrypted `0x80` is
    /// refused at once, not after it reaches the game server.
    #[test]
    fn the_default_policy_refuses_an_encrypted_login() {
        let policy = crate::NetConfig::default().encryption_policy;
        let version = ClientVersion::new(7, 0, 103, 2);
        let seed = 0x7F00_0001;
        let mut wire = encode_client_packet(&ClientPacket::SeedExtended { seed, version })
            .expect("encode 0xEF");
        let mut login = account_login();
        LoginCipher::new(seed, LoginKeys::from_version(version)).apply_in_place(&mut login);
        wire.extend_from_slice(&login);
        let mut sm = NetStateMachine::new(policy);
        assert_eq!(
            sm.feed_bytes(&wire),
            Err(NetError::EncryptionPolicyRejected { policy })
        );
    }
}
