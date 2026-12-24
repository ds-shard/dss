//! Views larger than a tick may send (issue #291): however a player comes among more items than
//! its connection's queue holds, no tick sends more than a small part of them, and its screen
//! ends as its view.

use super::portals::{ANN, BOB, plaza, run, sent};
use super::*;
use crate::filling::ITEMS_PER_TICK;
use crate::metrics::ShardMetrics;
use crate::tick::{LoopControl, run_shard_loop};
use tokio::sync::watch;

/// More than the queue of a connection holds (`NetConfig::outbound_queue_capacity`).
const CROWD: u16 = 5000;

/// Far from any door, gate or teleporter.
const MEADOW: Point3D = Point3D::new(3000, 3000, 0);
const ELSEWHERE: Point3D = Point3D::new(3100, 3000, 0);

/// What one client draws on the ground, from the packets it was sent.
#[derive(Debug, Default)]
struct Screen {
    items: BTreeMap<Serial, (Point3D, u16)>,
    /// Items it was told to remove and did not draw.
    never_drawn: Vec<Serial>,
}

impl Screen {
    fn read(&mut self, packet: &ServerPacket) {
        match packet {
            ServerPacket::MapChange { .. } => self.items.clear(),
            ServerPacket::WorldItem { item, .. } => {
                self.items.insert(item.serial, (item.pos, item.amount));
            }
            ServerPacket::RemoveEntity { serial }
                if serial.is_item() && self.items.remove(serial).is_none() =>
            {
                self.never_drawn.push(*serial);
            }
            _ => {}
        }
    }
}

/// A shard with Ann and Bob in it, and what reaches Ann's client.
struct Crowded {
    /// Boxed: a future that holds it by value is too large for the stack.
    state: Box<ShardState>,
    rx: mpsc::Receiver<NetCommand>,
    ann: Serial,
    bob: Serial,
    screen: Screen,
}

