//! What is on the screen after a refused lift or drop (issue #318). On `0x27` dss-client puts
//! what it had on its cursor back by itself: where it was lifted, as it was then, on whatever
//! map it draws now. [`Client`] keeps the books as its `Network/PacketHandlers.cs` does, and the
//! tests ask it what it draws.

use super::portals::{ANN, BOB, both_below, expel, plaza, run, sent};
use super::trade::put_in;
use super::*;
use crate::floor1::FLOOR1_HOME;
use uo_types::Layer;

/// Where a client draws an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Ground(Point3D),
    In(Serial),
    On(Serial),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Drawn {
    at: At,
    amount: u16,
    /// Its `Layer`, which an item keeps on the corpse of whoever wore it.
    layered: bool,
}

/// dss-client's `ItemHold`.
#[derive(Debug)]
struct Hold {
    item: Serial,
    was: Drawn,
    dropped: bool,
    updated_in_world: bool,
}

/// The items one client draws.
#[derive(Debug)]
struct Client {
    me: Serial,
    items: BTreeMap<Serial, Drawn>,
    hold: Option<Hold>,
}

impl Client {
    fn knows(&self, container: Serial) -> bool {
        container == self.me || self.items.contains_key(&container)
    }

    /// `World.RemoveItem`: with everything in it.
    fn remove(&mut self, item: Serial) -> Option<Drawn> {
        let was = self.items.remove(&item);
        let held = |(&inner, drawn): (&Serial, &Drawn)| (drawn.at == At::In(item)).then_some(inner);
        for inner in self.items.iter().filter_map(held).collect::<Vec<_>>() {
            self.remove(inner);
        }
        was
    }

    /// `AddItemToContainer`: nothing for a container it does not know.
    fn put_in(&mut self, container: Serial, item: Serial, amount: u16) {
        if self
            .hold
            .as_ref()
            .is_some_and(|h| h.item == item && h.dropped)
        {
            self.hold = None;
        }
        if self.knows(container) {
            let layered = self.items.get(&item).is_some_and(|d| d.layered);
            let at = At::In(container);
            let drawn = Drawn {
                at,
                amount,
                layered,
            };
            self.items.insert(item, drawn);
        }
    }

    /// `GameActions.PickUp`.
    fn pick_up(&mut self, item: Serial) -> Result<(), String> {
        let was = self.remove(item).ok_or("it draws what it lifts")?;
        self.hold = Some(Hold {
            item,
            was,
            dropped: false,
            updated_in_world: false,
        });
        Ok(())
    }

    /// `DenyMoveItem`.
    fn deny(&mut self) {
        let Some(hold) = self.hold.take() else {
            return;
        };
        if hold.updated_in_world || (hold.dropped && self.items.contains_key(&hold.item)) {
            return;
        }
        match hold.was.at {
            At::In(container) if !hold.was.layered => {
                self.put_in(container, hold.item, hold.was.amount);
            }
            // "SOMETHING WRONG": what a corpse wears is removed.
            At::In(corpse) if self.knows(corpse) => {}
            At::On(mobile) if self.knows(mobile) => {
                self.items.insert(hold.item, hold.was);
            }
            // "ADD TO TERRAIN", on any map.
            At::Ground(_) => {
                self.items.insert(hold.item, hold.was);
            }
            At::In(_) | At::On(_) => {
                let at = At::Ground(Point3D::default());
                self.items.insert(hold.item, Drawn { at, ..hold.was });
            }
        }
    }

    fn hear(&mut self, packet: &ServerPacket) {
        match packet {
            // `InternalMapChangeClear` keeps what the player carries.
            ServerPacket::MapChange { .. } => {
                let lost = |(&item, drawn): (&Serial, &Drawn)| {
                    let mut at = drawn.at;
                    while let At::In(container) = at {
                        at = self.items.get(&container)?.at;
                    }
                    (at != At::On(self.me)).then_some(item)
                };
                for item in self.items.iter().filter_map(lost).collect::<Vec<_>>() {
                    self.items.remove(&item);
                }
            }
            ServerPacket::WorldItem { item, .. } => {
                let at = At::Ground(item.pos);
                let drawn = Drawn {
                    at,
                    amount: item.amount,
                    layered: false,
                };
                self.items.insert(item.serial, drawn);
                if let Some(hold) = self.hold.as_mut().filter(|h| h.item == item.serial) {
                    hold.updated_in_world = !hold.dropped;
                }
            }
            ServerPacket::WornItem { serial, mobile, .. } => {
                let drawn = Drawn {
                    at: At::On(*mobile),
                    amount: 1,
                    layered: true,
                };
                self.items.insert(*serial, drawn);
            }
            ServerPacket::ContainerItem { item, .. } => {
                self.put_in(item.container, item.serial, item.amount);
            }
            ServerPacket::ContainerContents { items, .. } => {
                for item in items {
                    self.put_in(item.container, item.serial, item.amount);
                }
            }
            ServerPacket::CorpseClothing { corpse, items } if self.knows(*corpse) => {
                for (_, item) in items {
                    let drawn = Drawn {
                        at: At::In(*corpse),
                        amount: 1,
                        layered: true,
                    };
                    self.items.insert(*item, drawn);
                }
            }
            ServerPacket::RemoveEntity { serial } => {
                self.remove(*serial);
            }
            ServerPacket::DropAck => self.hold = None,
            ServerPacket::LiftReject { .. } => self.deny(),
            _ => {}
        }
    }
}

