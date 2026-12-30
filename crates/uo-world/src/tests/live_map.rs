//! Clients whose map files are not the shard's land (RFC-0009 §8): wherever a player goes, the
//! land around it becomes the shard's on its client, by packets that client can take.

use super::portals::{ANN, BOB, sent};
use super::*;
use crate::live_map::BLOCKS_PER_TICK;
use uo_data::{BlockPos, FractalTerrain, LiveBlock, StaticTile, TerrainSource};
use uo_protocol::{LiveMap, MapHashes};

/// Blocks from north to south, and from west to east, of both maps here.
const SIDE: u16 = 64;

fn block(source: &dyn TerrainSource, at: BlockPos) -> Result<LiveBlock, String> {
    LiveBlock::of(source, at).map_err(|e| e.to_string())
}

/// A client as `UltimaLive.cs` is: its own copy of the maps, and what it cannot take.
struct Client {
    /// What the install has.
    stock: FractalTerrain,
    /// The blocks it was sent.
    copy: BTreeMap<(Facet, u32), LiveBlock>,
    /// The map its player is on.
    map: Option<Facet>,
    /// The maps it was told of, once it keeps a copy.
    maps: Vec<Facet>,
    /// The maps it was asked about since: it has a table of hashes for no other.
    tables: BTreeSet<Facet>,
    /// A block whose land came and whose statics did not yet.
    half: Option<(Facet, u32, Vec<u8>)>,
    /// Blocks it was sent, in all.
    blocks: usize,
}

impl Client {
    fn new() -> Result<Self, String> {
        Ok(Self {
            stock: FractalTerrain::new(1, SIDE * 8, SIDE * 8).map_err(|e| e.to_string())?,
            copy: BTreeMap::new(),
            map: None,
            maps: Vec::new(),
            tables: BTreeSet::new(),
            half: None,
            blocks: 0,
        })
    }

    /// Whether it has `at` as `ours` is.
    fn has(&self, facet: Facet, at: BlockPos, ours: &LiveBlock) -> Result<bool, String> {
        Ok(match self.copy.get(&(facet, at.index(u32::from(SIDE)))) {
            Some(sent) => sent == ours,
            None => block(&self.stock, at)? == *ours,
        })
    }

    /// Reads one packet; the answer, if it asks for one. An error is what a real client would
    /// throw on, drop or draw wrong.
    fn read(
        &mut self,
        terrain: &ClientData,
        packet: &ServerPacket,
    ) -> Result<Option<MapHashes>, String> {
        let live = match packet {
            ServerPacket::MapChange { facet } => {
                self.map = Some(*facet);
                return Ok(None);
            }
            ServerPacket::LiveMap(live) => live,
            _ => return Ok(None),
        };
        let here = |facet: &Facet, map: Option<Facet>| {
            let on_it = map == Some(*facet);
            on_it
                .then_some(())
                .ok_or(format!("{facet:?} while on {map:?}"))
        };
        match live {
            LiveMap::Shard(name) => assert_eq!(name, "DSS-maps"),
            LiveMap::Maps(maps) => {
                assert_eq!(self.map, None, "before the world is there");
                self.maps = maps.iter().map(|map| map.facet).collect();
                self.tables.clear();
            }
            LiveMap::AskHashes { facet, block: ask } => {
                here(facet, self.map)?;
                self.tables.insert(*facet);
                let middle = BlockPos::from_index(*ask, u32::from(SIDE));
                let mut hashes = [0; 25];
                for (n, hash) in (0..).zip(&mut hashes) {
                    let (x, y) = (middle.x + n / 5, middle.y + n % 5);
                    assert!(
                        x >= 2 && y >= 2 && x < SIDE + 2 && y < SIDE + 2,
                        "{middle:?}"
                    );
                    let at = BlockPos::new(x - 2, y - 2);
                    // What it was sent, or what was installed.
                    *hash = match self.copy.get(&(*facet, at.index(u32::from(SIDE)))) {
                        Some(sent) => sent.hash,
                        None => block(&self.stock, at)?.hash,
                    };
                }
                return Ok(Some(MapHashes {
                    facet: *facet,
                    block: *ask,
                    hashes,
                }));
            }
            LiveMap::Land {
                facet,
                block,
                cells,
            } => {
                here(facet, self.map)?;
                assert!(self.maps.contains(facet) && self.tables.contains(facet));
                assert_eq!(self.half, None, "land with no statics after it");
                self.half = Some((*facet, *block, cells.to_vec()));
            }
            LiveMap::Statics {
                facet,
                block,
                records,
            } => {
                here(facet, self.map)?;
                let (land_facet, land_block, land) = self.half.take().ok_or("no land first")?;
                assert_eq!((land_facet, land_block), (*facet, *block));
                let at = BlockPos::from_index(*block, u32::from(SIDE));
                let source = terrain.terrain(*facet).map_err(|e| e.to_string())?;
                let ours = self::block(&source, at)?;
                assert_eq!((&land[..], records), (&ours.land[..], &ours.statics));
                self.copy.insert((*facet, *block), ours);
                self.blocks += 1;
            }
        }
        Ok(None)
    }
}

