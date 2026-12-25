//! Seasons, light, music and weather reaching players.

use super::*;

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
