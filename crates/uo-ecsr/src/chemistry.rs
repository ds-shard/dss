//! Multiplicative material physics & forensic terrain marks (RFC-0006 Pillar B1, RFC-0009).
//!
//! Every outcome emerges purely from integer/fixed-point arithmetic over orthogonal
//! [`MaterialProps`], dynamic [`MaterialState`], `ContainedIn` container shielding, and local
//! [`TerrainMark`]s. There are zero item-vs-item branches, zero floating-point operations, and
//! zero unordered collections.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use flecs_ecs::prelude::*;
use uo_types::{Facet, Point3D, Serial};

use crate::components::{
    AMBIENT_TEMPERATURE_C, Amount, Body, ContainedIn, EquippedBy, Hue, MATERIAL_SCALE_MAX,
    MarkKind, MaterialProps, MaterialState, MobileTag, Name, PlayerCharacter, Position,
    StimulusKind, TerrainMark, Weight,
};
use crate::fact::ComponentKind;
use crate::snapshot::{RelationKind, SnapshotComponent};
use crate::spatial_query::SpatialQuery;
use crate::world::{EcsrError, EcsrWorld, ItemRoot, is_valid_prefab_name};

mod burns;

/// Maximum Chebyshev hops an electric chain may propagate in a single discharge.
const MAX_ELECTRIC_HOPS: usize = 16;

/// Minimum electrical energy required to jump to an adjacent tile.
const MIN_ELECTRIC_ARC_ENERGY: u32 = 50;

/// Minimum tile conductance (`0..=1000`) needed to sustain onward electric propagation.
const MIN_CONDUCTIVE_TILE: u32 = 250;

/// Maximum containment hops when walking `ContainedIn` ancestors.
const MAX_CONTAINMENT_DEPTH: usize = 32;

/// Multiplicative threshold above which heated flammable matter ignites.
const IGNITION_SCORE_THRESHOLD: u32 = 90;

/// How many tiles away the heat of what burns still reaches.
const HEAT_REACH: u16 = 1;

/// How far up and down it does not reach any more, nor does water that is thrown: half a storey,
/// which is 20 high (RFC-0067 §3).
/// So what burns on a table heats what lies on the floor by it, and nothing on the storey above.
const HEAT_HEIGHT: u8 = 10;

/// Minimum `MiasmaResidue` mark intensity required to spread to cardinal neighbor tiles.
const MIASMA_SPREAD_MIN_INTENSITY: u16 = 350;

/// Minimum `MiasmaResidue` mark intensity that eats into what lies in it.
const MIASMA_BITE_MIN_INTENSITY: u16 = 200;

/// Summary metrics returned by [`EcsrWorld::apply_stimulus`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StimulusReport {
    /// Material entities evaluated by this stimulus.
    pub entities_affected: usize,
    /// Entities that transitioned from unignited to ignited.
    pub ignitions: usize,
    /// Entities destroyed when integrity reached `0`.
    pub destructions: usize,
    /// Terrain marks created or strengthened.
    pub marks_affected: usize,
    /// Maximum tile-to-tile hops reached during an electrical cascade.
    pub electric_hops: usize,
    /// Cumulative electrical energy transferred across entities and hops.
    pub total_energy_transferred: u32,
    /// Cumulative integrity points lost across affected entities.
    pub total_integrity_lost: u32,
}

/// Summary metrics returned by [`EcsrWorld::step_chemistry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChemistryStepReport {
    /// Material entities stepped: only those that a step can change.
    pub entities_stepped: usize,
    /// New ignitions caused by radiant heat or burning containers.
    pub ignitions: usize,
    /// Entities destroyed when integrity reached `0`.
    pub destructions: usize,
    /// Terrain marks created, spread, or refreshed.
    pub marks_created: usize,
    /// Transient terrain marks that decayed and despawned.
    pub marks_expired: usize,
    /// Cumulative integrity points lost during this step.
    pub total_integrity_lost: u32,
}

/// Seeded orthogonal material prefabs (RFC-0021 + RFC-0006 Pillar B1).
pub(crate) struct SeededMaterial {
    pub name: &'static str,
    pub display_name: &'static str,
    pub graphic: u16,
    pub hue: u16,
    pub weight: u16,
    pub props: MaterialProps,
}

/// Parchment-grade orthogonal material properties shared by scrolls, deeds, contracts,
/// charters, and chronicle books (`RFC-0006` Pillar B1).
pub(crate) const PARCHMENT_PROPS: MaterialProps = MaterialProps {
    flammability: 900,
    conductivity: 10,
    brittleness: 400,
    buoyancy: 750,
    porosity: 850,
    thermal_resistance: 50,
    max_integrity: 30,
};

/// Wax-grade orthogonal material properties for seals (`RFC-0006` Pillar B1).
pub(crate) const WAX_PROPS: MaterialProps = MaterialProps {
    flammability: 700,
    conductivity: 0,
    brittleness: 600,
    buoyancy: 400,
    porosity: 50,
    thermal_resistance: 20,
    max_integrity: 20,
};

pub(crate) const SEEDED_MATERIALS: [SeededMaterial; 6] = [
    SeededMaterial {
        name: "parchment",
        display_name: "parchment",
        graphic: 0x14ED,
        hue: 0x0000,
        weight: 1,
        props: PARCHMENT_PROPS,
    },
    SeededMaterial {
        name: "oak_chest",
        display_name: "oak chest",
        graphic: 0x0E43,
        hue: 0x0000,
        weight: 15,
        props: MaterialProps {
            flammability: 550,
            conductivity: 40,
            brittleness: 250,
            buoyancy: 650,
            porosity: 450,
            thermal_resistance: 500,
            max_integrity: 180,
        },
    },
    SeededMaterial {
        name: "iron_lockbox",
        display_name: "iron lockbox",
        graphic: 0x09A8,
        hue: 0x0000,
        weight: 20,
        props: MaterialProps {
            flammability: 0,
            conductivity: 920,
            brittleness: 120,
            buoyancy: 50,
            porosity: 10,
            thermal_resistance: 880,
            max_integrity: 500,
        },
    },
    SeededMaterial {
        name: "oil_flask",
        display_name: "oil flask",
        graphic: 0x0F0D,
        hue: 0x0030,
        weight: 2,
        props: MaterialProps {
            flammability: 850,
            conductivity: 20,
            brittleness: 850,
            buoyancy: 550,
            porosity: 100,
            thermal_resistance: 80,
            max_integrity: 25,
        },
    },
    SeededMaterial {
        name: "cloth_cloak",
        display_name: "cloth cloak",
        graphic: 0x1515,
        hue: 0x0000,
        weight: 4,
        props: MaterialProps {
            flammability: 780,
            conductivity: 20,
            brittleness: 150,
            buoyancy: 600,
            porosity: 900,
            thermal_resistance: 180,
            max_integrity: 60,
        },
    },
    SeededMaterial {
        name: "stone_pillar",
        display_name: "stone pillar",
        graphic: 0x03B7,
        hue: 0x0000,
        weight: 200,
        props: MaterialProps {
            flammability: 0,
            conductivity: 60,
            brittleness: 350,
            buoyancy: 0,
            porosity: 150,
            thermal_resistance: 950,
            max_integrity: 1000,
        },
    },
];

/// Aggregated mark intensities on a single tile (`0..=1000` each).
#[derive(Debug, Clone, Copy, Default)]
struct TileMarkField {
    scorch: u16,
    ash: u16,
    puddle: u16,
    oil_slick: u16,
    salt_line: u16,
    miasma: u16,
}

