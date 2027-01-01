//! End-to-end metal-tier vertical slice tests (RFC-0028, RFC-0033 §7):
//! ore smelting -> ingot stacking -> blacksmithy forging -> equipment scaling ->
//! combat kinetic wear -> full-backpack ground overflow (`0xF3`).

use super::*;
use crate::armor::WornArmor;
use crate::blacksmithy;
use crate::combat;
use crate::crafting;
use crate::harvest;
use crate::metal_tiers::{self, MetalTier};
use crate::smelting;
use crate::weapons;
use crate::weight;
use uo_ecsr::{MaterialProps, MaterialState, StimulusKind};

#[test]
fn material_combat_bonuses_scale_monotonically_from_props_only() {
    let mut prev_dmg = 0;
    let mut prev_ar = 0;
    for spec in crate::Content::test_embedded().metals.all() {
        let state = MaterialState::for_props(&spec.props);
        let dmg = metal_tiers::material_damage_bonus(&spec.props, Some(&state));
        let ar = metal_tiers::material_armor_bonus(&spec.props, Some(&state));
        assert!(dmg > prev_dmg, "{} damage bonus", spec.name);
        assert!(ar > prev_ar, "{} armor bonus", spec.name);
        prev_dmg = dmg;
        prev_ar = ar;

        let mut broken = state;
        broken.integrity = 0;
        assert_eq!(
            metal_tiers::material_damage_bonus(&spec.props, Some(&broken)),
            0,
            "broken {} gives no damage bonus",
            spec.name
        );
        assert_eq!(
            metal_tiers::material_armor_bonus(&spec.props, Some(&broken)),
            0,
            "broken {} gives no armor bonus",
            spec.name
        );
    }

    let wood = MaterialProps {
        flammability: 550,
        conductivity: 40,
        brittleness: 250,
        buoyancy: 650,
        porosity: 450,
        thermal_resistance: 500,
        max_integrity: 500,
    };
    assert_eq!(metal_tiers::material_damage_bonus(&wood, None), 0);
    assert_eq!(metal_tiers::material_armor_bonus(&wood, None), 0);
}

