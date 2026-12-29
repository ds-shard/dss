//! Floor documents (RFC-0067 §5): the spaces of a floor of the labyrinth that stay where they
//! are, and the ways between them.
//!
//! What is read becomes the manifest the generator of that ground takes, a
//! [`DungeonManifest`] or an [`OpenManifest`], and must pass what each asks of one.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{Fault, Head, all_different};
use crate::dungeon::{
    CorridorGrammar, DEFAULT_ACOUSTICS_PERMILLE, DEFAULT_SOUND_TRANSMISSION_PERMILLE,
    DungeonManifest, Ground, OpenManifest, OpeningKind, OpeningSpec, PortalSlot, RegionSpec,
    ResetMode, SpaceSpec, TrailSpec, TunnelState, touch,
};

/// What there is between the spaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Between {
    /// Rock, and the generator digs through it.
    Rock,
    /// Wild ground, and the generator keeps it clear.
    Open,
}

/// When what is not written changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Renews {
    /// At the turn of the cycle.
    Cycle,
    /// Little by little.
    Slowly,
    /// Built once and never regenerated automatically (like Rafdonia and deep floors).
    Never,
    /// Spawned on demand as an ephemeral instance.
    Instance,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lay {
    size: [u16; 2],
    ground: Between,
    renews: Renews,
}

const fn half() -> u16 {
    DEFAULT_ACOUSTICS_PERMILLE
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Space {
    at: [u16; 2],
    size: [u16; 2],
    z: i8,
    stamp: Option<String>,
    #[serde(default)]
    light: u8,
    #[serde(default = "half")]
    sound_permille: u16,
    #[serde(default)]
    miasma: u16,
    /// Whose nest it is.
    owner: Option<String>,
}

/// What there is in a passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PassageKind {
    Tunnel,
    Trail,
    Door,
    Grate,
    BreakableWall,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Passage {
    id: String,
    from: String,
    to: String,
    kind: PassageKind,
    material: Option<String>,
    width: u8,
    sound_permille: Option<u16>,
    #[serde(default)]
    states: Vec<TunnelState>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Portal {
    space: String,
    /// Each `[x, y, z]`.
    points: Vec<[i32; 3]>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Tunnels {
    branching_permille: u16,
    /// Least and most.
    width: [u8; 2],
    narrow_width: u8,
    narrow_permille: u16,
    shortcuts: u16,
    traps_permille: u16,
}

/// A strip of open ground, from the north edge of the floor to the south one.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Strip {
    name: String,
    kind: Ground,
    at: [u16; 2],
    size: [u16; 2],
}

/// The whole document.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct File {
    document: Head,
    floor: Lay,
    spaces: BTreeMap<String, Space>,
    #[serde(default)]
    passages: Vec<Passage>,
    #[serde(default)]
    portals: Vec<Portal>,
    tunnels: Option<Tunnels>,
    #[serde(default)]
    regions: Vec<Strip>,
}

/// What the generator of a floor is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FloorPlan {
    /// Halls and tunnels dug in rock.
    Rock(DungeonManifest),
    /// Places and trails on wild ground.
    Open(OpenManifest),
}

/// A floor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Floor {
    /// When what is not written changes.
    pub renews: ResetMode,
    /// What it is made from.
    pub plan: FloorPlan,
}

impl File {
    pub(super) fn checked(self) -> Result<Floor, Fault> {
        let spaces: BTreeMap<String, SpaceSpec> = (self
            .spaces
            .iter()
            .map(|(name, it)| (name.clone(), it.spec())))
        .collect();
        self.sizes()?;
        self.names()?;
        self.points()?;
        self.joined(&spaces)?;
        let renews = match self.floor.renews {
            Renews::Cycle => ResetMode::CyclicRegeneration,
            Renews::Slowly => ResetMode::ContinuousOrganic,
            Renews::Never => ResetMode::Persistent,
            Renews::Instance => ResetMode::Instanced,
        };
        let plan = match self.floor.ground {
            Between::Rock => FloorPlan::Rock(self.rock(spaces, renews)?),
            Between::Open => FloorPlan::Open(self.open(spaces)?),
        };
        Ok(Floor { renews, plan })
    }

