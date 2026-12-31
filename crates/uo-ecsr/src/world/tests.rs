use super::*;

#[test]
fn census_counts_serials_grid_and_tables() {
    let mut world = EcsrWorld::new();
    let empty = world.census();
    assert_eq!(empty.serials, 0);
    assert_eq!(empty.in_grid, 0);
    assert!(empty.prefabs >= 1, "the Human prefab exists from the start");
    assert!(empty.tables > 0 && empty.component_ids > 0);
    let mut spawned = Vec::new();
    for x in 0..3 {
        spawned.push(
            world
                .spawn_mobile(
                    "Census",
                    Some("Human"),
                    Facet::Felucca,
                    Point3D::new(1495 + x, 1629, 10),
                    None,
                )
                .expect("spawn"),
        );
    }
    for &mobile in &spawned[..2] {
        world
            .set_creature(
                mobile,
                Creature {
                    home: Point3D::new(1495, 1629, 10),
                    range: 4,
                    temper: crate::components::Temper::Calm,
                    damage: None,
                },
            )
            .expect("creature");
    }
    let after = world.census();
    assert_eq!(after.serials, 3);
    assert_eq!(after.in_grid, 3);
    assert_eq!(after.creatures, 2);
    assert_eq!(after.creatures, world.creatures().len());
    assert!(after.tables >= empty.tables);
}

#[test]
fn flecs_relationships_not_a_tree_semantics() {
    let mut world = EcsrWorld::new();

    // 1. Prefab inheritance via flecs::IsA (no OOP class hierarchy)
    let hero = world
        .spawn_mobile(
            "Aldric",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(1495, 1629, 10),
            None,
        )
        .expect("spawn hero");
    let orc = world
        .spawn_mobile(
            "Grishnak",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(1500, 1629, 10),
            Some(0x0011),
        )
        .expect("spawn orc");

    let hero_stats = world.stats_of(hero).expect("stats").expect("inherited");
    assert_eq!(hero_stats.str_val, 60);

    // 2. Symmetric HostileTo relationship: setting hero -> orc automatically implies orc -> hero!
    world.set_hostile(hero, orc).expect("set hostile");
    assert!(world.are_hostile(hero, orc).expect("hero->orc"));
    assert!(world.are_hostile(orc, hero).expect("symmetric orc->hero"));

    // 3. Non-exclusive multi-faction membership (Not-a-Tree!)
    world.join_faction(hero, "OrderOfSilver").expect("join 1");
    world.join_faction(hero, "ArcaneGuild").expect("join 2");
    assert!(world.is_member_of(hero, "OrderOfSilver").expect("member 1"));
    assert!(world.is_member_of(hero, "ArcaneGuild").expect("member 2"));

    // 4. Containment + Acyclic cycle rejection + Equipment transition
    let bag = world
        .spawn_item("Backpack", None, Some(0x0E75))
        .expect("bag");
    let pouch = world
        .spawn_item("Pouch", None, Some(0x0E79))
        .expect("pouch");
    let sword = world
        .spawn_item("Runic Longsword", Some("IronLongsword"), None)
        .expect("sword");

    world.put_in_container(pouch, bag).expect("pouch in bag");
    world
        .put_in_container(sword, pouch)
        .expect("sword in pouch");
    assert_eq!(world.items_in_container(pouch).expect("items"), vec![sword]);

    // Reject placing bag inside pouch (cycle!)
    let err = world
        .put_in_container(bag, pouch)
        .expect_err("must reject containment cycle");
    assert!(matches!(err, EcsrError::ContainmentCycle { .. }));

    // Equip sword onto hero (automatically leaves pouch container)
    world
        .equip_item(sword, hero, Layer::OneHanded)
        .expect("equip");
    assert!(
        world
            .items_in_container(pouch)
            .expect("pouch empty")
            .is_empty()
    );
    assert_eq!(
        world.equipped_items(hero).expect("equipped"),
        vec![(sword, Layer::OneHanded)]
    );

    // 5. AOI query scoped by (InFacet, Felucca)
    let nearby = world.mobiles_in_range(Facet::Felucca, Point3D::new(1495, 1629, 10), 18);
    assert_eq!(nearby.len(), 2);
    let trammel = world.mobiles_in_range(Facet::Trammel, Point3D::new(1495, 1629, 10), 18);
    assert!(trammel.is_empty());
}

#[test]
fn movement_turns_in_place_then_steps_one_tile() {
    let mut world = EcsrWorld::new();
    let hero = world
        .spawn_mobile(
            "Walker",
            Some("Human"),
            Facet::Felucca,
            Point3D::new(100, 100, 0),
            None,
        )
        .expect("spawn");

    // Initial facing is North. Requesting East first turns in place without translating XY.
    let turn = world
        .move_mobile(hero, Direction::East, false)
        .expect("turn");
    assert_eq!(turn.pos, Point3D::new(100, 100, 0));
    assert_eq!(turn.direction, Direction::East);
    assert!(!turn.running);

    // Next East step advances X by +1 and preserves running flag.
    let step = world
        .move_mobile(hero, Direction::East, true)
        .expect("step");
    assert_eq!(step.pos, Point3D::new(101, 100, 0));
    assert_eq!(step.direction, Direction::East);
    assert!(step.running);

    // Changing direction to South turns in place again without advancing Y.
    let turn_south = world
        .move_mobile(hero, Direction::South, false)
        .expect("turn south");
    assert_eq!(turn_south.pos, Point3D::new(101, 100, 0));
    assert_eq!(turn_south.direction, Direction::South);

    // Subsequent South step advances Y by +1.
    let step_south = world
        .move_mobile(hero, Direction::South, false)
        .expect("step south");
    assert_eq!(step_south.pos, Point3D::new(101, 101, 0));
}

fn felucca(x: u16, y: u16) -> Point3D {
    Point3D::new(x, y, 0)
}

#[test]
fn a_ghost_keeps_its_bank_box_and_a_banker_cannot_be_harmed() {
    let mut w = EcsrWorld::new();
    let hero = w
        .spawn_mobile("Hero", Some("Human"), Facet::Felucca, felucca(50, 50), None)
        .expect("spawn");
    let bank = w.spawn_item("Bank", None, Some(0x09AB)).expect("bank");
    let gold = w.spawn_item("Gold", None, Some(0x0EED)).expect("gold");
    w.equip_item(bank, hero, Layer::Bank).expect("equip");
    w.put_in_container(gold, bank).expect("gold in bank");
    w.kill(hero).expect("kill");
    assert!(
        w.equipped_items(hero)
            .expect("worn")
            .contains(&(bank, Layer::Bank))
    );
    assert_eq!(w.items_in_container(bank).expect("bank"), vec![gold]);

    let banker = w
        .spawn_mobile("Ada", None, Facet::Felucca, felucca(51, 50), None)
        .expect("spawn");
    let thug = w
        .spawn_mobile("Thug", None, Facet::Felucca, felucca(52, 50), None)
        .expect("spawn");
    w.set_notoriety(banker, Notoriety::Invulnerable)
        .expect("notoriety");
    assert!(matches!(
        w.set_combatant(thug, Some(banker)),
        Err(EcsrError::Invulnerable(_))
    ));
}

