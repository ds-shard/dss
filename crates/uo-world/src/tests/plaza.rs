//! Rafdonia's plaza between two expeditions (RFC-0033 §7, fronts 6 and 7): the stones an
//! explorer brings back become gold at the Exchange House, and the gold becomes armor, weapons
//! and bandages in the shops.

use std::collections::BTreeSet;

use super::portals::{ANN, run, sent};
use super::*;
use crate::armor;
use crate::floor1::{MAGIC_STONE, magic_stone_type};
use crate::plaza::play_rafdonia_plaza;
use crate::weapons;
use crate::weight;

pub(super) const PLAZA: Point3D = Point3D::new(1200, 1200, 0);

/// The plaza's config on a flat world, born in its middle.
fn config() -> ShardConfig {
    let mut config = ShardConfig {
        spawn: (Facet::Felucca, PLAZA),
        ..all_in_sight()
    };
    play_rafdonia_plaza(&mut config, PLAZA);
    config
}

#[test]
fn the_townsfolk_keep_posts_of_their_own_around_the_portals() {
    let config = config();
    assert!(config.explorers);
    let plaza = config.labyrinth.map(|plaza| (plaza.blue_at, plaza.red_at));
    let portals = (Point3D::new(1197, 1200, 0), Point3D::new(1203, 1200, 0));
    assert_eq!(plaza, Some(portals));
    let mut taken: BTreeSet<(u16, u16)> = [portals.0, portals.1, PLAZA]
        .iter()
        .map(|p| (p.x, p.y))
        .collect();
    let things = config.items.iter().map(|item| item.at);
    for post in config.npcs.iter().map(|npc| npc.home).chain(things) {
        assert!(taken.insert((post.x, post.y)), "{post:?} is taken");
    }
    // Whoever says "buy" is heard by one shop, and the nearest answers.
    let shops = config.npcs.iter().filter(|npc| !npc.sells.is_empty());
    let shops: Vec<Point3D> = shops.map(|npc| npc.home).collect();
    for (nth, shop) in shops.iter().enumerate() {
        for other in &shops[nth + 1..] {
            assert!(shop.chebyshev_distance(*other) > crate::vendors::VENDOR_RANGE);
        }
    }
    for role in [
        NpcRole::Priest,
        NpcRole::Innkeeper,
        NpcRole::TaxCollector,
        NpcRole::Blacksmith,
        NpcRole::Stablemaster,
        NpcRole::ExchangeBroker,
        NpcRole::Banker,
        NpcRole::Vendor,
    ] {
        let held = config.npcs.iter().any(|npc| npc.role == Some(role));
        assert!(held, "nobody is {}", role.as_str());
    }
}

