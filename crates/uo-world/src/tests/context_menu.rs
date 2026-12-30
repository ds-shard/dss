//! What a player can do from a menu (`0xBF` `0x13` to `0x15`, RFC-0010 §3, `context_menu.rs`).

use super::law::{PLAZA, spawn_player};
use super::portals::{run, sent};
use super::*;
use crate::context_menu::Act;
use crate::npcs;
use crate::sky::{DAY_LIGHT, NIGHT_LIGHT};
use crate::vendors::{Purchase, Ware};
use uo_ecsr::PetOrder;
use uo_protocol::{Menu, MenuEntry};
use uo_types::Capabilities;

pub(super) const ANN: SessionId = SessionId(1);
pub(super) const BOB: SessionId = SessionId(2);

pub(super) type Shard = (ShardState, mpsc::Receiver<NetCommand>, Serial);

/// Ann by daylight on the plaza, with a client that draws menus in words; two tiles south of her
/// the guild officer, and beside her a vendor and a banker.
pub(super) async fn plaza() -> Result<Shard, String> {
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
pub(super) fn told(rx: &mut mpsc::Receiver<NetCommand>) -> Vec<ServerPacket> {
    let packets = sent(rx).into_iter().filter(|(to, _)| *to == ANN);
    packets.map(|(_, packet)| packet).collect()
}

pub(super) fn texts(packets: &[ServerPacket]) -> Vec<&str> {
    let texts = packets.iter().filter_map(|packet| match packet {
        ServerPacket::UnicodeMessage { text, .. } => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

/// The menu Ann gets of `serial`; empty when there is none.
pub(super) async fn menu(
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
pub(super) async fn reads(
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
pub(super) async fn picks(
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

pub(super) fn named(state: &ShardState, name: &str) -> Result<Serial, String> {
    let near = state.world.mobiles_in_range(Facet::Felucca, PLAZA, 10);
    near.into_iter()
        .find(|&mobile| state.world.entity_name(mobile).as_deref() == Some(name))
        .ok_or_else(|| name.to_string())
}

pub(super) fn lies(state: &mut ShardState, item_type: &str, dx: u16) -> Result<Serial, String> {
    let item = GameCommand::SpawnItem {
        item_type: item_type.to_string(),
        facet: Facet::Felucca,
        at: Point3D::new(PLAZA.x + dx, PLAZA.y, PLAZA.z),
        amount: 1,
        hue: None,
    };
    run(state, item)?.ok_or_else(|| item_type.to_string())
}

pub(super) fn beast(
    state: &mut ShardState,
    key: &str,
    name: &str,
    body: u16,
    dx: u16,
) -> Result<Serial, String> {
    let at = Point3D::new(PLAZA.x + dx, PLAZA.y, PLAZA.z);
    let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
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
    });
    run(state, spawn)?.ok_or_else(|| name.to_string())
}

pub(super) fn stands(state: &mut ShardState, mobile: Serial, dx: u16) -> Result<(), String> {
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
    let sells = [
        (3_006_103, number("Comprar")),
        (3_006_104, number("Vender")),
    ];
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
    let bought = picks(&mut state, &mut rx, vendor, "Comprar").await?;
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
    let sold = picks(&mut state, &mut rx, vendor, "Vender").await?;
    let list = |packet: &ServerPacket| matches!(packet, ServerPacket::VendorSellList { .. });
    assert!(sold.iter().any(list), "{sold:?}");

    let banker = named(&state, "Ada the banker")?;
    let banked = picks(&mut state, &mut rx, banker, "Abrir o banco").await?;
    let opens = |packet: &ServerPacket| matches!(packet, ServerPacket::OpenContainer { .. });
    assert!(banked.iter().any(opens), "{banked:?}");
    let balance = picks(&mut state, &mut rx, banker, "Perguntar o saldo").await?;
    let says = "Thy current bank balance is 0 gold.";
    assert!(texts(&balance).contains(&says), "{balance:?}");

    let officer = named(&state, "Gwen the guild officer")?;
    let handed = picks(&mut state, &mut rx, officer, "Entregar uma prova...").await?;
    let cursor = |packet: &ServerPacket| matches!(packet, ServerPacket::TargetCursor { .. });
    assert!(handed.iter().any(cursor), "{handed:?}");

    // From farther off they are asked in vain: it is grey, and a pick of it does nothing.
    stands(&mut state, ann, 15)?;
    let far = reads(&mut state, &mut rx, vendor).await?;
    assert_eq!(far[..2], ["(Comprar)", "(Vender)"]);
    let unheard = picks(&mut state, &mut rx, vendor, "Comprar").await?;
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
    assert_eq!(says, ["Pegar", "Arremessar...", "Examinar"]);
    let says = reads(&mut state, &mut rx, far).await?;
    assert_eq!(says, ["(Pegar)", "(Arremessar...)", "Examinar"]);

    state.open_container(ANN, pack).await;
    let packets = picks(&mut state, &mut rx, lute, "Pegar").await?;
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
    let hers = ["Largar no chão", "Arremessar...", "Examinar"];
    assert_eq!(says, hers, "there is nothing to take");

    // With something in hand there is no hand to take with, and what she holds stays there.
    let other = lies(&mut state, "Lute", 1)?;
    state.lift(ANN, other, 1).await;
    let near = lies(&mut state, "Lute", 1)?;
    let refused = picks(&mut state, &mut rx, near, "Pegar").await?;
    assert_eq!(texts(&refused), ["Você já está segurando alguma coisa."]);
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
    picks(&mut state, &mut rx, helm, "Vestir ou empunhar").await?;
    assert!(worn(&state));
    let other = lies(&mut state, "Helm", 1)?;
    let says = reads(&mut state, &mut rx, other).await?;
    let another = ["(Vestir ou empunhar)", "Pegar", "Arremessar...", "Examinar"];
    assert_eq!(says, another);
    picks(&mut state, &mut rx, helm, "Tirar").await?;
    assert!(!worn(&state));
    let inside = state.world.items_in_container(pack);
    assert!(inside.is_ok_and(|inside| inside.contains(&helm)));
    let says = reads(&mut state, &mut rx, helm).await?;
    assert_eq!(says[..2], ["Vestir ou empunhar", "Largar no chão"]);

    // What another wears is not on offer.
    let officer = named(&state, "Gwen the guild officer")?;
    let shoes = state.world.worn_items(officer).unwrap_or_default();
    let shoes = shoes.first().ok_or("she is dressed")?.serial;
    assert_eq!(reads(&mut state, &mut rx, shoes).await?, ["Examinar"]);
    Ok(())
}

#[tokio::test]
async fn food_is_eaten_and_a_chest_opened() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    run(&mut state, GameCommand::GrowHungry { mobile: ann })?;
    let bread = lies(&mut state, "Bread", 0)?;
    let says = reads(&mut state, &mut rx, bread).await?;
    assert_eq!(says, ["Comer", "Pegar", "Arremessar...", "Examinar"]);
    picks(&mut state, &mut rx, bread, "Comer").await?;
    assert!(!state.world.contains(bread), "eaten");
    // Its menu was still on the screen.
    state.handle_menu_pick(ANN, bread, 2).await;
    assert_eq!(texts(&told(&mut rx)), ["Agora não dá para fazer isso."]);

    let chest = lies(&mut state, "Chest", 1)?;
    let opened = picks(&mut state, &mut rx, chest, "Abrir").await?;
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
        !wild.contains(&"Domar".to_string()),
        "she knows nothing of it"
    );
    let skills = state.world.skills_of(ann);
    let mut skills = skills.map_err(|e| e.to_string())?;
    skills.set_base(crate::taming::ANIMAL_TAMING, 500);
    let learned = state.world.set_skills(ann, skills);
    learned.map_err(|e| e.to_string())?;
    let wild = reads(&mut state, &mut rx, horse).await?;
    assert!(wild.contains(&"Domar".to_string()), "{wild:?}");
    assert!(wild.contains(&"Atacar".to_string()), "{wild:?}");
    let began = picks(&mut state, &mut rx, horse, "Domar").await?;
    assert_eq!(texts(&began), ["Você começa a domar a criatura."]);

    let tame = GameCommand::Creature(CreatureCmd::Tame {
        tamer: ann,
        creature: horse,
    });
    run(&mut state, tame)?;
    let mine = reads(&mut state, &mut rx, horse).await?;
    assert_eq!(
        mine,
        [
            "Montar",
            "Me siga",
            "Me proteja",
            "Atacar alguém...",
            "Fique aqui",
            "Pare",
            "Libertar para sempre",
            "Examinar"
        ]
    );
    for (label, order) in [
        ("Fique aqui", PetOrder::Stay),
        ("Me proteja", PetOrder::Guard),
        ("Me siga", PetOrder::Follow(ann)),
    ] {
        picks(&mut state, &mut rx, horse, label).await?;
        assert_eq!(state.world.pet_order(horse), Some(order));
    }
    picks(&mut state, &mut rx, horse, "Montar").await?;
    assert_eq!(state.world.mount_of(ann), Some(horse));
    picks(&mut state, &mut rx, ann, "Descer da montaria").await?;
    assert_eq!(state.world.mount_of(ann), None);
    picks(&mut state, &mut rx, horse, "Libertar para sempre").await?;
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
    assert_eq!(says, ["Ver", "Convidar para o grupo", "Examinar"]);
    picks(&mut state, &mut rx, bob, "Convidar para o grupo").await?;
    let accept = uo_protocol::PartyRequest::Accept(ann);
    state.handle_party_request(BOB, accept).await;
    assert!(state.parties.together(ann, bob));
    let says = reads(&mut state, &mut rx, bob).await?;
    assert_eq!(says, ["Ver", "Tirar do grupo", "Examinar"]);
    picks(&mut state, &mut rx, bob, "Tirar do grupo").await?;
    assert!(!state.parties.together(ann, bob));

    stands(&mut state, bob, crate::DEFAULT_AOI_RANGE)?;
    state.config.sky.fixed_light = Some(NIGHT_LIGHT);
    let me = state.world.mobile_snapshot(ann);
    let me = me.map_err(|e| e.to_string())?;
    state.send_light(ANN, &me).await;
    let shape = reads(&mut state, &mut rx, bob).await?;
    assert_eq!(shape, ["Atacar", "(Agarrar)", "(Empurrar)", "(Examinar)"]);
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
    let blow = GameCommand::Combat(CombatCmd::Strike {
        attacker: wolf,
        defender: ann,
        damage: 10_000,
    });
    run(&mut state, blow)?;
    assert!(state.world.downed(ann).is_some());
    let refused = picks(&mut state, &mut rx, bread, "Pegar").await?;
    assert_eq!(texts(&refused), [crate::knockout::KNOCKED_OUT]);
    let opened = picks(&mut state, &mut rx, ann, "Abrir a mochila").await?;
    let opens = |packet: &ServerPacket| matches!(packet, ServerPacket::OpenContainer { .. });
    assert!(opened.iter().any(opens), "{opened:?}");
    Ok(())
}

/// What Ann's client is told one key does with `serial`, and that it is one entry at most.
async fn one_key(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    serial: Serial,
) -> Result<Option<String>, String> {
    let entries = menu(state, rx, serial).await?;
    let mut first = entries.into_iter().filter(|entry| entry.hint.first);
    let label = first.next().map(|entry| entry.label);
    assert_eq!(first.next(), None, "after {label:?}");
    Ok(label)
}

/// One key with somebody of the town asks and opens, and pays for nothing.
#[tokio::test]
async fn one_key_spends_nothing() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let gwen = state.config.npcs[0].clone();
    let keepers = (0..).zip(NpcRole::ALL).map(|(dx, &role)| NpcSpawn {
        name: format!("The {}", role.as_str()),
        role: Some(role),
        home: Point3D::new(PLAZA.x - 6 + dx, PLAZA.y + 3, PLAZA.z),
        ..gwen.clone()
    });
    state.config.npcs.extend(keepers);
    for spawn in npcs::spawn_commands(&state.world, None, &state.config.npcs) {
        run(&mut state, spawn)?;
    }
    state.run_tick(0.05).await;
    let priced = [
        "Pagar para recuperar a alma",
        "Pagar o imposto",
        "Trocar pedras mágicas por ouro",
        "Guardar um animal...",
    ];
    let mut listed = Vec::new();
    for role in NpcRole::ALL {
        let keeper = named(&state, &format!("The {}", role.as_str()))?;
        let first = one_key(&mut state, &mut rx, keeper).await?;
        let first = first.ok_or_else(|| format!("nothing first with the {}", role.as_str()))?;
        assert!(!priced.contains(&first.as_str()), "{first}");
        listed.extend(reads(&mut state, &mut rx, keeper).await?);
    }
    let offered = |label: &str| listed.iter().any(|it| it.trim_matches(['(', ')']) == label);
    assert!(priced.into_iter().all(offered), "{listed:?}");
    let own = one_key(&mut state, &mut rx, ann).await?;
    assert_eq!(own.as_deref(), Some("Abrir a mochila"));
    Ok(())
}

/// One key strikes at what is after the player, and never at a neighbour or a beast that grazes.
#[tokio::test]
async fn one_key_strikes_only_a_foe() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    let first = one_key(&mut state, &mut rx, bob).await?;
    assert_eq!(first.as_deref(), Some("Ver"));
    let cow = beast(&mut state, "cow", "a cow", 0x00D8, 1)?;
    let first = one_key(&mut state, &mut rx, cow).await?;
    assert_eq!(first.as_deref(), Some("Examinar"));
    let entries = menu(&mut state, &mut rx, cow).await?;
    let of = |label: &str| {
        let entry = entries.iter().find(|entry| entry.label == label);
        entry
            .map(|entry| entry.hint)
            .ok_or_else(|| label.to_string())
    };
    assert!(of("Atacar")?.hostile && of("Provocar")?.hostile);
    assert!(of("Examinar")?.look && !of("Examinar")?.hostile);
    assert_eq!((of("Atacar")?.reach, of("Agarrar")?.reach), (None, Some(1)));

    let turn = GameCommand::Combat(CombatCmd::Attack {
        mobile: cow,
        target: Some(ann),
    });
    run(&mut state, turn)?;
    let first = one_key(&mut state, &mut rx, cow).await?;
    assert_eq!(first.as_deref(), Some("Atacar"));
    picks(&mut state, &mut rx, cow, "Atacar").await?;
    assert_eq!(state.world.combatant(ann), Some(cow));
    let me = state.world.mobile_snapshot(ann);
    assert!(me.is_ok_and(|me| me.war_mode), "nobody strikes in peace");
    Ok(())
}

/// One key takes nothing that would make a thief of the player.
#[tokio::test]
async fn one_key_robs_nobody() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    let chest = lies(&mut state, "Chest", 1)?;
    for innocents in [false, true] {
        if innocents {
            // As if the chest were what Bob left behind when he fell.
            let tick = state.tick;
            state.law.corpse_fell(&state.world, bob, chest, tick);
        }
        assert_eq!(
            one_key(&mut state, &mut rx, chest).await?.as_deref(),
            Some("Abrir")
        );
        picks(&mut state, &mut rx, chest, "Abrir").await?;
        let lute = GameCommand::SpawnItemIn {
            item_type: "Lute".to_string(),
            container: chest,
            at: Point3D::new(40, 40, 0),
            amount: 1,
            hue: None,
        };
        let lute = run(&mut state, lute)?.ok_or("a lute")?;
        let says = reads(&mut state, &mut rx, lute).await?;
        assert!(says.contains(&"Pegar".to_string()));
        // To throw what lies in a corpse is to loot it.
        assert_eq!(says.contains(&"Arremessar...".to_string()), !innocents);
        let first = one_key(&mut state, &mut rx, lute).await?;
        let harmless = if innocents { "Examinar" } else { "Pegar" };
        assert_eq!(first.as_deref(), Some(harmless));
        assert!(!state.law.is_criminal(ann, state.tick));
    }
    Ok(())
}

