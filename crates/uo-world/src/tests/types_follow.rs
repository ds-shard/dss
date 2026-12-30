//! Tests of a saved world that opens on other data (RFC-0055 step 2): the types and essences it
//! has follow what the shard defines now, and so does what players hold of them, but for its wear.
//! A shard whose data did not change defines nothing again.

use std::path::{Path, PathBuf};

use uo_data::places::Places;
use uo_ecsr::{EcsrWorld, MaterialProps, MaterialState};

use super::portals::run;
use super::*;
use crate::floor1::MAGIC_STONE;
use crate::metal_tiers::{MetalTier, spec_for};
use crate::skills_catalog::EMBEDDED_SKILLS_TOML;
use crate::{Content, ItemType, catalog};

const SWORD: &str = "MithrilBroadsword";
/// Wood, which is no weapon ([`crate::rubble`]).
const WRECK: &str = "Wreck";

/// A database of its own under the temporary directory, gone with it.
struct Saved(PathBuf);

impl Saved {
    fn new(name: &str) -> Self {
        let file = format!("uo-world-types-{name}-{}.db", std::process::id());
        let saved = Self(std::env::temp_dir().join(file));
        saved.clear();
        saved
    }

    fn clear(&self) {
        for end in ["", "-wal", "-shm", ".lock"] {
            let mut file = self.0.clone().into_os_string();
            file.push(end);
            let _ = std::fs::remove_file(file);
        }
    }

    /// The world as the last shard left it.
    fn world(&self) -> Result<EcsrWorld, String> {
        let db = WorldDb::open(&self.0).map_err(|e| e.to_string())?;
        let world = db.load_world().map_err(|e| e.to_string())?;
        EcsrWorld::from_snapshot(&world.ok_or("a world")?).map_err(|e| e.to_string())
    }

    /// Every type defined since the world began, in the log's order.
    fn defined(&self) -> Result<Vec<GameCommand>, String> {
        let db = WorldDb::open(&self.0).map_err(|e| e.to_string())?;
        let logged = db.commands_after(0).map_err(|e| e.to_string())?;
        let commands = logged.into_iter().map(|logged| logged.record.command);
        let defines = |command: &GameCommand| {
            matches!(
                command,
                GameCommand::DefineItemType { .. }
                    | GameCommand::DefineMagicStone { .. }
                    | GameCommand::DefineMaterialPrefab { .. }
                    | GameCommand::DefineEssence { .. }
            )
        };
        Ok(commands.filter(defines).collect())
    }

    /// Opens a shard on it, as `uo-server` does, and shuts it down. Returns the types it defined.
    async fn opens(&self, config: &ShardConfig) -> Result<Vec<GameCommand>, String> {
        let before = self.defined()?.len();
        let shard = spawn_shard(ShardConfig {
            db_path: Some(self.0.clone()),
            ..config.clone()
        });
        let shard = shard.await.map_err(|e| e.to_string())?;
        shard.shutdown_and_wait().await;
        Ok(self.defined()?.split_off(before))
    }
}

impl Drop for Saved {
    fn drop(&mut self) {
        self.clear();
    }
}

fn config() -> ShardConfig {
    ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)))
}

/// The embedded content, with `now` for `was` in the Labyrinth's catalog.
fn content_with(was: &str, now: &str) -> Result<Arc<Content>, String> {
    let labyrinth = catalog::SOURCE.replacen(was, now, 1);
    assert_ne!(labyrinth, catalog::SOURCE, "the catalog has no {was:?}");
    let content = Content::from_sources(
        &labyrinth,
        Places::raw_source,
        crate::recipes::SOURCE,
        EMBEDDED_SKILLS_TOML,
    )?;
    Ok(Arc::new(content))
}

/// The shard of `config` on the database at `path`, before its first tick.
fn shard_on(path: &Path, config: ShardConfig) -> Result<Box<ShardState>, String> {
    let (mut db, recovery) =
        open_db(Some(path), TimelineStart::default()).map_err(|e| e.to_string())?;
    let (world, tick) =
        build_world(db.as_mut(), recovery.as_ref(), Some(path)).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(1 << 16);
    Ok(Box::new(ShardState::new(
        config,
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence { db, world, tick },
    )))
}

/// Ann, with a backpack.
fn ann(state: &mut ShardState) -> Result<(Serial, Serial), String> {
    let create = GameCommand::CreateCharacter {
        account: 7,
        slot: 0,
        name: "Ann".to_string(),
        look: None,
    };
    let ann = run(state, create)?.ok_or("a character")?;
    state.ensure_backpack(ann);
    let (pack, _) = state.backpack_of(ann).ok_or("a backpack")?;
    Ok((ann, pack))
}

