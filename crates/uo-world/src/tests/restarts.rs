//! What a restart leaves an explorer (RFC-0008, RFC-0033 §2, §3 and §6): the shard is stopped and
//! started again in every phase of the Labyrinth's cycle, once by a crash and once as an
//! operator stops it, and whoever comes back has its charges, its rest, its essences, what it
//! carries and its place. What was logged up to each stop replays with no divergence.

use std::path::{Path, PathBuf};

use uo_data::RafdoniaTerrain;
use uo_ecsr::{AbsorbedEssence, CycleEntry, Downed, ExplorerProgress, LabyrinthCycle, PortalKind};

use super::floor1_shape::replays;
use super::portals::{run, sent};
use super::*;
use crate::floor1::{FLOOR1_HOME, MAGIC_STONE};
use crate::inn_temple::INN_REST_TICKS;
use crate::plaza::play_rafdonia_plaza;
use crate::wilds;

const ME: SessionId = SessionId(1);
const ACCOUNT: u64 = 7;

/// How the shard goes down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// It dies between two ticks: nobody is logged out, nothing is saved but the op-log.
    Crash,
    /// It is told to stop: everyone is logged out and the world is saved.
    Shutdown,
}

/// What an explorer must find again. A rest and hits go on by themselves, so they are looked at
/// apart.
#[derive(Debug, PartialEq)]
struct Kept {
    place: (Facet, Point3D),
    /// Its knockout charges are here, with its level, experience and soul power.
    progress: ExplorerProgress,
    essences: Vec<(Serial, AbsorbedEssence)>,
    /// What lies in its backpack: serial, graphic and units.
    pack: Vec<(Serial, u16, u16)>,
    entry: Option<CycleEntry>,
    downed: Option<Downed>,
    cycle: Option<LabyrinthCycle>,
}

/// An explorer and the shard it plays on.
struct Life {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    me: Serial,
    config: ShardConfig,
    opened: Arc<ClientData>,
    path: PathBuf,
    /// Everything it was told since the shard last started.
    told: Vec<String>,
}

