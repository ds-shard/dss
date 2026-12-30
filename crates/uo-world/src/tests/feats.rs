//! Experience, the bestiary and epitaphs (RFC-0033 §3.1, §6.3).

use super::portals::{ANN, BOB, both_below, enters, expel, plaza, progress, run, sent};
use super::*;
use crate::command::CommandRules;
use crate::floor1::FLOOR1_HOME;
use crate::replay::replay;

/// What `session` was told since last asked.
fn told(rx: &mut mpsc::Receiver<NetCommand>, session: SessionId) -> Vec<String> {
    let mine = sent(rx).into_iter().filter(|(to, _)| *to == session);
    let lines = mine.filter_map(|(_, packet)| match packet {
        ServerPacket::UnicodeMessage { text, name, .. } if name == "System" => Some(text),
        _ => None,
    });
    lines.collect()
}

/// `session`'s player types `text`. Returns what it is told; nobody else is sent anything.
async fn types(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    session: SessionId,
    text: &str,
) -> Vec<String> {
    sent(rx);
    let (lang, text) = ("ENU".to_string(), text.to_string());
    state
        .handle_unicode_speech(session, 0, 0, 3, lang, text)
        .await;
    let answer = sent(rx).into_iter().map(|(to, packet)| match packet {
        ServerPacket::UnicodeMessage { text, .. } if to == session => text,
        other => format!("{to:?} was sent {other:?}"),
    });
    answer.collect()
}

/// A creature called `name` by the monument that dies of `killer`'s poison.
async fn slays(state: &mut ShardState, killer: Serial, name: &str) -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: name.to_string(),
        key: Some(key_of(name)),
        body: 0x0011,
        hue: 0,
        facet: floor,
        at: FLOOR1_HOME,
        home: FLOOR1_HOME,
        range: 0,
        temper: Temper::Calm,
        stats: None,
    });
    let prey = run(state, spawn)?.ok_or("prey")?;
    assert!(state.poison_mobile(killer, prey, 4).await);
    state.poison_pulse(prey, 10_000, Some(killer), false).await;
    assert!(!state.world.contains(prey), "{name} is dead");
    Ok(())
}

/// Fells `mobile` until it is dead for good, by the hand of a creature called `name`.
pub(super) fn fells(state: &mut ShardState, mobile: Serial, name: &str) -> Result<(), String> {
    let (facet, at) = state.world.entity_placement(mobile).ok_or("a place")?;
    let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: name.to_string(),
        key: Some(key_of(name)),
        body: 0x0099,
        hue: 0,
        facet,
        at,
        home: at,
        range: 0,
        temper: Temper::Calm,
        stats: None,
    });
    let attacker = run(state, spawn)?.ok_or("a killer")?;
    while state.world.permadead(mobile).is_none() {
        let blow = GameCommand::Combat(CombatCmd::Strike {
            attacker,
            defender: mobile,
            damage: 10_000,
        });
        run(state, blow)?;
        if state.world.downed(mobile).is_some() {
            let rescuer = attacker;
            run(
                state,
                GameCommand::Combat(CombatCmd::ReviveDowned { mobile, rescuer }),
            )?;
        }
    }
    Ok(())
}

