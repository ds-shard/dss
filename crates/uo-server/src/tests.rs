//! Tests of the CLI: flags, the config file and how they resolve.

use super::*;
use uo_types::Layer;
use uo_world::{
    CreatureStats, DamageRange, Loot, NpcRole, Purchase, Stats, Temper, Ware, WornLook,
    default_outfit,
};

fn args(list: &[&str]) -> Result<CliArgs, String> {
    parse_args(list.iter().map(ToString::to_string))
}

#[test]
fn defaults_without_config_or_flags() -> Result<(), String> {
    let opts = resolve(args(&[])?, FileConfig::default());
    assert_eq!(opts.bind_addr, SocketAddr::new(DEFAULT_IP, DEFAULT_PORT));
    assert_eq!(opts.shard_name, DEFAULT_SHARD_NAME);
    assert_eq!(opts.data_dir, None);
    assert_eq!(opts.db_path, None);
    assert!(!opts.replay);
    assert_eq!(opts.at_tick, None);
    Ok(())
}

/// What the shard makes of some matter, or has in every world, no table can define: the magic
/// stone, essences and metals, what bars a tunnel, the walls of the city, and the prefabs a world
/// is born with that are more than a look. What is only a look, like the rubble one walks over,
/// the operator may change.
#[test]
fn a_table_of_a_type_the_shard_makes_of_something_is_refused() -> Result<(), String> {
    let table = |item_type: &str| {
        format!("[[item_types]]\ntype = \"{item_type}\"\nname = \"a\"\ngraphic = 1\n")
    };
    for item_type in [
        "MagicStone",
        "Essence_Goblin_Green",
        "SteelIngot",
        "FallenRock",
        "Portcullis",
        "StoneWall",
        "WoodenWall",
        "oak_chest",
        "Human",
    ] {
        let read = FileConfig::parse(&table(item_type), Path::new("."));
        let error = read.err().ok_or(format!("{item_type} was taken"))?;
        assert!(
            error.contains(&format!("item_types \"{item_type}\"")),
            "{error}"
        );
    }
    for item_type in ["WallRubble", "Log", "Coin"] {
        FileConfig::parse(&table(item_type), Path::new("."))?;
    }
    Ok(())
}

