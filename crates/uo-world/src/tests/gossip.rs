//! What the townsfolk tell each other and the players (RFC-0038 §7).

use uo_db::WorldDb;
use uo_ecsr::{
    CONVICTION, CollectiveRole, CombatCmd, GameCommand, RuleKey, Said, Stance, TaleKind,
};
use uo_net::{NetCommand, SessionId};
use uo_protocol::ServerPacket;
use uo_types::{Facet, Notoriety, Point3D, Serial};

use super::key_of;
use super::law::{PLAZA, law_shard, spawn_player};
use crate::command::CommandRules;
use crate::gossip::GOSSIP_TICKS;
use crate::law::GuardedArea;
use crate::npcs::{NpcRole, NpcSpawn, default_outfit};
use crate::replay::replay;
use crate::state::ShardState;
use tokio::sync::mpsc;

pub(super) type Shard = (ShardState, mpsc::Receiver<NetCommand>);

/// Where nobody on the plaza hears or sees.
const AWAY: Point3D = Point3D::new(PLAZA.x + 60, PLAZA.y, PLAZA.z);

/// A shard whose townsfolk keep the posts `(name, role, home)`.
pub(super) fn town_of(
    db: Option<WorldDb>,
    posts: &[(&str, Option<NpcRole>, Point3D)],
) -> Result<Shard, String> {
    let (mut state, rx) = law_shard(db, false)?;
    state.config.npcs = posts
        .iter()
        .map(|&(name, role, home)| NpcSpawn {
            name: name.to_string(),
            key: key_of(name),
            role,
            body: 0x0190,
            hue: 0x83EA,
            facet: Facet::Felucca,
            home,
            range: 0,
            outfit: default_outfit(0x0190),
            sells: Vec::new(),
            buys: Vec::new(),
        })
        .collect();
    Ok((state, rx))
}

/// Plays the tick of the next round of gossip.
pub(super) async fn gossip_once(state: &mut ShardState) {
    // What was done is logged at its own tick.
    state.run_tick(0.05).await;
    state.tick = state.tick.next_multiple_of(GOSSIP_TICKS);
    state.run_tick(0.05).await;
}

pub(super) fn named(state: &ShardState, name: &str) -> Result<Serial, String> {
    let creatures = state.world.creatures().into_iter();
    let mut found = creatures.map(|(serial, _)| serial);
    found
        .find(|&serial| state.world.entity_name(serial).as_deref() == Some(name))
        .ok_or_else(|| format!("no {name}"))
}

/// What `session` heard `speaker` say since the last look.
pub(super) fn heard(
    rx: &mut mpsc::Receiver<NetCommand>,
    session: SessionId,
) -> Vec<(Serial, String)> {
    let mut lines = Vec::new();
    while let Ok(command) = rx.try_recv() {
        if let NetCommand::Send {
            session: to,
            packet: ServerPacket::UnicodeMessage { serial, text, .. },
        } = command
            && to == session
            && serial != Serial::MINUS_ONE
        {
            lines.push((serial, text));
        }
    }
    lines
}

fn put(state: &mut ShardState, who: Serial, at: Point3D) -> Result<(), String> {
    let moved = state.world.set_mobile_position(who, Facet::Felucca, at);
    moved.map(|_| ()).map_err(|e| e.to_string())
}

pub(super) fn murder(about: Serial, against: Serial) -> Said {
    Said {
        kind: TaleKind::Murder,
        about,
        against,
    }
}

