//! What a player asks for is one thing however it asks (RFC-0052): each service of the town runs
//! by every door there is and comes to the same.

use super::plaza::{PLAZA, shard};
use super::portals::{ANN, run, sent};
use super::*;
use crate::context_menu::ACTS;
use crate::floor1::{MAGIC_STONE, magic_stone_type};
use crate::knockout::KNOCKED_OUT;
use crate::npcs;
use crate::requests::{Request, Want};
use crate::vendors::Purchase;
use crate::words::Word;

/// A way for a player to ask. Whatever else a client may ask with one day belongs here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Door {
    /// It says the word aloud.
    Said,
    /// It asks the one it points at.
    Pointed,
    /// It picks it from the menu of the one it points at.
    Menu,
}

/// How Ann stands as she asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// By the one she asks, with 500 magic stones.
    Rich,
    /// By it, with nothing.
    Poor,
    /// A tile further than it hears.
    Far,
    KnockedOut,
    Ghost,
}

/// A thing to ask at the post of `keeper`, and the words that ask it.
struct Errand {
    keeper: &'static str,
    words: &'static str,
    request: Request,
    /// How near its keeper hears it.
    reach: u16,
}

fn errands() -> Vec<Errand> {
    let errand = |keeper, reach, words, request| Errand {
        keeper,
        words,
        request,
        reach,
    };
    vec![
        errand(
            "Ilda the priest",
            4,
            "recover",
            Request::Recover(Want::Deal),
        ),
        errand(
            "Ilda the priest",
            4,
            "recover?",
            Request::Recover(Want::Price),
        ),
        errand("Ilda the priest", 4, "remove", Request::Remove(None)),
        errand("Tobias the innkeeper", 4, "rest", Request::Rest),
        errand(
            "Livia the exchange broker",
            4,
            "exchange",
            Request::Exchange(Want::Deal),
        ),
        errand(
            "Livia the exchange broker",
            4,
            "exchange?",
            Request::Exchange(Want::Price),
        ),
        errand("Goran the weaponsmith", 3, "buy", Request::Buy),
        errand("Goran the weaponsmith", 3, "sell", Request::Sell),
        errand("Brom the blacksmith", 4, "repair", Request::Repair),
        errand(
            "Hugo the stablemaster",
            4,
            "stable",
            Request::Stable(Want::Deal),
        ),
        errand(
            "Hugo the stablemaster",
            4,
            "claim",
            Request::Claim { named: None },
        ),
        errand(
            "Odo the Crown's collector",
            4,
            "tax",
            Request::Tax(Want::Price),
        ),
        errand("Ruy the banker", 12, "balance", Request::TellBalance),
        errand("Ruy the banker", 12, "bank", Request::OpenBank),
    ]
}

/// What came of asking.
struct Outcome {
    /// All Ann's client was sent, but for her own words.
    answers: Vec<ServerPacket>,
    /// Whether anything in the world is not as it was.
    changed: bool,
    world: uo_ecsr::WorldSnapshot,
}

impl Outcome {
    fn lines(&self) -> Vec<&str> {
        let lines = self.answers.iter().filter_map(|packet| match packet {
            ServerPacket::UnicodeMessage { text, .. } => Some(text.as_str()),
            _ => None,
        });
        lines.collect()
    }
}

