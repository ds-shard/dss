//! `Leap` and `Taunt` (RFC-0041 §3), as a player asks for them: a word, then a pick.

use super::floor1::replays;
use super::physical_verbs::{
    bind_player, drain_sent, last_cursor, speech_packet, target_ground_packet,
    target_object_packet, terrain_test_state,
};
use super::portals::{ANN, BOB, plaza, run};
use super::*;
use uo_ecsr::{LEAP_STAMINA, TAUNT_STAMINA, Vitals};

/// Where Ann picks.
pub(super) enum Pick {
    Tile(Point3D),
    Thing(Serial),
}

/// Ann says `word` and answers its cursor with `pick`. Returns what everybody was sent since.
pub(super) async fn asks(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    word: &str,
    pick: Pick,
) -> Vec<(SessionId, ServerPacket)> {
    let version = ClientVersion::default();
    drain_sent(rx);
    state.handle_packet(ANN, version, speech_packet(word)).await;
    let cursor = last_cursor(&drain_sent(rx), ANN);
    let answer = match pick {
        Pick::Tile(pos) => target_ground_packet(cursor, pos),
        Pick::Thing(serial) => target_object_packet(cursor, serial),
    };
    state.handle_packet(ANN, version, answer).await;
    drain_sent(rx)
}

pub(super) fn told(packets: &[(SessionId, ServerPacket)], line: &str) -> bool {
    packets.iter().any(|(to, packet)| {
        *to == ANN && matches!(packet, ServerPacket::UnicodeMessage { text, .. } if text == line)
    })
}

fn at(state: &ShardState, mobile: Serial) -> Result<Point3D, String> {
    let seen = state.world.mobile_snapshot(mobile);
    seen.map(|s| s.pos).map_err(|e| e.to_string())
}

pub(super) fn stamina(state: &ShardState, mobile: Serial) -> u16 {
    state.world.vitals_of(mobile).map_or(0, |v| v.stam)
}

/// Sets what `mobile` has left of its stamina.
pub(super) fn rest(state: &mut ShardState, mobile: Serial, stam: u16) -> Result<(), String> {
    let vitals = state.world.vitals_of(mobile).map_err(|e| e.to_string())?;
    let vitals = Vitals {
        stam,
        stam_max: vitals.stam_max.max(stam),
        ..vitals
    };
    let set = state.world.set_vitals(mobile, vitals);
    set.map(|_| ()).map_err(|e| e.to_string())
}

/// A creature of `temper` beside `at`, on the plaza.
fn creature(state: &mut ShardState, at: Point3D, temper: Temper) -> Result<Serial, String> {
    let (facet, _) = state.config.spawn;
    let spawn = GameCommand::SpawnCreature {
        name: "a wolf".to_string(),
        body: 0x00E1,
        hue: 0,
        facet,
        at,
        home: at,
        range: 0,
        temper,
        stats: None,
    };
    run(state, spawn)?.ok_or_else(|| "a wolf".to_string())
}

/// The tile (11, 10) of the test land cannot be stood on: a leap crosses it where a step stops.
#[tokio::test]
async fn a_leap_crosses_what_stops_a_step() -> Result<(), String> {
    let (mut state, mut rx) = terrain_test_state();
    let ann = bind_player(&mut state, ANN, "Ann", Point3D::new(10, 10, 0));
    let bob = bind_player(&mut state, BOB, "Bob", Point3D::new(10, 13, 0));
    rest(&mut state, ann, 50)?;
    let step = GameCommand::Move {
        mobile: ann,
        direction: Direction::East,
        running: false,
    };
    run(&mut state, step.clone()).ok();
    assert!(run(&mut state, step).is_err(), "nobody walks onto it");

    let over = Point3D::new(12, 10, 0);
    let packets = asks(&mut state, &mut rx, "leap", Pick::Tile(over)).await;
    assert_eq!(at(&state, ann)?, over);
    assert_eq!(stamina(&state, ann), 50 - 2 * LEAP_STAMINA);
    let drawn = |(to, packet): &(SessionId, ServerPacket)| {
        *to == ANN && matches!(packet, ServerPacket::DrawGamePlayer { pos, .. } if *pos == over)
    };
    assert!(packets.iter().any(drawn), "her client puts her there");
    let seen = |(to, packet): &(SessionId, ServerPacket)| {
        *to == BOB
            && matches!(packet, ServerPacket::MobileMoving { serial, pos, .. }
                if *serial == ann && *pos == over)
    };
    assert!(packets.iter().any(seen), "Bob sees it");
    assert_eq!(at(&state, bob)?, Point3D::new(10, 13, 0));

    // One tile away, too far, and into the hole: refused, at no cost.
    let start = Point3D::new(13, 10, 0);
    let place = state.world.set_mobile_position(ann, Facet::Felucca, start);
    place.map_err(|e| e.to_string())?;
    for ((x, y), line) in [
        ((13, 11), "You cannot leap there."),
        ((13, 14), "You cannot leap there."),
        ((11, 10), "That path is blocked."),
    ] {
        let to = Pick::Tile(Point3D::new(x, y, 0));
        let packets = asks(&mut state, &mut rx, "leap", to).await;
        assert!(told(&packets, line), "({x}, {y}): {line}");
        assert_eq!(at(&state, ann)?, start);
    }
    assert_eq!(stamina(&state, ann), 50 - 2 * LEAP_STAMINA);

    rest(&mut state, ann, 2 * LEAP_STAMINA - 1)?;
    let to = Pick::Tile(Point3D::new(15, 10, 0));
    let packets = asks(&mut state, &mut rx, "leap", to).await;
    assert!(told(&packets, "You are too tired for that."));
    assert_eq!(at(&state, ann)?, start);
    Ok(())
}