#[tokio::test]
async fn a_baker_who_saw_a_murder_tells_it_and_nobodys_colour_changes() -> Result<(), String> {
    let db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let far = Point3D::new(PLAZA.x + crate::law::WITNESS_RANGE + 1, PLAZA.y, PLAZA.z);
    let (mut state, mut rx) = town_of(
        Some(db),
        &[("Bea the baker", None, PLAZA), ("Cid the cook", None, far)],
    )?;
    state.run_tick(0.05).await;
    let ann = spawn_player(&mut state, 1, "Ann", SessionId(1))?;
    let bob = spawn_player(&mut state, 2, "Bob", SessionId(2))?;
    let eve = spawn_player(&mut state, 3, "Eve", SessionId(3))?;
    put(&mut state, eve, AWAY)?;
    let (baker, cook) = (
        named(&state, "Bea the baker")?,
        named(&state, "Cid the cook")?,
    );
    state.run_tick(0.05).await;
    state.harm(ann, bob).await;
    state.swing(ann, bob, 0, Some(200)).await;
    assert_eq!(state.world.murders(ann), 1);

    let tale = state.world.tale_that(murder(ann, bob)).ok_or("no tale")?;
    assert!(
        state.world.conviction(baker, tale) >= CONVICTION,
        "she saw it"
    );
    assert_eq!(state.world.holding(cook, tale), None, "too far to see");
    assert_eq!(
        state.world.holding(ann, tale),
        None,
        "players speak for themselves"
    );

    // Eve comes to the plaza after it, and hears of it from the baker; the cook walks into
    // earshot (past WITNESS_RANGE at the time of the murder, within DEFAULT_SPEECH_RANGE now).
    put(
        &mut state,
        cook,
        Point3D::new(PLAZA.x + 15, PLAZA.y, PLAZA.z),
    )?;
    put(&mut state, eve, PLAZA)?;
    heard(&mut rx, SessionId(3));
    gossip_once(&mut state).await;
    let told = (baker, "I saw Ann murder Bob!".to_string());
    assert_eq!(heard(&mut rx, SessionId(3)), std::slice::from_ref(&told));
    assert!(state.world.conviction(eve, tale) > 0);
    assert!(
        state.world.conviction(eve, tale) < CONVICTION,
        "one stranger"
    );
    assert_eq!(state.world.known_murders(eve, ann), 0);
    assert_eq!(
        state
            .law
            .notoriety(&state.world, Some(eve), ann, state.tick),
        Notoriety::Innocent
    );

    // Everyone in earshot knows it now, and the baker says it no more.
    gossip_once(&mut state).await;
    assert!(heard(&mut rx, SessionId(3)).is_empty());

    // The cook only heard it, from a neighbour: a rumour.
    put(&mut state, eve, AWAY)?;
    let dan = spawn_player(&mut state, 4, "Dan", SessionId(4))?;
    let past_the_cook = Point3D::new(far.x + 10, far.y, far.z);
    put(&mut state, dan, past_the_cook)?;
    heard(&mut rx, SessionId(4));
    gossip_once(&mut state).await;
    let rumour = (cook, "They say Ann murdered Bob.".to_string());
    assert_eq!(heard(&mut rx, SessionId(4)), [rumour]);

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
    assert_eq!(world.holding(dan, tale), state.world.holding(dan, tale));
    Ok(())
}

#[tokio::test]
async fn a_priest_who_is_convinced_convinces_the_town() -> Result<(), String> {
    let at = |dx| Point3D::new(PLAZA.x + dx, PLAZA.y, PLAZA.z);
    let (mut state, _rx) = town_of(
        None,
        &[
            ("Ilda the priest", Some(NpcRole::Priest), at(0)),
            ("Bea the baker", None, at(1)),
            ("Cid the cook", None, at(2)),
            ("Dora the dyer", None, at(3)),
        ],
    )?;
    state.run_tick(0.05).await;
    let ann = spawn_player(&mut state, 1, "Ann", SessionId(1))?;
    let bob = spawn_player(&mut state, 2, "Bob", SessionId(2))?;
    let priest = named(&state, "Ilda the priest")?;
    let others = ["Bea the baker", "Cid the cook", "Dora the dyer"];
    let others = others.map(|name| named(&state, name));
    let [baker, cook, dyer] = others;
    let (baker, cook, dyer) = (baker?, cook?, dyer?);

    // The baker lies: nobody was murdered.
    let lie = |teller| GameCommand::Tell {
        teller,
        hearers: Vec::new(),
        said: murder(ann, bob),
        stance: Stance::Swears,
        tick: 1,
    };
    let tale = state.apply_command(lie(baker));
    let tale = tale.map_err(|e| format!("{e:?}"))?.ok_or("no tale")?;
    gossip_once(&mut state).await;
    let towns = state.world.collectives_of(priest);
    let &[(town, role)] = towns.as_slice() else {
        return Err(format!("{towns:?}"));
    };
    assert_eq!(role, CollectiveRole::Officer);
    assert_eq!(state.world.collective_members(town).map(|m| m.len()), Ok(4));
    assert_eq!(
        state.world.conviction(priest, tale),
        2,
        "a neighbour's word"
    );
    assert!(!state.world.is_true_in(town, tale));
    for _ in 0..3 {
        gossip_once(&mut state).await;
    }
    assert!(
        !state.world.is_true_in(town, tale),
        "told over and over, it is one woman's word still"
    );

    // The cook backs her, the priest takes it for true and says so: now the whole town does.
    let backs = state.apply_command(lie(cook));
    backs.map_err(|e| format!("{e:?}"))?;
    for _ in 0..4 {
        gossip_once(&mut state).await;
    }
    assert!(state.world.is_true_in(town, tale));
    let held = state.world.holding(dyer, tale).ok_or("heard nothing")?;
    assert!(held.vouched_by(priest), "{held:?}");
    assert_eq!(state.world.murders(ann), 0, "and nothing happened");
    Ok(())
}

