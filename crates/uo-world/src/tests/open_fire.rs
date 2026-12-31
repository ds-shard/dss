//! Fire in the open hurts whoever is near it (RFC-0067, Emenda 4).

use uo_ecsr::MaterialState;

use super::floor1::{replays, ticks};
use super::portals::{ANN, plaza, run, sent};
use super::*;

/// The plaza, with nothing on it but Ann and Bob.
async fn street() -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Serial), String> {
    let (mut state, rx, ann, bob) = plaza().await?;
    state.config.labyrinth = None;
    Ok((state, rx, ann, bob))
}

/// The tile `dx` east and `dy` south of where Ann and Bob came in.
fn tile(state: &ShardState, dx: u16, dy: u16) -> Point3D {
    let (_, at) = state.config.spawn;
    Point3D::new(at.x + dx, at.y + dy, at.z)
}

/// Sets a chest alight at `at`.
fn light(state: &mut ShardState, at: Point3D) -> Result<Serial, String> {
    let facet = state.config.spawn.0;
    let chest = GameCommand::SpawnItem {
        item_type: "oak_chest".to_string(),
        facet,
        at,
        amount: 1,
        hue: None,
    };
    let chest = run(state, chest)?.ok_or("a chest")?;
    let spark = GameCommand::ApplyStimulus {
        facet,
        at,
        radius: 0,
        target: Some(chest),
        kind: uo_ecsr::StimulusKind::Thermal,
        intensity: 1_000,
        tick: state.tick,
    };
    run(state, spark)?;
    let burning = state.world.material_state(chest).ok().flatten();
    assert!(burning.is_some_and(|it: MaterialState| it.ignited));
    Ok(chest)
}

fn put(state: &mut ShardState, mobile: Serial, to: Point3D) -> Result<(), String> {
    let facet = state.config.spawn.0;
    run(state, GameCommand::Teleport { mobile, facet, to }).map(|_| ())
}

/// Leaves `mobile` with `hits`, by a command so that the log has it.
fn leave(state: &mut ShardState, mobile: Serial, hits: u16) -> Result<(), String> {
    let damage = self::hits(state, mobile)?.saturating_sub(hits);
    let hurt = CombatCmd::Hurt { mobile, damage };
    run(state, GameCommand::Combat(hurt)).map(|_| ())
}

fn hits(state: &ShardState, mobile: Serial) -> Result<u16, String> {
    let vitals = state.world.vitals_of(mobile);
    Ok(vitals.map_err(|e| e.to_string())?.hits)
}

fn wolf(state: &mut ShardState, at: Point3D, hits: u16) -> Result<Serial, String> {
    let spawn = CreatureCmd::SpawnCreature {
        name: "a wolf".to_string(),
        key: None,
        body: 0x00E1,
        hue: 0,
        facet: state.config.spawn.0,
        at,
        home: at,
        range: 0,
        temper: Temper::Aggressive,
        stats: Some(uo_ecsr::CreatureStats {
            hits,
            stats: uo_ecsr::Stats::default(),
            damage: uo_ecsr::DamageRange { min: 1, max: 1 },
            skills: Vec::new(),
        }),
    };
    run(state, GameCommand::Creature(spawn))?.ok_or_else(|| "a wolf".to_string())
}

/// How many hits the packets to Ann say that `mobile` lost, each time it did.
fn told(rx: &mut mpsc::Receiver<NetCommand>, mobile: Serial) -> Vec<u16> {
    let packets = sent(rx).into_iter();
    packets
        .filter_map(|(to, packet)| match packet {
            ServerPacket::Damage { serial, amount } if to == ANN && serial == mobile => {
                Some(amount)
            }
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn standing_on_a_fire_hurts_and_two_tiles_away_does_not() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = street().await?;
    let (fire, far) = (tile(&state, 0, 10), tile(&state, 2, 10));
    put(&mut state, ann, fire)?;
    put(&mut state, bob, far)?;
    let whole = hits(&state, bob)?;
    light(&mut state, fire)?;
    sent(&mut rx);
    ticks(&mut state, 40).await;
    assert_eq!(told(&mut rx, ann), [5, 5], "once a second");
    assert_eq!(hits(&state, bob)?, whole);

    // The fire goes out and nobody is hurt any more.
    ticks(&mut state, 100).await;
    assert!(!state.world.has_active_chemistry());
    sent(&mut rx);
    ticks(&mut state, 40).await;
    assert!(told(&mut rx, ann).is_empty());
    replays(&state)?;
    Ok(())
}

/// A wolf goes through the fire that is between it and Ann, and pays for it as anybody would.
#[tokio::test]
async fn a_creature_that_chases_somebody_across_a_fire_is_burnt() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = street().await?;
    let (stands, away) = (tile(&state, 0, 10), tile(&state, 0, 40));
    put(&mut state, ann, stands)?;
    put(&mut state, bob, away)?;
    // A street on fire from side to side, five tiles deep with the heat. The chests are far enough
    // apart not to burn each other up at once.
    for (dx, dy) in [3, 5]
        .into_iter()
        .flat_map(|dx| (3..=8).map(move |n| (dx, 2 * n)))
    {
        let at = tile(&state, dx, dy);
        light(&mut state, at)?;
    }
    let den = tile(&state, 8, 10);
    let wolf = wolf(&mut state, den, 200)?;
    let target = Some(ann);
    let attack = CombatCmd::Attack {
        mobile: wolf,
        target,
    };
    run(&mut state, GameCommand::Combat(attack))?;
    // What it has left each tick until it can reach Ann, who then may strike back.
    let mut left = vec![200];
    for _ in 0..80 {
        ticks(&mut state, 1).await;
        let at = state.world.mobile_snapshot(wolf);
        if at
            .map_err(|e| e.to_string())?
            .pos
            .chebyshev_distance(stands)
            == 1
        {
            assert!(left.last() < Some(&200), "it was burnt: {left:?}");
            replays(&state)?;
            return Ok(());
        }
        left.push(hits(&state, wolf)?);
    }
    Err(format!("it never got to her: {left:?}"))
}

/// The last hits go to a fire as to a blow (#637): an explorer lies knocked out, a creature dies.
#[tokio::test]
async fn a_fire_that_takes_the_last_hits_knocks_out_or_kills() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = street().await?;
    let (fire, away) = (tile(&state, 0, 10), tile(&state, 0, 40));
    put(&mut state, ann, fire)?;
    put(&mut state, bob, away)?;
    let wolf = wolf(&mut state, fire, 200)?;
    leave(&mut state, ann, 5)?;
    leave(&mut state, wolf, 5)?;
    let charges = |state: &ShardState| {
        let progress = state.world.explorer_progress(ann);
        progress.map(|it| it.knockout_charges).unwrap_or_default()
    };
    let had = charges(&state);
    light(&mut state, fire)?;
    sent(&mut rx);
    ticks(&mut state, 60).await;
    assert!(state.world.downed(ann).is_some());
    assert_eq!(charges(&state), had - 1);
    assert_eq!(told(&mut rx, ann), [5], "nothing more where she lies");
    assert!(state.world.vitals_of(wolf).is_err(), "the wolf is dead");
    let there = state.world.items_in_range(state.config.spawn.0, fire, 0);
    let corpses = there.into_iter().filter(|&item| {
        let graphic = state.world.item_graphic(item);
        graphic == Ok(uo_ecsr::CORPSE_GRAPHIC)
    });
    assert_eq!(corpses.count(), 1);
    replays(&state)?;
    Ok(())
}
