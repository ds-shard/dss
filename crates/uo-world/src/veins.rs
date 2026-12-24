//! Where the metal tiers are mined (RFC-0033 §3.3, provisional numbers of 2026-12-23).
//!
//! Each ore bank of the Labyrinth's first floor is a vein of one metal: iron 70%, lythinium 25%,
//! iridium 5%. The metal is a pure function of the bank's place, so the vein holds the same metal
//! every time someone digs there, after a refill and after a restart. Rafdonia's wild ring has
//! iron only. Two metals are never mined: steel is an alloy ([`crate::alloys`]) and mithril comes
//! from the Bloody Castellan's corpse ([`crate::rift`]).
//!
//! A miner below the metal's minimum Mining (its tier's [`MetalTierSpec::min_skill_tenths`],
//! lythinium 45.0, iridium 70.0) digs iron from that vein. Every other facet
//! keeps ModernUO's iron only.
//!
//! [`MetalTierSpec::min_skill_tenths`]: crate::metal_tiers::MetalTierSpec::min_skill_tenths

use uo_types::Facet;

use crate::config::ShardConfig;
use crate::creatures::mix;
use crate::harvest::Tile;
use crate::metal_tiers::{self, MetalTier};

/// Salt that keeps the choice of a vein's metal apart from the bank's other rolls.
const VEIN_SALT: u64 = 0x7E15_0000_0000_0003;

/// Percent of the veins of each metal, iron first, summing to 100.
type Shares = [(Option<MetalTier>, u64); 3];

/// The rock of the Labyrinth's first floor. The veins a cycle lays there have the metals of this
/// table too, iron left out ([`crate::lodes`], RFC-0044).
pub(crate) const FLOOR1: Shares = [
    (None, 70),
    (Some(MetalTier::Lythinium), 25),
    (Some(MetalTier::Iridium), 5),
];

/// Whether `facet` is Rafdonia's island under `config`.
fn is_island(config: &ShardConfig, facet: Facet) -> bool {
    config.rafdonia.is_some() && facet == Facet::Felucca
}

/// Whether `tile` is one of the boulders of Rafdonia's rocky ground. The wild ring has no
/// mountain, so the island is mined there (RFC-0033 §1); on any other land they are scenery.
pub(crate) fn island_rock(config: &ShardConfig, facet: Facet, tile: Tile) -> bool {
    is_island(config, facet)
        && matches!(tile, Tile::Static(id) if uo_data::rafdonia::BOULDERS.contains(&id))
}

/// The share of the veins on `facet` under `config`, or `None` where only iron is mined.
fn shares(config: &ShardConfig, facet: Facet) -> Option<&'static Shares> {
    let labyrinth = config.explorers || config.labyrinth.is_some();
    (labyrinth && Some(facet) == uo_ecsr::floor_facet(1)).then_some(&FLOOR1)
}

/// The metal of the vein of the bank `bank` (its block of tiles) on `facet`; `None` is iron.
pub(crate) fn vein_metal(
    config: &ShardConfig,
    facet: Facet,
    bank: (u16, u16),
) -> Option<MetalTier> {
    let shares = shares(config, facet)?;
    let place = (u64::from(facet as u8) << 48) | (u64::from(bank.0) << 24) | u64::from(bank.1);
    let mut pick = mix(mix(place ^ VEIN_SALT)) % 100;
    for &(metal, share) in shares {
        if pick < share {
            return metal;
        }
        pick -= share;
    }
    None
}

/// What a miner with `mining` (base, in tenths) digs from a vein of `metal`: the metal, or
/// iron below its minimum. A steel vein of a world saved when there were some gives iron too.
pub(crate) fn dug_metal(metal: Option<MetalTier>, mining: u16) -> Option<MetalTier> {
    metal
        .filter(|&tier| tier != MetalTier::Steel)
        .filter(|&tier| mining >= metal_tiers::spec_for(tier).min_skill_tenths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shares_sum_to_a_hundred() {
        assert_eq!(FLOOR1.iter().map(|&(_, share)| share).sum::<u64>(), 100);
    }

    #[test]
    fn a_miner_below_the_metals_minimum_digs_iron() {
        assert_eq!(dug_metal(Some(MetalTier::Lythinium), 449), None);
        assert_eq!(
            dug_metal(Some(MetalTier::Lythinium), 450),
            Some(MetalTier::Lythinium)
        );
        assert_eq!(dug_metal(None, 1000), None);
    }

    #[test]
    fn an_old_steel_vein_gives_iron() {
        assert_eq!(dug_metal(Some(MetalTier::Steel), 1000), None);
    }

    #[test]
    fn legacy_facets_hold_iron_only() {
        let config = ShardConfig::default();
        for bx in 0..200 {
            assert_eq!(vein_metal(&config, Facet::Felucca, (bx, 7)), None);
        }
    }

    #[test]
    fn only_rafdonia_is_mined_at_its_boulders_and_gives_iron() -> Result<(), String> {
        let island = uo_data::RafdoniaTerrain::new(42, 7168, 4096).map_err(|e| e.to_string())?;
        let rafdonia = ShardConfig {
            explorers: true,
            rafdonia: Some(std::sync::Arc::new(island)),
            ..ShardConfig::default()
        };
        let floor = uo_ecsr::floor_facet(1).ok_or("floor 1 has a facet")?;
        for boulder in uo_data::rafdonia::BOULDERS.map(Tile::Static) {
            assert!(island_rock(&rafdonia, Facet::Felucca, boulder));
            assert!(!island_rock(&rafdonia, floor, boulder), "on floor 1");
            let britannia = ShardConfig::default();
            assert!(!island_rock(&britannia, Facet::Felucca, boulder));
        }
        assert!(!island_rock(
            &rafdonia,
            Facet::Felucca,
            Tile::Static(0x0CCA)
        ));
        let mut banks = (0..10_000).map(|n| (n % 100, n / 100));
        assert!(banks.all(|bank| vein_metal(&rafdonia, Facet::Felucca, bank).is_none()));
        Ok(())
    }

    #[test]
    fn floor1_veins_follow_their_shares() -> Result<(), String> {
        let config = ShardConfig {
            explorers: true,
            ..ShardConfig::default()
        };
        let facet = uo_ecsr::floor_facet(1).ok_or("floor 1 has a facet")?;
        let mut counts = [0_u32; 3];
        for bx in 0..100 {
            for by in 0..100 {
                let slot = match vein_metal(&config, facet, (bx, by)) {
                    None => 0,
                    Some(MetalTier::Lythinium) => 1,
                    Some(MetalTier::Iridium) => 2,
                    Some(never) => return Err(format!("{never:?} in the rock")),
                };
                counts[slot] += 1;
            }
        }
        // 10 000 veins: each share within two points of its percent.
        for (count, percent) in counts.iter().zip([70, 25, 5]) {
            assert!(count.abs_diff(percent * 100) <= 200, "{counts:?}");
        }
        Ok(())
    }
}
