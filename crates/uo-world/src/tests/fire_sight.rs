//! What a player sees of a fire (`fire_sight.rs`), by the packets its client gets.

use std::collections::BTreeSet;

use uo_data::rafdonia::{Beyond, Filling, WallSide};
use uo_ecsr::{Door, StimulusKind};
use uo_protocol::{EffectKind, TARGET_OBJECT, TargetFlags};

use super::city_fire::{Scene, in_a_house};
use super::floor1::ticks;
use super::law::{PLAZA, law_shard, spawn_player};
use super::portals::{ANN, BOB, enters, run, sent};
use super::*;
use crate::fire_sight::{FLAMES_ON_SCREEN, LINES_PER_TICK, PUFFS_AT_ONCE, ROUND};
use crate::targeting::{Picked, Purpose, TARGET_TIMEOUT_TICKS};

const HERE: Facet = Facet::Felucca;
const FLAME: u16 = 0x398C;
/// Two rounds: whatever changes by where a player stands is on its screen by then.
const SOON: u64 = 2 * ROUND + 1;

fn off((dx, dy): (i32, i32)) -> Point3D {
    let shifted = |from: u16, by: i32| u16::try_from(i32::from(from) + by).unwrap_or(0);
    Point3D::new(shifted(PLAZA.x, dx), shifted(PLAZA.y, dy), PLAZA.z)
}

/// The flames a client draws, as its packets put them there, and how many of those there were.
#[derive(Debug, Default)]
struct Drawn {
    flames: BTreeMap<Serial, Point3D>,
    packets: usize,
}

impl Drawn {
    fn read(&mut self, packets: &[(SessionId, ServerPacket)], of: SessionId) {
        for (_, packet) in packets.iter().filter(|(to, _)| *to == of) {
            match packet {
                ServerPacket::WorldItem { item, .. } if item.graphic == FLAME => {
                    assert_eq!((item.flags, item.amount), (0, 1), "nobody lifts it");
                    let twice = self.flames.insert(item.serial, item.pos);
                    assert_eq!(twice, None, "drawn already");
                    self.packets += 1;
                }
                ServerPacket::RemoveEntity { serial } => {
                    self.packets += usize::from(self.flames.remove(serial).is_some());
                }
                _ => {}
            }
        }
    }

    fn at(&self) -> Vec<Point3D> {
        self.flames.values().copied().collect()
    }
}

