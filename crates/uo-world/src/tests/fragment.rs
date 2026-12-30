//! The fragment stone that reads the past (RFC-0033 §3.2).

use uo_db::{LoggedCommand, LoggedOp};
use uo_ecsr::DropTarget;

use super::portals::ANN;
use super::windows::Screen;
use super::*;
use crate::fragment::{Past, Spot};
use crate::sheets::{BACK, ON};
use crate::state::ShardEvent;
use crate::windows::Window;
use uo_protocol::UiEvent;

/// A shard on a database of its own, where the explorer Ann carries a fragment stone. The
/// directory goes away with it.
struct Reader {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    session: SessionId,
    ann: Serial,
    stone: Serial,
    dir: std::path::PathBuf,
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Reader {
    async fn new(name: &str) -> Result<Self, String> {
        let (dir, path) = temp_db(&format!("fragment-{name}"))?;
        let mut db = WorldDb::open(&path).map_err(|e| e.to_string())?;
        let (world, tick) =
            build_world(Some(&mut db), None, Some(&path)).map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::channel(65_536);
        let mut state = ShardState::new(
            ShardConfig {
                explorers: true,
                starter_horse: false,
                db_path: Some(path),
                ..ShardConfig::default()
            },
            SocketAddr::from(([127, 0, 0, 1], 2593)),
            Ipv4Addr::LOCALHOST,
            tx,
            Persistence {
                db: Some(db),
                world,
                tick,
            },
        );
        let session = ANN;
        state.sessions.entry(session).or_default().account = Some(7);
        state
            .handle_create_character(session, creation("Ann"))
            .await;
        let ann = *state
            .session_to_serial
            .get(&session)
            .ok_or("Ann is in the world")?;
        let pack = state.worn_backpack(ann).ok_or("a backpack")?;
        let stone = state
            .world
            .items_in_container(pack)
            .unwrap_or_default()
            .into_iter()
            .find(|&item| state.world.fragment_stone(item).is_some())
            .ok_or("a new explorer carries a fragment stone")?;
        Ok(Self {
            state,
            rx,
            session,
            ann,
            stone,
            dir,
        })
    }

    fn apply(&mut self, command: GameCommand) -> Result<Option<Serial>, String> {
        let shown = format!("{command:?}");
        self.state
            .apply_command(command)
            .map_err(|e| format!("{shown}: {e:?}"))
    }

    /// Another player's character, standing at `pos` in `facet`.
    fn person(&mut self, name: &str, facet: Facet, pos: Point3D) -> Result<Serial, String> {
        let account = 100 + self.state.world.snapshot().entities.len() as u64;
        let person = self
            .apply(GameCommand::CreateCharacter {
                account,
                slot: 0,
                name: name.to_string(),
                look: None,
            })?
            .ok_or("a character")?;
        self.put(person, facet, pos)?;
        Ok(person)
    }

    fn put(&mut self, mobile: Serial, facet: Facet, pos: Point3D) -> Result<(), String> {
        self.state
            .world
            .set_mobile_position(mobile, facet, pos)
            .map_err(|e| e.to_string())
    }

    fn here(&self) -> Result<(Facet, Point3D), String> {
        let me = self
            .state
            .world
            .mobile_snapshot(self.ann)
            .map_err(|e| e.to_string())?;
        Ok((me.facet, me.pos))
    }

    /// Ann, a bag in her pack, a trinket in the bag, and the pack.
    fn bag_and_trinket(&mut self) -> Result<(Serial, Serial, Serial, Serial), String> {
        let pack = self.state.worn_backpack(self.ann).ok_or("a backpack")?;
        let world = &mut self.state.world;
        let mut inside = |name: &str, graphic, container| {
            let item = world.spawn_item(name, None, Some(graphic));
            let item = item.map_err(|e| e.to_string())?;
            let put = world.put_in_container(item, container);
            put.map(|()| item).map_err(|e| e.to_string())
        };
        let bag = inside("a bag", 0x0E76, pack)?;
        let trinket = inside("a trinket", 0x0F10, bag)?;
        Ok((self.ann, bag, trinket, pack))
    }

    fn hide(&mut self, mobile: Serial, stealth_steps: u16) -> Result<(), String> {
        self.apply(GameCommand::Hide {
            mobile,
            stealth_steps,
        })
        .map(|_| ())
    }

    /// Makes the stone reach back over the next ticks only: what came before is out of it.
    async fn forget(&mut self, ticks: u64) -> Result<(), String> {
        self.apply(GameCommand::ChargeFragmentStone {
            item: self.stone,
            charges: 3,
            lookback_ticks: ticks,
        })?;
        // One more, for the running tick, which has not been logged yet.
        for _ in 0..=ticks {
            self.state.run_tick(0.05).await;
        }
        Ok(())
    }

    fn said(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        while let Ok(command) = self.rx.try_recv() {
            if let NetCommand::Send {
                session: to,
                packet: ServerPacket::UnicodeMessage { text, .. },
            } = command
                && to == self.session
            {
                lines.push(text);
            }
        }
        lines
    }

    /// Asks the stone, and returns its reading of the log before anyone is shown it.
    async fn ask(&mut self) -> Result<crate::fragment::Reading, String> {
        self.state
            .handle_double_click(self.session, self.stone, false)
            .await;
        self.state.run_tick(0.05).await;
        let reading = self.state.readings.done_rx.recv().await;
        reading.ok_or_else(|| "a reading".to_string())
    }

    /// Shows `reading` in the next tick and returns what Ann is told, without when.
    async fn show(&mut self, reading: crate::fragment::Reading) -> Vec<String> {
        let _ = self.said();
        self.state
            .push_event(ShardEvent::Reading(Box::new(reading)));
        self.state.run_tick(0.05).await;
        let said = self.said().into_iter();
        said.map(|line| line.rsplit("] ").next().unwrap_or_default().to_string())
            .collect()
    }

    /// Reads the stone and returns what Ann is told, without when.
    async fn read(&mut self) -> Result<Vec<String>, String> {
        let _ = self.said();
        self.state
            .handle_double_click(self.session, self.stone, false)
            .await;
        // Asked before the tick starts it: afterwards, a thread that already sent its reading may
        // still be winding down, and would pass for one to wait for.
        let asked = self.state.readings.asked();
        self.state.run_tick(0.05).await;
        if asked {
            let reading = self.state.readings.done_rx.recv().await;
            self.state
                .push_event(ShardEvent::Reading(Box::new(reading.ok_or("a reading")?)));
            self.state.run_tick(0.05).await;
        }
        Ok(self
            .said()
            .into_iter()
            .map(|line| line.rsplit("] ").next().unwrap_or_default().to_string())
            .collect())
    }
}

/// `mobile` picks `item` up.
const fn lift(mobile: Serial, item: Serial) -> GameCommand {
    GameCommand::LiftItem {
        mobile,
        item,
        amount: None,
    }
}

/// `mobile` puts `item` into `container`.
const fn drop_in(mobile: Serial, item: Serial, container: Serial) -> GameCommand {
    GameCommand::DropItem {
        mobile,
        item,
        target: DropTarget::Container {
            container,
            pos: None,
        },
    }
}

const SHOWN: &str = "The stone shows what happened here:";
const NOTHING: &str = "The stone shows nothing of note here.";

/// A new explorer finds a fragment stone in its pack. Reading it spends a charge through a
/// logged `InspectFragmentStone` and shows what the op-log holds about the tiles around the
/// reader: someone who hid next to it is seen, someone who hid after walking far off is not.
/// A spent stone shows nothing.
#[tokio::test]
async fn a_fragment_stone_shows_what_happened_nearby() -> Result<(), String> {
    let mut r = Reader::new("nearby").await?;
    let stone = r.stone;
    let charges = |r: &Reader| r.state.world.fragment_stone(stone).map(|s| s.charges);
    assert_eq!(charges(&r), Some(crate::fragment::STARTER_CHARGES));
    let (facet, here) = r.here()?;
    let bob = r.person("Bob", facet, here)?;
    let cid = r.person("Cid", facet, Point3D::new(here.x + 40, here.y, here.z))?;
    r.hide(bob, 0)?;
    r.hide(cid, 0)?;
    assert_eq!(
        r.read().await?,
        [SHOWN, "Bob vanished from sight."],
        "Cid hid out of the stone's reach"
    );
    assert_eq!(charges(&r), Some(crate::fragment::STARTER_CHARGES - 1));
    let logged = r
        .state
        .db
        .as_ref()
        .ok_or("a database")?
        .commands_after(0)
        .map_err(|e| e.to_string())?;
    assert!(logged.iter().any(|c| matches!(
        c.record.command,
        GameCommand::InspectFragmentStone { mobile, stone: read, .. } if mobile == r.ann && read == stone
    )));

    r.apply(GameCommand::ChargeFragmentStone {
        item: stone,
        charges: 0,
        lookback_ticks: crate::fragment::LOOKBACK_TICKS,
    })?;
    assert_eq!(r.read().await?, ["The stone is spent."]);
    Ok(())
}

/// The floors of the Labyrinth and Rafdonia share tile numbers: what happens on one is never
/// told on the other, whether the actor moved there or was carried off by a portal or an
/// expulsion after the act.
#[tokio::test]
async fn a_fragment_stone_never_mixes_facets() -> Result<(), String> {
    let mut r = Reader::new("facets").await?;
    let (facet, here) = r.here()?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    assert_ne!(floor, facet);
    let bob = r.person("Bob", floor, here)?;
    r.hide(bob, 0)?;
    assert_eq!(r.read().await?, [NOTHING], "Bob hid on floor 1");

    // Cid stood still on floor 1 since before the stretch read, acted, and was thrown out.
    let cid = r.person("Cid", floor, here)?;
    r.forget(4).await?;
    r.hide(cid, 0)?;
    r.put(cid, facet, here)?;
    assert_eq!(
        r.read().await?,
        [NOTHING],
        "Cid hid before it was thrown out"
    );
    Ok(())
}

/// Someone who stood still over the whole stretch is placed where it stands, and someone
/// who walked off after the act, where its first step took it.
#[tokio::test]
async fn a_fragment_stone_places_who_stood_still() -> Result<(), String> {
    let mut r = Reader::new("still").await?;
    let (facet, here) = r.here()?;
    let bob = r.person("Bob", facet, here)?;
    let cid = r.person("Cid", facet, Point3D::new(here.x + 1, here.y, here.z))?;
    let far = Point3D::new(here.x + 40, here.y, here.z);
    let dan = r.person("Dan", facet, far)?;
    r.forget(4).await?;
    for mobile in [bob, cid, dan] {
        r.hide(mobile, 0)?;
    }
    let direction = r
        .state
        .world
        .mobile_snapshot(cid)
        .map_err(|e| e.to_string())?
        .direction;
    for _ in 0..12 {
        r.apply(GameCommand::Move {
            mobile: cid,
            direction,
            running: false,
        })?;
    }
    assert_eq!(
        r.read().await?,
        [
            SHOWN,
            "Bob vanished from sight.",
            "Cid vanished from sight."
        ]
    );
    Ok(())
}

/// Who fell and who died is told whatever brought them down, with the name of a creature that
/// is gone, and waking up is not being revived by oneself.
#[tokio::test]
async fn a_fragment_stone_tells_of_falls_deaths_and_waking() -> Result<(), String> {
    let mut r = Reader::new("falls").await?;
    let (facet, here) = r.here()?;
    let ann = r.ann;
    let bob = r.person("Bob", facet, here)?;
    r.apply(GameCommand::EnlistExplorer { mobile: bob })?;
    let eve = r.person("Eve", facet, here)?;
    let rat = r
        .apply(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a rat".to_string(),
            key: Some(RuleKey::of("rat")),
            body: 0x00EE,
            hue: 0,
            facet,
            at: here,
            home: here,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }))?
        .ok_or("a rat")?;
    let strike = |defender| {
        GameCommand::Combat(CombatCmd::Strike {
            attacker: ann,
            defender,
            damage: 500,
        })
    };
    r.apply(strike(rat))?;
    assert!(
        r.state.world.mobile_snapshot(rat).is_err(),
        "the rat is gone"
    );
    r.apply(strike(bob))?;
    let downed = r.state.world.downed(bob).ok_or("Bob is down")?;
    while r.state.tick < downed.wake_tick {
        r.state.tick += 100;
    }
    r.apply(GameCommand::Combat(CombatCmd::ReviveDowned {
        mobile: bob,
        rescuer: bob,
    }))?;
    r.state.world.set_hits(eve, 1).map_err(|e| e.to_string())?;
    r.apply(GameCommand::Combat(CombatCmd::Poison {
        actor: ann,
        mobile: eve,
        level: 0,
    }))?;
    r.apply(GameCommand::Combat(CombatCmd::PoisonDamage {
        mobile: eve,
        damage: 5,
        source: Some(ann),
    }))?;
    assert_eq!(
        r.read().await?,
        [
            SHOWN,
            "Ann struck a rat.",
            "a rat was killed by Ann.",
            "Ann struck Bob.",
            "Bob fell to Ann.",
            "Bob got up.",
            "Eve was killed by Ann.",
        ]
    );
    // The same, as the window has it.
    let ann = r.state.sessions.get(&r.session).ok_or("a session")?;
    let shown = ann.replay.as_ref().ok_or("a reading")?;
    let mut rows = shown.rows(r.state.tick);
    rows.reverse();
    let sentences = rows.iter().map(|row| row.trim_start_matches(JUST_NOW));
    assert_eq!(
        sentences.collect::<Vec<_>>(),
        [
            "Ann golpeou a rat.",
            "Ann matou a rat.",
            "Ann golpeou Bob.",
            "Bob caiu diante de Ann.",
            "Bob se levantou.",
            "Ann matou Eve.",
        ]
    );
    Ok(())
}

