//! `cargo xtask tables`: the catalogs of `data/`, written out as Markdown tables to read
//! (`docs/design/catalogs/`), and `catalog-tables-guard`, which fails when a table no longer says
//! what its catalog says.
//!
//! The TOML files own every number and `uo-world` checks them; this only lays them out. So
//! nothing here knows which fields an entry must have: a field no column shows lands in a last
//! column, "Outros campos", and is never dropped in silence.
//!
//! The tables are in Portuguese, like the catalogs.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use toml::{Table, Value};

/// The command that writes the tables, as the guard names it.
const COMMAND: &str = "cargo xtask tables";
/// Where the tables live. Every Markdown file in it is one of them.
const OUT_DIR: &str = "docs/design/catalogs";
/// The skills catalog (RFC-0046).
const SKILLS: &str = "data/skills.toml";
/// The Labyrinth's catalogs (RFC-0033 §3.3), one file for some floors each, and [`METALS`].
const LABYRINTH_DIR: &str = "data/labyrinth";
/// The file of [`LABYRINTH_DIR`] about its metals (RFC-0055 step 5b).
const METALS: &str = "metals.toml";
/// The skill id constants referenced by `uo-world` (RFC-0046).
const SKILL_IDS: &str = "crates/uo-types/src/skill_ids.rs";
/// Production source root scanned for live skill references.
const UO_WORLD_SRC: &str = "crates/uo-world/src";

/// Writes every table.
pub(crate) fn run(root: &Path) -> Result<(), String> {
    let dir = root.join(OUT_DIR);
    fs::create_dir_all(&dir).map_err(|e| format!("tables: {OUT_DIR}: {e}"))?;
    let wanted = render_all(root)?;
    for (name, text) in &wanted {
        fs::write(dir.join(name), text).map_err(|e| format!("tables: {OUT_DIR}/{name}: {e}"))?;
        println!("[xtask] wrote {OUT_DIR}/{name}");
    }
    guard_catalog_tables(root)
}

/// Ratchet: `docs/design/catalogs/` holds what `cargo xtask tables` writes, and nothing else.
pub(crate) fn guard_catalog_tables(root: &Path) -> Result<(), String> {
    let problems = check(&render_all(root)?, &written(root)?);
    if problems.is_empty() {
        return Ok(());
    }
    Err(format!(
        "catalog-tables-guard: the tables in {OUT_DIR}/ are not what the catalogs in data/ say. \
         Run `{COMMAND}` and commit what it writes (never edit a table by hand, nor merge one: \
         take either side and run it again):\n  {}",
        problems.join("\n  ")
    ))
}

/// How the pages on disk (file name → text) differ from the `wanted` ones, in a fixed order.
pub(crate) fn check(
    wanted: &BTreeMap<String, String>,
    written: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut problems = Vec::new();
    for (name, text) in wanted {
        match written.get(name) {
            None => problems.push(format!("{name}: missing")),
            Some(have) if have != text => {
                let same = have.lines().zip(text.lines()).take_while(|(a, b)| a == b);
                problems.push(format!("{name}: differs from line {}", same.count() + 1));
            }
            Some(_) => {}
        }
    }
    for name in written.keys().filter(|name| !wanted.contains_key(*name)) {
        problems.push(format!("{name}: nothing makes it, delete it"));
    }
    problems
}

/// The Markdown files of [`OUT_DIR`], file name → text.
fn written(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let dir = root.join(OUT_DIR);
    if !dir.is_dir() {
        return Ok(BTreeMap::new());
    }
    files_ending(&dir, ".md")
}

/// The files of `dir` whose name ends in `suffix`, file name → text.
pub(crate) fn files_ending(dir: &Path, suffix: &str) -> Result<BTreeMap<String, String>, String> {
    let fail = |e: std::io::Error| format!("tables: {}: {e}", dir.display());
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(dir).map_err(fail)? {
        let path = entry.map_err(fail)?.path();
        if let Some(name) = path.file_name().and_then(|name| name.to_str())
            && name.ends_with(suffix)
        {
            let text = fs::read_to_string(&path)
                .map_err(|e| format!("tables: {}: {e}", path.display()))?;
            files.insert(name.to_string(), text);
        }
    }
    Ok(files)
}

/// Every table the catalogs make, file name → text.
fn render_all(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    let source = fs::read_to_string(root.join(SKILLS)).map_err(|e| format!("{SKILLS}: {e}"))?;
    let usage = scan_uo_world_skill_usage(root)?;
    let skills = render_skills(&source, &usage).map_err(|e| format!("{SKILLS}: {e}"))?;
    out.insert("skills.md".to_string(), skills);
    for (name, source) in files_ending(&root.join(LABYRINTH_DIR), ".toml")? {
        let path = format!("{LABYRINTH_DIR}/{name}");
        let render = if name == METALS {
            render_metals
        } else {
            render_labyrinth
        };
        let text = render(&path, &source).map_err(|e| format!("{path}: {e}"))?;
        out.insert(format!("labyrinth_{}.md", name.replace(".toml", "")), text);
    }
    Ok(out)
}

// --- Skills --------------------------------------------------------------------------------

/// Which catalog skills are backed by live `uo-world` code (`uo_types::skill_ids::NAMED`).
#[derive(Debug, Default)]
struct SkillUsage {
    /// Catalog slugs whose `skill_ids` constant appears in non-test `uo-world` code.
    used_slugs: BTreeSet<String>,
    /// Catalog slugs declared in `skill_ids::NAMED` with no non-test `uo-world` reference:
    /// `slug -> CONST_NAME`.
    unused_constants: BTreeMap<String, String>,
}

/// Extracts `(CONST_NAME, slug)` pairs from `pub const NAMED` in `skill_ids.rs`.
fn parse_named_skill_ids(source: &str) -> Vec<(String, String)> {
    let Some(start) = source.find("pub const NAMED:") else {
        return Vec::new();
    };
    let rest = &source[start..];
    let Some(open) = rest.find("= [") else {
        return Vec::new();
    };
    let body = &rest[open + 3..];
    let Some(close) = body.find("];") else {
        return Vec::new();
    };
    let mut pairs = Vec::new();
    for line in body[..close].lines() {
        let trimmed = line.split("//").next().unwrap_or("").trim();
        let Some(inner) = trimmed
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix("),").or_else(|| s.strip_suffix(')')))
        else {
            continue;
        };
        let Some((const_part, slug_part)) = inner.split_once(',') else {
            continue;
        };
        let const_name = const_part.trim();
        let slug = slug_part.trim().trim_matches('"');
        if !const_name.is_empty() && !slug.is_empty() {
            pairs.push((const_name.to_string(), slug.to_string()));
        }
    }
    pairs
}

