//! `cargo xtask wiki`: the pages of `docs/` as a site with a menu and a search box, and
//! `wiki-guard`, which fails when a page of it links to a file that is not there (RFC-0056).
//!
//! The site has no text of its own. It holds the generated pages and the RFCs, and [mdBook] lays
//! them out. A page keeps its text and only its links change: to another page of the site, or, for
//! any other file of the repository, to that file on GitHub. So a new page of any of the
//! [`SECTIONS`] is on the site, and in its menu, with nobody adding it.
//!
//! Everything is written under `target/wiki/`, never into the repository. `.github/workflows/wiki.yml`
//! publishes it, once the owner turns GitHub Pages on.
//!
//! [mdBook]: https://rust-lang.github.io/mdBook/

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use crate::tables::files_ending;

/// Where the site is made: mdBook's sources in `src/`, the site itself in `book/`.
const OUT_DIR: &str = "target/wiki";
/// Where the files that are no pages of the site are read.
const GITHUB: &str = "https://github.com/ds-shard/dss";
/// The page a folder opens with.
const INDEX: &str = "README.md";

/// A part of the site: the folder of `docs/` it holds.
struct Section {
    /// Its folder in the site.
    slug: &'static str,
    dir: &'static str,
    title: &'static str,
    /// What it holds, for the first page.
    about: &'static str,
}

/// The parts of the site, in the order of its menu. One whose folder has no pages is left out.
const SECTIONS: [Section; 6] = [
    Section {
        slug: "roadmap",
        dir: "docs/reference/roadmap",
        title: "Roadmap & Maturidade",
        about: "o que está pronto, em voo e só no papel por subsistema e estágio",
    },
    Section {
        slug: "guia",
        dir: "docs/reference/guide",
        title: "Guia do jogador",
        about: "o que se aprende na praça, nas lojas e nos ofícios",
    },
    Section {
        slug: "segredos",
        dir: "docs/reference/secrets",
        title: "Segredos",
        about: "o que o jogo deixa para descobrir; estraga a surpresa",
    },
    Section {
        slug: "catalogos",
        dir: "docs/design/catalogs",
        title: "Catálogos",
        about: "skills, criaturas, essências, itens e artefatos em tabelas",
    },
    Section {
        slug: "codigo",
        dir: "docs/reference/code",
        title: "Código",
        about: "cada arquivo do servidor, os seus números e o vocabulário do mundo (em inglês)",
    },
    Section {
        slug: "rfcs",
        dir: "docs/rfcs",
        title: "Decisões (RFCs)",
        about: "por que as coisas são como são",
    },
];

/// mdBook's configuration. Its own preprocessors stay off: the pages are plain Markdown, and one of
/// them would read `{{#` as an order.
const BOOK: &str = r#"[book]
title = "Wiki do dss"
language = "pt-BR"

[build]
use-default-preprocessors = false

[output.html]
no-section-label = true
additional-js = ["search.js"]
git-repository-url = "https://github.com/ds-shard/dss"
site-url = "/dss/"

[output.html.fold]
enable = true

[output.html.print]
enable = false

[output.html.search]
limit-results = 50
"#;

/// How the search box finds words in Portuguese.
const SEARCH: &str = include_str!("wiki_search.js");

/// Makes the site.
pub(crate) fn run(root: &Path) -> Result<(), String> {
    let out = root.join(OUT_DIR);
    let src = out.join("src");
    if src.is_dir() {
        fs::remove_dir_all(&src).map_err(|e| format!("wiki: {OUT_DIR}/src: {e}"))?;
    }
    let site = Site::of(root)?;
    if !site.problems.is_empty() {
        return Err(site.broken());
    }
    let write = |path: &Path, text: &str| {
        let fail = |e: std::io::Error| format!("wiki: {}: {e}", path.display());
        path.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .map_err(fail)?;
        fs::write(path, text).map_err(fail)
    };
    write(&out.join("book.toml"), BOOK)?;
    write(&out.join("search.js"), SEARCH)?;
    for (path, text) in &site.pages {
        write(&src.join(path), text)?;
    }
    let built = Command::new("mdbook").arg("build").arg(&out).status();
    match built {
        Ok(status) if status.success() => {
            println!("[xtask] the wiki is in {OUT_DIR}/book/index.html");
            Ok(())
        }
        Ok(status) => Err(format!("wiki: `mdbook build` exited with {status}")),
        Err(e) => Err(format!(
            "wiki: `mdbook` did not start ({e}): run inside `nix develop`, or `cargo install \
             mdbook --locked`"
        )),
    }
}

/// Ratchet (RFC-0056): every link in the pages of the wiki leads to a file that is there.
pub(crate) fn guard_wiki(root: &Path) -> Result<(), String> {
    let site = Site::of(root)?;
    if site.problems.is_empty() {
        Ok(())
    } else {
        Err(site.broken())
    }
}

