//! `cargo xtask roadmap sync`: the state of each slice of `docs/roadmap.toml`, from the issues it
//! links (RFC-0056 §8).
//!
//! [`plan`] decides over data alone and [`rewrite`] changes only what was derived, so the rest of
//! the manifest keeps its bytes. `gh` is asked at the edge ([`ask_issues`], [`ask_files`]) and
//! nowhere else: the pages and their guard read the manifest and never the network.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::ops::Range;
use std::path::Path;
use std::process::Command;

use serde_json::Value as Json;
use toml::Spanned;
use toml::de::{DeTable, DeValue};

use super::{MANIFEST, RFC_INDEX, RfcEntry, Roadmap, Slice, parse_rfc_index, parse_roadmap};

/// The repository whose issues the manifest links.
const OWNER: &str = "ds-shard";
/// Its name.
const REPO: &str = "dss";
/// The project whose `Status` says that work started (RFC-0039).
const PROJECT: u64 = 1;
/// The most evidence paths written for a slice that became `done`.
const MAX_EVIDENCE: usize = 4;

/// What GitHub says of one linked issue.
#[derive(Debug, Clone, Default)]
struct Issue {
    title: String,
    open: bool,
    /// Closed as completed. One closed as not planned or as a duplicate is neither this nor open.
    completed: bool,
    /// In Progress or In Review on the board, or with an open pull request.
    started: bool,
    /// The merged pull requests of this repository that closed it.
    merged: Vec<u32>,
}

impl Issue {
    /// An epic stays open for as long as its area has work, so it decides nothing.
    fn is_epic(&self) -> bool {
        self.title.starts_with("Epic")
    }

    /// Closing a decision says what to build, not that it was built.
    fn is_decision(&self) -> bool {
        self.title.starts_with("decision:")
    }
}

/// One file of a merged pull request.
#[derive(Debug, Clone)]
struct ChangedFile {
    path: String,
    added: bool,
    lines: u64,
}

/// A slice, by its subsystem and its place in it.
type At = (usize, usize);

/// One slice whose state is not what its issues say.
#[derive(Debug, PartialEq, Eq)]
struct Change {
    at: At,
    to: &'static str,
    /// Paths to write, when the slice had none and `done` asks for them.
    evidence: Vec<String>,
}

/// Everything `sync` would write, and what it leaves to a person.
#[derive(Debug, Default)]
struct Plan {
    changes: Vec<Change>,
    notes: Vec<String>,
    completed: BTreeSet<u32>,
    epics: BTreeSet<u32>,
}

/// Brings the manifest up to its issues and writes the pages again. With `check`, only says what
/// is behind, and fails if anything is.
pub(super) fn run(root: &Path, check: bool) -> Result<(), String> {
    let read = |rel: &str| {
        fs::read_to_string(root.join(rel)).map_err(|e| format!("roadmap-sync: {rel}: {e}"))
    };
    let text = read(MANIFEST)?;
    let rfcs = parse_rfc_index(&read(RFC_INDEX)?);
    let exists = |rel: &str| root.join(rel).exists();
    let roadmap = valid(&text, &rfcs, &exists)?;

    let linked: BTreeSet<u32> = slices(&roadmap)
        .flat_map(|(_, it)| &it.issues)
        .copied()
        .collect();
    let issues = ask_issues(root, &linked)?;
    let files = ask_files(root, &closers_to_ask(&roadmap, &issues))?;
    let plan = plan(&roadmap, &rfcs, &issues, &files, &exists);

    for change in &plan.changes {
        println!("[xtask] roadmap: {}", describe(&roadmap, change));
    }
    for note in &plan.notes {
        println!("[xtask] roadmap: left to a person: {note}");
    }
    let wanted = rewrite(&text, &roadmap, &plan)?;
    if wanted == text {
        println!("[xtask] roadmap: {MANIFEST} says what its issues say");
        return Ok(());
    }
    if check {
        return Err(format!(
            "roadmap-sync: {MANIFEST} is behind its issues: run `cargo xtask roadmap sync`"
        ));
    }
    valid(&wanted, &rfcs, &exists)?;
    fs::write(root.join(MANIFEST), wanted).map_err(|e| format!("roadmap-sync: {MANIFEST}: {e}"))?;
    println!("[xtask] wrote {MANIFEST}");
    super::run(root)
}