#[test]
fn file_values_resolve_relative_paths_against_its_directory() -> Result<(), String> {
    let file = FileConfig::parse(
        "name = \"Dev\"\nip = \"0.0.0.0\"\nport = 2600\ndata_dir = \"../UO\"\ndb_path = \"/abs/w.db\"\n",
        Path::new("/repo"),
    )?;
    let opts = resolve(args(&[])?, file);
    assert_eq!(
        opts.bind_addr,
        "0.0.0.0:2600"
            .parse::<SocketAddr>()
            .map_err(|e| e.to_string())?
    );
    assert_eq!(opts.shard_name, "Dev");
    assert_eq!(opts.data_dir, Some(PathBuf::from("/repo/../UO")));
    assert_eq!(opts.db_path, Some(PathBuf::from("/abs/w.db")));
    assert_eq!(opts.history_retention, Retention::WEEK_THEN_DAILY);
    assert!(opts.auto_create_accounts);
    let file = FileConfig::parse("auto_create_accounts = false\n", Path::new("/repo"))?;
    assert!(!resolve(args(&[])?, file).auto_create_accounts);
    let file = FileConfig::parse(
        "[[creatures]]\nkey = \"rabbit\"\nname = \"a rabbit\"\nbody = 205\nx = 1500\ny = 1625\nz = 10\n\
         range = 8\ncount = 4\ntemper = \"timid\"\n\
         loot = [{ type = \"GoldCoin\", min = 2, max = 5 }, { type = \"Bone\", chance = 30 }]\n",
        Path::new("/repo"),
    )?;
    assert_eq!(
        resolve(args(&[])?, file).creatures,
        vec![CreatureSpawn {
            name: "a rabbit".to_string(),
            key: RuleKey::of("rabbit"),
            body: 205,
            hue: 0,
            temper: Temper::Timid,
            facet: Facet::Felucca,
            home: Point3D::new(1500, 1625, 10),
            range: 8,
            count: 4,
            stats: None,
            poison: None,
            loot: vec![
                Loot {
                    item_type: "GoldCoin".to_string(),
                    chance: 100,
                    min: 2,
                    max: 5,
                },
                Loot {
                    item_type: "Bone".to_string(),
                    chance: 30,
                    min: 1,
                    max: 1,
                },
            ],
        }]
    );
    let file = FileConfig::parse(
        "[[creatures]]\nkey = \"cat\"\nname = \"a cat\"\nbody = 201\nx = 1\ny = 1\nrange = 1\ncount = 1\n\
         str = 9\ndex = 35\ndamage = [1, 2]\nskills = { wrestling = 5, \"resisting_spells\" = 7.5 }\n",
        Path::new("/repo"),
    )?;
    assert_eq!(
        resolve(args(&[])?, file).creatures[0].stats,
        Some(CreatureStats {
            hits: 9,
            stats: Stats {
                str_val: 9,
                dex_val: 35,
                int_val: 50,
            },
            damage: DamageRange { min: 1, max: 2 },
            // A classic name is the catalog skill it stands for; Resisting Spells has none yet.
            skills: vec![(uo_types::skill_ids::BRIGA, 50)],
        }),
        "hits default to Strength and other attributes to 50"
    );
    let file = FileConfig::parse(
        "[[creatures]]\nkey = \"scorpion\"\nname = \"a scorpion\"\nbody = 48\nx = 1\ny = 1\nrange = 1\ncount = 1\n\
         poison = \"greater\"\n",
        Path::new("/repo"),
    )?;
    assert_eq!(resolve(args(&[])?, file).creatures[0].poison, Some(2));
    let file = FileConfig::parse("creatures = []\n", Path::new("/repo"))?;
    assert!(resolve(args(&[])?, file).creatures.is_empty());
    for bad in [
        "[[creatures]]\nkey = \"a\"\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nfacet = 9\n",
        "[[creatures]]\nkey = \"a\"\nname = \"a\"\nbody = 1\nx = 9000\ny = 1\nrange = 1\ncount = 1\n",
        "[[creatures]]\nkey = \"a\"\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\n",
        "[[creatures]]\nkey = \"a\"\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\ntemper = \"angry\"\n",
        "[[creatures]]\nkey = \"a\"\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nhits = 0\n",
        "[[creatures]]\nkey = \"a\"\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\ndamage = [3, 2]\n",
        "[[creatures]]\nkey = \"a\"\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nskills = { cooking = 101 }\n",
        "[[creatures]]\nkey = \"a\"\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nskills = { juggling = 1 }\n",
        "[[creatures]]\nkey = \"a\"\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nloot = [{ type = \"G\", chance = 0 }]\n",
        "[[creatures]]\nkey = \"a\"\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nloot = [{ type = \"G\", min = 0 }]\n",
        "[[creatures]]\nkey = \"a\"\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\nloot = [{ type = \"G\", min = 3, max = 2 }]\n",
        "[[creatures]]\nkey = \"a\"\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\npoison = \"deadlier\"\n",
    ] {
        assert!(FileConfig::parse(bad, Path::new(".")).is_err(), "{bad}");
    }
    let file = FileConfig::parse(
        "[[item_types]]\ntype = \"GoldCoin\"\nname = \"gold coin\"\ngraphic = 3821\n\
         [[items]]\ntype = \"GoldCoin\"\nx = 1497\ny = 1630\nz = 10\namount = 50\n\
         [[items]]\ntype = \"GoldCoin\"\nfacet = 3\nx = 10\ny = 20\nhue = 53\n",
        Path::new("/repo"),
    )?;
    assert_eq!(
        resolve(args(&[])?, file).ground_items,
        GroundItems {
            types: vec![ItemType {
                item_type: "GoldCoin".to_string(),
                name: "gold coin".to_string(),
                graphic: 3821,
                hue: 0,
                weight: 0,
            }],
            placements: vec![
                ItemPlacement {
                    item_type: "GoldCoin".to_string(),
                    facet: Facet::Felucca,
                    at: Point3D::new(1497, 1630, 10),
                    amount: 50,
                    hue: None,
                },
                ItemPlacement {
                    item_type: "GoldCoin".to_string(),
                    facet: Facet::Malas,
                    at: Point3D::new(10, 20, 0),
                    amount: 1,
                    hue: Some(53),
                },
            ],
        }
    );
    let coin = "[[item_types]]\ntype = \"Coin\"\nname = \"a\"\ngraphic = 1\n";
    for bad in [
        "[[item_types]]\ntype = \"gold coin\"\nname = \"a\"\ngraphic = 1\n".to_string(),
        "[[item_types]]\ntype = \"\"\nname = \"a\"\ngraphic = 1\n".to_string(),
        format!("{coin}{coin}"),
        "[[items]]\ntype = \"Coin\"\nx = 1\ny = 1\n".to_string(),
        format!("{coin}[[items]]\ntype = \"Coin\"\nx = 1\ny = 1\nfacet = 9\n"),
        format!("{coin}[[items]]\ntype = \"Coin\"\nx = 9000\ny = 1\n"),
        format!("{coin}[[items]]\ntype = \"Coin\"\nx = 1\ny = 1\namount = 0\n"),
    ] {
        assert!(FileConfig::parse(&bad, Path::new(".")).is_err(), "{bad}");
    }
    let file = FileConfig::parse("history_days = 30\n", Path::new("/repo"))?;
    assert_eq!(
        resolve(args(&[])?, file).history_retention.full,
        Duration::from_secs(30 * 24 * 60 * 60)
    );
    Ok(())
}

