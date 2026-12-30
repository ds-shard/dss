//! How creatures move in a fight (RFC-0051 §5), on a shard that ticks over land with walls.

use super::floor1::replays;
use super::portals::{plaza, run};
use super::*;
use crate::combat::CHASE_RANGE;
use crate::fight_numbers::{
    CALL_MOST, FIGHT_LEASH, LEASH_CALM, ROUT_TICKS, SEARCH_PERIOD, SEARCHES, SHUN,
};

const HERE: Facet = Facet::Felucca;
const ANN_AT: Point3D = Point3D::new(10, 20, 0);

/// Ann at (10, 20) and Bob far off, on grass with walls where `blocked` says.
async fn on_land(
    blocked: impl Fn(usize, usize) -> bool,
) -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Serial), String> {
    let (mut state, rx, ann, bob) = plaza().await?;
    state.config.terrain = Some(walled_terrain(blocked)?);
    state.config.labyrinth = None;
    for (mobile, to) in [(ann, ANN_AT), (bob, Point3D::new(60, 60, 0))] {
        let facet = HERE;
        run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
    }
    Ok((state, rx, ann, bob))
}

/// A creature with blows of 1.
fn beast(
    state: &mut ShardState,
    (name, body): (&str, u16),
    at: Point3D,
    temper: Temper,
) -> Result<Serial, String> {
    let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: name.to_string(),
        key: Some(key_of(name)),
        body,
        hue: 0,
        facet: HERE,
        at,
        home: at,
        range: 0,
        temper,
        stats: Some(CreatureStats {
            hits: 200,
            stats: Stats {
                str_val: 10,
                ..Stats::default()
            },
            damage: DamageRange { min: 1, max: 1 },
            skills: Vec::new(),
        }),
    });
    run(state, spawn)?.ok_or_else(|| name.to_string())
}

const WOLF: (&str, u16) = ("a wolf", 0x00E1);
const ZOMBIE: (&str, u16) = ("a zombie", 0x0003);

fn attack(state: &mut ShardState, mobile: Serial, foe: Serial) -> Result<(), String> {
    let target = Some(foe);
    run(
        state,
        GameCommand::Combat(CombatCmd::Attack { mobile, target }),
    )
    .map(|_| ())
}

fn at(state: &ShardState, mobile: Serial) -> Result<Point3D, String> {
    let snapshot = state.world.mobile_snapshot(mobile);
    snapshot.map(|s| s.pos).map_err(|e| e.to_string())
}

async fn ticks(state: &mut ShardState, count: u64) {
    for _ in 0..count {
        state.run_tick(0.05).await;
    }
}

/// A wolf goes round the wall between it and Ann. It asks for no step the ground refuses, and
/// the op-log replays.
#[tokio::test]
async fn a_creature_goes_round_a_wall() -> Result<(), String> {
    let wall = |x, y| x == 13 && (15..=26).contains(&y);
    let (mut state, _rx, ann, _) = on_land(wall).await?;
    let wolf = beast(
        &mut state,
        WOLF,
        Point3D::new(16, 20, 0),
        Temper::Aggressive,
    )?;
    attack(&mut state, wolf, ann)?;
    let mut north = 20;
    let mut arrived = None;
    for tick in 0..200 {
        state.run_tick(0.05).await;
        let stands = at(&state, wolf)?;
        north = north.min(stands.y.min(40 - stands.y));
        if stands.chebyshev_distance(ANN_AT) == 1 {
            arrived = Some(tick);
            break;
        }
    }
    // Some 13 steps at 4 ticks each, round one end or the other.
    assert!(arrived.is_some_and(|tick| tick < 80), "{arrived:?}");
    assert!(north <= 14, "not over it: {north}");
    let db = state.db.as_ref().ok_or("a database")?;
    let log = db.load_replay().map_err(|e| e.to_string())?;
    let refused = log.ok_or("a log")?.ops.into_iter().any(|op| match op {
        uo_db::LoggedOp::Command(logged) => {
            matches!(logged.record.command, GameCommand::Move { .. })
                && logged.record.result.is_err()
        }
        uo_db::LoggedOp::Fact(_) => false,
    });
    assert!(!refused, "no step into the wall");
    assert!(replays(&state)? > 0);
    Ok(())
}