fn valid(
    text: &str,
    rfcs: &BTreeMap<u16, RfcEntry>,
    exists: &dyn Fn(&str) -> bool,
) -> Result<Roadmap, String> {
    let roadmap = parse_roadmap(text)?;
    let problems = super::validate(&roadmap, rfcs, exists);
    if problems.is_empty() {
        return Ok(roadmap);
    }
    Err(format!(
        "roadmap-sync: {MANIFEST} has errors:\n  {}",
        problems.join("\n  ")
    ))
}

fn slices(roadmap: &Roadmap) -> impl Iterator<Item = (At, &Slice)> {
    let subsystems = roadmap.subsystems.iter().enumerate();
    subsystems.flat_map(|(i, sub)| {
        let own = sub.slices.iter().enumerate();
        own.map(move |(j, slice)| ((i, j), slice))
    })
}

fn describe(roadmap: &Roadmap, change: &Change) -> String {
    let sub = &roadmap.subsystems[change.at.0];
    let slice = &sub.slices[change.at.1];
    let mut line = format!(
        "{} [{}] {}: {} -> {}",
        sub.id, slice.stage, slice.title, slice.state, change.to
    );
    if !change.evidence.is_empty() {
        line.push_str(&format!(" ({})", change.evidence.join(", ")));
    }
    line
}

// --- Deciding ------------------------------------------------------------------------------

/// What the linked issues make of a slice, or `None` when they say nothing and it stays as written.
fn derived_state(slice: &Slice, issues: &BTreeMap<u32, Issue>) -> Option<&'static str> {
    let linked = slice.issues.iter().filter_map(|n| issues.get(n));
    let counted: Vec<&Issue> = linked.filter(|it| !it.is_epic()).collect();
    let mut work = counted.iter().filter(|it| !it.is_decision()).peekable();
    if work.peek().is_some() && counted.iter().all(|it| it.completed) {
        return Some("done");
    }
    let reopened = slice.state == "done" && counted.iter().any(|it| it.open);
    if reopened || work.any(|it| it.completed || it.started) {
        return Some("in_progress");
    }
    None
}

/// The pull requests whose files are needed: those that closed the issues of slices that become
/// `done` with no evidence written.
fn closers_to_ask(roadmap: &Roadmap, issues: &BTreeMap<u32, Issue>) -> BTreeSet<u32> {
    slices(roadmap)
        .map(|(_, slice)| slice)
        .filter(|it| it.state != "done" && it.evidence.is_empty())
        .filter(|it| derived_state(it, issues) == Some("done"))
        .flat_map(|it| closers(it, issues))
        .collect()
}

fn closers(slice: &Slice, issues: &BTreeMap<u32, Issue>) -> BTreeSet<u32> {
    let linked = slice.issues.iter().filter_map(|n| issues.get(n));
    let counted = linked.filter(|it| !it.is_epic());
    counted.flat_map(|it| it.merged.iter().copied()).collect()
}

