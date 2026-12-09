//! Headless ClassicUO wire-protocol smoke test client (`uo-smoke`).
//!
//! Exercises a full real-TCP Ultima Online login, relay, Huffman-compressed game handshake,
//! world entry, ping, movement sequence validation/recovery, and Unicode speech echo against
//! either an in-process `uo-world` shard (`--self-hosted`) or an external `uo-server`
//! (`--addr <ip:port>`).
//!
//! `--json-bot [--self-hosted | --connect <host:port>] [--account <name>]` instead runs the
//! line-delimited JSON playtest driver in [`json_bot`] over stdin/stdout.

mod json_bot;

use std::env;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use uo_crypto::huffman::HuffmanDecoder;
use uo_protocol::{ClientPacket, ServerPacket, decode_server_packet, encode_client_packet};
use uo_types::packet_table::{PacketLength, PacketLengthTable};
use uo_types::{ClientVersion, Direction, Facet, MAX_PACKET_SIZE, Point3D, Serial};
use uo_world::{ShardConfig, spawn_shard};

const READ_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_DECODED_BUFFER: usize = MAX_PACKET_SIZE * 2;
const SMOKE_USERNAME: &str = "smoke";
const SMOKE_PASSWORD: &str = "smoke";
const SMOKE_SPEECH: &str = "Hail NotATree!";
const PING_SEQ: u8 = 42;

#[derive(Debug, Clone, PartialEq, Eq)]
enum SmokeMode {
    SelfHosted,
    External(SocketAddr),
}

/// Where the JSON bot logs in.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BotTarget {
    SelfHosted,
    Connect(String),
}

/// Top-level CLI mode.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Cli {
    Smoke(SmokeMode),
    JsonBot { target: BotTarget, account: String },
}

#[derive(Debug)]
struct SmokeClient {
    stream: TcpStream,
    version: ClientVersion,
    table: PacketLengthTable,
    huffman: Option<HuffmanDecoder>,
    decoded_buf: Vec<u8>,
    read_buf: Vec<u8>,
}

impl SmokeClient {
    async fn connect(addr: SocketAddr, version: ClientVersion) -> Result<Self, String> {
        let stream = timeout(READ_TIMEOUT, TcpStream::connect(addr))
            .await
            .map_err(|_| format!("timed out connecting to {addr}"))?
            .map_err(|e| format!("failed to connect to {addr}: {e}"))?;
        stream
            .set_nodelay(true)
            .map_err(|e| format!("failed to enable TCP_NODELAY on {addr}: {e}"))?;

        Ok(Self {
            stream,
            version,
            table: PacketLengthTable::for_version(version),
            huffman: None,
            decoded_buf: Vec::with_capacity(4096),
            read_buf: vec![0u8; 4096],
        })
    }

    fn enable_huffman(&mut self) {
        self.huffman = Some(HuffmanDecoder::new());
    }

    async fn write_raw(&mut self, bytes: &[u8]) -> Result<(), String> {
        timeout(READ_TIMEOUT, self.stream.write_all(bytes))
            .await
            .map_err(|_| "timed out writing bytes to shard".to_string())?
            .map_err(|e| format!("TCP write error: {e}"))?;
        timeout(READ_TIMEOUT, self.stream.flush())
            .await
            .map_err(|_| "timed out flushing TCP stream".to_string())?
            .map_err(|e| format!("TCP flush error: {e}"))
    }

    async fn send_packet(&mut self, pkt: &ClientPacket) -> Result<usize, String> {
        let wire = encode_client_packet(pkt)
            .map_err(|e| format!("failed to encode client packet {pkt:?}: {e}"))?;
        let len = wire.len();
        self.write_raw(&wire).await?;
        Ok(len)
    }

