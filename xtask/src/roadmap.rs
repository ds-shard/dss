//! `docs/reference/roadmap/`: the shard maturity matrix generated from `docs/roadmap.toml`, and
//! `roadmap-guard`, which validates the manifest and fails when the generated pages drift
//! (RFC-0056).
//!
//! `docs/roadmap.toml` owns the taxonomy (progressive stages, visual groups, subsystems and their
//! slices). RFC statuses come from `docs/rfcs/README.md`, never duplicated here. Evidence paths on
//! `done` slices are verified to exist on disk, and `done` slices may not cite `Suggested` RFCs.
//! What the manifest says of its issues is written by [`sync`].

mod sync;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use toml::{Table, Value};

use crate::tables;

/// The command that writes these pages, as the guard names it.
const COMMAND: &str = "cargo xtask docs";
/// The source manifest.
const MANIFEST: &str = "docs/roadmap.toml";
/// Where the generated Markdown pages live.
const OUT_DIR: &str = "docs/reference/roadmap";
/// The RFC index (single owner of RFC statuses).
const RFC_INDEX: &str = "docs/rfcs/README.md";
/// From a page inside `docs/reference/roadmap/` to the repository root.
const UP: &str = "../../..";
/// From a page inside `docs/reference/roadmap/` to `docs/rfcs/`.
const TO_RFCS: &str = "../../rfcs";

/// Allowed slice states in display order.
const STATES: [&str; 5] = ["done", "in_progress", "specced", "paper", "idea"];

/// One progressive maturity stage (e.g. `pt1`, `alpha1`, `beta3`).
#[derive(Debug, Clone)]
struct Stage {
    id: String,
    short: String,
    name: String,
    goal: String,
}

/// One visual group of subsystems.
#[derive(Debug, Clone)]
struct Group {
    id: String,
    name: String,
}

/// One capability slice of a subsystem at a specific maturity stage.
#[derive(Debug, Clone)]
struct Slice {
    stage: String,
    title: String,
    state: String,
    rfcs: Vec<u16>,
    issues: Vec<u32>,
    evidence: Vec<String>,
    notes: Option<String>,
}

/// One granular shard subsystem.
#[derive(Debug, Clone)]
struct Subsystem {
    id: String,
    group: String,
    name: String,
    owner_crates: Vec<String>,
    slices: Vec<Slice>,
}

/// Parsed `docs/roadmap.toml`.
#[derive(Debug, Clone)]
struct Roadmap {
    stages: Vec<Stage>,
    groups: Vec<Group>,
    subsystems: Vec<Subsystem>,
    /// Linked issues closed as completed, epics aside, as `sync` last saw them.
    completed: BTreeSet<u32>,
    /// Linked issues that are epics.
    epics: BTreeSet<u32>,
}

impl Roadmap {
    /// How many of the issues linked by a stage's slices are done, and how many there are: each
    /// once, epics aside.
    fn issues_of(&self, stage: &str) -> (usize, usize) {
        let slices = self.subsystems.iter().flat_map(|it| &it.slices);
        let linked: BTreeSet<u32> = slices
            .filter(|it| it.stage == stage)
            .flat_map(|it| it.issues.iter().copied())
            .filter(|n| !self.epics.contains(n))
            .collect();
        (linked.intersection(&self.completed).count(), linked.len())
    }
}

/// One row from `docs/rfcs/README.md`.
#[derive(Debug, Clone)]
struct RfcEntry {
    number: u16,
    file: String,
    title: String,
    status: String,
}

/// Counts of slices per state.
#[derive(Debug, Default, Clone, Copy)]
struct Counts {
    done: usize,
    in_progress: usize,
    specced: usize,
    paper: usize,
    idea: usize,
}

impl Counts {
    fn add(&mut self, state: &str) {
        match state {
            "done" => self.done += 1,
            "in_progress" => self.in_progress += 1,
            "specced" => self.specced += 1,
            "paper" => self.paper += 1,
            "idea" => self.idea += 1,
            _ => {}
        }
    }

    fn total(&self) -> usize {
        self.done + self.in_progress + self.specced + self.paper + self.idea
    }

    fn pct_done(&self) -> usize {
        (self.done * 100).checked_div(self.total()).unwrap_or(0)
    }
}