fn scan_uo_world_skill_usage(root: &Path) -> Result<SkillUsage, String> {
    let skill_ids_src =
        fs::read_to_string(root.join(SKILL_IDS)).map_err(|e| format!("{SKILL_IDS}: {e}"))?;
    let named = parse_named_skill_ids(&skill_ids_src);
    let mut files = Vec::new();
    collect_rust_sources(&root.join(UO_WORLD_SRC), &mut files)?;
    let mut corpus = String::new();
    for path in files {
        let text =
            fs::read_to_string(&path).map_err(|e| format!("tables: {}: {e}", path.display()))?;
        corpus.push_str(&prod_code_without_comments(&text));
        corpus.push('\n');
    }
    Ok(classify_skill_usage(&named, &corpus))
}

fn classify_skill_usage(named: &[(String, String)], corpus: &str) -> SkillUsage {
    let mut usage = SkillUsage::default();
    for (const_name, slug) in named {
        if contains_ident(corpus, const_name) {
            usage.used_slugs.insert(slug.clone());
        } else {
            usage
                .unused_constants
                .insert(slug.clone(), const_name.clone());
        }
    }
    usage
}

fn collect_rust_sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("tables: {}: {e}", dir.display());
    for entry in fs::read_dir(dir).map_err(fail)? {
        let path = entry.map_err(fail)?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if name == "tests" {
                continue;
            }
            collect_rust_sources(&path, out)?;
        } else if name.ends_with(".rs") && !name.ends_with("tests.rs") && !name.ends_with("test.rs")
        {
            out.push(path);
        }
    }
    Ok(())
}

/// Keeps only lines before the first `#[cfg(test)]` attribute, dropping `//` comments.
fn prod_code_without_comments(source: &str) -> String {
    let mut out = String::new();
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed == "#[cfg(test)]" {
            break;
        }
        let code = line.split("//").next().unwrap_or("");
        out.push_str(code);
        out.push('\n');
    }
    out
}

fn contains_ident(haystack: &str, needle: &str) -> bool {
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bytes = haystack.as_bytes();
    let mut from = 0;
    while let Some(rel) = haystack[from..].find(needle) {
        let start = from + rel;
        let end = start + needle.len();
        let before_ok = start == 0 || !is_ident(bytes[start - 1]);
        let after_ok = end == bytes.len() || !is_ident(bytes[end]);
        if before_ok && after_ok {
            return true;
        }
        from = start + 1;
    }
    false
}

fn render_skills(source: &str, usage: &SkillUsage) -> Result<String, String> {
    let mut file = parse(source)?;
    let meta = match file.remove("meta") {
        Some(Value::Table(meta)) => meta,
        _ => Table::new(),
    };
    let domains = take_entries(&mut file, "domains")?;
    let skills = take_entries(&mut file, "skills")?;
    nothing_left(&file)?;

    let names: BTreeMap<&str, &str> = skills
        .iter()
        .filter_map(|skill| Some((text(skill, "slug")?, text(skill, "name")?)))
        .collect();
    let named = |slug: &str| (*names.get(slug).unwrap_or(&slug)).to_string();

    let mut out = heading("Skills", SKILLS);
    if meta.get("status").and_then(Value::as_str) == Some("provisional") {
        out.push_str("\n**Provisório:** o catálogo inteiro ainda está marcado como provisório.\n");
    }
    out.push_str(
        "\nO porquê do catálogo e as regras de ganho estão na \
         [RFC-0046](../../rfcs/0046-original-skills-catalog.md). Em cada domínio, um tronco vem em \
         negrito e as especialidades dele logo abaixo, com ↳. \"Aproveita\" é a skill que empresta \
         parte do seu valor a esta.\n",
    );

    let in_domain = |slug: &str| -> Vec<&Table> {
        let of = |skill: &&Table| text(skill, "domain") == Some(slug);
        skills.iter().filter(of).collect()
    };
    let is_trunk = |skill: &&&Table| text(skill, "layer") == Some("trunk");

    let is_used =
        |skill: &&Table| text(skill, "slug").is_some_and(|slug| usage.used_slugs.contains(slug));
    let is_unused_const = |skill: &&Table| {
        text(skill, "slug").is_some_and(|slug| usage.unused_constants.contains_key(slug))
    };

    out.push_str("\n## Resumo\n\n");
    let mut summary = Grid::new(&[
        "Domínio",
        "Troncos",
        "Especialidades",
        "Total",
        "Com regra",
        "Só constante",
        "Motor",
    ]);
    let mut totals = [0; 4];
    let mut by_engine: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
    for domain in &domains {
        let of = in_domain(text(domain, "slug").unwrap_or_default());
        let trunks = of.iter().filter(is_trunk).count();
        let used = of.iter().filter(|s| is_used(s)).count();
        let unused_const = of.iter().filter(|s| is_unused_const(s)).count();
        let engine = text(domain, "engine").unwrap_or_default();
        totals[0] += trunks;
        totals[1] += of.len();
        totals[2] += used;
        totals[3] += unused_const;
        let entry = by_engine.entry(engine).or_insert([0; 3]);
        entry[0] += used;
        entry[1] += unused_const;
        entry[2] += of.len();
        summary.row([
            escaped(text(domain, "name").unwrap_or_default()),
            trunks.to_string(),
            (of.len() - trunks).to_string(),
            of.len().to_string(),
            used.to_string(),
            unused_const.to_string(),
            code(engine),
        ]);
    }
    summary.row([
        "**Todos**".to_string(),
        totals[0].to_string(),
        (totals[1] - totals[0]).to_string(),
        totals[1].to_string(),
        totals[2].to_string(),
        totals[3].to_string(),
        String::new(),
    ]);
    out.push_str(&summary.render());
    if totals[1] != skills.len() {
        return Err(format!(
            "{} skills, but the domains hold {}",
            skills.len(),
            totals[1]
        ));
    }

    out.push_str("\n## Por motor\n\n");
    let mut engines = Grid::new(&["Motor", "Com regra", "Só constante", "Total"]);
    for (engine, [used, unused_const, total]) in &by_engine {
        engines.row([
            code(engine),
            used.to_string(),
            unused_const.to_string(),
            total.to_string(),
        ]);
    }
    engines.row([
        "**Todos**".to_string(),
        totals[2].to_string(),
        totals[3].to_string(),
        totals[1].to_string(),
    ]);
    out.push_str(&engines.render());

    for domain in &domains {
        let of = in_domain(text(domain, "slug").unwrap_or_default());
        out.push_str(&format!(
            "\n## {}\n\n",
            escaped(text(domain, "name").unwrap_or_default())
        ));
        let mut grid = Grid::new(&[
            "Id",
            "Skill",
            "Atributo",
            "Dificuldade",
            "Uso",
            "Regra",
            "Aproveita",
            "Papel",
            OTHERS,
        ]);
        for skill in families(&of) {
            let mut row = Row::new(skill);
            let id = row.take("id");
            let name = row.take("name");
            let slug = row
                .raw("slug")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let layer = row.raw("layer").and_then(Value::as_str);
            let parent = row.raw("parent").and_then(Value::as_str);
            row.known("slug");
            row.known("domain");
            let name = if layer == Some("trunk") {
                format!("**{name}**")
            } else if of
                .iter()
                .any(|s| parent.is_some() && text(s, "slug") == parent)
            {
                format!("↳ {name}")
            } else {
                format!("↳ {name} (de {})", escaped(&named(parent.unwrap_or("?"))))
            };
            let attr = row.take("base_attr").to_uppercase();
            let difficulty = row.word("difficulty");
            let kind = row.word("kind");
            let rule = if usage.used_slugs.contains(&slug) {
                "Sim".to_string()
            } else if let Some(const_name) = usage.unused_constants.get(&slug) {
                format!("Só constante (`{const_name}`)")
            } else {
                "—".to_string()
            };
            let defaults = row.raw("defaults").and_then(Value::as_array);
            let defaults = defaults.into_iter().flatten().map(|edge| {
                let skill = edge.get("skill").and_then(Value::as_str);
                let factor = edge.get("factor").and_then(number).unwrap_or_default();
                format!(
                    "{} {}%",
                    escaped(&named(skill.unwrap_or("?"))),
                    decimal(factor * 100.0)
                )
            });
            let defaults = defaults.collect::<Vec<_>>().join(", ");
            let role = row.take("role");
            grid.row([
                id,
                name,
                attr,
                difficulty,
                kind,
                rule,
                defaults,
                role,
                row.others(),
            ]);
        }
        out.push_str(&grid.render());
    }
    Ok(out)
}