/// The sources of the site.
#[derive(Default)]
struct Site {
    /// Path in the site → text.
    pages: BTreeMap<String, String>,
    /// Links that lead nowhere.
    problems: Vec<String>,
}

impl Site {
    fn of(root: &Path) -> Result<Self, String> {
        let mut held = Vec::new();
        for section in &SECTIONS {
            let dir = root.join(section.dir);
            if dir.is_dir() {
                let files = files_ending(&dir, ".md")?;
                if !files.is_empty() {
                    held.push((section, files));
                }
            }
        }
        Ok(Self::made_of(&held, &|path| kind_of(&root.join(path))))
    }

    /// The site of the `held` files, where `kind` tells what a path of the repository is.
    fn made_of(
        held: &[(&Section, BTreeMap<String, String>)],
        kind: &dyn Fn(&str) -> Option<Kind>,
    ) -> Self {
        let mut on_site = BTreeMap::new();
        for (section, files) in held {
            for name in files.keys() {
                let place = format!("{}/{}", section.slug, name.replace(INDEX, "index.md"));
                on_site.insert(format!("{}/{name}", section.dir), place);
            }
            on_site.insert(
                section.dir.to_string(),
                format!("{}/index.md", section.slug),
            );
        }

        let mut site = Self::default();
        let mut menu = String::from("# Wiki do dss\n\n[Início](index.md)\n\n");
        let mut front = String::from(
            "# Wiki do dss\n\nTudo aqui sai do [repositório do servidor](https://github.com/ds-shard/dss) \
             e muda junto com ele. Para achar uma coisa, use a busca (a lupa no alto).\n\n",
        );
        for (section, files) in held {
            let Section {
                slug, title, about, ..
            } = section;
            menu.push_str(&format!("- [{title}]({slug}/index.md)\n"));
            front.push_str(&format!("- [{title}]({slug}/index.md): {about}\n"));
            let mut index = format!("# {title}\n\n{}.\n\n", capital(about));
            for name in in_order(files) {
                let text = &files[name];
                let heading = heading(text).unwrap_or(name);
                let heading: String = heading.chars().filter(|c| !"`[]*".contains(*c)).collect();
                menu.push_str(&format!("  - [{heading}]({slug}/{name})\n"));
                index.push_str(&format!("- [{heading}]({name})\n"));
            }
            if !files.contains_key(INDEX) {
                site.pages.insert(format!("{slug}/index.md"), index);
            }
            for (name, text) in files {
                let path = format!("{}/{name}", section.dir);
                let page = with_links(text, |target| {
                    let link = resolve(&path, target, &on_site, kind);
                    if link.is_none() {
                        site.problems.push(format!("{path}: {target}"));
                    }
                    link.unwrap_or_else(|| target.to_string())
                });
                site.pages.insert(on_site[&path].clone(), page);
            }
        }
        site.pages.insert("SUMMARY.md".to_string(), menu);
        site.pages.insert("index.md".to_string(), front);
        site
    }

    fn broken(&self) -> String {
        format!(
            "wiki-guard: these links of the pages of docs/ lead to no file (correct the link, or \
             where the page is generated from):\n  {}",
            self.problems.join("\n  ")
        )
    }
}

/// What a path of the repository is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Folder,
}

fn kind_of(path: &Path) -> Option<Kind> {
    if path.is_dir() {
        Some(Kind::Folder)
    } else {
        path.is_file().then_some(Kind::File)
    }
}

/// The pages of a folder but for the one it opens with: first those that a line of that one opens
/// with a link to, in its order, then the others by name.
fn in_order(files: &BTreeMap<String, String>) -> Vec<&str> {
    let mut order: Vec<&str> = Vec::new();
    let mut linked = Vec::new();
    for line in files.get(INDEX).into_iter().flat_map(|index| index.lines()) {
        let mut first = None;
        with_links(line, |target| {
            first.get_or_insert_with(|| target.to_string());
            String::new()
        });
        linked.extend(first);
    }
    for name in linked.iter().chain(files.keys()) {
        if let Some((name, _)) = files.get_key_value(name)
            && name != INDEX
            && !order.contains(&name.as_str())
        {
            order.push(name);
        }
    }
    order
}

/// Where `target`, linked from the page `from` of the repository, is for a reader of the site.
/// `None` when no such file is there.
fn resolve(
    from: &str,
    target: &str,
    on_site: &BTreeMap<String, String>,
    kind: &dyn Fn(&str) -> Option<Kind>,
) -> Option<String> {
    if target.starts_with('#') || target.contains(':') {
        return Some(target.to_string());
    }
    let (path, anchor) = target.split_once('#').unwrap_or((target, ""));
    let anchor = if anchor.is_empty() {
        String::new()
    } else {
        format!("#{anchor}")
    };
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    let path = parts.join("/");
    if let Some(place) = on_site.get(&path) {
        // Every page of the site is one folder deep.
        return Some(format!("../{place}{anchor}"));
    }
    let view = match kind(&path)? {
        Kind::File => "blob",
        Kind::Folder => "tree",
    };
    Some(format!("{GITHUB}/{view}/main/{path}{anchor}"))
}

