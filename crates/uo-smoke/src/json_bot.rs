//! `--json-bot`: a non-blocking, line-delimited JSON playtest driver.
//!
//! Commands arrive as one JSON object per line on the input stream; events leave as one JSON
//! object per line on the output stream. Every event carries a strictly increasing `seq` and the
//! bot `tick` (50 ms) it was produced on. The loop never blocks on input: inbound server frames,
//! the tick timer and commands are awaited together, and server events keep flowing while a
//! command settles. Each processed input line yields exactly one `observation` event — the seed of
//! the RFC-0006 `GameCommand -> ObservationDigest` bus. The wire contract lives in `AGENTS.md`.

use std::collections::{BTreeSet, VecDeque};
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{MissedTickBehavior, timeout};
use uo_crypto::huffman::HuffmanDecoder;
use uo_protocol::{ClientPacket, ServerPacket, decode_server_packet, encode_client_packet};
use uo_types::packet_table::PacketLengthTable;
use uo_types::{ClientVersion, Direction, Facet, MoveSequence, Point3D, Serial};

use crate::{MAX_DECODED_BUFFER, READ_TIMEOUT, SmokeClient, try_extract_frame};

/// Length of one bot tick (matches the shard's default 20 Hz simulation tick).
pub(crate) const BOT_TICK: Duration = Duration::from_millis(50);
/// Ticks a command may wait for its reply before its observation is emitted with `timed_out`.
const SETTLE_TICKS: u64 = 20;
/// Ticks allowed between `0x5D` and `0x55` LoginComplete before the bot gives up.
const ENTRY_TIMEOUT_TICKS: u64 = 200;
/// Upper bound accepted by `{"cmd":"wait"}` (10 minutes of ticks).
const MAX_WAIT_TICKS: u64 = 12_000;
/// Longest command line accepted on input; longer lines are discarded with an `error` event.
const MAX_COMMAND_LINE_BYTES: usize = 4096;
/// Longest speech accepted by `{"cmd":"say"}` (in chars).
const MAX_SPEECH_CHARS: usize = 256;
/// Default account used when `--account` is not given.
pub(crate) const DEFAULT_BOT_ACCOUNT: &str = "bot";

/// Compass facing on the JSON boundary (UO wire order `0..=7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BotDirection {
    #[serde(alias = "n")]
    North,
    #[serde(alias = "ne", alias = "right")]
    Northeast,
    #[serde(alias = "e")]
    East,
    #[serde(alias = "se", alias = "down")]
    Southeast,
    #[serde(alias = "s")]
    South,
    #[serde(alias = "sw", alias = "left")]
    Southwest,
    #[serde(alias = "w")]
    West,
    #[serde(alias = "nw", alias = "up")]
    Northwest,
}

impl From<BotDirection> for Direction {
    fn from(dir: BotDirection) -> Self {
        match dir {
            BotDirection::North => Self::North,
            BotDirection::Northeast => Self::Right,
            BotDirection::East => Self::East,
            BotDirection::Southeast => Self::Down,
            BotDirection::South => Self::South,
            BotDirection::Southwest => Self::Left,
            BotDirection::West => Self::West,
            BotDirection::Northwest => Self::Up,
        }
    }
}

impl From<Direction> for BotDirection {
    fn from(dir: Direction) -> Self {
        match dir {
            Direction::North => Self::North,
            Direction::Right => Self::Northeast,
            Direction::East => Self::East,
            Direction::Down => Self::Southeast,
            Direction::South => Self::South,
            Direction::Left => Self::Southwest,
            Direction::West => Self::West,
            Direction::Up => Self::Northwest,
        }
    }
}

/// Tile position on the JSON boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct Pos {
    x: u16,
    y: u16,
    z: i8,
}

impl From<Point3D> for Pos {
    fn from(p: Point3D) -> Self {
        Self {
            x: p.x,
            y: p.y,
            z: p.z,
        }
    }
}

fn default_wait_ticks() -> u64 {
    1
}

/// One command line (the optional `id` field is stripped before parsing and echoed back).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum BotCommand {
    /// `0x02` move request; a different facing turns in place, the same facing steps.
    Walk {
        dir: BotDirection,
        #[serde(default)]
        run: bool,
    },
    /// `0xAD` Unicode speech.
    Say { text: String },
    /// `0x73` ping.
    Ping {},
    /// Let `ticks` bot ticks pass while server events keep flowing.
    Wait {
        #[serde(default = "default_wait_ticks")]
        ticks: u64,
    },
    /// Emit an observation without touching the wire.
    Observe {},
    /// Leave the world and stop.
    Quit {},
}

impl BotCommand {
    const fn name(&self) -> &'static str {
        match self {
            Self::Walk { .. } => "walk",
            Self::Say { .. } => "say",
            Self::Ping {} => "ping",
            Self::Wait { .. } => "wait",
            Self::Observe {} => "observe",
            Self::Quit {} => "quit",
        }
    }
}