fn put_in(
    state: &mut ShardState,
    container: Serial,
    item_type: &str,
    amount: u16,
) -> Result<Serial, String> {
    let item = GameCommand::SpawnItemIn {
        item_type: item_type.to_string(),
        container,
        at: Point3D::new(60, 80, 0),
        amount,
        hue: None,
    };
    run(state, item)?.ok_or_else(|| item_type.to_string())
}

/// Ticks, saves and stops the shard.
async fn stop(mut state: Box<ShardState>) {
    state.run_tick(0.05).await;
    assert!(state.save_world());
}

#[tokio::test]
async fn a_saved_magic_stone_takes_the_name_the_catalog_gives_it_now() -> Result<(), String> {
    let saved = Saved::new("stone");
    let mut state = shard_on(&saved.0, config())?;
    let (_, pack) = ann(&mut state)?;
    assert!(state.ensure_builtin_type(MAGIC_STONE));
    let stones = put_in(&mut state, pack, MAGIC_STONE, 5)?;
    stop(state).await;
    let name = |world: &EcsrWorld| world.entity_name(stones);
    assert_eq!(name(&saved.world()?).as_deref(), Some("magic stone"));

    let mut renamed = config();
    renamed.content = content_with("name = \"magic stone\"", "name = \"mana stone\"")?;
    let defined = saved.opens(&renamed).await?;
    let world = saved.world()?;
    assert_eq!(name(&world).as_deref(), Some("mana stone"));
    assert_eq!(world.item_stack(stones).map(|it| it.amount), Ok(5));
    assert!(
        matches!(&defined[..], [GameCommand::DefineMagicStone { name, .. }] if name == "mana stone"),
        "{defined:?}"
    );
    assert_eq!(saved.opens(&renamed).await?, [], "it already has it");
    Ok(())
}

/// The metals are still tables of the code, so it is the saved world that has another mithril: a
/// shard of the day it was softer, or tougher, forged the swords. Each keeps the points it had
/// lost, whatever its metal can lose now, and so does other matter, wet or dry.
#[tokio::test]
async fn a_forged_sword_follows_its_metal_and_keeps_its_wear() -> Result<(), String> {
    let now = spec_for(MetalTier::Mithril);
    let (wreck, wood) = crate::rubble::builtin_type(WRECK).ok_or("a wreck")?;
    // The most a piece could lose, then what each had lost and what it has lost now.
    let cases: [(u16, &[(u16, u16)]); 2] = [
        (600, &[(0, 0), (137, 137), (599, 599)]),
        // One that had lost more than mithril can lose now is a point from breaking.
        (
            3_000,
            &[(0, 0), (137, 137), (949, 949), (950, 949), (2_999, 949)],
        ),
    ];
    for (most, swords) in cases {
        let saved = Saved::new(&format!("sword-{most}"));
        let mut state = shard_on(&saved.0, config())?;
        let (_, pack) = ann(&mut state)?;
        let old = |name: &str, props: MaterialProps| GameCommand::DefineMaterialPrefab {
            name: name.to_string(),
            display_name: format!("old {name}"),
            graphic: 0x0F5E,
            hue: 0x0099,
            weight: 60,
            props: MaterialProps {
                max_integrity: most,
                ..props
            },
        };
        run(&mut state, old(SWORD, now.props))?;
        run(&mut state, old(WRECK, wood))?;
        let mut pieces = Vec::new();
        let forged = swords.iter().map(|&(had, has)| (SWORD, had, has, 0));
        for (item_type, had, has, wetness) in forged.chain([(WRECK, 40, 40, 700)]) {
            let piece = put_in(&mut state, pack, item_type, 1)?;
            let whole = state.world.material_state(piece).ok().flatten();
            let whole = whole.ok_or("its state")?;
            let worn = MaterialState {
                integrity: whole.integrity - had,
                wetness,
                ..whole
            };
            let set = state.world.set_material_state(piece, worn);
            set.map_err(|e| e.to_string())?;
            pieces.push((piece, has));
        }
        stop(state).await;

        let defined = saved.opens(&config()).await?;
        let names = defined.iter().map(|command| match command {
            GameCommand::DefineMaterialPrefab { name, .. } => name.as_str(),
            _ => "another",
        });
        assert_eq!(names.collect::<Vec<_>>(), [SWORD, WRECK], "of {most}");
        let world = saved.world()?;
        for &(piece, has) in &pieces {
            let props = world.material_props(piece).map_err(|e| e.to_string())?;
            let props = props.ok_or("its matter")?;
            let state = world.material_state(piece).map_err(|e| e.to_string())?;
            let left = state.ok_or("its state")?.integrity;
            assert_eq!(left, props.max_integrity - has, "{piece} of {most}");
        }
        let (whole, _) = pieces[0];
        assert_eq!(world.metal_wear(whole), Some(0), "nothing for a smith");
        assert_eq!(world.material_props(whole), Ok(Some(now.props)));
        let name = world.entity_name(whole);
        assert_eq!(name.as_deref(), Some("mithril broadsword"));
        let look = world.item_stack(whole).map_err(|e| e.to_string())?;
        assert_eq!(look.hue, now.hue);
        assert_ne!(look.weight, 60);
        let (wet, _) = pieces[pieces.len() - 1];
        assert_eq!(world.entity_name(wet), Some(wreck.name.clone()));
        assert_eq!(saved.opens(&config()).await?, [], "a second boot");
        let again = saved.world()?;
        for &(piece, _) in &pieces {
            assert_eq!(again.material_state(piece), world.material_state(piece));
        }
    }
    Ok(())
}