#[tokio::test]
async fn lythinium_smelt_forge_equip_combat_wear_and_overflow_e2e() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(65_536);
    let mut state = ShardState::new(
        ShardConfig::default(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    );

    let session = SessionId(42);
    state.sessions.entry(session).or_default().account = Some(11);
    let mut request = creation("Smith");
    request.skills = vec![
        (classic(harvest::MINING), 50),
        (classic(blacksmithy::BLACKSMITH), 50),
        (2, 0),
        (3, 0),
    ];
    state.handle_create_character(session, request).await;
    let smith = *state
        .session_to_serial
        .get(&session)
        .ok_or("smith spawned")?;

    // Set Mining, Smelting & Blacksmithy to 100.0 so mining, smelting and forging always
    // succeed deterministically.
    let mut skills = state.world.skills_of(smith).map_err(|e| e.to_string())?;
    skills.set_base(harvest::MINING, SKILL_CAP);
    skills.set_base(crate::smelting::SMELTING, SKILL_CAP);
    skills.set_base(blacksmithy::BLACKSMITH, SKILL_CAP);
    state
        .world
        .set_skills(smith, skills)
        .map_err(|e| e.to_string())?;

    let pack = state.worn_backpack(smith).ok_or("smith backpack")?;
    let me = state
        .world
        .mobile_snapshot(smith)
        .map_err(|e| e.to_string())?;

    let hammer = state
        .world
        .items_in_container(pack)
        .unwrap_or_default()
        .into_iter()
        .find(|&item| state.world.item_graphic(item) == Ok(blacksmithy::HAMMER_GRAPHIC))
        .ok_or("smith hammer")?;

    // Place anvil and forge within reach.
    for (item_type, graphic, dx) in [("Anvil", 0x0FAF, 1), ("Forge", 0x0FB1, 2)] {
        state
            .apply_command(GameCommand::DefineItemType {
                item_type: item_type.to_string(),
                name: item_type.to_lowercase(),
                graphic,
                hue: 0,
                weight: 255,
            })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::SpawnItem {
                item_type: item_type.to_string(),
                facet: me.facet,
                at: Point3D::new(me.pos.x + dx, me.pos.y, me.pos.z),
                amount: 1,
                hue: None,
            })
            .map_err(|e| format!("{e:?}"))?;
    }
    let forge = state
        .world
        .items_in_range(me.facet, me.pos, 3)
        .into_iter()
        .find(|&item| state.world.item_graphic(item) == Ok(0x0FB1))
        .ok_or("forge placed")?;

    let sent = |rx: &mut mpsc::Receiver<NetCommand>| {
        let mut packets = Vec::new();
        while let Ok(command) = rx.try_recv() {
            if let NetCommand::Send {
                session: to,
                packet,
            } = command
                && to == session
            {
                packets.push(packet);
            }
        }
        packets
    };
    let cursor_of = |packets: &[ServerPacket]| {
        packets.iter().find_map(|packet| match packet {
            ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
            _ => None,
        })
    };
    let menu_of = |packets: &[ServerPacket]| {
        packets.iter().find_map(|packet| match packet {
            ServerPacket::CompressedGump {
                serial,
                gump_id: crafting::CRAFT_GUMP,
                layout,
                texts,
                ..
            } if *serial == smith => Some((layout.clone(), texts.clone())),
            _ => None,
        })
    };
    let press = |button: u32| ClientPacket::GumpResponse {
        serial: smith,
        gump_id: crafting::CRAFT_GUMP,
        button,
        switches: Vec::new(),
        texts: Vec::new(),
    };
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    sent(&mut rx);

    // 1. Smelt two piles of LythiniumOre (15 + 15 = 30 large ore -> 60 LythiniumIngot).
    let lyth = crate::Content::test_embedded()
        .metals
        .of(MetalTier::Lythinium);
    let lyth_ore_type = metal_tiers::ore_type_for(MetalTier::Lythinium);
    assert!(state.ensure_builtin_type(lyth_ore_type));
    for _ in 0..2 {
        let ore = state
            .apply_command(GameCommand::Economy(EconomyCmd::Gather {
                mobile: smith,
                item_type: lyth_ore_type.to_string(),
                amount: 15,
                into: pack,
                joins: None,
                at: Point3D::new(50, 70, 0),
            }))
            .map_err(|e| format!("{e:?}"))?
            .ok_or("lythinium ore")?;
        state.handle_double_click(session, ore, false).await;
        let cursor = cursor_of(&sent(&mut rx)).ok_or("smelt target cursor")?;
        state
            .handle_target_response(
                session,
                ClientPacket::TargetResponse {
                    cursor_type: 0,
                    cursor,
                    flags: 0,
                    serial: forge,
                    x: 0,
                    y: 0,
                    z: 0,
                    graphic: 0,
                },
            )
            .await;
        let _ = sent(&mut rx);
        assert!(!state.world.contains(ore));
    }

    let total_ingots = |state: &ShardState| -> u32 {
        state
            .world
            .items_in_container(pack)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| {
                state
                    .world
                    .item_stack(item)
                    .ok()
                    .filter(|s| {
                        s.item_type.as_deref() == Some(metal_tiers::ingot_type_for(lyth.tier))
                    })
                    .map(|s| u32::from(s.amount))
            })
            .sum()
    };
    let ingot_piles: Vec<Serial> = state
        .world
        .items_in_container(pack)
        .unwrap_or_default()
        .into_iter()
        .filter(|&item| {
            state.world.item_stack(item).is_ok_and(|s| {
                s.item_type.as_deref() == Some(metal_tiers::ingot_type_for(lyth.tier))
            })
        })
        .collect();
    assert!(!ingot_piles.is_empty(), "smelted lythinium ingots in pack");
    assert_eq!(total_ingots(&state), 60, "30 large ore yield 60 ingots");
    for &pile in &ingot_piles {
        let ingot_stack = state.world.item_stack(pile).map_err(|e| e.to_string())?;
        assert_eq!(ingot_stack.graphic, smelting::INGOT_GRAPHIC);
        assert_eq!(ingot_stack.hue, lyth.hue);
        assert_eq!(
            state
                .world
                .material_props(pile)
                .map_err(|e| e.to_string())?,
            Some(lyth.props)
        );
        assert_eq!(
            state
                .world
                .material_state(pile)
                .map_err(|e| e.to_string())?,
            Some(MaterialState::for_props(&lyth.props))
        );
    }

    // 2. Open blacksmithy gump, cycle Iron -> Steel -> Lythinium, and forge Broadsword + PlateChest.
    state.handle_double_click(session, hammer, false).await;
    let (_, texts) = menu_of(&sent(&mut rx)).ok_or("blacksmithy menu")?;
    assert!(texts.iter().any(|t| t.contains("METAL: IRON")));

    state
        .handle_packet(session, version, press(crafting::MATERIAL_BUTTON))
        .await;
    let (_, texts) = menu_of(&sent(&mut rx)).ok_or("steel menu")?;
    assert!(texts.iter().any(|t| t.contains("METAL: STEEL")));

    state
        .handle_packet(session, version, press(crafting::MATERIAL_BUTTON))
        .await;
    let (_, texts) = menu_of(&sent(&mut rx)).ok_or("lythinium menu")?;
    assert!(texts.iter().any(|t| t.contains("METAL: LYTHINIUM")));

    // Bladed is category 5 (button 1 + 0 + 5*7 = 36); Broadsword is index 0 (button 1 + 1 + 0*7 = 2).
    state.handle_packet(session, version, press(36)).await;
    let _ = sent(&mut rx);
    state.handle_packet(session, version, press(2)).await;
    for _ in 0..=crafting::CRAFT_DELAY_TICKS {
        state.run_tick(0.05).await;
    }
    let (layout, _) = menu_of(&sent(&mut rx)).ok_or("broadsword forged menu")?;
    assert!(layout.contains("1044154"), "you create the item");
    assert_eq!(total_ingots(&state), 50, "broadsword uses 10");

    let sword = state
        .world
        .items_in_container(pack)
        .unwrap_or_default()
        .into_iter()
        .find(|&item| state.world.item_graphic(item) == Ok(0x0F5E))
        .ok_or("lythinium broadsword in pack")?;
    let sword_stack = state.world.item_stack(sword).map_err(|e| e.to_string())?;
    assert_eq!(
        sword_stack.item_type.as_deref(),
        Some("LythiniumBroadsword")
    );
    assert_eq!(sword_stack.hue, lyth.hue);
    assert_eq!(
        state
            .world
            .material_props(sword)
            .map_err(|e| e.to_string())?,
        Some(lyth.props)
    );
    assert_eq!(
        state
            .world
            .material_state(sword)
            .map_err(|e| e.to_string())?
            .map(|s| s.integrity),
        Some(lyth.props.max_integrity)
    );

    // Platemail is category 2 (button 1 + 0 + 2*7 = 15); PlateChest is index 4 (button 1 + 1 + 4*7 = 30).
    state.handle_packet(session, version, press(15)).await;
    let _ = sent(&mut rx);
    state.handle_packet(session, version, press(30)).await;
    for _ in 0..=crafting::CRAFT_DELAY_TICKS {
        state.run_tick(0.05).await;
    }
    let (layout, _) = menu_of(&sent(&mut rx)).ok_or("plate chest forged menu")?;
    assert!(layout.contains("1044154"), "plate chest created");
    assert_eq!(total_ingots(&state), 25, "plate chest uses 25");

    let plate = state
        .world
        .items_in_container(pack)
        .unwrap_or_default()
        .into_iter()
        .find(|&item| state.world.item_graphic(item) == Ok(0x1415))
        .ok_or("lythinium plate chest in pack")?;
    assert_eq!(
        state
            .world
            .item_stack(plate)
            .map_err(|e| e.to_string())?
            .hue,
        lyth.hue
    );
    assert_eq!(
        state
            .world
            .material_props(plate)
            .map_err(|e| e.to_string())?,
        Some(lyth.props)
    );

    // 3. Equip sword on smith and plate on a dummy opponent; verify scaled damage & AR.
    let target = state
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a dummy".to_string(),
            key: None,
            body: 0x0190,
            hue: 0,
            facet: me.facet,
            at: Point3D::new(me.pos.x + 1, me.pos.y, me.pos.z),
            home: Point3D::new(me.pos.x + 1, me.pos.y, me.pos.z),
            range: 0,
            temper: Temper::Calm,
            stats: Some(CreatureStats {
                hits: 200,
                stats: Stats {
                    str_val: 50,
                    dex_val: 50,
                    int_val: 10,
                },
                damage: DamageRange { min: 1, max: 2 },
                skills: Vec::new(),
            }),
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("dummy spawned")?;

    let base_broadsword = weapons::weapon_of(0x0F5E).ok_or("base broadsword")?;
    state
        .apply_command(GameCommand::LiftItem {
            mobile: smith,
            item: sword,
            amount: None,
        })
        .map_err(|e| format!("{e:?}"))?;
    state
        .apply_command(GameCommand::EquipItem {
            mobile: smith,
            item: sword,
            wearer: smith,
            layer: Layer::OneHanded,
        })
        .map_err(|e| format!("{e:?}"))?;
    let lyth_sword = weapons::wielded(&state.world, smith);
    let expected_bonus = metal_tiers::material_damage_bonus(&lyth.props, None);
    assert_eq!(expected_bonus, 4);
    assert_eq!(
        lyth_sword.min_damage,
        base_broadsword.min_damage + expected_bonus
    );
    assert_eq!(
        lyth_sword.max_damage,
        base_broadsword.max_damage + expected_bonus
    );
    let (smin, smax) = combat::status_damage(&state.config.content.skills, &state.world, smith);
    assert!(smin > 0 && smax > smin);

    // Compare AR of LythiniumPlateChest vs plain iron PlateChest on the dummy.
    state
        .world
        .spawn_worn(target, "iron plate", Layer::InnerTorso, 0x1415, 0)
        .map_err(|e| e.to_string())?;
    let iron_ar = WornArmor::of(&state.world, target).total();
    // Replace worn iron chest with Lythinium plate chest (use fresh mobile to keep test clean).
    let armored = state
        .apply_command(GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a knight".to_string(),
            key: None,
            body: 0x0190,
            hue: 0,
            facet: me.facet,
            at: Point3D::new(me.pos.x, me.pos.y + 1, me.pos.z),
            home: Point3D::new(me.pos.x, me.pos.y + 1, me.pos.z),
            range: 0,
            temper: Temper::Calm,
            stats: Some(CreatureStats {
                hits: 200,
                stats: Stats {
                    str_val: 50,
                    dex_val: 50,
                    int_val: 10,
                },
                damage: DamageRange { min: 1, max: 2 },
                skills: Vec::new(),
            }),
        }))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("armored dummy")?;
    state
        .apply_command(GameCommand::LiftItem {
            mobile: smith,
            item: plate,
            amount: None,
        })
        .map_err(|e| format!("{e:?}"))?;
    state
        .apply_command(GameCommand::EquipItem {
            mobile: smith,
            item: plate,
            wearer: armored,
            layer: Layer::InnerTorso,
        })
        .map_err(|e| format!("{e:?}"))?;
    let lyth_ar = WornArmor::of(&state.world, armored).total();
    // 40 * 0.35 = 14 -> rounded 14; 44 * 0.35 = 15.4 -> rounded 15.
    assert_eq!(iron_ar, 14);
    assert_eq!(lyth_ar, 15);
    assert!(lyth_ar > iron_ar);

    // 4. Swing in combat: weapon and hit armor lose integrity deterministically via ApplyStimulus.
    let weapon_before = state
        .world
        .material_state(sword)
        .map_err(|e| e.to_string())?
        .ok_or("sword state")?
        .integrity;
    let armor_before = state
        .world
        .material_state(plate)
        .map_err(|e| e.to_string())?
        .ok_or("plate state")?
        .integrity;
    // Run swings until the armored chest slot has taken at least one hit.
    let mut armor_after = armor_before;
    for _ in 0..40 {
        state.tick += 1;
        state
            .swing(smith, armored, lyth_sword.animation, Some(10))
            .await;
        armor_after = state
            .world
            .material_state(plate)
            .map_err(|e| e.to_string())?
            .ok_or("plate state")?
            .integrity;
        if armor_after < armor_before {
            break;
        }
    }
    let weapon_after = state
        .world
        .material_state(sword)
        .map_err(|e| e.to_string())?
        .ok_or("sword state")?
        .integrity;
    assert!(
        weapon_after < weapon_before,
        "swung weapon wore down: {weapon_before} -> {weapon_after}"
    );
    assert!(
        armor_after < armor_before,
        "hit armor wore down: {armor_before} -> {armor_after}"
    );
    // Steel wears faster than Mithril under identical kinetic stimulus.
    let steel = crate::Content::test_embedded().metals.of(MetalTier::Steel);
    let mithril = crate::Content::test_embedded()
        .metals
        .of(MetalTier::Mithril);
    let steel_loss = (u32::from(metal_tiers::WEAPON_WEAR_INTENSITY)
        * (200 + u32::from(steel.props.brittleness)))
        / 2000;
    let mithril_loss = (u32::from(metal_tiers::WEAPON_WEAR_INTENSITY)
        * (200 + u32::from(mithril.props.brittleness)))
        / 2000;
    assert!(steel_loss > mithril_loss);

    // 5. Full-backpack overflow: forged LythiniumBroadsword drops cleanly at feet with 0xF3.
    state
        .apply_command(GameCommand::DefineItemType {
            item_type: "LeadBallast".to_string(),
            name: "lead ballast".to_string(),
            graphic: 0x1771,
            hue: 0,
            weight: 100,
        })
        .map_err(|e| format!("{e:?}"))?;
    let current_w = weight::contents_weight(&state.world, pack);
    let need = weight::BACKPACK_MAX_WEIGHT.saturating_sub(current_w + 1);
    let full_hundreds = need / 100;
    for _ in 0..full_hundreds {
        state
            .apply_command(GameCommand::SpawnItemIn {
                item_type: "LeadBallast".to_string(),
                container: pack,
                at: Point3D::new(40, 40, 0),
                amount: 1,
                hue: None,
            })
            .map_err(|e| format!("{e:?}"))?;
    }
    let rem = need % 100;
    if rem > 0 {
        state
            .apply_command(GameCommand::DefineItemType {
                item_type: "LeadTrim".to_string(),
                name: "lead trim".to_string(),
                graphic: 0x1772,
                hue: 0,
                weight: u16::try_from(rem).unwrap_or(1),
            })
            .map_err(|e| format!("{e:?}"))?;
        state
            .apply_command(GameCommand::SpawnItemIn {
                item_type: "LeadTrim".to_string(),
                container: pack,
                at: Point3D::new(40, 40, 0),
                amount: 1,
                hue: None,
            })
            .map_err(|e| format!("{e:?}"))?;
    }
    assert!(
        weight::contents_weight(&state.world, pack) + 6 > weight::BACKPACK_MAX_WEIGHT,
        "broadsword (6 stones) must overflow backpack"
    );

    sent(&mut rx);
    state.handle_packet(session, version, press(36)).await;
    let _ = sent(&mut rx);
    state.handle_packet(session, version, press(2)).await;
    for _ in 0..=crafting::CRAFT_DELAY_TICKS {
        state.run_tick(0.05).await;
    }
    let packets = sent(&mut rx);
    assert_eq!(total_ingots(&state), 15, "10 ingots consumed");
    let ground_sword = state
        .world
        .items_in_range(me.facet, me.pos, 0)
        .into_iter()
        .find(|&item| state.world.item_graphic(item) == Ok(0x0F5E))
        .ok_or("overflow sword dropped at crafter feet")?;
    let ground = state
        .world
        .ground_item(ground_sword)
        .map_err(|e| e.to_string())?;
    assert_eq!(ground.pos, me.pos);
    assert_eq!(ground.hue, lyth.hue);
    let goes = state.world.litter_until(ground_sword);
    assert!(goes.is_some(), "it is left there as if dropped");
    assert_eq!(
        state
            .world
            .material_props(ground_sword)
            .map_err(|e| e.to_string())?,
        Some(lyth.props)
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::WorldItem {
                item,
                layout: WorldItemLayout::HighSeas,
            } if item.serial == ground_sword && item.hue == lyth.hue && item.pos == me.pos
        )),
        "0xF3 WorldItem emitted for overflow sword: {packets:?}"
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { text, .. } if text == crafting::PLACED_AT_FEET
        )),
        "player notified sword was placed at feet"
    );

    // 6. Op-log records DefineMaterialPrefab, Craft, SpawnItem, and ApplyStimulus.
    let db = state.db.as_ref().ok_or("db")?;
    let cmds: Vec<GameCommand> = db
        .commands_after(0)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|l| l.record.command)
        .collect();
    assert!(
        cmds.iter()
            .any(|c| matches!(c, GameCommand::DefineMaterialPrefab { name, .. } if name == "LythiniumBroadsword"))
    );
    assert!(cmds.iter().any(|c| matches!(
        c,
        GameCommand::SpawnItem { item_type, at, .. }
            if item_type == "LythiniumBroadsword" && *at == me.pos
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        GameCommand::ApplyStimulus {
            target: Some(t),
            kind: StimulusKind::Kinetic,
            ..
        } if *t == sword
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        GameCommand::ApplyStimulus {
            target: Some(t),
            kind: StimulusKind::Kinetic,
            ..
        } if *t == plate
    )));
    Ok(())
}