/// The shard's two maps, neither of them the client's, with a block of the first that holds
/// more statics than a client reads.
fn lands() -> Result<ClientData, String> {
    let text = |e: uo_data::DataError| e.to_string();
    let flat = tiny_terrain()?;
    let mut terrain = Arc::into_inner(flat).ok_or("shared")?;
    for (facet, seed) in [(Facet::Felucca, 2), (Facet::Trammel, 3)] {
        let land = FractalTerrain::new(seed, SIDE * 8, SIDE * 8).map_err(text)?;
        terrain.mount(facet, Arc::new(land)).map_err(text)?;
    }
    let pebble = StaticTile {
        id: 0x1363,
        x: 0,
        y: 0,
        z: 0,
        hue: 0,
    };
    let heap = terrain.set_static_block(Facet::Felucca, HEAP, vec![pebble; 1025]);
    heap.map_err(text)?;
    Ok(terrain)
}

const HEAP: BlockPos = BlockPos::new(26, 25);
const HOME: Point3D = Point3D::new(200, 200, 0);

struct Shard {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    terrain: Arc<ClientData>,
    client: Client,
}

impl Shard {
    async fn new(live_map: bool) -> Result<Self, String> {
        let world = build_world(None, None, None).map_err(|e| e.to_string())?.0;
        let (tx, rx) = mpsc::channel(65_536);
        let terrain = Arc::new(lands()?);
        let config = ShardConfig {
            spawn: (Facet::Felucca, HOME),
            terrain: Some(Arc::clone(&terrain)),
            live_map,
            ..ShardConfig::default()
        };
        let mut state = ShardState::new(
            config,
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: None,
                world,
                tick: 0,
            },
        );
        let entered = state.apply_command(GameCommand::EnterWorld {
            name: "Ann".to_string(),
        });
        state.enter_world(ANN, entered, 0).await;
        Ok(Self {
            state,
            rx,
            terrain,
            client: Client::new()?,
        })
    }

    /// Runs until the client was sent all it lacks; how many blocks that took.
    async fn settle(&mut self) -> Result<usize, String> {
        let before = self.client.blocks;
        for _ in 0..100 {
            self.state.run_tick(0.05).await;
            let had = self.client.blocks;
            for (session, packet) in sent(&mut self.rx) {
                assert_eq!(session, ANN);
                let Some(answer) = self.client.read(&self.terrain, &packet)? else {
                    continue;
                };
                self.answer(answer).await;
            }
            assert!(self.client.blocks - had <= BLOCKS_PER_TICK);
            if self.state.live_land.is_done() {
                return Ok(self.client.blocks - before);
            }
        }
        Err("the client never got all of it".to_string())
    }

    async fn answer(&mut self, answer: MapHashes) {
        let version = ClientVersion::DEFAULT_CLASSIC_UO;
        let answer = ClientPacket::MapHashes(answer);
        self.state.handle_packet(ANN, version, answer).await;
    }

    /// Ann is taken to `to`, by whatever magic.
    async fn go(&mut self, facet: Facet, to: Point3D) -> Result<(), String> {
        let ann = *self.state.session_to_serial.get(&ANN).ok_or("Ann")?;
        let from = self.state.world.entity_placement(ann);
        let mobile = ann;
        self.state
            .apply_command(GameCommand::Teleport { mobile, facet, to })
            .map_err(|e| format!("{e:?}"))?;
        let none = BTreeSet::new();
        let shown = self.state.show_arrival(ANN, ann, from, &none, &none).await;
        shown.then_some(()).ok_or("not shown".to_string())
    }

    /// The blocks within 48 tiles of `at` that the client has otherwise than the shard.
    fn wrong_around(&self, facet: Facet, at: Point3D) -> Result<Vec<BlockPos>, String> {
        let land = self.terrain.terrain(facet).map_err(|e| e.to_string())?;
        let last = SIDE * 8 - 1;
        let blocks = |at: u16| at.saturating_sub(48) / 8..=(at + 48).min(last) / 8;
        let mut wrong = Vec::new();
        for x in blocks(at.x) {
            for y in blocks(at.y) {
                let at = BlockPos::new(x, y);
                let same = match block(&land, at) {
                    Ok(ours) => self.client.has(facet, at, &ours)?,
                    Err(_) => false,
                };
                if !same {
                    wrong.push(at);
                }
            }
        }
        Ok(wrong)
    }
}

