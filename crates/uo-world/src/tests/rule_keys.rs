//! A name is only text (RFC-0053): a saved world whose names all change, or that comes from before
//! the rule keys, opens and plays as it would have, and what it logs replays.

use super::floor1::{replays, slay_one};
use super::portals::{ANN, BOB, run, sent};
use super::*;
use crate::floor1::{FLOOR1_HOME, MAGIC_STONE};
use crate::rift::GUARDIAN;
use crate::{npcs, plaza::play_rafdonia_plaza};
use uo_ecsr::{Name, PortalKind, Said, Stance, TaleKind, WorldSnapshot};

/// Enough ticks for a floor to fill, for everyone missing from a post to come and for the
/// townsfolk to join their towns.
const SETTLED: usize = 240;
/// Where the skeletons live, far from the plaza.
const CRYPT: Point3D = Point3D::new(1700, 1800, 0);
/// The bottles Ann has, all called "a bottle", each with its type, its graphic when the shard has
/// no such type of its own, the poison there is in her once she drank it after the others. Her
/// soul power is full, so she is told to keep the magic water.
const BOTTLES: [(&str, u16, Option<u8>); 5] = [
    ("LesserPoisonPotion", 0x0F0A, Some(0)),
    ("PoisonPotion", 0x0F0A, Some(1)),
    ("DeadlyPoisonPotion", 0x0F0A, Some(3)),
    ("MagicWater", 0, Some(3)),
    ("MiasmaAntidote", 0, Some(3)),
];

/// What is done to a saved world before it opens again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    /// Nothing.
    None,
    /// The rules call everything something else than the save does.
    Rules,
    /// The save calls everything something else, its item types too.
    Save,
    /// The save is from before the keys, and the rules have changed every name since.
    RulesOfAnOldSave,
}

/// What a shard did with a saved world: nothing here may follow from a name.
#[derive(Debug, PartialEq, Eq)]
struct Played {
    /// How many creatures there are, townsfolk included.
    creatures: usize,
    /// Who keeps each post.
    posts: Vec<(Serial, usize)>,
    /// Whether whoever has each post answers for its role, there and then.
    serve: Vec<bool>,
    /// The Crown and the towns, and which of the townsfolk belong to which.
    crown: Option<Serial>,
    collectives: Vec<Serial>,
    members: Vec<(Serial, Vec<Serial>)>,
    /// Whether the skeletons' blows are poisoned, and the power of those of the first floor.
    venom: Vec<Option<u8>>,
    casters: Vec<Serial>,
    /// What lay in each corpse, and each essence left.
    loot: Vec<Vec<(Option<String>, u16)>>,
    essences: Vec<(Serial, Option<String>)>,
    /// How many Ann killed of each species, by its essence.
    kills: Vec<u32>,
    /// Whether the guardian's fall closed its rift and opened the way out.
    rift_closed: bool,
    /// The poison in Ann after each bottle, and whether she was told anything about it: nothing
    /// is said of a bottle nobody can drink from.
    bottles: Vec<(Option<u8>, bool)>,
}

/// The plaza on flat ground, half of it a town of its own, and skeletons far away.
fn config() -> ShardConfig {
    let mut config = ShardConfig::default();
    let (facet, at) = config.spawn;
    play_rafdonia_plaza(&mut config, at);
    config.guarded = vec![GuardedArea {
        name: "The south side".to_string(),
        key: RuleKey::of("south_side"),
        facet,
        x1: at.x - 20,
        y1: at.y,
        x2: at.x + 20,
        y2: at.y + 20,
    }];
    config.creatures.push(CreatureSpawn {
        name: "a skeleton".to_string(),
        key: RuleKey::of("skeleton"),
        body: 50,
        hue: 0,
        temper: Temper::Calm,
        facet,
        home: CRYPT,
        range: 3,
        count: 3,
        loot: vec![Loot {
            item_type: GOLD.to_string(),
            chance: 100,
            min: 5,
            max: 50,
        }],
        stats: None,
        poison: Some(2),
    });
    config.item_types.push(gold_coin());
    config
}

