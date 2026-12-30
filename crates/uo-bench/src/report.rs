//! A run's results (RFC-0022 §4): one JSON file of flat, named metrics per run.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use uo_world::{Histogram, LifeMetrics, ShardMetrics};

use crate::bot::BotStats;
use crate::procstat::ProcSample;

/// Version of the report format; bumped when a metric changes meaning.
pub const REPORT_SCHEMA: u32 = 1;

/// Which way a metric should move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Better {
    /// Smaller is better (time, memory, CPU).
    Lower,
    /// Larger is better (throughput).
    Higher,
    /// Neither: a size or a count that only explains the others.
    Neither,
}

/// One measured value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metric {
    /// The value.
    pub value: f64,
    /// Its unit, for people.
    pub unit: String,
    /// Which way is good.
    pub better: Better,
}

/// What one run of one scenario against one server binary measured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunReport {
    /// [`REPORT_SCHEMA`].
    pub schema: u32,
    /// What was run, for example `base` or `head`.
    pub label: String,
    /// Scenario name.
    pub scenario: String,
    /// Bots the scenario asked for.
    pub bots_planned: u32,
    /// Bots that entered the world.
    pub bots_in_world: u32,
    /// Wall-clock seconds measured.
    pub measured_s: f64,
    /// When the measured window started, in milliseconds since the Unix epoch.
    pub started_unix_ms: u64,
    /// The metrics, by dotted name (`proc.*`, `shard.*`, `bots.*`).
    pub metrics: BTreeMap<String, Metric>,
    /// Anything a reader should know: missing sources, failed bots.
    pub notes: Vec<String>,
    /// Why the run did not carry the full load (bots that never got home or dropped out),
    /// if it did not. `compare` leaves such runs out: less load can look faster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incomplete: Option<String>,
    /// Whether the scenario was not played at all: the server refused its config, or too few
    /// bots did what the scenario is for. `incomplete` says why.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unplayed: bool,
}

impl RunReport {
    /// Reads a report written by `uo-bench run`.
    ///
    /// # Errors
    /// The file cannot be read or is not a report.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("reading {}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Writes the report as pretty JSON.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text + "\n").map_err(|e| format!("writing {}: {e}", path.display()))
    }
}

/// Collects metrics under their names.
#[derive(Debug, Default)]
pub struct MetricSet(pub BTreeMap<String, Metric>);

impl MetricSet {
    /// Sets `name`.
    pub fn put(&mut self, name: impl Into<String>, value: f64, unit: &str, better: Better) {
        if value.is_finite() {
            self.0.insert(
                name.into(),
                Metric {
                    value,
                    unit: unit.to_string(),
                    better,
                },
            );
        }
    }

    /// Sets `<name>.p50`, `.p99` and `.max` of a histogram of microseconds, in `unit`
    /// (`us` or `ms`), when it holds any values.
    pub fn put_latency(&mut self, name: &str, histogram: &Histogram, unit: &str) {
        if histogram.count() == 0 {
            return;
        }
        let scale = if unit == "ms" { 1_000.0 } else { 1.0 };
        let mut put = |suffix: &str, micros: Option<u64>| {
            if let Some(micros) = micros {
                self.put(
                    format!("{name}.{suffix}"),
                    as_f64(micros) / scale,
                    unit,
                    Better::Lower,
                );
            }
        };
        put("p50", histogram.quantile(0.50));
        put("p90", histogram.quantile(0.90));
        put("p99", histogram.quantile(0.99));
        put("max", Some(histogram.max()));
    }
}

/// `n` as a float; counts this large stay exact well past any run's size.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn as_f64(n: u64) -> f64 {
    n as f64
}

