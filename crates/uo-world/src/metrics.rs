//! What the shard measures about itself (RFC-0022).
//!
//! Measurements are write-only for the simulation: they are taken with wall-clock time and
//! nothing in the world, the commands or the op-log ever reads them, so a replay is unaffected
//! (RFC-0008 §1). The shard loop publishes a [`ShardMetrics`] snapshot every
//! [`PUBLISH_EVERY_TICKS`] ticks and at shutdown ([`crate::boot::ShardHandle::metrics`]).
//!
//! Every counter and histogram is cumulative since boot, so the difference of two snapshots
//! ([`ShardMetrics::since`]) describes exactly the time between them.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use uo_ecsr::WorldCensus;

/// Version of the [`ShardMetrics`] JSON. Bumped only when a field changes meaning; new fields
/// are added with defaults, so an older reader still reads a newer snapshot.
pub const METRICS_SCHEMA: u32 = 1;

/// How often, in ticks, the loop publishes a snapshot (once a second at 20 Hz).
pub const PUBLISH_EVERY_TICKS: u64 = 20;

/// Values below this get a bucket each.
const EXACT_BELOW: u64 = 32;
/// Sub-buckets per power of two above [`EXACT_BELOW`] (`2^SUB_BITS`), about 6 % resolution.
const SUB_BITS: u32 = 4;
const SUB_BUCKETS: usize = 1 << SUB_BITS;
/// `log2(EXACT_BELOW)`: the first power of two split into sub-buckets.
const FIRST_SPLIT_EXP: u32 = 5;
const BUCKETS: usize = EXACT_BELOW as usize + (64 - FIRST_SPLIT_EXP as usize) * SUB_BUCKETS;

/// A cumulative histogram of non-negative integers (microseconds, in the shard).
///
/// Values below 32 are exact; above, each power of two is split into 16 equal buckets, so a
/// quantile is within about 6 % of the true value. Histograms are cheap to record into, can be
/// subtracted ([`Self::since`]) to get the values recorded between two snapshots, and
/// serialize sparsely.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SparseHistogram", into = "SparseHistogram")]
pub struct Histogram {
    counts: Vec<u64>,
    count: u64,
    sum: u64,
    max: u64,
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            counts: vec![0; BUCKETS],
            count: 0,
            sum: 0,
            max: 0,
        }
    }
}

/// Index of the bucket that holds `value`.
fn bucket_of(value: u64) -> usize {
    if value < EXACT_BELOW {
        return usize::try_from(value).unwrap_or(0);
    }
    let exp = 63 - value.leading_zeros(); // >= FIRST_SPLIT_EXP
    let sub = (value >> (exp - SUB_BITS)) & (SUB_BUCKETS as u64 - 1);
    EXACT_BELOW as usize
        + (exp - FIRST_SPLIT_EXP) as usize * SUB_BUCKETS
        + usize::try_from(sub).unwrap_or(0)
}

/// The values a bucket holds, as `[low, high)`.
fn bucket_bounds(index: usize) -> (u64, u64) {
    let index64 = u64::try_from(index).unwrap_or(u64::MAX);
    if index64 < EXACT_BELOW {
        return (index64, index64 + 1);
    }
    let rest = index - EXACT_BELOW as usize;
    let exp = u32::try_from(rest / SUB_BUCKETS).unwrap_or(0) + FIRST_SPLIT_EXP;
    let sub = u64::try_from(rest % SUB_BUCKETS).unwrap_or(0);
    let width = 1u64 << (exp - SUB_BITS);
    let low = (1u64 << exp) + sub * width;
    (low, low.saturating_add(width))
}

impl Histogram {
    /// Records one value.
    pub fn record(&mut self, value: u64) {
        if let Some(slot) = self.counts.get_mut(bucket_of(value)) {
            *slot += 1;
        }
        self.count += 1;
        self.sum = self.sum.saturating_add(value);
        self.max = self.max.max(value);
    }

    /// Records a duration in whole microseconds.
    pub fn record_duration(&mut self, duration: Duration) {
        self.record(u64::try_from(duration.as_micros()).unwrap_or(u64::MAX));
    }

    /// How many values were recorded.
    #[must_use]
    pub const fn count(&self) -> u64 {
        self.count
    }

    /// Sum of the recorded values.
    #[must_use]
    pub const fn sum(&self) -> u64 {
        self.sum
    }

    /// Largest recorded value (for a difference, the top of its highest bucket).
    #[must_use]
    pub const fn max(&self) -> u64 {
        self.max
    }