/// The issue's own story: an explorer rises a level by its first kills and its first return,
/// dies for good, and whoever its account plays next knows what it knew and has nothing of it.
#[tokio::test]
async fn an_explorer_learns_dies_and_leaves_what_it_knew_to_the_next() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    assert_eq!(
        types(&mut state, &mut rx, ANN, "[bestiary").await,
        ["Your bestiary is empty: kill a creature of the Labyrinth."]
    );
    both_below(&mut state, ann, bob)?;
    sent(&mut rx);
    slays(&mut state, ann, "a goblin").await?;
    let learned = "Você aprende como a goblin luta e morre. (+1 de experiência)";
    assert!(told(&mut rx, ANN).contains(&learned.to_string()));
    slays(&mut state, ann, "a goblin").await?;
    assert_eq!(told(&mut rx, ANN), [""; 0], "the second teaches nothing");
    slays(&mut state, ann, "the Deathfiend").await?;
    slays(&mut state, ann, "a sheep").await?;
    let explorer = |state: &ShardState, who| state.world.explorer_progress(who).ok();
    let after = explorer(&state, ann).map(|p| (p.level, p.xp));
    assert_eq!(
        after,
        Some((1, 3)),
        "a sheep is no species of the Labyrinth"
    );

    // What she did is logged at the tick she did it, before the clock is turned forward.
    state.run_tick(0.05).await;
    sent(&mut rx);
    expel(&mut state).await?;
    let back = told(&mut rx, ANN);
    let feat = "Você voltou do Labirinto. (+2 de experiência)";
    let level = "Você chegou ao nível 2: pode ter 2 essências e até 20 de poder da alma.";
    assert!(
        back.ends_with(&[feat.to_string(), level.to_string()]),
        "{back:?}"
    );
    assert_eq!(
        types(&mut state, &mut rx, ANN, " [Progress ").await,
        [
            "Level 2, 5 experience; level 3 at 15.",
            "Essences: 0 of 2. Soul power: 20 of 20.",
            "Falls you would survive: 3 of 3. Cycles entered: 1, the last 1 without a fall."
        ]
    );
    let goblin = "a goblin: grade 9, 40 hits, strikes for 3 to 7. Its essence is green, and its \
                  body holds 1 to 3 magic stones.";
    let fiend = "the Deathfiend: grade 8, 400 hits, strikes for 15 to 25. Its essence is red, \
                 and its body holds 40 to 60 magic stones.";
    assert_eq!(
        types(&mut state, &mut rx, ANN, "[bestiary").await,
        [
            format!("{fiend} You have killed one."),
            format!("{goblin} You have killed 2.")
        ]
    );

    // She falls for the last time, and her player frees the slot and plays another.
    fells(&mut state, ann, "a ghoul")?;
    state.handle_disconnect(ANN).await;
    run(&mut state, GameCommand::DeleteCharacter { mobile: ann })?;
    let create = GameCommand::CreateCharacter {
        account: ANN.0,
        slot: 0,
        name: "Eve".to_string(),
        look: None,
    };
    let eve = run(&mut state, create)?.ok_or("Eve")?;
    run(&mut state, GameCommand::LogIn { mobile: eve })?;
    state.enlist_explorer(eve);
    state.sessions.entry(ANN).or_default().account = Some(ANN.0);
    state.session_to_serial.insert(ANN, eve);
    state.serial_to_session.insert(eve, ANN);
    let known = "You have killed none: your account knows it.";
    assert_eq!(
        types(&mut state, &mut rx, ANN, "[bestiary").await,
        [format!("{fiend} {known}"), format!("{goblin} {known}")]
    );
    assert_eq!(
        types(&mut state, &mut rx, ANN, "[epitaphs").await,
        [
            "Ann, level 2, 1 cycle of the Labyrinth. Fell for the last time outside the \
             Labyrinth, to a ghoul."
        ]
    );
    assert_eq!(explorer(&state, eve), Some(uo_ecsr::ExplorerProgress::NEW));
    let bobs = types(&mut state, &mut rx, BOB, "[epitaphs").await;
    assert_eq!(bobs, ["No explorer of your account has died for good."]);
    slays(&mut state, eve, "a goblin").await?;
    assert_eq!(
        explorer(&state, eve).map(|p| p.xp),
        Some(1),
        "hers to learn"
    );
    state.run_tick(0.05).await;

    let db = state.db.as_ref().ok_or("a database")?;
    let source = db.load_replay().map_err(|e| e.to_string())?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, world) = replay(&source.ok_or("a checkpoint")?, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());

    // And after a restart.
    let mut db = state.db.take().ok_or("a database")?;
    let recovery = db.load_recovery().map_err(|e| e.to_string())?;
    let (world, _) =
        build_world(Some(&mut db), recovery.as_ref(), None).map_err(|e| e.to_string())?;
    assert_eq!(world.epitaphs_of(ANN.0), state.world.epitaphs_of(ANN.0));
    assert_eq!(
        world.species_known_to(eve),
        state.world.species_known_to(eve)
    );
    Ok(())
}

