//! What players leave on the ground goes after a while (issue #578, RFC-0021 §6), and nothing else
//! does.

use uo_ecsr::{DocumentPlacement, DropTarget, LitterCmd, PhysicalAction};

use super::portals::{ANN, BOB, plaza, run, sent};
use super::trade::put_in;
use super::*;
use crate::command::CommandRules;
use crate::litter::{LITTER_TICKS, MAX_DECAYS_PER_TICK};
use crate::replay::replay;

type Sent = Vec<(SessionId, ServerPacket)>;

/// `amount` of a type of its own called `name`, which the shard lays `dx` tiles east of where Ann
/// and Bob stand.
fn lay(
    state: &mut ShardState,
    name: &str,
    graphic: u16,
    amount: u16,
    dx: u16,
) -> Result<Serial, String> {
    let define = GameCommand::DefineItemType {
        item_type: name.to_string(),
        name: name.to_lowercase(),
        graphic,
        hue: 0,
        weight: 1,
    };
    run(state, define)?;
    spawn(state, name, amount, dx)
}

/// As [`lay`], of a type there is.
fn spawn(state: &mut ShardState, name: &str, amount: u16, dx: u16) -> Result<Serial, String> {
    let (facet, at) = east(state, dx);
    let spawn = GameCommand::SpawnItem {
        item_type: name.to_string(),
        facet,
        at,
        amount,
        hue: None,
    };
    run(state, spawn)?.ok_or_else(|| name.to_string())
}

fn east(state: &ShardState, dx: u16) -> (Facet, Point3D) {
    let (facet, at) = state.config.spawn;
    (facet, Point3D::new(at.x + dx, at.y, at.z))
}

/// Ann's client drags `amount` of `item`.
async fn lifts(state: &mut ShardState, item: Serial, amount: u16) {
    let mut raw = vec![0x07];
    raw.extend(item.raw().to_be_bytes());
    raw.extend(amount.to_be_bytes());
    state.handle_lift_request(ANN, &raw).await;
}

/// Ann's client lets go of `item` at `at`, in or on `onto`, or on the ground.
async fn lets_go(state: &mut ShardState, item: Serial, at: Point3D, onto: Option<Serial>) {
    let mut raw = vec![0x08];
    raw.extend(item.raw().to_be_bytes());
    raw.extend(at.x.to_be_bytes());
    raw.extend(at.y.to_be_bytes());
    raw.extend([at.z.to_be_bytes()[0], 0]);
    raw.extend(onto.unwrap_or(Serial::MINUS_ONE).raw().to_be_bytes());
    state.handle_drop_request(ANN, &raw).await;
}

/// Ann picks `item` up and drops it on the ground, `dx` tiles east. Returns when it goes.
async fn drops(state: &mut ShardState, item: Serial, dx: u16) -> Result<u64, String> {
    lifts(state, item, u16::MAX).await;
    let (_, at) = east(state, dx);
    lets_go(state, item, at, None).await;
    let lies = state.world.ground_item(item).map_err(|e| e.to_string())?;
    assert_eq!((lies.pos.x, lies.pos.y), (at.x, at.y));
    state
        .world
        .litter_until(item)
        .ok_or_else(|| format!("{item} has no time"))
}

/// The clock leaps, so that what is applied at tick `at` runs next, and it runs.
async fn runs_tick(state: &mut ShardState, at: u64) {
    state.tick = at - 1;
    state.run_tick(0.05).await;
}

/// How often `to` was told that `item` is gone.
fn lost(sent: &Sent, to: SessionId, item: Serial) -> usize {
    let gone = (to, ServerPacket::RemoveEntity { serial: item });
    sent.iter().filter(|&packet| *packet == gone).count()
}

/// Re-runs what `state` logged since its last checkpoint: the same world, no divergence.
fn replays(state: &ShardState) -> Result<(), String> {
    let db = state.db.as_ref().ok_or("a database")?;
    let source = db.load_replay().map_err(|e| e.to_string())?;
    let rules = CommandRules {
        terrain: None,
        spawn: state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, world) = replay(&source.ok_or("a checkpoint")?, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), state.world.snapshot());
    Ok(())
}