/// The plaza with nobody but the keeper of `post` (their posts lie within earshot of each other)
/// and Ann, who fell once, as `standing` has her.
async fn at_the_post(
    errand: &Errand,
    standing: Standing,
) -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Serial), String> {
    let (mut state, rx, ann) = shard()?;
    state.config.npcs.retain(|npc| npc.name == errand.keeper);
    let post = state.config.npcs.first_mut().ok_or("no such post")?;
    post.range = 0;
    if errand.request == Request::Sell {
        post.buys = vec![Purchase {
            item_type: MAGIC_STONE.to_string(),
            price: 5,
        }];
    }
    let (home, facet) = (post.home, post.facet);
    state.run_tick(0.05).await;
    let keeper = state.world.mobiles_in_range(facet, home, 0);
    let mut keeper = keeper.into_iter();
    let keeper = keeper
        .find(|&it| npcs::rule_of(&state.world, &state.config.npcs, it).is_some())
        .ok_or("nobody keeps the post")?;
    for now in [10, 20] {
        let fell = state.world.knock_out(ann, None, now, now);
        fell.map_err(|e| e.to_string())?;
        let up = state.world.revive_downed(ann, ann, now);
        up.map_err(|e| e.to_string())?;
    }
    if standing != Standing::Poor {
        run(&mut state, magic_stone_type())?;
        let container = state.worn_backpack(ann).ok_or("a backpack")?;
        let stones = GameCommand::SpawnItemIn {
            item_type: MAGIC_STONE.to_string(),
            container,
            at: Point3D::new(60, 80, 0),
            amount: 500,
            hue: None,
        };
        run(&mut state, stones)?;
    }
    let off = errand.reach + u16::from(standing == Standing::Far);
    let go = GameCommand::Teleport {
        mobile: ann,
        facet,
        to: Point3D::new(home.x + off, home.y, home.z),
    };
    run(&mut state, go)?;
    match standing {
        Standing::KnockedOut => {
            let fell = state.world.knock_out(ann, None, 30, 1_000);
            fell.map_err(|e| e.to_string())?;
        }
        Standing::Ghost => {
            let corpse = state.world.kill(ann);
            corpse.map_err(|e| e.to_string())?;
        }
        Standing::Rich | Standing::Poor | Standing::Far => {}
    }
    Ok((state, rx, ann, keeper))
}

/// Ann, as `standing` has her, runs `errand` by `door`.
async fn runs(errand: &Errand, standing: Standing, door: Door) -> Result<Outcome, String> {
    let (mut state, mut rx, ann, keeper) = at_the_post(errand, standing).await?;
    let before = state.world.snapshot();
    let _ = sent(&mut rx);
    match door {
        Door::Said => {
            let say = ClientPacket::UnicodeSpeechRequest {
                speech_type: 0,
                hue: 0x34,
                font: 3,
                lang: "ENU".to_string(),
                keywords: Vec::new(),
                text: errand.words.to_string(),
            };
            let version = ClientVersion::default();
            state.handle_packet(ANN, version, say).await;
        }
        Door::Pointed => {
            state.ask(ann, errand.request.clone(), Some(keeper)).await;
        }
        Door::Menu => {
            let mut acts = ACTS.iter().map(|&(act, ..)| act);
            let act = acts.find(|act| act.request().as_ref() == Some(&errand.request));
            let act = act.ok_or("no menu has it")?;
            let pick = ClientPacket::MenuPick {
                serial: keeper,
                index: act.index(),
            };
            let version = ClientVersion::default();
            state.handle_packet(ANN, version, pick).await;
        }
    }
    let packets = sent(&mut rx).into_iter().filter(|(to, _)| *to == ANN);
    let own = |packet: &ServerPacket| matches!(packet, ServerPacket::UnicodeMessage { serial, .. } if *serial == ann);
    let world = state.world.snapshot();
    Ok(Outcome {
        answers: packets.map(|(_, it)| it).filter(|it| !own(it)).collect(),
        changed: world != before,
        world,
    })
}

#[tokio::test]
async fn every_door_comes_to_the_same() -> Result<(), String> {
    use Standing::{Far, Ghost, KnockedOut, Poor, Rich};
    for errand in errands() {
        for standing in [Rich, Poor, Far, KnockedOut, Ghost] {
            let what = format!("{:?} by one who is {standing:?}", errand.request);
            let said = runs(&errand, standing, Door::Said).await?;
            for door in [Door::Pointed, Door::Menu] {
                let other = runs(&errand, standing, door).await?;
                assert_eq!(said.answers, other.answers, "{what}, {door:?}");
                assert_eq!(said.world, other.world, "{what}, {door:?}");
            }
            match standing {
                Rich | Poor => assert!(!said.answers.is_empty(), "{what}: no answer"),
                KnockedOut => assert_eq!(said.lines(), [KNOCKED_OUT], "{what}"),
                Far | Ghost => assert!(said.answers.is_empty(), "{what}: {:?}", said.lines()),
            }
            // A first shop or bank box makes what it shows, and a first debtor the Crown.
            let deals = matches!(
                errand.request,
                Request::Recover(Want::Deal) | Request::Exchange(Want::Deal)
            );
            let asks = matches!(
                errand.request,
                Request::Recover(_) | Request::Exchange(_) | Request::Remove(_) | Request::Rest
            );
            if !matches!(standing, Rich | Poor) || asks {
                assert_eq!(said.changed, deals && standing == Rich, "{what}");
            }
        }
    }
    Ok(())
}

