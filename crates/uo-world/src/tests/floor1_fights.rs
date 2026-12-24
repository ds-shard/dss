//! What the first floor's creatures do to a newcomer (RFC-0033 §3.3): each species is a danger
//! of its own, and armor bought on the plaza makes it less.

use super::portals::{ANN, run};
use super::*;
use crate::floor1;

/// Duels fought for each figure: enough that luck does not decide the order.
const DUELS: u64 = 16;
/// No duel lasts this long.
const LONGEST: u64 = 20 * 180;

/// Ringmail and a helmet, as the plaza sells them, worn over the trousers one is born in.
const RINGMAIL: [(Layer, u16); 4] = [
    (Layer::Gloves, 0x13EB),
    (Layer::InnerTorso, 0x13EC),
    (Layer::Arms, 0x13EE),
    (Layer::Helm, 0x140A),
];

/// How a newcomer's duels against one species went.
#[derive(Debug, Default)]
struct Duels {
    won: u64,
    /// Hits lost in all of them.
    lost: u64,
}

/// A newcomer as the creation screen makes a swordsman, wearing `armor`, meets one creature of
/// the species called `name` after another, rested before each.
async fn duels(name: &str, armor: &[(Layer, u16)]) -> Result<Duels, String> {
    let rules = floor1::creatures();
    let rule = rules.iter().find(|rule| rule.name == name).ok_or(name)?;
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::channel(65_536);
    let config = ShardConfig::default();
    let (facet, spawn) = config.spawn;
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
    state.sessions.entry(ANN).or_default().account = Some(ANN.0);
    let swords = crate::weapons::weapon_of(0x13FF).ok_or("a katana")?.skill;
    let skills = [(swords, 50), (crate::gains::TACTICS, 50)];
    let look = CharacterCreation {
        strength: 60,
        dexterity: 20,
        intelligence: 10,
        skills: skills
            .into_iter()
            .map(|(id, points)| u8::try_from(id).map(|id| (id, points)))
            .chain([Ok((0, 20)), Ok((1, 0))])
            .collect::<Result<_, _>>()
            .map_err(|e: std::num::TryFromIntError| e.to_string())?,
        ..creation("Ann")
    };
    state.handle_create_character(ANN, look).await;
    let ann = *state.session_to_serial.get(&ANN).ok_or("Ann")?;
    for &(layer, graphic) in armor {
        let wear = GameCommand::GiveWornItem {
            mobile: ann,
            layer,
            graphic,
            hue: 0,
        };
        run(&mut state, wear)?;
    }
    let mut duels = Duels::default();
    for _ in 0..DUELS {
        let full = state.world.vitals_of(ann).map_err(|e| e.to_string())?;
        let rested = uo_ecsr::Vitals {
            hits: full.hits_max,
            stam: full.stam_max,
            ..full
        };
        state
            .world
            .set_vitals(ann, rested)
            .map_err(|e| e.to_string())?;
        let at = Point3D::new(spawn.x + 1, spawn.y, spawn.z);
        let foe = GameCommand::SpawnCreature {
            name: rule.name.clone(),
            body: rule.body,
            hue: 0,
            facet,
            at,
            home: at,
            range: 0,
            temper: rule.temper,
            stats: rule.stats.clone(),
        };
        let foe = run(&mut state, foe)?.ok_or("a creature")?;
        state.handle_war_mode(ANN, true).await;
        state.handle_attack_request(ANN, foe).await;
        let mut left = rested.hits;
        for _ in 0..LONGEST {
            state.run_tick(0.05).await;
            while rx.try_recv().is_ok() {}
            left = state.world.vitals_of(ann).map_or(0, |vitals| vitals.hits);
            if state.world.dead(ann).is_some() || state.world.creature(foe).is_none() {
                break;
            }
        }
        let dead = state.world.dead(ann).is_some();
        duels.won += u64::from(!dead && state.world.creature(foe).is_none());
        duels.lost += u64::from(rested.hits - if dead { 0 } else { left });
        if state.world.creature(foe).is_some() {
            run(&mut state, GameCommand::DespawnCreature { mobile: foe })?;
        }
        if dead {
            run(&mut state, GameCommand::Resurrect { mobile: ann })?;
        }
    }
    Ok(duels)
}

#[tokio::test]
async fn each_species_is_a_worse_foe_than_the_one_before() -> Result<(), String> {
    let mut before = 0;
    for name in ["a gnome", "a goblin", "a ghoul", "a blade wolf"] {
        let went = duels(name, &[]).await?;
        assert!(went.lost > before, "{name}: {went:?}, after {before}");
        before = went.lost;
    }
    Ok(())
}

#[tokio::test]
async fn armor_from_the_plaza_pays() -> Result<(), String> {
    let bare = duels("a blade wolf", &[]).await?;
    let clad = duels("a blade wolf", &RINGMAIL).await?;
    assert!(
        clad.lost * 4 < bare.lost * 3,
        "bare {bare:?}, clad {clad:?}"
    );
    Ok(())
}