    async fn next_raw_frame(&mut self) -> Result<Vec<u8>, String> {
        loop {
            if let Some(frame) = try_extract_frame(&mut self.decoded_buf, &self.table)? {
                return Ok(frame);
            }

            let n = timeout(READ_TIMEOUT, self.stream.read(&mut self.read_buf))
                .await
                .map_err(|_| {
                    format!(
                        "timed out after {}s waiting for server packet (buffered {} decoded bytes)",
                        READ_TIMEOUT.as_secs(),
                        self.decoded_buf.len()
                    )
                })?
                .map_err(|e| format!("TCP read error: {e}"))?;

            if n == 0 {
                return Err(format!(
                    "server closed TCP connection unexpectedly ({} partial decoded bytes buffered)",
                    self.decoded_buf.len()
                ));
            }

            let chunk = &self.read_buf[..n];
            if let Some(decoder) = self.huffman.as_mut() {
                decoder
                    .decompress(chunk, &mut self.decoded_buf, MAX_DECODED_BUFFER)
                    .map_err(|e| format!("Huffman decompression failed: {e}"))?;
            } else {
                if self.decoded_buf.len().saturating_add(chunk.len()) > MAX_DECODED_BUFFER {
                    return Err("uncompressed receive buffer overflow".to_string());
                }
                self.decoded_buf.extend_from_slice(chunk);
            }
        }
    }

    async fn next_packet(&mut self) -> Result<(Vec<u8>, ServerPacket), String> {
        let frame = self.next_raw_frame().await?;
        let pkt = decode_server_packet(&frame, self.version)
            .map_err(|e| format!("failed to decode server packet 0x{:02X}: {e}", frame[0]))?;
        Ok((frame, pkt))
    }

    /// Reads the next server packet, automatically replying to any `0xBD` ClientVersionRequest.
    async fn next_game_packet(&mut self) -> Result<(Vec<u8>, ServerPacket), String> {
        loop {
            let (frame, pkt) = self.next_packet().await?;
            if matches!(pkt, ServerPacket::ClientVersionRequest) {
                self.send_packet(&ClientPacket::ClientVersionReport {
                    version: self.version.to_string(),
                })
                .await?;
                continue;
            }
            return Ok((frame, pkt));
        }
    }

    /// Hands the socket, Huffman state and any already-decoded bytes to a long-lived reader.
    fn into_parts(self) -> (TcpStream, Option<HuffmanDecoder>, Vec<u8>) {
        (self.stream, self.huffman, self.decoded_buf)
    }

    async fn shutdown(mut self) {
        let _ = self.stream.shutdown().await;
    }
}

fn try_extract_frame(
    buf: &mut Vec<u8>,
    table: &PacketLengthTable,
) -> Result<Option<Vec<u8>>, String> {
    if buf.is_empty() {
        return Ok(None);
    }

    let packet_id = buf[0];
    let needed = match table.get(packet_id) {
        PacketLength::Fixed(len) => len,
        PacketLength::Dynamic => {
            if buf.len() < 3 {
                return Ok(None);
            }
            let dyn_len = usize::from(u16::from_be_bytes([buf[1], buf[2]]));
            if dyn_len < 3 {
                return Err(format!(
                    "server sent invalid dynamic packet length {dyn_len} for 0x{packet_id:02X}"
                ));
            }
            dyn_len
        }
    };

    if buf.len() < needed {
        return Ok(None);
    }

    let frame: Vec<u8> = buf.drain(..needed).collect();
    Ok(Some(frame))
}

fn parse_cli<I>(args: I) -> Result<Cli, String>
where
    I: IntoIterator<Item = String>,
{
    let args: Vec<String> = args.into_iter().collect();
    if args.first().map(String::as_str) != Some("--json-bot") {
        return parse_args(args).map(Cli::Smoke);
    }
    let mut target = BotTarget::SelfHosted;
    let mut account = json_bot::DEFAULT_BOT_ACCOUNT.to_string();
    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--self-hosted" => target = BotTarget::SelfHosted,
            "--connect" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "missing <host:port> after --connect".to_string())?;
                target = BotTarget::Connect(raw);
            }
            "--account" => {
                account = iter
                    .next()
                    .filter(|a| !a.trim().is_empty())
                    .ok_or_else(|| "missing <name> after --account".to_string())?;
            }
            other => {
                return Err(format!(
                    "unknown --json-bot argument '{other}'. Usage: uo-smoke --json-bot [--self-hosted | --connect <host:port>] [--account <name>]"
                ));
            }
        }
    }
    Ok(Cli::JsonBot { target, account })
}

