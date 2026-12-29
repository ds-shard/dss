//! What a chemistry step (#262, #278) or the blow of a throw (#279) destroys leaves the screens of
//! whoever saw it, and what lay in it shows where it now lies.

use uo_ecsr::{MarkKind, MaterialState, PhysicalAction};

use super::portals::{ANN, BOB, plaza, run, sent};
use super::*;

/// The packets sent to whom since they were last read.
type Sent = Vec<(SessionId, ServerPacket)>;

/// An item of `item_type`, `dx` tiles east of where Ann and Bob stand.
fn lay(state: &mut ShardState, item_type: &str, dx: u16) -> Result<Serial, String> {
    let (facet, at) = state.config.spawn;
    let spawn = GameCommand::SpawnItem {
        item_type: item_type.to_string(),
        facet,
        at: Point3D::new(at.x + dx, at.y, at.z),
        amount: 1,
        hue: None,
    };
    run(state, spawn)?.ok_or_else(|| item_type.to_string())
}

/// An item of `item_type` inside `container`.
fn stow(state: &mut ShardState, item_type: &str, container: Serial) -> Result<Serial, String> {
    let spawn = GameCommand::SpawnItemIn {
        item_type: item_type.to_string(),
        container,
        at: Point3D::new(50, 80, 0),
        amount: 1,
        hue: None,
    };
    run(state, spawn)?.ok_or_else(|| item_type.to_string())
}

/// A gem, which is made of no material: nothing burns it.
fn define_gem(state: &mut ShardState) -> Result<(), String> {
    let define = GameCommand::DefineItemType {
        item_type: "Gem".to_string(),
        name: "gem".to_string(),
        graphic: 0x0F26,
        hue: 0,
        weight: 1,
    };
    run(state, define).map(|_| ())
}

/// Leaves `item` one point of integrity, so that any blow breaks it.
fn crack(state: &mut ShardState, item: Serial) -> Result<(), String> {
    let cracked = MaterialState {
        integrity: 1,
        ..MaterialState::default()
    };
    let set = state.world.set_material_state(item, cracked);
    set.map_err(|e| e.to_string())
}

/// `mobile` picks `item` up.
fn lift(state: &mut ShardState, mobile: Serial, item: Serial) -> Result<(), String> {
    let lift = GameCommand::LiftItem {
        mobile,
        item,
        amount: None,
    };
    run(state, lift).map(|_| ())
}

/// `actor` throws `target` two tiles east of where Ann and Bob stand.
async fn throw(state: &mut ShardState, actor: Serial, target: Serial) -> Result<(), String> {
    let (_, at) = state.config.spawn;
    let dest = Point3D::new(at.x + 2, at.y, at.z);
    let thrown = state.perform_action(actor, PhysicalAction::Throw { target, dest });
    thrown.await.map_err(|e| format!("{e:?}"))
}

/// How often the cursor of `to` was told to let go.
fn let_go(sent: &Sent, to: SessionId) -> usize {
    let gone = (to, ServerPacket::DropAck);
    sent.iter().filter(|&packet| *packet == gone).count()
}

/// Where in `sent` `to` is shown `item` on the ground, which must be once.
fn landed(sent: &Sent, to: SessionId, item: Serial) -> Option<usize> {
    let shown = |(session, packet): &(SessionId, ServerPacket)| {
        *session == to
            && matches!(packet, ServerPacket::WorldItem { item: shown, .. } if shown.serial == item)
    };
    let times = sent.iter().filter(|packet| shown(packet)).count();
    sent.iter().position(shown).filter(|_| times == 1)
}

/// Sets `item` on fire with one point of integrity left: the next step destroys it.
fn burn(state: &mut ShardState, item: Serial) -> Result<(), String> {
    let burning = MaterialState {
        temperature: 400,
        integrity: 1,
        ignited: true,
        ..MaterialState::default()
    };
    let set = state.world.set_material_state(item, burning);
    set.map_err(|e| e.to_string())
}

/// Ann's client opened `container`.
fn ann_opened(state: &mut ShardState, container: Serial) {
    let session = state.sessions.entry(ANN).or_default();
    session.open_containers.insert(container);
}

