//! `docs/reference/code/`: the code described by itself, written by `cargo xtask docs`, and
//! `code-reference-guard`, which fails when a page no longer says what the code says (RFC-0055).
//!
//! Everything on these pages is read from the source text: what each file says of itself (`//!`),
//! the numbers it holds (its documented constants), the words the simulation is made of (the
//! variants of [`VOCABULARY`]) and which RFC each file cites. So a page has nothing of its own to
//! keep true, and a file that says nothing of itself fails.
//!
//! The source is read line by line, not parsed: `cargo fmt` is part of the gate, so an item, its
//! comment and its variants always stand where [`numbers`] and [`variants`] look for them.
//!
//! One fact has one line, and no page counts anything or names a line number: two pull requests
//! that touch two systems touch two lines of a page, and merge.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::tables::{self, Grid};

/// The command that writes the pages, as the guard names it.
const COMMAND: &str = "cargo xtask docs";
/// Where the pages live. Every Markdown file in it is one of them.
const OUT_DIR: &str = "docs/reference/code";
/// From a page to the root of the repository.
const UP: &str = "../../..";
/// Longest value a number is shown with. Past it, it is a table, to be read in its file.
const MAX_VALUE: usize = 80;

/// The enums that name what the simulation is made of: file, enum, what it is.
const VOCABULARY: [(&str, &str, &str); 5] = [
    (
        "crates/uo-world/src/requests.rs",
        "Request",
        "What a player may ask of the shard, by speech or by a window",
    ),
    (
        "crates/uo-ecsr/src/command.rs",
        "GameCommand",
        "What may change the world, each logged with its outcome",
    ),
    (
        "crates/uo-ecsr/src/fact.rs",
        "Fact",
        "What a command changed, in the op-log",
    ),
    (
        "crates/uo-ecsr/src/snapshot.rs",
        "SnapshotComponent",
        "What an entity may be made of, in a save",
    ),
    (
        "crates/uo-ecsr/src/snapshot.rs",
        "RelationKind",
        "How two entities may be tied",
    ),
];

/// A source file: its path from the root of the repository, and its text.
#[derive(Debug)]
struct Source {
    path: String,
    text: String,
}

/// A crate, or `xtask`: its folder, the crates of the workspace it depends on, and its files.
#[derive(Debug)]
struct Krate {
    name: String,
    folder: String,
    deps: BTreeSet<String>,
    sources: Vec<Source>,
}

/// Writes every page.
pub(crate) fn run(root: &Path) -> Result<(), String> {
    let dir = root.join(OUT_DIR);
    fs::create_dir_all(&dir).map_err(|e| format!("docs: {OUT_DIR}: {e}"))?;
    let wanted = render_all(root)?;
    for name in written(root)?.keys() {
        if !wanted.contains_key(name) {
            fs::remove_file(dir.join(name)).map_err(|e| format!("docs: {OUT_DIR}/{name}: {e}"))?;
            println!("[xtask] removed {OUT_DIR}/{name}");
        }
    }
    for (name, text) in &wanted {
        fs::write(dir.join(name), text).map_err(|e| format!("docs: {OUT_DIR}/{name}: {e}"))?;
        println!("[xtask] wrote {OUT_DIR}/{name}");
    }
    guard_code_reference(root)
}

/// Ratchet (RFC-0055): `docs/reference/code/` holds what `cargo xtask docs` writes, and nothing
/// else.
pub(crate) fn guard_code_reference(root: &Path) -> Result<(), String> {
    let problems = tables::check(&render_all(root)?, &written(root)?);
    if problems.is_empty() {
        return Ok(());
    }
    Err(format!(
        "code-reference-guard: the pages in {OUT_DIR}/ are not what the code says. Run \
         `{COMMAND}` and commit what it writes (never edit a page by hand, nor merge one: take \
         either side and run it again):\n  {}",
        problems.join("\n  ")
    ))
}

fn written(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let dir = root.join(OUT_DIR);
    if !dir.is_dir() {
        return Ok(BTreeMap::new());
    }
    tables::files_ending(&dir, ".md")
}

