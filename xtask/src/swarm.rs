//! Confidence-gated routing for external swarm workers (RFC-0011).
//!
//! A decision model states its confidence that a worker model will solve a slice as a Beta
//! distribution (pseudo-counts of successes and failures), never as a bare probability, so
//! its weight against observed outcomes is explicit. The default estimator learns from an
//! append-only local ledger of outcomes; an external decision model (JEV, ML, an LLM judge)
//! adds its own pseudo-counts through `--evidence`, named by `--source`. An external model
//! earns its weight: until its own predictions are calibrated against the ledger, its
//! evidence is capped at `EVIDENCE_CAP` pseudo-observations per worker model.
//!
//! Commands:
//! - `cargo xtask swarm route <branch> [--record] [--source name] [--evidence model=s:f]...
//!   [--tiers flash=p,pro=p,claude=p,none=p [--strength k]]`
//! - `cargo xtask swarm record <branch> <model> pass|fail [note...]`
//! - `cargo xtask swarm calibrate`
//!
//! Confidence only chooses the worker model and the number of parallel attempts. It never
//! skips the gate, a review round, or the lead's re-run of `cargo xtask check`.

use std::collections::BTreeMap;
use std::env;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Ledger line format version, the first column of every record.
const LEDGER_VERSION: &str = "v1";
/// Most parallel attempts per slice: about five builders fit on one machine (RFC-0007).
const MAX_ATTEMPTS: u32 = 4;
/// Prior strength, in pseudo-observations, of a model's global rate over a bucket.
const POOL_STRENGTH: f64 = 4.0;
/// Prior strength of a bucket's rate over one task (slices vary more than buckets do).
const TASK_STRENGTH: f64 = 2.0;
/// Calibration needs this many joined (prediction, outcome) pairs before it is trusted.
const MIN_CALIBRATION_PAIRS: usize = 30;
/// Default weight, in pseudo-observations, of a `--tiers` distribution once its source is
/// calibrated (uncalibrated sources are capped at `EVIDENCE_CAP` regardless).
const TIER_STRENGTH: f64 = 8.0;
/// Most pseudo-observations an uncalibrated external decision model may add per worker model.
const EVIDENCE_CAP: f64 = 2.0;

/// Crates and tooling areas a branch can name, longest first so prefixes never win.
const AREAS: [&str; 13] = [
    "uo-protocol",
    "uo-crypto",
    "uo-server",
    "uo-types",
    "uo-world",
    "uo-smoke",
    "uo-data",
    "uo-ecsr",
    "uo-net",
    "uo-db",
    "agents",
    "xtask",
    "docs",
];

/// One worker model the router can pick, with its policy knobs.
#[derive(Debug, Clone, Copy)]
struct ModelPolicy {
    /// Ledger name.
    name: &'static str,
    /// Cost of one attempt, in lead-attention units (a `boundary-reviewer` round is 4).
    cost: f64,
    /// Prior success rate before any outcome is recorded.
    prior_mean: f64,
    /// Whether the router may run several attempts of this model in parallel.
    parallel: bool,
    /// How to dispatch it.
    dispatch: &'static str,
}

/// Owner-tunable assumptions. The ledger overrides the priors after a handful of outcomes;
/// the costs stay assumptions until the owner measures them.
const MODELS: [ModelPolicy; 3] = [
    ModelPolicy {
        name: "flash",
        cost: 1.0,
        prior_mean: 0.5,
        parallel: true,
        dispatch: "DEEPSEEK_MODEL=deepseek/deepseek-flash scripts/agent/deepseek",
    },
    ModelPolicy {
        name: "pro",
        cost: 3.0,
        prior_mean: 0.6,
        parallel: true,
        dispatch: "DEEPSEEK_MODEL=deepseek/deepseek-v4-pro scripts/agent/deepseek",
    },
    ModelPolicy {
        name: "claude",
        cost: 25.0,
        prior_mean: 0.85,
        parallel: false,
        dispatch: "crate-worker subagent (invoke_subagent / Agent)",
    },
];
/// Lead's re-run of the gate on one candidate.
const GATE_COST: f64 = 0.5;
/// One review of the chosen candidate (`boundary-reviewer` round plus lead reading).
const REVIEW_COST: f64 = 4.0;
/// Handing a slice back to the owner after Claude also failed.
const OWNER_COST: f64 = 100.0;
/// The delay of one more dispatch-and-gate round after every attempt failed.
const ROUND_COST: f64 = 6.0;

/// Entry point for `cargo xtask swarm ...`.
pub(crate) fn run(args: &[String]) -> Result<(), String> {
    let ledger = ledger_path()?;
    match args.first().map(String::as_str) {
        Some("route") => {
            let usage = "usage: swarm route <branch> [--record] [--source name] [--evidence model=s:f]... [--tiers flash=p,pro=p,claude=p,none=p [--strength k]]";
            let branch = args.get(1).filter(|b| !b.starts_with('-')).ok_or(usage)?;
            let record = args.iter().any(|a| a == "--record");
            let evidence = parse_evidence(&args[2..])?;
            let records = read_ledger(&ledger)?;
            let decision = route(&records, branch, &evidence);
            print!("{}", decision.render());
            if record {
                if decision.handoff.is_some() {
                    // No worker prediction was made, so there is nothing to calibrate.
                    println!("not recorded: owner handoff");
                } else {
                    append(&ledger, &decision.ledger_line(now()))?;
                    println!("recorded route in {}", ledger.display());
                }
            }
            Ok(())
        }
        Some("record") => {
            let usage = "usage: swarm record <branch> <model> pass|fail [note...]";
            let branch = args.get(1).ok_or(usage)?;
            let model = args.get(2).ok_or(usage)?;
            let passed = match args.get(3).map(String::as_str) {
                Some("pass") => true,
                Some("fail") => false,
                _ => return Err(usage.to_string()),
            };
            policy(model)?;
            let note = args[4..].join(" ");
            append(&ledger, &outcome_line(now(), branch, model, passed, &note))?;
            println!(
                "recorded {model} {} on {branch}",
                if passed { "pass" } else { "fail" }
            );
            Ok(())
        }
        Some("calibrate") => {
            print!("{}", calibrate(&read_ledger(&ledger)?).render());
            Ok(())
        }
        _ => Err("usage: swarm route|record|calibrate (RFC-0011)".to_string()),
    }
}