/// Going into hiding is told once; the steps taken while hidden, which are logged as `Hide`
/// too, are not.
#[tokio::test]
async fn a_fragment_stone_does_not_count_stealth_steps() -> Result<(), String> {
    let mut r = Reader::new("stealth").await?;
    let (facet, here) = r.here()?;
    let bob = r.person("Bob", facet, here)?;
    for steps in [0, 3, 2, 1, 0] {
        r.hide(bob, steps)?;
    }
    let cid = r.person("Cid", facet, here)?;
    r.hide(cid, 4)?;
    r.forget(4).await?;
    r.hide(bob, 2)?;
    r.hide(cid, 3)?;
    assert_eq!(r.read().await?, [NOTHING], "both were hidden before");
    r.apply(GameCommand::Reveal { mobile: bob })?;
    r.hide(bob, 0)?;
    r.hide(bob, 1)?;
    assert_eq!(r.read().await?, [SHOWN, "Bob vanished from sight."]);
    Ok(())
}

/// What someone takes from or leaves on the ground is told; what it moves about in its own
/// backpack is its own business.
#[tokio::test]
async fn a_fragment_stone_does_not_tell_of_ones_own_pack() -> Result<(), String> {
    let mut r = Reader::new("pack").await?;
    let (facet, here) = r.here()?;
    let ann = r.ann;
    let pack = r.state.worn_backpack(ann).ok_or("a backpack")?;
    let item = r
        .state
        .world
        .spawn_item("a trinket", None, Some(0x0F10))
        .map_err(|e| e.to_string())?;
    r.state
        .world
        .put_in_container(item, pack)
        .map_err(|e| e.to_string())?;
    let lift = GameCommand::LiftItem {
        mobile: ann,
        item,
        amount: None,
    };
    let drop = |target| GameCommand::DropItem {
        mobile: ann,
        item,
        target,
    };
    let into_pack = DropTarget::Container {
        container: pack,
        pos: None,
    };
    r.apply(lift.clone())?;
    r.apply(drop(into_pack))?;
    assert_eq!(r.read().await?, [NOTHING]);
    r.apply(lift.clone())?;
    r.apply(drop(DropTarget::Ground { facet, pos: here }))?;
    r.apply(lift)?;
    r.apply(drop(into_pack))?;
    assert_eq!(
        r.read().await?,
        [SHOWN, "Ann put down a trinket.", "Ann picked up a trinket."]
    );
    Ok(())
}

