//! The blacksmith (RFC-0043 §4) mends worn metal gear for magic stones.

use super::*;
use crate::command::CommandRules;
use crate::npcs::{NpcRole, NpcSpawn, default_outfit};
use crate::replay::replay;
use crate::weapons;

/// What Ann's client was sent since: the lines, and the cursor that waits for her pick, if any.
fn heard(rx: &mut mpsc::Receiver<NetCommand>) -> (Vec<String>, Option<u32>) {
    let (mut lines, mut waiting) = (Vec::new(), None);
    for (_, packet) in portals::sent(rx) {
        match packet {
            ServerPacket::TargetCursor { cursor, .. } => waiting = Some(cursor),
            ServerPacket::UnicodeMessage { text, .. } => lines.push(text),
            _ => {}
        }
    }
    (lines, waiting)
}

/// What Ann is told when she says "repair" and picks each of `items`, one for each cursor she is
/// given, and the cursor she is left with.
async fn asks(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    ann: Serial,
    items: &[Serial],
) -> (Vec<String>, Option<u32>) {
    while rx.try_recv().is_ok() {}
    state.hear(ann, "Repair this, please").await;
    let (mut lines, mut waiting) = heard(rx);
    for &item in items {
        let Some(cursor) = waiting else {
            lines.push("(no cursor)".to_string());
            break;
        };
        let more;
        (more, waiting) = picks(state, rx, cursor, item).await;
        lines.extend(more);
    }
    (lines, waiting)
}

/// What Ann is told when she answers `cursor` with `item`, and the cursor she is given next.
async fn picks(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    cursor: u32,
    item: Serial,
) -> (Vec<String>, Option<u32>) {
    let pick = physical_verbs::target_object_packet(cursor, item);
    state.handle_target_response(SessionId(1), pick).await;
    heard(rx)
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
    let question = "O que o ferreiro deve consertar?";
    let asked = |fee: &str| {
        format!(
            "O ferreiro pede {fee} para consertar steel broadsword. Escolha a mesma peça de novo para \
             aceitar."
        )
    };
    let paid =
        |fee: &str| format!("Você paga {fee}, e steel broadsword sai da forja sem um arranhão.");

    let (lines, waiting) = asks(&mut state, &mut rx, ann, &[sword]).await;
    assert_eq!(lines, [question, "Isso não precisa de conserto."]);
    assert_eq!(waiting, None);
    // Years of fights at once: steel loses a fifth of the intensity, and has 350 to lose.
    fight(&mut state, 1_745)?;
    assert_eq!(left(&state), Some(1), "one blow from breaking");
    let (lines, waiting) = asks(&mut state, &mut rx, ann, &[sword]).await;
    let short = "O ferreiro pede 7 pedras mágicas para consertar isso, e você não tem o bastante.";
    assert_eq!(lines, [question, short]);
    assert_eq!(waiting, None, "there is nothing to accept");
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
        let (lines, _) = asks(&mut state, &mut rx, ann, &[plain]).await;
        assert_eq!(lines, [question, "O ferreiro não vê o que consertar aí."]);
    }
    let (lines, _) = asks(&mut state, &mut rx, ann, &[bob]).await;
    let only = "O ferreiro só conserta o que você veste ou carrega.";
    assert_eq!(lines, [question, only]);

    // He names his price and takes nothing until she picks the piece again (#452).
    let purse = |state: &ShardState| state.world.item_stack(stones).map_or(0, |s| s.amount);
    let (lines, waiting) = asks(&mut state, &mut rx, ann, &[sword]).await;
    assert_eq!((left(&state), purse(&state)), (Some(1), 10), "only asked");
    assert_eq!(lines, [question, &asked("7 pedras mágicas")]);
    assert!(waiting.is_some(), "he waits for her answer");
    // Another piece accepts no price but its own.
    let (lines, waiting) = asks(&mut state, &mut rx, ann, &[sword, iron]).await;
    assert_eq!(lines[2..], ["O ferreiro não vê o que consertar aí."]);
    assert_eq!(waiting, None);
    assert_eq!((left(&state), purse(&state)), (Some(1), 10));
    let (lines, _) = asks(&mut state, &mut rx, ann, &[sword, sword]).await;
    assert_eq!(lines[2..], [paid("7 pedras mágicas")]);
    assert_eq!((left(&state), purse(&state)), (Some(350), 3));

    // Worn further since he named it, it costs more, and he says so before he takes it.
    fight(&mut state, 100)?;
    let (lines, waiting) = asks(&mut state, &mut rx, ann, &[sword]).await;
    assert_eq!(lines, [question, &asked("1 pedra mágica")]);
    fight(&mut state, 200)?;
    let cursor = waiting.ok_or("a cursor")?;
    let (lines, waiting) = picks(&mut state, &mut rx, cursor, sword).await;
    assert_eq!(lines, [asked("2 pedras mágicas")]);
    assert_eq!((left(&state), purse(&state)), (Some(290), 3));
    let cursor = waiting.ok_or("a cursor")?;
    let (lines, _) = picks(&mut state, &mut rx, cursor, sword).await;
    assert_eq!(lines, [paid("2 pedras mágicas")]);
    assert_eq!((left(&state), purse(&state)), (Some(350), 1));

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
    let (lines, waiting) = asks(&mut state, &mut rx, ann, &[]).await;
    assert_eq!((lines.len(), waiting), (0, None));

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
