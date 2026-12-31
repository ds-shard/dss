//! Secure trades, parties, banks and vendors.

use super::*;

/// RFC-0030 §1: gold dropped on another player opens a secure trade; what each puts in
/// its box shows in both windows, clears both accept boxes, and changes hands only once
/// both accepted. A cancelled trade leaves an offer in its owner's backpack.
#[tokio::test]
async fn two_players_swap_gold_through_a_secure_trade() -> Result<(), String> {
    let (dir, path) = temp_db("trade")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let (facet, spawn) = cfg.spawn;
    cfg.item_types = vec![gold_coin()];
    let pile = |x, amount| ItemPlacement {
        item_type: GOLD.to_string(),
        facet,
        at: Point3D::new(x, spawn.y, spawn.z),
        amount,
        hue: None,
    };
    cfg.items = vec![pile(spawn.x + 1, 30), pile(spawn.x - 1, 20)];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    // Bob first: a client learns its own backpack before anyone else is in view.
    let (mut bob, bob_entry) = login_entry(shard.local_addr, "Bob", "pw", ver).await?;
    let (mut ann, ann_entry) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
    let pile_at = |entry: &Entry, x| {
        entry
            .ground
            .iter()
            .find(|(item, _)| item.pos.x == x)
            .map(|(item, _)| item.serial)
            .ok_or("a pile lies beside the spawn")
    };
    let thirty = pile_at(&ann_entry, spawn.x + 1)?;
    let twenty = pile_at(&bob_entry, spawn.x - 1)?;
    let bob_pack = bob_entry
        .backpack
        .ok_or_else(|| format!("Bob wears a backpack: {:?}", bob_entry.worn))?;
    while maybe_packet(&mut ann).await?.is_some() {}
    while maybe_packet(&mut bob).await?.is_some() {}

    // Ann drops her thirty coins on Bob: a trade opens for both, with her offer in it.
    lift_part_and_drop(&mut ann, ver, thirty, 30, bob_entry.serial, (30, 30)).await?;
    let packets = drain_through(&mut ann, |p| matches!(p, ServerPacket::DropAck)).await?;
    let (ann_box, bob_box) =
        trade_boxes(&packets).ok_or_else(|| format!("Ann's window opens: {packets:?}"))?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::ContainerItem { item, .. }
                if item.serial == thirty && item.container == ann_box && item.amount == 30
        )),
        "the gold lies in Ann's box: {packets:?}"
    );
    let packets = drain_through(
        &mut bob,
        |p| matches!(p, ServerPacket::ContainerItem { item, .. } if item.serial == thirty),
    )
    .await?;
    assert_eq!(
        trade_boxes(&packets),
        Some((bob_box, ann_box)),
        "{packets:?}"
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::TradeOpen { partner, name, .. }
                if *partner == ann_entry.serial && name == "Ann"
        )),
        "{packets:?}"
    );

    // Bob cannot take Ann's gold out of her box.
    lift_part_and_drop(&mut bob, ver, thirty, 30, bob_pack, (50, 50)).await?;
    let packets = drain_through(&mut bob, |p| matches!(p, ServerPacket::LiftReject { .. })).await?;
    assert_eq!(lift_rejects(&packets), vec![LiftRejectReason::NotYours]);

    // Ann accepts; Bob's offer clears her box before he accepts too.
    let accept = |container, yes| ClientPacket::SecureTrade {
        container,
        action: TradeAction::Accept(yes),
    };
    send(&mut ann, &accept(ann_box, true)).await?;
    let packets = drain_through(&mut bob, |p| {
        matches!(
            p,
            ServerPacket::TradeChecks {
                mine: false,
                theirs: true,
                ..
            }
        )
    })
    .await?;
    assert!(!packets.is_empty());
    lift_part_and_drop(&mut bob, ver, twenty, 20, bob_box, (10, 10)).await?;
    let packets = drain_through(&mut ann, |p| {
        matches!(
            p,
            ServerPacket::TradeChecks {
                mine: false,
                theirs: false,
                ..
            }
        )
    })
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::ContainerItem { item, .. }
                if item.serial == twenty && item.container == bob_box && item.amount == 20
        )),
        "Ann sees Bob's offer in his box: {packets:?}"
    );
    while maybe_packet(&mut bob).await?.is_some() {}
    send(&mut ann, &accept(ann_box, true)).await?;
    send(&mut bob, &accept(bob_box, true)).await?;
    let packets = drain_through(
        &mut ann,
        |p| matches!(p, ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 20),
    )
    .await?;
    assert!(
        packets
            .iter()
            .any(|p| matches!(p, ServerPacket::TradeClose { container } if *container == ann_box)),
        "the window closes: {packets:?}"
    );
    let packets = drain_through(
        &mut bob,
        |p| matches!(p, ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 30),
    )
    .await?;
    assert!(
        packets
            .iter()
            .any(|p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == ann_box)),
        "{packets:?}"
    );

    // A second trade, cancelled: Bob's thirty coins stay in his backpack.
    lift_part_and_drop(&mut bob, ver, thirty, 30, ann_entry.serial, (0, 0)).await?;
    let packets = drain_through(&mut bob, |p| matches!(p, ServerPacket::DropAck)).await?;
    let (bob_box, _) = trade_boxes(&packets).ok_or_else(|| format!("{packets:?}"))?;
    send(
        &mut bob,
        &ClientPacket::DoubleClick {
            serial: bob_pack,
            paperdoll: false,
        },
    )
    .await?;
    let packets = drain_through(&mut bob, |p| {
        matches!(p, ServerPacket::ContainerContents { .. })
    })
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::ContainerContents { items, .. }
                if items.iter().all(|item| item.serial != thirty)
        )),
        "an offer is not shown in the backpack: {packets:?}"
    );
    send(
        &mut bob,
        &ClientPacket::SecureTrade {
            container: bob_box,
            action: TradeAction::Cancel,
        },
    )
    .await?;
    let packets = drain_through(&mut bob, |p| {
        matches!(p, ServerPacket::ContainerItem { item, .. }
            if item.serial == thirty && item.container == bob_pack)
    })
    .await?;
    assert!(
        packets
            .iter()
            .any(|p| matches!(p, ServerPacket::TradeClose { container } if *container == bob_box)),
        "{packets:?}"
    );
    drain_through(
        &mut ann,
        |p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == bob_box),
    )
    .await?;
    shard.shutdown_and_wait().await;
    drop(dir);
    Ok(())
}

