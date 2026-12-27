//! Compares the runs of two revisions (RFC-0022 §5) and writes the Markdown report.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::report::{Better, RunReport};

/// How to compare.
#[derive(Debug, Clone)]
pub struct CompareOptions {
    /// Smallest change, in percent of the base median, that is flagged.
    pub threshold_pct: f64,
    /// What the base side is called in the report (a revision, a branch).
    pub base_name: String,
    /// What the head side is called.
    pub head_name: String,
}

impl Default for CompareOptions {
    fn default() -> Self {
        Self {
            threshold_pct: 5.0,
            base_name: "base".to_string(),
            head_name: "head".to_string(),
        }
    }
}

/// What a metric did between the two sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Moved the good way past the threshold, with the runs' ranges apart.
    Better,
    /// Moved the bad way past the threshold, with the runs' ranges apart.
    Worse,
    /// Changed past the threshold, on a metric with no good direction.
    Changed,
    /// Within the threshold, or within the noise between runs.
    Same,
}

/// One metric on both sides.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Metric name.
    pub name: String,
    /// Unit.
    pub unit: String,
    /// Base runs' values.
    pub base: Vec<f64>,
    /// Head runs' values.
    pub head: Vec<f64>,
    /// Head median relative to base median, in percent; `None` when base is 0.
    pub delta_pct: Option<f64>,
    /// The call.
    pub verdict: Verdict,
}

/// The median of `values`, which must not be empty.
fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        f64::midpoint(sorted[mid - 1], sorted[mid])
    } else {
        sorted[mid]
    }
}

fn range(values: &[f64]) -> (f64, f64) {
    values
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| {
            (lo.min(v), hi.max(v))
        })
}

/// Compares one metric's values.
#[must_use]
pub fn judge(
    base: &[f64],
    head: &[f64],
    better: Better,
    threshold_pct: f64,
) -> (Option<f64>, Verdict) {
    if base.is_empty() || head.is_empty() {
        return (None, Verdict::Same);
    }
    let (b, h) = (median(base), median(head));
    let delta_pct = if b.abs() > f64::EPSILON {
        Some((h - b) / b.abs() * 100.0)
    } else if h.abs() > f64::EPSILON {
        None
    } else {
        Some(0.0)
    };
    let big = match delta_pct {
        Some(pct) => pct.abs() > threshold_pct,
        None => h.abs() > f64::EPSILON,
    };
    // With several runs a side, a change only counts when the sides' ranges do not overlap.
    let apart = if base.len() > 1 && head.len() > 1 {
        let (blo, bhi) = range(base);
        let (hlo, hhi) = range(head);
        hlo > bhi || hhi < blo
    } else {
        true
    };
    let verdict = if !big || !apart {
        Verdict::Same
    } else {
        match (better, h > b) {
            (Better::Neither, _) => Verdict::Changed,
            (Better::Lower, true) | (Better::Higher, false) => Verdict::Worse,
            (Better::Lower, false) | (Better::Higher, true) => Verdict::Better,
        }
    };
    (delta_pct, verdict)
}

/// Compares every metric the reports share, scenario by scenario.
#[must_use]
pub fn rows(base: &[&RunReport], head: &[&RunReport], threshold_pct: f64) -> Vec<Row> {
    let names: BTreeSet<&String> = base
        .iter()
        .chain(head)
        .flat_map(|r| r.metrics.keys())
        .collect();
    let mut names: Vec<&String> = names.into_iter().collect();
    names.sort_by_key(|name| (section_rank(name), name.as_str()));
    names
        .into_iter()
        .filter_map(|name| {
            let pick = |side: &[&RunReport]| -> Vec<f64> {
                side.iter()
                    .filter_map(|r| r.metrics.get(name).map(|m| m.value))
                    .collect()
            };
            let metric = base.iter().chain(head).find_map(|r| r.metrics.get(name))?;
            let (b, h) = (pick(base), pick(head));
            let (delta_pct, verdict) = judge(&b, &h, metric.better, threshold_pct);
            Some(Row {
                name: name.clone(),
                unit: metric.unit.clone(),
                base: b,
                head: h,
                delta_pct,
                verdict,
            })
        })
        .collect()
}

/// Process first, then the shard, then what the bots saw.
fn section_rank(name: &str) -> u8 {
    match name.split('.').next() {
        Some("proc") => 0,
        Some("shard") => 1,
        Some("bots") => 2,
        _ => 3,
    }
}

fn number(v: f64) -> String {
    let a = v.abs();
    if a >= 1_000.0 {
        format!("{v:.0}")
    } else if a >= 100.0 {
        format!("{v:.1}")
    } else if a >= 1.0 {
        format!("{v:.2}")
    } else {
        format!("{v:.3}")
    }
}