impl EcsrWorld {
    /// Defines or redefines a material prefab with shared `MaterialProps` (RFC-0021). When what it
    /// can lose changes, each thing made of it keeps the points it had lost
    /// ([`MaterialState::with_most`]), by serial.
    ///
    /// # Errors
    /// [`EcsrError::InvalidPrefab`] if `name` is invalid or `props` has values above `1000`,
    /// or [`EcsrError::NotAnItemType`] if `name` already names a non-item prefab such as `"Human"`.
    pub fn define_material_prefab(
        &mut self,
        name: &str,
        display_name: &str,
        graphic: u16,
        hue: u16,
        weight: u16,
        props: MaterialProps,
    ) -> Result<(), EcsrError> {
        if !is_valid_prefab_name(name) {
            return Err(EcsrError::InvalidPrefab(format!("bad name {name:?}")));
        }
        if !props.is_valid() {
            return Err(EcsrError::InvalidPrefab(format!(
                "{name} has material property above {MATERIAL_SCALE_MAX}"
            )));
        }
        if self.prefab_is_non_item(name) {
            return Err(EcsrError::NotAnItemType(name.to_string()));
        }
        let most = |world: &Self| {
            let view = world.world.entity_from_id(*world.prefabs.get(name)?);
            view.try_get::<&MaterialProps>(|props| props.max_integrity)
        };
        let was = most(self);
        self.define_prefab(
            name,
            &[
                SnapshotComponent::Name(Name(display_name.to_string())),
                SnapshotComponent::Body(Body(graphic)),
                SnapshotComponent::Hue(Hue(hue)),
                SnapshotComponent::Weight(Weight(weight)),
                SnapshotComponent::MaterialProps(props),
            ],
        )?;
        if let Some(was) = was.filter(|&was| was != props.max_integrity) {
            self.keep_losses(name, was, props.max_integrity);
        }
        Ok(())
    }

    /// Gives everything made of `prefab` the integrity it has now that the most of it went from
    /// `was` to `now`. What has a matter of its own does not follow the prefab's, and what has no
    /// state yet is whole.
    fn keep_losses(&mut self, prefab: &str, was: u16, now: u16) {
        let Some(&prefab) = self.prefabs.get(prefab) else {
            return;
        };
        let made_of_it = self.by_serial.iter().filter_map(|(&serial, &id)| {
            let view = self.world.entity_from_id(id);
            let kind = view.target(flecs::IsA::id(), 0)?;
            if kind.id() != prefab || view.owns(MaterialProps::id()) {
                return None;
            }
            let state = view.try_get::<&MaterialState>(|state| *state)?;
            Some((serial, id, state.with_most(was, now), state))
        });
        let changed: Vec<_> = made_of_it.filter(|(.., now, was)| now != was).collect();
        for (serial, id, state, _) in changed {
            self.set_component(serial, id, SnapshotComponent::MaterialState(state));
        }
    }

    /// Sets per-instance [`MaterialProps`] on an entity, initializing [`MaterialState`] if absent.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] or [`EcsrError::InvalidPrefab`] if a property exceeds `1000`.
    pub fn set_material_props(
        &mut self,
        serial: Serial,
        props: MaterialProps,
    ) -> Result<(), EcsrError> {
        if !props.is_valid() {
            return Err(EcsrError::InvalidPrefab(format!(
                "material property above {MATERIAL_SCALE_MAX}"
            )));
        }
        let id = self.lookup_id(serial)?;
        self.set_component(serial, id, SnapshotComponent::MaterialProps(props));
        if self
            .world
            .entity_from_id(id)
            .try_get::<&MaterialState>(|_| ())
            .is_none()
        {
            self.set_component(
                serial,
                id,
                SnapshotComponent::MaterialState(MaterialState::for_props(&props)),
            );
        }
        Ok(())
    }

    /// Sets per-instance [`MaterialState`] on an entity.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `serial` is not in the world, or
    /// [`EcsrError::InvalidPrefab`] if `wetness` or `contamination` exceeds `1000`.
    pub fn set_material_state(
        &mut self,
        serial: Serial,
        state: MaterialState,
    ) -> Result<(), EcsrError> {
        if state.wetness > MATERIAL_SCALE_MAX || state.contamination > MATERIAL_SCALE_MAX {
            return Err(EcsrError::InvalidPrefab(format!(
                "material state saturation above {MATERIAL_SCALE_MAX}"
            )));
        }
        let id = self.lookup_id(serial)?;
        self.set_component(serial, id, SnapshotComponent::MaterialState(state));
        Ok(())
    }