/// How often `to` was told that `item` is gone.
fn lost(sent: &Sent, to: SessionId, item: Serial) -> usize {
    let gone = (to, ServerPacket::RemoveEntity { serial: item });
    sent.iter().filter(|&packet| *packet == gone).count()
}

/// Where in `sent` the first packet to `to` that `wanted` picks is.
fn at(sent: &Sent, to: SessionId, wanted: impl Fn(&ServerPacket) -> bool) -> Option<usize> {
    let position = |(session, packet): &(SessionId, ServerPacket)| *session == to && wanted(packet);
    sent.iter().position(position)
}

/// Whether `packet` shows or removes `item`, on the ground or in a container.
fn is_about(packet: &ServerPacket, item: Serial) -> bool {
    match packet {
        ServerPacket::RemoveEntity { serial } => *serial == item,
        ServerPacket::WorldItem { item: shown, .. } => shown.serial == item,
        ServerPacket::ContainerItem { item: shown, .. } => shown.serial == item,
        _ => false,
    }
}

#[tokio::test]
async fn what_burns_away_on_the_ground_leaves_the_screens() -> Result<(), String> {
    let (mut state, mut rx, _, _) = plaza().await?;
    let deed = lay(&mut state, "parchment", 2)?;
    let beside = lay(&mut state, "iron_lockbox", 2)?;
    burn(&mut state, deed)?;
    let cold = state.world.material_state(beside);
    sent(&mut rx);

    state.run_chemistry().await;
    assert!(!state.world.contains(deed), "it burned away");
    let shown = sent(&mut rx);
    assert_eq!((lost(&shown, ANN, deed), lost(&shown, BOB, deed)), (1, 1));
    assert_ne!(state.world.material_state(beside), cold, "the box got warm");
    assert!(
        !shown.iter().any(|(_, packet)| is_about(packet, beside)),
        "and does not flicker for it: {shown:?}"
    );
    Ok(())
}

#[tokio::test]
async fn what_burns_away_on_a_player_leaves_the_screens() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = plaza().await?;
    let cloak = lay(&mut state, "cloth_cloak", 0)?;
    let lift = GameCommand::LiftItem {
        mobile: ann,
        item: cloak,
        amount: None,
    };
    let wear = GameCommand::EquipItem {
        mobile: ann,
        item: cloak,
        wearer: ann,
        layer: Layer::Cloak,
    };
    run(&mut state, lift)?;
    run(&mut state, wear)?;
    burn(&mut state, cloak)?;
    sent(&mut rx);

    state.run_chemistry().await;
    assert!(!state.world.contains(cloak), "it burned away");
    let shown = sent(&mut rx);
    assert_eq!((lost(&shown, ANN, cloak), lost(&shown, BOB, cloak)), (1, 1));
    let status = |packet: &ServerPacket| matches!(packet, ServerPacket::MobileStatus { serial, .. } if *serial == ann);
    assert!(at(&shown, ANN, status).is_some(), "she carries less");
    Ok(())
}

/// Only whoever has a container open saw what burned in it.
#[tokio::test]
async fn what_burns_away_in_an_open_container_leaves_its_window() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = plaza().await?;
    state.ensure_backpack(ann);
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    let deed = stow(&mut state, "parchment", pack)?;
    ann_opened(&mut state, pack);
    burn(&mut state, deed)?;
    sent(&mut rx);

    state.run_chemistry().await;
    assert!(!state.world.contains(deed), "it burned away");
    let shown = sent(&mut rx);
    assert_eq!((lost(&shown, ANN, deed), lost(&shown, BOB, deed)), (1, 0));
    Ok(())
}

/// What a corpse still wears is drawn on it, for everyone who sees the corpse.
#[tokio::test]
async fn what_burns_away_on_a_corpse_leaves_the_screens() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = plaza().await?;
    let cloak = lay(&mut state, "cloth_cloak", 0)?;
    let (facet, at) = state.config.spawn;
    let thief = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: "a thief".to_string(),
        key: None,
        body: 0x0190,
        hue: 0,
        facet,
        at,
        home: at,
        range: 0,
        temper: Temper::Calm,
        stats: None,
    });
    let thief = run(&mut state, thief)?.ok_or("a thief")?;
    let dress = state.world.equip_item(cloak, thief, Layer::Cloak);
    dress.map_err(|e| e.to_string())?;
    let blow = GameCommand::Combat(CombatCmd::Strike {
        attacker: ann,
        defender: thief,
        damage: u16::MAX,
    });
    let corpse = run(&mut state, blow)?.ok_or("the thief dies")?;
    let worn = state.world.corpse_clothing(corpse);
    assert!(worn.is_ok_and(|worn| worn.contains(&(cloak, Layer::Cloak))));
    burn(&mut state, cloak)?;
    sent(&mut rx);

    state.run_chemistry().await;
    assert!(!state.world.contains(cloak), "it burned away");
    assert_eq!(lost(&sent(&mut rx), ANN, cloak), 1);
    Ok(())
}

