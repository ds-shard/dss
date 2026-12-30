//! "Pegar tudo" on a corpse or a container (`take_all.rs`).

use super::context_menu::{ANN, BOB, Shard, beast, lies, named, picks, plaza, reads, stands};
use super::context_menu::{texts, told};
use super::law::{PLAZA, spawn_player};
use super::portals::{run, sent};
use super::*;
use crate::loot::{GOLD, gold_coin};
use crate::take_all::BEAT;
use crate::weight;
use uo_protocol::PartyRequest;

const ALL: &str = "Pegar tudo";

/// The types these tests use besides those of the plaza, by name and weight.
const TYPES: [(&str, &str, u16); 3] = [
    ("Feather", "a feather", 1),
    ("Anvil", "an anvil", 300),
    ("Statue", "a statue", 600),
];

/// Ann on the plaza, strong enough for anything, with a chest beside her.
async fn by_a_chest() -> Result<(Shard, Serial), String> {
    let (mut state, rx, ann) = plaza().await?;
    let define = |item_type: &str, name: &str, graphic, weight| GameCommand::DefineItemType {
        item_type: item_type.to_string(),
        name: name.to_string(),
        graphic,
        hue: 0,
        weight,
    };
    for (item_type, name, weight) in TYPES {
        run(&mut state, define(item_type, name, 0x1BD1, weight))?;
    }
    let gold = gold_coin();
    run(&mut state, define(GOLD, &gold.name, gold.graphic, 0))?;
    strong(&mut state, ann, 1_000)?;
    let chest = lies(&mut state, "Chest", 1)?;
    Ok(((state, rx, ann), chest))
}

fn strong(state: &mut ShardState, who: Serial, strength: u16) -> Result<(), String> {
    let stats = state.world.stats_of(who).map_err(|e| e.to_string())?;
    let mut stats = stats.ok_or("stats")?;
    stats.str_val = strength;
    let set = state.world.set_stats(who, stats);
    set.map_err(|e| e.to_string())
}

fn put(
    state: &mut ShardState,
    container: Serial,
    item_type: &str,
    amount: u16,
) -> Result<Serial, String> {
    let item = GameCommand::SpawnItemIn {
        item_type: item_type.to_string(),
        container,
        at: Point3D::new(40, 40, 0),
        amount,
        hue: None,
    };
    run(state, item)?.ok_or_else(|| item_type.to_string())
}

fn inside(state: &ShardState, container: Serial) -> Vec<Serial> {
    state
        .world
        .items_in_container(container)
        .unwrap_or_default()
}

/// Lets `ticks` go by, and says what Ann was told meanwhile.
async fn wait(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    ticks: u64,
) -> Vec<String> {
    let mut packets = Vec::new();
    for _ in 0..ticks {
        state.run_tick(0.05).await;
        packets.extend(told(rx));
    }
    texts(&packets).into_iter().map(str::to_string).collect()
}

async fn offered(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    of: Serial,
) -> Result<bool, String> {
    Ok(reads(state, rx, of).await?.contains(&ALL.to_string()))
}

/// As if `chest` were what `owner` left behind when it fell.
fn as_the_corpse_of(state: &mut ShardState, owner: Serial, chest: Serial) {
    let tick = state.tick;
    state.law.corpse_fell(&state.world, owner, chest, tick);
}

/// The first comes at once and each other after a beat, however often it is asked for.
#[tokio::test]
async fn it_takes_as_long_as_there_are_items() -> Result<(), String> {
    let ((mut state, mut rx, ann), chest) = by_a_chest().await?;
    let pack = state.worn_backpack(ann).ok_or("a pack")?;
    let before = inside(&state, pack).len();
    for _ in 0..3 {
        put(&mut state, chest, "Lute", 1)?;
    }
    let says = reads(&mut state, &mut rx, chest).await?;
    assert_eq!(says[..2], ["Abrir", ALL]);
    let taken = |state: &ShardState| inside(state, pack).len() - before;
    picks(&mut state, &mut rx, chest, ALL).await?;
    assert_eq!(taken(&state), 1);
    for _ in 1..BEAT {
        state.run_tick(0.05).await;
        picks(&mut state, &mut rx, chest, ALL).await?;
        assert_eq!(taken(&state), 1, "to ask again hurries nothing");
    }
    wait(&mut state, &mut rx, 2).await;
    assert_eq!(taken(&state), 2);
    let said = wait(&mut state, &mut rx, BEAT).await;
    assert_eq!(taken(&state), 3);
    assert_eq!(said, Vec::<String>::new(), "nothing stayed");
    assert_eq!(state.world.held_item(ann), None);
    assert!(!offered(&mut state, &mut rx, chest).await?, "it is empty");
    Ok(())
}

