//! `Grapple` (RFC-0041 §3), as a player asks for it and as everyone sees it.

use super::floor1::replays;
use super::leap_and_taunt::{Pick, asks, rest, stamina, told};
use super::physical_verbs::{drain_sent, speech_packet};
use super::portals::{ANN, BOB, both_below, expel, plaza, run};
use super::*;
use crate::creatures::{Step, step_commands};
use uo_ecsr::{CreatureStats, DamageRange, GRAPPLE_STAMINA, HOLD_STAMINA, PhysicalAction, Stats};
use uo_types::MobileFlags;

/// Ann and Bob side by side on the plaza, Ann the stronger.
pub(super) async fn side_by_side()
-> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Serial), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    let (facet, spawn) = state.config.spawn;
    let beside = Point3D::new(spawn.x, spawn.y + 1, spawn.z);
    let go = GameCommand::Teleport {
        mobile: bob,
        facet,
        to: beside,
    };
    run(&mut state, go)?;
    rest(&mut state, ann, 60)?;
    drain_sent(&mut rx);
    Ok((state, rx, ann, bob))
}

/// Whether the last drawing of `mobile` that `viewer` was sent says it cannot walk.
fn drawn_held(
    packets: &[(SessionId, ServerPacket)],
    viewer: SessionId,
    mobile: Serial,
) -> Option<bool> {
    let flags = packets.iter().filter(|(to, _)| *to == viewer);
    let mut flags = flags.filter_map(|(_, packet)| match packet {
        ServerPacket::DrawGamePlayer { serial, flags, .. }
        | ServerPacket::MobileMoving { serial, flags, .. }
        | ServerPacket::MobileIncoming { serial, flags, .. }
            if *serial == mobile =>
        {
            Some(MobileFlags::from_wire(*flags).frozen())
        }
        _ => None,
    });
    flags.next_back()
}

fn heard(packets: &[(SessionId, ServerPacket)], who: SessionId, line: &str) -> bool {
    packets.iter().any(|(to, packet)| {
        *to == who && matches!(packet, ServerPacket::UnicodeMessage { text, .. } if text == line)
    })
}

/// Bob, held, cannot walk and both clients know it; `let go` frees him. The op-log replays it.
#[tokio::test]
async fn whoever_is_held_cannot_walk_until_let_go() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = side_by_side().await?;
    let packets = asks(&mut state, &mut rx, "grapple", Pick::Thing(bob)).await;
    assert_eq!(state.world.grappled_by(bob), Some(ann));
    assert_eq!(stamina(&state, ann), 60 - GRAPPLE_STAMINA);
    assert_eq!(drawn_held(&packets, BOB, bob), Some(true), "his client");
    assert_eq!(drawn_held(&packets, ANN, bob), Some(true), "and hers");
    assert!(heard(&packets, BOB, "Ann agarra você: não dá para andar!"));

    let stood = state.world.mobile_snapshot(bob).map(|b| b.pos);
    for sequence in 0..2 {
        state
            .handle_move_request(BOB, Direction::South, false, sequence)
            .await;
    }
    let packets = drain_sent(&mut rx);
    let refused = |(to, packet): &(SessionId, ServerPacket)| {
        *to == BOB && matches!(packet, ServerPacket::MoveReject { .. })
    };
    assert!(packets.iter().any(refused));
    assert_eq!(state.world.mobile_snapshot(bob).map(|b| b.pos), stood);

    let version = ClientVersion::default();
    state
        .handle_packet(ANN, version, speech_packet("let go"))
        .await;
    let packets = drain_sent(&mut rx);
    assert_eq!(state.world.holds(), []);
    assert_eq!(drawn_held(&packets, BOB, bob), Some(false));
    assert_eq!(drawn_held(&packets, ANN, bob), Some(false));
    assert!(heard(&packets, BOB, "Você já pode andar de novo."));
    state
        .handle_packet(ANN, version, speech_packet("let go"))
        .await;
    assert!(told(&drain_sent(&mut rx), "You hold nobody."));
    state.run_tick(0.05).await;
    assert!(replays(&state)? > 0);
    Ok(())
}

