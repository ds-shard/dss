//! Veins of tier ore on the Labyrinth's first floor (RFC-0044): where a miner digs steel and
//! lythinium. Rafdonia's rock gives only iron (`harvest.rs`).
//!
//! A vein is an item of a type of its own for each metal (`SteelVein`), a rock in the metal's
//! hue that nobody can lift ([`FIXED_WEIGHT`]) and whose units are the ore still in it. So a
//! restart finds it as the miners left it. Iron's banks stay out of the world because they
//! fill again and nobody sees them (RFC-0028 §1); a vein does not fill again, and all see it.
//!
//! Veins come with a cycle and only then, as the floor's creatures do: one a tick
//! ([`lode_of`]), so which is laid follows from the tick the cycle started, never from how many
//! stand. A vein dug out is gone, and what is left of the rest goes as the next cycle starts.
//! Their number, their ore and how far they lie are in `floor1.rs`.

use tracing::warn;
use uo_ecsr::{FIXED_WEIGHT, GameCommand};
use uo_types::{Facet, Point3D, Serial};

use crate::creatures::{self, mix};
use crate::floor1::{FLOOR1_HOME, LODES, Lode, VEIN_DISTANCE};
use crate::harvest::MINING;
use crate::items::ItemType;
use crate::metal_tiers::{ALL_METAL_TIERS, MetalTier, prefix_for, spec_for};
use crate::state::ShardState;

/// A rock of the client's art, which its tile data lets anyone walk over.
pub(crate) const VEIN_GRAPHIC: u16 = 0x1775;
/// What the type names of veins end with, after the metal's.
const SUFFIX: &str = "Vein";
/// Salt that keeps the draws of tiles and ore apart from the other rolls of the same tick.
const VEIN_SALT: u64 = 0x0E1A_5E57_0000_0001;
/// How many tiles are drawn for one a vein can lie on.
const DRAWS: u64 = 32;
/// Most tiles looked at for a walk from the floor's home to a vein.
const PATH_NODES: usize = 256;

/// Item type of a vein of `tier`.
pub(crate) fn vein_type(tier: MetalTier) -> String {
    format!("{}{SUFFIX}", prefix_for(tier))
}

/// The metal of the vein type `item_type`, or `None` for any other type.
pub(crate) fn tier_of(item_type: &str) -> Option<MetalTier> {
    let metal = item_type.strip_suffix(SUFFIX)?;
    let mut tiers = ALL_METAL_TIERS.iter().map(|spec| spec.tier);
    tiers.find(|&tier| prefix_for(tier) == metal)
}

/// The built-in type of a vein.
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    let spec = spec_for(tier_of(item_type)?);
    Some(ItemType {
        item_type: item_type.to_string(),
        name: format!("{} vein", spec.name),
        graphic: VEIN_GRAPHIC,
        hue: spec.hue,
        weight: FIXED_WEIGHT,
    })
}

/// The lode of a cycle's `nth` vein, counting every vein of every lode in order.
fn lode_of(nth: u64) -> Option<Lode> {
    let mut veins = LODES
        .iter()
        .flat_map(|lode| std::iter::repeat_n(*lode, usize::from(lode.veins)));
    veins.nth(usize::try_from(nth).ok()?)
}

impl ShardState {
    /// Lays the vein due `since` ticks into the cycle that started at `start_tick`, if one is,
    /// and shows it to whoever is there.
    pub(crate) async fn lay_vein(&mut self, start_tick: u64, since: u64) {
        let (Some(lode), Some(floor)) = (lode_of(since), uo_ecsr::floor_facet(1)) else {
            return;
        };
        let seed = mix(mix(start_tick ^ VEIN_SALT) ^ since);
        let item_type = vein_type(lode.tier);
        let Some(at) = self.vein_site(floor, seed) else {
            warn!(%item_type, start_tick, "no tile for a vein; none laid");
            return;
        };
        if !self.ensure_builtin_type(&item_type) {
            return;
        }
        let [least, most] = lode.ore;
        let more = seed % (u64::from(most - least) + 1);
        let vein = GameCommand::SpawnItem {
            item_type,
            facet: floor,
            at,
            amount: least + u16::try_from(more).unwrap_or(0),
            hue: None,
        };
        if let Ok(Some(vein)) = self.apply_command(vein) {
            self.announce_item(vein).await;
        }
    }