    /// Mean of the recorded values, or `None` when there are none.
    #[must_use]
    pub fn mean(&self) -> Option<f64> {
        if self.count == 0 {
            None
        } else {
            Some(self.sum as f64 / self.count as f64)
        }
    }

    /// The value below which a fraction `q` (0 to 1) of the recorded values lie: the middle of
    /// the bucket that holds it, never above [`Self::max`]. `None` when nothing was recorded.
    #[must_use]
    pub fn quantile(&self, q: f64) -> Option<u64> {
        if self.count == 0 {
            return None;
        }
        let q = q.clamp(0.0, 1.0);
        // Rank of the wanted value, 1-based: the smallest rank r with r >= q * count.
        let wanted = ((q * self.count as f64).ceil() as u64).clamp(1, self.count);
        let mut seen = 0u64;
        for (index, &n) in self.counts.iter().enumerate() {
            seen += n;
            if seen >= wanted {
                let (low, high) = bucket_bounds(index);
                let mid = low + (high - low - 1) / 2;
                return Some(mid.min(self.max));
            }
        }
        Some(self.max)
    }

    /// The values recorded after `earlier`, a snapshot of this same histogram.
    #[must_use]
    pub fn since(&self, earlier: &Self) -> Self {
        let counts: Vec<u64> = self
            .counts
            .iter()
            .zip(earlier.counts.iter().chain(std::iter::repeat(&0)))
            .map(|(now, then)| now.saturating_sub(*then))
            .collect();
        let max = counts
            .iter()
            .rposition(|&n| n > 0)
            .map_or(0, |top| (bucket_bounds(top).1 - 1).min(self.max));
        Self {
            counts,
            count: self.count.saturating_sub(earlier.count),
            sum: self.sum.saturating_sub(earlier.sum),
            max,
        }
    }

    /// Adds every value of `other` to this histogram.
    pub fn merge(&mut self, other: &Self) {
        for (mine, theirs) in self.counts.iter_mut().zip(&other.counts) {
            *mine += theirs;
        }
        self.count += other.count;
        self.sum = self.sum.saturating_add(other.sum);
        self.max = self.max.max(other.max);
    }
}

/// The JSON form of a [`Histogram`]: only the buckets that hold something.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct SparseHistogram {
    count: u64,
    sum: u64,
    max: u64,
    /// `[bucket index, count]` pairs, by index.
    buckets: Vec<(usize, u64)>,
}

impl From<Histogram> for SparseHistogram {
    fn from(h: Histogram) -> Self {
        Self {
            count: h.count,
            sum: h.sum,
            max: h.max,
            buckets: h
                .counts
                .iter()
                .enumerate()
                .filter(|&(_, &n)| n > 0)
                .map(|(i, &n)| (i, n))
                .collect(),
        }
    }
}

impl From<SparseHistogram> for Histogram {
    fn from(s: SparseHistogram) -> Self {
        let mut h = Self {
            count: s.count,
            sum: s.sum,
            max: s.max,
            ..Self::default()
        };
        for (index, n) in s.buckets {
            if let Some(slot) = h.counts.get_mut(index) {
                *slot = n;
            }
        }
        h
    }
}

/// Sizes of the world when a snapshot was taken (see [`uo_ecsr::WorldCensus`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CensusMetrics {
    /// Entities with a serial (mobiles and items, online or not).
    pub serials: u64,
    /// Entries in the spatial grid.
    pub in_grid: u64,
    /// Named prefabs.
    pub prefabs: u64,
    /// Creatures the shard plays.
    pub creatures: u64,
    /// Flecs archetype tables.
    pub tables: u64,
    /// Flecs pair ids.
    pub pair_ids: u64,
    /// Flecs component ids.
    pub component_ids: u64,
}

impl CensusMetrics {
    fn from_census(census: WorldCensus) -> Self {
        let n = |v: usize| u64::try_from(v).unwrap_or(u64::MAX);
        Self {
            serials: n(census.serials),
            in_grid: n(census.in_grid),
            prefabs: n(census.prefabs),
            creatures: n(census.creatures),
            tables: n(census.tables),
            pair_ids: n(census.pair_ids),
            component_ids: n(census.component_ids),
        }
    }
}

/// Who was up and fighting when a snapshot was taken: a tick's cost follows these, not how many
/// creatures there are, for one no player is near is asleep and costs next to nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LifeMetrics {
    /// Creatures with a player near enough to be played.
    pub creatures_awake: u64,
    /// Creatures with somebody to fight.
    pub creatures_fighting: u64,
    /// Players on their feet with somebody to fight.
    pub players_fighting: u64,
    /// Players who lie knocked out.
    pub players_down: u64,
}