#[tokio::test]
async fn the_land_around_a_player_becomes_the_shards_on_its_client() -> Result<(), String> {
    let mut shard = Box::new(Shard::new(true).await?);
    let first = shard.settle().await?;
    assert!(first > 40, "a new land all around: {first} blocks");
    // What the client could never read is not sent, and holds nothing up.
    assert_eq!(shard.wrong_around(Facet::Felucca, HOME)?, [HEAP]);

    // A step inside the same land asks and sends nothing.
    shard.go(Facet::Felucca, Point3D::new(201, 200, 0)).await?;
    assert_eq!(shard.settle().await?, 0);

    let last = SIDE * 8 - 1;
    for (facet, x, y) in [
        (Facet::Felucca, 300, 200),
        (Facet::Trammel, 0, 0),
        (Facet::Trammel, last, last),
        (Facet::Felucca, last, 0),
    ] {
        let at = Point3D::new(x, y, 0);
        shard.go(facet, at).await?;
        assert!(shard.settle().await? > 0, "{facet:?} {at:?}");
        assert_eq!(shard.wrong_around(facet, at)?, [], "{facet:?} {at:?}");
    }

    // Back where it was, it is asked again, for it may have come by another shard, and has all.
    shard.go(Facet::Trammel, Point3D::new(0, 0, 0)).await?;
    assert_eq!(shard.settle().await?, 0);
    Ok(())
}

/// A player gone to another map before its client answered: neither the answer nor what was
/// still to be sent counts there.
#[tokio::test]
async fn a_client_is_sent_nothing_of_a_map_its_player_left() -> Result<(), String> {
    let mut shard = Box::new(Shard::new(true).await?);
    shard.state.run_tick(0.05).await;
    let mut late = Vec::new();
    for (_, packet) in sent(&mut shard.rx) {
        late.extend(shard.client.read(&shard.terrain, &packet)?);
    }
    let (last, answered) = late.split_last().ok_or("no question")?;
    for &answer in answered {
        shard.answer(answer).await;
    }
    shard.go(Facet::Trammel, HOME).await?;
    // `Client::read` refuses a block of Felucca now.
    shard.answer(*last).await;
    assert!(shard.settle().await? > 40);
    assert_eq!(shard.wrong_around(Facet::Trammel, HOME)?, []);
    Ok(())
}