/// `cargo xtask roadmap [sync [--check]]`.
pub(crate) fn command(root: &Path, args: &[String]) -> Result<(), String> {
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => run(root),
        ["sync"] => sync::run(root, false),
        ["sync", "--check"] => sync::run(root, true),
        _ => Err("roadmap takes nothing, `sync` or `sync --check`".to_string()),
    }
}

/// Generates all Markdown pages in `docs/reference/roadmap/`.
pub(crate) fn run(root: &Path) -> Result<(), String> {
    let dir = root.join(OUT_DIR);
    fs::create_dir_all(&dir).map_err(|e| format!("roadmap: {OUT_DIR}: {e}"))?;
    let wanted = render_all(root)?;
    for name in written(root)?.keys() {
        if !wanted.contains_key(name) {
            fs::remove_file(dir.join(name))
                .map_err(|e| format!("roadmap: {OUT_DIR}/{name}: {e}"))?;
            println!("[xtask] removed {OUT_DIR}/{name}");
        }
    }
    for (name, text) in &wanted {
        fs::write(dir.join(name), text).map_err(|e| format!("roadmap: {OUT_DIR}/{name}: {e}"))?;
        println!("[xtask] wrote {OUT_DIR}/{name}");
    }
    guard_roadmap(root)
}

/// Ratchet (RFC-0056): validates `docs/roadmap.toml` and ensures `docs/reference/roadmap/`
/// matches what `cargo xtask docs` generates. Also reports (without failing) any `in_progress`,
/// `specced` or `paper` slice that lists no issue.
pub(crate) fn guard_roadmap(root: &Path) -> Result<(), String> {
    let (roadmap, wanted) = load_and_render(root)?;
    for line in slices_without_issues(&roadmap) {
        eprintln!("[xtask] roadmap: open slice without issue: {line}");
    }
    let problems = tables::check(&wanted, &written(root)?);
    if problems.is_empty() {
        return Ok(());
    }
    Err(format!(
        "roadmap-guard: the pages in {OUT_DIR}/ are not what {MANIFEST} says. Run `{COMMAND}` \
         and commit what it writes (never edit a page by hand):\n  {}",
        problems.join("\n  ")
    ))
}

fn slices_without_issues(roadmap: &Roadmap) -> Vec<String> {
    let mut missing = Vec::new();
    for sub in &roadmap.subsystems {
        for slice in &sub.slices {
            if matches!(slice.state.as_str(), "in_progress" | "specced" | "paper")
                && slice.issues.is_empty()
            {
                missing.push(format!(
                    "{} [{}/{}] {}",
                    sub.id, slice.stage, slice.state, slice.title
                ));
            }
        }
    }
    missing
}

fn written(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let dir = root.join(OUT_DIR);
    if !dir.is_dir() {
        return Ok(BTreeMap::new());
    }
    tables::files_ending(&dir, ".md")
}

fn render_all(root: &Path) -> Result<BTreeMap<String, String>, String> {
    Ok(load_and_render(root)?.1)
}

fn load_and_render(root: &Path) -> Result<(Roadmap, BTreeMap<String, String>), String> {
    let toml_text =
        fs::read_to_string(root.join(MANIFEST)).map_err(|e| format!("roadmap: {MANIFEST}: {e}"))?;
    let rfc_text = fs::read_to_string(root.join(RFC_INDEX))
        .map_err(|e| format!("roadmap: {RFC_INDEX}: {e}"))?;
    let roadmap = parse_roadmap(&toml_text)?;
    let rfcs = parse_rfc_index(&rfc_text);
    let problems = validate(&roadmap, &rfcs, &|rel| root.join(rel).exists());
    if !problems.is_empty() {
        return Err(format!(
            "roadmap-guard: {MANIFEST} has errors:\n  {}",
            problems.join("\n  ")
        ));
    }
    let pages = render_pages(&roadmap, &rfcs);
    Ok((roadmap, pages))
}

// --- Parsing -------------------------------------------------------------------------------

