//! Wake-on-demand and sleep-when-quiet lifecycle for buildings, plus ephemeral open-air plumes
//! (RFC-0067 §7, Emenda 1 §3).
//!
//! Intact buildings stay asleep as static map data with zero Flecs entities. When fire or smoke
//! hits a tile inside a sleeping building, only that building wakes up (preserving any prior wall
//! damage). Open windows, doors or breached exterior walls vent into short-lived [`OutdoorPlume`]
//! sinks (`ceiling_z == None`) with high dissipation, never waking neighbouring districts. Once
//! every cell returns to ambient air and stays quiet for [`SLEEP_IDLE_TICKS`], prior wall damage
//! is recorded and the live Flecs structure goes back to sleep via `DemolishStructure`.

use std::collections::BTreeMap;

use uo_ecsr::{
    AMBIENT_HEAT_MILLI_C, GameCommand, HEAT_WARNING_MILLI_C, SMOKE_WARNING_THRESHOLD, StructureCmd,
    TILE_Q, WallPortalState,
};
use uo_types::{Facet, Point3D, Serial, TileRect};

use crate::state::ShardState;
use crate::structures::wall_midpoint_tile;
use crate::structures::{compile_place, plan_footprint};

/// Consecutive quiet ticks before a woken building returns to sleep.
pub const SLEEP_IDLE_TICKS: u64 = 10;

/// Cooldown between repeated fire/smoke warning messages to the same occupant (3 s at 20 TPS).
pub const FIRE_WARNING_COOLDOWN_TICKS: u64 = 60;

/// Registry entry for a building that sleeps as static map data until fire or smoke wakes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SleepingBuilding {
    /// Document id under `data/places/`.
    pub place_id: String,
    /// Facet where the building stands.
    pub facet: Facet,
    /// North-west tile origin of the building plan.
    pub origin: Point3D,
    /// Quarter turns clockwise (`0..=3`).
    pub rotation: u8,
    /// World tile footprint computed once at registration.
    pub footprint: TileRect,
    /// Saved damage (`max_hp - hp`) per wall ordinal from earlier wakes.
    pub wall_damage: BTreeMap<usize, u32>,
}

/// Runtime tracking entry for a currently awake building.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WokenBuilding {
    pub(crate) registry_index: usize,
    pub(crate) quiet_ticks: u64,
}

/// Ephemeral open-air smoke/heat sink (`ceiling_z == None`, Emenda 1 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutdoorPlume {
    /// Facet of the exterior tile.
    pub facet: Facet,
    /// Exterior tile where smoke/heat vented.
    pub tile: Point3D,
    /// Current smoke concentration.
    pub smoke: u32,
    /// Current temperature in millidegrees Celsius.
    pub heat_milli_c: i32,
}

impl ShardState {
    /// Registers a `data/places/` building in the sleeping registry without spawning any Flecs
    /// entities.
    ///
    /// # Errors
    /// Returns a message if `place_id` is unknown, invalid, or leaves the map.
    pub(crate) fn register_sleeping_building(
        &mut self,
        place_id: &str,
        facet: Facet,
        origin: Point3D,
        rotation: u8,
    ) -> Result<usize, String> {
        let plan = compile_place(place_id)?;
        let footprint = plan_footprint(&plan, origin, rotation)?;
        let (width, height) = facet.dimensions();
        if footprint.max_x >= width || footprint.max_y >= height {
            return Err(format!(
                "building `{place_id}` at ({}, {}) on {facet:?} leaves the map",
                origin.x, origin.y
            ));
        }
        let idx = self.sleeping_buildings.len();
        self.sleeping_buildings.push(SleepingBuilding {
            place_id: place_id.to_string(),
            facet,
            origin,
            rotation,
            footprint,
            wall_damage: BTreeMap::new(),
        });
        Ok(idx)
    }