/// A Beta(alpha, beta) belief over a success rate.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Beta {
    alpha: f64,
    beta: f64,
}

impl Beta {
    fn from_mean(mean: f64, strength: f64) -> Self {
        Self {
            alpha: mean * strength,
            beta: (1.0 - mean) * strength,
        }
    }

    fn mean(self) -> f64 {
        self.alpha / (self.alpha + self.beta)
    }

    fn add(self, successes: f64, failures: f64) -> Self {
        Self {
            alpha: self.alpha + successes,
            beta: self.beta + failures,
        }
    }

    /// `E[(1 - p)^n]` under this belief: the chance that `n` attempts sharing one unknown
    /// rate all fail. Larger than `(1 - mean)^n` because the attempts are correlated.
    fn all_fail(self, n: u32) -> f64 {
        (0..n)
            .map(|i| {
                let i = f64::from(i);
                (self.beta + i) / (self.alpha + self.beta + i)
            })
            .product()
    }
}

/// One ledger record.
#[derive(Debug, Clone, PartialEq)]
enum Record {
    /// A routing decision: the model chosen, its attempts and its predicted success rate.
    Route {
        ts: u64,
        task: String,
        bucket: String,
        model: String,
        attempts: u32,
        predicted: f64,
        estimator: String,
        /// What the ledger alone predicted (equal to `predicted` without evidence).
        ledger_predicted: f64,
    },
    /// One attempt's outcome.
    Outcome {
        ts: u64,
        task: String,
        bucket: String,
        model: String,
        passed: bool,
        note: String,
    },
}

/// The task a branch belongs to: parallel attempts `<branch>-tryN` share their base branch.
fn task_of(branch: &str) -> &str {
    match branch.rsplit_once("-try") {
        Some((base, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => branch,
    }
}

/// `<area>:<type>` from a `<type>/<area>-<topic>` branch name.
fn bucket_of(branch: &str) -> String {
    let task = task_of(branch);
    let (kind, rest) = task.split_once('/').unwrap_or(("other", task));
    let area = AREAS
        .iter()
        .find(|a| rest == **a || rest.starts_with(&format!("{a}-")))
        .copied()
        .unwrap_or("other");
    format!("{area}:{kind}")
}

fn policy(model: &str) -> Result<ModelPolicy, String> {
    MODELS
        .iter()
        .find(|m| m.name == model)
        .copied()
        .ok_or_else(|| {
            let names: Vec<_> = MODELS.iter().map(|m| m.name).collect();
            format!("unknown model '{model}'; expected one of {names:?}")
        })
}

/// The belief that `model` passes a slice of `task` in `bucket`, from the ledger.
///
/// Three-level pooling, each level's posterior shrunk to a fixed strength to become the next
/// level's prior: the model's prior plus its outcomes in other buckets (strength
/// `POOL_STRENGTH`) → plus its outcomes on other tasks in this bucket (strength
/// `TASK_STRENGTH`) → plus its outcomes on this task. The task level is weak on purpose:
/// difficulty varies far more between slices than between buckets, so a failed attempt on
/// this slice says more about the next attempt than a sibling's failure does.
fn estimate(records: &[Record], model: &ModelPolicy, bucket: &str, task: &str) -> Beta {
    // [other buckets, this bucket's other tasks, this task] × [successes, failures]
    let mut counts = [[0.0f64; 2]; 3];
    for r in records {
        if let Record::Outcome {
            task: t,
            bucket: b,
            model: m,
            passed,
            ..
        } = r
            && m == model.name
        {
            let level = if b != bucket {
                0
            } else if t != task {
                1
            } else {
                2
            };
            counts[level][usize::from(!*passed)] += 1.0;
        }
    }
    let [out, sib, own] = counts;
    let global = Beta::from_mean(model.prior_mean, POOL_STRENGTH).add(out[0], out[1]);
    let bucket = Beta::from_mean(global.mean(), POOL_STRENGTH).add(sib[0], sib[1]);
    Beta::from_mean(bucket.mean(), TASK_STRENGTH).add(own[0], own[1])
}

/// What an external decision model (JEV, ML, an LLM judge) claims about one slice.
#[derive(Debug, Clone, Default, PartialEq)]
struct Evidence {
    /// The decision model's name; calibration is tracked per source.
    source: String,
    /// Per worker model: pseudo-counts of (successes, failures).
    counts: BTreeMap<String, (f64, f64)>,
}

impl Evidence {
    /// The estimator name recorded with a route: `ledger` or `ledger+<source>`.
    fn estimator(&self) -> String {
        if self.counts.is_empty() {
            "ledger".to_string()
        } else {
            format!("ledger+{}", self.source)
        }
    }
}

/// `--source <name>` and `--evidence model=successes:failures` (repeatable).
fn parse_evidence(args: &[String]) -> Result<Evidence, String> {
    let mut ev = Evidence {
        source: "evidence".to_string(),
        counts: BTreeMap::new(),
    };
    let (mut tiers, mut strength) = (None, TIER_STRENGTH);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--source" => {
                let name = it.next().ok_or("--source needs a name")?;
                if name.is_empty()
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                {
                    return Err(format!("bad --source '{name}': use [A-Za-z0-9._-]+"));
                }
                ev.source = name.clone();
            }
            "--evidence" => {
                let spec = it
                    .next()
                    .ok_or("--evidence needs model=successes:failures")?;
                let bad = || format!("bad --evidence '{spec}': expected model=successes:failures");
                let (model, counts) = spec.split_once('=').ok_or_else(bad)?;
                let (s, f) = counts.split_once(':').ok_or_else(bad)?;
                let s: f64 = s.parse().map_err(|_| bad())?;
                let f: f64 = f.parse().map_err(|_| bad())?;
                if !(s >= 0.0 && f >= 0.0 && s.is_finite() && f.is_finite()) {
                    return Err(bad());
                }
                policy(model)?;
                ev.counts.insert(model.to_string(), (s, f));
            }
            "--tiers" => {
                tiers = Some(
                    it.next()
                        .ok_or("--tiers needs flash=p,pro=p,claude=p,none=p")?,
                )
            }
            "--strength" => {
                let k = it.next().ok_or("--strength needs a number")?;
                strength = k
                    .parse()
                    .ok()
                    .filter(|k: &f64| k.is_finite() && *k > 0.0)
                    .ok_or_else(|| format!("bad --strength '{k}': expected a positive number"))?;
            }
            "--record" => {}
            other => {
                return Err(format!(
                    "unknown route argument '{other}' (a typo here would silently change the route)"
                ));
            }
        }
    }
    if let Some(spec) = tiers {
        for (model, counts) in tiers_to_counts(spec, strength)? {
            if ev.counts.insert(model.clone(), counts).is_some() {
                return Err(format!("--tiers and --evidence both give {model}"));
            }
        }
    }
    Ok(ev)
}

