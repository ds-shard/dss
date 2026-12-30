//! The land clients walk on, sent while they play (RFC-0009 §8). A client moves its player and
//! draws the world by map files of its own, so land the shard grows or changes is wrong there
//! until it is told. With [`crate::ShardConfig::live_map`] it asks each client for the hashes of
//! the blocks around its player and sends the ones that differ from its own, nearest first and
//! at most [`BLOCKS_PER_TICK`] a tick. What the client needs, and in which order, is with the
//! packets (`uo_protocol::LiveMap`). Never saved or logged.

use std::collections::{BTreeMap, BTreeSet};

use tracing::{debug, warn};
use uo_data::{BlockPos, ClientData, DataError, LandCell, LiveBlock};
use uo_net::SessionId;
use uo_protocol::{LIVE_SHARD_NAME_MAX, LiveMap, LiveMapSize, MapBase, MapHashes, ServerPacket};
use uo_types::{Capabilities, Facet, Point3D};

use crate::state::ShardState;

/// Blocks around its player's that a client is brought up to date with: 48 tiles or more each
/// way, past what a client is shown of the world (provisory 2x vision range).
const REACH: u16 = 6;
/// Blocks across the square one question is about.
const SQUARE: u16 = 5;
/// Tiles across a block.
const SIDE: u16 = 8;
/// Blocks one client is sent in a tick, two packets each. Most blocks of a wood or a cavern are
/// some 400 bytes, so this is as much as a crowded view of items is given (`filling.rs`), and all a
/// player can walk to in the next second follows within one.
pub(crate) const BLOCKS_PER_TICK: usize = 8;
/// What the name of the folder a client keeps its copy in ends with.
const FOLDER: &str = "-maps";

/// The clients being kept up to date, and the shard's own hashes.
#[derive(Debug, Default)]
pub(crate) struct LiveLand {
    clients: BTreeMap<SessionId, Client>,
    /// The hash of each block a client was asked about; `None` when it cannot be sent.
    hashes: BTreeMap<(Facet, BlockPos), Option<u16>>,
}

impl LiveLand {
    /// The shard has new land on `facet`: whoever is there is asked all over again.
    pub(crate) fn forget_map(&mut self, facet: Facet) {
        self.hashes.retain(|&(map, _), _| map != facet);
        for client in self.clients.values_mut() {
            if client.at.is_some_and(|(map, _)| map == facet) {
                *client = Client::default();
            }
        }
    }
}

impl LiveLand {
    /// Block `at` of `facet` is not what it was: whoever was asked about it is sent it.
    pub(crate) fn change(&mut self, facet: Facet, at: BlockPos) {
        self.hashes.remove(&(facet, at));
        let half = SQUARE / 2;
        for client in self.clients.values_mut() {
            let there = client.at.is_some_and(|(map, _)| map == facet);
            let mut asked = client.asked.iter();
            let has = |middle: &BlockPos| {
                middle.x.abs_diff(at.x) <= half && middle.y.abs_diff(at.y) <= half
            };
            if there && asked.any(has) {
                client.behind.insert(at);
            }
        }
    }
}

/// What the shard knows of one client's copy of the map its player is on.
#[derive(Debug, Default)]
struct Client {
    /// The map and block its player was on when it was last asked.
    at: Option<(Facet, BlockPos)>,
    /// The middles of the squares it was asked about since it came to this map.
    asked: BTreeSet<BlockPos>,
    /// Those it has not answered, by the block's index.
    waiting: BTreeMap<u32, BlockPos>,
    /// Blocks it has wrong, and was not sent yet.
    behind: BTreeSet<BlockPos>,
}

impl Client {
    /// Its player is on block `here` of `facet`, `size` blocks wide and high: the middles of
    /// the squares to ask about now. On another map all it was asked before is forgotten, for
    /// it takes answers and blocks only for the map its player is on.
    fn come_to(&mut self, facet: Facet, here: BlockPos, size: (u16, u16)) -> Vec<BlockPos> {
        if self.at == Some((facet, here)) {
            return Vec::new();
        }
        if self.at.is_none_or(|(map, _)| map != facet) {
            *self = Self::default();
        }
        self.at = Some((facet, here));
        let mut new = Vec::new();
        for x in middles(here.x, size.0) {
            for y in middles(here.y, size.1) {
                let middle = BlockPos::new(x, y);
                if self.asked.insert(middle) {
                    self.waiting.insert(middle.index(u32::from(size.1)), middle);
                    new.push(middle);
                }
            }
        }
        new
    }