/// Ann offers Bob a bag in an open trade, with one of everything a double click uses up in it,
/// and a stack of gold: some straight in the bag, some in a pouch inside it.
struct BagOffer {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    ann: Serial,
    /// Bob's backpack.
    bob_pack: Serial,
    /// Ann's backpack.
    pack: Serial,
    bag: Serial,
    pouch: Serial,
    potion: Serial,
    bandage: Serial,
    apple: Serial,
    essence: Serial,
    gold: Serial,
    ann_box: Serial,
    bob_box: Serial,
}

/// An item of a type of its own called `name`, in `container`.
pub(super) fn put_in(
    state: &mut ShardState,
    container: Serial,
    name: &str,
    graphic: u16,
    amount: u16,
) -> Result<Serial, String> {
    portals::run(
        state,
        GameCommand::DefineItemType {
            item_type: name.to_string(),
            name: name.to_lowercase(),
            graphic,
            hue: 0,
            weight: 1,
        },
    )?;
    portals::run(
        state,
        GameCommand::SpawnItemIn {
            item_type: name.to_string(),
            container,
            at: Point3D::new(50, 50, 0),
            amount,
            hue: None,
        },
    )?
    .ok_or_else(|| name.to_string())
}

impl BagOffer {
    async fn new() -> Result<Self, String> {
        let (mut state, mut rx, ann, bob) = portals::plaza().await?;
        for player in [ann, bob] {
            state.ensure_backpack(player);
        }
        let (pack, _) = state.backpack_of(ann).ok_or("Ann's pack")?;
        let (bob_pack, _) = state.backpack_of(bob).ok_or("Bob's pack")?;
        let bag = put_in(&mut state, pack, "Bag", 0x0E76, 1)?;
        let pouch = put_in(&mut state, bag, "Pouch", 0x0E79, 1)?;
        let potion = put_in(&mut state, pouch, "HealPotion", 0x0F0C, 1)?;
        let bandage = put_in(&mut state, bag, "Bandage", 0x0E21, 1)?;
        let apple = put_in(&mut state, bag, "Apple", 0x09D0, 1)?;
        let gold = put_in(&mut state, bag, GOLD, 0x0EED, 30)?;
        let essence = Self::essence_in(&mut state, ann, bag)?;
        // Ann is hurt and hungry, so nothing but the trade keeps her from any of it.
        let mut vitals = state.world.vitals_of(ann).map_err(|e| e.to_string())?;
        vitals.hits = 1;
        state
            .world
            .set_vitals(ann, vitals)
            .map_err(|e| e.to_string())?;
        state.world.set_hunger(ann, 5).map_err(|e| e.to_string())?;
        portals::sent(&mut rx);

        lift(&mut state, bag, 1).await;
        drop_on(&mut state, bag, bob).await;
        let opened: Vec<ServerPacket> = portals::sent(&mut rx)
            .into_iter()
            .filter(|(to, _)| *to == portals::ANN)
            .map(|(_, packet)| packet)
            .collect();
        let (ann_box, bob_box) = trade_boxes(&opened).ok_or("a trade opens")?;
        Ok(Self {
            state,
            rx,
            ann,
            bob_pack,
            pack,
            bag,
            pouch,
            potion,
            bandage,
            apple,
            essence,
            gold,
            ann_box,
            bob_box,
        })
    }

    /// An essence `ann` picked up and dropped in `container`.
    fn essence_in(
        state: &mut ShardState,
        ann: Serial,
        container: Serial,
    ) -> Result<Serial, String> {
        portals::run(
            state,
            GameCommand::DefineEssence {
                name: "Essence_Offered".to_string(),
                props: uo_ecsr::EssenceProps {
                    grade: 9,
                    color: uo_ecsr::EssenceColor::Green,
                    is_guardian: false,
                    passive_id: 1,
                    active_ids: [1, 0, 0, 0],
                    soul_cost: 1,
                },
                graphic: 0x1F1C,
                hue: 0,
            },
        )?;
        let (facet, pos) = state.config.spawn;
        let essence = portals::run(
            state,
            GameCommand::SpawnEssenceDrop {
                prefab: "Essence_Offered".to_string(),
                facet,
                pos,
                expires_tick: 1_000_000,
            },
        )?
        .ok_or("an essence")?;
        for command in [
            GameCommand::LiftItem {
                mobile: ann,
                item: essence,
                amount: None,
            },
            GameCommand::DropItem {
                mobile: ann,
                item: essence,
                target: uo_ecsr::DropTarget::Container {
                    container,
                    pos: None,
                },
            },
        ] {
            portals::run(state, command)?;
        }
        Ok(essence)
    }