#[tokio::test]
async fn an_empty_container_offers_nothing() -> Result<(), String> {
    let ((mut state, mut rx, _), chest) = by_a_chest().await?;
    assert!(!offered(&mut state, &mut rx, chest).await?);
    // Nor does one too far off to be looked into, whatever it holds.
    put(&mut state, chest, "Lute", 1)?;
    assert!(offered(&mut state, &mut rx, chest).await?);
    let far = lies(&mut state, "Chest", 6)?;
    put(&mut state, far, "Lute", 1)?;
    assert!(!offered(&mut state, &mut rx, far).await?);
    Ok(())
}

/// What finds no room stays, what is light enough goes, and it is all told in one line.
#[tokio::test]
async fn a_full_backpack_leaves_the_rest() -> Result<(), String> {
    let ((mut state, mut rx, ann), chest) = by_a_chest().await?;
    let pack = state.worn_backpack(ann).ok_or("a pack")?;
    put(&mut state, pack, "Anvil", 1)?;
    let room = weight::BACKPACK_MAX_WEIGHT - weight::contents_weight(&state.world, pack);
    let filler = u16::try_from(room - 1).map_err(|e| e.to_string())?;
    put(&mut state, pack, "Feather", filler)?;
    let anvil = put(&mut state, chest, "Anvil", 1)?;
    let feather = put(&mut state, chest, "Feather", 1)?;
    let feathers = put(&mut state, chest, "Feather", 2)?;
    let mut said = texts(&picks(&mut state, &mut rx, chest, ALL).await?)
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>();
    said.extend(wait(&mut state, &mut rx, 3 * BEAT).await);
    let line = "Ficou para trás. Não cabe na mochila: an anvil e a feather (2).";
    assert_eq!(said, [line]);
    assert_eq!(inside(&state, chest), [anvil, feathers]);
    assert!(inside(&state, pack).contains(&feather));
    let full = weight::contents_weight(&state.world, pack);
    assert_eq!(full, weight::BACKPACK_MAX_WEIGHT);
    Ok(())
}

/// It never loads a player until each step costs it stamina, though one item may.
#[tokio::test]
async fn too_much_weight_is_left_to_the_player() -> Result<(), String> {
    let ((mut state, mut rx, ann), chest) = by_a_chest().await?;
    strong(&mut state, ann, 50)?;
    let pack = state.worn_backpack(ann).ok_or("a pack")?;
    let anvil = put(&mut state, chest, "Anvil", 1)?;
    let statue = put(&mut state, chest, "Statue", 1)?;
    let lute = put(&mut state, chest, "Lute", 1)?;
    let packets = picks(&mut state, &mut rx, chest, ALL).await?;
    let line = "Ficou para trás. Não cabe na mochila: a statue. Pesa demais para você: an anvil.";
    assert_eq!(texts(&packets), [line]);
    assert_eq!(inside(&state, chest), [anvil, statue]);
    assert!(inside(&state, pack).contains(&lute));

    state.open_container(ANN, chest).await;
    picks(&mut state, &mut rx, anvil, "Pegar").await?;
    assert!(inside(&state, pack).contains(&anvil), "she may still");
    Ok(())
}

#[tokio::test]
async fn gold_joins_the_pile_in_the_backpack() -> Result<(), String> {
    let ((mut state, mut rx, ann), chest) = by_a_chest().await?;
    let pack = state.worn_backpack(ann).ok_or("a pack")?;
    let pile = put(&mut state, pack, GOLD, 50)?;
    let before = inside(&state, pack).len();
    for amount in [100, 7] {
        put(&mut state, chest, GOLD, amount)?;
    }
    picks(&mut state, &mut rx, chest, ALL).await?;
    wait(&mut state, &mut rx, 2 * BEAT).await;
    let coins = state.world.item_stack(pile).map(|pile| pile.amount);
    assert_eq!(coins.ok(), Some(157));
    assert_eq!(inside(&state, pack).len(), before);
    assert_eq!(inside(&state, chest), []);
    Ok(())
}

