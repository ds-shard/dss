//! Which crates a change affects: those it touches and every crate that depends on them.
//!
//! The local gate (`cargo xtask check`) and Tier 1 of `ci.yml` (`cargo xtask scope`) look at those
//! alone; the Merge Queue looks at the whole workspace (RFC-0003).

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::Path;
use std::process::Command;

/// Files that every crate is built with: a change to one affects them all.
const EVERYTHING: &[&str] = &[
    ".github/workflows/ci.yml",
    ".github/workflows/smoke.yml",
    "Cargo.lock",
    "Cargo.toml",
    "deny.toml",
    "flake.lock",
    "flake.nix",
    "rust-toolchain.toml",
    "rustfmt.toml",
];

/// What lies outside a crate's directory and is held to it by its tests.
const HELD_BY: &[(&str, &str)] = &[
    (".cargo/", ""),
    ("data/", "uo-data"),
    ("docs/reference/guide/", "uo-world"),
    ("docs/reference/secrets/", "uo-world"),
    ("fuzz/Cargo.toml", "xtask"),
    ("uo-server.example.toml", "uo-server"),
];

/// What a change asks to be checked.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// No crate: documents, scripts, workflows.
    Nothing,
    /// These crates, by name.
    Crates(BTreeSet<String>),
    /// All of them, and why.
    Workspace(String),
}

impl Scope {
    /// The arguments that name the crates to cargo; none when there is nothing to check.
    pub(crate) fn packages(&self) -> Option<Vec<&str>> {
        match self {
            Self::Nothing => None,
            Self::Crates(names) => Some(names.iter().flat_map(|it| ["-p", it]).collect()),
            Self::Workspace(_) => Some(vec!["--workspace"]),
        }
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        match self {
            Self::Nothing => false,
            Self::Crates(names) => names.contains(name),
            Self::Workspace(_) => true,
        }
    }

    pub(crate) fn describe(&self) -> String {
        match self {
            Self::Nothing => "no crate affected".to_string(),
            Self::Crates(names) => {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                format!("affected crates: {}", names.join(", "))
            }
            Self::Workspace(why) => format!("the whole workspace: {why}"),
        }
    }
}

/// The crates of the workspace.
#[derive(Debug, Default)]
struct Members {
    /// The name of each, by its directory.
    by_dir: BTreeMap<String, String>,
    /// Who depends on each, also in its tests alone.
    used_by: BTreeMap<String, BTreeSet<String>>,
}

impl Members {
    fn read(root: &Path) -> Result<Self, String> {
        let manifest = |dir: &str| -> Result<toml::Table, String> {
            let path = root.join(dir).join("Cargo.toml");
            let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            text.parse().map_err(|e| format!("{}: {e}", path.display()))
        };
        let workspace = manifest("")?;
        let dirs = workspace.get("workspace").and_then(|it| it.get("members"));
        let dirs = dirs
            .and_then(toml::Value::as_array)
            .ok_or("Cargo.toml lists no workspace members")?;
        let mut found = Self::default();
        for dir in dirs.iter().filter_map(toml::Value::as_str) {
            let crate_ = manifest(dir)?;
            let name = crate_.get("package").and_then(|it| it.get("name"));
            let name = name
                .and_then(toml::Value::as_str)
                .ok_or_else(|| format!("{dir}/Cargo.toml names no package"))?;
            found.by_dir.insert(dir.to_string(), name.to_string());
            for dependency in dependencies(&crate_) {
                let users = found.used_by.entry(dependency).or_default();
                users.insert(name.to_string());
            }
        }
        Ok(found)
    }

    /// What a change to the files `changed` affects.
    fn affected<S: AsRef<str>>(&self, changed: &[S]) -> Scope {
        let mut waiting: Vec<&str> = Vec::new();
        for path in changed.iter().map(AsRef::as_ref) {
            if EVERYTHING.contains(&path) {
                return Scope::Workspace(format!("{path} changed"));
            }
            if let Some((prefix, name)) = HELD_BY.iter().find(|(it, _)| path.starts_with(it)) {
                if name.is_empty() {
                    return Scope::Workspace(format!("{prefix} changed"));
                }
                waiting.push(name);
            }
            let inside = |dir: &str| {
                let rest = path.strip_prefix(dir);
                rest.is_some_and(|rest| rest.starts_with('/'))
            };
            let mut dirs = self.by_dir.iter();
            waiting.extend(dirs.find(|(dir, _)| inside(dir)).map(|it| it.1.as_str()));
        }
        let mut affected = BTreeSet::new();
        while let Some(name) = waiting.pop() {
            if affected.insert(name.to_string()) {
                let users = self.used_by.get(name).into_iter().flatten();
                waiting.extend(users.map(String::as_str));
            }
        }
        if affected.is_empty() {
            Scope::Nothing
        } else {
            Scope::Crates(affected)
        }
    }
}

/// The names of whatever `manifest` depends on, for any target, in its tests and its build too.
fn dependencies(manifest: &toml::Table) -> BTreeSet<String> {
    let targets = manifest.get("target").and_then(toml::Value::as_table);
    let targets = targets.into_iter().flat_map(toml::Table::values);
    let tables = targets.filter_map(toml::Value::as_table).chain([manifest]);
    let kinds = ["dependencies", "dev-dependencies", "build-dependencies"];
    tables
        .flat_map(|table| kinds.iter().filter_map(|kind| table.get(*kind)))
        .filter_map(toml::Value::as_table)
        .flat_map(|table| table.keys().cloned())
        .collect()
}