    /// Reads inherited-or-owned [`MaterialProps`] of `serial`.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `serial` is not in the world.
    pub fn material_props(&self, serial: Serial) -> Result<Option<MaterialProps>, EcsrError> {
        let id = self.lookup_id(serial)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&MaterialProps>(|p| *p))
    }

    /// Reads per-instance [`MaterialState`] of `serial`.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `serial` is not in the world.
    pub fn material_state(&self, serial: Serial) -> Result<Option<MaterialState>, EcsrError> {
        let id = self.lookup_id(serial)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&MaterialState>(|s| *s))
    }

    /// Reads [`TerrainMark`] of `serial`, if it is a ground mark entity.
    ///
    /// # Errors
    /// [`EcsrError::UnknownSerial`] if `serial` is not in the world.
    pub fn terrain_mark(&self, serial: Serial) -> Result<Option<TerrainMark>, EcsrError> {
        let id = self.lookup_id(serial)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&TerrainMark>(|m| *m))
    }

    /// Queries all [`TerrainMark`] entities within Chebyshev `range` of `center` in `facet`,
    /// sorted by serial. Uses [`SpatialGrid`](crate::SpatialGrid), never full ECS scans.
    #[must_use]
    pub fn marks_in_range(
        &self,
        facet: Facet,
        center: Point3D,
        range: u16,
    ) -> Vec<(Serial, TerrainMark, Point3D)> {
        self.grid
            .items_in_range(facet, center, range)
            .into_iter()
            .filter_map(|serial| {
                let id = self.by_serial.get(&serial).copied()?;
                let view = self.world.entity_from_id(id);
                let mark = view.try_get::<&TerrainMark>(|m| *m)?;
                let pos = view.try_get::<&Position>(|p| p.0)?;
                Some((serial, mark, pos))
            })
            .collect()
    }

    /// Queries all [`TerrainMark`] entities on the exact `(x, y)` tile `pos` in `facet`.
    #[must_use]
    pub fn marks_at(&self, facet: Facet, pos: Point3D) -> Vec<(Serial, TerrainMark)> {
        self.marks_in_range(facet, pos, 0)
            .into_iter()
            .map(|(serial, mark, _)| (serial, mark))
            .collect()
    }

    /// Human-readable forensic evidence strings for RP players and AI minds inspecting `pos`.
    #[must_use]
    pub fn inspect_forensics(&self, facet: Facet, pos: Point3D) -> Vec<String> {
        let mut lines = Vec::new();
        for (serial, mark) in self.marks_at(facet, pos) {
            let decay_note = if mark.decay_ticks == 0 {
                "permanent scar".to_string()
            } else {
                format!("decays in {} ticks", mark.decay_ticks)
            };
            lines.push(format!(
                "{} [{serial}]: {} (intensity {}/{}, tick {}, {})",
                mark.mark_kind.appearance().0,
                mark.mark_kind.as_str(),
                mark.intensity,
                MATERIAL_SCALE_MAX,
                mark.created_tick,
                decay_note,
            ));
        }
        for serial in self.grid.items_in_range(facet, pos, 0) {
            let Some(&id) = self.by_serial.get(&serial) else {
                continue;
            };
            let view = self.world.entity_from_id(id);
            if view.has(TerrainMark::id()) {
                continue;
            }
            if let (Some(props), Some(state)) = (
                view.try_get::<&MaterialProps>(|p| *p),
                view.try_get::<&MaterialState>(|s| *s),
            ) {
                let name = view
                    .try_get::<&Name>(|n| n.0.clone())
                    .unwrap_or_else(|| "item".to_string());
                lines.push(format!(
                    "{name} [{serial}]: integrity {}/{}, temp {}C, wet {}, contam {}, ignited={}",
                    state.integrity,
                    props.max_integrity,
                    state.temperature,
                    state.wetness,
                    state.contamination,
                    state.ignited
                ));
            }
        }
        lines
    }

    /// Places or strengthens a [`TerrainMark`] entity at `(facet, pos)` (RFC-0009).
    ///
    /// At most one mark of a given [`MarkKind`] exists per `(facet, x, y)` tile; placing a mark
    /// of an existing kind refreshes its timestamp and raises its intensity up to `1000`.
    ///
    /// # Errors
    /// [`EcsrError::OutOfFacet`] if `pos` is outside `facet`, or [`EcsrError::SerialSpaceExhausted`].
    pub fn place_terrain_mark(
        &mut self,
        facet: Facet,
        pos: Point3D,
        mark_kind: MarkKind,
        intensity: u16,
        created_tick: u64,
        decay_ticks: u64,
    ) -> Result<Serial, EcsrError> {
        let facet_id = self.facet_entity(facet, pos)?;
        let clamped_intensity = intensity.clamp(1, MATERIAL_SCALE_MAX);

        if let Some((existing_serial, existing_mark)) = self
            .marks_at(facet, pos)
            .into_iter()
            .find(|(_, m)| m.mark_kind == mark_kind)
        {
            let existing_id = self.lookup_id(existing_serial)?;
            let merged_decay = if existing_mark.decay_ticks == 0 || decay_ticks == 0 {
                0
            } else {
                existing_mark.decay_ticks.max(decay_ticks)
            };
            let updated = TerrainMark {
                mark_kind,
                intensity: existing_mark
                    .intensity
                    .max(clamped_intensity)
                    .min(MATERIAL_SCALE_MAX),
                created_tick,
                decay_ticks: merged_decay,
            };
            if updated != existing_mark {
                self.set_component(
                    existing_serial,
                    existing_id,
                    SnapshotComponent::TerrainMark(updated),
                );
            }
            return Ok(existing_serial);
        }

        let serial = self.serials.alloc_item()?;
        let id = self.spawn_entity(serial, false, None);
        let (name, graphic, hue) = mark_kind.appearance();
        self.set_component(serial, id, SnapshotComponent::Name(Name(name.to_string())));
        self.set_component(serial, id, SnapshotComponent::Body(Body(graphic)));
        self.set_component(serial, id, SnapshotComponent::Hue(Hue(hue)));
        self.set_component(serial, id, SnapshotComponent::Position(Position(pos)));
        self.set_component(
            serial,
            id,
            SnapshotComponent::TerrainMark(TerrainMark {
                mark_kind,
                intensity: clamped_intensity,
                created_tick,
                decay_ticks,
            }),
        );
        self.relate(serial, id, RelationKind::InFacet, facet_id);
        self.new_marks.push(serial);
        Ok(serial)
    }

    /// The ground marks laid since this was last asked, oldest first, for whoever shows them; a
    /// mark that only grew stronger is not among them. Some may be gone again.
    pub fn take_new_marks(&mut self) -> Vec<Serial> {
        std::mem::take(&mut self.new_marks)
    }

    /// The ground marks that something scrubbed or dried up since this was last asked, and where
    /// they lay, for whoever takes them off the screens. Those that fade in
    /// [`Self::step_chemistry`] are among its [`Self::perishables`] instead.
    pub fn take_gone_marks(&mut self) -> Vec<(Serial, Facet, Point3D)> {
        std::mem::take(&mut self.gone_marks)
    }

    /// Removes `mark`, which lies on `(facet, pos)`.
    fn remove_mark(&mut self, mark: Serial, facet: Facet, pos: Point3D) -> Result<(), EcsrError> {
        self.despawn(mark)?;
        self.gone_marks.push((mark, facet, pos));
        Ok(())
    }

    /// Removes matching [`TerrainMark`] entities on `(facet, pos)`, returning how many were scrubbed.
    ///
    /// # Errors
    /// [`EcsrError::OutOfFacet`] if `pos` is outside `facet`.
    pub fn scrub_terrain_marks(
        &mut self,
        facet: Facet,
        pos: Point3D,
        mark_kind: Option<MarkKind>,
    ) -> Result<usize, EcsrError> {
        self.facet_entity(facet, pos)?;
        let targets: Vec<Serial> = self
            .marks_at(facet, pos)
            .into_iter()
            .filter(|(_, m)| mark_kind.is_none_or(|k| k == m.mark_kind))
            .map(|(s, _)| s)
            .collect();
        let count = targets.len();
        for serial in targets {
            self.remove_mark(serial, facet, pos)?;
        }
        Ok(count)
    }

    /// Whether any entity in the world currently has active dynamic chemistry (burning,
    /// non-ambient temperature, wetness, or decaying terrain marks).
    #[must_use]
    pub fn has_active_chemistry(&self) -> bool {
        let mut active = false;
        self.queries.active_chemistry.each(|(_, state)| {
            if state.ignited || state.temperature != AMBIENT_TEMPERATURE_C || state.wetness > 0 {
                active = true;
            }
        });
        if active {
            return true;
        }
        self.queries.terrain_marks.each(|(_, mark, _)| {
            if mark.decay_ticks > 0 {
                active = true;
            }
        });
        active
    }

    /// The matter that [`Self::step_chemistry`] can change by itself, sorted by serial: what
    /// burns, is hotter or colder than the air, is wet or has no integrity left, and what lies in
    /// miasma. Other matter changes only when the heat of something that burns reaches it. What a
    /// ridden mount carries is out of any miasma, for the mount is nowhere on the map.
    fn restless_matter(&self) -> Vec<Serial> {
        let mut restless = self.matter_in_miasma();
        self.queries.active_chemistry.each(|(s, state)| {
            if state.ignited
                || state.temperature != AMBIENT_TEMPERATURE_C
                || state.wetness > 0
                || state.integrity == 0
            {
                restless.push(s.0);
            }
        });
        restless.sort_unstable();
        restless.dedup();
        restless
    }

    /// Where matter burns, by the serial of what does, and how much heat it gives off there: what
    /// is shut away in a container gives off less.
    #[must_use]
    pub fn burning_matter(&self) -> Vec<(Facet, Point3D, u32)> {
        let mut burning = Vec::new();
        self.queries.active_chemistry.each(|(serial, state)| {
            if state.ignited {
                burning.push((serial.0, *state));
            }
        });
        burning.sort_unstable_by_key(|&(serial, _)| serial);
        let given_off = |(serial, state): (Serial, MaterialState)| {
            let (facet, pos) = self.resolve_tile_of(serial)?;
            let props = self.material_props(serial).ok()??;
            let heat = radiant_heat(effective_flammability(&props, &state));
            Some((
                facet,
                pos,
                attenuate_by_shield(heat, self.ancestor_shielding(serial)),
            ))
        };
        burning.into_iter().filter_map(given_off).collect()
    }

    /// The matter in miasma that eats into it, sorted by serial.
    fn matter_in_miasma(&self) -> Vec<Serial> {
        let mut clouds = Vec::new();
        self.queries.terrain_marks.each(|(s, mark, pos)| {
            if mark.mark_kind == MarkKind::MiasmaResidue
                && mark.intensity >= MIASMA_BITE_MIN_INTENSITY
            {
                clouds.push((s.0, pos.0));
            }
        });
        if clouds.is_empty() {
            return Vec::new();
        }
        let mut tiles = BTreeSet::new();
        let mut roots = Vec::new();
        for (cloud, pos) in clouds {
            let Some(facet) = self
                .by_serial
                .get(&cloud)
                .and_then(|&id| self.facet_of_entity(id))
            else {
                continue;
            };
            if tiles.insert((facet, pos.x, pos.y)) {
                roots.extend(self.grid.entities_in_range(facet, pos, 0));
            }
        }
        // Whoever is logged out is off the grid, with its gear still where it was left.
        let mut away = Vec::new();
        self.queries.characters.each(|(s, character)| {
            if !character.online {
                away.push(s.0);
            }
        });
        away.retain(|&character| {
            self.resolve_tile_of(character)
                .is_some_and(|(facet, pos)| tiles.contains(&(facet, pos.x, pos.y)))
        });
        roots.extend(away);
        self.matter_in(roots)
    }

    /// Those of `roots` that are made of some material, and everything that is in or on any of
    /// them, however deep, sorted by serial.
    #[must_use]
    pub fn matter_in(&self, roots: Vec<Serial>) -> Vec<Serial> {
        let mut left = roots;
        let mut seen = BTreeSet::new();
        let mut matter = Vec::new();
        while let Some(serial) = left.pop() {
            let Some(&id) = self.by_serial.get(&serial) else {
                continue;
            };
            if !seen.insert(serial) {
                continue;
            }
            let view = self.world.entity_from_id(id);
            if view.try_get::<&MaterialProps>(|_| ()).is_some() {
                matter.push(serial);
            }
            left.extend(self.items_in_container(serial).unwrap_or_default());
            if view.has(MobileTag::id()) {
                let worn = self.equipped_items(serial).unwrap_or_default();
                left.extend(worn.into_iter().map(|(item, _)| item));
            }
        }
        matter.sort_unstable();
        matter
    }

    /// Everything the next [`Self::step_chemistry`] can take out of the world, sorted by serial:
    /// what burns, has no integrity left or lies in miasma, what is within reach of the heat of
    /// something that burns, and the [`TerrainMark`]s that fade. What lies in a container is not
    /// destroyed with it: it goes to the container that one lay in, or to the ground.
    #[must_use]
    pub fn perishables(&self) -> Vec<Serial> {
        let mut serials = self.matter_in_miasma();
        let mut burning = Vec::new();
        self.queries.active_chemistry.each(|(s, state)| {
            if state.ignited {
                burning.push(s.0);
            } else if state.integrity == 0 {
                serials.push(s.0);
            }
        });
        let heated = burning
            .iter()
            .filter_map(|&source| self.resolve_tile_of(source))
            .flat_map(|(facet, pos)| {
                let near = self.grid.entities_in_range(facet, pos, HEAT_REACH);
                near.into_iter().filter(move |&root| {
                    let at = self.resolve_tile_of(root);
                    at.is_some_and(|(_, at)| self.is_heated_from(facet, pos, at))
                })
            })
            .collect();
        serials.extend(self.matter_in(heated));
        serials.append(&mut burning);
        self.queries.terrain_marks.each(|(s, mark, _)| {
            if mark.decay_ticks > 0 {
                serials.push(s.0);
            }
        });
        serials.sort_unstable();
        serials.dedup();
        serials
    }

    /// Applies a physical [`StimulusKind`] deterministically using multiplicative material rules.
    /// Without a `target` it falls on all within `radius`; `Moisture` then stays on its storey and on
    /// its side of a wall.
    ///
    /// # Errors
    /// [`EcsrError::OutOfFacet`] if `at` is outside `facet`, or [`EcsrError::UnknownSerial`] if
    /// `target` names an entity not in the world.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_stimulus(
        &mut self,
        facet: Facet,
        at: Point3D,
        radius: u16,
        target: Option<Serial>,
        kind: StimulusKind,
        intensity: u16,
        tick: u64,
    ) -> Result<StimulusReport, EcsrError> {
        self.facet_entity(facet, at)?;
        let mut report = StimulusReport::default();

        if let Some(serial) = target {
            self.lookup_id(serial)?;
            let resolved = self.resolve_tile_of(serial).unwrap_or((facet, at));
            let shield = self.ancestor_shielding(serial);
            let tile_marks = self.tile_mark_field(resolved.0, resolved.1);
            if kind == StimulusKind::Electric {
                self.apply_electric_cascade(
                    resolved.0,
                    resolved.1,
                    u32::from(intensity),
                    tick,
                    &mut report,
                );
            } else {
                let effective = attenuate_by_shield(u32::from(intensity), shield);
                self.apply_stimulus_to_entity_tree(
                    serial,
                    kind,
                    effective,
                    resolved,
                    tile_marks,
                    tick,
                    &mut report,
                );
                self.apply_tile_mark_reaction(
                    resolved.0,
                    resolved.1,
                    kind,
                    u32::from(intensity),
                    tick,
                    &mut report,
                );
            }
            return Ok(report);
        }

        if kind == StimulusKind::Electric {
            let (width, height) = facet.dimensions();
            if radius == 0 {
                self.apply_electric_cascade(facet, at, u32::from(intensity), tick, &mut report);
            } else {
                // Seed every entity/puddle tile inside the initial radius, then cascade outward.
                let mut seeds = BTreeSet::new();
                seeds.insert((at.x, at.y, at.z));
                for serial in self.grid.entities_in_range(facet, at, radius) {
                    if let Some((_, pos)) = self.resolve_tile_of(serial)
                        && pos.x < width
                        && pos.y < height
                    {
                        seeds.insert((pos.x, pos.y, pos.z));
                    }
                }
                for (x, y, z) in seeds {
                    let tile = Point3D::new(x, y, z);
                    let dist = u32::from(tile.chebyshev_distance(at));
                    let local_intensity = (u32::from(intensity) * (u32::from(radius) + 1 - dist))
                        / (u32::from(radius) + 1);
                    if local_intensity > 0 {
                        self.apply_electric_cascade(
                            facet,
                            tile,
                            local_intensity,
                            tick,
                            &mut report,
                        );
                    }
                }
            }
            return Ok(report);
        }

        // Spatial non-electric stimulus: affect entities in range (and their contents).
        let entity_serials = self.grid.entities_in_range(facet, at, radius);
        let mut touched_tiles = BTreeSet::new();
        touched_tiles.insert((at.x, at.y, at.z));
        for serial in entity_serials {
            let Some((efacet, epos)) = self.resolve_tile_of(serial) else {
                continue;
            };
            if kind == StimulusKind::Moisture && !self.is_open_between(facet, at, epos) {
                continue;
            }
            touched_tiles.insert((epos.x, epos.y, epos.z));
            let dist = u32::from(epos.chebyshev_distance(at));
            let local_intensity =
                (u32::from(intensity) * (u32::from(radius) + 1 - dist)) / (u32::from(radius) + 1);
            if local_intensity == 0 {
                continue;
            }
            let marks = self.tile_mark_field(efacet, epos);
            self.apply_stimulus_to_entity_tree(
                serial,
                kind,
                local_intensity,
                (efacet, epos),
                marks,
                tick,
                &mut report,
            );
        }

        // Tile mark reactions (puddle/oil/miasma creation or thermal scorch/evaporation).
        if radius <= 4 {
            let (width, height) = facet.dimensions();
            let min_x = at.x.saturating_sub(radius);
            let max_x = at.x.saturating_add(radius).min(width.saturating_sub(1));
            let min_y = at.y.saturating_sub(radius);
            let max_y = at.y.saturating_add(radius).min(height.saturating_sub(1));
            for x in min_x..=max_x {
                for y in min_y..=max_y {
                    let tile = Point3D::new(x, y, at.z);
                    if kind == StimulusKind::Moisture && !self.is_open_between(facet, at, tile) {
                        continue;
                    }
                    let dist = u32::from(tile.chebyshev_distance(at));
                    let local_intensity = (u32::from(intensity) * (u32::from(radius) + 1 - dist))
                        / (u32::from(radius) + 1);
                    if local_intensity > 0 {
                        self.apply_tile_mark_reaction(
                            facet,
                            tile,
                            kind,
                            local_intensity,
                            tick,
                            &mut report,
                        );
                    }
                }
            }
        } else {
            for (x, y, z) in touched_tiles {
                let tile = Point3D::new(x, y, z);
                let dist = u32::from(tile.chebyshev_distance(at));
                let local_intensity = (u32::from(intensity) * (u32::from(radius) + 1 - dist))
                    / (u32::from(radius) + 1);
                if local_intensity > 0 {
                    self.apply_tile_mark_reaction(
                        facet,
                        tile,
                        kind,
                        local_intensity,
                        tick,
                        &mut report,
                    );
                }
            }
        }

        Ok(report)
    }

    /// Advances all active material entities and terrain marks by one deterministic tick.
    pub fn step_chemistry(&mut self, tick: u64) -> Result<ChemistryStepReport, EcsrError> {
        let restless = self.restless_matter();
        self.step_matter(&restless, tick)
    }

    /// [`Self::step_chemistry`] over the given `matter`, sorted by serial.
    fn step_matter(
        &mut self,
        matter: &[Serial],
        tick: u64,
    ) -> Result<ChemistryStepReport, EcsrError> {
        let mut report = ChemistryStepReport::default();

        // 1. Step each entity in deterministic Serial order.
        let mut radiant_sources: Vec<(Serial, Facet, Point3D, u32)> = Vec::new();
        let mut destroyed: Vec<Serial> = Vec::new();

        for &serial in matter {
            let Some(&id) = self.by_serial.get(&serial) else {
                continue;
            };
            let view = self.world.entity_from_id(id);
            let Some(props) = view.try_get::<&MaterialProps>(|p| *p) else {
                continue;
            };
            let Some(mut state) = view.try_get::<&MaterialState>(|s| *s) else {
                continue;
            };
            let is_player = view.has(PlayerCharacter::id());
            let original = state;
            report.entities_stepped += 1;

            let tile = self.resolve_tile_of(serial);
            let tile_marks = tile
                .map(|(f, p)| self.tile_mark_field(f, p))
                .unwrap_or_default();
            let shield = self.ancestor_shielding(serial);

            // Cooling / warming toward ambient 20 C when not ignited, or burning when ignited.
            if state.ignited {
                // Quench if soaked or submerged in a deep puddle.
                if state.wetness >= 400 || (shield < 500 && tile_marks.puddle >= 500) {
                    state.ignited = false;
                } else {
                    let eff_flam = effective_flammability(&props, &state);
                    let target_temp = (200 + eff_flam / 4).min(800) as i16;
                    if state.temperature < target_temp {
                        state.temperature = (state.temperature + 40).min(target_temp);
                    }
                    // Consume oil contamination slowly as fuel burns.
                    if state.contamination > 0 {
                        state.contamination = state.contamination.saturating_sub(25);
                    }
                    let burn_damage = (((100 + eff_flam)
                        * (1100 - u32::from(props.thermal_resistance)))
                        / 150_000)
                        .max(2) as u16;
                    let before = state.integrity;
                    state.integrity = state.integrity.saturating_sub(burn_damage);
                    report.total_integrity_lost += u32::from(before - state.integrity);

                    if let Some((facet, pos)) = tile {
                        let radiant = attenuate_by_shield(radiant_heat(eff_flam), shield);
                        if radiant > 0 {
                            radiant_sources.push((serial, facet, pos, radiant));
                        }
                    }
                }
            } else {
                if state.temperature > AMBIENT_TEMPERATURE_C {
                    let cool = ((state.temperature - AMBIENT_TEMPERATURE_C) / 8).max(1);
                    state.temperature = (state.temperature - cool).max(AMBIENT_TEMPERATURE_C);
                } else if state.temperature < AMBIENT_TEMPERATURE_C {
                    let warm = ((AMBIENT_TEMPERATURE_C - state.temperature) / 8).max(1);
                    state.temperature = (state.temperature + warm).min(AMBIENT_TEMPERATURE_C);
                }
                if state.wetness > 0 {
                    // Ambient evaporation (faster when warm).
                    let warm_bonus =
                        u16::try_from((state.temperature - 20).max(0) / 10).unwrap_or(0);
                    state.wetness = state.wetness.saturating_sub(5 + warm_bonus);
                }
            }

            // Local MiasmaResidue mark corrosion & uptake (attenuated by container shielding & salt).
            if tile_marks.miasma >= MIASMA_BITE_MIN_INTENSITY {
                let salt_shield = u32::from(tile_marks.salt_line.min(800));
                let miasma_eff = attenuate_by_shield(u32::from(tile_marks.miasma), shield)
                    * (1000 - salt_shield)
                    / 1000;
                if miasma_eff >= 100 {
                    let uptake = (miasma_eff * (20 + u32::from(props.porosity))) / 5000;
                    state.contamination = state
                        .contamination
                        .saturating_add(u16::try_from(uptake).unwrap_or(MATERIAL_SCALE_MAX))
                        .min(MATERIAL_SCALE_MAX);
                    let raw_corr = (miasma_eff
                        * (50 + u32::from(props.porosity))
                        * (1000 - u32::from(props.thermal_resistance) / 2))
                        / 30_000_000;
                    let corr = if props.porosity >= 100 {
                        raw_corr.max(1)
                    } else {
                        raw_corr
                    };
                    let before = state.integrity;
                    state.integrity = state
                        .integrity
                        .saturating_sub(u16::try_from(corr).unwrap_or(u16::MAX));
                    report.total_integrity_lost += u32::from(before - state.integrity);
                }
            }

            if state != original {
                if state.integrity == 0 {
                    state.ignited = false;
                }
                self.set_component(serial, id, SnapshotComponent::MaterialState(state));
            }
            if state.integrity == 0 && props.max_integrity > 0 && !is_player {
                destroyed.push(serial);
            }
        }

        // 2. Process radiant heat from ignited sources to same-tile & adjacent-tile entities.
        for (source_serial, facet, source_pos, radiant) in radiant_sources {
            // Scorch mark on ground under ignited source.
            if self
                .place_terrain_mark(facet, source_pos, MarkKind::Scorch, 400, tick, 0)
                .is_ok()
            {
                report.marks_created += 1;
            }
            for neighbor_serial in self.grid.entities_in_range(facet, source_pos, HEAT_REACH) {
                if neighbor_serial == source_serial {
                    continue;
                }
                let Some((efacet, epos)) = self.resolve_tile_of(neighbor_serial) else {
                    continue;
                };
                let local_heat = self.heat_at(facet, radiant, source_pos, epos);
                if local_heat == 0 {
                    continue;
                }
                let marks = self.tile_mark_field(efacet, epos);
                let mut stim_report = StimulusReport::default();
                self.apply_stimulus_to_entity_tree(
                    neighbor_serial,
                    StimulusKind::Thermal,
                    local_heat,
                    (efacet, epos),
                    marks,
                    tick,
                    &mut stim_report,
                );
                report.ignitions += stim_report.ignitions;
                report.total_integrity_lost += stim_report.total_integrity_lost;
                report.destructions += stim_report.destructions;
                report.marks_created += stim_report.marks_affected;
            }
        }

        // 3. Destroy entities that reached 0 integrity in step 1.
        for serial in destroyed {
            if self.contains(serial) {
                self.destroy_material_entity(serial, tick, &mut report);
            }
        }

        // 4. MiasmaResidue spread and transient mark decay in deterministic Serial order.
        let mut mark_serials = Vec::new();
        self.queries
            .terrain_marks
            .each(|(s, _, _)| mark_serials.push(s.0));
        mark_serials.sort_unstable();
        mark_serials.dedup();

        // Snapshot marks before spreading so spread order is strictly deterministic.
        let mut miasma_spreads: Vec<(Facet, Point3D, u16)> = Vec::new();
        let mut to_despawn: Vec<Serial> = Vec::new();

        for serial in mark_serials {
            let Some(&id) = self.by_serial.get(&serial) else {
                continue;
            };
            let view = self.world.entity_from_id(id);
            let Some(mark) = view.try_get::<&TerrainMark>(|m| *m) else {
                continue;
            };
            let pos = view.try_get::<&Position>(|p| p.0);
            let facet = self.facet_of_entity(id);

            if mark.mark_kind == MarkKind::MiasmaResidue
                && mark.intensity >= MIASMA_SPREAD_MIN_INTENSITY
                && let (Some(facet), Some(pos)) = (facet, pos)
            {
                miasma_spreads.push((facet, pos, mark.intensity));
            }

            if let Some(per_tick) = u64::from(MATERIAL_SCALE_MAX).checked_div(mark.decay_ticks) {
                let elapsed = tick.saturating_sub(mark.created_tick);
                let step_fade = u16::try_from(per_tick.max(1)).unwrap_or(1);
                let next_intensity = mark.intensity.saturating_sub(step_fade);
                if elapsed >= mark.decay_ticks || next_intensity == 0 {
                    to_despawn.push(serial);
                } else if next_intensity != mark.intensity {
                    let mut updated = mark;
                    updated.intensity = next_intensity;
                    self.set_component(serial, id, SnapshotComponent::TerrainMark(updated));
                }
            }
        }

        for (facet, pos, intensity) in miasma_spreads {
            let (width, height) = facet.dimensions();
            let child_intensity = ((u32::from(intensity) * 60) / 100) as u16;
            if child_intensity < 150 {
                continue;
            }
            for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let nx = i32::from(pos.x) + dx;
                let ny = i32::from(pos.y) + dy;
                if nx < 0 || ny < 0 || nx >= i32::from(width) || ny >= i32::from(height) {
                    continue;
                }
                let npos = Point3D::new(nx as u16, ny as u16, pos.z);
                let field = self.tile_mark_field(facet, npos);
                if field.salt_line >= 300 || field.miasma >= intensity / 2 {
                    continue;
                }
                if self
                    .place_terrain_mark(
                        facet,
                        npos,
                        MarkKind::MiasmaResidue,
                        child_intensity,
                        tick,
                        12,
                    )
                    .is_ok()
                {
                    report.marks_created += 1;
                }
            }
        }

        for serial in to_despawn {
            if self.despawn(serial).is_ok() {
                report.marks_expired += 1;
            }
        }

        Ok(report)
    }

    // ---- Internal multiplicative physics helpers ----

    /// Resolves `(facet, pos)` of a ground entity, or walks up `ContainedIn` / `EquippedBy`.
    fn resolve_tile_of(&self, mut serial: Serial) -> Option<(Facet, Point3D)> {
        for _ in 0..MAX_CONTAINMENT_DEPTH {
            let &id = self.by_serial.get(&serial)?;
            let view = self.world.entity_from_id(id);
            if let (Some(facet), Some(pos)) =
                (self.facet_of_entity(id), view.try_get::<&Position>(|p| p.0))
            {
                return Some((facet, pos));
            }
            if let Some(parent) = view.target(ContainedIn::id(), 0) {
                serial = self.serial_of(parent.id())?;
                continue;
            }
            if let Some(wearer) = view.target(EquippedBy::id(), 0) {
                serial = self.serial_of(wearer.id())?;
                continue;
            }
            return None;
        }
        None
    }

    /// Computes cumulative shielding (`0..=1000`) from `ContainedIn` ancestors' `thermal_resistance`.
    fn ancestor_shielding(&self, serial: Serial) -> u32 {
        let Some(&start_id) = self.by_serial.get(&serial) else {
            return 0;
        };
        let mut current = start_id;
        let mut transmission_num: u32 = 1000;
        for _ in 0..MAX_CONTAINMENT_DEPTH {
            let Some(parent) = self
                .world
                .entity_from_id(current)
                .target(ContainedIn::id(), 0)
            else {
                break;
            };
            transmission_num = transmission_num * self.passes(parent) / 1000;
            current = parent.id();
        }
        1000 - transmission_num
    }

    /// How much gets through `item` to whatever is inside it, in thousandths.
    fn lets_through(&self, item: Serial) -> u32 {
        self.by_serial
            .get(&item)
            .map_or(1000, |&id| self.passes(self.world.entity_from_id(id)))
    }

    /// [`Self::lets_through`] of what `view` is. All of it, if that is broken or made of nothing
    /// that chemistry knows.
    fn passes(&self, view: EntityView<'_>) -> u32 {
        let intact = view
            .try_get::<&MaterialState>(|s| s.integrity > 0)
            .unwrap_or(true);
        view.try_get::<&MaterialProps>(|p| p.thermal_resistance)
            .filter(|_| intact)
            .map_or(1000, |shield| {
                u32::from(MATERIAL_SCALE_MAX - shield.min(MATERIAL_SCALE_MAX))
            })
    }

    /// Whether heat and water get from `from` to `at`, however far: within [`HEAT_HEIGHT`], with no
    /// wall or shut door of a building between them.
    fn is_open_between(&self, facet: Facet, from: Point3D, at: Point3D) -> bool {
        from.z.abs_diff(at.z) < HEAT_HEIGHT && !self.blocks_sight(facet, from, at)
    }

    /// Whether the heat given off at `from` reaches `at`: within [`HEAT_REACH`], with nothing between
    /// them. The walls of the map take up a tile, and so more than the reach.
    fn is_heated_from(&self, facet: Facet, from: Point3D, at: Point3D) -> bool {
        from.chebyshev_distance(at) <= HEAT_REACH && self.is_open_between(facet, from, at)
    }

    /// What reaches `at` of the heat given off at `from`: all of it on the same tile, half on the
    /// next.
    fn heat_at(&self, facet: Facet, given_off: u32, from: Point3D, at: Point3D) -> u32 {
        if !self.is_heated_from(facet, from, at) {
            0
        } else if from.chebyshev_distance(at) == 0 {
            given_off
        } else {
            given_off / 2
        }
    }

    fn tile_mark_field(&self, facet: Facet, pos: Point3D) -> TileMarkField {
        let mut field = TileMarkField::default();
        for (_, mark) in self.marks_at(facet, pos) {
            match mark.mark_kind {
                MarkKind::Scorch => field.scorch = field.scorch.max(mark.intensity),
                MarkKind::Ash => field.ash = field.ash.max(mark.intensity),
                MarkKind::Puddle => field.puddle = field.puddle.max(mark.intensity),
                MarkKind::OilSlick => field.oil_slick = field.oil_slick.max(mark.intensity),
                MarkKind::SaltLine => field.salt_line = field.salt_line.max(mark.intensity),
                MarkKind::MiasmaResidue => field.miasma = field.miasma.max(mark.intensity),
            }
        }
        field
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_stimulus_to_entity_tree(
        &mut self,
        serial: Serial,
        kind: StimulusKind,
        intensity: u32,
        tile: (Facet, Point3D),
        tile_marks: TileMarkField,
        tick: u64,
        report: &mut StimulusReport,
    ) {
        if intensity == 0 {
            return;
        }
        let Some(&id) = self.by_serial.get(&serial) else {
            return;
        };
        let view = self.world.entity_from_id(id);
        if view.has(TerrainMark::id()) {
            return;
        }

        // Snapshot children before mutating in case the container breaks.
        let mut children = self.items_in_container(serial).unwrap_or_default();
        children.sort_unstable();

        let props_opt = view.try_get::<&MaterialProps>(|p| *p);
        if let Some(props) = props_opt {
            let mut state = view
                .try_get::<&MaterialState>(|s| *s)
                .unwrap_or_else(|| MaterialState::for_props(&props));
            let prev_integrity = state.integrity;

            match kind {
                StimulusKind::Thermal => {
                    let oil_amp = 1000 + (u32::from(tile_marks.oil_slick) * 800) / 1000;
                    let puddle_damp = 1000 - (u32::from(tile_marks.puddle) * 600) / 1000;
                    let eff = (intensity * oil_amp / 1000) * puddle_damp / 1000;
                    let delta_temp = (eff * (1200 - u32::from(props.thermal_resistance))) / 4000;
                    state.temperature = state
                        .temperature
                        .saturating_add(i16::try_from(delta_temp).unwrap_or(i16::MAX))
                        .min(1200);
                    let evap = (eff * (1000 - u32::from(props.porosity) / 2)) / 2000;
                    state.wetness = state
                        .wetness
                        .saturating_sub(u16::try_from(evap).unwrap_or(u16::MAX));

                    let eff_flam = effective_flammability(&props, &state);
                    let wet_factor = u32::from(MATERIAL_SCALE_MAX - state.wetness.min(1000));
                    let puddle_factor = u32::from(MATERIAL_SCALE_MAX - tile_marks.puddle.min(900));
                    let temp_pos = u32::try_from(state.temperature.max(0)).unwrap_or(0);
                    let ignition_score =
                        ((temp_pos * eff_flam * wet_factor) / 1_000_000) * puddle_factor / 1000;
                    if !state.ignited && eff_flam > 0 && ignition_score >= IGNITION_SCORE_THRESHOLD
                    {
                        state.ignited = true;
                        report.ignitions += 1;
                    }
                    // Extreme thermal shock can still damage high-heat entities directly.
                    if state.temperature > 250 {
                        let excess = u32::try_from(state.temperature - 250).unwrap_or(0);
                        let shock = (excess * (1000 - u32::from(props.thermal_resistance))) / 2500;
                        state.integrity = state
                            .integrity
                            .saturating_sub(u16::try_from(shock).unwrap_or(u16::MAX));
                    }
                }
                StimulusKind::Moisture => {
                    let absorbed = (intensity * (200 + u32::from(props.porosity))) / 1000;
                    state.wetness = state
                        .wetness
                        .saturating_add(u16::try_from(absorbed).unwrap_or(MATERIAL_SCALE_MAX))
                        .min(MATERIAL_SCALE_MAX);
                    let cool = i16::try_from((intensity * 100) / 1000).unwrap_or(i16::MAX);
                    if state.temperature > AMBIENT_TEMPERATURE_C {
                        state.temperature = (state.temperature - cool).max(AMBIENT_TEMPERATURE_C);
                    }
                    let eff_flam = effective_flammability(&props, &state);
                    let quench_threshold =
                        u16::try_from((eff_flam / 2).clamp(200, 800)).unwrap_or(400);
                    if state.wetness >= quench_threshold {
                        state.ignited = false;
                    }
                }
                StimulusKind::Electric => {
                    let eff_cond = effective_conductivity(&props, &state);
                    let tile_boost = u32::from(tile_marks.puddle) / 2;
                    let energy = (intensity * (eff_cond + tile_boost)) / 1000;
                    report.total_energy_transferred += energy;
                    let damage = (energy * (1000 + u32::from(props.brittleness))) / 15_000;
                    state.integrity = state
                        .integrity
                        .saturating_sub(u16::try_from(damage).unwrap_or(u16::MAX));
                    let joule_heat = i16::try_from(energy / 20).unwrap_or(i16::MAX);
                    state.temperature = state.temperature.saturating_add(joule_heat).min(1200);
                    let eff_flam = effective_flammability(&props, &state);
                    if !state.ignited && energy >= 400 && eff_flam >= 600 && state.wetness < 300 {
                        state.ignited = true;
                        report.ignitions += 1;
                    }
                }
                StimulusKind::Kinetic => {
                    let damage = (intensity * (200 + u32::from(props.brittleness))) / 2000;
                    state.integrity = state
                        .integrity
                        .saturating_sub(u16::try_from(damage).unwrap_or(u16::MAX));
                }
                StimulusKind::Miasma => {
                    let salt_shield = u32::from(tile_marks.salt_line.min(800));
                    let eff = (intensity * (1000 - salt_shield)) / 1000;
                    let absorbed = (eff * (20 + u32::from(props.porosity))) / 1000;
                    state.contamination = state
                        .contamination
                        .saturating_add(u16::try_from(absorbed).unwrap_or(MATERIAL_SCALE_MAX))
                        .min(MATERIAL_SCALE_MAX);
                    let corrosion = (eff
                        * (50 + u32::from(props.porosity))
                        * (1000 - u32::from(props.thermal_resistance) / 2))
                        / 20_000_000;
                    let corrosion = if eff >= 100 && props.thermal_resistance < 950 {
                        corrosion.max(1)
                    } else {
                        corrosion
                    };
                    state.integrity = state
                        .integrity
                        .saturating_sub(u16::try_from(corrosion).unwrap_or(u16::MAX));
                }
                StimulusKind::Oil => {
                    let absorbed = (intensity * (300 + u32::from(props.porosity))) / 1000;
                    state.contamination = state
                        .contamination
                        .saturating_add(u16::try_from(absorbed).unwrap_or(MATERIAL_SCALE_MAX))
                        .min(MATERIAL_SCALE_MAX);
                }
            }

            report.entities_affected += 1;
            let lost = u32::from(prev_integrity.saturating_sub(state.integrity));
            report.total_integrity_lost += lost;

            if view.try_get::<&MaterialState>(|s| *s) != Some(state) {
                if state.integrity == 0 {
                    state.ignited = false;
                }
                self.set_component(serial, id, SnapshotComponent::MaterialState(state));
            }

            // Propagate attenuated stimulus to contained items BEFORE possible container destruction.
            let child_pass = u32::from(MATERIAL_SCALE_MAX - props.thermal_resistance.min(1000));
            let child_intensity = (intensity * child_pass) / 1000;
            for child in children {
                self.apply_stimulus_to_entity_tree(
                    child,
                    kind,
                    child_intensity,
                    tile,
                    TileMarkField::default(),
                    tick,
                    report,
                );
            }

            if state.integrity == 0
                && props.max_integrity > 0
                && !self.world.entity_from_id(id).has(PlayerCharacter::id())
                && self.contains(serial)
            {
                let mut step_rep = ChemistryStepReport::default();
                self.destroy_material_entity(serial, tick, &mut step_rep);
                report.destructions += step_rep.destructions;
                report.marks_affected += step_rep.marks_created;
            }
            return;
        }

        // Entity has no MaterialProps itself (e.g. a plain container): pass unattenuated to children.
        let _ = tile;
        for child in children {
            self.apply_stimulus_to_entity_tree(
                child,
                kind,
                intensity,
                tile,
                TileMarkField::default(),
                tick,
                report,
            );
        }
    }

    fn apply_tile_mark_reaction(
        &mut self,
        facet: Facet,
        pos: Point3D,
        kind: StimulusKind,
        intensity: u32,
        tick: u64,
        report: &mut StimulusReport,
    ) {
        let field = self.tile_mark_field(facet, pos);
        match kind {
            StimulusKind::Moisture if intensity >= 150 => {
                let puddle_int = u16::try_from((intensity * 850) / 1000)
                    .unwrap_or(1000)
                    .min(1000);
                if self
                    .place_terrain_mark(facet, pos, MarkKind::Puddle, puddle_int, tick, 40)
                    .is_ok()
                {
                    report.marks_affected += 1;
                }
            }
            StimulusKind::Oil if intensity >= 150 => {
                let oil_int = u16::try_from(intensity).unwrap_or(1000).min(1000);
                if self
                    .place_terrain_mark(facet, pos, MarkKind::OilSlick, oil_int, tick, 60)
                    .is_ok()
                {
                    report.marks_affected += 1;
                }
            }
            StimulusKind::Miasma if intensity >= 150 => {
                let salt_shield = u32::from(field.salt_line.min(800));
                let miasma_int = ((intensity * (1000 - salt_shield)) / 1000) * 850 / 1000;
                if miasma_int >= 50
                    && self
                        .place_terrain_mark(
                            facet,
                            pos,
                            MarkKind::MiasmaResidue,
                            u16::try_from(miasma_int).unwrap_or(1000).min(1000),
                            tick,
                            20,
                        )
                        .is_ok()
                {
                    report.marks_affected += 1;
                }
            }
            StimulusKind::Thermal => {
                // Ignite OilSlick into a permanent Scorch mark and consume the oil slick.
                if field.oil_slick > 0 && intensity >= 150 {
                    let _ = self.scrub_terrain_marks(facet, pos, Some(MarkKind::OilSlick));
                    if self
                        .place_terrain_mark(facet, pos, MarkKind::Scorch, 800, tick, 0)
                        .is_ok()
                    {
                        report.marks_affected += 1;
                    }
                } else if intensity >= 350 && field.puddle < 300 {
                    let scorch_int = u16::try_from(intensity / 2).unwrap_or(500).min(1000);
                    if self
                        .place_terrain_mark(facet, pos, MarkKind::Scorch, scorch_int, tick, 0)
                        .is_ok()
                    {
                        report.marks_affected += 1;
                    }
                }
                if field.puddle > 0 && intensity >= 200 {
                    let evap = u16::try_from((intensity * 400) / 1000).unwrap_or(u16::MAX);
                    for (serial, mark) in self.marks_at(facet, pos) {
                        if mark.mark_kind == MarkKind::Puddle {
                            let rem = mark.intensity.saturating_sub(evap);
                            if rem == 0 {
                                let _ = self.remove_mark(serial, facet, pos);
                            } else if let Ok(id) = self.lookup_id(serial) {
                                let mut updated = mark;
                                updated.intensity = rem;
                                self.set_component(
                                    serial,
                                    id,
                                    SnapshotComponent::TerrainMark(updated),
                                );
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn apply_electric_cascade(
        &mut self,
        facet: Facet,
        origin: Point3D,
        initial_energy: u32,
        tick: u64,
        report: &mut StimulusReport,
    ) {
        let (width, height) = facet.dimensions();
        let mut visited: BTreeSet<(u16, u16)> = BTreeSet::new();
        let mut queue: VecDeque<(Point3D, u32, usize)> = VecDeque::new();
        visited.insert((origin.x, origin.y));
        queue.push_back((origin, initial_energy, 0));

        while let Some((tile, energy, hop)) = queue.pop_front() {
            if energy == 0 {
                continue;
            }
            report.electric_hops = report.electric_hops.max(hop);

            let marks = self.tile_mark_field(facet, tile);
            let serials = self.grid.entities_in_range(facet, tile, 0);
            let mut max_entity_cond: u32 = 0;

            for serial in &serials {
                if let Some(&id) = self.by_serial.get(serial) {
                    let view = self.world.entity_from_id(id);
                    if let Some(props) = view.try_get::<&MaterialProps>(|p| *p) {
                        let state = view
                            .try_get::<&MaterialState>(|s| *s)
                            .unwrap_or_else(|| MaterialState::for_props(&props));
                        max_entity_cond =
                            max_entity_cond.max(effective_conductivity(&props, &state));
                    }
                }
                self.apply_stimulus_to_entity_tree(
                    *serial,
                    StimulusKind::Electric,
                    energy,
                    (facet, tile),
                    marks,
                    tick,
                    report,
                );
            }

            let tile_conductance = u32::from(marks.puddle).max(max_entity_cond).min(1000);
            if hop >= MAX_ELECTRIC_HOPS || tile_conductance < MIN_CONDUCTIVE_TILE {
                continue;
            }
            let next_energy = (energy * tile_conductance) / 1150;
            if next_energy < MIN_ELECTRIC_ARC_ENERGY {
                continue;
            }

            // Deterministically visit 8-connected neighbors sorted by (x, y).
            for dx in -1i32..=1 {
                for dy in -1i32..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = i32::from(tile.x) + dx;
                    let ny = i32::from(tile.y) + dy;
                    if nx < 0 || ny < 0 || nx >= i32::from(width) || ny >= i32::from(height) {
                        continue;
                    }
                    let key = (nx as u16, ny as u16);
                    if visited.contains(&key) {
                        continue;
                    }
                    let npos = Point3D::new(key.0, key.1, tile.z);
                    let n_marks = self.tile_mark_field(facet, npos);
                    let n_entities = self.grid.entities_in_range(facet, npos, 0);
                    let has_material = n_entities.iter().any(|s| {
                        self.by_serial.get(s).is_some_and(|&id| {
                            self.world
                                .entity_from_id(id)
                                .try_get::<&MaterialProps>(|_| ())
                                .is_some()
                        })
                    });
                    if n_marks.puddle > 0 || has_material {
                        visited.insert(key);
                        report.total_energy_transferred += next_energy;
                        queue.push_back((npos, next_energy, hop + 1));
                    }
                }
            }
        }
    }

    fn destroy_material_entity(
        &mut self,
        serial: Serial,
        tick: u64,
        report: &mut ChemistryStepReport,
    ) {
        let Some(&id) = self.by_serial.get(&serial) else {
            return;
        };
        let view = self.world.entity_from_id(id);
        let state = view.try_get::<&MaterialState>(|s| *s).unwrap_or_default();
        let parent_container = view
            .target(ContainedIn::id(), 0)
            .and_then(|t| self.serial_of(t.id()));
        // One on a cursor is where its holder stands.
        let tile = self
            .resolve_tile_of(serial)
            .or_else(|| self.entity_tile(serial).ok());

        let carrier = match self.item_root(serial) {
            Ok(ItemRoot::Held { mobile } | ItemRoot::Worn { mobile, .. }) => Some(mobile),
            Ok(ItemRoot::Ground { .. } | ItemRoot::Nowhere) | Err(_) => None,
        };

        // Release direct contents to parent container or ground tile before despawning.
        let mut children = self.items_in_container(serial).unwrap_or_default();
        children.sort_unstable();
        for child in children {
            if let Some(parent) = parent_container {
                let _ = self.put_in_container(child, parent);
            } else if let Some((facet, pos)) = tile {
                let _ = self.place_item_on_ground(child, facet, pos);
                self.spill_as_litter(serial, child);
                if let Some(carrier) = carrier {
                    self.note_fallen_at_feet(carrier, child);
                }
            }
        }

        if let Some((facet, pos)) = tile {
            let field = self.tile_mark_field(facet, pos);
            if state.ignited || state.temperature >= 120 {
                if self
                    .place_terrain_mark(facet, pos, MarkKind::Ash, 700, tick, 0)
                    .is_ok()
                {
                    report.marks_created += 1;
                }
                if self
                    .place_terrain_mark(facet, pos, MarkKind::Scorch, 600, tick, 0)
                    .is_ok()
                {
                    report.marks_created += 1;
                }
            } else if state.contamination >= 300 {
                let kind = if field.miasma > 0 {
                    MarkKind::MiasmaResidue
                } else {
                    MarkKind::OilSlick
                };
                if self
                    .place_terrain_mark(facet, pos, kind, 650, tick, 40)
                    .is_ok()
                {
                    report.marks_created += 1;
                }
            } else if state.wetness >= 400 {
                if self
                    .place_terrain_mark(facet, pos, MarkKind::Puddle, 600, tick, 30)
                    .is_ok()
                {
                    report.marks_created += 1;
                }
            } else if self
                .place_terrain_mark(facet, pos, MarkKind::Ash, 500, tick, 0)
                .is_ok()
            {
                report.marks_created += 1;
            }
        }

        if self.despawn(serial).is_ok() {
            report.destructions += 1;
        }
    }

    pub(crate) fn prefab_is_non_item(&self, name: &str) -> bool {
        let Some(&id) = self.prefabs.get(name) else {
            return false;
        };
        let view = self.world.entity_from_id(id);
        let owned = crate::world::owned_components_for_prefab(view);
        owned.iter().any(|c| {
            !matches!(
                c.kind(),
                ComponentKind::Body
                    | ComponentKind::Hue
                    | ComponentKind::Name
                    | ComponentKind::Weight
                    | ComponentKind::MaterialProps
            )
        })
    }

    /// Ensures `serial` has its initial [`MaterialState`] when it inherits [`MaterialProps`].
    pub(crate) fn init_material_state_if_applicable(&mut self, serial: Serial, id: Entity) {
        let view = self.world.entity_from_id(id);
        if view.try_get::<&MaterialState>(|_| ()).is_some() {
            return;
        }
        if let Some(props) = view.try_get::<&MaterialProps>(|p| *p) {
            self.set_component(
                serial,
                id,
                SnapshotComponent::MaterialState(MaterialState::for_props(&props)),
            );
        }
    }

    /// The state of `id`, or that of a new item of its matter if it has none of its own yet.
    /// `None` for what is made of nothing that chemistry knows.
    pub(crate) fn state_or_whole(&self, id: Entity) -> Option<MaterialState> {
        let view = self.world.entity_from_id(id);
        view.try_get::<&MaterialState>(|state| *state)
            .or_else(|| view.try_get::<&MaterialProps>(MaterialState::for_props))
    }

    /// Gives the pile `stack` the state it has once `units` units in `state` lie among its own
    /// ([`MaterialState::mixed`]). Call it before its amount changes.
    pub(crate) fn mix_into_pile(
        &mut self,
        stack: Serial,
        stack_id: Entity,
        units: u16,
        state: Option<MaterialState>,
    ) {
        let (Some(state), Some(own)) = (state, self.state_or_whole(stack_id)) else {
            return;
        };
        let view = self.world.entity_from_id(stack_id);
        let lay = view.try_get::<&Amount>(|a| a.0).unwrap_or(1);
        let mixed = own.mixed(lay, state, units);
        if mixed != own {
            self.set_component(stack, stack_id, SnapshotComponent::MaterialState(mixed));
        }
    }

    /// Deterministic snapshot-order map of tile marks for debugging/tests.
    #[must_use]
    pub fn all_marks(&self) -> BTreeMap<Serial, (Facet, Point3D, TerrainMark)> {
        let mut out = BTreeMap::new();
        self.queries.terrain_marks.each(|(s, mark, pos)| {
            if let Some(&id) = self.by_serial.get(&s.0)
                && let Some(facet) = self.facet_of_entity(id)
            {
                out.insert(s.0, (facet, pos.0, *mark));
            }
        });
        out
    }
}

/// Effective flammability combining base flammability and absorbed contamination/oil.
#[must_use]
pub const fn effective_flammability(props: &MaterialProps, state: &MaterialState) -> u32 {
    let bonus = (state.contamination as u32 * (500 + props.porosity as u32)) / 1000;
    let sum = props.flammability as u32 + bonus;
    if sum > 2000 { 2000 } else { sum }
}

/// Effective electrical conductivity: `conductivity + wetness * porosity / 1000`.
#[must_use]
pub const fn effective_conductivity(props: &MaterialProps, state: &MaterialState) -> u32 {
    props.conductivity as u32 + (state.wetness as u32 * props.porosity as u32) / 1000
}

/// The heat that burning matter of this effective flammability gives off.
const fn radiant_heat(flammability: u32) -> u32 {
    let heat = 120 + flammability / 4;
    if heat > 450 { 450 } else { heat }
}

const fn attenuate_by_shield(intensity: u32, shield: u32) -> u32 {
    let clamped = if shield > 1000 { 1000 } else { shield };
    (intensity * (1000 - clamped)) / 1000
}

#[cfg(test)]
mod tests;
