//! A crime is known to those who saw it, and to no one else (RFC-0038 §6, §8).

use super::law::{FLOOR1_POS, PLAZA, drain_packets, guard_count, law_shard, spawn_player};
use super::*;
use crate::command::CommandRules;
use crate::death::Cause;
use crate::law::{AGGRESSION_TICKS, CRIMINAL_TICKS, GUARD_CALL_TICKS, WITNESS_RANGE};
use crate::replay::replay;

/// How `who` see `target`, in order.
fn looks(state: &ShardState, target: Serial, who: &[Serial]) -> Vec<Notoriety> {
    who.iter()
        .map(|&viewer| state.notoriety_for(Some(viewer), target))
        .collect()
}

fn stand(state: &mut ShardState, mobile: Serial, facet: Facet, at: Point3D) -> Result<(), String> {
    let to = at;
    state
        .apply_command(GameCommand::Teleport { mobile, facet, to })
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

/// `count` players named by a letter, all on the plaza.
fn people(state: &mut ShardState, count: u64) -> Result<Vec<Serial>, String> {
    (1..=count)
        .map(|n| spawn_player(state, n, &format!("Player{n}"), SessionId(n)))
        .collect()
}

#[tokio::test]
async fn a_crime_is_known_to_those_who_see_it() -> Result<(), String> {
    let (mut state, mut rx) = law_shard(None, false)?;
    let who = people(&mut state, 8)?;
    let &[ann, bob, near, behind, far, dead, down, gone] = who.as_slice() else {
        return Err("eight people".to_string());
    };
    // A ridge along x = 12 hides who stands past it.
    state.config.terrain = Some(ridge_terrain()?);
    let ground = Facet::Felucca;
    for (mobile, x, y) in [
        (ann, 9, 20),
        (bob, 8, 20),
        (near, 5, 20),
        (behind, 15, 20),
        (far, 9, 20 + WITNESS_RANGE + 1),
        (dead, 9, 21),
        (down, 9, 22),
        (gone, 9, 23),
    ] {
        stand(&mut state, mobile, ground, Point3D::new(x, y, 0))?;
    }
    state.world.kill(dead).map_err(|e| e.to_string())?;
    assert!(state.world.dead(dead).is_some());
    state.enlist_explorer(down);
    let fell = state.world.knock_out(down, None, 0, 1_000);
    fell.map_err(|e| e.to_string())?;
    assert!(state.world.downed(down).is_some());
    let log_out = GameCommand::LogOut { mobile: gone };
    state.apply_command(log_out).map_err(|e| format!("{e:?}"))?;
    while rx.try_recv().is_ok() {}

    state.harm(ann, bob).await;

    assert_eq!(
        looks(&state, ann, &[ann, bob, near]),
        [Notoriety::Criminal; 3]
    );
    assert_eq!(
        looks(&state, ann, &[behind, far, dead, down, gone]),
        [Notoriety::Innocent; 5]
    );
    // Each client is told what its own player knows.
    let mut told = BTreeMap::new();
    while let Ok(command) = rx.try_recv() {
        if let NetCommand::Send {
            session,
            packet: ServerPacket::MobileMoving {
                serial, notoriety, ..
            },
        } = command
            && serial == ann
        {
            told.insert(session, notoriety);
        }
    }
    assert_eq!(told.get(&SessionId(3)), Some(&Notoriety::Criminal));
    assert_eq!(told.get(&SessionId(4)), Some(&Notoriety::Innocent));

    // Someone who comes round the ridge later learns of the next blow alone.
    stand(&mut state, behind, ground, Point3D::new(10, 20, 0))?;
    assert_eq!(looks(&state, ann, &[behind]), [Notoriety::Innocent]);
    state.tick += 100;
    state.harm(ann, bob).await;
    assert_eq!(looks(&state, ann, &[behind]), [Notoriety::Criminal]);
    state.tick += CRIMINAL_TICKS;
    state.run_law().await;
    assert_eq!(looks(&state, ann, &[behind]), [Notoriety::Innocent]);
    Ok(())
}

#[tokio::test]
async fn nobody_knows_who_did_it_when_the_doer_is_hidden() -> Result<(), String> {
    let (mut state, _rx) = law_shard(None, false)?;
    let who = people(&mut state, 3)?;
    let &[ann, bob, near] = who.as_slice() else {
        return Err("three people".to_string());
    };
    state.world.hide(ann, 0).map_err(|e| e.to_string())?;
    state.harm(ann, bob).await;
    assert_eq!(
        looks(&state, ann, &[ann, near]),
        [Notoriety::Criminal, Notoriety::Innocent]
    );
    Ok(())
}

/// Whoever does a crime in town that nobody sees hears that it is a crime, and nothing of guards:
/// nobody could call them. It hears of them with the first crime that somebody sees, and that they
/// can no longer be called only after that.
#[tokio::test]
async fn a_criminal_nobody_saw_hears_nothing_of_guards() -> Result<(), String> {
    let (mut state, mut rx) = law_shard(None, false)?;
    let who = people(&mut state, 2)?;
    let &[ann, bob] = who.as_slice() else {
        return Err("two people".to_string());
    };
    let hears = |line: &str, rx: &mut mpsc::Receiver<NetCommand>| {
        let packets = drain_packets(rx, SessionId(1));
        let told = said(&packets, line);
        (told, said(&packets, "You've committed a criminal act!!"))
    };
    let (can, cannot) = (
        "Guards can now be called on you!",
        "Guards can no longer be called on you.",
    );
    state.world.hide(ann, 0).map_err(|e| e.to_string())?;
    state.harm(ann, bob).await;
    assert_eq!(hears(can, &mut rx), (false, true));
    assert!(!state.guard_candidate(bob, ann));
    state.tick += GUARD_CALL_TICKS;
    state.run_law().await;
    assert_eq!(hears(cannot, &mut rx), (false, false));

    // The next blow falls while the first crime is fresh, and Bob sees whose it is.
    state.harm(ann, bob).await;
    assert_eq!(hears(can, &mut rx), (false, false), "still hidden");
    state.world.reveal(ann).map_err(|e| e.to_string())?;
    state.harm(ann, bob).await;
    assert_eq!(hears(can, &mut rx), (true, false));
    assert!(state.guard_candidate(bob, ann));
    state.harm(ann, bob).await;
    assert_eq!(hears(can, &mut rx), (false, false), "once is enough");
    state.tick += GUARD_CALL_TICKS;
    state.run_law().await;
    assert_eq!(hears(cannot, &mut rx), (true, false));
    Ok(())
}

#[tokio::test]
async fn guards_come_only_for_a_criminal_the_caller_knows() -> Result<(), String> {
    let (mut state, _rx) = law_shard(None, false)?;
    let who = people(&mut state, 4)?;
    let &[ann, bob, saw, did_not] = who.as_slice() else {
        return Err("four people".to_string());
    };
    let away = Point3D::new(PLAZA.x, PLAZA.y + WITNESS_RANGE + 1, PLAZA.z);
    stand(&mut state, did_not, Facet::Felucca, away)?;
    state.harm(ann, bob).await;
    state.call_guards(did_not).await;
    assert_eq!(guard_count(&state), 0, "nobody told them");
    state.call_guards(saw).await;
    assert_eq!(guard_count(&state), 1);
    Ok(())
}

#[tokio::test]
async fn a_murder_is_remembered_by_those_who_saw_it_and_by_the_victim() -> Result<(), String> {
    let db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (mut state, _rx) = law_shard(Some(db), false)?;
    let who = people(&mut state, 5)?;
    let &[ann, bob, saw_all, saw_the_end, away] = who.as_slice() else {
        return Err("five people".to_string());
    };
    let elsewhere = Point3D::new(PLAZA.x + 40, PLAZA.y, PLAZA.z);
    for mobile in [saw_the_end, away] {
        stand(&mut state, mobile, Facet::Felucca, elsewhere)?;
    }
    state.run_tick(0.05).await;
    state.harm(ann, bob).await;
    // Bob fights back, so what follows is no new crime, and whoever comes now saw none.
    state.harm(bob, ann).await;
    stand(&mut state, saw_the_end, Facet::Felucca, PLAZA)?;
    state.swing(ann, bob, 0, Some(200)).await;

    assert!(state.world.dead(bob).is_some());
    assert_eq!(state.world.murders(ann), 1);
    // What was done is logged at its own tick.
    state.run_tick(0.05).await;
    // Two minutes later the crime is forgotten, and the murder is not.
    state.tick += CRIMINAL_TICKS.max(AGGRESSION_TICKS);
    state.run_law().await;
    assert_eq!(
        looks(&state, ann, &[ann, bob, saw_all, saw_the_end]),
        [Notoriety::Murderer; 4]
    );
    assert_eq!(looks(&state, ann, &[away]), [Notoriety::Innocent]);

    // Another one, seen by one of them: they know of both, and the rest of the first alone.
    stand(&mut state, saw_all, Facet::Felucca, elsewhere)?;
    state.swing(ann, saw_the_end, 0, Some(200)).await;
    assert_eq!(state.world.murders(ann), 2);
    assert_eq!(state.world.known_murders(saw_the_end, ann), 2);
    assert_eq!(state.world.known_murders(saw_all, ann), 1);

    state.run_tick(0.05).await;
    let source = state.db.as_ref().ok_or("db")?.load_replay();
    let source = source.map_err(|e| e.to_string())?.ok_or("checkpoint")?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, world) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.known_murders(saw_the_end, ann), 2);
    assert_eq!(world.known_murders(away, ann), 0);
    Ok(())
}

