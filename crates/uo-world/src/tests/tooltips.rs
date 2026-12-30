//! What a player reads of what it points at (`0xD6`, RFC-0010 §3, `tooltips.rs`).

use super::law::{PLAZA, law_shard, spawn_player};
use super::portals::{run, sent};
use super::*;
use crate::food::TICKS_PER_SECOND;
use crate::sky::{DAY_LIGHT, NIGHT_LIGHT};
use crate::vendors::{Purchase, Ware};
use uo_protocol::Properties;

const ANN: SessionId = SessionId(1);
const BOB: SessionId = SessionId(2);

type Shard = (ShardState, mpsc::Receiver<NetCommand>, Serial);

/// A shard by daylight with Ann on the plaza, near the guild officer.
async fn ann_alone() -> Result<Shard, String> {
    let (mut state, mut rx) = law_shard(None, true)?;
    state.config.sky.fixed_light = Some(DAY_LIGHT);
    let ann = spawn_player(&mut state, 1, "Ann", ANN)?;
    state.run_tick(0.05).await;
    sent(&mut rx);
    Ok((state, rx, ann))
}

/// The tooltips Ann was sent since the last look.
fn told(rx: &mut mpsc::Receiver<NetCommand>) -> Vec<Properties> {
    let packets = sent(rx).into_iter().filter(|(to, _)| *to == ANN);
    packets
        .filter_map(|(_, packet)| match packet {
            ServerPacket::Properties(tooltip) => Some(tooltip),
            _ => None,
        })
        .collect()
}

/// What Ann reads of `serial` when she points at it.
async fn reads(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    serial: Serial,
) -> Result<Vec<String>, String> {
    sent(rx);
    let asked = ClientPacket::PropertiesRequest(vec![serial]);
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    state.handle_packet(ANN, version, asked).await;
    match told(rx).as_slice() {
        [tooltip] if tooltip.serial == serial => Ok(tooltip.lines.clone()),
        other => Err(format!("one answer, not {other:?}")),
    }
}

/// Runs the second in which every client's tooltips are looked at again.
async fn a_second(state: &mut ShardState) {
    for _ in 0..TICKS_PER_SECOND {
        state.run_tick(0.05).await;
    }
}

fn define(
    state: &mut ShardState,
    item_type: &str,
    name: &str,
    graphic: u16,
    weight: u16,
) -> Result<(), String> {
    let define = GameCommand::DefineItemType {
        item_type: item_type.to_string(),
        name: name.to_string(),
        graphic,
        hue: 0,
        weight,
    };
    run(state, define).map(|_| ())
}

/// `amount` of `item_type` on the tile Ann stands on.
fn lies(state: &mut ShardState, item_type: &str, amount: u16) -> Result<Serial, String> {
    let item = GameCommand::SpawnItem {
        item_type: item_type.to_string(),
        facet: Facet::Felucca,
        at: PLAZA,
        amount,
        hue: None,
    };
    run(state, item)?.ok_or_else(|| item_type.to_string())
}

fn inside(state: &mut ShardState, container: Serial, item_type: &str) -> Result<Serial, String> {
    let item = GameCommand::SpawnItemIn {
        item_type: item_type.to_string(),
        container,
        at: Point3D::new(40, 40, 0),
        amount: 1,
        hue: None,
    };
    run(state, item)?.ok_or_else(|| item_type.to_string())
}

fn beast(
    state: &mut ShardState,
    key: &str,
    name: &str,
    body: u16,
    temper: Temper,
) -> Result<Serial, String> {
    let at = Point3D::new(PLAZA.x + 2, PLAZA.y, PLAZA.z);
    let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
        key: uo_ecsr::RuleKey::new(key),
        name: name.to_string(),
        body,
        hue: 0,
        facet: Facet::Felucca,
        at,
        home: at,
        range: 0,
        temper,
        stats: None,
    });
    run(state, spawn)?.ok_or_else(|| name.to_string())
}

/// The client asks again on every frame until it is answered, so whatever it asks about is.
#[tokio::test]
async fn everything_asked_about_is_answered_and_the_unseen_say_nothing() -> Result<(), String> {
    let (mut state, mut rx, ann) = ann_alone().await?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    let pack = state.worn_backpack(bob).ok_or("Bob's pack")?;
    define(&mut state, "Lute", "a lute", 0x0EB3, 5)?;
    let hidden = inside(&mut state, pack, "Lute")?;
    let nobody = Serial(0x00FF_FFFF);
    sent(&mut rx);
    let asked = vec![ann, hidden, nobody];
    state.handle_properties_request(ANN, asked.clone()).await;
    let told = told(&mut rx);
    let answered: Vec<Serial> = told.iter().map(|tooltip| tooltip.serial).collect();
    assert_eq!(answered, asked);
    assert_eq!(told[0].lines, ["Ann"]);
    assert!(told[1].lines.is_empty(), "it is in Bob's pack");
    assert!(told[2].lines.is_empty());
    assert_eq!(told[1].revision, told[2].revision, "one is told of neither");
    assert!(told.iter().all(|tooltip| tooltip.revision != 0));
    assert_ne!(crate::session::CHARACTER_LIST_FLAGS & 0x20, 0);
    Ok(())
}

