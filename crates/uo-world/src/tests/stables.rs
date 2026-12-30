//! Stables, pets' names and packs open to the party (RFC-0032 §5 to §7).

use super::portals::{ANN, BOB, both_below, expel, plaza, run, sent};
use super::rescue::{joins, lifts, picks, sends, to};
use super::*;
use crate::command::CommandRules;
use crate::npcs::{self, NpcRole, NpcSpawn, default_outfit};
use crate::replay::replay;
use crate::taming::MAX_FOLLOWERS;
use uo_protocol::RenameRequest;

const FEE: u16 = 2;

/// Ann with a pack horse she tamed and ten magic stones, Bob, and Hugo the stablemaster.
struct Yard {
    state: ShardState,
    rx: mpsc::Receiver<NetCommand>,
    ann: Serial,
    bob: Serial,
    horse: Serial,
    stones: Serial,
}

fn animal(state: &mut ShardState, name: &str, body: u16) -> Result<Serial, String> {
    let (facet, at) = state.config.spawn;
    let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: name.to_string(),
        key: Some(key_of(name)),
        body,
        hue: 0,
        facet,
        at,
        home: at,
        range: 0,
        temper: Temper::Calm,
        stats: None,
    });
    run(state, spawn)?.ok_or_else(|| name.to_string())
}

async fn yard() -> Result<Yard, String> {
    let (mut state, rx, ann, bob) = plaza().await?;
    let (facet, at) = state.config.spawn;
    state.config.npcs = vec![NpcSpawn {
        name: "Hugo the stablemaster".to_string(),
        key: RuleKey::of("hugo_the_stablemaster"),
        role: Some(NpcRole::Stablemaster),
        body: 0x0190,
        hue: 0x83EA,
        facet,
        home: Point3D::new(at.x, at.y + 2, at.z),
        range: 0,
        outfit: default_outfit(0x0190),
        sells: Vec::new(),
        buys: Vec::new(),
    }];
    for spawn in npcs::spawn_commands(&state.world, None, &state.config.npcs) {
        run(&mut state, spawn)?;
    }
    for mobile in [ann, bob] {
        state.ensure_backpack(mobile);
    }
    let horse = animal(&mut state, "a pack horse", 0x0123)?;
    let tame = GameCommand::Creature(CreatureCmd::Tame {
        tamer: ann,
        creature: horse,
    });
    run(&mut state, tame)?;
    let stone = GameCommand::DefineMagicStone {
        item_type: "MagicStone9".to_string(),
        name: "magic stone".to_string(),
        graphic: 0x1F19,
        hue: 0,
        weight: 1,
        grade: 9,
    };
    run(&mut state, stone)?;
    let (pack, _) = state.backpack_of(ann).ok_or("a backpack")?;
    let stones = GameCommand::SpawnItemIn {
        item_type: "MagicStone9".to_string(),
        container: pack,
        at: Point3D::new(60, 80, 0),
        amount: 10,
        hue: None,
    };
    let stones = run(&mut state, stones)?.ok_or("stones")?;
    Ok(Yard {
        state,
        rx,
        ann,
        bob,
        horse,
        stones,
    })
}

fn texts(packets: &[ServerPacket]) -> Vec<String> {
    let said = packets.iter().filter_map(|packet| match packet {
        ServerPacket::UnicodeMessage { text, .. } => Some(text.clone()),
        _ => None,
    });
    said.collect()
}

impl Yard {
    /// What Ann's client is sent when she says `text` by the stablemaster.
    async fn says(&mut self, text: &str) -> Vec<ServerPacket> {
        sent(&mut self.rx);
        self.state.hear(self.ann, text).await;
        to(ANN, &sent(&mut self.rx))
    }

    /// What the stablemaster answers when Ann says "stable" and picks `pet`.
    async fn stables(&mut self, pet: Serial) -> Result<String, String> {
        let asked = texts(&self.says("I would stable my horse").await);
        assert_eq!(asked, [ASKS]);
        picks(&mut self.state, ANN, pet).await;
        let answer = texts(&to(ANN, &sent(&mut self.rx)));
        answer.first().cloned().ok_or_else(|| "no answer".into())
    }

    fn stones_left(&self) -> Result<u16, String> {
        let stack = self.state.world.item_stack(self.stones);
        stack.map(|stack| stack.amount).map_err(|e| e.to_string())
    }
}

const ASKS: &str = "I keep an animal for 2 magic stones, however long. Which one wouldst thou \
                    like to stable here?";