#[test]
fn gathered_units_join_a_carried_stack_of_their_type_or_make_a_new_one() {
    let mut w = EcsrWorld::new();
    for (name, graphic) in [("IronOre", 0x19B9), ("Log", 0x1BDD)] {
        w.define_item_type(name, &[SnapshotComponent::Body(Body(graphic))])
            .expect("type");
    }
    let miner = w
        .spawn_mobile(
            "Miner",
            Some("Human"),
            Facet::Felucca,
            felucca(50, 50),
            None,
        )
        .expect("spawn");
    let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
    w.equip_item(pack, miner, Layer::Backpack).expect("equip");
    let spot = Point3D::new(60, 80, 0);

    let ore = w
        .gather(miner, "IronOre", 1, pack, None, spot)
        .expect("a new stack");
    assert_eq!(w.items_in_container(pack).expect("pack"), vec![ore]);
    assert_eq!(
        w.gather(miner, "IronOre", 2, pack, Some(ore), spot),
        Ok(ore)
    );
    assert_eq!(w.amount_of(ore), Ok(3));
    // Logs never join ore, and nothing joins past the most a stack holds.
    let err = w.gather(miner, "Log", 10, pack, Some(ore), spot);
    assert!(matches!(err, Err(EcsrError::NotStackable { .. })));
    let err = w.gather(miner, "IronOre", MAX_STACK, pack, Some(ore), spot);
    assert!(matches!(err, Err(EcsrError::NotStackable { .. })));
    assert!(matches!(
        w.gather(miner, "IronOre", 0, pack, None, spot),
        Err(EcsrError::ZeroAmount)
    ));
    // A pack on the ground is nobody's.
    let loose = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
    w.place_item_on_ground(loose, Facet::Felucca, felucca(50, 51))
        .expect("on the ground");
    let err = w.gather(miner, "IronOre", 1, loose, None, spot);
    assert!(matches!(err, Err(EcsrError::NotCarried { .. })));
    assert_eq!(w.items_in_container(pack).expect("pack"), vec![ore]);
    assert_eq!(w.amount_of(ore), Ok(3));
}

#[test]
fn a_crafter_uses_up_its_logs_and_makes_one_item_all_or_nothing() {
    let mut w = EcsrWorld::new();
    for (name, graphic) in [("Log", 0x1BDD), ("Stool", 0x0A2A)] {
        w.define_item_type(name, &[SnapshotComponent::Body(Body(graphic))])
            .expect("type");
    }
    let carpenter = w
        .spawn_mobile("Jo", Some("Human"), Facet::Felucca, felucca(50, 50), None)
        .expect("spawn");
    let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
    w.equip_item(pack, carpenter, Layer::Backpack)
        .expect("equip");
    let spot = Point3D::new(60, 80, 0);
    let logs = w
        .gather(carpenter, "Log", 10, pack, None, spot)
        .expect("logs");
    let used = |amount| UnitsTaken { pile: logs, amount };
    let stool = ItemMade {
        item_type: "Stool".to_string(),
        amount: 1,
        into: pack,
        joins: None,
        at: spot,
    };

    let made = w
        .craft(carpenter, &[used(9)], Some(&stool))
        .expect("a stool");
    let Some(made) = made else {
        panic!("a success makes an item");
    };
    assert_eq!(w.item_graphic(made), Ok(0x0A2A));
    assert_eq!(w.amount_of(logs), Ok(1));
    // Too few logs, or an item no type names: nothing changes.
    let err = w.craft(carpenter, &[used(9)], Some(&stool));
    assert!(matches!(err, Err(EcsrError::TooFewUnits { .. })));
    let chair = ItemMade {
        item_type: "Chair".to_string(),
        ..stool.clone()
    };
    let err = w.craft(carpenter, &[used(1)], Some(&chair));
    assert!(matches!(err, Err(EcsrError::NotAnItemType(_))));
    assert_eq!(w.amount_of(logs), Ok(1));
    // A failure loses the logs and makes nothing; the last log leaves the pack.
    assert_eq!(w.craft(carpenter, &[used(1)], None), Ok(None));
    assert!(!w.contains(logs));
    assert_eq!(w.items_in_container(pack).expect("pack"), vec![made]);
}

#[test]
fn smelted_ingots_join_a_carried_stack_or_start_one() {
    let mut w = EcsrWorld::new();
    for (name, graphic) in [("IronOre", 0x19B9), ("IronIngot", 0x1BF2)] {
        w.define_item_type(name, &[SnapshotComponent::Body(Body(graphic))])
            .expect("type");
    }
    let smith = w
        .spawn_mobile("Jo", Some("Human"), Facet::Felucca, felucca(50, 50), None)
        .expect("spawn");
    let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
    w.equip_item(pack, smith, Layer::Backpack).expect("equip");
    let spot = Point3D::new(60, 80, 0);
    let ore = w
        .gather(smith, "IronOre", 5, pack, None, spot)
        .expect("ore");
    let ingots = |joins| ItemMade {
        item_type: "IronIngot".to_string(),
        amount: 4,
        into: pack,
        joins,
        at: spot,
    };
    let used = |amount| UnitsTaken { pile: ore, amount };

    let stack = w
        .craft(smith, &[used(2)], Some(&ingots(None)))
        .expect("smelt")
        .expect("a stack");
    assert_eq!(w.amount_of(stack), Ok(4));
    assert_eq!(
        w.craft(smith, &[used(2)], Some(&ingots(Some(stack)))),
        Ok(Some(stack))
    );
    assert_eq!(w.amount_of(stack), Ok(8));
    assert_eq!(w.amount_of(ore), Ok(1));
    // A stack of another type, or one the craft also uses, takes nothing.
    let err = w.craft(smith, &[used(1)], Some(&ingots(Some(ore))));
    assert!(matches!(err, Err(EcsrError::NotStackable { .. })));
    assert_eq!(w.amount_of(ore), Ok(1));
}

#[test]
fn a_buyer_pays_from_its_piles_and_gets_new_stacks_all_or_nothing() {
    let mut w = EcsrWorld::new();
    w.define_item_type(
        "Torch",
        &[
            SnapshotComponent::Body(Body(0x0F6B)),
            SnapshotComponent::Name(Name("torch".into())),
        ],
    )
    .expect("torch");
    let hero = w
        .spawn_mobile("Hero", Some("Human"), Facet::Felucca, felucca(50, 50), None)
        .expect("spawn");
    let vendor = w
        .spawn_mobile("Bram", None, Facet::Felucca, felucca(51, 50), None)
        .expect("spawn");
    let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
    let bank = w.spawn_item("Bank", None, Some(0x09AB)).expect("bank");
    w.equip_item(pack, hero, Layer::Backpack).expect("equip");
    w.equip_item(bank, hero, Layer::Bank).expect("equip");
    let coins = w.spawn_item("Gold", None, Some(0x0EED)).expect("gold");
    let saved = w.spawn_item("Gold", None, Some(0x0EED)).expect("gold");
    w.put_in_container(coins, pack).expect("in pack");
    w.put_in_container(saved, bank).expect("in bank");
    let id = w.require_item(saved).expect("saved");
    w.set_amount(saved, id, 100);
    let spot = Point3D::new(60, 80, 0);
    let torches = |amount| NewStack {
        item_type: "Torch".into(),
        amount,
        at: spot,
    };
    let paid = |pile, amount| UnitsTaken { pile, amount };

    // Two units from a one-coin pile: nothing changes.
    let err = w.vendor_exchange(
        hero,
        vendor,
        &[paid(coins, 1), paid(coins, 1)],
        pack,
        &[torches(2)],
    );
    assert!(matches!(err, Err(EcsrError::TooFewUnits { .. })));
    assert!(w.items_in_container(pack).expect("pack") == vec![coins]);
    // A ware no item type names: nothing changes either.
    let err = w.vendor_exchange(
        hero,
        vendor,
        &[paid(coins, 1)],
        pack,
        &[NewStack {
            item_type: "Nothing".into(),
            amount: 1,
            at: spot,
        }],
    );
    assert!(matches!(err, Err(EcsrError::NotAnItemType(_))));
    // Gold lying on the ground is nobody's to pay with.
    let loose = w.spawn_item("Gold", None, Some(0x0EED)).expect("gold");
    w.place_item_on_ground(loose, Facet::Felucca, felucca(50, 51))
        .expect("on the ground");
    let err = w.vendor_exchange(hero, vendor, &[paid(loose, 1)], pack, &[torches(1)]);
    assert!(matches!(err, Err(EcsrError::NotCarried { .. })));

    let bought = w
        .vendor_exchange(
            hero,
            vendor,
            &[paid(coins, 1), paid(saved, 15)],
            pack,
            &[torches(2)],
        )
        .expect("buy");
    assert_eq!(bought.len(), 1);
    assert!(!w.contains(coins), "a pile paid out whole is gone");
    assert_eq!(w.item_stack(saved).expect("saved").amount, 85);
    let stack = w.item_stack(bought[0]).expect("torches");
    assert_eq!(
        (stack.item_type.as_deref(), stack.amount),
        (Some("Torch"), 2)
    );
    assert_eq!(
        w.contained_item(bought[0]).expect("in pack").pos,
        Some(spot)
    );

    w.kill(hero).expect("kill");
    let err = w.vendor_exchange(hero, vendor, &[paid(saved, 1)], bank, &[torches(1)]);
    assert!(matches!(err, Err(EcsrError::Dead(_))));
}

