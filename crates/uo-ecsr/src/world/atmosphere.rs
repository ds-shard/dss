//! Smoke, heat and fire in the rooms of a building (RFC-0065 §4): injecting them, spreading them
//! through portals and walls, settling back to ambient air, and flammable walls catching fire.

use std::collections::{BTreeMap, BTreeSet};

use super::structures::{area_dm2, refused};
use super::*;
use crate::components::{
    AMBIENT_HEAT_MILLI_C, CellAtmosphere, Enclosure, IGNITION_HEAT_MILLI_C, PartOfStructure,
    SpaceCell, Structure,
};

/// How far air moves through a clear hole in one step of [`Structure::spread_gas`], in decimetres.
const DRAUGHT_DM: u64 = 5;
/// Lower bound on simulated room temperature (`-50.000 °C`).
const MIN_HEAT_MILLI_C: i32 = -50_000;
/// Upper bound on simulated room temperature (`1_000.000 °C`).
const MAX_HEAT_MILLI_C: i32 = 1_000_000;
/// Temperature cap reached by self-sustaining wall combustion (`600.000 °C`).
const FIRE_HEAT_CAP_MILLI_C: i32 = 600_000;
/// The fewest steps a whole wall takes to burn through, however hot it is: 5 s, for whoever is
/// inside to flee (RFC-0067, cycle 22).
const BURNS_FOR: u32 = 100;

impl EcsrWorld {
    /// Whether any room currently holds active smoke or non-ambient heat.
    #[must_use]
    pub fn has_active_atmosphere(&self) -> bool {
        self.queries.active_atmospheres.is_true()
    }

    /// The rooms that hold smoke or heat, by serial, and how much.
    #[must_use]
    pub fn active_atmospheres(&self) -> Vec<(Serial, CellAtmosphere)> {
        let mut cells = Vec::new();
        self.queries.active_atmospheres.each(|it| cells.push(it.0));
        cells.sort_unstable();
        let air = |cell| {
            let view = self.world.entity_from_id(self.lookup_id(cell).ok()?);
            Some((cell, view.try_get::<&CellAtmosphere>(|it| *it)?))
        };
        cells.into_iter().filter_map(air).collect()
    }

    /// Sorted serials of buildings that currently hold at least one active [`CellAtmosphere`].
    #[must_use]
    pub fn structures_with_active_atmosphere(&self) -> Vec<Serial> {
        let mut active = Vec::new();
        self.queries
            .active_atmospheres
            .each(|serial| active.push(serial.0));
        active.sort_unstable();
        let mut buildings = BTreeSet::new();
        for serial in active {
            let Ok(id) = self.lookup_id(serial) else {
                continue;
            };
            let view = self.world.entity_from_id(id);
            let building = view.target(PartOfStructure::id(), 0).map(|it| it.id());
            buildings.extend(building.and_then(|building| self.serial_of(building)));
        }
        buildings.into_iter().collect()
    }

    /// Injects `smoke_delta` and `heat_delta_milli_c` into the [`SpaceCell`] `cell`, attaching
    /// [`CellAtmosphere`] when the result departs from clear ambient air and removing it if it
    /// returns to ambient.
    ///
    /// # Errors
    /// [`EcsrError::Structure`] when `cell` is no room of a building.
    pub fn inject_cell_atmosphere(
        &mut self,
        cell: Serial,
        smoke_delta: u32,
        heat_delta_milli_c: i32,
    ) -> Result<(), EcsrError> {
        let id = self.lookup_id(cell)?;
        let view = self.world.entity_from_id(id);
        if !view.has(SpaceCell::id()) {
            return Err(refused(format!("{cell:?} is no room")));
        }
        let has_comp = view.has(CellAtmosphere::id());
        let prev = view
            .try_get::<&CellAtmosphere>(|it| *it)
            .unwrap_or_default();
        let next = CellAtmosphere {
            smoke: prev.smoke.saturating_add(smoke_delta),
            heat_milli_c: prev
                .heat_milli_c
                .saturating_add(heat_delta_milli_c)
                .clamp(MIN_HEAT_MILLI_C, MAX_HEAT_MILLI_C),
        };
        if next.is_ambient() {
            if has_comp {
                self.remove_component(cell, id, ComponentKind::CellAtmosphere);
            }
        } else {
            self.set_component(cell, id, SnapshotComponent::CellAtmosphere(next));
        }
        Ok(())
    }