/// Ann and Bob on the plaza with an open backpack each, and Ann's client.
struct Scene {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    ann: Serial,
    bob: Serial,
    pack: Serial,
    client: Client,
}

impl Scene {
    async fn new() -> Result<Self, String> {
        let (mut state, rx, ann, bob) = plaza().await?;
        for player in [ann, bob] {
            state.ensure_backpack(player);
        }
        let (pack, _) = state.backpack_of(ann).ok_or("Ann's pack")?;
        state.show_worn_item(ann, pack).await;
        state.open_container(ANN, pack).await;
        let client = Client {
            me: ann,
            items: BTreeMap::new(),
            hold: None,
        };
        let mut scene = Self {
            state,
            rx,
            ann,
            bob,
            pack,
            client,
        };
        scene.hear();
        Ok(scene)
    }

    /// Ann's client reads what it was sent.
    fn hear(&mut self) {
        for (session, packet) in sent(&mut self.rx) {
            if session == ANN {
                self.client.hear(&packet);
            }
        }
    }

    fn stands(&self) -> Result<(Facet, Point3D), String> {
        let ann = self.state.world.mobile_snapshot(self.ann);
        ann.map(|ann| (ann.facet, ann.pos))
            .map_err(|e| e.to_string())
    }

    /// `amount` coins on the ground a tile east of Ann, drawn by her client.
    async fn coins(&mut self, amount: u16) -> Result<(Serial, Point3D), String> {
        let (facet, me) = self.stands()?;
        let at = Point3D::new(me.x + 1, me.y, me.z);
        self.state.ensure_builtin_type(GOLD);
        let spawn = GameCommand::SpawnItem {
            item_type: GOLD.to_string(),
            facet,
            at,
            amount,
            hue: None,
        };
        let coins = run(&mut self.state, spawn)?.ok_or("coins")?;
        self.state.announce_item(coins).await;
        self.hear();
        Ok((coins, at))
    }

    /// A chest on the ground a tile west of Ann, open on her screen, and ten coins in it.
    async fn chest(&mut self) -> Result<(Serial, Serial), String> {
        let (facet, me) = self.stands()?;
        run(
            &mut self.state,
            GameCommand::DefineItemType {
                item_type: "Chest".to_string(),
                name: "chest".to_string(),
                graphic: 0x0E40,
                hue: 0,
                weight: 1,
            },
        )?;
        let spawn = GameCommand::SpawnItem {
            item_type: "Chest".to_string(),
            facet,
            at: Point3D::new(me.x - 1, me.y, me.z),
            amount: 1,
            hue: None,
        };
        let chest = run(&mut self.state, spawn)?.ok_or("a chest")?;
        let coins = put_in(&mut self.state, chest, GOLD, 0x0EED, 10)?;
        self.state.announce_item(chest).await;
        self.state.open_container(ANN, chest).await;
        self.hear();
        assert_eq!(self.drawn(coins), Some((At::In(chest), 10)));
        Ok((chest, coins))
    }

    /// A shirt `mobile` wears for all to see.
    async fn shirt_on(&mut self, mobile: Serial) -> Result<Serial, String> {
        let shirt = GameCommand::GiveWornItem {
            mobile,
            layer: Layer::Shirt,
            graphic: 0x1517,
            hue: 0,
        };
        run(&mut self.state, shirt)?;
        let worn = self.state.world.worn_items(mobile).unwrap_or_default();
        let shirt = worn.iter().find(|worn| worn.layer == Layer::Shirt);
        let shirt = shirt.ok_or("a shirt")?.serial;
        self.state.show_worn_item(mobile, shirt).await;
        Ok(shirt)
    }

    /// Ann drags `item`: her client takes it on its cursor before the shard hears of it.
    async fn lifts(&mut self, item: Serial, amount: u16) -> Result<(), String> {
        self.client.pick_up(item)?;
        self.state
            .handle_lift_request(ANN, &lift(item, amount))
            .await;
        self.hear();
        Ok(())
    }

