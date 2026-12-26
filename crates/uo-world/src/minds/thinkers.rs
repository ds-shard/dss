//! The townsfolk who think before they speak to who comes near (RFC-0018 §2 to §5).
//!
//! A step close by wakes them ([`super::MindScheduler`]), and whoever finds a player at its post
//! has something to decide: greet them, warn them, send them away, or say nothing. The shard
//! rules say what it may do ([`ShardState::encounter`]), and [`super::utility`] says how much each
//! of that is worth and picks. The pick becomes a logged [`GameCommand::MindAct`].
//!
//! With a model configured, the broker of `uo-mind` asks it to pick instead, from the same acts
//! in the order of their worth, while the tick goes on. Its answer is refused when whom it was
//! for has gone; and when none comes, for want of budget or time, utility picks after all. No
//! name or word of a player is ever in a question.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use tracing::warn;
use uo_ecsr::{CausalRecord, EcsrWorld, GameCommand, MindAction, MindTier};
use uo_mind::{Answer, BrokerConfig, Choice, Link, Question, Rung, Simulated};
use uo_types::Serial;

use super::FnvHasher;
use super::utility::{self, FULL, Reason, rise, weigh};
use crate::command::MAX_MIND_STALENESS_TICKS;
use crate::creatures::mix;
use crate::guide::offers;
use crate::law::{is_person, knows_murderer};
use crate::npcs::{self, NpcRole, NpcSpawn};
use crate::packets_out::can_see;
use crate::state::ShardState;
use crate::weapons::{weapon_of, wielded_item};

/// How near somebody comes for a thinker to have something to say to them, in tiles.
const NEAR: u16 = 4;
/// How far whom it speaks to may have gone meanwhile, in tiles.
const ADDRESS_RANGE: u16 = 8;
/// How long an answer is waited for: two seconds. Later, whom it is about has walked on.
const PATIENCE_TICKS: u32 = 40;
/// When the shard stops waiting for a broker that does not even say it has no answer.
const GIVE_UP_TICKS: u64 = PATIENCE_TICKS as u64 + 5;
const _: () = assert!(GIVE_UP_TICKS < MAX_MIND_STALENESS_TICKS);
/// How long a thinker leaves alone whom it had something to say to: ten minutes.
const LEFT_ALONE_TICKS: u64 = 12_000;
/// How long a thinker keeps quiet after it spoke, and whoever was spoken to is left alone by the
/// others: five seconds.
const PAUSE_TICKS: u64 = 100;
/// How long whoever was spoken to feels it: a minute. The more did, the more a thinker holds its
/// tongue.
const TOLD_TICKS: u64 = 1_200;
/// How long somebody stays away to be met like new: an hour.
const LONG_AWAY_TICKS: u64 = 72_000;
/// How soon a portal opens or closes for that to be all there is to tell: five minutes.
const SOON_TICKS: u64 = 6_000;
/// How often the shard looks who thinks: ten seconds.
const SETTLE_TICKS: u64 = 200;
/// The ticks of a budget window: one real day, until the owner says otherwise (RFC-0018).
const WINDOW_TICKS: u64 = 24 * 60 * 60 * 20;
/// The tier of the townsfolk who think.
const TIER: MindTier = MindTier::Notable;
/// The salt of the dice utility picks with.
const DICE: u64 = 0x0018_0002;
/// What is asked, as the op-log keeps it.
const ASKED: &str = "Somebody comes up to you. What do you do?";

/// Who of the townsfolk thinks, and what may be spent on it.
///
/// The caps are the owner's figures from RFC-0018: about one call a day for each such mind, and
/// 580 calls of 2,000 tokens for the whole shard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MindsConfig {
    /// The keys (RFC-0053) of the [`crate::NpcSpawn`]s who think. `None` leaves it to the land:
    /// Rafdonia has its own, and flat ground nobody.
    pub who: Option<Vec<String>>,
    /// Who is asked: a played model, or with `None`, as long as the owner wants the first two
    /// layers alone, nobody, and utility decides.
    pub model: Option<Simulated>,
    /// The most calls a day for each of them.
    pub calls_each: u16,
    /// The most calls a day for all of them.
    pub calls_in_all: u32,
    /// The most tokens a day for all of them, read and written.
    pub tokens_in_all: u64,
}

impl Default for MindsConfig {
    fn default() -> Self {
        Self {
            who: None,
            model: None,
            calls_each: 1,
            calls_in_all: 580,
            tokens_in_all: 1_160_000,
        }
    }
}