/// A leap lands as a step does: it brings a hidden leaper into sight, and one onto the Blue
/// portal goes down. The op-log replays it.
#[tokio::test]
async fn a_leap_onto_a_portal_goes_down_and_one_out_of_hiding_is_seen() -> Result<(), String> {
    let (mut state, mut rx, ann, _bob) = plaza().await?;
    let (_, spawn) = state.config.spawn;
    let hide = GameCommand::Hide {
        mobile: ann,
        stealth_steps: 5,
    };
    run(&mut state, hide)?;
    let south = Point3D::new(spawn.x, spawn.y + 2, spawn.z);
    asks(&mut state, &mut rx, "leap", Pick::Tile(south)).await;
    assert_eq!(at(&state, ann)?, south);
    assert_eq!(state.world.hidden(ann), None, "whoever leaps is seen");

    let hide = GameCommand::Hide {
        mobile: ann,
        stealth_steps: 5,
    };
    run(&mut state, hide)?;
    let blue_at = Point3D::new(spawn.x + 3, spawn.y, spawn.z);
    asks(&mut state, &mut rx, "leap", Pick::Tile(blue_at)).await;
    assert_eq!(state.world.hidden(ann), None, "nor does she hide below");
    let below = state.world.mobile_snapshot(ann).map(|s| s.facet);
    assert_eq!(below.ok(), uo_ecsr::floor_facet(1), "down the Blue portal");
    state.run_tick(0.05).await;
    assert!(replays(&state)? > 0);
    Ok(())
}

/// Doors are not on the map: a closed one stops a leap past it, an open one does not.
#[tokio::test]
async fn nobody_leaps_through_a_closed_door() -> Result<(), String> {
    let (mut state, mut rx, ann, _bob) = plaza().await?;
    // Only Britannia has doors.
    state.config.labyrinth = None;
    let door_at = Point3D::new(1411, 1621, 30);
    let door = crate::doors::in_range(Facet::Felucca, door_at, 0)
        .find(|&i| crate::doors::DOORS[i].at == door_at)
        .ok_or("a door at the Britain bank")?;
    let outside = Point3D::new(1411, 1622, 30);
    let go = GameCommand::Teleport {
        mobile: ann,
        facet: Facet::Felucca,
        to: outside,
    };
    run(&mut state, go)?;
    let inside = Point3D::new(1411, 1620, 30);
    let packets = asks(&mut state, &mut rx, "leap", Pick::Tile(inside)).await;
    assert!(told(&packets, "That path is blocked."));
    assert_eq!(at(&state, ann)?, outside);
    let mut upstairs = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    upstairs.pos.z = 50;
    assert!(
        !state.door_in_the_way(&upstairs, inside),
        "a floor above it"
    );

    state.use_door(ANN, door).await;
    asks(&mut state, &mut rx, "leap", Pick::Tile(inside)).await;
    assert_eq!(at(&state, ann)?, inside, "through the open door");
    Ok(())
}