    /// The `0x08` of `item` over a tile far out of Ann's reach.
    fn drop_too_far(&self, item: Serial) -> Result<Vec<u8>, String> {
        let (_, me) = self.stands()?;
        let mut raw = vec![0x08];
        raw.extend(item.raw().to_be_bytes());
        raw.extend((me.x + 9).to_be_bytes());
        raw.extend(me.y.to_be_bytes());
        raw.extend([0, 0]);
        raw.extend(Serial::MINUS_ONE.raw().to_be_bytes());
        Ok(raw)
    }

    /// The `0x13` of `item` on Ann's `layer`.
    fn wear(&self, item: Serial, layer: Layer) -> Vec<u8> {
        let mut raw = vec![0x13];
        raw.extend(item.raw().to_be_bytes());
        raw.push(layer.to_wire());
        raw.extend(self.ann.raw().to_be_bytes());
        raw
    }

    /// Something in Ann's pack.
    fn packed(&mut self, (name, graphic): (&str, u16)) -> Result<Serial, String> {
        put_in(&mut self.state, self.pack, name, graphic, 1)
    }

    /// Something Ann wears on `layer`.
    fn worn(&mut self, thing: (&str, u16), layer: Layer) -> Result<Serial, String> {
        let item = self.packed(thing)?;
        let wear = GameCommand::EquipItem {
            mobile: self.ann,
            item,
            wearer: self.ann,
            layer,
        };
        run(&mut self.state, wear)?;
        Ok(item)
    }

    /// Ann drags `item` on her `layer`: what was sent from the drop on.
    async fn wears(
        &mut self,
        item: Serial,
        layer: Layer,
    ) -> Result<Vec<(SessionId, ServerPacket)>, String> {
        self.state.show_put_back(item, None).await;
        self.hear();
        self.lifts(item, 1).await?;
        assert_eq!(self.state.world.held_item(self.ann), Some(item));
        if let Some(hold) = &mut self.client.hold {
            hold.dropped = true;
        }
        let raw = self.wear(item, layer);
        self.state.handle_equip_request(ANN, &raw).await;
        assert_eq!(self.state.world.held_item(self.ann), None);
        let packets = sent(&mut self.rx);
        for (_, packet) in packets.iter().filter(|(to, _)| *to == ANN) {
            self.client.hear(packet);
        }
        Ok(packets)
    }

    /// What Ann has in hand, by layer.
    fn hands(&self) -> Vec<Serial> {
        let worn = self.state.world.worn_items(self.ann).unwrap_or_default();
        let hands = |worn: &uo_ecsr::WornItem| {
            matches!(worn.layer, Layer::OneHanded | Layer::TwoHanded).then_some(worn.serial)
        };
        worn.iter().filter_map(hands).collect()
    }

    /// Ann lets go of `item` over a tile far out of her reach.
    async fn drops_too_far(&mut self, item: Serial) -> Result<(), String> {
        if let Some(hold) = &mut self.client.hold {
            hold.dropped = true;
        }
        let raw = self.drop_too_far(item)?;
        self.state.handle_drop_request(ANN, &raw).await;
        self.hear();
        assert_eq!(self.state.world.held_item(self.ann), None);
        Ok(())
    }

    async fn goes_to(&mut self, facet: Facet, to: Point3D) -> Result<(), String> {
        let before = self.state.world.mobile_snapshot(self.ann);
        let before = before.map_err(|e| e.to_string())?;
        let mobiles = self.state.others_in_view(&before);
        let items = self.state.items_in_view(&before);
        let state = &mut self.state;
        let gone = state.move_player(ANN, self.ann, facet, to, &mobiles, &items);
        assert!(gone.await);
        self.hear();
        Ok(())
    }

    /// The same tile of another map.
    async fn changes_map(&mut self) -> Result<(), String> {
        let (_, me) = self.stands()?;
        self.goes_to(Facet::Malas, me).await
    }

    /// Out of view of where she stood, on the same map.
    async fn walks_off(&mut self) -> Result<(), String> {
        let (facet, me) = self.stands()?;
        self.goes_to(facet, Point3D::new(me.x + 60, me.y, me.z))
            .await
    }

    fn drawn(&self, item: Serial) -> Option<(At, u16)> {
        let drawn = self.client.items.get(&item)?;
        Some((drawn.at, drawn.amount))
    }

    fn lies(&self, item: Serial) -> Option<(Point3D, u16)> {
        let ground = self.state.world.ground_item(item).ok()?;
        Some((ground.pos, ground.amount))
    }
}

fn lift(item: Serial, amount: u16) -> Vec<u8> {
    let mut raw = vec![0x07];
    raw.extend(item.raw().to_be_bytes());
    raw.extend(amount.to_be_bytes());
    raw
}

