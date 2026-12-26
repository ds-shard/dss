//! What a player can do from a menu (`0xBF` `0x13` to `0x15`, RFC-0010 §3, `context_menu.rs`).

use super::law::{PLAZA, spawn_player};
use super::portals::{run, sent};
use super::*;
use crate::sky::{DAY_LIGHT, NIGHT_LIGHT};
use crate::vendors::{Purchase, Ware};
use uo_ecsr::PetOrder;
use uo_protocol::{Menu, MenuEntry};
use uo_types::Capabilities;

const ANN: SessionId = SessionId(1);
const BOB: SessionId = SessionId(2);

type Shard = (ShardState, mpsc::Receiver<NetCommand>, Serial);

/// Ann by daylight on the plaza, with a client that draws menus in words; two tiles south of her
/// the guild officer, and beside her a vendor and a banker.
async fn plaza() -> Result<Shard, String> {
    let (mut state, mut rx) = super::law::law_shard(None, true)?;
    state.config.sky.fixed_light = Some(DAY_LIGHT);
    let gwen = state.config.npcs[0].clone();
    let person = |name: &str, role, dx| NpcSpawn {
        name: name.to_string(),
        role: Some(role),
        home: Point3D::new(PLAZA.x + dx, PLAZA.y, PLAZA.z),
        ..gwen.clone()
    };
    let vendor = NpcSpawn {
        sells: vec![Ware {
            item_type: "Bread".to_string(),
            price: 3,
            stock: 5,
        }],
        buys: vec![Purchase {
            item_type: "Bread".to_string(),
            price: 1,
        }],
        ..person("Bram the baker", NpcRole::Vendor, 1)
    };
    let banker = person("Ada the banker", NpcRole::Banker, 3);
    state.config.npcs.extend([vendor, banker]);
    for (item_type, name, graphic) in [
        ("Bread", "a loaf of bread", 0x103B),
        ("Lute", "a lute", 0x0EB3),
        ("Chest", "a wooden chest", 0x0E43),
    ] {
        let define = GameCommand::DefineItemType {
            item_type: item_type.to_string(),
            name: name.to_string(),
            graphic,
            hue: 0,
            weight: 1,
        };
        run(&mut state, define)?;
    }
    let ann = spawn_player(&mut state, 1, "Ann", ANN)?;
    state.run_tick(0.05).await;
    let session = state.sessions.get_mut(&ANN).ok_or("Ann's session")?;
    session.capabilities = Capabilities::MENU_TEXT;
    sent(&mut rx);
    Ok((state, rx, ann))
}

/// What Ann was sent since the last look.
fn told(rx: &mut mpsc::Receiver<NetCommand>) -> Vec<ServerPacket> {
    let packets = sent(rx).into_iter().filter(|(to, _)| *to == ANN);
    packets.map(|(_, packet)| packet).collect()
}