impl MindsConfig {
    /// The keys in `who` that none of `npcs` has.
    pub(crate) fn nobodys(&self, npcs: &[NpcSpawn]) -> Vec<&str> {
        let who = self.who.iter().flatten().map(String::as_str);
        who.filter(|key| npcs.iter().all(|npc| npc.key.as_str() != *key))
            .collect()
    }

    /// The broker that serves them on a shard that ticks every `tick`, if there is anybody to
    /// serve and anyone to ask.
    #[must_use]
    pub fn broker(&self, tick: Duration) -> Option<BrokerConfig> {
        let who = self.who.as_ref().map_or(0, Vec::len);
        let model = self.model.clone().filter(|_| who > 0)?;
        let patience = tick * PATIENCE_TICKS;
        Some(BrokerConfig {
            ladder: vec![Rung {
                provider: Arc::new(model),
                tiers: BTreeSet::from([TIER]),
                calls: self.calls_in_all,
                tokens: self.tokens_in_all,
                at_once: 8,
                timeout: patience,
            }],
            patience,
            window: tick * u32::try_from(WINDOW_TICKS).unwrap_or(u32::MAX),
            per_mind: BTreeMap::from([(TIER, u32::from(self.calls_each))]),
            most_waiting: 64,
        })
    }
}

/// One thing a thinker may do.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Act {
    /// What it does, as the model reads it and the op-log keeps it.
    what: &'static str,
    /// What it says then, if anything.
    line: Option<String>,
    /// How much it is worth now, up to [`FULL`].
    worth: u16,
    /// What speaks for it.
    why: Vec<Reason>,
}

impl Act {
    fn new(what: &'static str, line: Option<String>, worth: u16, why: Vec<Reason>) -> Self {
        Self {
            what,
            line,
            worth: weigh(worth, &why),
            why,
        }
    }
}

/// Somebody at a thinker's post, and what there is to decide about them.
#[derive(Debug, Clone)]
struct Encounter {
    visitor: Serial,
    about: String,
    /// What is worth the most comes first.
    acts: Vec<Act>,
}

/// An encounter a model was asked about.
#[derive(Debug, Clone)]
struct Thought {
    id: u64,
    asked: u64,
    encounter: Encounter,
}

/// Why no model decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// There is no broker to ask, or it takes no more.
    NoModel,
    /// The mind made its calls of the day.
    Spent,
    /// The broker never answered.
    Silence,
    Declined(uo_mind::Declined),
}

impl Why {
    const fn as_str(self) -> &'static str {
        match self {
            Self::NoModel => "no_model",
            Self::Spent => "spent",
            Self::Silence => "silence",
            Self::Declined(why) => why.as_str(),
        }
    }
}

/// The townsfolk who think: planner state, never saved. After a restart they have met nobody.
#[derive(Debug, Default)]
pub(crate) struct Thinkers {
    link: Option<Link>,
    /// Who thinks, and where its rule stands in `config.npcs`.
    who: BTreeMap<Serial, usize>,
    /// Those near whom something happened since they last looked up.
    awake: BTreeSet<Serial>,
    /// What each is waiting for an answer about.
    thoughts: BTreeMap<Serial, Thought>,
    /// When each last addressed whom: thinker, then visitor.
    met: BTreeMap<(Serial, Serial), u64>,
    /// Until when each keeps quiet.
    quiet: BTreeMap<Serial, u64>,
    asked: u64,
    next_settle: u64,
}

impl Thinkers {
    /// Gives them the broker to ask. Without one utility decides.
    pub(crate) fn connect(&mut self, link: Option<Link>) {
        self.link = link;
    }

    /// Whether `mind` is served here.
    pub(super) fn thinks(&self, mind: Serial) -> bool {
        self.who.contains_key(&mind)
    }

    /// Whether somebody has something to say to `visitor`, or just had.
    fn is_busy_with(&self, visitor: Serial, tick: u64) -> bool {
        let mut thoughts = self.thoughts.values();
        let mut met = self.met.iter();
        thoughts.any(|thought| thought.encounter.visitor == visitor)
            || met.any(|(&(_, whom), &at)| whom == visitor && tick < at + PAUSE_TICKS)
    }

    /// How many just had something to do with `visitor`.
    fn told_lately(&self, visitor: Serial, tick: u64) -> usize {
        let met = self.met.iter();
        met.filter(|&(&(_, whom), &at)| whom == visitor && tick < at + TOLD_TICKS)
            .count()
    }
}

