//! RFC-0008 end to end: a long random game, played through the shard's own entry points,
//! ends in the same world whichever way the world is rebuilt.
//!
//! Each seed plays a few hundred ticks of random commands (characters made, deleted, logged
//! in and out, moved; creatures spawned; item types defined and items placed) while guests
//! come and go and checkpoints are written now and then. Then the live world is compared with
//! the world a restart recovers, the world a command replay reaches, the world rebuilt at every
//! tick, and the world restored from its own snapshot. The comparison covers the snapshot, every
//! read query ([`EcsrWorld::query_view`]) and the spatial grid, so an order or an index that
//! only exists in memory shows up too.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};

use tokio::sync::mpsc;
use uo_db::WorldDb;
use uo_ecsr::{
    CombatCmd, CreatureCmd, CreatureStats, DamageRange, EcsrWorld, GameCommand, Stats, Temper,
    WorldSnapshot,
};
use uo_net::SessionId;
use uo_types::{Direction, Facet, Point3D, Serial, SkillLock, Stat};

use crate::command::CommandRules;
use crate::session::CHARACTER_SLOTS;
use crate::{
    boot::build_world, config::ShardConfig, history, replay, state::Persistence, state::ShardState,
};

/// A small deterministic generator (xorshift64*), so a failing seed replays exactly.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) const fn seeded(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub(crate) fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> Option<T> {
        let len = u64::try_from(items.len()).ok()?;
        if len == 0 {
            return None;
        }
        usize::try_from(self.below(len))
            .ok()
            .and_then(|i| items.get(i).copied())
    }

    fn coin(&mut self) -> bool {
        self.below(2) == 0
    }
}

const ITEM_TYPES: [&str; 3] = ["Gold", "Gem", "Torch"];

pub(crate) fn shard(db: WorldDb, world: EcsrWorld, tick: u64) -> ShardState {
    let (tx, _rx) = mpsc::channel(256);
    ShardState::new(
        ShardConfig::default(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    )
}

pub(crate) fn rules(config: &ShardConfig) -> CommandRules<'_> {
    CommandRules {
        terrain: config.terrain.as_deref(),
        spawn: config.spawn,
        tick: 0,
        content: &config.content,
    }
}

/// The world as the shard would save it now: without the guests online.
pub(crate) fn saved_view(state: &ShardState) -> WorldSnapshot {
    let online = state.serial_to_session.keys().copied().collect();
    crate::state::without_session_mobiles(state.world.snapshot(), &online)
}

/// What a world rebuilt at one tick must match: the saved world and, while no guest is online
/// (so the live world is all saved), the live world's query answers.
struct Saved {
    snapshot: WorldSnapshot,
    live_view: Option<String>,
}

fn saved(state: &ShardState) -> Saved {
    Saved {
        snapshot: saved_view(state),
        live_view: state
            .serial_to_session
            .is_empty()
            .then(|| state.world.query_view()),
    }
}

/// A tile near the spawn, so players and creatures meet.
fn near(rng: &mut Rng) -> Point3D {
    let dx = i32::try_from(rng.below(9)).unwrap_or(0) - 4;
    let dy = i32::try_from(rng.below(9)).unwrap_or(0) - 4;
    let x = u16::try_from(1496 + dx).unwrap_or(1496);
    let y = u16::try_from(1624 + dy).unwrap_or(1624);
    Point3D::new(x, y, 10)
}

/// What the walk has made so far. Serials that are gone stay listed: commands about them
/// must fail the same way in the replay.
#[derive(Clone, Default)]
pub(crate) struct Cast {
    characters: Vec<Serial>,
    creatures: Vec<Serial>,
    pub(crate) guests: BTreeMap<SessionId, u8>,
    next_session: u64,
    names: u32,
}

impl Cast {
    fn name(&mut self, rng: &mut Rng) -> String {
        self.names += 1;
        // Some names clash on purpose: only the session refuses a taken name, so the world
        // makes the second one, and the replay must make it too.
        if rng.below(8) == 0 {
            "Twin".to_string()
        } else {
            format!("Hero{}", self.names)
        }
    }

    fn mobiles(&self) -> Vec<Serial> {
        self.characters
            .iter()
            .chain(&self.creatures)
            .copied()
            .collect()
    }
}