    /// The first tile drawn from `seed` that lies [`VEIN_DISTANCE`] away from the floor's home,
    /// has no item on it and, with terrain, can be walked to from there.
    pub(crate) fn vein_site(&self, floor: Facet, seed: u64) -> Option<Point3D> {
        let terrain = self.config.terrain.as_deref();
        let [nearest, farthest] = VEIN_DISTANCE;
        let range = u8::try_from(farthest).unwrap_or(u8::MAX);
        (0..DRAWS).find_map(|draw| {
            let drawn = creatures::offset(FLOOR1_HOME, range, floor, mix(seed ^ draw));
            let at = creatures::snapped(terrain, floor, drawn);
            let free = at.chebyshev_distance(FLOOR1_HOME) >= nearest
                && self.world.items_in_range(floor, at, 0).is_empty();
            let walked_to = || {
                terrain.is_none_or(|terrain| {
                    let way = terrain.find_path(floor, FLOOR1_HOME, at, PATH_NODES);
                    matches!(way, Ok(Some(_)))
                })
            };
            (free && walked_to()).then_some(at)
        })
    }

    /// Takes back what is left of the veins of the cycle before, wherever they lie on the floor.
    pub(crate) async fn clear_veins(&mut self) {
        let Some(floor) = uo_ecsr::floor_facet(1) else {
            return;
        };
        for item in self.world.items_in_range(floor, FLOOR1_HOME, u16::MAX) {
            let Some((_, _, at)) = self.vein(item) else {
                continue;
            };
            if self
                .apply_command(GameCommand::DecayCorpse { item })
                .is_ok()
            {
                self.remove_ground_item_from_view(floor, at, item).await;
            }
        }
    }

    /// What `miner` hears when its Mining is too low to ever dig ore out of `vein`, if it is.
    pub(crate) fn too_hard(&self, miner: Serial, vein: Serial) -> Option<String> {
        let spec = spec_for(self.vein(vein)?.0);
        let mining = self.world.skills_of(miner).ok()?;
        let base = mining.0.get(usize::from(MINING))?.base;
        (base < spec.min_skill_tenths)
            .then(|| format!("You do not know how to dig {} yet.", spec.name))
    }

    /// The metal of the vein `item` and where it lies, or `None` when it is no vein.
    pub(crate) fn vein(&self, item: Serial) -> Option<(MetalTier, Facet, Point3D)> {
        let ground = self.world.ground_item(item).ok()?;
        let tier = tier_of(ground.item_type.as_deref()?)?;
        Some((tier, ground.facet, ground.pos))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vein_is_a_fixed_rock_in_its_metals_hue() {
        for spec in ALL_METAL_TIERS {
            let name = vein_type(spec.tier);
            assert_eq!(tier_of(&name), Some(spec.tier));
            let vein = builtin_type(&name);
            assert!(
                vein.is_some_and(|vein| vein.hue == spec.hue && vein.weight == FIXED_WEIGHT),
                "{name}"
            );
        }
        assert_eq!(tier_of("SteelOre"), None);
        assert_eq!(tier_of("Vein"), None);
    }

    #[test]
    fn a_cycle_lays_each_vein_of_each_lode_once() {
        let all: u16 = LODES.iter().map(|lode| lode.veins).sum();
        for lode in LODES {
            let laid = (0..u64::from(all)).filter(|&nth| lode_of(nth) == Some(lode));
            assert_eq!(laid.count(), usize::from(lode.veins));
        }
        assert_eq!(lode_of(u64::from(all)), None, "and no more until the next");
    }
}