impl Crowded {
    /// Both on `ELSEWHERE`, with nothing around.
    async fn new() -> Result<Self, String> {
        let world = build_world(None, None, None).map_err(|e| e.to_string())?.0;
        let (tx, rx) = mpsc::channel(65_536);
        let config = ShardConfig {
            spawn: (Facet::Felucca, ELSEWHERE),
            ..ShardConfig::default()
        };
        let mut state = Box::new(ShardState::new(
            config,
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: None,
                world,
                tick: 0,
            },
        ));
        for (session, name) in [(ANN, "Ann"), (BOB, "Bob")] {
            enter(&mut state, session, name).await;
        }
        Self::of(state, rx).await
    }

    async fn of(state: Box<ShardState>, rx: mpsc::Receiver<NetCommand>) -> Result<Self, String> {
        let player = |session| state.session_to_serial.get(&session).copied();
        let (ann, bob) = (player(ANN).ok_or("Ann")?, player(BOB).ok_or("Bob")?);
        let mut crowded = Self {
            state,
            rx,
            ann,
            bob,
            screen: Screen::default(),
        };
        crowded.settle().await?;
        Ok(crowded)
    }

    /// Lays `stacks` stacks of two coins on the tiles around `center`, and returns them.
    fn crowd(&mut self, facet: Facet, center: Point3D, stacks: u16) -> Result<Vec<Serial>, String> {
        (0..stacks)
            .map(|n| {
                let at = Point3D::new(
                    center.x + n % 25 - 12,
                    center.y + n / 25 % 25 - 12,
                    center.z,
                );
                self.lay(facet, at)
            })
            .collect()
    }

    fn lay(&mut self, facet: Facet, at: Point3D) -> Result<Serial, String> {
        self.state.ensure_builtin_type(GOLD);
        let spawn = GameCommand::SpawnItem {
            item_type: GOLD.to_string(),
            facet,
            at,
            amount: 2,
            hue: None,
        };
        run(&mut self.state, spawn)?.ok_or_else(|| "an item".to_string())
    }

    /// What Ann's client was sent since the last look.
    fn heard(&mut self) -> Vec<ServerPacket> {
        let packets: Vec<ServerPacket> = sent(&mut self.rx)
            .into_iter()
            .filter(|(session, _)| *session == ANN)
            .map(|(_, packet)| packet)
            .collect();
        for packet in &packets {
            self.screen.read(packet);
        }
        packets
    }

    /// Runs a tick and returns what it sent to Ann, which is little: besides her view, only
    /// what somebody just took or the shard took away.
    async fn tick(&mut self) -> Result<Vec<ServerPacket>, String> {
        self.state.run_tick(0.05).await;
        let packets = self.heard();
        let ground = packets.iter().filter(|p| is_about_the_ground(p)).count();
        if ground > ITEMS_PER_TICK + 4 {
            return Err(format!("{ground} items in one tick"));
        }
        let queue = self.state.config.net.outbound_queue_capacity;
        if packets.len() > queue / 8 {
            return Err(format!("{} of {queue} packets at once", packets.len()));
        }
        Ok(packets)
    }

    /// Runs ticks until nothing waits, and checks that Ann's screen is her view.
    async fn settle(&mut self) -> Result<usize, String> {
        let mut ticks = 0;
        loop {
            self.tick().await?;
            ticks += 1;
            if self.state.filling.is_done() {
                break;
            }
            if ticks > 1000 {
                return Err("the view never ends".to_string());
            }
        }
        let drawn: Vec<Serial> = self.screen.items.keys().copied().collect();
        let view: Vec<Serial> = self.view()?.into_iter().collect();
        assert_eq!(drawn.len(), view.len(), "as many items drawn as in view");
        assert_eq!(drawn, view, "the screen is the view");
        for (&item, drawn) in &self.screen.items {
            if let Ok(ground) = self.state.world.ground_item(item) {
                assert_eq!(*drawn, (ground.pos, ground.amount), "{item} as it is now");
            }
        }
        // A portal that closes is hidden from those the floor casts out onto its tile, too.
        let world = &self.state.world;
        self.screen.never_drawn.retain(|&item| world.contains(item));
        assert_eq!(self.screen.never_drawn, vec![], "removed, but never sent");
        Ok(ticks)
    }

    fn view(&self) -> Result<BTreeSet<Serial>, String> {
        let ann = self.state.world.mobile_snapshot(self.ann);
        ann.map(|ann| self.state.items_in_view(&ann))
            .map_err(|e| e.to_string())
    }

    async fn bob_lifts(&mut self, item: Serial, amount: u16) {
        let mut raw = vec![0x07];
        raw.extend(item.raw().to_be_bytes());
        raw.extend(amount.to_be_bytes());
        self.state.handle_lift_request(BOB, &raw).await;
    }

    /// Bob drops what he holds where he stands.
    async fn bob_drops(&mut self, item: Serial) -> Result<(), String> {
        let bob = self.state.world.mobile_snapshot(self.bob);
        let at = bob.map_err(|e| e.to_string())?.pos;
        let mut raw = vec![0x08];
        raw.extend(item.raw().to_be_bytes());
        raw.extend(at.x.to_be_bytes());
        raw.extend(at.y.to_be_bytes());
        raw.extend([0, 0]);
        raw.extend(Serial::MINUS_ONE.raw().to_be_bytes());
        self.state.handle_drop_request(BOB, &raw).await;
        Ok(())
    }

    async fn goes_to(&mut self, facet: Facet, to: Point3D) -> Result<(), String> {
        let before = self
            .state
            .world
            .mobile_snapshot(self.ann)
            .map_err(|e| e.to_string())?;
        let mobiles = self.state.others_in_view(&before);
        let items = self.state.items_in_view(&before);
        self.state
            .move_player(ANN, self.ann, facet, to, &mobiles, &items)
            .await
            .then_some(())
            .ok_or_else(|| "refused".to_string())
    }
}

fn is_about_the_ground(packet: &ServerPacket) -> bool {
    match packet {
        ServerPacket::WorldItem { .. } => true,
        ServerPacket::RemoveEntity { serial } => serial.is_item(),
        _ => false,
    }
}

