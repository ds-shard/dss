//! `cargo xtask fuzz` — runs the libFuzzer targets in `fuzz/` (issue #153).
//!
//! The project stays on stable `rustc`. libFuzzer needs a few unstable compiler flags, so this
//! command alone sets `RUSTC_BOOTSTRAP=1`, and only on the `cargo fuzz` processes it starts.
//! It also passes `--sanitizer none`: the wire crates forbid `unsafe`, so AddressSanitizer has
//! nothing to find, while the bugs that matter (panics, hangs) are caught without it.

use std::path::Path;
use std::process::Command;

/// Every target in `fuzz/Cargo.toml`, in the order `cargo xtask fuzz` runs them.
pub(crate) const TARGETS: &[&str] = &[
    "net_feed_bytes",
    "protocol_client_packets",
    "protocol_reader",
    "crypto_huffman",
];

const DEFAULT_SECONDS: u64 = 60;

#[derive(Debug, PartialEq, Eq)]
struct Args {
    targets: Vec<String>,
    seconds: u64,
    build_only: bool,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut targets = Vec::new();
    let mut seconds = DEFAULT_SECONDS;
    let mut build_only = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--time" => {
                let value = it.next().ok_or("--time needs a number of seconds")?;
                seconds = value
                    .parse()
                    .map_err(|_| format!("--time: '{value}' is not a number of seconds"))?;
            }
            "--build-only" => build_only = true,
            name if TARGETS.contains(&name) => targets.push(name.to_string()),
            other => {
                return Err(format!(
                    "unknown fuzz argument '{other}'. Usage: cargo xtask fuzz [{}]... [--time <secs>] [--build-only]",
                    TARGETS.join("|")
                ));
            }
        }
    }
    if targets.is_empty() {
        targets = TARGETS.iter().map(|t| (*t).to_string()).collect();
    }
    Ok(Args {
        targets,
        seconds,
        build_only,
    })
}

pub(crate) fn run_fuzz(root: &Path, args: &[String]) -> Result<(), String> {
    let args = parse(args)?;
    let installed = Command::new("cargo")
        .args(["fuzz", "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !installed {
        return Err(
            "cargo-fuzz is not installed: run inside `nix develop` (the flake ships it) or `cargo install cargo-fuzz --locked`"
                .to_string(),
        );
    }

    let bootstrap = [("RUSTC_BOOTSTRAP", "1")];
    let all = args.targets.len() == TARGETS.len();
    if args.build_only {
        if all {
            return crate::run_cmd(
                root,
                "cargo",
                &["fuzz", "build", "--sanitizer", "none"],
                &bootstrap,
            );
        }
        for target in &args.targets {
            crate::run_cmd(
                root,
                "cargo",
                &["fuzz", "build", "--sanitizer", "none", target],
                &bootstrap,
            )?;
        }
        return Ok(());
    }

    // Keep going after a crash so one failing target does not stop the others being fuzzed
    // (a nightly run should report every target), then fail with the list at the end.
    let max_time = format!("-max_total_time={}", args.seconds);
    let mut failed = Vec::new();
    for target in &args.targets {
        println!("[xtask] fuzzing {target} for {}s", args.seconds);
        if let Err(e) = crate::run_cmd(
            root,
            "cargo",
            &[
                "fuzz",
                "run",
                "--sanitizer",
                "none",
                target,
                "--",
                &max_time,
            ],
            &bootstrap,
        ) {
            eprintln!("[xtask] {target} failed: {e}");
            failed.push(target.as_str());
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "fuzz targets failed: {} (inputs in fuzz/artifacts/<target>/)",
            failed.join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| (*a).to_string()).collect()
    }

    #[test]
    fn no_arguments_runs_every_target_for_the_default_time() {
        let args = parse(&[]).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(args.targets, strings(TARGETS));
        assert_eq!(args.seconds, DEFAULT_SECONDS);
        assert!(!args.build_only);
    }

    #[test]
    fn named_targets_and_time_are_kept() {
        let args =
            parse(&strings(&["protocol_reader", "--time", "5"])).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(args.targets, strings(&["protocol_reader"]));
        assert_eq!(args.seconds, 5);
    }

    #[test]
    fn unknown_targets_and_bad_times_are_rejected() {
        assert!(parse(&strings(&["nope"])).is_err());
        assert!(parse(&strings(&["--time", "soon"])).is_err());
        assert!(parse(&strings(&["--time"])).is_err());
    }

    #[test]
    fn targets_match_the_fuzz_manifest() {
        let manifest = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../fuzz/Cargo.toml"),
        )
        .unwrap_or_else(|e| panic!("reading fuzz/Cargo.toml: {e}"));
        let declared: Vec<String> = manifest
            .lines()
            .filter_map(|l| l.strip_prefix("name = \""))
            .filter_map(|l| l.strip_suffix('"'))
            .filter(|n| *n != "uo-fuzz")
            .map(str::to_string)
            .collect();
        assert_eq!(declared, strings(TARGETS));
    }
}