    /// `who` ticks its accept box.
    async fn accept(&mut self, who: SessionId) {
        let container = if who == portals::ANN {
            self.ann_box
        } else {
            self.bob_box
        };
        let tick = ClientPacket::SecureTrade {
            container,
            action: TradeAction::Accept(true),
        };
        let version = ClientVersion::default();
        self.state.handle_packet(who, version, tick).await;
    }

    /// Whether Bob was told, since it was last asked, that both accept boxes are clear, once
    /// the open trades were looked at as every tick does.
    async fn cleared(&mut self) -> bool {
        self.state.run_trades().await;
        portals::sent(&mut self.rx).iter().any(|(to, packet)| {
            *to == portals::BOB
                && matches!(
                    packet,
                    ServerPacket::TradeChecks {
                        mine: false,
                        theirs: false,
                        ..
                    }
                )
        })
    }

    /// Whose pack the bag lies in.
    fn bag_in(&self) -> Option<Serial> {
        let held = self.state.world.contained_item(self.bag);
        held.ok().map(|held| held.container)
    }
}

/// `0x07` from Ann's client.
async fn lift(state: &mut ShardState, item: Serial, amount: u16) {
    let mut raw = vec![0x07u8];
    raw.extend_from_slice(&item.raw().to_be_bytes());
    raw.extend_from_slice(&amount.to_be_bytes());
    state.handle_lift_request(portals::ANN, &raw).await;
}

/// `0x08` from Ann's client, on a mobile or an item.
async fn drop_on(state: &mut ShardState, item: Serial, target: Serial) {
    let mut raw = vec![0x08u8];
    raw.extend_from_slice(&item.raw().to_be_bytes());
    raw.extend_from_slice(&[0, 40, 0, 40, 0, 0]);
    raw.extend_from_slice(&target.raw().to_be_bytes());
    state.handle_drop_request(portals::ANN, &raw).await;
}

/// The three steps of issue #270: Ann offers a bag and Bob accepts, she takes the potion out of
/// it, and she accepts. Bob does not get the bag without the potion.
#[tokio::test]
async fn a_bag_emptied_after_the_partner_accepted_does_not_change_hands() -> Result<(), String> {
    let mut offer = BagOffer::new().await?;
    offer.accept(portals::BOB).await;
    lift(&mut offer.state, offer.potion, 1).await;
    assert_eq!(offer.state.world.held_item(offer.ann), Some(offer.potion));
    offer.accept(portals::ANN).await;
    assert_eq!(offer.bag_in(), Some(offer.pack), "the bag is still Ann's");
    assert!(offer.cleared().await, "and Bob is asked again");

    // Bob takes it as it now is.
    offer.accept(portals::BOB).await;
    offer.accept(portals::ANN).await;
    assert_eq!(offer.bag_in(), Some(offer.bob_pack));
    Ok(())
}

/// Nothing inside an offered bag is used, however deep it lies, and refusing it leaves the
/// offer as Bob accepted it. What lies outside the bag is used as ever.
#[tokio::test]
async fn what_lies_in_an_offered_bag_is_not_used() -> Result<(), String> {
    let mut offer = BagOffer::new().await?;
    let spare = put_in(&mut offer.state, offer.pack, "HealPotion", 0x0F0C, 1)?;
    offer.accept(portals::BOB).await;
    portals::sent(&mut offer.rx);
    for item in [offer.potion, offer.bandage, offer.apple, offer.essence] {
        offer
            .state
            .handle_double_click(portals::ANN, item, false)
            .await;
        let shown: Vec<ServerPacket> = portals::sent(&mut offer.rx)
            .into_iter()
            .map(|(_, packet)| packet)
            .collect();
        assert!(
            said(&shown, "Não dá para usar isso enquanto estiver na troca."),
            "{item}: {shown:?}"
        );
        assert!(offer.state.world.contains(item), "{item} is still there");
        assert!(
            !shown
                .iter()
                .any(|packet| matches!(packet, ServerPacket::TargetCursor { .. })),
            "nobody is asked whom to bandage: {shown:?}"
        );
    }
    let held = offer.state.world.held_essences(offer.ann);
    assert_eq!(held.map(|held| held.len()), Ok(0));

    offer
        .state
        .handle_double_click(portals::ANN, spare, false)
        .await;
    assert!(!offer.state.world.contains(spare), "the spare one is drunk");
    assert!(!offer.cleared().await, "none of which changed the offer");
    offer.accept(portals::ANN).await;
    assert_eq!(offer.bag_in(), Some(offer.bob_pack), "Bob gets the bag");
    let inside = offer.state.world.items_in_container(offer.bag);
    assert_eq!(inside.map(|inside| inside.len()), Ok(5), "with all in it");
    Ok(())
}

/// What each player's client was sent about the container `open`: its gump, and how many items
/// came with it.
fn opened(sent: &[(SessionId, ServerPacket)], open: Serial) -> Vec<(SessionId, usize)> {
    let gumps = sent.windows(2).filter_map(|pair| match pair {
        [
            (to, ServerPacket::OpenContainer { serial, .. }),
            (_, ServerPacket::ContainerContents { items, .. }),
        ] if *serial == open => Some((*to, items.len())),
        _ => None,
    });
    gumps.collect()
}