fn plan(
    roadmap: &Roadmap,
    rfcs: &BTreeMap<u16, RfcEntry>,
    issues: &BTreeMap<u32, Issue>,
    files: &BTreeMap<u32, Vec<ChangedFile>>,
    exists: &dyn Fn(&str) -> bool,
) -> Plan {
    let numbers = |wanted: &dyn Fn(&Issue) -> bool| -> BTreeSet<u32> {
        let found = issues.iter().filter(|(_, it)| wanted(it));
        found.map(|(n, _)| *n).collect()
    };
    let mut plan = Plan {
        completed: numbers(&|it| it.completed && !it.is_epic()),
        epics: numbers(&Issue::is_epic),
        ..Plan::default()
    };
    for (at, slice) in slices(roadmap) {
        let mut note = |why: String| {
            let id = &roadmap.subsystems[at.0].id;
            let line = format!("{id} [{}] {}: {why}", slice.stage, slice.title);
            plan.notes.push(line);
        };
        for n in &slice.issues {
            let it = issues.get(n).cloned().unwrap_or_default();
            if !it.open && !it.completed && !it.is_epic() {
                note(format!(
                    "#{n} was closed without being done: unlink it, or say what is left"
                ));
            }
        }
        let Some(to) = derived_state(slice, issues) else {
            let mut counted = slice.issues.iter().filter_map(|n| issues.get(n));
            if slice.state != "done" && counted.any(|it| it.is_decision() && it.completed) {
                note("a decision it links was taken: say its state by hand".to_string());
            }
            continue;
        };
        if to == slice.state {
            continue;
        }
        let mut evidence = Vec::new();
        if to == "done" {
            let suggested = |n: &&u16| rfcs.get(n).is_some_and(|it| it.status == "Suggested");
            if let Some(rfc) = slice.rfcs.iter().find(suggested) {
                note(format!(
                    "its issues are done, but it cites RFC-{rfc:04}, still Suggested"
                ));
                continue;
            }
            if slice.evidence.is_empty() {
                let closers = closers(slice, issues);
                evidence = evidence_of(closers.iter().filter_map(|n| files.get(n)), exists);
                if evidence.is_empty() {
                    note(
                        "its issues are done, but no merged pull request shows a file".to_string(),
                    );
                    continue;
                }
            }
        }
        plan.changes.push(Change { at, to, evidence });
    }
    plan
}

/// How well a path shows that something was built (lower is better), or `None` for what a command
/// writes.
fn rank(path: &str) -> Option<u8> {
    const GENERATED: [&str; 4] = [
        "docs/reference/",
        "docs/design/catalogs/",
        "Cargo.lock",
        MANIFEST,
    ];
    const SOURCE: [&str; 4] = ["crates/", "data/", "scripts/", "xtask/"];
    if GENERATED.iter().any(|it| path.starts_with(it)) {
        return None;
    }
    if path.starts_with("docs/") || path.ends_with(".md") {
        return Some(2);
    }
    let test = path.contains("/tests/") || path.ends_with("/tests.rs") || path.contains(".test.");
    let source = SOURCE.iter().any(|it| path.starts_with(it));
    Some(if source && !test { 0 } else { 1 })
}

/// A few files that show the work: of the best rank there is, the new ones first, then those that
/// changed most.
fn evidence_of<'a>(
    files: impl Iterator<Item = &'a Vec<ChangedFile>>,
    exists: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut ranked: Vec<_> = files
        .flatten()
        .filter(|it| exists(&it.path))
        .filter_map(|it| {
            let rank = rank(&it.path)?;
            Some((rank, !it.added, Reverse(it.lines), it.path.as_str()))
        })
        .collect();
    ranked.sort_unstable();
    let best = ranked.first().map(|it| it.0);
    let mut paths: Vec<String> = Vec::new();
    for (rank, _, _, path) in ranked {
        if Some(rank) == best && !paths.iter().any(|it| it == path) {
            paths.push(path.to_string());
        }
    }
    paths.truncate(MAX_EVIDENCE);
    paths
}

// --- Writing -------------------------------------------------------------------------------

/// `text` with the plan written into it. Every other byte stays.
fn rewrite(text: &str, roadmap: &Roadmap, plan: &Plan) -> Result<String, String> {
    let lost = |what: &str| format!("roadmap-sync: {MANIFEST}: no {what} where it was read");
    let document = DeTable::parse(text).map_err(|e| format!("{MANIFEST}: invalid TOML: {e}"))?;
    let document = document.get_ref();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();

    for change in &plan.changes {
        let (i, j) = change.at;
        let slice = document
            .get("subsystems")
            .and_then(|it| it.get_ref().get(i))
            .and_then(|it| it.get_ref().get("slices"))
            .and_then(|it| it.get_ref().get(j))
            .and_then(|it| it.get_ref().as_table())
            .ok_or_else(|| lost("slice"))?;
        let state = slice.get("state").ok_or_else(|| lost("state"))?;
        edits.push((state.span(), format!("\"{}\"", change.to)));
        if change.evidence.is_empty() {
            continue;
        }
        let paths: String = change
            .evidence
            .iter()
            .map(|it| format!("  {it:?},\n"))
            .collect();
        let list = format!("[\n{paths}]");
        if let Some(empty) = slice.get("evidence") {
            edits.push((empty.span(), list));
        } else {
            let issues = slice.get("issues").ok_or_else(|| lost("issues"))?;
            let end = end_of_line(text, issues.span().end);
            edits.push((end..end, format!("\nevidence = {list}")));
        }
    }

    let lists = [
        ("completed", &plan.completed, &roadmap.completed),
        ("epics", &plan.epics, &roadmap.epics),
    ];
    match document
        .get("github")
        .and_then(|it| it.get_ref().as_table())
    {
        Some(table) => {
            for (key, wanted, written) in lists {
                let value: &Spanned<DeValue<'_>> = table.get(key).ok_or_else(|| lost(key))?;
                if wanted != written {
                    edits.push((value.span(), format!("{:?}", Vec::from_iter(wanted))));
                }
            }
        }
        None => {
            let mut table = "\n[github]\n".to_string();
            for (key, wanted, _) in lists {
                table.push_str(&format!("{key} = {:?}\n", Vec::from_iter(wanted)));
            }
            edits.push((text.len()..text.len(), table));
        }
    }

    edits.sort_by_key(|(at, _)| Reverse(at.start));
    let mut out = text.to_string();
    for (at, new) in edits {
        out.replace_range(at, &new);
    }
    Ok(out)
}

