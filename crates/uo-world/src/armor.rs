//! Armor (RFC-0023 §7): how much of a blow the pieces a mobile wears take away.
//!
//! Like weapons (`weapons.rs`), a piece of armor is known by its graphic: the table holds
//! ModernUO's pre-AOS armor ratings (`ArmorBase`) for the classic sets (leather, studded, bone,
//! ringmail, chainmail, plate) and helmets, both facings of each. A body has six places a blow
//! can land, each read from the layers ModernUO reads (`Mobile.NeckArmor` and the others):
//! the piece there counts when the table knows its graphic.
//!
//! Nothing here is world state: the combat planner reads it when a blow lands and the damage
//! left after the armor travels in `Strike`.

use uo_ecsr::EcsrWorld;
use uo_types::{Layer, Serial};

/// Where on the body a blow lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Neck,
    Hands,
    Head,
    Arms,
    Legs,
    Chest,
}

/// Every slot, with the layers that cover it in the order ModernUO looks (the first worn item
/// counts, armor or not; `uo-types` has no inner-legs layer, so legs read only the pants
/// layer) and its share of the status bar's armor rating, in thousandths
/// (ModernUO `BaseArmor.ArmorScalars`).
const SLOTS: [(Slot, &[Layer], u32); 6] = [
    (Slot::Neck, &[Layer::Neck], 70),
    (Slot::Hands, &[Layer::Gloves], 70),
    (Slot::Head, &[Layer::Helm], 140),
    (Slot::Arms, &[Layer::Arms], 150),
    (Slot::Legs, &[Layer::Pants], 220),
    (Slot::Chest, &[Layer::InnerTorso, Layer::Shirt], 350),
];

/// Where a blow lands, by a roll out of [`ODDS`]: under each bound, in order (ModernUO
/// `BaseWeapon.AbsorbDamage`: 7 % neck, 7 % hands, 14 % arms, 15 % head, 22 % legs, the
/// rest chest).
const HIT_PLACES: [(u64, Slot); 6] = [
    (700, Slot::Neck),
    (1_400, Slot::Hands),
    (2_800, Slot::Arms),
    (4_300, Slot::Head),
    (6_500, Slot::Legs),
    (ODDS, Slot::Chest),
];

/// Rolls are counted out of this many.
pub(crate) const ODDS: u64 = 10_000;