async fn enter(state: &mut ShardState, session: SessionId, name: &str) {
    let entered = state.apply_command(GameCommand::EnterWorld {
        name: name.to_string(),
    });
    state.enter_world(session, entered, 0).await;
}

/// The real thing: a shard, its network and a client, among more items than the queue of a
/// connection holds. Without the limit an optimized build cuts the client; an unoptimized shard
/// is too slow to get that far ahead of the connection, so the tests below count what a tick
/// sends.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_client_that_arrives_among_thousands_of_items_is_not_cut() -> Result<(), String> {
    const ITEMS: u16 = 15_000;
    let mut config = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    config.tick_interval = Duration::from_millis(5);
    let mut crowded = Crowded::new().await?;
    crowded.crowd(Facet::Felucca, MEADOW, ITEMS)?;
    config.spawn = (Facet::Felucca, MEADOW);
    let start = Persistence {
        db: None,
        world: crowded.state.world,
        tick: 0,
    };

    let net = uo_net::spawn_network_server(config.net.clone())
        .await
        .map_err(|e| e.to_string())?;
    let addr = net.local_addr;
    let (_stop, shutdown_rx) = watch::channel(false);
    let control = LoopControl {
        shutdown_rx,
        metrics_tx: watch::channel(ShardMetrics::new(config.tick_interval)).0,
    };
    let client = async move {
        let ver = ClientVersion::DEFAULT_CLASSIC_UO;
        let (mut reader, entry) = login_entry(addr, "Cid", "pw", ver).await?;
        let mut drawn: BTreeSet<Serial> = entry.ground.iter().map(|(i, _)| i.serial).collect();
        while drawn.len() < usize::from(ITEMS) {
            let packet = tokio::time::timeout(Duration::from_secs(20), reader.read_packet())
                .await
                .map_err(|_| format!("{} items and no more", drawn.len()))?
                .map_err(|e| format!("{} items, then {e}", drawn.len()))?;
            if let ServerPacket::WorldItem { item, .. } = packet {
                drawn.insert(item.serial);
            }
        }
        Ok::<(), String>(())
    };
    let client = tokio::spawn(client);
    tokio::select! {
        seen = client => seen.map_err(|e| e.to_string())?,
        () = run_shard_loop(config, addr, Ipv4Addr::LOCALHOST, net, control, start, &[]) => {
            Err("the shard stopped".to_string())
        }
    }
}

/// Coming into the world: the nearest items first, and nothing else waits for them.
#[tokio::test]
async fn a_login_shows_the_nearest_first_and_the_rest_later() -> Result<(), String> {
    let mut crowded = Crowded::new().await?;
    let crowd = crowded.crowd(Facet::Felucca, ELSEWHERE, CROWD)?;
    crowded.state.handle_disconnect(ANN).await;
    crowded.heard();
    crowded.screen = Screen::default();
    enter(&mut crowded.state, ANN, "Ann").await;
    crowded.ann = crowded.state.session_to_serial[&ANN];
    let packets = crowded.tick().await?;
    assert!(
        packets.contains(&ServerPacket::LoginComplete),
        "the rest of the entry does not wait"
    );
    let away = |item: Serial| {
        let ground = crowded.state.world.ground_item(item);
        ground.map_or(0, |ground| ground.pos.chebyshev_distance(ELSEWHERE))
    };
    let drawn = &crowded.screen.items;
    assert_eq!(drawn.len(), ITEMS_PER_TICK);
    let farthest = drawn.keys().map(|&item| away(item)).max();
    let waiting = crowd.iter().filter(|item| !drawn.contains_key(item));
    assert!(farthest <= waiting.map(|&item| away(item)).min());
    let ticks = crowded.settle().await?;
    assert_eq!(ticks, usize::from(CROWD).div_ceil(ITEMS_PER_TICK) - 1);
    assert_eq!(crowded.screen.items.len(), usize::from(CROWD));
    Ok(())
}