    /// Injects smoke/heat at `at` on `facet`. If a sleeping building covers `at`, wakes only that
    /// building (restoring any prior wall damage) and injects into the matching cell.
    ///
    /// # Errors
    /// Returns a message if compiling the sleeping building or raising it fails.
    pub(crate) fn inject_fire_at(
        &mut self,
        facet: Facet,
        at: Point3D,
        smoke_delta: u32,
        heat_delta_milli_c: i32,
    ) -> Result<Option<Serial>, String> {
        let point = TileRect::new(at.x, at.y, at.x, at.y);
        let live_serial = self
            .world
            .structure_footprints_in_rect(facet, point)
            .into_iter()
            .next()
            .map(|(serial, _)| serial);

        let structure_serial = if let Some(serial) = live_serial {
            serial
        } else {
            let Some(reg_idx) = self
                .sleeping_buildings
                .iter()
                .position(|b| b.facet == facet && b.footprint.contains(at.x, at.y))
            else {
                return Ok(None);
            };
            let entry = self.sleeping_buildings[reg_idx].clone();
            let mut plan = compile_place(&entry.place_id)?;
            let mut rebreak_ordinals = Vec::new();
            for (&wall_idx, &dmg) in &entry.wall_damage {
                if let Some(planned) = plan.walls.get_mut(wall_idx) {
                    if dmg >= planned.wall.max_hp {
                        planned.wall.hp = 1;
                        rebreak_ordinals.push(wall_idx);
                    } else if dmg > 0 {
                        planned.wall.hp = planned.wall.max_hp - dmg;
                    }
                }
            }
            let serial = self
                .apply_command(GameCommand::Structure(StructureCmd::RaiseStructure {
                    facet: entry.facet,
                    origin: entry.origin,
                    rotation: entry.rotation,
                    plan,
                }))
                .map_err(|err| format!("failed to wake `{}`: {err:?}", entry.place_id))?
                .ok_or_else(|| format!("waking `{}` returned no serial", entry.place_id))?;
            if !rebreak_ordinals.is_empty()
                && let Some(structure) = self.world.structure(serial)
            {
                for ord in rebreak_ordinals {
                    if let Some(wall) = structure.walls.get(ord) {
                        let _ =
                            self.apply_command(GameCommand::Structure(StructureCmd::StrikeWall {
                                wall: wall.serial,
                                damage: 1,
                            }));
                    }
                }
            }
            self.woken_buildings.insert(
                serial,
                WokenBuilding {
                    registry_index: reg_idx,
                    quiet_ticks: 0,
                },
            );
            serial
        };

        let Some(structure) = self.world.structure(structure_serial) else {
            return Ok(Some(structure_serial));
        };
        let cell = structure
            .cells
            .iter()
            .find(|c| {
                let min_x = u16::try_from(c.cell.min_q[0].div_euclid(TILE_Q)).unwrap_or(0);
                let min_y = u16::try_from(c.cell.min_q[1].div_euclid(TILE_Q)).unwrap_or(0);
                let max_x =
                    u16::try_from((c.cell.max_q[0] - 1).div_euclid(TILE_Q)).unwrap_or(min_x);
                let max_y =
                    u16::try_from((c.cell.max_q[1] - 1).div_euclid(TILE_Q)).unwrap_or(min_y);
                let floor_z = i32::from(structure.root.origin.z) + c.cell.floor_z_mm / 100;
                (min_x..=max_x).contains(&at.x)
                    && (min_y..=max_y).contains(&at.y)
                    && i32::from(at.z) >= floor_z - 2
                    && i32::from(at.z) < floor_z + 20
            })
            .or_else(|| structure.cells.first())
            .map(|c| c.serial);
        if let Some(cell) = cell {
            let _ =
                self.apply_command(GameCommand::Structure(StructureCmd::InjectCellAtmosphere {
                    cell,
                    smoke_delta,
                    heat_delta_milli_c,
                }));
        }
        Ok(Some(structure_serial))
    }

    /// Warns occupants standing in smoky or superheated cells so they have time to flee before
    /// hazard damage escalates (RFC-0067 Cycle 22).
    pub(crate) async fn tick_fire_warnings(&mut self) {
        if !self.world.has_active_atmosphere() {
            if !self.fire_warned_at.is_empty() {
                self.fire_warned_at.clear();
            }
            return;
        }
        let structures = self.world.structures_with_active_atmosphere();
        let mut to_warn = Vec::new();
        for s_serial in structures {
            let Some(structure) = self.world.structure(s_serial) else {
                continue;
            };
            for cell in &structure.cells {
                if cell.atmosphere.smoke < SMOKE_WARNING_THRESHOLD
                    && cell.atmosphere.heat_milli_c < HEAT_WARNING_MILLI_C
                {
                    continue;
                }
                for mobile in self.world.mobiles_in_cell(cell.serial) {
                    let due = self.fire_warned_at.get(&mobile).is_none_or(|&last| {
                        self.tick.saturating_sub(last) >= FIRE_WARNING_COOLDOWN_TICKS
                    });
                    if due {
                        self.fire_warned_at.insert(mobile, self.tick);
                        to_warn.push(mobile);
                    }
                }
            }
        }
        for mobile in to_warn {
            self.tell_mobile(mobile, "Fumaça e calor tomam o cômodo! Saia do prédio!")
                .await;
        }
    }