/// An essence that kills, a shove and a throw are as much what happened here as a blow is.
#[tokio::test]
async fn a_fragment_stone_tells_of_casts_shoves_and_throws() -> Result<(), String> {
    let db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(64);
    let mut state = ShardState::new(
        ShardConfig::default(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    );
    let mut people = Vec::new();
    for name in ["Ann", "Bob"] {
        let person = state.apply_command(GameCommand::EnterWorld {
            name: name.to_string(),
        });
        people.push(person.map_err(|e| format!("{e:?}"))?.ok_or("a person")?);
    }
    let (ann, bob) = (people[0], people[1]);
    let cast = |target| GameCommand::CastEssenceActive {
        explorer: ann,
        essence: Serial::new(0x4000_0099),
        active_slot: 0,
        target,
        taming_delta: 0,
    };
    let act = |action| GameCommand::PerformAction { actor: ann, action };
    let (facet, at) = state.config.spawn;
    let spot = Spot {
        facet,
        centre: at,
        radius: 6,
    };
    for (command, line, sentence) in [
        (
            cast(Some(bob)),
            Some("Ann cast an essence at Bob."),
            Some("Ann conjurou uma essência em Bob."),
        ),
        (
            cast(None),
            Some("Ann cast an essence."),
            Some("Ann conjurou uma essência."),
        ),
        (
            act(uo_ecsr::PhysicalAction::Shove {
                target: bob,
                direction: Direction::East,
            }),
            Some("Ann shoved Bob."),
            Some("Ann empurrou Bob."),
        ),
        (
            act(uo_ecsr::PhysicalAction::Throw {
                target: bob,
                dest: at,
            }),
            Some("Ann threw Bob."),
            Some("Ann arremessou Bob."),
        ),
        (
            act(uo_ecsr::PhysicalAction::Scrutinize { target: bob }),
            None,
            None,
        ),
    ] {
        let shown = format!("{command:?}");
        let mut past = Past::new(spot, 1);
        past.op(LoggedOp::Command(LoggedCommand {
            id: 1,
            tick: 1,
            seq: 0,
            record: CommandRecord {
                command,
                result: Ok(()),
            },
        }));
        let told: Vec<_> = past
            .acts
            .iter()
            .map(|act| state.line(act, &past.names))
            .collect();
        assert_eq!(told.first().map(String::as_str), line, "{shown}");
        let act = past.acts.first();
        let said = act.map(|act| state.sentence(act, &past.names));
        assert_eq!(said.as_deref(), sentence, "{shown}");
        assert!(past.acts.iter().all(|act| act.who == ann), "{shown}");
    }
    Ok(())
}

/// What someone did with a container is judged by where it was then: a bag that was on the ground
/// and is now in a pack was in the open, one that was in a pack and is now on the ground was not,
/// and a corpse that has decayed lay in the open.
#[tokio::test]
async fn a_fragment_stone_judges_a_container_by_where_it_was() -> Result<(), String> {
    let mut r = Reader::new("containers").await?;
    let (facet, here) = r.here()?;
    let ann = r.ann;
    let pack = r.state.worn_backpack(ann).ok_or("a backpack")?;
    let mut make = |name: &str, graphic| {
        let item = r.state.world.spawn_item(name, None, Some(graphic));
        item.map_err(|e| e.to_string())
    };
    let (bag, trinket) = (make("a bag", 0x0E76)?, make("a trinket", 0x0F10)?);
    let corpse = make("corpse of a rat", uo_ecsr::CORPSE_GRAPHIC)?;
    let ring = make("a ring", 0x108A)?;
    let world = &mut r.state.world;
    world
        .put_in_container(bag, pack)
        .map_err(|e| e.to_string())?;
    world
        .put_in_container(trinket, bag)
        .map_err(|e| e.to_string())?;
    let laid = world.place_item_on_ground(corpse, facet, here);
    laid.map_err(|e| e.to_string())?;
    world
        .put_in_container(ring, corpse)
        .map_err(|e| e.to_string())?;
    r.forget(4).await?;

    let lift = |item| GameCommand::LiftItem {
        mobile: ann,
        item,
        amount: None,
    };
    let drop = |item, target| GameCommand::DropItem {
        mobile: ann,
        item,
        target,
    };
    let into = |container| DropTarget::Container {
        container,
        pos: None,
    };
    let ground = DropTarget::Ground { facet, pos: here };

    // Out of the bag and back in while the bag is in the pack.
    r.apply(lift(trinket))?;
    r.apply(drop(trinket, into(bag)))?;
    r.apply(lift(bag))?;
    r.apply(drop(bag, ground))?;
    assert_eq!(
        r.read().await?,
        [SHOWN, "Ann put down a bag."],
        "the trinket moved about in Ann's own pack"
    );

    // Out of the bag while it is on the ground, and then the bag goes back into the pack.
    r.apply(lift(trinket))?;
    r.apply(drop(trinket, into(pack)))?;
    r.apply(lift(bag))?;
    r.apply(drop(bag, into(pack)))?;
    // Out of a corpse, which then decays.
    r.apply(lift(ring))?;
    r.apply(drop(ring, into(pack)))?;
    r.apply(GameCommand::DecayCorpse { item: corpse })?;
    assert_eq!(
        r.read().await?,
        [
            SHOWN,
            "Ann put down a bag.",
            "Ann picked up a trinket.",
            "Ann picked up a bag.",
            "Ann picked up a ring.",
        ]
    );
    Ok(())
}

/// A bag that lay on the ground since before the stretch was in the open until it was picked up,
/// though lifting it off the ground is not logged as leaving it.
#[tokio::test]
async fn a_fragment_stone_knows_what_lay_on_the_ground_all_along() -> Result<(), String> {
    let mut r = Reader::new("ground").await?;
    let (facet, here) = r.here()?;
    let (ann, bag, trinket, pack) = r.bag_and_trinket()?;
    let world = &mut r.state.world;
    let laid = world.place_item_on_ground(bag, facet, here);
    laid.map_err(|e| e.to_string())?;
    r.forget(4).await?;
    for item in [trinket, bag] {
        r.apply(lift(ann, item))?;
        r.apply(drop_in(ann, item, pack))?;
    }
    assert_eq!(
        r.read().await?,
        [SHOWN, "Ann picked up a trinket.", "Ann picked up a bag."]
    );
    Ok(())
}

/// A bag that lay on a floor of the Labyrinth and went with its cycle was in the open too.
#[tokio::test]
async fn a_fragment_stone_knows_what_lay_on_a_floor_that_was_cleared() -> Result<(), String> {
    let mut r = Reader::new("cleared").await?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let (_, here) = r.here()?;
    let (ann, bag, trinket, pack) = r.bag_and_trinket()?;
    r.put(ann, floor, here)?;
    let laid = r.state.world.place_item_on_ground(bag, floor, here);
    laid.map_err(|e| e.to_string())?;
    r.forget(4).await?;
    r.apply(lift(ann, trinket))?;
    r.apply(drop_in(ann, trinket, pack))?;
    r.apply(GameCommand::Labyrinth(LabyrinthCmd::ClearFloor {
        facet: floor,
    }))?;
    assert!(!r.state.world.contains(bag));
    assert_eq!(r.read().await?, [SHOWN, "Ann picked up a trinket."]);
    Ok(())
}

/// What moves after the log was read and before the reading is shown is not where it was: the
/// bag that Ann sets down then was in her pack, and Bob, carried here then, was somewhere else.
#[tokio::test]
async fn a_fragment_stone_does_not_mind_what_moved_since() -> Result<(), String> {
    for late in [false, true] {
        let mut r = Reader::new(if late { "late" } else { "since" }).await?;
        let (facet, here) = r.here()?;
        let (ann, bag, trinket, _) = r.bag_and_trinket()?;
        let far = Point3D::new(here.x + 40, here.y, here.z);
        let bob = r.person("Bob", facet, far)?;
        r.forget(4).await?;
        r.apply(lift(ann, trinket))?;
        r.apply(drop_in(ann, trinket, bag))?;
        r.hide(bob, 0)?;
        let reading = r.ask().await?;
        r.apply(lift(ann, bag))?;
        r.apply(GameCommand::DropItem {
            mobile: ann,
            item: bag,
            target: DropTarget::Ground { facet, pos: here },
        })?;
        r.put(bob, facet, here)?;
        if late {
            // In a tick of its own, before the one that shows the reading.
            r.state.run_tick(0.05).await;
        }
        assert_eq!(r.show(reading).await, [NOTHING], "{late}");
    }
    Ok(())
}

/// A creature that never moved and dies by nobody's hand is placed by the corpse it leaves, and
/// so is what was done to it before.
#[tokio::test]
async fn a_fragment_stone_places_the_dead_by_their_corpse() -> Result<(), String> {
    let mut r = Reader::new("corpse").await?;
    let (facet, here) = r.here()?;
    let ann = r.ann;
    let far = Point3D::new(here.x + 40, here.y, here.z);
    let mut rats = Vec::new();
    for (name, at) in [("a rat", here), ("a far rat", far)] {
        let rat = r.apply(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: name.to_string(),
            key: Some(key_of(name)),
            body: 0x00EE,
            hue: 0,
            facet,
            at,
            home: at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }))?;
        rats.push(rat.ok_or("a rat")?);
    }
    let eve = r.person("Eve", facet, here)?;
    let dan = r.person("Dan", facet, far)?;
    r.forget(4).await?;
    r.hide(eve, 0)?;
    for &mobile in &rats {
        // From afar, and so only the rat says where that was.
        r.apply(GameCommand::Combat(CombatCmd::Attack {
            mobile: dan,
            target: Some(mobile),
        }))?;
        r.apply(GameCommand::Combat(CombatCmd::Poison {
            actor: ann,
            mobile,
            level: 0,
        }))?;
        r.apply(GameCommand::Combat(CombatCmd::PoisonDamage {
            mobile,
            damage: 500,
            source: None,
        }))?;
        assert!(r.state.world.mobile_snapshot(mobile).is_err(), "it died");
    }
    // Eve stood here too, and was carried off after she died.
    r.apply(GameCommand::Combat(CombatCmd::Poison {
        actor: eve,
        mobile: eve,
        level: 0,
    }))?;
    r.apply(GameCommand::Combat(CombatCmd::PoisonDamage {
        mobile: eve,
        damage: 500,
        source: None,
    }))?;
    r.put(eve, facet, far)?;
    assert_eq!(
        r.read().await?,
        [
            SHOWN,
            "Eve vanished from sight.",
            "Dan attacked a rat.",
            "a rat died.",
            "Eve died.",
        ]
    );
    Ok(())
}