#[test]
fn a_trade_swaps_what_each_side_gives_all_or_nothing() {
    let mut w = EcsrWorld::new();
    let player = |w: &mut EcsrWorld, name: &str, x| {
        let mobile = w
            .spawn_mobile(name, Some("Human"), Facet::Felucca, felucca(x, 50), None)
            .expect("spawn");
        let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
        w.equip_item(pack, mobile, Layer::Backpack).expect("equip");
        let gem = w.spawn_item("Gem", None, Some(0x0F26)).expect("gem");
        w.put_in_container_at(gem, pack, Some(Point3D::new(70, 90, 0)))
            .expect("in pack");
        (mobile, pack, gem)
    };
    let (ann, ann_pack, ruby) = player(&mut w, "Ann", 50);
    let (bob, bob_pack, opal) = player(&mut w, "Bob", 51);
    let side = |mobile, pack, gives: &[Serial]| TradeSide {
        mobile,
        pack,
        gives: gives.to_vec(),
    };

    // Bob cannot give what Ann carries, nor Ann the same gem twice.
    let err = w.trade(&side(ann, ann_pack, &[]), &side(bob, bob_pack, &[ruby]));
    assert!(matches!(err, Err(EcsrError::NotCarried { .. })));
    let err = w.trade(
        &side(ann, ann_pack, &[ruby, ruby]),
        &side(bob, bob_pack, &[]),
    );
    assert!(matches!(err, Err(EcsrError::NotCarried { .. })));
    assert_eq!(w.items_in_container(ann_pack).expect("pack"), vec![ruby]);

    w.trade(&side(ann, ann_pack, &[ruby]), &side(bob, bob_pack, &[opal]))
        .expect("trade");
    assert_eq!(w.items_in_container(ann_pack).expect("pack"), vec![opal]);
    assert_eq!(w.items_in_container(bob_pack).expect("pack"), vec![ruby]);
    assert_eq!(
        w.contained_item(ruby).expect("in Bob's pack").pos,
        Some(Point3D::new(70, 90, 0)),
        "an item keeps its spot"
    );

    w.kill(bob).expect("kill");
    let err = w.trade(&side(ann, ann_pack, &[opal]), &side(bob, bob_pack, &[]));
    assert!(matches!(err, Err(EcsrError::Dead(_))));
}

#[test]
fn contained_items_keep_their_gump_spot_and_know_their_root() {
    let mut w = EcsrWorld::new();
    let hero = w
        .spawn_mobile("Hero", Some("Human"), Facet::Felucca, felucca(50, 50), None)
        .expect("spawn");
    let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
    let pouch = w.spawn_item("Pouch", None, Some(0x0E76)).expect("pouch");
    let chest = w.spawn_item("Chest", None, Some(0x0E40)).expect("chest");
    let gem = w.spawn_item("Gem", None, Some(0x0F26)).expect("gem");
    w.equip_item(pack, hero, Layer::Backpack).expect("equip");
    w.put_in_container_at(pouch, pack, Some(Point3D::new(60, 80, 0)))
        .expect("pouch in pack");
    w.put_in_container(gem, pouch).expect("gem in pouch");
    w.place_item_on_ground(chest, Facet::Felucca, felucca(51, 50))
        .expect("chest on the ground");

    let pouch_in = w.contained_item(pouch).expect("contained");
    assert_eq!(pouch_in.container, pack);
    assert_eq!(pouch_in.graphic, 0x0E76);
    assert_eq!(pouch_in.pos, Some(Point3D::new(60, 80, 0)));
    assert_eq!(w.contained_item(gem).expect("contained").pos, None);
    assert!(matches!(
        w.contained_item(pack),
        Err(EcsrError::NotInContainer(_))
    ));
    assert!(matches!(
        w.contained_item(hero),
        Err(EcsrError::NotAnItem(_))
    ));
    // A gump spot is no tile: the grid never indexes a contained item.
    assert!(!w.grid().contains(pouch));

    let worn = ItemRoot::Worn {
        item: pack,
        mobile: hero,
    };
    assert_eq!(w.item_root(gem).expect("root"), worn);
    assert_eq!(w.item_root(pack).expect("root"), worn);
    assert_eq!(
        w.item_root(chest).expect("root"),
        ItemRoot::Ground {
            item: chest,
            facet: Facet::Felucca,
            pos: felucca(51, 50),
        }
    );

    // Moved to the chest, the pouch takes its contents along and forgets its old spot.
    w.put_in_container(pouch, chest).expect("pouch in chest");
    assert_eq!(w.contained_item(pouch).expect("contained").pos, None);
    assert!(matches!(
        w.item_root(gem).expect("root"),
        ItemRoot::Ground { item, .. } if item == chest
    ));
    w.lift_item(hero, chest).expect("lift");
    assert_eq!(
        w.item_root(gem).expect("root"),
        ItemRoot::Held { mobile: hero }
    );
    let loose = w.spawn_item("Loose", None, None).expect("loose");
    assert_eq!(w.item_root(loose).expect("root"), ItemRoot::Nowhere);
}

/// A world with a hero standing at (100, 100) and the `Coin` item type.
fn coin_world() -> (EcsrWorld, Serial) {
    let mut w = EcsrWorld::new();
    let hero = w
        .spawn_mobile(
            "Hero",
            Some("Human"),
            Facet::Felucca,
            felucca(100, 100),
            None,
        )
        .expect("spawn");
    w.define_item_type(
        "Coin",
        &[
            SnapshotComponent::Name(Name("gold coin".to_string())),
            SnapshotComponent::Body(Body(0x0EED)),
        ],
    )
    .expect("coin type");
    (w, hero)
}