/// Parses one non-blank input line into `(command, id)`.
fn parse_command_line(line: &str) -> Result<(BotCommand, Option<Value>), String> {
    let mut value: Value =
        serde_json::from_str(line).map_err(|e| format!("malformed JSON: {e}"))?;
    let obj = value
        .as_object_mut()
        .ok_or_else(|| "command must be a JSON object".to_string())?;
    let id = obj.remove("id");
    let cmd =
        serde_json::from_value::<BotCommand>(value).map_err(|e| format!("invalid command: {e}"))?;
    match &cmd {
        BotCommand::Say { text } if text.trim().is_empty() => {
            return Err("say: text must not be empty".to_string());
        }
        BotCommand::Say { text } if text.chars().count() > MAX_SPEECH_CHARS => {
            return Err(format!("say: text exceeds {MAX_SPEECH_CHARS} chars"));
        }
        BotCommand::Wait { ticks } if *ticks > MAX_WAIT_TICKS => {
            return Err(format!("wait: ticks exceeds {MAX_WAIT_TICKS}"));
        }
        _ => {}
    }
    Ok((cmd, id))
}

/// One event payload (serialized with `"type"` as its tag).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Event {
    LoginOk {
        account: String,
        character: String,
        shard: String,
    },
    EnteredWorld {
        serial: String,
        pos: Pos,
        facing: BotDirection,
        facet: String,
        body: u16,
    },
    Moved {
        move_seq: u8,
        pos: Pos,
        facing: BotDirection,
        running: bool,
        turned: bool,
    },
    MoveRejected {
        move_seq: u8,
        pos: Pos,
        facing: BotDirection,
    },
    Speech {
        serial: String,
        name: String,
        text: String,
        msg_type: u8,
        hue: u16,
        own: bool,
    },
    PingAck {
        ping_seq: u8,
    },
    ObjectEnter {
        serial: String,
        packet: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pos: Option<Pos>,
    },
    ObjectMoved {
        serial: String,
        pos: Pos,
        facing: BotDirection,
    },
    ObjectLeave {
        serial: String,
    },
    Packet {
        id: String,
        len: usize,
    },
    Error {
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<Value>,
    },
    Observation {
        #[serde(skip_serializing_if = "Option::is_none")]
        cmd: Option<&'static str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<Value>,
        timed_out: bool,
        in_world: bool,
        serial: Option<String>,
        pos: Pos,
        facing: BotDirection,
        facet: String,
        known_objects: usize,
        next_move_seq: u8,
        pending_moves: usize,
    },
    Disconnected {
        reason: String,
    },
}

#[derive(Serialize)]
struct Envelope<'a> {
    seq: u64,
    tick: u64,
    #[serde(flatten)]
    event: &'a Event,
}

/// Serializes events as JSON lines with a strictly increasing `seq`.
struct Emitter<W> {
    out: W,
    seq: u64,
}

impl<W: AsyncWrite + Unpin> Emitter<W> {
    async fn emit(&mut self, tick: u64, event: Event) -> Result<(), String> {
        self.seq += 1;
        let mut line = serde_json::to_vec(&Envelope {
            seq: self.seq,
            tick,
            event: &event,
        })
        .map_err(|e| format!("failed to encode event: {e}"))?;
        line.push(b'\n');
        self.out
            .write_all(&line)
            .await
            .map_err(|e| format!("failed to write event: {e}"))?;
        self.out
            .flush()
            .await
            .map_err(|e| format!("failed to flush events: {e}"))
    }
}

/// What a command is waiting for before its observation is emitted.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Expect {
    Ticks,
    Move(u8),
    Ping(u8),
    Speech(String),
}

#[derive(Debug)]
struct Pending {
    cmd: &'static str,
    id: Option<Value>,
    until_tick: u64,
    expect: Expect,
}

#[derive(Debug, Clone, Copy)]
struct PendingMove {
    seq: u8,
    dir: Direction,
    running: bool,
}

/// The bot's client-side model of its player and its view.
#[derive(Debug, Default)]
struct BotState {
    serial: Option<Serial>,
    body: u16,
    pos: Point3D,
    facing: Direction,
    facet: Facet,
    map_size: (u16, u16),
    in_world: bool,
    next_move_seq: MoveSequence,
    pending_moves: VecDeque<PendingMove>,
    known: BTreeSet<Serial>,
    ping_seq: u8,
}

impl BotState {
    fn observation(&self, cmd: Option<&'static str>, id: Option<Value>, timed_out: bool) -> Event {
        Event::Observation {
            cmd,
            id,
            timed_out,
            in_world: self.in_world,
            serial: self.serial.map(|s| s.to_string()),
            pos: self.pos.into(),
            facing: self.facing.into(),
            facet: facet_name(self.facet),
            known_objects: self.known.len(),
            next_move_seq: self.next_move_seq.raw(),
            pending_moves: self.pending_moves.len(),
        }
    }

