//! Labyrinth epistemic isolation and physical crime-evidence bridge (RFC-0027, RFC-0033 inv. 5).

use super::*;
use crate::command::CommandRules;
use crate::guards;
use crate::knockout::EXECUTE_CAST_TICKS;
use crate::law::{CRIMINAL_TICKS, CrimeClaimKind, EVIDENCE_RANGE, GUARDS_KEYWORD};
use crate::replay::replay;
use crate::state::SessionState;
use crate::targeting::{Picked, Purpose};
use uo_ecsr::{DocumentPlacement, LabyrinthStart, PhysicalAction, SocialRelation};
use uo_protocol::{TARGET_OBJECT, TargetFlags, TradeAction};

pub(super) const PLAZA: Point3D = Point3D::new(1495, 1629, 10);
pub(super) const FLOOR1_POS: Point3D = Point3D::new(64, 64, 0);

pub(super) fn law_shard(
    mut db: Option<WorldDb>,
    explorers: bool,
) -> Result<(ShardState, mpsc::Receiver<NetCommand>), String> {
    let (world, tick) = build_world(db.as_mut(), None, None).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel(4_096);
    let mut guarded = vec![super::town()];
    // Intentionally mirror the guarded rectangle onto Floor 1 to prove Labyrinth isolation
    // never depends on config omitting the floor facet.
    if let Some(floor1) = uo_ecsr::floor_facet(1) {
        guarded.push(GuardedArea {
            name: "Misconfigured Floor 1".to_string(),
            key: RuleKey::of("misconfigured_floor_1"),
            facet: floor1,
            x1: 0,
            y1: 0,
            x2: 200,
            y2: 200,
        });
    }
    let config = ShardConfig {
        guarded,
        explorers,
        spawn: (Facet::Felucca, PLAZA),
        npcs: vec![NpcSpawn {
            name: "Gwen the guild officer".to_string(),
            key: RuleKey::of("gwen_the_guild_officer"),
            role: Some(NpcRole::GuildOfficer),
            body: 0x0191,
            hue: 0x83EA,
            facet: Facet::Felucca,
            home: Point3D::new(PLAZA.x, PLAZA.y + 2, PLAZA.z),
            range: 0,
            outfit: default_outfit(0x0191),
            sells: Vec::new(),
            buys: Vec::new(),
        }],
        ..all_in_sight()
    };
    let state = ShardState::new(
        config,
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence { db, world, tick },
    );
    Ok((state, rx))
}

