//! Tests of the roles the catalog gives its creatures (RFC-0055 step 6): the rules look for the
//! role and never for a species' key, so a small content with other creatures plays the rift from
//! start to end, and one whose roles make no sense stops the boot and says where.

use uo_data::places::Places;

use super::portals::ANN;
use super::rift::{
    enter, lies, offered_in, open_rift, replays, slay_the, stands, step_onto, take_essence, way_out,
};
use super::*;
use crate::Content;
use crate::floor1::FLOOR1_HOME;
use crate::rift::{CITADEL, RIFT_AT};
use crate::skills_catalog::EMBEDDED_SKILLS_TOML;

/// The least the floors' plans play with: a people for each way down, one of which rises where
/// explorers died, and a citadel of one page and its guardian. None has a key of the shipped
/// catalog.
const SMALL: &str = r#"
schema = 1

[magic_stone]
type = "MagicStone"
name = "magic stone"
graphic = 0x0F10
grade = 9

[[essences]]
id = "Essence_Queen_Blue"
color = "blue"
grade = 6
guardian = true
passive = 1
actives = [1]
soul_cost = 5

[[creatures]]
floor = 1
place = "floor"
key = "moth"
name = "a moth"
body = 0x0011
nest = "goblin_pack"
leads_to = "forest"
count = 4

[[creatures]]
floor = 1
place = "floor"
key = "newt"
name = "a newt"
body = 0x0011
nest = "gnome_conclave"
leads_to = "desert"
count = 4

[[creatures]]
floor = 1
place = "floor"
key = "shade"
role = "echo"
name = "a shade"
body = 0x0011
nest = "ghoul_brood"
leads_to = "dead"
count = 4

[[creatures]]
floor = 1
place = "floor"
key = "stoat"
name = "a stoat"
body = 0x0011
nest = "bladewolf_pack"
leads_to = "beasts"
count = 4

[[creatures]]
floor = 1
place = "citadel"
key = "pale_page"
name = "a pale page"
body = 0x0039
range = 6
count = 2

[[creatures]]
floor = 1
place = "citadel"
key = "pale_queen"
role = "rift_guardian"
name = "the Pale Queen"
body = 0x0018
range = 6
count = 1
hits = 50
essence = "Essence_Queen_Blue"
"#;

fn content(labyrinth: &str) -> Result<Content, String> {
    Content::from_sources(
        labyrinth,
        Places::raw_source,
        crate::plaza_file::SOURCE,
        EMBEDDED_SKILLS_TOML,
    )
}

/// The offering raises the citadel of the content. The death of its page changes nothing; that of
/// its guardian leaves the essence the content gives it, closes the rift and opens the way out,
/// by which Ann goes home. The whole run replays.
#[tokio::test]
async fn a_guardian_by_another_key_plays_the_rift_to_its_end() -> Result<(), String> {
    let small = Arc::new(content(SMALL)?);
    let (mut state, _rx, ann, _, _) = offered_in(small).await?;
    let rift = open_rift(&state).ok_or("the offering opened a rift")?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let risen = state.world.mobiles_in_range(floor, CITADEL, 24);
    let mut risen: Vec<_> = risen
        .into_iter()
        .filter_map(|mobile| Some(state.world.rule_key(mobile)?.as_str().to_string()))
        .collect();
    risen.sort_unstable();
    assert_eq!(risen, ["pale_page", "pale_page", "pale_queen"]);

    enter(&mut state, ann).await?;
    slay_the("pale_page", &mut state, ann).await?;
    assert_eq!(open_rift(&state), Some(rift), "a page is no guardian");
    let fell_at = slay_the("pale_queen", &mut state, ann).await?;
    assert_eq!(open_rift(&state), None, "the rift closed with its guardian");
    let essence = take_essence(&mut state, ann, fell_at).await?;
    let kind = state.world.essence_kind(essence);
    assert_eq!(kind.as_deref(), Some("Essence_Queen_Blue"));
    let kills = state.world.species_kills(ann, "Essence_Queen_Blue");
    assert_eq!(kills.ok(), Some(1));

    let ends = way_out(&state).ok_or("a way out")?;
    assert_eq!(lies(&state, ends.outside), Some(RIFT_AT));
    let exit_at = lies(&state, ends.inside).ok_or("its end in the citadel")?;
    step_onto(&mut state, ANN, ann, exit_at).await?;
    assert_eq!(stands(&state, ann), Some(FLOOR1_HOME), "by the monument");
    state.run_tick(0.05).await;
    replays(&state)
}

