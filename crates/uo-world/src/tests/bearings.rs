//! What the people of the city know of its plan (RFC-0040 §4): where somebody is, where a building
//! is, and that a stranger stands in a bedroom.

use uo_data::rafdonia::{Building, BuildingKind, RoomUse};

use super::floor1::ticks;
use super::lodes::said;
use super::portals::{ANN, plaza, run, sent};
use super::*;
use crate::plaza::play_rafdonia_plaza;

const HERE: Facet = Facet::Felucca;

/// Ann in the city, where a home of `fits` has its owner at home and nobody else lives.
async fn at_a_home(
    fits: impl Fn(&Building) -> bool,
) -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Building), String> {
    let (land, island) = crate::stand_in_rafdonia(42).map_err(|e| e.to_string())?;
    let (mut state, rx, ann, _) = plaza().await?;
    let mut played = ShardConfig {
        rafdonia: Some(Arc::clone(&island)),
        ..ShardConfig::default()
    };
    play_rafdonia_plaza(&mut played, island.plaza());
    let mut homes = island.buildings().iter();
    let home =
        homes.find(|it| it.kind.is_home() && it.lived_in && !it.stands.is_empty() && fits(it));
    let home = home.ok_or("such a home")?.clone();
    let at = |npc: &NpcSpawn| Some(&(npc.home.x, npc.home.y)) == home.stands.first();
    state.config.npcs = played.npcs.into_iter().filter(at).collect();
    assert_eq!(state.config.npcs.len(), 1);
    state.config.routines = Vec::new();
    state.config.terrain = Some(land);
    state.config.rafdonia = Some(island);
    state.config.labyrinth = None;
    let to = Point3D::new(home.door.0, home.door.1, 0);
    run(
        &mut state,
        GameCommand::Teleport {
            mobile: ann,
            facet: HERE,
            to,
        },
    )?;
    // Its owner is born soon, and never before the rest of the world.
    for _ in 0..600 {
        if !crate::npcs::at_their_posts(&state.world, &state.config.npcs).is_empty() {
            return Ok((state, rx, ann, home));
        }
        ticks(&mut state, 1).await;
    }
    Err("nobody is at home".to_string())
}

/// What Ann hears within `for_ticks`.
async fn hears(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    for_ticks: u64,
) -> Vec<String> {
    ticks(state, for_ticks).await;
    said(&sent(rx))
}

#[tokio::test]
async fn a_neighbour_tells_the_way() -> Result<(), String> {
    let (state, _rx, ann, home) = at_a_home(|_| true).await?;
    let island = state.config.rafdonia.clone().ok_or("an island")?;
    let me = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    let here = (HERE, me.pos);
    let bakeries = island
        .buildings()
        .iter()
        .filter(|it| it.kind == BuildingKind::Bakery);
    let far = |it: &&Building| Point3D::new(it.door.0, it.door.1, 0).chebyshev_distance(me.pos);
    let nearest = bakeries.min_by_key(far).ok_or("a bakery")?;
    let name = nearest.name.as_deref().ok_or("a name")?;
    let told = state.way_to_a(here, "Onde fica a padaria?").ok_or("told")?;
    assert!(
        told.starts_with(&format!("A padaria mais perto, {name}, fica ")),
        "{told}"
    );
    assert_eq!(state.way_to_a(here, "onde fica o mar?"), None);

    // By its name, whatever stands nearer.
    let bank = island
        .buildings()
        .iter()
        .rfind(|it| it.kind == BuildingKind::Bank);
    let bank = bank.and_then(|it| it.name.as_deref()).ok_or("a bank")?;
    let told = state.way_to_named(here, &format!("onde é o {}?", bank.to_uppercase()));
    assert!(told.is_some_and(|it| it.starts_with(&format!("{bank} fica "))));

    // A home goes by whose it is, whether they are there to be met or not.
    let owner = &home.owner.name;
    let told = state
        .way_to_named(here, &format!("onde mora {owner}?"))
        .ok_or("told")?;
    assert_eq!(
        told,
        format!("A casa de {owner} fica bem aqui ao lado, a poucos passos.")
    );
    let first = owner.split_whitespace().next().ok_or("a name")?;
    assert_eq!(
        state.way_to_named(here, &format!("onde mora {first}?")),
        None
    );
    Ok(())
}

#[tokio::test]
async fn whoever_is_asked_says_which_room_somebody_is_in() -> Result<(), String> {
    let (mut state, mut rx, _, home) = at_a_home(|_| true).await?;
    let first = home.owner.name.split_whitespace().next().ok_or("a name")?;
    let posts = crate::npcs::at_their_posts(&state.world, &state.config.npcs);
    let &(owner, _) = posts.first().ok_or("an owner")?;
    // Asked of itself, it says so; the room is told of anybody else.
    sent(&mut rx);
    state
        .tell_where(owner, &format!("onde está {first}?"))
        .await;
    assert_eq!(said(&sent(&mut rx)), ["Sou eu, bem aqui."]);
    let teller = *state.session_to_serial.get(&ANN).ok_or("Ann")?;
    state
        .tell_where(teller, &format!("onde está {first}?"))
        .await;
    let told = said(&sent(&mut rx));
    assert!(told.iter().any(|it| it.contains(", na sala, ")), "{told:?}");
    Ok(())
}

#[tokio::test]
async fn a_stranger_in_a_bedroom_is_told_to_leave_twice() -> Result<(), String> {
    let bedroom = |it: &Building| {
        it.nooks
            .iter()
            .find(|it| it.0 == RoomUse::Bedroom)
            .map(|it| it.1)
    };
    let near = |it: &Building| {
        let hall = it.stands.first().map(|&(x, y)| Point3D::new(x, y, 0));
        let room = bedroom(it).map(|(x, y)| Point3D::new(x, y, 0));
        hall.zip(room)
            .is_some_and(|(a, b)| a.chebyshev_distance(b) <= 6)
    };
    let (mut state, mut rx, ann, home) = Box::pin(at_a_home(near)).await?;
    let hall = *home.stands.last().ok_or("a hall")?;
    let room = bedroom(&home).ok_or("a bedroom")?;
    let go = |state: &mut ShardState, (x, y): (u16, u16)| {
        let to = Point3D::new(x, y, 0);
        run(
            state,
            GameCommand::Teleport {
                mobile: ann,
                facet: HERE,
                to,
            },
        )
        .map(|_| ())
    };
    let first = "O que faz no quarto? Aqui só entra quem é de casa.".to_string();
    let told = |heard: Vec<String>| {
        heard
            .into_iter()
            .filter(|it| it == &first || it.starts_with("Já pedi"))
            .collect::<Vec<_>>()
    };
    sent(&mut rx);

    go(&mut state, hall)?;
    assert_eq!(
        told(hears(&mut state, &mut rx, 60).await),
        Vec::<String>::new()
    );
    go(&mut state, room)?;
    assert_eq!(
        told(hears(&mut state, &mut rx, 60).await),
        std::slice::from_ref(&first)
    );
    assert_eq!(
        told(hears(&mut state, &mut rx, 300).await),
        ["Já pedi: saia daqui!"]
    );
    assert_eq!(
        told(hears(&mut state, &mut rx, 600).await),
        Vec::<String>::new()
    );
    // Who left and comes back hears it again.
    go(&mut state, hall)?;
    assert_eq!(
        told(hears(&mut state, &mut rx, 60).await),
        Vec::<String>::new()
    );
    go(&mut state, room)?;
    assert_eq!(
        told(hears(&mut state, &mut rx, 60).await),
        std::slice::from_ref(&first)
    );
    Ok(())
}