/// Each second of a hold tires the grappler, until it has no breath left and the hold ends.
#[tokio::test]
async fn a_hold_lasts_as_long_as_the_breath_of_the_grappler() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = side_by_side().await?;
    rest(&mut state, ann, GRAPPLE_STAMINA + 2 * HOLD_STAMINA)?;
    asks(&mut state, &mut rx, "grapple", Pick::Thing(bob)).await;
    let cost = state.world.hold_cost(ann, bob);
    assert_eq!(cost, HOLD_STAMINA, "an equal");
    let mut ticks = 0;
    while state.world.grappled_by(bob).is_some() {
        state.run_tick(0.05).await;
        ticks += 1;
        assert!(ticks < 200, "it ends");
    }
    assert!(
        (60..=61).contains(&ticks),
        "{ticks} ticks: two seconds paid, not the third"
    );
    assert!(stamina(&state, ann) < cost, "out of breath");
    let packets = drain_sent(&mut rx);
    assert_eq!(drawn_held(&packets, BOB, bob), Some(false));
    assert!(told(&packets, "Você não segura mais Bob."));
    assert!(replays(&state)? > 0);
    Ok(())
}

/// A creature of `temper` and `strength` at `at`.
fn beast(
    state: &mut ShardState,
    at: Point3D,
    temper: Temper,
    strength: u16,
) -> Result<Serial, String> {
    let stats = CreatureStats {
        hits: 50,
        stats: Stats {
            str_val: strength,
            dex_val: 20,
            int_val: 10,
        },
        damage: DamageRange { min: 1, max: 1 },
        skills: Vec::new(),
    };
    let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: "a wolf".to_string(),
        key: Some(RuleKey::of("wolf")),
        body: 0x00E1,
        hue: 0,
        facet: state.config.spawn.0,
        at,
        home: at,
        range: 0,
        temper,
        stats: Some(stats),
    });
    run(state, spawn)?.ok_or_else(|| "a wolf".to_string())
}

/// A creature that is held fights whoever holds it, from where it stands, and one too strong,
/// too far or that nobody can harm is not held at all.
#[tokio::test]
async fn a_held_creature_fights_back_where_it_stands() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = side_by_side().await?;
    let (_, spawn) = state.config.spawn;
    let near = |dx| Point3D::new(spawn.x - dx, spawn.y, spawn.z);
    let wolf = beast(&mut state, near(1), Temper::Calm, 5)?;
    let guard = beast(&mut state, near(1), Temper::Guard, 5)?;
    let far = beast(&mut state, near(4), Temper::Calm, 5)?;
    let ogre = beast(&mut state, near(1), Temper::Calm, 200)?;
    let rested = stamina(&state, ann);
    for (who, target) in [
        ("herself", ann),
        ("a guard", guard),
        ("one too far", far),
        ("one too strong", ogre),
    ] {
        let packets = asks(&mut state, &mut rx, "grapple", Pick::Thing(target)).await;
        assert!(told(&packets, "You cannot take hold of that."), "{who}");
        assert_eq!(state.world.holds(), [], "{who}");
    }
    assert_eq!(stamina(&state, ann), rested, "a refusal costs nothing");

    asks(&mut state, &mut rx, "grapple", Pick::Thing(wolf)).await;
    assert_eq!(state.world.combatant(wolf), Some(ann), "it fights her");
    assert!(state.world.hold_cost(ann, wolf) < HOLD_STAMINA);
    let packets = asks(&mut state, &mut rx, "grapple", Pick::Thing(bob)).await;
    assert!(
        told(&packets, "You cannot take hold of that."),
        "one a time"
    );
    let step = Step {
        mobile: wolf,
        direction: Direction::West,
        running: false,
    };
    for command in step_commands(&state.world, step) {
        run(&mut state, command)?;
    }
    let seen = state.world.mobile_snapshot(wolf);
    let seen = seen.map_err(|e| e.to_string())?;
    assert_eq!((seen.pos, seen.direction), (near(1), Direction::West));
    assert!(step_commands(&state.world, step).is_empty());
    state.run_tick(0.05).await;

    rest(&mut state, ann, GRAPPLE_STAMINA - 1)?;
    asks(&mut state, &mut rx, "grapple", Pick::Thing(wolf)).await;
    let go = GameCommand::Teleport {
        mobile: ann,
        facet: Facet::Felucca,
        to: near(3),
    };
    run(&mut state, go)?;
    drain_sent(&mut rx);
    state.run_tick(0.05).await;
    assert_eq!(state.world.holds(), [], "she left her tile");
    let packets = drain_sent(&mut rx);
    assert_eq!(drawn_held(&packets, BOB, wolf), Some(false));
    let packets = asks(&mut state, &mut rx, "grapple", Pick::Thing(far)).await;
    assert!(told(&packets, "You are too tired for that."));
    Ok(())
}