pub(super) fn spawn_player(
    state: &mut ShardState,
    account: u64,
    name: &str,
    session: SessionId,
) -> Result<Serial, String> {
    let serial = state
        .apply_command(GameCommand::CreateCharacter {
            account,
            slot: 0,
            name: name.to_string(),
            look: None,
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or_else(|| format!("no character {name}"))?;
    state
        .apply_command(GameCommand::LogIn { mobile: serial })
        .map_err(|e| format!("{e:?}"))?;
    state
        .world
        .set_vitals(
            serial,
            uo_ecsr::Vitals {
                hits: 100,
                hits_max: 100,
                stam: 50,
                stam_max: 50,
                mana: 50,
                mana_max: 50,
            },
        )
        .map_err(|e| e.to_string())?;
    state.ensure_backpack(serial);
    state.enlist_explorer(serial);
    state.sessions.insert(session, SessionState::default());
    state.session_to_serial.insert(session, serial);
    state.serial_to_session.insert(serial, session);
    Ok(serial)
}

fn spawn_guild_officer(state: &mut ShardState) -> Result<Serial, String> {
    let officer = state.config.npcs[0].clone();
    state
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnNpc {
            name: officer.name,
            key: Some(officer.key),
            body: officer.body,
            hue: officer.hue,
            facet: officer.facet,
            at: officer.home,
            home: officer.home,
            range: officer.range,
            outfit: officer.outfit,
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or_else(|| "no guild officer".to_string())
}

fn spawn_guard(state: &mut ShardState, at: Point3D) -> Result<Serial, String> {
    state
        .apply_command(guards::spawn_command(Facet::Felucca, at))
        .map_err(|e| format!("{e:?}"))?
        .ok_or_else(|| "no guard".to_string())
}

fn issue_and_optionally_seal(
    state: &mut ShardState,
    issuer: Serial,
    subject: Serial,
    beneficiary: Serial,
    label: &str,
    container: Serial,
    seal: bool,
) -> Result<Serial, String> {
    let doc = state
        .apply_command(GameCommand::IssueDocument {
            issuer,
            prefab: Some("deed".to_string()),
            name: "Legal Writ".to_string(),
            subject,
            beneficiary,
            obligation_amount: 500,
            claim_label: label.to_string(),
            placement: DocumentPlacement::Container { container },
        })
        .map_err(|e| format!("{e:?}"))?
        .ok_or_else(|| "no document".to_string())?;
    if seal {
        state
            .apply_command(GameCommand::SealDocument {
                issuer,
                document: doc,
            })
            .map_err(|e| format!("{e:?}"))?;
    }
    Ok(doc)
}

pub(super) fn guard_count(state: &ShardState) -> usize {
    state
        .world
        .creatures()
        .into_iter()
        .filter(|(_, c)| c.temper == Temper::Guard)
        .count()
}

pub(super) fn drain_packets(
    rx: &mut mpsc::Receiver<NetCommand>,
    target_session: SessionId,
) -> Vec<ServerPacket> {
    let mut out = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let NetCommand::Send { session, packet } = cmd
            && session == target_session
        {
            out.push(packet);
        }
    }
    out
}

#[tokio::test]
async fn floor1_pvp_murder_and_looting_leave_perpetrator_and_looter_blue_in_rafdonia()
-> Result<(), String> {
    let (mut state, mut rx) = law_shard(None, true)?;
    let ann = spawn_player(&mut state, 1, "Ann", SessionId(1))?;
    let bob = spawn_player(&mut state, 2, "Bob", SessionId(2))?;
    let carl = spawn_player(&mut state, 3, "Carl", SessionId(3))?;
    let floor1 = uo_ecsr::floor_facet(1).ok_or("floor 1")?;

    // Start a real Labyrinth cycle and move all three explorers onto Floor 1.
    state
        .world
        .start_labyrinth_cycle(
            LabyrinthStart {
                cycle_id: 1,
                plaza: Facet::Felucca,
                blue_at: Point3D::new(PLAZA.x + 1, PLAZA.y, PLAZA.z),
                red_at: Point3D::new(PLAZA.x + 3, PLAZA.y, PLAZA.z),
                floor1_seed: 0,
            },
            state.tick,
        )
        .map_err(|e| e.to_string())?;
    for mobile in [ann, bob, carl] {
        state
            .world
            .set_mobile_position(mobile, floor1, FLOOR1_POS)
            .map_err(|e| e.to_string())?;
    }

    // Give Ann a lootable item in her backpack so it transfers to her corpse on permadeath.
    state
        .world
        .define_item_type(
            "FloorTrinket",
            &[SnapshotComponent::Body(uo_ecsr::Body(0x1F19))],
        )
        .map_err(|e| e.to_string())?;
    let (ann_pack, _) = state.backpack_of(ann).ok_or("ann pack")?;
    let trinket = state
        .world
        .spawn_item("trinket", Some("FloorTrinket"), Some(0x1F19))
        .map_err(|e| e.to_string())?;
    state
        .world
        .put_in_container(trinket, ann_pack)
        .map_err(|e| e.to_string())?;

    // Bob attacks Ann, knocks her down, drains her charges, and executes her to permadeath.
    state
        .apply_command(GameCommand::Combat(CombatCmd::SetWarMode {
            mobile: bob,
            war_mode: true,
        }))
        .map_err(|e| format!("{e:?}"))?;
    state.handle_attack_request(SessionId(2), ann).await;
    assert_eq!(state.notoriety_for(Some(carl), bob), Notoriety::Innocent);
    assert!(!state.law.is_criminal(bob, state.tick));
    assert!(!state.law.is_callable(bob, state.tick));

    // Drain Ann to 0 charges so the next execution is lethal and leaves a corpse.
    for now in [10u64, 20, 30] {
        state
            .world
            .knock_out(ann, Some(bob), now, now + 100)
            .map_err(|e| e.to_string())?;
        if now < 30 {
            state
                .world
                .revive_downed(ann, bob, now + 1)
                .map_err(|e| e.to_string())?;
        }
    }
    state
        .apply_command(GameCommand::Combat(CombatCmd::Attack {
            mobile: bob,
            target: Some(ann),
        }))
        .map_err(|e| format!("{e:?}"))?;
    for _ in 0..=EXECUTE_CAST_TICKS {
        state.run_tick(0.05).await;
    }
    assert!(state.world.permadead(ann).is_some(), "Ann was executed");
    assert_eq!(
        state.world.murders(bob),
        0,
        "no automatic murder in Labyrinth"
    );
    assert!(!state.law.is_criminal(bob, state.tick));
    assert!(!state.law.is_callable(bob, state.tick));
    assert_eq!(state.notoriety_for(Some(carl), bob), Notoriety::Innocent);

    // Find Ann's corpse on Floor 1 and let Carl lift the trinket out of it via 0x07.
    let corpse = state
        .world
        .items_in_range(floor1, FLOOR1_POS, 2)
        .into_iter()
        .find(|&item| {
            state
                .world
                .ground_item(item)
                .is_ok_and(|g| g.graphic == uo_ecsr::CORPSE_GRAPHIC)
        })
        .ok_or("Ann's corpse on floor 1")?;
    assert!(
        state
            .world
            .items_in_container(corpse)
            .unwrap_or_default()
            .contains(&trinket),
        "Ann's trinket is in her corpse"
    );
    let mut lift = vec![0x07u8];
    lift.extend_from_slice(&trinket.raw().to_be_bytes());
    lift.extend_from_slice(&1u16.to_be_bytes());
    state.handle_lift_request(SessionId(3), &lift).await;
    assert!(
        !state.law.is_criminal(carl, state.tick),
        "looting on Floor 1 is no automatic crime"
    );
    assert_eq!(state.notoriety_for(Some(bob), carl), Notoriety::Innocent);

    // Shouting "guards" on Floor 1 summons zero guards even with the misconfigured guarded rect.
    state.call_guards(carl).await;
    assert_eq!(guard_count(&state), 0, "guards never answer in Labyrinth");

    // Return Bob and Carl to Rafdonia (Britain plaza): both remain blue, unflagged, uncallable.
    for mobile in [bob, carl] {
        state
            .world
            .set_mobile_position(mobile, Facet::Felucca, PLAZA)
            .map_err(|e| e.to_string())?;
    }
    assert_eq!(state.world.murders(bob), 0);
    assert!(!state.law.is_criminal(bob, state.tick));
    assert!(!state.law.is_criminal(carl, state.tick));
    assert_eq!(state.notoriety_for(Some(carl), bob), Notoriety::Innocent);
    assert_eq!(state.notoriety_for(Some(bob), carl), Notoriety::Innocent);
    state.call_guards(carl).await;
    assert_eq!(
        guard_count(&state),
        0,
        "zero guard calls after returning to Rafdonia"
    );

    // Neither Bob nor Carl ever received a criminal or guard-call system message.
    for session in [SessionId(2), SessionId(3)] {
        let msgs: Vec<String> = drain_packets(&mut rx, session)
            .into_iter()
            .filter_map(|p| match p {
                ServerPacket::UnicodeMessage { serial, text, .. }
                    if serial == Serial::MINUS_ONE =>
                {
                    Some(text)
                }
                _ => None,
            })
            .collect();
        assert!(
            msgs.iter()
                .all(|m| !m.contains("criminal") && !m.contains("Guards") && !m.contains("murder")),
            "unexpected law messages for {session:?}: {msgs:?}"
        );
    }
    Ok(())
}

/// Ann lies dead on the plaza with a trinket in a bag in her pack, and Bob, whom she never
/// fought, stands by, in sight of Carl. Returns the shard, what it sends, Bob, the corpse and the
/// trinket.
async fn a_corpse_on_the_plaza() -> Result<
    (
        ShardState,
        mpsc::Receiver<NetCommand>,
        Serial,
        Serial,
        Serial,
    ),
    String,
> {
    let (mut state, rx) = law_shard(None, false)?;
    let ann = spawn_player(&mut state, 1, "Ann", SessionId(1))?;
    let bob = spawn_player(&mut state, 2, "Bob", SessionId(2))?;
    // Guards are called only on whom somebody saw.
    spawn_player(&mut state, 3, "Carl", SessionId(3))?;
    let (pack, _) = state.backpack_of(ann).ok_or("ann pack")?;
    let world = &mut state.world;
    let bag = world
        .spawn_item("a bag", None, Some(0x0E76))
        .map_err(|e| e.to_string())?;
    let trinket = world
        .spawn_item("trinket", None, Some(0x1F19))
        .map_err(|e| e.to_string())?;
    for (item, container) in [(bag, pack), (trinket, bag)] {
        world
            .put_in_container(item, container)
            .map_err(|e| e.to_string())?;
    }
    let fallen = world.mobile_snapshot(ann).map_err(|e| e.to_string())?;
    let corpse = world.kill(ann).map_err(|e| e.to_string())?;
    let cause = crate::death::Cause::Poison(None);
    state.fall(&fallen, None, corpse, None, cause).await;
    Ok((state, rx, bob, corpse, trinket))
}

/// Throwing out of a corpse is lifting out of it, to the law too, however deep the thing lay
/// (#452).
#[tokio::test]
async fn throwing_out_of_an_innocents_corpse_loots_it() -> Result<(), String> {
    let (mut state, _rx, bob, corpse, trinket) = a_corpse_on_the_plaza().await?;
    let throw = |target| PhysicalAction::Throw {
        target,
        dest: Point3D::new(PLAZA.x + 1, PLAZA.y, PLAZA.z),
    };
    // What lies loose beside the corpse is nobody's.
    let loose = state
        .world
        .spawn_item("pebble", None, Some(0x1F19))
        .map_err(|e| e.to_string())?;
    state
        .world
        .place_item_on_ground(loose, Facet::Felucca, PLAZA)
        .map_err(|e| e.to_string())?;
    let thrown = state.perform_action(bob, throw(loose)).await;
    thrown.map_err(|e| format!("{e:?}"))?;
    assert!(!state.law.is_criminal(bob, state.tick), "a pebble");

    assert_eq!(state.outermost_container(trinket), corpse);
    let thrown = state.perform_action(bob, throw(trinket)).await;
    thrown.map_err(|e| format!("{e:?}"))?;
    assert!(state.world.ground_item(trinket).is_ok(), "it flew");
    assert!(state.law.is_criminal(bob, state.tick), "Bob looted Ann");
    assert!(state.law.is_callable(bob, state.tick), "in a guarded town");
    Ok(())
}

/// Bob, hurt, tired, hungry, poisoned and short of soul power, so that whatever he uses up does
/// something for him.
fn in_need_of_everything(state: &mut ShardState, bob: Serial) -> Result<(), String> {
    let needy = |world: &mut EcsrWorld| {
        let vitals = uo_ecsr::Vitals {
            hits: 50,
            hits_max: 100,
            stam: 10,
            stam_max: 50,
            mana: 50,
            mana_max: 50,
        };
        world.set_vitals(bob, vitals)?;
        world.set_hunger(bob, 5)?;
        world.poison(bob, 0)?;
        world.enlist_explorer(bob)?;
        let costly = uo_ecsr::EssenceProps {
            grade: 9,
            color: uo_ecsr::EssenceColor::Blue,
            is_guardian: false,
            passive_id: 0,
            active_ids: [0; 4],
            soul_cost: 12,
        };
        world.define_essence("Essence_Costly", costly, 0x1F1C, 0)?;
        let drop = world.spawn_essence_drop("Essence_Costly", Facet::Felucca, PLAZA, 10_000)?;
        world.absorb_essence(bob, drop, 1).map(|_| ())
    };
    needy(&mut state.world).map_err(|e| e.to_string())
}

/// Bob uses up one of the `item`s, a bandage on himself.
async fn uses_one_up(state: &mut ShardState, bob: Serial, item: Serial) -> Result<(), String> {
    let had = state.world.amount_of(item).map_err(|e| e.to_string())?;
    let session = state.serial_to_session[&bob];
    if !state.use_item(session, item).await {
        return Err("it is of no use".to_string());
    }
    if let Some(cursor) = state.targets.get(&session) {
        assert!(matches!(cursor.purpose, Purpose::Bandage { .. }));
        assert!(!state.law.is_criminal(bob, state.tick), "he was only asked");
        let himself = Picked::Object(bob);
        state.bandage_target(session, item, himself).await;
    }
    let left = state.world.amount_of(item).unwrap_or(0);
    assert_eq!(left + 1, had, "one is used up");
    Ok(())
}

/// Using a thing up out of a corpse is taking it out of the corpse, to the law too, however deep
/// it lay and whether or not any of it is left (#649).
#[tokio::test]
async fn using_things_up_out_of_an_innocents_corpse_loots_it() -> Result<(), String> {
    let mut unpunished = Vec::new();
    for (name, graphic, amount) in [
        ("Bandage", 0x0E21, 1),
        ("Bread", 0x103B, 1),
        ("Bread", 0x103B, 2),
        ("CurePotion", 0x0F07, 1),
        ("HealPotion", 0x0F0C, 1),
        ("LesserPoisonPotion", 0x0F0A, 1),
        ("MagicWater", 0x0F09, 1),
        ("MiasmaAntidote", 0x0F06, 1),
        ("RefreshPotion", 0x0F0B, 1),
    ] {
        let (mut state, _rx, bob, corpse, trinket) = a_corpse_on_the_plaza().await?;
        in_need_of_everything(&mut state, bob)?;
        let bag = state.world.contained_item(trinket);
        let bag = bag.map_err(|e| e.to_string())?.container;
        let item = super::trade::put_in(&mut state, bag, name, graphic, amount)?;
        assert_eq!(state.outermost_container(item), corpse);
        let used = uses_one_up(&mut state, bob, item).await;
        used.map_err(|e| format!("{name}: {e}"))?;
        // In town, so guards can be called on him too.
        if !(state.law.is_criminal(bob, state.tick) && state.law.is_callable(bob, state.tick)) {
            unpunished.push((name, amount));
        }
    }
    assert_eq!(unpunished, []);
    Ok(())
}

/// Using a thing up is no crime where lifting it is none: out of one's own pack, a chest on the
/// ground, one's own corpse, that of someone who started the fight it died in or who lets its
/// party loot it, or a creature's (#649).
#[tokio::test]
async fn using_up_what_one_may_take_is_no_crime() -> Result<(), String> {
    for whose in [
        "his pack",
        "a chest",
        "his own corpse",
        "a lawful kill",
        "his party's",
        "a creature's",
    ] {
        let (mut state, _rx, bob, corpse, _) = a_corpse_on_the_plaza().await?;
        in_need_of_everything(&mut state, bob)?;
        let ann = state.session_to_serial[&SessionId(1)];
        let (law, world, tick) = (&mut state.law, &state.world, state.tick);
        let mut container = corpse;
        match whose {
            "his pack" => container = state.worn_backpack(bob).ok_or("a pack")?,
            // The law knows of no corpse there.
            "a chest" => law.corpse_gone(corpse),
            "his own corpse" => law.corpse_fell(world, bob, corpse, tick),
            "his party's" => {
                super::rescue::joins(&mut state, ann, SessionId(2), bob).await;
                let lets = uo_protocol::PartyRequest::CanLoot(true);
                let lets = ClientPacket::Party(lets);
                super::rescue::sends(&mut state, SessionId(1), lets).await;
                assert!(state.parties.may_loot(ann, bob));
            }
            "a creature's" => {
                let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
                    name: "a cow".to_string(),
                    key: Some(key_of("a cow")),
                    body: 0x00D8,
                    hue: 0,
                    facet: Facet::Felucca,
                    at: PLAZA,
                    home: PLAZA,
                    range: 0,
                    temper: Temper::Calm,
                    stats: None,
                });
                let cow = super::portals::run(&mut state, spawn)?.ok_or("a cow")?;
                container = super::floor1::slay_one(&mut state, bob, cow).await?;
            }
            _ => {
                law.attack(world, ann, bob, tick);
                law.attack(world, bob, ann, tick);
                law.corpse_fell(world, ann, corpse, tick);
            }
        }
        let bread = super::trade::put_in(&mut state, container, "Bread", 0x103B, 1)?;
        uses_one_up(&mut state, bob, bread).await?;
        assert!(!state.law.is_criminal(bob, state.tick), "{whose}");
    }
    Ok(())
}

