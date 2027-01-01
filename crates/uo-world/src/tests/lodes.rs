//! The veins a cycle lays and the ore in bodies (RFC-0044): a cycle lays its veins where a player
//! can walk to, out of the empty corners, a miner digs one with a pickaxe until it is gone, smelts
//! the ore and forges with it, what the Labyrinth's creatures leave stacks with it, a restart
//! finds each vein as it was left, and the next cycle starts with veins of its own.

use std::collections::{BTreeMap, BTreeSet};

use super::floor1::{boot, replays, ticks};
use super::portals::{ANN, both_below, plaza, run, sent};
use super::*;
use crate::cavern;
use crate::death::Cause;
use crate::floor1::FLOOR1_HOME;
use crate::harvest::{HARVEST_DELAY_TICKS, MINING, MINING_DEFINITION};
use crate::lodes::{self, VEIN_GRAPHIC};
use crate::metal_tiers::{MetalTier, ingot_type_for, ore_type_for};
use crate::metals::Floor1Rock;
use crate::{blacksmithy, crafting, creatures, loot};
use uo_ecsr::{DropTarget, FIXED_WEIGHT};

/// The veins of the floor, each with its metal, its place and the ore left in it.
fn veins(state: &ShardState) -> BTreeMap<Serial, (MetalTier, Point3D, u16)> {
    let Some(floor) = uo_ecsr::floor_facet(1) else {
        return BTreeMap::new();
    };
    let items = state.world.items_in_range(floor, FLOOR1_HOME, u16::MAX);
    let vein = |item| {
        let (tier, _, at) = state.vein(item)?;
        Some((item, (tier, at, state.world.amount_of(item).ok()?)))
    };
    items.into_iter().filter_map(vein).collect()
}

/// The rock of the first floor, whose metals the veins are of.
fn rock() -> &'static Floor1Rock {
    &crate::Content::test_embedded().metals.floor1
}

fn metal_of(nth: u64) -> Option<MetalTier> {
    lodes::metal_of(rock(), nth)
}

/// How many veins of each metal a cycle lays.
fn full() -> Vec<(MetalTier, usize)> {
    let of = |tier| (0..all_laid()).filter(move |&nth| metal_of(nth) == Some(tier));
    let metals = rock().metals.iter().map(|metal| metal.tier);
    metals.map(|tier| (tier, of(tier).count())).collect()
}

/// How many veins of each metal there are.
fn counted(veins: &BTreeMap<Serial, (MetalTier, Point3D, u16)>) -> Vec<(MetalTier, usize)> {
    let of = |tier| veins.values().filter(|(t, ..)| *t == tier).count();
    let metals = rock().metals.iter().map(|metal| metal.tier);
    metals.map(|tier| (tier, of(tier))).collect()
}

/// Enough ticks for a cycle to lay every vein.
fn all_laid() -> u64 {
    u64::from(rock().veins) + 2
}

pub(super) fn said(packets: &[(SessionId, ServerPacket)]) -> Vec<String> {
    let texts = packets.iter().filter_map(|(to, packet)| match packet {
        ServerPacket::UnicodeMessage { text, .. } if *to == ANN => Some(text.clone()),
        _ => None,
    });
    texts.collect()
}

/// Sets `mobile`'s Mining, Smelting and Blacksmithy, in tenths.
pub(super) fn train(state: &mut ShardState, mobile: Serial, base: u16) -> Result<(), String> {
    let skills = state.world.skills_of(mobile);
    let mut skills = skills.map_err(|e| e.to_string())?;
    for skill in [MINING, crate::smelting::SMELTING, blacksmithy::BLACKSMITH] {
        skills.set_base(skill, base);
    }
    let set = state.world.set_skills(mobile, skills);
    set.map_err(|e| e.to_string())
}

