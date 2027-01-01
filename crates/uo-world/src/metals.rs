//! The metals of the Labyrinth, as `data/labyrinth/metals.toml` writes them (RFC-0055 step 5b):
//! what each tier is, how much of it the first floor holds, what steel takes and how often an
//! essence drops. That file owns these numbers; [`crate::metal_tiers`], [`crate::veins`],
//! [`crate::lodes`], [`crate::alloys`] and [`crate::floor1`] say what becomes of them.

use serde::Deserialize;
use uo_ecsr::{MAX_STACK, MaterialProps};

use crate::metal_tiers::MetalTier;

/// Where the metals are under `data/`, and the text of it.
pub(crate) const FILE: &str = "labyrinth/metals.toml";
pub(crate) const SOURCE: &str = include_str!("../../../data/labyrinth/metals.toml");
/// The one schema this code reads.
const SCHEMA: u32 = 1;
/// The most kills [`EssenceDrop::doubles_after`] may ask for: the curve still gets to any cap.
const MOST_KILLS: u32 = 10_000;

/// What one metal tier is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Metal {
    pub(crate) tier: MetalTier,
    /// Lowercase display name.
    pub(crate) name: String,
    /// UO palette hue of its ore, its ingots and what is forged of it.
    pub(crate) hue: u16,
    /// Lowest skill, in tenths, that may mine, smelt or forge it.
    pub(crate) min_skill_tenths: u16,
    /// Skill, in tenths, from which smelting and forging it never fail.
    pub(crate) max_skill_tenths: u16,
    /// Orthogonal material physics properties (RFC-0006 Pillar B1).
    pub(crate) props: MaterialProps,
}

/// The metals of the first floor's rock and of the veins a cycle lays there (RFC-0044).
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Floor1Rock {
    /// Percent of the rock's veins that are iron.
    pub(crate) iron: u64,
    /// How many veins a cycle lays.
    pub(crate) veins: u16,
    /// The rest of the rock, whose shares add up to 100 with [`Self::iron`].
    pub(crate) metals: Vec<RockMetal>,
}

/// One metal of [`Floor1Rock`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RockMetal {
    #[serde(rename = "metal")]
    pub(crate) tier: MetalTier,
    /// Percent of the rock's veins that are of it.
    pub(crate) share: u64,
    /// Ore in a laid vein of it, least and most.
    pub(crate) ore: [u16; 2],
}

/// What a steel ingot takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SteelAlloy {
    /// Iron ingots.
    pub(crate) iron: u16,
    /// Logs, burnt to charcoal.
    pub(crate) logs: u16,
}

/// How often a creature leaves its essence, in hundredths of a percent, and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EssenceDrop {
    /// `p0`, the chance of a species' first kill.
    pub(crate) first: u32,
    /// `K`, the kills of one species that double the chance.
    pub(crate) doubles_after: u32,
    /// The chance never passes this.
    pub(crate) cap: u32,
    /// How long an essence lies on the floor before it fades.
    pub(crate) fade_ticks: u64,
}

/// What `data/labyrinth/metals.toml` says.
#[derive(Debug)]
pub(crate) struct Metals {
    /// In the order of [`MetalTier::ALL`].
    tiers: [Metal; 4],
    pub(crate) floor1: Floor1Rock,
    pub(crate) steel: SteelAlloy,
    pub(crate) essence_drop: EssenceDrop,
}

impl Metals {
    /// What `tier` is.
    pub(crate) const fn of(&self, tier: MetalTier) -> &Metal {
        let [steel, lythinium, iridium, mithril] = &self.tiers;
        match tier {
            MetalTier::Steel => steel,
            MetalTier::Lythinium => lythinium,
            MetalTier::Iridium => iridium,
            MetalTier::Mithril => mithril,
        }
    }

    /// Every metal, from the softest to the hardest.
    pub(crate) const fn all(&self) -> &[Metal; 4] {
        &self.tiers
    }
}

// --- The file ------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MetalsFile {
    schema: u32,
    metals: Vec<MetalFile>,
    floor1: Floor1Rock,
    steel: SteelAlloy,
    essence_drop: EssenceDrop,
}

/// One `[[metals]]` table.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MetalFile {
    metal: MetalTier,
    name: String,
    hue: u16,
    skill: [u16; 2],
    props: PropsFile,
}

