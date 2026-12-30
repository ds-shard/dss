//! Steel is made at a forge of iron and charcoal, and nothing else gives it (RFC-0044 §7).

use super::lodes::{give, piles, said, train, use_on};
use super::portals::{ANN, plaza, run, sent};
use super::*;
use crate::metal_tiers::MetalTier;
use crate::smelting::INGOT;
use uo_ecsr::FIXED_WEIGHT;

const STEEL: &str = "SteelIngot";

/// Ann, her backpack, a forge a tile from her and another out of reach.
struct Smithy {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    ann: Serial,
    pack: Serial,
    forges: [Serial; 2],
}

async fn smithy() -> Result<Smithy, String> {
    let (mut state, rx, ann, _) = plaza().await?;
    state.ensure_backpack(ann);
    let pack = state.worn_backpack(ann).ok_or("a backpack")?;
    let define = GameCommand::DefineItemType {
        item_type: "Forge".to_string(),
        name: "forge".to_string(),
        graphic: 0x0FB1,
        hue: 0,
        weight: FIXED_WEIGHT,
    };
    run(&mut state, define)?;
    let me = state.world.mobile_snapshot(ann);
    let me = me.map_err(|e| e.to_string())?;
    let mut forge = |east: u16| {
        let place = GameCommand::SpawnItem {
            item_type: "Forge".to_string(),
            facet: me.facet,
            at: Point3D::new(me.pos.x + east, me.pos.y, me.pos.z),
            amount: 1,
            hue: None,
        };
        run(&mut state, place)?.ok_or("a forge".to_string())
    };
    let forges = [forge(1)?, forge(5)?];
    Ok(Smithy {
        state,
        rx,
        ann,
        pack,
        forges,
    })
}

impl Smithy {
    /// Puts `amount` of a built-in type in `container`.
    fn put(&mut self, container: Serial, item_type: &str, amount: u16) -> Result<Serial, String> {
        assert!(self.state.ensure_builtin_type(item_type), "{item_type}");
        let item = GameCommand::SpawnItemIn {
            item_type: item_type.to_string(),
            container,
            at: Point3D::new(60, 80, 0),
            amount,
            hue: None,
        };
        run(&mut self.state, item)?.ok_or_else(|| item_type.to_string())
    }

    /// The last thing Ann hears when she makes steel of `iron` at `forge`.
    async fn hears(&mut self, iron: Serial, forge: Serial) -> Result<String, String> {
        let packets = use_on(&mut self.state, &mut self.rx, iron, forge).await?;
        said(&packets).pop().ok_or_else(|| "silence".into())
    }

    /// How many units of `item_type` lie directly in `container`.
    fn count(&self, container: Serial, item_type: &str) -> u16 {
        let piles = piles(&self.state, container, item_type);
        piles.into_iter().map(|(_, amount)| amount).sum()
    }
}

/// Nine iron ingots and four logs, one of them in a bag, are four ingots of steel and one of iron
/// left. They join the steel she carries, and the log replays.
#[tokio::test]
async fn iron_and_charcoal_make_steel_at_a_forge() -> Result<(), String> {
    let mut smithy = smithy().await?;
    let (ann, pack, [forge, far]) = (smithy.ann, smithy.pack, smithy.forges);
    train(&mut smithy.state, ann, SKILL_CAP)?;
    let bag = crate::tester_box::BAGS[1].item_type;
    let bag = give(&mut smithy.state, pack, bag)?;
    let iron = smithy.put(pack, INGOT, 9)?;
    smithy.put(pack, "Log", 3)?;
    smithy.put(bag, "Log", 1)?;

    let away = smithy.hears(iron, far).await?;
    assert_eq!(away, "Isso está longe demais.");
    assert_eq!(
        (smithy.count(pack, STEEL), smithy.count(pack, INGOT)),
        (0, 9)
    );

    let made = smithy.hears(iron, forge).await?;
    assert!(made.ends_with("guarda o aço na mochila."), "{made}");
    assert_eq!(smithy.count(pack, STEEL), 4);
    let alloy = crate::Content::test_embedded().metals.steel;
    assert_eq!(smithy.count(pack, INGOT), 9 - 4 * alloy.iron);
    assert_eq!(
        smithy.count(pack, "Log") + smithy.count(bag, "Log"),
        4 - 4 * alloy.logs
    );

    let short = "Cada lingote de aço pede dois lingotes de ferro e uma tora.";
    assert_eq!(smithy.hears(iron, forge).await?, short);
    let (steel, _) = piles(&smithy.state, pack, STEEL)[0];
    sent(&mut smithy.rx);
    smithy.state.handle_double_click(ANN, steel, false).await;
    let packets = sent(&mut smithy.rx);
    assert_eq!(
        said(&packets),
        ["Só o ferro forma liga, e essa liga é o aço."]
    );

    smithy.state.run_tick(0.05).await;
    assert!(super::floor1::replays(&smithy.state)? > 0);
    Ok(())
}

/// Below steel's least skill nothing is risked; just above it, now and then half is spoiled.
#[tokio::test]
async fn a_green_smelter_risks_nothing_and_a_poor_one_half() -> Result<(), String> {
    let mut smithy = smithy().await?;
    let (ann, pack, [forge, _]) = (smithy.ann, smithy.pack, smithy.forges);
    let iron = smithy.put(pack, INGOT, 20)?;
    let logs = smithy.put(pack, "Log", 10)?;
    train(&mut smithy.state, ann, 190)?;
    let green = "Você ainda não sabe fazer aço.";
    assert_eq!(smithy.hears(iron, forge).await?, green);
    assert_eq!(
        (smithy.count(pack, INGOT), smithy.count(pack, "Log")),
        (20, 10)
    );

    train(&mut smithy.state, ann, 210)?;
    let spoiled = smithy.hears(iron, forge).await?;
    assert!(
        spoiled.ends_with("um pouco dos dois se perde."),
        "{spoiled}"
    );
    assert_eq!(smithy.count(pack, STEEL), 0);
    let left = [iron, logs].map(|pile| smithy.state.world.amount_of(pile).ok());
    assert_eq!(left, [Some(10), Some(5)]);
    Ok(())
}

/// Steel is no ore: no rock, vein or body has any.
#[test]
fn nothing_gives_steel() {
    let rock = &crate::Content::test_embedded().metals.floor1;
    for nth in 0..1_000 {
        assert_ne!(crate::lodes::metal_of(rock, nth), Some(MetalTier::Steel));
    }
    assert!(rock.metals.iter().all(|it| it.tier != MetalTier::Steel));
    let rules = crate::floor1::creatures(crate::Content::test_embedded());
    let loot = rules.iter().flat_map(|rule| &rule.loot);
    let steel: Vec<_> = loot
        .filter(|entry| entry.item_type.starts_with("Steel"))
        .collect();
    assert!(steel.is_empty(), "{} leave steel", steel.len());
}