#[test]
fn a_partial_lift_leaves_the_rest_where_the_stack_was() {
    let (mut w, hero) = coin_world();
    let pile = w
        .spawn_ground_item("Coin", Facet::Felucca, felucca(101, 100), 50, Some(0x35))
        .expect("pile");
    let (origin, left) = w.lift_part(hero, pile, Some(20)).expect("lift 20");
    assert_eq!(
        origin,
        LiftOrigin::Ground {
            pos: felucca(101, 100)
        }
    );
    let left = left.expect("a remainder");
    let rest = w.ground_item(left).expect("the rest lies there");
    assert_eq!(
        (rest.pos, rest.amount, rest.hue),
        (felucca(101, 100), 30, 0x35)
    );
    assert_eq!(rest.item_type.as_deref(), Some("Coin"));
    assert_eq!(w.held_item(hero), Some(pile));
    assert_eq!(w.item_stack(pile).expect("held").amount, 20);

    // Back where it came from: no split happens on a rollback, so two stacks lie there.
    w.rollback_held_item(hero).expect("rollback");
    assert_eq!(
        w.items_in_range(Facet::Felucca, felucca(101, 100), 0).len(),
        2
    );

    // Lifting all of it, or more, takes the stack whole.
    for amount in [None, Some(0), Some(30), Some(99)] {
        let (_, left) = w.lift_part(hero, left, amount).expect("lift whole");
        assert_eq!(left, None, "{amount:?}");
        w.rollback_held_item(hero).expect("rollback");
    }
}

#[test]
fn a_partial_lift_from_a_container_leaves_the_rest_at_its_spot() {
    let (mut w, hero) = coin_world();
    let bag = w.spawn_item("Bag", None, Some(0x0E75)).expect("bag");
    w.place_item_on_ground(bag, Facet::Felucca, felucca(101, 100))
        .expect("ground");
    let coins = w
        .spawn_item_in("Coin", bag, Point3D::new(60, 80, 0), 12, None)
        .expect("coins");
    let (_, left) = w.lift_part(hero, coins, Some(5)).expect("lift 5");
    let left = left.expect("a remainder");
    let rest = w.contained_item(left).expect("still in the bag");
    assert_eq!(
        (rest.container, rest.pos, rest.amount),
        (bag, Some(Point3D::new(60, 80, 0)), 7)
    );
    assert_eq!(w.items_in_container(bag).expect("bag"), vec![left]);
}

#[test]
fn a_dropped_stack_joins_a_stack_of_its_type_and_hue() {
    let (mut w, hero) = coin_world();
    let pile = w
        .spawn_ground_item("Coin", Facet::Felucca, felucca(101, 100), 40, None)
        .expect("pile");
    let purse = w
        .spawn_ground_item("Coin", Facet::Felucca, felucca(102, 100), 10, None)
        .expect("purse");
    let red = w
        .spawn_ground_item("Coin", Facet::Felucca, felucca(102, 101), 10, Some(0x21))
        .expect("red");
    let full = w
        .spawn_ground_item(
            "Coin",
            Facet::Felucca,
            felucca(103, 100),
            MAX_STACK - 5,
            None,
        )
        .expect("full");
    let other = w.spawn_item("Gem", None, Some(0x0F13)).expect("gem");
    w.place_item_on_ground(other, Facet::Felucca, felucca(103, 101))
        .expect("ground");

    w.lift_item(hero, purse).expect("lift");
    for refused in [red, full, other, purse] {
        assert_eq!(
            w.drop_item_on_stack(hero, purse, refused),
            Err(EcsrError::NotStackable {
                item: purse,
                stack: refused
            }),
            "{refused}"
        );
        assert_eq!(
            w.held_item(hero),
            Some(purse),
            "a refused join keeps it held"
        );
    }
    w.drop_item_on_stack(hero, purse, pile).expect("join");
    assert_eq!(w.ground_item(pile).expect("pile").amount, 50);
    assert!(!w.contains(purse), "the joined item is gone");
    assert_eq!(w.held_item(hero), None);
}

/// A pile keeps its wear when it is split, and shares it when it joins another, so neither ever
/// mends it. A pile of what chemistry does not know has no state to share.
#[test]
fn piles_split_and_join_with_their_wear() {
    let (mut w, hero) = coin_world();
    let props = MaterialProps {
        max_integrity: 350,
        ..MaterialProps::default()
    };
    let ingot = [
        SnapshotComponent::Body(Body(0x1BF2)),
        SnapshotComponent::MaterialProps(props),
    ];
    w.define_prefab("Ingot", &ingot).expect("ingot type");
    let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
    w.equip_item(pack, hero, Layer::Backpack).expect("equip");
    let pile = |w: &mut EcsrWorld, amount| {
        let spot = Point3D::new(60, 80, 0);
        w.spawn_item_in("Ingot", pack, spot, amount, None)
            .expect("ingots")
    };
    let (worn, whole) = (pile(&mut w, 30), pile(&mut w, 10));
    let rust = MaterialState {
        temperature: -10,
        wetness: 100,
        integrity: 101,
        ignited: false,
        contamination: 7,
    };
    w.set_material_state(worn, rust).expect("rust");
    let state = |w: &EcsrWorld, item| w.material_state(item).expect("item").expect("state");

    // Split: both parts are as worn as the pile was.
    let (_, left) = w.lift_part(hero, worn, Some(10)).expect("lift 10");
    let left = left.expect("a remainder");
    assert_eq!((state(&w, worn), state(&w, left)), (rust, rust));
    // Ten worn ones on the ten whole ones: the mean, rounded down.
    w.drop_item_on_stack(hero, worn, whole).expect("join");
    let mixed = MaterialState {
        temperature: 5,
        wetness: 50,
        integrity: 225,
        ignited: false,
        contamination: 3,
    };
    assert_eq!(state(&w, whole), mixed);
    // The other way about, the pile that is dropped on wears it too: twenty of each.
    w.lift_item(hero, whole).expect("lift");
    w.drop_item_on_stack(hero, whole, left).expect("join");
    assert_eq!(state(&w, left).integrity, 163);
    // One on fire sets the pile on fire.
    let brand = w
        .spawn_ground_item("Ingot", Facet::Felucca, felucca(101, 100), 1, None)
        .expect("brand");
    let burning = MaterialState {
        ignited: true,
        ..MaterialState::for_props(&props)
    };
    w.set_material_state(brand, burning).expect("fire");
    w.lift_item(hero, brand).expect("lift");
    w.drop_item_on_stack(hero, brand, left).expect("join");
    assert!(state(&w, left).ignited);
    assert_eq!(w.amount_of(left), Ok(41));

    // A pile that nothing ever touched may have no state of its own yet: it is whole.
    let untouched = pile(&mut w, 41);
    let id = w.lookup_id(untouched).expect("the pile");
    w.remove_component(untouched, id, ComponentKind::MaterialState);
    w.lift_item(hero, untouched).expect("lift");
    let before = state(&w, left).integrity;
    w.drop_item_on_stack(hero, untouched, left).expect("join");
    assert_eq!(state(&w, left).integrity, u16::midpoint(before, 350));

    // New units come whole.
    let made = ItemMade {
        item_type: "Ingot".to_string(),
        amount: 82,
        into: pack,
        joins: Some(left),
        at: Point3D::new(60, 80, 0),
    };
    let before = state(&w, left).integrity;
    w.craft(hero, &[], Some(&made)).expect("made");
    assert_eq!(state(&w, left).integrity, u16::midpoint(before, 350));

    let mut coins = |x| {
        w.spawn_ground_item("Coin", Facet::Felucca, felucca(x, 100), 5, None)
            .expect("coins")
    };
    let (coins, more) = (coins(101), coins(102));
    w.lift_item(hero, coins).expect("lift");
    w.drop_item_on_stack(hero, coins, more).expect("join");
    assert_eq!(w.material_state(more), Ok(None));
}