/// One random action through the shard's entry points.
pub(crate) async fn act(state: &mut ShardState, rng: &mut Rng, cast: &mut Cast) {
    let command = match rng.below(15) {
        0 | 1 => {
            let name = cast.name(rng);
            let account = rng.below(3) + 1;
            // The session gives a new character a free slot, and the world trusts it.
            let used = state.world.characters_of(account);
            let free = |slot: &u8| used.iter().all(|(taken, _)| taken != slot);
            let Some(slot) = (0..CHARACTER_SLOTS).find(free) else {
                return;
            };
            GameCommand::CreateCharacter {
                account,
                slot,
                name,
                look: None,
            }
        }
        2 => match rng.pick(&cast.characters) {
            Some(mobile) => GameCommand::DeleteCharacter { mobile },
            None => return,
        },
        3 => match rng.pick(&cast.characters) {
            Some(mobile) => GameCommand::LogIn { mobile },
            None => return,
        },
        4 => match rng.pick(&cast.characters) {
            Some(mobile) => GameCommand::LogOut { mobile },
            None => return,
        },
        5 | 6 => match rng.pick(&cast.mobiles()) {
            Some(mobile) => GameCommand::Move {
                mobile,
                direction: rng.pick(&Direction::ALL).unwrap_or_default(),
                running: rng.coin(),
            },
            None => return,
        },
        7 if rng.coin() => match rng.pick(&cast.characters) {
            Some(mobile) if rng.coin() => GameCommand::SetStatLock {
                mobile,
                stat: rng.pick(&Stat::ALL).unwrap_or(Stat::Str),
                lock: rng.pick(&SkillLock::ALL).unwrap_or_default(),
            },
            Some(mobile) => GameCommand::GainStat {
                mobile,
                stat: rng.pick(&Stat::ALL).unwrap_or(Stat::Str),
                atrophy: rng.coin(),
            },
            None => return,
        },
        7 => match rng.pick(&cast.mobiles()) {
            Some(mobile) => GameCommand::Combat(CombatCmd::SetWarMode {
                mobile,
                war_mode: rng.coin(),
            }),
            None => return,
        },
        8 if rng.below(3) == 0 => match rng.pick(&cast.characters) {
            Some(mobile) => {
                let skills = &crate::Content::default_embedded().skills;
                let count = u64::try_from(skills.skills().len()).unwrap_or(262);
                GameCommand::GainSkill {
                    mobile,
                    skill: u16::try_from(rng.below(count + 1)).unwrap_or(0),
                    amount: rng.pick(&[1_u16, 4]).unwrap_or(1),
                    lower: rng.coin(),
                }
            }
            None => return,
        },
        8 if rng.coin() => match rng.pick(&cast.characters) {
            Some(mobile) => {
                let skills = &crate::Content::default_embedded().skills;
                let count = u64::try_from(skills.skills().len()).unwrap_or(262);
                GameCommand::DecaySkill {
                    mobile,
                    skill: u16::try_from(rng.below(count + 1)).unwrap_or(0),
                    amount: rng.pick(&[1_u16, 5]).unwrap_or(1),
                    floor: skills.decay_floor_tenths(),
                }
            }
            None => return,
        },
        8 => match rng.pick(&cast.characters) {
            Some(mobile) => {
                let skills = &crate::Content::default_embedded().skills;
                let count = u64::try_from(skills.skills().len()).unwrap_or(262);
                GameCommand::SetSkillLock {
                    mobile,
                    skill: u16::try_from(rng.below(count + 1)).unwrap_or(0),
                    lock: rng.pick(&SkillLock::ALL).unwrap_or_default(),
                }
            }
            None => return,
        },
        9 => {
            let home = near(rng);
            GameCommand::Creature(CreatureCmd::SpawnCreature {
                name: "a rabbit".to_string(),
                key: Some(uo_ecsr::RuleKey::of("rabbit")),
                body: 0x00CD,
                hue: 0,
                facet: Facet::Felucca,
                at: home,
                home,
                range: u8::try_from(rng.below(6)).unwrap_or(0),
                temper: if rng.coin() {
                    Temper::Timid
                } else {
                    Temper::Calm
                },
                stats: if rng.coin() {
                    let min = u16::try_from(rng.below(4)).unwrap_or(0);
                    Some(CreatureStats {
                        hits: 1 + u16::try_from(rng.below(20)).unwrap_or(0),
                        stats: Stats {
                            str_val: u16::try_from(rng.below(60)).unwrap_or(0),
                            dex_val: u16::try_from(rng.below(60)).unwrap_or(0),
                            int_val: u16::try_from(rng.below(60)).unwrap_or(0),
                        },
                        damage: DamageRange {
                            min,
                            max: min + u16::try_from(rng.below(4)).unwrap_or(0),
                        },
                        skills: vec![(43, u16::try_from(rng.below(1001)).unwrap_or(0))],
                    })
                } else {
                    None
                },
            })
        }
        10 => GameCommand::DefineItemType {
            item_type: rng.pick(&ITEM_TYPES).unwrap_or("Gold").to_string(),
            name: format!("thing {}", rng.below(4)),
            graphic: 0x0EED + u16::try_from(rng.below(3)).unwrap_or(0),
            hue: u16::try_from(rng.below(3)).unwrap_or(0),
            weight: u16::try_from(rng.below(5)).unwrap_or(0),
        },
        11 => GameCommand::SpawnItem {
            item_type: rng.pick(&ITEM_TYPES).unwrap_or("Gold").to_string(),
            facet: Facet::Felucca,
            at: near(rng),
            amount: rng.pick(&[0_u16, 1, 50]).unwrap_or(1),
            hue: rng.pick(&[None, Some(0_u16), Some(0x35)]).unwrap_or(None),
        },
        12 => {
            cast.next_session += 1;
            let session = SessionId(cast.next_session);
            let name = cast.name(rng);
            state.handle_login_character(session, name, 0).await;
            cast.guests.insert(session, 0);
            return;
        }
        13 => {
            let sessions: Vec<SessionId> = cast.guests.keys().copied().collect();
            if let Some(session) = rng.pick(&sessions) {
                let sequence = cast.guests.get(&session).copied().unwrap_or(0);
                let direction = rng.pick(&Direction::ALL).unwrap_or_default();
                state
                    .handle_move_request(session, direction, rng.coin(), sequence)
                    .await;
                cast.guests
                    .insert(session, sequence.checked_add(1).unwrap_or(1));
            }
            return;
        }
        _ => {
            let sessions: Vec<SessionId> = cast.guests.keys().copied().collect();
            if let Some(session) = rng.pick(&sessions) {
                state.handle_disconnect(session).await;
                cast.guests.remove(&session);
            }
            return;
        }
    };
    let made = matches!(
        command,
        GameCommand::CreateCharacter { .. }
            | GameCommand::Creature(CreatureCmd::SpawnCreature { .. })
    );
    let creature = matches!(
        command,
        GameCommand::Creature(CreatureCmd::SpawnCreature { .. })
    );
    if let (true, Ok(Some(serial))) = (made, state.apply_command(command)) {
        if creature {
            cast.creatures.push(serial);
        } else {
            cast.characters.push(serial);
        }
    }
}