/// Whether `speaker` can turn to `to` and be heard: both on their feet, near each other, and `to`
/// in sight.
pub(crate) fn may_address(world: &EcsrWorld, speaker: Serial, to: Serial) -> bool {
    let (Ok(from), Ok(there)) = (world.mobile_snapshot(speaker), world.mobile_snapshot(to)) else {
        return false;
    };
    let up = |who| world.dead(who).is_none() && world.downed(who).is_none();
    speaker != to
        && up(speaker)
        && up(to)
        && from.facet == there.facet
        && from.pos.chebyshev_distance(there.pos) <= ADDRESS_RANGE
        && can_see(world, speaker, &there)
}

impl ShardState {
    /// Takes the wakes of the townsfolk who think out of the scheduler's queue.
    pub(super) fn wake_thinkers(&mut self) {
        for &thinker in self.thinkers.who.keys() {
            if self.mind_scheduler.queue.remove(&thinker).is_some() {
                self.thinkers.awake.insert(thinker);
            }
        }
    }

    /// The townsfolk who think act on the answers that came, and look up at who came near. It
    /// never waits: a question goes out, and its answer is for a later tick.
    pub(super) async fn run_thinkers(&mut self, tick: u64) {
        while let Some(answer) = self.next_answer() {
            self.act_on(answer, tick).await;
        }
        let silent = |thought: &Thought| tick >= thought.asked + GIVE_UP_TICKS;
        let given_up: Vec<Serial> = self
            .thinkers
            .thoughts
            .iter()
            .filter(|(_, thought)| silent(thought))
            .map(|(&thinker, _)| thinker)
            .collect();
        for thinker in given_up {
            if let Some(thought) = self.thinkers.thoughts.remove(&thinker) {
                self.go_by_utility(thinker, thought.encounter.visitor, Why::Silence, tick)
                    .await;
            }
        }
        self.wake_thinkers();
        for thinker in self.thinkers.awake.clone() {
            let busy = self.thinkers.thoughts.contains_key(&thinker);
            let quiet = self.thinkers.quiet.get(&thinker);
            if busy || quiet.is_some_and(|&until| tick < until) {
                continue;
            }
            self.thinkers.awake.remove(&thinker);
            if let Some(visitor) = self.visitor_of(thinker, tick) {
                self.think_about(thinker, visitor, tick).await;
            }
        }
    }

    fn next_answer(&mut self) -> Option<Answer> {
        self.thinkers.link.as_mut()?.answers.try_recv().ok()
    }

    /// Every [`SETTLE_TICKS`]: gives a mind to each of the townsfolk who should think, and its
    /// calls of the day back once the day is over; takes the mind of who no longer should.
    pub(crate) fn settle_thinkers(&mut self) {
        let Some(keys) = self.config.minds.who.clone() else {
            return;
        };
        if self.tick < self.thinkers.next_settle {
            return;
        }
        self.thinkers.next_settle = self.tick.saturating_add(SETTLE_TICKS);
        let budget = self.config.minds.calls_each;
        let today = |tick: u64| tick / WINDOW_TICKS;
        let mut who = BTreeMap::new();
        for (npc, post) in npcs::at_their_posts(&self.world, &self.config.npcs) {
            let mind = self.world.mind(npc).ok().flatten();
            let mind = mind.filter(|mind| mind.tier != MindTier::Inert);
            let command = if keys
                .iter()
                .any(|key| key == self.config.npcs[post].key.as_str())
            {
                who.insert(npc, post);
                // What it did not use yesterday is not added to today's.
                let new_day = |mind: uo_ecsr::Mind| {
                    today(mind.last_wake_tick) < today(self.tick) && mind.budget_remaining < budget
                };
                if !mind.is_none_or(new_day) {
                    continue;
                }
                GameCommand::AssignMind {
                    mobile: npc,
                    tier: TIER,
                    budget,
                    plan_due_tick: u64::MAX,
                }
            } else if mind.is_some() {
                GameCommand::SetMindTier {
                    mobile: npc,
                    new_tier: MindTier::Inert,
                    reason: "the shard no longer has it think".to_string(),
                    diegetic_signifier: "It goes about its work.".to_string(),
                }
            } else {
                continue;
            };
            if let Err(rejection) = self.apply_command(command) {
                warn!(%npc, ?rejection, "a mind was not settled");
            }
        }
        let thinkers = &mut self.thinkers;
        thinkers.awake.retain(|npc| who.contains_key(npc));
        thinkers.thoughts.retain(|npc, _| who.contains_key(npc));
        thinkers.quiet.retain(|npc, _| who.contains_key(npc));
        // Whom they have not seen for a day they no longer know.
        let since = self.tick.saturating_sub(WINDOW_TICKS);
        thinkers.met.retain(|_, &mut at| at >= since);
        thinkers.who = who;
    }