/// Teleporters, moongates and whatever else moves a player at once, there and back: the items
/// left behind on the same map are as many packets as those that came.
#[tokio::test]
async fn a_teleport_into_a_crowd_and_out_of_it() -> Result<(), String> {
    let mut crowded = Crowded::new().await?;
    crowded.crowd(Facet::Felucca, MEADOW, CROWD)?;
    crowded.crowd(Facet::Felucca, Point3D::new(2000, 3000, 0), CROWD)?;
    crowded.goes_to(Facet::Felucca, MEADOW).await?;
    crowded.settle().await?;
    assert_eq!(crowded.screen.items.len(), usize::from(CROWD));
    let elsewhere = Point3D::new(2000, 3000, 0);
    crowded.goes_to(Facet::Felucca, elsewhere).await?;
    crowded.settle().await?;
    assert_eq!(crowded.screen.items.len(), usize::from(CROWD));
    crowded.goes_to(Facet::Felucca, ELSEWHERE).await?;
    crowded.settle().await?;
    assert!(crowded.screen.items.is_empty());
    Ok(())
}

/// The client forgets the ground with the map: it is not told what it left there.
#[tokio::test]
async fn another_map_starts_with_a_blank_screen() -> Result<(), String> {
    let mut crowded = Crowded::new().await?;
    crowded.crowd(Facet::Felucca, MEADOW, CROWD)?;
    crowded.crowd(Facet::Trammel, MEADOW, CROWD)?;
    crowded.goes_to(Facet::Felucca, MEADOW).await?;
    crowded.tick().await?;
    crowded.goes_to(Facet::Trammel, MEADOW).await?;
    crowded.settle().await?;
    assert_eq!(crowded.screen.items.len(), usize::from(CROWD));
    crowded.goes_to(Facet::Felucca, ELSEWHERE).await?;
    let packets = crowded.tick().await?;
    assert!(!packets.iter().any(is_about_the_ground));
    crowded.settle().await?;
    Ok(())
}

/// One step brings a whole row of tiles into view, however much lies on it.
#[tokio::test]
async fn a_step_beside_a_crowd() -> Result<(), String> {
    let mut crowded = Crowded::new().await?;
    for n in 0..CROWD {
        let at = Point3D::new(ELSEWHERE.x + 19, ELSEWHERE.y + n % 37 - 18, 0);
        crowded.lay(Facet::Felucca, at)?;
    }
    let mut sequence = 0;
    while crowded.view()?.is_empty() {
        let step = crowded
            .state
            .handle_move_request(ANN, Direction::East, false, sequence);
        step.await;
        sequence += 1;
        assert!(sequence < 4, "a turn and a step are enough");
    }
    let packets = crowded.tick().await?;
    let acked = |p: &ServerPacket| matches!(p, ServerPacket::MoveAck { .. });
    assert!(packets.iter().any(acked));
    crowded.settle().await?;
    assert_eq!(crowded.screen.items.len(), usize::from(CROWD));
    Ok(())
}

/// Down a portal of the Labyrinth among a crowd, and cast back out among another.
#[tokio::test]
async fn a_portal_and_the_expulsion() -> Result<(), String> {
    let (state, rx, ann, _) = plaza().await?;
    let mut crowded = Crowded::of(Box::new(state), rx).await?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let cycle = crowded.state.world.active_cycle();
    let (_, cycle) = cycle.ok_or("a cycle")?;
    let landing = crate::cavern::landing(cycle.start_tick, ann);
    crowded.crowd(floor, landing, CROWD)?;
    let (_, at) = crowded.state.config.spawn;
    let blue_at = Point3D::new(at.x + 3, at.y, at.z);
    let mut sequence = 0;
    let place = |state: &ShardState| state.world.mobile_snapshot(ann).map(|ann| ann.facet);
    while place(&crowded.state) != Ok(floor) {
        let step = crowded
            .state
            .handle_move_request(ANN, Direction::East, false, sequence);
        step.await;
        sequence += 1;
        assert!(sequence < 6, "the portal is three tiles away");
    }
    crowded.settle().await?;
    assert!(crowded.screen.items.len() > ITEMS_PER_TICK * 10);
    crowded.crowd(crowded.state.config.spawn.0, blue_at, CROWD)?;
    let (_, cycle) = crowded.state.world.active_cycle().ok_or("a cycle")?;
    crowded.state.tick = cycle.start_tick + uo_ecsr::FLOOR1_EXPULSION_TICKS - 1;
    crowded.settle().await?;
    assert_ne!(place(&crowded.state), Ok(floor), "cast out");
    assert!(crowded.screen.items.len() >= usize::from(CROWD));
    Ok(())
}

