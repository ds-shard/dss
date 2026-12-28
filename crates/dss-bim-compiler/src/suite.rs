//! What `cargo xtask guards` runs over `blueprints/` (RFC-0065 §6): every blueprint, for its
//! default parameters and for the edges of what it takes, each compiled twice.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::catalog::{Profile, Projection};
use crate::compile::{Compiled, compile};
use crate::finding::{Finding, Guard};
use crate::plan::draw;
use crate::snapshot::encode;
use crate::source::Blueprint;

/// Up to how many parameters every combination of least, default and greatest is tried: 3^5 = 243.
const MAX_WHOLE: usize = 5;
/// How many combinations are drawn past that, on top of each edge by itself.
const SAMPLES: u64 = 64;

/// What was found, and the first parameters that show it.
pub type Found = (Finding, BTreeMap<String, i64>);

/// What blueprints share, read from a `blueprints/` directory.
#[derive(Debug, Clone)]
pub struct Library {
    /// What the client can draw.
    pub projection: Projection,
    /// The material profiles, by id.
    pub profiles: BTreeMap<String, Profile>,
}

impl Library {
    /// Reads `dir/projection.toml` and `dir/profiles/*.toml`.
    ///
    /// # Errors
    /// One of them is missing or says what it may not.
    pub fn open(dir: &Path) -> Result<Self, String> {
        let projection = at(&dir.join("projection.toml"), Projection::parse)?;
        let mut profiles = BTreeMap::new();
        for path in files(&dir.join("profiles"), "toml")? {
            let profile = at(&path, Profile::parse)?;
            if path.file_stem().and_then(|it| it.to_str()) != Some(profile.id.as_str()) {
                return Err(format!("{}: its id is {}", path.display(), profile.id));
            }
            profiles.insert(profile.id.clone(), profile);
        }
        Ok(Self {
            projection,
            profiles,
        })
    }

    /// Compiles `source` for the parameters `chosen`.
    ///
    /// # Errors
    /// Its material profile is not in the library.
    pub fn compile(
        &self,
        source: &Blueprint,
        chosen: &BTreeMap<String, i64>,
        seed: u64,
    ) -> Result<Compiled, String> {
        let name = source.material_profile();
        let profile = self
            .profiles
            .get(name)
            .ok_or_else(|| format!("there is no material profile `{name}`"))?;
        Ok(compile(source, (profile, &self.projection), chosen, seed))
    }
}