fn parse_roadmap(text: &str) -> Result<Roadmap, String> {
    let table: Table = text
        .parse()
        .map_err(|e| format!("{MANIFEST}: invalid TOML: {e}"))?;

    let stages = array_of_tables(&table, "stages")?
        .into_iter()
        .map(|t| {
            Ok(Stage {
                id: req_str(t, "id", "stages")?,
                short: req_str(t, "short", "stages")?,
                name: req_str(t, "name", "stages")?,
                goal: req_str(t, "goal", "stages")?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    let groups = array_of_tables(&table, "groups")?
        .into_iter()
        .map(|t| {
            Ok(Group {
                id: req_str(t, "id", "groups")?,
                name: req_str(t, "name", "groups")?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    let subsystems = array_of_tables(&table, "subsystems")?
        .into_iter()
        .map(|t| {
            let id = req_str(t, "id", "subsystems")?;
            let ctx = format!("subsystems.{id}");
            let slices = opt_array_of_tables(t, "slices")?
                .into_iter()
                .map(|st| {
                    Ok(Slice {
                        stage: req_str(st, "stage", &ctx)?,
                        title: req_str(st, "title", &ctx)?,
                        state: req_str(st, "state", &ctx)?,
                        rfcs: opt_u16_vec(st, "rfcs", &ctx)?,
                        issues: opt_u32_vec(st, "issues", &ctx)?,
                        evidence: opt_str_vec(st, "evidence", &ctx)?,
                        notes: opt_str(st, "notes", &ctx)?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(Subsystem {
                id: id.clone(),
                group: req_str(t, "group", &ctx)?,
                name: req_str(t, "name", &ctx)?,
                owner_crates: opt_str_vec(t, "owner_crates", &ctx)?,
                slices,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    let seen = match table.get("github") {
        None => Table::new(),
        Some(Value::Table(it)) => it.clone(),
        Some(_) => return Err(format!("{MANIFEST}: `github` must be a table")),
    };
    let numbers =
        |key: &str| Ok::<_, String>(BTreeSet::from_iter(opt_u32_vec(&seen, key, "github")?));

    Ok(Roadmap {
        stages,
        groups,
        subsystems,
        completed: numbers("completed")?,
        epics: numbers("epics")?,
    })
}

fn array_of_tables<'a>(table: &'a Table, key: &str) -> Result<Vec<&'a Table>, String> {
    match table.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_table()
                    .ok_or_else(|| format!("{MANIFEST}: `{key}` entries must be tables"))
            })
            .collect(),
        Some(_) => Err(format!("{MANIFEST}: `{key}` must be an array of tables")),
        None => Err(format!("{MANIFEST}: missing `[[{key}]]`")),
    }
}

fn opt_array_of_tables<'a>(table: &'a Table, key: &str) -> Result<Vec<&'a Table>, String> {
    match table.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_table()
                    .ok_or_else(|| format!("{MANIFEST}: `{key}` entries must be tables"))
            })
            .collect(),
        Some(_) => Err(format!("{MANIFEST}: `{key}` must be an array of tables")),
        None => Ok(Vec::new()),
    }
}

fn req_str(table: &Table, key: &str, ctx: &str) -> Result<String, String> {
    table
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("{MANIFEST}: {ctx} missing string `{key}`"))
}

fn opt_str(table: &Table, key: &str, ctx: &str) -> Result<Option<String>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{MANIFEST}: {ctx}.{key} must be a string")),
    }
}

fn opt_str_vec(table: &Table, key: &str, ctx: &str) -> Result<Vec<String>, String> {
    match table.get(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("{MANIFEST}: {ctx}.{key} items must be strings"))
            })
            .collect(),
        Some(_) => Err(format!("{MANIFEST}: {ctx}.{key} must be an array")),
    }
}

fn opt_u16_vec(table: &Table, key: &str, ctx: &str) -> Result<Vec<u16>, String> {
    match table.get(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                let n = v
                    .as_integer()
                    .ok_or_else(|| format!("{MANIFEST}: {ctx}.{key} items must be integers"))?;
                u16::try_from(n)
                    .map_err(|_| format!("{MANIFEST}: {ctx}.{key} value {n} out of range"))
            })
            .collect(),
        Some(_) => Err(format!("{MANIFEST}: {ctx}.{key} must be an array")),
    }
}

fn opt_u32_vec(table: &Table, key: &str, ctx: &str) -> Result<Vec<u32>, String> {
    match table.get(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                let n = v
                    .as_integer()
                    .ok_or_else(|| format!("{MANIFEST}: {ctx}.{key} items must be integers"))?;
                u32::try_from(n)
                    .map_err(|_| format!("{MANIFEST}: {ctx}.{key} value {n} out of range"))
            })
            .collect(),
        Some(_) => Err(format!("{MANIFEST}: {ctx}.{key} must be an array")),
    }
}