/// Process metrics from two `/proc` samples `seconds` apart; `rss_peak_kib` is the largest
/// resident size sampled in between.
pub fn put_process(
    set: &mut MetricSet,
    start: &ProcSample,
    end: &ProcSample,
    rss_peak_kib: u64,
    seconds: f64,
    ticks_per_second: u64,
) {
    let cpu_pct = |ticks: u64| as_f64(ticks) / as_f64(ticks_per_second) / seconds * 100.0;
    set.put(
        "proc.cpu",
        cpu_pct(end.cpu_ticks.saturating_sub(start.cpu_ticks)),
        "% of a core",
        Better::Lower,
    );
    if let (Some(a), Some(b)) = (start.world_cpu_ticks, end.world_cpu_ticks) {
        set.put(
            "proc.world_thread_cpu",
            cpu_pct(b.saturating_sub(a)),
            "% of a core",
            Better::Lower,
        );
    }
    if let (Some(a), Some(b)) = (start.world_ctx_switches, end.world_ctx_switches) {
        set.put(
            "proc.world_thread_ctx_switches",
            as_f64(b.saturating_sub(a)) / seconds,
            "/s",
            Better::Neither,
        );
    }
    let mib = |kib: u64| as_f64(kib) / 1024.0;
    set.put("proc.rss_peak", mib(rss_peak_kib), "MiB", Better::Lower);
    set.put("proc.rss_end", mib(end.rss_kib), "MiB", Better::Lower);
    set.put("proc.rss_hwm", mib(end.hwm_kib), "MiB", Better::Lower);
    set.put("proc.threads", as_f64(end.threads), "", Better::Neither);
    if let (Some(a), Some(b)) = (start.write_bytes, end.write_bytes) {
        set.put(
            "proc.disk_write",
            as_f64(b.saturating_sub(a)) / 1024.0 / seconds,
            "KiB/s",
            Better::Lower,
        );
    }
}

/// Shard metrics over the window from `start` to `end`, two snapshots `seconds` apart.
pub fn put_shard(set: &mut MetricSet, start: &ShardMetrics, end: &ShardMetrics, seconds: f64) {
    let window = end.since(start);
    set.put_latency("shard.tick", &window.tick_us, "us");
    if let Some(mean) = window.tick_us.mean() {
        set.put("shard.tick.mean", mean, "us", Better::Lower);
    }
    set.put(
        "shard.ticks_over_budget",
        as_f64(window.ticks_over_budget),
        "ticks",
        Better::Lower,
    );
    set.put(
        "shard.ticks_skipped",
        as_f64(window.ticks_skipped),
        "ticks",
        Better::Lower,
    );
    let ticks = as_f64(window.ticks_run.max(1));
    for (phase, total) in &window.phases_us {
        set.put(
            format!("shard.phase.{phase}"),
            as_f64(*total) / ticks,
            "us/tick",
            Better::Lower,
        );
    }
    let rate = |n: u64| as_f64(n) / seconds;
    set.put(
        "shard.events",
        rate(window.events_applied),
        "/s",
        Better::Neither,
    );
    set.put(
        "shard.commands",
        rate(window.commands_applied),
        "/s",
        Better::Neither,
    );
    set.put(
        "shard.oplog_entries",
        rate(window.oplog_entries),
        "/s",
        Better::Lower,
    );
    if window.autosaves > 0 {
        set.put_latency("shard.autosave", &window.autosave_us, "ms");
    }
    set.put(
        "shard.players_in_world",
        as_f64(end.players_in_world),
        "",
        Better::Neither,
    );
    let census = &end.census;
    for (name, value) in [
        ("serials", census.serials),
        ("in_grid", census.in_grid),
        ("prefabs", census.prefabs),
        ("creatures", census.creatures),
        ("tables", census.tables),
        ("pair_ids", census.pair_ids),
        ("component_ids", census.component_ids),
    ] {
        set.put(
            format!("shard.census.{name}"),
            as_f64(value),
            "",
            Better::Neither,
        );
    }
}

/// Who was up and fighting over the window, from every snapshot written in it (one a second),
/// and how many creatures fought on average. Nothing from a server that does not tell.
pub fn put_life(set: &mut MetricSet, lives: &[LifeMetrics]) -> Option<f64> {
    if lives.is_empty() {
        return None;
    }
    let mut put = |name: &str, of: fn(&LifeMetrics) -> u64| {
        let counts = || lives.iter().map(of);
        let mean = as_f64(counts().sum()) / as_f64(lives.len() as u64);
        let least = as_f64(counts().min().unwrap_or(0));
        set.put(format!("shard.life.{name}.mean"), mean, "", Better::Neither);
        set.put(format!("shard.life.{name}.min"), least, "", Better::Neither);
        mean
    };
    put("creatures_awake", |life| life.creatures_awake);
    put("players_fighting", |life| life.players_fighting);
    put("players_down", |life| life.players_down);
    Some(put("creatures_fighting", |life| life.creatures_fighting))
}

