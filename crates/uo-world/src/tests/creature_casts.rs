//! Creatures of the Labyrinth that strike with the power of their essence (RFC-0033 §3.3).

use super::floor1::replays;
use super::portals::{both_below, plaza, run, sent};
use super::rift::{GUARDIAN, KNIGHT};
use super::*;
use crate::fight_numbers::{CASTERS_AT_ONCE, CHIEF_WINDUP, GOBLIN_RECHARGE, THINK_PERIOD, WINDUP};
use crate::floor1::FLOOR1_HOME;

/// The longest a creature takes to look at whether it casts.
const LOOK: u64 = THINK_PERIOD + 1;

struct Below {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    ann: Serial,
    bob: Serial,
}

fn off(dx: u16) -> Point3D {
    Point3D::new(FLOOR1_HOME.x + dx, FLOOR1_HOME.y, FLOOR1_HOME.z)
}

/// Ann in the middle of a first floor with no creatures of its own, and Bob far off.
async fn below() -> Result<Below, String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    state.config.creatures.clear();
    both_below(&mut state, ann, bob)?;
    place(&mut state, bob, off(60))?;
    sent(&mut rx);
    Ok(Below {
        state,
        rx,
        ann,
        bob,
    })
}

fn place(state: &mut ShardState, mobile: Serial, to: Point3D) -> Result<(), String> {
    let facet = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    run(state, GameCommand::Teleport { mobile, facet, to }).map(|_| ())
}

/// A creature called `name` at `at`, with 100 hits and blows of 1, that fights `foe`.
fn beast(
    state: &mut ShardState,
    name: &str,
    facet: Facet,
    at: Point3D,
    foe: Serial,
) -> Result<Serial, String> {
    let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: name.to_string(),
        key: Some(key_of(name)),
        body: 0x0011,
        hue: 0,
        facet,
        at,
        home: at,
        range: 0,
        temper: Temper::Calm,
        stats: Some(CreatureStats {
            hits: 100,
            stats: Stats {
                str_val: 10,
                ..Stats::default()
            },
            damage: DamageRange { min: 1, max: 1 },
            skills: Vec::new(),
        }),
    });
    let beast = run(state, spawn)?.ok_or_else(|| name.to_string())?;
    let target = Some(foe);
    let mobile = beast;
    run(
        state,
        GameCommand::Combat(CombatCmd::Attack { mobile, target }),
    )?;
    Ok(beast)
}

fn on_floor1(state: &mut ShardState, name: &str, dx: u16, foe: Serial) -> Result<Serial, String> {
    let facet = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    beast(state, name, facet, off(dx), foe)
}

fn hits(state: &ShardState, mobile: Serial) -> u16 {
    state.world.vitals_of(mobile).map_or(0, |v| v.hits)
}

fn at(state: &ShardState, mobile: Serial) -> Option<Point3D> {
    state.world.mobile_snapshot(mobile).ok().map(|s| s.pos)
}

fn beside(state: &mut ShardState, mobile: Serial, other: Serial) -> Result<(), String> {
    let stands = at(state, other).ok_or("somebody there")?;
    place(state, mobile, Point3D::new(stands.x, stands.y + 1, 0))
}

/// Runs ticks until `caster` winds up a cast.
async fn winds_up(state: &mut ShardState, caster: Serial) -> Result<(), String> {
    for _ in 0..LOOK {
        state.run_tick(0.05).await;
        if state.has_pending_essence_cast(caster) {
            return Ok(());
        }
    }
    Err(format!("{caster} winds up nothing"))
}

async fn ticks(state: &mut ShardState, count: u64) {
    for _ in 0..count {
        state.run_tick(0.05).await;
    }
}

/// The casts of creatures in the op-log, that landed or not.
fn casts(state: &ShardState) -> Result<Vec<GameCommand>, String> {
    let db = state.db.as_ref().ok_or("a database")?;
    let log = db.load_replay().map_err(|e| e.to_string())?;
    let ops = log.ok_or("a log")?.ops.into_iter();
    let commands = ops.filter_map(|op| match op {
        uo_db::LoggedOp::Command(logged) => Some(logged.record.command),
        uo_db::LoggedOp::Fact(_) => None,
    });
    Ok(commands
        .filter(|command| matches!(command, GameCommand::CastInnateActive { .. }))
        .collect())
}