/// Every page, file name → text.
fn render_all(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let crates = read_crates(root)?;
    let rfcs: BTreeMap<u16, (String, String)> =
        tables::files_ending(&root.join("docs/rfcs"), ".md")?
            .into_iter()
            .filter_map(|(file, text)| {
                let number = file.get(..4)?.parse().ok()?;
                Some((number, (file, rfc_title(&text))))
            })
            .collect();
    let mut out = BTreeMap::new();
    for krate in &crates {
        out.insert(format!("{}.md", krate.name), crate_page(krate, &rfcs)?);
    }
    out.insert("README.md".to_string(), index_page(&crates, &rfcs)?);
    out.insert(
        "vocabulary.md".to_string(),
        vocabulary_page(&crates, &rfcs)?,
    );
    out.insert("rfcs.md".to_string(), rfcs_page(&crates, &rfcs));
    Ok(out)
}

// --- Reading -------------------------------------------------------------------------------

/// The crates of `crates/` and `xtask`, by name.
fn read_crates(root: &Path) -> Result<Vec<Krate>, String> {
    let dir = root.join("crates");
    let mut folders = vec!["xtask".to_string()];
    for entry in fs::read_dir(&dir).map_err(|e| format!("docs: crates/: {e}"))? {
        let path = entry.map_err(|e| format!("docs: crates/: {e}"))?.path();
        if path.join("Cargo.toml").is_file()
            && let Some(name) = path.file_name().and_then(|name| name.to_str())
        {
            folders.push(format!("crates/{name}"));
        }
    }
    folders.sort();
    folders
        .into_iter()
        .map(|folder| read_crate(root, folder))
        .collect()
}