fn cell(values: &[f64]) -> String {
    match values.len() {
        0 => "—".to_string(),
        1 => number(values[0]),
        _ => {
            let (lo, hi) = range(values);
            format!("{} ({}–{})", number(median(values)), number(lo), number(hi))
        }
    }
}

fn write_table(out: &mut String, rows: &[&Row]) {
    out.push_str("| Metric | Base | Head | Change | |\n|---|---:|---:|---:|---|\n");
    for row in rows {
        let unit = if row.unit.is_empty() {
            String::new()
        } else {
            format!(" ({})", row.unit)
        };
        let delta = match (row.delta_pct, row.base.is_empty() || row.head.is_empty()) {
            (_, true) => "—".to_string(),
            (Some(pct), false) => format!("{pct:+.1}%"),
            (None, false) => "new".to_string(),
        };
        let flag = match row.verdict {
            Verdict::Worse => "🔴 worse",
            Verdict::Better => "🟢 better",
            Verdict::Changed => "changed",
            Verdict::Same => "",
        };
        let _ = writeln!(
            out,
            "| `{}`{unit} | {} | {} | {delta} | {flag} |",
            row.name,
            cell(&row.base),
            cell(&row.head)
        );
    }
}

/// Section a metric is shown in: the main table, or a folded detail.
fn is_detail(name: &str) -> bool {
    name.starts_with("bots.rx_by_id.") || name.starts_with("shard.census.")
}

/// A side's runs of `scenario`, split into those that carried the full load and those that
/// did not (left out: less load can look faster).
fn complete_runs<'a>(
    runs: &'a [RunReport],
    scenario: &str,
) -> (Vec<&'a RunReport>, Vec<&'a RunReport>) {
    runs.iter()
        .filter(|r| r.scenario == scenario)
        .partition(|r| r.incomplete.is_none())
}

/// The Markdown report for every scenario found in the reports.
#[must_use]
pub fn markdown(base: &[RunReport], head: &[RunReport], options: &CompareOptions) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "## Performance: `{}` → `{}`\n",
        options.base_name, options.head_name
    );
    let scenarios: BTreeSet<&str> = base
        .iter()
        .chain(head)
        .map(|r| r.scenario.as_str())
        .collect();
    let mut totals: BTreeMap<&str, usize> = BTreeMap::new();
    for scenario in &scenarios {
        let (b, b_out) = complete_runs(base, scenario);
        let (h, h_out) = complete_runs(head, scenario);
        let all = rows(&b, &h, options.threshold_pct);
        let worse = all.iter().filter(|r| r.verdict == Verdict::Worse).count();
        let better = all.iter().filter(|r| r.verdict == Verdict::Better).count();
        *totals.entry("worse").or_insert(0) += worse;
        *totals.entry("better").or_insert(0) += better;
        let bots = h.first().or(b.first()).map_or(0, |r| r.bots_planned);
        let _ = writeln!(
            out,
            "### `{scenario}`: {worse} worse, {better} better\n\n{} base run(s), {} head run(s), {bots} bots; flagged when the medians differ by more than {}% and the runs' ranges do not overlap.\n",
            b.len(),
            h.len(),
            options.threshold_pct
        );
        for (side, left_out) in [("base", &b_out), ("head", &h_out)] {
            for run in left_out {
                let _ = writeln!(
                    out,
                    "Left out a {side} run that did not carry the full load ({}).\n",
                    run.incomplete.as_deref().unwrap_or_default()
                );
            }
        }
        if b.is_empty() || h.is_empty() {
            out.push_str("No complete run on one side: nothing to compare.\n\n");
        } else if b.len() < 2 || h.len() < 2 {
            out.push_str(
                "With one run on a side, noise between runs is not filtered out: run 3 or more a side before trusting a flag.\n\n",
            );
        }
        let main: Vec<&Row> = all.iter().filter(|r| !is_detail(&r.name)).collect();
        write_table(&mut out, &main);
        let detail: Vec<&Row> = all.iter().filter(|r| is_detail(&r.name)).collect();
        if !detail.is_empty() {
            out.push_str(
                "\n<details><summary>World sizes and packets received by id</summary>\n\n",
            );
            write_table(&mut out, &detail);
            out.push_str("\n</details>\n");
        }
        let notes: BTreeSet<String> = b
            .iter()
            .map(|r| ("base", r))
            .chain(h.iter().map(|r| ("head", r)))
            .flat_map(|(side, r)| r.notes.iter().map(move |n| format!("{side}: {n}")))
            .collect();
        if !notes.is_empty() {
            out.push_str("\nNotes:\n");
            for note in notes {
                let _ = writeln!(out, "- {note}");
            }
        }
        out.push('\n');
    }
    out
}