/// Thousands of items that appear at once around a player who stands still.
#[tokio::test]
async fn a_crowd_that_appears() -> Result<(), String> {
    let mut crowded = Crowded::new().await?;
    let crowd = crowded.crowd(Facet::Felucca, ELSEWHERE, CROWD)?;
    for &item in &crowd {
        crowded.state.announce_item(item).await;
    }
    crowded.settle().await?;
    assert_eq!(crowded.screen.items.len(), usize::from(CROWD));
    Ok(())
}

/// What happens to an item while it waits to be sent: Bob, at the far end of what Ann sees,
/// takes one, splits another and drops the first again.
#[tokio::test]
async fn an_item_that_changes_while_it_waits() -> Result<(), String> {
    let mut crowded = Crowded::new().await?;
    let crowd = crowded.crowd(Facet::Felucca, MEADOW, CROWD)?;
    let far = Point3D::new(MEADOW.x - 12, MEADOW.y - 12, 0);
    let there = GameCommand::Teleport {
        mobile: crowded.bob,
        facet: Facet::Felucca,
        to: far,
    };
    run(&mut crowded.state, there)?;
    crowded
        .goes_to(Facet::Felucca, Point3D::new(MEADOW.x + 5, MEADOW.y, 0))
        .await?;
    crowded.tick().await?;
    // The first of each row of 25 columns by 25 rows lies on Bob's tile.
    let (taken, split) = (crowd[0], crowd[625]);
    for item in [taken, split] {
        assert!(!crowded.screen.items.contains_key(&item), "it waits");
    }
    let about = |packets: &[ServerPacket], item: Serial| {
        packets.iter().any(|packet| match packet {
            ServerPacket::WorldItem { item: shown, .. } => shown.serial == item,
            ServerPacket::RemoveEntity { serial } => *serial == item,
            _ => false,
        })
    };

    crowded.bob_lifts(taken, 2).await;
    assert!(crowded.state.world.ground_item(taken).is_err(), "taken");
    while !crowded.state.filling.is_done() {
        let packets = crowded.tick().await?;
        assert!(!about(&packets, taken), "nothing about what is not there");
        if crowded.screen.items.len() > 2000 {
            break;
        }
    }
    crowded.bob_drops(taken).await?;
    assert!(about(&crowded.heard(), taken), "dropped: shown at once");
    crowded.bob_lifts(split, 1).await;
    crowded.settle().await?;
    assert!(crowded.screen.items.contains_key(&taken));
    Ok(())
}

/// A door that swings while it waits is shown, so it is taken away when she leaves.
#[tokio::test]
async fn a_door_that_swings_while_it_waits() -> Result<(), String> {
    let mut crowded = Crowded::new().await?;
    let door = &crate::doors::DOORS[0];
    let beside = Point3D::new(door.at.x + 17, door.at.y, 0);
    crowded.crowd(door.facet, beside, CROWD)?;
    let there = GameCommand::Teleport {
        mobile: crowded.bob,
        facet: door.facet,
        to: door.at,
    };
    run(&mut crowded.state, there)?;
    crowded.goes_to(door.facet, beside).await?;
    crowded.tick().await?;
    let shown = crate::doors::serial_of(0);
    assert!(!crowded.screen.items.contains_key(&shown), "it waits");
    crowded.state.use_door(BOB, 0).await;
    crowded.heard();
    assert!(crowded.screen.items.contains_key(&shown), "it swings");
    crowded.goes_to(Facet::Felucca, ELSEWHERE).await?;
    crowded.settle().await?;
    Ok(())
}