/// A use that is refused takes nothing out of the corpse, and is no crime (#649).
#[tokio::test]
async fn a_refused_use_out_of_an_innocents_corpse_is_no_crime() -> Result<(), String> {
    // Bob is whole, rested and full, so that none of these would do anything for him.
    for (name, graphic) in [
        ("Bandage", 0x0E21),
        ("Bread", 0x103B),
        ("CurePotion", 0x0F07),
        ("HealPotion", 0x0F0C),
        ("RefreshPotion", 0x0F0B),
    ] {
        let (mut state, _rx, bob, corpse, _) = a_corpse_on_the_plaza().await?;
        let full = state.world.set_hunger(bob, uo_ecsr::HUNGER_MAX);
        full.map_err(|e| e.to_string())?;
        let item = super::trade::put_in(&mut state, corpse, name, graphic, 1)?;
        let session = SessionId(2);
        assert!(state.use_item(session, item).await, "{name}");
        if name == "Bandage" {
            let himself = Picked::Object(bob);
            state.bandage_target(session, item, himself).await;
        }
        assert_eq!(state.world.amount_of(item), Ok(1), "{name}: refused");
        assert!(!state.law.is_criminal(bob, state.tick), "{name}");
    }
    Ok(())
}

#[tokio::test]
async fn rafdonia_attack_and_execution_still_flag_criminal_and_call_guards() -> Result<(), String> {
    let (mut state, _rx) = law_shard(None, true)?;
    let ann = spawn_player(&mut state, 1, "Ann", SessionId(1))?;
    let bob = spawn_player(&mut state, 2, "Bob", SessionId(2))?;

    // Knock Ann down outside combat first, then execute her directly in Rafdonia.
    state
        .world
        .knock_out(ann, None, 1, 2_000)
        .map_err(|e| e.to_string())?;
    state
        .apply_command(GameCommand::Combat(CombatCmd::SetWarMode {
            mobile: bob,
            war_mode: true,
        }))
        .map_err(|e| format!("{e:?}"))?;
    state
        .apply_command(GameCommand::Combat(CombatCmd::Attack {
            mobile: bob,
            target: Some(ann),
        }))
        .map_err(|e| format!("{e:?}"))?;
    for _ in 0..=EXECUTE_CAST_TICKS {
        state.run_tick(0.05).await;
    }
    assert!(
        state.law.is_criminal(bob, state.tick),
        "executing a downed innocent in Rafdonia is a crime"
    );
    assert!(
        state.law.is_callable(bob, state.tick),
        "guards can be called in Rafdonia"
    );
    assert_eq!(state.notoriety_for(Some(ann), bob), Notoriety::Criminal);
    state.call_guards(ann).await;
    assert_eq!(guard_count(&state), 1, "a guard responds in Rafdonia");
    Ok(())
}