/// Armor ratings by graphic, sorted by graphic for a binary search; each piece is listed under
/// both of its facings where it has two.
const ARMOR: &[(u16, u16)] = &[
    (0x13BB, 28), // chainmail coif
    (0x13BE, 28), // chainmail leggings
    (0x13BF, 28), // chainmail tunic
    (0x13C0, 28), // chainmail coif
    (0x13C3, 28), // chainmail leggings
    (0x13C4, 28), // chainmail tunic
    (0x13C5, 13), // leather sleeves
    (0x13C6, 13), // leather gloves
    (0x13C7, 13), // leather gorget
    (0x13CB, 13), // leather leggings
    (0x13CC, 13), // leather tunic
    (0x13CD, 13), // leather sleeves
    (0x13CE, 13), // leather gloves
    (0x13D2, 13), // leather leggings
    (0x13D3, 13), // leather tunic
    (0x13D4, 16), // studded sleeves
    (0x13D5, 16), // studded gloves
    (0x13D6, 16), // studded gorget
    (0x13DA, 16), // studded leggings
    (0x13DB, 16), // studded tunic
    (0x13DC, 16), // studded sleeves
    (0x13DD, 16), // studded gloves
    (0x13E1, 16), // studded leggings
    (0x13E2, 16), // studded tunic
    (0x13EB, 22), // ringmail gloves
    (0x13EC, 22), // ringmail tunic
    (0x13ED, 22), // ringmail tunic
    (0x13EE, 22), // ringmail sleeves
    (0x13EF, 22), // ringmail sleeves
    (0x13F0, 22), // ringmail leggings
    (0x13F1, 22), // ringmail leggings
    (0x13F2, 22), // ringmail gloves
    (0x1408, 30), // close helmet
    (0x1409, 30), // close helmet
    (0x140A, 30), // helmet
    (0x140B, 30), // helmet
    (0x140C, 18), // bascinet
    (0x140D, 18), // bascinet
    (0x140E, 30), // norse helm
    (0x140F, 30), // norse helm
    (0x1410, 40), // platemail arms
    (0x1411, 40), // platemail legs
    (0x1412, 40), // plate helm
    (0x1413, 40), // platemail gorget
    (0x1414, 40), // platemail gloves
    (0x1415, 40), // platemail tunic
    (0x1416, 40), // platemail tunic
    (0x1417, 40), // platemail arms
    (0x1418, 40), // platemail gloves
    (0x1419, 40), // plate helm
    (0x141A, 40), // platemail legs
    (0x144E, 30), // bone arms
    (0x144F, 30), // bone armor
    (0x1450, 30), // bone gloves
    (0x1451, 30), // bone helmet
    (0x1452, 30), // bone leggings
    (0x1453, 30), // bone arms
    (0x1454, 30), // bone armor
    (0x1455, 30), // bone gloves
    (0x1456, 30), // bone helmet
    (0x1457, 30), // bone leggings
    (0x1C00, 13), // leather shorts
    (0x1C01, 13), // leather shorts
    (0x1C02, 16), // female studded armor
    (0x1C03, 16), // female studded armor
    (0x1C04, 30), // female plate
    (0x1C05, 30), // female plate
    (0x1C06, 13), // female leather armor
    (0x1C07, 13), // female leather armor
    (0x1C08, 13), // leather skirt
    (0x1C09, 13), // leather skirt
    (0x1C0A, 13), // leather bustier
    (0x1C0B, 13), // leather bustier
    (0x1C0C, 16), // studded bustier
    (0x1C0D, 16), // studded bustier
    (0x1DB9, 13), // leather cap
    (0x1DBA, 13), // leather cap
    (0x1F0B, 20), // orc helm
];

/// The armor rating of an item with `graphic`, if it is armor.
pub(crate) fn rating_of(graphic: u16) -> Option<u16> {
    ARMOR
        .binary_search_by_key(&graphic, |&(g, _)| g)
        .ok()
        .map(|index| ARMOR[index].1)
}

/// The armor rating `mobile` wears on each [`Slot`], in [`SLOTS`] order: `0` where the item
/// covering the slot is not armor or nothing covers it, plus the worn item serial when present.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WornArmor {
    ratings: [u16; 6],
    items: [Option<Serial>; 6],
}

fn slot_at(place: u64) -> Slot {
    let place = place % ODDS;
    HIT_PLACES
        .iter()
        .find(|(bound, _)| place < *bound)
        .map_or(Slot::Chest, |&(_, slot)| slot)
}

impl WornArmor {
    /// What `mobile` wears. An unknown mobile wears nothing.
    pub(crate) fn of(world: &EcsrWorld, mobile: Serial) -> Self {
        let worn = world.worn_items(mobile).unwrap_or_default();
        let mut ratings = [0; 6];
        let mut items = [None; 6];
        for ((rating, slot_item), (_, layers, _)) in
            ratings.iter_mut().zip(items.iter_mut()).zip(SLOTS)
        {
            if let Some((item, base)) = layers
                .iter()
                .find_map(|&layer| worn.iter().find(|item| item.layer == layer))
                .and_then(|item| rating_of(item.graphic).map(|base| (item.serial, base)))
            {
                let bonus = world
                    .material_props(item)
                    .ok()
                    .flatten()
                    .map_or(0, |props| {
                        let state = world.material_state(item).ok().flatten();
                        crate::metal_tiers::material_armor_bonus(&props, state.as_ref())
                    });
                *rating = base.saturating_add(bonus);
                *slot_item = Some(item);
            }
        }
        Self { ratings, items }
    }

    /// The armor item covering the hit slot selected by `place` (out of [`ODDS`]), if any.
    pub(crate) fn item_at_place(&self, place: u64) -> Option<Serial> {
        let slot = slot_at(place);
        SLOTS
            .iter()
            .position(|(s, _, _)| *s == slot)
            .and_then(|index| self.items[index])
    }

