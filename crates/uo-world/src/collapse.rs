//! Top-down structural collapse (RFC-0067 §7, Emenda 1 §2).
//!
//! When a load-bearing wall breaks, by a blast ([`DomainEvent::BearingWallsBroke`]) or burned
//! down, and leaves upper-storey walls (or bridge decks/cave arches using the
//! same Flecs `Supports` graph) with no intact support below them, a short warning is issued and
//! a [`PendingCollapse`] brings the unsupported section down top-down, leaving `WallRubble`,
//! damaging adjacent walls with debris, and dropping mobiles standing in affected upper cells.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use uo_ecsr::{GameCommand, MobileSnapshot, StructureCmd, TILE_Q};
use uo_types::{Facet, Point3D, Serial};

use crate::events::{DomainEvent, Listener};
use crate::state::ShardState;
use crate::structures::wall_midpoint_tile;

/// Warning delay between losing support and top-down collapse (1 s at 20 TPS).
pub const COLLAPSE_WARNING_TICKS: u64 = 20;
/// Secondary damage dealt by falling debris to adjacent intact walls.
pub const DEBRIS_DAMAGE: u32 = 200;
/// Fall damage per storey dropped when an upper cell collapses beneath a mobile.
pub const FALL_DAMAGE_PER_STOREY: u16 = 15;
/// Rubble item type placed where a wall collapses (shared with `breaches.rs`).
const RUBBLE_ITEM_TYPE: &str = "WallRubble";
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

/// Walls that bore others broke: what they held up comes down after a warning.
pub(crate) struct BringDownUnsupported;

impl Listener for BringDownUnsupported {
    async fn hear(shard: &mut ShardState, event: &DomainEvent) {
        let DomainEvent::BearingWallsBroke {
            structure,
            walls,
            at,
            heard_within,
        } = event
        else {
            return;
        };
        let Some(building) = shard.world.structure(*structure) else {
            return;
        };
        shard
            .schedule_collapses_for_broken_walls(
                building.facet,
                *structure,
                building.root.origin,
                walls,
                *at,
                *heard_within,
            )
            .await;
    }
}

impl ShardState {
    /// How many walls are queued to come down.
    pub(crate) fn walls_coming_down(&self) -> usize {
        self.pending_collapses
            .iter()
            .map(|it| it.walls_top_down.len())
            .sum()
    }

    /// Whether some of `structure` is queued to come down.
    pub(crate) fn is_coming_down(&self, structure: Serial) -> bool {
        let mut pending = self.pending_collapses.iter();
        pending.any(|it| it.structure == structure)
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
    ) {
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
            return;
        }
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
    }

    /// Checks active or woken buildings for load-bearing walls burned down to `0` HP whose
    /// supported upper walls are still intact, scheduling top-down collapse (RFC-0067 Cycle 22).
    pub(crate) async fn tick_fire_collapses(&mut self) {
        if !self.world.has_active_atmosphere()
            && self.woken_buildings.is_empty()
            && self.houses_awake().next().is_none()
        {
            return;
        }
        let mut active: BTreeSet<Serial> = self
            .world
            .structures_with_active_atmosphere()
            .into_iter()
            .collect();
        active.extend(self.woken_buildings.keys().copied());
        active.extend(self.houses_awake());

        for s_serial in active {
            let walls = self.world.structure_walls(s_serial);
            let bearing = walls.iter().filter(|(_, it)| it.load_bearing && it.hp == 0);
            if bearing.clone().next().is_none() {
                continue;
            }
            let already_queued: BTreeSet<Serial> = self
                .pending_collapses
                .iter()
                .filter(|p| p.structure == s_serial)
                .flat_map(|p| p.walls_top_down.iter().copied())
                .collect();
            let intact = |wall: &Serial| {
                let at = walls.binary_search_by_key(wall, |&(serial, _)| serial);
                at.is_ok_and(|at| walls[at].1.hp > 0)
            };
            let broken_walls: Vec<Serial> = bearing
                .map(|&(wall, _)| wall)
                .filter(|&wall| {
                    let upper = self.world.supported_walls(wall);
                    upper
                        .iter()
                        .any(|u| intact(u) && !already_queued.contains(u))
                })
                .collect();
            if !broken_walls.is_empty()
                && let Some(structure) = self.world.structure(s_serial)
            {
                let origin = structure.root.origin;
                self.schedule_collapses_for_broken_walls(
                    structure.facet,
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

    /// `falling` comes down to the ground at `z` with the floor it stood on, and is seen there.
    async fn drop_down(&mut self, falling: &MobileSnapshot, z: i8) {
        let mobile = falling.serial;
        let in_view = self.others_in_view(falling);
        let items = self.items_in_view(falling);
        let down = GameCommand::Teleport {
            mobile,
            facet: falling.facet,
            to: Point3D::new(falling.pos.x, falling.pos.y, z),
        };
        if self.apply_command(down).is_err() {
            return;
        }
        if let Some(&session) = self.serial_to_session.get(&mobile) {
            let from = Some((falling.facet, falling.pos));
            self.show_arrival(session, mobile, from, &in_view, &items)
                .await;
        } else {
            self.announce_move(mobile, &in_view).await;
        }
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
            // Where the map has the walls, each tile leaves its own rubble (`city_fire.rs`).
            let on_map = self.world.walls_on_map(pending.structure);
            let collapsed_set: BTreeSet<Serial> = pending.walls_top_down.iter().copied().collect();
            let mut dropped_mobiles: BTreeSet<Serial> = BTreeSet::new();
            let mut debris_hits: BTreeSet<Serial> = BTreeSet::new();

            // Only what the walls withstand changes while they fall.
            let Some(structure) = self.world.structure(pending.structure) else {
                continue;
            };
            for wall in pending.walls_top_down {
                let stands: BTreeMap<Serial, u32> = self
                    .world
                    .structure_walls(pending.structure)
                    .into_iter()
                    .map(|(serial, it)| (serial, it.hp))
                    .collect();
                let hp = |wall: Serial| stands.get(&wall).copied().unwrap_or(0);
                let Some(wall_rec) = structure.walls.iter().find(|w| w.serial == wall) else {
                    continue;
                };
                let Some((wx, wy)) = wall_midpoint_tile(&wall_rec.wall) else {
                    continue;
                };
                let level = wall_rec.wall.level;

                // 1. Finish breaking the unsupported wall if it still has integrity.
                if hp(wall) > 0 {
                    let _ = self.apply_command(GameCommand::Structure(StructureCmd::StrikeWall {
                        wall,
                        damage: hp(wall),
                    }));
                }

                // 2. Spawn rubble on the ground beneath the collapsed wall.
                let rubble_at = Point3D::new(wx, wy, pending.origin.z);
                if !on_map
                    && let Ok(Some(item)) = self.apply_command(GameCommand::SpawnItem {
                        item_type: RUBBLE_ITEM_TYPE.to_string(),
                        facet: pending.facet,
                        at: rubble_at,
                        amount: 1,
                        hue: None,
                    })
                {
                    self.announce_item(item).await;
                }

                // 3. Collect intact adjacent walls (same or lower level) for debris damage.
                for other in &structure.walls {
                    if hp(other.serial) == 0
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
                                // Down first: whoever dies of it leaves its corpse below.
                                self.drop_down(&snap, pending.origin.z).await;
                                self.hurt(mobile, fall_damage).await;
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
