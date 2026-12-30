//! The townsfolk who think before they speak (RFC-0018 §4 and §5): what a model is asked, what
//! becomes of its answer, and what happens without one.

use tokio::sync::mpsc;
use uo_db::WorldDb;
use uo_ecsr::{CommandRejection, GameCommand, MindAction, MindTier};
use uo_mind::{Answer, Choice, Declined, Link, Question, Usage};
use uo_net::{NetCommand, SessionId};
use uo_types::{Facet, Point3D, Serial};

use super::gossip::{heard, murder, named, town_of};
use super::key_of;
use super::law::{PLAZA, spawn_player};
use super::portals::{progress, run};
use crate::command::CommandRules;
use crate::npcs::NpcRole;
use crate::replay::replay;
use crate::state::ShardState;

const ANN: SessionId = SessionId(1);
const BOB: SessionId = SessionId(2);
const AWAY: Point3D = Point3D::new(PLAZA.x + 60, PLAZA.y, PLAZA.z);
const GREETS: &str = "Saudações, viajante.";

/// The broker's ends of the link, held by the test.
struct Broker {
    questions: mpsc::Receiver<Question>,
    answers: mpsc::UnboundedSender<Answer>,
}

impl Broker {
    fn asked(&mut self) -> Result<Question, String> {
        self.questions.try_recv().map_err(|e| e.to_string())
    }

    /// Answers `question` with the option that reads `what`.
    fn picks(&self, question: &Question, what: &str) -> Result<(), String> {
        let mut options = question.options.iter();
        let pick = options
            .position(|option| option == what)
            .ok_or_else(|| format!("no {what:?} in {:?}", question.options))?;
        let mut odds = vec![0; question.options.len()];
        odds[pick] = uo_mind::WHOLE;
        self.answers(
            question,
            Ok(Choice {
                provider: "test".to_string(),
                release: "1".to_string(),
                pick,
                odds,
                took: std::time::Duration::from_millis(300),
            }),
        )
    }

    fn answers(
        &self,
        question: &Question,
        outcome: Result<Choice, Declined>,
    ) -> Result<(), String> {
        let answer = Answer {
            id: question.id,
            mind: question.mind,
            calls: u32::from(outcome.is_ok()),
            usage: Usage {
                read: 100,
                written: 1,
            },
            outcome,
        };
        self.answers.send(answer).map_err(|e| e.to_string())
    }
}

type Town = (ShardState, mpsc::Receiver<NetCommand>, Broker, Serial);

/// A plaza where Ilda the priest thinks and Bea the baker does not, with nobody on it yet.
async fn town() -> Result<Town, String> {
    let db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let beside = Point3D::new(PLAZA.x + 1, PLAZA.y, PLAZA.z);
    let posts = [
        ("Ilda the priest", Some(NpcRole::Priest), PLAZA),
        ("Bea the baker", None, beside),
    ];
    let (mut state, rx) = town_of(Some(db), &posts)?;
    state.config.minds.who = Some(vec![key_of("Ilda the priest").as_str().to_string()]);
    let (questions, asked) = mpsc::channel(8);
    let (answers, answered) = mpsc::unbounded_channel();
    state.thinkers.connect(Some(Link {
        questions,
        answers: answered,
    }));
    ticks(&mut state, 2).await;
    let ilda = named(&state, "Ilda the priest")?;
    let broker = Broker {
        questions: asked,
        answers,
    };
    Ok((state, rx, broker, ilda))
}

async fn ticks(state: &mut ShardState, count: u64) {
    for _ in 0..count {
        state.run_tick(0.05).await;
    }
}

fn go(state: &mut ShardState, who: Serial, to: Point3D) -> Result<(), String> {
    let go = GameCommand::Teleport {
        mobile: who,
        facet: Facet::Felucca,
        to,
    };
    run(state, go).map(|_| ())
}

/// `name` logs in away from the plaza and walks up to it.
async fn comes(state: &mut ShardState, name: &str, session: SessionId) -> Result<Serial, String> {
    let who = spawn_player(state, session.0, name, session)?;
    go(state, who, AWAY)?;
    ticks(state, 1).await;
    go(state, who, Point3D::new(PLAZA.x, PLAZA.y + 2, PLAZA.z))?;
    ticks(state, 1).await;
    Ok(who)
}