/// Everyone the floor sends home came back, in play or not: whoever fell for good did not, and a
/// fall ends the run of cycles without one.
#[tokio::test]
async fn a_return_counts_for_whoever_comes_back() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    progress(&mut state, ann, |p| p.cycles_entered = 5)?;
    progress(&mut state, bob, |p| p.cycles_entered = 5)?;
    both_below(&mut state, ann, bob)?;
    let blow = GameCommand::Combat(CombatCmd::Strike {
        attacker: ann,
        defender: bob,
        damage: 10_000,
    });
    run(&mut state, blow)?;
    assert!(state.world.downed(bob).is_some());
    state.handle_disconnect(ANN).await;
    sent(&mut rx);
    expel(&mut state).await?;
    let xp = |state: &ShardState, who| state.world.explorer_progress(who).map(|p| p.xp).ok();
    assert_eq!(xp(&state, ann), Some(2), "six in a row, though logged out");
    assert_eq!(xp(&state, bob), Some(0), "he fell in this one");

    let (mut state, _rx, ann, bob) = plaza().await?;
    both_below(&mut state, ann, bob)?;
    fells(&mut state, ann, "a ghoul")?;
    expel(&mut state).await?;
    assert_eq!(xp(&state, ann), Some(0), "dead for good");
    assert_eq!(xp(&state, bob), Some(2), "his first return");
    Ok(())
}

/// The Castellan is a species like those of the floor, and a tenth kill is a feat.
#[tokio::test]
async fn the_castellan_and_a_tenth_kill_are_worth_experience() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    both_below(&mut state, ann, bob)?;
    for _ in 0..9 {
        slays(&mut state, ann, "a gnome").await?;
    }
    sent(&mut rx);
    slays(&mut state, ann, "a gnome").await?;
    let tenth = "Você já matou a gnome 10 vezes. (+1 de experiência)";
    assert!(told(&mut rx, ANN).contains(&tenth.to_string()));
    let xp = |state: &ShardState| state.world.explorer_progress(ann).map(|p| p.xp).ok();
    assert_eq!(xp(&state), Some(2));

    // Whoever is called so and rose elsewhere is not the Castellan.
    slays(&mut state, ann, crate::rift::GUARDIAN).await?;
    assert_eq!(xp(&state), Some(2));
    let raised = uo_ecsr::Creature {
        home: crate::rift::CITADEL,
        range: 0,
        temper: Temper::Aggressive,
        damage: None,
    };
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: crate::rift::GUARDIAN.to_string(),
        key: Some(RuleKey::of(crate::rift::GUARDIAN)),
        body: 0x0018,
        hue: 0,
        facet: floor,
        at: FLOOR1_HOME,
        home: raised.home,
        range: 0,
        temper: raised.temper,
        stats: None,
    });
    let castellan = run(&mut state, spawn)?.ok_or("the Castellan")?;
    assert!(state.poison_mobile(ann, castellan, 4).await);
    state
        .poison_pulse(castellan, 10_000, Some(ann), false)
        .await;
    assert_eq!(xp(&state), Some(5), "grade 7 is worth 3");
    let page = types(&mut state, &mut rx, ANN, "[bestiary").await;
    let castellan = "the Bloody Castellan: grade 7, 600 hits, strikes for 18 to 30. Its essence \
                     is red. You have killed one.";
    assert!(page.contains(&castellan.to_string()), "{page:?}");
    Ok(())
}