fn glows(packets: &[(SessionId, ServerPacket)]) -> usize {
    let glow = |packet: &ServerPacket| {
        matches!(packet, ServerPacket::HuedEffect { effect, hue: 0x0044, .. }
            if u64::from(effect.duration) == WINDUP)
    };
    packets.iter().filter(|(_, packet)| glow(packet)).count()
}

/// A goblin stops, glows green for a second and a half and then strikes Ann from afar: 6 hits and
/// a poison. It is logged and replays, and the goblin waits 12 s before another.
#[tokio::test]
async fn a_goblin_casts_a_poison_dart_after_a_wind_up() -> Result<(), String> {
    let Below {
        mut state,
        mut rx,
        ann,
        ..
    } = below().await?;
    let goblin = on_floor1(&mut state, "a goblin", 7, ann)?;
    winds_up(&mut state, goblin).await?;
    let began = state.tick;
    let (full, stands) = (hits(&state, ann), at(&state, goblin));
    assert_eq!(glows(&sent(&mut rx)), 1, "Ann sees it glow");
    ticks(&mut state, WINDUP - 2).await;
    assert_eq!(at(&state, goblin), stands, "it stands still");
    assert_eq!(hits(&state, ann), full, "not yet");
    ticks(&mut state, 3).await;
    assert_eq!(hits(&state, ann), full - 6);
    assert_eq!(state.world.poison_of(ann), Some(0));
    assert_eq!(casts(&state)?.len(), 1);

    // With the poison out of her, it is the recharge that holds it.
    run(
        &mut state,
        GameCommand::Combat(CombatCmd::CurePoison {
            actor: ann,
            mobile: ann,
        }),
    )?;
    while state.tick < began + GOBLIN_RECHARGE - 1 {
        state.run_tick(0.05).await;
        assert!(!state.has_pending_essence_cast(goblin), "{}", state.tick);
    }
    winds_up(&mut state, goblin).await?;
    assert!(replays(&state)? > 0);
    Ok(())
}

/// A wound breaks the cast of a goblin, which loses it, and only a shove that of the Deathfiend.
#[tokio::test]
async fn a_blow_breaks_a_cast_but_for_the_chiefs() -> Result<(), String> {
    let Below {
        mut state,
        mut rx,
        ann,
        bob,
    } = below().await?;
    let goblin = on_floor1(&mut state, "a goblin", 5, ann)?;
    winds_up(&mut state, goblin).await?;
    let full = hits(&state, ann);
    sent(&mut rx);
    beside(&mut state, bob, goblin)?;
    state.swing(bob, goblin, 0, Some(5)).await;
    assert!(!state.has_pending_essence_cast(goblin), "broken");
    let smoke = |packet: &ServerPacket| {
        matches!(packet, ServerPacket::GraphicalEffect(effect)
            if effect.item_id == 0x3735 && effect.source == goblin)
    };
    assert!(sent(&mut rx).iter().any(|(_, packet)| smoke(packet)));
    ticks(&mut state, 5).await;
    assert!(!state.has_pending_essence_cast(goblin), "it is spent");
    assert_eq!(hits(&state, ann), full);
    run(
        &mut state,
        GameCommand::Creature(CreatureCmd::DespawnCreature { mobile: goblin }),
    )?;

    let fiend = on_floor1(&mut state, "the Deathfiend", 5, ann)?;
    winds_up(&mut state, fiend).await?;
    beside(&mut state, bob, fiend)?;
    let unhurt = hits(&state, fiend);
    state.swing(bob, fiend, 0, Some(5)).await;
    assert_eq!(hits(&state, fiend), unhurt - 5);
    assert!(state.has_pending_essence_cast(fiend), "a blow does not");
    ticks(&mut state, CHIEF_WINDUP).await;
    assert_eq!(hits(&state, ann), full - 13);

    let castellan = on_floor1(&mut state, GUARDIAN, 5, ann)?;
    winds_up(&mut state, castellan).await?;
    beside(&mut state, bob, castellan)?;
    let shove = uo_ecsr::PhysicalAction::Shove {
        target: castellan,
        direction: Direction::North,
    };
    let shoved = state.perform_action(bob, shove).await;
    shoved.map_err(|e| format!("{e:?}"))?;
    assert!(!state.has_pending_essence_cast(castellan));
    // What was done since the last tick is logged with this one.
    ticks(&mut state, 1).await;
    assert!(replays(&state)? > 0);
    Ok(())
}