/// Turn a distribution over "the cheapest tier that would pass this slice" into pseudo-counts.
///
/// This is the question a System One model such as TypeSafe's Jev answers as a Choice over
/// `flash`, `pro`, `claude` and `none` (RFC-0011 §4). Assuming a stronger tier passes whenever a
/// weaker one does, `P(m passes)` is the cumulative probability up to `m`, and it becomes
/// `strength·p : strength·(1 − p)`. Uses the `probabilities`, never Jev's `confidence`, which
/// measures how peaked the distribution is, not whether the top answer is right.
fn tiers_to_counts(spec: &str, strength: f64) -> Result<BTreeMap<String, (f64, f64)>, String> {
    let bad = |why: &str| format!("bad --tiers '{spec}': {why}");
    let mut probs: BTreeMap<&str, f64> = BTreeMap::new();
    for part in spec.split(',') {
        let (tier, p) = part.split_once('=').ok_or_else(|| bad("expected tier=p"))?;
        let p: f64 = p.parse().map_err(|_| bad("probability is not a number"))?;
        if !(0.0..=1.0).contains(&p) {
            return Err(bad("probability outside [0, 1]"));
        }
        if tier != "none" {
            policy(tier)?;
        }
        if probs.insert(tier, p).is_some() {
            return Err(bad("tier given twice"));
        }
    }
    let total: f64 = probs.values().sum();
    if (total - 1.0).abs() > 0.02 {
        return Err(bad(&format!("probabilities sum to {total:.3}, not 1")));
    }
    let mut cumulative = 0.0;
    let mut out = BTreeMap::new();
    for m in MODELS {
        cumulative += probs.get(m.name).copied().unwrap_or(0.0) / total;
        let p = cumulative.min(1.0);
        out.insert(m.name.to_string(), (strength * p, strength * (1.0 - p)));
    }
    Ok(out)
}

/// One (model, attempts) candidate the router weighed.
#[derive(Debug, Clone)]
struct Candidate {
    model: ModelPolicy,
    attempts: u32,
    /// The belief the decision used: the ledger plus any external evidence.
    belief: Beta,
    /// The ledger's belief alone, recorded so external evidence is judged against it.
    ledger_belief: Beta,
    all_fail: f64,
    cost: f64,
}

/// The routing decision for one slice, with every option it weighed.
#[derive(Debug)]
struct Decision {
    task: String,
    bucket: String,
    estimator: String,
    evidence_note: Option<String>,
    options: Vec<Candidate>,
    /// Why the slice goes back to the owner instead of to a worker, if it does.
    handoff: Option<String>,
}