/// RFC-0043 §2: a double click by either player opens an offered bag, and a pouch in it, for
/// both. Each sees what changes there. The partner can neither use, take nor put anything.
#[tokio::test]
async fn both_players_look_into_an_offered_bag() -> Result<(), String> {
    let mut offer = BagOffer::new().await?;
    let torch = put_in(&mut offer.state, offer.pack, "Torch", 0x0F6B, 1)?;
    for (who, container, holds) in [
        (portals::BOB, offer.bag, 5),
        (portals::BOB, offer.pouch, 1),
        (portals::ANN, offer.bag, 5),
    ] {
        offer.state.handle_double_click(who, container, false).await;
        assert_eq!(
            opened(&portals::sent(&mut offer.rx), container),
            [(portals::ANN, holds), (portals::BOB, holds)],
            "{who:?} opened {container}"
        );
    }

    // Bob looks, and that is all.
    offer
        .state
        .handle_double_click(portals::BOB, offer.potion, false)
        .await;
    let answer = portals::sent(&mut offer.rx);
    assert!(
        matches!(answer.as_slice(), [(portals::BOB, ServerPacket::UnicodeMessage { text, .. })]
            if text == "Não dá para usar isso enquanto estiver na troca."),
        "{answer:?}"
    );
    // His client puts back what he may not take (issue #318): the bag in the trade window, and
    // the potion in its pouch.
    for (item, put_back) in [(offer.bag, None), (offer.potion, Some(offer.pouch))] {
        let mut raw = vec![0x07u8];
        raw.extend_from_slice(&item.raw().to_be_bytes());
        raw.extend_from_slice(&1u16.to_be_bytes());
        offer.state.handle_lift_request(portals::BOB, &raw).await;
        let answer = portals::sent(&mut offer.rx);
        let shown = match answer.as_slice() {
            [(portals::BOB, ServerPacket::LiftReject { .. })] => None,
            [
                (portals::BOB, ServerPacket::LiftReject { .. }),
                (portals::BOB, ServerPacket::ContainerItem { item: shown, .. }),
            ] if shown.serial == item => Some(shown.container),
            _ => return Err(format!("{item}: {answer:?}")),
        };
        assert_eq!(shown, put_back, "{item}");
    }
    let bob = offer.state.session_to_serial[&portals::BOB];
    let ring = put_in(&mut offer.state, offer.bob_pack, "Ring", 0x108A, 1)?;
    portals::run(
        &mut offer.state,
        GameCommand::LiftItem {
            mobile: bob,
            item: ring,
            amount: None,
        },
    )?;
    let mut raw = vec![0x08u8];
    raw.extend_from_slice(&ring.raw().to_be_bytes());
    raw.extend_from_slice(&[0, 40, 0, 40, 0, 0]);
    raw.extend_from_slice(&offer.bag.raw().to_be_bytes());
    offer.state.handle_drop_request(portals::BOB, &raw).await;
    let ring_in = offer.state.world.contained_item(ring);
    assert_eq!(ring_in.map(|held| held.container), Ok(offer.bob_pack));
    portals::sent(&mut offer.rx);

    // What Ann takes out and puts in shows on Bob's screen, and he is asked again.
    offer.accept(portals::BOB).await;
    lift(&mut offer.state, offer.apple, 1).await;
    let sent = portals::sent(&mut offer.rx);
    assert!(
        sent.contains(&(
            portals::BOB,
            ServerPacket::RemoveEntity {
                serial: offer.apple
            }
        )),
        "{sent:?}"
    );
    assert!(offer.cleared().await);
    drop_on(&mut offer.state, offer.apple, offer.pack).await;
    lift(&mut offer.state, torch, 1).await;
    portals::sent(&mut offer.rx);
    drop_on(&mut offer.state, torch, offer.bag).await;
    let torch_in = offer.state.world.contained_item(torch);
    assert_eq!(torch_in.map(|held| held.container), Ok(offer.bag));
    let shown: Vec<SessionId> = portals::sent(&mut offer.rx)
        .into_iter()
        .filter_map(|(to, packet)| match packet {
            ServerPacket::ContainerItem { item, .. }
                if item.serial == torch && item.container == offer.bag =>
            {
                Some(to)
            }
            _ => None,
        })
        .collect();
    assert_eq!(shown, [portals::ANN, portals::BOB], "in the bag, for both");
    assert!(offer.cleared().await);
    Ok(())
}

/// Whatever takes an offer out of the window ends the looking: the client shuts what lay in it,
/// and the partner hears no more of it.
#[tokio::test]
async fn an_offered_bag_is_shut_when_it_leaves_the_trade() -> Result<(), String> {
    let open = |offer: &BagOffer, who: SessionId| -> Vec<Serial> {
        let open = &offer.state.sessions[&who].open_containers;
        [offer.bag, offer.pouch]
            .into_iter()
            .filter(|container| open.contains(container))
            .collect()
    };
    for ending in ["lifted", "pouch lifted", "cancelled", "exchanged"] {
        let mut offer = BagOffer::new().await?;
        for container in [offer.bag, offer.pouch] {
            offer
                .state
                .handle_double_click(portals::BOB, container, false)
                .await;
        }
        assert_eq!(open(&offer, portals::BOB), [offer.bag, offer.pouch]);
        let mut left = Vec::new();
        match ending {
            "lifted" => lift(&mut offer.state, offer.bag, 1).await,
            "pouch lifted" => {
                // Out of reach by a step, Ann's chest stays open on their screen.
                let chest = Serial::new(0x4000_FFFF);
                let ann = offer.state.sessions.get_mut(&portals::ANN).ok_or("Ann")?;
                ann.open_containers.insert(chest);
                lift(&mut offer.state, offer.pouch, 1).await;
                offer.state.run_trades().await;
                let ann = &offer.state.sessions[&portals::ANN];
                assert!(ann.open_containers.contains(&chest), "not the trade's");
                left.push(offer.bag);
            }
            "cancelled" => offer.state.cancel_trade_of(offer.ann).await,
            _ => {
                offer.accept(portals::ANN).await;
                offer.accept(portals::BOB).await;
                assert_eq!(offer.bag_in(), Some(offer.bob_pack));
            }
        }
        assert_eq!(open(&offer, portals::BOB), left, "{ending}");
        portals::sent(&mut offer.rx);
        if ending == "cancelled" {
            for player in [portals::ANN, portals::BOB] {
                offer
                    .state
                    .handle_double_click(player, offer.bag, false)
                    .await;
            }
            assert_eq!(
                opened(&portals::sent(&mut offer.rx), offer.bag),
                [(portals::ANN, 5)],
                "it is Ann's alone again"
            );
        }
    }
    Ok(())
}

