//! Unified blast damage (RFC-0067 §7, Emenda 1 §2): an explosion strikes every intact wall within
//! range using pure integer linear attenuation, and says which walls that bore others it broke.
//! What comes of that is for whoever hears it (`events.rs`).

use std::collections::BTreeMap;

use uo_ecsr::{GameCommand, StructureCmd};
use uo_types::{Facet, Point3D, Serial, TileRect};

use crate::events::DomainEvent;
use crate::state::ShardState;
use crate::structures::wall_midpoint_tile;

/// How many tiles past its radius a blast is heard to break a wall.
const HEARD_BEYOND: u16 = 6;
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
    /// Number of upper-storey walls queued for top-down collapse by whoever answers to the
    /// blast: known once its events are heard.
    pub collapses_scheduled: usize,
}

fn wall_z(origin: Point3D, level: i16) -> i32 {
    i32::from(origin.z) + i32::from(level) * i32::from(uo_data::rafdonia::STOREY)
}

impl ShardState {
    /// Detonates a blast at `center` on `facet`, damaging every intact wall within Chebyshev
    /// distance `radius`, and publishes which walls that bore others broke
    /// ([`DomainEvent::BearingWallsBroke`]).
    pub(crate) fn detonate_bomb(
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
        let mut hits: Vec<(Serial, Serial, u32)> = Vec::new();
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
                    hits.push((wall.serial, s_serial, damage));
                }
            }
        }
        hits.sort_unstable_by_key(|&(wall, ..)| wall);

        let mut broken_by_structure: BTreeMap<Serial, Vec<Serial>> = BTreeMap::new();
        for (wall, s_serial, damage) in hits {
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
                broken_by_structure.entry(s_serial).or_default().push(wall);
            }
        }

        for (structure, walls) in broken_by_structure {
            self.publish(DomainEvent::BearingWallsBroke {
                structure,
                walls,
                at: center,
                heard_within: radius.saturating_add(HEARD_BEYOND),
            });
        }

        report
    }
}