fn state_of(db: WorldDb, world: EcsrWorld, tick: u64) -> (ShardState, mpsc::Receiver<NetCommand>) {
    let (tx, rx) = mpsc::channel(65_536);
    let state = ShardState::new(
        config(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    );
    (state, rx)
}

fn log_in(state: &mut ShardState, ann: Serial) -> Result<(), String> {
    run(state, GameCommand::LogIn { mobile: ann })?;
    state.sessions.entry(ANN).or_default().account = Some(ANN.0);
    state.session_to_serial.insert(ANN, ann);
    state.serial_to_session.insert(ann, ANN);
    Ok(())
}

/// A world with everyone at their posts, the first floor full, a rift open to the citadel, the
/// Crown and the towns made, and Ann with her bottles; and the tick it was saved at.
async fn a_save() -> Result<(WorldSnapshot, u64, Serial), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (mut state, _rx) = state_of(db, world, tick);
    let person = |account, name: &str| GameCommand::CreateCharacter {
        account,
        slot: 0,
        name: name.to_string(),
        look: None,
    };
    let ann = run(&mut state, person(ANN.0, "Ann"))?.ok_or("Ann")?;
    let bob = run(&mut state, person(BOB.0, "Bob"))?.ok_or("Bob")?;
    log_in(&mut state, ann)?;
    state.ensure_backpack(ann);
    state.enlist_explorer(ann);
    state.run_tick(0.05).await;
    let blue = state.world.portals_of(PortalKind::Blue);
    let enter = GameCommand::Labyrinth(LabyrinthCmd::EnterPortal {
        mobile: ann,
        portal: *blue.first().ok_or("the Blue portal")?,
        dest_pos: FLOOR1_HOME,
    });
    run(&mut state, enter)?;
    state.crown().ok_or("the Crown")?;
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    let mut into_the_pack = |item_type: &str, graphic: u16, amount: u16| {
        if !state.ensure_builtin_type(item_type) {
            let defined = GameCommand::DefineItemType {
                item_type: item_type.to_string(),
                name: "a bottle".to_string(),
                graphic,
                hue: 0,
                weight: 1,
            };
            run(&mut state, defined)?;
        }
        let made = GameCommand::SpawnItemIn {
            item_type: item_type.to_string(),
            container: pack,
            at: Point3D::new(60, 80, 0),
            amount,
            hue: None,
        };
        run(&mut state, made).map(|_| ())
    };
    into_the_pack(MAGIC_STONE, 0, 250)?;
    for (item_type, graphic, _) in BOTTLES {
        into_the_pack(item_type, graphic, 1)?;
    }
    state.hear(ann, "offer").await;
    assert_eq!(state.world.portals_of(PortalKind::Rift).len(), 1);
    state.serial_to_session.clear();
    state.session_to_serial.clear();
    state.sessions.clear();
    run(&mut state, GameCommand::LogOut { mobile: ann })?;
    for _ in 0..SETTLED {
        state.run_tick(0.05).await;
    }
    // The townsfolk join their towns once there is something to tell.
    let townsfolk = npcs::at_their_posts(&state.world, &state.config.npcs);
    let [(teller, _), (hearer, _), ..] = townsfolk[..] else {
        return Err("two of the townsfolk".to_string());
    };
    let said = Said {
        kind: TaleKind::Murder,
        about: bob,
        against: ann,
    };
    state.give_word(teller, vec![hearer], said, Stance::Swears);
    for _ in 0..SETTLED {
        state.run_tick(0.05).await;
    }
    Ok((state.world.snapshot(), state.tick, ann))
}

/// `save` as `change` leaves it.
fn changed(mut save: WorldSnapshot, change: Change) -> WorldSnapshot {
    let entities = save.entities.iter_mut().map(|it| &mut it.components);
    let prefabs = save.prefabs.iter_mut().map(|it| &mut it.components);
    for components in entities.chain(prefabs) {
        if change == Change::RulesOfAnOldSave {
            components.retain(|c| !matches!(c, SnapshotComponent::RuleKey(_)));
        }
        for component in components {
            if let SnapshotComponent::Name(Name(name)) = component
                && change == Change::Save
                && !matches!(name.as_str(), "Ann" | "Bob")
            {
                *name = format!("um tal de {}", name.len());
            }
        }
    }
    save
}

