//! Tests of `data/rafdonia/plaza.toml` in the shard's content: a shard opens on it, a wrong entry
//! is refused and the error says which (RFC-0055 step 5a), and what saved worlds know its people,
//! items and beasts by stays.

use std::net::SocketAddr;
use std::sync::Arc;

use super::plaza::PLAZA;
use crate::plaza_file::{FILE, Plaza, SOURCE};
use crate::{Content, MAX_WARES, ShardConfig, play_rafdonia_plaza, spawn_shard};

/// The smallest shop of the file, whole.
const CITY_TAILOR: &str = "\
[[shops]]
key = \"city_tailor\"
sells = [
    { item_type = \"Bandage\", price = 5, stock = 200 },
]
";

/// Opens a shard that plays the plaza `source` writes, and closes it again.
async fn open_with(source: &str) -> Result<(), String> {
    let content = Content::embedded_but(FILE, Some(source))?;
    let mut config = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    config.content = Arc::new(content);
    play_rafdonia_plaza(&mut config, PLAZA);
    let shard = spawn_shard(config).await.map_err(|err| err.to_string())?;
    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn a_wrong_entry_is_refused_and_the_error_says_which() -> Result<(), String> {
    open_with(SOURCE).await?;
    let bandage = "    { item_type = \"Bandage\", price = 5, stock = 200 },\n";
    let too_many = format!(
        "[[shops]]\nkey = \"city_tailor\"\nsells = [\n{}]\n",
        bandage.repeat(MAX_WARES + 1)
    );
    let too_many_says = format!(
        "shops \"city_tailor\": sells {} wares, at most {MAX_WARES}",
        MAX_WARES + 1
    );
    // What is written, what a slip makes of it, and what the error says after the file.
    let slips = [
        ("schema = 1", "schema = 2", "schema 2"),
        ("name = \"Brom\"", "nome = \"Brom\"", "TOML parse error"),
        ("key = \"banker\"", "key = \"Banker\"", "npcs \"Ruy\": key"),
        (
            "key = \"banker\"",
            "key = \"priest\"",
            "npcs \"Ruy the banker\": another has the key \"priest\"",
        ),
        (
            "role = \"banker\"",
            "role = \"bank\"",
            "npcs \"Ruy\": unknown role \"bank\"",
        ),
        (
            "at = [4, -4]",
            "at = [2, -4]",
            "npcs \"Brom the blacksmith\": something stands at (2, -4) already",
        ),
        (
            "activity = \"errand\"",
            "activity = \"work\"",
            "npcs \"Tobias\": day Work",
        ),
        (
            "\"ferreiro\"",
            "\"Ferreiro\"",
            "npcs \"Brom\": called \"Ferreiro\": one word",
        ),
        (
            "\"botica\"",
            "\"botica \"",
            "npcs \"Nadia\": called \"botica \": one word",
        ),
        (
            "\"estalagem\"",
            "\"estalagem da praça\"",
            "npcs \"Tobias\": called \"estalagem da praça\": one word",
        ),
        (
            // The banker's bed, where the exchange broker sleeps.
            "at = [6, 20]",
            "at = [-6, 20]",
            "npcs \"Ruy the banker\": day Sleep: (-6, 20) is somebody's",
        ),
        (
            // The innkeeper's errand, at the blacksmith's post.
            "at = [3, 8]",
            "at = [4, -4]",
            "npcs \"Tobias the innkeeper\": day Errand: (4, -4) is somebody's",
        ),
        (
            "from = 17, until = 18",
            "from = 17, until = 24",
            "npcs \"Tobias\": day Errand",
        ),
        (
            "\"Katana\", price = 33, stock = 20",
            "\"Katana\", price = 33, stock = 0",
            "npcs \"Goran\": Katana has no stock",
        ),
        (
            "\"Katana\", price = 33",
            "\"Katana\", price = 0",
            "npcs \"Goran the weaponsmith\": sells \"Katana\" for nothing",
        ),
        (
            "\"Katana\"",
            "\"Katanna\"",
            "npcs \"Goran the weaponsmith\": sells \"Katanna\", which is no item",
        ),
        (
            "\"Katana\"",
            "\"Dagger\"",
            "npcs \"Goran the weaponsmith\": sells \"Dagger\" twice",
        ),
        (
            "key = \"armorer\"",
            "key = \"armourer\"",
            "npcs: no vendor has the key \"armorer\"",
        ),
        (
            "key = \"city_baker\"",
            "key = \"city_bakery\"",
            "shops \"city_bakery\": no such shop",
        ),
        (
            "key = \"city_baker\"",
            "key = \"city_tailor\"",
            "shops \"city_tailor\": written twice",
        ),
        (
            "key = \"city_tailor\"\nsells = [\n    { item_type = \"Bandage\"",
            "key = \"city_tailor\"\nsells = [\n    { item_type = \"Bandaid\"",
            "shops \"city_tailor\": sells \"Bandaid\", which is no item",
        ),
        (
            "key = \"city_tailor\"\nsells = [\n    { item_type = \"Bandage\", price = 5",
            "key = \"city_tailor\"\nsells = [\n    { item_type = \"Bandage\", price = 0",
            "shops \"city_tailor\": sells \"Bandage\" for nothing",
        ),
        (
            "key = \"city_tailor\"\nsells = [\n    { item_type = \"Bandage\", price = 5, stock = 200",
            "key = \"city_tailor\"\nsells = [\n    { item_type = \"Bandage\", price = 5, stock = 0",
            "shops \"city_tailor\": Bandage has no stock",
        ),
        (CITY_TAILOR, "", "shops: none has the key \"city_tailor\""),
        (
            CITY_TAILOR,
            "[[shops]]\nkey = \"city_tailor\"\nsells = []\n",
            "shops \"city_tailor\": sells nothing",
        ),
        (CITY_TAILOR, &too_many, &too_many_says),
        (
            "key = \"city_tailor\"\n",
            "key = \"city_tailor\"\nkeeper = \"Ana\"\n",
            "TOML parse error",
        ),
        (
            "key = \"city_carpenter\"\nsells = [\n    { item_type = \"Saw\"",
            "key = \"city_carpenter\"\nsells = [\n    { item_type = \"Hatchet\"",
            "shops \"city_carpenter\": sells \"Hatchet\" twice",
        ),
        (
            "[[items]]\ntype = \"TownAnvil\"",
            "[[items]]\ntype = \"Anvil\"",
            "items \"Anvil\": no [[item_types]]",
        ),
        (
            "graphic = 0x0FB1",
            "graphic = 0x0FB2",
            "item_types \"TownForge\": missing, or its graphic",
        ),
        (
            "damage = [8, 14]",
            "damage = [14, 8]",
            "creatures \"a forest ostard\": damage [14, 8] is upside down",
        ),
        (
            "key = \"horse\"",
            "key = \"mustang\"",
            "creatures: none has the key \"horse\"",
        ),
    ];
    for (written, slip, says) in slips {
        assert_eq!(SOURCE.matches(written).count(), 1, "{written}");
        let why = open_with(&SOURCE.replace(written, slip)).await.err();
        let why = why.ok_or_else(|| format!("a shard opened with {slip}"))?;
        let says = format!("data/rafdonia/plaza.toml: {says}");
        assert!(why.starts_with(&says), "{slip} gave {why:?}");
    }
    Ok(())
}

/// A saved world finds its people, items and beasts by these (RFC-0053): new ones may come, but
/// none of these goes or changes.
#[test]
fn what_saved_worlds_know_the_plaza_by_stays() {
    let Plaza {
        people,
        item_types,
        herds,
        ..
    } = &Content::test_embedded().plaza;
    let people: Vec<&str> = people.iter().map(|it| it.npc.key.as_str()).collect();
    for key in [
        "priest",
        "innkeeper",
        "tax_collector",
        "blacksmith",
        "stablemaster",
        "exchange_broker",
        "banker",
        "armorer",
        "weaponsmith",
        "apothecary",
    ] {
        assert!(people.contains(&key), "{key}");
    }
    let types: Vec<&str> = item_types.iter().map(|it| it.item_type.as_str()).collect();
    for item_type in ["TownAnvil", "TownForge"] {
        assert!(types.contains(&item_type), "{item_type}");
    }
    let herds: Vec<&str> = herds.iter().map(|it| it.rule.key.as_str()).collect();
    for key in [
        "horse",
        "llama",
        "forest_ostard",
        "pack_horse",
        "pack_llama",
    ] {
        assert!(herds.contains(&key), "{key}");
    }
}