/// An offer that is thrown away lies on the ground for both, once the trade has let go of it.
#[tokio::test]
async fn an_offer_thrown_on_the_ground_stays_on_both_screens() -> Result<(), String> {
    let mut trade = BagOffer::new().await?;
    let (_, at) = trade.state.config.spawn;
    let throw = uo_ecsr::PhysicalAction::Throw {
        target: trade.bag,
        dest: Point3D::new(at.x + 1, at.y, at.z),
    };
    let thrown = trade.state.perform_action(trade.ann, throw).await;
    thrown.map_err(|e| format!("{e:?}"))?;
    trade.state.run_trades().await;
    assert_eq!(trade.state.trades.offered_by(trade.bag), None);
    let sent = portals::sent(&mut trade.rx);
    for player in [portals::ANN, portals::BOB] {
        let shown = |(to, packet): &(SessionId, ServerPacket)| match packet {
            _ if *to != player => None,
            ServerPacket::RemoveEntity { serial } if *serial == trade.bag => Some(false),
            ServerPacket::WorldItem { item, .. } if item.serial == trade.bag => Some(true),
            _ => None,
        };
        let last = sent.iter().rev().find_map(shown);
        assert_eq!(last, Some(true), "{player:?}: {sent:?}");
    }
    Ok(())
}

/// Whatever goes into an offered bag or comes out of it, or changes there, clears both accept
/// boxes, once.
#[tokio::test]
async fn a_change_inside_an_offered_bag_clears_the_accept_boxes() -> Result<(), String> {
    let mut offer = BagOffer::new().await?;
    let coin = put_in(&mut offer.state, offer.pack, GOLD, 0x0EED, 5)?;
    let torch = put_in(&mut offer.state, offer.pack, "Torch", 0x0F6B, 1)?;
    offer.accept(portals::BOB).await;
    assert!(!offer.cleared().await, "nothing changed yet");

    lift(&mut offer.state, offer.gold, 10).await;
    assert!(offer.cleared().await, "a stack was split");
    offer.accept(portals::BOB).await;
    assert!(!offer.cleared().await, "it is weighed as it now is");
    drop_on(&mut offer.state, offer.gold, offer.pack).await;
    assert!(!offer.cleared().await, "outside the bag nothing matters");

    let left = offer.state.world.items_in_container(offer.bag);
    let left = left.map_err(|e| e.to_string())?.into_iter().find(|&item| {
        let stack = offer.state.world.item_stack(item);
        stack.is_ok_and(|stack| stack.item_type.as_deref() == Some(GOLD))
    });
    let left = left.ok_or("the other twenty coins")?;
    lift(&mut offer.state, coin, 5).await;
    offer.accept(portals::BOB).await;
    drop_on(&mut offer.state, coin, left).await;
    assert_eq!(offer.state.world.amount_of(left), Ok(25));
    assert!(offer.cleared().await, "coins joined the stack");

    lift(&mut offer.state, torch, 1).await;
    offer.accept(portals::BOB).await;
    drop_on(&mut offer.state, torch, offer.potion).await;
    let torch_in = offer.state.world.contained_item(torch);
    assert_eq!(torch_in.map(|held| held.container), Ok(offer.pouch));
    assert!(offer.cleared().await, "a torch went into the pouch");

    // Bandaging was under way before the offer: the cursor still uses the bandage up.
    offer.accept(portals::BOB).await;
    assert!(offer.state.consume(offer.ann, offer.bandage).await);
    assert!(offer.cleared().await, "a bandage was used up");
    assert_eq!(offer.bag_in(), Some(offer.pack));
    Ok(())
}