fn texts(packets: &[ServerPacket]) -> Vec<&str> {
    let texts = packets.iter().filter_map(|packet| match packet {
        ServerPacket::UnicodeMessage { text, .. } => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

/// The menu Ann gets of `serial`; empty when there is none.
async fn menu(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    serial: Serial,
) -> Result<Vec<MenuEntry<String>>, String> {
    sent(rx);
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    let ask = ClientPacket::MenuRequest { serial };
    state.handle_packet(ANN, version, ask).await;
    match told(rx).as_slice() {
        [] => Ok(Vec::new()),
        [ServerPacket::TextMenu(menu)] if menu.serial == serial => Ok(menu.entries.clone()),
        other => Err(format!("a menu, not {other:?}")),
    }
}

/// The menu as it reads, what is grey in brackets.
async fn reads(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    serial: Serial,
) -> Result<Vec<String>, String> {
    let entries = menu(state, rx, serial).await?;
    let read = |entry: MenuEntry<String>| match entry.ready {
        true => entry.label,
        false => format!("({})", entry.label),
    };
    Ok(entries.into_iter().map(read).collect())
}

/// Ann picks `label` from the menu of `serial`. What she is sent.
async fn picks(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    serial: Serial,
    label: &str,
) -> Result<Vec<ServerPacket>, String> {
    let entries = menu(state, rx, serial).await?;
    let entry = entries.iter().find(|entry| entry.label == label);
    let entry = entry.ok_or_else(|| format!("{label} is not in {entries:?}"))?;
    let index = entry.index;
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    let pick = ClientPacket::MenuPick { serial, index };
    state.handle_packet(ANN, version, pick).await;
    Ok(told(rx))
}

fn named(state: &ShardState, name: &str) -> Result<Serial, String> {
    let near = state.world.mobiles_in_range(Facet::Felucca, PLAZA, 10);
    near.into_iter()
        .find(|&mobile| state.world.entity_name(mobile).as_deref() == Some(name))
        .ok_or_else(|| name.to_string())
}

fn lies(state: &mut ShardState, item_type: &str, dx: u16) -> Result<Serial, String> {
    let item = GameCommand::SpawnItem {
        item_type: item_type.to_string(),
        facet: Facet::Felucca,
        at: Point3D::new(PLAZA.x + dx, PLAZA.y, PLAZA.z),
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
    dx: u16,
) -> Result<Serial, String> {
    let at = Point3D::new(PLAZA.x + dx, PLAZA.y, PLAZA.z);
    let spawn = GameCommand::SpawnCreature {
        key: uo_ecsr::RuleKey::new(key),
        name: name.to_string(),
        body,
        hue: 0,
        facet: Facet::Felucca,
        at,
        home: at,
        range: 0,
        temper: Temper::Calm,
        stats: None,
    };
    run(state, spawn)?.ok_or_else(|| name.to_string())
}

fn stands(state: &mut ShardState, mobile: Serial, dx: u16) -> Result<(), String> {
    let at = Point3D::new(PLAZA.x + dx, PLAZA.y, PLAZA.z);
    let moved = state.world.set_mobile_position(mobile, Facet::Felucca, at);
    moved.map(|_| ()).map_err(|e| e.to_string())
}

/// A client that has not said it draws words gets only what it has a text for, by the same
/// numbers.
#[tokio::test]
async fn a_classic_client_gets_what_it_has_words_for() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let vendor = named(&state, "Bram the baker")?;
    let in_words = menu(&mut state, &mut rx, vendor).await?;
    let number = |label: &str| {
        let entry = in_words.iter().find(|entry| entry.label == label);
        entry.map_or(0, |entry| entry.index)
    };
    let session = state.sessions.get_mut(&ANN).ok_or("Ann's session")?;
    session.capabilities = Capabilities::NONE;
    state.handle_menu_request(ANN, vendor).await;
    let packets = told(&mut rx);
    let [ServerPacket::Menu(Menu { serial, entries })] = packets.as_slice() else {
        return Err(format!("a menu, not {packets:?}"));
    };
    assert_eq!(*serial, vendor);
    assert!(
        entries.len() < in_words.len(),
        "it has no text for the rest"
    );
    let first: Vec<_> = entries.iter().take(2).map(|e| (e.label, e.index)).collect();
    let sells = [(3_006_103, number("Buy")), (3_006_104, number("Sell"))];
    assert_eq!(first, sells);
    state.handle_menu_request(ANN, ann).await;
    let packets = told(&mut rx);
    assert!(matches!(packets.as_slice(), [ServerPacket::Menu(_)]));
    assert_ne!(crate::session::CHARACTER_LIST_FLAGS & 0x08, 0);
    let bit = crate::session::SHARD_CAPABILITIES;
    assert!(bit.contains(Capabilities::MENU_TEXT));
    Ok(())
}

/// Buying, selling and banking with no word to know.
#[tokio::test]
async fn trade_needs_no_word() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let vendor = named(&state, "Bram the baker")?;
    let bought = picks(&mut state, &mut rx, vendor, "Buy").await?;
    let list = |packet: &ServerPacket| matches!(packet, ServerPacket::VendorBuyList { .. });
    assert!(bought.iter().any(list), "{bought:?}");
    let pack = state.worn_backpack(ann).ok_or("a pack")?;
    let bread = GameCommand::SpawnItemIn {
        item_type: "Bread".to_string(),
        container: pack,
        at: Point3D::new(40, 40, 0),
        amount: 1,
        hue: None,
    };
    run(&mut state, bread)?;
    let sold = picks(&mut state, &mut rx, vendor, "Sell").await?;
    let list = |packet: &ServerPacket| matches!(packet, ServerPacket::VendorSellList { .. });
    assert!(sold.iter().any(list), "{sold:?}");

    let banker = named(&state, "Ada the banker")?;
    let banked = picks(&mut state, &mut rx, banker, "Open bank box").await?;
    let opens = |packet: &ServerPacket| matches!(packet, ServerPacket::OpenContainer { .. });
    assert!(banked.iter().any(opens), "{banked:?}");
    let balance = picks(&mut state, &mut rx, banker, "Ask for the balance").await?;
    let says = "Thy current bank balance is 0 gold.";
    assert!(texts(&balance).contains(&says), "{balance:?}");

    let officer = named(&state, "Gwen the guild officer")?;
    let handed = picks(&mut state, &mut rx, officer, "Hand in evidence").await?;
    let cursor = |packet: &ServerPacket| matches!(packet, ServerPacket::TargetCursor { .. });
    assert!(handed.iter().any(cursor), "{handed:?}");

    // From farther off they are asked in vain: it is grey, and a pick of it does nothing.
    stands(&mut state, ann, 15)?;
    let far = reads(&mut state, &mut rx, vendor).await?;
    assert_eq!(far[..2], ["(Buy)", "(Sell)"]);
    let unheard = picks(&mut state, &mut rx, vendor, "Buy").await?;
    assert_eq!(unheard, []);
    Ok(())
}

/// A thing on the ground goes into the pack, and out of the client's sight before it does.
#[tokio::test]
async fn a_thing_is_taken_with_no_drag() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let pack = state.worn_backpack(ann).ok_or("a pack")?;
    let lute = lies(&mut state, "Lute", 1)?;
    let far = lies(&mut state, "Lute", 6)?;
    let says = reads(&mut state, &mut rx, lute).await?;
    assert_eq!(says, ["Take it", "Examine"]);
    let says = reads(&mut state, &mut rx, far).await?;
    assert_eq!(says, ["(Take it)", "Examine"]);

    state.open_container(ANN, pack).await;
    let packets = picks(&mut state, &mut rx, lute, "Take it").await?;
    let inside = state.world.items_in_container(pack);
    assert!(inside.is_ok_and(|inside| inside.contains(&lute)));
    assert_eq!(state.world.held_item(ann), None);
    let gone = packets.iter().rposition(
        |packet| matches!(packet, ServerPacket::RemoveEntity { serial } if *serial == lute),
    );
    let shown = packets
        .iter()
        .position(|packet| matches!(packet, ServerPacket::ContainerItem { .. }));
    assert!(gone.is_some() && gone < shown, "{packets:?}");
    let says = reads(&mut state, &mut rx, lute).await?;
    assert_eq!(says, ["Examine"], "it is hers already");

    // With something in hand there is no hand to take with, and what she holds stays there.
    let other = lies(&mut state, "Lute", 1)?;
    state.lift(ANN, other, 1).await;
    let near = lies(&mut state, "Lute", 1)?;
    let refused = picks(&mut state, &mut rx, near, "Take it").await?;
    assert_eq!(texts(&refused), ["You are already holding something."]);
    assert_eq!(state.world.held_item(ann), Some(other));
    Ok(())
}

/// Tile data says what is worn and where.
#[tokio::test]
async fn a_helm_is_put_on_and_taken_off() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let helms = bare_land(&[(0x1408, Layer::Helm)], &[])?;
    state.config.terrain = Some(Arc::new(helms));
    let define = GameCommand::DefineItemType {
        item_type: "Helm".to_string(),
        name: "a close helm".to_string(),
        graphic: 0x1408,
        hue: 0,
        weight: 5,
    };
    run(&mut state, define)?;
    let pack = state.worn_backpack(ann).ok_or("a pack")?;
    let helm = lies(&mut state, "Helm", 1)?;
    let worn = |state: &ShardState| {
        let worn = state.world.worn_items(ann).unwrap_or_default();
        worn.iter().any(|worn| worn.serial == helm)
    };
    picks(&mut state, &mut rx, helm, "Put it on").await?;
    assert!(worn(&state));
    let other = lies(&mut state, "Helm", 1)?;
    let says = reads(&mut state, &mut rx, other).await?;
    assert_eq!(says, ["(Put it on)", "Take it", "Examine"]);
    picks(&mut state, &mut rx, helm, "Take it off").await?;
    assert!(!worn(&state));
    let inside = state.world.items_in_container(pack);
    assert!(inside.is_ok_and(|inside| inside.contains(&helm)));
    let says = reads(&mut state, &mut rx, helm).await?;
    assert_eq!(says, ["Put it on", "Examine"]);

    // What another wears is not on offer.
    let officer = named(&state, "Gwen the guild officer")?;
    let shoes = state.world.worn_items(officer).unwrap_or_default();
    let shoes = shoes.first().ok_or("she is dressed")?.serial;
    assert_eq!(reads(&mut state, &mut rx, shoes).await?, ["Examine"]);
    Ok(())
}