    /// Vents open/breached exterior walls into ephemeral [`OutdoorPlume`] sinks, decays active
    /// plumes, and puts quiet woken buildings back to sleep (preserving wall damage).
    pub(crate) fn tick_wake_sleep(&mut self) {
        // 1. Decay existing outdoor plumes rapidly (high open-air dissipation).
        self.outdoor_plumes.retain(|_, plume| {
            plume.smoke = (plume.smoke * 3 / 4).saturating_sub(10);
            let diff = plume.heat_milli_c - AMBIENT_HEAT_MILLI_C;
            if diff > 0 {
                let drop = (diff / 4).max(5_000).min(diff);
                plume.heat_milli_c -= drop;
            } else {
                plume.heat_milli_c = AMBIENT_HEAT_MILLI_C;
            }
            plume.smoke > 0 || plume.heat_milli_c > AMBIENT_HEAT_MILLI_C
        });

        if self.woken_buildings.is_empty() {
            return;
        }

        // 2. Vent woken buildings' breached/open exterior walls into outdoor plumes and track quietness.
        let mut to_sleep = Vec::new();
        let keys: Vec<Serial> = self.woken_buildings.keys().copied().collect();
        for serial in keys {
            let Some(structure) = self.world.structure(serial) else {
                self.woken_buildings.remove(&serial);
                continue;
            };
            let mut all_quiet = true;
            for cell in &structure.cells {
                if !cell.atmosphere.is_ambient() {
                    all_quiet = false;
                }
            }

            if !all_quiet {
                // Vent smoke/heat from cells bounded by open or breached exterior walls.
                let cell_atmo: BTreeMap<Serial, _> = structure
                    .cells
                    .iter()
                    .map(|c| (c.serial, c.atmosphere))
                    .collect();
                for wall in &structure.walls {
                    if wall.cells.len() != 1 {
                        continue;
                    }
                    let open_to_air = wall.wall.hp == 0
                        || structure.portals.iter().any(|p| {
                            p.wall == wall.serial
                                && matches!(
                                    p.portal.state,
                                    WallPortalState::Open | WallPortalState::Destroyed
                                )
                        });
                    if !open_to_air {
                        continue;
                    }
                    let Some(&atmo) = cell_atmo.get(&wall.cells[0]) else {
                        continue;
                    };
                    let smoke_vent = if atmo.smoke > 0 {
                        (atmo.smoke / 5).max(1)
                    } else {
                        0
                    };
                    let heat_excess = atmo.heat_milli_c.saturating_sub(AMBIENT_HEAT_MILLI_C);
                    let heat_vent = if heat_excess > 0 {
                        (heat_excess / 5).max(1)
                    } else {
                        0
                    };
                    if smoke_vent == 0 && heat_vent == 0 {
                        continue;
                    }
                    let Some((wx, wy)) = wall_midpoint_tile(&wall.wall) else {
                        continue;
                    };
                    let z = structure.root.origin.z;
                    let key = (structure.facet, wx, wy, z);
                    let plume = self.outdoor_plumes.entry(key).or_insert(OutdoorPlume {
                        facet: structure.facet,
                        tile: Point3D::new(wx, wy, z),
                        smoke: 0,
                        heat_milli_c: AMBIENT_HEAT_MILLI_C,
                    });
                    plume.smoke = plume.smoke.saturating_add(smoke_vent);
                    plume.heat_milli_c = plume.heat_milli_c.saturating_add(heat_vent);
                }
            }

            let pending_collapse = self.pending_collapses.iter().any(|p| p.structure == serial);
            if let Some(woken) = self.woken_buildings.get_mut(&serial) {
                if all_quiet && !pending_collapse {
                    woken.quiet_ticks = woken.quiet_ticks.saturating_add(1);
                    if woken.quiet_ticks >= SLEEP_IDLE_TICKS {
                        to_sleep.push((serial, woken.registry_index));
                    }
                } else {
                    woken.quiet_ticks = 0;
                }
            }
        }

        // 3. Save wall damage and demolish quiet woken buildings back into sleep.
        for (serial, reg_idx) in to_sleep {
            if let Some(structure) = self.world.structure(serial) {
                let mut damage = BTreeMap::new();
                for (ord, wall) in structure.walls.iter().enumerate() {
                    if wall.wall.hp < wall.wall.max_hp {
                        damage.insert(ord, wall.wall.max_hp - wall.wall.hp);
                    }
                }
                if let Some(entry) = self.sleeping_buildings.get_mut(reg_idx) {
                    entry.wall_damage = damage;
                }
            }
            if self
                .apply_command(GameCommand::Structure(StructureCmd::DemolishStructure {
                    structure: serial,
                }))
                .is_ok()
            {
                self.woken_buildings.remove(&serial);
            }
        }
    }
}