/// The echo's rules are those of the species that has the role, in every chamber.
#[test]
fn the_echo_is_whoever_has_the_role() -> Result<(), String> {
    let echoes = |content: &Content| {
        let keys = content.echo_rules.iter().map(|rule| rule.key.to_string());
        keys.collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(echoes(&content(SMALL)?), ["shade".to_string()].into());
    assert_eq!(
        echoes(Content::test_embedded()),
        ["ghoul".to_string()].into()
    );
    let nobody = content(&SMALL.replace("role = \"echo\"\n", ""))?;
    assert!(echoes(&nobody).is_empty(), "the dead may rest");
    Ok(())
}

/// Opens a shard that runs the Labyrinth on `labyrinth`, and closes it again.
async fn open_with(labyrinth: &str) -> Result<(), String> {
    let mut config = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    config.explorers = true;
    config.content = Arc::new(content(labyrinth)?);
    let shard = spawn_shard(config).await.map_err(|err| err.to_string())?;
    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn roles_that_make_no_sense_stop_the_boot_and_say_where() -> Result<(), String> {
    open_with(SMALL).await?;
    const GUARDIAN: &str = "role = \"rift_guardian\"\n";
    let page = "key = \"pale_page\"\n";
    let two = format!("{page}{GUARDIAN}");
    // What is written there, what a slip makes of it, and what the error names.
    let slips = [
        (GUARDIAN, "", "creatures: none has role \"rift_guardian\""),
        (
            page,
            two.as_str(),
            "creature \"pale_queen\": role \"rift_guardian\", which \"pale_page\" already has",
        ),
        (
            "count = 1\nhits",
            "count = 2\nhits",
            "creature \"pale_queen\": role \"rift_guardian\" is for one creature of the citadel",
        ),
        (
            "count = 1\nhits = 50\nessence = \"Essence_Queen_Blue\"",
            "count = 1",
            "creature \"pale_queen\": role \"rift_guardian\" needs the essence",
        ),
        (
            "role = \"echo\"",
            "role = \"rift_guardian\"",
            "creature \"pale_queen\": role \"rift_guardian\", which \"shade\" already has",
        ),
        (
            page,
            "key = \"pale_page\"\nrole = \"echo\"\n",
            "creature \"pale_page\": role \"echo\", which \"shade\" already has",
        ),
        (
            "leads_to = \"desert\"",
            "leads_to = \"forest\"",
            "creature \"newt\": leads_to \"forest\" from `gnome_conclave`, and `goblin_pack`",
        ),
        (
            page,
            "key = \"pale_page\"\nleads_to = \"forest\"\n",
            "creature \"pale_page\": leads_to \"forest\", and only a species with a nest",
        ),
    ];
    for (written, slip, says) in slips {
        let says = format!("data/labyrinth/floors_1_2.toml: {says}");
        let broken = SMALL.replace(written, slip);
        assert_ne!(broken, SMALL, "the small content has no {written}");
        let why = open_with(&broken).await.err();
        let why = why.ok_or_else(|| format!("a shard opened with {slip}"))?;
        assert!(why.starts_with(&says), "{slip} gave {why:?}");
    }
    // A role nobody knows, and a region nobody could arrive at.
    let odd = open_with(&SMALL.replace("\"echo\"", "\"ecko\"")).await;
    let odd = odd.err().unwrap_or_default();
    assert!(odd.contains("unknown variant `ecko`"), "{odd}");
    let cut_off = open_with(&SMALL.replace("leads_to = \"desert\"\n", "")).await;
    let cut_off = cut_off.err().unwrap_or_default();
    let says = "data/places/open_lands.toml: regions: `desert` has portals, and no creature";
    assert!(cut_off.starts_with(says), "{cut_off}");
    Ok(())
}

/// A region or a nest that the floors' plans do not have may be a slip in either file: the error
/// names the plan that lacks it, and the catalog and the creature that ask for it.
#[tokio::test]
async fn a_way_down_the_plans_do_not_have_names_the_creature_too() {
    let slips = [
        (
            "\"forest\"",
            "\"forset\"",
            "data/places/open_lands.toml: regions: no `forset`, where creature \"moth\" of \
             data/labyrinth/floors_1_2.toml leads_to",
        ),
        (
            "\"goblin_pack\"",
            "\"goblin_pak\"",
            "data/places/crystal_cavern.toml: spaces: no nest of `goblin_pak`, where creature \
             \"moth\" of data/labyrinth/floors_1_2.toml lives",
        ),
    ];
    for (written, slip, says) in slips {
        let why = open_with(&SMALL.replace(written, slip)).await.err();
        assert_eq!(why.as_deref(), Some(says), "{slip}");
    }
}
