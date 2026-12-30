//! Tests of `data/recipes.toml` in the shard's content: a wrong entry is refused and the error says
//! which (RFC-0055 step 5c), and what saved worlds know its items by stays.

use crate::Content;
use crate::crafting::Craft;
use crate::recipes::{FILE, SOURCE};

fn with(source: &str) -> Result<Content, String> {
    Content::embedded_but(FILE, Some(source))
}

#[test]
fn a_wrong_recipe_is_refused_and_the_error_says_which() -> Result<(), String> {
    with(SOURCE)?;
    // What is written, what a slip makes of it, and what the error says after the file.
    let slips = [
        ("schema = 1", "schema = 2", "schema 2"),
        ("name = \"stool\"", "nome = \"stool\"", "TOML parse error"),
        (
            "skill = \"carpintaria\"",
            "skill = \"carpentaria\"",
            "crafts Carpentry: no skill \"carpentaria\" in the catalog",
        ),
        (
            "craft = \"alchemy\"",
            "craft = \"carpentry\"",
            "recipe \"MagicWater\": the alchemist's items",
        ),
        (
            "type = \"Log\"\nunit",
            "type = \"Log\"\nshort = 1\nunit",
            "TOML parse error",
        ),
        (
            "type = \"IronIngot\"\nunit",
            "type = \"Log\"\nunit",
            "supplies \"Log\": written twice",
        ),
        (
            "supply = \"Log\" # charred",
            "supply = \"Charcoal\" # charred",
            "recipe \"MiasmaAntidote\": no [[supplies]] table is of \"Charcoal\"",
        ),
        (
            "type = \"Stool\"",
            "type = \"Milking Stool\"",
            "recipe \"Milking Stool\": bad item type",
        ),
        (
            "type = \"Stool\"",
            "type = \"Throne\"",
            "recipe \"Throne\": written twice",
        ),
        (
            "type = \"Stool\"",
            "type = \"Hatchet\"",
            "recipe \"Hatchet\": the shard has an item of this type already",
        ),
        (
            "type = \"Stool\"",
            "type = \"Saw\"",
            "recipe \"Saw\": the shard has an item of this type already",
        ),
        (
            "type = \"Stool\"",
            "type = \"IronIngot\"",
            "recipe \"IronIngot\": the shard has an item of this type already",
        ),
        (
            "type = \"Stool\"",
            "type = \"MithrilIngot\"",
            "recipe \"MithrilIngot\": the shard has an item of this type already",
        ),
        (
            "type = \"Stool\"",
            "type = \"Essence_Rat\"",
            "recipe \"Essence_Rat\": the shard has an item of this type already",
        ),
        (
            "type = \"Stool\"",
            "type = \"MagicStone\"",
            "recipe \"MagicStone\": the shard has an item of this type already",
        ),
        (
            "type = \"Stool\"",
            "type = \"TownAnvil\"",
            "recipe \"TownAnvil\": the shard has an item of this type already",
        ),
        (
            "type = \"Stool\"",
            "type = \"TownForge\"",
            "recipe \"TownForge\": the shard has an item of this type already",
        ),
        (
            "name = \"stool\"",
            "name = \"\"",
            "recipe \"Stool\": no name",
        ),
        (
            "graphic = 0x0A2A",
            "graphic = 0",
            "recipe \"Stool\": no graphic",
        ),
        (
            "unit_weight = 2",
            "unit_weight = 4_000_000_000",
            "recipe \"BarrelStaves\": 5 units of \"Log\" weigh more",
        ),
        (
            "restores_soul = 10",
            "restores_soul = 0",
            "recipe \"MagicWater\": its draught does nothing",
        ),
        (
            "shields_from_miasma = 6000",
            "shields_from_miasma = 0",
            "recipe \"MiasmaAntidote\": its draught does nothing",
        ),
        (
            "skill = [453, 953]",
            "skill = [953, 453]",
            "recipe \"ShortSpear\": skill [953, 453] is upside down",
        ),
        (
            "skill = [453, 953], units = 6",
            "skill = [453, 953], units = 0",
            "recipe \"ShortSpear\": uses nothing up",
        ),
        (
            "draught = { restores_soul = 10 }",
            "",
            "recipe \"MagicWater\": the alchemist's items",
        ),
        (
            "skill = [453, 953], units = 6",
            "skill = [453, 953], units = 6, draught = { restores_soul = 1 }",
            "recipe \"ShortSpear\": the alchemist's items",
        ),
        (
            "label = 1011084 # Bashing\nrecipes = [",
            "label = 1011084\nrecipes = []\n[[crafts.menu]]\nlabel = 1\nrecipes = [",
            "crafts Blacksmithy: Cliloc(1011084) has 0 items, not 1 to 10",
        ),
    ];
    for (written, slip, says) in slips {
        assert_eq!(SOURCE.matches(written).count(), 1, "{written}");
        refused(&SOURCE.replace(written, slip), says)?;
    }
    // Written in two places: the supply and who uses it.
    refused(
        &SOURCE.replace("\"Log\"", "\"Logs\""),
        "recipe \"BarrelStaves\": uses up \"Logs\", which is no item the shard knows",
    )?;
    let alchemy = SOURCE.find("[[crafts]]\ncraft = \"alchemy\"");
    let alchemy = alchemy.ok_or("the alchemist's table")?;
    refused(&SOURCE[..alchemy], "crafts: none is Alchemy")?;
    // The alchemist's table is the last of the file: what follows it is in its menu.
    let antidote = SOURCE.find("[[crafts.menu.recipes]]\ntype = \"MiasmaAntidote\"");
    let antidote = &SOURCE[antidote.ok_or("the antidote")?..];
    refused(
        &format!("{SOURCE}\n{}", antidote.repeat(9)),
        "crafts Alchemy: Text(\"Draughts\") has 11 items, not 1 to 10",
    )?;
    let category = "\n[[crafts.menu]]\nlabel = \"More\"\nrecipes = []\n";
    refused(
        &format!("{SOURCE}{}", category.repeat(10)),
        "crafts Alchemy: 11 categories, not 1 to 10",
    )?;
    let twice = format!(
        "{SOURCE}\n{}",
        SOURCE[alchemy..].replace("type = \"M", "type = \"N")
    );
    refused(&twice, "crafts Alchemy: written twice")
}