fn end_of_line(text: &str, from: usize) -> usize {
    text[from..].find('\n').map_or(text.len(), |it| from + it)
}

// --- Asking GitHub -------------------------------------------------------------------------

/// Every linked issue, in one query. A token that cannot read the project still gets the issues
/// and their pull requests, so what only the board knows is then missing, and said to be.
fn ask_issues(root: &Path, numbers: &BTreeSet<u32>) -> Result<BTreeMap<u32, Issue>, String> {
    const STATUS: &str = "projectItems(first: 10) { nodes { project { number } \
        fieldValueByName(name: \"Status\") { ... on ProjectV2ItemFieldSingleSelectValue { name } } } }";
    if numbers.is_empty() {
        return Ok(BTreeMap::new());
    }
    let asked: String = numbers
        .iter()
        .map(|n| format!("i{n}: issue(number: {n}) {{ ...linked }} "))
        .collect();
    let query = |status: &str| {
        format!(
            "query {{ repository(owner: \"{OWNER}\", name: \"{REPO}\") {{ {asked} }} }} \
             fragment linked on Issue {{ number title state stateReason {status} \
             closedByPullRequestsReferences(first: 10, includeClosedPrs: true) \
             {{ nodes {{ number state repository {{ nameWithOwner }} }} }} }}"
        )
    };
    let answer = ask(root, &query(STATUS)).or_else(|why| {
        println!("[xtask] roadmap: asking again without the board's status: {why}");
        ask(root, &query(""))
    })?;
    read_issues(&answer)
}

fn read_issues(answer: &Json) -> Result<BTreeMap<u32, Issue>, String> {
    let here = format!("{OWNER}/{REPO}");
    let mut issues = BTreeMap::new();
    for it in members(answer)? {
        let open = it["state"] == "OPEN";
        let pulls = nodes(&it["closedByPullRequestsReferences"]);
        let on_board = nodes(&it["projectItems"]).iter().any(|item| {
            let status = item["fieldValueByName"]["name"].as_str();
            item["project"]["number"] == PROJECT
                && matches!(status, Some("In Progress" | "In Review"))
        });
        let merged = pulls
            .iter()
            .filter(|p| p["state"] == "MERGED" && p["repository"]["nameWithOwner"] == *here);
        let issue = Issue {
            title: it["title"].as_str().unwrap_or_default().to_string(),
            open,
            // GitHub gave no reason to what was closed before it had reasons.
            completed: !open && matches!(it["stateReason"].as_str(), None | Some("COMPLETED")),
            started: open && (on_board || pulls.iter().any(|p| p["state"] == "OPEN")),
            merged: merged.filter_map(number).collect(),
        };
        let n = number(it).ok_or("roadmap-sync: GitHub answered an issue with no number")?;
        issues.insert(n, issue);
    }
    Ok(issues)
}