/// Puts one item of a built-in type in `pack`.
pub(super) fn give(
    state: &mut ShardState,
    pack: Serial,
    item_type: &str,
) -> Result<Serial, String> {
    assert!(state.ensure_builtin_type(item_type), "{item_type}");
    let item = GameCommand::SpawnItemIn {
        item_type: item_type.to_string(),
        container: pack,
        at: Point3D::new(60, 80, 0),
        amount: 1,
        hue: None,
    };
    run(state, item)?.ok_or_else(|| item_type.to_string())
}

/// Ann double-clicks `item` and answers its cursor with `target`. Returns what she was sent
/// since.
pub(super) async fn use_on(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    item: Serial,
    target: Serial,
) -> Result<Vec<(SessionId, ServerPacket)>, String> {
    sent(rx);
    state.handle_double_click(ANN, item, false).await;
    let cursor = sent(rx).into_iter().find_map(|(_, packet)| match packet {
        ServerPacket::TargetCursor { cursor, .. } => Some(cursor),
        _ => None,
    });
    let answer = ClientPacket::TargetResponse {
        cursor_type: uo_protocol::TARGET_OBJECT,
        cursor: cursor.ok_or("a target cursor")?,
        flags: 0,
        serial: target,
        x: 0,
        y: 0,
        z: 0,
        graphic: 0,
    };
    state.handle_target_response(ANN, answer).await;
    Ok(sent(rx))
}

/// Everything of `item_type` directly in `pack`, as its piles.
pub(super) fn piles(state: &ShardState, pack: Serial, item_type: &str) -> Vec<(Serial, u16)> {
    let items = state.world.items_in_container(pack).unwrap_or_default();
    let pile = |item| {
        let stack = state.world.item_stack(item).ok()?;
        (stack.item_type.as_deref() == Some(item_type)).then_some((item, stack.amount))
    };
    items.into_iter().filter_map(pile).collect()
}

#[tokio::test]
async fn a_miner_digs_a_vein_smelts_its_ore_and_forges_with_it() -> Result<(), String> {
    let state = dig_smelt_and_forge(None).await?;
    assert!(replays(&state)? > 0);
    Ok(())
}

/// The same on the floor's own map; with a real install (`UO_DATA_DIR`), ore stacks there.
#[tokio::test]
async fn a_miner_digs_a_vein_on_the_floors_map() -> Result<(), String> {
    for terrain in floor_lands()? {
        dig_smelt_and_forge(Some(terrain)).await?;
    }
    Ok(())
}