    /// The armor rating the status bar shows: each slot's rating times its share, rounded
    /// (ModernUO `PlayerMobile.ArmorRating`).
    pub(crate) fn total(&self) -> u16 {
        let thousandths: u32 = self
            .ratings
            .iter()
            .zip(SLOTS)
            .map(|(&rating, (_, _, share))| u32::from(rating) * share)
            .sum();
        u16::try_from((thousandths + 500) / 1_000).unwrap_or(u16::MAX)
    }

    /// `damage` after the armor where the blow lands takes its part: the slot is picked by
    /// `place` and the armor there absorbs between half and all of its rating, by `amount`
    /// (both out of [`ODDS`]). At least 1 is left, as a blow that lands always hurts before AOS
    /// (ModernUO `BaseArmor.OnHit` and `BaseWeapon.OnHit`).
    pub(crate) fn absorb(&self, damage: u16, place: u64, amount: u64) -> u16 {
        let slot = slot_at(place);
        let rating = SLOTS
            .iter()
            .position(|(s, _, _)| *s == slot)
            .map_or(0, |index| u64::from(self.ratings[index]));
        // Half the rating plus up to the other half.
        let absorbed = rating * (ODDS + amount % ODDS) / (2 * ODDS);
        let left = u64::from(damage).saturating_sub(absorbed).max(1);
        u16::try_from(left).unwrap_or(u16::MAX)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use uo_types::{Facet, Point3D};

    fn dressed(pieces: &[(Layer, u16)]) -> WornArmor {
        let mut world = EcsrWorld::new();
        let mobile = world
            .spawn_mobile(
                "knight".to_string(),
                None,
                Facet::Felucca,
                Point3D::new(100, 100, 0),
                None,
            )
            .expect("spawn");
        for &(layer, graphic) in pieces {
            world
                .spawn_worn(mobile, "piece", layer, graphic, 0)
                .expect("wear");
        }
        WornArmor::of(&world, mobile)
    }

    const FULL_PLATE: [(Layer, u16); 6] = [
        (Layer::Neck, 0x1413),
        (Layer::Gloves, 0x1414),
        (Layer::Helm, 0x1412),
        (Layer::Arms, 0x1410),
        (Layer::Pants, 0x1411),
        (Layer::InnerTorso, 0x1415),
    ];

    #[test]
    fn the_table_is_sorted() {
        assert!(ARMOR.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert_eq!(rating_of(0x1415), Some(40));
        assert_eq!(rating_of(0x1517), None, "a shirt is no armor");
    }

    #[test]
    fn full_plate_shows_40_and_a_shirt_shows_nothing() {
        assert_eq!(dressed(&FULL_PLATE).total(), 40);
        assert_eq!(dressed(&[(Layer::Shirt, 0x1517)]).total(), 0);
        // Leather tunic alone: 13 × 0.35 = 4.55, shown as 5.
        assert_eq!(dressed(&[(Layer::InnerTorso, 0x13CC)]).total(), 5);
        // The shirt under a tunic does not hide it: the inner torso comes first.
        assert_eq!(
            dressed(&[(Layer::Shirt, 0x1517), (Layer::InnerTorso, 0x13CC)]).total(),
            5
        );
    }

    #[test]
    fn armor_absorbs_half_to_all_of_its_rating_where_the_blow_lands() {
        let plate = dressed(&FULL_PLATE);
        assert_eq!(plate.absorb(50, 0, 0), 30, "half of 40 at the least roll");
        assert_eq!(
            plate.absorb(50, 0, ODDS - 1),
            11,
            "almost all of 40 at the top"
        );
        assert_eq!(plate.absorb(10, 0, 0), 1, "a blow that lands always hurts");

        let chest_only = dressed(&[(Layer::InnerTorso, 0x1415)]);
        assert_eq!(chest_only.absorb(50, 9_000, 0), 30, "a blow to the chest");
        assert_eq!(chest_only.absorb(50, 100, 0), 50, "a blow to the bare neck");
        assert_eq!(WornArmor::default().absorb(50, 9_000, ODDS - 1), 50);
    }
}