/// Nobody stands on anybody: a pack rings Ann, each wolf on a tile of its own and in reach of her.
#[tokio::test]
async fn a_pack_rings_its_foe() -> Result<(), String> {
    let (mut state, _rx, ann, _) = on_land(|_, _| false).await?;
    let mut pack = Vec::new();
    for i in 0..8 {
        let den = Point3D::new(17 + i % 2, 20 + i / 2, 0);
        pack.push(beast(&mut state, WOLF, den, Temper::Aggressive)?);
    }
    for &wolf in &pack {
        attack(&mut state, wolf, ann)?;
    }
    ticks(&mut state, 100).await;
    let mut tiles = BTreeSet::new();
    for &wolf in &pack {
        let stands = at(&state, wolf)?;
        assert_eq!(stands.chebyshev_distance(ANN_AT), 1, "{stands:?}");
        assert!(tiles.insert((stands.x, stands.y)), "two on {stands:?}");
    }
    // The ninth finds no room and stays near, still.
    let ninth = beast(
        &mut state,
        WOLF,
        Point3D::new(17, 20, 0),
        Temper::Aggressive,
    )?;
    attack(&mut state, ninth, ann)?;
    ticks(&mut state, 60).await;
    let waits = at(&state, ninth)?;
    assert_eq!(waits.chebyshev_distance(ANN_AT), 2, "{waits:?}");
    ticks(&mut state, 60).await;
    assert_eq!(at(&state, ninth)?, waits, "it does not pace around");

    // One that Ann walks onto steps off her tile and fights on.
    let west = Point3D::new(9, 20, 0);
    let to = GameCommand::Teleport {
        mobile: ann,
        facet: HERE,
        to: west,
    };
    run(&mut state, to)?;
    ticks(&mut state, 60).await;
    for &wolf in &pack {
        assert_ne!(at(&state, wolf)?, west, "off her tile");
    }
    Ok(())
}

/// Nearly down before a greater threat, some wolves run and come back; a zombie never runs, and
/// neither does a wolf in a corner.
#[tokio::test]
async fn a_badly_hurt_creature_may_run_and_comes_back() -> Result<(), String> {
    let (mut state, _rx, ann, _) = on_land(|_, _| false).await?;
    let halberd = GameCommand::GiveWornItem {
        mobile: ann,
        layer: Layer::TwoHanded,
        graphic: 0x143E,
        hue: 0,
    };
    run(&mut state, halberd)?;
    let mut ran = 0;
    for i in 0..16 {
        let kind = if i % 2 == 0 { WOLF } else { ZOMBIE };
        let beast = beast(&mut state, kind, Point3D::new(11, 20, 0), Temper::Calm)?;
        attack(&mut state, beast, ann)?;
        state.world.set_hits(beast, 20).map_err(|e| e.to_string())?;
        ticks(&mut state, ROUT_TICKS / 2).await;
        let away = at(&state, beast)?.chebyshev_distance(ANN_AT);
        if away > 2 {
            assert_eq!(kind, WOLF, "the undead know no fear");
            assert!(away >= 4, "{away}");
            ran += 1;
            ticks(&mut state, ROUT_TICKS * 2).await;
            assert_eq!(state.world.combatant(beast), Some(ann));
            assert_eq!(at(&state, beast)?.chebyshev_distance(ANN_AT), 1, "back");
        }
        let mobile = beast;
        run(
            &mut state,
            GameCommand::Creature(CreatureCmd::DespawnCreature { mobile }),
        )?;
    }
    assert!((1..8).contains(&ran), "some of 8 wolves: {ran}");
    Ok(())
}

/// Ann stands where no way leads: the creature gives up after a few searches, backs off and
/// leaves her alone for a while.
#[tokio::test]
async fn a_creature_gives_up_whom_it_cannot_reach() -> Result<(), String> {
    let island = |x: usize, y: usize| {
        let far = x.abs_diff(10).max(y.abs_diff(20));
        far == 2
    };
    let (mut state, _rx, ann, _) = on_land(island).await?;
    let wolf = beast(
        &mut state,
        WOLF,
        Point3D::new(16, 20, 0),
        Temper::Aggressive,
    )?;
    attack(&mut state, wolf, ann)?;
    ticks(&mut state, SEARCH_PERIOD * u64::from(SEARCHES) + 40).await;
    let backed = at(&state, wolf)?;
    assert!(
        backed.chebyshev_distance(ANN_AT) > 8,
        "it backs off: {backed:?}"
    );
    ticks(&mut state, ROUT_TICKS).await;
    assert_eq!(state.world.combatant(wolf), None, "it lets her be");
    state.startle_near(ann);
    ticks(&mut state, SHUN / 4).await;
    assert_eq!(state.world.combatant(wolf), None, "for a while");
    Ok(())
}