/// A pack too full for a leap keeps her where she is.
#[tokio::test]
async fn nobody_leaps_overloaded() -> Result<(), String> {
    let (mut state, mut rx, ann, _bob) = plaza().await?;
    state.ensure_backpack(ann);
    let pack = state.worn_backpack(ann).ok_or("a backpack")?;
    let stood = at(&state, ann)?;
    let define = GameCommand::DefineItemType {
        item_type: "Anchor".to_string(),
        name: "anchor".to_string(),
        graphic: 0x14F7,
        hue: 0,
        weight: 200,
    };
    run(&mut state, define)?;
    let put = GameCommand::SpawnItemIn {
        item_type: "Anchor".to_string(),
        container: pack,
        at: Point3D::new(60, 80, 0),
        amount: 5,
        hue: None,
    };
    run(&mut state, put)?;
    let to = Point3D::new(stood.x, stood.y + 2, stood.z);
    let packets = asks(&mut state, &mut rx, "leap", Pick::Tile(to)).await;
    assert!(told(&packets, "You carry too much to leap."));
    assert_eq!(at(&state, ann)?, stood);
    Ok(())
}

/// A taunt turns a creature from Bob to Ann. Whoever would not fight pays it no mind, and
/// neither does a pet, a person or a townsperson nobody can harm. The op-log replays it.
#[tokio::test]
async fn a_taunt_turns_a_creature_on_the_taunter() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    let (_, spawn) = state.config.spawn;
    let near = |dy| Point3D::new(spawn.x, spawn.y + dy, spawn.z);
    let wolf = creature(&mut state, near(2), Temper::Aggressive)?;
    let fight = GameCommand::Attack {
        mobile: wolf,
        target: Some(bob),
    };
    run(&mut state, fight)?;
    let before = stamina(&state, ann);
    asks(&mut state, &mut rx, "taunt", Pick::Thing(wolf)).await;
    assert_eq!(state.world.combatant(wolf), Some(ann), "off Bob");
    assert_eq!(stamina(&state, ann), before - TAUNT_STAMINA);

    let deer = creature(&mut state, near(3), Temper::Timid)?;
    let guard = creature(&mut state, near(3), Temper::Guard)?;
    let dog = creature(&mut state, near(1), Temper::Calm)?;
    let tame = GameCommand::Tame {
        creature: dog,
        tamer: bob,
    };
    run(&mut state, tame)?;
    let far = creature(&mut state, near(9), Temper::Aggressive)?;
    let hired = GameCommand::SpawnNpc {
        name: "a banker".to_string(),
        body: 0x0190,
        hue: 0,
        facet: state.config.spawn.0,
        at: near(2),
        home: near(2),
        range: 0,
        outfit: Vec::new(),
    };
    let banker = run(&mut state, hired)?.ok_or("a banker")?;
    let hidden = creature(&mut state, near(2), Temper::Aggressive)?;
    let hide = GameCommand::Hide {
        mobile: hidden,
        stealth_steps: 0,
    };
    run(&mut state, hide)?;
    let rested = stamina(&state, ann);
    for (who, target) in [
        ("the wolf again", wolf),
        ("a timid one", deer),
        ("a guard", guard),
        ("a pet", dog),
        ("one too far", far),
        ("a townsperson", banker),
        ("one she does not see", hidden),
        ("a person", bob),
        ("herself", ann),
    ] {
        let packets = asks(&mut state, &mut rx, "taunt", Pick::Thing(target)).await;
        assert!(told(&packets, "You cannot taunt that."), "{who}");
        let now = state.world.combatant(target);
        assert_eq!(now, (target == wolf).then_some(ann), "{who}");
    }
    assert_eq!(stamina(&state, ann), rested, "a refusal costs nothing");
    state.run_tick(0.05).await;
    assert!(replays(&state)? > 0);

    rest(&mut state, ann, TAUNT_STAMINA - 1)?;
    let boar = creature(&mut state, near(4), Temper::Calm)?;
    let packets = asks(&mut state, &mut rx, "taunt", Pick::Thing(boar)).await;
    assert!(told(&packets, "You are too tired for that."));
    assert_eq!(state.world.combatant(boar), None);
    rest(&mut state, ann, TAUNT_STAMINA)?;
    asks(&mut state, &mut rx, "taunt", Pick::Thing(boar)).await;
    assert_eq!(state.world.combatant(boar), Some(ann), "a calm one too");
    Ok(())
}