/// What is too far says how near one must come; what waits for something else does not say so by
/// being near enough already.
#[tokio::test]
async fn a_client_knows_how_near_to_walk() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let far = lies(&mut state, "Lute", 6)?;
    let entries = menu(&mut state, &mut rx, far).await?;
    let take = entries.iter().find(|entry| entry.label == "Pegar");
    let take = take.ok_or("nothing to take")?;
    assert_eq!((take.ready, take.hint.reach), (false, Some(2)));
    assert!(take.hint.first, "after a walk");
    let vendor = named(&state, "Bram the baker")?;
    stands(&mut state, ann, 15)?;
    let entries = menu(&mut state, &mut rx, vendor).await?;
    let buy = entries.first().ok_or("nothing to buy")?;
    let reach = u8::try_from(crate::vendors::VENDOR_RANGE).ok();
    assert_eq!((buy.ready, buy.hint.reach), (false, reach));
    // What she carries is as near as it can be.
    let pack = state.worn_backpack(ann).ok_or("a pack")?;
    let entries = menu(&mut state, &mut rx, pack).await?;
    assert!(entries.iter().all(|entry| entry.hint.reach.is_none()));
    // One takes a thing from two tiles away, and throws it from the next one.
    let near = lies(&mut state, "Lute", 2)?;
    stands(&mut state, ann, 0)?;
    let entries = menu(&mut state, &mut rx, near).await?;
    let throw = entries.iter().find(|entry| entry.label == "Arremessar...");
    let throw = throw.ok_or("nothing to throw")?;
    assert_eq!((throw.ready, throw.hint.reach), (false, Some(1)));
    // To walk to a horse is no help to who sits on another.
    let (one, other) = (
        beast(&mut state, "baio", "Baio", 0xC8, 1)?,
        beast(&mut state, "alazao", "Alazão", 0xC8, 9)?,
    );
    for creature in [one, other] {
        let tame = GameCommand::Creature(CreatureCmd::Tame {
            tamer: ann,
            creature,
        });
        run(&mut state, tame)?;
    }
    picks(&mut state, &mut rx, one, "Montar").await?;
    let entries = menu(&mut state, &mut rx, other).await?;
    let mount = entries.iter().find(|entry| entry.label == "Montar");
    let mount = mount.ok_or("no other horse")?;
    assert_eq!((mount.ready, mount.hint.reach), (false, None));
    assert!(!mount.hint.first);
    Ok(())
}