/// Choose the worker model and attempt count with the lowest expected cost.
///
/// `cost(m, n) = n·(c_m + gate) + (1 − P)·review + P·(round + escalation)`, where `P` is
/// the chance all `n` attempts fail and escalation is the cheapest expected cost among the
/// stronger models (the owner, above Claude). `MODELS` is ordered weakest first, so the
/// ladder is costed from the top down.
fn route(records: &[Record], branch: &str, evidence: &Evidence) -> Decision {
    let task = task_of(branch).to_string();
    let bucket = bucket_of(branch);
    let estimator = evidence.estimator();
    let cal = calibrate(records);
    let trusted = cal.trusted(&estimator);
    let evidence_note = (!evidence.counts.is_empty()).then(|| {
        if trusted {
            format!("evidence from {} at full weight (calibrated)", evidence.source)
        } else {
            format!(
                "evidence from {} capped at {EVIDENCE_CAP} pseudo-observations per model until calibrated ({}/{MIN_CALIBRATION_PAIRS} pairs)",
                evidence.source,
                cal.pairs.get(&estimator).map_or(0, Vec::len)
            )
        }
    });
    let belief = |m: &ModelPolicy, b: Beta| match evidence.counts.get(m.name) {
        Some((s, f)) => {
            let total = s + f;
            let scale = if trusted || total <= EVIDENCE_CAP {
                1.0
            } else {
                EVIDENCE_CAP / total
            };
            b.add(s * scale, f * scale)
        }
        None => b,
    };
    let option = |m: ModelPolicy, attempts: u32, escalation: f64| {
        let ledger_belief = estimate(records, &m, &bucket, &task);
        let belief = belief(&m, ledger_belief);
        let all_fail = belief.all_fail(attempts);
        let cost = f64::from(attempts) * (m.cost + GATE_COST)
            + (1.0 - all_fail) * REVIEW_COST
            + all_fail * (ROUND_COST + escalation);
        Candidate {
            model: m,
            attempts,
            belief,
            ledger_belief,
            all_fail,
            cost,
        }
    };

    let mut options = Vec::new();
    let mut escalation = OWNER_COST;
    for m in MODELS.iter().rev() {
        let max = if m.parallel { MAX_ATTEMPTS } else { 1 };
        let rung: Vec<_> = (1..=max).map(|n| option(*m, n, escalation)).collect();
        escalation = rung.iter().map(|o| o.cost).fold(escalation, f64::min);
        options.extend(rung);
    }
    options.sort_by(|a, b| a.cost.total_cmp(&b.cost));

    // The ladder ends at the owner: the costs above assume a slice Claude failed goes back to
    // the owner, so the router says so instead of recommending another worker.
    let claude_failed = records.iter().any(|r| {
        matches!(r, Record::Outcome { task: t, model: m, passed: false, .. }
            if *t == task && m == "claude")
    });
    let handoff = if claude_failed {
        Some("Claude already failed this task; the worker ladder is exhausted".to_string())
    } else if options[0].cost >= OWNER_COST {
        Some(format!(
            "every worker option costs at least the owner handoff ({OWNER_COST:.1})"
        ))
    } else {
        None
    };

    Decision {
        task,
        bucket,
        estimator,
        evidence_note,
        options,
        handoff,
    }
}

impl Decision {
    /// The cheapest worker candidate. Only a dispatch when [`Decision::handoff`] is `None`.
    fn chosen(&self) -> &Candidate {
        &self.options[0]
    }

    fn render(&self) -> String {
        let c = self.chosen();
        let mut s = String::new();
        let _ = writeln!(
            s,
            "task {}  bucket {}  estimator {}",
            self.task, self.bucket, self.estimator
        );
        let _ = writeln!(s, "  model   n  p(pass)  α      β      p(all fail)  cost");
        for o in &self.options {
            let _ = writeln!(
                s,
                "  {:<7} {}  {:>7.2}  {:>5.1}  {:>5.1}  {:>11.2}  {:>5.1}",
                o.model.name,
                o.attempts,
                o.belief.mean(),
                o.belief.alpha,
                o.belief.beta,
                o.all_fail,
                o.cost
            );
        }
        if let Some(why) = &self.handoff {
            let _ = writeln!(s, "route: hand back to the owner ({why})");
            if let Some(note) = &self.evidence_note {
                let _ = writeln!(s, "{note}");
            }
            let _ = writeln!(s, "dispatch: none; stop and report the slice to the owner");
            return s;
        }
        let _ = writeln!(
            s,
            "route: {} × {} (p(pass) {:.2}, p(all fail) {:.2}, expected cost {:.1})",
            c.attempts,
            c.model.name,
            c.belief.mean(),
            c.all_fail,
            c.cost
        );
        if let Some(note) = &self.evidence_note {
            let _ = writeln!(s, "{note}");
        }
        let _ = writeln!(s, "dispatch: {}", c.model.dispatch);
        if c.attempts > 1 {
            let branches: Vec<String> = std::iter::once(self.task.clone())
                .chain((2..=c.attempts).map(|i| format!("{}-try{i}", self.task)))
                .collect();
            let _ = writeln!(
                s,
                "attempts run on {}; keep the smallest green diff inside the task's files",
                branches.join(", ")
            );
        }
        s
    }

    fn ledger_line(&self, ts: u64) -> String {
        let c = self.chosen();
        format!(
            "{LEDGER_VERSION}\t{ts}\troute\t{}\t{}\t{}\t{}\t{:.4}\t{}\t{:.4}",
            self.task,
            self.bucket,
            c.model.name,
            c.attempts,
            c.belief.mean(),
            self.estimator,
            c.ledger_belief.mean()
        )
    }
}

fn outcome_line(ts: u64, branch: &str, model: &str, passed: bool, note: &str) -> String {
    let note: String = note
        .chars()
        .map(|c| if c == '\t' || c == '\n' { ' ' } else { c })
        .collect();
    format!(
        "{LEDGER_VERSION}\t{ts}\toutcome\t{}\t{}\t{model}\t{}\t{note}",
        task_of(branch),
        bucket_of(branch),
        if passed { "pass" } else { "fail" }
    )
}