#[test]
fn grid_tracks_spawn_move_containment_and_despawn() {
    let mut w = EcsrWorld::new();
    let hero = w
        .spawn_mobile(
            "Hero",
            Some("Human"),
            Facet::Felucca,
            felucca(100, 100),
            None,
        )
        .expect("spawn");
    let far = w
        .spawn_mobile("Far", None, Facet::Felucca, felucca(400, 400), None)
        .expect("spawn");
    let bag = w.spawn_item("Bag", None, Some(0x0E75)).expect("bag");
    let coin = w.spawn_item("Coin", None, Some(0x0EED)).expect("coin");
    assert!(!w.grid().contains(bag), "unplaced items are not indexed");
    assert!(w.contains(bag), "but they are alive");

    w.place_item_on_ground(bag, Facet::Felucca, felucca(101, 100))
        .expect("ground");
    w.place_item_on_ground(coin, Facet::Felucca, felucca(102, 100))
        .expect("ground");
    assert_eq!(
        w.mobiles_in_range(Facet::Felucca, felucca(100, 100), 18),
        vec![hero]
    );
    assert_eq!(
        w.items_in_range(Facet::Felucca, felucca(100, 100), 18),
        vec![bag, coin]
    );
    assert!(
        w.mobiles_in_range(Facet::Trammel, felucca(100, 100), 18)
            .is_empty()
    );

    w.put_in_container(coin, bag).expect("contain");
    assert_eq!(
        w.items_in_range(Facet::Felucca, felucca(100, 100), 18),
        vec![bag]
    );

    w.move_mobile(far, Direction::North, false).expect("turn");
    w.set_mobile_position(far, Facet::Felucca, felucca(105, 100))
        .expect("teleport");
    assert_eq!(
        w.mobiles_in_range(Facet::Felucca, felucca(100, 100), 18),
        vec![hero, far]
    );
    assert!(w.contains(far));
    w.despawn(far).expect("despawn");
    assert!(!w.grid().contains(far));
    assert!(!w.contains(far), "a despawned serial is gone");
    assert!(
        w.set_mobile_position(hero, Facet::Malas, felucca(9000, 0))
            .is_err()
    );
}

#[test]
fn lift_and_drop_are_transactional() {
    let mut w = EcsrWorld::new();
    let hero = w
        .spawn_mobile("Hero", Some("Human"), Facet::Felucca, felucca(50, 50), None)
        .expect("spawn");
    let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
    let pouch = w.spawn_item("Pouch", None, Some(0x0E79)).expect("pouch");
    let sword = w
        .spawn_item("Sword", Some("IronLongsword"), None)
        .expect("sword");
    w.equip_item(pack, hero, Layer::Backpack)
        .expect("equip pack");
    w.put_in_container(pouch, pack).expect("pouch in pack");
    w.place_item_on_ground(sword, Facet::Felucca, felucca(51, 50))
        .expect("ground");

    // Lift from the ground: leaves the grid, remembers the origin.
    let origin = w.lift_item(hero, sword).expect("lift");
    assert_eq!(
        origin,
        LiftOrigin::Ground {
            pos: felucca(51, 50)
        }
    );
    assert_eq!(w.held_item(hero), Some(sword));
    assert!(!w.grid().contains(sword));
    assert!(matches!(
        w.lift_item(hero, pouch),
        Err(EcsrError::AlreadyHolding { .. })
    ));

    // Equip on an occupied layer is refused and the sword stays on the cursor.
    w.equip_item(pouch, hero, Layer::OneHanded).expect("occupy");
    assert!(matches!(
        w.drop_item_equip(hero, sword, hero, Layer::OneHanded),
        Err(EcsrError::LayerOccupied { .. })
    ));
    assert_eq!(w.held_item(hero), Some(sword));

    // Rollback puts it back exactly where it was lifted.
    assert_eq!(w.rollback_held_item(hero).expect("rollback"), Some(sword));
    assert_eq!(w.held_item(hero), None);
    assert_eq!(
        w.items_in_range(Facet::Felucca, felucca(51, 50), 0),
        vec![sword]
    );
    assert_eq!(w.lift_origin(sword).expect("known"), None);

    // Lift the pack off the hero and try to drop it into the pouch it holds: a cycle.
    w.put_in_container(pouch, pack).expect("pouch back in pack");
    let origin = w.lift_item(hero, pack).expect("lift pack");
    assert_eq!(
        origin,
        LiftOrigin::Equipped {
            mobile: hero,
            layer: Layer::Backpack
        }
    );
    assert!(matches!(
        w.drop_item_in_container(hero, pack, pouch, None),
        Err(EcsrError::ContainmentCycle { .. })
    ));
    assert_eq!(
        w.held_item(hero),
        Some(pack),
        "a refused drop keeps the item held"
    );
    w.rollback_held_item(hero).expect("rollback");
    assert_eq!(
        w.equipped_items(hero).expect("worn"),
        vec![(pack, Layer::Backpack)],
        "the pack is worn again on its original layer"
    );

    // Disconnect-style despawn of the holder never loses the item.
    w.lift_item(hero, sword).expect("lift again");
    w.despawn(hero).expect("despawn holder");
    assert!(w.grid().contains(sword));
}

#[test]
fn snapshot_round_trips_losslessly() {
    let mut w = EcsrWorld::new();
    let hero = w
        .spawn_mobile("Hero", Some("Human"), Facet::Trammel, felucca(10, 20), None)
        .expect("spawn");
    let foe = w
        .spawn_mobile("Foe", None, Facet::Trammel, felucca(12, 20), Some(0x0009))
        .expect("spawn");
    let pack = w.spawn_item("Pack", None, Some(0x0E75)).expect("pack");
    let sword = w
        .spawn_item("Sword", Some("IronLongsword"), None)
        .expect("sword");
    let gem = w.spawn_item("Gem", None, Some(0x0F10)).expect("gem");
    w.equip_item(pack, hero, Layer::Backpack).expect("equip");
    w.put_in_container(sword, pack).expect("contain");
    w.place_item_on_ground(gem, Facet::Trammel, felucca(11, 20))
        .expect("ground");
    w.lift_item(hero, gem).expect("held across a save");
    w.set_hostile(hero, foe).expect("hostile");
    w.join_faction(hero, "Britain").expect("join");
    w.join_faction(hero, "Miners").expect("join");
    w.set_war_mode(foe, true).expect("war");

    let snapshot = w.snapshot();
    let restored = EcsrWorld::from_snapshot(&snapshot).expect("restore");
    assert_eq!(restored.snapshot(), snapshot, "restore is lossless");

    assert!(restored.are_hostile(foe, hero).expect("symmetric"));
    assert!(restored.is_member_of(hero, "Miners").expect("faction"));
    assert_eq!(
        restored.items_in_container(pack).expect("pack"),
        vec![sword]
    );
    assert_eq!(restored.held_item(hero), Some(gem));
    assert_eq!(
        restored.stats_of(hero).expect("stats").map(|s| s.str_val),
        Some(60),
        "inherited through the restored IsA link"
    );
    assert_eq!(
        restored.mobiles_in_range(Facet::Trammel, felucca(10, 20), 5),
        vec![hero, foe]
    );
    let mut next = restored;
    let fresh = next.spawn_item("New", None, None).expect("alloc");
    assert!(fresh.raw() > gem.raw(), "serial cursors survive");

    let mut broken = snapshot.clone();
    broken.format_version += 1;
    assert!(EcsrWorld::from_snapshot(&broken).is_err());
    let mut dup = snapshot;
    dup.entities.push(dup.entities[0].clone());
    assert!(EcsrWorld::from_snapshot(&dup).is_err());
}