/// What minds did, as the op-log has it: the provider, the act and what came of it.
fn acts(state: &ShardState) -> Result<Vec<(String, MindAction, bool)>, String> {
    let db = state.db.as_ref().ok_or("a database")?;
    let logged = db.commands_after(0).map_err(|e| e.to_string())?;
    let acts = logged.into_iter().filter_map(|op| {
        let result = op.record.result;
        assert!(matches!(
            (&op.record.command, result),
            (_, Ok(()) | Err(CommandRejection::StaleMindCommand))
        ));
        match op.record.command {
            GameCommand::MindAct { action, cause, .. } => {
                assert!(crate::verify_causal_record(&cause), "{cause:?}");
                Some((cause.provider, action, result.is_ok()))
            }
            _ => None,
        }
    });
    Ok(acts.collect())
}

/// Ilda is asked about once, in words that name no player; the tick goes on meanwhile, and what
/// the model picks she says aloud, by a command that replays without it.
#[tokio::test]
async fn what_a_model_picks_is_said_aloud_and_replays_without_it() -> Result<(), String> {
    let (mut state, mut rx, mut broker, ilda) = town().await?;
    let ann = comes(&mut state, "Ann", ANN).await?;
    let question = broker.asked()?;
    assert_eq!((question.mind, question.tier), (ilda, MindTier::Notable));
    let text = question.text();
    assert!(text.contains("You are Ilda the priest."), "{text}");
    assert!(!text.contains("Ann"), "{text}");
    ticks(&mut state, 10).await;
    assert!(heard(&mut rx, ANN).is_empty());
    assert!(broker.asked().is_err(), "one question at a time");

    broker.picks(&question, "Tell them what you do here.")?;
    ticks(&mut state, 1).await;
    let line = crate::guide::offers(NpcRole::Priest).to_string();
    assert_eq!(heard(&mut rx, ANN), [(ilda, line.clone())]);
    let act = MindAction::Address {
        to: ann,
        line: Some(line),
    };
    assert_eq!(acts(&state)?, [("test".to_string(), act, true)]);
    let minds = &state.metrics.minds;
    assert_eq!(
        (minds.by_model, minds.calls, minds.tokens_read),
        (1, 1, 100)
    );
    assert_eq!(minds.ticks_to_act.max(), 11);
    let mind = state.world.mind(ilda).map_err(|e| e.to_string())?;
    let mind = mind.ok_or("a mind")?;
    assert_eq!((mind.tier, mind.budget_remaining), (MindTier::Notable, 0));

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
    assert_eq!(world.mind(ilda).ok().flatten(), Some(mind));
    Ok(())
}

/// A model that declines, or never answers, leaves it to utility, and so does a day's budget
/// that is spent. It comes back the next day.
#[tokio::test]
async fn without_an_answer_utility_decides() -> Result<(), String> {
    let (mut state, mut rx, mut broker, ilda) = town().await?;
    // A stranger is greeted or told what she does: one is nearly as good as the other.
    let greeted = |rx: &mut mpsc::Receiver<NetCommand>, session| {
        let said = heard(rx, session);
        let lines = [GREETS, crate::guide::offers(NpcRole::Priest)];
        matches!(said.as_slice(), [(who, line)] if *who == ilda && lines.contains(&line.as_str()))
    };
    comes(&mut state, "Ann", ANN).await?;
    let question = broker.asked()?;
    broker.answers(&question, Err(Declined::Late))?;
    ticks(&mut state, 1).await;
    assert!(greeted(&mut rx, ANN));

    // Nobody answers this one, and when somebody does it is too late.
    ticks(&mut state, 120).await;
    comes(&mut state, "Bob", BOB).await?;
    let question = broker.asked()?;
    ticks(&mut state, 44).await;
    assert!(heard(&mut rx, BOB).is_empty());
    ticks(&mut state, 1).await;
    assert!(greeted(&mut rx, BOB));
    broker.picks(&question, "Tell them what you do here.")?;
    ticks(&mut state, 1).await;
    assert!(heard(&mut rx, BOB).is_empty());

    // A choice costs the day's one call: the next in line is greeted at once.
    ticks(&mut state, 120).await;
    comes(&mut state, "Cid", SessionId(3)).await?;
    let question = broker.asked()?;
    broker.picks(&question, "Say nothing.")?;
    ticks(&mut state, 1).await;
    assert!(heard(&mut rx, SessionId(3)).is_empty());
    ticks(&mut state, 120).await;
    comes(&mut state, "Dan", SessionId(4)).await?;
    assert!(greeted(&mut rx, SessionId(4)));
    assert!(broker.asked().is_err());
    let why: Vec<_> = state.metrics.minds.by_utility.keys().cloned().collect();
    assert_eq!(why, ["late", "silence", "spent"]);

    let day = 24 * 60 * 60 * 20;
    state.tick = state.tick.next_multiple_of(day);
    ticks(&mut state, 200).await;
    comes(&mut state, "Eve", SessionId(5)).await?;
    broker.asked().map(|_| ())
}