/// It goes on its tick, not before, by a logged command, off every screen, with what is in it.
/// What the shard laid beside it stays.
#[tokio::test]
async fn what_a_player_drops_goes_on_its_tick() -> Result<(), String> {
    let (mut state, mut rx, _, _) = plaza().await?;
    let placed = lay(&mut state, "Statue", 0x139A, 1, 1)?;
    let bag = lay(&mut state, "Sack", 0x0E75, 1, 1)?;
    let coin = put_in(&mut state, bag, "Coin", 0x0EED, 3)?;
    let dropped_at = state.tick + 1;
    let due = drops(&mut state, bag, 1).await?;
    assert_eq!(due, dropped_at + LITTER_TICKS);
    state.open_container(BOB, bag).await;
    assert_eq!(state.world.litter_until(placed), None);
    sent(&mut rx);

    runs_tick(&mut state, due - 1).await;
    assert!(state.world.contains(bag), "it has a tick left");
    assert_eq!(lost(&sent(&mut rx), ANN, bag), 0);
    state.run_tick(0.05).await;
    assert!(!state.world.contains(bag) && !state.world.contains(coin));
    let told = sent(&mut rx);
    assert_eq!((lost(&told, ANN, bag), lost(&told, BOB, bag)), (1, 1));
    let bob = state.sessions.get(&BOB).ok_or("Bob")?;
    assert!(!bob.open_containers.contains(&bag));

    let db = state.db.as_ref().ok_or("a database")?;
    let logged = db.commands_after(0).map_err(|e| e.to_string())?;
    let decay = GameCommand::Litter(LitterCmd::Decay { item: bag });
    let decays: Vec<_> = logged
        .iter()
        .filter(|logged| logged.record.command == decay)
        .collect();
    assert_eq!(decays.len(), 1);

    runs_tick(&mut state, due + 10 * LITTER_TICKS).await;
    assert!(state.world.contains(placed), "the shard's own never goes");
    replays(&state)
}

/// Half the time passes, the shard dies and starts again, and the other half is all that is left.
#[tokio::test]
async fn a_restart_does_not_start_the_time_again() -> Result<(), String> {
    let (dir, path) = temp_db("litter-restart")?;
    let boot = || -> Result<_, String> {
        let (mut db, recovery) =
            open_db(Some(&path), TimelineStart::default()).map_err(|e| e.to_string())?;
        let (world, tick) =
            build_world(db.as_mut(), recovery.as_ref(), Some(&path)).map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::channel(65_536);
        let bind = SocketAddr::from(([127, 0, 0, 1], 2593));
        let from = Persistence { db, world, tick };
        let state = ShardState::new(all_in_sight(), bind, Ipv4Addr::LOCALHOST, tx, from);
        // The receiver lives as long as the shard does.
        Ok((state, rx))
    };
    let (mut state, rx) = boot()?;
    let ann = super::portals::enters(&mut state, ANN, "Ann")?;
    let sword = lay(&mut state, "Relic", 0x0F5E, 1, 1)?;
    let old = spawn(&mut state, "Relic", 1, 2)?;
    let due = drops(&mut state, sword, 1).await?;
    runs_tick(&mut state, due - LITTER_TICKS / 2).await;
    assert!(state.world.contains(ann));
    state.db = None;
    drop((state, rx));

    // Once from the op-log of a crash, once from the save of a shutdown.
    for save in [false, true] {
        let (mut state, _rx) = boot()?;
        assert_eq!(state.tick, due - LITTER_TICKS / 2, "save: {save}");
        assert_eq!(state.world.litter_until(sword), Some(due), "save: {save}");
        assert_eq!(state.world.litter_until(old), None, "as in an older save");
        if save {
            runs_tick(&mut state, due - 1).await;
            assert!(state.world.contains(sword));
            state.run_tick(0.05).await;
            assert!(!state.world.contains(sword) && state.world.contains(old));
        } else {
            assert!(state.save_world());
        }
        state.db = None;
    }
    std::fs::remove_dir_all(dir).map_err(|e| e.to_string())
}