#[test]
fn mirror_entanglement_couples_decays_and_cleans_up_on_despawn() {
    let mut w = EcsrWorld::new();
    let pos = felucca(1495, 1629);
    let charter = w
        .spawn_item("guild charter", None, Some(0x14F0))
        .expect("charter");
    w.place_item_on_ground(charter, Facet::Felucca, pos)
        .expect("place charter");
    let wisp = w
        .spawn_mirror_spirit(
            "Charter Wisp",
            0x003A,
            Facet::Felucca,
            Facet::Malas,
            pos,
            0x0480,
            1000,
        )
        .expect("spawn wisp");
    let shade = w
        .spawn_mirror_spirit(
            "Archive Shade",
            0x001A,
            Facet::Felucca,
            Facet::Malas,
            pos,
            0x0480,
            800,
        )
        .expect("spawn shade");

    assert!(matches!(
        w.entangle_entities(charter, charter),
        Err(EcsrError::SelfEntanglement(_))
    ));
    assert!(matches!(
        w.entangle_entities(charter, Serial::new(0x3FFF_1234)),
        Err(EcsrError::UnknownSerial(_))
    ));

    w.entangle_entities(charter, wisp).expect("entangle wisp");
    w.entangle_entities(wisp, shade).expect("chain shade");
    assert!(w.are_entangled(wisp, charter).expect("symmetric"));
    assert!(w.are_entangled(shade, wisp).expect("symmetric"));

    // Perturb through Latent -> Resonant -> Manifest -> Ruptured.
    let c1 = w
        .propagate_mirror_perturbation(charter, 420)
        .expect("perturb 1");
    assert_eq!(c1.affected_spirits, vec![wisp, shade]);
    assert_eq!(c1.phase_transitions.len(), 1);
    assert_eq!(c1.phase_transitions[0].to, MirrorPhase::Resonant);
    assert_eq!(w.mirror_spirit(wisp).expect("wisp").resonance, 420);
    assert_eq!(w.mirror_spirit(shade).expect("shade").resonance, 168);
    let echo = w.inspect_mirror_echo(charter).expect("echo");
    assert!(
        echo.contains("Resonant across the Malas veil (resonance 420/1000)"),
        "{echo}"
    );

    let c2 = w
        .propagate_mirror_perturbation(charter, 280)
        .expect("perturb 2");
    assert_eq!(c2.phase_transitions.len(), 2); // wisp -> Manifest (700), shade -> Resonant (280)
    assert_eq!(
        w.mirror_spirit(wisp).expect("wisp").phase,
        MirrorPhase::Manifest
    );
    assert_eq!(
        w.mobile_snapshot(wisp).expect("wisp snap").hue,
        MirrorPhase::Manifest.spectral_hue()
    );

    let c3 = w
        .propagate_mirror_perturbation(charter, 300)
        .expect("perturb 3");
    assert_eq!(c3.ruptured_spirits, vec![wisp]);
    assert_eq!(
        w.mirror_spirit(wisp).expect("wisp").phase,
        MirrorPhase::Ruptured
    );
    assert!(
        w.inspect_mirror_echo(charter)
            .expect("ruptured echo")
            .contains("Ruptured")
    );

    // Decay lowers non-ruptured shade while sustaining ruptured wisp.
    let decayed = w.step_mirror_resonance(200);
    assert_eq!(decayed.len(), 1);
    assert_eq!(decayed[0].spirit, shade);
    assert_eq!(decayed[0].to, MirrorPhase::Latent);
    assert_eq!(w.mirror_spirit(wisp).expect("wisp").resonance, 1000);
    assert_eq!(w.mirror_spirit(shade).expect("shade").resonance, 200);

    // Severing removes both directions; despawning also auto-cleans via Flecs.
    w.sever_entanglement(wisp, shade).expect("sever");
    assert!(!w.are_entangled(shade, wisp).expect("severed"));
    w.despawn(charter).expect("despawn charter");
    assert!(!w.contains(charter));
    assert!(w.entangled_entities(wisp).expect("wisp").is_empty());
}

#[test]
fn dense_social_relations_collectives_crises_and_despawn_round_trip() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let baseline_snap = w.snapshot();

    let alice = w
        .spawn_mobile(
            "Alice",
            Some("Human"),
            Facet::Felucca,
            felucca(100, 100),
            None,
        )
        .expect("alice");
    let bob = w
        .spawn_mobile(
            "Bob",
            Some("Human"),
            Facet::Felucca,
            felucca(102, 100),
            None,
        )
        .expect("bob");
    let carol = w
        .spawn_mobile(
            "Carol",
            Some("Human"),
            Facet::Felucca,
            felucca(104, 100),
            None,
        )
        .expect("carol");
    let charter = w
        .spawn_item("GuildCharter", None, Some(0x14F0))
        .expect("charter");

    // First-class flat-ontology collectives (nested) & crisis.
    let guild = w
        .spawn_collective("MerchantsGuild", "guild")
        .expect("guild");
    let polity = w
        .spawn_collective("BritainPolity", "polity")
        .expect("polity");
    assert!(guild.is_social());
    assert!(polity.is_social());
    assert!(w.require_mobile(guild).is_err());
    assert!(w.require_item(guild).is_err());

    let crisis = w
        .spawn_crisis(
            "GoblinIncursion",
            Some(Facet::Felucca),
            felucca(120, 120),
            24,
            300,
            CrisisStage::Seed,
        )
        .expect("crisis");
    assert!(crisis.is_social());
    w.set_crisis_stage(crisis, CrisisStage::Escalation, Some(650))
        .expect("stage");
    assert_eq!(
        w.crisis(crisis).expect("crisis"),
        Some(Crisis {
            stage: CrisisStage::Escalation,
            intensity: 650,
            center: felucca(120, 120),
            radius: 24,
        })
    );

    // Dense relations: Knows, Opinion (clamped), Owes, TradesWith, CollectiveMember.
    w.set_knows(alice, bob).expect("knows");
    w.set_knows(alice, carol).expect("knows");
    assert!(w.knows(alice, bob).expect("alice knows bob"));
    assert!(!w.knows(bob, alice).expect("directed"));
    assert_eq!(w.who_knows(bob).expect("who knows bob"), vec![alice]);
    assert_eq!(w.known_by(alice).expect("known by alice"), vec![bob, carol]);

    w.set_opinion(alice, bob, 1500).expect("clamped max");
    w.set_opinion(bob, alice, -1500).expect("clamped min");
    w.set_opinion(carol, guild, 400).expect("external opinion");
    assert_eq!(w.opinion_of(alice, bob).expect("op"), Some(1000));
    assert_eq!(w.opinion_of(bob, alice).expect("op"), Some(-1000));

    w.set_owes(bob, guild, 250).expect("owes");
    w.set_owes(guild, polity, 100).expect("collective owes");
    w.set_owes(carol, alice, 50).expect("external owes member");
    assert_eq!(w.owes(bob, guild).expect("owes"), Some(250));
    assert_eq!(w.owes(guild, polity).expect("owes"), Some(100));

    let known = SocialRelation::KnownMurders;
    w.set_social_relation(alice, bob, known(1)).expect("saw");
    w.set_social_relation(alice, bob, known(2))
        .expect("saw again");
    assert_eq!(w.known_murders(alice, bob), 2, "the new total");
    assert_eq!(w.known_murders(bob, alice), 0, "directed");
    assert_eq!(w.known_murders(carol, bob), 0);

    w.set_trades_with(alice, bob).expect("trades");
    assert!(w.trades_with(alice, bob).expect("trades"));

    // Nested memberships: mobiles, an item (charter), and nested collective!
    w.join_collective(alice, guild, CollectiveRole::Founder)
        .expect("founder");
    w.join_collective(bob, guild, CollectiveRole::Member)
        .expect("member");
    w.join_collective(charter, guild, CollectiveRole::Dependent)
        .expect("item member");
    w.join_collective(guild, polity, CollectiveRole::Agent)
        .expect("nested collective");
    w.set_hostile(carol, guild).expect("carol hostile to guild");
    w.set_hostile(guild, crisis)
        .expect("guild hostile to crisis");

    assert_eq!(
        w.collective_role(alice, guild).expect("role"),
        Some(CollectiveRole::Founder)
    );
    assert_eq!(
        w.collective_members(guild).expect("members"),
        vec![
            (alice, CollectiveRole::Founder),
            (bob, CollectiveRole::Member),
            (charter, CollectiveRole::Dependent),
        ]
    );

    let agg = w
        .recompute_collective_aggregates(guild)
        .expect("aggregates");
    assert_eq!(agg.member_count, 3);
    // Alice->Bob (+1000) and Bob->Alice (-1000) cancel to 0 cohesion.
    assert_eq!(agg.cohesion, 0);
    // Bob owes guild (250) + Carol (non-member) owes Alice (50) - guild owes polity (100) = 200.
    assert_eq!(agg.wealth, 200);
    // Carol (non-member) opinion of guild is 400.
    assert_eq!(agg.reputation, 400);
    // Carol hostile to guild (100) + Crisis hostile to guild (100) + Crisis intensity 650 / 2 (325) = 525.
    assert_eq!(agg.threat, 525);

    // Snapshot & fact replay parity.
    let facts = w.drain_facts();
    let snap = w.snapshot();
    let restored = EcsrWorld::from_snapshot(&snap).expect("restore");
    assert_eq!(restored.snapshot(), snap);
    assert_eq!(restored.opinion_of(alice, bob).expect("op"), Some(1000));
    assert_eq!(restored.owes(guild, polity).expect("owes"), Some(100));
    assert_eq!(restored.known_murders(alice, bob), 2);
    assert_eq!(
        restored.collective_role(guild, polity).expect("nested"),
        Some(CollectiveRole::Agent)
    );

    let mut replayed = EcsrWorld::from_snapshot(&baseline_snap).expect("baseline");
    for f in &facts {
        replayed.apply_fact(f).expect("apply fact");
    }
    assert_eq!(replayed.snapshot(), snap);

    // Despawn a target of DontFragment pairs (bob) and verify clean cleanup & replay.
    w.set_fact_recording(true);
    w.despawn(bob).expect("despawn bob");
    assert!(w.knows(alice, bob).is_err());
    assert_eq!(w.known_by(alice).expect("known_by"), vec![carol]);
    assert!(w.opinion_of(alice, bob).is_err());
    assert_eq!(
        w.collective_members(guild).expect("members"),
        vec![
            (alice, CollectiveRole::Founder),
            (charter, CollectiveRole::Dependent),
        ]
    );

    let post_despawn_facts = w.drain_facts();
    let mut replayed2 = EcsrWorld::from_snapshot(&snap).expect("snap");
    for f in &post_despawn_facts {
        replayed2.apply_fact(f).expect("apply despawn");
    }
    assert_eq!(replayed2.snapshot(), w.snapshot());
}