/// A chest that burns away leaves what it held on the ground. A client that loses a container
/// loses what is in it too, so what is left is shown after that.
#[tokio::test]
async fn what_a_burned_chest_held_shows_on_the_ground() -> Result<(), String> {
    let (mut state, mut rx, _, _) = plaza().await?;
    define_gem(&mut state)?;
    let chest = lay(&mut state, "oak_chest", 2)?;
    let inner = stow(&mut state, "oak_chest", chest)?;
    let gem = stow(&mut state, "Gem", inner)?;
    ann_opened(&mut state, chest);
    ann_opened(&mut state, inner);
    burn(&mut state, chest)?;
    burn(&mut state, inner)?;
    sent(&mut rx);

    state.run_chemistry().await;
    assert!(!state.world.contains(chest) && !state.world.contains(inner));
    let on_ground = state.world.ground_item(gem).map_err(|e| e.to_string())?;
    let (_, spawn) = state.config.spawn;
    assert_eq!(on_ground.pos.x, spawn.x + 2, "the gem lies where it stood");
    let shown = sent(&mut rx);
    for player in [ANN, BOB] {
        assert_eq!(lost(&shown, player, chest), 1);
        let is_gem = |packet: &ServerPacket| is_about(packet, gem);
        let gem_at = at(&shown, player, is_gem).ok_or("the gem is shown")?;
        assert!(
            matches!(shown[gem_at].1, ServerPacket::WorldItem { .. }),
            "on the ground: {shown:?}"
        );
        let last_loss = shown.iter().rposition(|(to, packet)| {
            *to == player && matches!(packet, ServerPacket::RemoveEntity { .. })
        });
        assert!(last_loss < Some(gem_at), "after the chests go: {shown:?}");
        let times = shown.iter().filter(|(to, p)| *to == player && is_gem(p));
        assert_eq!(times.count(), 1, "once: {shown:?}");
    }
    assert_eq!(lost(&shown, ANN, inner), 1, "and the chest inside");
    let open = &state.sessions[&ANN].open_containers;
    assert!(!open.contains(&chest) && !open.contains(&inner));
    Ok(())
}

/// A chest that burns away inside another container leaves what it held there.
#[tokio::test]
async fn what_a_chest_burned_in_the_pack_held_shows_in_the_pack() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = plaza().await?;
    define_gem(&mut state)?;
    state.ensure_backpack(ann);
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    let chest = stow(&mut state, "oak_chest", pack)?;
    let gem = stow(&mut state, "Gem", chest)?;
    ann_opened(&mut state, pack);
    burn(&mut state, chest)?;
    sent(&mut rx);

    state.run_chemistry().await;
    let held = state.world.contained_item(gem).map(|held| held.container);
    assert_eq!(held, Ok(pack));
    let shown = sent(&mut rx);
    let gone = at(&shown, ANN, |packet| is_about(packet, chest));
    let in_pack = at(&shown, ANN, |packet| {
        matches!(packet, ServerPacket::ContainerItem { item, .. }
            if item.serial == gem && item.container == pack)
    });
    assert!(gone.is_some() && gone < in_pack, "{shown:?}");
    assert!(at(&shown, BOB, |packet| is_about(packet, gem)).is_none());
    Ok(())
}