/// The packets about land in `packets` that are for `session`.
fn about_land(packets: &[(SessionId, ServerPacket)], session: SessionId) -> Vec<&LiveMap> {
    let own = packets.iter().filter(|(to, _)| *to == session);
    own.filter_map(|(_, packet)| match packet {
        ServerPacket::LiveMap(live) => Some(live),
        _ => None,
    })
    .collect()
}

/// A client is told of the maps the shard has land of and of no other: a map left out has no land
/// on the client.
#[test]
fn a_client_is_told_of_every_map_its_player_can_be_on() -> Result<(), String> {
    let maps = crate::live_map::maps(&lands()?);
    let told: Vec<_> = maps.iter().map(|map| (map.facet, map.size)).collect();
    let own = [Facet::Felucca, Facet::Trammel].map(|facet| (facet, (SIDE * 8, SIDE * 8)));
    assert_eq!(told, own);
    Ok(())
}

/// A client that makes the maps of its own is told what they are before their sizes, for with
/// those it writes them.
#[tokio::test]
async fn a_client_that_can_starts_from_the_shards_own_land() -> Result<(), String> {
    let mut shard = Box::new(Shard::new(true).await?);
    shard.settle().await?;
    for can in [false, true] {
        let session = shard.state.sessions.entry(BOB).or_default();
        session.capabilities = if can {
            Capabilities::MAP_DEFS
        } else {
            Capabilities::NONE
        };
        shard.state.start_live_map(BOB).await;
        let told = sent(&mut shard.rx).into_iter().map(|(_, packet)| packet);
        let told: Vec<_> = told.collect();
        let bases = crate::live_map::bases(&shard.terrain);
        assert_eq!(bases.len(), 2, "one for each map");
        let bases = ServerPacket::MapBases(bases);
        match &told[..] {
            [
                ServerPacket::LiveMap(LiveMap::Shard(_)),
                ServerPacket::LiveMap(LiveMap::Maps(_)),
            ] => assert!(!can),
            [
                ServerPacket::LiveMap(LiveMap::Shard(_)),
                base,
                ServerPacket::LiveMap(LiveMap::Maps(_)),
            ] => assert!(can && *base == bases),
            other => return Err(format!("{other:?}")),
        }
    }
    Ok(())
}

/// Round the island lies the sea, and round the chambers of the first floor what no one walks on.
#[test]
fn where_nobody_was_there_is_sea_and_rock() -> Result<(), String> {
    let (land, _) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
    let bases = crate::live_map::bases(&land);
    let told: Vec<_> = bases.iter().map(|it| (it.facet, it.land, it.z)).collect();

    assert_eq!(told.len(), 3);
    assert!((0x00A8..=0x00AB).contains(&told[0].1), "{told:?}");
    for base in &bases[..2] {
        let at = Point3D::new(1, 1, base.z);
        let ground = land.rest_z(base.facet, at.x, at.y, at.z);
        assert_eq!(ground.map_err(|e| e.to_string())?, None, "{base:?}");
    }
    Ok(())
}

/// The first floor is dug anew under a player who stands on it: its client is asked about all of
/// it again, though it stood still, and ends with the new land.
#[tokio::test]
async fn new_land_reaches_a_player_who_stood_still() -> Result<(), String> {
    let mut shard = Box::new(Shard::new(true).await?);
    shard.go(Facet::Trammel, HOME).await?;
    shard.settle().await?;
    assert_eq!(shard.settle().await?, 0, "it has all of the old");

    let dug = FractalTerrain::new(4, SIDE * 8, SIDE * 8).map_err(|e| e.to_string())?;
    let land = shard.terrain.with_land(Facet::Trammel, Arc::new(dug));
    shard.terrain = Arc::new(land.map_err(|e| e.to_string())?);
    shard.state.lay_floor1(Arc::clone(&shard.terrain));
    assert!(shard.settle().await? > 40);
    assert_eq!(shard.wrong_around(Facet::Trammel, HOME)?, []);
    Ok(())
}

