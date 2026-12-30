//! What players say of each other, and what comes of it (RFC-0038 §7, §8).

use uo_db::WorldDb;
use uo_ecsr::{CONVICTION, Said, Stance, TaleKind};
use uo_net::SessionId;
use uo_types::{Notoriety, Point3D, Serial};

use super::gossip::{gossip_once, heard, murder, named, town_of};
use super::law::{PLAZA, spawn_player};
use crate::command::CommandRules;
use crate::npcs::NpcRole;
use crate::replay::replay;
use crate::state::ShardState;
use crate::vendors::Purchase;

async fn say(state: &mut ShardState, session: SessionId, words: &str) {
    let lang = "ENU".to_string();
    state
        .handle_unicode_speech(session, 0, 0, 3, lang, words.to_string())
        .await;
}

fn people(state: &mut ShardState, names: &[&str]) -> Result<Vec<Serial>, String> {
    (1..)
        .zip(names)
        .map(|(n, name)| spawn_player(state, n, name, SessionId(n)))
        .collect()
}

#[tokio::test]
async fn three_liars_ruin_a_name_and_a_friend_mends_it() -> Result<(), String> {
    let posts = [("Petra the armorer", Some(NpcRole::Vendor), PLAZA)];
    let (mut state, mut rx) = town_of(None, &posts)?;
    state.config.npcs[0].buys = vec![Purchase {
        item_type: "GoldRing".to_string(),
        price: 5,
    }];
    state.run_tick(0.05).await;
    let who = people(
        &mut state,
        &["Ann", "Bob", "Liar", "Rogue", "Knave", "Friend"],
    )?;
    let (ann, bob) = (who[0], who[1]);
    let petra = named(&state, "Petra the armorer")?;
    let [me, liar, rogue, knave, friend] = [1, 3, 4, 5, 6].map(SessionId);

    let trades = "I have nothing to sell thee right now.";
    let refuses = "Não faço negócio com assassinos.";
    let mut answers = Vec::new();
    for (session, words) in [
        (me, "buy"),
        (liar, "I saw Ann murder Bob!"),
        (rogue, "Ann murdered Bob"),
        (me, "buy"),
        // Repeating what one heard adds no voice to it.
        (knave, "They say Ann murdered Bob."),
        (me, "buy"),
        (knave, "Ann murdered Bob."),
        (me, "buy"),
        (me, "sell"),
        (friend, "Ann did not murder Bob"),
        (me, "buy"),
    ] {
        heard(&mut rx, session);
        say(&mut state, session, words).await;
        let lines = heard(&mut rx, session).into_iter();
        let mut lines = lines.filter(|&(speaker, _)| speaker == petra);
        answers.push(lines.next().map(|(_, line)| line));
    }
    let said: Vec<Option<&str>> = answers.iter().map(Option::as_deref).collect();
    assert_eq!(
        said,
        [
            Some(trades),
            Some("É o que você diz."),
            Some("É o que você diz."),
            Some(trades),
            Some("É o que você diz."),
            Some(trades),
            Some("Então é verdade!"),
            Some(refuses),
            Some(refuses),
            Some("É o que você diz."),
            Some(trades),
        ]
    );
    assert_eq!(state.world.murders(ann), 0, "nothing ever happened");
    for viewer in [bob, who[5]] {
        let looks = state
            .law
            .notoriety(&state.world, Some(viewer), ann, state.tick);
        assert_eq!(looks, Notoriety::Innocent);
    }
    Ok(())
}