/// Lured far from home, a creature turns back; one that is hurt on the way fights on.
#[tokio::test]
async fn a_creature_fights_near_home() -> Result<(), String> {
    for hurt in [false, true] {
        let (mut state, _rx, ann, _) = on_land(|_, _| false).await?;
        let den = Point3D::new(12, 20, 0);
        let wolf = beast(&mut state, WOLF, den, Temper::Aggressive)?;
        attack(&mut state, wolf, ann)?;
        let mut x = 14;
        let mut furthest = 0;
        for tick in 0..LEASH_CALM + 200 {
            if tick % 4 == 0 && x < 60 {
                x += 1;
                let to = Point3D::new(x, 20, 0);
                let (mobile, facet) = (ann, HERE);
                run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
            }
            if hurt && tick % 20 == 0 {
                state.wounded(wolf, ann, 1);
            }
            state.run_tick(0.05).await;
            furthest = furthest.max(at(&state, wolf)?.chebyshev_distance(den));
        }
        let fights = state.world.combatant(wolf) == Some(ann);
        assert_eq!(fights, hurt, "hurt: {hurt}, went {furthest}");
        assert_eq!(furthest <= FIGHT_LEASH + 4, !hurt, "{furthest}");
    }
    Ok(())
}

/// A wounded wolf calls the wolves near it, not the zombie, and not the whole den.
#[tokio::test]
async fn a_wounded_creature_calls_its_kin() -> Result<(), String> {
    let (mut state, _rx, ann, _) = on_land(|_, _| false).await?;
    // Out of sight of Ann's face: 9 tiles or more from her.
    let hurt = beast(
        &mut state,
        WOLF,
        Point3D::new(19, 20, 0),
        Temper::Aggressive,
    )?;
    let mut kin = Vec::new();
    for y in 0..5 {
        kin.push(beast(
            &mut state,
            WOLF,
            Point3D::new(20, 18 + y, 0),
            Temper::Aggressive,
        )?);
    }
    let zombie = beast(
        &mut state,
        ZOMBIE,
        Point3D::new(20, 20, 0),
        Temper::Aggressive,
    )?;
    ticks(&mut state, 2).await;
    assert!(
        kin.iter()
            .all(|&wolf| state.world.combatant(wolf).is_none())
    );
    attack(&mut state, hurt, ann)?;
    state.wounded(hurt, ann, 10);
    ticks(&mut state, 1).await;
    let came = kin
        .iter()
        .filter(|&&wolf| state.world.combatant(wolf) == Some(ann))
        .count();
    assert_eq!(came, CALL_MOST);
    assert_eq!(state.world.combatant(zombie), None);
    Ok(())
}

/// Ann hides in the middle of a fight: the wolf loses her and walks to where she was.
#[tokio::test]
async fn a_creature_looks_where_its_foe_hid() -> Result<(), String> {
    let (mut state, _rx, ann, _) = on_land(|_, _| false).await?;
    let wolf = beast(
        &mut state,
        WOLF,
        Point3D::new(18, 20, 0),
        Temper::Aggressive,
    )?;
    attack(&mut state, wolf, ann)?;
    ticks(&mut state, 5).await;
    let hide = GameCommand::Hide {
        mobile: ann,
        stealth_steps: 0,
    };
    run(&mut state, hide)?;
    ticks(&mut state, 2).await;
    assert_eq!(state.world.combatant(wolf), None, "it lost her");
    assert!(at(&state, wolf)?.chebyshev_distance(ANN_AT) < CHASE_RANGE);
    let mut there = false;
    for _ in 0..100 {
        state.run_tick(0.05).await;
        there |= at(&state, wolf)? == ANN_AT;
    }
    assert!(there, "it goes to where she was");
    Ok(())
}