/// Ann goes below as a cycle starts, digs a whole lythinium vein, smelts the ore, forges a
/// dagger, and digs the next vein with skill enough for it and then with too little.
/// Returns the shard as she left it.
async fn dig_smelt_and_forge(terrain: Option<Arc<ClientData>>) -> Result<ShardState, String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    state.config.terrain = terrain;
    ticks(&mut state, all_laid()).await;
    for (mobile, _) in state.world.creatures() {
        run(
            &mut state,
            GameCommand::Creature(CreatureCmd::DespawnCreature { mobile }),
        )?;
    }
    let laid = veins(&state);
    assert_eq!(counted(&laid), full(), "the cycle laid its veins");
    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    let chambers = (0..u64::from(rock().veins))
        .filter_map(|nth| cavern::embedded().lode_chamber(cycle.start_tick, nth));
    for chamber in chambers {
        let mut veins = laid.values();
        let inside = |(_, at, _): &(_, Point3D, _)| {
            at.chebyshev_distance(chamber.middle) <= u16::from(chamber.reach)
        };
        assert!(
            veins.any(inside),
            "one in the chamber at {:?}",
            chamber.middle
        );
    }
    for (tier, _, ore) in laid.values() {
        let [least, most] = lodes::ore_in(rock(), *tier).ok_or("its ore")?;
        assert!((least..=most).contains(ore), "{tier:?} holds {ore}");
    }

    both_below(&mut state, ann, bob)?;
    state.ensure_backpack(ann);
    let pack = state.worn_backpack(ann).ok_or("a backpack")?;
    let pickaxe = give(&mut state, pack, "Pickaxe")?;
    let mut deep = laid
        .iter()
        .filter(|(_, (tier, ..))| *tier == MetalTier::Lythinium)
        .map(|(&vein, &(_, at, ore))| (vein, at, ore));
    let (vein, at, ore) = deep.next().ok_or("a lythinium vein")?;
    let deep = deep.next().ok_or("another")?;
    let far = use_on(&mut state, &mut rx, pickaxe, vein).await?;
    assert!(said(&far).contains(&"Isso está longe demais.".to_string()));

    let metal = crate::Content::test_embedded()
        .metals
        .of(MetalTier::Lythinium);
    let beside = Point3D::new(at.x + 1, at.y, at.z);
    let walk = GameCommand::Teleport {
        mobile: ann,
        facet: floor,
        to: beside,
    };
    run(&mut state, walk)?;
    let lift = GameCommand::LiftItem {
        mobile: ann,
        item: vein,
        amount: None,
    };
    assert!(run(&mut state, lift).is_err(), "nobody carries a vein off");
    let click = ClientPacket::SingleClick { serial: vein };
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    state.handle_packet(ANN, version, click).await;
    assert_eq!(said(&sent(&mut rx)), ["lythinium vein"]);

    let person = use_on(&mut state, &mut rx, pickaxe, bob).await?;
    assert!(said(&person).contains(&MINING_DEFINITION.bad_target.to_string()));
    assert!(state.harvesting.is_idle(), "nobody digs a person");

    train(&mut state, ann, SKILL_CAP)?;
    for dug in 1..=ore {
        use_on(&mut state, &mut rx, pickaxe, vein).await?;
        ticks(&mut state, HARVEST_DELAY_TICKS + 1).await;
        let packets = sent(&mut rx);
        assert!(
            said(&packets).contains(
                &"Você tira um pouco de minério de lythinium e guarda na mochila.".into()
            ),
            "{dug} of {ore}"
        );
        let left = packets.iter().rev().find_map(|(to, packet)| match packet {
            ServerPacket::WorldItem { item, .. } if *to == ANN && item.serial == vein => {
                Some((item.graphic, item.hue, item.amount))
            }
            _ => None,
        });
        if dug < ore {
            assert_eq!(left, Some((VEIN_GRAPHIC, metal.hue, ore - dug)));
        } else {
            let gone = ServerPacket::RemoveEntity { serial: vein };
            assert!(packets.contains(&(ANN, gone)), "she sees it spent");
        }
    }
    assert!(!state.world.contains(vein));
    let dug = piles(&state, pack, ore_type_for(metal.tier));
    assert_eq!(dug.iter().map(|(_, amount)| amount).sum::<u16>(), ore);
    if state.config.terrain.is_some() {
        assert_eq!(dug.len(), 1, "the tile data makes ore stack");
    }

    // A forge and an anvil beside her: the smelter and the smith take the ore as it is.
    let mut beside = Vec::new();
    for (item_type, graphic) in [("Forge", 0x0FB1), ("Anvil", 0x0FAF)] {
        let define = GameCommand::DefineItemType {
            item_type: item_type.to_string(),
            name: item_type.to_lowercase(),
            graphic,
            hue: 0,
            weight: FIXED_WEIGHT,
        };
        run(&mut state, define)?;
        let place = GameCommand::SpawnItem {
            item_type: item_type.to_string(),
            facet: floor,
            at,
            amount: 1,
            hue: None,
        };
        beside.push(run(&mut state, place)?.ok_or("placed")?);
    }
    for (pile, _) in dug {
        use_on(&mut state, &mut rx, pile, beside[0]).await?;
        assert!(!state.world.contains(pile), "the ore went into the forge");
    }
    let ingots = |state: &ShardState| -> u16 {
        let piles = piles(state, pack, ingot_type_for(metal.tier));
        piles.into_iter().map(|(_, amount)| amount).sum()
    };
    assert_eq!(ingots(&state), 2 * ore);
    let hammer = give(&mut state, pack, blacksmithy::HAMMER)?;
    state.handle_double_click(ANN, hammer, false).await;
    // The second metal after iron, the bladed weapons, and the third of them, a dagger.
    let metal_button = crafting::MATERIAL_BUTTON;
    for button in [metal_button, metal_button, 36, 16] {
        let press = ClientPacket::GumpResponse {
            serial: ann,
            gump_id: crafting::CRAFT_GUMP,
            button,
            switches: Vec::new(),
            texts: Vec::new(),
        };
        state.handle_packet(ANN, version, press).await;
    }
    ticks(&mut state, crafting::CRAFT_DELAY_TICKS + 1).await;
    assert_eq!(piles(&state, pack, "LythiniumDagger").len(), 1);
    assert_eq!(ingots(&state), 2 * ore - 3);

    // As good a miner as she is now, she gets lythinium out of its vein.
    let (vein, at, ore) = deep;
    assert_eq!(state.world.amount_of(vein), Ok(ore), "as it was laid");
    let walk = GameCommand::Teleport {
        mobile: ann,
        facet: floor,
        to: Point3D::new(at.x + 1, at.y, at.z),
    };
    run(&mut state, walk)?;
    use_on(&mut state, &mut rx, pickaxe, vein).await?;
    ticks(&mut state, HARVEST_DELAY_TICKS + 1).await;
    let lythinium = |state: &ShardState| piles(state, pack, ore_type_for(MetalTier::Lythinium));
    assert!(matches!(lythinium(&state)[..], [(_, 1)]));
    assert_eq!(state.world.amount_of(vein), Ok(ore - 1));

    // Too green for it (45.0), she digs iron there, and the vein has that much less.
    train(&mut state, ann, 300)?;
    for _ in 0..60 {
        use_on(&mut state, &mut rx, pickaxe, vein).await?;
        ticks(&mut state, HARVEST_DELAY_TICKS + 1).await;
        if !piles(&state, pack, MINING_DEFINITION.item_type).is_empty() {
            break;
        }
    }
    let iron = piles(&state, pack, MINING_DEFINITION.item_type);
    assert!(matches!(iron[..], [(_, 1)]), "{iron:?}");
    assert!(matches!(lythinium(&state)[..], [(_, 1)]), "no more of it");
    assert_eq!(state.world.amount_of(vein), Ok(ore - 2));
    Ok(state)
}

