//! Unified blast damage and top-down structural collapse (RFC-0067 §7, Emenda 1 §2).
//!
//! Explosions strike every intact wall within range using pure integer linear attenuation. When
//! a load-bearing wall breaks and leaves upper-storey walls (or bridge decks/cave arches using the
//! same Flecs `Supports` graph) with no intact support below them, a short warning is issued and
//! a [`PendingCollapse`] brings the unsupported section down top-down, leaving `WallRubble`,
//! damaging adjacent walls with debris, and dropping mobiles standing in affected upper cells.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use uo_ecsr::{BoundarySegment, GameCommand, StructureCmd, TILE_Q};
use uo_types::{Facet, Point3D, Serial, TileRect};

use crate::state::ShardState;

/// Warning delay between losing support and top-down collapse (1 s at 20 TPS).
pub const COLLAPSE_WARNING_TICKS: u64 = 20;
/// Secondary damage dealt by falling debris to adjacent intact walls.
pub const DEBRIS_DAMAGE: u32 = 200;
/// Fall damage per storey dropped when an upper cell collapses beneath a mobile.
pub const FALL_DAMAGE_PER_STOREY: u16 = 15;
/// Rubble item type placed where a wall collapses (shared with `breaches.rs`).
const RUBBLE_ITEM_TYPE: &str = "WallRubble";
/// Vertical reach (in UO Z) around a blast center that catches walls on the same level.
const BLAST_Z_BELOW: i32 = 15;
const BLAST_Z_ABOVE: i32 = 15;

/// Deterministic integer linear attenuation for blast damage (`0` outside `radius`).
#[must_use]
pub fn blast_damage_at(base_damage: u32, dist: u16, radius: u16) -> u32 {
    if dist > radius {
        return 0;
    }
    let span = u32::from(radius) + 1;
    let weight = span - u32::from(dist);
    base_damage.saturating_mul(weight) / span
}

/// Summary returned by [`crate::HeadlessShard::detonate_bomb`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlastReport {
    /// Number of intact walls struck by the blast.
    pub walls_hit: usize,
    /// Number of walls brought to `0` HP by the blast.
    pub walls_broken: usize,
    /// Number of upper-storey walls queued for top-down collapse.
    pub collapses_scheduled: usize,
}

/// Queued top-down structural collapse waiting for its warning window to elapse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingCollapse {
    pub(crate) due_tick: u64,
    pub(crate) facet: Facet,
    pub(crate) structure: Serial,
    pub(crate) origin: Point3D,
    /// Unsupported wall serials ordered top-down (highest `level` first, then `Serial`).
    pub(crate) walls_top_down: Vec<Serial>,
}

/// Midpoint world tile `(wx, wy)` of a placed [`BoundarySegment`].
pub(crate) fn wall_midpoint_tile(seg: &BoundarySegment) -> Option<(u16, u16)> {
    let mx_q = (i64::from(seg.p0_q[0]) + i64::from(seg.p1_q[0])) / 2;
    let my_q = (i64::from(seg.p0_q[1]) + i64::from(seg.p1_q[1])) / 2;
    let wx = u16::try_from(mx_q.div_euclid(i64::from(TILE_Q))).ok()?;
    let wy = u16::try_from(my_q.div_euclid(i64::from(TILE_Q))).ok()?;
    Some((wx, wy))
}

fn wall_z(origin: Point3D, level: i16) -> i32 {
    i32::from(origin.z) + i32::from(level) * i32::from(uo_data::rafdonia::STOREY)
}