/// Opens `save` after `change`, lets it settle, and plays the same with it every time.
async fn play(
    (save, tick, ann): (WorldSnapshot, u64, Serial),
    change: Change,
) -> Result<Played, String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let text = |e: uo_db::DbError| e.to_string();
    db.save_checkpoint(&changed(save, change), tick)
        .map_err(text)?;
    let recovery = db.load_recovery().map_err(text)?;
    let (world, tick) =
        build_world(Some(&mut db), recovery.as_ref(), None).map_err(|e| e.to_string())?;
    let (mut state, mut rx) = state_of(db, world, tick);
    if matches!(change, Change::Rules | Change::RulesOfAnOldSave) {
        let creatures = state.config.creatures.iter_mut().map(|it| &mut it.name);
        let people = state.config.npcs.iter_mut().map(|it| &mut it.name);
        let towns = state.config.guarded.iter_mut().map(|it| &mut it.name);
        for name in creatures.chain(people).chain(towns) {
            *name = "outro nome".to_string();
        }
    }
    state.log_out_characters();
    state.give_rule_keys();
    for _ in 0..SETTLED {
        state.run_tick(0.05).await;
    }
    log_in(&mut state, ann)?;

    let posts = npcs::at_their_posts(&state.world, &state.config.npcs);
    let serve = state.config.npcs.iter().map(|npc| {
        let role = npc.role?;
        let there = (npc.facet, npc.home);
        let near = npcs::near(&state.world, &state.config.npcs, role, there.0, there.1, 2);
        Some(!near.is_empty())
    });
    let serve = serve.map(|served| served == Some(true)).collect();
    let mut collectives: Vec<Serial> = state.world.collectives().iter().map(|(s, _)| *s).collect();
    let members = posts.iter().map(|&(who, _)| {
        let towns = state.world.collectives_of(who);
        (who, towns.into_iter().map(|(town, _)| town).collect())
    });
    let members = members.collect();

    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let of_species = |state: &ShardState, key: &str| -> Vec<Serial> {
        let creatures = state
            .world
            .creatures()
            .into_iter()
            .map(|(serial, _)| serial);
        let known = |&serial: &Serial| {
            let held = state.world.rule_key(serial);
            held.is_some_and(|held| held.as_str() == key)
        };
        creatures.filter(known).collect()
    };
    let skeletons = of_species(&state, "skeleton");
    let venom = skeletons.iter().map(|&skeleton| {
        let seen = state.world.mobile_snapshot(skeleton).ok()?;
        state.venom_of(&seen)
    });
    let venom = venom.collect();
    let below = state
        .world
        .creatures()
        .into_iter()
        .map(|(serial, _)| serial);
    let casters = below
        .filter(|&one| {
            crate::creature_casts::innate(&state.config.content.catalog, &state.world, one)
                .is_some()
        })
        .collect();
    let creatures = state.world.creatures().len();

    let mut prey = skeletons;
    let goblins = of_species(&state, "goblin");
    let guardians = of_species(&state, GUARDIAN);
    assert_eq!((goblins.len(), guardians.len()), (80, 1), "{change:?}");
    prey.extend(goblins);
    prey.extend(of_species(&state, "deathfiend"));
    prey.extend(guardians);
    let mut loot = Vec::new();
    for prey in prey {
        // Ann is whole again for each.
        let corpse = slay_one(&mut state, ann, prey).await?;
        let held = state.world.items_in_container(corpse).unwrap_or_default();
        let stacks = held.into_iter().filter_map(|item| {
            let stack = state.world.item_stack(item).ok()?;
            Some((stack.item_type, stack.amount))
        });
        loot.push(stacks.collect());
    }
    let ground = state.world.items_in_range(floor, FLOOR1_HOME, 3_000);
    let essences = ground
        .into_iter()
        .filter(|&item| state.world.essence_drop(item).is_some());
    let essences = essences.map(|essence| (essence, state.world.essence_kind(essence)));
    let essences = essences.collect();
    let kills = [
        "Essence_Goblin_Green",
        "Essence_Deathfiend_Red",
        "Essence_Castellan_Red",
    ];
    let kills = kills.iter().map(|kind| {
        let killed = state.world.species_kills(ann, kind);
        killed.unwrap_or_default()
    });
    let kills = kills.collect();
    let rift_closed = state.world.portals_of(PortalKind::Rift).is_empty()
        && !state.world.portals_of(PortalKind::RiftExit).is_empty();

    let mut bottles = Vec::new();
    let (pack, _) = state.backpack_of(ann).ok_or("a pack")?;
    for (item_type, ..) in BOTTLES {
        let held = state.world.items_in_container(pack).unwrap_or_default();
        let bottle = held.into_iter().find(|&item| {
            let stack = state.world.item_stack(item);
            stack.is_ok_and(|stack| stack.item_type.as_deref() == Some(item_type))
        });
        let bottle = bottle.ok_or(item_type)?;
        state.handle_double_click(ANN, bottle, false).await;
        let poison = state.world.poison_of(ann);
        let told = sent(&mut rx);
        let told = told
            .iter()
            .any(|(_, packet)| matches!(packet, ServerPacket::UnicodeMessage { .. }));
        bottles.push((poison, told));
    }
    let crown = state.crown();
    state.run_tick(0.05).await;
    collectives.sort_unstable();
    replays(&state)?;
    Ok(Played {
        creatures,
        posts,
        serve,
        crown,
        collectives,
        members,
        venom,
        casters,
        loot,
        essences,
        kills,
        rift_closed,
        bottles,
    })
}

#[tokio::test]
async fn a_saved_world_plays_the_same_whatever_its_names_become() -> Result<(), String> {
    let save = a_save().await?;
    let as_it_was = play(save.clone(), Change::None).await?;
    assert_eq!(as_it_was.posts.len(), config().npcs.len(), "one a post");
    assert!(
        as_it_was.serve.iter().all(|&served| served),
        "{as_it_was:?}"
    );
    assert_eq!(as_it_was.collectives.len(), 3, "the Crown and two towns");
    assert_eq!(as_it_was.venom, [Some(2); 3]);
    assert!(!as_it_was.casters.is_empty());
    assert!(as_it_was.essences.len() > 1, "one besides the guardian's");
    assert!(as_it_was.rift_closed);
    let drunk = BOTTLES.map(|(_, _, poison)| (poison, true));
    assert_eq!(as_it_was.bottles, drunk);
    for change in [Change::Rules, Change::Save, Change::RulesOfAnOldSave] {
        let played = play(save.clone(), change).await?;
        assert_eq!(played, as_it_was, "{change:?}");
    }
    Ok(())
}