/// The shard on the database at `path`, as `spawn_shard` boots it.
fn boot(
    path: &Path,
    config: &ShardConfig,
) -> Result<(ShardState, mpsc::Receiver<NetCommand>), String> {
    let (mut db, recovery) =
        open_db(Some(path), TimelineStart::default()).map_err(|e| e.to_string())?;
    let (world, tick) =
        build_world(db.as_mut(), recovery.as_ref(), Some(path)).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel(1 << 16);
    let mut state = ShardState::new(
        config.clone(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence { db, world, tick },
    );
    state.log_out_characters();
    Ok((state, rx))
}

impl Life {
    /// Ann, straight from the creation screen, on Rafdonia's plaza as the first cycle opens.
    async fn new(path: &Path) -> Result<Self, String> {
        // Gold, magic stones and bandages.
        let bare = bare_land(&[], &[0x0EED, 0x0F10, 0x0E21])?;
        let (width, height) = Facet::Felucca.dimensions();
        let island = RafdoniaTerrain::new(42, width, height).map_err(|e| e.to_string())?;
        let island = Arc::new(island);
        let first = crate::floor1::map(&crate::Content::test_embedded().plans, 42)
            .map_err(|e| e.to_string())?;
        let second = wilds::embedded().map(42).map_err(|e| e.to_string())?;
        let land = bare
            .with_land(Facet::Trammel, Arc::new(first))
            .and_then(|land| land.with_land(Facet::Ilshenar, Arc::new(second)))
            .and_then(|land| land.with_land(Facet::Felucca, island.clone()));
        let opened = Arc::new(land.map_err(|e| e.to_string())?);
        let plaza = island.plaza();
        let mut config = ShardConfig {
            spawn: (Facet::Felucca, plaza),
            terrain: Some(Arc::clone(&opened)),
            live_map: true,
            ..ShardConfig::default()
        };
        play_rafdonia_plaza(&mut config, plaza);

        let (state, rx) = boot(path, &config)?;
        let mut new = Self {
            state,
            rx,
            me: Serial::ZERO,
            config,
            opened,
            path: path.to_path_buf(),
            told: Vec::new(),
        };
        new.connect();
        new.act(ClientPacket::CreateCharacter(creation("Ann")), 2)
            .await;
        new.me = *new.state.session_to_serial.get(&ME).ok_or("no explorer")?;
        Ok(new)
    }

    /// The login before the character list is `session.rs`'s to test.
    fn connect(&mut self) {
        self.state.sessions.entry(ME).or_default().account = Some(ACCOUNT);
        self.state.online_accounts.insert(ACCOUNT, ME);
    }

    async fn act(&mut self, packet: ClientPacket, ticks: u64) {
        self.state.enqueue(NetEvent::Packet {
            session: ME,
            client_version: ClientVersion::DEFAULT_CLASSIC_UO,
            packet,
        });
        self.wait(ticks).await;
    }

    async fn wait(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.state.run_tick(0.05).await;
            for (_, packet) in sent(&mut self.rx) {
                if let ServerPacket::UnicodeMessage { text, .. } = packet {
                    self.told.push(text);
                }
            }
        }
    }

    /// The clock leaps, as `hurry.rs` makes it, so that tick `at` runs next.
    async fn leap(&mut self, at: u64) {
        self.state.tick = at - 1;
        self.wait(2).await;
    }

    fn run(&mut self, command: GameCommand) -> Result<Option<Serial>, String> {
        run(&mut self.state, command)
    }

    fn kept(&self) -> Result<Kept, String> {
        let (world, me) = (&self.state.world, self.me);
        let seen = world.mobile_snapshot(me).map_err(|e| e.to_string())?;
        let pack = self.state.worn_backpack(me).ok_or("no pack")?;
        let inside = world.items_in_container(pack).map_err(|e| e.to_string())?;
        let mut lying = Vec::new();
        for item in inside {
            let stack = world.item_stack(item).map_err(|e| e.to_string())?;
            lying.push((item, stack.graphic, stack.amount));
        }
        lying.sort_unstable();
        Ok(Kept {
            place: (seen.facet, seen.pos),
            progress: world.explorer_progress(me).map_err(|e| e.to_string())?,
            essences: world.held_essences(me).map_err(|e| e.to_string())?,
            pack: lying,
            entry: world.cycle_entry(me),
            downed: world.downed(me),
            cycle: world.active_cycle().map(|(_, cycle)| cycle),
        })
    }

    fn charges(&self) -> Result<u8, String> {
        Ok(self.kept()?.progress.knockout_charges)
    }

    /// Ticks rested so far, as of the next tick.
    fn rested(&self) -> Option<u64> {
        let rest = self.state.world.inn_rest(self.me)?;
        Some(rest.rested_by(self.state.tick + 1))
    }

    /// The shard goes down and comes up again; a little later Ann's player is back.
    async fn stop(&mut self, stop: Stop) -> Result<(), String> {
        replays(&self.state, &self.opened, 1)?;
        if stop == Stop::Shutdown {
            // As the loop does it.
            assert_eq!(self.state.log_out_characters(), 1);
            self.state.run_tick(0.05).await;
            assert!(self.state.save_world());
        }
        let was = self.state.tick;
        // Closes the database, and saves nothing.
        self.state.db = None;
        (self.state, self.rx) = boot(&self.path, &self.config)?;
        self.told.clear();
        let lost = was - self.state.tick;
        assert!(lost <= 1, "{stop:?}: the clock went back {lost} ticks");
        self.wait(20).await;
        self.connect();
        let back = ClientPacket::LoginCharacter {
            name: "Ann".to_string(),
            client_flags: 0,
            slot: 0,
            client_ip: 0,
        };
        self.act(back, 1).await;
        assert_eq!(self.state.session_to_serial.get(&ME), Some(&self.me));
        Ok(())
    }

    /// Both ways to go down, one after the other, leave Ann as she was `doing` that.
    async fn stops(&mut self, doing: &str) -> Result<(), String> {
        for stop in [Stop::Crash, Stop::Shutdown] {
            let before = self.kept()?;
            self.stop(stop).await?;
            assert_eq!(self.kept()?, before, "{stop:?} {doing}");
        }
        Ok(())
    }

    /// Takes the first open portal of `kind`, which leads to `to`.
    fn enter(&mut self, kind: PortalKind, to: Point3D) -> Result<(), String> {
        let gates = self.state.world.portal_gates().into_iter();
        let mut gates = gates.filter(|(_, gate)| gate.kind == kind && gate.open);
        let (portal, _) = gates.next().ok_or_else(|| format!("no open {kind:?}"))?;
        self.run(GameCommand::Labyrinth(LabyrinthCmd::EnterPortal {
            mobile: self.me,
            portal,
            dest_pos: to,
        }))?;
        Ok(())
    }

    /// Forty magic stones in the pack and an essence absorbed.
    fn equip(&mut self) -> Result<(), String> {
        assert!(self.state.ensure_builtin_type(MAGIC_STONE));
        let container = self.state.worn_backpack(self.me).ok_or("no pack")?;
        self.run(GameCommand::SpawnItemIn {
            item_type: MAGIC_STONE.to_string(),
            container,
            at: Point3D::new(60, 80, 0),
            amount: 40,
            hue: None,
        })?;
        let prefab = "Essence_Ghoul_Black".to_string();
        self.run(GameCommand::DefineEssence {
            name: prefab.clone(),
            props: uo_ecsr::EssenceProps {
                grade: 9,
                color: uo_ecsr::EssenceColor::Black,
                is_guardian: false,
                passive_id: 7,
                active_ids: [21, 0, 0, 0],
                soul_cost: 5,
            },
            graphic: 0x1F19,
            hue: 0x0455,
        })?;
        let (facet, pos) = self.kept()?.place;
        let expires_tick = self.state.tick + 1_000;
        let essence = self.run(GameCommand::SpawnEssenceDrop {
            prefab,
            facet,
            pos,
            expires_tick,
        })?;
        self.run(GameCommand::AbsorbEssence {
            explorer: self.me,
            essence: essence.ok_or("an essence")?,
        })?;
        Ok(())
    }
}