/// The lines `git` prints for `args`.
fn git(root: &Path, args: &[&str]) -> Result<Vec<String>, String> {
    let out = Command::new("git")
        .args(["-c", "core.quotePath=false"])
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git {}: {}", args.join(" "), why.trim()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text.lines().map(str::to_string).collect())
}

/// What the working tree changes since it left `main`, commits and files not yet added included.
/// The whole workspace where there is no `origin/main` to compare it with.
pub(crate) fn of_the_working_tree(root: &Path) -> Result<Scope, String> {
    let left = match git(root, &["merge-base", "HEAD", "origin/main"]) {
        Ok(lines) => lines.into_iter().next().unwrap_or_default(),
        Err(why) => return Ok(Scope::Workspace(why)),
    };
    // Both names of a file that moved: the crate it left is affected too.
    let mut changed = git(root, &["diff", "--name-only", "--no-renames", &left])?;
    changed.extend(git(root, &["ls-files", "--others", "--exclude-standard"])?);
    Ok(Members::read(root)?.affected(&changed))
}

/// `cargo xtask scope --base <commit> --head <commit>`: what a pull request affects, for the steps
/// of `ci.yml` that come after (`run_rust` and `packages`).
pub(crate) fn run(root: &Path, args: &[String]) -> Result<(), String> {
    let value = |name: &str| {
        let at = args.iter().position(|it| it == name);
        at.and_then(|at| args.get(at + 1))
            .filter(|it| !it.is_empty())
            .ok_or("usage: cargo xtask scope --base <commit> --head <commit>")
    };
    let range = format!("{}...{}", value("--base")?, value("--head")?);
    let changed = git(root, &["diff", "--name-only", "--no-renames", &range])?;
    let scope = Members::read(root)?.affected(&changed);
    let packages = scope.packages();
    let told = format!(
        "run_rust={}\npackages={}\n",
        packages.is_some(),
        packages.unwrap_or_default().join(" ")
    );
    print!("{told}");
    println!("[xtask] {}", scope.describe());
    let tell = |file: &str, text: &str| -> Result<(), String> {
        let Some(path) = env::var_os(file) else {
            return Ok(());
        };
        let open = OpenOptions::new().append(true).create(true).open(path);
        open.and_then(|mut it| it.write_all(text.as_bytes()))
            .map_err(|e| format!("{file}: {e}"))
    };
    tell("GITHUB_OUTPUT", &told)?;
    let summary = format!("### CI scope\n\n{}\n", scope.describe());
    tell("GITHUB_STEP_SUMMARY", &summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn members() -> Result<Members, String> {
        Members::read(&crate::workspace_root()?)
    }

    fn names(scope: &Scope) -> Vec<&str> {
        let packages = scope.packages().unwrap_or_default();
        packages.into_iter().filter(|it| *it != "-p").collect()
    }

    #[test]
    fn a_change_reaches_whoever_depends_on_the_crate() -> Result<(), String> {
        let members = members()?;
        let scope = members.affected(&["crates/uo-world/src/lib.rs"]);
        assert_eq!(
            names(&scope),
            ["uo-bench", "uo-server", "uo-smoke", "uo-world"]
        );
        let scope = members.affected(&["crates/uo-types/src/lib.rs"]);
        assert!(scope.has("uo-types") && scope.has("uo-ecsr") && scope.has("uo-server"));
        assert_eq!(names(&members.affected(&["xtask/src/main.rs"])), ["xtask"]);
        Ok(())
    }

    #[test]
    fn documents_and_scripts_affect_no_crate() -> Result<(), String> {
        let members = members()?;
        let files = ["README.md", "scripts/agent/land", "docs/rfcs/README.md"];
        assert_eq!(members.affected(&files), Scope::Nothing);
        assert_eq!(members.affected::<&str>(&[]), Scope::Nothing);
        assert_eq!(Scope::Nothing.packages(), None);
        // A name that only starts like a crate's.
        assert_eq!(members.affected(&["crates/uo-world.md"]), Scope::Nothing);
        Ok(())
    }

    #[test]
    fn what_every_crate_is_built_with_affects_them_all() -> Result<(), String> {
        let members = members()?;
        for file in ["Cargo.lock", ".cargo/config.toml"] {
            let scope = members.affected(&["xtask/src/main.rs", file]);
            assert!(matches!(scope, Scope::Workspace(_)), "{file}");
            assert_eq!(scope.packages(), Some(vec!["--workspace"]));
        }
        Ok(())
    }

    #[test]
    fn files_that_tests_of_a_crate_read_count_as_its_own() -> Result<(), String> {
        let members = members()?;
        for (_, name) in HELD_BY.iter().filter(|(_, name)| !name.is_empty()) {
            assert!(members.by_dir.values().any(|it| it == name), "{name}");
        }
        assert!(members.affected(&["data/places/x.toml"]).has("uo-world"));
        assert_eq!(names(&members.affected(&["fuzz/Cargo.toml"])), ["xtask"]);
        let scope = members.affected(&["uo-server.example.toml"]);
        assert_eq!(names(&scope), ["uo-server"]);
        Ok(())
    }

    #[test]
    fn dependencies_of_tests_and_of_one_target_count() -> Result<(), String> {
        let manifest = "[dependencies]\na = \"1\"\nb.workspace = true\n\
                        [dev-dependencies]\nc = \"1\"\n\
                        [target.'cfg(unix)'.dependencies]\nd = \"1\"\n";
        let manifest = manifest.parse().map_err(|e| format!("{e}"))?;
        let found: Vec<String> = dependencies(&manifest).into_iter().collect();
        assert_eq!(found, ["a", "b", "c", "d"]);
        Ok(())
    }
}