fn parse_args<I>(args: I) -> Result<SmokeMode, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter();
    let Some(first) = iter.next() else {
        return Ok(SmokeMode::SelfHosted);
    };

    match first.as_str() {
        "--self-hosted" => {
            if let Some(extra) = iter.next() {
                return Err(format!(
                    "unexpected extra argument '{extra}' after --self-hosted"
                ));
            }
            Ok(SmokeMode::SelfHosted)
        }
        "--addr" => {
            let raw = iter
                .next()
                .ok_or_else(|| "missing <ip:port> argument after --addr".to_string())?;
            if let Some(extra) = iter.next() {
                return Err(format!(
                    "unexpected extra argument '{extra}' after --addr {raw}"
                ));
            }
            let addr: SocketAddr = raw
                .parse()
                .map_err(|e| format!("invalid socket address '{raw}': {e}"))?;
            Ok(SmokeMode::External(addr))
        }
        other => Err(format!(
            "unknown argument '{other}'. Usage: uo-smoke [--self-hosted | --addr <ip:port>] | --json-bot [--self-hosted | --connect <host:port>] [--account <name>]"
        )),
    }
}

async fn run_smoke_protocol(login_addr: SocketAddr) -> Result<(), String> {
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    let is_loopback_v4 = login_addr.ip() == IpAddr::V4(Ipv4Addr::LOCALHOST);

    // Step (a): Login TCP connect -> 21-byte 0xEF SeedExtended + 62-byte 0x80 AccountLogin.
    let mut login_client = SmokeClient::connect(login_addr, version).await?;
    let seed = u32::from_be_bytes(Ipv4Addr::LOCALHOST.octets());
    let ef_len = login_client
        .send_packet(&ClientPacket::SeedExtended { seed, version })
        .await?;
    if ef_len != 21 {
        return Err(format!(
            "expected 21-byte 0xEF SeedExtended, encoded {ef_len} bytes"
        ));
    }
    let login_len = login_client
        .send_packet(&ClientPacket::AccountLogin {
            username: SMOKE_USERNAME.to_string(),
            password: SMOKE_PASSWORD.to_string(),
            next_login_key: 0,
        })
        .await?;
    if login_len != 62 {
        return Err(format!(
            "expected 62-byte 0x80 AccountLogin, encoded {login_len} bytes"
        ));
    }
    println!(
        "[smoke] (a) Login TCP connected to {login_addr}; sent 0xEF ({version}, {ef_len}B) + 0x80 ({login_len}B)"
    );

    // Step (b): Read raw uncompressed 0xA8 ServerList and verify REVERSED IPv4 bytes on wire.
    let (a8_raw, a8_pkt) = login_client.next_packet().await?;
    if a8_raw.first().copied() != Some(0xA8) {
        return Err(format!(
            "expected raw 0xA8 ServerList, got 0x{:02X}",
            a8_raw.first().copied().unwrap_or(0)
        ));
    }
    let servers = match a8_pkt {
        ServerPacket::ServerList { servers, .. } => servers,
        other => return Err(format!("expected ServerList (0xA8), got {other:?}")),
    };
    let first_shard = servers
        .first()
        .ok_or_else(|| "0xA8 ServerList contained zero shards".to_string())?;
    if first_shard.index != 0 {
        return Err(format!(
            "expected first shard index 0 in 0xA8, got {}",
            first_shard.index
        ));
    }
    if a8_raw.len() < 46 {
        return Err(format!(
            "0xA8 frame too short ({} bytes < 46)",
            a8_raw.len()
        ));
    }
    let a8_ip_wire = &a8_raw[42..46];
    let [a, b, c, d] = first_shard.address.octets();
    let expected_reversed = [d, c, b, a];
    if a8_ip_wire != expected_reversed {
        return Err(format!(
            "0xA8 wire IPv4 mismatch: expected reversed {expected_reversed:?}, got {a8_ip_wire:?}"
        ));
    }
    if is_loopback_v4 && a8_ip_wire != [1, 0, 0, 127] {
        return Err(format!(
            "0xA8 loopback wire IPv4 must be reversed [1, 0, 0, 127], got {a8_ip_wire:?}"
        ));
    }
    println!(
        "[smoke] (b) Received raw uncompressed 0xA8 ServerList (shard='{}', wire IPv4={a8_ip_wire:?} REVERSED -> {})",
        first_shard.name, first_shard.address
    );

    // Step (c): Send 0xA0 SelectServer(0), read raw uncompressed 11-byte 0x8C PlayServerRelay.
    let a0_len = login_client
        .send_packet(&ClientPacket::SelectServer { shard_index: 0 })
        .await?;
    if a0_len != 3 {
        return Err(format!(
            "expected 3-byte 0xA0 SelectServer, encoded {a0_len} bytes"
        ));
    }
    let (relay_raw, relay_pkt) = login_client.next_packet().await?;
    if relay_raw.len() != 11 || relay_raw[0] != 0x8C {
        return Err(format!(
            "expected 11-byte raw 0x8C PlayServerRelay, got {} bytes (id=0x{:02X})",
            relay_raw.len(),
            relay_raw[0]
        ));
    }
    let (relay_ip, relay_port, auth_id) = match relay_pkt {
        ServerPacket::PlayServerRelay {
            address,
            port,
            auth_id,
        } => (address, port, auth_id),
        other => return Err(format!("expected PlayServerRelay (0x8C), got {other:?}")),
    };
    let relay_ip_wire = &relay_raw[1..5];
    if relay_ip_wire != relay_ip.octets() {
        return Err(format!(
            "0x8C wire IPv4 mismatch: expected normal {:?}, got {relay_ip_wire:?}",
            relay_ip.octets()
        ));
    }
    if is_loopback_v4 && relay_ip_wire != [127, 0, 0, 1] {
        return Err(format!(
            "0x8C loopback wire IPv4 must be normal [127, 0, 0, 1], got {relay_ip_wire:?}"
        ));
    }
    if auth_id == 0 || relay_port == 0 {
        return Err(format!(
            "invalid 0x8C relay fields: port={relay_port}, auth_id=0x{auth_id:08X}"
        ));
    }
    println!(
        "[smoke] (c) Received raw uncompressed 0x8C PlayServerRelay (wire IPv4={relay_ip_wire:?} NORMAL -> {relay_ip}:{relay_port}, auth_id=0x{auth_id:08X})"
    );

    // Step (d): Close login socket, open fresh Game TCP socket, send 4-byte auth_id (BE) + 65-byte 0x91.
    login_client.shutdown().await;
    let game_addr = SocketAddr::from((relay_ip, relay_port));
    let mut game_client = SmokeClient::connect(game_addr, version).await?;
    let glogin_wire = encode_client_packet(&ClientPacket::GameServerLogin {
        auth_id,
        username: SMOKE_USERNAME.to_string(),
        password: SMOKE_PASSWORD.to_string(),
    })
    .map_err(|e| format!("failed to encode 0x91 GameServerLogin: {e}"))?;
    if glogin_wire.len() != 65 {
        return Err(format!(
            "expected 65-byte 0x91 GameServerLogin, encoded {} bytes",
            glogin_wire.len()
        ));
    }
    let mut game_hello = Vec::with_capacity(69);
    game_hello.extend_from_slice(&auth_id.to_be_bytes());
    game_hello.extend_from_slice(&glogin_wire);
    game_client.write_raw(&game_hello).await?;

    // Step (e): Immediately enable Huffman decompression on all subsequent S -> C reads!
    game_client.enable_huffman();
    println!(
        "[smoke] (d) Closed login socket, opened Game TCP to {game_addr}; sent 4B auth_id + 65B 0x91; S->C Huffman enabled"
    );

    let mut saw_features: Option<u32> = None;
    let mut selected_char: Option<(String, usize)> = None;
    while saw_features.is_none() || selected_char.is_none() {
        let (frame, pkt) = game_client.next_game_packet().await?;
        match pkt {
            ServerPacket::SupportedFeatures { flags, extended } => {
                if frame.len() != 5 || !extended {
                    return Err(format!(
                        "expected 5-byte extended 0xB9 SupportedFeatures for {version}, got {} bytes (extended={extended})",
                        frame.len()
                    ));
                }
                saw_features = Some(flags);
            }
            ServerPacket::CharacterList {
                characters,
                cities,
                new_format,
                ..
            } => {
                if !new_format {
                    return Err("expected 7.0.13.0+ new_format 0xA9 CharacterList".to_string());
                }
                let first_char =
                    characters
                        .iter()
                        .find(|c| !c.name.is_empty())
                        .ok_or_else(|| {
                            "0xA9 CharacterList contained no populated character".to_string()
                        })?;
                if cities.is_empty() {
                    return Err("0xA9 CharacterList contained zero starting cities".to_string());
                }
                selected_char = Some((first_char.name.clone(), cities.len()));
            }
            other => {
                return Err(format!(
                    "unexpected packet during post-0x91 handshake: {other:?}"
                ));
            }
        }
    }
    let features = saw_features.ok_or_else(|| "missing 0xB9 SupportedFeatures".to_string())?;
    let (char_name, city_count) =
        selected_char.ok_or_else(|| "missing 0xA9 CharacterList".to_string())?;
    println!(
        "[smoke] (e) Huffman-decoded 0xB9 (5B extended, flags=0x{features:08X}) + 0xA9 (7.0.13.0+, char='{char_name}', cities={city_count})"
    );

    // Step (f): Send 0x5D LoginCharacter -> verify 0x1B, 0xBF(0x08), 0x20, 0x55, welcome 0xAE.
    let login_char_len = game_client
        .send_packet(&ClientPacket::LoginCharacter {
            name: char_name.clone(),
            client_flags: 0x0000_001F,
            slot: 0,
            client_ip: seed,
        })
        .await?;
    if login_char_len != 73 {
        return Err(format!(
            "expected 73-byte 0x5D LoginCharacter, encoded {login_char_len} bytes"
        ));
    }

    let mut login_confirm: Option<(Serial, Point3D)> = None;
    let mut map_change: Option<Facet> = None;
    let mut draw_player: Option<(Serial, Point3D)> = None;
    let mut login_complete = false;
    let mut welcome_msg: Option<String> = None;

    while login_confirm.is_none()
        || map_change.is_none()
        || draw_player.is_none()
        || !login_complete
        || welcome_msg.is_none()
    {
        let (_frame, pkt) = game_client.next_game_packet().await?;
        match pkt {
            ServerPacket::LoginConfirm {
                serial,
                pos,
                map_width,
                map_height,
                ..
            } => {
                if !serial.is_mobile() {
                    return Err(format!(
                        "0x1B LoginConfirm serial {serial} is not a valid mobile"
                    ));
                }
                if map_width == 0 || map_height == 0 {
                    return Err(format!(
                        "0x1B LoginConfirm invalid map dimensions {map_width}x{map_height}"
                    ));
                }
                login_confirm = Some((serial, pos));
            }
            ServerPacket::MapChange { facet } => {
                map_change = Some(facet);
            }
            ServerPacket::DrawGamePlayer { serial, pos, .. } => {
                draw_player = Some((serial, pos));
            }
            ServerPacket::LoginComplete => {
                login_complete = true;
            }
            ServerPacket::UnicodeMessage { text, .. } => {
                if text.is_empty() {
                    return Err("welcome 0xAE UnicodeMessage was empty".to_string());
                }
                welcome_msg = Some(text);
            }
            other => {
                return Err(format!(
                    "unexpected packet during world entry after 0x5D: {other:?}"
                ));
            }
        }
    }

    let (confirm_serial, spawn_pos) =
        login_confirm.ok_or_else(|| "missing 0x1B LoginConfirm".to_string())?;
    let (draw_serial, draw_pos) =
        draw_player.ok_or_else(|| "missing 0x20 DrawGamePlayer".to_string())?;
    let facet = map_change.ok_or_else(|| "missing 0xBF(0x08) MapChange".to_string())?;
    let welcome = welcome_msg.ok_or_else(|| "missing welcome 0xAE UnicodeMessage".to_string())?;
    if confirm_serial != draw_serial || spawn_pos != draw_pos {
        return Err(format!(
            "0x1B ({confirm_serial} @ {spawn_pos:?}) disagreed with 0x20 ({draw_serial} @ {draw_pos:?})"
        ));
    }
    println!(
        "[smoke] (f) Entered world via 0x5D: 0x1B + 0xBF(0x08 {facet:?}) + 0x20 + 0x55 + 0xAE (serial={confirm_serial}, pos=({},{},{}), welcome='{}')",
        spawn_pos.x, spawn_pos.y, spawn_pos.z, welcome
    );

    // Step (g): Send 0x73 Ping(42) -> assert 0x73 PingAck(42).
    game_client
        .send_packet(&ClientPacket::Ping { sequence: PING_SEQ })
        .await?;
    let (_frame, ping_pkt) = game_client.next_game_packet().await?;
    match ping_pkt {
        ServerPacket::PingAck { sequence } if sequence == PING_SEQ => {}
        other => {
            return Err(format!("expected 0x73 PingAck({PING_SEQ}), got {other:?}"));
        }
    }
    println!("[smoke] (g) Verified 0x73 Ping({PING_SEQ}) -> PingAck({PING_SEQ})");

    // Step (h): Movement turn (seq=0) + step (seq=1) -> two 0x22 MoveAcks;
    // then bad seq=99 -> 0x21 MoveReject; then recovery seq=0 -> 0x22 MoveAck(0).
    game_client
        .send_packet(&ClientPacket::MoveRequest {
            direction: Direction::East,
            running: false,
            sequence: 0,
            fastwalk_key: 0,
        })
        .await?;
    game_client
        .send_packet(&ClientPacket::MoveRequest {
            direction: Direction::East,
            running: false,
            sequence: 1,
            fastwalk_key: 0,
        })
        .await?;

    for expected_seq in [0u8, 1u8] {
        let (_frame, ack_pkt) = game_client.next_game_packet().await?;
        match ack_pkt {
            ServerPacket::MoveAck { sequence, .. } if sequence == expected_seq => {}
            other => {
                return Err(format!(
                    "expected 0x22 MoveAck({expected_seq}), got {other:?}"
                ));
            }
        }
    }

    game_client
        .send_packet(&ClientPacket::MoveRequest {
            direction: Direction::East,
            running: false,
            sequence: 99,
            fastwalk_key: 0,
        })
        .await?;
    let (_frame, reject_pkt) = game_client.next_game_packet().await?;
    let reject_pos = match reject_pkt {
        ServerPacket::MoveReject {
            sequence: 99,
            pos,
            direction,
        } => {
            let expected_x = spawn_pos.x.saturating_add(1);
            if pos.x != expected_x || pos.y != spawn_pos.y || direction != Direction::East {
                return Err(format!(
                    "0x21 MoveReject state mismatch: expected ({expected_x}, {}, East), got ({}, {}, {direction:?})",
                    spawn_pos.y, pos.x, pos.y
                ));
            }
            pos
        }
        other => return Err(format!("expected 0x21 MoveReject(99), got {other:?}")),
    };

    game_client
        .send_packet(&ClientPacket::MoveRequest {
            direction: Direction::East,
            running: false,
            sequence: 0,
            fastwalk_key: 0,
        })
        .await?;
    let (_frame, recover_pkt) = game_client.next_game_packet().await?;
    match recover_pkt {
        ServerPacket::MoveAck { sequence: 0, .. } => {}
        other => {
            return Err(format!("expected recovery 0x22 MoveAck(0), got {other:?}"));
        }
    }
    println!(
        "[smoke] (h) Verified 0x02 movement: turn(0)+step(1) -> 2x 0x22, bad(99) -> 0x21 @ ({},{},{}), recovery(0) -> 0x22",
        reject_pos.x, reject_pos.y, reject_pos.z
    );

    // Step (i): Send 0xAD UnicodeSpeechRequest("Hail NotATree!") -> assert 0xAE echo.
    game_client
        .send_packet(&ClientPacket::UnicodeSpeechRequest {
            speech_type: 0x00,
            hue: 0x03B2,
            font: 0x0003,
            lang: "ENU".to_string(),
            keywords: Vec::new(),
            text: SMOKE_SPEECH.to_string(),
        })
        .await?;
    let (_frame, speech_pkt) = game_client.next_game_packet().await?;
    match speech_pkt {
        ServerPacket::UnicodeMessage { text, .. } if text.contains(SMOKE_SPEECH) => {
            println!("[smoke] (i) Verified 0xAD -> 0xAE Unicode speech echo: '{text}'");
        }
        other => {
            return Err(format!(
                "expected 0xAE UnicodeMessage containing '{SMOKE_SPEECH}', got {other:?}"
            ));
        }
    }

    // Step (j): Cleanly close Game TCP connection.
    game_client.shutdown().await;
    Ok(())
}

