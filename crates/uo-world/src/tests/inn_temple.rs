//! Getting knockout charges back (RFC-0033 §6.2): the priest takes the temple's fee in magic
//! stones, and the innkeeper gives one back for free after a day's rest by it. The priest also
//! takes an absorbed essence out, and destroys it, for a fee of its own (RFC-0043 §1).

use super::*;
use crate::command::CommandRules;
use crate::inn_temple::INN_REST_TICKS;
use crate::npcs::{NpcRole, NpcSpawn, default_outfit};
use crate::replay::replay;

fn npc(name: &str, role: NpcRole, facet: Facet, home: Point3D) -> NpcSpawn {
    NpcSpawn {
        name: name.to_string(),
        key: key_of(name),
        role: Some(role),
        body: 0x0190,
        hue: 0x83EA,
        facet,
        home,
        range: 0,
        outfit: default_outfit(0x0190),
        sells: Vec::new(),
        buys: Vec::new(),
    }
}

#[tokio::test]
async fn the_priest_takes_the_fee_and_the_inn_rests_for_free() -> Result<(), String> {
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(4_096);
    let mut config = ShardConfig {
        explorers: true,
        ..ShardConfig::default()
    };
    let (facet, at) = config.spawn;
    config.npcs = vec![
        npc(
            "Pia the priest",
            NpcRole::Priest,
            facet,
            Point3D::new(at.x, at.y + 2, at.z),
        ),
        npc(
            "Ike the innkeeper",
            NpcRole::Innkeeper,
            facet,
            Point3D::new(at.x, at.y + 3, at.z),
        ),
    ];
    let mut state = ShardState::new(
        config,
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: None,
            world,
            tick,
        },
    );
    let ann = state
        .apply_command(GameCommand::CreateCharacter {
            account: 7,
            slot: 0,
            name: "Ann".to_string(),
            look: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or("a character")?;
    state.ensure_backpack(ann);
    state.enlist_explorer(ann);
    super::exchange::attach_session(&mut state, SessionId(7), ann);
    state.run_tick(0.05).await;
    for now in [10, 20] {
        state
            .world
            .knock_out(ann, None, now, now)
            .map_err(|e| e.to_string())?;
        state
            .world
            .revive_downed(ann, ann, now)
            .map_err(|e| e.to_string())?;
    }
    let charges = |state: &ShardState| {
        state
            .world
            .explorer_progress(ann)
            .map(|p| p.knockout_charges)
            .ok()
    };
    assert_eq!(charges(&state), Some(1));

    state
        .world
        .define_item_type(
            "MagicStone9",
            &[
                uo_ecsr::SnapshotComponent::Body(uo_ecsr::Body(0x1F19)),
                uo_ecsr::SnapshotComponent::MagicStone(uo_ecsr::MagicStone { grade: 9 }),
            ],
        )
        .map_err(|e| e.to_string())?;
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    let spot = Point3D::new(60, 80, 0);
    let stones = state
        .world
        .gather(ann, "MagicStone9", 50, pack, None, spot)
        .map_err(|e| e.to_string())?;
    state.hear(ann, "recover").await;
    assert_eq!(charges(&state), Some(1), "50 stones are short of 100");
    state
        .world
        .gather(ann, "MagicStone9", 250, pack, Some(stones), spot)
        .map_err(|e| e.to_string())?;
    state.hear(ann, "Can I recover").await;
    assert_eq!(charges(&state), Some(1), "she only asks");
    for talk in [
        "preciso recuperar a mana",
        "vou recuperar o fôlego",
        "preciso me recuperar",
    ] {
        state.hear(ann, talk).await;
        assert_eq!(charges(&state), Some(1), "{talk}");
    }
    state.hear(ann, "Quero recuperar minha alma, padre").await;
    assert_eq!(charges(&state), Some(2));
    assert_eq!(
        state.world.item_stack(stones).map(|s| s.amount),
        Ok(200),
        "the fee was 100"
    );

    state.hear(ann, "rest").await;
    state.run_tick(0.05).await;
    assert_eq!(charges(&state), Some(2), "a day's rest first");
    state.tick += INN_REST_TICKS / 2;
    state.hear(ann, "rest").await;
    state.tick += INN_REST_TICKS / 2;
    state.run_tick(0.05).await;
    assert_eq!(charges(&state), Some(3), "rested");
    assert_eq!(
        state
            .world
            .explorer_progress(ann)
            .map(|p| p.temple_recoveries),
        Ok(1),
        "the inn leaves the temple's fee alone"
    );
    Ok(())
}

/// The lines a player was told since the last call.
fn lines(rx: &mut mpsc::Receiver<NetCommand>) -> Vec<String> {
    let mut lines = Vec::new();
    while let Ok(command) = rx.try_recv() {
        if let NetCommand::Send {
            packet: ServerPacket::UnicodeMessage { text, .. },
            ..
        } = command
        {
            lines.push(text);
        }
    }
    lines
}

/// RFC-0043 §1: the priest names its fee and destroys nothing until told which essence; it
/// then takes the stones and the essence, whose soul power comes back. The next one costs
/// twice as much, and a charge as much as before.
#[tokio::test]
async fn the_priest_takes_an_essence_out_and_destroys_it() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(4_096);
    let mut config = ShardConfig {
        explorers: true,
        ..ShardConfig::default()
    };
    let (facet, at) = config.spawn;
    let altar = Point3D::new(at.x, at.y + 2, at.z);
    config.npcs = vec![npc("Pia the priest", NpcRole::Priest, facet, altar)];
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
        let text = format!("{command:?}");
        state
            .apply_command(command)
            .map_err(|e| format!("{text}: {e:?}"))
    };
    let ann = run(
        &mut state,
        GameCommand::CreateCharacter {
            account: 7,
            slot: 0,
            name: "Ann".to_string(),
            look: None,
        },
    )?
    .ok_or("a character")?;
    let session = SessionId(9);
    state.sessions.entry(session).or_default();
    state.serial_to_session.insert(ann, session);
    state.session_to_serial.insert(session, ann);
    state.ensure_backpack(ann);
    state.enlist_explorer(ann);
    state.run_tick(0.05).await;
    run(
        &mut state,
        GameCommand::DefineEssence {
            name: "Essence_Ghoul_Black".to_string(),
            props: uo_ecsr::EssenceProps {
                grade: 9,
                color: uo_ecsr::EssenceColor::Black,
                is_guardian: false,
                passive_id: 7,
                active_ids: [21, 0, 0, 0],
                soul_cost: 5,
            },
            graphic: 0x1F19,
            hue: 0x0455,
        },
    )?;
    let absorbed = |state: &mut ShardState| -> Result<Serial, String> {
        let essence = run(
            state,
            GameCommand::SpawnEssenceDrop {
                prefab: "Essence_Ghoul_Black".to_string(),
                facet,
                pos: at,
                expires_tick: 50_000,
            },
        )?
        .ok_or("an essence")?;
        run(
            state,
            GameCommand::AbsorbEssence {
                explorer: ann,
                essence,
            },
        )?;
        Ok(essence)
    };
    let progress = |state: &ShardState| {
        state
            .world
            .explorer_progress(ann)
            .map_err(|e| e.to_string())
    };
    lines(&mut rx);
    state.hear(ann, "remove 0").await;
    assert_eq!(lines(&mut rx), ["The priest finds no essence in you."]);

    let first = absorbed(&mut state)?;
    let soul = progress(&state)?.soul_power;
    let (pack, _) = state.backpack_of(ann).ok_or("a backpack")?;
    let give = |state: &mut ShardState, amount: u16| {
        run(
            state,
            GameCommand::SpawnItemIn {
                item_type: crate::floor1::MAGIC_STONE.to_string(),
                container: pack,
                at: Point3D::new(60, 80, 0),
                amount,
                hue: None,
            },
        )?
        .ok_or_else(|| "stones".to_string())
    };
    assert!(state.ensure_builtin_type(crate::floor1::MAGIC_STONE));
    let few = give(&mut state, 99)?;
    state.hear(ann, "remove 0").await;
    assert_eq!(
        lines(&mut rx),
        ["The temple asks 100 magic stones to take an essence out of you."]
    );
    let more = give(&mut state, 51)?;
    state.hear(ann, "Can you remove it?").await;
    assert_eq!(
        lines(&mut rx),
        [
            "The temple asks 100 magic stones to take an essence out of you, and it is destroyed. \
             Say \"remove 0\" for the black essence of grade 9."
        ]
    );
    state.hear(ann, "remove 1").await;
    assert_eq!(lines(&mut rx), ["You hold no essence in that slot."]);
    assert!(state.world.contains(first), "nothing is lost so far");
    let carried = |state: &ShardState| -> u32 {
        [few, more]
            .into_iter()
            .filter_map(|pile| state.world.item_stack(pile).ok())
            .map(|stack| u32::from(stack.amount))
            .sum()
    };
    assert_eq!(carried(&state), 150);

    state.hear(ann, "remove 0").await;
    assert_eq!(
        lines(&mut rx),
        ["You pay 100 magic stones. The black essence of grade 9 leaves you and is destroyed."]
    );
    assert!(!state.world.contains(first), "destroyed, not handed back");
    assert_eq!(carried(&state), 50);
    assert_eq!(progress(&state)?.soul_power, soul + 5);
    assert_eq!(
        (
            progress(&state)?.essences_removed,
            progress(&state)?.temple_recoveries
        ),
        (1, 0),
        "each service has its own count"
    );

    // Its place is free again, and taking the next one out costs twice as much.
    let second = absorbed(&mut state)?;
    give(&mut state, 100)?;
    state.hear(ann, "remove 0").await;
    assert_eq!(
        lines(&mut rx),
        ["The temple asks 200 magic stones to take an essence out of you."]
    );
    assert!(state.world.contains(second));
    give(&mut state, 50)?;
    state.hear(ann, "remove 0").await;
    assert_eq!(progress(&state)?.essences_removed, 2);
    assert!(!state.world.contains(second));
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