/// An offer shows in the trade window whether or not its owner's pack is open, as when it was
/// picked up off the ground. Either way each player loses it once.
#[tokio::test]
async fn what_burns_away_in_a_trade_leaves_its_owners_window() -> Result<(), String> {
    for pack_open in [false, true] {
        let (mut state, mut rx, ann, bob) = plaza().await?;
        state.ensure_backpack(ann);
        let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
        if pack_open {
            ann_opened(&mut state, pack);
        }
        let deed = lay(&mut state, "parchment", 0)?;
        let lift = GameCommand::LiftItem {
            mobile: ann,
            item: deed,
            amount: None,
        };
        run(&mut state, lift)?;
        assert!(state.drop_into_trade(ANN, ann, deed, bob, (9, 9)).await);
        burn(&mut state, deed)?;
        sent(&mut rx);

        state.run_chemistry().await;
        state.run_trades().await;
        let shown = sent(&mut rx);
        assert_eq!(
            (lost(&shown, ANN, deed), lost(&shown, BOB, deed)),
            (1, 1),
            "pack open: {pack_open}"
        );
    }
    Ok(())
}

/// A mark on the ground is an item to the clients, so one that fades is lost like one that burns.
#[tokio::test]
async fn a_mark_that_fades_leaves_the_screens() -> Result<(), String> {
    let (mut state, mut rx, _, _) = plaza().await?;
    let (facet, at) = state.config.spawn;
    let tick = state.tick;
    let mut mark = |kind, decay| {
        let mark = state
            .world
            .place_terrain_mark(facet, at, kind, 900, tick, decay);
        mark.map_err(|e| e.to_string())
    };
    let puddle = mark(MarkKind::Puddle, 1)?;
    let ash = mark(MarkKind::Ash, 0)?;
    sent(&mut rx);

    state.tick += 1;
    state.run_chemistry().await;
    assert!(!state.world.contains(puddle), "it dried up");
    let shown = sent(&mut rx);
    assert_eq!(
        (lost(&shown, ANN, puddle), lost(&shown, BOB, puddle)),
        (1, 1)
    );
    assert!(
        !shown.iter().any(|(_, packet)| is_about(packet, ash)),
        "the ash stays: {shown:?}"
    );
    Ok(())
}

/// So is one that heat burns off or dries up at once, with no step of the chemistry.
#[tokio::test]
async fn marks_that_heat_removes_leave_the_screens() -> Result<(), String> {
    let (mut state, mut rx, _, _) = plaza().await?;
    let (facet, at) = state.config.spawn;
    let tick = state.tick;
    let mut mark = |kind, intensity| {
        let mark = state
            .world
            .place_terrain_mark(facet, at, kind, intensity, tick, 0);
        mark.map_err(|e| e.to_string())
    };
    let gone = [mark(MarkKind::Puddle, 100)?, mark(MarkKind::OilSlick, 900)?];
    let salt = mark(MarkKind::SaltLine, 900)?;
    sent(&mut rx);

    let heat = GameCommand::ApplyStimulus {
        facet,
        at,
        radius: 0,
        target: None,
        kind: uo_ecsr::StimulusKind::Thermal,
        intensity: 500,
        tick,
    };
    run(&mut state, heat)?;
    state.run_tick(0.05).await;
    let shown = sent(&mut rx);
    for mark in gone {
        assert!(!state.world.contains(mark), "{mark} is gone");
        let times = (lost(&shown, ANN, mark), lost(&shown, BOB, mark));
        assert_eq!(times, (1, 1), "{mark}");
    }
    assert_eq!(lost(&shown, ANN, salt), 0, "the salt stays");
    Ok(())
}