/// What a save holds is known by its key (RFC-0053), so a table without one is refused, and told
/// what to write.
#[test]
fn every_creature_person_and_town_needs_a_key() -> Result<(), String> {
    let rabbit = |keys: &str| {
        format!(
            "[[creatures]]\n{keys}name = \"a rabbit\"\nbody = 205\nx = 5\ny = 5\nrange = 1\ncount = 1\n"
        )
    };
    let ada = |keys: &str| format!("[[npcs]]\n{keys}name = \"Ada\"\nx = 5\ny = 5\n");
    let gate = |keys: &str| {
        format!("[[guarded]]\n{keys}name = \"The gate\"\nx1 = 1\ny1 = 1\nx2 = 5\ny2 = 5\n")
    };
    let parse = |text: &str| FileConfig::parse(text, Path::new("."));
    for (table, key) in [(rabbit(""), "rabbit"), (ada(""), "ada"), (gate(""), "gate")] {
        let why = parse(&table).err().unwrap_or_default();
        assert!(why.contains(&format!("key = {key:?}")), "{why}");
    }
    for table in [rabbit, ada, gate] {
        parse(&table("key = \"it\"\n"))?;
        assert!(parse(&table("key = \"Not It\"\n")).is_err());
    }
    // The same key on the same tile twice: nobody could tell whose is whose.
    for table in [rabbit, ada] {
        let twice = table("key = \"it\"\n").repeat(2);
        let why = parse(&twice).err().unwrap_or_default();
        assert!(why.contains("two with the key"), "{why}");
        parse(&twice.replacen("x = 5", "x = 6", 1))?;
    }
    parse(&gate("key = \"it\"\n").repeat(2)).map(|_| ())
}

#[test]
fn guarded_areas_are_checked() -> Result<(), String> {
    let file = FileConfig::parse("guarded = []\n", Path::new("/repo"))?;
    assert!(resolve(args(&[])?, file).guarded.is_empty());
    let file = FileConfig::parse(
        "[[guarded]]\nkey = \"gate\"\nname = \"The gate\"\nx1 = 4400\ny1 = 1040\nx2 = 4520\ny2 = 1200\n",
        Path::new("/repo"),
    )?;
    assert_eq!(
        resolve(args(&[])?, file).guarded,
        vec![GuardedArea {
            name: "The gate".to_string(),
            key: RuleKey::of("gate"),
            facet: Facet::Felucca,
            x1: 4400,
            y1: 1040,
            x2: 4520,
            y2: 1200,
        }]
    );
    for bad in [
        "[[guarded]]\nkey = \"a\"\nname = \"a\"\nx1 = 5\ny1 = 1\nx2 = 5\ny2 = 9\n",
        "[[guarded]]\nkey = \"a\"\nname = \"a\"\nx1 = 1\ny1 = 1\nx2 = 9000\ny2 = 9\n",
        "[[guarded]]\nkey = \"a\"\nname = \"a\"\nfacet = 9\nx1 = 1\ny1 = 1\nx2 = 5\ny2 = 9\n",
        "[[guarded]]\nkey = \"a\"\nname = \"a\"\nx1 = 1\ny1 = 1\nx2 = 5\n",
        "[[creatures]]\nkey = \"a\"\nname = \"a\"\nbody = 1\nx = 1\ny = 1\nrange = 1\ncount = 1\ntemper = \"guard\"\n",
    ] {
        assert!(
            FileConfig::parse(bad, Path::new("/repo")).is_err(),
            "{bad:?} is refused"
        );
    }
    Ok(())
}

/// The only land is Rafdonia (RFC-0033 §1): client data alone grows it, from the seed of the flag,
/// of the file, or the default. Without client data the ground is flat.
#[test]
fn client_data_grows_the_island() -> Result<(), String> {
    let seed = |flags: &[&str], file: &str| {
        let opts = resolve(args(flags)?, FileConfig::parse(file, Path::new("/repo"))?);
        assert!(opts.creatures.is_empty() && opts.guarded.is_empty());
        assert_eq!(opts.live_map, opts.rafdonia_seed.is_some(), "{file}");
        Ok::<_, String>(opts.rafdonia_seed)
    };
    let install = "data_dir = \"UO\"\n";
    let grown = Some(DEFAULT_RAFDONIA_SEED);
    assert_eq!(seed(&[], install)?, grown);
    assert_eq!(seed(&["--data-dir", "/uo"], "")?, grown);
    let five = format!("{install}rafdonia_seed = 5\n");
    assert_eq!(seed(&[], &five)?, Some(5));
    assert_eq!(seed(&["--rafdonia", "9"], &five)?, Some(9));
    assert_eq!(seed(&[], "")?, None);
    assert_eq!(seed(&["--flat"], &five)?, None);
    Ok(())
}

/// The example sets nothing, so a copy of it plays the island as it is; and what it shows in
/// lines that start with `#:` works once they are taken out of the comment.
#[test]
fn the_example_config_parses() -> Result<(), String> {
    let example = include_str!("../../../uo-server.example.toml");
    let opts = resolve(args(&[])?, FileConfig::parse(example, Path::new("."))?);
    let bare = resolve(args(&[])?, FileConfig::default());
    assert_eq!(opts, bare);

    let lines = example
        .lines()
        .map(|line| line.strip_prefix("#: ").unwrap_or(line));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let file = FileConfig::parse(&lines.collect::<Vec<_>>().join("\n"), &root)?;
    let made = |rule: &CreatureSpawn| rule.stats.is_some();
    assert!(!file.creature_spawns.is_empty() && file.creature_spawns.iter().all(made));
    assert_eq!(file.structure_placements.len(), 1);
    assert!(!file.guarded_areas.is_empty());
    assert!(!file.ground_items.placements.is_empty());
    assert!(
        file.npc_spawns
            .iter()
            .any(|npc| npc.name == "Ada the banker" && npc.role == Some(NpcRole::Banker))
    );
    let types: Vec<&str> = file
        .ground_items
        .types
        .iter()
        .map(|t| t.item_type.as_str())
        .collect();
    let vendor = file
        .npc_spawns
        .iter()
        .find(|npc| npc.role == Some(NpcRole::Vendor))
        .ok_or("the example has no vendor")?;
    assert!(
        vendor
            .sells
            .iter()
            .all(|ware| types.contains(&ware.item_type.as_str()))
            && vendor
                .buys
                .iter()
                .all(|purchase| types.contains(&purchase.item_type.as_str())),
        "every ware is an item type the example defines"
    );
    assert!(!vendor.buys.is_empty(), "the example vendor buys too");
    Ok(())
}