/// A tier weapon worn to nothing leaves the world, so it leaves every screen too: the client
/// would go on showing, and swinging, a sword that is no more. The run replays.
#[tokio::test]
async fn a_weapon_worn_to_nothing_leaves_every_screen_and_replays() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(4_096);
    let mut state = ShardState::new(
        all_in_sight(),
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
    let (facet, at) = state.config.spawn;
    let mut players = Vec::new();
    for (account, name) in [(1, "Ann"), (2, "Bob")] {
        let serial = run(
            &mut state,
            GameCommand::CreateCharacter {
                account,
                slot: 0,
                name: name.to_string(),
                look: None,
            },
        )?
        .ok_or("a character")?;
        run(&mut state, GameCommand::LogIn { mobile: serial })?;
        let session = SessionId(account);
        state.sessions.insert(session, Default::default());
        state.session_to_serial.insert(session, serial);
        state.serial_to_session.insert(serial, session);
        players.push(serial);
    }
    let (ann, bob) = (players[0], players[1]);

    assert!(state.ensure_builtin_type("SteelBroadsword"));
    let sword = run(
        &mut state,
        GameCommand::SpawnItem {
            item_type: "SteelBroadsword".to_string(),
            facet,
            at,
            amount: 1,
            hue: None,
        },
    )?
    .ok_or("a sword")?;
    run(
        &mut state,
        GameCommand::LiftItem {
            mobile: ann,
            item: sword,
            amount: None,
        },
    )?;
    run(
        &mut state,
        GameCommand::EquipItem {
            mobile: ann,
            item: sword,
            wearer: ann,
            layer: Layer::OneHanded,
        },
    )?;
    // Years of fights at once: steel loses a fifth of the intensity, and has 350 to lose.
    run(
        &mut state,
        GameCommand::ApplyStimulus {
            facet,
            at,
            radius: 0,
            target: Some(sword),
            kind: StimulusKind::Kinetic,
            intensity: 1_745,
            tick: 1,
        },
    )?;
    let left = state
        .world
        .material_state(sword)
        .map_err(|e| e.to_string())?
        .ok_or("the sword's state")?
        .integrity;
    assert_eq!(left, 1, "one blow from breaking");
    while rx.try_recv().is_ok() {}

    let animation = weapons::wielded(&state.world, ann).animation;
    state.swing(ann, bob, animation, Some(1)).await;
    assert!(!state.world.contains(sword), "the sword is no more");
    let mut lost = Vec::new();
    let mut told = false;
    while let Ok(command) = rx.try_recv() {
        if let NetCommand::Send { session, packet } = command {
            match packet {
                ServerPacket::RemoveEntity { serial } if serial == sword => lost.push(session),
                ServerPacket::UnicodeMessage { text, .. }
                    if text == "Your steel broadsword breaks apart!" =>
                {
                    assert_eq!(session, SessionId(1), "only its wearer is told");
                    told = true;
                }
                _ => {}
            }
        }
    }
    lost.sort_unstable();
    assert_eq!(lost, [SessionId(1), SessionId(2)], "off both screens");
    assert!(told, "Ann is told");

    state.run_tick(0.05).await;
    let source = state
        .db
        .as_ref()
        .ok_or("a database")?
        .load_replay()
        .map_err(|e| e.to_string())?
        .ok_or("a checkpoint")?;
    let rules = crate::command::CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, world) = crate::replay::replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}
