//! The shard's tests, one file per system, and the helpers they share: logging in, reading
//! packets and building a shard to drive by hand.

mod alchemy;
mod alloys;
mod body_scale;
mod chemistry;
mod combat;
mod crafting;
mod creature_casts;
mod creatures;
mod drag_drop;
mod essences;
mod exchange;
mod expedition;
mod explorers;
mod expulsion;
mod feats;
mod filling;
mod floor1;
mod floor1_fights;
mod floor1_shape;
mod floor2;
mod floor2_fights;
mod floor_anew;
mod footwork;
mod fragment;
mod gossip;
mod grapple;
mod guide;
mod healing;
mod hurry;
mod inn_temple;
mod items;
mod knockout;
mod labyrinth;
mod law;
mod leap_and_taunt;
mod live_map;
mod lodes;
mod metal_tiers;
mod miasma;
mod minds;
mod movement;
mod noise;
mod packs;
mod persistence;
mod pets;
mod physical_verbs;
mod planned;
mod plaza;
mod portals;
mod repairs;
mod rescue;
mod rift;
mod rubble;
mod rule_keys;
mod senses;
mod session;
mod skills_ext;
mod sky;
mod speech;
mod stables;
mod status;
mod taxes;
mod testimony;
mod threat;
mod trade;
mod veins;
mod windows;
mod witness;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;
use uo_data::{ClientData, TileFlags};
use uo_db::{CommandRecord, WorldDb};
use uo_ecsr::{CommandRejection, CreatureStats, DamageRange, EcsrWorld, Fact, GameCommand, Stats};
use uo_net::{NetCommand, NetEvent, SessionId};
use uo_protocol::{
    CharacterCreation, CharacterSlot, ClientPacket, DeleteCharacterRefusal, GroundItem,
    HEALTHBAR_POISON, LiftRejectReason, LoginPopup, LoginRejectReason, ServerPacket, SkillEntry,
    StatusRequest, WorldItemLayout,
};
use uo_types::{
    Capabilities, ClientVersion, Direction, Facet, MobileFlags, MoveSequence, Point3D, SKILL_CAP,
    SKILL_COUNT, Serial, SkillLock, Stat,
};

use crate::DEFAULT_SPAWN_POS;
use crate::accounts::SeedAccount;
use crate::boot::{ShardHandle, build_world, open_db, spawn_shard};
use crate::config::ShardConfig;
use crate::creatures::CreatureSpawn;
use crate::drag_drop::CONTAINER_TOO_HEAVY;
use crate::history::TimelineStart;
use crate::items::{ItemPlacement, ItemType};
use crate::law::GuardedArea;
use crate::loot::{GOLD, Loot, gold_coin};
use crate::npcs::{NpcRole, NpcSpawn, default_outfit};
use crate::session::{SHARD_CAPABILITIES, is_valid_auth_id};
use crate::sky::{Season, SkyConfig};
use crate::state::{PendingAuth, Persistence, ShardState, touches_any};
use crate::status::hidden_hits;
use crate::tick::next_tick_deadline;
use crate::vendors::{Purchase, Ware};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use uo_crypto::huffman::HuffmanDecoder;
use uo_data::FacetImages;
use uo_ecsr::{PlayerCharacter, RuleKey, SnapshotComponent, Temper};
use uo_protocol::{
    ContainedItem, PartyRequest, TradeAction, decode_server_packet, encode_client_packet,
};
use uo_types::packet_table::{PacketLength, PacketLengthTable};
use uo_types::{Layer, Notoriety};

struct GameReader {
    stream: TcpStream,
    huff: HuffmanDecoder,
    plain: Vec<u8>,
    table: PacketLengthTable,
    version: ClientVersion,
}

impl GameReader {
    fn new(stream: TcpStream, version: ClientVersion) -> Self {
        Self {
            stream,
            huff: HuffmanDecoder::new(),
            plain: Vec::new(),
            table: PacketLengthTable::for_version(version),
            version,
        }
    }

    async fn read_packet(&mut self) -> Result<ServerPacket, String> {
        let mut net_buf = [0u8; 4096];
        loop {
            if let Some(frame) = self.try_take_frame() {
                return decode_server_packet(&frame, self.version)
                    .map_err(|e| format!("decode error: {e}"));
            }
            let n = self
                .stream
                .read(&mut net_buf)
                .await
                .map_err(|e| format!("read error: {e}"))?;
            if n == 0 {
                return Err("unexpected EOF while reading compressed game stream".to_string());
            }
            self.huff
                .decompress(&net_buf[..n], &mut self.plain, 65536)
                .map_err(|e| format!("huffman error: {e}"))?;
        }
    }

    fn try_take_frame(&mut self) -> Option<Vec<u8>> {
        if self.plain.is_empty() {
            return None;
        }
        let id = self.plain[0];
        let needed = match self.table.get(id) {
            PacketLength::Fixed(n) => n,
            PacketLength::Dynamic => {
                if self.plain.len() < 3 {
                    return None;
                }
                usize::from(u16::from_be_bytes([self.plain[1], self.plain[2]]))
            }
        };
        if self.plain.len() < needed {
            return None;
        }
        Some(self.plain.drain(..needed).collect())
    }
}