    /// Advances one deterministic step of smoke diffusion (`spread_gas`), thermal conduction
    /// (`spread_heat`), passive settling/cooling, and flammable wall ignition across every
    /// building that currently has an active [`CellAtmosphere`]. Idle buildings are never touched.
    ///
    /// # Errors
    /// [`EcsrError::Structure`] when no room has active smoke or heat.
    pub fn step_structure_atmosphere(&mut self) -> Result<(), EcsrError> {
        let buildings = self.structures_with_active_atmosphere();
        if buildings.is_empty() {
            return Err(refused("no room has active smoke or heat".to_owned()));
        }

        for building_serial in buildings {
            let Some(building) = self.structure(building_serial) else {
                continue;
            };
            let mut smoke: BTreeMap<Serial, u64> = building
                .cells
                .iter()
                .map(|c| (c.serial, u64::from(c.atmosphere.smoke)))
                .collect();
            let mut heat: BTreeMap<Serial, i32> = building
                .cells
                .iter()
                .map(|c| (c.serial, c.atmosphere.heat_milli_c))
                .collect();

            building.spread_gas(&mut smoke);
            building.spread_heat(&mut heat);

            // Gentle indoor settling and radiative cooling toward ambient so extinguished rooms
            // cleanly return to ambient and detach `CellAtmosphere`.
            for val in smoke.values_mut() {
                *val = val.saturating_sub(1);
            }
            for temp in heat.values_mut() {
                let diff = *temp - AMBIENT_HEAT_MILLI_C;
                if diff > 0 {
                    let drop = (diff / 50).max(250).min(diff);
                    *temp -= drop;
                } else if diff < 0 {
                    let rise = ((-diff) / 50).max(250).min(-diff);
                    *temp += rise;
                }
            }

            // Flammability ignition & fire damage on standing walls in deterministic serial order.
            for wall in &building.walls {
                if wall.wall.flammability == 0 || wall.wall.hp == 0 {
                    continue;
                }
                let max_heat = wall
                    .cells
                    .iter()
                    .filter_map(|c| heat.get(c).copied())
                    .max()
                    .unwrap_or(AMBIENT_HEAT_MILLI_C);
                if max_heat < IGNITION_HEAT_MILLI_C {
                    continue;
                }
                let excess_c =
                    u32::try_from((max_heat - IGNITION_HEAT_MILLI_C) / 1_000).unwrap_or(u32::MAX);
                let blaze = u32::try_from(
                    u64::from(excess_c.max(1)) * u64::from(wall.wall.flammability) / 1_000,
                )
                .unwrap_or(u32::MAX)
                .max(1);
                let damage = blaze.min(wall.wall.max_hp.div_ceil(BURNS_FOR));
                let _ = self.strike_wall(wall.serial, damage)?;
                let smoke_feed = u64::from(damage).saturating_mul(4);
                let heat_feed = i32::try_from(blaze)
                    .unwrap_or(i32::MAX)
                    .saturating_mul(2_000);
                for &cell_serial in &wall.cells {
                    if let Some(s) = smoke.get_mut(&cell_serial) {
                        *s = s.saturating_add(smoke_feed);
                    }
                    if let Some(t) = heat.get_mut(&cell_serial) {
                        *t = t.saturating_add(heat_feed).min(FIRE_HEAT_CAP_MILLI_C);
                    }
                }
            }

            for cell in &building.cells {
                let next = CellAtmosphere {
                    smoke: u32::try_from(smoke.get(&cell.serial).copied().unwrap_or(0))
                        .unwrap_or(u32::MAX),
                    heat_milli_c: heat
                        .get(&cell.serial)
                        .copied()
                        .unwrap_or(AMBIENT_HEAT_MILLI_C)
                        .clamp(MIN_HEAT_MILLI_C, MAX_HEAT_MILLI_C),
                };
                let id = self.lookup_id(cell.serial)?;
                let has_comp = self.world.entity_from_id(id).has(CellAtmosphere::id());
                if next.is_ambient() {
                    if has_comp {
                        self.remove_component(cell.serial, id, ComponentKind::CellAtmosphere);
                    }
                } else if !has_comp || next != cell.atmosphere {
                    self.set_component(cell.serial, id, SnapshotComponent::CellAtmosphere(next));
                }
            }
        }
        Ok(())
    }
}
impl Structure {
    /// Smoke or gas goes one step on through whatever lets it: `amount` holds how much there is in
    /// each cell, in any unit. Between two rooms none is lost; what goes outside, or to a yard, is
    /// gone.
    ///
    /// The ways are taken one after another in the order of [`Self::portals`] and then
    /// [`Self::walls`], so the same building always gives the same numbers.
    pub fn spread_gas(&self, amount: &mut BTreeMap<Serial, u64>) {
        let volumes: BTreeMap<_, _> = self
            .cells
            .iter()
            .filter(|it| it.cell.enclosure != Enclosure::Outdoor)
            .map(|it| (it.serial, u64::from(it.cell.volume_dm3.max(1))))
            .collect();
        for link in self.links() {
            let [a, b] = link
                .cells
                .map(|it| it.and_then(|it| Some((it, *volumes.get(&it)?))));
            let air = link.area * DRAUGHT_DM * u64::from(link.through.gas) / 1_000;
            // At most half of the smaller room: two rooms even out and never change places.
            let smaller = [a, b].into_iter().flatten().map(|(_, volume)| volume).min();
            let air = air.min(smaller.unwrap_or_default() / 2);
            let mut leaves = |it: Option<(Serial, u64)>| {
                let Some((cell, volume)) = it else { return 0 };
                let here = amount.entry(cell).or_default();
                let gone = u128::from(*here) * u128::from(air) / u128::from(volume);
                // Under half of what there is.
                let gone = u64::try_from(gone).unwrap_or(*here);
                *here -= gone;
                gone
            };
            let (from_a, from_b) = (leaves(a), leaves(b));
            for (cell, comes) in [(a, from_b), (b, from_a)] {
                if let Some((cell, _)) = cell {
                    let here = amount.entry(cell).or_default();
                    *here = here.saturating_add(comes);
                }
            }
        }
        // A SemiOpen cell (such as a porch) also vents directly to outside across any unwalled
        // stretch of its perimeter.
        for cell in &self.cells {
            if cell.cell.enclosure != Enclosure::SemiOpen {
                continue;
            }
            let open_q = self.unwalled_perimeter_q(cell);
            if open_q == 0 {
                continue;
            }
            let Some(&volume) = volumes.get(&cell.serial) else {
                continue;
            };
            let area = area_dm2(open_q, u64::from(cell.cell.clear_height_mm));
            let air = (area * DRAUGHT_DM).min(volume / 2);
            let here = amount.entry(cell.serial).or_default();
            let gone = u128::from(*here) * u128::from(air) / u128::from(volume);
            let gone = u64::try_from(gone).unwrap_or(*here);
            *here -= gone;
        }
    }