    /// The nearest player at `thinker`'s post whom it sees and has nothing to say to yet.
    fn visitor_of(&self, thinker: Serial, tick: u64) -> Option<Serial> {
        if self.is_asleep(thinker) {
            return None;
        }
        let at = self.world.mobile_snapshot(thinker).ok()?;
        let known = |visitor| self.thinkers.met.get(&(thinker, visitor));
        let mut near: Vec<(u16, Serial)> = self
            .world
            .mobiles_in_range(at.facet, at.pos, NEAR)
            .into_iter()
            .filter(|&visitor| known(visitor).is_none_or(|&at| tick >= at + LEFT_ALONE_TICKS))
            .filter(|&visitor| is_person(&self.world, visitor))
            .filter_map(|visitor| {
                let pos = self.world.mobile_snapshot(visitor).ok()?.pos;
                Some((pos.chebyshev_distance(at.pos), visitor))
            })
            .collect();
        near.sort_unstable();
        // Whom it sees is dearer to tell than who is near, so the nearest are looked at first.
        let mut near = near.into_iter().map(|(_, visitor)| visitor);
        near.find(|&visitor| {
            !self.thinkers.is_busy_with(visitor, tick)
                && may_address(&self.world, thinker, visitor)
                && self.watches(thinker, visitor)
        })
    }

    /// Asks a model what `thinker` does about `visitor`, or goes by utility when it cannot.
    async fn think_about(&mut self, thinker: Serial, visitor: Serial, tick: u64) {
        let mind = self.world.mind(thinker).ok().flatten();
        let left = mind.map_or(0, |mind| mind.budget_remaining);
        let why = if self.thinkers.link.is_none() {
            Why::NoModel
        } else if left == 0 {
            Why::Spent
        } else {
            let Some(encounter) = self.encounter(thinker, visitor) else {
                return;
            };
            let id = self.thinkers.asked;
            let question = Question {
                id,
                mind: thinker,
                tier: TIER,
                about: encounter.about.clone(),
                options: encounter
                    .acts
                    .iter()
                    .map(|act| act.what.to_string())
                    .collect(),
            };
            let link = self.thinkers.link.as_ref();
            if link.is_some_and(|link| link.questions.try_send(question).is_ok()) {
                self.thinkers.asked += 1;
                let thought = Thought {
                    id,
                    asked: tick,
                    encounter,
                };
                self.thinkers.thoughts.insert(thinker, thought);
                return;
            }
            Why::NoModel
        };
        self.go_by_utility(thinker, visitor, why, tick).await;
    }

    async fn act_on(&mut self, answer: Answer, tick: u64) {
        let minds = &mut self.metrics.minds;
        minds.calls += u64::from(answer.calls);
        minds.tokens_read += answer.usage.read;
        minds.tokens_written += answer.usage.written;
        let thinker = answer.mind;
        // One given up on answers nobody.
        let thought = self.thinkers.thoughts.get(&thinker);
        if thought.is_none_or(|thought| thought.id != answer.id) {
            return;
        }
        let Some(thought) = self.thinkers.thoughts.remove(&thinker) else {
            return;
        };
        match answer.outcome {
            Ok(choice) => self.go_by(thinker, thought, choice, tick).await,
            Err(why) => {
                let visitor = thought.encounter.visitor;
                self.go_by_utility(thinker, visitor, Why::Declined(why), tick)
                    .await;
            }
        }
    }

    /// `thinker` does what a model chose.
    async fn go_by(&mut self, thinker: Serial, thought: Thought, choice: Choice, tick: u64) {
        let Encounter {
            visitor,
            ref about,
            ref acts,
        } = thought.encounter;
        let Some(act) = acts.get(choice.pick) else {
            return;
        };
        let whats = acts.iter().map(|act| act.what.to_string());
        let cause = CausalRecord {
            provider: choice.provider,
            release: choice.release,
            question: ASKED.to_string(),
            digest_hash: hash_of(about, acts),
            distribution: whats.zip(choice.odds).collect(),
            summary: act.what.to_string(),
            diegetic_signifier: self.shown(thinker, act),
        };
        if self
            .address(thinker, visitor, act.clone(), thought.asked, cause)
            .await
        {
            self.metrics.minds.by_model += 1;
            let waited = tick.saturating_sub(thought.asked);
            self.metrics.minds.ticks_to_act.record(waited);
        }
    }