fn refused(source: &str, says: &str) -> Result<(), String> {
    let why = with(source).err();
    let why = why.ok_or_else(|| format!("it was read, and not refused as {says}"))?;
    let says = format!("data/{FILE}: {says}");
    assert!(why.starts_with(&says), "{why:?} is not {says:?}");
    Ok(())
}

/// A saved world finds what players made by these (RFC-0053), and what a smith forged of another
/// metal by the metal and these: new ones may come, but none of these goes or changes.
#[test]
fn what_saved_worlds_know_the_recipes_by_stays() {
    let recipes = &Content::test_embedded().recipes;
    for (craft, items) in [
        (
            Craft::Carpentry,
            "BarrelStaves BarrelLid FootStool Stool WoodenChair WoodenBench WoodenThrone Throne \
             Nightstand WritingTable LargeTable WoodenBox SmallCrate MediumCrate LargeCrate \
             WoodenChest ShepherdsCrook QuarterStaff GnarledStaff WoodenShield",
        ),
        (
            Craft::Blacksmithy,
            "RingmailGloves RingmailLegs RingmailArms RingmailChest ChainCoif ChainLegs ChainChest \
             PlateArms PlateGloves PlateGorget PlateLegs PlateChest FemalePlateChest Bascinet \
             CloseHelm Helmet NorseHelm PlateHelm Buckler BronzeShield HeaterShield MetalShield \
             MetalKiteShield WoodenKiteShield Broadsword Cutlass Dagger Katana Kryss Longsword \
             Scimitar VikingSword Axe BattleAxe DoubleAxe ExecutionersAxe LargeBattleAxe \
             TwoHandedAxe WarAxe Bardiche Halberd ShortSpear Spear WarFork HammerPick Mace Maul \
             WarHammer",
        ),
        (Craft::Alchemy, "MagicWater MiasmaAntidote"),
    ] {
        let menu = &recipes.of(craft).menu;
        let made = menu.iter().flat_map(|category| &category.recipes);
        let made: Vec<&str> = made.map(|it| it.item.item_type.as_str()).collect();
        for item_type in items.split_whitespace() {
            assert!(made.contains(&item_type), "{item_type}");
        }
    }
    let skills = Craft::ALL.map(|craft| recipes.of(craft).skill);
    use uo_types::skill_ids::{ALQUIMIA_AGUA_MAGICA, CARPINTARIA, FORJA_LAMINAS};
    assert_eq!(skills, [CARPINTARIA, FORJA_LAMINAS, ALQUIMIA_AGUA_MAGICA]);
}