/// What happens a storey above or below the reader is not told.
#[tokio::test]
async fn a_fragment_stone_does_not_read_other_storeys() -> Result<(), String> {
    let mut r = Reader::new("storeys").await?;
    let (facet, here) = r.here()?;
    for (name, up) in [("Bob", 0), ("Cid", 10), ("Dan", 20), ("Eve", -20)] {
        let at = Point3D::new(here.x, here.y, here.z + up);
        let person = r.person(name, facet, at)?;
        r.hide(person, 0)?;
    }
    assert_eq!(
        r.read().await?,
        [
            SHOWN,
            "Bob vanished from sight.",
            "Cid vanished from sight."
        ]
    );
    Ok(())
}

/// Two readings run at a time; the third waits and shows only what had happened when it was
/// asked for. One that nobody can see gives its charge back.
#[tokio::test]
async fn a_fragment_stone_waits_its_turn() -> Result<(), String> {
    let mut r = Reader::new("turn").await?;
    let (facet, here) = r.here()?;
    let stone = r.stone;
    let charges = |r: &Reader| r.state.world.fragment_stone(stone).map(|s| s.charges);
    let bob = r.person("Bob", facet, here)?;
    r.hide(bob, 0)?;
    for _ in 0..3 {
        r.state.handle_double_click(r.session, stone, false).await;
    }
    assert_eq!(charges(&r), Some(0));
    r.state.run_tick(0.05).await;
    assert_eq!(r.state.readings.running(), 2);
    assert!(r.state.readings.asked(), "the third waits");

    // Bob does this after the third was asked for.
    r.apply(GameCommand::Reveal { mobile: bob })?;
    r.hide(bob, 0)?;
    r.state.run_tick(0.05).await;
    for _ in 0..3 {
        let _ = r.said();
        let reading = r.state.readings.done_rx.recv().await.ok_or("a reading")?;
        r.state.push_event(ShardEvent::Reading(Box::new(reading)));
        r.state.run_tick(0.05).await;
        assert_eq!(
            r.said(),
            [SHOWN, "[moments ago] Bob vanished from sight."],
            "once"
        );
    }
    assert_eq!(r.state.readings.running(), 0);
    assert_eq!(charges(&r), Some(0), "each was seen");

    r.apply(GameCommand::ChargeFragmentStone {
        item: stone,
        charges: 3,
        lookback_ticks: 100,
    })?;
    for _ in 0..3 {
        r.state.handle_double_click(r.session, stone, false).await;
    }
    r.state.run_tick(0.05).await;
    assert_eq!(charges(&r), Some(0));
    assert_eq!(r.state.give_back_readings(), 3, "the shard stops");
    assert_eq!(charges(&r), Some(3));
    Ok(())
}