/// An essence on the ground and the kind of the next one to drop are what the catalog says now.
#[tokio::test]
async fn a_saved_essence_grants_what_the_catalog_says_now() -> Result<(), String> {
    let saved = Saved::new("essence");
    let mut state = shard_on(&saved.0, config())?;
    let kind = "Essence_Goblin_Green";
    let essence = Content::test_embedded().catalog.essence(kind);
    let essence = essence.ok_or("the goblin's essence")?;
    run(&mut state, essence.define())?;
    let (facet, pos) = state.config.spawn;
    let drop = GameCommand::SpawnEssenceDrop {
        prefab: kind.to_string(),
        facet,
        pos,
        expires_tick: 1_000_000,
    };
    let drop = run(&mut state, drop)?.ok_or("a drop")?;
    stop(state).await;

    let mut dearer = config();
    dearer.content = content_with(
        "actives = [1]\nsoul_cost = 3",
        "actives = [1]\nsoul_cost = 4",
    )?;
    assert_eq!(saved.opens(&dearer).await?.len(), 1);
    let cost = |world: &EcsrWorld| world.essence_props(drop).map(|props| props.soul_cost);
    assert_eq!(cost(&saved.world()?), Some(4));
    assert_eq!(saved.opens(&dearer).await?, []);
    Ok(())
}

/// A shard on the database of `saved` that boots and plays two ticks. Returns the types that
/// defined.
async fn plays(saved: &Saved, config: &ShardConfig) -> Result<Vec<GameCommand>, String> {
    let before = saved.defined()?.len();
    let mut state = shard_on(&saved.0, config.clone())?;
    state.follow_the_content();
    state.run_tick(0.05).await;
    stop(state).await;
    Ok(saved.defined()?.split_off(before))
}

/// Every type and essence the shard defines itself is in the world, and a boot on the same data
/// defines none of them again. Nor does one on a new world.
#[tokio::test]
async fn a_boot_on_the_same_data_defines_nothing() -> Result<(), String> {
    let saved = Saved::new("same");
    let state = shard_on(&saved.0, config())?;
    stop(state).await;
    assert_eq!(saved.opens(&config()).await?, [], "a new world");

    let mut state = shard_on(&saved.0, config())?;
    let catalog = &Content::test_embedded().catalog;
    for kind in &catalog.essences {
        run(&mut state, kind.define())?;
    }
    let parts = catalog
        .item_types
        .iter()
        .map(|part| part.item_type.as_str());
    // One of each system that defines types.
    let own = [
        MAGIC_STONE,
        "Anvil",
        "Bandage",
        "Broadsword",
        "FallenRock",
        "FragmentStone",
        "GoldCoin",
        "IronIngot",
        "IronOre",
        "MagicWater",
        "MithrilIngot",
        "MithrilOre",
        "MithrilVein",
        "Pickaxe",
        "RiftMonument",
        "Saw",
        SWORD,
    ];
    for item_type in parts.chain(own) {
        assert!(state.ensure_builtin_type(item_type), "{item_type}");
    }
    stop(state).await;
    let first = saved.world()?.snapshot();
    for _ in 0..2 {
        assert_eq!(saved.opens(&config()).await?, []);
    }
    assert_eq!(saved.world()?.snapshot().prefabs, first.prefabs);
    Ok(())
}