    /// Takes out the blocks it is sent now, those nearest to its player.
    fn next(&mut self) -> Vec<BlockPos> {
        let Some((_, here)) = self.at else {
            return Vec::new();
        };
        let mut nearest: Vec<(u16, BlockPos)> = self
            .behind
            .iter()
            .map(|&block| {
                let away = here.x.abs_diff(block.x).max(here.y.abs_diff(block.y));
                (away, block)
            })
            .collect();
        nearest.sort_unstable();
        nearest.truncate(BLOCKS_PER_TICK);
        for (_, block) in &nearest {
            self.behind.remove(block);
        }
        nearest.into_iter().map(|(_, block)| block).collect()
    }
}

/// The middles, along one side of a map `blocks` long, of the squares that hold the blocks
/// within [`REACH`] of `here`. None is nearer to an edge than its square reaches: past an edge
/// a client answers for the far side of the map.
fn middles(here: u16, blocks: u16) -> impl Iterator<Item = u16> {
    let last = blocks.saturating_sub(1);
    let squares = here.saturating_sub(REACH) / SQUARE..=(here + REACH).min(last) / SQUARE;
    let half = SQUARE / 2;
    squares.map(move |square| (square * SQUARE + half).min(last.saturating_sub(half)))
}

/// The folder a client keeps its copy of this shard's maps in: `name` with what a folder's name
/// cannot hold left out. It lies among those of the player's programs, so it says what it is.
fn folder(name: &str) -> String {
    let plain = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    let name: String = name.chars().filter(plain).collect();
    let room = LIVE_SHARD_NAME_MAX - FOLDER.len();
    let name = if name.is_empty() { "shard" } else { &name };
    format!("{}{FOLDER}", &name[..name.len().min(room)])
}

/// Every map a player can be on, all of which a client must be told of: it has no land on any
/// other.
pub(crate) fn maps(terrain: &ClientData) -> Vec<LiveMapSize> {
    (0..=u8::MAX)
        .map_while(Facet::from_id)
        .filter_map(|facet| {
            let size = terrain.dimensions(facet)?;
            Some(LiveMapSize {
                facet,
                size,
                wrap_width: size.0,
            })
        })
        .collect()
}

/// What each map is where nobody has been: the land of its north-western corner, which is the sea
/// round an island and the rock round the chambers of a floor.
pub(crate) fn bases(terrain: &ClientData) -> Vec<MapBase> {
    let maps = maps(terrain).into_iter();
    maps.filter_map(|LiveMapSize { facet, .. }| {
        let LandCell { id: land, z } = terrain.land(facet, 0, 0).ok()?;
        Some(MapBase { facet, land, z })
    })
    .collect()
}

fn block_of(terrain: &ClientData, facet: Facet, at: BlockPos) -> Result<LiveBlock, DataError> {
    LiveBlock::of(&terrain.terrain(facet)?, at)
}

impl LiveLand {
    /// `session` is gone.
    pub(crate) fn forget(&mut self, session: SessionId) {
        self.clients.remove(&session);
    }

    /// Whether every client has the land around its player as the shard has it.
    #[cfg(test)]
    pub(crate) fn is_done(&self) -> bool {
        self.clients
            .values()
            .all(|client| client.waiting.is_empty() && client.behind.is_empty())
    }

    /// The shard's hash of a block, unless no client could be sent it.
    fn hash(&mut self, terrain: &ClientData, facet: Facet, at: BlockPos) -> Option<u16> {
        *self
            .hashes
            .entry((facet, at))
            .or_insert_with(|| match block_of(terrain, facet, at) {
                Ok(block) => Some(block.hash),
                Err(err) => {
                    warn!(?facet, ?at, %err, "clients keep their own land here");
                    None
                }
            })
    }
}