#[tokio::test]
async fn a_restart_keeps_what_is_left_and_the_next_cycle_lays_its_own() -> Result<(), String> {
    let (dir, path) = temp_db("veins-cycle")?;
    let mut state = boot(&path)?;
    let ann = GameCommand::CreateCharacter {
        account: 7,
        slot: 0,
        name: "Ann".to_string(),
        look: None,
    };
    let ann = run(&mut state, ann)?.ok_or("Ann")?;
    // A crash while they are being laid loses none and repeats none.
    ticks(&mut state, 3).await;
    let begun = veins(&state);
    assert_eq!(begun.len(), 3, "one a tick");
    drop(state);
    let mut state = boot(&path)?;
    ticks(&mut state, all_laid()).await;
    let mut left = veins(&state);
    assert_eq!(counted(&left), full());
    assert!(begun.iter().all(|(vein, was)| left.get(vein) == Some(was)));

    // One vein loses an ore, another all of it.
    let [worked, spent] = [left.keys().next(), left.keys().last()].map(Option::<&Serial>::copied);
    let (worked, spent) = (worked.ok_or("a vein")?, spent.ok_or("another")?);
    let dig = |item| GameCommand::ConsumeItem { mobile: ann, item };
    run(&mut state, dig(worked))?;
    for _ in 0..left[&spent].2 {
        run(&mut state, dig(spent))?;
    }
    if let Some((_, _, ore)) = left.get_mut(&worked) {
        *ore -= 1;
    }
    left.remove(&spent);
    ticks(&mut state, 1).await;
    assert!(replays(&state)? > 0);
    drop(state);
    let mut state = boot(&path)?;
    ticks(&mut state, 2 * all_laid()).await;
    assert_eq!(veins(&state), left, "as the miners left them, and none new");

    let (_, cycle) = state.world.active_cycle().ok_or("a cycle")?;
    state.tick = cycle.floor1_expulsion_tick - 1;
    ticks(&mut state, 1 + all_laid()).await;
    let (_, next) = state.world.active_cycle().ok_or("the next cycle")?;
    assert_eq!(next.cycle_id, cycle.cycle_id + 1);
    let fresh = veins(&state);
    assert_eq!(counted(&fresh), full(), "all of them");
    assert!(fresh.keys().all(|vein| !left.contains_key(vein)));
    assert!(left.keys().all(|&vein| !state.world.contains(vein)));
    let places = |veins: &BTreeMap<Serial, (MetalTier, Point3D, u16)>| {
        let at: BTreeSet<_> = veins.values().map(|(_, at, _)| (at.x, at.y)).collect();
        at
    };
    assert_ne!(places(&fresh), places(&left), "elsewhere");
    assert!(replays(&state)? > 0);
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);

    // The places come from the cycle: another shard whose cycle starts on that tick has them.
    let mut lay = Vec::new();
    for _ in 0..2 {
        let (mut state, ..) = plaza().await?;
        ticks(&mut state, all_laid()).await;
        lay.push(veins(&state).into_values().collect::<Vec<_>>());
    }
    assert_eq!(lay[0], lay[1]);
    Ok(())
}