const REPLAY: u32 = Window::Replay.number();
/// How a line of the window of what happened in the last minute begins.
const JUST_NOW: &str = "agora há pouco: ";

impl Reader {
    /// Ann's client draws windows from now on.
    fn draws_windows(&mut self) -> Result<(), String> {
        let ann = self.state.sessions.get_mut(&self.session);
        ann.ok_or("a session")?.capabilities = Capabilities::UI_TREE;
        Ok(())
    }

    /// Reads the stone, and lets `screen` take in what Ann's client is sent from then on.
    async fn read_into(&mut self, screen: &mut Screen) -> Result<(), String> {
        let reading = self.ask().await?;
        let _ = self.said();
        self.state
            .push_event(ShardEvent::Reading(Box::new(reading)));
        self.state.run_tick(0.05).await;
        screen.look(&mut self.rx)
    }

    async fn presses(&mut self, node: u16) {
        let window = REPLAY;
        let pressed = UiEvent::Pressed { window, node };
        self.state.handle_ui_event(self.session, pressed).await;
    }

    /// As many people as `names` hide next to Ann, one after the other.
    fn hiders(&mut self, names: &[&str]) -> Result<Vec<Serial>, String> {
        let (facet, here) = self.here()?;
        let mut people = Vec::new();
        for name in names {
            let person = self.person(name, facet, here)?;
            self.hide(person, 0)?;
            people.push(person);
        }
        Ok(people)
    }
}