/// Parses rows of the `docs/rfcs/README.md` index table:
/// `| [0001](0001-foo.md) | Title | Accepted |`
fn parse_rfc_index(readme: &str) -> BTreeMap<u16, RfcEntry> {
    let mut map = BTreeMap::new();
    for line in readme.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            continue;
        }
        let cols: Vec<&str> = trimmed.split('|').map(str::trim).collect();
        if cols.len() < 4 {
            continue;
        }
        let first = cols[1];
        let Some((num_part, rest)) = first.strip_prefix('[').and_then(|s| s.split_once("]("))
        else {
            continue;
        };
        let Some(file) = rest.strip_suffix(')') else {
            continue;
        };
        let Ok(number) = num_part.parse::<u16>() else {
            continue;
        };
        map.insert(
            number,
            RfcEntry {
                number,
                file: file.to_string(),
                title: cols[2].to_string(),
                status: cols[3].to_string(),
            },
        );
    }
    map
}

// --- Validation ----------------------------------------------------------------------------

fn validate(
    roadmap: &Roadmap,
    rfcs: &BTreeMap<u16, RfcEntry>,
    exists: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut problems = Vec::new();
    let mut stage_ids = BTreeSet::new();
    for st in &roadmap.stages {
        if !stage_ids.insert(st.id.as_str()) {
            problems.push(format!("duplicate stage id `{}`", st.id));
        }
    }

    let mut group_ids = BTreeSet::new();
    for g in &roadmap.groups {
        if !group_ids.insert(g.id.as_str()) {
            problems.push(format!("duplicate group id `{}`", g.id));
        }
    }

    let mut sub_ids = BTreeSet::new();
    for sub in &roadmap.subsystems {
        if !sub_ids.insert(sub.id.as_str()) {
            problems.push(format!("duplicate subsystem id `{}`", sub.id));
        }
        if !group_ids.contains(sub.group.as_str()) {
            problems.push(format!(
                "subsystem `{}` references unknown group `{}`",
                sub.id, sub.group
            ));
        }
        for sl in &sub.slices {
            if !stage_ids.contains(sl.stage.as_str()) {
                problems.push(format!(
                    "subsystem `{}` slice `{}` references unknown stage `{}`",
                    sub.id, sl.title, sl.stage
                ));
            }
            if !STATES.contains(&sl.state.as_str()) {
                problems.push(format!(
                    "subsystem `{}` slice `{}` has invalid state `{}` (expected one of {})",
                    sub.id,
                    sl.title,
                    sl.state,
                    STATES.join(", ")
                ));
            }
            if sl.state == "done" && sl.evidence.is_empty() {
                problems.push(format!(
                    "subsystem `{}` done slice `{}` must list at least one `evidence` path",
                    sub.id, sl.title
                ));
            }
            for ev in &sl.evidence {
                if !exists(ev) {
                    problems.push(format!(
                        "subsystem `{}` slice `{}` evidence path `{ev}` does not exist",
                        sub.id, sl.title
                    ));
                }
            }
            for &num in &sl.rfcs {
                match rfcs.get(&num) {
                    None => problems.push(format!(
                        "subsystem `{}` slice `{}` cites unknown RFC-{num:04}",
                        sub.id, sl.title
                    )),
                    Some(entry) if sl.state == "done" && entry.status == "Suggested" => {
                        problems.push(format!(
                            "subsystem `{}` done slice `{}` cites Suggested RFC-{num:04}",
                            sub.id, sl.title
                        ));
                    }
                    Some(_) => {}
                }
            }
        }
    }
    problems
}

// --- Rendering -----------------------------------------------------------------------------

fn state_symbol(state: &str) -> &'static str {
    match state {
        "done" => "●",
        "in_progress" => "◐",
        "specced" => "○",
        "paper" => "◌",
        "idea" => "·",
        _ => "?",
    }
}

fn state_label(state: &str) -> &'static str {
    match state {
        "done" => "● Pronto",
        "in_progress" => "◐ Em voo",
        "specced" => "○ Spec",
        "paper" => "◌ Papel",
        "idea" => "· Ideia",
        _ => "?",
    }
}