/// Whoever left before the answer came is told nothing, and the log says the act was refused.
#[tokio::test]
async fn an_answer_about_somebody_who_left_is_refused() -> Result<(), String> {
    let (mut state, mut rx, mut broker, ilda) = town().await?;
    let ann = comes(&mut state, "Ann", ANN).await?;
    let question = broker.asked()?;
    go(&mut state, ann, AWAY)?;
    broker.picks(&question, "Greet them.")?;
    ticks(&mut state, 1).await;
    assert!(heard(&mut rx, ANN).is_empty());
    let act = MindAction::Address {
        to: ann,
        line: Some(GREETS.to_string()),
    };
    assert_eq!(acts(&state)?, [("test".to_string(), act, false)]);
    let mind = state.world.mind(ilda).ok().flatten().ok_or("a mind")?;
    assert_eq!(mind.budget_remaining, 1, "a refused act changes nothing");
    Ok(())
}

/// What the town holds for true about a visitor is in the question, and whom it holds for a
/// murderer she may only send away or ignore. One who hides she does not see.
#[tokio::test]
async fn a_murderer_is_sent_away() -> Result<(), String> {
    let (mut state, mut rx, mut broker, ilda) = town().await?;
    state.thinkers.connect(None);
    let ann = spawn_player(&mut state, 1, "Ann", ANN)?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    for who in [ann, bob] {
        go(&mut state, who, AWAY)?;
    }
    let swears = GameCommand::Tell {
        teller: ilda,
        hearers: Vec::new(),
        said: murder(ann, bob),
        stance: uo_ecsr::Stance::Swears,
        tick: state.tick,
    };
    run(&mut state, swears)?;
    let near = Point3D::new(PLAZA.x, PLAZA.y + 2, PLAZA.z);
    let hides = GameCommand::Hide {
        mobile: ann,
        stealth_steps: 0,
    };
    go(&mut state, ann, near)?;
    run(&mut state, hides)?;
    ticks(&mut state, 3).await;
    assert!(heard(&mut rx, ANN).is_empty());

    run(&mut state, GameCommand::Reveal { mobile: ann })?;
    go(&mut state, ann, Point3D::new(near.x, near.y + 1, near.z))?;
    ticks(&mut state, 1).await;
    let line = "Eu sei do sangue nas suas mãos. Fique longe de mim.";
    assert_eq!(heard(&mut rx, ANN), [(ilda, line.to_string())]);
    assert!(broker.asked().is_err(), "there is no broker");
    Ok(())
}

/// The minds of the townsfolk stay what the shard made them: nobody is promoted, nothing is
/// logged while nobody comes, and one who is to think no more is left without a mind that does.
#[tokio::test]
async fn a_quiet_plaza_logs_nothing_and_promotes_nobody() -> Result<(), String> {
    let (mut state, _rx, _broker, ilda) = town().await?;
    let count = |state: &ShardState| {
        let db = state.db.as_ref().ok_or("a database")?;
        db.commands_after(0)
            .map(|ops| ops.len())
            .map_err(|e| e.to_string())
    };
    let before = count(&state)?;
    ticks(&mut state, 300).await;
    assert_eq!(count(&state)?, before);
    let tier = |state: &ShardState| state.world.mind(ilda).ok().flatten().map(|mind| mind.tier);
    assert_eq!(tier(&state), Some(MindTier::Notable));
    assert_eq!(state.world.minds().len(), 1);

    state.config.minds.who = Some(Vec::new());
    ticks(&mut state, 200).await;
    assert_eq!(tier(&state), Some(MindTier::Inert));
    Ok(())
}