const TEN: [&str; 10] = [
    "Bob", "Cid", "Dan", "Eve", "Fay", "Gus", "Hal", "Ida", "Jon", "Kim",
];

/// What the window reads as when it shows that `names` hid just now.
fn hid(names: &[&str]) -> Vec<String> {
    let line = |name: &&str| format!("{JUST_NOW}{name} sumiu de vista.");
    let head = "O que aconteceu".to_string();
    [head].into_iter().chain(names.iter().map(line)).collect()
}

/// On a client that draws windows a reading opens one: the newest first, a page at a time and
/// around, until it is closed. Another reading opens it again at its first page.
#[tokio::test]
async fn a_reading_is_a_window_that_turns_its_pages() -> Result<(), String> {
    let mut r = Reader::new("window").await?;
    r.draws_windows()?;
    let people = r.hiders(&TEN)?;
    let mut screen = Screen::default();
    r.read_into(&mut screen).await?;
    assert_eq!(screen.lines, Vec::<String>::new(), "the window says it all");
    let newest: Vec<&str> = TEN.into_iter().rev().collect();
    let page = |names: &[&str], nth: u8| {
        let mut page = hid(names);
        page.push(format!("<Voltar> | {nth} de 2 | <Avançar>"));
        page
    };
    let (first, second) = (page(&newest[..8], 1), page(&newest[8..], 2));
    assert_eq!(screen.reads(REPLAY), first);
    for (node, there) in [(ON, &second), (ON, &first), (BACK, &second)] {
        r.presses(node).await;
        screen.look(&mut r.rx)?;
        assert_eq!(&screen.reads(REPLAY), there);
    }

    // What happens afterwards is no part of it.
    let updates = screen.updates;
    r.apply(GameCommand::Reveal { mobile: people[0] })?;
    r.hide(people[0], 0)?;
    for _ in 0..crate::food::TICKS_PER_SECOND {
        r.state.run_tick(0.05).await;
    }
    screen.look(&mut r.rx)?;
    assert_eq!((screen.reads(REPLAY), screen.updates), (second, updates));

    // Closed, its buttons do nothing.
    let closed = UiEvent::Closed { window: REPLAY };
    r.state.handle_ui_event(r.session, closed).await;
    screen.look(&mut r.rx)?;
    assert_eq!(screen.windows.len(), 0);
    let updates = screen.updates;
    r.presses(ON).await;
    screen.look(&mut r.rx)?;
    assert_eq!(screen.updates, updates);

    r.read_into(&mut screen).await?;
    let newest = ["Bob", "Kim", "Jon", "Ida", "Hal", "Gus", "Fay", "Eve"];
    assert_eq!(screen.reads(REPLAY), page(&newest, 1));
    Ok(())
}