fn escape_cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn render_pages(roadmap: &Roadmap, rfcs: &BTreeMap<u16, RfcEntry>) -> BTreeMap<String, String> {
    let mut pages = BTreeMap::new();
    pages.insert("README.md".to_string(), render_readme(roadmap, rfcs));
    for group in &roadmap.groups {
        pages.insert(
            format!("{}.md", group.id),
            render_group_page(roadmap, group, rfcs),
        );
    }
    pages
}

fn render_readme(roadmap: &Roadmap, rfcs: &BTreeMap<u16, RfcEntry>) -> String {
    let mut out = String::new();
    out.push_str("# Roadmap & Maturidade do Shard\n\n");
    out.push_str(
        "> Página gerada por `cargo xtask docs` a partir de \
         [`docs/roadmap.toml`](../../roadmap.toml); nunca a edite à mão. No manifesto, o estado das \
         fatias ligadas a issues e a contagem de issues vêm do GitHub, por \
         `cargo xtask roadmap sync`. O resto é escrito à mão: títulos, notas, RFCs, quais issues \
         cada fatia liga, e o estado das fatias sem issue ou cujas issues ainda não começaram \
         ([RFC-0056](../../rfcs/0056-documentation-that-writes-itself.md) §8).\n\n",
    );
    out.push_str(
        "**Legenda:** `●` Pronto na `main` · `◐` Em voo · `○` Especificado (RFC) · \
         `◌` Só no papel · `·` Ideia\n\n",
    );

    // Stage counts
    let mut by_stage: BTreeMap<&str, Counts> = BTreeMap::new();
    let mut mapped_rfcs: BTreeSet<u16> = BTreeSet::new();
    for sub in &roadmap.subsystems {
        for sl in &sub.slices {
            by_stage.entry(&sl.stage).or_default().add(&sl.state);
            mapped_rfcs.extend(sl.rfcs.iter().copied());
        }
    }

    out.push_str("## Resumo por estágio\n\n");
    out.push_str(
        "| Estágio | Objetivo | ● Pronto | ◐ Em voo | ○ Spec | ◌ Papel | · Ideia | Total | % Pronto | Issues concluídas |\n",
    );
    out.push_str("| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n");
    for st in &roadmap.stages {
        let c = by_stage.get(st.id.as_str()).copied().unwrap_or_default();
        let issues = match roadmap.issues_of(&st.id) {
            (_, 0) => "—".to_string(),
            (done, linked) => format!("{done}/{linked}"),
        };
        out.push_str(&format!(
            "| **{}** ({}) | {} | {} | {} | {} | {} | {} | {} | {}% | {issues} |\n",
            escape_cell(&st.name),
            st.short,
            escape_cell(&st.goal),
            c.done,
            c.in_progress,
            c.specced,
            c.paper,
            c.idea,
            c.total(),
            c.pct_done()
        ));
    }
    out.push_str(
        "\n**Issues concluídas** conta, uma vez cada, as issues ligadas às fatias do estágio, fora \
         os épicos.\n\n",
    );

    // Matrix
    out.push_str("## Matriz Subsistema × Estágio\n\n");
    out.push_str("| Subsistema |");
    for st in &roadmap.stages {
        out.push_str(&format!(" {} |", st.short));
    }
    out.push('\n');
    out.push_str("| :--- |");
    for _ in &roadmap.stages {
        out.push_str(" :---: |");
    }
    out.push('\n');

    for group in &roadmap.groups {
        out.push_str(&format!(
            "| [**{}**]({}.md) |",
            escape_cell(&group.name),
            group.id
        ));
        for _ in &roadmap.stages {
            out.push_str(" |");
        }
        out.push('\n');
        for sub in roadmap.subsystems.iter().filter(|s| s.group == group.id) {
            out.push_str(&format!(
                "| [{}]({}.md#{}) |",
                escape_cell(&sub.name),
                group.id,
                sub.id
            ));
            for st in &roadmap.stages {
                let mut parts = Vec::new();
                for state in STATES {
                    let count = sub
                        .slices
                        .iter()
                        .filter(|sl| sl.stage == st.id && sl.state == state)
                        .count();
                    if count > 1 {
                        parts.push(format!("{}{}", state_symbol(state), count));
                    } else if count == 1 {
                        parts.push(state_symbol(state).to_string());
                    }
                }
                let cell = if parts.is_empty() {
                    "—".to_string()
                } else {
                    parts.join(" ")
                };
                out.push_str(&format!(" {cell} |"));
            }
            out.push('\n');
        }
    }
    out.push('\n');

    // Navigation list (also orders mdBook menu via wiki::in_order)
    out.push_str("## Páginas por grupo\n\n");
    for group in &roadmap.groups {
        let count = roadmap
            .subsystems
            .iter()
            .filter(|s| s.group == group.id)
            .count();
        out.push_str(&format!(
            "- [{}]({}.md) ({count} subsistemas)\n",
            escape_cell(&group.name),
            group.id
        ));
    }
    out.push('\n');

    // Unmapped RFCs
    let unmapped: Vec<&RfcEntry> = rfcs
        .values()
        .filter(|r| r.status != "Superseded" && !mapped_rfcs.contains(&r.number))
        .collect();
    out.push_str("## RFCs não mapeadas\n\n");
    if unmapped.is_empty() {
        out.push_str("Todas as RFCs ativas estão mapeadas em pelo menos uma fatia.\n");
    } else {
        for r in unmapped {
            out.push_str(&format!(
                "- [RFC-{:04}]({TO_RFCS}/{}) — {} (*{}*)\n",
                r.number,
                r.file,
                escape_cell(&r.title),
                r.status
            ));
        }
    }
    out
}