/// What the townsfolk who think decided since boot, and what asking for them took (RFC-0018 §4).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MindMetrics {
    /// Decisions a model made.
    pub by_model: u64,
    /// Decisions utility made, by why no model did.
    pub by_utility: BTreeMap<String, u64>,
    /// Choices that came to nothing: whom they were about had gone.
    pub moot: u64,
    /// Times a provider was asked, answered or not.
    pub calls: u64,
    /// Tokens the providers read.
    pub tokens_read: u64,
    /// Tokens they wrote.
    pub tokens_written: u64,
    /// Ticks from a question to the act a model chose.
    pub ticks_to_act: Histogram,
}

impl MindMetrics {
    fn since(&self, earlier: &Self) -> Self {
        let by_utility = self.by_utility.iter().map(|(why, &count)| {
            let before = earlier.by_utility.get(why).copied().unwrap_or(0);
            (why.clone(), count.saturating_sub(before))
        });
        Self {
            by_model: self.by_model.saturating_sub(earlier.by_model),
            by_utility: by_utility.collect(),
            moot: self.moot.saturating_sub(earlier.moot),
            calls: self.calls.saturating_sub(earlier.calls),
            tokens_read: self.tokens_read.saturating_sub(earlier.tokens_read),
            tokens_written: self.tokens_written.saturating_sub(earlier.tokens_written),
            ticks_to_act: self.ticks_to_act.since(&earlier.ticks_to_act),
        }
    }
}

/// What the shard has measured since boot. Counters and histograms are cumulative; gauges
/// (`sessions`, `players_in_world`, `census`, `life`) are as of the snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShardMetrics {
    /// [`METRICS_SCHEMA`] of the writer.
    pub schema: u32,
    /// Simulation tick when the snapshot was taken.
    pub tick: u64,
    /// The configured tick interval, the budget a tick should stay under.
    pub tick_interval_us: u64,
    /// Ticks run.
    pub ticks_run: u64,
    /// Ticks that took longer than `tick_interval_us`.
    pub ticks_over_budget: u64,
    /// Ticks skipped because the loop fell too far behind (RFC-0008 §1).
    pub ticks_skipped: u64,
    /// Duration of each whole tick.
    pub tick_us: Histogram,
    /// Total time spent in each named phase of `run_tick`.
    pub phases_us: BTreeMap<String, u64>,
    /// Network and password events applied.
    pub events_applied: u64,
    /// Commands applied (accepted or refused).
    pub commands_applied: u64,
    /// Steps that came faster than the player goes, and waited for their tick.
    pub steps_held: u64,
    /// Steps refused because more came at once than any client may leave unanswered.
    pub steps_refused: u64,
    /// Op-log entries handed to the database.
    pub oplog_entries: u64,
    /// Times a cycle of the Labyrinth could not open because its plan was not saved.
    pub cycles_unbound: u64,
    /// Flames put on a screen.
    pub flames_shown: u64,
    /// Flames taken off a screen.
    pub flames_taken_away: u64,
    /// Puffs of smoke shown.
    pub smoke_puffs: u64,
    /// Lines of sight drawn from a player to a flame or a puff.
    pub fire_sight_lines: u64,
    /// Autosaves run.
    pub autosaves: u64,
    /// Duration of each autosave (checkpoint and history compaction); the loop is stopped
    /// meanwhile.
    pub autosave_us: Histogram,
    /// What the townsfolk who think decided.
    pub minds: MindMetrics,
    /// Connections the shard knows.
    pub sessions: u64,
    /// Sessions with a mobile in the world.
    pub players_in_world: u64,
    /// The world's sizes.
    pub census: CensusMetrics,
    /// Who is up and fighting. `None` from a shard older than this field.
    pub life: Option<LifeMetrics>,
}

impl Default for ShardMetrics {
    fn default() -> Self {
        Self {
            schema: METRICS_SCHEMA,
            tick: 0,
            tick_interval_us: 0,
            ticks_run: 0,
            ticks_over_budget: 0,
            ticks_skipped: 0,
            tick_us: Histogram::default(),
            phases_us: BTreeMap::new(),
            events_applied: 0,
            commands_applied: 0,
            steps_held: 0,
            steps_refused: 0,
            oplog_entries: 0,
            cycles_unbound: 0,
            flames_shown: 0,
            flames_taken_away: 0,
            smoke_puffs: 0,
            fire_sight_lines: 0,
            autosaves: 0,
            autosave_us: Histogram::default(),
            minds: MindMetrics::default(),
            sessions: 0,
            players_in_world: 0,
            census: CensusMetrics::default(),
            life: None,
        }
    }
}