/// How the bots went through the Labyrinth's portals, for a scenario that has them do it.
pub fn put_crossings(set: &mut MetricSet, stats: &BotStats) {
    for (name, value) in [
        ("bots.crossings.blue", stats.blue_crossings),
        ("bots.crossings.red", stats.red_crossings),
        ("bots.expulsions", stats.expulsions),
    ] {
        set.put(name, as_f64(value), "", Better::Neither);
    }
    set.put_latency("bots.crossing", &stats.crossing_us, "ms");
}

/// Bot metrics: what the simulated players saw over `seconds`.
pub fn put_bots(set: &mut MetricSet, stats: &BotStats, seconds: f64) {
    set.put_latency("bots.move_rtt", &stats.move_rtt_us, "ms");
    set.put_latency("bots.ping_rtt", &stats.ping_rtt_us, "ms");
    set.put_latency("bots.speech_rtt", &stats.speech_rtt_us, "ms");
    set.put_latency("bots.login", &stats.login_us, "ms");
    let bots = as_f64(u64::from(stats.bots.max(1)));
    set.put(
        "bots.moves",
        as_f64(stats.moves_sent) / seconds,
        "/s",
        Better::Neither,
    );
    set.put(
        "bots.moves_accepted",
        as_f64(stats.moves_accepted),
        "",
        Better::Higher,
    );
    set.put(
        "bots.move_rejects",
        as_f64(stats.move_rejects),
        "",
        Better::Lower,
    );
    set.put(
        "bots.move_stalls",
        as_f64(stats.move_stalls),
        "",
        Better::Lower,
    );
    set.put(
        "bots.disconnects",
        as_f64(stats.disconnects),
        "",
        Better::Lower,
    );
    set.put(
        "bots.rx_bytes_per_bot",
        as_f64(stats.rx_bytes) / 1024.0 / seconds / bots,
        "KiB/s",
        Better::Lower,
    );
    set.put(
        "bots.rx_packets_per_bot",
        as_f64(stats.rx_packet_total()) / seconds / bots,
        "/s",
        Better::Neither,
    );
    for (id, n) in &stats.rx_packets {
        set.put(
            format!("bots.rx_by_id.0x{id:02X}"),
            as_f64(*n) / seconds / bots,
            "/s per bot",
            Better::Neither,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_round_trip_through_json() -> Result<(), String> {
        let mut set = MetricSet::default();
        set.put("proc.cpu", 12.5, "% of a core", Better::Lower);
        set.put("skipped", f64::NAN, "", Better::Lower);
        let report = RunReport {
            schema: REPORT_SCHEMA,
            label: "base".to_string(),
            scenario: "smoke".to_string(),
            bots_planned: 5,
            bots_in_world: 5,
            measured_s: 8.0,
            started_unix_ms: 1,
            metrics: set.0,
            notes: vec![],
            incomplete: None,
            unplayed: false,
        };
        assert_eq!(report.metrics.len(), 1);
        let text = serde_json::to_string(&report).map_err(|e| e.to_string())?;
        assert!(text.contains("\"better\":\"lower\""));
        let back: RunReport = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        assert_eq!(back, report);
        Ok(())
    }

    #[test]
    fn latency_histograms_become_quantiles() {
        let mut h = Histogram::default();
        for v in 1..=1_000u64 {
            h.record(v * 1_000);
        }
        let mut set = MetricSet::default();
        set.put_latency("bots.move_rtt", &h, "ms");
        let p50 = set.0.get("bots.move_rtt.p50").map_or(0.0, |m| m.value);
        assert!((450.0..=550.0).contains(&p50), "p50 {p50}");
        assert_eq!(
            set.0.get("bots.move_rtt.max").map(|m| m.value),
            Some(1_000.0)
        );
        set.put_latency("empty", &Histogram::default(), "ms");
        assert!(!set.0.contains_key("empty.p50"));
    }
}
