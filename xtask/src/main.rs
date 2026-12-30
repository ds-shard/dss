//! Mechanical governance ratchets and the local gate of `dss`.
//!
//! Commands:
//! - `cargo xtask guards` — fast structural ratchets (CLAUDE pointer, doc sizes, crate catalog, dependency boundaries, ordered collections in sim crates, the RFC index, the generated pages of `docs/`, the building blueprints of `blueprints/`)
//! - `cargo xtask smoke` — real TCP ClassicUO wire-protocol end-to-end smoke test
//! - `cargo xtask check [--workspace] [--skip-smoke]` — the local gate, on the crates the change affects or on all
//! - `cargo xtask scope --base <commit> --head <commit>` — those crates, for Tier 1 of `ci.yml` (RFC-0003)
//! - `cargo xtask swarm route|record|calibrate` — confidence-gated worker routing (RFC-0011)
//! - `cargo xtask perf --base <rev> [--head <rev>] [--scenario <name>]...` — compare two revisions under load (RFC-0022)
//! - `cargo xtask carta check|lock|write <dir>|diff <a> <b>` — the shard's land by name, against `data/carta.lock.toml` (RFC-0068)
//! - `cargo xtask matter check|add <family> <ids>` — the shard's catalogue of what art is there as, `data/matter/` (RFC-0068)
//! - `cargo xtask docs` — every generated page of `docs/`: `tables`, the code described by itself (`docs/reference/code/`), the roadmap matrix (`docs/reference/roadmap/`) and the game by itself (`docs/reference/guide/`, `docs/reference/secrets/`; RFC-0056)
//! - `cargo xtask roadmap` — the shard maturity matrix generated from `docs/roadmap.toml` (`docs/reference/roadmap/`)
//! - `cargo xtask tables` — the catalogs of `data/` as Markdown tables (`docs/design/catalogs/`)
//! - `cargo xtask wiki` — the pages of `docs/` as a site with a menu and a search box, in `target/wiki/book/` (RFC-0056)
//! - `cargo xtask fuzz [target]... [--time <secs>] [--build-only]` — libFuzzer targets for the wire layers (`fuzz/`)