    /// Applies one decoded server packet, returning the events it produces.
    fn observe(&mut self, pkt: ServerPacket) -> Vec<Event> {
        match pkt {
            ServerPacket::LoginConfirm {
                serial,
                body,
                pos,
                direction,
                map_width,
                map_height,
            } => {
                self.serial = Some(serial);
                self.body = body;
                self.pos = pos;
                self.facing = direction;
                self.map_size = (map_width, map_height);
                Vec::new()
            }
            ServerPacket::MapChange { facet } => {
                self.facet = facet;
                Vec::new()
            }
            ServerPacket::DrawGamePlayer { pos, direction, .. } => {
                // ClassicUO resyncs its walk sequence on every 0x20; mirror that.
                self.pos = pos;
                self.facing = direction;
                self.next_move_seq = MoveSequence::INITIAL;
                self.pending_moves.clear();
                Vec::new()
            }
            ServerPacket::LoginComplete if !self.in_world => {
                self.in_world = true;
                vec![Event::EnteredWorld {
                    serial: self.serial.map(|s| s.to_string()).unwrap_or_default(),
                    pos: self.pos.into(),
                    facing: self.facing.into(),
                    facet: facet_name(self.facet),
                    body: self.body,
                }]
            }
            ServerPacket::MoveAck { sequence, .. } => {
                let matched = self.pending_moves.iter().position(|m| m.seq == sequence);
                let Some(mv) = matched.and_then(|i| self.pending_moves.drain(..=i).next_back())
                else {
                    return vec![Event::Packet {
                        id: "0x22".to_string(),
                        len: 3,
                    }];
                };
                let turned = mv.dir != self.facing;
                if !turned {
                    let (w, h) = if self.map_size.0 == 0 {
                        self.facet.dimensions()
                    } else {
                        self.map_size
                    };
                    self.pos = self.pos.stepped(mv.dir, w, h);
                }
                self.facing = mv.dir;
                vec![Event::Moved {
                    move_seq: sequence,
                    pos: self.pos.into(),
                    facing: self.facing.into(),
                    running: mv.running,
                    turned,
                }]
            }
            ServerPacket::MoveReject {
                sequence,
                pos,
                direction,
            } => {
                self.pos = pos;
                self.facing = direction;
                self.next_move_seq = MoveSequence::INITIAL;
                self.pending_moves.clear();
                vec![Event::MoveRejected {
                    move_seq: sequence,
                    pos: pos.into(),
                    facing: direction.into(),
                }]
            }
            ServerPacket::PingAck { sequence } => vec![Event::PingAck { ping_seq: sequence }],
            ServerPacket::UnicodeMessage {
                serial,
                msg_type,
                hue,
                name,
                text,
                ..
            } => vec![Event::Speech {
                own: Some(serial) == self.serial,
                serial: serial.to_string(),
                name,
                text,
                msg_type,
                hue,
            }],
            ServerPacket::MobileMoving {
                serial,
                pos,
                direction,
                ..
            } => {
                if Some(serial) == self.serial {
                    self.pos = pos;
                    self.facing = direction;
                    return Vec::new();
                }
                if self.known.insert(serial) {
                    vec![Event::ObjectEnter {
                        serial: serial.to_string(),
                        packet: "0x77".to_string(),
                        pos: Some(pos.into()),
                    }]
                } else {
                    vec![Event::ObjectMoved {
                        serial: serial.to_string(),
                        pos: pos.into(),
                        facing: direction.into(),
                    }]
                }
            }
            ServerPacket::RemoveEntity { serial } => {
                self.known.remove(&serial);
                vec![Event::ObjectLeave {
                    serial: serial.to_string(),
                }]
            }
            _ => Vec::new(),
        }
    }

    /// Handles frames `uo-protocol` cannot decode yet: object-enter packets are parsed by hand.
    fn observe_raw(&mut self, frame: &[u8]) -> Event {
        if let Some((serial, pos)) = parse_object_enter(frame)
            && Some(serial) != self.serial
        {
            self.known.insert(serial);
            return Event::ObjectEnter {
                serial: serial.to_string(),
                packet: format!("0x{:02X}", frame[0]),
                pos,
            };
        }
        Event::Packet {
            id: format!("0x{:02X}", frame.first().copied().unwrap_or(0)),
            len: frame.len(),
        }
    }
}

fn facet_name(facet: Facet) -> String {
    format!("{facet:?}").to_ascii_lowercase()
}

fn be_u16(frame: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*frame.get(at)?, *frame.get(at + 1)?]))
}

fn be_u32(frame: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes([
        *frame.get(at)?,
        *frame.get(at + 1)?,
        *frame.get(at + 2)?,
        *frame.get(at + 3)?,
    ]))
}

/// Extracts `(serial, pos)` from `0x78` MobileIncoming, `0x1A` WorldItem or `0xF3` WorldItemSA.
fn parse_object_enter(frame: &[u8]) -> Option<(Serial, Option<Pos>)> {
    let point = |x: Option<u16>, y: Option<u16>, z: Option<&u8>| -> Option<Pos> {
        Some(Pos {
            x: x?,
            y: y?,
            z: i8::from_be_bytes([*z?]),
        })
    };
    match *frame.first()? {
        // id, len:u16, serial:u32, body:u16, x:u16, y:u16, z:i8, dir:u8, ...
        0x78 => Some((
            Serial::new(be_u32(frame, 3)?),
            point(be_u16(frame, 9), be_u16(frame, 11), frame.get(13)),
        )),
        // id, len:u16, serial:u32 (bit31 = amount present), ... (variable layout)
        0x1A => Some((Serial::new(be_u32(frame, 3)? & 0x7FFF_FFFF), None)),
        // id, 0x0001:u16, kind:u8, serial:u32, graphic:u16, inc:u8, amt:u16, amt:u16, x, y, z
        0xF3 => Some((
            Serial::new(be_u32(frame, 4)?),
            point(be_u16(frame, 15), be_u16(frame, 17), frame.get(19)),
        )),
        _ => None,
    }
}