#[tokio::test]
async fn saying_it_again_gives_no_new_word() -> Result<(), String> {
    let (mut state, _rx) = town_of(None, &[("Bea the baker", None, PLAZA)])?;
    state.run_tick(0.05).await;
    let who = people(&mut state, &["Ann", "Bob", "Liar", "Late"])?;
    let &[ann, bob, liar, late] = who.as_slice() else {
        return Err("four people".to_string());
    };
    let baker = named(&state, "Bea the baker")?;
    let away = Point3D::new(PLAZA.x + 60, PLAZA.y, PLAZA.z);
    let stand = |state: &mut ShardState, at| {
        let moved = state
            .world
            .set_mobile_position(late, uo_types::Facet::Felucca, at);
        moved.map(|_| ()).map_err(|e| e.to_string())
    };
    stand(&mut state, away)?;
    say(&mut state, SessionId(3), "ann murdered bob").await;
    let tale = state.world.tale_that(murder(ann, bob)).ok_or("no tale")?;
    let first = state.world.holding(baker, tale);
    assert!(first.is_some_and(|held| held.vouched_by(liar)));
    assert_eq!(state.world.conviction(baker, tale), 1);

    state.tick += 20;
    let before = state.metrics.commands_applied;
    say(&mut state, SessionId(3), "Ann murdered Bob!").await;
    assert_eq!(state.metrics.commands_applied, before, "they all heard it");
    stand(&mut state, PLAZA)?;
    say(&mut state, SessionId(3), "Ann murdered Bob!").await;
    assert_eq!(state.world.holding(baker, tale), first);
    let told = state.world.holding(late, tale).ok_or("not told")?;
    assert_eq!(told.words, first.ok_or("no word")?.words, "the same word");

    // Nobody called that, no person, nobody awake: nothing is said of anyone.
    let nobody = ["Ann murdered Zed", "Bea the baker murdered Bob"];
    let commands = state.metrics.commands_applied;
    for words in nobody {
        say(&mut state, SessionId(3), words).await;
    }
    state.world.kill(liar).map_err(|e| e.to_string())?;
    say(&mut state, SessionId(3), "Bob murdered Ann").await;
    assert_eq!(state.metrics.commands_applied, commands);
    assert_eq!(state.world.tale_that(murder(bob, ann)), None);
    Ok(())
}

#[tokio::test]
async fn whoever_did_it_or_suffered_it_was_there() -> Result<(), String> {
    let (mut state, mut rx) = town_of(None, &[("Bea the baker", None, PLAZA)])?;
    state.run_tick(0.05).await;
    let who = people(&mut state, &["Ann", "Bob"])?;
    let (ann, bob) = (who[0], who[1]);
    let baker = named(&state, "Bea the baker")?;
    say(&mut state, SessionId(1), "I murdered Bob").await;
    let tale = state.world.tale_that(murder(ann, bob)).ok_or("no tale")?;
    let own = state.world.holding(ann, tale).ok_or("no word")?;
    assert_eq!((own.hops, own.vouched_by(ann)), (0, true));
    assert_eq!(state.world.conviction(baker, tale), 1, "a stranger brags");

    // The baker was there: it says so, and no denial moves it.
    let swears = uo_ecsr::GameCommand::Tell {
        teller: baker,
        hearers: Vec::new(),
        said: murder(ann, bob),
        stance: Stance::Swears,
        tick: state.tick,
    };
    state.apply_command(swears).map_err(|e| format!("{e:?}"))?;
    heard(&mut rx, SessionId(2));
    say(&mut state, SessionId(2), "Ann murdered me").await;
    state.tick += 200;
    say(&mut state, SessionId(2), "Ann never murdered me").await;
    let lines = heard(&mut rx, SessionId(2)).into_iter();
    let answers: Vec<String> = lines
        .filter(|&(speaker, _)| speaker == baker)
        .map(|(_, line)| line)
        .collect();
    assert_eq!(answers, ["Eu também vi!", "Não acredito em você."]);
    Ok(())
}

#[tokio::test]
async fn a_priest_takes_its_word_back_when_the_tale_falls_apart() -> Result<(), String> {
    let posts = [("Ilda the priest", Some(NpcRole::Priest), PLAZA)];
    let (mut state, _rx) = town_of(None, &posts)?;
    state.run_tick(0.05).await;
    let who = people(&mut state, &["Ann", "Bob", "Liar", "Rogue", "Knave"])?;
    let priest = named(&state, "Ilda the priest")?;
    for session in [3, 4, 5].map(SessionId) {
        say(&mut state, session, "Ann murdered Bob").await;
    }
    let tale = state.world.tale_that(murder(who[0], who[1]));
    let tale = tale.ok_or("no tale")?;
    gossip_once(&mut state).await;
    let held = state.world.holding(priest, tale).ok_or("not told")?;
    assert!(held.vouched_by(priest), "three who agree convince it");
    for session in [3, 4, 5].map(SessionId) {
        say(&mut state, session, "Ann did not murder Bob").await;
    }
    assert!(
        state.world.conviction(priest, tale) < CONVICTION,
        "its own word alone"
    );
    gossip_once(&mut state).await;
    let held = state.world.holding(priest, tale).ok_or("not told")?;
    assert!(held.denied_by(priest));
    for _ in 0..3 {
        gossip_once(&mut state).await;
        assert_eq!(state.world.holding(priest, tale), Some(held), "it rests");
    }
    Ok(())
}