    /// `thinker` does what utility picks about `visitor` as it stands now, if it is still there.
    async fn go_by_utility(&mut self, thinker: Serial, visitor: Serial, why: Why, tick: u64) {
        let encounter = may_address(&self.world, thinker, visitor)
            .then(|| self.encounter(thinker, visitor))
            .flatten();
        let Some(Encounter { about, acts, .. }) = encounter else {
            self.metrics.minds.moot += 1;
            return;
        };
        let worths: Vec<u16> = acts.iter().map(|act| act.worth).collect();
        let odds = utility::odds(&worths);
        let who = (u64::from(thinker.0) << 32) | u64::from(visitor.0);
        let Some(act) = acts
            .get(utility::pick(&odds, mix(mix(who ^ DICE) ^ tick)))
            .cloned()
        else {
            return;
        };
        let mut reasons: Vec<String> = act.why.iter().map(ToString::to_string).collect();
        reasons.push(why.as_str().to_string());
        let whats = acts.iter().map(|act| act.what.to_string());
        let cause = CausalRecord {
            provider: "utility".to_string(),
            release: "v1".to_string(),
            question: ASKED.to_string(),
            digest_hash: hash_of(&about, &acts),
            distribution: whats.zip(odds).collect(),
            summary: format!("{} ({})", act.what, reasons.join(", ")),
            diegetic_signifier: self.shown(thinker, &act),
        };
        if self.address(thinker, visitor, act, tick, cause).await {
            let by_utility = &mut self.metrics.minds.by_utility;
            *by_utility.entry(why.as_str().to_string()).or_default() += 1;
        }
    }

    /// `thinker` does `act` to `visitor`, by a logged command, and is heard. Whether it could.
    async fn address(
        &mut self,
        thinker: Serial,
        visitor: Serial,
        act: Act,
        based_on_tick: u64,
        cause: CausalRecord,
    ) -> bool {
        let command = GameCommand::MindAct {
            mobile: thinker,
            based_on_tick,
            action: MindAction::Address {
                to: visitor,
                line: act.line.clone(),
            },
            cause,
        };
        if self.apply_command(command).is_err() {
            self.metrics.minds.moot += 1;
            return false;
        }
        self.thinkers.met.insert((thinker, visitor), self.tick);
        self.thinkers.quiet.insert(thinker, self.tick + PAUSE_TICKS);
        if let Some(line) = act.line {
            self.say_aloud(thinker, &line).await;
        }
        true
    }

    /// What whoever stands by sees of `act`.
    fn shown(&self, thinker: Serial, act: &Act) -> String {
        let name = self.world.entity_name(thinker).unwrap_or_default();
        match &act.line {
            Some(line) => format!("{name} says: {line}"),
            None => format!("{name} looks up and says nothing"),
        }
    }