/// Outcome of reading one bounded line of command input.
enum LineOutcome {
    Line(Result<String, String>),
    TooLong,
    Eof,
}

/// Reads one line of at most [`MAX_COMMAND_LINE_BYTES`]; longer lines are drained, never buffered.
async fn next_bounded_line<R>(reader: &mut R) -> Result<LineOutcome, String>
where
    R: AsyncBufRead + Unpin,
{
    let limit = u64::try_from(MAX_COMMAND_LINE_BYTES.saturating_add(1)).unwrap_or(u64::MAX);
    let mut bytes = Vec::with_capacity(128);
    let read = (&mut *reader)
        .take(limit)
        .read_until(b'\n', &mut bytes)
        .await
        .map_err(|e| format!("failed to read command input: {e}"))?;
    if read == 0 {
        return Ok(LineOutcome::Eof);
    }
    if bytes.last() == Some(&b'\n') || bytes.len() <= MAX_COMMAND_LINE_BYTES {
        while matches!(bytes.last(), Some(b'\n' | b'\r')) {
            bytes.pop();
        }
        return Ok(LineOutcome::Line(
            String::from_utf8(bytes).map_err(|_| "command line is not valid UTF-8".to_string()),
        ));
    }
    // Drain the rest of the oversized line without buffering it, keeping the next line intact.
    loop {
        let buf = reader
            .fill_buf()
            .await
            .map_err(|e| format!("failed to read command input: {e}"))?;
        if buf.is_empty() {
            return Ok(LineOutcome::TooLong);
        }
        if let Some(i) = buf.iter().position(|&b| b == b'\n') {
            reader.consume(i + 1);
            return Ok(LineOutcome::TooLong);
        }
        let n = buf.len();
        reader.consume(n);
    }
}

/// Spawns the input reader. The channel closes on EOF; read errors are forwarded first.
fn spawn_line_reader<R>(input: R) -> (mpsc::Receiver<Result<String, String>>, JoinHandle<()>)
where
    R: AsyncRead + Unpin + Send + 'static,
{
    let (tx, rx) = mpsc::channel(32);
    let handle = tokio::spawn(async move {
        let mut reader = BufReader::new(input);
        loop {
            let msg = match next_bounded_line(&mut reader).await {
                Ok(LineOutcome::Line(Ok(line))) if line.trim().is_empty() => continue,
                Ok(LineOutcome::Line(line)) => line,
                Ok(LineOutcome::TooLong) => Err(format!(
                    "command line exceeded {MAX_COMMAND_LINE_BYTES} bytes and was discarded"
                )),
                Ok(LineOutcome::Eof) => break,
                Err(err) => {
                    let _ = tx.send(Err(err)).await;
                    break;
                }
            };
            if tx.send(msg).await.is_err() {
                break;
            }
        }
    });
    (rx, handle)
}

/// Spawns the `S -> C` reader: Huffman-decodes the game socket and forwards complete frames.
fn spawn_frame_reader(
    mut read: OwnedReadHalf,
    mut huffman: Option<HuffmanDecoder>,
    mut decoded: Vec<u8>,
    table: PacketLengthTable,
) -> (mpsc::Receiver<Result<Vec<u8>, String>>, JoinHandle<()>) {
    let (tx, rx) = mpsc::channel(256);
    let handle = tokio::spawn(async move {
        let mut buf = vec![0u8; 4096];
        loop {
            loop {
                match try_extract_frame(&mut decoded, &table) {
                    Ok(Some(frame)) => {
                        if tx.send(Ok(frame)).await.is_err() {
                            return;
                        }
                    }
                    Ok(None) => break,
                    Err(err) => {
                        let _ = tx.send(Err(err)).await;
                        return;
                    }
                }
            }
            let n = match read.read(&mut buf).await {
                Ok(0) => {
                    let _ = tx.send(Err("server closed connection".to_string())).await;
                    return;
                }
                Ok(n) => n,
                Err(e) => {
                    let _ = tx.send(Err(format!("TCP read error: {e}"))).await;
                    return;
                }
            };
            let chunk = &buf[..n];
            let res = match huffman.as_mut() {
                Some(dec) => dec
                    .decompress(chunk, &mut decoded, MAX_DECODED_BUFFER)
                    .map_err(|e| format!("Huffman decompression failed: {e}")),
                None if decoded.len().saturating_add(n) > MAX_DECODED_BUFFER => {
                    Err("receive buffer overflow".to_string())
                }
                None => {
                    decoded.extend_from_slice(chunk);
                    Ok(())
                }
            };
            if let Err(err) = res {
                let _ = tx.send(Err(err)).await;
                return;
            }
        }
    });
    (rx, handle)
}