/// A shard that plays the plaza has types of the configuration and its own, and boot after boot
/// defines none of them twice.
#[tokio::test]
async fn a_shard_with_the_plaza_defines_each_type_once() -> Result<(), String> {
    let saved = Saved::new("plaza");
    let mut plaza = config();
    let at = plaza.spawn.1;
    crate::plaza::play_rafdonia_plaza(&mut plaza, at);
    for _ in 0..3 {
        plays(&saved, &plaza).await?;
    }
    let defined = saved.defined()?;
    let mut types = BTreeSet::new();
    for command in &defined {
        let (GameCommand::DefineItemType {
            item_type: name, ..
        }
        | GameCommand::DefineMagicStone {
            item_type: name, ..
        }
        | GameCommand::DefineMaterialPrefab { name, .. }
        | GameCommand::DefineEssence { name, .. }) = command
        else {
            continue;
        };
        assert!(types.insert(name), "{name} twice: {defined:?}");
    }
    assert!(types.contains(&"TownAnvil".to_string()), "{types:?}");
    Ok(())
}

/// What `[[item_types]]` lists is the operator's, whichever came first, and neither shard's own
/// type nor the operator's is defined again at every boot. Once the operator lists it no more, the
/// type is the shard's again.
#[tokio::test]
async fn a_type_the_configuration_lists_is_the_configurations() -> Result<(), String> {
    let saved = Saved::new("listed");
    let mut state = shard_on(&saved.0, config())?;
    assert!(state.ensure_builtin_type("Pickaxe"));
    stop(state).await;
    let mut listed = config();
    listed.item_types = vec![ItemType {
        item_type: "Pickaxe".to_string(),
        name: "royal pickaxe".to_string(),
        graphic: 0x0E86,
        hue: 0x0035,
        weight: 5,
    }];
    let named = |commands: &[GameCommand]| {
        let names = commands.iter().map(|command| match command {
            GameCommand::DefineItemType { name, .. } => name.clone(),
            other => format!("{other:?}"),
        });
        names.collect::<Vec<_>>()
    };
    assert_eq!(named(&plays(&saved, &listed).await?), ["royal pickaxe"]);
    for _ in 0..2 {
        assert_eq!(plays(&saved, &listed).await?, []);
    }
    assert_eq!(named(&plays(&saved, &config()).await?), ["pickaxe"]);
    assert_eq!(plays(&saved, &config()).await?, []);
    Ok(())
}

/// Several types that changed are defined again in the order of their names, and the commands
/// replay to the same world.
#[tokio::test]
async fn what_changed_is_defined_by_name_and_replays() -> Result<(), String> {
    let saved = Saved::new("order");
    let mut state = shard_on(&saved.0, config())?;
    let mut old = Vec::new();
    for (item_type, name) in [
        ("Saw", "old saw"),
        ("GoldCoin", "old coin"),
        ("Log", "old log"),
    ] {
        let ours = crate::harvest::builtin_command(
            &state.config.content.catalog,
            &state.config.content.recipes,
            item_type,
        );
        assert!(ours.is_some(), "{item_type}");
        old.push(ItemType {
            item_type: item_type.to_string(),
            name: name.to_string(),
            graphic: 1,
            hue: 0,
            weight: 1,
        });
    }
    for old in old {
        run(&mut state, old.define())?;
    }
    let (_, pack) = ann(&mut state)?;
    let softer = GameCommand::DefineMaterialPrefab {
        name: SWORD.to_string(),
        display_name: "old sword".to_string(),
        graphic: 1,
        hue: 0,
        weight: 1,
        props: MaterialProps {
            max_integrity: 600,
            ..spec_for(MetalTier::Mithril).props
        },
    };
    run(&mut state, softer)?;
    let swords = [
        put_in(&mut state, pack, SWORD, 1)?,
        put_in(&mut state, pack, SWORD, 1)?,
    ];
    stop(state).await;

    let mut state = shard_on(&saved.0, config())?;
    state.follow_the_content();
    state.run_tick(0.05).await;
    let db = state.db.as_ref().ok_or("a database")?;
    let source = db.load_replay().map_err(|e| e.to_string())?;
    let rules = crate::tick::rules(&state.config, 0);
    let (report, world) = crate::replay::replay(&source.ok_or("a checkpoint")?, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    assert!(swords.iter().all(|&it| world.metal_wear(it) == Some(0)));
    drop(state);
    let defined = saved.defined()?.split_off(4);
    let types = defined.iter().map(|command| match command {
        GameCommand::DefineItemType { item_type, .. } => item_type.as_str(),
        GameCommand::DefineMaterialPrefab { name, .. } => name.as_str(),
        _ => "another",
    });
    assert_eq!(types.collect::<Vec<_>>(), ["GoldCoin", "Log", SWORD, "Saw"]);
    Ok(())
}