/// A chest that burns is ashes in two seconds, and sooner beside another: these stay whole.
fn feed(state: &mut ShardState, fires: &[(Point3D, Serial)]) -> Result<(), String> {
    for &(_, chest) in fires {
        let was = state.world.material_state(chest);
        let was = was.map_err(|e| e.to_string())?.ok_or("no matter")?;
        let whole = uo_ecsr::MaterialState {
            integrity: 180,
            temperature: 300,
            ..was
        };
        let fed = state.world.set_material_state(chest, whole);
        fed.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Ann on the plaza, on a shard that hides whom one does not see.
struct Street {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    ann: Serial,
    drawn: Drawn,
    /// Where it burns until [`Self::quench`].
    fires: Vec<(Point3D, Serial)>,
}

fn street() -> Result<Street, String> {
    let (mut state, rx) = law_shard(None, false)?;
    let ann = spawn_player(&mut state, 1, "Ann", ANN)?;
    state.config.field_of_view = true;
    let drawn = Drawn::default();
    Ok(Street {
        state,
        rx,
        ann,
        drawn,
        fires: Vec::new(),
    })
}

impl Street {
    fn light(&mut self, at: Point3D) -> Result<Serial, String> {
        let chest = GameCommand::SpawnItem {
            item_type: "oak_chest".to_string(),
            facet: HERE,
            at,
            amount: 1,
            hue: None,
        };
        let chest = run(&mut self.state, chest)?.ok_or("a chest")?;
        self.touch(chest, at, StimulusKind::Thermal)?;
        self.fires.push((at, chest));
        Ok(chest)
    }

    fn quench(&mut self, at: Point3D) -> Result<(), String> {
        let chest = self.chest(at)?;
        self.fires.retain(|&(there, _)| there != at);
        self.touch(chest, at, StimulusKind::Moisture)
    }

    /// The chest that burns at `at` now.
    fn chest(&self, at: Point3D) -> Result<Serial, String> {
        let mut fires = self.fires.iter();
        let fire = fires.find(|&&(there, _)| there == at);
        Ok(fire.ok_or("a fire")?.1)
    }

    fn burns(&self, item: Serial) -> bool {
        let state = self.state.world.material_state(item).ok().flatten();
        state.is_some_and(|it| it.ignited)
    }

    fn touch(&mut self, chest: Serial, at: Point3D, kind: StimulusKind) -> Result<(), String> {
        let touch = GameCommand::ApplyStimulus {
            facet: HERE,
            at,
            radius: 0,
            target: Some(chest),
            kind,
            intensity: 1_000,
            tick: self.state.tick,
        };
        run(&mut self.state, touch)?;
        assert_eq!(self.burns(chest), kind == StimulusKind::Thermal);
        Ok(())
    }

    fn go(&mut self, to: Point3D) -> Result<(), String> {
        let go = GameCommand::Teleport {
            mobile: self.ann,
            facet: HERE,
            to,
        };
        run(&mut self.state, go).map(|_| ())
    }

    /// What is on Ann's screen `count` ticks later.
    async fn after(&mut self, count: u64) -> Result<Vec<Point3D>, String> {
        for _ in 0..count {
            feed(&mut self.state, &self.fires)?;
            ticks(&mut self.state, 1).await;
        }
        self.drawn.read(&sent(&mut self.rx), ANN);
        Ok(self.drawn.at())
    }

    /// A shut door at `at`, on a field where nothing else hides anything.
    async fn door(&mut self, at: Point3D) -> Result<Serial, String> {
        self.state.config.doors = vec![Door {
            at,
            graphic: 0x06B3,
            aside: (0, -1),
        }];
        self.state.open_doors = None;
        self.state.hang_doors();
        ticks(&mut self.state, 1).await;
        let leaf = self.state.world.shut_door_at(HERE, at);
        leaf.ok_or_else(|| "a door".to_string())
    }
}

#[tokio::test]
async fn whoever_is_in_the_street_sees_a_chest_burn_and_go_out() -> Result<(), String> {
    let mut street = street()?;
    assert_eq!(street.after(SOON).await?, []);
    // Behind her: a fire is seen whichever way one looks.
    let looks = street.state.world.stance(street.ann).ok_or("Ann")?.2;
    let (dx, dy) = looks.delta();
    let behind = off((-10 * i32::from(dx), -10 * i32::from(dy)));
    street.light(behind)?;
    assert_eq!(street.after(SOON).await?, [behind]);
    let packets = street.drawn.packets;
    assert_eq!(street.after(3 * ROUND).await?, [behind]);
    assert_eq!(street.drawn.packets, packets, "once is enough");

    street.quench(behind)?;
    assert_eq!(street.after(6).await?, [], "it is out");
    Ok(())
}

#[tokio::test]
async fn whoever_arrives_in_the_middle_of_a_fire_is_shown_it() -> Result<(), String> {
    let mut street = street()?;
    street.go(off((100, 0)))?;
    street.light(off((5, 0)))?;
    assert_eq!(street.after(SOON).await?, [], "too far");
    street.go(PLAZA)?;
    assert_eq!(street.after(SOON).await?, [off((5, 0))]);
    // Out of range it goes at once, for the client drops what is that far.
    street.go(off((100, 0)))?;
    assert_eq!(street.after(1).await?, []);
    Ok(())
}

/// Nothing shows through a shut door, unless the shard shows people through it too.
#[tokio::test]
async fn a_shut_door_hides_a_fire() -> Result<(), String> {
    let mut street = street()?;
    let fire = off((6, 0));
    let leaf = street.door(off((3, 0))).await?;
    street.light(fire)?;
    assert_eq!(street.after(SOON).await?, []);
    for (open, shown) in [(true, vec![fire]), (false, vec![]), (true, vec![fire])] {
        run(&mut street.state, GameCommand::SetDoor { door: leaf, open })?;
        assert_eq!(street.after(SOON + ROUND).await?, shown, "open: {open}");
    }
    run(
        &mut street.state,
        GameCommand::SetDoor {
            door: leaf,
            open: false,
        },
    )?;
    assert_eq!(street.after(SOON + ROUND).await?, []);
    street.state.config.field_of_view = false;
    assert_eq!(street.after(SOON).await?, [fire]);
    Ok(())
}

/// Ann paces across the edge of a door's shadow at every tick for ten rounds.
#[tokio::test]
async fn a_flame_does_not_blink_at_the_edge_of_a_wall() -> Result<(), String> {
    let mut street = street()?;
    street.door(off((3, 0))).await?;
    street.light(off((6, 0)))?;
    street.go(off((0, 8)))?;
    assert_eq!(street.after(SOON).await?.len(), 1);
    let before = street.drawn.packets;
    for step in 0..10 * ROUND {
        let to = if step % 2 == 0 { (0, 0) } else { (0, 8) };
        street.go(off(to))?;
        street.after(1).await?;
    }
    let changes = street.drawn.packets - before;
    assert!(changes <= 10, "{changes} changes in ten rounds");
    Ok(())
}

/// Everything a client can do to a flame is as harmless as doing it to nothing.
#[tokio::test]
async fn a_flame_is_in_nobodys_way() -> Result<(), String> {
    let mut street = street()?;
    let fire = off((1, 0));
    street.light(fire)?;
    street.after(SOON).await?;
    let (&flame, _) = street.drawn.flames.first_key_value().ok_or("a flame")?;
    assert!(!street.state.world.contains(flame));

    let census = street.state.world.snapshot();
    let mut lift = vec![0x07];
    lift.extend(flame.0.to_be_bytes());
    lift.extend(1u16.to_be_bytes());
    let unknown = |packet_id, raw| ClientPacket::Unknown { packet_id, raw };
    let deeds = [
        ClientPacket::SingleClick { serial: flame },
        ClientPacket::DoubleClick {
            serial: flame,
            paperdoll: false,
        },
        ClientPacket::MenuRequest { serial: flame },
        ClientPacket::PropertiesRequest(vec![flame]),
        ClientPacket::AttackRequest { serial: flame },
        unknown(0x07, lift),
    ];
    let version = uo_types::ClientVersion::new(7, 0, 18, 0);
    let mut answers = Vec::new();
    for deed in deeds {
        street.state.handle_packet(ANN, version, deed).await;
        answers.push(sent(&mut street.rx));
    }
    let told: Vec<usize> = answers.iter().map(Vec::len).collect();
    assert_eq!(told, [0, 0, 0, 1, 1, 2], "{answers:?}");
    // It stays on the screen, also where the client had it on the cursor already.
    let [(_, refused), (_, shown)] = &answers[5][..] else {
        return Err("a lift is answered twice".to_string());
    };
    assert!(matches!(refused, ServerPacket::LiftReject { .. }));
    assert!(
        matches!(shown, ServerPacket::WorldItem { item, .. } if (item.serial, item.pos) == (flame, fire))
    );
    assert_eq!(street.state.world.snapshot().entities, census.entities);

    let chest = street.chest(fire)?;
    // A target on it is one on what burns there, and then on the spot.
    let aimed = |street: &Street, ground| {
        let picked = Picked::Object(flame);
        street.state.behind_the_flame(picked, ground)
    };
    assert_eq!(aimed(&street, true), Picked::Object(chest));
    assert_eq!(aimed(&street, false), Picked::Object(chest));
    street.quench(fire)?;
    street.after(6).await?;
    let spot = Picked::Ground {
        pos: fire,
        graphic: 0,
    };
    assert_eq!(aimed(&street, true), spot, "a cursor may still name it");
    assert_eq!(aimed(&street, false), Picked::Object(flame));
    street.after(TARGET_TIMEOUT_TICKS + 10).await?;
    assert_eq!(aimed(&street, true), Picked::Object(flame));
    Ok(())
}

/// By the packet: Ann scrutinizes the flame, and is told of the chest.
#[tokio::test]
async fn a_target_on_a_flame_reaches_what_burns() -> Result<(), String> {
    let mut street = street()?;
    street.light(off((1, 0)))?;
    street.after(SOON).await?;
    let chest = street.chest(off((1, 0)))?;
    let (&flame, &at) = street.drawn.flames.first_key_value().ok_or("a flame")?;
    let mut told = Vec::new();
    for serial in [chest, flame] {
        let purpose = Purpose::Scrutinize;
        let flags = TargetFlags::Neutral;
        street.state.ask_target(ANN, purpose, flags, false).await;
        let cursor = super::physical_verbs::last_cursor(&sent(&mut street.rx), ANN);
        let answer = ClientPacket::TargetResponse {
            cursor_type: TARGET_OBJECT,
            cursor,
            flags: 0,
            serial,
            x: at.x,
            y: at.y,
            z: at.z,
            graphic: FLAME,
        };
        street.state.handle_target_response(ANN, answer).await;
        told.push(format!("{:?}", sent(&mut street.rx)));
    }
    assert_ne!(told[0], "[]");
    assert_eq!(told[0], told[1]);
    Ok(())
}

/// Where the puffs of smoke in `packets` rise for `of`.
fn puffs(packets: &[(SessionId, ServerPacket)], of: SessionId) -> Vec<Point3D> {
    let to_them = packets.iter().filter(|(to, _)| *to == of);
    let puffs = to_them.filter_map(|(_, packet)| match packet {
        ServerPacket::GraphicalEffect(it) if it.item_id == 0x3728 => {
            assert_eq!(it.kind, EffectKind::FixedPos);
            Some(it.from)
        }
        _ => None,
    });
    puffs.collect()
}

/// A room of a stone house with a door to the street: the door, the tile before it and one within.
fn front_door(scene: &Scene) -> Result<(usize, [Point3D; 3]), String> {
    let island = scene.state.config.rafdonia.clone().ok_or("an island")?;
    let land = scene.state.config.terrain.clone().ok_or("a land")?;
    let clear = |(x, y): (u16, u16)| land.rest_z(HERE, x, y, 0).ok().flatten() == Some(0);
    let homes = island.buildings().iter().enumerate();
    for (nth, home) in homes.filter(|(_, it)| it.kind.is_home()) {
        let walls = home.plan.walls.iter();
        for wall in walls.filter(|it| it.beyond == Beyond::Outdoors) {
            let mut doors = wall.openings.iter();
            let Some(door) = doors.find(|it| it.filling == Filling::Door) else {
                continue;
            };
            let (x, y) = door.from;
            let (out, within) = match wall.side {
                WallSide::North => ((x, y - 3), (x, y + 2)),
                WallSide::South => ((x, y + 3), (x, y - 2)),
                WallSide::West => ((x - 3, y), (x + 2, y)),
                WallSide::East => ((x + 3, y), (x - 2, y)),
            };
            if clear(out) && clear(within) && home.plan.room_at(within.0, within.1).is_some() {
                let at = |(x, y)| Point3D::new(x, y, 0);
                return Ok((nth, [at((x, y)), at(out), at(within)]));
            }
        }
    }
    Err("no house has a front door".to_string())
}

#[tokio::test]
async fn smoke_comes_out_of_an_open_front_door() -> Result<(), String> {
    let mut scene = in_a_house(false, 2).await?;
    let island = scene.state.config.rafdonia.clone().ok_or("an island")?;
    scene.state.config.field_of_view = true;
    scene.state.config.doors = crate::doors::of_the_city(&island);
    scene.state.open_doors = None;
    let (_, [door, out, within]) = front_door(&scene)?;
    for mobile in [scene.ann, scene.state.session_to_serial[&BOB]] {
        let go = GameCommand::Teleport {
            mobile,
            facet: HERE,
            to: out,
        };
        run(&mut scene.state, go)?;
    }
    ticks(&mut scene.state, 1).await;
    let leaf = scene.state.world.shut_door_at(HERE, door).ok_or("a leaf")?;
    let mut fires = Vec::new();
    for _ in 0..4 {
        fires.push((within, scene.light(within)?));
    }
    let mut drawn = Drawn::default();
    for _ in 0..SOON {
        feed(&mut scene.state, &fires)?;
        ticks(&mut scene.state, 1).await;
    }
    let packets = sent(&mut scene.rx);
    drawn.read(&packets, ANN);
    assert_eq!(drawn.at(), [], "the door is shut");
    assert_eq!(puffs(&packets, ANN), []);

    let open = GameCommand::SetDoor {
        door: leaf,
        open: true,
    };
    run(&mut scene.state, open)?;
    let mut rose = Vec::new();
    for _ in 0..4 * ROUND {
        feed(&mut scene.state, &fires)?;
        ticks(&mut scene.state, 1).await;
        let packets = sent(&mut scene.rx);
        drawn.read(&packets, ANN);
        rose.extend(puffs(&packets, ANN));
    }
    assert_eq!(drawn.at(), [within]);
    assert!((1..=3).contains(&rose.len()), "every 2 s: {rose:?}");
    assert!(rose.iter().all(|&it| it == door), "{rose:?}, not {door:?}");
    Ok(())
}

/// A wall that fell lets smoke out where it stood.
#[tokio::test]
async fn smoke_comes_out_where_a_wall_fell() -> Result<(), String> {
    let mut scene = in_a_house(true, 2).await?;
    scene.light(scene.hearth)?;
    scene.light(scene.hearth)?;
    let mut rose = Vec::new();
    for _ in 0..260 {
        ticks(&mut scene.state, 1).await;
        rose.extend(puffs(&sent(&mut scene.rx), ANN));
    }
    let down = scene.state.breaches.as_ref().ok_or("no wall fell")?;
    let holes = rose
        .iter()
        .filter(|at| down.contains_key(&(at.x, at.y, at.z)));
    assert!(holes.count() > 0, "{rose:?} and {:?}", down.keys());
    Ok(())
}

/// Twenty houses burn and twenty players look on. By counts, for time is another machine's matter:
/// no tick sends or looks more than it may, and nobody waits more than two rounds for a first flame.
#[tokio::test]
async fn a_street_in_flames_costs_no_more_than_its_share() -> Result<(), String> {
    const MANY: usize = 20;
    let mut scene = in_a_house(true, 2).await?;
    let island = scene.state.config.rafdonia.clone().ok_or("an island")?;
    let land = scene.state.config.terrain.clone().ok_or("a land")?;
    scene.state.config.field_of_view = true;
    let clear = |x, y| land.rest_z(HERE, x, y, 0).ok().flatten() == Some(0);
    let mut homes: Vec<Vec<Point3D>> = Vec::new();
    for home in island.buildings() {
        let mut hearths: Vec<Point3D> = Vec::new();
        for &[west, north, east, south] in home.plan.rooms.iter().flat_map(|it| &it.floor) {
            for (x, y) in (north..=south).flat_map(|y| (west..=east).map(move |x| (x, y))) {
                let at = Point3D::new(x, y, 0);
                // No chest warms another.
                let apart = hearths.iter().all(|it| it.chebyshev_distance(at) > 1);
                if hearths.len() < 3 && apart && clear(x, y) {
                    hearths.push(at);
                }
            }
        }
        homes.push(hearths);
    }
    homes.retain(|it| it.len() == 3);
    homes.sort_by_key(|it| it[0].chebyshev_distance(scene.hearth));
    homes.truncate(MANY);
    assert_eq!(homes.len(), MANY);
    let mut fires = Vec::new();
    for &hearth in homes.iter().flatten() {
        fires.push((hearth, scene.light(hearth)?));
    }
    let mut sessions = vec![ANN, BOB];
    for nth in 3..=u64::try_from(MANY).unwrap_or(0) {
        let session = SessionId(nth);
        enters(&mut scene.state, session, &format!("Player {nth}"))?;
        sessions.push(session);
    }
    for (session, home) in sessions.iter().zip(&homes) {
        let mobile = scene.state.session_to_serial[session];
        let go = GameCommand::Teleport {
            mobile,
            facet: HERE,
            to: home[0],
        };
        run(&mut scene.state, go)?;
        sent(&mut scene.rx);
    }

    let mut screens: BTreeMap<SessionId, Drawn> = BTreeMap::new();
    let mut lines = scene.state.metrics.fire_sight_lines;
    let mut most = 0;
    let mut arrived = BTreeSet::new();
    for tick in 0..6 * ROUND {
        feed(&mut scene.state, &fires)?;
        ticks(&mut scene.state, 1).await;
        let now = scene.state.metrics.fire_sight_lines;
        most = most.max(now - lines);
        lines = now;
        let packets = sent(&mut scene.rx);
        for &session in &sessions {
            let screen = screens.entry(session).or_default();
            screen.read(&packets, session);
            assert!(screen.flames.len() <= FLAMES_ON_SCREEN);
            assert!(puffs(&packets, session).len() <= PUFFS_AT_ONCE);
            if !screen.flames.is_empty() && arrived.insert(session) {
                assert!(tick <= SOON, "{session:?} waited {tick} ticks");
            }
        }
    }
    assert!(most > 0 && most <= u64::try_from(LINES_PER_TICK).unwrap_or(0));
    assert_eq!(arrived.len(), MANY, "each stands by a fire");
    Ok(())
}

/// More flames than a screen takes, in the open: the nearest are on it.
#[tokio::test]
async fn a_screen_has_the_nearest_flames_and_no_more() -> Result<(), String> {
    let mut street = street()?;
    let mut fires = Vec::new();
    for dx in 1..=10 {
        for dy in -2..=2 {
            fires.push(off((3 * dx, 3 * dy)));
        }
    }
    for &at in &fires {
        street.light(at)?;
    }
    let shown = street.after(SOON).await?;
    assert_eq!(shown.len(), FLAMES_ON_SCREEN);
    let away = |at: &Point3D| at.chebyshev_distance(PLAZA);
    let farthest = shown.iter().map(away).max();
    fires.retain(|it| !shown.contains(it));
    assert!(fires.iter().map(away).min() >= farthest);
    Ok(())
}