/// The bug of issue #318: the item went back to a map or a place its holder no longer sees.
#[tokio::test]
async fn what_goes_back_out_of_view_is_not_drawn() -> Result<(), String> {
    for (amount, far) in [(10, false), (10, true), (3, false), (3, true)] {
        let mut scene = Scene::new().await?;
        let (coins, at) = scene.coins(10).await?;
        scene.lifts(coins, amount).await?;
        if far {
            scene.walks_off().await?;
        } else {
            scene.changes_map().await?;
        }
        scene.drops_too_far(coins).await?;
        assert_eq!(scene.lies(coins), Some((at, amount)), "back where it was");
        assert_eq!(scene.drawn(coins), None, "{amount} of 10, far: {far}");
    }
    Ok(())
}

/// Part of a stack goes back as that part, next to what stayed.
#[tokio::test]
async fn part_of_a_stack_goes_back_as_that_part() -> Result<(), String> {
    let mut scene = Scene::new().await?;
    let (coins, at) = scene.coins(10).await?;
    scene.lifts(coins, 3).await?;
    scene.drops_too_far(coins).await?;
    assert_eq!(scene.drawn(coins), Some((At::Ground(at), 3)));
    let rest: Vec<_> = scene
        .client
        .items
        .values()
        .filter(|d| d.amount == 7)
        .collect();
    assert_eq!(rest.len(), 1, "and the other seven");

    // The same out of a chest she then stepped away from: its window is still on her screen.
    let (chest, coins) = scene.chest().await?;
    scene.lifts(coins, 3).await?;
    let (facet, me) = scene.stands()?;
    scene
        .goes_to(facet, Point3D::new(me.x + 5, me.y, me.z))
        .await?;
    scene.drops_too_far(coins).await?;
    assert_eq!(
        scene.state.world.contained_item(coins).map(|c| c.amount),
        Ok(3)
    );
    assert_eq!(scene.drawn(coins), Some((At::In(chest), 3)));
    Ok(())
}

/// What came from a container or the body: carried things follow their owner to any map, and a
/// chest stays behind with what is in it.
#[tokio::test]
async fn what_goes_back_into_a_container_or_on_the_body_is_drawn_there() -> Result<(), String> {
    let mut scene = Scene::new().await?;
    let carried = put_in(&mut scene.state, scene.pack, GOLD, 0x0EED, 10)?;
    scene.state.show_in_container(scene.pack, carried).await;
    let shirt = scene.shirt_on(scene.ann).await?;
    scene.hear();
    let (pack, ann) = (scene.pack, scene.ann);
    for (item, there) in [
        (carried, Some((At::In(pack), 3))),
        (shirt, Some((At::On(ann), 1))),
    ] {
        scene.lifts(item, 3).await?;
        scene.changes_map().await?;
        scene.drops_too_far(item).await?;
        assert_eq!(scene.drawn(item), there, "{item}");
        let (_, me) = scene.stands()?;
        scene.goes_to(Facet::Felucca, me).await?;
    }

    let (_, chested) = scene.chest().await?;
    scene.lifts(chested, 3).await?;
    scene.changes_map().await?;
    scene.drops_too_far(chested).await?;
    assert_eq!(scene.drawn(chested), None);
    Ok(())
}

/// The chest it came from is gone: it lies at the holder's feet, on the map the holder is on.
#[tokio::test]
async fn what_has_nowhere_to_go_back_to_is_drawn_at_the_feet() -> Result<(), String> {
    let mut scene = Scene::new().await?;
    let (chest, coins) = scene.chest().await?;
    scene.lifts(coins, 10).await?;
    scene.changes_map().await?;
    scene
        .state
        .world
        .despawn(chest)
        .map_err(|e| e.to_string())?;
    scene.drops_too_far(coins).await?;
    let (_, feet) = scene.stands()?;
    assert_eq!(scene.drawn(coins), Some((At::Ground(feet), 10)));
    Ok(())
}

/// The floor closes under a drag: one begun before it, and one the client begins before it
/// hears that it is on the plaza.
#[tokio::test]
async fn the_expulsion_leaves_nothing_of_the_floor_on_the_screen() -> Result<(), String> {
    for held in [true, false] {
        let mut scene = Scene::new().await?;
        both_below(&mut scene.state, scene.ann, scene.bob)?;
        assert_eq!(scene.stands()?.1, FLOOR1_HOME);
        let (coins, _) = scene.coins(10).await?;
        if held {
            scene.lifts(coins, 10).await?;
            expel(&mut scene.state).await?;
            scene.hear();
            scene.drops_too_far(coins).await?;
        } else {
            expel(&mut scene.state).await?;
            scene.lifts(coins, 10).await?;
        }
        assert_eq!(scene.stands()?.0, scene.state.config.spawn.0);
        assert_eq!(scene.drawn(coins), None, "held: {held}");
    }
    Ok(())
}