/// Who saw Ann attack somebody else, and then sees Bob fall, does not know that she murdered him.
#[tokio::test]
async fn another_crime_seen_makes_nobody_a_witness_of_a_murder() -> Result<(), String> {
    let (mut state, _rx) = law_shard(None, false)?;
    let who = people(&mut state, 5)?;
    let &[ann, bob, carl, saw_another, saw_bob] = who.as_slice() else {
        return Err("five people".to_string());
    };
    let elsewhere = Point3D::new(PLAZA.x + 40, PLAZA.y, PLAZA.z);
    for mobile in [bob, saw_bob] {
        stand(&mut state, mobile, Facet::Felucca, elsewhere)?;
    }
    state.harm(ann, carl).await;
    stand(&mut state, ann, Facet::Felucca, elsewhere)?;
    assert!(state.poison_mobile(ann, bob, 0).await, "poisoned");
    for mobile in [bob, saw_bob] {
        stand(&mut state, mobile, Facet::Felucca, PLAZA)?;
    }
    let struck = state.world.mobile_snapshot(bob);
    let struck = struck.map_err(|e| e.to_string())?;
    let corpse = state.world.kill(bob).map_err(|e| e.to_string())?;
    let bite = Cause::Poison(Some(ann));
    state.fall(&struck, None, corpse, None, bite).await;
    assert_eq!(state.world.murders(ann), 1);
    assert_eq!(
        looks(&state, ann, &[bob, saw_bob, saw_another, carl]),
        [
            Notoriety::Murderer,
            Notoriety::Murderer,
            Notoriety::Criminal,
            Notoriety::Criminal
        ]
    );
    Ok(())
}