/// It leads nobody into a crime: not until she is at war, and not once she is at peace again.
#[tokio::test]
async fn an_innocents_corpse_is_robbed_only_in_war() -> Result<(), String> {
    let ((mut state, mut rx, ann), chest) = by_a_chest().await?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    as_the_corpse_of(&mut state, bob, chest);
    for _ in 0..3 {
        put(&mut state, chest, "Lute", 1)?;
    }
    assert!(!offered(&mut state, &mut rx, chest).await?);
    // Nor does a menu drawn before he fell.
    let index = crate::context_menu::Act::TakeAll.index();
    state.handle_menu_pick(ANN, chest, index).await;
    assert_eq!(texts(&told(&mut rx)), ["Agora não dá para fazer isso."]);
    assert_eq!(inside(&state, chest).len(), 3);
    assert!(!state.law.is_criminal(ann, state.tick));

    state.handle_war_mode(ANN, true).await;
    picks(&mut state, &mut rx, chest, ALL).await?;
    assert_eq!(inside(&state, chest).len(), 2);
    assert!(state.law.is_criminal(ann, state.tick));
    state.handle_war_mode(ANN, false).await;
    let said = wait(&mut state, &mut rx, 3 * BEAT).await;
    let line = "Ficou para trás. Seria crime pegar: a lute (2).".to_string();
    assert_eq!(
        said.iter().filter(|said| **said == line).count(),
        1,
        "{said:?}"
    );
    assert_eq!(inside(&state, chest).len(), 2);
    Ok(())
}

/// Whoever lets its party loot it is looted by it, for as long as it does.
#[tokio::test]
async fn a_corpse_is_shared_with_the_party() -> Result<(), String> {
    let ((mut state, mut rx, ann), chest) = by_a_chest().await?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    picks(&mut state, &mut rx, bob, "Convidar para o grupo").await?;
    state
        .handle_party_request(BOB, PartyRequest::Accept(ann))
        .await;
    assert!(state.parties.together(ann, bob));
    as_the_corpse_of(&mut state, bob, chest);
    for _ in 0..3 {
        put(&mut state, chest, "Lute", 1)?;
    }
    assert!(!offered(&mut state, &mut rx, chest).await?, "he said no");
    state
        .handle_party_request(BOB, PartyRequest::CanLoot(true))
        .await;
    picks(&mut state, &mut rx, chest, ALL).await?;
    wait(&mut state, &mut rx, BEAT + 1).await;
    assert_eq!(inside(&state, chest).len(), 1);
    state
        .handle_party_request(BOB, PartyRequest::CanLoot(false))
        .await;
    let said = wait(&mut state, &mut rx, BEAT).await;
    let line = "Ficou para trás. Seria crime pegar: a lute.".to_string();
    assert!(said.contains(&line), "{said:?}");
    assert_eq!(inside(&state, chest).len(), 1);
    assert!(!state.law.is_criminal(ann, state.tick));
    Ok(())
}

/// What somebody else took is theirs, and it is no news that it did not stay.
#[tokio::test]
async fn what_another_takes_meanwhile_is_not_missed() -> Result<(), String> {
    let ((mut state, mut rx, ann), chest) = by_a_chest().await?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    let pack = state.worn_backpack(ann).ok_or("a pack")?;
    let mut lutes = Vec::new();
    for _ in 0..3 {
        lutes.push(put(&mut state, chest, "Lute", 1)?);
    }
    picks(&mut state, &mut rx, chest, ALL).await?;
    let left = inside(&state, chest);
    let &[his, hers] = left.as_slice() else {
        return Err(format!("two left, not {left:?}"));
    };
    state.lift(BOB, his, 1).await;
    // What is put in after she chose is not hers to have.
    let later = put(&mut state, chest, "Lute", 1)?;
    // One item a beat: the one that is gone costs her none.
    let said = wait(&mut state, &mut rx, BEAT + 1).await;
    assert!(inside(&state, pack).contains(&hers));
    assert_eq!(state.world.held_item(bob), Some(his));
    wait(&mut state, &mut rx, 2 * BEAT).await;
    assert_eq!(inside(&state, chest), [later]);
    assert_eq!(said, Vec::<String>::new());
    Ok(())
}