#[tokio::test]
async fn an_item_says_what_it_is_good_for() -> Result<(), String> {
    let (mut state, mut rx, _) = ann_alone().await?;
    for (item_type, name, graphic, weight, amount, says) in [
        (
            "Axe",
            "a two-handed axe",
            0x1443,
            8,
            1,
            &[
                "a two-handed axe",
                "Damage 5 to 39, speed 30",
                "Machados Pesados",
                "Use it on a tree to cut logs",
                "Weight: 8 stones",
            ][..],
        ),
        (
            "Rag",
            "clean bandage",
            0x0E21,
            0,
            50,
            &["50 clean bandage", "Use it on a wounded being to heal it"],
        ),
        (
            "Bread",
            "a loaf of bread",
            0x103B,
            1,
            1,
            &[
                "a loaf of bread",
                "Eat it to quiet your hunger",
                "Weight: 1 stone",
            ],
        ),
        ("Anvil", "an anvil", 0x0FAF, 255, 1, &["an anvil"]),
    ] {
        define(&mut state, item_type, name, graphic, weight)?;
        let item = lies(&mut state, item_type, amount)?;
        assert_eq!(reads(&mut state, &mut rx, item).await?, says);
    }

    // Steel is harder than what a sword is reckoned to be of, and shows the blows it took.
    assert!(state.ensure_builtin_type("SteelBroadsword"));
    let sword = lies(&mut state, "SteelBroadsword", 1)?;
    let bare = crate::weapons::weapon_of(state.world.item_graphic(sword).unwrap_or(0));
    let bare = bare.ok_or("a sword")?;
    let new = reads(&mut state, &mut rx, sword).await?;
    let steel = bare.max_damage + 1;
    let damage = new.get(1).ok_or("its damage")?;
    let most = damage.split(' ').nth(3).ok_or("its most")?;
    let most: u16 = most.trim_end_matches(',').parse().map_err(|_| "a number")?;
    assert!(most >= steel, "{new:?}");
    assert!(!new.contains(&"Scratched".to_string()));
    let blow = GameCommand::ApplyStimulus {
        facet: Facet::Felucca,
        at: PLAZA,
        radius: 0,
        target: Some(sword),
        kind: uo_ecsr::StimulusKind::Kinetic,
        intensity: 1_000,
        tick: 1,
    };
    run(&mut state, blow)?;
    let worn = reads(&mut state, &mut rx, sword).await?;
    assert_ne!(new, worn, "its wear shows");
    Ok(())
}

/// A tooltip that is open says what is so now: the shard sends it again when it changes, once,
/// and not when nothing did.
#[tokio::test]
async fn what_changed_is_told_again() -> Result<(), String> {
    let (mut state, mut rx, ann) = ann_alone().await?;
    let pack = state.worn_backpack(ann).ok_or("a pack")?;
    let before = reads(&mut state, &mut rx, pack).await?;
    a_second(&mut state).await;
    assert_eq!(told(&mut rx), [], "nothing changed");

    define(&mut state, "Lute", "a lute", 0x0EB3, 5)?;
    inside(&mut state, pack, "Lute")?;
    a_second(&mut state).await;
    let after = told(&mut rx);
    let [after] = after.as_slice() else {
        return Err(format!("once, not {after:?}"));
    };
    assert_eq!(after.serial, pack);
    assert_ne!(after.lines, before);

    // What is out of sight is told of no more, and its client forgets it by itself.
    let lute = lies(&mut state, "Lute", 1)?;
    reads(&mut state, &mut rx, lute).await?;
    let far = Point3D::new(PLAZA.x + 60, PLAZA.y, PLAZA.z);
    let moved = state.world.set_mobile_position(ann, Facet::Felucca, far);
    moved.map_err(|e| e.to_string())?;
    a_second(&mut state).await;
    let kept = &state.sessions[&ANN].tooltips;
    assert!(kept.iter().all(|&(serial, _)| serial != lute));
    assert!(told(&mut rx).iter().all(|tooltip| tooltip.serial == pack));
    Ok(())
}

/// Only who opened a chest knows what is in it.
#[tokio::test]
async fn a_closed_chest_does_not_say_what_it_holds() -> Result<(), String> {
    let (mut state, mut rx, _) = ann_alone().await?;
    define(&mut state, "Chest", "a wooden chest", 0x0E43, 4)?;
    define(&mut state, "Lute", "a lute", 0x0EB3, 5)?;
    let chest = lies(&mut state, "Chest", 1)?;
    inside(&mut state, chest, "Lute")?;
    let closed = reads(&mut state, &mut rx, chest).await?;
    assert_eq!(closed, ["a wooden chest", "Weight: 4 stones"]);
    state.handle_double_click(ANN, chest, false).await;
    let open = reads(&mut state, &mut rx, chest).await?;
    let holds = "Holds 1 item, 5 stones";
    assert_eq!(open, ["a wooden chest", holds, "Weight: 4 stones"]);
    Ok(())
}

