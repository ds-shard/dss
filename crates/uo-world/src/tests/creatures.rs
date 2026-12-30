//! Creatures: spawning, wandering, fleeing, attacking and their loot.

use super::*;

/// RFC-0019: a rule whose home tile has no place to stand spawns nothing, and the others
/// are unaffected.
#[test]
fn a_creature_home_with_no_place_to_stand_spawns_nothing() -> Result<(), String> {
    let terrain = tiny_terrain()?;
    let rule = |x, y| CreatureSpawn {
        name: "a rabbit".to_string(),
        key: RuleKey::of("rabbit"),
        body: 0x00CD,
        hue: 0,
        temper: Temper::Calm,
        facet: Facet::Felucca,
        home: Point3D::new(x, y, 0),
        range: 2,
        count: 2,
        loot: Vec::new(),
        stats: None,
        poison: None,
    };
    let world = EcsrWorld::new();
    let (commands, more) =
        crate::creatures::spawn_commands(&world, Some(&terrain), &[rule(11, 10), rule(20, 20)], 0);
    assert!(!more);
    assert_eq!(commands.len(), 2, "only the standable home spawns");
    for command in commands {
        let GameCommand::Creature(CreatureCmd::SpawnCreature { home, .. }) = command else {
            return Err(format!("unexpected {command:?}"));
        };
        assert_eq!((home.x, home.y), (20, 20));
    }
    Ok(())
}

/// RFC-0019: creatures from the spawn rules are shown on entry and walk around their home
/// on terrain, never onto an impassable tile.
#[tokio::test]
async fn creatures_appear_in_view_and_wander_around_the_blocked_tile() -> Result<(), String> {
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.terrain = Some(tiny_terrain()?);
    cfg.spawn = (Facet::Felucca, Point3D::new(10, 10, 25));
    cfg.tick_interval = Duration::from_millis(5);
    // It follows all three as they wander about it, behind its back too.
    cfg.field_of_view = false;
    cfg.starter_horse = false;
    cfg.creatures = vec![CreatureSpawn {
        name: "a rabbit".to_string(),
        key: RuleKey::of("rabbit"),
        body: 0x00CD,
        hue: 0,
        temper: Temper::Calm,
        facet: Facet::Felucca,
        home: Point3D::new(12, 11, 0),
        range: 3,
        count: 3,
        loot: Vec::new(),
        stats: None,
        poison: None,
    }];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut reader, entered) = login_entry(
        shard.local_addr,
        "Watcher",
        "pw",
        ClientVersion::DEFAULT_CLASSIC_UO,
    )
    .await?;
    let rabbits: BTreeSet<Serial> = entered.others.iter().map(|(serial, _)| *serial).collect();
    assert_eq!(rabbits.len(), 3, "the rabbits are in view on entry");

    let mut steps = 0;
    let mut moved = BTreeSet::new();
    while steps < 40 {
        match reader.read_packet().await? {
            ServerPacket::MobileMoving {
                serial, body, pos, ..
            } => {
                assert!(rabbits.contains(&serial), "only rabbits move: {serial}");
                assert_eq!(body, 0x00CD);
                assert_ne!(
                    (pos.x, pos.y),
                    (11, 10),
                    "{serial} stood on the blocked tile"
                );
                // Goals are within range 3; a shortest path between two of them may cut
                // a tile or two past it.
                assert!(
                    pos.chebyshev_distance(Point3D::new(12, 11, 0)) <= 5,
                    "{serial} wandered off to {pos:?}"
                );
                assert_eq!(pos.z, 0, "flat grass at Z 0");
                moved.insert(serial);
                steps += 1;
            }
            other => return Err(format!("unexpected packet: {other:?}")),
        }
    }
    assert!(moved.len() > 1, "more than one rabbit walked: {moved:?}");
    shard.shutdown_and_wait().await;
    Ok(())
}