#[tokio::test]
async fn a_lethal_execution_in_rafdonia_is_one_murder() -> Result<(), String> {
    let (mut state, _rx) = law_shard(None, true)?;
    let ann = spawn_player(&mut state, 1, "Ann", SessionId(1))?;
    let bob = spawn_player(&mut state, 2, "Bob", SessionId(2))?;
    // Ann's last charge is gone and she lies downed: the next execution is for good.
    for now in [10u64, 20, 30] {
        state
            .world
            .knock_out(ann, None, now, 2_000)
            .map_err(|e| e.to_string())?;
        if now < 30 {
            state
                .world
                .revive_downed(ann, bob, now + 1)
                .map_err(|e| e.to_string())?;
        }
    }
    state
        .apply_command(GameCommand::Combat(CombatCmd::SetWarMode {
            mobile: bob,
            war_mode: true,
        }))
        .map_err(|e| format!("{e:?}"))?;
    state.handle_attack_request(SessionId(2), ann).await;
    for _ in 0..=EXECUTE_CAST_TICKS {
        state.run_tick(0.05).await;
    }
    assert!(state.world.permadead(ann).is_some(), "Ann was executed");
    assert_eq!(state.world.murders(bob), 1, "counted once");
    Ok(())
}

#[tokio::test]
async fn authentic_evidence_in_rafdonia_triggers_lawful_enforcement_and_replays()
-> Result<(), String> {
    let db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (mut state, mut rx) = law_shard(Some(db), false)?;
    let witness = spawn_player(&mut state, 1, "Witness", SessionId(1))?;
    let accused = spawn_player(&mut state, 2, "Accused", SessionId(2))?;
    let victim = spawn_player(&mut state, 3, "Victim", SessionId(3))?;
    let officer = spawn_guild_officer(&mut state)?;
    let guard = spawn_guard(&mut state, Point3D::new(PLAZA.x, PLAZA.y + 1, PLAZA.z))?;
    let guild = state
        .world
        .spawn_collective("Explorers Guild", "guild")
        .map_err(|e| e.to_string())?;
    let (pack, _) = state.backpack_of(witness).ok_or("witness pack")?;

    // Flush setup commands into the op-log before presenting evidence.
    state.run_tick(0.05).await;

    // 1. Authentic murder claim sealed by the Guild Officer, presented via speech + 0x6C cursor.
    let murder_doc = issue_and_optionally_seal(
        &mut state,
        officer,
        accused,
        victim,
        "Murder in the Labyrinth: Floor 1",
        pack,
        true,
    )?;
    let _ = drain_packets(&mut rx, SessionId(1));

    state
        .handle_unicode_speech(
            SessionId(1),
            0,
            0x03B2,
            3,
            "ENU".to_string(),
            "I have evidence".to_string(),
        )
        .await;
    let cursor = drain_packets(&mut rx, SessionId(1))
        .into_iter()
        .find_map(|p| match p {
            ServerPacket::TargetCursor {
                cursor,
                flags: TargetFlags::Neutral,
                ground: false,
            } => Some(cursor),
            _ => None,
        })
        .ok_or("expected 0x6C target cursor for evidence")?;
    state
        .handle_target_response(
            SessionId(1),
            ClientPacket::TargetResponse {
                cursor_type: TARGET_OBJECT,
                cursor,
                flags: 0,
                serial: murder_doc,
                x: 0,
                y: 0,
                z: 0,
                graphic: 0,
            },
        )
        .await;

    assert!(state.law.is_charged(accused, state.tick));
    assert_eq!(state.world.murders(accused), 0, "a paper kills nobody");
    for viewer in [witness, victim, accused] {
        assert_eq!(
            state.notoriety_for(Some(viewer), accused),
            Notoriety::Innocent,
            "{viewer} saw no crime"
        );
    }
    assert!(
        state
            .world
            .authority_seal(murder_doc)
            .map_err(|e| e.to_string())?
            .is_some_and(|seal| !seal.intact),
        "accepted evidence seal is broken so it cannot be reused"
    );

    // Presenting the same document a second time is rejected.
    assert!(
        state
            .present_evidence(witness, officer, murder_doc)
            .await
            .is_err()
    );

    // 2. Authentic criminal/bounty claim sealed by a social Collective, presented to a Guard.
    let bounty_doc = issue_and_optionally_seal(
        &mut state,
        guild,
        accused,
        victim,
        "Bounty Warrant: Floor 1 Looting",
        pack,
        true,
    )?;
    assert_eq!(
        state.present_evidence(witness, guard, bounty_doc).await,
        Ok(CrimeClaimKind::Criminal)
    );
    assert!(
        state
            .law
            .is_charged(accused, state.tick + 10 * CRIMINAL_TICKS),
        "a lesser charge leaves the murder's standing"
    );

    // 3. Anyone who shouts "guards" in Rafdonia now brings a guard onto the accused, which
    // answers the charge.
    let before_guards = guard_count(&state);
    state.call_guards(victim).await;
    assert_eq!(guard_count(&state), before_guards + 1);
    assert!(!state.law.is_charged(accused, state.tick));
    state.call_guards(victim).await;
    assert_eq!(guard_count(&state), before_guards + 1, "one guard a charge");

    // 4. Persist and verify deterministic replay with zero divergence.
    state.run_tick(0.05).await;
    let source = state
        .db
        .as_ref()
        .ok_or("db")?
        .load_replay()
        .map_err(|e| e.to_string())?
        .ok_or("checkpoint")?;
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

#[tokio::test]
async fn forged_revoked_unsealed_self_sealed_unrelated_or_unheld_evidence_is_rejected()
-> Result<(), String> {
    let (mut state, _rx) = law_shard(None, false)?;
    let witness = spawn_player(&mut state, 1, "Witness", SessionId(1))?;
    let innocent = spawn_player(&mut state, 2, "Innocent", SessionId(2))?;
    let officer = spawn_guild_officer(&mut state)?;
    let guard = spawn_guard(&mut state, Point3D::new(PLAZA.x, PLAZA.y + 1, PLAZA.z))?;
    let (witness_pack, _) = state.backpack_of(witness).ok_or("witness pack")?;
    let (innocent_pack, _) = state.backpack_of(innocent).ok_or("innocent pack")?;

    // 1. High-quality forged murder warrant purporting to come from the Guild Officer.
    let forged = state
        .world
        .forge_document(
            witness,
            officer,
            Some("deed"),
            "Forged Warrant",
            uo_ecsr::ClaimRecord {
                subject: innocent,
                beneficiary: witness,
                obligation_amount: 0,
                claim_label: "Murder in the Labyrinth".to_string(),
                revoked: false,
            },
            999,
            DocumentPlacement::Container {
                container: witness_pack,
            },
        )
        .map_err(|e| e.to_string())?;

    // 2. Authentic sealed warrant that was revoked.
    let revoked = issue_and_optionally_seal(
        &mut state,
        officer,
        innocent,
        witness,
        "Murder Warrant",
        witness_pack,
        true,
    )?;
    state
        .world
        .revoke_claim(officer, revoked)
        .map_err(|e| e.to_string())?;

    // 3. Unsealed murder claim.
    let unsealed = issue_and_optionally_seal(
        &mut state,
        officer,
        innocent,
        witness,
        "Murder Report",
        witness_pack,
        false,
    )?;

    // 4. Broken-seal murder claim.
    let broken = issue_and_optionally_seal(
        &mut state,
        officer,
        innocent,
        witness,
        "Murder Indictment",
        witness_pack,
        true,
    )?;
    state
        .world
        .break_seal(officer, broken)
        .map_err(|e| e.to_string())?;

    // 5. Self-sealed claim by an ordinary player (not a recognized authority).
    let self_sealed = issue_and_optionally_seal(
        &mut state,
        witness,
        innocent,
        witness,
        "Murder in the Labyrinth",
        witness_pack,
        true,
    )?;

    // 6. Authentic sealed but unrelated civil claims.
    let iou = issue_and_optionally_seal(
        &mut state,
        officer,
        innocent,
        witness,
        "Debt IOU: 500gp",
        witness_pack,
        true,
    )?;
    let deed = issue_and_optionally_seal(
        &mut state,
        officer,
        innocent,
        witness,
        "Market Stall #3 Deed",
        witness_pack,
        true,
    )?;

    // 7. Authentic sealed murder claim NOT in witness's custody (carried by someone else).
    let not_held = issue_and_optionally_seal(
        &mut state,
        officer,
        innocent,
        witness,
        "Murder Warrant",
        innocent_pack,
        true,
    )?;

    // 8. Authentic sealed claim naming the Guild Officer or Guard as the accused.
    let against_officer = issue_and_optionally_seal(
        &mut state,
        guard,
        officer,
        witness,
        "Murder Warrant",
        witness_pack,
        true,
    )?;

    // 9. Sealed by a collective that is no guild and no polity.
    let mut collective_warrant = |name: &str, kind: &str| {
        let issuer = state.world.spawn_collective(name, kind);
        let issuer = issuer.map_err(|e| e.to_string())?;
        issue_and_optionally_seal(
            &mut state,
            issuer,
            innocent,
            witness,
            "Murder Warrant",
            witness_pack,
            true,
        )
    };
    let by_a_band = collective_warrant("Merry Band", "band")?;
    let by_the_crown = collective_warrant("the Crown of Rafdonia", "polity")?;

    for doc in [
        forged,
        revoked,
        unsealed,
        broken,
        self_sealed,
        iou,
        deed,
        not_held,
        against_officer,
        by_a_band,
    ] {
        assert!(
            state.present_evidence(witness, officer, doc).await.is_err(),
            "document {doc} must be rejected"
        );
    }

    assert!(!state.law.is_charged(innocent, state.tick));
    assert!(!state.law.is_criminal(innocent, state.tick));
    assert!(!state.law.is_callable(innocent, state.tick));
    assert_eq!(
        state.notoriety_for(Some(witness), innocent),
        Notoriety::Innocent
    );
    let guards_before = guard_count(&state);
    state.call_guards(witness).await;
    assert_eq!(
        guard_count(&state),
        guards_before,
        "no guard calls on innocent"
    );

    // The same witness, officer and accused, with a document that is in order.
    assert_eq!(
        state.present_evidence(witness, officer, by_the_crown).await,
        Ok(CrimeClaimKind::Murder)
    );
    assert!(state.law.is_charged(innocent, state.tick));
    // Its seal is spent, and it takes no other.
    let again = GameCommand::SealDocument {
        issuer: officer,
        document: by_the_crown,
    };
    assert!(state.apply_command(again).is_err());
    let twice = state.present_evidence(witness, officer, by_the_crown).await;
    assert!(twice.is_err());
    Ok(())
}

/// Someone charged hears of it as it walks into town and as the charge fades, and guards come
/// for it only there.
#[tokio::test]
async fn the_charged_are_called_on_in_town_alone_and_told_so() -> Result<(), String> {
    let (mut state, mut rx) = law_shard(None, false)?;
    let ann = spawn_player(&mut state, 1, "Ann", SessionId(1))?;
    let bob = spawn_player(&mut state, 2, "Bob", SessionId(2))?;
    let town = &state.config.guarded[0];
    let gate = Point3D::new(town.x1, town.y1, PLAZA.z);
    let outside = Point3D::new(town.x1 - 1, town.y1, PLAZA.z);
    let floor1 = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let (can, cannot) = (
        "Guards can now be called on you!",
        "Guards can no longer be called on you.",
    );
    state.law.charge(bob, CrimeClaimKind::Criminal, state.tick);
    for (facet, at, comes) in [
        (Facet::Felucca, outside, false),
        (floor1, FLOOR1_POS, false),
        (Facet::Felucca, gate, true),
    ] {
        let stands = state.world.set_mobile_position(bob, facet, at);
        stands.map_err(|e| e.to_string())?;
        assert_eq!(state.guard_candidate(ann, bob), comes, "{at:?}");
    }
    let now = state.world.mobile_snapshot(bob);
    let now = now.map_err(|e| e.to_string())?;
    let before = (Facet::Felucca, outside);
    state.warn_murderer_entering(bob, before, &now).await;
    assert!(said(&drain_packets(&mut rx, SessionId(2)), can));

    state.tick += CRIMINAL_TICKS;
    state.run_law().await;
    assert!(!state.guard_candidate(ann, bob));
    assert!(said(&drain_packets(&mut rx, SessionId(2)), cannot));

    // Whoever saw a murderer kill can still call guards on it, so it is not told otherwise.
    let count = GameCommand::Combat(CombatCmd::CountMurder {
        murderer: bob,
        victim: ann,
    });
    state.apply_command(count).map_err(|e| format!("{e:?}"))?;
    state.law.charge(bob, CrimeClaimKind::Criminal, state.tick);
    state.tick += CRIMINAL_TICKS;
    state.run_law().await;
    assert!(!said(&drain_packets(&mut rx, SessionId(2)), cannot));
    Ok(())
}

/// Guards come for a murderer on the plaza and for nobody on a floor of the Labyrinth, even one
/// that the configuration calls guarded.
#[tokio::test]
async fn guards_do_not_answer_in_the_labyrinth() -> Result<(), String> {
    let (mut state, _rx) = law_shard(None, false)?;
    let ann = spawn_player(&mut state, 1, "Ann", SessionId(1))?;
    let bob = spawn_player(&mut state, 2, "Bob", SessionId(2))?;
    let floor1 = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let count = GameCommand::Combat(CombatCmd::CountMurder {
        murderer: bob,
        victim: ann,
    });
    state.apply_command(count).map_err(|e| format!("{e:?}"))?;
    let knows = SocialRelation::KnownMurders(1);
    let ann_knows = state.world.set_social_relation(ann, bob, knows);
    ann_knows.map_err(|e| e.to_string())?;
    // A crime on the plaza that guards can still be called for, too.
    state.law.attack(&state.world, bob, ann, state.tick);
    state.law.make_callable(bob, state.tick);
    assert!(state.law.is_criminal(bob, state.tick));
    for (facet, at, guards) in [(floor1, FLOOR1_POS, 0), (Facet::Felucca, PLAZA, 1)] {
        for mobile in [ann, bob] {
            let stands = state.world.set_mobile_position(mobile, facet, at);
            stands.map_err(|e| e.to_string())?;
        }
        assert!(crate::law::guarded(&state.config.guarded, facet, at));
        let bobs = state.world.mobile_snapshot(bob);
        let bobs = bobs.map_err(|e| e.to_string())?;
        assert_eq!(state.guard_candidate(ann, bob), guards > 0, "{facet:?}");
        assert_eq!(state.always_callable(ann, &bobs), guards > 0, "{facet:?}");
        state.call_guards(ann).await;
        assert_eq!(guard_count(&state), guards, "{facet:?}");
    }
    Ok(())
}

/// Shouting on brings no second guard onto somebody who has one, and brings one onto somebody who
/// got away from it, and onto somebody beside them, but none onto somebody hidden.
#[tokio::test]
async fn one_guard_is_enough_until_its_prey_gets_away() -> Result<(), String> {
    let (mut state, _rx) = law_shard(None, false)?;
    let ann = spawn_player(&mut state, 1, "Ann", SessionId(1))?;
    let tile = |tiles| Point3D::new(PLAZA.x + tiles, PLAZA.y, PLAZA.z);
    let wolf = |at| {
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a wolf".to_string(),
            key: Some(RuleKey::of("wolf")),
            body: 0x00E1,
            hue: 0,
            facet: Facet::Felucca,
            at,
            home: at,
            range: 0,
            temper: Temper::Aggressive,
            stats: None,
        })
    };
    let first = super::portals::run(&mut state, wolf(tile(1)))?.ok_or("a wolf")?;
    for (tiles, guards) in [(1, 1), (1, 1), (2, 1), (3, 2), (3, 2)] {
        let moved = (state.world).set_mobile_position(first, Facet::Felucca, tile(tiles));
        moved.map_err(|e| e.to_string())?;
        state.call_guards(ann).await;
        assert_eq!(guard_count(&state), guards, "the wolf {tiles} tiles off");
    }
    let second = super::portals::run(&mut state, wolf(tile(3)))?.ok_or("a second wolf")?;
    let hide = GameCommand::Hide {
        mobile: second,
        stealth_steps: 0,
    };
    super::portals::run(&mut state, hide)?;
    state.call_guards(ann).await;
    assert_eq!(guard_count(&state), 2, "no guard finds the hidden wolf");
    let reveal = GameCommand::Reveal { mobile: second };
    super::portals::run(&mut state, reveal)?;
    for _ in 0..2 {
        state.call_guards(ann).await;
        assert_eq!(guard_count(&state), 3, "one for the second wolf");
    }
    Ok(())
}