    /// Every space has a size and is whole on the floor.
    fn sizes(&self) -> Result<(), Fault> {
        for (name, it) in &self.spaces {
            let fits = |nth: usize| {
                let end = u32::from(it.at[nth]) + u32::from(it.size[nth]);
                it.size[nth] > 0 && end <= u32::from(self.floor.size[nth])
            };
            if !fits(0) || !fits(1) {
                let why = format!("{:?} at {:?} is not on the floor", it.size, it.at);
                return Err(Fault::new(format!("space `{name}`"), why));
            }
        }
        Ok(())
    }

    /// Every passage and portal is of spaces there are.
    fn names(&self) -> Result<(), Fault> {
        all_different("passages", self.passages.iter().map(|it| it.id.as_str()))?;
        all_different("regions", self.regions.iter().map(|it| it.name.as_str()))?;
        let ends = self.passages.iter().flat_map(|it| {
            let at = format!("passage `{}`", it.id);
            [(at.clone(), &it.from), (at, &it.to)]
        });
        let doors = self
            .portals
            .iter()
            .map(|it| ("portals".to_string(), &it.space));
        for (at, space) in ends.chain(doors) {
            if !self.spaces.contains_key(space) {
                return Err(Fault::new(at, format!("there is no space `{space}`")));
            }
        }
        Ok(())
    }

    /// Every point of a portal is on the floor of its space.
    fn points(&self) -> Result<(), Fault> {
        for portal in &self.portals {
            let space = &self.spaces[&portal.space];
            let within = |v: i32, at: u16, size: u16| {
                (i32::from(at)..i32::from(at) + i32::from(size)).contains(&v)
            };
            for &[x, y, z] in &portal.points {
                if !within(x, space.at[0], space.size[0])
                    || !within(y, space.at[1], space.size[1])
                    || z != i32::from(space.z)
                {
                    let why = format!("[{x}, {y}, {z}] is not on the floor of `{}`", portal.space);
                    return Err(Fault::new("portals", why));
                }
            }
        }
        Ok(())
    }

    /// Every space is reached from the first, by the passages or because the two touch.
    fn joined(&self, spaces: &BTreeMap<String, SpaceSpec>) -> Result<(), Fault> {
        let mut reached: BTreeSet<&str> = spaces.keys().take(1).map(String::as_str).collect();
        let mut queue: Vec<&str> = reached.iter().copied().collect();
        while let Some(here) = queue.pop() {
            let by_passage =
                self.passages
                    .iter()
                    .filter_map(|it| match (it.from == here, it.to == here) {
                        (true, _) => Some(it.to.as_str()),
                        (_, true) => Some(it.from.as_str()),
                        _ => None,
                    });
            let beside = spaces.iter().filter(|(_, it)| touch(&spaces[here], it));
            let next = by_passage.chain(beside.map(|(name, _)| name.as_str()));
            queue.extend(next.filter(|&it| reached.insert(it)).collect::<Vec<_>>());
        }
        match spaces.keys().find(|name| !reached.contains(name.as_str())) {
            Some(name) => {
                let why = "it is cut off: no passage leads to it, and no space touches it";
                Err(Fault::new(format!("space `{name}`"), why))
            }
            None => Ok(()),
        }
    }

    fn rock(
        self,
        spaces: BTreeMap<String, SpaceSpec>,
        renews: ResetMode,
    ) -> Result<DungeonManifest, Fault> {
        if !self.regions.is_empty() {
            return Err(Fault::new("regions", "only open ground has them"));
        }
        let Some(dig) = self.tunnels else {
            return Err(Fault::new(
                "tunnels",
                "nothing says how to dig through the rock",
            ));
        };
        let openings: Result<Vec<OpeningSpec>, Fault> = self
            .passages
            .into_iter()
            .map(Passage::through_rock)
            .collect();
        let manifest = DungeonManifest {
            floor_id: self.document.id,
            reset_mode: renews,
            dimensions: self.floor.size,
            spaces,
            openings: openings?,
            portal_slots: self.portals.into_iter().map(Portal::slot).collect(),
            corridors: CorridorGrammar {
                branching_density_permille: dig.branching_permille,
                min_width: dig.width[0],
                max_width: dig.width[1],
                narrow_width: dig.narrow_width,
                narrow_passage_ratio_permille: dig.narrow_permille,
                shortcut_count: dig.shortcuts,
                trap_density_permille: dig.traps_permille,
            },
        };
        let checked = manifest.validate();
        checked.map_err(|err| Fault::new("floor", err.to_string()))?;
        Ok(manifest)
    }