/// RFC-0020: timid rabbits next to where a player enters run away from them, at a run,
/// and the player sees them go.
#[tokio::test]
async fn timid_creatures_run_from_a_player_who_enters_near_them() -> Result<(), String> {
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.terrain = Some(tiny_terrain()?);
    cfg.spawn = (Facet::Felucca, Point3D::new(10, 10, 25));
    cfg.tick_interval = Duration::from_millis(5);
    cfg.starter_horse = false;
    cfg.creatures = vec![CreatureSpawn {
        name: "a rabbit".to_string(),
        key: RuleKey::of("rabbit"),
        body: 0x00CD,
        hue: 0,
        temper: Temper::Timid,
        facet: Facet::Felucca,
        home: Point3D::new(12, 12, 0),
        range: 1,
        count: 3,
        loot: Vec::new(),
        stats: None,
        poison: None,
    }];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut reader, entered) = login_entry(
        shard.local_addr,
        "Watcher",
        "pw",
        ClientVersion::DEFAULT_CLASSIC_UO,
    )
    .await?;
    let me = Point3D::new(10, 10, 0);
    let rabbits: BTreeSet<Serial> = entered.others.iter().map(|(serial, _)| *serial).collect();
    assert_eq!(rabbits.len(), 3, "the rabbits are in view on entry");

    // Every rabbit runs until it is out of reach; the walk home comes only after a rest.
    let mut away = BTreeSet::new();
    let fled = tokio::time::timeout(Duration::from_secs(10), async {
        while away.len() < 3 {
            match reader.read_packet().await? {
                ServerPacket::MobileMoving {
                    serial,
                    pos,
                    running,
                    ..
                } => {
                    assert!(rabbits.contains(&serial), "only rabbits move: {serial}");
                    if !away.contains(&serial) {
                        assert!(running, "{serial} ran");
                    }
                    if pos.chebyshev_distance(me) > crate::creatures::FLEE_RANGE {
                        away.insert(serial);
                    }
                }
                ServerPacket::RemoveEntity { serial } => {
                    assert!(rabbits.contains(&serial), "{serial} left view");
                    away.insert(serial);
                }
                other => return Err(format!("unexpected packet: {other:?}")),
            }
        }
        Ok::<(), String>(())
    })
    .await;
    fled.map_err(|_| "the rabbits never got away".to_string())??;
    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn an_aggressive_creature_attacks_a_player_who_enters_near_it() -> Result<(), String> {
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.tick_interval = Duration::from_millis(5);
    cfg.starter_horse = false;
    let (facet, spawn) = cfg.spawn;
    cfg.creatures = vec![CreatureSpawn {
        name: "a skeleton".to_string(),
        key: RuleKey::of("skeleton"),
        body: 50,
        hue: 0,
        temper: Temper::Aggressive,
        facet,
        home: Point3D::new(spawn.x + 4, spawn.y, spawn.z),
        range: 1,
        count: 1,
        loot: Vec::new(),
        stats: None,
        poison: None,
    }];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut reader, entered) = login_entry(
        shard.local_addr,
        "Prey",
        "pw",
        ClientVersion::DEFAULT_CLASSIC_UO,
    )
    .await?;
    let [(skeleton, _)] = entered.others[..] else {
        return Err(format!("one skeleton in view: {:?}", entered.others));
    };

    // It closes in and swings until a blow lands on the player.
    let struck = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let ServerPacket::Damage { serial, .. } = reader.read_packet().await?
                && serial == entered.serial
            {
                return Ok::<(), String>(());
            }
        }
    })
    .await;
    struck.map_err(|_| format!("{skeleton} never struck the player"))??;
    shard.shutdown_and_wait().await;
    Ok(())
}

