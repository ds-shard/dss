//! `rfc-index-guard` (#161): `docs/rfcs/README.md` stays true to the RFC files, numbers are never
//! reused or skipped, and every supersession is marked on both sides. The rules live in that
//! README ("Status, supersession and numbers"); this guard only checks them.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// The statuses `docs/rfcs/README.md` defines.
const STATUSES: [&str; 4] = ["Accepted", "Proposed", "Suggested", "Superseded"];

/// How an index row without a file holds a number for an open PR.
const RESERVED: &str = "Reserved (PR #";

/// Header keys that must name each other back, as `(newer RFC's key, older RFC's key)`.
const PAIRS: [(&str, &str); 2] = [("Supersedes", "Superseded by"), ("Amends", "Amended by")];

/// One RFC file, as its header describes it.
#[derive(Debug)]
struct Rfc {
    file: String,
    status: String,
    /// Supersession header key → the RFC numbers it names.
    refs: BTreeMap<String, BTreeSet<u16>>,
}

/// One row of the README index.
#[derive(Debug)]
struct Row {
    number: u16,
    link: Option<String>,
    status: String,
}

/// Ratchet (#161): reads `docs/rfcs/` and fails on any disagreement [`check`] finds.
pub(crate) fn guard_rfc_index(root: &Path) -> Result<(), String> {
    let dir = root.join("docs").join("rfcs");
    let readme = fs::read_to_string(dir.join("README.md"))
        .map_err(|e| format!("rfc-index-guard: failed to read docs/rfcs/README.md: {e}"))?;
    let mut files = BTreeMap::new();
    let entries = fs::read_dir(&dir)
        .map_err(|e| format!("rfc-index-guard: failed to read docs/rfcs: {e}"))?;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name == "README.md" || !name.ends_with(".md") {
            continue;
        }
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("rfc-index-guard: failed to read {}: {e}", path.display()))?;
        files.insert(name.to_string(), text);
    }
    let problems = check(&files, &readme);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "rfc-index-guard: docs/rfcs/ breaks its own rules (see docs/rfcs/README.md):\n  {}",
            problems.join("\n  ")
        ))
    }
}

/// Every problem with the RFC files (file name → text) and the README index, in a fixed order.
fn check(files: &BTreeMap<String, String>, readme: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let mut rfcs: BTreeMap<u16, Rfc> = BTreeMap::new();
    for (file, text) in files {
        let Some(number) = file_number(file) else {
            problems.push(format!("{file}: an RFC file is named NNNN-title.md"));
            continue;
        };
        match parse_rfc(file, number, text) {
            Ok(rfc) => {
                if let Some(other) = rfcs.get(&number) {
                    problems.push(format!(
                        "RFC-{number:04} is used twice: {} and {file}",
                        other.file
                    ));
                } else {
                    rfcs.insert(number, rfc);
                }
            }
            Err(problem) => problems.push(problem),
        }
        problems.extend(dangling_links(file, text, files));
    }

    let rows = parse_index(readme).unwrap_or_else(|problem| {
        problems.push(problem);
        Vec::new()
    });
    check_rows(&rows, &rfcs, &mut problems);
    check_supersessions(&rfcs, &mut problems);
    problems
}

/// The index against the files: order, one row per number, links, statuses, no gaps.
fn check_rows(rows: &[Row], rfcs: &BTreeMap<u16, Rfc>, problems: &mut Vec<String>) {
    for pair in rows.windows(2) {
        if pair[1].number <= pair[0].number {
            problems.push(format!(
                "index: the RFC-{:04} row comes after RFC-{:04}; rows go in order, one per number",
                pair[1].number, pair[0].number
            ));
        }
    }
    for row in rows {
        let n = row.number;
        match (rfcs.get(&n), &row.link) {
            (Some(rfc), Some(link)) => {
                if *link != rfc.file {
                    problems.push(format!(
                        "index: RFC-{n:04} links {link}, but its file is {}",
                        rfc.file
                    ));
                }
                if row.status != rfc.status {
                    problems.push(format!(
                        "index: RFC-{n:04} is {} in the index but {} in {}",
                        row.status, rfc.status, rfc.file
                    ));
                }
            }
            (Some(rfc), None) => problems.push(format!(
                "index: RFC-{n:04} has a file ({}) but its row links none; a reservation ends when its RFC lands",
                rfc.file
            )),
            (None, Some(link)) => problems.push(format!(
                "index: RFC-{n:04} links {link}, which does not exist"
            )),
            (None, None) if !row.status.starts_with(RESERVED) => problems.push(format!(
                "index: RFC-{n:04} has no file; only a `{RESERVED}N)` row may hold a number"
            )),
            (None, None) => {}
        }
    }
    let indexed: BTreeSet<u16> = rows.iter().map(|row| row.number).collect();
    for (n, rfc) in rfcs {
        if !indexed.contains(n) {
            problems.push(format!("index: RFC-{n:04} ({}) has no row", rfc.file));
        }
    }
    let highest = indexed
        .iter()
        .chain(rfcs.keys())
        .max()
        .copied()
        .unwrap_or(0);
    for n in 1..=highest {
        if !indexed.contains(&n) && !rfcs.contains_key(&n) {
            problems.push(format!(
                "RFC-{n:04} is skipped; numbers are never skipped (hold one with a `{RESERVED}N)` row)"
            ));
        }
    }
}