/// What ends a hold from outside: someone shoves one of the two, or the held one dies.
#[tokio::test]
async fn a_shove_or_a_death_ends_a_hold() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = side_by_side().await?;
    asks(&mut state, &mut rx, "grapple", Pick::Thing(bob)).await;
    let shove = PhysicalAction::Shove {
        target: ann,
        direction: Direction::North,
    };
    let shoved = state.perform_action(bob, shove).await;
    shoved.map_err(|e| format!("he shoves her: {e:?}"))?;
    state.run_tick(0.05).await;
    assert_eq!(state.world.holds(), []);
    let packets = drain_sent(&mut rx);
    assert_eq!(drawn_held(&packets, BOB, bob), Some(false));
    assert_eq!(drawn_held(&packets, ANN, bob), Some(false));
    assert!(told(&packets, "Você não segura mais Bob."));

    let (_, spawn) = state.config.spawn;
    let (facet, stands) = (
        state.config.spawn.0,
        Point3D::new(spawn.x, spawn.y, spawn.z),
    );
    let back = GameCommand::Teleport {
        mobile: ann,
        facet,
        to: stands,
    };
    run(&mut state, back)?;
    rest(&mut state, ann, 60)?;
    let wolf = beast(&mut state, spawn, Temper::Calm, 5)?;
    asks(&mut state, &mut rx, "grapple", Pick::Thing(wolf)).await;
    assert_eq!(state.world.grappled_by(wolf), Some(ann));
    let blow = GameCommand::Combat(CombatCmd::Strike {
        attacker: bob,
        defender: wolf,
        damage: 50,
    });
    run(&mut state, blow)?;
    state.run_tick(0.05).await;
    assert_eq!(state.world.holds(), []);
    let farewell = |(_, packet): &(SessionId, ServerPacket)| {
        matches!(packet, ServerPacket::UnicodeMessage { text, .. }
            if text.starts_with("You no longer hold"))
    };
    let packets = drain_sent(&mut rx);
    assert!(!packets.iter().any(farewell), "the wolf has no name now");
    assert!(replays(&state)? > 0);
    Ok(())
}

/// Whom Ann does not see she cannot hold, and the refusal says no more than any other. To hold
/// an innocent is a crime, and the breath it took comes back.
#[tokio::test]
async fn a_hold_is_a_crime_and_nobody_holds_what_it_does_not_see() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = side_by_side().await?;
    let hide = GameCommand::Hide {
        mobile: bob,
        stealth_steps: 0,
    };
    run(&mut state, hide)?;
    let packets = asks(&mut state, &mut rx, "grapple", Pick::Thing(bob)).await;
    assert!(told(&packets, "You cannot take hold of that."));
    assert_eq!((state.world.holds(), stamina(&state, ann)), (vec![], 60));

    run(&mut state, GameCommand::Reveal { mobile: bob })?;
    assert_eq!(state.notoriety_for(Some(bob), ann), Notoriety::Innocent);
    asks(&mut state, &mut rx, "grapple", Pick::Thing(bob)).await;
    assert_eq!(state.world.grappled_by(bob), Some(ann));
    assert_eq!(state.notoriety_for(Some(bob), ann), Notoriety::Criminal);

    let version = ClientVersion::default();
    let word = speech_packet("let go");
    state.handle_packet(ANN, version, word).await;
    let spent = stamina(&state, ann);
    for _ in 0..=crate::regen::STAM_PERIOD {
        state.run_tick(0.05).await;
    }
    assert_eq!(stamina(&state, ann), spent + 1, "she gets her breath back");
    Ok(())
}