#[tokio::test]
async fn food_is_eaten_and_a_chest_opened() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    run(&mut state, GameCommand::GrowHungry { mobile: ann })?;
    let bread = lies(&mut state, "Bread", 0)?;
    let says = reads(&mut state, &mut rx, bread).await?;
    assert_eq!(says, ["Eat", "Take it", "Examine"]);
    picks(&mut state, &mut rx, bread, "Eat").await?;
    assert!(!state.world.contains(bread), "eaten");
    // Its menu was still on the screen.
    state.handle_menu_pick(ANN, bread, 2).await;
    assert_eq!(texts(&told(&mut rx)), ["You cannot do that now."]);

    let chest = lies(&mut state, "Chest", 1)?;
    let opened = picks(&mut state, &mut rx, chest, "Open").await?;
    let opens = |packet: &ServerPacket| matches!(packet, ServerPacket::OpenContainer { serial, .. } if *serial == chest);
    assert!(opened.iter().any(opens), "{opened:?}");
    Ok(())
}

#[tokio::test]
async fn an_animal_is_tamed_and_told_what_to_do() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let horse = beast(&mut state, "horse", "a horse", 0x00C8, 1)?;
    let wild = reads(&mut state, &mut rx, horse).await?;
    assert!(
        !wild.contains(&"Tame".to_string()),
        "she knows nothing of it"
    );
    let skills = state.world.skills_of(ann);
    let mut skills = skills.map_err(|e| e.to_string())?;
    skills.set_base(crate::taming::ANIMAL_TAMING, 500);
    let learned = state.world.set_skills(ann, skills);
    learned.map_err(|e| e.to_string())?;
    let wild = reads(&mut state, &mut rx, horse).await?;
    assert!(wild.contains(&"Tame".to_string()), "{wild:?}");
    assert!(wild.contains(&"Attack".to_string()), "{wild:?}");
    let began = picks(&mut state, &mut rx, horse, "Tame").await?;
    assert_eq!(texts(&began), ["You start to tame the creature."]);

    let tame = GameCommand::Tame {
        tamer: ann,
        creature: horse,
    };
    run(&mut state, tame)?;
    let mine = reads(&mut state, &mut rx, horse).await?;
    assert_eq!(
        mine,
        [
            "Ride it",
            "Command: follow me",
            "Command: guard",
            "Command: attack",
            "Command: stay",
            "Command: stop",
            "Release",
            "Examine"
        ]
    );
    for (label, order) in [
        ("Command: stay", PetOrder::Stay),
        ("Command: guard", PetOrder::Guard),
        ("Command: follow me", PetOrder::Follow(ann)),
    ] {
        picks(&mut state, &mut rx, horse, label).await?;
        assert_eq!(state.world.pet_order(horse), Some(order));
    }
    picks(&mut state, &mut rx, horse, "Ride it").await?;
    assert_eq!(state.world.mount_of(ann), Some(horse));
    picks(&mut state, &mut rx, ann, "Dismount").await?;
    assert_eq!(state.world.mount_of(ann), None);
    picks(&mut state, &mut rx, horse, "Release").await?;
    assert_eq!(state.world.controlled_by(horse), None);
    Ok(())
}