#[tokio::test]
async fn every_ware_exists_and_does_what_its_shop_says() -> Result<(), String> {
    let (mut state, _rx, _ann) = shard()?;
    for shop in config().npcs {
        let mut wares = BTreeSet::new();
        for ware in shop.sells {
            let name = ware.item_type;
            assert!(ware.price > 0 && ware.stock > 0, "{name}");
            assert!(wares.insert(name.clone()), "{name} is sold twice");
            assert!(state.ensure_builtin_type(&name), "no type {name}");
            let graphic = state
                .world
                .prefab_definition(&name)
                .into_iter()
                .flatten()
                .find_map(|component| match component {
                    SnapshotComponent::Body(body) => Some(body.0),
                    _ => None,
                })
                .ok_or("a graphic")?;
            let tool = ["SmithHammer", "Pickaxe", "Hatchet", "Saw", "Bucket"];
            let tool = tool.contains(&name.as_str());
            match shop.name.as_str() {
                "Petra the armorer" => {
                    assert!(armor::rating_of(graphic).is_some(), "{name} stops no blow");
                }
                "Goran the weaponsmith" => {
                    assert!(tool || weapons::weapon_of(graphic).is_some(), "{name}");
                }
                "Nadia the apothecary" if name == crate::alchemy::MORTAR => {
                    let craft = crate::crafting::Craft::of_tool(graphic);
                    assert_eq!(craft, Some(crate::crafting::Craft::Alchemy));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// A shard of `config`, with a database of its own.
pub(super) fn shard_of(
    config: ShardConfig,
) -> Result<(ShardState, mpsc::Receiver<NetCommand>), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel(65_536);
    let state = ShardState::new(
        config,
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    );
    Ok((state, rx))
}

/// The plaza on a flat world with Ann, an explorer with a session, in its middle.
pub(super) fn shard() -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial), String> {
    let (mut state, rx) = shard_of(config())?;
    let ann = GameCommand::CreateCharacter {
        account: ANN.0,
        slot: 0,
        name: "Ann".to_string(),
        look: None,
    };
    let ann = run(&mut state, ann)?.ok_or("a character")?;
    run(&mut state, GameCommand::LogIn { mobile: ann })?;
    state.ensure_backpack(ann);
    state.enlist_explorer(ann);
    state.sessions.entry(ANN).or_default().account = Some(ANN.0);
    state.session_to_serial.insert(ANN, ann);
    state.serial_to_session.insert(ann, ANN);
    Ok((state, rx, ann))
}

/// Ann goes `(dx, dy)` from the middle of the plaza and says `text`.
async fn go_and_say(
    state: &mut ShardState,
    ann: Serial,
    (dx, dy): (i16, i16),
    text: &str,
) -> Result<(), String> {
    let to = Point3D::new(
        PLAZA.x.saturating_add_signed(dx),
        PLAZA.y.saturating_add_signed(dy),
        PLAZA.z,
    );
    let go = GameCommand::Teleport {
        mobile: ann,
        facet: Facet::Felucca,
        to,
    };
    run(state, go)?;
    state
        .handle_unicode_speech(ANN, 0, 0, 3, "ENU".to_string(), text.to_string())
        .await;
    Ok(())
}

/// The shop's wares as its gump shows them, by name: each one's serial there.
fn shown(packets: &[ServerPacket]) -> BTreeMap<String, Serial> {
    let mut serials = Vec::new();
    let mut names = Vec::new();
    for packet in packets {
        match packet {
            ServerPacket::ContainerContents { items, .. } => {
                serials = items.iter().rev().map(|item| item.serial).collect();
            }
            ServerPacket::VendorBuyList { wares, .. } => {
                names = wares.iter().map(|ware| ware.name.clone()).collect();
            }
            _ => {}
        }
    }
    names.into_iter().zip(serials).collect()
}

/// `0x3B`: an order of one unit of each of `wares`.
fn order_of(vendor: Serial, wares: &[Serial]) -> Vec<u8> {
    let len = u16::try_from(8 + wares.len() * 7).unwrap_or(u16::MAX);
    let mut raw = vec![0x3B];
    raw.extend_from_slice(&len.to_be_bytes());
    raw.extend_from_slice(&vendor.raw().to_be_bytes());
    raw.push(0x02);
    for ware in wares {
        raw.push(Layer::ShopBuy.to_wire());
        raw.extend_from_slice(&ware.raw().to_be_bytes());
        raw.extend_from_slice(&1u16.to_be_bytes());
    }
    raw
}

#[tokio::test]
async fn the_stones_of_an_expedition_buy_what_the_next_one_needs() -> Result<(), String> {
    let (mut state, mut rx, ann) = shard()?;
    state.run_tick(0.05).await;
    let pack = state.worn_backpack(ann).ok_or("a backpack")?;
    let stone = magic_stone_type(&state.config.content.catalog);
    run(&mut state, stone)?;
    let stones = GameCommand::SpawnItemIn {
        item_type: MAGIC_STONE.to_string(),
        container: pack,
        at: Point3D::new(60, 80, 0),
        amount: 20,
        hue: None,
    };
    run(&mut state, stones)?;

    go_and_say(&mut state, ann, (-2, 2), "exchange").await?;
    assert_eq!(weight::gold_inside(&state.world, pack), 400);
    assert!(weight::stone_piles(&state.world, pack).is_empty());

    let carried = |state: &ShardState| -> Vec<String> {
        let inside = state.world.items_in_container(pack).unwrap_or_default();
        let stacks = inside.into_iter().map(|item| state.world.item_stack(item));
        stacks.filter_map(|stack| stack.ok()?.item_type).collect()
    };
    let mut left = 400;
    for (at, wanted, cost) in [
        ((-6, 3), &["ringmail tunic", "helmet"][..], 121 + 31),
        ((0, 4), &["mace", "smith's hammer"], 28 + 21),
        (
            (6, 3),
            &["clean bandage", "heal potion", "mortar and pestle"],
            5 + 30 + 8,
        ),
    ] {
        let _ = sent(&mut rx);
        go_and_say(&mut state, ann, at, "buy").await?;
        let packets = sent(&mut rx).into_iter().map(|(_, packet)| packet);
        let packets: Vec<ServerPacket> = packets.collect();
        let vendor = packets
            .iter()
            .find_map(|packet| match packet {
                ServerPacket::OpenContainer { serial, gump, .. } if *gump == 0x30 => Some(*serial),
                _ => None,
            })
            .ok_or_else(|| format!("no shop opens at {at:?}: {packets:?}"))?;
        let wares = shown(&packets);
        let wanted: Vec<Serial> = wanted
            .iter()
            .map(|name| {
                wares
                    .get(*name)
                    .copied()
                    .ok_or(format!("{name}: {wares:?}"))
            })
            .collect::<Result<_, _>>()?;
        state
            .handle_buy_order(ANN, &order_of(vendor, &wanted))
            .await;
        left -= cost;
        assert_eq!(weight::gold_inside(&state.world, pack), left);
    }
    let carried = carried(&state);
    for bought in [
        "RingmailChest",
        "Helmet",
        "Mace",
        "SmithHammer",
        "Bandage",
        "HealPotion",
        "MortarPestle",
    ] {
        assert!(carried.iter().any(|t| t == bought), "{bought}: {carried:?}");
    }
    Ok(())
}

/// `0x9F`: an offer to sell `item`.
fn sale_of(vendor: Serial, item: Serial) -> Vec<u8> {
    let mut raw = vec![0x9F, 0, 15];
    raw.extend_from_slice(&vendor.raw().to_be_bytes());
    raw.extend_from_slice(&1u16.to_be_bytes());
    raw.extend_from_slice(&item.raw().to_be_bytes());
    raw.extend_from_slice(&1u16.to_be_bytes());
    raw
}

/// A gump left open from before does not get a murderer served (RFC-0038 §8).
#[tokio::test]
async fn a_shop_takes_no_order_of_whom_it_holds_for_a_murderer() -> Result<(), String> {
    let (mut state, mut rx, ann) = shard()?;
    let shop = state.config.npcs.iter().position(|npc| {
        let mut sells = npc.sells.iter();
        sells.any(|ware| ware.item_type == "Mace")
    });
    let shop = shop.ok_or("who sells maces")?;
    state.config.npcs[shop].buys = vec![crate::vendors::Purchase {
        item_type: "Mace".to_string(),
        price: 5,
    }];
    state.run_tick(0.05).await;
    let pack = state.worn_backpack(ann).ok_or("a backpack")?;
    let maces = [(); 2].map(|()| super::lodes::give(&mut state, pack, "Mace"));
    let [sold, kept] = maces;
    let (sold, kept) = (sold?, kept?);
    assert!(state.ensure_builtin_type(crate::loot::GOLD));
    let gold = GameCommand::SpawnItemIn {
        item_type: crate::loot::GOLD.to_string(),
        container: pack,
        at: Point3D::new(60, 80, 0),
        amount: 500,
        hue: None,
    };
    run(&mut state, gold)?;
    go_and_say(&mut state, ann, (0, 4), "buy").await?;
    let packets = sent(&mut rx).into_iter().map(|(_, packet)| packet);
    let packets: Vec<ServerPacket> = packets.collect();
    let vendor = packets.iter().find_map(|packet| match packet {
        ServerPacket::OpenContainer { serial, gump, .. } if *gump == 0x30 => Some(*serial),
        _ => None,
    });
    let vendor = vendor.ok_or("no shop opens")?;
    let mace = *shown(&packets).get("mace").ok_or("a mace")?;

    let order = order_of(vendor, &[mace]);
    state.handle_buy_order(ANN, &order).await;
    assert_eq!(weight::gold_inside(&state.world, pack), 500 - 28);
    state.handle_sell_order(ANN, &sale_of(vendor, sold)).await;
    assert_eq!(weight::gold_inside(&state.world, pack), 500 - 28 + 5);

    let bob = super::law::spawn_player(&mut state, 77, "Bob", SessionId(77))?;
    let tell = |state: &mut ShardState, teller, hearers| {
        let tale = GameCommand::Tell {
            teller,
            hearers,
            said: super::gossip::murder(ann, bob),
            stance: uo_ecsr::Stance::Swears,
            tick: state.tick,
        };
        run(state, tale)
    };
    tell(&mut state, vendor, Vec::new())?;
    let before = state.world.snapshot();
    let refuses = |packets: &[(SessionId, ServerPacket)]| {
        let mut packets = packets.iter();
        packets.any(|(_, packet)| {
            matches!(packet, ServerPacket::UnicodeMessage { serial, text, .. }
                if *serial == vendor && text == "Não faço negócio com assassinos.")
        })
    };
    sent(&mut rx);
    state.handle_buy_order(ANN, &order).await;
    assert!(refuses(&sent(&mut rx)));
    state.handle_sell_order(ANN, &sale_of(vendor, kept)).await;
    assert!(refuses(&sent(&mut rx)));
    assert_eq!(state.world.snapshot(), before);

    // Bob keeps no shop: a forged order does not get out of him what he heard.
    tell(&mut state, bob, Vec::new())?;
    let beside = state.world.mobile_snapshot(ann);
    let beside = beside.map_err(|e| e.to_string())?.pos;
    let go = GameCommand::Teleport {
        mobile: bob,
        facet: Facet::Felucca,
        to: beside,
    };
    run(&mut state, go)?;
    sent(&mut rx);
    let to_bob = sale_of(bob, kept);
    state.handle_sell_order(ANN, &to_bob).await;
    assert!(sent(&mut rx).is_empty());
    Ok(())
}

#[tokio::test]
async fn the_town_has_an_anvil_and_a_forge_nobody_carries_off() -> Result<(), String> {
    let (mut state, _rx, ann) = shard()?;
    for _ in 0..3 {
        state.run_tick(0.05).await;
    }
    let between = Point3D::new(PLAZA.x + 5, PLAZA.y - 4, PLAZA.z);
    let go = GameCommand::Teleport {
        mobile: ann,
        facet: Facet::Felucca,
        to: between,
    };
    run(&mut state, go)?;
    assert!(state.near_anvil_and_forge(ann), "both within reach");
    let near = state.world.items_in_range(Facet::Felucca, between, 2);
    let fixed: Vec<Serial> = near
        .into_iter()
        .filter(|&item| {
            let stack = state.world.item_stack(item);
            stack.is_ok_and(|stack| stack.weight == uo_ecsr::FIXED_WEIGHT)
        })
        .collect();
    assert_eq!(fixed.len(), 2);
    for item in fixed {
        let lift = GameCommand::LiftItem {
            mobile: ann,
            item,
            amount: None,
        };
        assert!(state.apply_command(lift).is_err(), "it stays");
    }
    Ok(())
}