    /// One step of thermal conduction between rooms and outside, in millidegrees Celsius,
    /// weighted by each link's `through.heat` per mille and area. Whole numbers only, deterministic
    /// link order matching [`Self::spread_gas`].
    pub fn spread_heat(&self, heat_milli_c: &mut BTreeMap<Serial, i32>) {
        let volumes: BTreeMap<_, _> = self
            .cells
            .iter()
            .filter(|it| it.cell.enclosure != Enclosure::Outdoor)
            .map(|it| (it.serial, u64::from(it.cell.volume_dm3.max(1))))
            .collect();
        for link in self.links() {
            let [a, b] = link
                .cells
                .map(|it| it.and_then(|it| Some((it, *volumes.get(&it)?))));
            let cond = link.area * DRAUGHT_DM * u64::from(link.through.heat) / 1_000;
            if cond == 0 {
                continue;
            }
            match (a, b) {
                (Some((ca, va)), Some((cb, vb))) => {
                    let ta = *heat_milli_c.entry(ca).or_insert(AMBIENT_HEAT_MILLI_C);
                    let tb = *heat_milli_c.entry(cb).or_insert(AMBIENT_HEAT_MILLI_C);
                    let diff = i64::from(ta) - i64::from(tb);
                    if diff == 0 {
                        continue;
                    }
                    let smaller = va.min(vb).max(1);
                    let flow = cond.min(smaller / 4);
                    let delta =
                        i32::try_from(i128::from(diff) * i128::from(flow) / i128::from(smaller))
                            .unwrap_or(0);
                    *heat_milli_c.entry(ca).or_insert(AMBIENT_HEAT_MILLI_C) -= delta;
                    *heat_milli_c.entry(cb).or_insert(AMBIENT_HEAT_MILLI_C) += delta;
                }
                (Some((cell, vol)), None) | (None, Some((cell, vol))) => {
                    let t = *heat_milli_c.entry(cell).or_insert(AMBIENT_HEAT_MILLI_C);
                    let diff = i64::from(t) - i64::from(AMBIENT_HEAT_MILLI_C);
                    if diff == 0 {
                        continue;
                    }
                    let flow = cond.min(vol / 4);
                    let delta =
                        i32::try_from(i128::from(diff) * i128::from(flow) / i128::from(vol))
                            .unwrap_or(0);
                    *heat_milli_c.entry(cell).or_insert(AMBIENT_HEAT_MILLI_C) -= delta;
                }
                (None, None) => {}
            }
        }
        for cell in &self.cells {
            if cell.cell.enclosure != Enclosure::SemiOpen {
                continue;
            }
            let open_q = self.unwalled_perimeter_q(cell);
            if open_q == 0 {
                continue;
            }
            let Some(&vol) = volumes.get(&cell.serial) else {
                continue;
            };
            let area = area_dm2(open_q, u64::from(cell.cell.clear_height_mm));
            let flow = (area * DRAUGHT_DM).min(vol / 4);
            let t = *heat_milli_c
                .entry(cell.serial)
                .or_insert(AMBIENT_HEAT_MILLI_C);
            let diff = i64::from(t) - i64::from(AMBIENT_HEAT_MILLI_C);
            let delta =
                i32::try_from(i128::from(diff) * i128::from(flow) / i128::from(vol)).unwrap_or(0);
            *heat_milli_c
                .entry(cell.serial)
                .or_insert(AMBIENT_HEAT_MILLI_C) -= delta;
        }
    }
}
