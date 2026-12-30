//! Whom creatures fight (RFC-0051), on a shard that ticks: several players, several creatures.

use super::floor1::replays;
use super::leap_and_taunt::{Pick, asks, told};
use super::portals::{plaza, run};
use super::*;
use crate::fight_numbers::{TAUNT_HOLD, TURN_HOLD};

/// Runs `count` ticks.
async fn ticks(state: &mut ShardState, count: u64) {
    for _ in 0..count {
        state.run_tick(0.05).await;
    }
}

/// A creature of `temper` `dx` tiles east and `dy` south of the plaza's middle, with 1,000 hits
/// and blows of 1.
fn creature(
    state: &mut ShardState,
    (dx, dy): (u16, u16),
    temper: Temper,
    int_val: u16,
) -> Result<Serial, String> {
    let (facet, spawn) = state.config.spawn;
    let at = Point3D::new(spawn.x + dx, spawn.y + dy, spawn.z);
    let stats = CreatureStats {
        hits: 1_000,
        stats: Stats {
            str_val: 10,
            int_val,
            ..Stats::default()
        },
        damage: DamageRange { min: 1, max: 1 },
        skills: Vec::new(),
    };
    let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: "a wolf".to_string(),
        key: Some(RuleKey::of("wolf")),
        body: 0x00E1,
        hue: 0,
        facet,
        at,
        home: at,
        range: 0,
        temper,
        stats: Some(stats),
    });
    run(state, spawn)?.ok_or_else(|| "a wolf".to_string())
}

/// A wolf fights whoever hurts it most. When its foe is knocked out it goes for the other at
/// once, and the op-log replays the whole fight.
#[tokio::test]
async fn a_wolf_turns_on_whoever_hurts_it_and_then_on_who_is_left() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = plaza().await?;
    let wolf = creature(&mut state, (0, 1), Temper::Aggressive, 20)?;
    let target = Some(ann);
    run(
        &mut state,
        GameCommand::Combat(CombatCmd::Attack {
            mobile: wolf,
            target,
        }),
    )?;
    ticks(&mut state, 60).await;
    assert_eq!(
        state.world.combatant(wolf),
        Some(ann),
        "nobody else did a thing"
    );

    state.swing(bob, wolf, 9, Some(300)).await;
    ticks(&mut state, 11).await;
    assert_eq!(state.world.combatant(wolf), Some(bob), "off Ann");

    let hits = state.world.vitals_of(bob).map_err(|e| e.to_string())?.hits;
    let blow = GameCommand::Combat(CombatCmd::Strike {
        attacker: wolf,
        defender: bob,
        damage: hits,
    });
    run(&mut state, blow)?;
    assert!(state.world.downed(bob).is_some());
    assert_eq!(
        state.world.combatant(wolf),
        None,
        "it lets go of the fallen"
    );
    ticks(&mut state, 1).await;
    assert_eq!(state.world.combatant(wolf), Some(ann), "and takes the next");
    assert!(replays(&state)? > 0);
    Ok(())
}

/// A taunt holds a creature on the taunter while others hurt it more, and wears off.
#[tokio::test]
async fn a_taunt_holds_for_a_while() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    let wolf = creature(&mut state, (0, 2), Temper::Aggressive, 20)?;
    let target = Some(bob);
    run(
        &mut state,
        GameCommand::Combat(CombatCmd::Attack {
            mobile: wolf,
            target,
        }),
    )?;
    ticks(&mut state, 1).await;
    asks(&mut state, &mut rx, "taunt", Pick::Thing(wolf)).await;
    for _ in 0..TAUNT_HOLD / 20 {
        assert_eq!(state.world.combatant(wolf), Some(ann));
        state.swing(bob, wolf, 9, Some(100)).await;
        ticks(&mut state, 20).await;
    }
    ticks(&mut state, TURN_HOLD).await;
    assert_eq!(
        state.world.combatant(wolf),
        Some(bob),
        "he hurt it far more"
    );
    Ok(())
}

/// Of two who come near, a pack goes for the more dangerous one, and scrutinizing either tells
/// how much of a threat it is.
#[tokio::test]
async fn a_pack_goes_for_the_more_dangerous() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    for (layer, graphic) in [(Layer::InnerTorso, 0x1415), (Layer::TwoHanded, 0x143E)] {
        run(
            &mut state,
            GameCommand::GiveWornItem {
                mobile: bob,
                layer,
                graphic,
                hue: 0,
            },
        )?;
    }
    let pack = [(3, 3), (4, 3), (3, 4)].map(|at| creature(&mut state, at, Temper::Aggressive, 20));
    state.startle_near(ann);
    ticks(&mut state, 1).await;
    for wolf in pack {
        assert_eq!(state.world.combatant(wolf?), Some(bob), "armed and plated");
    }
    let threat = |state: &ShardState, who| {
        crate::threat::threat_of(&state.config.content, &state.world, who)
    };
    let (hers, his) = (threat(&state, ann), threat(&state, bob));
    assert!(hers < his, "{hers} {his}");
    for (who, threat) in [(ann, hers), (bob, his)] {
        let packets = asks(&mut state, &mut rx, "scrutinize", Pick::Thing(who)).await;
        assert!(told(&packets, &format!("Threat: {threat}.")), "{packets:?}");
    }
    Ok(())
}
