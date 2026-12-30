//! Tests of the floors' plans in the shard's content: a shard opens on whole ones, and one that
//! makes no sense is refused, and the error says where (RFC-0055 step 1b).

use std::net::SocketAddr;
use std::sync::Arc;

use uo_data::places::Places;

use crate::skills_catalog::EMBEDDED_SKILLS_TOML;
use crate::{Content, ShardConfig, catalog, plaza_file, spawn_shard};

/// Opens a shard that runs the Labyrinth on the embedded content, but for the text of the place
/// document `id`, which is `source`, and closes it again.
async fn open_with(id: &str, source: Option<&str>) -> Result<(), String> {
    let places = |asked: &str| {
        if asked == id {
            source
        } else {
            Places::raw_source(asked)
        }
    };
    let content = Content::from_sources(
        catalog::SOURCE,
        places,
        plaza_file::SOURCE,
        EMBEDDED_SKILLS_TOML,
    )?;
    let mut config = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    config.explorers = true;
    config.content = Arc::new(content);
    let shard = spawn_shard(config).await.map_err(|err| err.to_string())?;
    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn a_broken_plan_is_refused_and_the_error_says_where() -> Result<(), String> {
    // The document, what is written there, what a slip makes of it, and what the error names.
    let slips = [
        (
            "crystal_cavern",
            "at = [928, 48]",
            "at = [2000, 48]",
            "data/places/crystal_cavern.toml: space `north_goblins`: ",
        ),
        (
            "crystal_cavern",
            "size = [2048, 2048]",
            "size = [2048, \"wide\"]",
            "data/places/crystal_cavern.toml: line 10: ",
        ),
        (
            "crystal_cavern",
            "owner = \"goblin_pack\"",
            "owner = \"goblins\"",
            "data/places/crystal_cavern.toml: spaces: no nest of `goblin_pack`",
        ),
        (
            "crystal_cavern",
            "id = \"crystal_cavern\"",
            "id = \"cavern\"",
            "data/places/crystal_cavern.toml: document: it is `cavern`",
        ),
        (
            "bloody_citadel",
            "ground = \"rock\"",
            "ground = \"open\"",
            "data/places/bloody_citadel.toml: ",
        ),
        (
            "open_lands",
            "name = \"forest\"",
            "name = \"woods\"",
            "data/places/open_lands.toml: regions: no `forest`",
        ),
        (
            "open_lands",
            "owner = \"kobolds\"",
            "owner = \"kobold\"",
            "data/labyrinth/floors_1_2.toml: creature \"",
        ),
    ];
    for (id, written, slip, says) in slips {
        let source = Places::raw_source(id).ok_or(id)?;
        open_with(id, Some(source)).await?;
        let broken = source.replace(written, slip);
        assert_ne!(broken, source, "{id} has no {written}");
        let why = open_with(id, Some(&broken)).await.err();
        let why = why.ok_or_else(|| format!("{id}: a shard opened with {slip}"))?;
        assert!(why.starts_with(says), "{slip} gave {why:?}");
    }
    let why = open_with("open_lands", None).await.err();
    assert_eq!(why.as_deref(), Some("data/places/open_lands.toml: missing"));
    Ok(())
}