/// RFC-0043 §7: what a fire leaves on the ground shows at once to whoever is there, and only
/// once however strong it grows. Miasma residue, which spreads and is soon gone, does not.
#[tokio::test]
async fn what_a_fire_leaves_on_the_ground_shows_at_once() -> Result<(), String> {
    let (mut state, mut rx, _, _) = plaza().await?;
    let deed = lay(&mut state, "parchment", 2)?;
    burn(&mut state, deed)?;
    let ground = state.world.ground_item(deed).map_err(|e| e.to_string())?;
    let (facet, at) = (ground.facet, ground.pos);
    sent(&mut rx);

    state.run_tick(0.05).await;
    let shown = sent(&mut rx);
    let left = state.world.marks_at(facet, at);
    let kinds: Vec<MarkKind> = left.iter().map(|(_, mark)| mark.mark_kind).collect();
    assert_eq!(kinds, [MarkKind::Scorch, MarkKind::Ash]);
    for &(mark, _) in &left {
        assert!(landed(&shown, ANN, mark).is_some(), "{shown:?}");
        assert!(landed(&shown, BOB, mark).is_some(), "{shown:?}");
    }

    let tick = state.tick;
    let mut place = |kind, decay| {
        let mark = state
            .world
            .place_terrain_mark(facet, at, kind, 1000, tick, decay);
        mark.map_err(|e| e.to_string())
    };
    let miasma = place(MarkKind::MiasmaResidue, 12)?;
    assert_eq!(
        place(MarkKind::Ash, 0)?,
        left[1].0,
        "the same ash, stronger"
    );
    state.run_tick(0.05).await;
    assert!(state.world.contains(miasma));
    let shown = sent(&mut rx);
    let world_items = shown
        .iter()
        .filter(|(_, packet)| matches!(packet, ServerPacket::WorldItem { .. }));
    assert_eq!(world_items.count(), 0, "{shown:?}");
    Ok(())
}

/// The cursor lets go of a chest that burns away on it, and what the chest held lies at its
/// holder's feet.
#[tokio::test]
async fn what_burns_away_on_a_cursor_leaves_it() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = plaza().await?;
    define_gem(&mut state)?;
    let chest = lay(&mut state, "oak_chest", 0)?;
    let gem = stow(&mut state, "Gem", chest)?;
    lift(&mut state, ann, chest)?;
    burn(&mut state, chest)?;
    sent(&mut rx);

    state.run_chemistry().await;
    assert!(!state.world.contains(chest), "it burned away");
    let on_ground = state.world.ground_item(gem).map_err(|e| e.to_string())?;
    assert_eq!((on_ground.facet, on_ground.pos), state.config.spawn);
    let shown = sent(&mut rx);
    assert_eq!((let_go(&shown, ANN), let_go(&shown, BOB)), (1, 0));
    for player in [ANN, BOB] {
        assert!(landed(&shown, player, gem).is_some(), "{shown:?}");
    }
    let status = |packet: &ServerPacket| matches!(packet, ServerPacket::MobileStatus { serial, .. } if *serial == ann);
    assert!(at(&shown, ANN, status).is_some(), "she carries less");
    Ok(())
}

/// What stands where a throw lands may break under it, with what it held left there. The thrown
/// item itself moves on the screens once.
#[tokio::test]
async fn what_a_throw_breaks_where_it_lands_leaves_the_screens() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = plaza().await?;
    define_gem(&mut state)?;
    let flask = lay(&mut state, "oil_flask", 2)?;
    let chest = lay(&mut state, "oak_chest", 2)?;
    let gem = stow(&mut state, "Gem", chest)?;
    let thrown = lay(&mut state, "iron_lockbox", 0)?;
    crack(&mut state, flask)?;
    crack(&mut state, chest)?;
    sent(&mut rx);

    throw(&mut state, ann, thrown).await?;
    assert!(!state.world.contains(flask) && !state.world.contains(chest));
    let shown = sent(&mut rx);
    for player in [ANN, BOB] {
        for gone in [flask, chest, thrown] {
            assert_eq!(lost(&shown, player, gone), 1, "{gone}: {shown:?}");
        }
        assert!(landed(&shown, player, thrown).is_some(), "{shown:?}");
        let chest_gone = at(&shown, player, |packet| is_about(packet, chest));
        assert!(chest_gone < landed(&shown, player, gem), "{shown:?}");
    }
    Ok(())
}