/// `text` with the target of each of its links changed by `change`. What stands in code is no link.
fn with_links(text: &str, mut change: impl FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fenced = false;
    for line in text.split_inclusive('\n') {
        let fence = line.trim_start().starts_with("```");
        if fence {
            fenced = !fenced;
        }
        if fence || fenced {
            out.push_str(line);
            continue;
        }
        let mut rest = line;
        let mut in_code = false;
        while let Some(at) = rest.find(['`', ']']) {
            let (before, from) = rest.split_at(at);
            out.push_str(before);
            if let Some(after) = from.strip_prefix('`') {
                in_code = !in_code;
                out.push('`');
                rest = after;
            } else if !in_code
                && let Some(target) = from.strip_prefix("](")
                && let Some(end) = target.find(')')
            {
                out.push_str("](");
                out.push_str(&change(&target[..end]));
                out.push(')');
                rest = &target[end + 1..];
            } else {
                out.push(']');
                rest = &from[1..];
            }
        }
        out.push_str(rest);
    }
    out
}

/// The text of a page's first heading.
fn heading(text: &str) -> Option<&str> {
    text.lines().find_map(|line| line.strip_prefix("# "))
}

/// `text` with its first letter in upper case.
fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(held: &[(&str, &str)]) -> BTreeMap<String, String> {
        let held = held.iter();
        held.map(|(name, text)| (name.to_string(), text.to_string()))
            .collect()
    }

    /// A site of a guide with an index and catalogs without one, in a repository that also has
    /// `AGENTS.md` and `data/`.
    fn site(words: &str) -> Site {
        let [_, guide, _, catalogs, ..] = &SECTIONS;
        let guide_files = files(&[
            (
                INDEX,
                "# Guia\n\n- [Palavras](words.md), ver [depois](later.md)\n- [A praça](town.md)\n",
            ),
            ("town.md", "# A praça\n"),
            ("words.md", words),
            ("later.md", "# `Depois` [novo]\n"),
        ]);
        let held = [
            (guide, guide_files),
            (catalogs, files(&[("skills.md", "# Skills\n")])),
        ];
        Site::made_of(&held, &|path| match path {
            "AGENTS.md" => Some(Kind::File),
            "data" => Some(Kind::Folder),
            _ => None,
        })
    }

    #[test]
    fn the_menu_follows_the_index_and_leaves_no_page_out() {
        let site = site("# Palavras\n");
        assert_eq!(
            site.pages["SUMMARY.md"],
            "# Wiki do dss\n\n[Início](index.md)\n\n\
             - [Guia do jogador](guia/index.md)\n\
             \x20 - [Palavras](guia/words.md)\n\
             \x20 - [A praça](guia/town.md)\n\
             \x20 - [Depois novo](guia/later.md)\n\
             - [Catálogos](catalogos/index.md)\n\
             \x20 - [Skills](catalogos/skills.md)\n"
        );
        assert!(site.pages["catalogos/index.md"].ends_with("- [Skills](skills.md)\n"));
        assert!(!site.pages["index.md"].contains("Segredos"), "no pages yet");
    }

    #[test]
    fn a_link_leads_to_the_site_or_to_github() {
        let site = site(
            "[a](town.md#lojas) [b](../../design/catalogs/skills.md) [c](../../../AGENTS.md) \
             [d](../../../data/) [e](https://example.com/x.md) [f](#aqui) [g](README.md) \
             [h](../../design/catalogs/) `[i](nada.md)`\n```\n[j](nada.md)\n```\n",
        );
        assert_eq!(site.problems, Vec::<String>::new());
        assert_eq!(
            site.pages["guia/words.md"],
            "[a](../guia/town.md#lojas) [b](../catalogos/skills.md) \
             [c](https://github.com/ds-shard/dss/blob/main/AGENTS.md) \
             [d](https://github.com/ds-shard/dss/tree/main/data) [e](https://example.com/x.md) \
             [f](#aqui) [g](../guia/index.md) [h](../catalogos/index.md) \
             `[i](nada.md)`\n```\n[j](nada.md)\n```\n"
        );
    }

    #[test]
    fn a_link_to_no_file_is_named() {
        let site = site("[a](gone.md) [b](../../../../out.md)\n");
        assert_eq!(
            site.problems,
            [
                "docs/reference/guide/words.md: gone.md",
                "docs/reference/guide/words.md: ../../../../out.md"
            ]
        );
    }
}
