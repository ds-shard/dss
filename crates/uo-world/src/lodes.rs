//! The veins of tier ore a cycle lays on the Labyrinth's first floor (RFC-0044). The banks of
//! `veins.rs` are the rock of the map, which the floor's chambers have none of, so these are laid there.
//!
//! A laid vein is an item of a type of its own for each metal (`LythiniumVein`), a rock in the
//! metal's hue that nobody can lift ([`FIXED_WEIGHT`]) and whose units are the ore still in it.
//! So a restart finds it as the miners left it. A bank stays out of the world because it fills
//! again and nobody sees it (RFC-0028 §1); a laid vein does not fill again, and all see it.
//!
//! They come with a cycle and only then, as the floor's creatures do: one a tick
//! ([`metal_of`]), so which is laid follows from the tick the cycle started, never from how many
//! stand. A vein dug out is gone, and what is left of the rest goes as the next cycle starts.
//! Their number and ore are in `floor1.rs` and the chambers they lie in come from `cavern.rs`; the
//! metals follow the shares of the floor's rock in `veins.rs`.

use tracing::warn;
use uo_ecsr::{FIXED_WEIGHT, GameCommand};
use uo_types::{Facet, Point3D, Serial};

use crate::cavern::Chamber;
use crate::creatures::{self, mix};
use crate::doors::way_round;
use crate::floor1::{FLOOR1_HOME, VEIN_ORE, VEINS};
use crate::items::ItemType;
use crate::metal_tiers::{ALL_METAL_TIERS, MetalTier, prefix_for, spec_for};
use crate::state::ShardState;
use crate::veins::FLOOR1;

/// A rock of the client's art, which its tile data lets anyone walk over.
pub(crate) const VEIN_GRAPHIC: u16 = 0x1775;
/// What the type names of veins end with, after the metal's.
const SUFFIX: &str = "Vein";
/// Salt that keeps the draws of tiles and ore apart from the other rolls of the same tick.
const LODE_SALT: u64 = 0x0E1A_5E57_0000_0001;
/// How many tiles are drawn for one a vein can lie on.
const DRAWS: u64 = 32;
/// Most tiles looked at for a walk from the middle of a chamber to its vein.
const PATH_NODES: usize = 768;

/// Item type of a vein of `tier`.
pub(crate) fn vein_type(tier: MetalTier) -> String {
    format!("{}{SUFFIX}", prefix_for(tier))
}

/// The metal of the vein type `item_type`, or `None` for any other type. No vein of steel is laid
/// any more, but a world saved with some still has them, until its next cycle.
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

/// The metal of a cycle's `nth` vein. The veins stand evenly along the shares of the floor's
/// rock once iron is left out, so each metal gets as many as its share says, to the nearest.
pub(crate) fn metal_of(nth: u64) -> Option<MetalTier> {
    let veins = u64::from(VEINS);
    if nth >= veins {
        return None;
    }
    let metals = || {
        let shares = FLOOR1.iter();
        shares.filter_map(|&(metal, share)| Some((metal?, share)))
    };
    let all: u64 = metals().map(|(_, share)| share).sum();
    // The middle of the `nth` of `veins` equal parts of `all`, in halves of a part.
    let place = (2 * nth + 1) * all;
    let mut upto = 0;
    let mut found = metals().skip_while(|&(_, share)| {
        upto += share;
        place >= 2 * veins * upto
    });
    found.next().map(|(metal, _)| metal)
}

/// Ore a vein of `tier` may hold, least and most.
pub(crate) fn ore_in(tier: MetalTier) -> Option<[u16; 2]> {
    let mut ores = VEIN_ORE.iter();
    ores.find(|(metal, _)| *metal == tier).map(|&(_, ore)| ore)
}

impl ShardState {
    /// Lays the vein due `since` ticks into the cycle that started at `start_tick`, if one is,
    /// and shows it to whoever is there.
    pub(crate) async fn lay_vein(&mut self, start_tick: u64, since: u64) {
        let (Some(tier), Some(floor)) = (metal_of(since), uo_ecsr::floor_facet(1)) else {
            return;
        };
        let Some([least, most]) = ore_in(tier) else {
            return;
        };
        let seed = mix(mix(start_tick ^ LODE_SALT) ^ since);
        let item_type = vein_type(tier);
        let cavern = &self.config.content.plans.cavern;
        let chamber = cavern.lode_chamber(start_tick, since);
        let Some(at) = chamber.and_then(|chamber| self.vein_site(floor, chamber, seed)) else {
            warn!(%item_type, start_tick, "no tile for a vein; none laid");
            return;
        };
        if !self.ensure_builtin_type(&item_type) {
            return;
        }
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

    /// The first tile of `chamber` drawn from `seed` that has no item on it and, with terrain,
    /// can be walked to from the chamber's middle.
    pub(crate) fn vein_site(&self, floor: Facet, chamber: Chamber, seed: u64) -> Option<Point3D> {
        let terrain = self.config.terrain.as_deref();
        let Chamber { middle, reach } = chamber;
        (0..DRAWS).find_map(|draw| {
            let drawn = creatures::offset(middle, reach, floor, mix(seed ^ draw));
            let at = creatures::snapped(terrain, floor, drawn);
            let free = self.world.items_in_range(floor, at, 0).is_empty();
            let walked_to = || {
                terrain.is_none_or(|terrain| {
                    let ends = (middle, at);
                    way_round(&self.world, terrain, (floor, None), ends, PATH_NODES).is_some()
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
        assert_eq!(tier_of("LythiniumOre"), None);
        assert_eq!(tier_of("Vein"), None);
    }

    #[test]
    fn a_cycles_veins_follow_the_shares_of_the_floors_rock() {
        use MetalTier::{Iridium, Lythinium};
        let laid: Vec<_> = (0..1_000).map_while(metal_of).collect();
        assert_eq!(laid, [Lythinium, Lythinium, Lythinium, Iridium]);
        assert_eq!(metal_of(u64::MAX), None, "and no more until the next cycle");
        assert!(laid.into_iter().all(|tier| ore_in(tier).is_some()));
    }
}