/// Whoever is pointed at is asked, and not the nearest; and it answers only for its own post.
#[tokio::test]
async fn the_one_pointed_at_answers_for_its_own_post() -> Result<(), String> {
    let (mut state, mut rx, ann) = shard()?;
    let ruy = state
        .config
        .npcs
        .iter()
        .find(|it| it.name == "Ruy the banker");
    let mut ada = ruy.ok_or("the banker")?.clone();
    ada.name = "Ada the banker".to_string();
    ada.home = Point3D::new(PLAZA.x + 1, PLAZA.y, PLAZA.z);
    state.config.npcs.push(ada);
    state.run_tick(0.05).await;
    let named = |state: &ShardState, name: &str| {
        let near = state.world.mobiles_in_range(Facet::Felucca, PLAZA, 12);
        let mut near = near.into_iter();
        near.find(|&it| state.world.entity_name(it).as_deref() == Some(name))
            .ok_or_else(|| name.to_string())
    };
    let (ruy, ada) = (
        named(&state, "Ruy the banker")?,
        named(&state, "Ada the banker")?,
    );
    let priest = named(&state, "Ilda the priest")?;
    for (of, answers) in [
        (None, Some(ada)),
        (Some(ada), Some(ada)),
        (Some(ruy), Some(ruy)),
        (Some(priest), None),
        (Some(ann), None),
    ] {
        let _ = sent(&mut rx);
        state.ask(ann, Request::TellBalance, of).await;
        let speakers = sent(&mut rx)
            .into_iter()
            .filter_map(|(_, packet)| match packet {
                ServerPacket::UnicodeMessage { serial, .. } => Some(serial),
                _ => None,
            });
        assert_eq!(
            speakers.collect::<Vec<_>>(),
            Vec::from_iter(answers),
            "{of:?}"
        );
    }
    Ok(())
}

/// A word the shard listens for and that asks for nothing would be deaf.
#[test]
fn every_word_asks_for_something() {
    for &word in Word::ALL {
        for form in word.forms() {
            // It only goes with the tax.
            let deaf = word == Word::Pay;
            assert_eq!(Request::said(form).is_empty(), deaf, "{form:?}");
        }
    }
}

#[test]
fn a_line_says_what_it_asks_for() {
    use Request::{Claim, Exchange, OpenBank, Recover, Remove, Stable, Tax, TellBalance};
    let rex = || Some("rex".to_string());
    for (line, asked) in [
        ("My bank balance, please", vec![OpenBank, TellBalance]),
        ("exchange", vec![Exchange(Want::Deal)]),
        ("vou trocar de arma", vec![Exchange(Want::Price)]),
        ("quanto dá para trocar", vec![Exchange(Want::Price)]),
        ("recuperar", vec![Recover(Want::Deal)]),
        ("recover, and remove 0", vec![Recover(Want::Price)]),
        ("vou recuperar o fôlego", vec![Recover(Want::Price)]),
        ("remover 1", vec![Remove(Some(1))]),
        ("remove 1?", vec![Remove(None)]),
        ("claim Rex", vec![Claim { named: rex() }]),
        ("claim my pets", vec![Claim { named: None }]),
        ("claim Rex?", vec![Stable(Want::Price)]),
        ("tax", vec![Tax(Want::Price)]),
        ("pagar imposto", vec![Tax(Want::Deal)]),
        ("Do I pay the tax", vec![Tax(Want::Price)]),
        ("pay", vec![]),
        ("Good day to you", vec![]),
    ] {
        assert_eq!(Request::said(line), asked, "{line}");
    }
}