#[test]
fn physical_claims_lifecycle_inspection_custody_and_destruction() {
    let mut w = EcsrWorld::new();
    w.set_fact_recording(true);
    let start = w.snapshot();

    let guildmaster = w
        .spawn_mobile(
            "Guildmaster",
            Some("Human"),
            Facet::Felucca,
            felucca(100, 100),
            None,
        )
        .expect("guildmaster");
    let debtor = w
        .spawn_mobile(
            "Debtor",
            Some("Human"),
            Facet::Felucca,
            felucca(102, 100),
            None,
        )
        .expect("debtor");
    let thief = w
        .spawn_mobile(
            "Thief",
            Some("Human"),
            Facet::Felucca,
            felucca(104, 100),
            None,
        )
        .expect("thief");
    let chest = w
        .spawn_item("Strongbox", None, Some(0x0E42))
        .expect("chest");
    w.place_item_on_ground(chest, Facet::Felucca, felucca(100, 101))
        .expect("chest on ground");
    let pack = w.spawn_item("Backpack", None, Some(0x0E75)).expect("pack");
    w.equip_item(pack, thief, Layer::Backpack)
        .expect("equip pack");

    // Issue & seal an authentic debt IOU inside the strongbox.
    let iou = w
        .issue_document(
            guildmaster,
            Some("contract"),
            "Debt IOU: 500gp",
            ClaimRecord {
                subject: debtor,
                beneficiary: guildmaster,
                obligation_amount: 500,
                claim_label: "Debt IOU: 500gp".to_string(),
                revoked: false,
            },
            DocumentPlacement::Container { container: chest },
        )
        .expect("issue");
    assert_eq!(w.claims_backing(debtor).expect("backing"), vec![iou]);
    assert_eq!(w.issued_by(iou).expect("issued"), Some(guildmaster));

    let unsealed = w.inspect_claim(iou, 500).expect("inspect unsealed");
    assert_eq!(unsealed.verdict, SealVerdict::Unsealed);
    assert!(!unsealed.appears_enforceable);
    assert!(!unsealed.objectively_authentic);
    assert_eq!(
        unsealed.holder,
        ClaimControl::OnGround {
            facet: Facet::Felucca,
            pos: felucca(100, 101),
            via_container: Some(chest),
        }
    );

    w.seal_document(guildmaster, iou).expect("seal");
    let authentic = w.inspect_claim(iou, 200).expect("inspect sealed");
    assert_eq!(authentic.verdict, SealVerdict::AuthenticIntact);
    assert!(authentic.appears_enforceable);
    assert!(authentic.objectively_authentic);
    assert_eq!(
        w.seal_document(guildmaster, iou),
        Err(EcsrError::AlreadySealed(iou))
    );

    // Thief lifts IOU (held on cursor), then drops into backpack.
    w.lift_item(thief, iou).expect("lift iou");
    assert_eq!(
        w.effective_claim_holder(iou).expect("cursor holder"),
        ClaimControl::HeldOnCursor {
            mobile: thief,
            via_container: None,
        }
    );
    w.drop_item_in_container(thief, iou, pack, None)
        .expect("pack iou");
    assert_eq!(
        w.effective_claim_holder(iou).expect("pack holder"),
        ClaimControl::PossessedBy {
            mobile: thief,
            via_container: Some(pack),
        }
    );

    // Thief forges a replacement with quality 650.
    let forged = w
        .forge_document(
            thief,
            guildmaster,
            Some("deed"),
            "Forged Debt IOU: 500gp",
            ClaimRecord {
                subject: debtor,
                beneficiary: thief,
                obligation_amount: 500,
                claim_label: "Forged Debt IOU: 500gp".to_string(),
                revoked: false,
            },
            650,
            DocumentPlacement::Container { container: chest },
        )
        .expect("forge");
    assert_eq!(w.issued_by(forged).expect("forged by"), Some(thief));
    let fooled = w.inspect_claim(forged, 500).expect("fooled");
    assert_eq!(
        fooled.verdict,
        SealVerdict::ConvincingForgery { quality: 650 }
    );
    assert!(fooled.appears_enforceable);
    assert!(!fooled.objectively_authentic);

    let caught = w.inspect_claim(forged, 800).expect("caught");
    assert_eq!(
        caught.verdict,
        SealVerdict::DetectedForgery { quality: 650 }
    );
    assert!(!caught.appears_enforceable);
    assert!(!caught.objectively_authentic);
    assert!(caught.description.contains("COUNTERFEIT"));

    // Breaking the authentic seal invalidates it; destroying the item clears BackedBy.
    w.break_seal(thief, iou).expect("break seal");
    let broken = w.inspect_claim(iou, 200).expect("broken");
    assert_eq!(broken.verdict, SealVerdict::AuthenticBroken);
    assert!(!broken.appears_enforceable);

    w.destroy_item(iou).expect("destroy iou");
    assert!(!w.contains(iou));
    assert_eq!(w.claims_backing(debtor).expect("backing"), vec![forged]);

    // Snapshot + fact replay round-trip identically.
    let snap = w.snapshot();
    let restored = EcsrWorld::from_snapshot(&snap).expect("restore");
    assert_eq!(restored.snapshot(), snap);

    let facts = w.drain_facts();
    let mut replayed = EcsrWorld::from_snapshot(&start).expect("start");
    for fact in &facts {
        replayed.apply_fact(fact).expect("apply fact");
    }
    assert_eq!(replayed.snapshot(), snap);
}