impl ShardState {
    /// Detonates a blast at `center` on `facet`, damaging every intact wall within Chebyshev
    /// distance `radius` and scheduling top-down collapse for any unsupported upper walls.
    pub(crate) async fn detonate_bomb(
        &mut self,
        facet: Facet,
        center: Point3D,
        radius: u16,
        base_damage: u32,
    ) -> BlastReport {
        let mut report = BlastReport::default();
        if base_damage == 0 {
            return report;
        }
        let (width, height) = facet.dimensions();
        let min_x = center.x.saturating_sub(radius);
        let min_y = center.y.saturating_sub(radius);
        let max_x = center.x.saturating_add(radius).min(width.saturating_sub(1));
        let max_y = center
            .y
            .saturating_add(radius)
            .min(height.saturating_sub(1));
        let rect = TileRect::new(min_x, min_y, max_x, max_y);

        let structure_serials = self.world.structure_footprints_in_rect(facet, rect);
        let mut hits: Vec<(Serial, Serial, Point3D, u32)> = Vec::new();
        for (s_serial, _) in structure_serials {
            let Some(structure) = self.world.structure(s_serial) else {
                continue;
            };
            let origin = structure.root.origin;
            for wall in &structure.walls {
                if wall.wall.hp == 0 {
                    continue;
                }
                let Some((wx, wy)) = wall_midpoint_tile(&wall.wall) else {
                    continue;
                };
                let dist = wx.abs_diff(center.x).max(wy.abs_diff(center.y));
                let dz = wall_z(origin, wall.wall.level) - i32::from(center.z);
                if dist > radius || !(-BLAST_Z_BELOW..=BLAST_Z_ABOVE).contains(&dz) {
                    continue;
                }
                let damage = blast_damage_at(base_damage, dist, radius);
                if damage > 0 {
                    hits.push((wall.serial, s_serial, origin, damage));
                }
            }
        }
        hits.sort_unstable_by_key(|&(wall, ..)| wall);

        let mut broken_by_structure: BTreeMap<Serial, (Point3D, Vec<Serial>)> = BTreeMap::new();
        for (wall, s_serial, origin, damage) in hits {
            if self
                .apply_command(GameCommand::Structure(StructureCmd::StrikeWall {
                    wall,
                    damage,
                }))
                .is_err()
            {
                continue;
            }
            report.walls_hit += 1;
            let now_broken = self.world.structure(s_serial).is_some_and(|s| {
                s.walls
                    .iter()
                    .find(|w| w.serial == wall)
                    .is_some_and(|w| w.wall.hp == 0 && w.wall.load_bearing)
            });
            if now_broken {
                report.walls_broken += 1;
                broken_by_structure
                    .entry(s_serial)
                    .or_insert_with(|| (origin, Vec::new()))
                    .1
                    .push(wall);
            }
        }

        for (s_serial, (origin, broken_walls)) in broken_by_structure {
            report.collapses_scheduled += self
                .schedule_collapses_for_broken_walls(
                    facet,
                    s_serial,
                    origin,
                    &broken_walls,
                    center,
                    radius.saturating_add(6),
                )
                .await;
        }

        report
    }

    /// Schedules top-down collapses for walls that lost all load-bearing support due to
    /// `broken_walls`, skipping any wall already queued in [`ShardState::pending_collapses`].
    pub(crate) async fn schedule_collapses_for_broken_walls(
        &mut self,
        facet: Facet,
        s_serial: Serial,
        origin: Point3D,
        broken_walls: &[Serial],
        warn_center: Point3D,
        warn_radius: u16,
    ) -> usize {
        let already_queued: BTreeSet<Serial> = self
            .pending_collapses
            .iter()
            .filter(|p| p.structure == s_serial)
            .flat_map(|p| p.walls_top_down.iter().copied())
            .collect();
        let unsupported: Vec<Serial> = self
            .collect_unsupported_walls(s_serial, broken_walls)
            .into_iter()
            .filter(|w| !already_queued.contains(w))
            .collect();
        if unsupported.is_empty() {
            return 0;
        }
        let count = unsupported.len();
        self.pending_collapses.push(PendingCollapse {
            due_tick: self.tick.saturating_add(COLLAPSE_WARNING_TICKS),
            facet,
            structure: s_serial,
            origin,
            walls_top_down: unsupported,
        });
        for player in self.world.mobiles_in_range(facet, warn_center, warn_radius) {
            self.tell_mobile(player, "A estrutura estala acima de você!")
                .await;
        }
        count
    }