#[tokio::test]
async fn evidence_presented_inside_labyrinth_is_rejected_and_silent_when_accused_is_below()
-> Result<(), String> {
    let (mut state, mut rx) = law_shard(None, false)?;
    let witness = spawn_player(&mut state, 1, "Witness", SessionId(1))?;
    let accused = spawn_player(&mut state, 2, "Accused", SessionId(2))?;
    let officer = spawn_guild_officer(&mut state)?;
    let floor1 = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let (pack, _) = state.backpack_of(witness).ok_or("witness pack")?;

    let doc_below = issue_and_optionally_seal(
        &mut state,
        officer,
        accused,
        witness,
        "Murder in the Labyrinth",
        pack,
        true,
    )?;
    // Move witness + officer onto Floor 1: law refuses to hear evidence inside.
    state
        .world
        .set_mobile_position(witness, floor1, FLOOR1_POS)
        .map_err(|e| e.to_string())?;
    state
        .world
        .set_mobile_position(
            officer,
            floor1,
            Point3D::new(FLOOR1_POS.x + 1, FLOOR1_POS.y, 0),
        )
        .map_err(|e| e.to_string())?;
    assert!(
        state
            .present_evidence(witness, officer, doc_below)
            .await
            .is_err()
    );
    assert!(!state.law.is_charged(accused, state.tick));

    // Move witness + officer back to Rafdonia while accused stays inside Floor 1.
    state
        .world
        .set_mobile_position(witness, Facet::Felucca, PLAZA)
        .map_err(|e| e.to_string())?;
    state
        .world
        .set_mobile_position(
            officer,
            Facet::Felucca,
            Point3D::new(PLAZA.x, PLAZA.y + EVIDENCE_RANGE - 1, PLAZA.z),
        )
        .map_err(|e| e.to_string())?;
    state
        .world
        .set_mobile_position(accused, floor1, FLOOR1_POS)
        .map_err(|e| e.to_string())?;
    let _ = drain_packets(&mut rx, SessionId(2));

    // The law cannot reach the accused down there, and a flag would fade before they are back:
    // the officer hands the document back whole.
    assert!(
        state
            .present_evidence(witness, officer, doc_below)
            .await
            .is_err()
    );
    assert!(!state.law.is_charged(accused, state.tick));
    assert!(!state.law.is_criminal(accused, state.tick));
    assert!(
        drain_packets(&mut rx, SessionId(2)).is_empty(),
        "no alert leaked to accused inside the Labyrinth"
    );
    state.call_guards(witness).await;
    assert_eq!(guard_count(&state), 0);

    // Nor while their player is away.
    state
        .world
        .set_mobile_position(accused, Facet::Felucca, PLAZA)
        .map_err(|e| e.to_string())?;
    let failed = |e| format!("{e:?}");
    state
        .apply_command(GameCommand::LogOut { mobile: accused })
        .map_err(failed)?;
    assert!(
        state
            .present_evidence(witness, officer, doc_below)
            .await
            .is_err()
    );
    state
        .apply_command(GameCommand::LogIn { mobile: accused })
        .map_err(failed)?;

    // Once they stand in Rafdonia the same document is enforced.
    assert_eq!(
        state.present_evidence(witness, officer, doc_below).await,
        Ok(CrimeClaimKind::Murder)
    );
    assert!(state.law.is_charged(accused, state.tick));
    let guards_before = guard_count(&state);
    state.call_guards(witness).await;
    assert_eq!(guard_count(&state), guards_before + 1);
    Ok(())
}