impl ShardState {
    /// Makes the client of a player about to enter the world keep a copy of its maps for this
    /// shard. It goes before the player's place, so that the client opens no other map first.
    /// A client that can fills it with land of ours; any other copies the maps of its install.
    pub(crate) async fn start_live_map(&mut self, session: SessionId) {
        let Some(terrain) = self.config.terrain.as_deref() else {
            return;
        };
        if !self.config.live_map {
            return;
        }
        let shard = LiveMap::Shard(folder(&self.config.shard_name));
        let maps = LiveMap::Maps(maps(terrain));
        let owns = self
            .sessions
            .get(&session)
            .is_some_and(|state| state.capabilities.contains(Capabilities::MAP_DEFS));
        let bases = owns.then(|| ServerPacket::MapBases(bases(terrain)));
        self.live_land.clients.insert(session, Client::default());
        let packets = [Some(ServerPacket::LiveMap(shard)), bases];
        let maps = ServerPacket::LiveMap(maps);
        for packet in packets.into_iter().flatten().chain([maps]) {
            self.send_packet(session, packet).await;
        }
    }

    /// Asks each client about the land its player comes near, and sends it what it has wrong.
    pub(crate) async fn run_live_map(&mut self) {
        let Some(terrain) = self.config.terrain.clone() else {
            return;
        };
        let mut packets = Vec::new();
        for (&session, client) in &mut self.live_land.clients {
            let player = self.session_to_serial.get(&session);
            let place = player.and_then(|&player| self.world.entity_placement(player));
            let Some((facet, Point3D { x, y, .. })) = place else {
                continue;
            };
            let blocks = terrain.dimensions(facet).map(|(w, h)| (w / SIDE, h / SIDE));
            // On a map too small for one square a client would answer for other blocks.
            let Some(size) = blocks.filter(|size| size.0.min(size.1) >= SQUARE) else {
                // Nothing to ask about here, and it drops what it was asked about elsewhere.
                *client = Client::default();
                continue;
            };
            let rows = u32::from(size.1);
            for middle in client.come_to(facet, BlockPos::of_tile(x, y), size) {
                let block = middle.index(rows);
                packets.push((session, LiveMap::AskHashes { facet, block }));
            }
            for at in client.next() {
                let live = match block_of(&terrain, facet, at) {
                    Ok(live) => live,
                    Err(err) => {
                        warn!(?facet, ?at, %err, "a block of land could not be sent");
                        continue;
                    }
                };
                let block = at.index(rows);
                let land = LiveMap::Land {
                    facet,
                    block,
                    cells: live.land,
                };
                let statics = LiveMap::Statics {
                    facet,
                    block,
                    records: live.statics,
                };
                packets.extend([(session, land), (session, statics)]);
            }
        }
        for (session, packet) in packets {
            self.send_packet(session, ServerPacket::LiveMap(packet))
                .await;
        }
    }

    /// A client's hashes of the blocks it was asked about: those that are not the shard's are
    /// to be sent. Any other answer is ignored.
    pub(crate) fn compare_hashes(&mut self, session: SessionId, answer: &MapHashes) {
        let facet = answer.facet;
        let client = self.live_land.clients.get_mut(&session);
        let middle = client
            .filter(|client| client.at.is_some_and(|(map, _)| map == facet))
            .and_then(|client| client.waiting.remove(&answer.block));
        let (Some(middle), Some(terrain)) = (middle, self.config.terrain.as_deref()) else {
            debug!(
                ?session,
                ?facet,
                block = answer.block,
                "map hashes nobody asked for"
            );
            return;
        };
        let half = SQUARE / 2;
        let columns = middle.x.saturating_sub(half)..;
        let mut wrong = Vec::new();
        for (x, column) in columns.zip(answer.hashes.chunks(usize::from(SQUARE))) {
            for (y, &theirs) in (middle.y.saturating_sub(half)..).zip(column) {
                let at = BlockPos::new(x, y);
                let ours = self.live_land.hash(terrain, facet, at);
                if ours.is_some_and(|ours| ours != theirs) {
                    wrong.push(at);
                }
            }
        }
        if let Some(client) = self.live_land.clients.get_mut(&session) {
            client.behind.extend(wrong);
        }
    }
}