async fn run(mode: SmokeMode) -> Result<(), String> {
    match mode {
        SmokeMode::SelfHosted => {
            let bind_addr = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
            let shard = spawn_shard(ShardConfig::for_bind(bind_addr))
                .await
                .map_err(|e| format!("failed to boot self-hosted uo-world shard: {e}"))?;
            let addr = shard.local_addr;
            println!("[smoke] Booted self-hosted uo-world shard on {addr}");
            let result = run_smoke_protocol(addr).await;
            shard.shutdown_and_wait().await;
            result?;
            println!("[smoke] (j) Cleanly shut down client & self-hosted shard — PASS");
            Ok(())
        }
        SmokeMode::External(addr) => {
            println!("[smoke] Targeting external uo-server at {addr}");
            run_smoke_protocol(addr).await?;
            println!("[smoke] (j) Cleanly shut down client — PASS");
            Ok(())
        }
    }
}

/// Runs the JSON bot over the process stdin/stdout. Diagnostics go to stderr only.
async fn run_bot(target: BotTarget, account: String) -> Result<(), String> {
    let (addr, shard) = match target {
        BotTarget::SelfHosted => {
            let bind_addr = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
            let shard = spawn_shard(ShardConfig::for_bind(bind_addr))
                .await
                .map_err(|e| format!("failed to boot self-hosted uo-world shard: {e}"))?;
            (shard.local_addr, Some(shard))
        }
        BotTarget::Connect(raw) => {
            let addr = tokio::net::lookup_host(raw.as_str())
                .await
                .map_err(|e| format!("failed to resolve '{raw}': {e}"))?
                .next()
                .ok_or_else(|| format!("'{raw}' resolved to no address"))?;
            (addr, None)
        }
    };
    let result = Box::pin(json_bot::run_json_bot(
        tokio::io::stdin(),
        tokio::io::stdout(),
        addr,
        &account,
    ))
    .await;
    if let Some(shard) = shard {
        shard.shutdown_and_wait().await;
    }
    result.map(|_| ())
}

