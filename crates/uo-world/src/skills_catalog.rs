//! Declarative 2-layer skills catalog loader and validator (RFC-0046).
//!
//! `data/skills.toml` is the single owner of the shard's skill definitions (trunks and
//! specialties over shared systemic engines, GURPS attributes/difficulty/defaults, no global cap).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::sync::OnceLock;

use serde::Deserialize;
use uo_types::SKILL_CAP;

/// Raw TOML embedded at compile time from the repository root.
const EMBEDDED_SKILLS_TOML: &str = include_str!("../../../data/skills.toml");

/// Fixed-point denominator for GURPS default factors and difficulty multipliers (`100%`).
pub const BPS_SCALE: u32 = 10_000;

/// What a specialty takes from its trunk when its own `defaults` do not name the trunk, in basis
/// points (`4_000` = 40%). Provisional, not yet the owner's number: the catalog's own trunk
/// defaults run from 30% to 50%, and this is their median (RFC-0046 Phase B3).
pub const TRUNK_DEFAULT_BPS: u16 = 4_000;

/// Supported catalog schema version.
const CATALOG_VERSION: u32 = 1;

/// Hierarchy layer of a skill definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillLayer {
    /// Root skill mapped directly to one systemic engine.
    Trunk,
    /// Technique or specialty attached to a single [`SkillLayer::Trunk`] parent.
    Specialty,
}

/// Primary GURPS-inspired governing attribute for a skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillAttr {
    /// Strength (`FOR`).
    For,
    /// Dexterity (`DES`).
    Des,
    /// Intelligence (`INT`).
    Int,
    /// Willpower (`VON`).
    Von,
}

impl SkillAttr {
    /// `[Str, Dex, Int]` feed weights in thousandths for organic stat gains.
    #[must_use]
    pub const fn stat_feeds(self) -> [u16; 3] {
        match self {
            Self::For => [1000, 0, 0],
            Self::Des => [0, 1000, 0],
            Self::Int => [0, 0, 1000],
            Self::Von => [250, 0, 750],
        }
    }
}

/// GURPS-inspired difficulty class scaling organic gain rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillDifficulty {
    /// Easy (`F`): fastest organic progression (`1.25x`).
    Easy,
    /// Average (`M`): baseline progression (`1.00x`).
    Average,
    /// Hard (`D`): slower progression (`0.75x`).
    Hard,
    /// Very hard (`MD`): slowest progression (`0.50x`).
    VeryHard,
}

impl SkillDifficulty {
    /// Gain-chance multiplier in basis points (`10_000` = `1.00x`).
    #[must_use]
    pub const fn gain_multiplier_bps(self) -> u64 {
        match self {
            Self::Easy => 12_500,
            Self::Average => 10_000,
            Self::Hard => 7_500,
            Self::VeryHard => 5_000,
        }
    }
}

/// Gameplay activation category of a skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillKind {
    /// Passive modifier or exposure resistance.
    Passive,
    /// Explicitly triggered or combat-invoked action.
    Active,
    /// Item fabrication or repair.
    Craft,
    /// Ritual, spell, or multi-step invocation.
    Ritual,
    /// Social, legal, or diplomatic action.
    Social,
}

/// One validated GURPS default/synergy edge into a skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkillDefault {
    /// Target skill id whose base value feeds this default.
    pub skill_id: u16,
    /// Fraction applied to the target skill's base value, in basis points (`1..=10_000`).
    pub factor_bps: u16,
}

/// One validated domain grouping skills onto a systemic engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainDef {
    /// Unique ASCII `snake_case` slug.
    pub slug: String,
    /// Display name.
    pub name: String,
    /// Unique systemic engine identifier.
    pub engine: String,
}

/// One validated skill entry from `data/skills.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDef {
    /// Stable zero-based skill id (`0..skills.len()`).
    pub id: u16,
    /// Unique ASCII `snake_case` slug.
    pub slug: String,
    /// Unique display name.
    pub name: String,
    /// Index into [`SkillCatalog::domains`].
    pub domain_index: usize,
    /// Owning domain slug.
    pub domain: String,
    /// Trunk or specialty layer.
    pub layer: SkillLayer,
    /// Parent trunk id (`Some` iff [`SkillLayer::Specialty`]).
    pub parent_id: Option<u16>,
    /// Governing attribute.
    pub base_attr: SkillAttr,
    /// Difficulty scaling gain speed.
    pub difficulty: SkillDifficulty,
    /// Activation kind.
    pub kind: SkillKind,
    /// Direct GURPS defaults (one hop only, acyclic across catalog).
    pub defaults: Vec<SkillDefault>,
    /// Short description of gameplay effect.
    pub role: String,
}