fn read_crate(root: &Path, folder: String) -> Result<Krate, String> {
    let manifest = root.join(&folder).join("Cargo.toml");
    let manifest =
        fs::read_to_string(&manifest).map_err(|e| format!("docs: {folder}/Cargo.toml: {e}"))?;
    let mut deps = crate::parse_dependency_keys(&manifest);
    deps.retain(|dep| dep.starts_with("uo-"));
    let mut files = Vec::new();
    rust_files(&root.join(&folder).join("src"), &mut files)?;
    let mut sources = Vec::new();
    for file in files {
        let path = file
            .strip_prefix(root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        if is_test(&path) {
            continue;
        }
        let text = fs::read_to_string(&file).map_err(|e| format!("docs: {path}: {e}"))?;
        sources.push(Source { path, text });
    }
    sources.sort_by(|a, b| a.path.cmp(&b.path));
    let name = folder.rsplit('/').next().unwrap_or(&folder).to_string();
    Ok(Krate {
        name,
        folder,
        deps,
        sources,
    })
}

fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("docs: {}: {e}", dir.display());
    for entry in fs::read_dir(dir).map_err(fail)? {
        let path = entry.map_err(fail)?.path();
        if path.is_dir() {
            rust_files(&path, files)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

/// Whether the file at `path` only holds tests.
fn is_test(path: &str) -> bool {
    let within = path.split_once("/src/").map_or(path, |(_, within)| within);
    within.split('/').any(|part| {
        let part = part.trim_end_matches(".rs");
        part == "tests" || part.ends_with("_tests")
    })
}

/// The first paragraph of what `source` says of itself.
fn summary(source: &Source) -> Result<String, String> {
    let lines = source.text.lines();
    let lines = lines.map_while(|line| line.strip_prefix("//!"));
    let text = lines
        .map(str::trim)
        .skip_while(|line| line.is_empty() || line.starts_with('#'))
        .take_while(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if text.is_empty() {
        return Err(format!(
            "code-reference-guard: {} says nothing of itself: open it with a `//!` line on what \
             it is for",
            source.path
        ));
    }
    Ok(text)
}

/// A number the code holds.
#[derive(Debug, PartialEq, Eq)]
struct Number {
    name: String,
    value: String,
    meaning: String,
}

/// The constants of `text` that hold a number, or a few: not text, not a table of many, and no
/// salt of a roll, which means nothing.
fn numbers(text: &str) -> Vec<Number> {
    let mut found = Vec::new();
    let mut meaning = Vec::new();
    let mut only_tests = false;
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if let Some(doc) = line.strip_prefix("///") {
            meaning.push(doc.trim());
            continue;
        }
        if line.starts_with("#[") {
            only_tests |= line == "#[cfg(test)]";
            continue;
        }
        let item = match line.strip_prefix("pub") {
            Some(rest) => rest
                .trim_start_matches("(crate)")
                .trim_start_matches("(super)"),
            None => line,
        };
        if let Some(item) = item.trim_start().strip_prefix("const ")
            && !line.starts_with(' ')
            && let Some((name, rest)) = item.split_once(": ")
        {
            let mut rest = rest.to_string();
            while !rest.ends_with(';') && rest.len() <= 2 * MAX_VALUE {
                let Some(more) = lines.next() else { break };
                rest.push(' ');
                // What follows a value on its line is a remark, not the value.
                rest.push_str(more.split(" // ").next().unwrap_or(more).trim());
            }
            if !only_tests
                && !name.contains("SALT")
                && let Some((kind, value)) = rest.trim_end_matches(';').split_once(" =")
                && holds_numbers(kind)
                && value.trim().len() <= MAX_VALUE
            {
                found.push(Number {
                    name: name.to_string(),
                    value: value.trim().to_string(),
                    meaning: paragraph(&meaning),
                });
            }
        }
        meaning.clear();
        only_tests = false;
    }
    found
}

/// Whether a constant of type `kind` holds numbers alone: `u16`, `[u64; 2]`, `Duration`.
fn holds_numbers(kind: &str) -> bool {
    const NUMBERS: [&str; 14] = [
        "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "isize", "f32",
        "f64", "Duration",
    ];
    let mut words = kind
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty() && word.parse::<usize>().is_err())
        .peekable();
    words.peek().is_some() && words.all(|word| NUMBERS.contains(&word))
}

/// The variants of the enum `name` of `text`, each with what it says of itself.
fn variants(text: &str, name: &str) -> Vec<(String, String)> {
    let opens = |line: &&str| {
        let line = line.trim_start_matches("pub(crate) ");
        line.trim_start_matches("pub ") == format!("enum {name} {{")
    };
    let mut found = Vec::new();
    let mut meaning = Vec::new();
    let body = text.lines().skip_while(|line| !opens(line)).skip(1);
    for line in body.take_while(|line| *line != "}") {
        // Deeper lines are a variant's own fields.
        let Some(line) = line.strip_prefix("    ").filter(|l| !l.starts_with(' ')) else {
            continue;
        };
        if let Some(doc) = line.strip_prefix("///") {
            meaning.push(doc.trim());
            continue;
        }
        let end = line.find(|c: char| !c.is_alphanumeric());
        let variant = &line[..end.unwrap_or(line.len())];
        if variant.starts_with(char::is_uppercase) {
            found.push((variant.to_string(), paragraph(&meaning)));
            meaning.clear();
        }
    }
    found
}

/// The first paragraph of a comment, on one line.
fn paragraph(lines: &[&str]) -> String {
    let first = lines.iter().take_while(|line| !line.is_empty());
    first.copied().collect::<Vec<_>>().join(" ")
}

/// The RFCs `text` cites, but another repository's, and but what only its tests name.
fn cited(text: &str) -> BTreeSet<u16> {
    let text = text.split("\n#[cfg(test)]\nmod ").next().unwrap_or(text);
    let numbers = text.match_indices("RFC-").filter_map(|(at, _)| {
        let elsewhere = text[..at].ends_with("notatree-cuo ");
        let number = text.get(at + 4..at + 8)?;
        (!elsewhere).then(|| number.parse().ok())?
    });
    numbers.collect()
}

/// The title of an RFC, without its number.
fn rfc_title(text: &str) -> String {
    let title = text.lines().next().unwrap_or_default();
    let title = title.split_once(": ").map_or(title, |(_, title)| title);
    title.trim_start_matches("# ").to_string()
}

// --- Writing -------------------------------------------------------------------------------

type Rfcs = BTreeMap<u16, (String, String)>;

fn index_page(crates: &[Krate], rfcs: &Rfcs) -> Result<String, String> {
    let mut out = heading("The code");
    out.push_str(
        "\nWhat each part of the server is for, in its own words. The rules of each crate are in \
         its `AGENTS.md`, and what depends on what is decided in the root \
         [`AGENTS.md`](../../../AGENTS.md) §2.\n\n\
         - [vocabulary.md](vocabulary.md): what a player may ask, what may change the world and \
         what the world is made of\n\
         - [rfcs.md](rfcs.md): which files carry out each RFC\n\n\
         ## Crates\n\n",
    );
    let mut grid = Grid::new(&["Crate", "What it is", "Depends on"]);
    for krate in crates {
        let deps = krate.deps.iter().map(|dep| format!("[{dep}]({dep}.md)"));
        grid.row([
            format!("[**{0}**]({0}.md)", krate.name),
            prose(&summary(front(krate)?)?, rfcs),
            deps.collect::<Vec<_>>().join(", "),
        ]);
    }
    out.push_str(&grid.render());
    Ok(out)
}

/// The file a crate is read from: `lib.rs`, or else `main.rs`.
fn front(krate: &Krate) -> Result<&Source, String> {
    ["lib.rs", "main.rs"]
        .iter()
        .find_map(|file| {
            let path = format!("{}/src/{file}", krate.folder);
            krate.sources.iter().find(|source| source.path == path)
        })
        .ok_or_else(|| format!("docs: {} has no lib.rs or main.rs", krate.folder))
}

fn crate_page(krate: &Krate, rfcs: &Rfcs) -> Result<String, String> {
    let mut out = heading(&krate.name);
    out.push_str(&format!("\n{}\n", prose(&summary(front(krate)?)?, rfcs)));
    let within = |source: &Source| {
        let src = format!("{}/src/", krate.folder);
        source.path.trim_start_matches(&*src).to_string()
    };

    out.push_str("\n## Files\n\n");
    let mut grid = Grid::new(&["File", "What it is"]);
    for source in &krate.sources {
        grid.row([
            format!("[`{}`]({UP}/{})", within(source), source.path),
            prose(&summary(source)?, rfcs),
        ]);
    }
    out.push_str(&grid.render());

    let mut sections = String::new();
    for source in &krate.sources {
        let mut grid = Grid::new(&["Number", "Value", "What it is"]);
        for number in numbers(&source.text) {
            grid.row([
                tables::code(&number.name),
                tables::code(&number.value),
                prose(&number.meaning, rfcs),
            ]);
        }
        if !grid.is_empty() {
            let file = within(source);
            sections.push_str(&format!("\n### `{file}`\n\n{}", grid.render()));
        }
    }
    if !sections.is_empty() {
        out.push_str(
            "\n## Numbers\n\nThe constants of each file, as it writes them. To change one, change \
             it there. A tick is a twentieth of a second.\n",
        );
        out.push_str(&sections);
    }
    Ok(out)
}

fn vocabulary_page(crates: &[Krate], rfcs: &Rfcs) -> Result<String, String> {
    let mut out = heading("Vocabulary");
    for (path, name, what) in VOCABULARY {
        let mut sources = crates.iter().flat_map(|krate| &krate.sources);
        let source = sources.find(|source| source.path == path);
        let found = source.map_or_else(Vec::new, |source| variants(&source.text, name));
        if found.is_empty() {
            return Err(format!(
                "docs: no enum {name} in {path}: if it moved, say where in VOCABULARY \
                 (xtask/src/code_docs.rs)"
            ));
        }
        out.push_str(&format!(
            "\n## {name}\n\n{what}. In [`{path}`]({UP}/{path}).\n\n"
        ));
        let mut grid = Grid::new(&["Name", "What it is"]);
        for (variant, meaning) in found {
            grid.row([tables::code(&variant), prose(&meaning, rfcs)]);
        }
        out.push_str(&grid.render());
    }
    Ok(out)
}

fn rfcs_page(crates: &[Krate], rfcs: &Rfcs) -> String {
    let mut files: BTreeMap<u16, Vec<&str>> = BTreeMap::new();
    for source in crates.iter().flat_map(|krate| &krate.sources) {
        for number in cited(&source.text) {
            files.entry(number).or_default().push(&source.path);
        }
    }
    let mut out = heading("RFCs in the code");
    out.push_str(
        "\nThe files that cite each RFC, which are where to look for how it is built. One that no \
         file cites is about how we work, or is not built. Their status is in the \
         [index](../../rfcs/README.md).\n",
    );
    for (number, (file, title)) in rfcs {
        let title = prose(title, &Rfcs::new());
        out.push_str(&format!(
            "\n## RFC-{number:04}\n\n[{title}](../../rfcs/{file})\n"
        ));
        let citing = files.get(number).map_or(&[][..], Vec::as_slice);
        if citing.is_empty() {
            out.push_str("\nNo file cites it.\n");
            continue;
        }
        out.push('\n');
        for path in citing {
            out.push_str(&format!("- [`{path}`]({UP}/{path})\n"));
        }
    }
    out
}

fn heading(title: &str) -> String {
    format!(
        "<!-- Written by `{COMMAND}` from the source code. Do not edit by hand. -->\n\n\
         # {title}\n\n\
         Written from the comments and constants of the code, which own what is said here. To \
         change a line, change it there and run `{COMMAND}`.\n"
    )
}

/// A comment of the code as Markdown reads it in a cell: links to items of the code are only
/// their names, and an RFC is a link to its file.
fn prose(text: &str, rfcs: &Rfcs) -> String {
    let mut out = String::with_capacity(text.len());
    let mut code = false;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '`' {
            code = !code;
        } else if !code
            && c == '['
            && let Some((name, after)) = link(rest)
        {
            out.push_str(&prose(name, rfcs));
            rest = after;
            continue;
        } else if !code
            && let Some(number) = rest.strip_prefix("RFC-").and_then(|r| r.get(..4))
            && let Some((file, _)) = number.parse().ok().and_then(|n: u16| rfcs.get(&n))
            && !out.ends_with("notatree-cuo ")
        {
            out.push_str(&format!("[RFC-{number}](../../rfcs/{file})"));
            rest = &rest["RFC-0000".len()..];
            continue;
        }
        match c {
            '|' => out.push_str("\\|"),
            '<' if !code => out.push_str("&lt;"),
            '*' | '_' | '[' | ']' if !code => out.extend(['\\', c]),
            c => out.push(c),
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// What the Markdown link `text` opens with is called, and what follows it: `[name]`,
/// `[name](where)`. `None` for brackets that link nothing, like `[progress`.
fn link(text: &str) -> Option<(&str, &str)> {
    let (name, after) = text.strip_prefix('[')?.split_once(']')?;
    if let Some((_, after)) = after.strip_prefix('(').and_then(|r| r.split_once(')')) {
        return Some((name, after));
    }
    let item = name.len() > 2 && name.starts_with('`') && name.ends_with('`');
    item.then_some((name, after))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rfcs() -> Rfcs {
        let rfc = ("0033-island.md".to_string(), "The Island".to_string());
        BTreeMap::from([(33, rfc)])
    }

    #[test]
    fn a_number_comes_with_its_comment_and_text_does_not() {
        let text = "\
/// How long: 5 s
/// (RFC-0033).
///
/// And why.
pub(crate) const WAIT: u64 = 5 * 20;
const NO_WAY: &str = \"no\";
/// Least and most.
const RANGE: [u16; 2] = [
    2, // near
    3,
];
/// Apart from other rolls.
const ROLL_SALT: u64 = 7;
#[cfg(test)]
const FAKE: u8 = 1;
pub const WIDE: Duration =
    Duration::from_secs(30);
/// A spec.
const SPEC: Spec = Spec { a: 1 };
    const INNER: u8 = 2;
";
        let number = |name: &str, value: &str, meaning: &str| Number {
            name: name.to_string(),
            value: value.to_string(),
            meaning: meaning.to_string(),
        };
        assert_eq!(
            numbers(text),
            [
                number("WAIT", "5 * 20", "How long: 5 s (RFC-0033)."),
                number("RANGE", "[ 2, 3, ]", "Least and most."),
                number("WIDE", "Duration::from_secs(30)", ""),
            ]
        );
    }

    #[test]
    fn a_long_table_is_no_number() {
        let rows = "    [0x1111, 0x2222, 0x3333],\n".repeat(40);
        let text = format!("const T: [[u16; 3]; 40] = [\n{rows}];\n/// Two.\nconst B: u8 = 2;\n");
        let names: Vec<_> = numbers(&text).into_iter().map(|n| n.name).collect();
        assert_eq!(names, ["B"], "and what follows it is still read");
    }

    #[test]
    fn a_variant_is_told_from_its_fields() {
        let text = "\
/// What.
pub(crate) enum Act {
    /// To go.
    ///
    /// Far.
    Go,
    /// To give.
    #[serde(rename = \"give\")]
    Give {
        /// To whom.
        Whom: u8,
    },
    Take(u8),
}
enum Other {
    No,
}
";
        let of = |name: &str, meaning: &str| (name.to_string(), meaning.to_string());
        assert_eq!(
            variants(text, "Act"),
            [of("Go", "To go."), of("Give", "To give."), of("Take", "")]
        );
        assert!(variants(text, "Missing").is_empty());
    }

    #[test]
    fn a_comment_reads_as_markdown_does() {
        let text = "[`Go`] and [a word](crate::go) of `a|b` in RFC-0033 §1, not RFC-9999: \
                    `[progress` or [labyrinth, <b> * notatree-cuo RFC-0033";
        assert_eq!(
            prose(text, &rfcs()),
            "`Go` and a word of `a\\|b` in [RFC-0033](../../rfcs/0033-island.md) §1, not \
             RFC-9999: `[progress` or \\[labyrinth, &lt;b> \\* notatree-cuo RFC-0033"
        );
    }

    #[test]
    fn a_file_says_what_it_is_or_fails() {
        let source = |text: &str| Source {
            path: "crates/a/src/b.rs".to_string(),
            text: text.to_string(),
        };
        let said = summary(&source("//! One\n//! line.\n//!\n//! More.\nuse a;\n"));
        assert_eq!(said.as_deref(), Ok("One line."));
        let silent = summary(&source("use a;\n")).unwrap_or_else(|why| why);
        assert!(
            silent.contains("crates/a/src/b.rs says nothing"),
            "{silent}"
        );
    }

    #[test]
    fn tests_are_not_the_code() {
        for path in [
            "crates/a/src/tests/b.rs",
            "crates/a/src/x/tests.rs",
            "crates/a/src/x/synth_tests.rs",
        ] {
            assert!(is_test(path), "{path}");
        }
        assert!(!is_test("crates/tests/src/b.rs"));
        assert!(!is_test("crates/a/src/testdata.rs"));
    }

    #[test]
    fn an_rfc_of_another_repository_is_not_ours() {
        let text = "RFC-0033, RFC-0008 phase 4, notatree-cuo RFC-0002, RFC-x\n#[cfg(test)]\n\
                    mod tests {\n// RFC-0001\n}\n";
        assert_eq!(cited(text), BTreeSet::from([8, 33]));
        assert_eq!(rfc_title("# RFC-0033: The: Island\n"), "The: Island");
    }

    /// Two pull requests that each add a file and a number merge without a conflict only while
    /// nothing on a page depends on the other lines of it.
    #[test]
    fn what_one_file_says_moves_no_other_line() {
        let source = |name: &str, extra: &str| Source {
            path: format!("crates/a/src/{name}.rs"),
            text: format!("//! {name} it is.\n{extra}"),
        };
        let krate = |sources| Krate {
            name: "a".to_string(),
            folder: "crates/a".to_string(),
            deps: BTreeSet::new(),
            sources,
        };
        let page = |sources| crate_page(&krate(sources), &rfcs()).unwrap_or_else(|why| why);
        let before = page(vec![source("lib", ""), source("z", "const Z: u8 = 1;\n")]);
        let after = page(vec![
            source("lib", ""),
            source("m", "const M: u8 = 1;\n"),
            source("z", "const Z: u8 = 1;\n"),
        ]);
        let mut kept = after.lines();
        for line in before.lines() {
            assert!(kept.any(|other| other == line), "{line} moved");
        }
    }
}