async fn send(write: &mut OwnedWriteHalf, pkt: &ClientPacket) -> Result<(), String> {
    let wire = encode_client_packet(pkt).map_err(|e| format!("failed to encode {pkt:?}: {e}"))?;
    timeout(READ_TIMEOUT, write.write_all(&wire))
        .await
        .map_err(|_| "timed out writing to shard".to_string())?
        .map_err(|e| format!("TCP write error: {e}"))
}

/// Login phase: `0xEF`+`0x80` -> `0xA8` -> `0xA0` -> `0x8C` -> game socket `auth`+`0x91` (Huffman
/// on) -> `0xB9` + `0xA9`. Returns the game client, the chosen character and the shard name.
async fn login(addr: SocketAddr, account: &str) -> Result<(SmokeClient, String, String), String> {
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    let mut login = SmokeClient::connect(addr, version).await?;
    let seed = u32::from_be_bytes(Ipv4Addr::LOCALHOST.octets());
    login
        .send_packet(&ClientPacket::SeedExtended { seed, version })
        .await?;
    login
        .send_packet(&ClientPacket::AccountLogin {
            username: account.to_string(),
            password: account.to_string(),
            next_login_key: 0,
        })
        .await?;
    let shard = match login.next_packet().await?.1 {
        ServerPacket::ServerList { servers, .. } => servers
            .first()
            .map(|s| s.name.clone())
            .ok_or_else(|| "0xA8 ServerList contained zero shards".to_string())?,
        ServerPacket::AccountLoginRejected { reason } => {
            return Err(format!("0x82 account login rejected: {reason:?}"));
        }
        other => return Err(format!("expected 0xA8 ServerList, got {other:?}")),
    };
    login
        .send_packet(&ClientPacket::SelectServer { shard_index: 0 })
        .await?;
    let (ip, port, auth_id) = match login.next_packet().await?.1 {
        ServerPacket::PlayServerRelay {
            address,
            port,
            auth_id,
        } => (address, port, auth_id),
        other => return Err(format!("expected 0x8C PlayServerRelay, got {other:?}")),
    };
    login.shutdown().await;

    let mut game = SmokeClient::connect(SocketAddr::from((ip, port)), version).await?;
    let glogin = encode_client_packet(&ClientPacket::GameServerLogin {
        auth_id,
        username: account.to_string(),
        password: account.to_string(),
    })
    .map_err(|e| format!("failed to encode 0x91: {e}"))?;
    let mut hello = auth_id.to_be_bytes().to_vec();
    hello.extend_from_slice(&glogin);
    game.write_raw(&hello).await?;
    game.enable_huffman();

    let (mut features, mut character) = (false, None);
    while !features || character.is_none() {
        match game.next_game_packet().await?.1 {
            ServerPacket::SupportedFeatures { .. } => features = true,
            ServerPacket::CharacterList { characters, .. } => {
                character = Some(
                    characters
                        .into_iter()
                        .map(|c| c.name)
                        .find(|n| !n.is_empty())
                        .ok_or_else(|| "0xA9 CharacterList has no character".to_string())?,
                );
            }
            ServerPacket::AccountLoginRejected { reason } => {
                return Err(format!("0x82 game login rejected: {reason:?}"));
            }
            _ => {}
        }
    }
    let character = character.ok_or_else(|| "missing 0xA9 CharacterList".to_string())?;
    Ok((game, character, shard))
}

/// Runs the JSON bot against the login server at `addr` until `quit`, input EOF or disconnect.
///
/// Returns `Ok(reason)` when the bot stopped on request (`quit` / input EOF) and `Err(reason)`
/// when the shard connection failed. A `disconnected` event is always the last event written.
pub(crate) async fn run_json_bot<R, W>(
    input: R,
    output: W,
    addr: SocketAddr,
    account: &str,
) -> Result<String, String>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin,
{
    let mut out = Emitter {
        out: output,
        seq: 0,
    };
    let (client, character, shard) = match login(addr, account).await {
        Ok(v) => v,
        Err(err) => {
            out.emit(
                0,
                Event::Disconnected {
                    reason: err.clone(),
                },
            )
            .await?;
            return Err(err);
        }
    };
    out.emit(
        0,
        Event::LoginOk {
            account: account.to_string(),
            character: character.clone(),
            shard,
        },
    )
    .await?;

    let version = client.version;
    let (stream, huffman, decoded) = client.into_parts();
    let (read, mut write) = stream.into_split();
    let (mut frames, frame_task) = spawn_frame_reader(
        read,
        huffman,
        decoded,
        PacketLengthTable::for_version(version),
    );
    let (mut lines, line_task) = spawn_line_reader(input);

    let result = Box::pin(event_loop(
        &mut out,
        &mut write,
        &mut frames,
        &mut lines,
        version,
        character,
    ))
    .await;
    frame_task.abort();
    line_task.abort();
    let _ = write.shutdown().await;
    result
}