/// Fails with the first line where `other`'s read queries answer differently from `live`'s.
fn assert_same_world(live: &EcsrWorld, other: &EcsrWorld, what: &str) {
    assert!(
        live.snapshot() == other.snapshot(),
        "{what}: the snapshots differ"
    );
    assert!(
        other.grid() == live.grid(),
        "{what}: the spatial grid differs"
    );
    let (live_view, other_view) = (live.query_view(), other.query_view());
    if live_view != other_view {
        let first = live_view
            .lines()
            .zip(other_view.lines())
            .find(|(a, b)| a != b);
        panic!("{what}: the read queries differ at {first:?} (live, other)");
    }
}

/// A crash and a restart between two ticks: the shard is dropped with its guests online, and
/// a new one boots from the op-log as `uo-server` does. Guests never survive a restart.
fn restart(mut state: ShardState, cast: &mut Cast) -> Result<ShardState, String> {
    let mut db = state.db.take().ok_or("a database")?;
    let before = saved_view(&state);
    drop(state);
    let recovery = db
        .load_recovery()
        .map_err(|e| e.to_string())?
        .ok_or("a checkpoint")?;
    let (world, tick) =
        build_world(Some(&mut db), Some(&recovery), None).map_err(|e| e.to_string())?;
    assert!(
        world.snapshot() == before,
        "a restart recovers the world the shard would have saved"
    );
    cast.guests.clear();
    let mut state = shard(db, world, tick);
    // Boot logs out the characters a crash left online; the next tick logs it.
    state.log_out_characters();
    Ok(state)
}

/// Plays `ticks` ticks from `seed`, with checkpoints and restarts now and then, and returns the
/// shard and the world it would have saved at the end of each tick of the timeline it ended on.
async fn play(seed: u64, ticks: u64) -> Result<(ShardState, BTreeMap<u64, Saved>), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let mut state = shard(db, world, tick);
    let mut rng = Rng::seeded(seed);
    let mut cast = Cast::default();
    let mut timeline = BTreeMap::from([(state.tick, saved(&state))]);
    for _ in 0..ticks {
        for _ in 0..rng.below(5) {
            act(&mut state, &mut rng, &mut cast).await;
        }
        state.run_tick(0.05).await;
        timeline.insert(state.tick, saved(&state));
        match rng.below(40) {
            0 | 1 if !state.save_world() => {
                return Err("a checkpoint was not saved".to_string());
            }
            2 => {
                state = restart(state, &mut cast)?;
                // A restart resumes at the newest tick that logged something, so the idle
                // ticks after it are lived again.
                timeline.retain(|&tick, _| tick <= state.tick);
            }
            _ => {}
        }
    }
    everyone_leaves(&mut state, &mut cast).await;
    timeline.insert(state.tick, saved(&state));
    Ok((state, timeline))
}