fn parse_record(line: &str) -> Option<Record> {
    let f: Vec<&str> = line.split('\t').collect();
    if f.first() != Some(&LEDGER_VERSION) || f.len() < 7 {
        return None;
    }
    let ts = f[1].parse().ok()?;
    let (task, bucket, model) = (f[3].to_string(), f[4].to_string(), f[5].to_string());
    match f[2] {
        "route" if f.len() >= 10 => Some(Record::Route {
            ts,
            task,
            bucket,
            model,
            attempts: f[6].parse().ok()?,
            predicted: f[7].parse().ok()?,
            estimator: f[8].to_string(),
            ledger_predicted: f[9].parse().ok()?,
        }),
        "outcome" => Some(Record::Outcome {
            ts,
            task,
            bucket,
            model,
            passed: match f[6] {
                "pass" => true,
                "fail" => false,
                _ => return None,
            },
            note: f.get(7).unwrap_or(&"").to_string(),
        }),
        _ => None,
    }
}

/// Calibration of the routing predictions against the outcomes that followed them.
#[derive(Debug, Default)]
struct Calibration {
    /// Per estimator: (prediction, ledger-alone prediction, outcome).
    pairs: BTreeMap<String, Vec<(f64, f64, bool)>>,
    outcomes: usize,
}

/// Join each outcome to the latest route of its task for the same model that precedes it in
/// the ledger. The ledger is append-only, so position is the order of events; timestamps have
/// one-second resolution and cannot order a route recorded in the same second as an outcome.
fn calibrate(records: &[Record]) -> Calibration {
    let mut cal = Calibration::default();
    for (i, r) in records.iter().enumerate() {
        let Record::Outcome {
            task,
            model,
            passed,
            ..
        } = r
        else {
            continue;
        };
        cal.outcomes += 1;
        let route = records[..i].iter().rev().find_map(|q| match q {
            Record::Route {
                task: rt,
                model: rm,
                predicted,
                estimator,
                ledger_predicted,
                ..
            } if rt == task && rm == model => {
                Some((*predicted, *ledger_predicted, estimator.clone()))
            }
            _ => None,
        });
        if let Some((p, pl, est)) = route {
            cal.pairs.entry(est).or_default().push((p, pl, *passed));
        }
    }
    cal
}

/// Brier scores of the predictions, of the ledger alone, and of always predicting the
/// observed pass rate.
#[derive(Debug)]
struct Score {
    base: f64,
    brier: f64,
    ledger_brier: f64,
    baseline: f64,
    trusted: bool,
}

/// Trusted means: enough pairs, a Brier score below the base-rate predictor's, and, when
/// external evidence was used, below the ledger alone's on the same slices.
fn score(estimator: &str, pairs: &[(f64, f64, bool)]) -> Score {
    let n = pairs.len().max(1) as f64;
    let y = |b: bool| f64::from(u8::from(b));
    let mean = |f: &dyn Fn(&(f64, f64, bool)) -> f64| pairs.iter().map(f).sum::<f64>() / n;
    let base = mean(&|&(_, _, o)| y(o));
    let brier = mean(&|&(p, _, o)| (p - y(o)).powi(2));
    let ledger_brier = mean(&|&(_, pl, o)| (pl - y(o)).powi(2));
    let baseline = mean(&|&(_, _, o)| (base - y(o)).powi(2));
    Score {
        base,
        brier,
        ledger_brier,
        baseline,
        trusted: pairs.len() >= MIN_CALIBRATION_PAIRS
            && brier < baseline
            && (estimator == "ledger" || brier < ledger_brier),
    }
}

impl Calibration {
    /// Whether `estimator`'s predictions have earned trust (see [`score`]).
    fn trusted(&self, estimator: &str) -> bool {
        self.pairs
            .get(estimator)
            .is_some_and(|p| score(estimator, p).trusted)
    }

    fn render(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "{} outcomes recorded", self.outcomes);
        if self.pairs.is_empty() {
            let _ = writeln!(
                s,
                "no outcome follows a recorded route yet (route with --record)"
            );
        }
        for (est, pairs) in &self.pairs {
            let Score {
                base,
                brier,
                ledger_brier,
                baseline,
                trusted,
            } = score(est, pairs);
            let _ = writeln!(
                s,
                "{est}: {} pairs, pass rate {base:.2}, Brier {brier:.3} vs ledger-alone {ledger_brier:.3} vs base-rate {baseline:.3} → {}",
                pairs.len(),
                if trusted {
                    "calibrated"
                } else {
                    "not yet calibrated"
                }
            );
            for bin in 0..5 {
                let lo = f64::from(bin) / 5.0;
                let hi = lo + 0.2;
                let in_bin: Vec<_> = pairs
                    .iter()
                    .filter(|(p, _, _)| *p >= lo && (*p < hi || (bin == 4 && *p <= 1.0)))
                    .collect();
                if in_bin.is_empty() {
                    continue;
                }
                let k = in_bin.len() as f64;
                let pred = in_bin.iter().map(|(p, _, _)| p).sum::<f64>() / k;
                let obs = in_bin.iter().filter(|(_, _, y)| *y).count() as f64 / k;
                let _ = writeln!(
                    s,
                    "  [{lo:.1}, {hi:.1}): n {:>3}  predicted {pred:.2}  observed {obs:.2}",
                    in_bin.len()
                );
            }
        }
        s
    }
}