/// `skills` with every specialty right after its trunk. One whose trunk is not among them goes
/// last.
fn families<'a>(skills: &[&'a Table]) -> Vec<&'a Table> {
    let mut ordered = Vec::with_capacity(skills.len());
    let is_head = |skill: &Table| {
        let parent = text(skill, "parent");
        parent.is_none() || !skills.iter().any(|s| text(s, "slug") == parent)
    };
    let (trunks, orphans): (Vec<&Table>, Vec<&Table>) = skills
        .iter()
        .filter(|skill| is_head(skill))
        .partition(|skill| text(skill, "parent").is_none());
    for trunk in trunks {
        ordered.push(trunk);
        let slug = text(trunk, "slug");
        ordered.extend(skills.iter().filter(|s| {
            let parent = text(s, "parent");
            parent.is_some() && parent == slug
        }));
    }
    ordered.extend(orphans);
    ordered
}

// --- The Labyrinth -------------------------------------------------------------------------

fn render_labyrinth(path: &str, source: &str) -> Result<String, String> {
    let mut file = parse(source)?;
    file.remove("schema");
    let stone = match file.remove("magic_stone") {
        Some(Value::Table(stone)) => vec![stone],
        _ => Vec::new(),
    };
    let essences = take_entries(&mut file, "essences")?;
    let creatures = take_entries(&mut file, "creatures")?;
    let items = take_entries(&mut file, "item_types")?;
    let artifacts = take_entries(&mut file, "artifacts")?;
    nothing_left(&file)?;

    // What another entry calls each one by → its name to read.
    let mut names = BTreeMap::new();
    for (entries, key) in [
        (&stone, "type"),
        (&essences, "id"),
        (&creatures, "key"),
        (&items, "type"),
        (&artifacts, "type"),
    ] {
        for entry in entries {
            if let (Some(id), Some(pt)) = (text(entry, key), text(entry, "pt")) {
                names.insert(id, pt);
            }
        }
    }
    let named = |id: &str| names.get(id).map_or_else(|| code(id), |pt| escaped(pt));

    let floors: std::collections::BTreeSet<i64> = creatures
        .iter()
        .chain(&items)
        .chain(&artifacts)
        .filter_map(floor)
        .collect();
    let title: Vec<String> = floors.iter().map(|floor| format!("{floor}º")).collect();
    let mut out = heading(&format!("Labirinto: {} andar", title.join(" e ")), path);
    out.push_str(
        "\nO cabeçalho do arquivo diz o que já está em jogo e o que é só catálogo; as regras estão \
         na [RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md). Na coluna \
         \"Situação\", **provisório** é o que ainda pode mudar, e \"decidido\" lista os campos que não \
         mudam mais.\n",
    );

    if !stone.is_empty() {
        out.push_str("\n## Pedra Mágica\n\n");
        let mut grid = Grid::new(&["Item", "Tipo", "Grau", "Peso", "Arte", "Situação", OTHERS]);
        for entry in &stone {
            let mut row = Row::new(entry);
            let (name, id) = (row.name(), row.code("type"));
            let (grade, weight) = (row.take("grade"), row.take("weight"));
            let (art, status) = (row.art("graphic"), row.status());
            grid.row([name, id, grade, weight, art, status, row.others()]);
        }
        out.push_str(&grid.render());
    }

    let creature_row = |entry: &Table| {
        let mut row = Row::new(entry);
        row.known("floor");
        let place = match &*row.take("place") {
            "floor" => "andar".to_string(),
            "citadel" => "Cidadela Sangrenta".to_string(),
            other => other.to_string(),
        };
        let nest = row.code("nest");
        let range = row.take("range");
        let place = match (&*nest, &*range) {
            ("", "") => place,
            ("", range) => format!("{place}, até {range} tiles do meio"),
            (nest, "") => format!("{place}, ninho {nest}"),
            (nest, range) => format!("{place}, ninho {nest}, até {range} tiles"),
        };
        let stats = ["str", "dex", "int"].map(|key| or_dash(row.take(key)));
        let damage = row.raw("damage").and_then(Value::as_array);
        let damage = damage.map(|ends| ends.iter().map(plain).collect::<Vec<_>>().join(" a "));
        // `{ wrestling = 50.0 }` is "luta corporal 50".
        let skills = row.raw("skills").and_then(Value::as_table);
        let skills = skills.into_iter().flatten().map(|(skill, points)| {
            let points = number(points).map_or_else(|| inline(points), decimal);
            format!("{} {points}", word(skill))
        });
        let skills = skills.collect::<Vec<_>>().join("<br>");
        let loot = row.raw("loot").and_then(Value::as_array);
        let loot = loot
            .into_iter()
            .flatten()
            .map(|line| loot_line(line, &named));
        let loot = loot.collect::<Vec<_>>().join("<br>");
        let essence = row.raw("essence").and_then(Value::as_str);
        [
            row.name(),
            row.code("key"),
            place,
            row.take("count"),
            row.take("hits"),
            stats.join(" / "),
            damage.unwrap_or_default(),
            skills,
            row.word("temper"),
            row.word("poison"),
            essence.map(named).unwrap_or_default(),
            loot,
            row.art("body"),
            row.status(),
            row.others(),
        ]
    };
    let essence_row = |entry: &Table| {
        let id = text(entry, "id").unwrap_or_default();
        let mut row = Row::new(entry);
        let from = creatures
            .iter()
            .filter(|c| text(c, "essence") == Some(id))
            .map(|c| named(text(c, "key").unwrap_or_default()));
        let size = row.raw("size").and_then(Value::as_integer);
        let guardian = row.raw("guardian").and_then(Value::as_bool);
        let actives = row.raw("actives").and_then(Value::as_array);
        let actives = actives.map(|ids| ids.iter().map(plain).collect::<Vec<_>>().join(", "));
        [
            row.name(),
            row.code("id"),
            from.collect::<Vec<_>>().join(", "),
            row.word("color"),
            row.take("grade"),
            if guardian == Some(true) { "sim" } else { "" }.to_string(),
            row.take("soul_cost"),
            row.take("passive"),
            actives.unwrap_or_default(),
            // In percentage points; what grows a body says so.
            size.map_or_else(String::new, |points| format!("{points:+}%")),
            row.art("graphic"),
            row.status(),
            row.others(),
        ]
    };
    let item_row = |entry: &Table| {
        let id = text(entry, "type").unwrap_or_default();
        let mut row = Row::new(entry);
        row.known("floor");
        let from = creatures.iter().filter(|c| {
            let loot = c.get("loot").and_then(Value::as_array);
            loot.into_iter()
                .flatten()
                .any(|line| line.get("type").and_then(Value::as_str) == Some(id))
        });
        let from = from.map(|c| named(text(c, "key").unwrap_or_default()));
        [
            row.name(),
            row.code("type"),
            from.collect::<Vec<_>>().join(", "),
            row.take("weight"),
            row.art("graphic"),
            row.status(),
            row.others(),
        ]
    };
    let artifact_row = |entry: &Table| {
        let mut row = Row::new(entry);
        row.known("floor");
        let from = row.raw("drops_from").and_then(Value::as_str);
        // In hundredths of a percent.
        let chance = row.raw("chance").and_then(number);
        [
            row.name(),
            row.code("type"),
            from.map(named).unwrap_or_default(),
            chance.map_or_else(String::new, |c| format!("{}%", decimal(c / 100.0))),
            row.take("effect"),
            row.take("weight"),
            row.art("graphic"),
            row.status(),
            row.others(),
        ]
    };
    // An essence names no floor: it is of the floor whose creature leaves it.
    let essence_floor = |essence: &Table| {
        let left_by = |c: &&Table| {
            let id = text(c, "essence");
            id.is_some() && id == text(essence, "id")
        };
        creatures.iter().find(left_by).and_then(floor)
    };

    let known = floors.iter().copied().map(Some);
    for at in known.chain([None]) {
        let mut sections = String::new();
        let mut section = |title: &str, grid: Grid| {
            if !grid.is_empty() {
                sections.push_str(&format!("\n### {title}\n\n{}", grid.render()));
            }
        };
        let mut grid = Grid::new(&[
            "Criatura",
            "Chave",
            "Onde",
            "Quantas",
            "Vida",
            "For / Des / Int",
            "Dano",
            "Skills",
            "Índole",
            "Veneno",
            "Essência",
            "Saque",
            "Arte",
            "Situação",
            OTHERS,
        ]);
        let here = |entry: &&Table| floor(entry) == at;
        creatures
            .iter()
            .filter(here)
            .map(creature_row)
            .for_each(|r| grid.row(r));
        section("Criaturas", grid);
        let mut grid = Grid::new(&[
            "Essência",
            "Id",
            "De quem",
            "Cor",
            "Grau",
            "Guardião",
            "Custo de alma",
            "Poder passivo",
            "Poderes ativos",
            "Tamanho do corpo",
            "Arte",
            "Situação",
            OTHERS,
        ]);
        let of_here = |essence: &&Table| essence_floor(essence) == at;
        essences
            .iter()
            .filter(of_here)
            .map(essence_row)
            .for_each(|r| grid.row(r));
        section("Essências", grid);
        let mut grid = Grid::new(&["Item", "Tipo", "Cai de", "Peso", "Arte", "Situação", OTHERS]);
        items
            .iter()
            .filter(here)
            .map(item_row)
            .for_each(|r| grid.row(r));
        section("Itens", grid);
        let mut grid = Grid::new(&[
            "Artefato",
            "Tipo",
            "Cai de",
            "Chance",
            "Efeito",
            "Peso",
            "Arte",
            "Situação",
            OTHERS,
        ]);
        artifacts
            .iter()
            .filter(here)
            .map(artifact_row)
            .for_each(|r| grid.row(r));
        section("Artefatos", grid);

        if !sections.is_empty() {
            let title = at.map_or("Sem andar".to_string(), |floor| format!("{floor}º andar"));
            out.push_str(&format!("\n## {title}\n{sections}"));
        }
    }
    Ok(out)
}