/// Poisons `Bob` by `Ann` where both stand on `facet`, brings both to the plaza, and lets the
/// poison bite there. Whether Ann is a criminal then.
async fn criminal_after_a_bite_in_the_plaza(facet: Facet, at: Point3D) -> Result<bool, String> {
    let (mut state, _rx) = law_shard(None, false)?;
    let ann = spawn_player(&mut state, 1, "Ann", SessionId(1))?;
    let bob = spawn_player(&mut state, 2, "Bob", SessionId(2))?;
    for mobile in [ann, bob] {
        state
            .world
            .set_mobile_position(mobile, facet, at)
            .map_err(|e| e.to_string())?;
    }
    assert!(state.poison_mobile(ann, bob, 0).await, "poisoned");
    // As `ExpelFloor` does, a floor's end takes both to the plaza with the poison in Bob.
    for mobile in [ann, bob] {
        state
            .world
            .set_mobile_position(mobile, Facet::Felucca, PLAZA)
            .map_err(|e| e.to_string())?;
    }
    // Long enough for the crime of the poisoning itself, if it was one, to be forgotten.
    state.tick += crate::law::AGGRESSION_TICKS;
    let hits = |state: &ShardState| state.world.vitals_of(bob).map_or(0, |v| v.hits);
    let before = hits(&state);
    state.run_poison().await;
    assert!(hits(&state) < before, "the poison bites");
    Ok(state.law.is_criminal(ann, state.tick))
}