/// RFC-0030 §3: a player invites another with the party gump's target cursor; the invited
/// one accepts, both get the member list and each other's real hits, talk on the party
/// line, and the party disbands when one of the two leaves.
#[tokio::test]
async fn two_players_form_a_party_talk_and_disband() -> Result<(), String> {
    let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut ann, ann_entry) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
    let (mut bob, bob_entry) = login_entry(shard.local_addr, "Bob", "pw", ver).await?;
    let (ann_serial, bob_serial) = (ann_entry.serial, bob_entry.serial);
    while maybe_packet(&mut ann).await?.is_some() {}
    while maybe_packet(&mut bob).await?.is_some() {}

    // Ann asks to add a member and picks Bob; Bob is invited.
    send(&mut ann, &ClientPacket::Party(PartyRequest::Add)).await?;
    let packets =
        drain_through(&mut ann, |p| matches!(p, ServerPacket::TargetCursor { .. })).await?;
    assert!(said(&packets, "Who would you like to add to your party?"));
    let cursor = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::TargetCursor { cursor, .. } => Some(*cursor),
            _ => None,
        })
        .ok_or("a target cursor")?;
    send(
        &mut ann,
        &ClientPacket::TargetResponse {
            cursor_type: uo_protocol::TARGET_OBJECT,
            cursor,
            flags: 0,
            serial: bob_serial,
            x: 0,
            y: 0,
            z: 0,
            graphic: 0,
        },
    )
    .await?;
    let packets = drain_through(&mut ann, |p| {
        matches!(p, ServerPacket::UnicodeMessage { text, .. }
            if text == "You have invited them to join the party.")
    })
    .await?;
    assert!(!packets.is_empty());
    let packets = drain_through(
        &mut bob,
        |p| matches!(p, ServerPacket::UnicodeMessage { text, .. } if text.contains("/accept")),
    )
    .await?;
    assert!(
        packets
            .iter()
            .any(|p| matches!(p, ServerPacket::PartyInvite { leader } if *leader == ann_serial)),
        "{packets:?}"
    );

    // Bob accepts: both learn the list, Ann first, and each other's real hits.
    send(
        &mut bob,
        &ClientPacket::Party(PartyRequest::Accept(ann_serial)),
    )
    .await?;
    let members = vec![ann_serial, bob_serial];
    for (client, other) in [(&mut ann, bob_serial), (&mut bob, ann_serial)] {
        let packets = drain_through(client, |p| {
            matches!(p, ServerPacket::MobileStatus { serial, details: None, .. }
                if *serial == other)
        })
        .await?;
        assert!(
            packets
                .iter()
                .any(|p| matches!(p, ServerPacket::PartyMembers { members: m } if *m == members)),
            "{packets:?}"
        );
        assert!(
            packets.iter().any(|p| matches!(p,
                ServerPacket::MobileStatus { serial, hits, hits_max, .. }
                    if *serial == other && *hits == *hits_max && *hits_max > 25)),
            "a party member's bar shows real hits: {packets:?}"
        );
    }

    // Ann speaks on the party line; Bob hears it.
    send(
        &mut ann,
        &ClientPacket::Party(PartyRequest::Say("  to the dungeon  ".to_string())),
    )
    .await?;
    let packets = drain_through(&mut bob, |p| {
        matches!(p, ServerPacket::PartyText { from, text, private: false }
            if *from == ann_serial && text == "to the dungeon")
    })
    .await?;
    assert!(!packets.is_empty());

    // Bob leaves: a party of one disbands.
    send(
        &mut bob,
        &ClientPacket::Party(PartyRequest::Remove(bob_serial)),
    )
    .await?;
    let packets = drain_through(
        &mut ann,
        |p| matches!(p, ServerPacket::PartyRemoved { members, .. } if members.is_empty()),
    )
    .await?;
    assert!(
        said(&packets, "The last person has left the party..."),
        "{packets:?}"
    );
    send(
        &mut ann,
        &ClientPacket::Party(PartyRequest::Say("anyone?".to_string())),
    )
    .await?;
    let packets = drain_through(&mut ann, |p| {
        matches!(p, ServerPacket::UnicodeMessage { text, .. } if text == "You are not in a party.")
    })
    .await?;
    assert!(!packets.is_empty());
    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn a_banker_keeps_the_gold_of_a_player_in_its_bank_box() -> Result<(), String> {
    let (dir, path) = temp_db("bank")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let (facet, spawn) = cfg.spawn;
    cfg.item_types = vec![gold_coin()];
    let gold_at = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
    cfg.items = vec![ItemPlacement {
        item_type: GOLD.to_string(),
        facet,
        at: gold_at,
        amount: 30,
        hue: None,
    }];
    cfg.npcs = vec![NpcSpawn {
        name: "Ada the banker".to_string(),
        key: RuleKey::of("ada_the_banker"),
        role: Some(NpcRole::Banker),
        body: 0x0191,
        hue: 0x83EA,
        facet,
        home: Point3D::new(spawn.x - 2, spawn.y, spawn.z),
        range: 0,
        outfit: default_outfit(0x0191),
        sells: Vec::new(),
        buys: Vec::new(),
    }];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, ann) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
    let (banker, banker_worn) = ann
        .others
        .first()
        .cloned()
        .ok_or("the banker stands by the spawn")?;
    assert!(
        banker_worn
            .iter()
            .any(|&(layer, _, _)| layer == Layer::Shirt),
        "the banker wears its clothes: {banker_worn:?}"
    );
    let pile = ann
        .ground
        .iter()
        .find(|(item, _)| item.pos == gold_at)
        .map(|(item, _)| item.serial)
        .ok_or("the gold lies at the player's feet")?;
    while maybe_packet(&mut reader).await?.is_some() {}

    send(&mut reader, &ClientPacket::AttackRequest { serial: banker }).await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::ChangeCombatant { .. })
    })
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::ChangeCombatant { combatant } if *combatant == Serial::ZERO
        )),
        "a banker cannot be attacked: {packets:?}"
    );

    say(&mut reader, "Bank, please").await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::OpenContainer { .. })
    })
    .await?;
    let bank = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::WornItem { serial, layer, .. } if *layer == Layer::Bank => Some(*serial),
            _ => None,
        })
        .ok_or_else(|| format!("the bank box is shown to its owner: {packets:?}"))?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::OpenContainer { serial, gump, .. } if *serial == bank && *gump == 0x4A
        )),
        "{packets:?}"
    );

    lift_part_and_drop(&mut reader, ver, pile, 30, bank, (0xFFFF, 0xFFFF)).await?;
    let packets = drain_through(&mut reader, |p| matches!(p, ServerPacket::DropAck)).await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::ContainerItem { item, .. } if item.container == bank && item.amount == 30
        )),
        "the gold goes in the bank box: {packets:?}"
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 0
        )),
        "gold in the bank is not carried: {packets:?}"
    );

    say(&mut reader, "balance").await?;
    let packets = drain_through(
        &mut reader,
        |p| matches!(p, ServerPacket::UnicodeMessage { serial, .. } if *serial == banker),
    )
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { serial, text, .. }
                if *serial == banker && text == "Thy current bank balance is 30 gold."
        )),
        "{packets:?}"
    );

    // 14 steps east take the player more than 12 tiles from the banker, at the pace of a run.
    for sequence in 0..15 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        send(
            &mut reader,
            &ClientPacket::MoveRequest {
                direction: Direction::East,
                running: true,
                sequence,
                fastwalk_key: 0,
            },
        )
        .await?;
    }
    let packets = drain_through(
        &mut reader,
        |p| matches!(p, ServerPacket::RemoveEntity { serial } if *serial == bank),
    )
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::RemoveEntity { serial } if *serial == bank
        )),
        "the bank box closes: {packets:?}"
    );
    let mut lift = vec![0x07u8];
    lift.extend_from_slice(&pile.raw().to_be_bytes());
    lift.extend_from_slice(&30u16.to_be_bytes());
    reader
        .stream
        .write_all(&lift)
        .await
        .map_err(|e| e.to_string())?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::LiftReject { .. })
    })
    .await?;
    assert!(!lift_rejects(&packets).is_empty(), "{packets:?}");
    shard.shutdown_and_wait().await;
    drop(dir);
    Ok(())
}