/// The menu offers no crime, a party to those who are in none, and nothing of a shape but what
/// one does to a shape.
#[tokio::test]
async fn another_player_is_no_prey() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    let says = reads(&mut state, &mut rx, bob).await?;
    assert_eq!(says, ["Open paperdoll", "Add to party", "Examine"]);
    picks(&mut state, &mut rx, bob, "Add to party").await?;
    let accept = uo_protocol::PartyRequest::Accept(ann);
    state.handle_party_request(BOB, accept).await;
    assert!(state.parties.together(ann, bob));
    let says = reads(&mut state, &mut rx, bob).await?;
    assert_eq!(says, ["Open paperdoll", "Remove from party", "Examine"]);
    picks(&mut state, &mut rx, bob, "Remove from party").await?;
    assert!(!state.parties.together(ann, bob));

    stands(&mut state, bob, 18)?;
    state.config.sky.fixed_light = Some(NIGHT_LIGHT);
    let me = state.world.mobile_snapshot(ann);
    let me = me.map_err(|e| e.to_string())?;
    state.send_light(ANN, &me).await;
    let shape = reads(&mut state, &mut rx, bob).await?;
    assert_eq!(shape, ["Attack", "(Grapple)", "(Shove)", "(Examine)"]);
    let unseen = reads(&mut state, &mut rx, Serial(0x00FF_FFFF)).await?;
    assert_eq!(unseen, Vec::<String>::new());
    Ok(())
}