    fn open(self, spaces: BTreeMap<String, SpaceSpec>) -> Result<OpenManifest, Fault> {
        if self.tunnels.is_some() {
            return Err(Fault::new("tunnels", "nobody digs through open ground"));
        }
        let mut regions = Vec::with_capacity(self.regions.len());
        for it in self.regions {
            if it.at[1] != 0 || it.size[1] != self.floor.size[1] {
                let why = "it does not go from the north edge of the floor to the south one";
                return Err(Fault::new(format!("region `{}`", it.name), why));
            }
            regions.push(RegionSpec {
                name: it.name,
                ground: it.kind,
                x: it.at[0],
                width: it.size[0],
            });
        }
        // West to east, as the generator takes them: the order in the document says nothing.
        regions.sort_by_key(|it| it.x);
        let trails: Result<Vec<TrailSpec>, Fault> = self
            .passages
            .into_iter()
            .map(Passage::on_open_ground)
            .collect();
        let manifest = OpenManifest {
            floor_id: self.document.id,
            dimensions: self.floor.size,
            regions,
            spaces,
            trails: trails?,
            portal_slots: self.portals.into_iter().map(Portal::slot).collect(),
        };
        manifest
            .validate()
            .map_err(|why| Fault::new("floor", why))?;
        Ok(manifest)
    }
}

impl Space {
    fn spec(&self) -> SpaceSpec {
        SpaceSpec {
            x: self.at[0],
            y: self.at[1],
            z: self.z,
            width: self.size[0],
            height: self.size[1],
            stamp: self.stamp.clone(),
            base_light: self.light,
            acoustics_permille: self.sound_permille,
            base_miasma: self.miasma,
            owner_tag: self.owner.clone(),
        }
    }
}

impl Portal {
    fn slot(self) -> PortalSlot {
        PortalSlot {
            zone: self.space,
            candidates: self.points,
        }
    }
}

impl Passage {
    fn through_rock(self) -> Result<OpeningSpec, Fault> {
        let wrong = |why: &str| Fault::new(format!("passage `{}`", self.id), why);
        let kind = match self.kind {
            PassageKind::Tunnel => OpeningKind::Tunnel,
            PassageKind::Door => OpeningKind::Door,
            PassageKind::Grate => OpeningKind::Grate,
            PassageKind::BreakableWall => OpeningKind::BreakableWall,
            PassageKind::Trail => return Err(wrong("a trail is on open ground, not in rock")),
        };
        let Some(material) = self.material.clone() else {
            return Err(wrong("nothing says what it is of"));
        };
        if self.states.is_empty() {
            return Err(wrong("nothing says which states it may be in"));
        }
        Ok(OpeningSpec {
            id: self.id,
            from: self.from,
            to: self.to,
            kind,
            material,
            width: self.width,
            sound_transmission_permille: self
                .sound_permille
                .unwrap_or(DEFAULT_SOUND_TRANSMISSION_PERMILLE),
            state_pool: self.states,
        })
    }

    fn on_open_ground(self) -> Result<TrailSpec, Fault> {
        let bare =
            self.material.is_none() && self.sound_permille.is_none() && self.states.is_empty();
        if self.kind != PassageKind::Trail || !bare {
            let why = "on open ground there are only trails, with nothing but a width";
            return Err(Fault::new(format!("passage `{}`", self.id), why));
        }
        Ok(TrailSpec {
            from: self.from,
            to: self.to,
            width: self.width,
        })
    }
}
