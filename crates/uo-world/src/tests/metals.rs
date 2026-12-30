//! Tests of `data/labyrinth/metals.toml` in the shard's content: a wrong entry is refused and the
//! error says which (RFC-0055 step 5b), what saved worlds know its items by stays, and a changed
//! number changes the game.

use crate::Content;
use crate::floor1::drop_chance;
use crate::metal_tiers::{MetalTier, ingot_type_for, ore_type_for};
use crate::metals::{FILE, SOURCE};
use crate::{lodes, smelting, veins};

fn with(source: &str) -> Result<Content, String> {
    Content::embedded_but(FILE, Some(source))
}

#[test]
fn a_wrong_number_is_refused_and_the_error_says_which() -> Result<(), String> {
    with(SOURCE)?;
    // What is written, what a slip makes of it, and what the error says after the file.
    let slips = [
        ("schema = 1", "schema = 2", "schema 2"),
        ("name = \"steel\"", "nome = \"steel\"", "TOML parse error"),
        ("name = \"steel\"", "name = \"\"", "metals Steel: no name"),
        (
            "metal = \"steel\"",
            "metal = \"copper\"",
            "TOML parse error",
        ),
        (
            "metal = \"steel\"",
            "metal = \"mithril\"",
            "metals Steel: written 0 times, not once",
        ),
        ("hue = 0x0455", "hue = 0", "metals Steel: hue 0 is iron's"),
        (
            "skill = [200, 700]",
            "skill = [700, 700]",
            "metals Steel: skill [700, 700] is no range",
        ),
        (
            "skill = [200, 700]",
            "skill = [200, 40000]",
            "metals Steel: skill [200, 40000] is no range",
        ),
        ("conductivity = 850\n", "", "TOML parse error"),
        (
            "conductivity = 850",
            "conductivity = 1001",
            "metals Steel: props out of 0 to 1000",
        ),
        (
            "max_integrity = 350",
            "max_integrity = 0",
            "metals Steel: props out of 0 to 1000, or no max_integrity",
        ),
        (
            "conductivity = 850",
            "conductivity = 400",
            "metals Steel: props of no metal",
        ),
        (
            "iron = 70",
            "iron = 71",
            "floor1: the shares add up to 101, not 100",
        ),
        (
            "{ metal = \"iridium\"",
            "{ metal = \"steel\"",
            "floor1 Steel: an alloy, which no rock holds",
        ),
        (
            "{ metal = \"iridium\"",
            "{ metal = \"lythinium\"",
            "floor1 Lythinium: written twice",
        ),
        ("share = 5", "share = 0", "floor1 Iridium: no share"),
        (
            "ore = [3, 5]",
            "ore = [5, 3]",
            "floor1 Lythinium: ore [5, 3] is no range",
        ),
        (
            "ore = [3, 5]",
            "ore = [0, 5]",
            "floor1 Lythinium: ore [0, 5] is no range",
        ),
        (
            "ore = [3, 5]",
            "ore = [3, 60001]",
            "floor1 Lythinium: ore [3, 60001] is no range",
        ),
        ("iron = 2", "iron = 0", "steel: takes no iron or no logs"),
        ("logs = 1", "logs = 0", "steel: takes no iron or no logs"),
        (
            "first = 100",
            "first = 0",
            "essence_drop: from 0 to 500 is no range",
        ),
        (
            "first = 100",
            "first = 501",
            "essence_drop: from 501 to 500 is no range",
        ),
        (
            "cap = 500",
            "cap = 10001",
            "essence_drop: from 100 to 10001 is no range",
        ),
        (
            "doubles_after = 20",
            "doubles_after = 0",
            "essence_drop: doubles_after 0, not 1 to 10000",
        ),
        (
            "doubles_after = 20",
            "doubles_after = 10001",
            "essence_drop: doubles_after 10001, not 1 to 10000",
        ),
        (
            "fade_ticks = 6000",
            "fade_ticks = 0",
            "essence_drop: fades at once",
        ),
    ];
    for (written, slip, says) in slips {
        assert_eq!(SOURCE.matches(written).count(), 1, "{written}");
        let why = with(&SOURCE.replace(written, slip)).err();
        let why = why.ok_or_else(|| format!("{slip} was read"))?;
        let says = format!("data/{FILE}: {says}");
        assert!(why.starts_with(&says), "{slip} gave {why:?}");
    }
    Ok(())
}

/// A saved world finds what players dug, smelted and forged by these (RFC-0053), whatever the file
/// calls the metals.
#[test]
fn what_saved_worlds_know_the_metals_by_stays() {
    let known = MetalTier::ALL.map(|tier| {
        let gear = crate::metal_tiers::crafted_item_type(tier, "Dagger");
        (
            ore_type_for(tier),
            ingot_type_for(tier),
            lodes::vein_type(tier),
            gear,
        )
    });
    let known = known.each_ref().map(|(ore, ingot, vein, gear)| {
        let [vein, gear] = [vein, gear].map(String::as_str);
        [*ore, *ingot, vein, gear]
    });
    assert_eq!(
        known,
        [
            ["SteelOre", "SteelIngot", "SteelVein", "SteelDagger"],
            [
                "LythiniumOre",
                "LythiniumIngot",
                "LythiniumVein",
                "LythiniumDagger"
            ],
            ["IridiumOre", "IridiumIngot", "IridiumVein", "IridiumDagger"],
            ["MithrilOre", "MithrilIngot", "MithrilVein", "MithrilDagger"],
        ]
    );
}

#[test]
fn a_changed_number_changes_the_game() -> Result<(), String> {
    let mut source = SOURCE.to_string();
    for (was, now) in [
        ("name = \"iridium\"", "name = \"star iron\""),
        ("hue = 0x048E", "hue = 0x0021"),
        ("skill = [700, 1050]", "skill = [300, 1050]"),
        ("iron = 70", "iron = 0"),
        ("share = 25, ore = [3, 5]", "share = 20, ore = [3, 5]"),
        ("share = 5, ore = [2, 3]", "share = 80, ore = [7, 9]"),
        ("veins = 4", "veins = 5"),
        ("first = 100", "first = 200"),
    ] {
        source = source.replace(was, now);
    }
    let content = with(&source)?;
    let (metals, rock) = (&content.metals, &content.metals.floor1);
    let iridium = Some(MetalTier::Iridium);
    let ingot = smelting::builtin_type(metals, "IridiumIngot").ok_or("an ingot")?;
    assert_eq!((&*ingot.name, ingot.hue), ("star iron ingot", 0x0021));
    assert_eq!(veins::dug_metal(metals, iridium, 299), None);
    assert_eq!(veins::dug_metal(metals, iridium, 300), iridium);
    let laid: Vec<_> = (0..100)
        .map_while(|nth| lodes::metal_of(rock, nth))
        .collect();
    let of = |tier| laid.iter().filter(|&&laid| laid == tier).count();
    assert_eq!((of(MetalTier::Lythinium), of(MetalTier::Iridium)), (1, 4));
    assert_eq!(lodes::ore_in(rock, MetalTier::Iridium), Some([7, 9]));
    assert_eq!(drop_chance(&metals.essence_drop, 0), 200);

    let config = crate::ShardConfig {
        explorers: true,
        content: std::sync::Arc::new(content),
        ..crate::ShardConfig::default()
    };
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1 has a facet")?;
    let banks = (0..100).flat_map(|x| (0..100).map(move |y| (x, y)));
    let mut banks = banks.map(|bank| veins::vein_metal(&config, floor, bank));
    assert!(banks.all(|metal| metal.is_some()), "no iron is left");
    Ok(())
}