#[tokio::test]
async fn news_are_told_to_who_asks_however_old() -> Result<(), String> {
    let (mut state, mut rx) = town_of(None, &[("Bea the baker", None, PLAZA)])?;
    state.run_tick(0.05).await;
    let ann = spawn_player(&mut state, 1, "Ann", SessionId(1))?;
    let bob = spawn_player(&mut state, 2, "Bob", SessionId(2))?;
    let eve = spawn_player(&mut state, 3, "Eve", SessionId(3))?;
    let baker = named(&state, "Bea the baker")?;
    let session = SessionId(3);
    heard(&mut rx, session);
    // Said aloud, like anything else a player says.
    let ask = "Any news?".to_string();
    state
        .handle_unicode_speech(session, 0, 0, 3, "ENU".to_string(), ask.clone())
        .await;
    let nothing = "I have heard nothing of note.".to_string();
    assert_eq!(heard(&mut rx, session), [(eve, ask), (baker, nothing)]);

    let saw = state.apply_command(GameCommand::Tell {
        teller: baker,
        hearers: Vec::new(),
        said: murder(ann, bob),
        stance: Stance::Swears,
        tick: state.tick,
    });
    saw.map_err(|e| format!("{e:?}"))?;
    // Days later she no longer brings it up.
    state.tick += 2_000_000;
    gossip_once(&mut state).await;
    assert!(heard(&mut rx, session).is_empty());
    let told = (baker, "I saw Ann murder Bob!".to_string());
    for words in ["novidades?", "Any news?"] {
        state.hear(eve, words).await;
        assert_eq!(heard(&mut rx, session), std::slice::from_ref(&told));
    }
    state.hear(eve, "renewed").await;
    put(&mut state, eve, Point3D::new(PLAZA.x + 5, PLAZA.y, PLAZA.z))?;
    state.hear(eve, "news").await;
    assert!(heard(&mut rx, session).is_empty(), "nobody asked, or near");
    Ok(())
}

#[tokio::test]
async fn an_attack_is_told_until_it_ends_in_murder() -> Result<(), String> {
    let (mut state, mut rx) = town_of(None, &[("Bea the baker", None, PLAZA)])?;
    state.run_tick(0.05).await;
    let ann = spawn_player(&mut state, 1, "Ann", SessionId(1))?;
    let bob = spawn_player(&mut state, 2, "Bob", SessionId(2))?;
    let baker = named(&state, "Bea the baker")?;
    state.harm(ann, bob).await;
    state.harm(ann, bob).await;
    heard(&mut rx, SessionId(2));
    gossip_once(&mut state).await;
    let attack = (baker, "I saw Ann attack Bob!".to_string());
    assert_eq!(heard(&mut rx, SessionId(2)), [attack]);
    state.swing(ann, bob, 0, Some(200)).await;
    let eve = spawn_player(&mut state, 3, "Eve", SessionId(3))?;
    put(&mut state, eve, PLAZA)?;
    heard(&mut rx, SessionId(3));
    for _ in 0..2 {
        gossip_once(&mut state).await;
    }
    let end = (baker, "I saw Ann murder Bob!".to_string());
    assert_eq!(heard(&mut rx, SessionId(3)), [end], "and not the attack");

    // Bob is back on his feet, and a new attack is told: the old murder does not hide it.
    let risen = state.apply_command(GameCommand::Combat(CombatCmd::Resurrect { mobile: bob }));
    risen.map_err(|e| format!("{e:?}"))?;
    state.tick += 200_000;
    state.run_law().await;
    state.harm(ann, bob).await;
    gossip_once(&mut state).await;
    let again = (baker, "I saw Ann attack Bob!".to_string());
    assert_eq!(heard(&mut rx, SessionId(3)), [again]);
    Ok(())
}