/// A kill counts, whole, for everyone who hurt the creature and is in the party of whoever struck
/// last, and for nobody else (RFC-0033 §3.3). A pet may strike last for its master's party.
#[tokio::test]
async fn a_kill_counts_for_the_party_that_fought() -> Result<(), String> {
    const CID: SessionId = SessionId(3);
    const DAN: SessionId = SessionId(4);
    let (mut state, mut rx, ann, bob) = plaza().await?;
    let cid = enters(&mut state, CID, "Cid")?;
    let dan = enters(&mut state, DAN, "Dan")?;
    for (session, companion) in [(BOB, bob), (DAN, dan)] {
        rescue::joins(&mut state, ann, session, companion).await;
    }
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let raise = |state: &mut ShardState, name: &str| {
        let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: name.to_string(),
            key: Some(key_of(name)),
            body: 0x0011,
            hue: 0,
            facet: floor,
            at: FLOOR1_HOME,
            home: FLOOR1_HOME,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        });
        run(state, spawn)?.ok_or_else(|| name.to_string())
    };
    let kills = |state: &ShardState, essence: &str| {
        [ann, bob, cid, dan].map(|who| state.world.species_kills(who, essence).ok())
    };
    let xp = |state: &ShardState| {
        [ann, bob, cid, dan].map(|who| state.world.explorer_progress(who).map(|p| p.xp).ok())
    };

    for mobile in [ann, bob, cid, dan] {
        let to = FLOOR1_HOME;
        let facet = floor;
        run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
    }

    // Ann and Cid wound it, Bob slays it, and Dan stands by.
    let goblin = raise(&mut state, "a goblin")?;
    sent(&mut rx);
    for (who, damage) in [(ann, 3), (cid, 3), (bob, 10_000)] {
        state.swing(who, goblin, 0, Some(damage)).await;
    }
    assert!(!state.world.contains(goblin));
    let essence = "Essence_Goblin_Green";
    assert_eq!(kills(&state, essence), [Some(1), Some(1), Some(0), Some(0)]);
    assert_eq!(xp(&state), [Some(1), Some(1), Some(0), Some(0)]);
    let learned = "Você aprende como a goblin luta e morre. (+1 de experiência)";
    let heard = sent(&mut rx).into_iter().filter(|(_, packet)| {
        matches!(packet, ServerPacket::UnicodeMessage { text, .. } if text == learned)
    });
    let heard: Vec<SessionId> = heard.map(|(to, _)| to).collect();
    assert_eq!(heard, [ANN, BOB]);

    // Dan's wolf strikes last: it is as if he had, but he did not lay a hand on it.
    let wolf = raise(&mut state, "a wolf")?;
    let tame = GameCommand::Creature(CreatureCmd::Tame {
        tamer: dan,
        creature: wolf,
    });
    run(&mut state, tame)?;
    let ghoul = raise(&mut state, "a ghoul")?;
    for (who, damage) in [(ann, 3), (cid, 3), (wolf, 10_000)] {
        state.swing(who, ghoul, 0, Some(damage)).await;
    }
    assert_eq!(xp(&state), [Some(2), Some(1), Some(0), Some(0)]);

    // Cid is on its own: those who only wounded it learn nothing.
    let gnome = raise(&mut state, "a gnome")?;
    for (who, damage) in [(ann, 3), (cid, 10_000)] {
        state.swing(who, gnome, 0, Some(damage)).await;
    }
    assert_eq!(xp(&state), [Some(2), Some(1), Some(1), Some(0)]);
    Ok(())
}

/// The chronicler, who only reads the log, writes the last fall down.
#[tokio::test]
async fn the_chronicler_records_an_epitaph() -> Result<(), String> {
    let (dir, path) = temp_db("epitaph")?;
    let mut db = WorldDb::open(&path).map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(256);
    let persistence = Persistence {
        db: Some(db),
        world,
        tick,
    };
    let here = SocketAddr::from(([127, 0, 0, 1], 2593));
    let config = ShardConfig {
        explorers: true,
        ..ShardConfig::default()
    };
    let (facet, at) = config.spawn;
    let mut state = ShardState::new(config, here, Ipv4Addr::LOCALHOST, tx, persistence);
    let create = GameCommand::CreateCharacter {
        account: 1,
        slot: 0,
        name: "Ann".to_string(),
        look: None,
    };
    let ann = run(&mut state, create)?.ok_or("Ann")?;
    run(&mut state, GameCommand::LogIn { mobile: ann })?;
    state.enlist_explorer(ann);
    fells(&mut state, ann, "a ghoul")?;
    state.run_tick(0.05).await;

    let sidecar = crate::ChroniclerSidecar::open(&path, ann, facet, at);
    let written = sidecar.and_then(|mut sidecar| sidecar.poll());
    let written = written.map_err(|e| e.to_string())?;
    let epitaph = written.iter().find_map(|command| match command {
        GameCommand::RecordChronicle { title, body, .. } if title == "Epitaph of Ann" => Some(body),
        _ => None,
    });
    let body = epitaph.ok_or_else(|| format!("no epitaph in {written:?}"))?;
    let said = "Ann, an explorer of level 1 who went into the Labyrinth 0 times, fell for good to \
                a ghoul";
    assert!(body.contains(said), "{body}");
    drop(state);
    std::fs::remove_dir_all(dir).map_err(|e| e.to_string())
}

/// Portuguese asks for the same pages as English, with or without its accents.
#[tokio::test]
async fn the_pages_are_asked_for_in_portuguese() -> Result<(), String> {
    for (portuguese, english) in [
        ("[progresso", "[progress"),
        ("[Bestiário", "[bestiary"),
        ("[epitáfios", "[epitaphs"),
        ("[labirinto", "[labyrinth"),
        ("[boatos", "[tales"),
    ] {
        let (mut state, mut rx, _, _) = plaza().await?;
        let said = types(&mut state, &mut rx, ANN, portuguese).await;
        assert!(!said.is_empty(), "{portuguese}");
        let same = types(&mut state, &mut rx, ANN, english).await;
        assert_eq!(said, same, "{portuguese}");
    }
    Ok(())
}
