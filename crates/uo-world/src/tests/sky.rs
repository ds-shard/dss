//! Seasons, light, music and weather reaching players.

use super::portals::{ANN, BOB, both_below, plaza, sent};
use super::*;
use crate::floor1::FLOOR1_HOME;
use crate::senses::{KEPT_TILES, sight_of_mind};
use crate::sky::{DAY_LIGHT, FLOOR_LIGHT_REACH, FLOOR_PERSONAL_LIGHT, MAX_LIGHT, time_at};

/// RFC-0024 §3: a player sees the weather of the storm it stands under as it enters, unless the
/// shard keeps the sky dry.
#[tokio::test]
async fn weather_reaches_a_player() -> Result<(), String> {
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let stormy = |at: &Point3D| crate::weather::at(0, Facet::Felucca, *at).is_some();
    let mut places = (0..4096).step_by(100).map(|y| Point3D::new(3500, y, 0));
    let under = places.find(stormy).ok_or("no storm at the first tick")?;
    for weather in [true, false] {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.spawn = (Facet::Felucca, under);
        cfg.sky.weather = weather;
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (reader, entry) = login_entry(shard.local_addr, "Frost", "pw", ver).await?;
        let expected = crate::weather::at(0, Facet::Felucca, under)
            .filter(|_| weather)
            .map(|w| (w.kind, w.density, w.temperature));
        assert_eq!(entry.weather, expected);
        drop(reader);
        shard.shutdown_and_wait().await;
    }
    Ok(())
}

/// RFC-0024 §2: the season and the light reach a player as it enters, and a
/// fixed light holds at any hour.
#[tokio::test]
async fn season_and_light_reach_a_player_on_entry() -> Result<(), String> {
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let cases = [
        (
            SkyConfig::default(),
            DEFAULT_SPAWN_POS,
            1,
            crate::sky::DAY_LIGHT,
        ),
        (
            SkyConfig {
                season: Season::Winter,
                fixed_light: Some(9),
                weather: true,
            },
            DEFAULT_SPAWN_POS,
            3,
            9,
        ),
    ];
    for (sky, at, season, light) in cases {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.spawn = (Facet::Felucca, at);
        cfg.sky = sky;
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (reader, entry) = login_entry(shard.local_addr, "Sky", "pw", ver).await?;
        assert_eq!((entry.season, entry.light), (season, Some(light)), "{at:?}");
        drop(reader);
        shard.shutdown_and_wait().await;
    }
    Ok(())
}

/// A tick of the dead of night on the first floor and of day on the plaza, at `from` or after it.
fn floor_night(state: &ShardState, floor: Facet) -> Result<u64, String> {
    let (from, plaza) = (state.tick, state.config.spawn);
    let dark = |&tick: &u64| {
        let below = time_at(tick, floor, FLOOR1_HOME.x).0;
        let above = time_at(tick, plaza.0, plaza.1.x).0;
        (1..3).contains(&below) && (7..20).contains(&above)
    };
    (from..from + 144_000)
        .step_by(100)
        .find(dark)
        .ok_or_else(|| "no such night".to_string())
}

/// The lights `session` was sent, in order, and `"seen"` where it was shown `other`.
fn lights(
    packets: &[(SessionId, ServerPacket)],
    session: SessionId,
    other: Serial,
) -> Vec<(&'static str, u8)> {
    let to_it = packets.iter().filter(|(to, _)| *to == session);
    to_it
        .filter_map(|(_, packet)| match packet {
            ServerPacket::GlobalLight { level } => Some(("global", *level)),
            ServerPacket::PersonalLight { level, .. } => Some(("personal", *level)),
            ServerPacket::MobileIncoming { serial, .. } if *serial == other => Some(("seen", 0)),
            _ => None,
        })
        .collect()
}

/// RFC-0033 §2.1 and §7: a portal changes the clock and the light at once. Whoever goes down has
/// the floor's night and the light it carries there before it is shown anybody, and makes them
/// out ten tiles off, as does a mind of the floor, and whom it has made out for two more; back on
/// the plaza it is day.
#[tokio::test]
async fn a_portal_leads_into_the_sky_of_the_floor_and_back() -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let (mut state, mut rx, ann, bob) = plaza().await?;
    state.config.sky.weather = false;
    state.tick = floor_night(&state, floor)?;
    for (session, mobile) in [(ANN, ann), (BOB, bob)] {
        let me = state.world.mobile_snapshot(mobile);
        let me = me.map_err(|e| e.to_string())?;
        state.tell_light(session, &me).await;
        assert_eq!(state.sharp_sight(mobile), crate::DEFAULT_AOI_RANGE);
    }
    let (home, nobody) = (state.config.spawn, BTreeSet::new());
    let at = |away| Point3D::new(FLOOR1_HOME.x + away, FLOOR1_HOME.y, FLOOR1_HOME.z);
    let reach = FLOOR_LIGHT_REACH;
    let went = state.move_player(BOB, bob, floor, at(reach), &nobody, &nobody);
    assert!(went.await);
    sent(&mut rx);

    let went = state.move_player(ANN, ann, floor, at(0), &nobody, &nobody);
    assert!(went.await);
    let packets = sent(&mut rx);
    let below = [
        ("personal", FLOOR_PERSONAL_LIGHT),
        ("global", MAX_LIGHT),
        ("seen", 0),
    ];
    assert_eq!(lights(&packets, ANN, bob), below);
    assert_eq!(lights(&packets, BOB, ann), [("seen", 0)], "he had them");
    for (mobile, other) in [(ann, bob), (bob, ann)] {
        assert_eq!(state.sharp_sight(mobile), reach);
        let other = state.world.mobile_snapshot(other);
        assert!(state.makes_out(mobile, &other.map_err(|e| e.to_string())?));
        let mind = sight_of_mind(&state.config, &state.world, state.tick, mobile);
        assert_eq!(mind, reach, "a mind sees as a client is shown");
    }
    for (away, made_out) in [(reach + KEPT_TILES, true), (reach + KEPT_TILES + 1, false)] {
        let went = state.move_player(BOB, bob, floor, at(away), &nobody, &nobody);
        assert!(went.await);
        let far = state.world.mobile_snapshot(bob);
        let far = far.map_err(|e| e.to_string())?;
        assert_eq!(state.makes_out(ann, &far), made_out, "{away}");
    }
    sent(&mut rx);

    let went = state.move_player(ANN, ann, home.0, home.1, &nobody, &nobody);
    assert!(went.await);
    let above = [("personal", 0), ("global", DAY_LIGHT)];
    assert_eq!(lights(&sent(&mut rx), ANN, bob), above);
    assert_eq!(state.sharp_sight(ann), crate::DEFAULT_AOI_RANGE);
    Ok(())
}

/// Whoever enters the world on a floor is told the light it carries there once, and the floor's.
#[tokio::test]
async fn entering_the_world_on_a_floor_tells_its_light() -> Result<(), String> {
    let floor = uo_ecsr::floor_facet(1).ok_or("floor 1")?;
    let (mut state, mut rx, ann, bob) = plaza().await?;
    both_below(&mut state, ann, bob)?;
    state.tick = floor_night(&state, floor)?;
    sent(&mut rx);
    state.enter_world(ANN, Ok(Some(ann)), 0).await;
    let mut told = lights(&sent(&mut rx), ANN, bob);
    told.retain(|(what, _)| *what != "seen");
    let expected = [("personal", FLOOR_PERSONAL_LIGHT), ("global", MAX_LIGHT)];
    assert_eq!(told, expected);
    Ok(())
}