    /// Checks active or woken buildings for load-bearing walls burned down to `0` HP whose
    /// supported upper walls are still intact, scheduling top-down collapse (RFC-0067 Cycle 22).
    pub(crate) async fn tick_fire_collapses(&mut self) {
        if !self.world.has_active_atmosphere() && self.woken_buildings.is_empty() {
            return;
        }
        let mut active: BTreeSet<Serial> = self
            .world
            .structures_with_active_atmosphere()
            .into_iter()
            .collect();
        active.extend(self.woken_buildings.keys().copied());

        for s_serial in active {
            let already_queued: BTreeSet<Serial> = self
                .pending_collapses
                .iter()
                .filter(|p| p.structure == s_serial)
                .flat_map(|p| p.walls_top_down.iter().copied())
                .collect();
            let Some(structure) = self.world.structure(s_serial) else {
                continue;
            };
            let facet = structure.facet;
            let origin = structure.root.origin;
            let intact: BTreeSet<Serial> = structure
                .walls
                .iter()
                .filter(|w| w.wall.hp > 0)
                .map(|w| w.serial)
                .collect();
            let broken_walls: Vec<Serial> = structure
                .walls
                .iter()
                .filter(|w| w.wall.load_bearing && w.wall.hp == 0)
                .filter(|w| {
                    self.world
                        .supported_walls(w.serial)
                        .into_iter()
                        .any(|u| intact.contains(&u) && !already_queued.contains(&u))
                })
                .map(|w| w.serial)
                .collect();
            if !broken_walls.is_empty() {
                self.schedule_collapses_for_broken_walls(
                    facet,
                    s_serial,
                    origin,
                    &broken_walls,
                    origin,
                    16,
                )
                .await;
            }
        }
    }

    /// Collects walls that transitively lost all intact load-bearing supports below them, sorted
    /// top-down (highest `level` first, then ascending `Serial`).
    fn collect_unsupported_walls(&self, structure: Serial, broken_walls: &[Serial]) -> Vec<Serial> {
        let Some(s) = self.world.structure(structure) else {
            return Vec::new();
        };
        let levels: BTreeMap<Serial, i16> =
            s.walls.iter().map(|w| (w.serial, w.wall.level)).collect();
        let mut queue: VecDeque<Serial> = broken_walls.iter().copied().collect();
        let mut queued: BTreeSet<Serial> = broken_walls.iter().copied().collect();
        let mut collapse: Vec<(i16, Serial)> = Vec::new();
        let mut seen_collapse: BTreeSet<Serial> = BTreeSet::new();

        while let Some(lower) = queue.pop_front() {
            for upper in self.world.supported_walls(lower) {
                let remaining = self
                    .world
                    .supporting_walls(upper)
                    .into_iter()
                    .any(|sup| !seen_collapse.contains(&sup));
                if !remaining && seen_collapse.insert(upper) {
                    let level = levels.get(&upper).copied().unwrap_or(0);
                    collapse.push((level, upper));
                    if queued.insert(upper) {
                        queue.push_back(upper);
                    }
                }
            }
        }

        collapse.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        collapse.into_iter().map(|(_, serial)| serial).collect()
    }