/// The window tells no more than the words do: nothing from another floor, another storey or out
/// of reach, nor what one did in one's own pack. With nothing to tell it does not open.
#[tokio::test]
async fn the_window_of_a_reading_tells_no_more_than_the_stone_may() -> Result<(), String> {
    let mut r = Reader::new("window-rules").await?;
    r.draws_windows()?;
    let (ann, _, trinket, pack) = r.bag_and_trinket()?;
    let (facet, here) = r.here()?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    r.apply(lift(ann, trinket))?;
    r.apply(drop_in(ann, trinket, pack))?;
    for (name, facet, at) in [
        ("Bob", floor, here),
        ("Cid", facet, Point3D::new(here.x + 40, here.y, here.z)),
        ("Dan", facet, Point3D::new(here.x, here.y, here.z + 20)),
    ] {
        let person = r.person(name, facet, at)?;
        r.hide(person, 0)?;
    }
    let mut screen = Screen::default();
    r.read_into(&mut screen).await?;
    assert_eq!(screen.windows.len(), 0);
    assert_eq!(screen.lines, [NOTHING]);

    r.hiders(&["Eve"])?;
    r.read_into(&mut screen).await?;
    assert_eq!(screen.reads(REPLAY), hid(&["Eve"]), "one page: no buttons");
    assert_eq!(screen.lines, [NOTHING]);
    Ok(())
}