/// RFC-0029 §6: a creature whose rule names a poison poisons the player it strikes, and the
/// player's bar turns green (value 2: regular poison is level 1).
#[tokio::test]
async fn a_venomous_creature_poisons_the_player_it_strikes() -> Result<(), String> {
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.tick_interval = Duration::from_millis(5);
    let (facet, spawn) = cfg.spawn;
    cfg.creatures = vec![CreatureSpawn {
        name: "a giant spider".to_string(),
        key: RuleKey::of("giant_spider"),
        body: 28,
        hue: 0,
        temper: Temper::Aggressive,
        facet,
        home: Point3D::new(spawn.x + 2, spawn.y, spawn.z),
        range: 1,
        count: 1,
        loot: Vec::new(),
        stats: None,
        poison: Some(1),
    }];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut reader, entered) = login_entry(
        shard.local_addr,
        "Prey",
        "pw",
        ClientVersion::DEFAULT_CLASSIC_UO,
    )
    .await?;
    let poisoned = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let ServerPacket::Healthbar {
                serial,
                color,
                value,
            } = reader.read_packet().await?
                && serial == entered.serial
                && color == HEALTHBAR_POISON
                && value == 2
            {
                return Ok::<(), String>(());
            }
        }
    })
    .await;
    poisoned.map_err(|_| "the spider never poisoned the player".to_string())??;
    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn a_slain_creature_leaves_its_loot_in_a_corpse_that_opens() -> Result<(), String> {
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.tick_interval = Duration::from_millis(5);
    cfg.starter_horse = false;
    let (facet, spawn) = cfg.spawn;
    cfg.creatures = vec![CreatureSpawn {
        name: "a rabbit".to_string(),
        key: RuleKey::of("rabbit"),
        body: 205,
        hue: 0,
        temper: Temper::Calm,
        facet,
        home: Point3D::new(spawn.x + 1, spawn.y, spawn.z),
        range: 0,
        count: 1,
        loot: vec![Loot {
            item_type: GOLD.to_string(),
            chance: 100,
            min: 7,
            max: 7,
        }],
        stats: None,
        poison: None,
    }];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, hunter) = login_entry(shard.local_addr, "Hunter", "pw", ver).await?;
    let [(rabbit, _)] = hunter.others[..] else {
        return Err(format!("one rabbit in view: {:?}", hunter.others));
    };
    send(
        &mut reader,
        &ClientPacket::WarModeRequest { war_mode: true },
    )
    .await?;
    send(&mut reader, &ClientPacket::AttackRequest { serial: rabbit }).await?;

    // Blows land until the rabbit falls and leaves a corpse.
    let fell = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let ServerPacket::DeathAnimation { killed, corpse } = reader.read_packet().await?
                && killed == rabbit
            {
                return Ok::<Serial, String>(corpse);
            }
        }
    })
    .await;
    let corpse = fell.map_err(|_| format!("{rabbit} never fell"))??;

    // Opened, the corpse shows the gold it was filled with.
    send(
        &mut reader,
        &ClientPacket::DoubleClick {
            serial: corpse,
            paperdoll: false,
        },
    )
    .await?;
    let contents = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let ServerPacket::ContainerContents { items, .. } = reader.read_packet().await? {
                return Ok::<Vec<ContainedItem>, String>(items);
            }
        }
    })
    .await;
    let contents = contents.map_err(|_| "the corpse never opened".to_string())??;
    let [coins] = contents[..] else {
        return Err(format!("one stack of gold in the corpse: {contents:?}"));
    };
    assert_eq!(
        (coins.graphic, coins.amount, coins.container),
        (0x0EED, 7, corpse)
    );
    shard.shutdown_and_wait().await;
    Ok(())
}