/// Bob was faster: what Ann's client puts back is on his cursor, or already elsewhere.
#[tokio::test]
async fn what_another_took_first_is_not_put_back() -> Result<(), String> {
    let mut scene = Scene::new().await?;
    let (coins, at) = scene.coins(10).await?;
    scene.state.handle_lift_request(BOB, &lift(coins, 4)).await;
    scene.lifts(coins, 10).await?;
    assert_eq!(scene.state.world.held_item(scene.bob), Some(coins));
    assert_eq!(scene.drawn(coins), None);

    // His connection drops: the coins are there again, for her too.
    scene.state.handle_disconnect(BOB).await;
    scene.hear();
    assert_eq!(scene.lies(coins), Some((at, 4)));
    assert_eq!(scene.drawn(coins), Some((At::Ground(at), 4)));
    Ok(())
}

/// Whoever leaves with an item from an open chest on the cursor puts it back for the others.
#[tokio::test]
async fn whoever_leaves_puts_back_what_it_held() -> Result<(), String> {
    let mut scene = Scene::new().await?;
    let (chest, coins) = scene.chest().await?;
    scene.state.handle_lift_request(BOB, &lift(coins, 10)).await;
    scene.hear();
    assert_eq!(scene.drawn(coins), None);
    scene.state.handle_disconnect(BOB).await;
    scene.hear();
    assert_eq!(scene.drawn(coins), Some((At::In(chest), 10)));
    Ok(())
}

/// What they took off is on them again, and they are out of sight.
#[tokio::test]
async fn whoever_leaves_with_its_shirt_in_hand_is_not_drawn() -> Result<(), String> {
    let mut scene = Scene::new().await?;
    let shirt = scene.shirt_on(scene.bob).await?;
    scene.hear();
    assert_eq!(scene.drawn(shirt), Some((At::On(scene.bob), 1)));
    scene.state.handle_lift_request(BOB, &lift(shirt, 1)).await;
    scene.state.handle_disconnect(BOB).await;
    let worn = scene.state.world.worn_items(scene.bob).unwrap_or_default();
    assert!(worn.iter().any(|worn| worn.serial == shirt));
    scene.hear();
    assert_eq!(scene.drawn(shirt), None);
    Ok(())
}

/// Whoever dies lets go of what it held: it is drawn again once the client drops it.
#[tokio::test]
async fn what_the_dead_let_go_of_is_drawn_where_it_went() -> Result<(), String> {
    let mut scene = Scene::new().await?;
    let (coins, at) = scene.coins(10).await?;
    scene.lifts(coins, 10).await?;
    scene
        .state
        .world
        .kill(scene.ann)
        .map_err(|e| e.to_string())?;
    scene.drops_too_far(coins).await?;
    assert_eq!(scene.drawn(coins), Some((At::Ground(at), 10)));
    Ok(())
}

/// What is destroyed on the cursor is drawn nowhere when it is let go.
#[tokio::test]
async fn what_is_gone_from_the_cursor_is_not_put_back() -> Result<(), String> {
    let mut scene = Scene::new().await?;
    let (coins, _) = scene.coins(10).await?;
    scene.lifts(coins, 10).await?;
    scene
        .state
        .world
        .despawn(coins)
        .map_err(|e| e.to_string())?;
    scene.drops_too_far(coins).await?;
    assert_eq!(scene.drawn(coins), None);
    Ok(())
}

/// A shirt taken off a body from too far: it is still in the window and on the body.
#[tokio::test]
async fn a_corpse_keeps_what_could_not_be_taken_from_it() -> Result<(), String> {
    let mut scene = Scene::new().await?;
    let shirt = scene.shirt_on(scene.bob).await?;
    let corpse = scene.state.world.kill(scene.bob);
    let corpse = corpse.map_err(|e| e.to_string())?;
    scene.state.announce_item(corpse).await;
    scene.state.open_container(ANN, corpse).await;
    scene.hear();
    let dressed = scene.client.items.get(&shirt).copied();
    assert!(dressed.is_some_and(|d| d.layered && d.at == At::In(corpse)));

    let (facet, me) = scene.stands()?;
    scene
        .goes_to(facet, Point3D::new(me.x + 5, me.y, me.z))
        .await?;
    scene.lifts(shirt, 1).await?;
    assert_eq!(scene.client.items.get(&shirt).copied(), dressed);

    // On another map there is no body to put it back on.
    scene.client.pick_up(shirt)?;
    scene.changes_map().await?;
    scene.state.handle_lift_request(ANN, &lift(shirt, 1)).await;
    scene.hear();
    assert_eq!(scene.drawn(shirt), None);
    Ok(())
}