fn main() -> ExitCode {
    let cli = match parse_cli(env::args().skip(1)) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("[smoke] argument error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("[smoke] failed to start tokio runtime: {err}");
            return ExitCode::FAILURE;
        }
    };

    let result = match cli {
        Cli::Smoke(mode) => runtime.block_on(run(mode)),
        Cli::JsonBot { target, account } => runtime.block_on(run_bot(target, account)),
    };
    // tokio's stdin reader parks a blocking thread that cannot be cancelled; do not wait on it.
    runtime.shutdown_timeout(Duration::from_millis(100));

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("[smoke] FAILED: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uo_crypto::huffman;
    use uo_protocol::encode_server_packet;
    use uo_types::Notoriety;

    #[test]
    fn parse_args_supports_self_hosted_and_external_addr() -> Result<(), String> {
        assert_eq!(parse_args(Vec::<String>::new())?, SmokeMode::SelfHosted);
        assert_eq!(
            parse_args(["--self-hosted".to_string()])?,
            SmokeMode::SelfHosted
        );
        assert_eq!(
            parse_args(["--addr".to_string(), "127.0.0.1:2593".to_string()])?,
            SmokeMode::External(SocketAddr::from((Ipv4Addr::LOCALHOST, 2593)))
        );
        assert!(parse_args(["--unknown".to_string()]).is_err());
        assert!(parse_args(["--addr".to_string()]).is_err());
        Ok(())
    }

    #[test]
    fn parse_cli_routes_json_bot_flags() -> Result<(), String> {
        let args = |a: &[&str]| a.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert_eq!(parse_cli(args(&[]))?, Cli::Smoke(SmokeMode::SelfHosted));
        assert_eq!(
            parse_cli(args(&["--json-bot"]))?,
            Cli::JsonBot {
                target: BotTarget::SelfHosted,
                account: json_bot::DEFAULT_BOT_ACCOUNT.to_string(),
            }
        );
        assert_eq!(
            parse_cli(args(&[
                "--json-bot",
                "--connect",
                "shard.local:2593",
                "--account",
                "ann"
            ]))?,
            Cli::JsonBot {
                target: BotTarget::Connect("shard.local:2593".to_string()),
                account: "ann".to_string(),
            }
        );
        assert!(parse_cli(args(&["--json-bot", "--connect"])).is_err());
        assert!(parse_cli(args(&["--json-bot", "--bogus"])).is_err());
        Ok(())
    }

    #[test]
    fn try_extract_frame_handles_coalesced_huffman_stream() -> Result<(), String> {
        let table = PacketLengthTable::for_version(ClientVersion::DEFAULT_CLASSIC_UO);
        let p1 = encode_server_packet(&ServerPacket::SupportedFeatures {
            flags: 0x0003_801F,
            extended: true,
        })
        .map_err(|e| e.to_string())?;
        let p2 = encode_server_packet(&ServerPacket::MoveAck {
            sequence: 7,
            notoriety: Notoriety::Innocent,
        })
        .map_err(|e| e.to_string())?;
        let p3 = encode_server_packet(&ServerPacket::LoginComplete).map_err(|e| e.to_string())?;

        let mut wire = huffman::compress(&p1);
        huffman::compress_append(&p2, &mut wire);
        huffman::compress_append(&p3, &mut wire);

        let mut huff = HuffmanDecoder::new();
        let mut decoded = Vec::new();
        let mut frames = Vec::new();
        for b in &wire {
            huff.decompress(std::slice::from_ref(b), &mut decoded, MAX_DECODED_BUFFER)
                .map_err(|e| e.to_string())?;
            while let Some(frame) = try_extract_frame(&mut decoded, &table)? {
                frames.push(frame);
            }
        }

        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0], p1);
        assert_eq!(frames[1], p2);
        assert_eq!(frames[2], p3);
        assert!(decoded.is_empty());
        Ok(())
    }

    #[test]
    fn try_extract_frame_rejects_dynamic_length_below_three() {
        let table = PacketLengthTable::for_version(ClientVersion::DEFAULT_CLASSIC_UO);
        let mut buf = vec![0xAE, 0x00, 0x02];
        assert!(try_extract_frame(&mut buf, &table).is_err());
    }
}