fn render_group_page(roadmap: &Roadmap, group: &Group, rfcs: &BTreeMap<u16, RfcEntry>) -> String {
    let stage_pos: BTreeMap<&str, (usize, &Stage)> = roadmap
        .stages
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.as_str(), (i, s)))
        .collect();

    let mut out = String::new();
    out.push_str(&format!("# {}\n\n", group.name));
    out.push_str(
        "> Parte do [Roadmap & Maturidade](README.md). Gerado por `cargo xtask docs` a partir de \
         [`docs/roadmap.toml`](../../roadmap.toml).\n\n",
    );

    for sub in roadmap.subsystems.iter().filter(|s| s.group == group.id) {
        out.push_str(&format!("<a id=\"{}\"></a>\n\n", sub.id));
        out.push_str(&format!("## {}\n\n", sub.name));
        if !sub.owner_crates.is_empty() {
            let crates = sub
                .owner_crates
                .iter()
                .map(|c| format!("`{c}`"))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("Crates donas: {crates}\n\n"));
        }
        out.push_str("| Estágio | Estado | Entrega | RFCs | Evidência / Issues |\n");
        out.push_str("| :--- | :--- | :--- | :--- | :--- |\n");

        let mut slices = sub.slices.clone();
        slices.sort_by_key(|sl| stage_pos.get(sl.stage.as_str()).map_or(usize::MAX, |p| p.0));

        for sl in &slices {
            let stage_label = stage_pos
                .get(sl.stage.as_str())
                .map_or(sl.stage.as_str(), |p| p.1.short.as_str());
            let rfc_links = if sl.rfcs.is_empty() {
                "—".to_string()
            } else {
                sl.rfcs
                    .iter()
                    .map(|n| match rfcs.get(n) {
                        Some(entry) => {
                            format!(
                                "[{:04}]({TO_RFCS}/{}) ({})",
                                entry.number, entry.file, entry.status
                            )
                        }
                        None => format!("{n:04}"),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let mut refs = Vec::new();
            for ev in &sl.evidence {
                refs.push(format!("[`{ev}`]({UP}/{ev})"));
            }
            for issue in &sl.issues {
                refs.push(format!(
                    "[#{issue}](https://github.com/ds-shard/dss/issues/{issue})"
                ));
            }
            let refs_cell = if refs.is_empty() {
                "—".to_string()
            } else {
                refs.join("<br>")
            };
            let mut desc = escape_cell(&sl.title);
            if let Some(note) = &sl.notes {
                desc.push_str(&format!(" *({})*", escape_cell(note)));
            }
            out.push_str(&format!(
                "| **{}** | {} | {} | {} | {} |\n",
                stage_label,
                state_label(&sl.state),
                desc,
                rfc_links,
                refs_cell
            ));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rfcs() -> BTreeMap<u16, RfcEntry> {
        let mut map = BTreeMap::new();
        map.insert(
            1,
            RfcEntry {
                number: 1,
                file: "0001-core.md".to_string(),
                title: "Core".to_string(),
                status: "Accepted".to_string(),
            },
        );
        map.insert(
            2,
            RfcEntry {
                number: 2,
                file: "0002-future.md".to_string(),
                title: "Future".to_string(),
                status: "Suggested".to_string(),
            },
        );
        map
    }

    #[test]
    fn validates_errors_for_bad_stage_evidence_and_suggested_done() -> Result<(), String> {
        let raw = r#"
[[stages]]
id = "pt1"
short = "PT1"
name = "Playtest 1"
goal = "Base"

[[groups]]
id = "core"
name = "Core"

[[subsystems]]
id = "net"
group = "core"
name = "Net"

[[subsystems.slices]]
stage = "nope"
title = "Bad stage"
state = "done"
rfcs = [2, 99]
"#;
        let roadmap = parse_roadmap(raw)?;
        let problems = validate(&roadmap, &sample_rfcs(), &|_| false);
        assert!(problems.iter().any(|p| p.contains("unknown stage `nope`")));
        assert!(
            problems
                .iter()
                .any(|p| p.contains("at least one `evidence`"))
        );
        assert!(problems.iter().any(|p| p.contains("Suggested RFC-0002")));
        assert!(problems.iter().any(|p| p.contains("unknown RFC-0099")));
        Ok(())
    }

    #[test]
    fn renders_matrix_and_group_pages_deterministically() -> Result<(), String> {
        let raw = r#"
[[stages]]
id = "pt1"
short = "PT1"
name = "Playtest 1"
goal = "Base"

[[stages]]
id = "alpha1"
short = "A1"
name = "Alpha 1"
goal = "Canon"

[[groups]]
id = "core"
name = "Core"

[[subsystems]]
id = "net"
group = "core"
name = "Rede"
owner_crates = ["uo-net"]

[[subsystems.slices]]
stage = "pt1"
title = "Handshake"
state = "done"
rfcs = [1]
evidence = ["crates/uo-net/src/lib.rs"]

[[subsystems.slices]]
stage = "alpha1"
title = "Futuro"
state = "paper"
rfcs = [2]
"#;
        let roadmap = parse_roadmap(raw)?;
        let rfcs = sample_rfcs();
        assert!(validate(&roadmap, &rfcs, &|p| p == "crates/uo-net/src/lib.rs").is_empty());
        let pages = render_pages(&roadmap, &rfcs);
        let readme = &pages["README.md"];
        assert!(readme.contains("| [Rede](core.md#net) | ● | ◌ |"));
        assert!(readme.contains("Todas as RFCs ativas estão mapeadas"));
        let core = &pages["core.md"];
        assert!(core.contains("[0001](../../rfcs/0001-core.md) (Accepted)"));
        assert!(core.contains("[`crates/uo-net/src/lib.rs`](../../../crates/uo-net/src/lib.rs)"));
        Ok(())
    }

    #[test]
    fn reports_open_slices_without_issues() -> Result<(), String> {
        let raw = r#"
[[stages]]
id = "pt1"
short = "PT1"
name = "Playtest 1"
goal = "Base"

[[groups]]
id = "core"
name = "Core"

[[subsystems]]
id = "net"
group = "core"
name = "Rede"

[[subsystems.slices]]
stage = "pt1"
title = "Pronto"
state = "done"

[[subsystems.slices]]
stage = "pt1"
title = "Ideia sem issue"
state = "idea"

[[subsystems.slices]]
stage = "pt1"
title = "Com issue"
state = "in_progress"
issues = [12]

[[subsystems.slices]]
stage = "pt1"
title = "Em andamento sem issue"
state = "in_progress"

[[subsystems.slices]]
stage = "pt1"
title = "Especificada sem issue"
state = "specced"

[[subsystems.slices]]
stage = "pt1"
title = "No papel sem issue"
state = "paper"
"#;
        let roadmap = parse_roadmap(raw)?;
        assert_eq!(
            slices_without_issues(&roadmap),
            vec![
                "net [pt1/in_progress] Em andamento sem issue",
                "net [pt1/specced] Especificada sem issue",
                "net [pt1/paper] No papel sem issue",
            ]
        );
        Ok(())
    }
}