/// She stops where she can reach no more, waits while her hand is busy, and stops when she falls.
#[tokio::test]
async fn it_goes_on_only_while_she_can() -> Result<(), String> {
    let ((mut state, mut rx, ann), chest) = by_a_chest().await?;
    for _ in 0..6 {
        put(&mut state, chest, "Lute", 1)?;
    }
    let bread = lies(&mut state, "Bread", 0)?;
    state.lift(ANN, bread, 1).await;
    let refused = picks(&mut state, &mut rx, chest, ALL).await?;
    assert_eq!(texts(&refused), ["Você já está segurando alguma coisa."]);
    state
        .drop_held(ANN, bread, Point3D::new(0, 0, 0), ann)
        .await;
    assert_eq!(state.world.held_item(ann), None);

    picks(&mut state, &mut rx, chest, ALL).await?;
    state.lift(ANN, bread, 1).await;
    wait(&mut state, &mut rx, 3 * BEAT).await;
    assert_eq!(inside(&state, chest).len(), 5);
    assert_eq!(state.world.held_item(ann), Some(bread));
    state
        .drop_held(ANN, bread, Point3D::new(0, 0, 0), ann)
        .await;
    wait(&mut state, &mut rx, BEAT + 1).await;
    assert!(inside(&state, chest).len() < 5);

    let left = inside(&state, chest).len();
    stands(&mut state, ann, 5)?;
    let said = wait(&mut state, &mut rx, 3 * BEAT).await;
    let away = |said: &&String| said.contains("Está fora do seu alcance: a lute (");
    assert_eq!(said.iter().filter(away).count(), 1, "{said:?}");
    stands(&mut state, ann, 0)?;
    wait(&mut state, &mut rx, 3 * BEAT).await;
    assert_eq!(inside(&state, chest).len(), left);

    picks(&mut state, &mut rx, chest, ALL).await?;
    let wolf = beast(&mut state, "wolf", "a wolf", 0x00E1, 1)?;
    let blow = GameCommand::Combat(CombatCmd::Strike {
        attacker: wolf,
        defender: ann,
        damage: 10_000,
    });
    run(&mut state, blow)?;
    assert!(state.world.downed(ann).is_some());
    wait(&mut state, &mut rx, 2 * BEAT).await;
    assert_eq!(inside(&state, chest).len(), left - 1);
    Ok(())
}

/// What lies in a trade window changes hands with the trade and no other way, whoever offers it.
#[tokio::test]
async fn it_is_not_offered_in_a_trade() -> Result<(), String> {
    let ((mut state, mut rx, ann), _) = by_a_chest().await?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    let nowhere = Point3D::new(0, 0, 0);
    let mut bags = Vec::new();
    for (session, giver, other) in [(BOB, bob, ann), (ANN, ann, bob)] {
        let pack = state.worn_backpack(giver).ok_or("a pack")?;
        let bag = put(&mut state, pack, "Chest", 1)?;
        put(&mut state, bag, "Lute", 1)?;
        state.lift(session, bag, 1).await;
        state.drop_held(session, bag, nowhere, other).await;
        assert!(state.in_trade(bag).is_some());
        bags.push(bag);
    }
    for bag in bags {
        let says = reads(&mut state, &mut rx, bag).await?;
        assert!(says.contains(&"Examinar".to_string()), "{says:?}");
        assert!(!says.iter().any(|act| act.contains(ALL)), "{says:?}");
    }
    Ok(())
}

/// What is in her hand is put down before anything is judged: it does not weigh on the rest.
#[tokio::test]
async fn a_heavy_hand_only_makes_it_wait() -> Result<(), String> {
    let ((mut state, mut rx, ann), chest) = by_a_chest().await?;
    strong(&mut state, ann, 50)?;
    for _ in 0..3 {
        put(&mut state, chest, "Lute", 1)?;
    }
    let anvil = lies(&mut state, "Anvil", 0)?;
    picks(&mut state, &mut rx, chest, ALL).await?;
    state.lift(ANN, anvil, 1).await;
    assert_eq!(state.world.held_item(ann), Some(anvil));
    let said = wait(&mut state, &mut rx, 3 * BEAT).await;
    assert_eq!(said, Vec::<String>::new());
    assert_eq!(inside(&state, chest).len(), 2);

    state.drop_held(ANN, anvil, PLAZA, Serial::MINUS_ONE).await;
    assert_eq!(state.world.held_item(ann), None);
    let said = wait(&mut state, &mut rx, 3 * BEAT).await;
    assert_eq!(said, Vec::<String>::new());
    assert_eq!(inside(&state, chest), []);
    Ok(())
}