/// What Ann was sent of `item` as it lies, in `packets`.
fn times_drawn(packets: &[(SessionId, ServerPacket)], item: Serial) -> usize {
    let mine = packets.iter().filter(|(to, _)| *to == ANN);
    mine.filter(|(_, packet)| match packet {
        ServerPacket::WorldItem { item: shown, .. } => shown.serial == item,
        ServerPacket::ContainerItem { item: shown, .. } => shown.serial == item,
        _ => false,
    })
    .count()
}

/// Where a refused drop went is said with the refusal, once, even when this tick has shown the
/// client all the items it may: until then it draws the item as it was.
#[tokio::test]
async fn what_goes_back_is_drawn_at_once_and_once() -> Result<(), String> {
    for spent in [false, true] {
        let mut scene = Scene::new().await?;
        let (coins, at) = scene.coins(10).await?;
        scene.lifts(coins, 3).await?;
        if spent {
            scene.state.filling.exhaust(ANN);
        }
        let raw = scene.drop_too_far(coins)?;
        scene.state.handle_drop_request(ANN, &raw).await;
        let packets = sent(&mut scene.rx);
        assert_eq!(times_drawn(&packets, coins), 1, "{spent}: {packets:?}");
        for (_, packet) in packets.iter().filter(|(to, _)| *to == ANN) {
            scene.client.hear(packet);
        }
        assert_eq!(scene.drawn(coins), Some((At::Ground(at), 3)));
    }
    Ok(())
}

/// The window of a chest out of reach stays on the screen, and so what is dragged from it and
/// refused goes back into it every time, not only the first.
#[tokio::test]
async fn a_window_out_of_reach_keeps_what_goes_back_into_it() -> Result<(), String> {
    let mut scene = Scene::new().await?;
    let (chest, coins) = scene.chest().await?;
    scene.lifts(coins, 10).await?;
    let (facet, me) = scene.stands()?;
    scene
        .goes_to(facet, Point3D::new(me.x + 5, me.y, me.z))
        .await?;
    let raw = scene.drop_too_far(coins)?;
    scene.state.handle_drop_request(ANN, &raw).await;
    let packets = sent(&mut scene.rx);
    assert_eq!(times_drawn(&packets, coins), 1, "{packets:?}");
    for (_, packet) in packets.iter().filter(|(to, _)| *to == ANN) {
        scene.client.hear(packet);
    }
    assert_eq!(scene.drawn(coins), Some((At::In(chest), 10)));
    scene.lifts(coins, 10).await?;
    assert_eq!(scene.drawn(coins), Some((At::In(chest), 10)));
    Ok(())
}

/// A quick drag is let go before its refusal comes. By the time the shard reads that late drop,
/// or that late `0x13`, the player may have something else on its cursor. dss-client answers a
/// `0x27` by putting back whatever is there, so none is sent for the late one: the shard is
/// about to accept the other lift.
#[tokio::test]
async fn a_late_drop_takes_nothing_else_off_the_cursor() -> Result<(), String> {
    for worn in [false, true] {
        let mut scene = Scene::new().await?;
        let (taken, _) = scene.coins(10).await?;
        let (mine, at) = scene.coins(5).await?;
        // Bob was faster, and Ann's client has not heard of it.
        let raw = lift(taken, 10);
        scene.state.handle_lift_request(BOB, &raw).await;
        scene.lifts(taken, 10).await?;
        assert_eq!(scene.drawn(taken), None);

        scene.client.pick_up(mine)?;
        if worn {
            let raw = scene.wear(taken, Layer::Shirt);
            scene.state.handle_equip_request(ANN, &raw).await;
        } else {
            let raw = scene.drop_too_far(taken)?;
            scene.state.handle_drop_request(ANN, &raw).await;
        }
        scene.hear();
        scene.state.handle_lift_request(ANN, &lift(mine, 5)).await;
        scene.hear();
        assert_eq!(scene.state.world.held_item(scene.ann), Some(mine));
        let hold = scene.client.hold.as_ref().map(|hold| hold.item);
        assert_eq!(hold, Some(mine), "0x13: {worn}");
        assert_eq!(scene.drawn(taken), None);
        scene.drops_too_far(mine).await?;
        assert_eq!(scene.drawn(mine), Some((At::Ground(at), 5)));
    }
    Ok(())
}