/// The files of the pull requests, in one query.
fn ask_files(
    root: &Path,
    numbers: &BTreeSet<u32>,
) -> Result<BTreeMap<u32, Vec<ChangedFile>>, String> {
    if numbers.is_empty() {
        return Ok(BTreeMap::new());
    }
    let asked: String = numbers
        .iter()
        .map(|n| format!("p{n}: pullRequest(number: {n}) {{ ...changed }} "))
        .collect();
    let answer = ask(
        root,
        &format!(
            "query {{ repository(owner: \"{OWNER}\", name: \"{REPO}\") {{ {asked} }} }} \
             fragment changed on PullRequest {{ number files(first: 100) \
             {{ nodes {{ path additions deletions changeType }} }} }}"
        ),
    )?;
    let mut files = BTreeMap::new();
    for it in members(&answer)? {
        let changed = nodes(&it["files"]).iter().map(|file| ChangedFile {
            path: file["path"].as_str().unwrap_or_default().to_string(),
            added: file["changeType"] == "ADDED",
            lines: ["additions", "deletions"]
                .iter()
                .filter_map(|key| file[key].as_u64())
                .sum(),
        });
        let n = number(it).ok_or("roadmap-sync: GitHub answered a pull request with no number")?;
        files.insert(n, changed.collect());
    }
    Ok(files)
}

fn number(it: &Json) -> Option<u32> {
    it["number"].as_u64().and_then(|n| u32::try_from(n).ok())
}

fn nodes(connection: &Json) -> &[Json] {
    connection["nodes"].as_array().map_or(&[], Vec::as_slice)
}

fn members(answer: &Json) -> Result<impl Iterator<Item = &Json>, String> {
    answer["data"]["repository"]
        .as_object()
        .map(|it| it.values())
        .ok_or_else(|| "roadmap-sync: GitHub answered with no repository".to_string())
}