#[tokio::test]
async fn a_murder_too_old_to_tell_still_hides_the_attack_before_it() -> Result<(), String> {
    let (mut state, mut rx) = town_of(None, &[("Bea the baker", None, PLAZA)])?;
    state.run_tick(0.05).await;
    let mut people = Vec::new();
    for (n, name) in (1..).zip(["Ann", "Bob", "Rogue", "Knave", "Cid"]) {
        people.push(spawn_player(&mut state, n, name, SessionId(n))?);
    }
    let &[ann, bob, rogue, knave, cid] = people.as_slice() else {
        return Err("five people".to_string());
    };
    let baker = named(&state, "Bea the baker")?;
    let attack = Said {
        kind: TaleKind::Assault,
        ..murder(ann, bob)
    };
    // The baker saw the attack, and heard of the murder through three mouths: that one is told
    // for less long.
    for (teller, hearer, said, stance) in [
        (baker, None, attack, Stance::Swears),
        (rogue, Some(knave), murder(ann, bob), Stance::Swears),
        (knave, Some(cid), murder(ann, bob), Stance::Repeats),
        (cid, Some(baker), murder(ann, bob), Stance::Repeats),
    ] {
        let told = state.apply_command(GameCommand::Tell {
            teller,
            hearers: hearer.into_iter().collect(),
            said,
            stance,
            tick: state.tick,
        });
        told.map_err(|e| format!("{e:?}"))?;
    }
    state.run_tick(0.05).await;
    state.tick += 20_000;
    let eve = spawn_player(&mut state, 6, "Eve", SessionId(6))?;
    put(&mut state, eve, PLAZA)?;
    heard(&mut rx, SessionId(6));
    gossip_once(&mut state).await;
    assert_eq!(heard(&mut rx, SessionId(6)), []);
    Ok(())
}

#[tokio::test]
async fn two_towns_are_told_apart_by_their_guarded_areas() -> Result<(), String> {
    let there = Point3D::new(PLAZA.x + 200, PLAZA.y, PLAZA.z);
    let nowhere = Point3D::new(PLAZA.x + 400, PLAZA.y, PLAZA.z);
    let (mut state, _rx) = town_of(
        None,
        &[
            ("Bea the baker", None, there),
            ("Cid the cook", None, nowhere),
        ],
    )?;
    state.config.guarded = vec![GuardedArea {
        name: "Northgate".to_string(),
        key: RuleKey::of("northgate"),
        facet: Facet::Felucca,
        x1: there.x - 5,
        y1: there.y - 5,
        x2: there.x + 5,
        y2: there.y + 5,
    }];
    state.run_tick(0.05).await;
    let ann = spawn_player(&mut state, 1, "Ann", SessionId(1))?;
    let bob = spawn_player(&mut state, 2, "Bob", SessionId(2))?;
    let (baker, cook) = (
        named(&state, "Bea the baker")?,
        named(&state, "Cid the cook")?,
    );
    gossip_once(&mut state).await;
    assert!(
        state.world.collectives_of(baker).is_empty(),
        "nothing told yet"
    );
    state
        .apply_command(GameCommand::Tell {
            teller: baker,
            hearers: Vec::new(),
            said: murder(ann, bob),
            stance: Stance::Swears,
            tick: state.tick,
        })
        .map_err(|e| format!("{e:?}"))?;
    for _ in 0..2 {
        gossip_once(&mut state).await;
    }
    for (who, town) in [(baker, "Northgate"), (cook, "Rafdonia")] {
        let of = state.world.collectives_of(who);
        let names: Vec<_> = of
            .iter()
            .map(|&(serial, _)| state.world.entity_name(serial))
            .collect();
        assert_eq!(names, [Some(town.to_string())], "once, and there");
    }
    Ok(())
}