fn floor(entry: &Table) -> Option<i64> {
    entry.get("floor").and_then(Value::as_integer)
}

/// One line of a corpse: `{ type = "GoblinEar", chance = 25 }` is "orelha de goblin (25%)".
fn loot_line(line: &Value, named: &impl Fn(&str) -> String) -> String {
    let Some(line) = line.as_table() else {
        return inline(line);
    };
    let mut row = Row::new(line);
    let item = row.raw("type").and_then(Value::as_str);
    let (min, max, chance) = (row.take("min"), row.take("max"), row.take("chance"));
    let mut out = item.map_or_else(|| "?".to_string(), named);
    out.push_str(&match (&*min, &*max) {
        ("", "") => String::new(),
        (min, "") => format!(": {min}"),
        ("", max) => format!(": 1 a {max}"),
        (min, max) if min == max => format!(": {min}"),
        (min, max) => format!(": {min} a {max}"),
    });
    if !chance.is_empty() && chance != "100" {
        out.push_str(&format!(" ({chance}%)"));
    }
    let others = row.others();
    if !others.is_empty() {
        out.push_str(&format!(" [{others}]"));
    }
    out
}

// --- Metals --------------------------------------------------------------------------------

fn render_metals(path: &str, source: &str) -> Result<String, String> {
    let mut file = parse(source)?;
    file.remove("schema");
    let metals = take_entries(&mut file, "metals")?;
    let mut floor = take_table(&mut file, "floor1")?;
    let rock = take_entries(&mut floor, "metals")?;
    let steel = take_table(&mut file, "steel")?;
    let drop = take_table(&mut file, "essence_drop")?;
    nothing_left(&file)?;

    let mut out = heading("Labirinto: os metais", path);
    out.push_str(
        "\nAs regras estão na [RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) e na \
         [RFC-0044](../../rfcs/0044-tier-ore-in-veins-and-bodies.md).\n\n## Os patamares\n\n",
    );
    let mut grid = Grid::new(&[
        "Metal",
        "Chave",
        "Cor",
        "Skill",
        "Inflamável",
        "Conduz",
        "Quebradiço",
        "Boia",
        "Poroso",
        "Isola do calor",
        "Desgaste que aguenta",
        OTHERS,
    ]);
    for entry in &metals {
        let mut row = Row::new(entry);
        let props = row.raw("props").and_then(Value::as_table);
        let props = props.ok_or("a metal has no props")?;
        let mut props = Row::new(props);
        let hue = row.raw("hue").and_then(Value::as_integer);
        let range = numbers(row.raw("skill")).map(|n| decimal(n / 10.0));
        grid.row([
            format!("**{}**", row.word("name")),
            row.code("metal"),
            hue.map_or_else(String::new, |hue| format!("`0x{hue:04X}`")),
            range.collect::<Vec<_>>().join(" a "),
            props.take("flammability"),
            props.take("conductivity"),
            props.take("brittleness"),
            props.take("buoyancy"),
            props.take("porosity"),
            props.take("thermal_resistance"),
            props.take("max_integrity"),
            [row.others(), props.others()]
                .into_iter()
                .filter(|others| !others.is_empty())
                .collect::<Vec<_>>()
                .join("; "),
        ]);
    }
    out.push_str(&grid.render());

    let mut floor = Row::new(&floor);
    let (iron, veins) = (floor.take("iron"), floor.take("veins"));
    out.push_str(&format!(
        "\n## A rocha e os veios do 1º andar\n\nCada ciclo põe {veins} veios, dos metais da rocha \
         menos o ferro.{}\n\n",
        also(&floor.others())
    ));
    let mut grid = Grid::new(&["Metal", "Da rocha", "Minério num veio do ciclo", OTHERS]);
    grid.row([
        "**ferro**".to_string(),
        format!("{iron}%"),
        String::new(),
        String::new(),
    ]);
    for entry in &rock {
        let mut row = Row::new(entry);
        let ore = numbers(row.raw("ore")).map(decimal).collect::<Vec<_>>();
        grid.row([
            format!("**{}**", row.word("metal")),
            format!("{}%", row.take("share")),
            ore.join(" a "),
            row.others(),
        ]);
    }
    out.push_str(&grid.render());

    let mut steel = Row::new(&steel);
    let (iron, logs) = (steel.take("iron"), steel.take("logs"));
    out.push_str(&format!(
        "\n## A liga do aço\n\nLingotes de ferro em cada lingote de aço: {iron}. Toras: {logs}.{}\n",
        also(&steel.others())
    ));

    let mut drop = Row::new(&drop);
    let mut percent = |key| {
        let hundredths = drop.raw(key).and_then(number).unwrap_or_default();
        decimal(hundredths / 100.0)
    };
    let (first, cap) = (percent("first"), percent("cap"));
    let (doubles, fade) = (drop.take("doubles_after"), drop.take("fade_ticks"));
    out.push_str(&format!(
        "\n## A chance de uma essência cair\n\nComeça em {first}% na primeira morte da espécie, dobra \
         depois de {doubles} e nunca passa de {cap}%. A essência some do chão depois de {fade} ticks, \
         vinte por segundo.{}\n",
        also(&drop.others())
    ));
    Ok(out)
}