#[cfg(feature = "data")]
mod bim;
#[cfg(feature = "data")]
mod carta;
mod code_docs;
mod fuzz;
#[cfg(feature = "data")]
mod matter;
mod perf;
mod rfcs;
mod roadmap;
mod scope;
mod swarm;
mod tables;
mod wiki;

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const ROOT_AGENTS_MAX_BYTES: usize = 20 * 1024;
const CRATE_AGENTS_MAX_BYTES: usize = 8 * 1024 * 11 / 10; // 9,011 bytes (~8.8 KiB)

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

    let result = match cmd {
        "guards" => run_guards(&root),
        "smoke" => run_smoke(&root),
        "check" => run_check(&root, args.get(1..).unwrap_or_default()),
        "scope" => scope::run(&root, &args[1..]),
        "swarm" => swarm::run(&args[1..]),
        "perf" => perf::run_perf(&root, &args[1..]),
        "fuzz" => fuzz::run_fuzz(&root, &args[1..]),
        #[cfg(feature = "data")]
        "carta" => carta::run(&root, &args[1..]),
        #[cfg(not(feature = "data"))]
        "carta" => Err("xtask was built with --no-default-features; rebuild with default features for `carta`".to_string()),
        #[cfg(feature = "data")]
        "matter" => matter::run(&root, &args[1..]),
        #[cfg(not(feature = "data"))]
        "matter" => Err("xtask was built with --no-default-features; rebuild with default features for `matter`".to_string()),
        "docs" => run_docs(&root),
        "roadmap" => roadmap::run(&root),
        "tables" => tables::run(&root),
        "wiki" => wiki::run(&root),
        other => Err(format!(
            "unknown xtask command '{other}'. Expected: check [--workspace] [--skip-smoke] | scope | guards | smoke | swarm | perf | fuzz | carta | matter | docs | roadmap | tables | wiki"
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

/// Writes every generated page of `docs/`. The game's own are written by `uo-world`, which has to
/// build for it: its tests hold them to the game.
fn run_docs(root: &Path) -> Result<(), String> {
    tables::run(root)?;
    code_docs::run(root)?;
    roadmap::run(root)?;
    let game = "run -q -p uo-world --example reference -- docs/reference";
    let game: Vec<&str> = game.split(' ').collect();
    run_cmd(root, "cargo", &game, &[])
}

/// The gate before a pull request is opened or updated: guards, formatting and dependency policy for
/// everything, and lints, tests and docs for the crates the change affects ([`scope`]), with the
/// smoke when it can tell the difference. The Merge Queue runs all of it on the whole workspace, as
/// `--workspace` does here (RFC-0003).
fn run_check(root: &Path, args: &[String]) -> Result<(), String> {
    let known = ["--workspace", "--skip-smoke"];
    if let Some(other) = args.iter().find(|it| !known.contains(&it.as_str())) {
        return Err(format!(
            "check takes {}, not '{other}'",
            known.join(" and ")
        ));
    }
    let asked = |flag: &str| args.iter().any(|it| it == flag);
    let scope = if asked("--workspace") {
        scope::Scope::Workspace("asked for".to_string())
    } else {
        scope::of_the_working_tree(root)?
    };
    println!("[xtask] Scope: {}", scope.describe());

    run_guards(root)?;
    run_cmd(root, "cargo", &["fmt", "--all", "--", "--check"], &[])?;
    run_dependency_policy(root)?;
    let Some(packages) = scope.packages() else {
        return Ok(());
    };
    let cargo = |before: &[&str], after: &[&str], envs: &[(&str, &str)]| {
        run_cmd(root, "cargo", &[before, &packages, after].concat(), envs)
    };
    let strict = ["--all-targets", "--", "-D", "warnings"];
    cargo(&["clippy"], &strict, &[])?;
    run_tests(root, &packages)?;
    cargo(&["doc"], &["--no-deps"], &[("RUSTDOCFLAGS", "-D warnings")])?;

    if scope.has("uo-smoke") && !asked("--skip-smoke") {
        run_smoke(root)?;
    }
    Ok(())
}

/// Runs the unit and integration tests of `packages` via `cargo-nextest` when available (faster,
/// parallel per-process execution), plus doctests (which nextest does not run). Falls back to
/// `cargo test` when `cargo-nextest` is not installed.
fn run_tests(root: &Path, packages: &[&str]) -> Result<(), String> {
    let has_nextest = Command::new("cargo")
        .args(["nextest", "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !has_nextest {
        return run_cmd(root, "cargo", &[&["test"], packages].concat(), &[]);
    }
    println!("[xtask] Running tests via cargo-nextest (+ doctests)...");
    let nextest = [&["nextest", "run"], packages, &["--no-tests=pass"]].concat();
    run_cmd(root, "cargo", &nextest, &[])?;
    // Cargo refuses `--doc` for a package without a library.
    let has_library = |name: &str| {
        let dir = if name == "xtask" { "" } else { "crates" };
        root.join(dir).join(name).join("src/lib.rs").exists()
    };
    let documented = packages.chunks(2).filter(|it| match it {
        ["-p", name] => has_library(name),
        _ => true,
    });
    let docs: Vec<&str> = documented.flatten().copied().collect();
    if docs.is_empty() {
        return Ok(());
    }
    run_cmd(
        root,
        "cargo",
        &[&["test", "--doc"], &docs[..]].concat(),
        &[],
    )
}

/// Holds the dependencies to `deny.toml`: their licenses, where they come from, no wildcard
/// versions. Reported vulnerabilities are not asked for here: they need the network, and one
/// published today would stop a pull request that has nothing to do with it
/// (`.github/workflows/advisories.yml` asks).
fn run_dependency_policy(root: &Path) -> Result<(), String> {
    let installed = Command::new("cargo")
        .args(["deny", "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !installed {
        return Err(
            "cargo-deny is not installed: run inside `nix develop` (the flake ships it; leave and re-enter a shell older than that) or `cargo install cargo-deny --locked`"
                .to_string(),
        );
    }
    run_cmd(
        root,
        "cargo",
        &[
            "deny",
            "--log-level",
            "error",
            "check",
            "bans",
            "licenses",
            "sources",
        ],
        &[],
    )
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

fn require_data(cmd: &str) -> Result<(), String> {
    #[cfg(feature = "data")]
    {
        let _ = cmd;
        Ok(())
    }
    #[cfg(not(feature = "data"))]
    {
        Err(format!(
            "xtask was built with --no-default-features; rebuild with default features for `{cmd}`"
        ))
    }
}

fn run_guards(root: &Path) -> Result<(), String> {
    require_data("guards")?;
    println!("[xtask] Running structural ratchets...");
    guard_claude_pointer(root)?;
    guard_doc_sizes(root)?;
    rfcs::guard_rfc_index(root)?;
    tables::guard_catalog_tables(root)?;
    code_docs::guard_code_reference(root)?;
    roadmap::guard_roadmap(root)?;
    wiki::guard_wiki(root)?;
    #[cfg(feature = "data")]
    bim::guard_blueprints(root)?;
    guard_catalog_sync(root)?;
    guard_crate_boundaries(root)?;
    guard_sim_ordered_collections(root)?;
    guard_source_sizes(root)?;
    guard_gitignore_hygiene(root)?;
    guard_toolchain(root)?;
    guard_agent_configs(root)?;
    guard_agent_scripts_parallel(root)?;
    println!("[xtask] All structural ratchets passed.");
    Ok(())
}

/// Ratchet: the `rustc` at hand is the one `rust-toolchain.toml` names. Nix takes its own from
/// `flake.lock` and CI's rustup from that file, so a lint new to one of them cannot pass here
/// and fail there.
fn guard_toolchain(root: &Path) -> Result<(), String> {
    let path = root.join("rust-toolchain.toml");
    let file = std::fs::read_to_string(&path)
        .map_err(|e| format!("toolchain-guard: {}: {e}", path.display()))?;
    let out = Command::new("rustc")
        .arg("--version")
        .current_dir(root)
        .output()
        .map_err(|e| format!("toolchain-guard: failed to run rustc: {e}"))?;
    let version = String::from_utf8_lossy(&out.stdout);
    check_toolchain(&file, &version)
}

/// Whether `version`, as `rustc --version` prints it, is the `channel` of a
/// `rust-toolchain.toml`.
fn check_toolchain(file: &str, version: &str) -> Result<(), String> {
    let channel = file
        .lines()
        .find_map(|line| line.trim().strip_prefix("channel"))
        .and_then(|rest| rest.split('"').nth(1))
        .ok_or("toolchain-guard: rust-toolchain.toml names no channel")?;
    let have = version.split_whitespace().nth(1).unwrap_or("none");
    if have == channel {
        return Ok(());
    }
    Err(format!(
        "toolchain-guard: rust-toolchain.toml says {channel} and this shell has rustc {have}: run \
         inside `nix develop`, or name {have} there if flake.lock moved"
    ))
}

/// Ratchet: fail if any git-ignored file is still tracked in the index.
fn guard_gitignore_hygiene(root: &Path) -> Result<(), String> {
    let out = Command::new("git")
        .args(["ls-files", "-i", "-c", "--exclude-standard"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("gitignore-hygiene-guard: failed to run git ls-files: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "gitignore-hygiene-guard: git ls-files failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let tracked = String::from_utf8_lossy(&out.stdout);
    let paths: Vec<&str> = tracked.lines().filter(|l| !l.trim().is_empty()).collect();
    if paths.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "gitignore-hygiene-guard: tracked files match .gitignore (untrack with `git rm --cached`):\n  {}",
            paths.join("\n  ")
        ))
    }
}

/// Ratchet: validate Claude Code & Antigravity agent configs, symlinks, duplicate JSON keys, and subagents.
fn guard_agent_configs(root: &Path) -> Result<(), String> {
    const CHECK_PY: &str = r###"
import json, os, shlex, sys

root = sys.argv[1]
errors = []

def load_no_dups(rel):
    path = os.path.join(root, rel)
    try:
        with open(path, encoding="utf-8") as f:
            raw = f.read()
    except OSError as e:
        errors.append(f"{rel}: cannot read: {e}")
        return None
    def no_dup_pairs(pairs):
        obj = {}
        for k, v in pairs:
            if k in obj:
                raise ValueError(f"duplicate JSON key '{k}'")
            obj[k] = v
        return obj
    try:
        return json.loads(raw, object_pairs_hook=no_dup_pairs)
    except Exception as e:
        errors.append(f"{rel}: invalid JSON: {e}")
        return None

def check_exec(path, label):
    if not os.path.isfile(path):
        errors.append(f"{label}: missing referenced script {path}")
    elif not os.access(path, os.X_OK):
        errors.append(f"{label}: referenced script is not executable: {path}")

# 1 & 2. Validate .agents/hooks.json (no duplicate keys + schema + executable scripts)
hooks_cfg = load_no_dups(".agents/hooks.json")
if isinstance(hooks_cfg, dict):
    flat_events = {"SessionStart", "PreInvocation", "PostInvocation", "Stop"}
    grouped_events = {"PreToolUse", "PostToolUse"}
    allowed_keys = {"enabled"} | flat_events | grouped_events
    for hook_name, spec in hooks_cfg.items():
        if not isinstance(spec, dict):
            errors.append(f".agents/hooks.json[{hook_name}]: spec must be an object")
            continue
        for k in spec:
            if k not in allowed_keys:
                errors.append(f".agents/hooks.json[{hook_name}]: unknown field '{k}'")
        for ev in flat_events:
            if ev not in spec:
                continue
            handlers = spec[ev]
            if not isinstance(handlers, list) or not handlers:
                errors.append(f".agents/hooks.json[{hook_name}].{ev}: expected non-empty list")
                continue
            for idx, h in enumerate(handlers):
                if not isinstance(h, dict) or not isinstance(h.get("command"), str) or not h["command"].strip():
                    errors.append(f".agents/hooks.json[{hook_name}].{ev}[{idx}]: missing string command")
                    continue
                cmd0 = shlex.split(h["command"])[0]
                if cmd0.startswith("./"):
                    check_exec(os.path.normpath(os.path.join(root, ".agents", cmd0)), f".agents/hooks.json[{hook_name}].{ev}[{idx}]")
        for ev in grouped_events:
            if ev not in spec:
                continue
            groups = spec[ev]
            if not isinstance(groups, list) or not groups:
                errors.append(f".agents/hooks.json[{hook_name}].{ev}: expected non-empty list")
                continue
            for gidx, grp in enumerate(groups):
                if not isinstance(grp, dict) or not isinstance(grp.get("matcher"), str) or not isinstance(grp.get("hooks"), list):
                    errors.append(f".agents/hooks.json[{hook_name}].{ev}[{gidx}]: expected {{matcher, hooks}}")
                    continue
                for hidx, h in enumerate(grp["hooks"]):
                    if not isinstance(h, dict) or not isinstance(h.get("command"), str) or not h["command"].strip():
                        errors.append(f".agents/hooks.json[{hook_name}].{ev}[{gidx}].hooks[{hidx}]: missing string command")
                        continue
                    cmd0 = shlex.split(h["command"])[0]
                    if cmd0.startswith("./"):
                        check_exec(os.path.normpath(os.path.join(root, ".agents", cmd0)), f".agents/hooks.json[{hook_name}].{ev}[{gidx}].hooks[{hidx}]")
elif hooks_cfg is not None:
    errors.append(".agents/hooks.json: root must be a JSON object")

# 3. Validate .claude/settings.json (no duplicate keys + executable hook scripts)
claude_cfg = load_no_dups(".claude/settings.json")
if isinstance(claude_cfg, dict):
    chooks = claude_cfg.get("hooks", {})
    if isinstance(chooks, dict):
        for ev, groups in chooks.items():
            if not isinstance(groups, list):
                continue
            for gidx, grp in enumerate(groups):
                for hidx, h in enumerate(grp.get("hooks", []) if isinstance(grp, dict) else []):
                    cmd = h.get("command", "") if isinstance(h, dict) else ""
                    if cmd:
                        cmd0 = shlex.split(cmd)[0]
                        if "${CLAUDE_PROJECT_DIR}" in cmd0:
                            rel_p = cmd0.replace("${CLAUDE_PROJECT_DIR}/", "").replace("${CLAUDE_PROJECT_DIR}", "")
                            check_exec(os.path.join(root, rel_p), f".claude/settings.json.hooks.{ev}[{gidx}].hooks[{hidx}]")

# 4. Symlink anti-scatter checks: .claude/hooks -> .agents/hooks, .claude/skills -> .agents/skills
for link_rel, target_rel in [(".claude/hooks", ".agents/hooks"), (".claude/skills", ".agents/skills")]:
    link_p = os.path.join(root, link_rel)
    target_p = os.path.join(root, target_rel)
    if not os.path.exists(link_p):
        errors.append(f"{link_rel}: missing path")
    elif not os.path.exists(target_p):
        errors.append(f"{target_rel}: missing path")
    elif os.path.realpath(link_p) != os.path.realpath(target_p):
        errors.append(f"{link_rel}: must resolve to {target_rel}")

# 5. Specialist agents parity and Antigravity frontmatter validation
agy_agents_dir = os.path.join(root, ".agents", "agents")
cc_agents_dir = os.path.join(root, ".claude", "agents")
agy_files = sorted(f for f in os.listdir(agy_agents_dir) if f.endswith(".md")) if os.path.isdir(agy_agents_dir) else []
cc_files = sorted(f for f in os.listdir(cc_agents_dir) if f.endswith(".md")) if os.path.isdir(cc_agents_dir) else []
if agy_files != cc_files or not agy_files:
    errors.append(f"agents parity mismatch: .agents/agents={agy_files} vs .claude/agents={cc_files}")

ALLOWED_MODELS = {"inherit", "flash", "pro", "flash_lite"}
ALLOWED_TOOLS = {
    "read_file", "edit_file", "write_file", "run_command", "manage_task",
    "search_web", "send_message", "schedule", "ask_question", "update_steps",
}

def parse_frontmatter(path):
    with open(path, encoding="utf-8") as f:
        text = f.read()
    lines = text.splitlines()
    if not lines or lines[0].strip() != "---":
        return None, "missing opening ---"
    end = None
    for idx in range(1, len(lines)):
        if lines[idx].strip() == "---":
            end = idx
            break
    if end is None:
        return None, "missing closing ---"
    fm = {}
    cur_list_key = None
    for raw in lines[1:end]:
        if not raw.strip() or raw.lstrip().startswith("#"):
            continue
        if cur_list_key is not None and raw.startswith((" ", "\t")) and raw.lstrip().startswith("- "):
            fm[cur_list_key].append(raw.lstrip()[2:].strip().strip("\"'"))
            continue
        cur_list_key = None
        if ":" not in raw:
            continue
        k, v = raw.split(":", 1)
        k = k.strip()
        v = v.strip()
        if v == "":
            fm[k] = []
            cur_list_key = k
        elif v.startswith("[") and v.endswith("]"):
            inner = v[1:-1].strip()
            fm[k] = [x.strip().strip("\"'") for x in inner.split(",") if x.strip()] if inner else []
        elif v in ("true", "false"):
            fm[k] = (v == "true")
        else:
            fm[k] = v.strip("\"'")
    return fm, None

for fname in agy_files:
    rel = f".agents/agents/{fname}"
    fm, err = parse_frontmatter(os.path.join(agy_agents_dir, fname))
    if err:
        errors.append(f"{rel}: {err}")
        continue
    stem = fname[:-3]
    if fm.get("name") != stem:
        errors.append(f"{rel}: frontmatter name {fm.get('name')!r} != filename stem {stem!r}")
    desc = fm.get("description")
    if not isinstance(desc, str) or not desc.strip():
        errors.append(f"{rel}: missing non-empty description")
    if fm.get("subagent") is not True:
        errors.append(f"{rel}: subagent must be true")
    model = fm.get("model")
    if model not in ALLOWED_MODELS:
        errors.append(f"{rel}: invalid model {model!r}; expected one of {sorted(ALLOWED_MODELS)}")
    tools = fm.get("tools")
    if not isinstance(tools, list) or not tools:
        errors.append(f"{rel}: tools must be a non-empty list")
    else:
        bad = [t for t in tools if t not in ALLOWED_TOOLS]
        if bad:
            errors.append(f"{rel}: unknown Antigravity tool(s): {bad}")

if errors:
    print("\n".join(errors), file=sys.stderr)
    sys.exit(1)
"###;

    let out = Command::new("python3")
        .args(["-I", "-c", CHECK_PY])
        .arg(root)
        .current_dir(root)
        .output()
        .map_err(|e| format!("agent-configs-guard: failed to run python3: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "agent-configs-guard failed:\n{}",
            String::from_utf8_lossy(&out.stderr).trim_end()
        ))
    }
}

/// Ratchet: agent hook self-tests and the audit register checks (RFC-0054) each run in an
/// isolated temp dir with read-only repo access, so run them concurrently to cut wall-clock time.
fn guard_agent_scripts_parallel(root: &Path) -> Result<(), String> {
    let tasks: [(&str, &str, &[&str]); 5] = [
        (
            "agent-hooks-guard",
            "bash",
            &[".agents/hooks/guard-git.test.sh"],
        ),
        (
            "agent-hooks-guard",
            "bash",
            &[".agents/hooks/test-guard-git.sh"],
        ),
        ("agent-hooks-guard", "bash", &["scripts/agent/land.test.sh"]),
        ("audit-guard", "python3", &["scripts/agent/audit.test.py"]),
        ("audit-guard", "python3", &["scripts/agent/audit", "check"]),
    ];

    std::thread::scope(|scope| {
        let handles: Vec<_> = tasks
            .iter()
            .map(|&(label, program, args)| {
                scope.spawn(move || {
                    let out = Command::new(program)
                        .args(args)
                        .current_dir(root)
                        .output()
                        .map_err(|e| format!("{label}: failed to run {program}: {e}"))?;
                    if !out.status.success() {
                        return Err(format!(
                            "{label}: {} failed:\n{}{}",
                            args.join(" "),
                            String::from_utf8_lossy(&out.stdout),
                            String::from_utf8_lossy(&out.stderr)
                        ));
                    }
                    Ok(())
                })
            })
            .collect();

        for handle in handles {
            match handle.join() {
                Ok(res) => res?,
                Err(_) => return Err("agent-scripts-guard: worker thread panicked".to_string()),
            }
        }
        Ok(())
    })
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

/// Most lines a Rust source file under `crates/*/src` or `xtask/src` may hold. A system lives in
/// its own file, so agents working on different systems rarely touch the same one.
const MAX_SOURCE_LINES: usize = 2_000;

/// Files that were already past [`MAX_SOURCE_LINES`] when the limit came in, each with the most
/// lines it may hold. A ceiling only goes down: split the file by system, then lower or drop it.
const SOURCE_SIZE_CEILINGS: [(&str, usize); 2] = [
    ("crates/uo-protocol/src/packets.rs", 5_521),
    ("crates/uo-world/src/minds.rs", 2_053),
];

/// Ratchet: no Rust source file grows past [`MAX_SOURCE_LINES`] (or its old ceiling).
fn guard_source_sizes(root: &Path) -> Result<(), String> {
    let mut stack = vec![root.join("xtask").join("src")];
    let crates =
        fs::read_dir(root.join("crates")).map_err(|e| format!("failed to read crates/: {e}"))?;
    for entry in crates {
        stack.push(entry.map_err(|e| e.to_string())?.path().join("src"));
    }
    let mut offenders = Vec::new();
    for (file, _) in SOURCE_SIZE_CEILINGS {
        let lines = fs::read_to_string(root.join(file)).map_or(0, |text| text.lines().count());
        if lines <= MAX_SOURCE_LINES {
            offenders.push(format!(
                "{file}: {lines} lines, within {MAX_SOURCE_LINES}: drop its entry from SOURCE_SIZE_CEILINGS"
            ));
        }
    }
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().is_none_or(|ext| ext != "rs") {
                continue;
            }
            let text = fs::read_to_string(&path)
                .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let limit = SOURCE_SIZE_CEILINGS
                .iter()
                .find(|(file, _)| *file == relative)
                .map_or(MAX_SOURCE_LINES, |&(_, ceiling)| ceiling);
            let lines = text.lines().count();
            if lines > limit {
                offenders.push(format!("{relative}: {lines} lines (limit {limit})"));
            }
        }
    }
    if offenders.is_empty() {
        Ok(())
    } else {
        offenders.sort();
        Err(format!(
            "source-size-guard: split these by system (one system, one file; see `.agents/guides/parallel-agents.md`):\n  {}",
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
        ("uo-mind", &["uo-types", "uo-ecsr"][..]),
        (
            "uo-world",
            &[
                "uo-types",
                "uo-protocol",
                "uo-net",
                "uo-ecsr",
                "uo-mind",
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
            &[
                "uo-types",
                "uo-protocol",
                "uo-smoke",
                "uo-world",
                "uo-ecsr",
                "uo-data",
            ][..],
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
        ("uo-mind", &["flecs_ecs"][..]),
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
            let internal = dep.starts_with("uo-") || dep.starts_with("dss-");
            if internal && !allowed_internal.contains(&dep.as_str()) {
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
    fn the_toolchain_guard_wants_the_named_rustc() {
        let file = "# Rust\n[toolchain]\nchannel = \"1.99.1\"\ncomponents = [\"clippy\"]\n";
        assert!(check_toolchain(file, "rustc 1.99.1 (58cf8f9c3 2026-10-13)\n").is_ok());
        for other in [
            "rustc 1.101.0 (4fe83d837 2026-12-22)",
            "rustc 1.99.10 (x)",
            "",
        ] {
            assert!(check_toolchain(file, other).is_err(), "{other:?}");
        }
        assert!(check_toolchain("[toolchain]\n", "rustc 1.99.1").is_err());
    }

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