/// With the broker the shard really starts, and its played model.
#[tokio::test(start_paused = true)]
async fn the_played_model_serves_the_townsfolk() -> Result<(), String> {
    let (mut state, mut rx, _, ilda) = town().await?;
    let tick = state.config.tick_interval;
    assert!(
        state.config.minds.broker(tick).is_none(),
        "nobody unless asked for"
    );
    state.config.minds.model = Some(uo_mind::Simulated::default());
    let broker = state.config.minds.broker(tick).ok_or("a broker")?;
    state.thinkers.connect(Some(uo_mind::spawn(broker)));
    let ann = comes(&mut state, "Ann", ANN).await?;
    for _ in 0..50 {
        tokio::time::sleep(tick).await;
        state.run_tick(0.05).await;
    }
    let acts = acts(&state)?;
    let [(provider, MindAction::Address { to, line }, true)] = acts.as_slice() else {
        return Err(format!("{acts:?}"));
    };
    assert_eq!((provider.as_str(), *to), ("simulated", ann));
    let said: Vec<_> = line.iter().map(|line| (ilda, line.clone())).collect();
    assert_eq!(heard(&mut rx, ANN), said);
    Ok(())
}

/// The plaza's own thinkers all keep a post there, and a key nobody has is told apart.
#[test]
fn who_thinks_on_the_plaza_keeps_a_post_there() {
    let mut config = crate::ShardConfig::default();
    crate::plaza::play_rafdonia_plaza(&mut config, PLAZA);
    assert_eq!(config.minds.who.as_ref().map(Vec::len), Some(3));
    assert!(config.minds.nobodys(&config.npcs).is_empty());
    let who = config.minds.who.get_or_insert_default();
    who.push("nobody".to_string());
    assert_eq!(config.minds.nobodys(&config.npcs), ["nobody"]);
}

/// Without a model, what somebody needs weighs more than a greeting: whoever fell in the
/// Labyrinth hears from the priest how to mend, and whoever bleeds hears of the wound first.
#[tokio::test]
async fn utility_says_what_a_visitor_needs() -> Result<(), String> {
    let (mut state, mut rx, _, ilda) = town().await?;
    state.thinkers.connect(None);
    state.config.explorers = true;
    let ann = spawn_player(&mut state, 1, "Ann", ANN)?;
    go(&mut state, ann, AWAY)?;
    state.enlist_explorer(ann);
    progress(&mut state, ann, |p| p.knockout_charges -= 1)?;
    let near = Point3D::new(PLAZA.x, PLAZA.y + 2, PLAZA.z);
    go(&mut state, ann, near)?;
    ticks(&mut state, 1).await;
    let line = crate::guide::offers(NpcRole::Priest).to_string();
    assert_eq!(heard(&mut rx, ANN), [(ilda, line)]);
    let summary = last_summary(&state)?;
    let said = "Tell them what you do here. (they need it 1000, no_model)";
    assert_eq!(summary, said);
    Ok(())
}

/// Why the last mind to act did, as the op-log has it.
fn last_summary(state: &ShardState) -> Result<String, String> {
    let db = state.db.as_ref().ok_or("a database")?;
    let logged = db.commands_after(0).map_err(|e| e.to_string())?;
    let mut last = logged
        .into_iter()
        .rev()
        .filter_map(|op| match op.record.command {
            GameCommand::MindAct { cause, .. } => Some(cause.summary),
            _ => None,
        });
    last.next().ok_or_else(|| "nobody acted".to_string())
}

/// The more of the townsfolk spoke to somebody, the likelier the next holds its tongue: of ten
/// in a row, nobody is spoken to by all.
#[tokio::test]
async fn a_visitor_is_not_talked_to_by_everyone() -> Result<(), String> {
    let names: Vec<String> = (0..10).map(|n| format!("Townsman {n}")).collect();
    let posts: Vec<_> = (0_u16..)
        .zip(&names)
        .map(|(n, name)| {
            let at = Point3D::new(PLAZA.x + n % 5, PLAZA.y + n / 5, PLAZA.z);
            (name.as_str(), None, at)
        })
        .collect();
    let (mut state, mut rx) = town_of(None, &posts)?;
    let keys = names.iter().map(|name| key_of(name).as_str().to_string());
    state.config.minds.who = Some(keys.collect());
    ticks(&mut state, 2).await;
    let ann = comes(&mut state, "Ann", ANN).await?;
    // She steps to and fro, and whoever is near looks up at each step.
    for step in 0..12 {
        let there = Point3D::new(PLAZA.x + 1 + step % 2, PLAZA.y + 2, PLAZA.z);
        go(&mut state, ann, there)?;
        ticks(&mut state, 100).await;
    }
    let acts = state.metrics.minds.by_utility.values().sum::<u64>();
    assert_eq!(acts, 10, "each decides once");
    let said = heard(&mut rx, ANN).len();
    assert!((1..=5).contains(&said), "{said} spoke");
    Ok(())
}