/// A vendor shows its wares on "buy", sells what it has for the gold in the backpack, cuts
/// an order to its stock, and refuses an order the player cannot pay for or carry.
#[tokio::test]
async fn a_vendor_sells_its_stock_for_gold_from_the_backpack() -> Result<(), String> {
    let (dir, path) = temp_db("vendor")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let (facet, spawn) = cfg.spawn;
    let item_type = |item_type: &str, name: &str, graphic, weight| ItemType {
        item_type: item_type.to_string(),
        name: name.to_string(),
        graphic,
        hue: 0,
        weight,
    };
    cfg.item_types = vec![
        gold_coin(),
        item_type("Torch", "torch", 0x0F6B, 1),
        item_type("Boulder", "boulder", 0x1363, 400),
    ];
    let gold_at = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
    cfg.items = vec![ItemPlacement {
        item_type: GOLD.to_string(),
        facet,
        at: gold_at,
        amount: 30,
        hue: None,
    }];
    let ware = |item_type: &str, price, stock| Ware {
        item_type: item_type.to_string(),
        price,
        stock,
    };
    cfg.npcs = vec![NpcSpawn {
        name: "Bram the provisioner".to_string(),
        key: RuleKey::of("bram_the_provisioner"),
        role: Some(NpcRole::Vendor),
        body: 0x0190,
        hue: 0x83EA,
        facet,
        home: Point3D::new(spawn.x - 2, spawn.y, spawn.z),
        range: 0,
        outfit: default_outfit(0x0190),
        sells: vec![ware("Torch", 8, 3), ware("Boulder", 1, 5)],
        buys: vec![Purchase {
            item_type: "Torch".to_string(),
            price: 4,
        }],
    }];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, ann) = login_entry(shard.local_addr, "Ann", "pw", ver).await?;
    let (vendor, _) = ann
        .others
        .first()
        .cloned()
        .ok_or("the vendor stands by the spawn")?;
    let pack = ann.backpack.ok_or("a new character wears a backpack")?;
    let pile = ann
        .ground
        .iter()
        .find(|(item, _)| item.pos == gold_at)
        .map(|(item, _)| item.serial)
        .ok_or("the gold lies at the player's feet")?;
    while maybe_packet(&mut reader).await?.is_some() {}

    say(&mut reader, "I'd like to buy").await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::OpenContainer { .. })
    })
    .await?;
    let shop_layers: Vec<(Layer, Serial)> = packets
        .iter()
        .filter_map(|p| match p {
            ServerPacket::WornItem {
                serial,
                layer,
                mobile,
                ..
            } if *mobile == vendor => Some((*layer, *serial)),
            _ => None,
        })
        .collect();
    assert_eq!(
        shop_layers.iter().map(|&(l, _)| l).collect::<Vec<_>>(),
        [Layer::ShopBuy, Layer::ShopResale, Layer::ShopSell],
        "ClassicUO needs all three shop containers: {packets:?}"
    );
    let shop = shop_layers[0].1;
    let shown: Vec<ContainedItem> = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::ContainerContents { items, .. } => Some(items.clone()),
            _ => None,
        })
        .ok_or_else(|| format!("the wares are shown: {packets:?}"))?;
    assert_eq!(
        shown
            .iter()
            .map(|i| (i.graphic, i.amount, i.container))
            .collect::<Vec<_>>(),
        [(0x1363, 5, shop), (0x0F6B, 3, shop)],
        "the last ware first, with its stock"
    );
    let (torches, boulders) = (shown[1].serial, shown[0].serial);
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::VendorBuyList { container, wares }
                if *container == shop
                    && wares.iter().map(|w| (w.price, w.name.as_str())).eq([(8, "torch"), (1, "boulder")])
        )),
        "{packets:?}"
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::OpenContainer { serial, gump, .. } if *serial == vendor && *gump == 0x30
        )),
        "{packets:?}"
    );

    order(&mut reader, vendor, &[(torches, 2)]).await?;
    let packets = drain_through(
        &mut reader,
        |p| matches!(p, ServerPacket::UnicodeMessage { serial, .. } if *serial == vendor),
    )
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { text, .. } if text.contains("canst not afford")
        )),
        "no gold, no torches: {packets:?}"
    );
    assert!(
        !packets
            .iter()
            .any(|p| matches!(p, ServerPacket::EndVendorBuy { .. }))
    );

    lift_part_and_drop(&mut reader, ver, pile, 30, ann.serial, (0xFFFF, 0xFFFF)).await?;
    drain_through(&mut reader, |p| matches!(p, ServerPacket::DropAck)).await?;
    order(&mut reader, vendor, &[(torches, 5)]).await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::EndVendorBuy { .. })
    })
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { text, .. }
                if text == "The total of thy purchase is 24 gold. My thanks for the patronage."
        )),
        "five torches asked, the three it has sold: {packets:?}"
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 6
        )),
        "{packets:?}"
    );
    assert!(
        packets
            .iter()
            .any(|p| matches!(p, ServerPacket::EndVendorBuy { vendor: v } if *v == vendor))
    );

    send(
        &mut reader,
        &ClientPacket::DoubleClick {
            serial: pack,
            paperdoll: false,
        },
    )
    .await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::ContainerContents { .. })
    })
    .await?;
    let inside: Vec<(u16, u16)> = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::ContainerContents { items, .. } => {
                Some(items.iter().map(|i| (i.graphic, i.amount)).collect())
            }
            _ => None,
        })
        .ok_or_else(|| format!("the backpack opens: {packets:?}"))?;
    assert_eq!(
        inside.iter().filter(|&&(g, _)| g == 0x0F6B).count(),
        3,
        "{inside:?}"
    );
    assert!(inside.contains(&(0x0EED, 6)), "{inside:?}");

    say(&mut reader, "buy").await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::OpenContainer { .. })
    })
    .await?;
    let shown = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::ContainerContents { items, .. } => {
                Some(items.iter().map(|i| i.serial).collect::<Vec<_>>())
            }
            _ => None,
        })
        .ok_or_else(|| format!("{packets:?}"))?;
    assert_eq!(shown, [boulders], "the torches are sold out");

    order(&mut reader, vendor, &[(boulders, 2)]).await?;
    let packets = drain_through(
        &mut reader,
        |p| matches!(p, ServerPacket::UnicodeMessage { serial, .. } if *serial == vendor),
    )
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { text, .. } if text == "Thy backpack cannot hold all that."
        )),
        "800 stones do not fit a backpack: {packets:?}"
    );

    // RFC-0026 §6: Bram buys torches back at 4 gold each.
    say(&mut reader, "sell").await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::VendorSellList { .. })
    })
    .await?;
    let offers = packets
        .iter()
        .find_map(|p| match p {
            ServerPacket::VendorSellList { vendor: v, offers } if *v == vendor => {
                Some(offers.clone())
            }
            _ => None,
        })
        .ok_or_else(|| format!("the sell gump opens: {packets:?}"))?;
    assert_eq!(
        offers
            .iter()
            .map(|o| (o.graphic, o.amount, o.price, o.name.as_str()))
            .collect::<Vec<_>>(),
        [(0x0F6B, 1, 4, "torch"); 3],
        "the three torches, and not the gold: {offers:?}"
    );
    let left = offers[2].serial;
    sell(
        &mut reader,
        vendor,
        &[
            (offers[0].serial, 1),
            (offers[0].serial, 1),
            (offers[1].serial, 9),
            (pile, 6),
        ],
    )
    .await?;
    let packets = drain_through(
        &mut reader,
        |p| matches!(p, ServerPacket::UnicodeMessage { serial, .. } if *serial == vendor),
    )
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::UnicodeMessage { text, .. }
                if text == "Thank you! I bought 2 items. Here is your 8 gold."
        )),
        "each torch once, one unit each, and never the gold: {packets:?}"
    );
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::MobileStatus { details: Some(d), .. } if d.gold == 14
        )),
        "{packets:?}"
    );
    say(&mut reader, "sell").await?;
    let packets = drain_through(&mut reader, |p| {
        matches!(p, ServerPacket::VendorSellList { .. })
    })
    .await?;
    assert!(
        packets.iter().any(|p| matches!(
            p,
            ServerPacket::VendorSellList { offers, .. }
                if offers.len() == 1 && offers[0].serial == left
        )),
        "one torch is left: {packets:?}"
    );
    shard.shutdown_and_wait().await;
    drop(dir);
    Ok(())
}

/// The other side's offer lies in a window the player has open: a click names it, and what is
/// in an offered bag once the bag is open.
#[tokio::test]
async fn a_click_names_what_the_other_side_offers() -> Result<(), String> {
    let mut offer = BagOffer::new().await?;
    let (bag, apple, bob) = (offer.bag, offer.apple, portals::BOB);
    let (state, rx) = (&mut offer.state, &mut offer.rx);
    assert_eq!(status::names_on_click(state, rx, bob, bag).await, ["bag"]);
    assert!(
        status::names_on_click(state, rx, bob, apple)
            .await
            .is_empty()
    );
    state.handle_double_click(bob, bag, false).await;
    assert_eq!(
        status::names_on_click(state, rx, bob, apple).await,
        ["apple"]
    );
    Ok(())
}