/// The numbers of a list, or of none.
fn numbers(value: Option<&Value>) -> impl Iterator<Item = f64> {
    let list = value.and_then(Value::as_array);
    list.into_iter().flatten().filter_map(number)
}

/// The fields a paragraph does not say, after it.
fn also(others: &str) -> String {
    if others.is_empty() {
        String::new()
    } else {
        format!(" {OTHERS}: {others}.")
    }
}

// --- Entries -------------------------------------------------------------------------------

/// The last column of every table: the fields no other column shows. A table where nothing has
/// any goes without it.
const OTHERS: &str = "Outros campos";

/// An entry being laid out: what it was asked for, so [`Self::others`] can tell the rest.
struct Row<'a> {
    entry: &'a Table,
    asked: Vec<&'static str>,
}

impl<'a> Row<'a> {
    const fn new(entry: &'a Table) -> Self {
        Self {
            entry,
            asked: Vec::new(),
        }
    }

    /// Counts `key` as shown: the table it is in already says it.
    fn known(&mut self, key: &'static str) {
        self.asked.push(key);
    }

    fn raw(&mut self, key: &'static str) -> Option<&'a Value> {
        self.known(key);
        self.entry.get(key)
    }

    /// The value of `key` as a cell, empty when it has none.
    fn take(&mut self, key: &'static str) -> String {
        self.raw(key).map(plain).unwrap_or_default()
    }

    /// The value of `key` as code, empty when it has none.
    fn code(&mut self, key: &'static str) -> String {
        self.raw(key)
            .and_then(Value::as_str)
            .map(code)
            .unwrap_or_default()
    }

    /// The value of `key`, one of the catalogs' own words, in Portuguese.
    fn word(&mut self, key: &'static str) -> String {
        self.raw(key)
            .and_then(Value::as_str)
            .map(word)
            .unwrap_or_default()
    }

    /// Its Portuguese name in bold, and the one the game shows.
    fn name(&mut self) -> String {
        match (&*self.take("pt"), &*self.take("name")) {
            ("", name) => format!("**{name}**"),
            (pt, "") => format!("**{pt}**"),
            (pt, name) => format!("**{pt}**<br>{name}"),
        }
    }

    /// The client's art it borrows: `key` and the hue over it, in hexadecimal as the catalogs
    /// write them.
    fn art(&mut self, key: &'static str) -> String {
        let hex = |value: Option<&Value>| value.and_then(Value::as_integer).filter(|&v| v != 0);
        match (hex(self.raw(key)), hex(self.raw("hue"))) {
            (None, None) => String::new(),
            (Some(art), None) => format!("`0x{art:04X}`"),
            (None, Some(hue)) => format!("cor `0x{hue:04X}`"),
            (Some(art), Some(hue)) => format!("`0x{art:04X}`, cor `0x{hue:04X}`"),
        }
    }

    /// Whether it may still change, and which of its fields the owner decided.
    fn status(&mut self) -> String {
        let provisional = self.raw("provisional").and_then(Value::as_bool);
        let decided = self.raw("decided").and_then(Value::as_array);
        let fields: Vec<String> = decided
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(field)
            .collect();
        match (provisional == Some(true), fields.is_empty()) {
            (true, true) => "provisório".to_string(),
            (true, false) => format!("provisório; decidido: {}", fields.join(", ")),
            (false, true) => "definitivo".to_string(),
            (false, false) => format!("decidido: {}", fields.join(", ")),
        }
    }

    /// Every field nothing asked for, as the catalog writes it.
    fn others(&self) -> String {
        let rest = self.entry.iter();
        rest.filter(|(key, _)| !self.asked.contains(&key.as_str()))
            .map(|(key, value)| format!("{} = {}", escaped(key), inline(value)))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

fn parse(source: &str) -> Result<Table, String> {
    source.parse::<Table>().map_err(|e| e.to_string())
}

/// Takes the `[[name]]` tables out of `file`, in its order.
fn take_entries(file: &mut Table, name: &str) -> Result<Vec<Table>, String> {
    let Some(entries) = file.remove(name) else {
        return Ok(Vec::new());
    };
    let Value::Array(entries) = entries else {
        return Err(format!("{name} is no list of [[{name}]] tables"));
    };
    let table = |entry| match entry {
        Value::Table(table) => Ok(table),
        _ => Err(format!("{name} is no list of [[{name}]] tables")),
    };
    entries.into_iter().map(table).collect()
}

/// Takes the `[name]` table out of `file`.
fn take_table(file: &mut Table, name: &str) -> Result<Table, String> {
    match file.remove(name) {
        Some(Value::Table(table)) => Ok(table),
        _ => Err(format!("no [{name}] table")),
    }
}

/// A whole list this file does not lay out fails: a catalog that gains one gains its table too.
fn nothing_left(file: &Table) -> Result<(), String> {
    match file.keys().next() {
        None => Ok(()),
        Some(name) => Err(format!(
            "no table shows {name:?}: teach xtask/src/tables.rs to lay it out"
        )),
    }
}

fn text<'a>(entry: &'a Table, key: &str) -> Option<&'a str> {
    entry.get(key).and_then(Value::as_str)
}

#[expect(clippy::cast_precision_loss, reason = "catalog numbers are small")]
fn number(value: &Value) -> Option<f64> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|n| n as f64))
}