/// Whoever is held in a room with a stair does not climb it, and hears why; let go, it does.
/// Whoever is held where there is no stair hears nothing of one (#682).
#[tokio::test]
async fn whoever_is_held_takes_no_stair() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = side_by_side().await?;
    let origin = Point3D::new(1_600, 1_600, 0);
    let raise = uo_ecsr::StructureCmd::RaiseStructure {
        facet: Facet::Trammel,
        origin,
        rotation: 0,
        plan: crate::compile_place("inn_tavern")?,
    };
    run(&mut state, GameCommand::Structure(raise))?;
    // The hall, whose stair goes up from anywhere in it, and the street.
    let hall = Point3D::new(origin.x + 3, origin.y + 8, 0);
    let street = Point3D::new(origin.x - 20, origin.y, 0);
    let line = "Ann segura você: não dá para usar a escada!";
    let place = |state: &ShardState| state.world.entity_placement(bob).map(|(_, at)| at);
    let version = ClientVersion::default();
    for (at, climbs) in [(hall, true), (street, false)] {
        let beside = Point3D::new(at.x + 1, at.y, at.z);
        for (mobile, to) in [(bob, at), (ann, beside)] {
            let facet = Facet::Trammel;
            run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
        }
        asks(&mut state, &mut rx, "grapple", Pick::Thing(bob)).await;
        assert_eq!(state.world.grappled_by(bob), Some(ann));

        state.open_the_door_ahead(BOB).await;
        assert_eq!(place(&state), Some(at), "he stays");
        assert_eq!(state.world.grappled_by(bob), Some(ann), "and is held yet");
        assert_eq!(heard(&drain_sent(&mut rx), BOB, line), climbs);

        let let_go = speech_packet("let go");
        state.handle_packet(ANN, version, let_go).await;
        state.open_the_door_ahead(BOB).await;
        assert_eq!(place(&state) != Some(at), climbs, "nobody holds him");
        assert!(!heard(&drain_sent(&mut rx), BOB, line));
    }
    state.run_tick(0.05).await;
    assert!(replays(&state)? > 0);
    Ok(())
}

/// Whoever is held on an open portal does not go through it from its menu either, and hears why;
/// let go, it does (#452).
#[tokio::test]
async fn whoever_is_held_enters_no_portal() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = side_by_side().await?;
    let gates = state.world.portal_gates();
    let blue = gates.into_iter().find(|(_, gate)| gate.open);
    let (blue, _) = blue.ok_or("an open portal")?;
    let at = state.world.ground_item(blue).map_err(|e| e.to_string())?;
    let beside = Point3D::new(at.pos.x, at.pos.y + 1, at.pos.z);
    for (mobile, to) in [(ann, beside), (bob, at.pos)] {
        let facet = at.facet;
        run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
    }
    asks(&mut state, &mut rx, "grapple", Pick::Thing(bob)).await;
    assert_eq!(state.world.grappled_by(bob), Some(ann));

    let enter = crate::context_menu::Act::Enter.index();
    state.handle_menu_pick(BOB, blue, enter).await;
    let stands = state.world.mobile_snapshot(bob).map(|b| (b.facet, b.pos));
    assert_eq!(stands, Ok((at.facet, at.pos)), "he stays");
    assert_eq!(state.world.grappled_by(bob), Some(ann), "and is held yet");
    let packets = drain_sent(&mut rx);
    assert!(heard(
        &packets,
        BOB,
        "Ann segura você: não dá para entrar no portal!"
    ));

    let version = ClientVersion::default();
    state
        .handle_packet(ANN, version, speech_packet("let go"))
        .await;
    state.handle_menu_pick(BOB, blue, enter).await;
    let below = state.world.mobile_snapshot(bob).map(|b| b.facet);
    assert_eq!(below.ok(), uo_ecsr::floor_facet(1));
    state.run_tick(0.05).await;
    assert!(replays(&state)? > 0);
    Ok(())
}