/// What Ann left behind and her client still draws: gone at once when Bob takes it, for it may
/// be shown to her elsewhere, and drawn anew when she is back before it was taken away.
#[tokio::test]
async fn an_item_that_changes_after_it_was_left_behind() -> Result<(), String> {
    let mut crowded = Crowded::new().await?;
    let crowd = crowded.crowd(Facet::Felucca, MEADOW, CROWD)?;
    let there = GameCommand::Teleport {
        mobile: crowded.bob,
        facet: Facet::Felucca,
        to: Point3D::new(MEADOW.x - 12, MEADOW.y - 12, 0),
    };
    run(&mut crowded.state, there)?;
    crowded.goes_to(Facet::Felucca, MEADOW).await?;
    crowded.settle().await?;
    crowded.goes_to(Facet::Felucca, ELSEWHERE).await?;
    crowded.tick().await?;
    // The last ones laid are the last taken away.
    let on_bobs_tile = usize::from(CROWD - 625);
    let (taken, split) = (crowd[on_bobs_tile], crowd[on_bobs_tile - 625]);
    assert!(crowded.screen.items.contains_key(&taken), "still drawn");
    crowded.bob_lifts(taken, 2).await;
    crowded.heard();
    assert!(!crowded.screen.items.contains_key(&taken), "gone at once");
    crowded.bob_drops(taken).await?;
    crowded.bob_lifts(split, 1).await;
    assert_eq!(crowded.screen.items.get(&split).map(|s| s.1), Some(2));
    crowded.goes_to(Facet::Felucca, MEADOW).await?;
    crowded.tick().await?;
    crowded.goes_to(Facet::Felucca, ELSEWHERE).await?;
    crowded.settle().await?;
    crowded.goes_to(Facet::Felucca, MEADOW).await?;
    crowded.settle().await?;
    Ok(())
}

/// Passing through: what was not sent yet is never sent, and only what was drawn is taken away.
#[tokio::test]
async fn moving_on_leaves_no_work_behind() -> Result<(), String> {
    let mut crowded = Crowded::new().await?;
    crowded.crowd(Facet::Felucca, MEADOW, CROWD)?;
    crowded.goes_to(Facet::Felucca, MEADOW).await?;
    crowded.tick().await?;
    crowded.tick().await?;
    assert_eq!(crowded.screen.items.len(), 2 * ITEMS_PER_TICK);
    crowded.goes_to(Facet::Felucca, ELSEWHERE).await?;
    let ticks = crowded.settle().await?;
    assert_eq!(ticks, 2, "as long as it was there");

    crowded.goes_to(Facet::Felucca, MEADOW).await?;
    crowded.state.handle_disconnect(ANN).await;
    assert!(crowded.state.filling.is_done(), "gone with its session");
    Ok(())
}

/// A mobile that arrives is shown on the tick it arrives, whatever is still to be sent.
#[tokio::test]
async fn mobiles_do_not_wait_for_items() -> Result<(), String> {
    let mut crowded = Crowded::new().await?;
    crowded.crowd(Facet::Felucca, MEADOW, CROWD)?;
    crowded.goes_to(Facet::Felucca, MEADOW).await?;
    crowded.tick().await?;
    crowded.state.config.spawn = (Facet::Felucca, MEADOW);
    enter(&mut crowded.state, SessionId(3), "Cid").await;
    let cid = crowded.state.session_to_serial[&SessionId(3)];
    let packets = crowded.tick().await?;
    assert!(!crowded.state.filling.is_done(), "items still wait");
    let shown = packets
        .iter()
        .any(|p| matches!(p, ServerPacket::MobileIncoming { serial, .. } if *serial == cid));
    assert!(shown);
    Ok(())
}