/// Each `Supersedes` / `Amends` is named back by the older RFC, and the other way round.
fn check_supersessions(rfcs: &BTreeMap<u16, Rfc>, problems: &mut Vec<String>) {
    for (n, rfc) in rfcs {
        for (newer, older) in PAIRS {
            for (key, back) in [(newer, older), (older, newer)] {
                for target in rfc.refs.get(key).into_iter().flatten() {
                    match rfcs.get(target) {
                        None => problems.push(format!(
                            "{}: `{key}` names RFC-{target:04}, which does not exist",
                            rfc.file
                        )),
                        Some(other)
                            if !other.refs.get(back).is_some_and(|names| names.contains(n)) =>
                        {
                            problems.push(format!(
                                "{}: `{key}: RFC-{target:04}`, but {} has no `{back}: RFC-{n:04}`",
                                rfc.file, other.file
                            ));
                        }
                        Some(_) => {}
                    }
                }
            }
        }
        let replaced = rfc.refs.contains_key("Superseded by");
        if replaced != (rfc.status == "Superseded") {
            problems.push(format!(
                "{}: status {} {} a `Superseded by` header; a superseded RFC has both",
                rfc.file,
                rfc.status,
                if replaced { "with" } else { "without" }
            ));
        }
    }
}

/// `0024` from `0024-a-world-to-walk.md`.
fn file_number(file: &str) -> Option<u16> {
    let (digits, rest) = file.split_at_checked(4)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) || !rest.starts_with('-') {
        return None;
    }
    digits.parse().ok()
}

/// The title, status and supersession headers of one RFC: the lines between its `# RFC-NNNN:`
/// title and its first `##` section, as `- **Key:** value` (or `* **Key:** value`) bullets.
fn parse_rfc(file: &str, number: u16, text: &str) -> Result<Rfc, String> {
    let mut lines = text.lines();
    let title = lines.next().unwrap_or_default();
    let expected = format!("# RFC-{number:04}:");
    if !title.starts_with(&expected) {
        return Err(format!("{file}: its first line is `{expected} <title>`"));
    }
    let mut status = None;
    let mut refs: BTreeMap<String, BTreeSet<u16>> = BTreeMap::new();
    for line in lines.take_while(|line| !line.starts_with("## ")) {
        let Some((key, value)) = header_field(line) else {
            continue;
        };
        if key == "Status" {
            let word: String = value
                .trim()
                .chars()
                .take_while(char::is_ascii_alphabetic)
                .collect();
            if !STATUSES.contains(&word.as_str()) {
                return Err(format!(
                    "{file}: status `{word}` is not one of {}",
                    STATUSES.join(", ")
                ));
            }
            status = Some(word);
        } else if PAIRS
            .iter()
            .any(|&(newer, older)| key == newer || key == older)
        {
            refs.entry(key.to_string())
                .or_default()
                .extend(rfc_numbers(value));
        }
    }
    let status = status.ok_or_else(|| format!("{file}: no `- **Status:**` header"))?;
    Ok(Rfc {
        file: file.to_string(),
        status,
        refs,
    })
}

/// `("Amends", " [RFC-0005](…) §3")` from `- **Amends:** [RFC-0005](…) §3`.
fn header_field(line: &str) -> Option<(&str, &str)> {
    let rest = line
        .trim_start()
        .strip_prefix("- **")
        .or_else(|| line.trim_start().strip_prefix("* **"))?;
    rest.split_once(":**")
}

/// Every `RFC-NNNN` a text names, in order of first mention.
fn rfc_numbers(text: &str) -> Vec<u16> {
    text.match_indices("RFC-")
        .filter_map(|(at, _)| {
            let digits = text.get(at + 4..at + 8)?;
            if digits.bytes().all(|b| b.is_ascii_digit()) {
                digits.parse().ok()
            } else {
                None
            }
        })
        .collect()
}