/// Raises the creature of `rule` below and has `killer` slay it. Returns its corpse.
async fn slain(
    state: &mut ShardState,
    killer: Serial,
    rule: &CreatureSpawn,
) -> Result<Serial, String> {
    let birth = creatures::birth(&state.world, None, rule, rule.home, 1);
    let prey = run(state, birth)?.ok_or("a creature")?;
    let fallen = state.world.mobile_snapshot(prey);
    let fallen = fallen.map_err(|e| e.to_string())?;
    let beside = GameCommand::Teleport {
        mobile: killer,
        facet: fallen.facet,
        to: fallen.pos,
    };
    run(state, beside)?;
    let creature = state.world.creature(prey);
    let blow = GameCommand::Combat(CombatCmd::Strike {
        attacker: killer,
        defender: prey,
        damage: 10_000,
    });
    let corpse = run(state, blow)?.ok_or("a corpse")?;
    state
        .fall(&fallen, creature, corpse, None, Cause::Blow(killer))
        .await;
    Ok(corpse)
}

#[tokio::test]
async fn the_bodies_of_the_labyrinth_hold_ore_that_stacks_with_what_is_dug() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = plaza().await?;
    both_below(&mut state, ann, bob)?;
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let rules = state.config.creatures.clone();
    let deathfiend = rules.iter().find(|rule| rule.name == "the Deathfiend");
    let lythinium = ore_type_for(MetalTier::Lythinium);
    let corpse = slain(&mut state, ann, deathfiend.ok_or("its rule")?).await?;
    let held = piles(&state, corpse, lythinium);
    let [(ore, amount)] = held[..] else {
        return Err(format!("the Deathfiend holds {held:?}"));
    };
    assert!((2..=4).contains(&amount), "{amount}");

    // The same type and hue a miner digs: dropped on a pile, it joins.
    state.ensure_backpack(ann);
    let pack = state.worn_backpack(ann).ok_or("a backpack")?;
    let dug = GameCommand::Economy(EconomyCmd::Gather {
        mobile: ann,
        item_type: lythinium.to_string(),
        amount: 1,
        into: pack,
        joins: None,
        at: Point3D::new(60, 80, 0),
    });
    let dug = run(&mut state, dug)?.ok_or("ore")?;
    let lift = GameCommand::LiftItem {
        mobile: ann,
        item: ore,
        amount: None,
    };
    run(&mut state, lift)?;
    let drop = GameCommand::DropItem {
        mobile: ann,
        item: ore,
        target: DropTarget::Stack { stack: dug },
    };
    run(&mut state, drop)?;
    assert_eq!(state.world.amount_of(dug), Ok(amount + 1));

    // Now and then the others leave a little iron.
    assert!(state.ensure_builtin_type("IronOre"));
    let common = rules.iter().filter(|rule| rule.name != "the Deathfiend");
    let common: Vec<_> = common
        .filter(|rule| Some(rule.facet) == Some(floor))
        .collect();
    assert!(!common.is_empty());
    for rule in common {
        let iron = |command: &GameCommand| matches!(command, GameCommand::SpawnItemIn { item_type, .. } if item_type == "IronOre");
        let bodies = (0..1_000).filter(|&tick| {
            let held = loot::loot_commands(&state.world, rule, Serial(0x4000_0100), tick);
            held.iter().any(iron)
        });
        let bodies = bodies.count();
        assert!((50..=150).contains(&bodies), "{} of 1000", bodies);
    }
    state.run_tick(0.05).await;
    assert!(replays(&state)? > 0);
    Ok(())
}