async fn event_loop<W: AsyncWrite + Unpin>(
    out: &mut Emitter<W>,
    write: &mut OwnedWriteHalf,
    frames: &mut mpsc::Receiver<Result<Vec<u8>, String>>,
    lines: &mut mpsc::Receiver<Result<String, String>>,
    version: ClientVersion,
    character: String,
) -> Result<String, String> {
    let mut state = BotState::default();
    let mut tick: u64 = 0;
    let mut pending: Option<Pending> = None;
    let mut ticker = tokio::time::interval(BOT_TICK);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ticker.tick().await;

    send(
        write,
        &ClientPacket::LoginCharacter {
            name: character,
            client_flags: 0x0000_001F,
            slot: 0,
            client_ip: u32::from_be_bytes(Ipv4Addr::LOCALHOST.octets()),
        },
    )
    .await?;

    let disconnect = |reason: String| Event::Disconnected { reason };
    loop {
        tokio::select! {
            biased;
            frame = frames.recv() => {
                let frame = match frame {
                    Some(Ok(frame)) => frame,
                    Some(Err(reason)) => {
                        out.emit(tick, disconnect(reason.clone())).await?;
                        return Err(reason);
                    }
                    None => {
                        let reason = "frame reader stopped".to_string();
                        out.emit(tick, disconnect(reason.clone())).await?;
                        return Err(reason);
                    }
                };
                let events = match decode_server_packet(&frame, version) {
                    Ok(ServerPacket::ClientVersionRequest) => {
                        send(write, &ClientPacket::ClientVersionReport { version: version.to_string() }).await?;
                        Vec::new()
                    }
                    Ok(pkt) => state.observe(pkt),
                    Err(_) => vec![state.observe_raw(&frame)],
                };
                for event in events {
                    let settles = match (&pending, &event) {
                        (Some(Pending { expect: Expect::Move(s), .. }), Event::Moved { move_seq, .. }) => move_seq == s,
                        (Some(Pending { expect: Expect::Move(_), .. }), Event::MoveRejected { .. }) => true,
                        (Some(Pending { expect: Expect::Ping(s), .. }), Event::PingAck { ping_seq }) => ping_seq == s,
                        (Some(Pending { expect: Expect::Speech(t), .. }), Event::Speech { own: true, text, .. }) => text == t,
                        _ => false,
                    };
                    out.emit(tick, event).await?;
                    if settles && let Some(p) = pending.take() {
                        out.emit(tick, state.observation(Some(p.cmd), p.id, false)).await?;
                    }
                }
            }
            _ = ticker.tick() => {
                tick += 1;
                if !state.in_world && tick > ENTRY_TIMEOUT_TICKS {
                    let reason = "timed out waiting for world entry after 0x5D".to_string();
                    out.emit(tick, disconnect(reason.clone())).await?;
                    return Err(reason);
                }
                if pending.as_ref().is_some_and(|p| tick >= p.until_tick)
                    && let Some(p) = pending.take()
                {
                    let timed_out = p.expect != Expect::Ticks;
                    out.emit(tick, state.observation(Some(p.cmd), p.id, timed_out)).await?;
                }
            }
            line = lines.recv(), if state.in_world && pending.is_none() => {
                let line = match line {
                    Some(Ok(line)) => line,
                    Some(Err(message)) => {
                        out.emit(tick, Event::Error { message, id: None }).await?;
                        out.emit(tick, state.observation(None, None, false)).await?;
                        continue;
                    }
                    None => {
                        out.emit(tick, state.observation(None, None, false)).await?;
                        let reason = "input closed".to_string();
                        out.emit(tick, disconnect(reason.clone())).await?;
                        return Ok(reason);
                    }
                };
                let (cmd, id) = match parse_command_line(line.trim()) {
                    Ok(parsed) => parsed,
                    Err(message) => {
                        out.emit(tick, Event::Error { message, id: None }).await?;
                        out.emit(tick, state.observation(None, None, false)).await?;
                        continue;
                    }
                };
                let name = cmd.name();
                let until_tick = tick + SETTLE_TICKS;
                let expect = match cmd {
                    BotCommand::Walk { dir, run } => {
                        let seq = state.next_move_seq.raw();
                        let dir = Direction::from(dir);
                        send(write, &ClientPacket::MoveRequest { direction: dir, running: run, sequence: seq, fastwalk_key: 0 }).await?;
                        state.next_move_seq = state.next_move_seq.next();
                        state.pending_moves.push_back(PendingMove { seq, dir, running: run });
                        Some(Expect::Move(seq))
                    }
                    BotCommand::Say { text } => {
                        send(write, &ClientPacket::UnicodeSpeechRequest {
                            speech_type: 0x00,
                            hue: 0x03B2,
                            font: 0x0003,
                            lang: "ENU".to_string(),
                            keywords: Vec::new(),
                            text: text.clone(),
                        }).await?;
                        Some(Expect::Speech(text))
                    }
                    BotCommand::Ping {} => {
                        let seq = state.ping_seq;
                        state.ping_seq = state.ping_seq.wrapping_add(1);
                        send(write, &ClientPacket::Ping { sequence: seq }).await?;
                        Some(Expect::Ping(seq))
                    }
                    BotCommand::Wait { ticks } => {
                        pending = Some(Pending { cmd: name, id, until_tick: tick + ticks, expect: Expect::Ticks });
                        continue;
                    }
                    BotCommand::Observe {} => None,
                    BotCommand::Quit {} => {
                        out.emit(tick, state.observation(Some(name), id, false)).await?;
                        let reason = "quit".to_string();
                        out.emit(tick, disconnect(reason.clone())).await?;
                        return Ok(reason);
                    }
                };
                match expect {
                    Some(expect) => pending = Some(Pending { cmd: name, id, until_tick, expect }),
                    None => out.emit(tick, state.observation(Some(name), id, false)).await?,
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use tokio::io::{DuplexStream, Lines};
    use uo_world::{ShardConfig, spawn_shard};

    #[test]
    fn command_grammar_parses_and_rejects_bad_input() {
        let (cmd, id) =
            parse_command_line(r#"{"cmd":"walk","dir":"north","run":false,"id":7}"#).expect("walk");
        assert_eq!(
            cmd,
            BotCommand::Walk {
                dir: BotDirection::North,
                run: false
            }
        );
        assert_eq!(id, Some(Value::from(7)));
        let (cmd, _) = parse_command_line(r#"{"cmd":"walk","dir":"up"}"#).expect("alias");
        assert_eq!(
            cmd,
            BotCommand::Walk {
                dir: BotDirection::Northwest,
                run: false
            }
        );
        let (cmd, _) = parse_command_line(r#"{"cmd":"wait"}"#).expect("wait default");
        assert_eq!(cmd, BotCommand::Wait { ticks: 1 });
        for bad in [
            "not json",
            "[1,2]",
            r#"{"cmd":"teleport"}"#,
            r#"{"cmd":"ping","x":1}"#,
            r#"{"cmd":"walk","dir":"upward"}"#,
            r#"{"cmd":"say","text":"  "}"#,
            r#"{"cmd":"wait","ticks":999999}"#,
            r#"{"dir":"north"}"#,
        ] {
            assert!(parse_command_line(bad).is_err(), "{bad} should be rejected");
        }
    }

    #[test]
    fn direction_mapping_roundtrips_uo_wire_order() {
        for raw in 0u8..=7 {
            let (dir, _) = Direction::from_wire(raw);
            assert_eq!(Direction::from(BotDirection::from(dir)), dir);
        }
    }

    #[test]
    fn object_enter_frames_yield_serial_and_pos() {
        let mut f3 = vec![
            0xF3, 0x00, 0x01, 0x00, 0x40, 0x00, 0x00, 0x05, 0x0E, 0xED, 0x00,
        ];
        f3.extend_from_slice(&[0, 1, 0, 1, 0x05, 0xD7, 0x06, 0x5D, 0xF6, 0, 0, 0, 0, 0, 0]);
        let (serial, pos) = parse_object_enter(&f3).expect("0xF3");
        assert_eq!(serial, Serial::new(0x4000_0005));
        assert_eq!(
            pos,
            Some(Pos {
                x: 1495,
                y: 1629,
                z: -10
            })
        );

        let mut mob = vec![0x78, 0x00, 0x13, 0x00, 0x00, 0x00, 0x09, 0x01, 0x90];
        mob.extend_from_slice(&[0x00, 0x0A, 0x00, 0x0B, 0x05, 0x02, 0, 0, 0, 0]);
        let (serial, pos) = parse_object_enter(&mob).expect("0x78");
        assert_eq!(serial, Serial::new(9));
        assert_eq!(pos, Some(Pos { x: 10, y: 11, z: 5 }));

        assert!(parse_object_enter(&[0x78, 0x00]).is_none());
        let mut state = BotState::default();
        assert_eq!(
            state.observe_raw(&[0xAA, 0, 0, 0, 0]),
            Event::Packet {
                id: "0xAA".to_string(),
                len: 5
            }
        );
    }

    #[test]
    fn move_ack_predicts_turn_then_step() {
        let mut state = BotState {
            facing: Direction::North,
            pos: Point3D::new(100, 100, 0),
            ..BotState::default()
        };
        for (seq, dir) in [(0, Direction::East), (1, Direction::East)] {
            state.pending_moves.push_back(PendingMove {
                seq,
                dir,
                running: false,
            });
        }
        let ack = |sequence| ServerPacket::MoveAck {
            sequence,
            notoriety: uo_types::Notoriety::Innocent,
        };
        assert!(matches!(
            state.observe(ack(0)).as_slice(),
            [Event::Moved {
                turned: true,
                pos: Pos { x: 100, .. },
                ..
            }]
        ));
        assert!(matches!(
            state.observe(ack(1)).as_slice(),
            [Event::Moved {
                turned: false,
                pos: Pos { x: 101, .. },
                ..
            }]
        ));
    }

    async fn send_line(stdin: &mut DuplexStream, line: &str) {
        stdin
            .write_all(format!("{line}\n").as_bytes())
            .await
            .expect("stdin write");
    }

    async fn next_event(lines: &mut Lines<tokio::io::BufReader<DuplexStream>>) -> Value {
        let line = timeout(Duration::from_secs(10), lines.next_line())
            .await
            .expect("event within 10s")
            .expect("readable output")
            .expect("output not closed");
        serde_json::from_str(&line).expect("event is valid JSON")
    }

    /// Reads events until one of type `ty`, returning it and everything seen before it.
    async fn until(
        lines: &mut Lines<tokio::io::BufReader<DuplexStream>>,
        log: &mut Vec<Value>,
        ty: &str,
    ) -> Value {
        loop {
            let ev = next_event(lines).await;
            log.push(ev.clone());
            if ev["type"] == ty {
                return ev;
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn json_bot_plays_login_enter_walk_say_quit_against_self_hosted_shard() {
        let shard = spawn_shard(ShardConfig::for_bind(SocketAddr::from((
            Ipv4Addr::LOCALHOST,
            0,
        ))))
        .await
        .expect("shard boots");
        let (mut stdin, bot_in) = tokio::io::duplex(8192);
        let (bot_out, stdout) = tokio::io::duplex(64 * 1024);
        let addr = shard.local_addr;
        let bot = tokio::spawn(async move { run_json_bot(bot_in, bot_out, addr, "tester").await });
        let mut lines = tokio::io::BufReader::new(stdout).lines();
        let mut log = Vec::new();

        let login = until(&mut lines, &mut log, "login_ok").await;
        assert_eq!(login["account"], "tester");
        let entered = until(&mut lines, &mut log, "entered_world").await;
        let (x0, y0) = (
            entered["pos"]["x"].as_u64().expect("x"),
            entered["pos"]["y"].as_u64().expect("y"),
        );
        let facing = entered["facing"].as_str().expect("facing").to_string();
        let turn_to = if facing == "east" { "south" } else { "east" };

        // Turn in place (new facing), then step one tile in that facing.
        send_line(
            &mut stdin,
            &format!(r#"{{"cmd":"walk","dir":"{turn_to}","id":"t1"}}"#),
        )
        .await;
        let moved = until(&mut lines, &mut log, "moved").await;
        assert_eq!(moved["turned"], true);
        assert_eq!(moved["facing"], turn_to);
        let obs = until(&mut lines, &mut log, "observation").await;
        assert_eq!(obs["id"], "t1");
        assert_eq!(obs["timed_out"], false);

        send_line(
            &mut stdin,
            &format!(r#"{{"cmd":"walk","dir":"{turn_to}"}}"#),
        )
        .await;
        let moved = until(&mut lines, &mut log, "moved").await;
        assert_eq!(moved["turned"], false);
        let (dx, dy) = if turn_to == "east" { (1, 0) } else { (0, 1) };
        assert_eq!(moved["pos"]["x"].as_u64(), Some(x0 + dx));
        assert_eq!(moved["pos"]["y"].as_u64(), Some(y0 + dy));
        let obs = until(&mut lines, &mut log, "observation").await;
        assert_eq!(obs["pos"], moved["pos"]);
        assert_eq!(obs["cmd"], "walk");

        send_line(&mut stdin, r#"{"cmd":"say","text":"Hail, bot!"}"#).await;
        let speech = until(&mut lines, &mut log, "speech").await;
        assert_eq!(speech["text"], "Hail, bot!");
        assert_eq!(speech["own"], true);
        until(&mut lines, &mut log, "observation").await;

        send_line(&mut stdin, r#"{"cmd":"ping"}"#).await;
        until(&mut lines, &mut log, "ping_ack").await;
        until(&mut lines, &mut log, "observation").await;

        send_line(&mut stdin, "{oops").await;
        let err = until(&mut lines, &mut log, "error").await;
        assert!(err["message"].as_str().expect("msg").contains("malformed"));
        until(&mut lines, &mut log, "observation").await;
        send_line(&mut stdin, r#"{"cmd":"dance"}"#).await;
        until(&mut lines, &mut log, "error").await;
        until(&mut lines, &mut log, "observation").await;

        send_line(&mut stdin, r#"{"cmd":"wait","ticks":3}"#).await;
        let before = log.last().and_then(|e| e["tick"].as_u64()).expect("tick");
        let waited = until(&mut lines, &mut log, "observation").await;
        assert_eq!(waited["cmd"], "wait");
        assert!(waited["tick"].as_u64().expect("tick") >= before + 3);

        send_line(&mut stdin, r#"{"cmd":"quit"}"#).await;
        until(&mut lines, &mut log, "observation").await;
        let bye = until(&mut lines, &mut log, "disconnected").await;
        assert_eq!(bye["reason"], "quit");
        let reason = bot.await.expect("bot task").expect("bot stops cleanly");
        assert_eq!(reason, "quit");

        let mut last = (0, 0);
        for ev in &log {
            let seq = ev["seq"].as_u64().expect("seq");
            let tick = ev["tick"].as_u64().expect("tick");
            assert!(seq > last.0, "seq must strictly increase: {ev}");
            assert!(tick >= last.1, "tick must not go backwards: {ev}");
            last = (seq, tick);
        }
        shard.shutdown_and_wait().await;
    }
}