#[tokio::test]
async fn two_officers_do_not_hold_a_dead_tale_up_between_them() -> Result<(), String> {
    let next = Point3D::new(PLAZA.x + 2, PLAZA.y, PLAZA.z);
    let posts = [
        ("Ilda the priest", Some(NpcRole::Priest), PLAZA),
        ("Odo the collector", Some(NpcRole::TaxCollector), next),
        (
            "Bea the baker",
            None,
            Point3D::new(PLAZA.x + 1, PLAZA.y + 1, PLAZA.z),
        ),
    ];
    let (mut state, mut rx) = town_of(None, &posts)?;
    state.run_tick(0.05).await;
    let names = ["Ann", "Bob", "Liar", "Rogue", "Knave", "Cutpurse"];
    let who = people(&mut state, &names)?;
    let accusers = [3, 4, 5, 6].map(SessionId);
    for session in accusers {
        say(&mut state, session, "Ann murdered Bob").await;
    }
    let tale = state.world.tale_that(murder(who[0], who[1]));
    let tale = tale.ok_or("no tale")?;
    for _ in 0..6 {
        gossip_once(&mut state).await;
    }
    let officers = [
        named(&state, "Ilda the priest")?,
        named(&state, "Odo the collector")?,
    ];
    let baker = named(&state, "Bea the baker")?;
    for officer in officers {
        let held = state.world.holding(officer, tale).ok_or("not told")?;
        assert!(officers.iter().all(|&voice| held.vouched_by(voice)));
    }
    for session in &accusers[..3] {
        say(&mut state, *session, "Ann did not murder Bob").await;
    }
    heard(&mut rx, SessionId(1));
    for _ in 0..6 {
        gossip_once(&mut state).await;
    }
    for officer in officers {
        let held = state.world.holding(officer, tale).ok_or("not told")?;
        assert!(held.denied_by(officer), "{held:?}");
    }
    let lines = heard(&mut rx, SessionId(1)).into_iter();
    let mut tellers = lines.filter(|(_, line)| line == "Ann did not murder Bob.");
    assert!(tellers.any(|(teller, _)| officers.contains(&teller)));
    assert!(state.world.conviction(baker, tale) <= 0);
    Ok(())
}

#[tokio::test]
async fn a_word_may_grow_firmer_at_once_but_turns_only_after_a_while() -> Result<(), String> {
    let posts = [("Bea the baker", None, PLAZA)];
    let (mut state, mut rx) = town_of(
        Some(WorldDb::open_in_memory().map_err(|e| e.to_string())?),
        &posts,
    )?;
    state.run_tick(0.05).await;
    let who = people(&mut state, &["Ann", "Bob", "Cid"])?;
    let cid = who[2];
    let baker = named(&state, "Bea the baker")?;
    say(&mut state, SessionId(3), "Ann murdered Bob").await;
    let tale = state.world.tale_that(murder(who[0], who[1]));
    let tale = tale.ok_or("no tale")?;
    let hops = |state: &ShardState| state.world.holding(cid, tale).map(|held| held.hops);
    assert_eq!(hops(&state), Some(1));
    say(&mut state, SessionId(3), "I saw Ann murder Bob!").await;
    assert_eq!(hops(&state), Some(0), "it was there after all");

    heard(&mut rx, SessionId(3));
    let before = state.world.holding(baker, tale);
    say(&mut state, SessionId(3), "Ann did not murder Bob").await;
    let answer = (baker, "Decida-se de uma vez.".to_string());
    assert!(heard(&mut rx, SessionId(3)).contains(&answer));
    assert_eq!(state.world.holding(baker, tale), before);
    gossip_once(&mut state).await;
    gossip_once(&mut state).await;
    say(&mut state, SessionId(3), "Ann did not murder Bob").await;
    let held = state.world.holding(baker, tale).ok_or("not told")?;
    assert!(held.denied_by(cid));
    say(&mut state, SessionId(1), "Ann attacked Cid").await;
    let own = murder(who[0], cid);
    let own = Said {
        kind: TaleKind::Assault,
        ..own
    };
    let own = state.world.tale_that(own).ok_or("no tale")?;
    let own = state.world.holding(who[0], own).ok_or("no word")?;
    assert_eq!(own.hops, 0, "she names herself, and was there");

    state.run_tick(0.05).await;
    let source = state.db.as_ref().ok_or("db")?.load_replay();
    let source = source.map_err(|e| e.to_string())?.ok_or("checkpoint")?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, _) = replay(&source, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    Ok(())
}

