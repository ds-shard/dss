//! Mechanical governance ratchets and local-CI parity runner for `notatree-uo`.
//!
//! Commands:
//! - `cargo xtask guards` — fast structural ratchets (CLAUDE pointer, doc sizes, crate catalog, dependency boundaries, ordered collections in sim crates)
//! - `cargo xtask smoke` — real TCP ClassicUO wire-protocol end-to-end smoke test
//! - `cargo xtask check [--skip-smoke]` — full local === CI parity gate
//! - `cargo xtask swarm route|record|calibrate` — confidence-gated worker routing (RFC-0011)
//! - `cargo xtask perf --base <rev> [--head <rev>] [--scenario <name>]...` — compare two revisions under load (RFC-0022)

mod perf;
mod swarm;

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const ROOT_AGENTS_MAX_BYTES: usize = 14 * 1024;
const CRATE_AGENTS_MAX_BYTES: usize = 8 * 1024;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let root = match workspace_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[xtask] error locating workspace root: {e}");
            return ExitCode::FAILURE;
        }
    };

    let cmd = args.first().map(String::as_str).unwrap_or("check");
    let skip_smoke = args.iter().any(|a| a == "--skip-smoke");

    let result = match cmd {
        "guards" => run_guards(&root),
        "smoke" => run_smoke(&root),
        "check" => run_check(&root, skip_smoke),
        "swarm" => swarm::run(&args[1..]),
        "perf" => perf::run_perf(&root, &args[1..]),
        other => Err(format!(
            "unknown xtask command '{other}'. Expected: check [--skip-smoke] | guards | smoke | swarm | perf"
        )),
    };

    match result {
        Ok(()) => {
            println!("[xtask] OK ({cmd})");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("[xtask] FAILED: {err}");
            ExitCode::FAILURE
        }
    }
}

fn workspace_root() -> Result<PathBuf, String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "xtask directory has no parent workspace root".to_string())
}

fn run_check(root: &Path, skip_smoke: bool) -> Result<(), String> {
    run_guards(root)?;
    run_cmd(root, "cargo", &["fmt", "--all", "--", "--check"], &[])?;
    run_cmd(
        root,
        "cargo",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        &[],
    )?;
    run_cmd(root, "cargo", &["test", "--workspace"], &[])?;
    run_cmd(
        root,
        "cargo",
        &["doc", "--workspace", "--no-deps"],
        &[("RUSTDOCFLAGS", "-D warnings")],
    )?;

    if !skip_smoke {
        run_smoke(root)?;
    }

    Ok(())
}

fn run_smoke(root: &Path) -> Result<(), String> {
    println!("[xtask] Running end-to-end TCP ClassicUO wire-protocol smoke test...");
    run_cmd(
        root,
        "cargo",
        &["run", "-p", "uo-smoke", "--", "--self-hosted"],
        &[],
    )
}

fn run_guards(root: &Path) -> Result<(), String> {
    println!("[xtask] Running structural ratchets...");
    guard_claude_pointer(root)?;
    guard_doc_sizes(root)?;
    guard_catalog_sync(root)?;
    guard_crate_boundaries(root)?;
    guard_sim_ordered_collections(root)?;
    guard_agent_hooks(root)?;
    println!("[xtask] All structural ratchets passed.");
    Ok(())
}

/// Ratchet: the agent git guard blocks tree switches in the shared root and only there
/// (`.claude/hooks/guard-git.test.sh` builds throwaway repos under the temp dir).
fn guard_agent_hooks(root: &Path) -> Result<(), String> {
    let script = root.join(".claude/hooks/guard-git.test.sh");
    let out = Command::new("bash")
        .arg(&script)
        .current_dir(root)
        .output()
        .map_err(|e| format!("failed to run {}: {e}", script.display()))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "agent-hooks-guard: {} failed:\n{}",
            script.display(),
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

/// Ratchet (RFC-0008 invariant 4): the simulation crates use ordered collections only, so no
/// iteration order can depend on a per-process hash seed and leak into facts or commands.
fn guard_sim_ordered_collections(root: &Path) -> Result<(), String> {
    const SIM_CRATES: [&str; 2] = ["uo-ecsr", "uo-world"];
    const BANNED: [&str; 2] = ["HashMap", "HashSet"];
    let mut offenders = Vec::new();
    for krate in SIM_CRATES {
        let mut stack = vec![root.join("crates").join(krate).join("src")];
        while let Some(dir) = stack.pop() {
            let entries =
                fs::read_dir(&dir).map_err(|e| format!("failed to read {}: {e}", dir.display()))?;
            for entry in entries {
                let path = entry.map_err(|e| e.to_string())?.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let text = fs::read_to_string(&path)
                        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
                    for (n, line) in text.lines().enumerate() {
                        if BANNED.iter().any(|b| line.contains(b)) {
                            offenders.push(format!("{}:{}", path.display(), n + 1));
                        }
                    }
                }
            }
        }
    }
    if offenders.is_empty() {
        Ok(())
    } else {
        offenders.sort();
        Err(format!(
            "sim-ordered-collections-guard: use BTreeMap/BTreeSet (or a Vec) in uo-ecsr and uo-world, not HashMap/HashSet (RFC-0008):\n  {}",
            offenders.join("\n  ")
        ))
    }
}