/// RFC-0038 and RFC-0041 §2: a tooltip gives away nobody's name.
#[tokio::test]
async fn a_shape_is_a_shape_in_its_tooltip_too() -> Result<(), String> {
    let (mut state, mut rx, ann) = ann_alone().await?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    let away = Point3D::new(PLAZA.x + crate::DEFAULT_AOI_RANGE, PLAZA.y, PLAZA.z);
    let moved = state.world.set_mobile_position(bob, Facet::Felucca, away);
    moved.map_err(|e| e.to_string())?;
    assert_eq!(reads(&mut state, &mut rx, bob).await?, ["Bob"]);
    state.config.sky.fixed_light = Some(NIGHT_LIGHT);
    let me = state.world.mobile_snapshot(ann);
    state.send_light(ANN, &me.map_err(|e| e.to_string())?).await;
    a_second(&mut state).await;
    let told = told(&mut rx);
    let last = told.last().ok_or("told that night fell")?;
    assert_eq!(last.serial, bob);
    assert_eq!(last.lines, ["a shape"]);
    Ok(())
}

#[tokio::test]
async fn a_mobile_says_how_it_stands() -> Result<(), String> {
    let (mut state, mut rx, ann) = ann_alone().await?;
    let gwen = state.world.mobiles_in_range(Facet::Felucca, PLAZA, 5);
    let gwen = gwen.into_iter().find(|&mobile| mobile != ann);
    let gwen = gwen.ok_or("the guild officer")?;
    assert_eq!(
        reads(&mut state, &mut rx, gwen).await?,
        [
            "Gwen the guild officer",
            "Say \"evidence\" to hand in what you found"
        ]
    );

    let wolf = beast(&mut state, "wolf", "a wolf", 0x00E1, Temper::Aggressive)?;
    let hurt = uo_ecsr::Vitals {
        hits: 10,
        hits_max: 100,
        ..state.world.vitals_of(wolf).map_err(|e| e.to_string())?
    };
    let hurt = state.world.set_vitals(wolf, hurt);
    hurt.map_err(|e| e.to_string())?;
    let wild = reads(&mut state, &mut rx, wolf).await?;
    let says = ["a wolf", "Close to death", "Attacks on sight"];
    assert_eq!(wild[..3], says);
    let tame = GameCommand::Creature(CreatureCmd::Tame {
        tamer: ann,
        creature: wolf,
    });
    run(&mut state, tame)?;
    let mine = reads(&mut state, &mut rx, wolf).await?;
    assert_eq!(mine[..3], ["a wolf", "Close to death", "Your pet"]);
    Ok(())
}

/// RFC-0045 §1: a tooltip reads out the bestiary, so it knows no more than that holds.
#[tokio::test]
async fn of_a_monster_it_says_what_the_bestiary_holds() -> Result<(), String> {
    let (mut state, _rx, ann) = ann_alone().await?;
    let goblin = beast(&mut state, "goblin", "a goblin", 0x0004, Temper::Calm)?;
    let floor = uo_ecsr::floor_facet(1).ok_or("the first floor")?;
    for mobile in [ann, goblin] {
        let moved = state.world.set_mobile_position(mobile, floor, PLAZA);
        moved.map_err(|e| e.to_string())?;
    }
    let says = |state: &ShardState| state.tooltip(ANN, goblin).ok_or("in view");
    let unknown = says(&state)?;
    assert_eq!(unknown, ["a goblin", "Not in your bestiary"]);
    let goblins = crate::Content::test_embedded()
        .catalog
        .essence("Essence_Goblin_Green");
    run(&mut state, goblins.ok_or("in the catalog")?.define())?;
    let kill = GameCommand::CountSpeciesKill {
        explorer: ann,
        species_prefab: "Essence_Goblin_Green".to_string(),
    };
    run(&mut state, kill)?;
    let known = says(&state)?;
    assert_eq!(known.len(), 4, "{known:?}");
    assert_eq!(known[1], "Grade 9, green essence");
    assert_eq!(known[3], "You have killed 1");
    Ok(())
}

/// What a vendor sells is shown before there is any: its tooltip is that of a new one.
#[tokio::test]
async fn a_ware_is_read_before_it_is_bought() -> Result<(), String> {
    let (mut state, mut rx, _) = ann_alone().await?;
    define(&mut state, "Bread", "a loaf of bread", 0x103B, 1)?;
    let vendor = NpcSpawn {
        name: "Bram the baker".to_string(),
        role: Some(NpcRole::Vendor),
        sells: vec![Ware {
            item_type: "Bread".to_string(),
            price: 3,
            stock: 5,
        }],
        buys: Vec::<Purchase>::new(),
        ..state.config.npcs[0].clone()
    };
    state.config.npcs.push(vendor);
    // The first ware of the second person of the config.
    let ware = Serial(0x7F00_0103);
    let says = reads(&mut state, &mut rx, ware).await?;
    let eat = "Eat it to quiet your hunger";
    assert_eq!(says, ["a loaf of bread", eat, "Weight: 1 stone"]);
    let none = reads(&mut state, &mut rx, Serial(0x7F00_0104)).await?;
    assert_eq!(none, Vec::<String>::new());
    Ok(())
}