/// Ann strikes Bob on the plaza and both go down to the Labyrinth, where he dies: by her hand
/// or by a creature's, the crime done above makes it a murder, known to who saw it done above
/// and him fall below.
#[tokio::test]
async fn a_death_in_the_labyrinth_of_a_crime_done_above_is_a_murder() -> Result<(), String> {
    let floor1 = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    for by_ann in [true, false] {
        let (mut state, _rx) = law_shard(None, false)?;
        let who = people(&mut state, 5)?;
        let &[ann, bob, saw_both, saw_the_crime, saw_the_death] = who.as_slice() else {
            return Err("five people".to_string());
        };
        stand(&mut state, saw_the_death, floor1, FLOOR1_POS)?;
        state.harm(ann, bob).await;
        for mobile in [ann, bob, saw_both] {
            stand(&mut state, mobile, floor1, FLOOR1_POS)?;
        }
        let killer = if by_ann {
            ann
        } else {
            let orc = state
                .world
                .spawn_mobile("an orc", None, floor1, FLOOR1_POS, Some(0x11));
            let orc = orc.map_err(|e| e.to_string())?;
            let creature = uo_ecsr::Creature {
                home: FLOOR1_POS,
                range: 0,
                temper: Temper::Aggressive,
                damage: None,
            };
            let made = state.world.set_creature(orc, creature);
            made.map_err(|e| e.to_string())?;
            orc
        };
        state.swing(killer, bob, 0, Some(200)).await;
        assert!(state.world.dead(bob).is_some());
        assert_eq!(state.world.murders(ann), 1, "by Ann: {by_ann}");
        for (knower, knows) in [
            (bob, 1),
            (saw_both, 1),
            (saw_the_crime, 0),
            (saw_the_death, 0),
        ] {
            let known = state.world.known_murders(knower, ann);
            assert_eq!(known, knows, "{knower}, by Ann: {by_ann}");
        }
    }
    Ok(())
}