/// Error returned when parsing or validating a skills catalog fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillCatalogError {
    message: String,
}

impl SkillCatalogError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for SkillCatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SkillCatalogError {}

/// Validated, immutable 2-layer skills catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillCatalog {
    decay_floor_tenths: u16,
    domains: Vec<DomainDef>,
    skills: Vec<SkillDef>,
    slug_to_id: BTreeMap<String, u16>,
}

impl SkillCatalog {
    /// Returns the embedded catalog compiled from `data/skills.toml`.
    #[must_use]
    pub fn embedded() -> &'static Self {
        static CATALOG: OnceLock<SkillCatalog> = OnceLock::new();
        CATALOG.get_or_init(|| match Self::parse_toml(EMBEDDED_SKILLS_TOML) {
            Ok(catalog) => catalog,
            Err(err) => panic!("embedded data/skills.toml failed validation: {err}"),
        })
    }

    /// Parses and validates a skills catalog from TOML text.
    ///
    /// # Errors
    ///
    /// Returns [`SkillCatalogError`] on TOML syntax errors, unknown fields, metadata mismatches,
    /// non-sequential IDs, duplicates, invalid trunk/specialty links, invalid default factors, or
    /// cycles in the `defaults` graph.
    pub fn parse_toml(src: &str) -> Result<Self, SkillCatalogError> {
        let raw: RawCatalog =
            toml::from_str(src).map_err(|err| SkillCatalogError::new(err.to_string()))?;

        validate_meta(&raw)?;
        let (domains, domain_by_slug) = validate_domains(raw.domains)?;
        let (skills, slug_to_id) = validate_skills(raw.skills, &domain_by_slug)?;
        validate_defaults_acyclic(&skills)?;

        Ok(Self {
            decay_floor_tenths: raw.meta.decay_floor_tenths,
            domains,
            skills,
            slug_to_id,
        })
    }

    /// Looks up a skill definition by numeric id in O(1).
    #[must_use]
    pub fn get(&self, id: u16) -> Option<&SkillDef> {
        self.skills.get(usize::from(id))
    }

    /// Looks up a skill definition by slug.
    #[must_use]
    pub fn by_slug(&self, slug: &str) -> Option<&SkillDef> {
        self.slug_to_id
            .get(slug)
            .and_then(|&id| self.skills.get(usize::from(id)))
    }

    /// All validated skill definitions ordered by ascending id.
    #[must_use]
    pub fn skills(&self) -> &[SkillDef] {
        &self.skills
    }

    /// All validated domain definitions.
    #[must_use]
    pub fn domains(&self) -> &[DomainDef] {
        &self.domains
    }

    /// Mastery decay floor in tenths (`700` = `70.0` provisional).
    #[must_use]
    pub const fn decay_floor_tenths(&self) -> u16 {
        self.decay_floor_tenths
    }

    /// Resolves effective skill value (in tenths) from direct base or the best single-hop
    /// GURPS default (no double defaulting). A specialty whose `defaults` do not name its trunk
    /// also defaults to the trunk at [`TRUNK_DEFAULT_BPS`]. Returns `0` for unknown skill IDs.
    #[must_use]
    pub fn effective_skill(&self, skill_id: u16, base_of: impl Fn(u16) -> u16) -> u16 {
        let Some(def) = self.get(skill_id) else {
            return 0;
        };
        let mut best = base_of(skill_id).min(SKILL_CAP);
        for default in &def.defaults {
            let source = u32::from(base_of(default.skill_id).min(SKILL_CAP));
            let derived = u16::try_from((source * u32::from(default.factor_bps)) / BPS_SCALE)
                .unwrap_or(SKILL_CAP);
            best = best.max(derived);
        }
        if let Some(trunk) = def.parent_id
            && !def.defaults.iter().any(|default| default.skill_id == trunk)
        {
            let source = u32::from(base_of(trunk).min(SKILL_CAP));
            let derived = u16::try_from(source * u32::from(TRUNK_DEFAULT_BPS) / BPS_SCALE)
                .unwrap_or(SKILL_CAP);
            best = best.max(derived);
        }
        best
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCatalog {
    meta: RawMeta,
    domains: Vec<RawDomain>,
    skills: Vec<RawSkill>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMeta {
    version: u32,
    #[allow(dead_code)]
    status: String,
    #[allow(dead_code)]
    rfc: String,
    total_skills: usize,
    global_cap: String,
    decay_floor_tenths: u16,
    #[allow(dead_code)]
    inspirations: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDomain {
    slug: String,
    name: String,
    engine: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSkill {
    id: u16,
    slug: String,
    name: String,
    domain: String,
    layer: SkillLayer,
    parent: Option<String>,
    base_attr: SkillAttr,
    difficulty: SkillDifficulty,
    kind: SkillKind,
    #[serde(default)]
    defaults: Vec<RawDefault>,
    role: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDefault {
    skill: String,
    factor: f64,
}

fn validate_meta(raw: &RawCatalog) -> Result<(), SkillCatalogError> {
    if raw.meta.version != CATALOG_VERSION {
        return Err(SkillCatalogError::new(format!(
            "unsupported catalog version {} (expected {CATALOG_VERSION})",
            raw.meta.version
        )));
    }
    if raw.meta.global_cap != "none" {
        return Err(SkillCatalogError::new(format!(
            "global_cap must be \"none\", got {:?}",
            raw.meta.global_cap
        )));
    }
    if raw.meta.decay_floor_tenths > SKILL_CAP {
        return Err(SkillCatalogError::new(format!(
            "decay_floor_tenths {} exceeds SKILL_CAP {SKILL_CAP}",
            raw.meta.decay_floor_tenths
        )));
    }
    if raw.domains.is_empty() {
        return Err(SkillCatalogError::new(
            "catalog must declare at least one domain",
        ));
    }
    if raw.skills.is_empty() {
        return Err(SkillCatalogError::new(
            "catalog must declare at least one skill",
        ));
    }
    if raw.meta.total_skills != raw.skills.len() {
        return Err(SkillCatalogError::new(format!(
            "meta.total_skills ({}) does not match [[skills]] count ({})",
            raw.meta.total_skills,
            raw.skills.len()
        )));
    }
    Ok(())
}

fn is_snake_case(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !value.starts_with('_')
        && !value.ends_with('_')
        && !value.contains("__")
}

fn validate_domains(
    raw_domains: Vec<RawDomain>,
) -> Result<(Vec<DomainDef>, BTreeMap<String, usize>), SkillCatalogError> {
    let mut domains = Vec::with_capacity(raw_domains.len());
    let mut by_slug = BTreeMap::new();
    let mut names = BTreeSet::new();
    let mut engines = BTreeSet::new();

    for (index, raw) in raw_domains.into_iter().enumerate() {
        if !is_snake_case(&raw.slug) {
            return Err(SkillCatalogError::new(format!(
                "invalid domain slug {:?}",
                raw.slug
            )));
        }
        if raw.name.trim().is_empty() {
            return Err(SkillCatalogError::new(format!(
                "domain {:?} has empty name",
                raw.slug
            )));
        }
        if raw.engine.trim().is_empty() {
            return Err(SkillCatalogError::new(format!(
                "domain {:?} has empty engine",
                raw.slug
            )));
        }
        if by_slug.insert(raw.slug.clone(), index).is_some() {
            return Err(SkillCatalogError::new(format!(
                "duplicate domain slug {:?}",
                raw.slug
            )));
        }
        if !names.insert(raw.name.clone()) {
            return Err(SkillCatalogError::new(format!(
                "duplicate domain name {:?}",
                raw.name
            )));
        }
        if !engines.insert(raw.engine.clone()) {
            return Err(SkillCatalogError::new(format!(
                "duplicate domain engine {:?}",
                raw.engine
            )));
        }
        domains.push(DomainDef {
            slug: raw.slug,
            name: raw.name,
            engine: raw.engine,
        });
    }

    Ok((domains, by_slug))
}

fn validate_skills(
    raw_skills: Vec<RawSkill>,
    domain_by_slug: &BTreeMap<String, usize>,
) -> Result<(Vec<SkillDef>, BTreeMap<String, u16>), SkillCatalogError> {
    let mut slug_to_id = BTreeMap::new();
    let mut names = BTreeSet::new();

    for (index, raw) in raw_skills.iter().enumerate() {
        let expected_id = u16::try_from(index)
            .map_err(|_| SkillCatalogError::new("skill catalog exceeds u16::MAX entries"))?;
        if raw.id != expected_id {
            return Err(SkillCatalogError::new(format!(
                "skill {:?} has id {} (expected sequential {expected_id})",
                raw.slug, raw.id
            )));
        }
        if !is_snake_case(&raw.slug) {
            return Err(SkillCatalogError::new(format!(
                "invalid skill slug {:?}",
                raw.slug
            )));
        }
        if raw.name.trim().is_empty() {
            return Err(SkillCatalogError::new(format!(
                "skill {:?} has empty name",
                raw.slug
            )));
        }
        if raw.role.trim().is_empty() {
            return Err(SkillCatalogError::new(format!(
                "skill {:?} has empty role",
                raw.slug
            )));
        }
        if !domain_by_slug.contains_key(&raw.domain) {
            return Err(SkillCatalogError::new(format!(
                "skill {:?} references unknown domain {:?}",
                raw.slug, raw.domain
            )));
        }
        if slug_to_id.insert(raw.slug.clone(), raw.id).is_some() {
            return Err(SkillCatalogError::new(format!(
                "duplicate skill slug {:?}",
                raw.slug
            )));
        }
        if !names.insert(raw.name.clone()) {
            return Err(SkillCatalogError::new(format!(
                "duplicate skill name {:?}",
                raw.name
            )));
        }
    }

    let layers: Vec<SkillLayer> = raw_skills.iter().map(|s| s.layer).collect();
    let mut skills = Vec::with_capacity(raw_skills.len());

    for raw in raw_skills {
        let parent_id = match (raw.layer, raw.parent.as_deref()) {
            (SkillLayer::Trunk, None) => None,
            (SkillLayer::Trunk, Some(parent)) => {
                return Err(SkillCatalogError::new(format!(
                    "trunk skill {:?} must not declare parent {parent:?}",
                    raw.slug
                )));
            }
            (SkillLayer::Specialty, None) => {
                return Err(SkillCatalogError::new(format!(
                    "specialty skill {:?} must declare a trunk parent",
                    raw.slug
                )));
            }
            (SkillLayer::Specialty, Some(parent_slug)) => {
                let &pid = slug_to_id.get(parent_slug).ok_or_else(|| {
                    SkillCatalogError::new(format!(
                        "specialty skill {:?} references unknown parent {parent_slug:?}",
                        raw.slug
                    ))
                })?;
                if pid == raw.id {
                    return Err(SkillCatalogError::new(format!(
                        "specialty skill {:?} cannot be its own parent",
                        raw.slug
                    )));
                }
                if layers.get(usize::from(pid)) != Some(&SkillLayer::Trunk) {
                    return Err(SkillCatalogError::new(format!(
                        "specialty skill {:?} parent {parent_slug:?} must be a trunk",
                        raw.slug
                    )));
                }
                Some(pid)
            }
        };

        let mut seen_defaults = BTreeSet::new();
        let mut defaults = Vec::with_capacity(raw.defaults.len());
        for raw_def in raw.defaults {
            let &target_id = slug_to_id.get(&raw_def.skill).ok_or_else(|| {
                SkillCatalogError::new(format!(
                    "skill {:?} default references unknown skill {:?}",
                    raw.slug, raw_def.skill
                ))
            })?;
            if target_id == raw.id {
                return Err(SkillCatalogError::new(format!(
                    "skill {:?} cannot default from itself",
                    raw.slug
                )));
            }
            if !seen_defaults.insert(target_id) {
                return Err(SkillCatalogError::new(format!(
                    "skill {:?} lists duplicate default {:?}",
                    raw.slug, raw_def.skill
                )));
            }
            if !raw_def.factor.is_finite() || raw_def.factor <= 0.0 || raw_def.factor > 1.0 {
                return Err(SkillCatalogError::new(format!(
                    "skill {:?} default {:?} has out-of-range factor {}",
                    raw.slug, raw_def.skill, raw_def.factor
                )));
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let factor_bps = (raw_def.factor * f64::from(BPS_SCALE)).round() as u16;
            if factor_bps == 0 || u32::from(factor_bps) > BPS_SCALE {
                return Err(SkillCatalogError::new(format!(
                    "skill {:?} default {:?} factor {} rounds outside 1..={BPS_SCALE} bps",
                    raw.slug, raw_def.skill, raw_def.factor
                )));
            }
            defaults.push(SkillDefault {
                skill_id: target_id,
                factor_bps,
            });
        }

        let domain_index = domain_by_slug.get(&raw.domain).copied().ok_or_else(|| {
            SkillCatalogError::new(format!(
                "skill {:?} references unknown domain {:?}",
                raw.slug, raw.domain
            ))
        })?;

        skills.push(SkillDef {
            id: raw.id,
            slug: raw.slug,
            name: raw.name,
            domain_index,
            domain: raw.domain,
            layer: raw.layer,
            parent_id,
            base_attr: raw.base_attr,
            difficulty: raw.difficulty,
            kind: raw.kind,
            defaults,
            role: raw.role,
        });
    }

    Ok((skills, slug_to_id))
}

fn validate_defaults_acyclic(skills: &[SkillDef]) -> Result<(), SkillCatalogError> {
    let count = skills.len();
    let mut in_degree = vec![0usize; count];
    let mut dependents = vec![Vec::<usize>::new(); count];

    for skill in skills {
        let to = usize::from(skill.id);
        for default in &skill.defaults {
            let from = usize::from(default.skill_id);
            dependents[from].push(to);
            in_degree[to] += 1;
        }
    }

    let mut queue: VecDeque<usize> = in_degree
        .iter()
        .enumerate()
        .filter_map(|(idx, &deg)| (deg == 0).then_some(idx))
        .collect();
    let mut visited = 0usize;

    while let Some(node) = queue.pop_front() {
        visited += 1;
        for &next in &dependents[node] {
            in_degree[next] -= 1;
            if in_degree[next] == 0 {
                queue.push_back(next);
            }
        }
    }

    if visited != count {
        return Err(SkillCatalogError::new(
            "skill defaults graph contains a cycle",
        ));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    /// The ids code names in [`uo_types::skill_ids`] are the embedded catalog's.
    #[test]
    fn the_named_ids_are_the_catalogs() {
        let catalog = SkillCatalog::embedded();
        assert_eq!(
            catalog.skills().len(),
            usize::from(uo_types::skill_ids::CATALOG_LEN)
        );
        for (id, slug) in uo_types::skill_ids::NAMED {
            assert_eq!(
                catalog.get(id).map(|def| def.slug.as_str()),
                Some(slug),
                "{id}"
            );
        }
    }

    fn minimal_catalog(body: &str, total: usize) -> String {
        format!(
            r#"
[meta]
version = 1
status = "test"
rfc = "RFC-0046"
total_skills = {total}
global_cap = "none"
decay_floor_tenths = 700
inspirations = ["GURPS"]

[[domains]]
slug = "combat"
name = "Combat"
engine = "combat"

{body}
"#
        )
    }

    #[test]
    fn embedded_catalog_loads_and_matches_rfc_0046() {
        let catalog = SkillCatalog::embedded();
        assert_eq!(catalog.domains().len(), 12);
        assert_eq!(catalog.skills().len(), 262);
        assert_eq!(catalog.decay_floor_tenths(), 700);

        let trunks = catalog
            .skills()
            .iter()
            .filter(|s| s.layer == SkillLayer::Trunk)
            .count();
        let specialties = catalog
            .skills()
            .iter()
            .filter(|s| s.layer == SkillLayer::Specialty)
            .count();
        assert_eq!(trunks, 109);
        assert_eq!(specialties, 153);

        for (idx, skill) in catalog.skills().iter().enumerate() {
            let expected = u16::try_from(idx).expect("fits u16");
            assert_eq!(skill.id, expected);
            assert_eq!(catalog.get(expected), Some(skill));
            assert_eq!(catalog.by_slug(&skill.slug), Some(skill));
        }
        assert_eq!(catalog.get(262), None);
        assert!(catalog.by_slug("bebida_tolerancia").is_some());
        assert!(catalog.by_slug("desmontagem_sucata").is_some());
        assert!(catalog.by_slug("explosivos_detonadores").is_some());
        assert!(catalog.by_slug("presenca_teatralidade_fama").is_some());
    }

    #[test]
    fn a_specialty_with_no_default_to_its_trunk_takes_the_provisional_share() {
        let catalog = SkillCatalog::embedded();
        // `meditacao_fluxo` is a specialty of `taumatologia_torre` with no `defaults`.
        let meditation = catalog.by_slug("meditacao_fluxo").expect("meditation");
        let trunk = meditation.parent_id.expect("a specialty has a trunk");
        assert!(meditation.defaults.is_empty());
        assert_eq!(
            catalog.effective_skill(meditation.id, |id| if id == trunk { 800 } else { 0 }),
            320,
            "40% of 80.0"
        );
        // A specialty whose defaults name its trunk keeps the catalog's own factor.
        let two_handed = catalog.by_slug("espadas_2m").expect("two-handed swords");
        let one_handed = catalog.by_slug("espadas_1m").expect("one-handed swords").id;
        assert_eq!(
            catalog.effective_skill(two_handed.id, |id| if id == one_handed { 800 } else { 0 }),
            400,
            "the catalog's 50%"
        );
    }

    #[test]
    fn effective_skill_uses_direct_base_or_best_single_hop_default() {
        let catalog = SkillCatalog::embedded();
        let swords_1h = catalog.by_slug("espadas_1m").expect("espadas_1m").id;
        let swords_2h = catalog.by_slug("espadas_2m").expect("espadas_2m").id;

        assert_eq!(
            catalog.effective_skill(swords_2h, |id| if id == swords_1h { 800 } else { 0 }),
            400
        );
        assert_eq!(
            catalog.effective_skill(swords_2h, |id| match id {
                id if id == swords_1h => 800,
                id if id == swords_2h => 600,
                _ => 0,
            }),
            600
        );
        assert_eq!(catalog.effective_skill(999, |_| 1000), 0);

        let chain = minimal_catalog(
            r#"
[[skills]]
id = 0
slug = "root_a"
name = "Root A"
domain = "combat"
layer = "trunk"
base_attr = "des"
difficulty = "average"
kind = "passive"
defaults = []
role = "Root"

[[skills]]
id = 1
slug = "mid_b"
name = "Mid B"
domain = "combat"
layer = "specialty"
parent = "root_a"
base_attr = "des"
difficulty = "average"
kind = "passive"
defaults = [{ skill = "root_a", factor = 0.50 }]
role = "Mid"

[[skills]]
id = 2
slug = "leaf_c"
name = "Leaf C"
domain = "combat"
layer = "specialty"
parent = "root_a"
base_attr = "des"
difficulty = "average"
kind = "passive"
defaults = [{ skill = "mid_b", factor = 0.50 }]
role = "Leaf"
"#,
            3,
        );
        let chain = SkillCatalog::parse_toml(&chain).expect("valid chain");
        assert_eq!(
            chain.effective_skill(1, |id| if id == 0 { 800 } else { 0 }),
            400
        );
        // No double defaulting: leaf_c never reads root_a through mid_b. It reads root_a only as
        // its own trunk, at the provisional share.
        assert_eq!(
            chain.effective_skill(2, |id| if id == 0 { 800 } else { 0 }),
            320
        );
        assert_eq!(
            chain.effective_skill(2, |id| if id == 1 { 800 } else { 0 }),
            400
        );
    }

    #[test]
    fn rejects_invalid_catalogs() {
        let cases: &[(&str, String, &str)] = &[
            (
                "non-sequential id",
                minimal_catalog(
                    r#"
[[skills]]
id = 1
slug = "a"
name = "A"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "A"
"#,
                    1,
                ),
                "sequential",
            ),
            (
                "duplicate slug",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "dup"
name = "A"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "A"

[[skills]]
id = 1
slug = "dup"
name = "B"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "B"
"#,
                    2,
                ),
                "duplicate skill slug",
            ),
            (
                "duplicate name",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "a"
name = "Same"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "A"

[[skills]]
id = 1
slug = "b"
name = "Same"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "B"
"#,
                    2,
                ),
                "duplicate skill name",
            ),
            (
                "unknown domain",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "a"
name = "A"
domain = "missing"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "A"
"#,
                    1,
                ),
                "unknown domain",
            ),
            (
                "specialty missing parent",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "a"
name = "A"
domain = "combat"
layer = "specialty"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "A"
"#,
                    1,
                ),
                "must declare a trunk parent",
            ),
            (
                "trunk with parent",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "a"
name = "A"
domain = "combat"
layer = "trunk"
parent = "a"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "A"
"#,
                    1,
                ),
                "must not declare parent",
            ),
            (
                "specialty parent is specialty",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "t"
name = "T"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "T"

[[skills]]
id = 1
slug = "s1"
name = "S1"
domain = "combat"
layer = "specialty"
parent = "t"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "S1"

[[skills]]
id = 2
slug = "s2"
name = "S2"
domain = "combat"
layer = "specialty"
parent = "s1"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "S2"
"#,
                    3,
                ),
                "must be a trunk",
            ),
            (
                "self default",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "a"
name = "A"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
defaults = [{ skill = "a", factor = 0.5 }]
role = "A"
"#,
                    1,
                ),
                "cannot default from itself",
            ),
            (
                "unknown default target",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "a"
name = "A"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
defaults = [{ skill = "ghost", factor = 0.5 }]
role = "A"
"#,
                    1,
                ),
                "unknown skill",
            ),
            (
                "zero factor",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "a"
name = "A"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "A"

[[skills]]
id = 1
slug = "b"
name = "B"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
defaults = [{ skill = "a", factor = 0.0 }]
role = "B"
"#,
                    2,
                ),
                "out-of-range factor",
            ),
            (
                "factor above 1",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "a"
name = "A"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "A"

[[skills]]
id = 1
slug = "b"
name = "B"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
defaults = [{ skill = "a", factor = 1.5 }]
role = "B"
"#,
                    2,
                ),
                "out-of-range factor",
            ),
            (
                "2-node cycle",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "a"
name = "A"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
defaults = [{ skill = "b", factor = 0.5 }]
role = "A"

[[skills]]
id = 1
slug = "b"
name = "B"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
defaults = [{ skill = "a", factor = 0.5 }]
role = "B"
"#,
                    2,
                ),
                "cycle",
            ),
            (
                "3-node cycle",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "a"
name = "A"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
defaults = [{ skill = "c", factor = 0.5 }]
role = "A"

[[skills]]
id = 1
slug = "b"
name = "B"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
defaults = [{ skill = "a", factor = 0.5 }]
role = "B"

[[skills]]
id = 2
slug = "c"
name = "C"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
defaults = [{ skill = "b", factor = 0.5 }]
role = "C"
"#,
                    3,
                ),
                "cycle",
            ),
            (
                "global cap forbidden",
                r#"
[meta]
version = 1
status = "test"
rfc = "RFC-0046"
total_skills = 1
global_cap = "7000"
decay_floor_tenths = 700
inspirations = ["GURPS"]

[[domains]]
slug = "combat"
name = "Combat"
engine = "combat"

[[skills]]
id = 0
slug = "a"
name = "A"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "A"
"#
                .to_string(),
                "global_cap",
            ),
            (
                "total mismatch",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "a"
name = "A"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "A"
"#,
                    2,
                ),
                "meta.total_skills",
            ),
            (
                "unknown field",
                minimal_catalog(
                    r#"
[[skills]]
id = 0
slug = "a"
name = "A"
domain = "combat"
layer = "trunk"
base_attr = "for"
difficulty = "easy"
kind = "passive"
role = "A"
bogus = true
"#,
                    1,
                ),
                "unknown field",
            ),
        ];

        for (label, toml_src, needle) in cases {
            let err = SkillCatalog::parse_toml(toml_src)
                .expect_err(&format!("{label} should be rejected"));
            assert!(
                err.to_string().contains(needle),
                "{label}: expected error containing {needle:?}, got {err}"
            );
        }
    }
}