/// A thousand things due at once go a few a tick, in order, and none is forgotten.
#[tokio::test]
async fn a_thousand_due_at_once_do_not_go_in_one_tick() -> Result<(), String> {
    let (mut state, mut rx, _, _) = plaza().await?;
    let mut left = vec![lay(&mut state, "Relic", 0x0F5E, 1, 1)?];
    for _ in 1..1_000 {
        left.push(spawn(&mut state, "Relic", 1, 1)?);
    }
    for &item in &left {
        state.start_litter(item);
    }
    let due = state.world.litter_until(left[0]).ok_or("a time")?;
    let lying = |state: &ShardState| {
        let world = &state.world;
        left.iter().filter(|&&item| world.contains(item)).count()
    };
    state.tick = due - 1;
    let mut expected = left.len();
    while expected > 0 {
        state.run_tick(0.05).await;
        expected = expected.saturating_sub(MAX_DECAYS_PER_TICK);
        assert_eq!(lying(&state), expected);
        let first = left.len() - expected;
        assert!(!state.world.contains(left[first - 1]), "in order");
        sent(&mut rx);
    }
    assert_eq!(state.tick, due - 1 + 1_000_u64.div_ceil(32));
    Ok(())
}

/// Lifted and dropped again it starts anew; in a backpack it has no time at all.
#[tokio::test]
async fn lifting_and_dropping_starts_the_time_again() -> Result<(), String> {
    let (mut state, _rx, ann, _) = plaza().await?;
    state.ensure_backpack(ann);
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    let relic = lay(&mut state, "Relic", 0x0F5E, 1, 1)?;
    let first = drops(&mut state, relic, 1).await?;
    runs_tick(&mut state, first - 5).await;
    let second = drops(&mut state, relic, 1).await?;
    assert_eq!(second, first - 4 + LITTER_TICKS);
    runs_tick(&mut state, first).await;
    assert!(state.world.contains(relic));

    // On her cursor when its time is up, it is hers; let go out of reach, it goes back and goes.
    state.tick = second - 3;
    lifts(&mut state, relic, 1).await;
    runs_tick(&mut state, second).await;
    assert_eq!(state.world.held_item(ann), Some(relic));
    let (_, far) = east(&state, 40);
    lets_go(&mut state, relic, far, None).await;
    assert_eq!(state.world.litter_until(relic), Some(second));
    state.run_tick(0.05).await;
    assert!(!state.world.contains(relic));

    let relic = spawn(&mut state, "Relic", 1, 1)?;
    drops(&mut state, relic, 1).await?;
    lifts(&mut state, relic, 1).await;
    lets_go(&mut state, relic, Point3D::new(60, 80, 0), Some(pack)).await;
    assert_eq!(state.world.litter_until(relic), None);
    let holds = state.world.items_in_container(pack);
    assert!(holds.is_ok_and(|items| items.contains(&relic)));
    // What a tick did is logged at its end.
    state.run_tick(0.05).await;
    replays(&state)
}

/// Whoever adds to a pile or a bag that a player left starts its time again. The shard's own stays
/// the shard's, whatever is put in it.
#[tokio::test]
async fn adding_to_what_was_left_starts_its_time_again() -> Result<(), String> {
    let (mut state, _rx, _, _) = plaza().await?;
    let placed = lay(&mut state, "Sack", 0x0E75, 1, 1)?;
    let bag = spawn(&mut state, "Sack", 1, 1)?;
    let first = drops(&mut state, bag, 1).await?;
    state.tick += 100;
    for (container, until) in [(bag, Some(first + 100)), (placed, None)] {
        let relic = lay(&mut state, "Relic", 0x0F5E, 1, 1)?;
        lifts(&mut state, relic, 1).await;
        lets_go(&mut state, relic, Point3D::new(60, 80, 0), Some(container)).await;
        let holds = state.world.items_in_container(container);
        assert!(holds.is_ok_and(|items| items.contains(&relic)));
        assert_eq!(state.world.litter_until(container), until);
        assert_eq!(state.world.litter_until(relic), None, "it goes with it");
    }
    Ok(())
}

