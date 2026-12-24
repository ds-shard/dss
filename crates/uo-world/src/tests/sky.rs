//! Seasons, light, music and weather reaching players.

use super::*;

/// RFC-0024 §3: a player hears the music of the region it enters, on entry and when it
/// walks in; it sees the weather of the front it stands under, unless the shard keeps the
/// sky dry.
#[tokio::test]
async fn music_and_weather_reach_a_player() -> Result<(), String> {
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    // Just north of Britain, in the open.
    let outside = Point3D::new(1450, 1497, 0);
    let ice_island = Point3D::new(4000, 300, 0);
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.spawn = (Facet::Felucca, outside);
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let (mut reader, entry) = login_entry(shard.local_addr, "Bard", "pw", ver).await?;
    assert_eq!(entry.music, None, "the open land plays no tune");
    // Face south, then step into Britain.
    for sequence in 0..2 {
        send(
            &mut reader,
            &ClientPacket::MoveRequest {
                direction: Direction::South,
                running: false,
                sequence,
                fastwalk_key: 0,
            },
        )
        .await?;
    }
    send(&mut reader, &ClientPacket::Ping { sequence: 5 }).await?;
    let mut heard = Vec::new();
    loop {
        match reader.read_packet().await? {
            ServerPacket::PlayMusic { music } => heard.push(music),
            ServerPacket::PingAck { .. } => break,
            _ => {}
        }
    }
    assert_eq!(heard, [9], "Britain's tune, once");
    drop(reader);
    shard.shutdown_and_wait().await;

    for weather in [true, false] {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.spawn = (Facet::Felucca, ice_island);
        cfg.sky.weather = weather;
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (reader, entry) = login_entry(shard.local_addr, "Frost", "pw", ver).await?;
        let expected = weather
            .then(|| crate::weather::at(0, Facet::Felucca, ice_island, true))
            .flatten()
            .map(|w| (w.kind, w.density, w.temperature));
        assert!(
            expected.is_some() == weather,
            "the ice island always has a front"
        );
        assert_eq!(entry.weather, expected);
        drop(reader);
        shard.shutdown_and_wait().await;
    }
    Ok(())
}

/// RFC-0024 §2: the season and the light reach a player as it enters; a dungeon is dark at
/// any hour and a fixed light holds everywhere.
#[tokio::test]
async fn season_and_light_reach_a_player_on_entry() -> Result<(), String> {
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let despise = Point3D::new(5500, 600, 0);
    let cases = [
        (
            SkyConfig::default(),
            DEFAULT_SPAWN_POS,
            1,
            crate::sky::DAY_LIGHT,
        ),
        (SkyConfig::default(), despise, 1, crate::sky::DUNGEON_LIGHT),
        (
            SkyConfig {
                season: Season::Winter,
                fixed_light: Some(9),
                weather: true,
            },
            despise,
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