/// Whoever lies knocked out drags nothing (RFC-0043 §3), and sees each thing where it is: what
/// it tried to lift, and what it held when it fell, wherever it was taken meanwhile.
#[tokio::test]
async fn whoever_lies_knocked_out_sees_things_where_they_are() -> Result<(), String> {
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    let unread = |packet_id, raw| ClientPacket::Unknown { packet_id, raw };
    let mut scene = Scene::new().await?;
    let (taken, _) = scene.coins(10).await?;
    let raw = lift(taken, 10);
    scene.state.handle_lift_request(BOB, &raw).await;
    let ann = scene.ann;
    let wakes = scene.state.tick + 900;
    let down = scene.state.world.knock_out(ann, None, 0, wakes);
    down.map_err(|e| e.to_string())?;
    scene.client.pick_up(taken)?;
    if let Some(hold) = &mut scene.client.hold {
        hold.dropped = true;
    }
    let late = scene.drop_too_far(taken)?;
    for packet in [unread(0x07, raw), unread(0x08, late)] {
        scene.state.handle_packet(ANN, version, packet).await;
    }
    let packets = sent(&mut scene.rx);
    let refusals = |packets: &[(SessionId, ServerPacket)]| {
        let refusal = |p: &ServerPacket| matches!(p, ServerPacket::LiftReject { .. });
        let mine = packets.iter().filter(|(to, p)| *to == ANN && refusal(p));
        mine.count()
    };
    assert_eq!(refusals(&packets), 1, "one for the lift: {packets:?}");
    for (_, packet) in packets.iter().filter(|(to, _)| *to == ANN) {
        scene.client.hear(packet);
    }
    assert_eq!(scene.drawn(taken), None);

    let mut scene = Scene::new().await?;
    let (coins, _) = scene.coins(10).await?;
    scene.lifts(coins, 10).await?;
    let ann = scene.ann;
    let wakes = scene.state.tick + 900;
    let down = scene.state.world.knock_out(ann, None, 0, wakes);
    down.map_err(|e| e.to_string())?;
    scene.changes_map().await?;
    if let Some(hold) = &mut scene.client.hold {
        hold.dropped = true;
    }
    let drop = unread(0x08, scene.drop_too_far(coins)?);
    scene.state.handle_packet(ANN, version, drop).await;
    scene.hear();
    assert_eq!(scene.state.world.held_item(ann), None);
    assert!(scene.lies(coins).is_some(), "it went back");
    assert_eq!(scene.drawn(coins), None, "on the other map");
    Ok(())
}

const SWORD: (&str, u16) = ("TestSword", 0x0F5E);
const KATANA: (&str, u16) = ("TestKatana", 0x13FF);
const HALBERD: (&str, u16) = ("TestHalberd", 0x143E);
const SHIELD: (&str, u16) = ("TestShield", 0x1B7A);
const TORCH: (&str, u16) = ("TestTorch", 0x0F6B);

/// Issue #477: one thing takes the place of another, which goes into the backpack.
#[tokio::test]
async fn what_is_worn_over_another_swaps_the_two() -> Result<(), String> {
    let mut scene = Scene::new().await?;
    let old = scene.worn(SWORD, Layer::OneHanded)?;
    let new = scene.packed(KATANA)?;
    let packets = scene.wears(new, Layer::OneHanded).await?;
    assert_eq!(scene.hands(), [new]);
    assert_eq!(scene.drawn(new), Some((At::On(scene.ann), 1)));
    assert_eq!(scene.drawn(old), Some((At::In(scene.pack), 1)));

    // Bob sees the one come off and the other go on, and nothing else.
    let to_bob: Vec<_> = packets.iter().filter(|(to, _)| *to == BOB).collect();
    let one_change = matches!(
        to_bob[..],
        [
            (_, ServerPacket::RemoveEntity { serial: off }),
            (_, ServerPacket::WornItem { serial: on, .. }),
        ] if *off == old && *on == new
    );
    assert!(one_change, "{to_bob:?}");
    let to_ann = |which: fn(&ServerPacket) -> bool| {
        let hers = packets.iter().filter(|(to, p)| *to == ANN && which(p));
        hers.count()
    };
    assert_eq!(
        to_ann(|p| matches!(p, ServerPacket::MobileStatus { .. })),
        1
    );
    assert_eq!(to_ann(|p| matches!(p, ServerPacket::DropAck)), 1);
    assert_eq!(
        to_ann(|p| matches!(p, ServerPacket::UnicodeMessage { .. })),
        0
    );

    scene.state.run_tick(0.05).await;
    super::floor1::replays(&scene.state)?;
    Ok(())
}