/// How long the plaza takes over somebody who says ill of everyone, for hours, once nobody
/// believes it and once everybody does.
/// `cargo test -p uo-world --release -- --ignored a_plaza_full_of_slander --nocapture` prints it.
#[tokio::test]
#[ignore = "a measurement"]
async fn a_plaza_full_of_slander_goes_on() -> Result<(), String> {
    for (accusers, deniers) in [(1, 2), (3, 0)] {
        let names: Vec<String> = (0..12).map(|n| format!("Neighbour {n}")).collect();
        let posts: Vec<_> = (0u16..)
            .zip(&names)
            .map(|(dx, name)| {
                let at = Point3D::new(PLAZA.x + dx, PLAZA.y, PLAZA.z);
                (name.as_str(), (dx == 0).then_some(NpcRole::Priest), at)
            })
            .collect();
        let (mut state, mut rx) = town_of(None, &posts)?;
        state.run_tick(0.05).await;
        let mut people = Vec::new();
        for n in 1..=100 {
            let name = format!("Player{n}");
            people.push(spawn_player(&mut state, n, &name, SessionId(n))?);
        }
        let hearers: Vec<Serial> = names
            .iter()
            .map(|name| named(&state, name))
            .collect::<Result<_, _>>()?;
        // Every one of 45 people murdered every other: 1,980 tales, told to the townsfolk.
        let pairs = (0..45).flat_map(|a| (0..45).map(move |b| (a, b)));
        for (about, against) in pairs.filter(|(a, b)| a != b) {
            for (nth, &teller) in people[50..50 + accusers + deniers].iter().enumerate() {
                let stance = if nth < accusers {
                    Stance::Vouches
                } else {
                    Stance::Denies
                };
                let tells = state.apply_command(GameCommand::Tell {
                    teller,
                    hearers: hearers.clone(),
                    said: murder(people[about], people[against]),
                    stance,
                    tick: state.tick,
                });
                tells.map_err(|e| format!("{e:?}"))?;
            }
        }
        let mut took = Vec::new();
        for _ in 0..24 {
            state.tick = state.tick.next_multiple_of(GOSSIP_TICKS) + GOSSIP_TICKS;
            let start = std::time::Instant::now();
            state.run_gossip().await;
            took.push(start.elapsed());
            while rx.try_recv().is_ok() {}
        }
        let start = std::time::Instant::now();
        state.hear(people[60], "news").await;
        let news = start.elapsed();
        let start = std::time::Instant::now();
        let shop = state.shuns(hearers[1], people[60]);
        println!(
            "{accusers} against {deniers}: a round {:?}, at most {:?}; news {news:?}; a shop {:?} ({shop})",
            took.last(),
            took.iter().max(),
            start.elapsed()
        );
    }
    Ok(())
}

/// How long the townsfolk take to find out who has something left to learn, on a busy plaza: one
/// of them saw every murder, or all of them did.
/// `cargo test -p uo-world --release -- --ignored a_busy_plaza --nocapture` prints it.
#[tokio::test]
#[ignore = "a measurement"]
async fn a_busy_plaza_takes_its_time_to_gossip() -> Result<(), String> {
    for witnesses in [1, 12] {
        let names: Vec<String> = (0..12).map(|n| format!("Neighbour {n}")).collect();
        let posts: Vec<_> = (0u16..)
            .zip(&names)
            .map(|(dx, name)| {
                let at = Point3D::new(PLAZA.x + dx, PLAZA.y, PLAZA.z);
                (name.as_str(), (dx == 0).then_some(NpcRole::Priest), at)
            })
            .collect();
        let (mut state, mut rx) = town_of(None, &posts)?;
        state.run_tick(0.05).await;
        let mut people = Vec::new();
        for n in 1..=100 {
            let name = format!("Player{n}");
            people.push(spawn_player(&mut state, n, &name, SessionId(n))?);
        }
        for name in &names[..witnesses] {
            let teller = named(&state, name)?;
            for &against in &people[1..51] {
                let swears = state.apply_command(GameCommand::Tell {
                    teller,
                    hearers: Vec::new(),
                    said: murder(people[0], against),
                    stance: Stance::Swears,
                    tick: state.tick,
                });
                swears.map_err(|e| format!("{e:?}"))?;
            }
        }
        // Until everyone who could speak first had its turn and nothing was told.
        let (mut took, mut quiet) = (Vec::new(), 0);
        while quiet < names.len() && took.len() < 700 {
            state.tick = state.tick.next_multiple_of(GOSSIP_TICKS) + GOSSIP_TICKS;
            let before = state.metrics.commands_applied;
            let start = std::time::Instant::now();
            state.run_gossip().await;
            took.push(start.elapsed());
            let told = state.metrics.commands_applied != before;
            quiet = if told { 0 } else { quiet + 1 };
            while rx.try_recv().is_ok() {}
        }
        let (rounds, longest) = (took.len(), took.iter().max());
        println!(
            "{witnesses} saw it: {rounds} rounds, {quiet} quiet, longest {longest:?}, last {:?}",
            took.last()
        );
    }
    Ok(())
}