/// A thrown thing was left where it lands, and so was what falls out of it when it breaks. What
/// burns up leaves its contents the time that it had.
#[tokio::test]
async fn what_is_thrown_or_falls_out_has_a_time() -> Result<(), String> {
    let (mut state, _rx, ann, _) = plaza().await?;
    let worn = |temperature, ignited| uo_ecsr::MaterialState {
        temperature,
        integrity: 1,
        ignited,
        ..uo_ecsr::MaterialState::default()
    };
    let (_, dest) = east(&state, 2);
    let relic = lay(&mut state, "Relic", 0x0F5E, 1, 1)?;
    let chest = spawn(&mut state, "oak_chest", 1, 1)?;
    let gem = put_in(&mut state, chest, "Gem", 0x0F26, 1)?;
    let cracked = state.world.set_material_state(chest, worn(20, false));
    cracked.map_err(|e| e.to_string())?;
    for target in [relic, chest] {
        let throw = PhysicalAction::Throw { target, dest };
        let thrown = state.perform_action(ann, throw).await;
        thrown.map_err(|e| format!("{e:?}"))?;
    }
    assert!(!state.world.contains(chest), "it broke");
    let due = Some(state.tick + 1 + LITTER_TICKS);
    assert_eq!(state.world.litter_until(relic), due);
    assert_eq!(state.world.litter_until(gem), due);

    for left in [true, false] {
        let chest = spawn(&mut state, "oak_chest", 1, 1)?;
        let gem = put_in(&mut state, chest, "Gem", 0x0F26, 1)?;
        let due = match left {
            true => Some(drops(&mut state, chest, 1).await?),
            false => None,
        };
        state.tick += 50;
        let lit = state.world.set_material_state(chest, worn(400, true));
        lit.map_err(|e| e.to_string())?;
        state.run_chemistry().await;
        assert!(!state.world.contains(chest), "it burned up");
        assert!(state.world.ground_item(gem).is_ok());
        assert_eq!(state.world.litter_until(gem), due);
    }
    Ok(())
}

/// A chest that a player left there is lifted while it is alight, and burns up on the cursor after
/// its time: what it held lands at the holder's feet and has a time of its own, not one that is
/// over.
#[tokio::test]
async fn what_falls_out_on_a_cursor_starts_anew() -> Result<(), String> {
    let (mut state, _rx, ann, _) = plaza().await?;
    let chest = spawn(&mut state, "oak_chest", 1, 1)?;
    let gem = put_in(&mut state, chest, "Gem", 0x0F26, 1)?;
    let due = drops(&mut state, chest, 1).await?;
    let alight = uo_ecsr::MaterialState {
        temperature: 400,
        integrity: 1,
        ignited: true,
        ..uo_ecsr::MaterialState::default()
    };
    lifts(&mut state, chest, 1).await;
    assert_eq!(state.world.held_item(ann), Some(chest));
    let lit = state.world.set_material_state(chest, alight);
    lit.map_err(|e| e.to_string())?;
    runs_tick(&mut state, due + 10).await;
    assert!(!state.world.contains(chest), "it burned up");
    assert!(state.world.ground_item(gem).is_ok());
    state.run_tick(0.05).await;
    assert_eq!(
        state.world.litter_until(gem),
        Some(state.tick + LITTER_TICKS)
    );
    Ok(())
}