#[tokio::test]
async fn poison_given_in_the_labyrinth_is_no_crime_when_it_bites_outside() -> Result<(), String> {
    let floor1 = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    assert!(!criminal_after_a_bite_in_the_plaza(floor1, FLOOR1_POS).await?);
    assert!(
        criminal_after_a_bite_in_the_plaza(Facet::Felucca, PLAZA).await?,
        "poison given in Rafdonia still is"
    );
    Ok(())
}

#[test]
fn guild_officer_role_round_trips_and_guard_keyword_check() {
    assert_eq!(NpcRole::parse("guild_officer"), Some(NpcRole::GuildOfficer));
    assert_eq!(NpcRole::GuildOfficer.as_str(), "guild_officer");
    assert_eq!(NpcRole::GuildOfficer.title(), "the guild officer");
    assert_eq!(GUARDS_KEYWORD, 0x0007);
}

/// `document` picked with the cursor that asks for evidence.
async fn present(state: &mut ShardState, session: SessionId, document: Serial) {
    state
        .ask_target(
            session,
            Purpose::PresentEvidence,
            TargetFlags::Neutral,
            false,
        )
        .await;
    let pick = ClientPacket::TargetResponse {
        cursor_type: TARGET_OBJECT,
        cursor: state.next_cursor,
        flags: 0,
        serial: document,
        x: 0,
        y: 0,
        z: 0,
        graphic: 0,
    };
    state.handle_target_response(session, pick).await;
}

