//! `cargo xtask perf`: builds `uo-server` at two revisions and compares them under load
//! with `uo-bench` (RFC-0022 §5).
//!
//! ```text
//! cargo xtask perf --base <rev> [--head <rev>] [--scenario <name|file>]... [--repeat <n>]
//!                  [--threshold <percent>] [--out <dir>] [--fail-on-worse]
//! ```
//!
//! Each revision is built in a temporary detached worktree under `target/perf/worktrees`
//! (removed after the build) with a target directory shared between revisions, and the
//! binary is cached by commit under `target/perf/bin/<sha>`. Without `--head` the head is
//! the working tree, changes included. Runs alternate base/head, then head/base, so drift on
//! the machine falls on both sides. The Markdown report is written to `<out>/report.md`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_SCENARIO: &str = "town";
const DEFAULT_REPEAT: u32 = 3;

#[derive(Debug, PartialEq)]
struct PerfArgs {
    base: String,
    head: Option<String>,
    scenarios: Vec<String>,
    repeat: u32,
    threshold: Option<String>,
    out: Option<PathBuf>,
    fail_on_worse: bool,
}

fn parse(args: &[String]) -> Result<PerfArgs, String> {
    let mut parsed = PerfArgs {
        base: String::new(),
        head: None,
        scenarios: Vec::new(),
        repeat: DEFAULT_REPEAT,
        threshold: None,
        out: None,
        fail_on_worse: false,
    };
    let mut iter = args.iter();
    while let Some(flag) = iter.next() {
        let mut value = || {
            iter.next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "--base" => parsed.base = value()?,
            "--head" => parsed.head = Some(value()?),
            "--scenario" => parsed.scenarios.push(value()?),
            "--repeat" => {
                parsed.repeat = value()?.parse().map_err(|e| format!("--repeat: {e}"))?;
            }
            "--threshold" => parsed.threshold = Some(value()?),
            "--out" => parsed.out = Some(PathBuf::from(value()?)),
            "--fail-on-worse" => parsed.fail_on_worse = true,
            other => return Err(format!("unknown perf flag '{other}'")),
        }
    }
    if parsed.base.is_empty() {
        return Err(
            "usage: cargo xtask perf --base <rev> [--head <rev>] [--scenario <name|file>]... \
             [--repeat <n>] [--threshold <percent>] [--out <dir>] [--fail-on-worse]"
                .to_string(),
        );
    }
    if parsed.repeat == 0 {
        return Err("--repeat must be at least 1".to_string());
    }
    if parsed.scenarios.is_empty() {
        parsed.scenarios.push(DEFAULT_SCENARIO.to_string());
    }
    Ok(parsed)
}