/// Bandaging, putting down and striking a vein with no cursor to aim.
#[tokio::test]
async fn hands_do_what_a_cursor_did() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    let healthy = reads(&mut state, &mut rx, bob).await?;
    let blow = GameCommand::Combat(CombatCmd::Strike {
        attacker: ann,
        defender: bob,
        damage: 5,
    });
    run(&mut state, blow)?;
    assert_eq!(
        reads(&mut state, &mut rx, bob).await?,
        healthy,
        "with no bandage"
    );
    let bandages = super::rescue::bandages(&mut state, ann)?;
    picks(&mut state, &mut rx, bob, "Enfaixar").await?;
    let left = state.world.item_stack(bandages).map(|pile| pile.amount);
    assert_eq!(left.ok(), Some(49));

    picks(&mut state, &mut rx, bandages, "Largar no chão").await?;
    let lies = state.world.ground_item(bandages);
    assert!(lies.is_ok_and(|it| (it.pos.x, it.pos.y) == (PLAZA.x, PLAZA.y)));
    assert_eq!(state.world.held_item(ann), None);
    Ok(())
}

/// An open portal is there to walk into, and whoever already stands on it goes too.
#[tokio::test]
async fn a_portal_is_entered_from_its_menu() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = super::portals::plaza().await?;
    let session = state.sessions.get_mut(&ANN).ok_or("Ann's session")?;
    session.capabilities = Capabilities::MENU_TEXT;
    let gates = state.world.portal_gates();
    let blue = gates.into_iter().find(|(_, gate)| gate.open);
    let (blue, _) = blue.ok_or("an open portal")?;
    let entries = menu(&mut state, &mut rx, blue).await?;
    let enter = entries.first().ok_or("nothing to do with it")?;
    assert_eq!((enter.label.as_str(), enter.ready), ("Entrar", false));
    assert_eq!((enter.hint.first, enter.hint.reach), (true, Some(0)));
    let at = state.world.ground_item(blue).map_err(|e| e.to_string())?;
    let put = state.world.set_mobile_position(ann, at.facet, at.pos);
    put.map_err(|e| e.to_string())?;
    picks(&mut state, &mut rx, blue, "Entrar").await?;
    let below = state.world.mobile_snapshot(ann).map(|me| me.facet);
    assert_eq!(below.ok(), uo_ecsr::floor_facet(1));
    // The step that brought her there came before the pick did: nothing is wrong.
    let index = Act::Enter.index();
    state.handle_menu_pick(ANN, blue, index).await;
    assert_eq!(texts(&told(&mut rx)), Vec::<&str>::new());
    Ok(())
}

/// An explorer finds what the shard keeps for it on its own menu, and the officer what it is for.
#[tokio::test]
async fn nothing_asks_for_a_command_one_has_to_know() -> Result<(), String> {
    let (mut state, mut rx, ann) = plaza().await?;
    let own = reads(&mut state, &mut rx, ann).await?;
    let says = [
        "Abrir a mochila",
        "Ver",
        "Ver meu progresso",
        "Ver os horários do Labirinto",
        "Ver meu bestiário",
        "Ver o que me contaram",
        "Ver meus mortos",
    ];
    assert_eq!(own, says);
    let stands = picks(&mut state, &mut rx, ann, "Ver meu progresso").await?;
    assert!(!texts(&stands).is_empty(), "{stands:?}");
    let officer = named(&state, "Gwen the guild officer")?;
    let says = reads(&mut state, &mut rx, officer).await?;
    let asked = [
        "Entregar uma prova...",
        "Perguntar as novidades",
        "Perguntar o que faz",
    ];
    assert_eq!(says, [&asked[..], &["Ver", "Examinar"]].concat());
    let help = picks(&mut state, &mut rx, officer, "Perguntar o que faz").await?;
    assert!(!texts(&help).is_empty(), "{help:?}");
    Ok(())
}