/// Every guest leaves and a last tick runs, so a replay (which keeps guests it saw enter) ends
/// with the same cast.
pub(crate) async fn everyone_leaves(state: &mut ShardState, cast: &mut Cast) {
    for session in std::mem::take(&mut cast.guests).into_keys() {
        state.handle_disconnect(session).await;
    }
    state.run_tick(0.05).await;
}

/// RFC-0008 invariants 1 and 2, end to end: whichever way the world is rebuilt from what the
/// shard saved, it is the world the shard had, down to every query's answer.
async fn assert_rebuilt_world_is_live_world(seed: u64) -> Result<(), String> {
    let (state, timeline) = play(seed, 200).await?;
    let live = &state.world;
    assert!(
        state.serial_to_session.is_empty(),
        "seed {seed}: everyone left"
    );
    let db = state.db.as_ref().ok_or("a database")?;

    // A restart: the newest checkpoint and the facts after it.
    let recovery = db
        .load_recovery()
        .map_err(|e| e.to_string())?
        .ok_or("a checkpoint")?;
    let (recovered, tick) = build_world(None, Some(&recovery), None).map_err(|e| e.to_string())?;
    assert_eq!(tick, recovery.tick);
    assert_same_world(live, &recovered, &format!("seed {seed}: recovery"));

    // The commands since the newest checkpoint, run again.
    let source = db
        .load_replay()
        .map_err(|e| e.to_string())?
        .ok_or("a checkpoint")?;
    let (report, replayed) = replay::replay(&source, rules(&state.config))?;
    assert_eq!(report.divergence, None, "seed {seed}: {report}");
    assert_same_world(live, &replayed, &format!("seed {seed}: command replay"));

    // The world at every tick, from whichever checkpoint comes before it. The history ends
    // at the newest tick that logged something; the idle ticks after it changed nothing.
    let head = recovery.tick;
    for (&tick, expected) in &timeline {
        let past = db.load_at_tick(tick.min(head)).map_err(|e| e.to_string())?;
        let rebuilt = history::rebuild(&past)?;
        let what = format!("seed {seed}: the world at tick {tick}");
        assert!(rebuilt.snapshot() == expected.snapshot, "{what}");
        // Every snapshot, but the full query comparison on every third tick, to keep the
        // test quick; the seeds still reach every kind of tick.
        if tick % 3 != 0 {
            continue;
        }
        let restored = EcsrWorld::from_snapshot(&expected.snapshot).map_err(|e| e.to_string())?;
        assert_same_world(&restored, &rebuilt, &what);
        if let Some(view) = &expected.live_view {
            assert!(
                &rebuilt.query_view() == view,
                "{what}: the live queries differ"
            );
        }
    }
    let past = db.load_at_tick(head).map_err(|e| e.to_string())?;
    let rebuilt = history::rebuild(&past)?;
    assert_same_world(
        live,
        &rebuilt,
        &format!("seed {seed}: world at the last tick"),
    );

    // The live world restored from its own snapshot.
    let restored = EcsrWorld::from_snapshot(&live.snapshot()).map_err(|e| e.to_string())?;
    assert_same_world(live, &restored, &format!("seed {seed}: restored snapshot"));
    Ok(())
}

// Each seed runs as its own test so nextest distributes the six 200-tick runs across cores and
// partitions instead of holding one runner on an 80-second serial loop.
#[tokio::test]
async fn every_rebuilt_world_is_the_live_world_seed_1() -> Result<(), String> {
    assert_rebuilt_world_is_live_world(1).await
}

#[tokio::test]
async fn every_rebuilt_world_is_the_live_world_seed_7() -> Result<(), String> {
    assert_rebuilt_world_is_live_world(7).await
}

#[tokio::test]
async fn every_rebuilt_world_is_the_live_world_seed_42() -> Result<(), String> {
    assert_rebuilt_world_is_live_world(42).await
}

#[tokio::test]
async fn every_rebuilt_world_is_the_live_world_seed_2026() -> Result<(), String> {
    assert_rebuilt_world_is_live_world(2026).await
}

#[tokio::test]
async fn every_rebuilt_world_is_the_live_world_seed_31337() -> Result<(), String> {
    assert_rebuilt_world_is_live_world(31_337).await
}

#[tokio::test]
async fn every_rebuilt_world_is_the_live_world_seed_65521() -> Result<(), String> {
    assert_rebuilt_world_is_live_world(65_521).await
}