/// What was on a cursor lands at its holder's feet when the place it was lifted from is gone. It
/// was left there as if dropped, however it came off the cursor. What goes back to the ground it
/// was lifted from, where the shard had laid it, is still the shard's.
#[tokio::test]
async fn what_lands_at_its_holders_feet_has_a_time() -> Result<(), String> {
    for way in ["refused", "logged out", "dead"] {
        let (mut state, _rx, ann, _) = plaza().await?;
        let bag = lay(&mut state, "Sack", 0x0E75, 1, 1)?;
        let relic = put_in(&mut state, bag, "Relic", 0x0F5E, 1)?;
        let placed = spawn(&mut state, "Relic", 1, 1)?;
        let (_, far) = east(&state, 40);
        for item in [placed, relic] {
            lifts(&mut state, item, 1).await;
            assert_eq!(state.world.held_item(ann), Some(item), "{way}");
            if item == relic {
                state.world.despawn(bag).map_err(|e| e.to_string())?;
            }
            match way {
                "dead" if item == relic => {
                    state.world.kill(ann).map_err(|e| e.to_string())?;
                }
                "logged out" if item == relic => state.handle_disconnect(ANN).await,
                _ => lets_go(&mut state, item, far, None).await,
            }
            assert!(state.world.ground_item(item).is_ok(), "{way}");
        }
        state.run_tick(0.05).await;
        let until = Some(state.tick + LITTER_TICKS);
        assert_eq!(state.world.litter_until(relic), until, "{way}");
        assert_eq!(state.world.litter_until(placed), None, "{way}");
    }
    Ok(())
}

/// The most that goes in a tick counts what is in the bags. One bag with more than that goes by
/// itself.
#[tokio::test]
async fn full_bags_do_not_go_in_one_tick() -> Result<(), String> {
    let (mut state, _rx, _, _) = plaza().await?;
    let mut bags = Vec::new();
    for held in [20, 11, 0, 40, 31, 0] {
        let bag = lay(&mut state, "Sack", 0x0E75, 1, 1)?;
        for _ in 0..held {
            put_in(&mut state, bag, "Relic", 0x0F5E, 1)?;
        }
        state.start_litter(bag);
        bags.push(bag);
    }
    state.tick = state.world.litter_until(bags[0]).ok_or("a time")? - 1;
    // 21, then 12 and 1, then the 41 alone, then 32 alone, then 1.
    for left in [5, 3, 2, 1, 0] {
        state.run_tick(0.05).await;
        let lying = bags.iter().filter(|&&bag| state.world.contains(bag));
        assert_eq!(lying.count(), left);
    }
    Ok(())
}

/// Things that are kept, and that nobody can lift any more since their type was made heavy, do not
/// take the places of others.
#[tokio::test]
async fn what_is_kept_and_fixed_holds_nothing_up() -> Result<(), String> {
    let (mut state, _rx, _, _) = plaza().await?;
    let mut anvils = Vec::new();
    for _ in 0..MAX_DECAYS_PER_TICK {
        let anvil = lay(&mut state, "Anvil", 0x0FAF, 1, 1)?;
        if let Some(&other) = anvils.last() {
            let bound = state.world.entangle_entities(other, anvil);
            bound.map_err(|e| e.to_string())?;
        }
        state.start_litter(anvil);
        anvils.push(anvil);
    }
    let relic = lay(&mut state, "Relic", 0x0F5E, 1, 1)?;
    state.start_litter(relic);
    let heavy = GameCommand::DefineItemType {
        item_type: "Anvil".to_string(),
        name: "anvil".to_string(),
        graphic: 0x0FAF,
        hue: 0,
        weight: u8::MAX.into(),
    };
    run(&mut state, heavy)?;
    assert!(
        anvils
            .iter()
            .all(|&anvil| { state.world.stays_put(anvil) && state.world.keeps_for_good(anvil) })
    );

    let due = state.world.litter_until(relic).ok_or("a time")?;
    runs_tick(&mut state, due).await;
    assert!(!state.world.contains(relic));
    assert!(anvils.iter().all(|&anvil| state.world.contains(anvil)));
    Ok(())
}