fn at<T, E: std::fmt::Display>(
    path: &Path,
    parse: impl Fn(&str) -> Result<T, E>,
) -> Result<T, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The files under `dir` with that extension, in order.
fn files(dir: &Path, extension: &str) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(dir) = open.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
            if path.is_dir() {
                open.push(path);
            } else if path.extension().is_some_and(|it| it == extension) {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// The combinations of parameters a blueprint is tried with: the defaults, then the edges of what
/// it takes. Of a parameter with no bounds there is only its default.
#[must_use]
pub fn envelope(source: &Blueprint) -> Vec<BTreeMap<String, i64>> {
    let edges: Vec<(&String, Vec<i64>)> = source
        .params
        .iter()
        .map(|(name, param)| {
            let mut values = vec![param.default];
            for edge in [param.min, param.max].into_iter().flatten() {
                if !values.contains(&edge) {
                    values.push(edge);
                }
            }
            (name, values)
        })
        .collect();
    let defaults: BTreeMap<String, i64> = edges
        .iter()
        .map(|(name, values)| ((*name).clone(), values[0]))
        .collect();
    let varied = edges.iter().filter(|(_, values)| values.len() > 1);
    if varied.count() <= MAX_WHOLE {
        let mut all = vec![BTreeMap::new()];
        for (name, values) in edges {
            all = all
                .into_iter()
                .flat_map(|so_far| {
                    values.iter().map(move |&value| {
                        let mut next = so_far.clone();
                        next.insert(name.clone(), value);
                        next
                    })
                })
                .collect();
        }
        return all;
    }
    let mut all = vec![defaults.clone()];
    for (name, values) in &edges {
        for &value in &values[1..] {
            let mut next = defaults.clone();
            next.insert((*name).clone(), value);
            all.push(next);
        }
    }
    for nth in 0..SAMPLES {
        let drawn = edges.iter().map(|(name, values)| {
            // The blueprint's own id is the seed, so its samples never change by themselves.
            let draw = crate::key(source.id(), nth, &format!("sample/{name}"));
            let pick = usize::try_from(draw % values.len() as u64).unwrap_or(0);
            ((*name).clone(), values[pick])
        });
        all.push(drawn.collect());
    }
    let mut seen = BTreeSet::new();
    all.retain(|it| seen.insert(it.clone()));
    all
}

/// Everything wrong with the blueprint `text`, each with the first parameters that show it.
///
/// # Errors
/// It is no blueprint, or of a profile there is not.
pub fn check(library: &Library, text: &str) -> Result<Vec<Found>, String> {
    let source = Blueprint::parse(text).map_err(|e| e.to_string())?;
    let turned = turned_round(text);
    let other = Blueprint::parse(&turned)
        .map_err(|e| format!("the same tables in another order are no blueprint: {e}"))?;
    let mut seen = BTreeSet::new();
    let mut all = Vec::new();
    for params in envelope(&source) {
        let compiled = library.compile(&source, &params, 0)?;
        let again = library.compile(&other, &params, 0)?;
        let mut findings = compiled.findings.clone();
        findings.extend(differs(&compiled, &again, library));
        for finding in findings {
            // The numbers change with the parameters: once is enough for a guard and a place.
            if seen.insert((finding.guard, finding.place.clone())) {
                all.push((finding, params.clone()));
            }
        }
    }
    Ok(all)
}

/// What two compilations of one blueprint do not agree on.
fn differs(a: &Compiled, b: &Compiled, library: &Library) -> Option<Finding> {
    let bytes = |it: &Compiled| {
        let building = it.building.as_ref();
        let plan = draw(building, &it.findings);
        let snapshot = building.map(encode).unwrap_or_default();
        let map = building.and_then(|it| crate::map::project(it, &library.projection).ok());
        (blake3::hash(&snapshot), blake3::hash(plan.as_bytes()), map)
    };
    let ((snapshot, plan, map), (again, plan_again, map_again)) = (bytes(a), bytes(b));
    let what = match (snapshot == again, plan == plan_again, map == map_again) {
        (true, true, true) => return None,
        (false, _, _) => ".dssbim",
        (true, false, _) => "plan",
        (true, true, false) => "map",
    };
    let why = format!("its tables in another order give another {what}");
    Some(Finding::new(Guard::HermeticDeterminism, "blueprint", why))
}

/// `text` with its tables in the opposite order. Every table of the schema stands by itself, and
/// of an array of tables only the order changes.
fn turned_round(text: &str) -> String {
    let mut blocks = vec![String::new()];
    for line in text.lines() {
        if line.starts_with('[') {
            blocks.push(String::new());
        }
        if let Some(block) = blocks.last_mut() {
            block.push_str(line);
            block.push('\n');
        }
    }
    // What stands before the first table is of no table, and stays first.
    let head = blocks.remove(0);
    blocks.push(head);
    blocks.reverse();
    blocks.concat()
}

/// Checks every blueprint of `dir`, and that the plan beside each is the one it gives. Returns
/// how many blueprints there are, and how many instances of them were compiled.
///
/// # Errors
/// What is wrong, a line for each thing.
pub fn check_all(dir: &Path) -> Result<(usize, usize), String> {
    let library = Library::open(dir)?;
    let blueprints = files(&dir.join("buildings"), "toml")?;
    if blueprints.is_empty() {
        return Err(format!("{}: there is no blueprint", dir.display()));
    }
    let mut wrong = Vec::new();
    let mut instances = 0;
    let mut ids = BTreeSet::new();
    for path in &blueprints {
        let name = path.display();
        let text = fs::read_to_string(path).map_err(|e| format!("{name}: {e}"))?;
        for (finding, params) in check(&library, &text).map_err(|e| format!("{name}: {e}"))? {
            let params: Vec<_> = params.iter().map(|(k, v)| format!("{k}={v}")).collect();
            wrong.push(format!("{name}: {finding} (with {})", params.join(" ")));
        }
        let source = Blueprint::parse(&text).map_err(|e| format!("{name}: {e}"))?;
        instances += envelope(&source).len();
        if path.file_stem().and_then(|it| it.to_str()) != Some(source.id())
            || !ids.insert(source.id().to_string())
        {
            wrong.push(format!("{name}: its id is {}", source.id()));
        }
        let compiled = library.compile(&source, &BTreeMap::new(), 0)?;
        let plan = draw(compiled.building.as_ref(), &compiled.findings);
        let beside = path.with_extension("svg");
        if fs::read_to_string(&beside).ok().as_deref() != Some(plan.as_str()) {
            wrong.push(format!(
                "{}: not the plan of its blueprint; draw it with `cargo run -p dss-bim-compiler -- \
                 {name} --emit-svg {0}`",
                beside.display()
            ));
        }
    }
    if wrong.is_empty() {
        Ok((blueprints.len(), instances))
    } else {
        Err(wrong.join("\n"))
    }
}