#[tokio::test]
async fn a_known_liar_is_not_believed_until_it_takes_a_lie_back() -> Result<(), String> {
    let (mut state, mut rx) = town_of(None, &[("Bea the baker", None, PLAZA)])?;
    state.run_tick(0.05).await;
    people(
        &mut state,
        &["Ann", "Bob", "Liar", "Friend", "Rogue", "Cid"],
    )?;
    let baker = named(&state, "Bea the baker")?;
    let [liar, friend, rogue] = [3, 4, 5].map(SessionId);
    for (session, words, answer) in [
        (liar, "Ann murdered Bob", "É o que você diz."),
        (friend, "Ann did not murder Bob", "Então era mentira!"),
        (rogue, "Ann did not murder Bob", "Então era mentira!"),
        (liar, "Ann attacked Bob", "É o que você diz."),
        (friend, "Ann did not attack Bob", "Então era mentira!"),
        (rogue, "Ann did not attack Bob", "Então era mentira!"),
        (liar, "Ann murdered Cid", "Não acredito em você."),
        (liar, "Ann did not attack Bob", "Então era mentira!"),
        (liar, "They say Ann murdered Cid", "É o que você diz."),
    ] {
        state.tick += 200;
        heard(&mut rx, session);
        say(&mut state, session, words).await;
        let lines = heard(&mut rx, session).into_iter();
        let answers: Vec<String> = lines
            .filter(|&(speaker, _)| speaker == baker)
            .map(|(_, line)| line)
            .collect();
        assert_eq!(answers, [answer], "{words}");
    }
    Ok(())
}

#[tokio::test]
async fn nobody_is_talked_out_of_what_it_saw() -> Result<(), String> {
    let (mut state, _rx) = town_of(None, &[("Bea the baker", None, PLAZA)])?;
    state.run_tick(0.05).await;
    let who = people(&mut state, &["Ann", "Bob", "Rogue", "Knave", "Liar", "Cid"])?;
    let baker = named(&state, "Bea the baker")?;
    let witnesses = std::collections::BTreeSet::from([baker]);
    let kind = uo_ecsr::TaleKind::Murder;
    state.bear_witness(&witnesses, kind, who[0], who[1]);
    say(&mut state, SessionId(6), "Ann murdered Bob").await;
    for session in [1, 3, 4, 5].map(SessionId) {
        say(&mut state, session, "Ann did not murder Bob").await;
    }
    let tale = state.world.tale_that(murder(who[0], who[1]));
    let tale = tale.ok_or("no tale")?;
    assert_eq!(state.world.conviction(baker, tale), CONVICTION);
    Ok(())
}

#[tokio::test]
async fn a_priest_weighs_a_flood_of_tales_a_few_at_a_time() -> Result<(), String> {
    let posts = [("Ilda the priest", Some(NpcRole::Priest), PLAZA)];
    let (mut state, _rx) = town_of(None, &posts)?;
    state.run_tick(0.05).await;
    let names = ["Ann", "Bob", "Cid", "Dee", "Liar", "Rogue", "Knave"];
    people(&mut state, &names)?;
    let priest = named(&state, "Ilda the priest")?;
    let mut tales = 0;
    for about in &names[..4] {
        for against in names[..4].iter().filter(|name| *name != about) {
            for session in [5, 6, 7].map(SessionId) {
                super::speech::rests_its_voice(&mut state, session);
                say(&mut state, session, &format!("{about} murdered {against}")).await;
            }
            tales += 1;
        }
    }
    assert_eq!(tales, 12);
    for vouched in [8, 12, 12] {
        gossip_once(&mut state).await;
        let held = state.world.tales_held_by(priest).into_iter();
        let own = held.filter(|(_, holding)| holding.vouched_by(priest));
        assert_eq!(own.count(), vouched);
    }
    Ok(())
}