fn capture(root: &Path, program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|e| format!("failed to spawn {program}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "`{program} {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn run(root: &Path, program: &str, args: &[&str]) -> Result<(), String> {
    println!("[perf] $ {program} {}", args.join(" "));
    let status = Command::new(program)
        .current_dir(root)
        .args(args)
        .status()
        .map_err(|e| format!("failed to spawn {program}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "`{program} {}` exited with {status}",
            args.join(" ")
        ))
    }
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    }
    fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| format!("copying {} to {}: {e}", from.display(), to.display()))
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// One side of the comparison: what to call it and the server binary to run.
#[derive(Debug)]
struct Side {
    name: String,
    server: PathBuf,
}

/// Builds `uo-server` at commit `rev` (cached by commit).
fn build_revision(root: &Path, rev: &str) -> Result<Side, String> {
    let sha = capture(
        root,
        "git",
        &["rev-parse", "--verify", &format!("{rev}^{{commit}}")],
    )?;
    let short = sha.get(..10).unwrap_or(&sha).to_string();
    let name = if rev.starts_with(&short) || sha.starts_with(rev) {
        short.clone()
    } else {
        format!("{rev} ({short})")
    };
    let perf = root.join("target/perf");
    let cached = perf.join("bin").join(&sha).join(exe("uo-server"));
    if cached.exists() {
        println!("[perf] {name}: using cached {}", cached.display());
        return Ok(Side {
            name,
            server: cached,
        });
    }
    let worktree = perf.join("worktrees").join(&sha);
    let target_dir = perf.join("target");
    let worktree_str = worktree.to_string_lossy().to_string();
    let _ = capture(
        root,
        "git",
        &["worktree", "remove", "--force", &worktree_str],
    );
    run(
        root,
        "git",
        &["worktree", "add", "--detach", &worktree_str, &sha],
    )?;
    let built = run(
        &worktree,
        "cargo",
        &[
            "build",
            "--release",
            "-p",
            "uo-server",
            "--target-dir",
            &target_dir.to_string_lossy(),
        ],
    )
    .and_then(|()| copy(&target_dir.join("release").join(exe("uo-server")), &cached));
    // Remove the worktree whatever happened: a linked worktree left behind blocks branch
    // switches in the shared checkout (.claude/hooks/guard-git.sh).
    let removed = run(
        root,
        "git",
        &["worktree", "remove", "--force", &worktree_str],
    );
    built?;
    removed?;
    Ok(Side {
        name,
        server: cached,
    })
}

/// Builds `uo-server` from the working tree, changes included.
fn build_working_tree(root: &Path, stamp: u64) -> Result<Side, String> {
    run(root, "cargo", &["build", "--release", "-p", "uo-server"])?;
    let short = capture(root, "git", &["rev-parse", "--short=10", "HEAD"])?;
    let dirty = !capture(root, "git", &["status", "--porcelain"])?.is_empty();
    let name = if dirty {
        format!("working tree ({short} + changes)")
    } else {
        format!("working tree ({short})")
    };
    let server = root
        .join("target/perf/bin")
        .join(format!("worktree-{stamp}"))
        .join(exe("uo-server"));
    copy(&root.join("target/release").join(exe("uo-server")), &server)?;
    Ok(Side { name, server })
}

fn scenario_path(root: &Path, scenario: &str) -> Result<PathBuf, String> {
    let as_path = PathBuf::from(scenario);
    if as_path.is_file() {
        return Ok(as_path);
    }
    let bundled = root
        .join("crates/uo-bench/scenarios")
        .join(format!("{scenario}.toml"));
    if bundled.is_file() {
        Ok(bundled)
    } else {
        Err(format!(
            "no scenario '{scenario}' (neither a file nor crates/uo-bench/scenarios/{scenario}.toml)"
        ))
    }
}

/// Runs `cargo xtask perf`.
pub(crate) fn run_perf(root: &Path, args: &[String]) -> Result<(), String> {
    let args = parse(args)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let scenarios = args
        .scenarios
        .iter()
        .map(|s| scenario_path(root, s))
        .collect::<Result<Vec<_>, _>>()?;
    let out = args
        .out
        .clone()
        .unwrap_or_else(|| root.join("target/perf/runs").join(stamp.to_string()));
    fs::create_dir_all(&out).map_err(|e| format!("creating {}: {e}", out.display()))?;

    let base = build_revision(root, &args.base)?;
    let head = match &args.head {
        Some(rev) => build_revision(root, rev)?,
        None => build_working_tree(root, stamp)?,
    };
    run(root, "cargo", &["build", "--release", "-p", "uo-bench"])?;
    let bench = root.join("target/release").join(exe("uo-bench"));
    let bench_copy = out.join(exe("uo-bench"));
    copy(&bench, &bench_copy)?;

    let (mut base_reports, mut head_reports) = (Vec::new(), Vec::new());
    for scenario in &scenarios {
        let stem = scenario.file_stem().map_or_else(
            || "scenario".to_string(),
            |s| s.to_string_lossy().to_string(),
        );
        for i in 0..args.repeat {
            let order = if i % 2 == 0 {
                [("base", &base), ("head", &head)]
            } else {
                [("head", &head), ("base", &base)]
            };
            for (label, side) in order {
                let report = out.join(format!("{stem}-{label}-{i}.json"));
                println!(
                    "[perf] {stem} run {}/{} on {label} ({})",
                    i + 1,
                    args.repeat,
                    side.name
                );
                run(
                    root,
                    &bench_copy.to_string_lossy(),
                    &[
                        "run",
                        "--server",
                        &side.server.to_string_lossy(),
                        "--scenario",
                        &scenario.to_string_lossy(),
                        "--label",
                        label,
                        "--out",
                        &report.to_string_lossy(),
                    ],
                )?;
                if label == "base" {
                    base_reports.push(report);
                } else {
                    head_reports.push(report);
                }
            }
        }
    }

    let report_md = out.join("report.md");
    let mut compare: Vec<String> = vec!["compare".to_string(), "--base".to_string()];
    compare.extend(base_reports.iter().map(|p| p.to_string_lossy().to_string()));
    compare.push("--head".to_string());
    compare.extend(head_reports.iter().map(|p| p.to_string_lossy().to_string()));
    compare.extend([
        "--base-name".to_string(),
        base.name.clone(),
        "--head-name".to_string(),
        head.name.clone(),
        "--out".to_string(),
        report_md.to_string_lossy().to_string(),
    ]);
    if let Some(threshold) = &args.threshold {
        compare.extend(["--threshold".to_string(), threshold.clone()]);
    }
    if args.fail_on_worse {
        compare.push("--fail-on-worse".to_string());
    }
    let compare_args: Vec<&str> = compare.iter().map(String::as_str).collect();
    let compared = run(root, &bench_copy.to_string_lossy(), &compare_args);
    if let Ok(md) = fs::read_to_string(&report_md) {
        println!("\n{md}");
        println!("[perf] report and run files in {}", out.display());
    }
    compared.map_err(|e| format!("{e} (a metric got worse; see the report)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn perf_needs_a_base_and_defaults_the_rest() -> Result<(), String> {
        assert!(parse(&strings(&[])).is_err());
        assert!(parse(&strings(&["--base", "main", "--repeat", "0"])).is_err());
        assert!(parse(&strings(&["--base", "main", "--bogus"])).is_err());
        let args = parse(&strings(&["--base", "main"]))?;
        assert_eq!(args.head, None);
        assert_eq!(args.scenarios, vec![DEFAULT_SCENARIO.to_string()]);
        assert_eq!(args.repeat, DEFAULT_REPEAT);
        let args = parse(&strings(&[
            "--base",
            "main",
            "--head",
            "pr",
            "--scenario",
            "smoke",
            "--scenario",
            "shard",
            "--repeat",
            "5",
            "--fail-on-worse",
        ]))?;
        assert_eq!(args.head.as_deref(), Some("pr"));
        assert_eq!(args.scenarios.len(), 2);
        assert_eq!(args.repeat, 5);
        assert!(args.fail_on_worse);
        Ok(())
    }

    #[test]
    fn bundled_scenarios_resolve_by_name() -> Result<(), String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or("no workspace root")?;
        assert!(scenario_path(root, "smoke")?.ends_with("crates/uo-bench/scenarios/smoke.toml"));
        assert!(scenario_path(root, "no-such-scenario").is_err());
        Ok(())
    }
}