#[tokio::test]
async fn a_restart_in_any_phase_of_the_cycle_takes_nothing_from_an_explorer() -> Result<(), String>
{
    let (dir, path) = temp_db("restarts")?;
    let mut ann = Life::new(&path).await?;
    let me = ann.me;
    ann.equip()?;
    ann.wait(1).await;
    let born = ann.kept()?;
    let start = born.cycle.as_ref().ok_or("a cycle")?.start_tick;
    assert_eq!((born.essences.len(), ann.charges()?), (1, 3));
    ann.stops("on the plaza, with the Blue portal open").await?;

    // On the first floor, and knocked out there.
    ann.enter(PortalKind::Blue, FLOOR1_HOME)?;
    ann.wait(1).await;
    assert!(ann.kept()?.entry.is_some(), "she is in the cycle");
    ann.stops("on the first floor").await?;
    let wake_tick = ann.state.tick + uo_ecsr::DOWNED_TICKS;
    ann.run(GameCommand::Combat(CombatCmd::KnockoutMobile {
        mobile: me,
        attacker: None,
        wake_tick,
    }))?;
    ann.wait(1).await;
    ann.stops("knocked out on the first floor").await?;
    assert_eq!(ann.charges()?, 2, "the fall cost one charge, once");
    ann.wait(wake_tick - ann.state.tick - 1).await;
    assert!(ann.kept()?.downed.is_some(), "she sleeps as long as ever");
    ann.wait(2).await;
    assert_eq!(ann.kept()?.downed, None, "and wakes");

    // A pile on her cursor as the shard goes down is in her pack again.
    let before = ann.kept()?;
    let stones = before.pack.iter().find(|&&(_, _, units)| units == 40);
    let (stones, ..) = *stones.ok_or("the stones")?;
    for stop in [Stop::Crash, Stop::Shutdown] {
        ann.run(GameCommand::LiftItem {
            mobile: me,
            item: stones,
            amount: None,
        })?;
        ann.wait(1).await;
        assert_eq!(ann.state.world.held_item(me), Some(stones));
        ann.stop(stop).await?;
        assert_eq!(
            ann.kept()?.pack,
            before.pack,
            "{stop:?} with a pile in hand"
        );
    }

    // On the second floor, while the first is open and after it closed.
    ann.leap(start + uo_ecsr::DESCENT_OPENS_TICKS).await;
    let landing = wilds::embedded().landings().next().ok_or("a landing")?;
    ann.enter(PortalKind::Descent, landing)?;
    ann.wait(1).await;
    ann.stops("on the second floor").await?;
    ann.leap(start + uo_ecsr::FLOOR1_EXPULSION_TICKS).await;
    let below = ann.kept()?;
    let next = below.cycle.as_ref().ok_or("the next cycle")?.cycle_id;
    assert_eq!((below.place.0, next), (Facet::Ilshenar, 2));
    ann.stops("on the second floor, with the next cycle open")
        .await?;

    // Cast back.
    ann.leap(start + uo_ecsr::FLOOR2_EXPULSION_TICKS).await;
    assert_eq!(ann.kept()?.place.0, Facet::Felucca, "back on the plaza");
    ann.stops("cast back to the plaza").await?;
    let back = ann.kept()?;
    assert_eq!(back.essences, born.essences);
    assert_eq!(back.pack, born.pack);

    rests(&mut ann).await?;
    assert_eq!(ann.charges()?, 3, "as she was born");
    replays(&ann.state, &ann.opened, 1)?;
    drop(ann);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// Ann takes the two hours of a rest at the inn, with the shard going down twice in between: they
/// are two hours still, no more and no fewer.
async fn rests(ann: &mut Life) -> Result<(), String> {
    let me = ann.me;
    let mut npcs = ann.config.npcs.iter();
    let inn = npcs.find(|npc| npc.role == Some(NpcRole::Innkeeper));
    let (facet, to) = inn.map(|npc| (npc.facet, npc.home)).ok_or("an inn")?;
    ann.run(GameCommand::Teleport {
        mobile: me,
        facet,
        to: Point3D::new(to.x, to.y + 1, to.z),
    })?;
    let rest = |text: &str| ClientPacket::UnicodeSpeechRequest {
        speech_type: 0,
        hue: 0,
        font: 3,
        lang: "ENU".to_string(),
        keywords: Vec::new(),
        text: text.to_string(),
    };
    ann.act(rest("rest"), 1).await;
    let mut rested = ann.rested().ok_or("no rest began")?;
    for stop in [Stop::Crash, Stop::Shutdown] {
        ann.leap(ann.state.tick + INN_REST_TICKS / 3).await;
        rested += INN_REST_TICKS / 3 + 1;
        assert_eq!(ann.rested(), Some(rested));
        let before = ann.kept()?;
        ann.stop(stop).await?;
        assert_eq!(ann.kept()?, before, "{stop:?} at the inn");
        let now = ann.rested().ok_or("the rest is lost")?;
        assert!(
            (rested..=rested + 3).contains(&now),
            "{stop:?}: {rested} ticks rested before, {now} after; time away is no rest"
        );
        rested = now;
        assert!(
            ann.told
                .iter()
                .any(|text| text.starts_with("You go on with your rest: ")),
            "{:?}",
            ann.told
        );
    }
    ann.act(rest("rest"), 1).await;
    rested += 1;
    assert_eq!(
        ann.rested(),
        Some(rested),
        "asking again starts nothing over"
    );
    // One tick short, then done.
    ann.leap(ann.state.tick + INN_REST_TICKS - rested - 2).await;
    assert_eq!(ann.charges()?, 2, "not yet: {:?}", ann.rested());
    ann.wait(4).await;
    assert_eq!((ann.charges()?, ann.rested()), (3, None), "rested");
    assert!(
        ann.told
            .iter()
            .any(|text| text.starts_with("You wake rested"))
    );
    Ok(())
}