/// A pet somebody holds does not follow its master through a portal: it stays in the hold, its
/// master hears so once, and it is the master's as before. One that nobody holds goes along, and
/// so does one its own master held, who let go by leaving (#650).
#[tokio::test]
async fn a_held_pet_stays_when_its_master_enters_a_portal() -> Result<(), String> {
    for holder in ["Ann", "its master", "nobody"] {
        let (mut state, mut rx, ann, bob) = side_by_side().await?;
        let gates = state.world.portal_gates();
        let blue = gates.into_iter().find(|(_, gate)| gate.open);
        let (blue, _) = blue.ok_or("an open portal")?;
        let at = state.world.ground_item(blue).map_err(|e| e.to_string())?;
        let beside = |dy| Point3D::new(at.pos.x, at.pos.y + dy, at.pos.z);
        for (mobile, to) in [(bob, at.pos), (ann, beside(2))] {
            let facet = at.facet;
            run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
        }
        let wolf = beast(&mut state, beside(1), Temper::Calm, 10)?;
        let tame = GameCommand::Creature(CreatureCmd::Tame {
            tamer: bob,
            creature: wolf,
        });
        run(&mut state, tame)?;
        let order = state.world.pet_order(wolf);
        let by = match holder {
            "Ann" => Some(ann),
            "its master" => Some(bob),
            _ => None,
        };
        if let Some(by) = by {
            rest(&mut state, by, 60)?;
            let hold = PhysicalAction::Grapple { target: wolf };
            let held = state.perform_action(by, hold).await;
            held.map_err(|e| format!("{holder}: {e:?}"))?;
        }
        assert_eq!(state.world.grappled_by(wolf), by);

        let enter = crate::context_menu::Act::Enter.index();
        state.handle_menu_pick(BOB, blue, enter).await;
        for _ in 0..3 {
            state.run_tick(0.05).await;
        }
        let place = |mobile| state.world.entity_placement(mobile);
        let went = place(bob).map(|(facet, _)| facet);
        assert_eq!(went, uo_ecsr::floor_facet(1));
        let stays = by == Some(ann);
        if stays {
            assert_eq!(place(wolf), Some((at.facet, beside(1))), "it stays");
            assert_eq!(state.world.grappled_by(wolf), by, "held yet");
        } else {
            assert_eq!(place(wolf), place(bob), "{holder}: it went along");
        }
        let packets = drain_sent(&mut rx);
        let line = "Alguém segura a wolf, que fica para trás.";
        let told = packets.iter().filter(|&packet| {
            let packet = std::slice::from_ref(packet);
            heard(packet, BOB, line)
        });
        assert_eq!(told.count(), usize::from(stays), "{holder}");
        assert_eq!(state.world.controlled_by(wolf), Some(bob));
        assert_eq!(state.world.pet_order(wolf), order);
        assert!(replays(&state)? > 0);
    }
    Ok(())
}

/// Bob on the first floor with the wolf he tamed beside him, and Ann holding it. Returns the wolf
/// after them.
async fn a_wolf_held_below()
-> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Serial), String> {
    let (mut state, mut rx, ann, bob) = side_by_side().await?;
    both_below(&mut state, ann, bob)?;
    let (floor, at) = state.world.entity_placement(bob).ok_or("Bob's place")?;
    let wolf = beast(&mut state, at, Temper::Calm, 10)?;
    let go = GameCommand::Teleport {
        mobile: wolf,
        facet: floor,
        to: at,
    };
    run(&mut state, go)?;
    let tame = GameCommand::Creature(CreatureCmd::Tame {
        tamer: bob,
        creature: wolf,
    });
    run(&mut state, tame)?;
    let hold = state.world.grapple(ann, wolf);
    hold.map_err(|e| e.to_string())?;
    drain_sent(&mut rx);
    Ok((state, rx, bob, wolf))
}

/// What Bob hears when he walks off and the wolf is held.
const LEFT_BEHIND: &str = "Alguém segura a wolf, que fica para trás.";

/// The floor that closes breaks every hold: a pet held on it is cast out beside its master, who
/// hears of nobody left behind (#650).
#[tokio::test]
async fn a_closing_floor_takes_a_held_pet_too() -> Result<(), String> {
    let (mut state, mut rx, bob, wolf) = a_wolf_held_below().await?;
    let place = |state: &ShardState, mobile| state.world.entity_placement(mobile);
    let floor = place(&state, bob).map(|(facet, _)| facet);
    expel(&mut state).await?;
    assert_ne!(place(&state, bob).map(|(facet, _)| facet), floor);
    assert_eq!(place(&state, wolf), place(&state, bob));
    assert!(!heard(&drain_sent(&mut rx), BOB, LEFT_BEHIND));
    Ok(())
}

/// Whoever is put somewhere else takes a held pet along, out of a hold that still stood: the
/// holder stays where she is, so nothing but the pet's going ends it (#650).
#[tokio::test]
async fn a_master_put_elsewhere_takes_a_held_pet_from_its_holder() -> Result<(), String> {
    let (mut state, mut rx, bob, wolf) = a_wolf_held_below().await?;
    let from = state.world.entity_placement(bob).ok_or("Bob's place")?;
    let (facet, to) = state.config.spawn;
    let put = GameCommand::Teleport {
        mobile: bob,
        facet,
        to,
    };
    run(&mut state, put)?;
    assert!(state.world.grappled_by(wolf).is_some(), "held yet");
    state.bring_pets(bob, from).await;
    assert_eq!(state.world.entity_placement(wolf), Some((facet, to)));
    assert_eq!(state.world.grappled_by(wolf), None);
    assert!(!heard(&drain_sent(&mut rx), BOB, LEFT_BEHIND));
    Ok(())
}