/// Cycle 17: `[[structures]]` compiles `data/places/` documents and positions them, and refuses
/// with a clear reason what does not fit or overlaps.
#[test]
fn structures_are_placed_from_blueprints_and_refused_when_they_do_not_fit() -> Result<(), String> {
    let config = |cottage_x: u16, tavern_x: u16| {
        format!(
            "[[structures]]\nplace = \"stone_cottage\"\nfacet = 0\nx = {cottage_x}\ny = 1000\nz = 0\n\
             rotation = 0\n\
             [[structures]]\nplace = \"inn_tavern\"\nfacet = 0\nx = {tavern_x}\ny = 1000\nz = 0\n\
             rotation = 0\n"
        )
    };
    let file = FileConfig::parse(&config(1000, 1020), Path::new("."))?;
    let opts = resolve(args(&[])?, file);
    assert_eq!(opts.structures.len(), 2);
    assert_eq!(opts.structures[0].origin, Point3D::new(1000, 1000, 0));
    assert_eq!(opts.structures[1].origin, Point3D::new(1020, 1000, 0));

    // A building whose footprint runs past the map is refused with the place id and size.
    let why = FileConfig::parse(&config(7164, 1000), Path::new("."))
        .err()
        .unwrap_or_default();
    assert!(
        why.contains("stone_cottage") && why.contains("does not fit"),
        "{why}"
    );
    // Two configured buildings may not share tiles.
    let why = FileConfig::parse(&config(1000, 1004), Path::new("."))
        .err()
        .unwrap_or_default();
    assert!(why.contains("overlaps"), "{why}");
    // A rotation outside 0..=3, an unknown facet and giving both/no sources are refused.
    for (text, expected) in [
        (
            "[[structures]]\nplace = \"stone_cottage\"\nx = 1000\ny = 1000\nrotation = 4\n"
                .to_owned(),
            "rotation 4",
        ),
        (
            "[[structures]]\nplace = \"stone_cottage\"\nfacet = 9\nx = 1000\ny = 1000\n".to_owned(),
            "unknown facet 9",
        ),
        (
            "[[structures]]\nx = 1000\ny = 1000\n".to_owned(),
            "give exactly one of",
        ),
        (
            "[[structures]]\nplace = \"stone_cottage\"\nplace_file = \"x.toml\"\nx = 1000\ny = 1000\n"
                .to_owned(),
            "give exactly one of",
        ),
    ] {
        let why = FileConfig::parse(&text, Path::new("."))
            .err()
            .unwrap_or_default();
        assert!(why.contains(expected), "{expected:?}: {why}");
    }
    Ok(())
}

#[tokio::test]
async fn structures_from_the_config_file_raise_on_a_shard() -> Result<(), String> {
    let text = "[[structures]]\nplace = \"stone_cottage\"\nx = 1000\ny = 1000\n\
                [[structures]]\nplace = \"inn_tavern\"\nx = 1020\ny = 1000\n";
    let opts = resolve(args(&[])?, FileConfig::parse(text, Path::new("."))?);
    let config = ShardConfig {
        structures: opts.structures,
        ..ShardConfig::default()
    };
    let mut shard = uo_world::HeadlessShard::open(config).map_err(|err| err.to_string())?;
    shard.step_default_tick().await;
    let mut names: Vec<_> = shard
        .world()
        .structures()
        .into_iter()
        .map(|structure| structure.blueprint)
        .collect();
    names.sort();
    assert_eq!(names, ["inn_tavern", "stone_cottage"]);
    Ok(())
}