/// Ratchet 1 (Ardia pattern): `CLAUDE.md` must remain a single-line `@AGENTS.md` pointer.
fn guard_claude_pointer(root: &Path) -> Result<(), String> {
    let path = root.join("CLAUDE.md");
    let content =
        fs::read_to_string(&path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if content.trim() != "@AGENTS.md" {
        return Err(format!(
            "claude-pointer-guard: CLAUDE.md must contain strictly '@AGENTS.md', found {:?}",
            content.trim()
        ));
    }
    Ok(())
}

/// Ratchet 2 (outl pattern): Keep root and per-crate `AGENTS.md` files compact so agent context stays sharp.
fn guard_doc_sizes(root: &Path) -> Result<(), String> {
    let root_agents = root.join("AGENTS.md");
    let root_len = fs::metadata(&root_agents)
        .map_err(|e| format!("missing root AGENTS.md: {e}"))?
        .len() as usize;
    if root_len > ROOT_AGENTS_MAX_BYTES {
        return Err(format!(
            "doc-size-guard: root AGENTS.md is {root_len} bytes (limit: {ROOT_AGENTS_MAX_BYTES}). Move rationale to docs/rfcs/."
        ));
    }

    let crates_dir = root.join("crates");
    if crates_dir.is_dir() {
        for entry in fs::read_dir(&crates_dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if !entry.path().is_dir() {
                continue;
            }
            let agents_path = entry.path().join("AGENTS.md");
            if !agents_path.exists() {
                return Err(format!(
                    "doc-size-guard: missing fractal AGENTS.md at {}",
                    agents_path.display()
                ));
            }
            let len = fs::metadata(&agents_path).map_err(|e| e.to_string())?.len() as usize;
            if len > CRATE_AGENTS_MAX_BYTES {
                return Err(format!(
                    "doc-size-guard: {} is {len} bytes (limit: {CRATE_AGENTS_MAX_BYTES})",
                    agents_path.display()
                ));
            }
        }
    }
    Ok(())
}

/// Ratchet 3 (outl pattern): Every crate directory in `crates/*` must appear in `Cargo.toml` and root `AGENTS.md`.
fn guard_catalog_sync(root: &Path) -> Result<(), String> {
    let root_agents = fs::read_to_string(root.join("AGENTS.md")).map_err(|e| e.to_string())?;
    let root_cargo = fs::read_to_string(root.join("Cargo.toml")).map_err(|e| e.to_string())?;
    let crates_dir = root.join("crates");

    let mut disk_crates = BTreeSet::new();
    for entry in fs::read_dir(&crates_dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.path().is_dir()
            && let Some(name) = entry.file_name().to_str()
        {
            disk_crates.insert(name.to_string());
        }
    }

    for crate_name in &disk_crates {
        let member_entry = format!("\"crates/{crate_name}\"");
        if !root_cargo.contains(&member_entry) {
            return Err(format!(
                "catalog-sync-guard: crate '{crate_name}' exists in crates/ but is missing from Cargo.toml members"
            ));
        }
        let table_token = format!("`{crate_name}`");
        if !root_agents.contains(&table_token) {
            return Err(format!(
                "catalog-sync-guard: crate '{crate_name}' is missing from root AGENTS.md Workspace Crate Catalog"
            ));
        }
    }

    Ok(())
}

/// Ratchet 4: Enforce the strict crate dependency DAG declared in root `AGENTS.md`.
fn guard_crate_boundaries(root: &Path) -> Result<(), String> {
    let allowed: BTreeMap<&str, &[&str]> = BTreeMap::from([
        ("uo-types", &[][..]),
        ("uo-crypto", &["uo-types"][..]),
        ("uo-data", &["uo-types"][..]),
        ("uo-db", &["uo-types", "uo-ecsr"][..]),
        ("uo-protocol", &["uo-types"][..]),
        ("uo-net", &["uo-types", "uo-crypto", "uo-protocol"][..]),
        ("uo-ecsr", &["uo-types"][..]),
        (
            "uo-world",
            &[
                "uo-types",
                "uo-protocol",
                "uo-net",
                "uo-ecsr",
                "uo-data",
                "uo-db",
            ][..],
        ),
        ("uo-server", &["uo-types", "uo-net", "uo-world"][..]),
        (
            "uo-smoke",
            &["uo-types", "uo-crypto", "uo-protocol", "uo-net", "uo-world"][..],
        ),
        (
            "uo-bench",
            &["uo-types", "uo-protocol", "uo-smoke", "uo-world"][..],
        ),
    ]);

    let forbidden_external: BTreeMap<&str, &[&str]> = BTreeMap::from([
        ("uo-types", &["tokio", "flecs_ecs"][..]),
        ("uo-crypto", &["tokio", "flecs_ecs"][..]),
        ("uo-data", &["tokio", "flecs_ecs"][..]),
        ("uo-db", &["tokio", "flecs_ecs"][..]),
        ("uo-protocol", &["tokio", "flecs_ecs"][..]),
        ("uo-net", &["flecs_ecs"][..]),
        ("uo-ecsr", &["tokio"][..]),
    ]);

    for (crate_name, allowed_internal) in &allowed {
        let manifest_path = root.join("crates").join(crate_name).join("Cargo.toml");
        if !manifest_path.exists() {
            continue;
        }
        let content = fs::read_to_string(&manifest_path)
            .map_err(|e| format!("failed to read {}: {e}", manifest_path.display()))?;

        let deps = parse_dependency_keys(&content);
        for dep in &deps {
            if dep.starts_with("uo-") && !allowed_internal.contains(&dep.as_str()) {
                return Err(format!(
                    "boundary-guard: crate '{crate_name}' depends on forbidden internal crate '{dep}'. Allowed: {allowed_internal:?}"
                ));
            }
            if let Some(banned) = forbidden_external.get(crate_name)
                && banned.contains(&dep.as_str())
            {
                return Err(format!(
                    "boundary-guard: crate '{crate_name}' depends on forbidden external crate '{dep}'"
                ));
            }
        }
    }

    Ok(())
}

/// Minimal dependency key extractor for `[dependencies]` (excludes `[dev-dependencies]`).
fn parse_dependency_keys(manifest: &str) -> BTreeSet<String> {
    let mut deps = BTreeSet::new();
    let mut in_deps = false;

    for raw_line in manifest.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_deps = line == "[dependencies]";
            continue;
        }
        if in_deps && let Some((raw_key, _)) = line.split_once('=') {
            let key = raw_key.trim().split('.').next().unwrap_or("").trim();
            if !key.is_empty() {
                deps.insert(key.to_string());
            }
        }
    }

    deps
}