async fn read_raw_packet(
    stream: &mut TcpStream,
    version: ClientVersion,
) -> Result<(Vec<u8>, ServerPacket), String> {
    let table = PacketLengthTable::for_version(version);
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        if !buf.is_empty() {
            let needed = match table.get(buf[0]) {
                PacketLength::Fixed(n) => Some(n),
                PacketLength::Dynamic if buf.len() >= 3 => {
                    Some(usize::from(u16::from_be_bytes([buf[1], buf[2]])))
                }
                PacketLength::Dynamic => None,
            };
            if let Some(n) = needed
                && buf.len() >= n
            {
                let frame: Vec<u8> = buf.drain(..n).collect();
                let pkt = decode_server_packet(&frame, version)
                    .map_err(|e| format!("decode raw error: {e}"))?;
                return Ok((frame, pkt));
            }
        }
        let n = stream
            .read(&mut tmp)
            .await
            .map_err(|e| format!("raw read error: {e}"))?;
        if n == 0 {
            return Err("unexpected EOF on raw login stream".to_string());
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

async fn login_player(
    addr: SocketAddr,
    username: &str,
    ver: ClientVersion,
) -> Result<(GameReader, Serial), String> {
    login_as(addr, username, "pw", ver)
        .await
        .map(|(reader, serial, _)| (reader, serial))
}

/// Sends `0xEF` + `0x80` on a new login socket and returns the socket and the reply.
async fn account_login(
    addr: SocketAddr,
    username: &str,
    password: &str,
    ver: ClientVersion,
) -> Result<(TcpStream, ServerPacket), String> {
    let mut login_stream = TcpStream::connect(addr)
        .await
        .map_err(|e| format!("login connect failed: {e}"))?;
    let ef = encode_client_packet(&ClientPacket::SeedExtended {
        seed: 0x7F00_0001,
        version: ver,
    })
    .map_err(|e| e.to_string())?;
    let acc = encode_client_packet(&ClientPacket::AccountLogin {
        username: username.to_string(),
        password: password.to_string(),
        next_login_key: 0,
    })
    .map_err(|e| e.to_string())?;
    login_stream
        .write_all(&ef)
        .await
        .map_err(|e| e.to_string())?;
    login_stream
        .write_all(&acc)
        .await
        .map_err(|e| e.to_string())?;
    let (_, reply) = read_raw_packet(&mut login_stream, ver).await?;
    Ok((login_stream, reply))
}

/// Logs in all the way into the world; returns the player and where it entered. An account
/// with no character first makes one named after the login, with the default look.
async fn login_as(
    addr: SocketAddr,
    username: &str,
    password: &str,
    ver: ClientVersion,
) -> Result<(GameReader, Serial, Point3D), String> {
    let (reader, entered) = login_entry(addr, username, password, ver).await?;
    Ok((reader, entered.serial, entered.pos))
}

/// As [`login_as`], returning everything entry showed.
async fn login_entry(
    addr: SocketAddr,
    username: &str,
    password: &str,
    ver: ClientVersion,
) -> Result<(GameReader, Entry), String> {
    let (mut reader, characters) = game_login(addr, username, password, ver).await?;
    let packet = if characters.first().is_none_or(|slot| slot.name.is_empty()) {
        ClientPacket::CreateCharacter(creation(username))
    } else {
        ClientPacket::LoginCharacter {
            name: username.to_string(),
            client_flags: 0,
            slot: 0,
            client_ip: 0x7F00_0001,
        }
    };
    send(&mut reader, &packet).await?;
    let entered = read_entry(&mut reader).await?;
    Ok((reader, entered))
}

/// The classic skill id the creation screen and the skill window send for catalog skill
/// `skill` (RFC-0046).
fn classic(skill: u16) -> u8 {
    uo_types::skill_ids::to_legacy(skill).unwrap_or(u8::MAX)
}

/// A creation request for a man with short hair, as the screen sends it.
fn creation(name: &str) -> CharacterCreation {
    CharacterCreation {
        name: name.to_string(),
        gender_race: 0,
        strength: 45,
        dexterity: 35,
        intelligence: 10,
        skills: vec![(0, 50), (1, 50), (2, 0), (3, 0)],
        skin_hue: 1020,
        hair_graphic: 0x203B,
        hair_hue: 1120,
        shirt_hue: 0x0030,
        pants_hue: 0x0040,
        ..CharacterCreation::default()
    }
}

async fn send(reader: &mut GameReader, packet: &ClientPacket) -> Result<(), String> {
    let bytes = encode_client_packet(packet).map_err(|e| e.to_string())?;
    reader
        .stream
        .write_all(&bytes)
        .await
        .map_err(|e| e.to_string())
}

/// What a client learns when its character comes into the world.
struct Entry {
    serial: Serial,
    pos: Point3D,
    body: u16,
    hue: u16,
    worn: Vec<Worn>,
    /// Mobiles shown with `0x78` during entry: serial and their items as `worn` lists them.
    others: Vec<(Serial, Vec<Worn>)>,
    /// Items on the ground shown with `0x1A`/`0xF3` during entry, and their layout.
    ground: Vec<(GroundItem, WorldItemLayout)>,
    /// The serial of the backpack the character wears, if it wears one.
    backpack: Option<Serial>,
    /// The season `0xBC` and the global light `0x4F` the client was sent.
    season: u8,
    light: Option<u8>,
    /// The weather `0x65` the client was sent, if any.
    weather: Option<(u8, u8, u8)>,
}

/// A worn item as a test compares it: layer, graphic, hue.
type Worn = (Layer, u16, u16);

/// The `(layer, graphic, hue)` of each item in a `0x78`, if `packet` is one for `mobile`.
fn incoming_items(packet: &ServerPacket, mobile: Serial) -> Option<Vec<Worn>> {
    match packet {
        ServerPacket::MobileIncoming { serial, items, .. } if *serial == mobile => Some(
            items
                .iter()
                .map(|item| (item.layer, item.graphic, item.hue))
                .collect(),
        ),
        _ => None,
    }
}

/// Reads `0x1B`, `0xBF`, `0x20`, the worn items, the `0x78` of mobiles in view and `0x55`,
/// then the welcome text.
async fn read_entry(reader: &mut GameReader) -> Result<Entry, String> {
    let (serial, pos) = match reader.read_packet().await? {
        ServerPacket::LoginConfirm { serial, pos, .. } => (serial, pos),
        other => return Err(format!("expected 0x1B, got {other:?}")),
    };
    let _ = reader.read_packet().await?; // 0xBF MapChange
    let season = match reader.read_packet().await? {
        ServerPacket::Season { season, .. } => season,
        other => return Err(format!("expected 0xBC, got {other:?}")),
    };
    let (body, hue) = match reader.read_packet().await? {
        ServerPacket::DrawGamePlayer { body, hue, .. } => (body, hue),
        other => return Err(format!("expected 0x20, got {other:?}")),
    };
    let mut worn = Vec::new();
    let mut others = Vec::new();
    let mut ground = Vec::new();
    let mut backpack = None;
    let mut light = None;
    let mut weather = None;
    loop {
        let packet = reader.read_packet().await?;
        if let ServerPacket::MobileIncoming { serial: other, .. } = packet
            && let Some(items) = incoming_items(&packet, other)
            && other != serial
        {
            others.push((other, items));
            continue;
        }
        match packet {
            ServerPacket::WornItem {
                serial: item,
                layer,
                graphic,
                hue,
                mobile,
            } if mobile == serial && others.is_empty() => {
                if layer == Layer::Backpack {
                    backpack = Some(item);
                }
                worn.push((layer, graphic, hue));
            }
            ServerPacket::WorldItem { item, layout } => ground.push((item, layout)),
            ServerPacket::GlobalLight { level } if others.is_empty() => light = Some(level),
            ServerPacket::PersonalLight { serial: own, .. } if own == serial => {}
            ServerPacket::SetWeather {
                kind,
                density,
                temperature,
            } if others.is_empty() => weather = Some((kind, density, temperature)),
            ServerPacket::LoginComplete => break,
            other => return Err(format!("expected 0x2E, 0x78, 0x1A or 0x55, got {other:?}")),
        }
    }
    let _ = reader.read_packet().await?; // 0xAE Welcome
    Ok(Entry {
        serial,
        pos,
        body,
        hue,
        worn,
        others,
        ground,
        backpack,
        season,
        light,
        weather,
    })
}

/// Logs in up to the character list; returns the game connection and the list.
async fn game_login(
    addr: SocketAddr,
    username: &str,
    password: &str,
    ver: ClientVersion,
) -> Result<(GameReader, Vec<CharacterSlot>), String> {
    game_login_announcing(addr, username, password, ver, None).await
}

/// As [`game_login`]; with `announce`, the capability packet goes out in the same write as
/// the `0x91`, the way the shard client sends it, so it can arrive before the login is
/// accepted.
async fn game_login_announcing(
    addr: SocketAddr,
    username: &str,
    password: &str,
    ver: ClientVersion,
    announce: Option<Capabilities>,
) -> Result<(GameReader, Vec<CharacterSlot>), String> {
    let (mut login_stream, reply) = account_login(addr, username, password, ver).await?;
    if !matches!(reply, ServerPacket::ServerList { .. }) {
        return Err(format!("expected 0xA8, got {reply:?}"));
    }

    let sel = encode_client_packet(&ClientPacket::SelectServer { shard_index: 0 })
        .map_err(|e| e.to_string())?;
    login_stream
        .write_all(&sel)
        .await
        .map_err(|e| e.to_string())?;
    let (_, relay) = read_raw_packet(&mut login_stream, ver).await?;
    let (port, auth_id) = match relay {
        ServerPacket::PlayServerRelay { port, auth_id, .. } => (port, auth_id),
        other => return Err(format!("expected 0x8C, got {other:?}")),
    };
    drop(login_stream);

    let mut game_stream = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        .await
        .map_err(|e| format!("game connect failed: {e}"))?;
    let mut init = auth_id.to_be_bytes().to_vec();
    init.extend(
        encode_client_packet(&ClientPacket::GameServerLogin {
            auth_id,
            username: username.to_string(),
            password: password.to_string(),
        })
        .map_err(|e| e.to_string())?,
    );
    if let Some(announced) = announce {
        init.extend(
            encode_client_packet(&ClientPacket::Capabilities { announced })
                .map_err(|e| e.to_string())?,
        );
    }
    game_stream
        .write_all(&init)
        .await
        .map_err(|e| e.to_string())?;

    let mut reader = GameReader::new(game_stream, ver);
    let b9 = reader.read_packet().await?;
    assert!(matches!(
        b9,
        ServerPacket::SupportedFeatures { extended, .. }
        if extended == ver.extended_supported_features()
    ));
    let characters = match reader.read_packet().await? {
        ServerPacket::CharacterList {
            characters,
            new_format,
            ..
        } if new_format == ver.new_character_list() => characters,
        other => return Err(format!("expected 0xA9, got {other:?}")),
    };
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::ClientVersionRequest
    );
    Ok((reader, characters))
}

/// [`login_as`], retried while the shard still has the account's last session in the
/// world (it learns of a disconnect only on its next tick).
async fn login_again(
    addr: SocketAddr,
    username: &str,
    password: &str,
    ver: ClientVersion,
) -> Result<(GameReader, Serial, Point3D), String> {
    let mut last = String::new();
    for _ in 0..40 {
        match login_as(addr, username, password, ver).await {
            Ok(done) => return Ok(done),
            Err(err) => last = err,
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err(last)
}

fn temp_db(name: &str) -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
    let dir = std::env::temp_dir().join(format!("uo-world-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("world.db");
    Ok((dir, path))
}

/// Asks for the player's skills with `0x34` and reads the `0x3A` full list.
async fn request_skills(
    reader: &mut GameReader,
    serial: Serial,
) -> Result<Vec<SkillEntry>, String> {
    send(
        reader,
        &ClientPacket::StatusRequest {
            request: StatusRequest::Skills,
            serial,
        },
    )
    .await?;
    match reader.read_packet().await? {
        ServerPacket::SkillList { skills } => Ok(skills),
        other => Err(format!("expected a 0x3A skill list, got {other:?}")),
    }
}

/// [`game_login`], retried while the shard still has the account's last session.
async fn login_retry(
    addr: SocketAddr,
    username: &str,
    password: &str,
    ver: ClientVersion,
) -> Result<(GameReader, Vec<CharacterSlot>), String> {
    let mut last = String::new();
    for _ in 0..40 {
        match game_login(addr, username, password, ver).await {
            Ok(done) => return Ok(done),
            Err(err) => last = err,
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err(last)
}

/// The `0x80` and `0xA0` half of a login: returns the relay's port and `auth_id`.
async fn relay_for(
    addr: SocketAddr,
    username: &str,
    password: &str,
    ver: ClientVersion,
) -> Result<(u16, u32), String> {
    let (mut login_stream, reply) = account_login(addr, username, password, ver).await?;
    if !matches!(reply, ServerPacket::ServerList { .. }) {
        return Err(format!("expected 0xA8, got {reply:?}"));
    }
    let sel = encode_client_packet(&ClientPacket::SelectServer { shard_index: 0 })
        .map_err(|e| e.to_string())?;
    login_stream
        .write_all(&sel)
        .await
        .map_err(|e| e.to_string())?;
    match read_raw_packet(&mut login_stream, ver).await?.1 {
        ServerPacket::PlayServerRelay { port, auth_id, .. } => Ok((port, auth_id)),
        other => Err(format!("expected 0x8C, got {other:?}")),
    }
}

/// Sends a `0x91` game login on a new connection and returns the first packet back.
async fn game_login_reply(
    port: u16,
    auth_id: u32,
    username: &str,
    password: &str,
    ver: ClientVersion,
) -> Result<ServerPacket, String> {
    let stream = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        .await
        .map_err(|e| format!("game connect failed: {e}"))?;
    let mut init = auth_id.to_be_bytes().to_vec();
    init.extend(
        encode_client_packet(&ClientPacket::GameServerLogin {
            auth_id,
            username: username.to_string(),
            password: password.to_string(),
        })
        .map_err(|e| e.to_string())?,
    );
    let mut reader = GameReader::new(stream, ver);
    reader
        .stream
        .write_all(&init)
        .await
        .map_err(|e| e.to_string())?;
    reader.read_packet().await
}

/// Counts the character creations in the op-log of the database at `path`.
fn seed_creations(path: &std::path::Path) -> Result<usize, String> {
    let db = WorldDb::open_read_only(path).map_err(|e| e.to_string())?;
    let commands = db.commands_after(0).map_err(|e| e.to_string())?;
    Ok(commands
        .iter()
        .filter(|logged| {
            matches!(logged.record.command, GameCommand::CreateCharacter { .. })
                && logged.record.result.is_ok()
        })
        .count())
}

/// Reads `reader`'s next packet if one arrives within a short wait.
async fn maybe_packet(reader: &mut GameReader) -> Result<Option<ServerPacket>, String> {
    match tokio::time::timeout(Duration::from_millis(150), reader.read_packet()).await {
        Ok(packet) => packet.map(Some),
        Err(_) => Ok(None),
    }
}

/// A synthetic 64x64 Felucca facet: flat grass at Z 0, land tile 1 impassable at (11, 10).
fn tiny_terrain() -> Result<Arc<ClientData>, String> {
    tiny_terrain_with(&[])
}

/// [`tiny_terrain`] with static tiles `(id, flags, quality)` set in its tile data.
fn tiny_terrain_with(statics: &[(usize, u64, u8)]) -> Result<Arc<ClientData>, String> {
    tiny_terrain_of(statics, |_, _| 0)
}

/// [`tiny_terrain`] with a ridge along x = 12, from north to south, which nobody sees over.
fn ridge_terrain() -> Result<Arc<ClientData>, String> {
    tiny_terrain_of(&[], |x, _| if x == 12 { 60 } else { 0 })
}

/// [`tiny_terrain_with`], and the ground as high as `height` says at each `(x, y)`.
fn tiny_terrain_of(
    statics: &[(usize, u64, u8)],
    height: impl Fn(usize, usize) -> u8,
) -> Result<Arc<ClientData>, String> {
    tiny_land(statics, height, |x, y| (x, y) == (11, 10))
}

/// Flat grass, but nobody can stand on the tiles that `blocked` names. They hide nobody.
fn walled_terrain(blocked: impl Fn(usize, usize) -> bool) -> Result<Arc<ClientData>, String> {
    tiny_land(&[], |_, _| 0, blocked)
}

fn tiny_land(
    statics: &[(usize, u64, u8)],
    height: impl Fn(usize, usize) -> u8,
    blocked: impl Fn(usize, usize) -> bool,
) -> Result<Arc<ClientData>, String> {
    const W: usize = 64;
    const H: usize = 64;
    // tiledata.mul, 7.0.9.0+ layout: 512 land groups of 32 x 30 bytes, then as many item groups
    // of 32 x 41 bytes as `statics` needs, each group after 4 bytes.
    let mut tiledata = Vec::new();
    for group in 0..512 {
        tiledata.extend_from_slice(&[0; 4]);
        for tile in 0..32 {
            let flags: u64 = if group == 0 && tile == 1 { 0x40 } else { 0 };
            tiledata.extend_from_slice(&flags.to_le_bytes());
            tiledata.extend_from_slice(&[0; 22]);
        }
    }
    const ITEM_GROUP: usize = 4 + 32 * 41;
    let items = tiledata.len();
    let groups = statics.iter().map(|&(id, ..)| id / 32 + 1).max();
    tiledata.resize(items + groups.unwrap_or(1) * ITEM_GROUP, 0);
    for &(id, flags, quality) in statics {
        let at = items + id / 32 * ITEM_GROUP + 4 + id % 32 * 41;
        tiledata[at..at + 8].copy_from_slice(&flags.to_le_bytes());
        tiledata[at + 9] = quality;
    }
    // map0.mul: column-major 196-byte blocks.
    let mut map = Vec::new();
    for bx in 0..W / 8 {
        for by in 0..H / 8 {
            map.extend_from_slice(&[0; 4]);
            for cy in 0..8 {
                for cx in 0..8 {
                    let (x, y) = (bx * 8 + cx, by * 8 + cy);
                    let id: u16 = if blocked(x, y) { 1 } else { 3 };
                    map.extend_from_slice(&id.to_le_bytes());
                    map.push(height(x, y));
                }
            }
        }
    }
    let mut staidx = Vec::new();
    for _ in 0..(W / 8) * (H / 8) {
        staidx.extend_from_slice(&u32::MAX.to_le_bytes());
        staidx.extend_from_slice(&[0; 8]);
    }
    let images = FacetImages {
        facet: Facet::Felucca,
        width: W as u16,
        height: H as u16,
        map,
        staidx,
        statics: Vec::new(),
    };
    ClientData::from_memory(&tiledata, vec![images])
        .map(Arc::new)
        .map_err(|e| e.to_string())
}

async fn send_move(
    reader: &mut GameReader,
    direction: Direction,
    sequence: u8,
) -> Result<ServerPacket, String> {
    let pkt = encode_client_packet(&ClientPacket::MoveRequest {
        direction,
        running: false,
        sequence,
        fastwalk_key: 0,
    })
    .map_err(|e| e.to_string())?;
    reader
        .stream
        .write_all(&pkt)
        .await
        .map_err(|e| e.to_string())?;
    reader.read_packet().await
}

/// Reads `reader` until a system message with `text` arrives.
async fn system_text(reader: &mut GameReader, text: &str) -> Result<(), String> {
    let found = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let ServerPacket::UnicodeMessage {
                serial, text: got, ..
            } = reader.read_packet().await?
                && serial == Serial::MINUS_ONE
                && got == text
            {
                return Ok::<(), String>(());
            }
        }
    })
    .await;
    found.map_err(|_| format!("no \"{text}\""))?
}

/// A shard with a deed at each of `spots` (offsets from spawn), Alice logged in first and Bob
/// second. Returns the deeds' serials in `spots` order, and Bob's serial with what Bob wears,
/// as Alice saw it on arrival.
async fn reach_shard(
    spots: &[(u16, u16)],
    db_path: Option<std::path::PathBuf>,
) -> Result<(ShardHandle, GameReader, GameReader, Vec<Serial>, BobWears), String> {
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = db_path;
    let (facet, spawn) = cfg.spawn;
    cfg.item_types = vec![ItemType {
        item_type: "TestDeed".to_string(),
        name: "deed".to_string(),
        graphic: 0x14EF,
        hue: 0,
        weight: 1,
    }];
    let positions: Vec<Point3D> = spots
        .iter()
        .map(|(dx, dy)| Point3D::new(spawn.x + dx, spawn.y + dy, spawn.z))
        .collect();
    cfg.items = positions
        .iter()
        .map(|at| ItemPlacement {
            item_type: "TestDeed".to_string(),
            facet,
            at: *at,
            amount: 1,
            hue: None,
        })
        .collect();
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut alice_reader, alice) = login_entry(
        shard.local_addr,
        "Alice",
        "pw",
        ClientVersion::DEFAULT_CLASSIC_UO,
    )
    .await?;
    let (mut bob_reader, bob) = login_entry(
        shard.local_addr,
        "Bob",
        "pw",
        ClientVersion::DEFAULT_CLASSIC_UO,
    )
    .await?;
    let mut bob_worn = (bob.serial, Vec::new());
    while let Some(packet) = maybe_packet(&mut alice_reader).await? {
        if let ServerPacket::MobileIncoming { serial, items, .. } = packet
            && serial == bob.serial
        {
            bob_worn.1 = items.iter().map(|item| (item.serial, item.layer)).collect();
        }
    }
    while maybe_packet(&mut bob_reader).await?.is_some() {}
    let deeds = positions
        .iter()
        .map(|at| {
            alice
                .ground
                .iter()
                .find(|(g, _)| g.pos == *at)
                .map(|(g, _)| g.serial)
                .ok_or_else(|| format!("deed at {at:?} on the ground at entry"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((shard, alice_reader, bob_reader, deeds, bob_worn))
}

/// Bob's serial, and what Bob wears with its layer.
type BobWears = (Serial, Vec<(Serial, Layer)>);

fn worn_on(wears: &BobWears, layer: Layer) -> Result<Serial, String> {
    wears
        .1
        .iter()
        .find(|(_, on)| *on == layer)
        .map(|(serial, _)| *serial)
        .ok_or_else(|| format!("Bob wears something on {layer:?}: {wears:?}"))
}

/// `0x13` as ClassicUO sends it when the held item is dropped on a paperdoll.
async fn send_equip(
    reader: &mut GameReader,
    item: Serial,
    layer: Layer,
    wearer: Serial,
) -> Result<(), String> {
    let mut equip = vec![0x13u8];
    equip.extend_from_slice(&item.raw().to_be_bytes());
    equip.push(layer.to_wire());
    equip.extend_from_slice(&wearer.raw().to_be_bytes());
    reader
        .stream
        .write_all(&equip)
        .await
        .map_err(|e| e.to_string())
}

/// `0x07` as ClassicUO sends it.
async fn send_lift(reader: &mut GameReader, item: Serial) -> Result<(), String> {
    let mut lift = vec![0x07u8];
    lift.extend_from_slice(&item.raw().to_be_bytes());
    lift.extend_from_slice(&1u16.to_be_bytes());
    reader
        .stream
        .write_all(&lift)
        .await
        .map_err(|e| e.to_string())
}

/// `0x08` to the ground, with the grid byte of clients `>= 6.0.1.7`.
async fn send_ground_drop(
    reader: &mut GameReader,
    item: Serial,
    at: Point3D,
) -> Result<(), String> {
    let mut drop_pkt = vec![0x08u8];
    drop_pkt.extend_from_slice(&item.raw().to_be_bytes());
    drop_pkt.extend_from_slice(&at.x.to_be_bytes());
    drop_pkt.extend_from_slice(&at.y.to_be_bytes());
    drop_pkt.push(at.z as u8);
    drop_pkt.push(0);
    drop_pkt.extend_from_slice(&Serial::MINUS_ONE.raw().to_be_bytes());
    reader
        .stream
        .write_all(&drop_pkt)
        .await
        .map_err(|e| e.to_string())
}

/// Every packet that arrives before the line goes quiet.
async fn drain(reader: &mut GameReader) -> Result<Vec<ServerPacket>, String> {
    let mut packets = Vec::new();
    while let Some(packet) = maybe_packet(reader).await? {
        packets.push(packet);
    }
    Ok(packets)
}

/// Reads `reader` until a packet that `awaited` matches arrives (5 s at most), then drains
/// what follows, so a slow tick on a busy machine is not taken for silence.
async fn drain_through(
    reader: &mut GameReader,
    awaited: impl Fn(&ServerPacket) -> bool,
) -> Result<Vec<ServerPacket>, String> {
    let mut packets = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let packet = reader.read_packet().await?;
            let found = awaited(&packet);
            packets.push(packet);
            if found {
                return Ok::<(), String>(());
            }
        }
    })
    .await
    .map_err(|_| format!("the awaited packet never came: {packets:?}"))??;
    packets.extend(drain(reader).await?);
    Ok(packets)
}

fn lift_rejects(packets: &[ServerPacket]) -> Vec<LiftRejectReason> {
    packets
        .iter()
        .filter_map(|packet| match packet {
            ServerPacket::LiftReject { reason } => Some(*reason),
            _ => None,
        })
        .collect()
}

/// Lifts `item` with a `0x07` and drops it with an `0x08` on `target` at `(x, y)`.
async fn lift_and_drop(
    reader: &mut GameReader,
    ver: ClientVersion,
    item: Serial,
    target: Serial,
    spot: (u16, u16),
) -> Result<(), String> {
    lift_part_and_drop(reader, ver, item, 1, target, spot).await
}

/// `0x07` for `amount` units of `item`, then `0x08` onto `target` at `(x, y)`.
async fn lift_part_and_drop(
    reader: &mut GameReader,
    ver: ClientVersion,
    item: Serial,
    amount: u16,
    target: Serial,
    (x, y): (u16, u16),
) -> Result<(), String> {
    let mut bytes = vec![0x07u8];
    bytes.extend_from_slice(&item.raw().to_be_bytes());
    bytes.extend_from_slice(&amount.to_be_bytes());
    bytes.push(0x08);
    bytes.extend_from_slice(&item.raw().to_be_bytes());
    bytes.extend_from_slice(&x.to_be_bytes());
    bytes.extend_from_slice(&y.to_be_bytes());
    bytes.push(0);
    if ver.container_grid_lines() {
        bytes.push(0);
    }
    bytes.extend_from_slice(&target.raw().to_be_bytes());
    reader
        .stream
        .write_all(&bytes)
        .await
        .map_err(|e| e.to_string())
}

/// The `0x25` a drop into a container sends, skipping the `0x1D` a lift off the ground
/// sends and the `0x11` a change in carried weight sends, and reading up to the `0x29` that
/// acknowledges the drop.
async fn next_container_item(reader: &mut GameReader) -> Result<ContainedItem, String> {
    let mut shown = None;
    loop {
        match reader.read_packet().await? {
            ServerPacket::ContainerItem { item, .. } => shown = Some(item),
            ServerPacket::RemoveEntity { .. } | ServerPacket::MobileStatus { .. } => {}
            ServerPacket::DropAck => return shown.ok_or("0x29 before any 0x25".to_string()),
            other => return Err(format!("expected 0x25 and 0x29, got {other:?}")),
        }
    }
}

/// Says `text` as the player.
async fn say(reader: &mut GameReader, text: &str) -> Result<(), String> {
    send(
        reader,
        &ClientPacket::UnicodeSpeechRequest {
            speech_type: 0,
            hue: 0x03B2,
            font: 3,
            lang: "ENU".to_string(),
            keywords: Vec::new(),
            text: text.to_string(),
        },
    )
    .await
}

/// A banker stands at its post dressed, cannot be attacked, opens the bank box of a player
/// who says "bank" near it and tells the gold in it on "balance"; the box closes, and its
/// gold is out of reach, once the player walks away (RFC-0025 §3, RFC-0026).
/// The box of the window a `0x6F` opened for its reader, and the partner's box.
fn trade_boxes(packets: &[ServerPacket]) -> Option<(Serial, Serial)> {
    packets.iter().find_map(|p| match p {
        ServerPacket::TradeOpen { mine, theirs, .. } => Some((*mine, *theirs)),
        _ => None,
    })
}

/// Whether `packets` hold the system line `text`.
fn said(packets: &[ServerPacket], text: &str) -> bool {
    packets.iter().any(
        |p| matches!(p, ServerPacket::UnicodeMessage { name, text: t, .. } if name == "System" && t == text),
    )
}

/// The `0x3B` order a buy gump sends: `(display serial, units)` pairs.
async fn order(
    reader: &mut GameReader,
    vendor: Serial,
    wares: &[(Serial, u16)],
) -> Result<(), String> {
    let len = u16::try_from(8 + 7 * wares.len()).map_err(|e| e.to_string())?;
    let mut bytes = vec![0x3Bu8];
    bytes.extend_from_slice(&len.to_be_bytes());
    bytes.extend_from_slice(&vendor.raw().to_be_bytes());
    bytes.push(0x02);
    for (serial, amount) in wares {
        bytes.push(0x1A);
        bytes.extend_from_slice(&serial.raw().to_be_bytes());
        bytes.extend_from_slice(&amount.to_be_bytes());
    }
    reader
        .stream
        .write_all(&bytes)
        .await
        .map_err(|e| e.to_string())
}

/// The `0x9F` sale a sell gump sends: `(item serial, units)` pairs.
async fn sell(
    reader: &mut GameReader,
    vendor: Serial,
    items: &[(Serial, u16)],
) -> Result<(), String> {
    let count = u16::try_from(items.len()).map_err(|e| e.to_string())?;
    let len = u16::try_from(9 + 6 * items.len()).map_err(|e| e.to_string())?;
    let mut bytes = vec![0x9Fu8];
    bytes.extend_from_slice(&len.to_be_bytes());
    bytes.extend_from_slice(&vendor.raw().to_be_bytes());
    bytes.extend_from_slice(&count.to_be_bytes());
    for (serial, amount) in items {
        bytes.extend_from_slice(&serial.raw().to_be_bytes());
        bytes.extend_from_slice(&amount.to_be_bytes());
    }
    reader
        .stream
        .write_all(&bytes)
        .await
        .map_err(|e| e.to_string())
}

/// Tile data where only walls, rubble and whatever grows stand in the way and everything past
/// them stacks, as ore does. `worn` lists the graphics that are worn instead, each with its layer,
/// and `piles` those that stack among the walls.
fn bare_land(worn: &[(u16, Layer)], piles: &[u16]) -> Result<ClientData, String> {
    const IMPASSABLE: u64 = 0x40;
    const STACKABLE: u64 = 0x800;
    const WEARABLE: u64 = 0x40_0000;
    let mut tiledata = Vec::new();
    for id in 0..0x4000_u16 {
        if id % 32 == 0 {
            tiledata.extend_from_slice(&[0; 4]);
        }
        tiledata.extend_from_slice(&[0; 30]);
    }
    for id in 0..0x2000_u16 {
        if id % 32 == 0 {
            tiledata.extend_from_slice(&[0; 4]);
        }
        let layer = worn.iter().find(|&&(graphic, _)| graphic == id);
        let solid = id < 0x1400 && layer.is_none() && !piles.contains(&id);
        let flags = match layer {
            Some(_) => WEARABLE,
            None if solid => IMPASSABLE,
            None => STACKABLE,
        };
        let mut entry = [0; 41];
        entry[..8].copy_from_slice(&flags.to_le_bytes());
        entry[9] = layer.map_or(0, |(_, layer)| layer.to_wire()); // its quality
        entry[20] = if solid { 20 } else { 0 }; // its height
        tiledata.extend_from_slice(&entry);
    }
    ClientData::from_memory(&tiledata, Vec::new()).map_err(|e| e.to_string())
}

/// The rule key a test gives something it calls `name`: `ghoul` for "a ghoul".
fn key_of(name: &str) -> RuleKey {
    RuleKey::new(&crate::rule_keys::suggested(name)).unwrap_or_else(|| RuleKey::of("nobody"))
}

/// A guarded town, with the birth tile of flat ground in it.
fn town() -> GuardedArea {
    GuardedArea {
        name: "The town".to_string(),
        key: RuleKey::of("town"),
        facet: Facet::Felucca,
        x1: 1385,
        y1: 1498,
        x2: 1740,
        y2: 1907,
    }
}

/// What the first floor of each of [`floor_lands`] was dug from.
const FLOOR_SEEDS: [u64; 3] = [42, 7, 42];

/// The Labyrinth's floors as two seeds make them (`floor1::map`, `wilds::map`), on [`bare_land`];
/// and, with a real install (`UO_DATA_DIR`), as a shard on Rafdonia opens them.
fn floor_lands() -> Result<Vec<Arc<ClientData>>, String> {
    let text = |err: &dyn std::fmt::Display| err.to_string();
    let bare = bare_land(&[], &[])?;
    let mut lands = Vec::new();
    for seed in FLOOR_SEEDS.into_iter().take(2) {
        let mut land = bare.clone();
        for (facet, floor) in [
            (Facet::Trammel, crate::floor1::map(seed)),
            (Facet::Ilshenar, crate::wilds::map(seed)),
        ] {
            let floor = Arc::new(floor.map_err(|e| text(&e))?);
            land = land.with_land(facet, floor).map_err(|e| text(&e))?;
        }
        lands.push(Arc::new(land));
    }
    if let Some(dir) = std::env::var_os("UO_DATA_DIR") {
        let opened = crate::open_rafdonia(std::path::Path::new(&dir), FLOOR_SEEDS[2]);
        lands.push(opened.map_err(|e| text(&e))?.0);
    }
    Ok(lands)
}

impl ShardState {
    /// Moves a player at once to `to` on `facet` and shows it there, as a portal does.
    /// `in_view_before` and `items_before` are what it saw before. Whether it moved.
    pub(crate) async fn move_player(
        &mut self,
        session: SessionId,
        serial: Serial,
        facet: Facet,
        to: Point3D,
        in_view_before: &BTreeSet<Serial>,
        items_before: &BTreeSet<Serial>,
    ) -> bool {
        let from = self
            .world
            .mobile_snapshot(serial)
            .map(|s| (s.facet, s.pos))
            .ok();
        let go = GameCommand::Teleport {
            mobile: serial,
            facet,
            to,
        };
        if self.apply_command(go).is_err() {
            return false;
        }
        self.show_arrival(session, serial, from, in_view_before, items_before)
            .await
    }
}