/// Converged Cycle 17 (RFC-0067 §3, §7): `[[structures]]` accepts `place` and `place_file`,
/// validates conflicts, unknown ids, bounds and overlaps, and raises them on a shard.
#[test]
fn structures_are_placed_from_places_documents_and_validated() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tavern_file = root.join("data/places/inn_tavern.toml");
    let config = format!(
        "[[structures]]\nplace = \"stone_cottage\"\nfacet = 0\nx = 1000\ny = 1000\nz = 0\n\
         [[structures]]\nplace_file = \"{}\"\nfacet = 0\nx = 1020\ny = 1000\nz = 0\n",
        tavern_file.display()
    );
    let opts = resolve(args(&[])?, FileConfig::parse(&config, Path::new("."))?);
    assert_eq!(opts.structures.len(), 2);

    for (text, expected) in [
        (
            "[[structures]]\nplace = \"no_such_building\"\nx = 1000\ny = 1000\n".to_owned(),
            "unknown place document",
        ),
        (
            "[[structures]]\nplace = \"stone_cottage\"\nplace_file = \"x.toml\"\nx = 1000\ny = 1000\n"
                .to_owned(),
            "give exactly one of",
        ),
        (
            "[[structures]]\nplace = \"stone_cottage\"\nx = 7164\ny = 1000\n".to_owned(),
            "does not fit",
        ),
        (
            "[[structures]]\nplace = \"stone_cottage\"\nx = 1000\ny = 1000\n\
             [[structures]]\nplace = \"blacksmith\"\nx = 1004\ny = 1000\n"
                .to_owned(),
            "overlaps",
        ),
    ] {
        let why = FileConfig::parse(&text, Path::new("."))
            .err()
            .unwrap_or_default();
        assert!(why.contains(expected), "{expected:?}: {why}");
    }
    Ok(())
}

