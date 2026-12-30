//! The blacksmith (RFC-0043 §4) mends worn metal gear for magic stones.

use super::*;
use crate::command::CommandRules;
use crate::npcs::{NpcRole, NpcSpawn, default_outfit};
use crate::replay::replay;
use crate::weapons;

/// What Ann is told when she says "repair" and, given a cursor, picks `item`.
async fn asks(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    ann: Serial,
    item: Serial,
) -> Vec<String> {
    let session = SessionId(1);
    while rx.try_recv().is_ok() {}
    state.hear(ann, "Repair this, please").await;
    let mut packets = portals::sent(rx);
    let cursor = packets.iter().find_map(|(_, packet)| match packet {
        ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
        _ => None,
    });
    if let Some(cursor) = cursor {
        let pick = ClientPacket::TargetResponse {
            cursor_type: uo_protocol::TARGET_OBJECT,
            cursor,
            flags: 0,
            serial: item,
            x: 0,
            y: 0,
            z: 0,
            graphic: 0,
        };
        state.handle_target_response(session, pick).await;
        packets.extend(portals::sent(rx));
    }
    packets
        .into_iter()
        .filter_map(|(_, packet)| match packet {
            ServerPacket::UnicodeMessage { text, .. } => Some(text),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_blacksmith_makes_a_worn_sword_last_as_new() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(4_096);
    let mut config = ShardConfig::default();
    let (facet, at) = config.spawn;
    config.npcs = vec![NpcSpawn {
        name: "Brom the blacksmith".to_string(),
        key: RuleKey::of("brom_the_blacksmith"),
        role: Some(NpcRole::Blacksmith),
        body: 0x0190,
        hue: 0x83EA,
        facet,
        home: Point3D::new(at.x, at.y + 2, at.z),
        range: 0,
        outfit: default_outfit(0x0190),
        sells: Vec::new(),
        buys: Vec::new(),
    }];
    let mut state = ShardState::new(
        config,
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    );
    let run = |state: &mut ShardState, command: GameCommand| {
        state.apply_command(command).map_err(|e| format!("{e:?}"))
    };
    let mut players = Vec::new();
    for (account, name) in [(1, "Ann"), (2, "Bob")] {
        let create = GameCommand::CreateCharacter {
            account,
            slot: 0,
            name: name.to_string(),
            look: None,
        };
        let serial = run(&mut state, create)?.ok_or("a character")?;
        run(&mut state, GameCommand::LogIn { mobile: serial })?;
        state.ensure_backpack(serial);
        let session = SessionId(account);
        state.sessions.insert(session, Default::default());
        state.session_to_serial.insert(session, serial);
        state.serial_to_session.insert(serial, session);
        players.push(serial);
    }
    let (ann, bob) = (players[0], players[1]);
    state.run_tick(0.05).await;

    let spawn = |state: &mut ShardState, item_type: &str, amount: u16| {
        let item = GameCommand::SpawnItem {
            item_type: item_type.to_string(),
            facet,
            at,
            amount,
            hue: None,
        };
        run(state, item)?.ok_or_else(|| item_type.to_string())
    };
    assert!(state.ensure_builtin_type("SteelBroadsword"));
    let sword = spawn(&mut state, "SteelBroadsword", 1)?;
    let lift = |item: Serial| GameCommand::LiftItem {
        mobile: ann,
        item,
        amount: None,
    };
    run(&mut state, lift(sword))?;
    let wear = GameCommand::EquipItem {
        mobile: ann,
        item: sword,
        wearer: ann,
        layer: Layer::OneHanded,
    };
    run(&mut state, wear)?;
    let left = |state: &ShardState| {
        let material = state.world.material_state(sword).ok().flatten();
        material.map(|material| material.integrity)
    };
    let fight = |state: &mut ShardState, intensity: u16| {
        let blow = GameCommand::ApplyStimulus {
            facet,
            at,
            radius: 0,
            target: Some(sword),
            kind: uo_ecsr::StimulusKind::Kinetic,
            intensity,
            tick: 1,
        };
        run(state, blow)
    };
    let question = "What would you have the blacksmith mend?";

    assert_eq!(
        asks(&mut state, &mut rx, ann, sword).await,
        [question, "That needs no mending."]
    );
    // Years of fights at once: steel loses a fifth of the intensity, and has 350 to lose.
    fight(&mut state, 1_745)?;
    assert_eq!(left(&state), Some(1), "one blow from breaking");
    assert_eq!(
        asks(&mut state, &mut rx, ann, sword).await,
        [question, "The blacksmith asks 7 magic stones to mend that."]
    );
    assert_eq!(left(&state), Some(1), "nothing for nothing");

    let stone = GameCommand::DefineMagicStone {
        item_type: "MagicStone9".to_string(),
        name: "magic stone".to_string(),
        graphic: 0x1F19,
        hue: 0,
        weight: 1,
        grade: 9,
    };
    run(&mut state, stone)?;
    let stones = spawn(&mut state, "MagicStone9", 10)?;
    run(&mut state, lift(stones))?;
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    let stow = GameCommand::DropItem {
        mobile: ann,
        item: stones,
        target: uo_ecsr::DropTarget::Container {
            container: pack,
            pos: None,
        },
    };
    run(&mut state, stow)?;
    // Plain iron has no material: it never wears, and has nothing to mend.
    assert!(state.ensure_builtin_type("Broadsword"));
    let iron = spawn(&mut state, "Broadsword", 1)?;
    run(&mut state, lift(iron))?;
    let stow = GameCommand::DropItem {
        mobile: ann,
        item: iron,
        target: uo_ecsr::DropTarget::Container {
            container: pack,
            pos: None,
        },
    };
    run(&mut state, stow)?;
    for plain in [stones, iron] {
        assert_eq!(
            asks(&mut state, &mut rx, ann, plain).await,
            [question, "The blacksmith finds nothing to mend there."]
        );
    }
    assert_eq!(
        asks(&mut state, &mut rx, ann, bob).await,
        [
            question,
            "The blacksmith mends only what you wear or carry."
        ]
    );
    assert_eq!(
        asks(&mut state, &mut rx, ann, sword).await,
        [
            question,
            "You pay 7 magic stones, and your steel broadsword is as good as new."
        ]
    );
    assert_eq!(left(&state), Some(350));
    assert_eq!(state.world.item_stack(stones).map(|s| s.amount), Ok(3));

    // It takes another life's worth of blows, and the last one still breaks it.
    fight(&mut state, 1_745)?;
    assert_eq!(left(&state), Some(1));
    let animation = weapons::wielded(&state.world, ann).animation;
    state.swing(ann, bob, animation, Some(1)).await;
    assert!(!state.world.contains(sword), "worn to nothing, it is gone");

    // Out of the blacksmith's reach the word means nothing.
    let away = GameCommand::Teleport {
        mobile: ann,
        facet,
        to: Point3D::new(at.x, at.y + 7, at.z),
    };
    run(&mut state, away)?;
    assert!(asks(&mut state, &mut rx, ann, stones).await.is_empty());

    state.run_tick(0.05).await;
    let source = state
        .db
        .as_ref()
        .ok_or("a database")?
        .load_replay()
        .map_err(|e| e.to_string())?
        .ok_or("a checkpoint")?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, world) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}
