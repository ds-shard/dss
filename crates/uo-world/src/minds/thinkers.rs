//! The townsfolk who think before they speak to who comes near (RFC-0018 §2 to §5).
//!
//! A step close by wakes them ([`super::MindScheduler`]), and whoever finds a player at its post
//! has something to decide: greet them, warn them, send them away, or say nothing. The shard
//! writes down what the mind sees and what it may do, in words, and the broker of `uo-mind` asks
//! a model which. The tick goes on meanwhile. The answer becomes a logged
//! [`GameCommand::MindAct`], which is refused when whom it was for has gone; and when no answer
//! comes, for want of budget, time or a model, the rules take the first of the options.
//!
//! A model only picks from the options the shard wrote, and no name or word of a player is ever
//! in the question.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use tracing::warn;
use uo_ecsr::{CausalRecord, EcsrWorld, GameCommand, MindAction, MindTier};
use uo_mind::{Answer, BrokerConfig, Choice, Link, Question, Rung, Simulated};
use uo_types::Serial;

use super::FnvHasher;
use crate::command::MAX_MIND_STALENESS_TICKS;
use crate::guide::offers;
use crate::law::{is_person, knows_murderer};
use crate::npcs;
use crate::packets_out::can_see;
use crate::state::ShardState;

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
/// How often the shard looks who thinks: ten seconds.
const SETTLE_TICKS: u64 = 200;
/// The ticks of a budget window: one real day, until the owner says otherwise (RFC-0018).
const WINDOW_TICKS: u64 = 24 * 60 * 60 * 20;
/// The tier of the townsfolk who think.
const TIER: MindTier = MindTier::Notable;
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
    /// Who is asked: a played model, or with `None` nobody, and the rules decide.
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
            model: Some(Simulated::default()),
            calls_each: 1,
            calls_in_all: 580,
            tokens_in_all: 1_160_000,
        }
    }
}

impl MindsConfig {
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
}

/// Somebody at a thinker's post, and what there is to decide about them.
#[derive(Debug, Clone)]
struct Encounter {
    visitor: Serial,
    about: String,
    /// What the rules would do comes first.
    acts: Vec<Act>,
}

/// An encounter a model was asked about.
#[derive(Debug, Clone)]
struct Thought {
    id: u64,
    asked: u64,
    encounter: Encounter,
}

/// Why the rules decide.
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
    /// Gives them the broker to ask. Without one the rules decide.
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
                self.go_by_the_rules(thinker, thought.encounter.visitor, Why::Silence, tick)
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

    /// Asks a model what `thinker` does about `visitor`, or goes by the rules when it cannot.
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
        self.go_by_the_rules(thinker, visitor, why, tick).await;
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
                self.go_by_the_rules(thinker, visitor, Why::Declined(why), tick)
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

    /// `thinker` does what the rules say about `visitor` as it stands now, if it is still there.
    async fn go_by_the_rules(&mut self, thinker: Serial, visitor: Serial, why: Why, tick: u64) {
        let encounter = may_address(&self.world, thinker, visitor)
            .then(|| self.encounter(thinker, visitor))
            .flatten();
        let Some(Encounter { about, acts, .. }) = encounter else {
            self.metrics.minds.moot += 1;
            return;
        };
        let Some(act) = acts.first().cloned() else {
            return;
        };
        let cause = CausalRecord {
            provider: "rules".to_string(),
            release: "v1".to_string(),
            question: ASKED.to_string(),
            digest_hash: hash_of(&about, &acts),
            distribution: vec![(act.what.to_string(), uo_mind::WHOLE)],
            summary: format!("{} ({})", act.what, why.as_str()),
            diegetic_signifier: self.shown(thinker, &act),
        };
        if self.address(thinker, visitor, act, tick, cause).await {
            let by_rules = &mut self.metrics.minds.by_rules;
            *by_rules.entry(why.as_str().to_string()).or_default() += 1;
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

    /// What `thinker` sees of `visitor` and may do about it. No name of a player goes in, nor
    /// anything one wrote: it is read by whoever serves the model.
    fn encounter(&self, thinker: Serial, visitor: Serial) -> Option<Encounter> {
        let npc = &self.config.npcs[*self.thinkers.who.get(&thinker)?];
        let at = self.world.mobile_snapshot(visitor).ok()?;
        let vitals = self.world.vitals_of(visitor).ok()?;
        let hurt = u32::from(vitals.hits) * 2 < u32::from(vitals.hits_max);
        let met = self.thinkers.met.contains_key(&(thinker, visitor));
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
        about += if met {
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
        about += &match others {
            0 => " Nobody else is near.".to_string(),
            1 => " One other person is near.".to_string(),
            n => format!(" {n} other people are near."),
        };

        let says = |what, line: &str| Act {
            what,
            line: Some(line.to_string()),
        };
        let mut acts = Vec::new();
        if murderer {
            acts.push(says(
                "Send them away.",
                "I know what blood is on thy hands. Keep away from me.",
            ));
        } else {
            if hurt {
                acts.push(says(
                    "Tell them to see to their wounds.",
                    "Thou art badly hurt! See to thy wounds before thou goest anywhere.",
                ));
            }
            let greeting = if met {
                "Well met again, traveller."
            } else {
                "Well met, traveller."
            };
            acts.push(says("Greet them.", greeting));
            if let Some(role) = npc.role {
                acts.push(says("Tell them what you do here.", offers(role)));
            }
            if let Some(hour) = self.labyrinth_hour(at.facet) {
                acts.push(says("Tell them how the portals stand.", &hour));
            }
        }
        acts.push(Act {
            what: "Say nothing.",
            line: None,
        });
        Some(Encounter {
            visitor,
            about,
            acts,
        })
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