/// A fight that lasts longer than the crime that began it is remembered: whoever sees the last
/// blow knows who struck it, the victim too, unless a bite of poison was the last.
#[tokio::test]
async fn the_victim_knows_who_struck_the_last_blow_however_long_the_fight() -> Result<(), String> {
    for by_poison in [false, true] {
        let (mut state, _rx) = law_shard(None, false)?;
        let who = people(&mut state, 3)?;
        let &[ann, bob, near] = who.as_slice() else {
            return Err("three people".to_string());
        };
        state.harm(ann, bob).await;
        for _ in 0..2 {
            state.harm(bob, ann).await;
            state.tick += CRIMINAL_TICKS / 2;
            state.harm(ann, bob).await;
        }
        state.run_law().await;
        assert!(!state.law.knows_criminal(bob, ann, state.tick), "forgotten");
        let struck = state
            .world
            .mobile_snapshot(bob)
            .map_err(|e| e.to_string())?;
        if by_poison {
            let corpse = state.world.kill(bob).map_err(|e| e.to_string())?;
            let bite = Cause::Poison(Some(ann));
            state.fall(&struck, None, corpse, None, bite).await;
        } else {
            state.swing(ann, bob, 0, Some(200)).await;
        }
        assert_eq!(state.world.murders(ann), 1);
        let knows = u16::from(!by_poison);
        for knower in [bob, near] {
            assert_eq!(state.world.known_murders(knower, ann), knows, "{knower}");
        }
    }
    Ok(())
}

/// Whoever sees poison given knows who gave it; whoever sees it bite does not.
#[tokio::test]
async fn a_bite_of_poison_does_not_tell_who_gave_it() -> Result<(), String> {
    let (mut state, _rx) = law_shard(None, false)?;
    let who = people(&mut state, 4)?;
    let &[ann, bob, saw_it_given, saw_it_bite] = who.as_slice() else {
        return Err("four people".to_string());
    };
    let elsewhere = Point3D::new(PLAZA.x + 40, PLAZA.y, PLAZA.z);
    stand(&mut state, saw_it_bite, Facet::Felucca, elsewhere)?;
    assert!(state.poison_mobile(ann, bob, 0).await, "poisoned");
    stand(&mut state, saw_it_bite, Facet::Felucca, PLAZA)?;
    let hits = |state: &ShardState| state.world.vitals_of(bob).map_or(0, |v| v.hits);
    let before = hits(&state);
    state.tick += 200;
    state.run_poison().await;
    assert!(hits(&state) < before, "the poison bites");
    assert_eq!(
        looks(&state, ann, &[saw_it_given, saw_it_bite]),
        [Notoriety::Criminal, Notoriety::Innocent]
    );
    Ok(())
}