/// Accepted evidence loses its seal, which no trade window shows. So a document offered in a
/// trade, itself or inside a bag, is refused, and heard once the trade is off.
#[tokio::test]
async fn evidence_offered_in_a_trade_is_refused_with_its_seal_whole() -> Result<(), String> {
    for in_bag in [false, true] {
        let (mut state, mut rx) = law_shard(None, false)?;
        let witness = spawn_player(&mut state, 1, "Witness", SessionId(1))?;
        let buyer = spawn_player(&mut state, 2, "Buyer", SessionId(2))?;
        let accused = spawn_player(&mut state, 3, "Accused", SessionId(3))?;
        let officer = spawn_guild_officer(&mut state)?;
        let (pack, _) = state.backpack_of(witness).ok_or("witness pack")?;
        let bag = super::trade::put_in(&mut state, pack, "Bag", 0x0E76, 1)?;
        let document = issue_and_optionally_seal(
            &mut state,
            officer,
            accused,
            buyer,
            "Murder in the Labyrinth: Floor 1",
            if in_bag { bag } else { pack },
            true,
        )?;
        let offered = if in_bag { bag } else { document };
        state
            .apply_command(GameCommand::LiftItem {
                mobile: witness,
                item: offered,
                amount: None,
            })
            .map_err(|e| format!("{e:?}"))?;
        assert!(
            state
                .drop_into_trade(SessionId(1), witness, offered, buyer, (9, 9))
                .await
        );
        let (own_box, _) =
            trade_boxes(&drain_packets(&mut rx, SessionId(1))).ok_or("a trade opens")?;

        present(&mut state, SessionId(1), document).await;
        let shown = drain_packets(&mut rx, SessionId(1));
        let seal = state.world.authority_seal(document);
        assert!(
            seal.is_ok_and(|seal| seal.is_some_and(|seal| seal.intact)),
            "in a bag: {in_bag}: the buyer gets it sealed"
        );
        assert!(!state.law.is_charged(accused, state.tick), "{in_bag}");
        assert!(
            said(&shown, "Não dá para usar isso enquanto estiver na troca."),
            "in a bag: {in_bag}: {shown:?}"
        );

        state
            .handle_trade_action(SessionId(1), own_box, TradeAction::Cancel)
            .await;
        present(&mut state, SessionId(1), document).await;
        assert!(state.law.is_charged(accused, state.tick), "{in_bag}");
    }
    Ok(())
}