/// Once she carries the container itself, all that was in it is hers where it is.
#[tokio::test]
async fn a_container_she_takes_is_emptied_no_more() -> Result<(), String> {
    for strength in [50, 1_000] {
        let ((mut state, mut rx, ann), chest) = by_a_chest().await?;
        strong(&mut state, ann, strength)?;
        let pack = state.worn_backpack(ann).ok_or("a pack")?;
        // The first is too heavy for the weaker of the two.
        put(&mut state, chest, "Anvil", 1)?;
        for _ in 0..3 {
            put(&mut state, chest, "Lute", 1)?;
        }
        picks(&mut state, &mut rx, chest, ALL).await?;
        let left = inside(&state, chest);
        assert_eq!(left.len(), 3);
        picks(&mut state, &mut rx, chest, "Pegar").await?;
        assert!(inside(&state, pack).contains(&chest));
        let said = wait(&mut state, &mut rx, 4 * BEAT).await;
        assert_eq!(said, Vec::<String>::new(), "with strength {strength}");
        assert_eq!(inside(&state, chest), left, "with strength {strength}");
    }
    Ok(())
}

/// Nothing that is hers already, nor what a vendor sells; a corpse from afar says how near to come.
#[tokio::test]
async fn it_is_offered_on_what_is_there_to_be_emptied() -> Result<(), String> {
    let ((mut state, mut rx, ann), _) = by_a_chest().await?;
    let pack = state.worn_backpack(ann).ok_or("a pack")?;
    let bag = put(&mut state, pack, "Chest", 1)?;
    put(&mut state, bag, "Lute", 1)?;
    state.open_container(ANN, pack).await;
    assert!(!offered(&mut state, &mut rx, pack).await?);
    assert!(!offered(&mut state, &mut rx, bag).await?);

    let banker = named(&state, "Ada the banker")?;
    picks(&mut state, &mut rx, banker, "Abrir o banco").await?;
    let bank = state.bank_box_of(ann).ok_or("a bank box")?;
    let kept = put(&mut state, bank, "Chest", 1)?;
    put(&mut state, kept, "Lute", 1)?;
    state.open_container(ANN, bank).await;
    assert!(!reads(&mut state, &mut rx, kept).await?.is_empty());
    assert!(!offered(&mut state, &mut rx, bank).await?);
    assert!(!offered(&mut state, &mut rx, kept).await?);

    let vendor = named(&state, "Bram the baker")?;
    let goods = state.pack_of(vendor).ok_or("the vendor's pack")?;
    put(&mut state, goods, "Bread", 1)?;
    let says = reads(&mut state, &mut rx, goods).await?;
    assert_eq!(says, ["(Abrir)", "Examinar"]);

    // The load of an animal of hers is not on her back.
    let horse = beast(&mut state, "pack_horse", "a pack horse", 0x0123, 1)?;
    let tame = GameCommand::Creature(CreatureCmd::Tame {
        tamer: ann,
        creature: horse,
    });
    run(&mut state, tame)?;
    let load = state.pack_of(horse).ok_or("its pack")?;
    let carried = put(&mut state, load, "Lute", 1)?;
    picks(&mut state, &mut rx, load, ALL).await?;
    assert!(inside(&state, pack).contains(&carried));

    let cow = beast(&mut state, "cow", "a cow", 0x00D8, 6)?;
    let corpse = state.world.kill(cow).map_err(|e| e.to_string())?;
    let says = reads(&mut state, &mut rx, corpse).await?;
    assert!(says.contains(&format!("({ALL})")), "{says:?}");
    stands(&mut state, ann, 5)?;
    assert!(!offered(&mut state, &mut rx, corpse).await?, "it is bare");
    let lute = put(&mut state, corpse, "Lute", 1)?;
    sent(&mut rx);
    picks(&mut state, &mut rx, corpse, ALL).await?;
    assert!(inside(&state, pack).contains(&lute));
    Ok(())
}