/// The `props` of a metal: all of them, for a metal has no usual ones.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PropsFile {
    flammability: u16,
    conductivity: u16,
    brittleness: u16,
    buoyancy: u16,
    porosity: u16,
    thermal_resistance: u16,
    max_integrity: u16,
}

impl MetalFile {
    fn into_metal(self) -> Result<Metal, String> {
        let wrong = |why: &str| Err(format!("metals {:?}: {why}", self.metal));
        if self.name.is_empty() {
            return wrong("no name");
        }
        if self.hue == 0 {
            return wrong("hue 0 is iron's");
        }
        let [min, max] = self.skill;
        if min >= max || i16::try_from(max).is_err() {
            return wrong(&format!("skill {:?} is no range", self.skill));
        }
        let props = MaterialProps {
            flammability: self.props.flammability,
            conductivity: self.props.conductivity,
            brittleness: self.props.brittleness,
            buoyancy: self.props.buoyancy,
            porosity: self.props.porosity,
            thermal_resistance: self.props.thermal_resistance,
            max_integrity: self.props.max_integrity,
        };
        if !props.is_valid() || props.max_integrity == 0 {
            return wrong("props out of 0 to 1000, or no max_integrity");
        }
        if !props.is_metal() {
            return wrong("props of no metal: it burns, or hardly conducts");
        }
        Ok(Metal {
            tier: self.metal,
            name: self.name,
            hue: self.hue,
            min_skill_tenths: min,
            max_skill_tenths: max,
            props,
        })
    }
}

impl Floor1Rock {
    fn check(&self) -> Result<(), String> {
        let mut shares = self.iron;
        for (place, metal) in self.metals.iter().enumerate() {
            let RockMetal { tier, share, ore } = *metal;
            let wrong = |why: &str| Err(format!("floor1 {tier:?}: {why}"));
            if tier == MetalTier::Steel {
                return wrong("an alloy, which no rock holds");
            }
            if self.metals[..place].iter().any(|it| it.tier == tier) {
                return wrong("written twice");
            }
            if share == 0 {
                return wrong("no share");
            }
            let [least, most] = ore;
            if least == 0 || least > most || most > MAX_STACK {
                return wrong(&format!("ore {ore:?} is no range"));
            }
            shares = shares.saturating_add(share);
        }
        if shares != 100 {
            return Err(format!("floor1: the shares add up to {shares}, not 100"));
        }
        Ok(())
    }
}

impl EssenceDrop {
    fn check(self) -> Result<(), String> {
        let wrong = |why: String| Err(format!("essence_drop: {why}"));
        let Self { first, cap, .. } = self;
        if first == 0 || first > cap || cap > 10_000 {
            return wrong(format!("from {first} to {cap} is no range of a chance"));
        }
        if !(1..=MOST_KILLS).contains(&self.doubles_after) {
            let after = self.doubles_after;
            return wrong(format!("doubles_after {after}, not 1 to {MOST_KILLS}"));
        }
        if self.fade_ticks == 0 {
            return wrong("fades at once".to_string());
        }
        Ok(())
    }
}

/// The metals written in `source`.
///
/// # Errors
/// It does not read, or an entry makes no sense: which, and why.
pub(crate) fn parse(source: &str) -> Result<Metals, String> {
    let file: MetalsFile = toml::from_str(source).map_err(|why| why.to_string())?;
    if file.schema != SCHEMA {
        let found = file.schema;
        return Err(format!("schema {found} (this shard reads {SCHEMA})"));
    }
    let metals = file.metals.into_iter().map(MetalFile::into_metal);
    let mut metals = metals.collect::<Result<Vec<_>, _>>()?;
    metals.sort_by_key(|metal| metal.tier);
    for tier in MetalTier::ALL {
        let many = metals.iter().filter(|metal| metal.tier == tier).count();
        if many != 1 {
            return Err(format!("metals {tier:?}: written {many} times, not once"));
        }
    }
    let tiers = <[Metal; 4]>::try_from(metals).map_err(|_| "metals: not four".to_string())?;
    file.floor1.check()?;
    let SteelAlloy { iron, logs } = file.steel;
    if iron == 0 || logs == 0 {
        return Err("steel: takes no iron or no logs".to_string());
    }
    file.essence_drop.check()?;
    Ok(Metals {
        tiers,
        floor1: file.floor1,
        steel: file.steel,
        essence_drop: file.essence_drop,
    })
}