/// Every vein of a cycle finds a tile that can be walked to from the middle of its chamber.
/// Split into four ranges so nextest executes all 1,000 seeds in parallel across cores.
fn check_veins_in_range(seeds: std::ops::Range<u64>) -> Result<(), String> {
    for terrain in floor_lands()? {
        veins_lie_within_a_walk(&terrain, seeds.clone())?;
    }
    Ok(())
}

#[test]
fn every_vein_lies_within_a_walk_q1() -> Result<(), String> {
    check_veins_in_range(0..250)
}

#[test]
fn every_vein_lies_within_a_walk_q2() -> Result<(), String> {
    check_veins_in_range(250..500)
}

#[test]
fn every_vein_lies_within_a_walk_q3() -> Result<(), String> {
    check_veins_in_range(500..750)
}

#[test]
fn every_vein_lies_within_a_walk_q4() -> Result<(), String> {
    check_veins_in_range(750..1_000)
}

/// With a real install (`UO_DATA_DIR`), a vein's rock shows as the client's tile data draws it:
/// anyone may walk over it, it is no stack, and a click on it asks for its name.
#[test]
fn a_veins_rock_is_no_wall_on_a_real_install() -> Result<(), String> {
    let lands = floor_lands()?;
    let Some(terrain) = lands.get(2) else {
        eprintln!("UO_DATA_DIR not set; skipping the veins' rock");
        return Ok(());
    };
    let rock = terrain.tiledata().static_tile(VEIN_GRAPHIC);
    let rock = rock.ok_or("the rock")?;
    assert_eq!((&*rock.name, rock.weight), ("rock", 255));
    for flag in [TileFlags::IMPASSABLE, TileFlags::STACKABLE] {
        assert!(!rock.flags.contains(flag), "{flag:?}");
    }
    Ok(())
}

fn veins_lie_within_a_walk(
    terrain: &Arc<ClientData>,
    seeds: std::ops::Range<u64>,
) -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(8);
    let state = ShardState::new(
        ShardConfig {
            terrain: Some(terrain.clone()),
            ..ShardConfig::default()
        },
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: None,
            world,
            tick,
        },
    );
    let mut slowest = Duration::ZERO;
    for seed in seeds {
        let started = std::time::Instant::now();
        let chamber = cavern::embedded()
            .lode_chamber(seed / 20, seed % 20)
            .ok_or("a chamber")?;
        let site = state.vein_site(floor, chamber, creatures::mix(seed));
        slowest = slowest.max(started.elapsed());
        let at = site.ok_or_else(|| format!("no tile for the vein of seed {seed}"))?;
        assert!(at.chebyshev_distance(chamber.middle) <= u16::from(chamber.reach));
        let back = terrain.find_path(floor, at, chamber.middle, 6_000);
        let back = back.map_err(|e| e.to_string())?;
        assert!(back.is_some(), "a miner at {at:?} can walk out");
    }
    eprintln!("the slowest vein took {slowest:?} to place");
    Ok(())
}