fn run_cmd(root: &Path, program: &str, args: &[&str], envs: &[(&str, &str)]) -> Result<(), String> {
    println!("[xtask] $ {program} {}", args.join(" "));
    let mut command = Command::new(program);
    command.current_dir(root).args(args);
    for (k, v) in envs {
        command.env(k, v);
    }
    let status = command
        .status()
        .map_err(|e| format!("failed to spawn {program}: {e}"))?;
    if !status.success() {
        return Err(format!(
            "command `{program} {}` exited with {status}",
            args.join(" ")
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_dependency_keys_handles_inline_and_dotted_workspace_tables() {
        let manifest = r#"
[package]
name = "example"

[dependencies]
# comment = ignored
uo-types.workspace = true
uo-net = { workspace = true }
tokio = { version = "1.0", features = ["full"] }
flecs_ecs.optional = true

[dev-dependencies]
uo-world.workspace = true
"#;

        let deps = parse_dependency_keys(manifest);
        assert!(deps.contains("uo-types"));
        assert!(deps.contains("uo-net"));
        assert!(deps.contains("tokio"));
        assert!(deps.contains("flecs_ecs"));
        assert!(!deps.contains("uo-types.workspace"));
        assert!(!deps.contains("uo-world"));
        assert_eq!(deps.len(), 4);
    }
}