impl ShardMetrics {
    /// Fresh metrics for a shard whose ticks should last `tick_interval`.
    #[must_use]
    pub fn new(tick_interval: Duration) -> Self {
        Self {
            tick_interval_us: u64::try_from(tick_interval.as_micros()).unwrap_or(u64::MAX),
            ..Self::default()
        }
    }

    /// Adds the time from `*since` to now to `phase`, and moves `*since` to now, so phases
    /// timed one after the other cover the tick without gaps.
    pub fn lap(&mut self, phase: &'static str, since: &mut Instant) {
        let now = Instant::now();
        let micros =
            u64::try_from(now.saturating_duration_since(*since).as_micros()).unwrap_or(u64::MAX);
        match self.phases_us.get_mut(phase) {
            Some(total) => *total = total.saturating_add(micros),
            None => {
                self.phases_us.insert(phase.to_string(), micros);
            }
        }
        *since = now;
    }

    /// Records a finished tick that started at `start`.
    pub fn finish_tick(&mut self, start: Instant) {
        let took = start.elapsed();
        self.ticks_run += 1;
        self.tick_us.record_duration(took);
        if u64::try_from(took.as_micros()).unwrap_or(u64::MAX) > self.tick_interval_us {
            self.ticks_over_budget += 1;
        }
    }

    /// Sets the gauges from the world and the sessions as they are now.
    pub(crate) fn set_gauges(
        &mut self,
        tick: u64,
        sessions: usize,
        players_in_world: usize,
        census: WorldCensus,
        life: LifeMetrics,
    ) {
        self.tick = tick;
        self.sessions = u64::try_from(sessions).unwrap_or(u64::MAX);
        self.players_in_world = u64::try_from(players_in_world).unwrap_or(u64::MAX);
        self.census = CensusMetrics::from_census(census);
        self.life = Some(life);
    }

    /// What happened between `earlier` (an older snapshot of the same shard) and this one.
    /// Gauges are this snapshot's.
    #[must_use]
    pub fn since(&self, earlier: &Self) -> Self {
        let phases_us = self
            .phases_us
            .iter()
            .map(|(name, &total)| {
                let before = earlier.phases_us.get(name).copied().unwrap_or(0);
                (name.clone(), total.saturating_sub(before))
            })
            .collect();
        Self {
            schema: self.schema,
            tick: self.tick,
            tick_interval_us: self.tick_interval_us,
            ticks_run: self.ticks_run.saturating_sub(earlier.ticks_run),
            ticks_over_budget: self
                .ticks_over_budget
                .saturating_sub(earlier.ticks_over_budget),
            ticks_skipped: self.ticks_skipped.saturating_sub(earlier.ticks_skipped),
            tick_us: self.tick_us.since(&earlier.tick_us),
            phases_us,
            events_applied: self.events_applied.saturating_sub(earlier.events_applied),
            commands_applied: self
                .commands_applied
                .saturating_sub(earlier.commands_applied),
            steps_held: self.steps_held.saturating_sub(earlier.steps_held),
            steps_refused: self.steps_refused.saturating_sub(earlier.steps_refused),
            oplog_entries: self.oplog_entries.saturating_sub(earlier.oplog_entries),
            cycles_unbound: self.cycles_unbound.saturating_sub(earlier.cycles_unbound),
            flames_shown: self.flames_shown.saturating_sub(earlier.flames_shown),
            flames_taken_away: self
                .flames_taken_away
                .saturating_sub(earlier.flames_taken_away),
            smoke_puffs: self.smoke_puffs.saturating_sub(earlier.smoke_puffs),
            fire_sight_lines: self
                .fire_sight_lines
                .saturating_sub(earlier.fire_sight_lines),
            autosaves: self.autosaves.saturating_sub(earlier.autosaves),
            autosave_us: self.autosave_us.since(&earlier.autosave_us),
            minds: self.minds.since(&earlier.minds),
            sessions: self.sessions,
            players_in_world: self.players_in_world,
            census: self.census,
            life: self.life,
        }
    }
}