/// A client that draws no windows is sent none, and is told the newest eight acts as before.
#[tokio::test]
async fn a_client_without_windows_is_told_the_reading_in_words() -> Result<(), String> {
    let mut r = Reader::new("words").await?;
    r.hiders(&TEN)?;
    let mut screen = Screen::default();
    r.read_into(&mut screen).await?;
    assert_eq!(screen.updates, 0);
    let mut told = vec![SHOWN.to_string()];
    let line = |name: &&str| format!("[moments ago] {name} vanished from sight.");
    told.extend(TEN[2..].iter().map(line));
    assert_eq!(screen.lines, told);
    Ok(())
}

/// The window shows the reading asked last: one with nothing to tell takes away what the one
/// before it showed, and of two that run at once the older does not come back over the newer.
#[tokio::test]
async fn the_window_is_of_the_reading_asked_last() -> Result<(), String> {
    let mut r = Reader::new("window-last").await?;
    r.draws_windows()?;
    r.hiders(&["Bob"])?;
    let older = r.ask().await?;
    r.hiders(&["Cid"])?;
    let mut screen = Screen::default();
    r.read_into(&mut screen).await?;
    let both = hid(&["Cid", "Bob"]);
    assert_eq!(screen.reads(REPLAY), both);
    r.state.push_event(ShardEvent::Reading(Box::new(older)));
    r.state.run_tick(0.05).await;
    screen.look(&mut r.rx)?;
    assert_eq!(screen.reads(REPLAY), both, "the older one came late");

    let (facet, here) = r.here()?;
    r.put(r.ann, facet, Point3D::new(here.x + 40, here.y, here.z))?;
    r.read_into(&mut screen).await?;
    assert_eq!(screen.windows.len(), 0, "that was somewhere else");
    assert_eq!(screen.lines, [NOTHING]);
    Ok(())
}