#[test]
fn npcs_take_a_title_from_their_role_and_clothes_by_default() -> Result<(), String> {
    let file = FileConfig::parse(
        "[[npcs]]
key = \"bo\"
name = \"Bo\"
role = \"banker\"
x = 10
y = 20
         [[npcs]]
key = \"cy\"
name = \"Cy\"
title = \"the tailor\"
body = 0x0191
x = 11
y = 20
         outfit = [{ layer = 0x16, graphic = 0x1F03, hue = 2 }]
         [[npcs]]
key = \"di\"
name = \"Di\"
role = \"vendor\"
x = 12
y = 20
         sells = [{ item_type = \"Torch\", price = 8 }]
         buys = [{ item_type = \"Torch\", price = 4 }]
",
        Path::new("."),
    )?;
    let npcs = resolve(args(&[])?, file).npcs;
    assert_eq!(npcs.len(), 3);
    assert_eq!(npcs[2].name, "Di the vendor");
    assert_eq!(
        npcs[2].sells,
        vec![Ware {
            item_type: "Torch".to_string(),
            price: 8,
            stock: 20
        }]
    );
    assert_eq!(
        npcs[2].buys,
        vec![Purchase {
            item_type: "Torch".to_string(),
            price: 4
        }]
    );
    assert_eq!(npcs[0].name, "Bo the banker");
    assert_eq!(npcs[0].outfit, default_outfit(0x0190));
    assert_eq!((npcs[0].range, npcs[0].body), (2, 0x0190));
    assert_eq!(
        (npcs[1].name.as_str(), npcs[1].role),
        ("Cy the tailor", None)
    );
    assert_eq!(
        npcs[1].outfit,
        vec![WornLook {
            layer: Layer::OuterTorso,
            graphic: 0x1F03,
            hue: 2
        }]
    );
    for bad in [
        "[[npcs]]
key = \"a\"
name = \"a\"
x = 1
y = 1
role = \"thief\"
",
        "[[npcs]]
key = \"a\"
name = \"a\"
x = 1
y = 1
facet = 9
",
        "[[npcs]]
key = \"a\"
name = \"a\"
x = 9000
y = 1
",
        "[[npcs]]
key = \"a\"
name = \"a\"
x = 1
y = 1
outfit = [{ layer = 0x99, graphic = 1 }]
",
        "[[npcs]]
key = \"a\"
name = \"a\"
x = 1
y = 1
outfit = [{ layer = 0x1A, graphic = 0x0E75 }]
",
        "[[npcs]]
key = \"a\"
name = \"a\"
x = 1
y = 1
role = \"vendor\"
",
        "[[npcs]]
key = \"a\"
name = \"a\"
x = 1
y = 1
sells = [{ item_type = \"Torch\", price = 8 }]
",
        "[[npcs]]
key = \"a\"
name = \"a\"
x = 1
y = 1
role = \"vendor\"
sells = [{ item_type = \"Torch\", price = 8, stock = 0 }]
",
        "[[npcs]]
key = \"a\"
name = \"a\"
x = 1
y = 1
buys = [{ item_type = \"Torch\", price = 4 }]
",
        "[[npcs]]
key = \"a\"
name = \"a\"
x = 1
y = 1
role = \"vendor\"
buys = [{ item_type = \"Torch\", price = 0 }]
",
    ] {
        assert!(FileConfig::parse(bad, Path::new(".")).is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn season_and_light_are_checked() -> Result<(), String> {
    let file = FileConfig::parse("season = \"winter\"\nlight = 26\n", Path::new("."))?;
    let sky = resolve(args(&[])?, file).sky;
    assert_eq!((sky.season, sky.fixed_light), (Season::Winter, Some(26)));
    let default = resolve(args(&[])?, FileConfig::parse("", Path::new("."))?).sky;
    assert_eq!(default, SkyConfig::default());
    assert!(FileConfig::parse("season = \"monsoon\"\n", Path::new(".")).is_err());
    assert!(FileConfig::parse("light = 32\n", Path::new(".")).is_err());
    assert!(default.weather);
    let dry = FileConfig::parse("weather = false\n", Path::new("."))?;
    assert!(!resolve(args(&[])?, dry).sky.weather);
    Ok(())
}

#[test]
fn a_player_sees_where_it_looks_unless_the_config_says_otherwise() -> Result<(), String> {
    for (text, on) in [("", true), ("field_of_view = false\n", false)] {
        let file = FileConfig::parse(text, Path::new("."))?;
        assert_eq!(resolve(args(&[])?, file).field_of_view, on, "{text}");
    }
    Ok(())
}

/// Clients are sent the land they do not have, unless told otherwise.
#[test]
fn a_shard_with_land_of_its_own_sends_it() -> Result<(), String> {
    let live = |flags: &[&str], text: &str| -> Result<bool, String> {
        Ok(resolve(args(flags)?, FileConfig::parse(text, Path::new("."))?).live_map)
    };
    assert!(!live(&[], "")?, "the client has every map");
    assert!(live(&[], "live_map = true\n")?);
    assert!(live(&["--rafdonia", "7"], "")?);
    assert!(live(&[], "data_dir = \"UO\"\n")?);
    assert!(!live(&["--flat"], "data_dir = \"UO\"\n")?);
    assert!(!live(&["--rafdonia", "7"], "live_map = false\n")?);
    Ok(())
}

#[test]
fn land_stands_in_for_an_install_only_when_asked() -> Result<(), String> {
    let land = |flags: &[&str], text: &str| -> Result<(bool, Option<u64>, bool), String> {
        let opts = resolve(args(flags)?, FileConfig::parse(text, Path::new("."))?);
        Ok((opts.stand_in_land, opts.rafdonia_seed, opts.live_map))
    };
    assert_eq!(land(&[], "")?, (false, None, false));
    let seed = Some(DEFAULT_RAFDONIA_SEED);
    assert_eq!(land(&[], "stand_in_land = true\n")?, (true, seed, true));
    let flat = land(&["--flat"], "stand_in_land = true\n")?;
    assert_eq!(flat, (false, None, false));
    Ok(())
}

#[test]
fn a_tester_says_where_everyone_lands() -> Result<(), String> {
    let landing = |text: &str| -> Result<Option<Landing>, String> {
        let file = FileConfig::parse(text, Path::new("."))?;
        Ok(resolve(args(&["--flat"])?, file).labyrinth_landing)
    };
    assert_eq!(landing("")?, None, "off by default");
    let asked = landing("labyrinth_landing = [1049, 798]\n")?;
    assert_eq!(asked, Some(Landing::Tile(1049, 798)));
    let nests = landing("labyrinth_landing = \"nests\"\n")?;
    assert_eq!(nests, Some(Landing::Nests));
    assert!(landing("labyrinth_landing = \"nest\"\n").is_err());
    assert!(landing("labyrinth_landing = [1049]\n").is_err());
    Ok(())
}

#[test]
fn a_hurried_labyrinth_plays_the_plaza_on_any_land() -> Result<(), String> {
    let hurry = |text: &str| -> Result<Option<u16>, String> {
        Ok(resolve(args(&["--flat"])?, FileConfig::parse(text, Path::new("."))?).labyrinth_hurry)
    };
    assert_eq!(hurry("")?, None, "off by default");
    assert_eq!(hurry("labyrinth_hurry = 300\n")?, Some(300));
    assert!(hurry("labyrinth_hurry = 5\n").is_err_and(|e| e.contains("at least 40 ticks")));

    let mut flat = uo_world::ShardConfig::default();
    hurry_labyrinth(&mut flat, 300);
    let plaza = flat.labyrinth.ok_or("no plaza on a flat world")?;
    assert_eq!(plaza.blue_at.x, flat.spawn.1.x - 3);
    assert!(flat.explorers);
    assert_eq!(flat.labyrinth_hurry, Some(300));
    let townsfolk = flat.npcs.len();
    assert!(townsfolk > 0);

    let mut island = uo_world::ShardConfig::default();
    uo_world::play_rafdonia_plaza(&mut island, Point3D::new(1200, 1200, 0));
    hurry_labyrinth(&mut island, 300);
    assert_eq!(
        island.labyrinth.map(|plaza| plaza.blue_at),
        Some(Point3D::new(1197, 1200, 0)),
        "Rafdonia's own plaza stays where it is"
    );
    assert_eq!(island.npcs.len(), townsfolk, "and is not peopled twice");
    Ok(())
}

#[test]
fn the_testers_box_lies_unless_turned_off() -> Result<(), String> {
    let config = |text: &str| -> Result<bool, String> {
        Ok(resolve(args(&[])?, FileConfig::parse(text, Path::new("."))?).tester_box)
    };
    assert!(config("")?, "on by default");
    assert!(!config("tester_box = false\n")?);
    assert!(!config("[test]\n")?, "a test shard starts empty");
    assert!(config("tester_box = true\n[test]\n")?);
    Ok(())
}

#[test]
fn the_townsfolk_have_routines_but_for_a_test_shard() -> Result<(), String> {
    let config = |text: &str| -> Result<bool, String> {
        Ok(resolve(args(&[])?, FileConfig::parse(text, Path::new("."))?).routines)
    };
    assert!(config("")?, "on by default");
    assert!(!config("routines = false\n")?);
    assert!(!config("[test]\n")?, "testers find each at its post");
    assert!(config("routines = true\n[test]\n")?);
    Ok(())
}

#[test]
fn minds_are_capped_and_a_test_shard_has_none_unless_it_says_who() -> Result<(), String> {
    let minds = |text: &str| -> Result<MindsConfig, String> {
        Ok(resolve(args(&[])?, FileConfig::parse(text, Path::new("."))?).minds)
    };
    assert_eq!(minds("")?, MindsConfig::default());
    assert_eq!(minds("[test]\n")?.who, Some(Vec::new()));
    let said = minds("[minds]\nwho = [\"banker\"]\ncalls_each = 20\n[test]\n")?;
    assert_eq!(said.who, Some(vec!["banker".to_string()]));
    assert_eq!((said.calls_each, said.calls_in_all), (20, 580));
    assert_eq!(minds("[minds]\nmodel = \"none\"\n")?.model, None);
    assert!(minds("[minds]\nmodel = \"gpt\"\n").is_err());
    Ok(())
}

#[test]
fn autosave_interval_s_overrides_default_and_refuses_zero() -> Result<(), String> {
    let parse = |text: &str| -> Result<Option<Duration>, String> {
        Ok(resolve(args(&[])?, FileConfig::parse(text, Path::new("."))?).autosave_interval)
    };
    assert_eq!(parse("")?, None);
    assert_eq!(
        parse("autosave_interval_s = 10\n")?,
        Some(Duration::from_secs(10))
    );
    assert!(parse("autosave_interval_s = 0\n").is_err_and(|e| e.contains("at least 1")));
    Ok(())
}

#[test]
fn flags_override_file() -> Result<(), String> {
    let file = FileConfig::parse(
        "port = 2600\ndata_dir = \"/uo\"\nname = \"File\"\n",
        Path::new("."),
    )?;
    let opts = resolve(args(&["--port=2700", "--name", "Flag", "--flat"])?, file);
    assert_eq!(opts.bind_addr.port(), 2700);
    assert_eq!(opts.shard_name, "Flag");
    assert_eq!(opts.data_dir, None);

    let file = FileConfig::parse("ip = \"10.0.0.1\"\nport = 2600\n", Path::new("."))?;
    let opts = resolve(args(&["--bind", "127.0.0.1:2593"])?, file);
    assert_eq!(opts.bind_addr.to_string(), "127.0.0.1:2593");

    let opts = resolve(
        args(&["--replay", "--db-path", "w.db"])?,
        FileConfig::default(),
    );
    assert!(opts.replay);
    assert_eq!(opts.db_path, Some(PathBuf::from("w.db")));
    let opts = resolve(args(&["--replay-from=0"])?, FileConfig::default());
    assert_eq!((opts.replay, opts.replay_from), (false, Some(0)));

    let opts = resolve(
        args(&["--at-tick=40", "--db-path", "w.db"])?,
        FileConfig::default(),
    );
    assert_eq!(opts.at_tick, Some(40));
    assert!(!opts.replay);

    let opts = resolve(
        args(&["--rewind-to", "120", "--branch=2", "--db-path", "w.db"])?,
        FileConfig::default(),
    );
    assert_eq!(
        opts.timeline,
        TimelineStart {
            branch: Some(2),
            rewind_to: Some(120)
        }
    );
    let opts = resolve(
        args(&["--add-account", "Ann", "--db-path", "w.db"])?,
        FileConfig::default(),
    );
    assert_eq!(opts.account, Some(AccountAction::Add("Ann".to_string())));
    let opts = resolve(args(&["--reset-password=Ann"])?, FileConfig::default());
    assert_eq!(
        opts.account,
        Some(AccountAction::ResetPassword("Ann".to_string()))
    );
    let opts = resolve(args(&["--branches"])?, FileConfig::default());
    assert!(opts.branches);
    assert_eq!(opts.timeline, TimelineStart::default());
    Ok(())
}

#[test]
fn describes_branches() {
    let main = Branch {
        id: 0,
        fork: None,
        head_tick: 412,
        active: false,
    };
    assert_eq!(
        describe_branch(&main),
        "branch 0: main timeline, up to tick 412"
    );
    let fork = Branch {
        id: 3,
        fork: Some(uo_world::Fork {
            parent: 0,
            op_id: 900,
            tick: 300,
        }),
        head_tick: 350,
        active: true,
    };
    assert_eq!(
        describe_branch(&fork),
        "branch 3: forked from branch 0 at tick 300, up to tick 350, active"
    );
}

#[test]
fn rejects_unknown_keys_and_flags() {
    assert!(FileConfig::parse("bnid = \"x\"\n", Path::new(".")).is_err());
    assert!(args(&["--nope"]).is_err());
    assert!(args(&["--port"]).is_err());
    assert!(args(&["--at-tick", "soon"]).is_err());
    assert!(args(&["--replay", "--at-tick", "3"]).is_err());
    assert!(args(&["--replay", "--replay-from", "0"]).is_err());
    assert!(args(&["--replay-from", "0", "--rewind-to", "3"]).is_err());
    assert!(args(&["--replay-from", "soon"]).is_err());
    assert!(args(&["--branches", "--replay"]).is_err());
    assert!(args(&["--branch", "main"]).is_err());
    assert!(args(&["--rewind-to", "3", "--at-tick", "3"]).is_err());
    assert!(args(&["--branch", "1", "--branches"]).is_err());
    assert!(args(&["--add-account"]).is_err());
    assert!(args(&["--add-account", "Ann", "--replay"]).is_err());
    assert!(args(&["--reset-password", "Ann", "--rewind-to", "3"]).is_err());
}

#[test]
fn map_edits_come_from_the_file_or_the_command_line() -> Result<(), String> {
    let parse = || FileConfig::parse("map_edits = \"world\"\n", Path::new("/repo"));
    let edits = |list: &[&str], file| Ok::<_, String>(resolve(args(list)?, file).map_edits);
    assert_eq!(edits(&[], parse()?)?, Some(PathBuf::from("/repo/world")));
    let flag = ["--map-edits", "mine"];
    assert_eq!(edits(&flag, parse()?)?, Some(PathBuf::from("mine")));
    assert_eq!(edits(&[], FileConfig::default())?, None);
    assert!(args(&["--map-edits"]).is_err());

    // A flat world has no land to grow or edit, whatever the file sets.
    let text = "data_dir = \"UO\"\nrafdonia_seed = 5\nmap_edits = \"world\"\n";
    let flat = resolve(
        args(&["--flat"])?,
        FileConfig::parse(text, Path::new("/repo"))?,
    );
    let land = (flat.data_dir, flat.rafdonia_seed, flat.map_edits);
    assert_eq!(land, (None, None, None));
    Ok(())
}

#[test]
fn export_maps_takes_a_folder_and_excludes_every_other_mode() -> Result<(), String> {
    let file = FileConfig::parse("data_dir = \"UO\"\nrafdonia_seed = 5\n", Path::new("/repo"))?;
    let opts = resolve(args(&["--export-maps", "maps"])?, file);
    assert_eq!(opts.export_maps, Some(PathBuf::from("maps")));
    assert_eq!(opts.data_dir, Some(PathBuf::from("/repo/UO")));
    assert_eq!(opts.rafdonia_seed, Some(5));
    let opts = resolve(args(&[])?, FileConfig::default());
    assert_eq!(opts.export_maps, None);

    assert!(args(&["--export-maps"]).is_err());
    for other in [
        &["--replay"][..],
        &["--replay-from", "0"],
        &["--at-tick", "3"],
        &["--branches"],
        &["--branch", "1"],
        &["--rewind-to", "3"],
        &["--add-account", "Ann"],
        &["--reset-password", "Ann"],
    ] {
        let both = [&["--export-maps", "maps"], other].concat();
        match args(&both) {
            Ok(_) => return Err(format!("{both:?} is accepted")),
            Err(err) => assert!(
                err.contains("--export-maps") && err.contains(other[0]),
                "{both:?}: {err}"
            ),
        }
    }
    Ok(())
}

#[test]
fn a_test_table_makes_a_test_shard() -> Result<(), String> {
    let file = FileConfig::parse(
        "[test]\n[[test.accounts]]\nname = \"tester1\"\npassword = \"secret1\"\n\
         characters = [\"Tester One\"]\n[[test.accounts]]\nname = \"tester2\"\n\
         password = \"secret2\"\n",
        Path::new("/repo"),
    )?;
    let accounts = resolve(args(&[])?, file)
        .test_accounts
        .ok_or("no test accounts")?;
    assert_eq!(
        accounts,
        [
            SeedAccount {
                name: "tester1".to_string(),
                password: "secret1".to_string(),
                characters: vec!["Tester One".to_string()],
            },
            SeedAccount {
                name: "tester2".to_string(),
                password: "secret2".to_string(),
                characters: Vec::new(),
            },
        ]
    );
    assert_eq!(
        resolve(args(&[])?, FileConfig::default()).test_accounts,
        None
    );
    assert!(FileConfig::parse("[test]\nseed = 1\n", Path::new(".")).is_err());

    let mut config = ShardConfig::default();
    let db_path = make_test_shard(&mut config, accounts.clone())?;
    assert!(db_path.starts_with(env::temp_dir()) && !db_path.exists());
    assert_eq!(config.db_path.as_deref(), Some(db_path.as_path()));
    assert!(!config.auto_create_accounts);
    assert_eq!(config.history_retention, None);
    assert_eq!(config.seed_accounts, accounts);
    if let Some(dir) = db_path.parent() {
        fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
    }

    let mut config = ShardConfig::default();
    config.net.bind_addr = "0.0.0.0:2593".parse().map_err(|e| format!("{e}"))?;
    assert!(
        make_test_shard(&mut config, Vec::new()).is_err(),
        "not loopback"
    );
    let mut config = ShardConfig {
        db_path: Some(env::current_exe().map_err(|e| e.to_string())?),
        ..ShardConfig::default()
    };
    assert!(
        make_test_shard(&mut config, Vec::new()).is_err(),
        "not fresh"
    );
    Ok(())
}