    /// Executes any scheduled top-down collapses whose warning period has elapsed.
    pub(crate) async fn tick_collapses(&mut self) {
        if self.pending_collapses.is_empty() {
            return;
        }
        let mut ready = Vec::new();
        let mut later = Vec::new();
        for entry in std::mem::take(&mut self.pending_collapses) {
            if entry.due_tick <= self.tick {
                ready.push(entry);
            } else {
                later.push(entry);
            }
        }
        self.pending_collapses = later;
        if ready.is_empty() {
            return;
        }
        self.ensure_builtin_type(RUBBLE_ITEM_TYPE);

        for pending in ready {
            let collapsed_set: BTreeSet<Serial> = pending.walls_top_down.iter().copied().collect();
            let mut dropped_mobiles: BTreeSet<Serial> = BTreeSet::new();
            let mut debris_hits: BTreeSet<Serial> = BTreeSet::new();

            for wall in pending.walls_top_down {
                let Some(structure) = self.world.structure(pending.structure) else {
                    break;
                };
                let Some(wall_rec) = structure.walls.iter().find(|w| w.serial == wall).cloned()
                else {
                    continue;
                };
                let Some((wx, wy)) = wall_midpoint_tile(&wall_rec.wall) else {
                    continue;
                };
                let level = wall_rec.wall.level;

                // 1. Finish breaking the unsupported wall if it still has integrity.
                if wall_rec.wall.hp > 0 {
                    let _ = self.apply_command(GameCommand::Structure(StructureCmd::StrikeWall {
                        wall,
                        damage: wall_rec.wall.hp,
                    }));
                }

                // 2. Spawn rubble on the ground beneath the collapsed wall.
                let rubble_at = Point3D::new(wx, wy, pending.origin.z);
                if let Ok(Some(item)) = self.apply_command(GameCommand::SpawnItem {
                    item_type: RUBBLE_ITEM_TYPE.to_string(),
                    facet: pending.facet,
                    at: rubble_at,
                    amount: 1,
                    hue: None,
                }) {
                    self.announce_item(item).await;
                }

                // 3. Collect intact adjacent walls (same or lower level) for debris damage.
                for other in &structure.walls {
                    if other.wall.hp == 0
                        || collapsed_set.contains(&other.serial)
                        || other.wall.level > level
                    {
                        continue;
                    }
                    if let Some((ox, oy)) = wall_midpoint_tile(&other.wall)
                        && ox.abs_diff(wx).max(oy.abs_diff(wy)) <= 1
                    {
                        debris_hits.insert(other.serial);
                    }
                }

                // 4. Drop mobiles standing in upper-storey cells bounded by this collapsed wall.
                if level > 0 {
                    let fall_damage =
                        u16::try_from(i32::from(level) * i32::from(FALL_DAMAGE_PER_STOREY))
                            .unwrap_or(u16::MAX);
                    let affected_cells: Vec<_> = structure
                        .cells
                        .iter()
                        .filter(|c| c.cell.level > 0 && wall_rec.cells.contains(&c.serial))
                        .map(|c| c.cell)
                        .collect();
                    for cell in affected_cells {
                        let min_x = u16::try_from(cell.min_q[0].div_euclid(TILE_Q)).unwrap_or(0);
                        let min_y = u16::try_from(cell.min_q[1].div_euclid(TILE_Q)).unwrap_or(0);
                        let max_x =
                            u16::try_from((cell.max_q[0] - 1).div_euclid(TILE_Q)).unwrap_or(min_x);
                        let max_y =
                            u16::try_from((cell.max_q[1] - 1).div_euclid(TILE_Q)).unwrap_or(min_y);
                        let cx = min_x.midpoint(max_x);
                        let cy = min_y.midpoint(max_y);
                        let radius = max_x.abs_diff(min_x).max(max_y.abs_diff(min_y)) + 1;
                        let cell_z = i32::from(pending.origin.z) + cell.floor_z_mm / 100;
                        let mobiles = self.world.mobiles_in_range(
                            pending.facet,
                            Point3D::new(cx, cy, pending.origin.z),
                            radius,
                        );
                        for mobile in mobiles {
                            if dropped_mobiles.contains(&mobile) {
                                continue;
                            }
                            let Ok(snap) = self.world.mobile_snapshot(mobile) else {
                                continue;
                            };
                            let in_xy = (min_x..=max_x).contains(&snap.pos.x)
                                && (min_y..=max_y).contains(&snap.pos.y);
                            let in_z = i32::from(snap.pos.z) >= cell_z - 2
                                && i32::from(snap.pos.z) < cell_z + 20;
                            if in_xy && in_z {
                                dropped_mobiles.insert(mobile);
                                let _ = self.apply_command(GameCommand::Structure(
                                    StructureCmd::ApplyAtmosphereHazard {
                                        mobile,
                                        damage: fall_damage,
                                    },
                                ));
                                let landing =
                                    Point3D::new(snap.pos.x, snap.pos.y, pending.origin.z);
                                let _ = self.apply_command(GameCommand::Teleport {
                                    mobile,
                                    facet: pending.facet,
                                    to: landing,
                                });
                            }
                        }
                    }
                }
            }

            for wall in debris_hits {
                let _ = self.apply_command(GameCommand::Structure(StructureCmd::StrikeWall {
                    wall,
                    damage: DEBRIS_DAMAGE,
                }));
            }
        }
    }
}