/// A weapon that takes both hands shares them with nothing; a shield or a torch only with what
/// goes in the other hand.
#[tokio::test]
async fn a_two_handed_weapon_takes_the_place_of_weapon_and_shield() -> Result<(), String> {
    let (one, two) = (Layer::OneHanded, Layer::TwoHanded);
    for (before, new, on, kept) in [
        (vec![(SWORD, one), (SHIELD, two)], HALBERD, two, vec![]),
        (vec![(SWORD, one)], HALBERD, two, vec![]),
        (vec![(SWORD, one), (TORCH, two)], HALBERD, two, vec![]),
        (vec![(HALBERD, two)], SWORD, one, vec![]),
        (vec![(HALBERD, two)], SHIELD, two, vec![]),
        (vec![(SWORD, one), (TORCH, two)], SHIELD, two, vec![0]),
        (vec![(SWORD, one), (SHIELD, two)], KATANA, one, vec![1]),
        (vec![(SWORD, one)], SHIELD, two, vec![0]),
        (vec![(SHIELD, two)], SWORD, one, vec![0]),
    ] {
        let mut scene = Scene::new().await?;
        let mut worn = Vec::new();
        for &(thing, layer) in &before {
            worn.push(scene.worn(thing, layer)?);
        }
        let new_one = scene.packed(new)?;
        scene.wears(new_one, on).await?;
        let mut hands: Vec<Serial> = kept.iter().map(|&place: &usize| worn[place]).collect();
        hands.push(new_one);
        let mut now = scene.hands();
        hands.sort_unstable();
        now.sort_unstable();
        assert_eq!(now, hands, "{new:?} over {before:?}");
        let inside = scene.state.world.items_in_container(scene.pack);
        let inside = inside.map_err(|e| e.to_string())?;
        for item in worn {
            let stays = hands.contains(&item);
            assert_ne!(inside.contains(&item), stays, "{new:?} over {before:?}");
            let there = At::In(scene.pack);
            assert!(stays || scene.drawn(item) == Some((there, 1)), "{item}");
        }
        scene.state.run_tick(0.05).await;
        super::floor1::replays(&scene.state)?;
    }
    Ok(())
}

/// What cannot all be put away stays on, all of it, and the player reads why once.
#[tokio::test]
async fn a_swap_that_cannot_be_moves_nothing() -> Result<(), String> {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Trouble {
        None,
        FullPack,
        Stuck,
        NoPack,
    }
    for (trouble, said) in [
        (Trouble::None, None),
        (
            Trouble::FullPack,
            Some("Sua mochila não aguenta o peso do que você está usando no lugar."),
        ),
        (
            Trouble::Stuck,
            Some("Você não consegue tirar o que está usando no lugar."),
        ),
        (
            Trouble::NoPack,
            Some("Você não tem mochila para guardar o que está usando no lugar."),
        ),
    ] {
        let mut scene = Scene::new().await?;
        let sword = scene.worn(SWORD, Layer::OneHanded)?;
        let shield = scene.worn(SHIELD, Layer::TwoHanded)?;
        let halberd = scene.packed(HALBERD)?;
        // Full but for one stone: room for the sword or the shield, not for both. With room for
        // two, both fit.
        let room = if trouble == Trouble::FullPack { 1 } else { 2 };
        let stones =
            u16::try_from(crate::weight::BACKPACK_MAX_WEIGHT).map_err(|e| e.to_string())?;
        put_in(
            &mut scene.state,
            scene.pack,
            "TestRock",
            0x1363,
            stones - room,
        )?;
        match trouble {
            Trouble::None | Trouble::FullPack => {}
            Trouble::Stuck => {
                let heavy = GameCommand::DefineItemType {
                    item_type: SHIELD.0.to_string(),
                    name: "a shield that stays on".to_string(),
                    graphic: SHIELD.1,
                    hue: 0,
                    weight: uo_ecsr::FIXED_WEIGHT,
                };
                run(&mut scene.state, heavy)?;
            }
            Trouble::NoPack => {
                let (facet, at) = scene.stands()?;
                let world = &mut scene.state.world;
                let laid = world.place_item_on_ground(halberd, facet, at);
                laid.map_err(|e| e.to_string())?;
                world.despawn(scene.pack).map_err(|e| e.to_string())?;
            }
        }
        let was = scene.state.world.item_root(halberd);
        let packets = scene.wears(halberd, Layer::TwoHanded).await?;
        let read: Vec<&str> = packets
            .iter()
            .filter_map(|(_, packet)| match packet {
                ServerPacket::UnicodeMessage { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(read, said.into_iter().collect::<Vec<_>>(), "{trouble:?}");
        if trouble == Trouble::None {
            assert_eq!(scene.hands(), [halberd]);
            continue;
        }
        assert_eq!(scene.hands(), [sword, shield], "{trouble:?}");
        assert_eq!(scene.state.world.item_root(halberd), was, "{trouble:?}");
        let undressed = |(_, packet): &(SessionId, ServerPacket)| matches!(packet, ServerPacket::RemoveEntity { serial } if [sword, shield].contains(serial));
        assert!(!packets.iter().any(undressed), "{packets:?}");
    }
    Ok(())
}
