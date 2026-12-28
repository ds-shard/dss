//! `uo-bench`: runs a load scenario against a `uo-server` binary, or compares runs (RFC-0022).

use std::path::PathBuf;
use std::process::ExitCode;

use uo_bench::compare::any_worse;
use uo_bench::{
    BimScaleOptions, CompareOptions, RunOptions, RunReport, Scenario, markdown, run, run_bim_scale,
};

/// Exit status of a run whose report says the server did not play the scenario
/// ([`RunReport::unplayed`]); `cargo xtask perf` forgives it on the base side only.
const UNPLAYED: u8 = 3;

const USAGE: &str = "\
Usage:
  uo-bench run --server <uo-server binary> --scenario <file.toml> --out <report.json>
               [--label <name>] [--keep]
  uo-bench compare --base <report.json>... --head <report.json>...
               [--base-name <name>] [--head-name <name>] [--threshold <percent>]
               [--out <report.md>] [--fail-on-worse]
  uo-bench bim-scale [--buildings <n>] [--active-fires <n>] [--ticks <n>]
               [--blueprints <dir>] [--rafdonia <seed>] [--out <report.json>]

run      starts the server, brings the scenario's bots to steady state, measures, and writes
         one report. --keep leaves the run's directory (database, server log, metrics).
         Exits with status 3 when the server did not play the scenario: it refused the config
         (an older revision), or too few bots did what the scenario is for.
compare  prints a Markdown table of the median of each side's runs. --fail-on-worse exits
         with status 2 when a metric got worse past the threshold (default 5%).";

#[derive(Debug)]
enum Cli {
    Run {
        options: RunOptions,
        out: PathBuf,
    },
    Compare {
        base: Vec<PathBuf>,
        head: Vec<PathBuf>,
        options: CompareOptions,
        out: Option<PathBuf>,
        fail_on_worse: bool,
    },
    BimScale {
        options: BimScaleOptions,
        out: Option<PathBuf>,
    },
}

fn value(
    args: &mut std::iter::Peekable<impl Iterator<Item = String>>,
    flag: &str,
) -> Result<String, String> {
    args.next().ok_or_else(|| format!("{flag} needs a value"))
}

fn parse(args: Vec<String>) -> Result<Cli, String> {
    let mut args = args.into_iter().peekable();
    let command = args.next().ok_or("missing command")?;
    match command.as_str() {
        "run" => {
            let (mut server, mut scenario, mut out) = (None, None, None);
            let mut label = "run".to_string();
            let mut keep = false;
            while let Some(flag) = args.next() {
                match flag.as_str() {
                    "--server" => server = Some(PathBuf::from(value(&mut args, &flag)?)),
                    "--scenario" => scenario = Some(PathBuf::from(value(&mut args, &flag)?)),
                    "--out" => out = Some(PathBuf::from(value(&mut args, &flag)?)),
                    "--label" => label = value(&mut args, &flag)?,
                    "--keep" => keep = true,
                    other => return Err(format!("unknown flag {other}")),
                }
            }
            let scenario = Scenario::load(&scenario.ok_or("run needs --scenario")?)?;
            Ok(Cli::Run {
                options: RunOptions {
                    server: server.ok_or("run needs --server")?,
                    scenario,
                    label,
                    keep,
                },
                out: out.ok_or("run needs --out")?,
            })
        }
        "compare" => {
            let (mut base, mut head) = (Vec::new(), Vec::new());
            let mut options = CompareOptions::default();
            let mut out = None;
            let mut fail_on_worse = false;
            while let Some(flag) = args.next() {
                match flag.as_str() {
                    "--base" | "--head" => {
                        let side = if flag == "--base" {
                            &mut base
                        } else {
                            &mut head
                        };
                        while let Some(path) = args.next_if(|a| !a.starts_with("--")) {
                            side.push(PathBuf::from(path));
                        }
                    }
                    "--base-name" => options.base_name = value(&mut args, &flag)?,
                    "--head-name" => options.head_name = value(&mut args, &flag)?,
                    "--threshold" => {
                        options.threshold_pct = value(&mut args, &flag)?
                            .parse()
                            .map_err(|e| format!("--threshold: {e}"))?;
                    }
                    "--out" => out = Some(PathBuf::from(value(&mut args, &flag)?)),
                    "--fail-on-worse" => fail_on_worse = true,
                    other => return Err(format!("unknown flag {other}")),
                }
            }
            if base.is_empty() || head.is_empty() {
                return Err("compare needs at least one --base and one --head report".to_string());
            }
            Ok(Cli::Compare {
                base,
                head,
                options,
                out,
                fail_on_worse,
            })
        }
        "bim-scale" => {
            let mut options = BimScaleOptions::default();
            let mut out = None;
            while let Some(flag) = args.next() {
                match flag.as_str() {
                    "--buildings" => {
                        options.buildings = value(&mut args, &flag)?
                            .parse()
                            .map_err(|e| format!("--buildings: {e}"))?;
                    }
                    "--active-fires" => {
                        options.active_fires = value(&mut args, &flag)?
                            .parse()
                            .map_err(|e| format!("--active-fires: {e}"))?;
                    }
                    "--ticks" => {
                        options.ticks = value(&mut args, &flag)?
                            .parse()
                            .map_err(|e| format!("--ticks: {e}"))?;
                    }
                    "--blueprints" => {
                        options.blueprints_dir = PathBuf::from(value(&mut args, &flag)?);
                    }
                    "--rafdonia" => {
                        let seed = value(&mut args, &flag)?
                            .parse()
                            .map_err(|e| format!("--rafdonia: {e}"))?;
                        options.rafdonia_seed = Some(seed);
                    }
                    "--out" => out = Some(PathBuf::from(value(&mut args, &flag)?)),
                    other => return Err(format!("unknown flag {other}")),
                }
            }
            Ok(Cli::BimScale { options, out })
        }
        "-h" | "--help" | "help" => Err(String::new()),
        other => Err(format!("unknown command {other}")),
    }
}