const STABLED: &str =
    "Very well, thy pet is stabled. Thou mayst recover it by saying 'claim' to me.";

/// The issue's own story: a pack horse is named, loaded and unloaded, kept in the stable over a
/// restart and taken back.
#[tokio::test]
async fn a_pack_horse_waits_in_the_stable_over_a_restart() -> Result<(), String> {
    let mut yard = yard().await?;
    let (ann, horse) = (yard.ann, yard.horse);
    let (facet, at) = yard.state.config.spawn;
    let call = |name: &str| {
        ClientPacket::RenameRequest(RenameRequest {
            serial: horse,
            name: name.to_string(),
        })
    };
    sends(&mut yard.state, ANN, call("Biscuit")).await;
    let named = |state: &ShardState| state.world.entity_name(horse);
    assert_eq!(named(&yard.state).as_deref(), Some("Biscuit"));

    // Nothing is left in a stable in its pack.
    let pack = yard.state.pack_of(horse).ok_or("the horse's pack")?;
    let load = |container| GameCommand::DropItem {
        mobile: ann,
        item: yard.stones,
        target: uo_ecsr::DropTarget::Container {
            container,
            pos: None,
        },
    };
    let lift = GameCommand::LiftItem {
        mobile: ann,
        item: yard.stones,
        amount: None,
    };
    let (into, back) = (load(pack), {
        let (own, _) = yard.state.backpack_of(ann).ok_or("a backpack")?;
        load(own)
    });
    run(&mut yard.state, lift.clone())?;
    run(&mut yard.state, into)?;
    assert_eq!(yard.stables(horse).await?, "You need to unload your pet.");
    run(&mut yard.state, lift)?;
    run(&mut yard.state, back)?;

    assert_eq!(yard.stables(horse).await?, STABLED);
    assert_eq!(yard.stones_left()?, 10 - FEE);
    assert!(yard.state.world.stabled_by(horse).is_some());
    assert_eq!(yard.stables(horse).await?, "Bring it here first.");
    assert_eq!(yard.stones_left()?, 10 - FEE, "nobody pays twice");
    yard.state.run_tick(0.05).await;

    // The log rebuilds the same world.
    let db = yard.state.db.as_ref().ok_or("a database")?;
    let source = db.load_replay().map_err(|e| e.to_string())?;
    let rules = CommandRules {
        terrain: None,
        spawn: yard.state.config.spawn,
        tick: 0,
        content: crate::Content::test_embedded(),
    };
    let (report, world) = replay(&source.ok_or("a checkpoint")?, rules)?;
    assert_eq!(report.divergence, None, "{report}");
    assert_eq!(world.snapshot(), yard.state.world.snapshot());

    // The shard stops and comes back.
    let mut db = yard.state.db.take().ok_or("a database")?;
    let recovery = db.load_recovery().map_err(|e| e.to_string())?;
    let (world, tick) =
        build_world(Some(&mut db), recovery.as_ref(), None).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel(65_536);
    let config = yard.state.config.clone();
    let mut state = ShardState::new(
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
    run(&mut state, GameCommand::LogIn { mobile: ann })?;
    state.sessions.entry(ANN).or_default().account = Some(ANN.0);
    state.session_to_serial.insert(ANN, ann);
    state.serial_to_session.insert(ann, ANN);
    (yard.state, yard.rx) = (state, rx);
    assert!(!yard.state.world.grid().contains(horse), "still in there");

    let step = GameCommand::Teleport {
        mobile: ann,
        facet,
        to: Point3D::new(at.x + 1, at.y, at.z),
    };
    run(&mut yard.state, step)?;
    let shown = yard.says("claim").await;
    assert_eq!(texts(&shown), ["Here you go... and good day to you!"]);
    assert!(
        shown
            .iter()
            .any(|packet| matches!(packet, ServerPacket::MobileIncoming { serial, .. } if *serial == horse)),
        "Ann sees it come out"
    );
    let it = yard.state.world.mobile_snapshot(horse);
    let it = it.map_err(|e| e.to_string())?;
    assert_eq!((it.name.as_str(), it.pos.x), ("Biscuit", at.x + 1));
    assert_eq!(yard.stones_left()?, 10 - FEE, "claiming is free");
    let none = texts(&yard.says("claim").await);
    assert_eq!(
        none,
        ["But I have no animals stabled with me at the moment!"]
    );
    Ok(())
}

/// Its last order was to follow her, and it is a step from where she stands: it stays in the
/// stable all the same when she walks into the Labyrinth and when the floor casts her out, and
/// she no longer sees it.
#[tokio::test]
async fn a_stabled_pet_does_not_go_down_with_its_master() -> Result<(), String> {
    let mut yard = yard().await?;
    let (ann, horse) = (yard.ann, yard.horse);
    let state = &yard.state;
    assert!(state.visible_to(ANN, horse).is_some(), "it stands by her");
    assert_eq!(yard.stables(horse).await?, STABLED);
    let state = &mut yard.state;
    assert!(state.visible_to(ANN, horse).is_none(), "in the stable");
    let kept = state.world.entity_placement(horse);
    let from = state.world.entity_placement(ann).ok_or("Ann's place")?;
    both_below(state, ann, yard.bob)?;
    state.bring_pets(ann, from).await;
    assert_eq!(state.world.entity_placement(horse), kept);
    expel(state).await?;
    assert_eq!(state.world.entity_placement(horse), kept);
    assert!(state.world.stabled_by(horse).is_some());
    Ok(())
}

/// By word or from the menu, the stablemaster names its fee as it asks for the animal, and
/// whoever puts the cursor away pays nothing (#651).
#[tokio::test]
async fn a_stablemaster_names_its_fee_before_it_takes_it() -> Result<(), String> {
    let mut yard = yard().await?;
    let (facet, at) = yard.state.config.spawn;
    let near = yard.state.world.mobiles_in_range(facet, at, 4);
    let hugo = near
        .into_iter()
        .find(|&who| yard.state.world.entity_name(who).as_deref() == Some("Hugo the stablemaster"));
    let hugo = hugo.ok_or("Hugo")?;
    for by_word in [true, false] {
        let heard = if by_word {
            yard.says("stable").await
        } else {
            let stable = crate::context_menu::Act::Stable.index();
            sent(&mut yard.rx);
            yard.state.handle_menu_pick(ANN, hugo, stable).await;
            to(ANN, &sent(&mut yard.rx))
        };
        assert_eq!(texts(&heard), [ASKS]);
        assert!(
            yard.state.targets.contains_key(&ANN),
            "a cursor to pick with"
        );
        // Escape.
        let put_away = ClientPacket::TargetResponse {
            cursor_type: uo_protocol::TARGET_OBJECT,
            cursor: yard.state.next_cursor,
            flags: 0,
            serial: Serial::ZERO,
            x: 0xFFFF,
            y: 0xFFFF,
            z: 0,
            graphic: 0,
        };
        sends(&mut yard.state, ANN, put_away).await;
        assert!(!yard.state.targets.contains_key(&ANN), "put away");
        assert_eq!(yard.stones_left()?, 10, "by word: {by_word}");
        assert_eq!(yard.state.world.stabled_by(yard.horse), None);
    }
    Ok(())
}

#[tokio::test]
async fn a_stablemaster_keeps_only_ones_own_living_animals_and_only_so_many() -> Result<(), String>
{
    let mut yard = yard().await?;
    let (ann, bob, horse) = (yard.ann, yard.bob, yard.horse);
    let price = "I keep an animal for 2 magic stones, however long. Say \"stable\" to leave one \
                 and \"claim\" to take thine back.";
    assert_eq!(texts(&yard.says("How much to stable it?").await), [price]);
    assert!(yard.says("a constable").await.is_empty());

    let rabbit = animal(&mut yard.state, "a rabbit", 0x00CD)?;
    let no_inn = "HA HA HA! Sorry, I am not an inn.";
    assert_eq!(yard.stables(bob).await?, no_inn);
    assert_eq!(yard.stables(rabbit).await?, "You can't stable that!");
    let tame = |tamer, creature| GameCommand::Creature(CreatureCmd::Tame { tamer, creature });
    run(&mut yard.state, tame(bob, rabbit))?;
    assert_eq!(yard.stables(rabbit).await?, "You do not own that pet!");
    let fight = |target| {
        GameCommand::Combat(CombatCmd::Attack {
            mobile: horse,
            target,
        })
    };
    run(&mut yard.state, fight(Some(rabbit)))?;
    let busy = "I'm sorry. Your pet seems to be busy.";
    assert_eq!(yard.stables(horse).await?, busy);
    run(&mut yard.state, fight(None))?;
    assert_eq!(yard.stones_left()?, 10, "and none of it cost anything");

    // Someone who never learned the animal skills has two stalls.
    let mut herd = Vec::new();
    for _ in 0..3 {
        let llama = animal(&mut yard.state, "a pack llama", 0x0124)?;
        run(&mut yard.state, tame(ann, llama))?;
        herd.push(llama);
    }
    assert_eq!(yard.stables(herd[0]).await?, STABLED);
    assert_eq!(yard.stables(herd[1]).await?, STABLED);
    let full = "You have too many pets in the stables!";
    assert_eq!(yard.stables(herd[2]).await?, full);

    // What is in a stable follows nobody, so she can lead others meanwhile, and then not all.
    while yard.state.world.followers_of(ann).len() < MAX_FOLLOWERS - 1 {
        let hen = animal(&mut yard.state, "a chicken", 0x00D0)?;
        run(&mut yard.state, tame(ann, hen))?;
    }
    let other = texts(&yard.says("claim Dusk").await);
    assert_eq!(other, ["I keep no animal of thine by that name."]);
    let claimed = texts(&yard.says("Claim pack llama").await);
    assert_eq!(
        claimed,
        [
            "a pack llama remained in the stables because you have too many followers.",
            "Here you go... and good day to you!"
        ]
    );
    assert_eq!(yard.state.world.stabled_pets_of(ann), [herd[1]]);
    Ok(())
}

/// Ann left her horse with Hugo and asks Greta, across the plaza, for it.
#[tokio::test]
async fn a_pet_is_claimed_only_where_it_was_left() -> Result<(), String> {
    let mut yard = yard().await?;
    let (ann, horse) = (yard.ann, yard.horse);
    let (facet, at) = yard.state.config.spawn;
    let mut greta = yard.state.config.npcs[0].clone();
    greta.name = "Greta the stablemaster".to_string();
    greta.home = Point3D::new(at.x + 20, at.y, at.z);
    yard.state.config.npcs.push(greta);
    for spawn in npcs::spawn_commands(&yard.state.world, None, &yard.state.config.npcs) {
        run(&mut yard.state, spawn)?;
    }
    let walk = |yard: &mut Yard, x| {
        let to = Point3D::new(x, at.y, at.z);
        let mobile = ann;
        run(&mut yard.state, GameCommand::Teleport { mobile, facet, to }).map(|_| ())
    };
    assert_eq!(yard.stables(horse).await?, STABLED);

    walk(&mut yard, at.x + 20)?;
    let whereabouts = "a pack horse is with Hugo the stablemaster. Claim it there.";
    assert_eq!(texts(&yard.says("claim").await), [whereabouts]);
    assert_eq!(texts(&yard.says("claim pack horse").await), [whereabouts]);
    let other = "I keep no animal of thine by that name.";
    assert_eq!(texts(&yard.says("claim Dusk").await), [other]);
    assert_eq!(texts(&yard.says("vou buscar água").await), [other]);
    for hers in [
        "quero buscar meus animais",
        "buscar a pack horse",
        "Buscar!",
    ] {
        assert_eq!(texts(&yard.says(hers).await), [whereabouts], "{hers}");
    }
    assert!(yard.state.world.stabled_by(horse).is_some());

    // What she leaves with Greta comes back there, and Hugo still has the horse.
    let llama = animal(&mut yard.state, "a pack llama", 0x0124)?;
    let tame = GameCommand::Creature(CreatureCmd::Tame {
        tamer: ann,
        creature: llama,
    });
    run(&mut yard.state, tame)?;
    run(
        &mut yard.state,
        GameCommand::Teleport {
            mobile: llama,
            facet,
            to: Point3D::new(at.x + 20, at.y, at.z),
        },
    )?;
    assert_eq!(yard.stables(llama).await?, STABLED);
    let here = "Here you go... and good day to you!";
    assert_eq!(texts(&yard.says("claim").await), [whereabouts, here]);
    assert_eq!(yard.state.world.stabled_pets_of(ann), [horse]);
    walk(&mut yard, at.x)?;
    assert_eq!(texts(&yard.says("claim").await), [here]);
    assert!(yard.state.world.stabled_pets_of(ann).is_empty());
    Ok(())
}

/// Hugo is renamed in the shard's config while he has Ann's horse: he keeps his place in the
/// world, but serves nobody, so whoever does gives it back.
#[tokio::test]
async fn a_pet_left_in_a_stable_that_closed_is_given_back_at_another() -> Result<(), String> {
    let mut yard = yard().await?;
    let (ann, horse) = (yard.ann, yard.horse);
    assert_eq!(yard.stables(horse).await?, STABLED);
    yard.state.config.npcs[0].name = "Otto the stablemaster".to_string();
    for spawn in npcs::spawn_commands(&yard.state.world, None, &yard.state.config.npcs) {
        run(&mut yard.state, spawn)?;
    }
    let here = "Here you go... and good day to you!";
    assert_eq!(texts(&yard.says("claim").await), [here]);
    assert_eq!(yard.state.world.followers_of(ann), [horse]);
    Ok(())
}

/// Only its master names a pet, by a few letters; whoever sees it is sent the new name, and only
/// its master's health bar can be typed in.
#[tokio::test]
async fn a_pet_is_named_by_its_master_and_everyone_sees_it() -> Result<(), String> {
    let mut yard = yard().await?;
    let horse = yard.horse;
    let call = |name: &str| {
        ClientPacket::RenameRequest(RenameRequest {
            serial: horse,
            name: name.to_string(),
        })
    };
    let name = |state: &ShardState| state.world.entity_name(horse).unwrap_or_default();
    sends(&mut yard.state, BOB, call("Mine")).await;
    assert_eq!(name(&yard.state), "a pack horse");
    sent(&mut yard.rx);

    let status = |session, packets: &[(SessionId, ServerPacket)]| {
        to(session, packets).iter().find_map(|packet| match packet {
            ServerPacket::MobileStatus {
                serial,
                name,
                can_rename,
                ..
            } if *serial == horse => Some((name.clone(), *can_rename)),
            _ => None,
        })
    };
    sends(&mut yard.state, ANN, call("Bis cuit 9")).await;
    let packets = sent(&mut yard.rx);
    let refused = "That name is unacceptable: a pet's is 1 to 16 letters.";
    assert_eq!(texts(&to(ANN, &packets)), [refused]);
    let old = Some(("a pack horse".to_string(), true));
    assert_eq!(status(ANN, &packets), old, "her bar shows the old name");

    sends(&mut yard.state, ANN, call(" Biscuit ")).await;
    let packets = sent(&mut yard.rx);
    let told = "Pet a pack horse renamed to Biscuit.";
    assert_eq!(texts(&to(ANN, &packets)), [told]);
    let named = |mine| Some(("Biscuit".to_string(), mine));
    assert_eq!(status(ANN, &packets), named(true));
    assert_eq!(status(BOB, &packets), named(false));

    // It answers to it.
    let ann = yard.ann;
    assert_eq!(yard.state.pets_hearing(ann, Some("biscuit")), [horse]);
    let (facet, at) = yard.state.config.spawn;
    let away = GameCommand::Teleport {
        mobile: ann,
        facet,
        to: Point3D::new(at.x + 13, at.y, at.z),
    };
    run(&mut yard.state, away)?;
    sends(&mut yard.state, ANN, call("Far")).await;
    assert_eq!(name(&yard.state), "Biscuit", "too far to be heard");
    Ok(())
}

#[tokio::test]
async fn a_pack_is_open_to_its_masters_party() -> Result<(), String> {
    let mut yard = yard().await?;
    let (ann, bob, horse) = (yard.ann, yard.bob, yard.horse);
    let pack = yard.state.pack_of(horse).ok_or("a pack")?;
    let bread = trade::put_in(&mut yard.state, pack, "Bread", 0x103B, 9)?;
    let holds = |state: &ShardState| state.world.held_item(bob).is_some();

    lifts(&mut yard.state, BOB, bread).await;
    assert!(!holds(&yard.state), "Bob is nobody to the horse");
    joins(&mut yard.state, ann, BOB, bob).await;
    sent(&mut yard.rx);
    yard.state.handle_double_click(BOB, horse, false).await;
    let opened = to(BOB, &sent(&mut yard.rx));
    assert!(opened.iter().any(
        |packet| matches!(packet, ServerPacket::OpenContainer { serial, .. } if *serial == pack)
    ));
    lifts(&mut yard.state, BOB, bread).await;
    assert!(holds(&yard.state), "one of the party helps himself");
    assert!(!yard.state.law.is_criminal(bob, yard.state.tick));
    run(&mut yard.state, GameCommand::ReturnHeldItem { mobile: bob })?;

    let leave = ClientPacket::Party(PartyRequest::Remove(bob));
    sends(&mut yard.state, BOB, leave).await;
    lifts(&mut yard.state, BOB, bread).await;
    assert!(!holds(&yard.state), "and no longer once he leaves it");
    Ok(())
}