/// Coins dropped onto a pile that a player left join it, and the pile has the newest time.
#[tokio::test]
async fn a_pile_has_the_time_of_what_was_dropped_onto_it_last() -> Result<(), String> {
    let (mut state, _rx, _, _) = plaza().await?;
    let pile = lay(&mut state, "Coin", 0x0EED, 5, 1)?;
    let first = drops(&mut state, pile, 1).await?;
    state.tick += 100;
    let more = spawn(&mut state, "Coin", 3, 1)?;
    lifts(&mut state, more, 3).await;
    let (_, at) = east(&state, 1);
    lets_go(&mut state, more, at, Some(pile)).await;
    assert!(!state.world.contains(more), "it joined the pile");
    let joined = state.world.ground_item(pile).map_err(|e| e.to_string())?;
    assert_eq!(joined.amount, 8);
    assert_eq!(state.world.litter_until(pile), Some(first + 100));
    Ok(())
}

/// Somebody who is no player throws what a player left: it keeps the time it had.
#[tokio::test]
async fn a_throw_by_no_player_keeps_the_time() -> Result<(), String> {
    let (mut state, _rx, _, _) = plaza().await?;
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
    let left = lay(&mut state, "Relic", 0x0F5E, 1, 1)?;
    let placed = spawn(&mut state, "Relic", 1, 1)?;
    let due = drops(&mut state, left, 1).await?;
    state.tick += 100;
    let (_, dest) = east(&state, 3);
    for (target, until) in [(left, Some(due)), (placed, None)] {
        let throw = PhysicalAction::Throw { target, dest };
        let thrown = state.perform_action(thief, throw).await;
        thrown.map_err(|e| format!("{e:?}"))?;
        let lies = state.world.ground_item(target).map_err(|e| e.to_string())?;
        assert_eq!((lies.pos.x, lies.pos.y), (dest.x, dest.y));
        assert_eq!(state.world.litter_until(target), until);
    }
    Ok(())
}

/// Only whoever has it in view is told that it is gone.
#[tokio::test]
async fn who_does_not_see_it_is_not_told() -> Result<(), String> {
    let (mut state, mut rx, _, bob) = plaza().await?;
    let relic = lay(&mut state, "Relic", 0x0F5E, 1, 1)?;
    let due = drops(&mut state, relic, 1).await?;
    let (facet, to) = east(&state, 60);
    let away = GameCommand::Teleport {
        mobile: bob,
        facet,
        to,
    };
    run(&mut state, away)?;
    sent(&mut rx);
    runs_tick(&mut state, due).await;
    assert!(!state.world.contains(relic));
    let told = sent(&mut rx);
    assert_eq!((lost(&told, ANN, relic), lost(&told, BOB, relic)), (1, 0));
    Ok(())
}

/// A deed, or the bag it is in, stays, and is not asked about again at every tick.
#[tokio::test]
async fn a_document_left_on_the_ground_stays() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = plaza().await?;
    let bag = lay(&mut state, "Sack", 0x0E75, 1, 1)?;
    let deed = GameCommand::IssueDocument {
        issuer: ann,
        prefab: Some("deed".to_string()),
        name: "a deed".to_string(),
        subject: ann,
        beneficiary: bob,
        obligation_amount: 5,
        claim_label: "a debt".to_string(),
        placement: DocumentPlacement::Container { container: bag },
    };
    let deed = run(&mut state, deed)?.ok_or("a deed")?;
    let due = drops(&mut state, bag, 1).await?;
    runs_tick(&mut state, due).await;
    assert!(state.world.contains(bag) && state.world.contains(deed));
    assert_eq!(state.world.litter_until(bag), Some(due + LITTER_TICKS));

    // Without the deed the bag goes as any other.
    let taken = GameCommand::LiftItem {
        mobile: ann,
        item: deed,
        amount: None,
    };
    run(&mut state, taken)?;
    let (facet, pos) = east(&state, 1);
    let put = GameCommand::DropItem {
        mobile: ann,
        item: deed,
        target: DropTarget::Ground { facet, pos },
    };
    run(&mut state, put)?;
    runs_tick(&mut state, due + LITTER_TICKS).await;
    assert!(!state.world.contains(bag) && state.world.contains(deed));
    replays(&state)
}