/// `n` with at most two decimals and a decimal comma: 2, 0,1, 33,33.
fn decimal(n: f64) -> String {
    let fixed = format!("{n:.2}");
    let short = fixed.trim_end_matches('0').trim_end_matches('.');
    short.replace('.', ",")
}

/// A value as a cell reads it.
fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => escaped(text),
        other => inline(other),
    }
}

/// A value as TOML writes it, on one line.
fn inline(value: &Value) -> String {
    let list =
        |parts: Vec<String>, ends: [&str; 2]| format!("{}{}{}", ends[0], parts.join(", "), ends[1]);
    match value {
        Value::String(text) => format!("\"{}\"", escaped(text)),
        Value::Integer(n) => n.to_string(),
        Value::Float(n) => n.to_string(),
        Value::Boolean(b) => b.to_string(),
        Value::Datetime(when) => when.to_string(),
        Value::Array(values) => list(values.iter().map(inline).collect(), ["[", "]"]),
        Value::Table(table) => {
            let pair =
                |(key, value): (&String, &Value)| format!("{} = {}", escaped(key), inline(value));
            list(table.iter().map(pair).collect(), ["{", "}"])
        }
    }
}

/// The catalogs' own words, in Portuguese. One not listed stays as the catalog writes it.
fn word(raw: &str) -> String {
    match raw {
        "easy" => "fácil",
        "average" => "média",
        "hard" => "difícil",
        "very_hard" => "muito difícil",
        "passive" => "passiva",
        "active" => "ativa",
        "craft" => "ofício",
        "ritual" => "ritual",
        "social" => "social",
        "white" => "branca",
        "yellow" => "amarela",
        "red" => "vermelha",
        "green" => "verde",
        "black" => "preta",
        "blue" => "azul",
        "rainbow" => "arco-íris",
        "wrestling" => "luta corporal",
        "tactics" => "táticas",
        "calm" => "calma",
        "timid" => "tímida",
        "aggressive" => "agressiva",
        "lesser" => "fraco",
        "regular" => "comum",
        "greater" => "forte",
        "deadly" => "mortal",
        "lethal" => "letal",
        "steel" => "aço",
        "iridium" => "irídio",
        other => return escaped(other),
    }
    .to_string()
}