/// RFC-0023 §11: a creature is born with what its rule says it is made of, and a rule that
/// cannot be is refused before anything appears.
#[test]
fn a_creature_is_born_with_its_rule_stats() -> Result<(), String> {
    let (tx, _rx) = mpsc::channel(1);
    let mut state = ShardState::new(
        ShardConfig::default(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: None,
            world: EcsrWorld::new(),
            tick: 0,
        },
    );
    let at = Point3D::new(100, 100, 0);
    let cat = CreatureStats {
        hits: 6,
        stats: Stats {
            str_val: 9,
            dex_val: 35,
            int_val: 5,
        },
        damage: DamageRange { min: 1, max: 1 },
        skills: vec![(27, 40), (43, 50)],
    };
    let spawn = |stats| {
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a cat".to_string(),
            key: Some(RuleKey::of("cat")),
            body: 0x00C9,
            hue: 0,
            facet: Facet::Felucca,
            at,
            home: at,
            range: 4,
            temper: Temper::Calm,
            stats,
        })
    };
    let serial = state
        .apply_command(spawn(Some(cat.clone())))
        .map_err(|e| format!("{e:?}"))?
        .ok_or("the cat's serial")?;
    let vitals = state.world.vitals_of(serial).map_err(|e| e.to_string())?;
    assert_eq!(
        (vitals.hits, vitals.hits_max, vitals.stam, vitals.stam_max),
        (6, 6, 35, 35)
    );
    assert_eq!((vitals.mana, vitals.mana_max), (5, 5));
    assert_eq!(
        state.world.stats_of(serial).map_err(|e| e.to_string())?,
        Some(cat.stats)
    );
    let skills = state.world.skills_of(serial).map_err(|e| e.to_string())?;
    assert_eq!(skills.get(43).base, 50);
    assert_eq!(skills.get(27).base, 40);
    assert_eq!(
        state
            .world
            .creature(serial)
            .and_then(|creature| creature.damage),
        Some(cat.damage)
    );

    let before = state.world.creatures().len();
    for bad in [
        CreatureStats {
            hits: 0,
            ..cat.clone()
        },
        CreatureStats {
            damage: DamageRange { min: 3, max: 2 },
            ..cat.clone()
        },
        CreatureStats {
            skills: vec![(uo_types::skill_ids::CATALOG_LEN, 1)],
            ..cat.clone()
        },
    ] {
        assert_eq!(
            state.apply_command(spawn(Some(bad))),
            Err(CommandRejection::Failed)
        );
    }
    assert_eq!(state.world.creatures().len(), before, "nothing appeared");
    Ok(())
}

/// An aggressive creature goes for nobody it does not see (RFC-0020 §5): not for a player who
/// walks behind a ridge, and not for the nearest one when that one is behind it.
#[tokio::test]
async fn an_aggressive_creature_goes_only_for_whom_it_sees() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = portals::plaza().await?;
    state.config.terrain = Some(ridge_terrain()?);
    state.config.labyrinth = None;
    let facet = Facet::Felucca;
    let stand = |state: &mut ShardState, mobile, x| {
        let to = Point3D::new(x, 10, 0);
        portals::run(state, GameCommand::Teleport { mobile, facet, to }).map(|_| ())
    };
    // The ridge runs along x = 12: the wolf is 5 tiles from Ann, across it, and 7 from Bob.
    let den = Point3D::new(15, 10, 0);
    let wolf = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: "a wolf".to_string(),
        key: Some(RuleKey::of("wolf")),
        body: 0x00E1,
        hue: 0,
        facet,
        at: den,
        home: den,
        range: 0,
        temper: Temper::Aggressive,
        stats: None,
    });
    let wolf = portals::run(&mut state, wolf)?.ok_or("a wolf")?;
    stand(&mut state, ann, 10)?;
    stand(&mut state, bob, 40)?;
    for mover in [ann, wolf] {
        state.startle_near(mover);
        assert_eq!(state.combat.provocations(&state.world), [], "{mover}");
    }
    stand(&mut state, bob, 22)?;
    for mover in [bob, wolf] {
        state.startle_near(mover);
        let provoked = state.combat.provocations(&state.world);
        assert_eq!(provoked, [(wolf, bob)], "{mover}");
    }
    Ok(())
}