/// Only a mobile walks: an item is refused before anything of it changes.
#[test]
fn an_item_told_to_walk_stays_where_it_is() {
    let mut w = EcsrWorld::new();
    let at = Point3D::new(10, 10, 0);
    let relic = w.spawn_item("relic", None, None).expect("relic");
    w.place_item_on_ground(relic, Facet::Felucca, at)
        .expect("on the ground");
    w.set_fact_recording(true);
    let before = w.snapshot();
    for direction in [Direction::North, Direction::East] {
        assert_eq!(
            w.move_mobile(relic, direction, false),
            Err(EcsrError::NotAMobile(relic))
        );
    }
    assert_eq!(w.snapshot(), before);
    assert_eq!(w.drain_facts(), []);
}

/// The replay and restore tests compare worlds by `query_view`: it tells two worlds apart when
/// an item has another name, hue or body in one of them, wherever the item is.
#[test]
fn query_view_tells_an_items_name_hue_and_body() {
    let mut w = EcsrWorld::new();
    let at = Point3D::new(10, 10, 0);
    let ann = w
        .spawn_mobile("Ann", Some("Human"), Facet::Felucca, at, None)
        .expect("ann");
    let bag = w.spawn_item("bag", None, None).expect("bag");
    let [nowhere, lying, inside, worn, held] =
        [(); 5].map(|()| w.spawn_item("relic", None, None).expect("relic"));
    w.place_item_on_ground(lying, Facet::Felucca, at)
        .expect("lying");
    w.put_in_container(inside, bag).expect("inside");
    w.equip_item(worn, ann, Layer::Ring).expect("worn");
    w.place_item_on_ground(held, Facet::Felucca, at)
        .expect("held");
    w.lift_item(ann, held).expect("held");
    let (snapshot, view) = (w.snapshot(), w.query_view());
    let other = [
        SnapshotComponent::Name(Name("other".to_string())),
        SnapshotComponent::Hue(Hue(77)),
        SnapshotComponent::Body(Body(0x1234)),
    ];
    for item in [nowhere, lying, inside, worn, held] {
        for component in &other {
            let mut changed = snapshot.clone();
            let entity = changed
                .entities
                .iter_mut()
                .find(|entity| entity.serial == item)
                .expect("the item is saved");
            entity.components.retain(|c| c.kind() != component.kind());
            entity.components.push(component.clone());
            let changed = EcsrWorld::from_snapshot(&changed).expect("restore");
            assert_ne!(changed.query_view(), view, "{item} with {component:?}");
        }
    }
}

/// What `DecayCorpse` takes: a corpse and a fixture nobody can lift, and no other item.
#[test]
fn only_a_corpse_or_a_fixture_decays() {
    use crate::components::FIXED_WEIGHT;
    let mut w = EcsrWorld::new();
    for (name, weight) in [("Rock", FIXED_WEIGHT), ("Stone", FIXED_WEIGHT - 1)] {
        let look = [
            SnapshotComponent::Body(Body(0x1775)),
            SnapshotComponent::Weight(Weight(weight)),
        ];
        w.define_item_type(name, &look).expect("type");
    }
    let rock = w.spawn_item("Rock", Some("Rock"), None).expect("rock");
    let stone = w.spawn_item("Stone", Some("Stone"), None).expect("stone");
    let corpse = w
        .spawn_item("Corpse", None, Some(CORPSE_GRAPHIC))
        .expect("corpse");
    assert_eq!(w.decay_corpse(rock), Ok(()));
    assert_eq!(w.decay_corpse(corpse), Ok(()));
    assert_eq!(w.decay_corpse(stone), Err(EcsrError::NotACorpse(stone)));
    assert!(!w.contains(rock) && !w.contains(corpse) && w.contains(stone));
}

/// Flecs gives the id of a corpse that decayed to the next entity, and what lies in the new
/// corpse is found all the same: the queries used to go on reading the freed record of the
/// old `(ContainedIn, corpse)` pair, so the second corpse of an expedition opened empty.
#[test]
fn a_corpse_with_a_recycled_id_shows_what_it_holds() {
    let mut w = EcsrWorld::new();
    w.define_item_type("Coin", &[]).expect("type");
    let corpse = |w: &mut EcsrWorld| {
        w.spawn_item("Corpse", None, Some(CORPSE_GRAPHIC))
            .expect("corpse")
    };
    let coins_in = |w: &mut EcsrWorld, corpse: Serial| {
        w.spawn_item_in("Coin", corpse, Point3D::new(0, 0, 0), 1, None)
            .expect("coins")
    };
    let low_id = |w: &EcsrWorld, item| *w.lookup_id(item).expect("a known item") as u32;

    let (looted, other) = (corpse(&mut w), corpse(&mut w));
    let coins = coins_in(&mut w, looted);
    let others = coins_in(&mut w, other);
    let looted_id = low_id(&w, looted);
    w.despawn(coins).expect("looted");
    // The decay reads what is left in the corpse, so the query last read this pair.
    w.decay_corpse(looted).expect("decays");
    // This pair is freed after it, so the next one takes its memory and the record of the
    // looted corpse stays free, with its old contents.
    w.despawn(others).expect("gone");
    w.despawn(other).expect("gone");

    let new = [(); 4].map(|()| corpse(&mut w));
    let recycled = new
        .into_iter()
        .find(|&corpse| low_id(&w, corpse) == looted_id)
        .expect("Flecs gives the id again");
    let coins = coins_in(&mut w, recycled);
    assert_eq!(w.items_in_container(recycled), Ok(vec![coins]));
}

/// The best time of a few rounds of asking what each of a few mobiles wears, in a world with
/// `crowd` that wear something.
fn time_to_ask_what_is_worn(crowd: u16) -> std::time::Duration {
    let mut w = EcsrWorld::new();
    let mut packs = Vec::new();
    for n in 0..crowd {
        let at = Point3D::new(n % 50, n / 50, 0);
        let mobile = w
            .spawn_mobile("Ann", None, Facet::Felucca, at, None)
            .expect("mobile");
        let pack = w
            .spawn_worn(mobile, "Backpack", Layer::Backpack, 0x0E75, 0)
            .expect("backpack");
        packs.push((mobile, pack));
    }
    let round = || {
        let start = std::time::Instant::now();
        for _ in 0..20 {
            for &(mobile, pack) in packs.iter().rev().take(10) {
                let worn = w.equipped_items(mobile).expect("worn");
                assert_eq!(worn.len(), 1);
                assert_eq!(worn[0].0, pack);
            }
        }
        start.elapsed()
    };
    (0..5).map(|_| round()).min().expect("a round")
}

/// Asking what one wears went through all that anyone wears, so each step in a crowd cost by how
/// many the world had (issue #621): 2,000 took over fifty times what 10 did.
#[test]
fn what_one_wears_costs_the_same_in_a_crowd() {
    let (few, many) = (
        time_to_ask_what_is_worn(10),
        time_to_ask_what_is_worn(2_000),
    );
    assert!(many < few * 10, "{few:?} among 10, {many:?} among 2,000");
}