/// A field `decided` names, called as its column is.
fn field(raw: &str) -> String {
    match raw {
        "grade" => "grau",
        "count" => "quantas",
        "hits" => "vida",
        "essence" => "essência",
        "loot" => "saque",
        "damage" => "dano",
        "color" => "cor",
        "soul_cost" => "custo de alma",
        "chance" => "chance",
        "effect" => "efeito",
        "weight" => "peso",
        other => return code(other),
    }
    .to_string()
}

fn or_dash(cell: String) -> String {
    if cell.is_empty() {
        "–".to_string()
    } else {
        cell
    }
}

// --- Markdown ------------------------------------------------------------------------------

/// The title, and where the numbers live.
fn heading(title: &str, source: &str) -> String {
    format!(
        "<!-- Gerado por `{COMMAND}` a partir de {source}. Não edite à mão. -->\n\n\
         # {title}\n\n\
         Tabelas geradas de [`{source}`](../../../{source}), o dono destes números. Para mudar um \
         valor, edite lá e rode `{COMMAND}`.\n"
    )
}

/// `text` where Markdown would read none of it as its own.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push(' '),
            '<' => out.push_str("&lt;"),
            '|' | '*' | '_' | '`' | '[' | ']' | '\\' => out.extend(['\\', c]),
            c => out.push(c),
        }
    }
    out
}

pub(crate) fn code(text: &str) -> String {
    format!("`{}`", text.replace('|', "\\|"))
}

/// A Markdown table of cells already escaped.
pub(crate) struct Grid {
    head: Vec<&'static str>,
    rows: Vec<Vec<String>>,
}