/// One line of a metrics file (`UO_METRICS_FILE`, written by `uo-server`): a snapshot and
/// the wall-clock time it was written, in milliseconds since the Unix epoch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricsLine {
    /// When the line was written.
    pub unix_ms: u64,
    /// The snapshot.
    pub metrics: ShardMetrics,
}

impl MetricsLine {
    /// A line for `metrics`, stamped with the current time.
    #[must_use]
    pub fn now(metrics: ShardMetrics) -> Self {
        let unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        Self { unix_ms, metrics }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_cover_every_value_in_order() {
        let mut last = 0;
        for value in (0..5000u64).chain([1 << 20, (1 << 20) + 12_345, u64::MAX / 3, u64::MAX]) {
            let index = bucket_of(value);
            assert!(index < BUCKETS, "{value} -> {index}");
            let (low, high) = bucket_bounds(index);
            assert!(low <= value, "{value} below its bucket [{low}, {high})");
            assert!(
                value < high || high == u64::MAX,
                "{value} above [{low}, {high})"
            );
            assert!(index >= last, "buckets go up with the value");
            last = index;
        }
        // Exact below 32, then about 6 % wide.
        assert_eq!(bucket_bounds(bucket_of(31)), (31, 32));
        let (low, high) = bucket_bounds(bucket_of(50_000));
        assert!((high - low) as f64 / low as f64 <= 1.0 / 16.0 + 1e-9);
    }

    #[test]
    fn quantiles_are_close_to_the_true_values() {
        let mut h = Histogram::default();
        assert_eq!(h.quantile(0.5), None);
        for v in 1..=1000u64 {
            h.record(v * 100);
        }
        assert_eq!(h.count(), 1000);
        assert_eq!(h.max(), 100_000);
        for (q, truth) in [(0.5, 50_000.0), (0.95, 95_000.0), (0.99, 99_000.0)] {
            let got = h.quantile(q).unwrap_or(0) as f64;
            assert!((got - truth).abs() / truth < 0.07, "p{q}: {got} vs {truth}");
        }
        let top = h.quantile(1.0).unwrap_or(0);
        assert!((94_000..=100_000).contains(&top), "p100: {top}");
        let mean = h.mean().unwrap_or(0.0);
        assert!((mean - 50_050.0).abs() < 1e-6);
    }

    #[test]
    fn since_keeps_only_the_later_values() {
        let mut h = Histogram::default();
        for _ in 0..100 {
            h.record(10);
        }
        let earlier = h.clone();
        for _ in 0..10 {
            h.record(1000);
        }
        let window = h.since(&earlier);
        assert_eq!(window.count(), 10);
        assert_eq!(window.sum(), 10_000);
        assert!(window.quantile(0.0).unwrap_or(0) >= 960);
        assert!(window.max() <= 1000);
        let mut merged = earlier.clone();
        merged.merge(&window);
        assert_eq!(merged.count(), h.count());
        assert_eq!(merged.sum(), h.sum());
    }

    #[test]
    fn histogram_round_trips_through_sparse_json() {
        let mut h = Histogram::default();
        for v in [0, 3, 31, 32, 1000, 1000, 123_456] {
            h.record(v);
        }
        let json = serde_json::to_string(&h).unwrap_or_default();
        assert!(json.contains("\"buckets\""));
        let back: Histogram = serde_json::from_str(&json).unwrap_or_default();
        assert_eq!(back, h);
    }

    #[test]
    fn metrics_difference_and_unknown_fields() {
        let mut m = ShardMetrics::new(Duration::from_millis(50));
        let start = Instant::now();
        m.finish_tick(start);
        let mut since = start;
        m.lap("events", &mut since);
        m.events_applied = 4;
        let earlier = m.clone();
        m.finish_tick(start);
        m.events_applied = 10;
        (m.steps_held, m.steps_refused) = (3, 1);
        m.phases_us.insert("creatures".to_string(), 7);
        let d = m.since(&earlier);
        assert_eq!(d.ticks_run, 1);
        assert_eq!(d.events_applied, 6);
        assert_eq!((d.steps_held, d.steps_refused), (3, 1));
        assert_eq!(d.phases_us.get("creatures"), Some(&7));
        assert_eq!(d.tick_interval_us, 50_000);

        // A reader keeps working on a snapshot with fields it does not know, or without some.
        let json = r#"{"schema":1,"ticks_run":3,"future_field":[1,2]}"#;
        let parsed: ShardMetrics = serde_json::from_str(json).unwrap_or_default();
        assert_eq!(parsed.ticks_run, 3);
        assert_eq!(parsed.tick_us.count(), 0);
    }
}