/// A throw that a wall stops lands short of it, and what it breaks there leaves the screens.
#[tokio::test]
async fn what_a_throw_breaks_short_of_a_wall_leaves_the_screens() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    // The ridge runs along x = 12, and rises from x = 11.
    state.config.terrain = Some(ridge_terrain()?);
    let facet = Facet::Felucca;
    let tile = |x| Point3D::new(x, 20, 0);
    for mobile in [ann, bob] {
        let to = tile(9);
        run(&mut state, GameCommand::Teleport { mobile, facet, to })?;
    }
    let put = |state: &mut ShardState, item_type: &str, x| {
        let spawn = GameCommand::SpawnItem {
            item_type: item_type.to_string(),
            facet,
            at: tile(x),
            amount: 1,
            hue: None,
        };
        run(state, spawn)?.ok_or_else(|| item_type.to_string())
    };
    let flask = put(&mut state, "oil_flask", 10)?;
    let thrown = put(&mut state, "iron_lockbox", 9)?;
    crack(&mut state, flask)?;
    sent(&mut rx);

    let dest = tile(12);
    let throw = PhysicalAction::Throw {
        target: thrown,
        dest,
    };
    let done = state.perform_action(ann, throw).await;
    done.map_err(|e| format!("{e:?}"))?;
    let lies = state.world.ground_item(thrown).map(|item| item.pos);
    assert_eq!(lies, Ok(tile(10)));
    assert!(!state.world.contains(flask));
    let shown = sent(&mut rx);
    for player in [ANN, BOB] {
        assert_eq!(lost(&shown, player, flask), 1, "{shown:?}");
    }
    Ok(())
}

/// A thrown container that breaks leaves what it held where it landed, thrown off the ground or
/// off a cursor.
#[tokio::test]
async fn what_a_thrown_chest_held_shows_where_it_breaks() -> Result<(), String> {
    for on_cursor in [false, true] {
        let (mut state, mut rx, ann, _) = plaza().await?;
        define_gem(&mut state)?;
        let chest = lay(&mut state, "oak_chest", 0)?;
        let gem = stow(&mut state, "Gem", chest)?;
        if on_cursor {
            lift(&mut state, ann, chest)?;
        }
        crack(&mut state, chest)?;
        sent(&mut rx);

        throw(&mut state, ann, chest).await?;
        assert!(!state.world.contains(chest), "it broke");
        let shown = sent(&mut rx);
        for player in [ANN, BOB] {
            let removed = usize::from(!on_cursor);
            assert_eq!(lost(&shown, player, chest), removed, "{shown:?}");
            assert_eq!(landed(&shown, player, chest), None, "it is not there");
            assert!(landed(&shown, player, gem).is_some(), "{shown:?}");
        }
        let let_go = (let_go(&shown, ANN), let_go(&shown, BOB));
        assert_eq!(let_go, (usize::from(on_cursor), 0), "{shown:?}");
    }
    Ok(())
}

/// Someone thrown on something breaks it too.
#[tokio::test]
async fn what_a_thrown_player_breaks_leaves_the_screens() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    define_gem(&mut state)?;
    let flask = lay(&mut state, "oil_flask", 2)?;
    let chest = lay(&mut state, "oak_chest", 2)?;
    let gem = stow(&mut state, "Gem", chest)?;
    crack(&mut state, flask)?;
    crack(&mut state, chest)?;
    for (mobile, scale_pct) in [(ann, 180), (bob, 70)] {
        run(&mut state, GameCommand::SetBodyScale { mobile, scale_pct })?;
    }
    sent(&mut rx);

    throw(&mut state, ann, bob).await?;
    assert!(!state.world.contains(flask) && !state.world.contains(chest));
    let shown = sent(&mut rx);
    for player in [ANN, BOB] {
        for gone in [flask, chest] {
            assert_eq!(lost(&shown, player, gone), 1, "{gone}: {shown:?}");
        }
        assert!(landed(&shown, player, gem).is_some(), "{shown:?}");
    }
    Ok(())
}

/// A lockbox breaks the very chest that it was thrown out of. It is shown once.
#[tokio::test]
async fn what_is_thrown_at_the_chest_it_lay_in_shows_once() -> Result<(), String> {
    let (mut state, mut rx, ann, _) = plaza().await?;
    let chest = lay(&mut state, "oak_chest", 2)?;
    let lockbox = stow(&mut state, "iron_lockbox", chest)?;
    crack(&mut state, chest)?;
    // The chest is two tiles away, and a giant reaches it.
    let grow = GameCommand::SetBodyScale {
        mobile: ann,
        scale_pct: 180,
    };
    run(&mut state, grow)?;
    sent(&mut rx);

    throw(&mut state, ann, lockbox).await?;
    assert!(!state.world.contains(chest), "it broke");
    let shown = sent(&mut rx);
    for player in [ANN, BOB] {
        assert!(landed(&shown, player, lockbox).is_some(), "{shown:?}");
    }
    Ok(())
}