/// Each client is sent its own land, whoever leaves is forgotten, and one that comes back is
/// told and asked everything again.
#[tokio::test]
async fn clients_are_kept_apart_and_start_over() -> Result<(), String> {
    let mut shard = Box::new(Shard::new(true).await?);
    shard.settle().await?;
    for _ in 0..2 {
        let entered = shard.state.apply_command(GameCommand::EnterWorld {
            name: "Bob".to_string(),
        });
        shard.state.enter_world(BOB, entered, 0).await;
        shard.state.run_tick(0.05).await;
        let packets = sent(&mut shard.rx);
        let bobs = about_land(&packets, BOB);
        assert!(matches!(
            bobs[..],
            [
                LiveMap::Shard(_),
                LiveMap::Maps(_),
                LiveMap::AskHashes { .. },
                ..
            ]
        ));
        assert_eq!(about_land(&packets, ANN), Vec::<&LiveMap>::new());
        assert!(!shard.state.live_land.is_done(), "Bob has not answered");
        shard.state.handle_disconnect(BOB).await;
        assert!(shard.state.live_land.is_done(), "and never will");
        sent(&mut shard.rx);
    }

    // Where the shard has no land there is nothing to ask about, and back it starts over.
    shard.go(Facet::Malas, HOME).await?;
    shard.state.run_tick(0.05).await;
    let there = sent(&mut shard.rx);
    assert_eq!(about_land(&there, ANN), Vec::<&LiveMap>::new());
    shard.go(Facet::Felucca, HOME).await?;
    shard.state.run_tick(0.05).await;
    let back = sent(&mut shard.rx);
    assert!(!about_land(&back, ANN).is_empty());
    Ok(())
}

#[tokio::test]
async fn hashes_nobody_asked_for_are_ignored() -> Result<(), String> {
    for live_map in [false, true] {
        let mut shard = Box::new(Shard::new(live_map).await?);
        if live_map {
            shard.settle().await?;
        }
        let far = BlockPos::new(50, 50).index(u32::from(SIDE));
        for block in [far, u32::MAX] {
            for facet in [Facet::Felucca, Facet::Malas] {
                let hashes = [1; 25];
                shard
                    .answer(MapHashes {
                        facet,
                        block,
                        hashes,
                    })
                    .await;
            }
        }
        shard.state.run_tick(0.05).await;
        // Off, not even the client's copy of the maps is made.
        let packets = sent(&mut shard.rx);
        assert_eq!(about_land(&packets, ANN), Vec::<&LiveMap>::new());
        assert!(shard.state.live_land.is_done());
        // Nor does a session that is not in the world get an answer.
        let answer = MapHashes {
            facet: Facet::Felucca,
            block: far,
            hashes: [1; 25],
        };
        shard.state.compare_hashes(BOB, &answer);
    }
    Ok(())
}

/// Land that changes under a player's eyes changes on its screen, one block and no more; what
/// changes where nobody was yet is asked about in time.
#[tokio::test]
async fn a_change_reaches_whoever_is_there() -> Result<(), String> {
    let mut shard = Shard::new(true).await?;
    shard.settle().await?;
    let facet = Facet::Felucca;
    for (x, y, sent) in [(HOME.x + 3, HOME.y, 1), (HOME.x + 200, HOME.y, 0)] {
        let wall = shard.terrain.add_static(facet, x, y, 0x001C, 0, 0);
        wall.map_err(|e| e.to_string())?;
        shard.state.live_land.change(facet, BlockPos::of_tile(x, y));
        assert_eq!(shard.settle().await?, sent, "{x}");
    }
    let there = Point3D::new(HOME.x + 200, HOME.y, 0);
    shard.go(facet, there).await?;
    shard.settle().await?;
    assert_eq!(shard.wrong_around(facet, there)?, Vec::new());
    Ok(())
}