/// Ann gets out of reach, or out of sight, while the creature winds up: nothing leaves it.
#[tokio::test]
async fn a_cast_does_not_follow_whoever_gets_away() -> Result<(), String> {
    for hides in [false, true] {
        let Below { mut state, ann, .. } = below().await?;
        let gnome = on_floor1(&mut state, "a gnome", 5, ann)?;
        winds_up(&mut state, gnome).await?;
        let full = hits(&state, ann);
        if hides {
            let mobile = ann;
            let stealth_steps = 0;
            run(
                &mut state,
                GameCommand::Hide {
                    mobile,
                    stealth_steps,
                },
            )?;
        } else {
            let stands = at(&state, gnome).ok_or("a gnome")?;
            place(&mut state, ann, Point3D::new(stands.x - 9, stands.y, 0))?;
        }
        ticks(&mut state, WINDUP + 1).await;
        assert_eq!(hits(&state, ann), full, "hides: {hides}");
        assert!(casts(&state)?.is_empty());
    }
    Ok(())
}

/// Of a whole pack only [`CASTERS_AT_ONCE`] wind up at one foe, and none once it is poisoned.
#[tokio::test]
async fn a_pack_does_not_cast_as_one() -> Result<(), String> {
    let Below { mut state, ann, .. } = below().await?;
    let mut pack = Vec::new();
    for _ in 0..8 {
        pack.push(on_floor1(&mut state, "a goblin", 6, ann)?);
    }
    let mut most = 0;
    for _ in 0..200 {
        state.run_tick(0.05).await;
        let casting = pack.iter();
        let casting = casting.filter(|&&goblin| state.has_pending_essence_cast(goblin));
        most = most.max(casting.count());
    }
    assert_eq!(most, CASTERS_AT_ONCE);
    assert_eq!(casts(&state)?.len(), CASTERS_AT_ONCE);
    Ok(())
}

/// A ghoul drains only once it is hurt, and gets some of its own hits back.
#[tokio::test]
async fn a_hurt_ghoul_drains_its_foe() -> Result<(), String> {
    let Below { mut state, ann, .. } = below().await?;
    let ghoul = on_floor1(&mut state, "a ghoul", 7, ann)?;
    ticks(&mut state, LOOK).await;
    assert!(!state.has_pending_essence_cast(ghoul), "unhurt");
    let full = hits(&state, ann);
    let strike = GameCommand::Combat(CombatCmd::Strike {
        attacker: ann,
        defender: ghoul,
        damage: 50,
    });
    place(&mut state, ghoul, off(1))?;
    run(&mut state, strike)?;
    place(&mut state, ghoul, off(7))?;
    winds_up(&mut state, ghoul).await?;
    let before = hits(&state, ghoul);
    state.tick += WINDUP;
    state.run_essence_casts().await;
    assert_eq!(hits(&state, ann), full - 6);
    assert_eq!(hits(&state, ghoul), before + 3);
    Ok(())
}

/// The blade wolf and the citadel's knights have no power, nor has a goblin of another land.
#[tokio::test]
async fn whoever_has_no_essence_of_the_labyrinth_does_not_cast() -> Result<(), String> {
    let Below {
        mut state,
        ann,
        bob,
        ..
    } = below().await?;
    let mut others = Vec::new();
    for name in ["a blade wolf", KNIGHT, "a wolf"] {
        others.push(on_floor1(&mut state, name, 7, ann)?);
    }
    let there = Point3D::new(100, 100, 0);
    let (facet, mobile) = (Facet::Felucca, bob);
    run(
        &mut state,
        GameCommand::Teleport {
            mobile,
            facet,
            to: there,
        },
    )?;
    let near = Point3D::new(105, 100, 0);
    others.push(beast(&mut state, "a goblin", facet, near, bob)?);
    for _ in 0..LOOK {
        state.run_tick(0.05).await;
        for &other in &others {
            assert!(!state.has_pending_essence_cast(other), "{other}");
        }
    }
    Ok(())
}