fn ask(root: &Path, query: &str) -> Result<Json, String> {
    let out = Command::new("gh")
        .args(["api", "graphql", "-f", &format!("query={query}")])
        .current_dir(root)
        .output()
        .map_err(|e| format!("roadmap-sync: failed to run gh: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("roadmap-sync: gh: {}", why.trim()));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("roadmap-sync: gh: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A manifest with one subsystem and these slices, each `state`, `issues` and any other lines.
    fn manifest(slices: &[(&str, &str, &str)]) -> String {
        let mut text = r#"# Escrito à mão.

[[stages]]
id = "pt2"
short = "PT2"
name = "Playtest 2"
goal = "Polir"

[[groups]]
id = "ops"
name = "Operação"

[[subsystems]]
id = "perf"
group = "ops"
name = "Perf"
"#
        .to_string();
        for (state, issues, rest) in slices {
            text.push_str(&format!(
                "\n[[subsystems.slices]]\nstage = \"pt2\"\ntitle = \"Fatia\"\n\
                 state   = \"{state}\" # à mão\nissues = [{issues}]  # ligadas\n{rest}"
            ));
        }
        text
    }

    fn open() -> Issue {
        Issue {
            title: "uo-world: something".to_string(),
            open: true,
            ..Issue::default()
        }
    }

    fn started() -> Issue {
        Issue {
            started: true,
            ..open()
        }
    }

    fn done_by(pull: u32) -> Issue {
        Issue {
            open: false,
            completed: true,
            merged: vec![pull],
            ..open()
        }
    }

    fn not_planned() -> Issue {
        Issue {
            open: false,
            ..open()
        }
    }

    fn titled(title: &str, issue: Issue) -> Issue {
        Issue {
            title: title.to_string(),
            ..issue
        }
    }

    /// The state `issues`, numbered from 1, make of a slice written as `state`.
    fn derived(state: &str, issues: &[Issue]) -> Result<Option<&'static str>, String> {
        let numbers: Vec<String> = (1..=issues.len()).map(|n| n.to_string()).collect();
        let roadmap = parse_roadmap(&manifest(&[(state, &numbers.join(", "), "")]))?;
        let issues = (1..).zip(issues.iter().cloned()).collect();
        Ok(derived_state(&roadmap.subsystems[0].slices[0], &issues))
    }

    #[test]
    fn the_state_of_a_slice_follows_its_issues() -> Result<(), String> {
        let epic = || titled("Epic: Governança", started());
        let decision = |it| titled("decision: six races (RFC-0060)", it);
        let cases = [
            ("no issue", "specced", vec![], None),
            ("none started", "paper", vec![open(), open()], None),
            (
                "all done",
                "specced",
                vec![done_by(1), done_by(2)],
                Some("done"),
            ),
            (
                "some done",
                "idea",
                vec![done_by(1), open()],
                Some("in_progress"),
            ),
            (
                "one started",
                "specced",
                vec![open(), started()],
                Some("in_progress"),
            ),
            ("not planned", "specced", vec![not_planned()], None),
            (
                "done and not planned",
                "specced",
                vec![done_by(1), not_planned()],
                Some("in_progress"),
            ),
            (
                "reopened",
                "done",
                vec![done_by(1), open()],
                Some("in_progress"),
            ),
            (
                "the only one reopened",
                "done",
                vec![open()],
                Some("in_progress"),
            ),
            ("an epic alone", "specced", vec![epic()], None),
            (
                "an epic beside done work",
                "specced",
                vec![done_by(1), epic()],
                Some("done"),
            ),
            (
                "an epic beside work not started",
                "specced",
                vec![open(), epic()],
                None,
            ),
            (
                "a decision taken",
                "paper",
                vec![decision(done_by(1))],
                None,
            ),
            (
                "a decision still open",
                "paper",
                vec![decision(open()), done_by(1)],
                Some("in_progress"),
            ),
            (
                "a decision and its work",
                "paper",
                vec![decision(done_by(1)), done_by(2)],
                Some("done"),
            ),
        ];
        for (case, state, issues, wanted) in cases {
            assert_eq!(derived(state, &issues)?, wanted, "{case}");
        }
        Ok(())
    }

    fn rfcs() -> BTreeMap<u16, RfcEntry> {
        parse_rfc_index("| [0002](0002-future.md) | Future | Suggested |")
    }

    fn changed(path: &str, added: bool, lines: u64) -> ChangedFile {
        ChangedFile {
            path: path.to_string(),
            added,
            lines,
        }
    }

    #[test]
    fn evidence_prefers_new_source_that_still_exists() {
        let pull = vec![
            changed("docs/rfcs/0022-performance-pipeline.md", true, 900),
            changed("docs/reference/code/uo-bench.md", true, 900),
            changed("Cargo.lock", false, 900),
            changed("crates/uo-bench/AGENTS.md", false, 900),
            changed("crates/uo-bench/src/tests/load.rs", true, 900),
            changed("crates/uo-bench/src/gone.rs", true, 900),
            changed("crates/uo-server/src/main.rs", false, 13),
            changed("crates/uo-bench/scenarios/minds.toml", true, 8),
            changed("crates/uo-bench/scenarios/compaction.toml", true, 76),
        ];
        let exists = |path: &str| !path.ends_with("gone.rs");
        assert_eq!(
            evidence_of([&pull, &pull].into_iter(), &exists),
            [
                "crates/uo-bench/scenarios/compaction.toml",
                "crates/uo-bench/scenarios/minds.toml",
                "crates/uo-server/src/main.rs",
            ]
        );
        let docs = vec![pull[0].clone(), pull[1].clone()];
        assert_eq!(
            evidence_of([&docs].into_iter(), &exists),
            ["docs/rfcs/0022-performance-pipeline.md"]
        );
    }

    #[test]
    fn done_waits_for_evidence_and_for_its_rfc() -> Result<(), String> {
        let text = manifest(&[
            ("specced", "1", ""),
            ("specced", "2", ""),
            ("specced", "2", "rfcs = [2]\n"),
            ("in_progress", "1", "evidence = [\"a.rs\"]\n"),
        ]);
        let roadmap = parse_roadmap(&text)?;
        let issues = BTreeMap::from([(1, done_by(10)), (2, done_by(20))]);
        // The last slice has its evidence, so only the pull requests of the others are asked for.
        assert_eq!(closers_to_ask(&roadmap, &issues), BTreeSet::from([10, 20]));
        let files = BTreeMap::from([(20, vec![changed("crates/a/src/lib.rs", true, 1)])]);
        let plan = plan(&roadmap, &rfcs(), &issues, &files, &|_| true);
        let done = |j, evidence: &[&str]| Change {
            at: (0, j),
            to: "done",
            evidence: evidence.iter().map(ToString::to_string).collect(),
        };
        assert_eq!(
            plan.changes,
            [done(1, &["crates/a/src/lib.rs"]), done(3, &[])]
        );
        assert_eq!(plan.notes.len(), 2, "{:?}", plan.notes);
        assert!(plan.notes[0].contains("no merged pull request"));
        assert!(plan.notes[1].contains("RFC-0002"));
        Ok(())
    }

    #[test]
    fn only_what_is_derived_changes_in_the_manifest() -> Result<(), String> {
        let before = manifest(&[
            ("specced", "1, 3", "notes = \"state = \\\"specced\\\"\"\n"),
            ("paper", "2", "evidence = []\n"),
            ("idea", "4", ""),
        ]);
        let issues = BTreeMap::from([
            (1, done_by(10)),
            (2, done_by(10)),
            (3, titled("Epic: Perf", open())),
            (4, open()),
        ]);
        let files = BTreeMap::from([(10, vec![changed("crates/a/src/lib.rs", true, 1)])]);
        let sync = |text: &str| {
            let roadmap = parse_roadmap(text)?;
            let plan = plan(&roadmap, &rfcs(), &issues, &files, &|_| true);
            rewrite(text, &roadmap, &plan)
        };
        let after = sync(&before)?;

        let evidence = "evidence = [\n  \"crates/a/src/lib.rs\",\n]";
        let mut wanted = before
            .replacen("\"specced\" # à mão", "\"done\" # à mão", 1)
            .replacen("\"paper\"", "\"done\"", 1)
            .replacen("# ligadas\n", &format!("# ligadas\n{evidence}\n"), 1)
            .replacen("evidence = []", evidence, 1);
        wanted.push_str("\n[github]\ncompleted = [1, 2]\nepics = [3]\n");
        assert_eq!(after, wanted);
        assert_eq!(sync(&after)?, after, "a second run changes nothing");

        let roadmap = parse_roadmap(&after)?;
        assert_eq!(roadmap.issues_of("pt2"), (2, 3));
        Ok(())
    }

    #[test]
    fn reads_what_github_answers() -> Result<(), String> {
        let raw = r#"{"data": {"repository": {
          "i1": {"number": 1, "title": "a", "state": "CLOSED", "stateReason": "COMPLETED",
            "projectItems": {"nodes": []},
            "closedByPullRequestsReferences": {"nodes": [
              {"number": 10, "state": "MERGED", "repository": {"nameWithOwner": "ds-shard/dss"}},
              {"number": 11, "state": "MERGED", "repository": {"nameWithOwner": "ds-shard/dss-client"}},
              {"number": 12, "state": "CLOSED", "repository": {"nameWithOwner": "ds-shard/dss"}}]}},
          "i2": {"number": 2, "title": "b", "state": "CLOSED", "stateReason": "NOT_PLANNED"},
          "i3": {"number": 3, "title": "c", "state": "OPEN", "stateReason": null,
            "projectItems": {"nodes": [
              {"project": {"number": 1}, "fieldValueByName": {"name": "In Progress"}}]}},
          "i4": {"number": 4, "title": "d", "state": "OPEN", "stateReason": "REOPENED",
            "projectItems": {"nodes": [
              {"project": {"number": 1}, "fieldValueByName": {"name": "Ready"}},
              {"project": {"number": 2}, "fieldValueByName": {"name": "In Progress"}}]}},
          "i5": {"number": 5, "title": "e", "state": "OPEN", "stateReason": null,
            "closedByPullRequestsReferences": {"nodes": [{"number": 13, "state": "OPEN"}]}}
        }}}"#;
        let answer: Json = serde_json::from_str(raw).map_err(|e| e.to_string())?;
        let issues = read_issues(&answer)?;
        assert_eq!(issues[&1].merged, [10]);
        let seen = |n: u32| (issues[&n].open, issues[&n].completed, issues[&n].started);
        assert_eq!(seen(1), (false, true, false));
        assert_eq!(seen(2), (false, false, false));
        assert_eq!(seen(3), (true, false, true));
        assert_eq!(seen(4), (true, false, false));
        assert_eq!(seen(5), (true, false, true));
        Ok(())
    }
}