impl Grid {
    pub(crate) fn new(head: &[&'static str]) -> Self {
        Self {
            head: head.to_vec(),
            rows: Vec::new(),
        }
    }

    pub(crate) fn row<const N: usize>(&mut self, cells: [String; N]) {
        debug_assert_eq!(N, self.head.len());
        self.rows.push(cells.into());
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The table, without the columns no row fills.
    pub(crate) fn render(&self) -> String {
        let filled = |column: &usize| {
            let cell = |row: &Vec<String>| row.get(*column).is_some_and(|cell| !cell.is_empty());
            self.rows.iter().any(cell)
        };
        let columns: Vec<usize> = (0..self.head.len()).filter(filled).collect();
        let line = |cells: Vec<&str>| format!("| {} |\n", cells.join(" | "));
        let mut out = line(columns.iter().map(|&c| self.head[c]).collect());
        out.push_str(&line(columns.iter().map(|_| "---").collect()));
        for row in &self.rows {
            out.push_str(&line(columns.iter().map(|&c| &*row[c]).collect()));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKILLS_TOML: &str = r#"
[meta]
status = "provisional"
[[domains]]
slug = "d"
name = "Combate"
engine = "combat"
[[skills]]
id = 0
slug = "espadas_1m"
name = "Espadas"
domain = "d"
layer = "trunk"
base_attr = "des"
difficulty = "average"
kind = "passive"
defaults = []
role = "Corte"
[[skills]]
id = 1
slug = "arcos"
name = "Arcos"
domain = "d"
layer = "trunk"
base_attr = "des"
difficulty = "very_hard"
kind = "active"
defaults = []
role = "Tiro | longe"
[[skills]]
id = 2
slug = "sabres"
name = "Sabres"
domain = "d"
layer = "specialty"
parent = "espadas_1m"
base_attr = "for"
difficulty = "easy"
kind = "passive"
defaults = [{ skill = "espadas_1m", factor = 0.125 }]
role = "Finta"
"#;

    const FLOOR_TOML: &str = r#"
schema = 1
[magic_stone]
type = "MagicStone"
name = "magic stone"
pt = "pedra mágica"
graphic = 0x0F10
grade = 9
provisional = true
[[essences]]
id = "Essence_Goblin_Green"
pt = "essência do goblin"
color = "green"
grade = 9
passive = 1
actives = [1, 2]
soul_cost = 3
size = 15
provisional = true
decided = ["grade", "novelty"]
[[creatures]]
floor = 1
place = "citadel"
key = "goblin"
name = "a goblin"
pt = "goblin"
body = 0x0011
range = 6
count = 80
hits = 40
str = 40
damage = [3, 7]
skills = { wrestling = 50.0, tactics = 7.5, magery = 10 }
essence = "Essence_Goblin_Green"
loot = [
  { type = "MagicStone", min = 1, max = 3 },
  { type = "SteelOre", chance = 10, min = 2, max = 2 },
  { type = "GoblinEar", chance = 25 },
]
[[item_types]]
type = "GoblinEar"
name = "goblin ear"
pt = "orelha de goblin"
graphic = 0x0F87
hue = 0x0044
floor = 1
provisional = true
[[artifacts]]
type = "Crown"
name = "crown"
graphic = 1
floor = 2
drops_from = "goblin"
chance = 10
effect = "Brilha."
provisional = true
"#;

    fn labyrinth(source: &str) -> String {
        render_labyrinth("data/labyrinth/x.toml", source).unwrap_or_else(|e| panic!("{e}"))
    }

    #[track_caller]
    fn has(text: &str, line: &str) {
        assert!(text.contains(line), "no {line:?} in:\n{text}");
    }

    #[test]
    fn a_specialty_follows_its_trunk() {
        let text =
            render_skills(SKILLS_TOML, &SkillUsage::default()).unwrap_or_else(|e| panic!("{e}"));
        has(
            &text,
            "| 0 | **Espadas** | DES | média | passiva | — |  | Corte |\n\
             | 2 | ↳ Sabres | FOR | fácil | passiva | — | Espadas 12,5% | Finta |\n\
             | 1 | **Arcos** | DES | muito difícil | ativa | — |  | Tiro \\| longe |\n",
        );
        has(&text, "| Combate | 2 | 1 | 3 | 0 | 0 | `combat` |");
        has(&text, "| `combat` | 0 | 0 | 3 |");
        has(&text, "**Provisório:**");
    }

    #[test]
    fn a_specialty_away_from_its_trunk_names_it() {
        let away = SKILLS_TOML.replace(
            "[[skills]]\nid = 0",
            "[[domains]]\nslug = \"e\"\nname = \"Outro\"\nengine = \"e\"\n[[skills]]\nid = 0",
        );
        let away = away.replacen(
            "slug = \"sabres\"\nname = \"Sabres\"\ndomain = \"d\"",
            "slug = \"sabres\"\nname = \"Sabres\"\ndomain = \"e\"",
            1,
        );
        let text = render_skills(&away, &SkillUsage::default()).unwrap_or_else(|e| panic!("{e}"));
        has(&text, "| 2 | ↳ Sabres (de Espadas) | FOR |");
    }

    #[test]
    fn a_skill_of_no_domain_is_not_lost() {
        let lost = SKILLS_TOML.replacen("domain = \"d\"", "domain = \"x\"", 1);
        assert!(render_skills(&lost, &SkillUsage::default()).is_err());
    }

    #[test]
    fn skill_usage_scans_prod_code_and_reports_unused_constants() {
        let ids_src = r#"
pub const NAMED: [(u16, &str); 3] = [
    (ESPADAS, "espadas_1m"),
    (SABRES, "sabres"),
    (ARCOS, "arcos"),
];
"#;
        let named = parse_named_skill_ids(ids_src);
        assert_eq!(
            named,
            vec![
                ("ESPADAS".to_string(), "espadas_1m".to_string()),
                ("SABRES".to_string(), "sabres".to_string()),
                ("ARCOS".to_string(), "arcos".to_string()),
            ]
        );
        let code = prod_code_without_comments(
            "const S: u16 = skill_ids::ESPADAS;\n// skill_ids::SABRES\n#[cfg(test)]\nmod t { const A: u16 = skill_ids::ARCOS; }\n",
        );
        let usage = classify_skill_usage(&named, &code);
        assert!(usage.used_slugs.contains("espadas_1m"));
        assert_eq!(
            usage.unused_constants.get("sabres").map(String::as_str),
            Some("SABRES")
        );
        assert_eq!(
            usage.unused_constants.get("arcos").map(String::as_str),
            Some("ARCOS")
        );
        let text = render_skills(SKILLS_TOML, &usage).unwrap_or_else(|e| panic!("{e}"));
        has(&text, "| Combate | 2 | 1 | 3 | 1 | 2 | `combat` |");
        has(&text, "| `combat` | 1 | 2 | 3 |");
        has(&text, "| 0 | **Espadas** | DES | média | passiva | Sim |");
        has(
            &text,
            "| 2 | ↳ Sabres | FOR | fácil | passiva | Só constante (`SABRES`) |",
        );
        has(
            &text,
            "| 1 | **Arcos** | DES | muito difícil | ativa | Só constante (`ARCOS`) |",
        );
    }

    #[test]
    fn a_floor_reads_by_its_names() {
        let text = labyrinth(FLOOR_TOML);
        has(
            &text,
            "| **goblin**<br>a goblin | `goblin` | Cidadela Sangrenta, até 6 tiles do meio | 80 | 40 \
             | 40 / – / – | 3 a 7 | magery 10<br>táticas 7,5<br>luta corporal 50 | essência do goblin \
             | pedra mágica: 1 a 3<br>`SteelOre`: 2 (10%)<br>orelha de goblin (25%) \
             | `0x0011` | definitivo |",
        );
        has(
            &text,
            "| goblin | verde | 9 | 3 | 1 | 1, 2 | +15% | provisório; decidido: grau, `novelty` |",
        );
        has(
            &text,
            "| `GoblinEar` | goblin | `0x0F87`, cor `0x0044` | provisório |",
        );
        has(&text, "| **crown** | `Crown` | goblin | 0,1% | Brilha. |");
        has(&text, "# Labirinto: 1º e 2º andar\n");
        assert!(!text.contains(OTHERS));
    }

    #[test]
    fn a_field_no_column_shows_is_shown_all_the_same() {
        let text = labyrinth(&FLOOR_TOML.replace(
            "range = 6",
            "range = 6\ncasts = { mana = 5, words = [\"In_Vas\"] }",
        ));
        has(&text, OTHERS);
        has(&text, "| casts = {mana = 5, words = [\"In\\_Vas\"]} |");
        let loot = FLOOR_TOML.replace("max = 3 }", "max = 3, night = true }");
        has(&labyrinth(&loot), "pedra mágica: 1 a 3 [night = true]<br>");
    }

    #[test]
    fn the_metals_read_by_their_numbers() -> Result<(), String> {
        let source = r#"
schema = 1
[[metals]]
metal = "steel"
name = "steel"
hue = 0x0455
skill = [200, 705]
props = { conductivity = 850, max_integrity = 350, shine = 7 }
[floor1]
iron = 95
veins = 4
metals = [{ metal = "iridium", share = 5, ore = [2, 3] }]
[steel]
iron = 2
logs = 1
coal = 3
[essence_drop]
first = 150
doubles_after = 20
cap = 500
fade_ticks = 6000
"#;
        let text = render_metals("data/x.toml", source)?;
        has(
            &text,
            "| **aço** | `steel` | `0x0455` | 20 a 70,5 | 850 | 350 | shine = 7 |",
        );
        has(&text, "| **ferro** | 95% |  |");
        has(&text, "| **irídio** | 5% | 2 a 3 |");
        has(&text, "Toras: 1. Outros campos: coal = 3.");
        has(
            &text,
            "Começa em 1,5% na primeira morte da espécie, dobra depois de 20 e nunca passa de 5%.",
        );
        let more = format!("{source}[gold]\nshare = 1\n");
        let why = render_metals("x", &more).err().unwrap_or_default();
        assert!(why.contains("gold"), "{why}");
        Ok(())
    }

    #[test]
    fn a_list_no_table_shows_fails() {
        let more = format!("{FLOOR_TOML}\n[[traps]]\nname = \"x\"\n");
        let why = render_labyrinth("x", &more).err().unwrap_or_default();
        assert!(why.contains("traps"), "{why}");
    }

    #[test]
    fn a_stale_missing_or_extra_table_is_named() {
        let files = |list: &[(&str, &str)]| -> BTreeMap<String, String> {
            let owned = |(name, text): &(&str, &str)| (name.to_string(), text.to_string());
            list.iter().map(owned).collect()
        };
        let wanted = files(&[("a.md", "1\n2\n"), ("b.md", "1\n")]);
        assert!(check(&wanted, &wanted).is_empty());
        let have = files(&[("a.md", "1\n3\n"), ("c.md", "")]);
        assert_eq!(
            check(&wanted, &have),
            [
                "a.md: differs from line 2",
                "b.md: missing",
                "c.md: nothing makes it, delete it"
            ]
        );
    }
}