    /// What `thinker` sees of `visitor`, what the rules let it do about it, and how much each of
    /// that is worth. No name of a player goes in, nor anything one wrote: whoever serves a model
    /// reads it.
    fn encounter(&self, thinker: Serial, visitor: Serial) -> Option<Encounter> {
        let npc = &self.config.npcs[*self.thinkers.who.get(&thinker)?];
        let at = self.world.mobile_snapshot(visitor).ok()?;
        let vitals = self.world.vitals_of(visitor).ok()?;
        let lost = vitals.hits_max.saturating_sub(vitals.hits);
        let lost = u64::from(lost) * u64::from(FULL) / u64::from(vitals.hits_max.max(1));
        let hurt = lost > 500;
        let met = self.thinkers.met.get(&(thinker, visitor));
        let away = met.map(|&met| self.tick.saturating_sub(met));
        let need = self.need_of(npc, visitor);
        let murderer =
            self.shuns(thinker, visitor) || knows_murderer(&self.world, thinker, visitor);
        let around = self.world.mobiles_in_range(at.facet, at.pos, NEAR);
        let others = around
            .into_iter()
            .filter(|&other| other != visitor && other != thinker)
            .filter(|&other| self.is_awake_somebody(other))
            .count();

        let mut about = format!(
            "You are {}. You keep your post on the plaza of a small island town, by the portals to \
             a dungeon that explorers go down to. {ASKED}\n",
            npc.name
        );
        about += if met.is_some() {
            "You have spoken to them before."
        } else {
            "You have never spoken to them."
        };
        if hurt {
            about += " They are badly hurt.";
        }
        if murderer {
            about += " You hold it for true that they murdered somebody.";
        }
        if let Some(need) = need {
            about += need;
        }
        about += &match others {
            0 => " Nobody else is near.".to_string(),
            1 => " One other person is near.".to_string(),
            n => format!(" {n} other people are near."),
        };

        let because = |what, weight| Reason { what, weight };
        let told = self.thinkers.told_lately(visitor, self.tick);
        let told = u16::try_from(told * 250).unwrap_or(FULL).min(FULL - 250) + 250;
        let mut acts = vec![Act::new(
            "Say nothing.",
            None,
            FULL,
            vec![because("they heard enough", told)],
        )];
        if murderer {
            acts.push(Act::new(
                "Send them away.",
                Some("Eu sei do sangue nas suas mãos. Fique longe de mim.".to_string()),
                FULL,
                Vec::new(),
            ));
        } else {
            if hurt {
                acts.push(Act::new(
                    "Tell them to see to their wounds.",
                    Some("Que ferimentos feios! Cuide deles antes de ir a qualquer lugar.".into()),
                    FULL,
                    vec![because("they are hurt", rise(lost, 500, 750, 800))],
                ));
            }
            let (greeting, new) = match away {
                None => ("Saudações, viajante.", FULL),
                Some(away) => (
                    "Que bom ver você de novo, viajante.",
                    rise(away, LEFT_ALONE_TICKS, LONG_AWAY_TICKS, 400),
                ),
            };
            acts.push(Act::new(
                "Greet them.",
                Some(greeting.to_string()),
                700,
                vec![because("they were long unseen", new)],
            ));
            if let Some(role) = npc.role {
                let why = match (need, away) {
                    (Some(_), _) => because("they need it", FULL),
                    (None, None) => because("they are new here", 600),
                    (None, Some(_)) => because("they know it", 200),
                };
                acts.push(Act::new(
                    "Tell them what you do here.",
                    Some(offers(role).to_string()),
                    FULL,
                    vec![why],
                ));
            }
            if let Some((hour, left)) = self.labyrinth_hour(at.facet) {
                let soon = rise(SOON_TICKS.saturating_sub(left), 0, SOON_TICKS * 4 / 5, 450);
                acts.push(Act::new(
                    "Tell them how the portals stand.",
                    Some(hour),
                    FULL,
                    vec![because("the hour presses", soon)],
                ));
            }
        }
        acts.sort_by_key(|act| std::cmp::Reverse(act.worth));
        Some(Encounter {
            visitor,
            about,
            acts,
        })
    }

    /// Why `visitor` needs what `npc` does for explorers, in words for the question, if it shows.
    fn need_of(&self, npc: &NpcSpawn, visitor: Serial) -> Option<&'static str> {
        let world = &self.world;
        match npc.role? {
            NpcRole::Priest | NpcRole::Innkeeper => {
                let progress = world.explorer_progress(visitor).ok()?;
                let short = progress.knockout_charges < progress.knockout_max;
                (short && world.inn_rest(visitor).is_none())
                    .then_some(" They fell in the dungeon and are not over it.")
            }
            NpcRole::Blacksmith => {
                let gear = world.equipped_items(visitor).ok()?;
                let worn = |&(item, _): &(Serial, _)| world.metal_wear(item).is_some_and(|w| w > 0);
                gear.iter()
                    .any(worn)
                    .then_some(" Their metal gear is worn.")
            }
            NpcRole::Vendor => {
                let sells_weapons = npc.sells.iter().any(|ware| {
                    let look = self.look_of(&ware.item_type);
                    look.is_some_and(|(graphic, _, _)| weapon_of(graphic).is_some())
                });
                (sells_weapons && wielded_item(world, visitor).0.is_none())
                    .then_some(" They carry no weapon in hand.")
            }
            _ => None,
        }
    }
}

/// A hash of all a model is told: the same question, the same hash.
fn hash_of(about: &str, acts: &[Act]) -> u64 {
    let mut hash = FnvHasher::new();
    hash.write_str(about);
    for act in acts {
        hash.write_str(act.what);
    }
    hash.finish()
}