fn load_all(paths: &[PathBuf]) -> Result<Vec<RunReport>, String> {
    paths.iter().map(|p| RunReport::load(p)).collect()
}

async fn main_inner(cli: Cli) -> Result<ExitCode, String> {
    match cli {
        Cli::Run { options, out } => {
            let report = run(&options).await?;
            report.save(&out)?;
            eprintln!(
                "[bench] {} '{}': {} of {} bots, {:.1} s measured -> {}",
                report.label,
                report.scenario,
                report.bots_in_world,
                report.bots_planned,
                report.measured_s,
                out.display()
            );
            for note in &report.notes {
                eprintln!("[bench] note: {note}");
            }
            if report.unplayed {
                eprintln!(
                    "error: '{}' was not played: {}",
                    report.scenario,
                    report.incomplete.as_deref().unwrap_or_default()
                );
                return Ok(ExitCode::from(UNPLAYED));
            }
            Ok(ExitCode::SUCCESS)
        }
        Cli::Compare {
            base,
            head,
            options,
            out,
            fail_on_worse,
        } => {
            let (base, head) = (load_all(&base)?, load_all(&head)?);
            let md = markdown(&base, &head, &options);
            match out {
                Some(path) => std::fs::write(&path, &md)
                    .map_err(|e| format!("writing {}: {e}", path.display()))?,
                None => print!("{md}"),
            }
            if fail_on_worse && any_worse(&base, &head, options.threshold_pct) {
                return Ok(ExitCode::from(2));
            }
            Ok(ExitCode::SUCCESS)
        }
        Cli::BimScale { options, out } => {
            let report = run_bim_scale(&options).await?;
            if let Some(path) = &out {
                report.save(path)?;
            }
            print!("{}", report.to_markdown());
            Ok(ExitCode::SUCCESS)
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = match parse(std::env::args().skip(1).collect()) {
        Ok(cli) => cli,
        Err(error) => {
            if !error.is_empty() {
                eprintln!("error: {error}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(64);
        }
    };
    match main_inner(cli).await {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn compare_takes_several_reports_per_side() -> Result<(), String> {
        let cli = parse(args(&[
            "compare",
            "--base",
            "a.json",
            "b.json",
            "--head",
            "c.json",
            "--threshold",
            "3",
        ]))?;
        let Cli::Compare {
            base,
            head,
            options,
            ..
        } = cli
        else {
            return Err("not compare".to_string());
        };
        assert_eq!(base.len(), 2);
        assert_eq!(head.len(), 1);
        assert!((options.threshold_pct - 3.0).abs() < 1e-9);
        Ok(())
    }

    #[test]
    fn bad_command_lines_are_refused() {
        assert!(parse(args(&[])).is_err());
        assert!(parse(args(&["compare", "--base", "a.json"])).is_err());
        assert!(parse(args(&["run", "--server"])).is_err());
        assert!(parse(args(&["frobnicate"])).is_err());
    }
}