/// `$DSS_SWARM_LEDGER`, else `.claude/swarm-ledger.tsv` if it already exists (legacy) or
/// `.agents/swarm-ledger.tsv` in the shared root checkout, so every worktree reads and appends one ledger.
fn ledger_path() -> Result<PathBuf, String> {
    if let Some(p) = env::var_os("DSS_SWARM_LEDGER") {
        return Ok(PathBuf::from(p));
    }
    let out = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;
    if !out.status.success() {
        return Err("swarm: not inside a git checkout; set DSS_SWARM_LEDGER".to_string());
    }
    let common = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    let root = common
        .parent()
        .ok_or("swarm: git common dir has no parent")?;
    let legacy = root.join(".claude").join("swarm-ledger.tsv");
    if legacy.exists() {
        return Ok(legacy);
    }
    Ok(root.join(".agents").join("swarm-ledger.tsv"))
}

fn read_ledger(path: &Path) -> Result<Vec<Record>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text.lines().filter_map(parse_record).collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("failed to read {}: {e}", path.display())),
    }
}

/// Append one line. A single `write_all` of a short line to an `O_APPEND` file keeps
/// concurrent appends from interleaving.
fn append(path: &Path, line: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
    }
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    f.write_all(format!("{line}\n").as_bytes())
        .map_err(|e| format!("failed to append to {}: {e}", path.display()))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(ts: u64, branch: &str, model: &str, passed: bool) -> Record {
        parse_record(&outcome_line(ts, branch, model, passed, ""))
            .unwrap_or_else(|| panic!("unparsable outcome"))
    }

    fn flash() -> ModelPolicy {
        MODELS[0]
    }

    #[test]
    fn branches_map_to_tasks_and_buckets() {
        assert_eq!(
            task_of("feat/uo-net-backpressure-try3"),
            "feat/uo-net-backpressure"
        );
        assert_eq!(task_of("feat/uo-net-retry"), "feat/uo-net-retry");
        assert_eq!(task_of("feat/uo-net-try"), "feat/uo-net-try");
        assert_eq!(bucket_of("feat/uo-net-backpressure-try2"), "uo-net:feat");
        assert_eq!(bucket_of("fix/uo-protocol-gump"), "uo-protocol:fix");
        assert_eq!(bucket_of("docs/agents-guard-list"), "agents:docs");
        assert_eq!(bucket_of("feat/uo-dbx-thing"), "other:feat");
        assert_eq!(bucket_of("scratch"), "other:other");
    }

    #[test]
    fn all_fail_is_exact_for_the_uniform_prior_and_exceeds_independence() {
        let uniform = Beta {
            alpha: 1.0,
            beta: 1.0,
        };
        for n in 1..=4 {
            assert!((uniform.all_fail(n) - 1.0 / f64::from(n + 1)).abs() < 1e-12);
            assert!(uniform.all_fail(n) >= 0.5f64.powi(n as i32));
        }
        assert_eq!(uniform.all_fail(0), 1.0);
    }

    #[test]
    fn estimate_pools_three_levels_and_weights_this_task_most() {
        let cold = estimate(&[], &flash(), "uo-net:feat", "feat/uo-net-x");
        assert_eq!(
            cold,
            Beta {
                alpha: 1.0,
                beta: 1.0
            }
        );

        // Strong passes elsewhere raise the prior here, but only to TASK_STRENGTH weight.
        let elsewhere: Vec<_> = (0..20)
            .map(|i| outcome(i, "fix/uo-types-y", "flash", true))
            .collect();
        let pooled = estimate(&elsewhere, &flash(), "uo-net:feat", "feat/uo-net-x");
        assert!(pooled.mean() > 0.85);
        assert!((pooled.alpha + pooled.beta - TASK_STRENGTH).abs() < 1e-12);

        // A failure on this very task (any attempt) weighs more than a sibling's failure.
        let sibling = estimate(
            &[outcome(1, "feat/uo-net-z", "flash", false)],
            &flash(),
            "uo-net:feat",
            "feat/uo-net-x",
        );
        let same = estimate(
            &[outcome(1, "feat/uo-net-x-try2", "flash", false)],
            &flash(),
            "uo-net:feat",
            "feat/uo-net-x",
        );
        assert!(same.mean() < sibling.mean());
        assert!(same.all_fail(4) > sibling.all_fail(4));

        // Other models' outcomes are ignored.
        let other = estimate(
            &[outcome(1, "feat/uo-net-x", "pro", false)],
            &flash(),
            "uo-net:feat",
            "feat/uo-net-x",
        );
        assert_eq!(other, cold);
    }

    #[test]
    fn cold_start_routes_to_parallel_flash_and_failures_escalate() {
        let none = Evidence::default();
        let cold = route(&[], "feat/uo-net-x", &none);
        assert_eq!(cold.chosen().model.name, "flash");
        assert_eq!(cold.chosen().attempts, 3);
        assert!(
            cold.render()
                .contains("attempts run on feat/uo-net-x, feat/uo-net-x-try2, feat/uo-net-x-try3;")
        );

        // A bucket where flash keeps failing moves the slice to a stronger model.
        let mut hist: Vec<_> = (0..12)
            .map(|i| outcome(i, &format!("feat/uo-net-t{i}"), "flash", false))
            .collect();
        let r = route(&hist, "feat/uo-net-x", &none);
        assert_ne!(r.chosen().model.name, "flash");

        // Bucket failures alone keep a cheap flash gamble worth it (flash costs 1/25 of
        // Claude); failures on this very task then tip the ladder up to Claude.
        hist.extend((0..12).map(|i| outcome(100 + i, &format!("feat/uo-net-t{i}"), "pro", false)));
        assert_eq!(
            route(&hist, "feat/uo-net-x", &none).chosen().model.name,
            "flash"
        );
        hist.extend((0..4).map(|i| {
            outcome(
                200 + i,
                &format!("feat/uo-net-x-try{}", i + 1),
                "flash",
                false,
            )
        }));
        hist.extend((0..3).map(|i| {
            outcome(
                300 + i,
                &format!("feat/uo-net-x-try{}", i + 1),
                "pro",
                false,
            )
        }));
        assert_eq!(
            route(&hist, "feat/uo-net-x", &none).chosen().model.name,
            "claude"
        );
    }

    fn evidence(source: &str, model: &str, s: f64, f: f64) -> Evidence {
        Evidence {
            source: source.to_string(),
            counts: BTreeMap::from([(model.to_string(), (s, f))]),
        }
    }

    fn route_line(ts: u64, task: &str, model: &str, p: f64, est: &str) -> Record {
        parse_record(&format!(
            "v1\t{ts}\troute\t{task}\t{}\t{model}\t1\t{p}\t{est}\t0.5",
            bucket_of(task)
        ))
        .unwrap_or_else(|| panic!("route"))
    }

    #[test]
    fn uncalibrated_evidence_is_capped_and_calibrated_evidence_cuts_attempts() {
        let none = Evidence::default();
        let base = route(&[], "feat/uo-net-x", &none);
        assert!(base.chosen().attempts > 1);
        assert!(base.evidence_note.is_none());

        // A new decision model claiming certainty moves the belief by EVIDENCE_CAP only.
        let sure = evidence("jev", "flash", 40.0, 0.0);
        let capped = route(&[], "feat/uo-net-x", &sure);
        assert_eq!(capped.estimator, "ledger+jev");
        let flash_alpha = capped
            .options
            .iter()
            .find(|o| o.model.name == "flash")
            .map(|o| o.belief.alpha);
        assert_eq!(flash_alpha, Some(1.0 + EVIDENCE_CAP));
        assert!(capped.render().contains("capped at 2 pseudo-observations"));

        // After 30 sharp, correct predictions it is calibrated and trusted at full weight.
        let mut hist = Vec::new();
        for i in 0..30u64 {
            let task = format!("feat/uo-types-t{i}");
            let pass = i % 3 != 0;
            hist.push(route_line(
                2 * i,
                &task,
                "flash",
                if pass { 0.95 } else { 0.05 },
                "ledger+jev",
            ));
            hist.push(outcome(2 * i + 1, &task, "flash", pass));
        }
        assert!(calibrate(&hist).trusted("ledger+jev"));

        // The same predictions are not trusted when the ledger alone was already as sharp.
        let echo: Vec<_> = hist
            .iter()
            .cloned()
            .map(|mut r| {
                if let Record::Route {
                    predicted,
                    ledger_predicted,
                    ..
                } = &mut r
                {
                    *ledger_predicted = *predicted;
                }
                r
            })
            .collect();
        assert!(!calibrate(&echo).trusted("ledger+jev"));
        let trusted = route(&hist, "feat/uo-net-x", &sure);
        assert_eq!(trusted.chosen().model.name, "flash");
        assert_eq!(trusted.chosen().attempts, 1);
        assert!(trusted.render().contains("full weight"));
    }

    #[test]
    fn tier_distribution_becomes_cumulative_pseudo_counts() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let ev = parse_evidence(&args(&[
            "--source",
            "jev-1.14.0",
            "--tiers",
            "flash=0.5,pro=0.25,claude=0.15,none=0.1",
            "--strength",
            "10",
        ]))
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ev.source, "jev-1.14.0");
        let close = |m: &str, s: f64| {
            let (a, b) = ev.counts.get(m).copied().unwrap_or((-1.0, -1.0));
            (a - s).abs() < 1e-9 && (a + b - 10.0).abs() < 1e-9
        };
        assert!(close("flash", 5.0));
        assert!(close("pro", 7.5));
        assert!(close("claude", 9.0));

        // Missing tiers count as 0; bad distributions and double sources are refused.
        let ok = tiers_to_counts("pro=1", 2.0).unwrap_or_default();
        assert_eq!(ok.get("flash"), Some(&(0.0, 2.0)));
        assert_eq!(ok.get("claude"), Some(&(2.0, 0.0)));
        for bad in [
            "flash=0.5",
            "flash=0.5,flash=0.5",
            "gpt=1",
            "flash=1.5,none=-0.5",
            "flash",
        ] {
            assert!(tiers_to_counts(bad, 8.0).is_err(), "{bad}");
        }
        assert!(parse_evidence(&args(&["--tiers", "flash=1", "--evidence", "flash=1:0"])).is_err());
        assert!(parse_evidence(&args(&["--strength", "0"])).is_err());
    }

    #[test]
    fn evidence_parsing_rejects_bad_specs() {
        let ok = parse_evidence(&[
            "--source".into(),
            "jev".into(),
            "--evidence".into(),
            "pro=3:1.5".into(),
        ])
        .unwrap_or_default();
        assert_eq!(ok, evidence("jev", "pro", 3.0, 1.5));
        for bad in [
            "pro",
            "pro=3",
            "pro=a:1",
            "pro=-1:1",
            "pro=NaN:1",
            "gpt=1:1",
        ] {
            assert!(
                parse_evidence(&["--evidence".into(), bad.into()]).is_err(),
                "{bad}"
            );
        }
        assert!(parse_evidence(&["--evidence".into()]).is_err());
        for typo in ["--recrod", "--evidence=flash=1:0", "stray"] {
            assert!(parse_evidence(&[typo.into()]).is_err(), "{typo}");
        }
        assert!(parse_evidence(&["--record".into()]).is_ok());
        assert!(parse_evidence(&["--source".into(), "a\tb".into()]).is_err());
    }

    #[test]
    fn ledger_lines_round_trip_and_junk_is_skipped() {
        let d = route(&[], "feat/uo-net-x-try2", &Evidence::default());
        let Some(Record::Route {
            task,
            bucket,
            model,
            attempts,
            ..
        }) = parse_record(&d.ledger_line(7))
        else {
            panic!("route line did not parse");
        };
        assert_eq!(
            (task.as_str(), bucket.as_str()),
            ("feat/uo-net-x", "uo-net:feat")
        );
        assert_eq!(model, d.chosen().model.name);
        assert_eq!(attempts, d.chosen().attempts);

        let o = outcome_line(8, "feat/uo-net-x", "flash", false, "red\tgate\nclippy");
        assert_eq!(o.matches('\t').count(), 7);
        assert!(matches!(
            parse_record(&o),
            Some(Record::Outcome { passed: false, .. })
        ));

        for junk in [
            "",
            "v0\t1\troute",
            "v1\tx\toutcome\ta\tb\tflash\tpass",
            "v1\t1\toutcome\ta\tb\tflash\tmaybe",
        ] {
            assert_eq!(parse_record(junk), None, "{junk:?}");
        }
    }

    #[test]
    fn calibration_joins_outcomes_to_earlier_routes_of_the_same_model() {
        let records = vec![
            outcome(1, "feat/uo-net-x", "flash", true), // before any route: unjoined
            route_line(2, "feat/uo-net-x", "flash", 0.3, "ledger"),
            route_line(3, "feat/uo-net-x", "pro", 0.9, "ledger"),
            outcome(4, "feat/uo-net-x-try2", "flash", false),
            outcome(5, "feat/uo-net-x", "pro", true),
        ];
        let cal = calibrate(&records);
        assert_eq!(cal.outcomes, 3);
        assert_eq!(
            cal.pairs.get("ledger"),
            Some(&vec![(0.3, 0.5, false), (0.9, 0.5, true)])
        );
        assert!(cal.render().contains("not yet calibrated"));
    }

    #[test]
    fn calibration_ignores_a_route_recorded_after_the_outcome_in_the_same_second() {
        // `swarm record` then `swarm route --record` within one second share a timestamp.
        let records = vec![
            route_line(10, "feat/uo-net-x", "flash", 0.3, "ledger"),
            outcome(20, "feat/uo-net-x", "flash", false),
            route_line(20, "feat/uo-net-x", "flash", 0.9, "ledger+jev"),
        ];
        let cal = calibrate(&records);
        assert_eq!(cal.pairs.get("ledger"), Some(&vec![(0.3, 0.5, false)]));
        assert_eq!(cal.pairs.get("ledger+jev"), None);

        // With no earlier route, the same-second later route is not joined either.
        let cal = calibrate(&records[1..]);
        assert!(cal.pairs.is_empty());
    }

    #[test]
    fn a_failed_claude_attempt_hands_the_slice_to_the_owner() {
        let none = Evidence::default();
        let open = route(&[], "feat/uo-net-x", &none);
        assert!(open.handoff.is_none());

        let failed = [outcome(1, "feat/uo-net-x", "claude", false)];
        let d = route(&failed, "feat/uo-net-x-try2", &none);
        assert!(d.handoff.is_some());
        let text = d.render();
        assert!(text.contains("route: hand back to the owner"));
        assert!(!text.contains("dispatch: DEEPSEEK"));

        // Another task in the bucket is unaffected.
        assert!(route(&failed, "feat/uo-net-y", &none).handoff.is_none());
    }

    #[test]
    fn render_lists_every_candidate() {
        let d = route(&[], "feat/uo-net-x", &Evidence::default());
        let expected: usize = MODELS
            .iter()
            .map(|m| if m.parallel { MAX_ATTEMPTS as usize } else { 1 })
            .sum();
        assert_eq!(d.options.len(), expected);
        let text = d.render();
        let rows = text
            .lines()
            .filter(|l| MODELS.iter().any(|m| l.trim_start().starts_with(m.name)))
            .count();
        assert_eq!(rows, expected);
        assert!(text.lines().any(|l| l.trim_start().starts_with("claude")));
    }

    #[test]
    fn ledger_appends_and_reads_back_under_temp_dir() {
        let path = env::temp_dir().join(format!("dss-swarm-ledger-{}.tsv", std::process::id()));
        let _ = fs::remove_file(&path);
        assert!(read_ledger(&path).unwrap_or_default().is_empty());
        append(
            &path,
            &outcome_line(1, "feat/uo-net-x", "flash", true, "ok"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        append(&path, "garbage").unwrap_or_else(|e| panic!("{e}"));
        append(&path, &outcome_line(2, "feat/uo-net-x", "pro", false, ""))
            .unwrap_or_else(|e| panic!("{e}"));
        let records = read_ledger(&path).unwrap_or_default();
        let _ = fs::remove_file(&path);
        assert_eq!(records.len(), 2);
    }
}