/// Who lies knocked out still looks into its bag, and does nothing else (RFC-0043 §3); a ghost
/// has no hands.
#[tokio::test]
async fn the_fallen_do_nothing_from_a_menu_either() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let bread = lies(&mut state, "Bread", 0)?;
    let wolf = beast(&mut state, "wolf", "a wolf", 0x00E1, 1)?;
    let blow = GameCommand::Strike {
        attacker: wolf,
        defender: ann,
        damage: 10_000,
    };
    run(&mut state, blow)?;
    assert!(state.world.downed(ann).is_some());
    let refused = picks(&mut state, &mut rx, bread, "Take it").await?;
    assert_eq!(texts(&refused), [crate::knockout::KNOCKED_OUT]);
    let opened = picks(&mut state, &mut rx, ann, "Open backpack").await?;
    let opens = |packet: &ServerPacket| matches!(packet, ServerPacket::OpenContainer { .. });
    assert!(opened.iter().any(opens), "{opened:?}");
    Ok(())
}

/// An explorer finds what the shard keeps for it on its own menu, and the officer what it is for.
#[tokio::test]
async fn nothing_asks_for_a_command_one_has_to_know() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let own = reads(&mut state, &mut rx, ann).await?;
    let says = [
        "Open backpack",
        "Open paperdoll",
        "How you stand",
        "The Labyrinth's hours",
        "Your bestiary",
        "What you were told",
        "Your dead",
    ];
    assert_eq!(own, says);
    let stands = picks(&mut state, &mut rx, ann, "How you stand").await?;
    assert!(!texts(&stands).is_empty(), "{stands:?}");
    let officer = named(&state, "Gwen the guild officer")?;
    let says = reads(&mut state, &mut rx, officer).await?;
    let asked = ["Hand in evidence", "Ask for news", "Ask what they do"];
    assert_eq!(says, [&asked[..], &["Open paperdoll", "Examine"]].concat());
    let help = picks(&mut state, &mut rx, officer, "Ask what they do").await?;
    assert!(!texts(&help).is_empty(), "{help:?}");
    Ok(())
}