/// Links from `file` to an RFC file (`(NNNN-….md)`, an anchor allowed) that does not exist.
fn dangling_links(file: &str, text: &str, files: &BTreeMap<String, String>) -> Vec<String> {
    let mut problems = Vec::new();
    for (at, _) in text.match_indices("](") {
        let rest = &text[at + 2..];
        let Some(end) = rest.find(')') else {
            continue;
        };
        let target = rest[..end].split('#').next().unwrap_or_default();
        if file_number(target).is_some() && target.ends_with(".md") && !files.contains_key(target) {
            problems.push(format!("{file}: links {target}, which does not exist"));
        }
    }
    problems
}

/// The rows of the table under `## Index`: `| [NNNN](file) | title | status |`, or
/// `| NNNN | title | Reserved (PR #N) |` for a number an open PR holds.
fn parse_index(readme: &str) -> Result<Vec<Row>, String> {
    let mut lines = readme.lines().skip_while(|line| line.trim() != "## Index");
    if lines.next().is_none() {
        return Err("README.md: no `## Index` section".to_string());
    }
    let table = lines
        .skip_while(|line| !line.starts_with('|'))
        .take_while(|line| line.starts_with('|'))
        .skip(2); // header row and its separator
    let mut rows = Vec::new();
    for line in table {
        let cells: Vec<&str> = line
            .trim()
            .trim_matches('|')
            .split('|')
            .map(str::trim)
            .collect();
        let &[number, _title, status] = cells.as_slice() else {
            return Err(format!(
                "README.md: index row `{line}` does not have three cells"
            ));
        };
        let (digits, link) = match number.strip_prefix('[') {
            Some(rest) => {
                let (digits, rest) = rest
                    .split_once("](")
                    .ok_or_else(|| format!("README.md: index row `{line}`: bad link"))?;
                (digits, Some(rest.trim_end_matches(')').to_string()))
            }
            None => (number, None),
        };
        let number = digits
            .parse()
            .map_err(|_| format!("README.md: index row `{line}`: `{digits}` is not a number"))?;
        let status = if status.starts_with(RESERVED) {
            status.to_string()
        } else {
            status
                .chars()
                .take_while(char::is_ascii_alphabetic)
                .collect()
        };
        rows.push(Row {
            number,
            link,
            status,
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    const README: &str = "# RFCs\n\n## Index\n\n| RFC | Title | Status |\n| :--- | :--- | :--- |\n\
        | [0001](0001-one.md) | One | Accepted |\n\
        | [0002](0002-two.md) | Two | Accepted |\n\
        | 0003 | Three | Reserved (PR #9) |\n";

    fn files(list: &[(&str, &str)]) -> BTreeMap<String, String> {
        list.iter()
            .map(|(file, text)| ((*file).to_string(), (*text).to_string()))
            .collect()
    }

    fn good() -> BTreeMap<String, String> {
        files(&[
            (
                "0001-one.md",
                "# RFC-0001: One\n\n- **Status:** Accepted\n- **Amended by:** [RFC-0002](0002-two.md) §1\n\n## Context\n",
            ),
            (
                "0002-two.md",
                "# RFC-0002: Two\n\n* **Status:** Accepted (2026-12-19)\n\n* **Amends:** [RFC-0001](0001-one.md) §1\n\n## Context\n\n- **Amends:** RFC-0009 in the body is not a header\n",
            ),
        ])
    }

    fn problems_with(
        edit: impl FnOnce(&mut BTreeMap<String, String>),
        readme: &str,
    ) -> Vec<String> {
        let mut rfcs = good();
        edit(&mut rfcs);
        check(&rfcs, readme)
    }

    #[test]
    fn a_log_that_keeps_the_rules_passes() {
        assert_eq!(check(&good(), README), Vec::<String>::new());
    }

    #[test]
    fn two_files_with_one_number_fail() {
        let problems = problems_with(
            |rfcs| {
                rfcs.insert(
                    "0002-again.md".to_string(),
                    "# RFC-0002: Again\n\n- **Status:** Proposed\n".to_string(),
                );
            },
            README,
        );
        assert!(
            problems
                .iter()
                .any(|p| p.contains("RFC-0002 is used twice")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_skipped_number_fails_unless_reserved() {
        let readme = README.replace("| 0003 | Three | Reserved (PR #9) |\n", "");
        let problems = problems_with(
            |rfcs| {
                rfcs.insert(
                    "0004-four.md".to_string(),
                    "# RFC-0004: Four\n\n- **Status:** Proposed\n".to_string(),
                );
            },
            &format!("{readme}| [0004](0004-four.md) | Four | Proposed |\n"),
        );
        assert!(
            problems.iter().any(|p| p.contains("RFC-0003 is skipped")),
            "{problems:?}"
        );
    }

    #[test]
    fn rows_out_of_order_or_unlike_their_files_fail() {
        let swapped = README.replace(
            "| [0001](0001-one.md) | One | Accepted |\n| [0002](0002-two.md) | Two | Accepted |\n",
            "| [0002](0002-two.md) | Two | Proposed |\n| [0001](0001-one.md) | One | Accepted |\n",
        );
        let problems = check(&good(), &swapped);
        assert!(
            problems.iter().any(|p| p.contains("comes after")),
            "{problems:?}"
        );
        assert!(
            problems
                .iter()
                .any(|p| p.contains("is Proposed in the index but Accepted")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_file_without_a_row_and_a_row_without_a_file_fail() {
        let problems = check(
            &good(),
            &README.replace(
                "| 0003 | Three | Reserved (PR #9) |\n",
                "| 0003 | Three | Accepted |\n",
            ),
        );
        assert!(
            problems.iter().any(|p| p.contains("only a `Reserved")),
            "{problems:?}"
        );
        let problems = check(
            &good(),
            &README.replace("| [0002](0002-two.md) | Two | Accepted |\n", ""),
        );
        assert!(
            problems
                .iter()
                .any(|p| p.contains("(0002-two.md) has no row")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_reservation_for_a_number_that_landed_fails() {
        let problems = problems_with(
            |rfcs| {
                rfcs.insert(
                    "0003-three.md".to_string(),
                    "# RFC-0003: Three\n\n- **Status:** Accepted\n".to_string(),
                );
            },
            README,
        );
        assert!(
            problems.iter().any(|p| p.contains("a reservation ends")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_supersession_named_on_one_side_only_fails() {
        let problems = problems_with(
            |rfcs| {
                rfcs.insert(
                    "0001-one.md".to_string(),
                    "# RFC-0001: One\n\n- **Status:** Accepted\n".to_string(),
                );
            },
            README,
        );
        assert!(
            problems
                .iter()
                .any(|p| p
                    .contains("`Amends: RFC-0001`, but 0001-one.md has no `Amended by: RFC-0002`")),
            "{problems:?}"
        );
    }

    #[test]
    fn an_unknown_status_or_a_lone_superseded_fails() {
        let problems = problems_with(
            |rfcs| {
                rfcs.insert(
                    "0002-two.md".to_string(),
                    "# RFC-0002: Two\n\n- **Status:** Draft\n".to_string(),
                );
            },
            README,
        );
        assert!(
            problems.iter().any(|p| p.contains("status `Draft`")),
            "{problems:?}"
        );
        let problems = problems_with(
            |rfcs| {
                rfcs.insert(
                    "0001-one.md".to_string(),
                    "# RFC-0001: One\n\n- **Status:** Superseded\n- **Amended by:** RFC-0002\n"
                        .to_string(),
                );
            },
            &README.replace("| One | Accepted |", "| One | Superseded |"),
        );
        assert!(
            problems
                .iter()
                .any(|p| p.contains("without a `Superseded by`")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_link_to_a_missing_rfc_file_fails() {
        let problems = problems_with(
            |rfcs| {
                rfcs.insert(
                    "0001-one.md".to_string(),
                    "# RFC-0001: One\n\n- **Status:** Accepted\n- **Amended by:** [RFC-0002](0002-two.md)\n\nSee [RFC-0002](0002-old-name.md#3).\n".to_string(),
                );
            },
            README,
        );
        assert!(
            problems
                .iter()
                .any(|p| p == "0001-one.md: links 0002-old-name.md, which does not exist"),
            "{problems:?}"
        );
    }

    #[test]
    fn numbers_and_header_fields_parse() {
        assert_eq!(file_number("0024-a-world-to-walk.md"), Some(24));
        assert_eq!(file_number("README.md"), None);
        assert_eq!(file_number("24-short.md"), None);
        assert_eq!(
            rfc_numbers("[RFC-0016](x) §4, RFC-0023 §5 and RFC-12"),
            vec![16, 23]
        );
        assert_eq!(
            header_field("* **Amends:** RFC-0001"),
            Some(("Amends", " RFC-0001"))
        );
        assert_eq!(header_field("Plain text"), None);
    }
}