/// Whether any metric got worse.
#[must_use]
pub fn any_worse(base: &[RunReport], head: &[RunReport], threshold_pct: f64) -> bool {
    let scenarios: BTreeSet<&str> = base.iter().map(|r| r.scenario.as_str()).collect();
    scenarios.into_iter().any(|scenario| {
        let (b, _) = complete_runs(base, scenario);
        let (h, _) = complete_runs(head, scenario);
        rows(&b, &h, threshold_pct)
            .iter()
            .any(|r| r.verdict == Verdict::Worse)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{MetricSet, REPORT_SCHEMA};

    fn report(label: &str, cpu: f64, tables: f64) -> RunReport {
        let mut set = MetricSet::default();
        set.put("proc.cpu", cpu, "% of a core", Better::Lower);
        set.put("shard.census.tables", tables, "", Better::Neither);
        RunReport {
            schema: REPORT_SCHEMA,
            label: label.to_string(),
            scenario: "smoke".to_string(),
            bots_planned: 5,
            bots_in_world: 5,
            measured_s: 8.0,
            started_unix_ms: 0,
            metrics: set.0,
            notes: vec![],
            incomplete: None,
            unplayed: false,
        }
    }

    #[test]
    fn medians_and_ranges() {
        assert!((median(&[3.0, 1.0, 2.0]) - 2.0).abs() < 1e-9);
        assert!((median(&[4.0, 1.0, 2.0, 3.0]) - 2.5).abs() < 1e-9);
        assert_eq!(range(&[3.0, 1.0, 2.0]), (1.0, 3.0));
    }

    #[test]
    fn changes_are_flagged_only_past_threshold_and_noise() {
        // 10% worse, ranges apart: worse.
        assert_eq!(
            judge(&[10.0, 10.2], &[11.0, 11.2], Better::Lower, 5.0).1,
            Verdict::Worse
        );
        // 10% worse but the runs overlap: noise.
        assert_eq!(
            judge(&[9.0, 11.5], &[11.0, 11.2], Better::Lower, 5.0).1,
            Verdict::Same
        );
        // Under the threshold.
        assert_eq!(judge(&[10.0], &[10.3], Better::Lower, 5.0).1, Verdict::Same);
        // Throughput up is better.
        assert_eq!(
            judge(&[10.0], &[12.0], Better::Higher, 5.0).1,
            Verdict::Better
        );
        assert_eq!(
            judge(&[10.0], &[12.0], Better::Neither, 5.0).1,
            Verdict::Changed
        );
        // From zero.
        assert_eq!(
            judge(&[0.0], &[3.0], Better::Lower, 5.0),
            (None, Verdict::Worse)
        );
        assert_eq!(
            judge(&[], &[3.0], Better::Lower, 5.0),
            (None, Verdict::Same)
        );
    }

    #[test]
    fn the_report_shows_every_scenario_and_folds_details() {
        let base = vec![report("base", 10.0, 300.0), report("base", 10.1, 300.0)];
        let head = vec![report("head", 13.0, 280.0), report("head", 13.2, 280.0)];
        let md = markdown(&base, &head, &CompareOptions::default());
        assert!(md.contains("### `smoke`: 1 worse, 0 better"), "{md}");
        assert!(md.contains("| `proc.cpu` (% of a core) | 10.05 (10.00–10.10) | 13.10 (13.00–13.20) | +30.3% | 🔴 worse |"), "{md}");
        assert!(md.contains("<details>"));
        assert!(md.contains("`shard.census.tables`"));
        assert!(any_worse(&base, &head, 5.0));
        assert!(!any_worse(&base, &base, 5.0));
    }

    #[test]
    fn runs_without_the_full_load_are_left_out() {
        let base = vec![report("base", 10.0, 300.0), report("base", 10.1, 300.0)];
        // A head run that measured fewer bots looks cheaper, but is not compared.
        let mut short = report("head", 2.0, 280.0);
        short.incomplete = Some("3 of 5 bots were home, 2 stopped early".to_string());
        let head = vec![report("head", 13.0, 280.0), short];
        let md = markdown(&base, &head, &CompareOptions::default());
        assert!(md.contains("Left out a head run that did not carry the full load (3 of 5 bots were home, 2 stopped early)."), "{md}");
        assert!(md.contains("2 base run(s), 1 head run(s)"), "{md}");
        assert!(!md.contains(" 2.00"), "{md}");
        let all_short = vec![report("head", 2.0, 280.0)]
            .into_iter()
            .map(|mut r| {
                r.incomplete = Some("no".to_string());
                r
            })
            .collect::<Vec<_>>();
        let md = markdown(&base, &all_short, &CompareOptions::default());
        assert!(md.contains("No complete run on one side"), "{md}");
        assert!(!any_worse(&base, &all_short, 5.0));
    }
}
