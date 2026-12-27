//! UOHD v1 sessions (RFC-0031): the offers before the character list, half-tile walking as
//! GUO predicts it, the UOHD forms others see, and the refusals of whole-tile mode.

use uo_types::fine::fine_facing;
use uo_types::{SubTile, UohdMode};

use super::*;

async fn uohd_shard(mode: UohdMode) -> Result<ShardHandle, String> {
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.net.uohd = mode;
    cfg.creatures = Vec::new();
    cfg.npcs = Vec::new();
    spawn_shard(cfg).await.map_err(|e| e.to_string())
}

/// The walker's next sequence number, as ClassicUO counts (`0`, then `1..=255`).
struct Walker(u8);

impl Walker {
    fn next(&mut self) -> u8 {
        let seq = self.0;
        self.0 = if seq == 255 { 1 } else { seq + 1 };
        seq
    }
}

/// Sends a UOHD step and reads up to its answer: the ack or reject and the spot it carried.
async fn step(
    reader: &mut GameReader,
    walker: &mut Walker,
    direction: Direction,
    units: u8,
    facing: u8,
) -> Result<(ServerPacket, FineSpot), String> {
    let request = ClientPacket::FineMoveRequest {
        direction,
        running: false,
        sequence: walker.next(),
        fastwalk_key: 0,
        units,
        facing,
    };
    send(reader, &request).await?;
    loop {
        reader.last_spot = None;
        let packet = reader.read_packet().await?;
        if matches!(
            packet,
            ServerPacket::MoveAck { .. } | ServerPacket::MoveReject { .. }
        ) {
            let spot = reader
                .last_spot
                .ok_or("the answer came without its UOHD tail")?;
            return Ok((packet, spot));
        }
    }
}

/// Asks where the player stands (`0x22`) and reads the `0x20`: tile and spot.
async fn whereabouts(reader: &mut GameReader) -> Result<(Point3D, FineSpot), String> {
    send(reader, &ClientPacket::ResyncRequest).await?;
    loop {
        reader.last_spot = None;
        if let ServerPacket::DrawGamePlayer { pos, .. } = reader.read_packet().await? {
            let spot = reader.last_spot.ok_or("0x20 came without its UOHD tail")?;
            return Ok((pos, spot));
        }
    }
}

fn sub(x: i8, y: i8) -> SubTile {
    SubTile { x, y }
}

/// A UOHD shard offers its layouts before `0xA9`; half steps then move the player as GUO's
/// `PlayerMobile.Walk` predicts, crossing tiles in whatever direction the edge lies, and a
/// player who stays in view sees the walker's steps in the UOHD form of `0x77`.
#[tokio::test]
async fn half_steps_walk_as_guo_predicts() -> Result<(), String> {
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let shard = uohd_shard(UohdMode::SubTiles).await?;
    let (mut reader, entry) = login_entry(shard.local_addr, "Halfling", "pw", ver).await?;
    assert!(
        reader.uohd,
        "the shard offered UOHD before the character list"
    );
    let (mut watcher, _) = login_entry(shard.local_addr, "Watcher", "pw", ver).await?;
    let (start, spot) = whereabouts(&mut reader).await?;
    assert_eq!(start, entry.pos);
    assert_eq!(
        spot.sub,
        SubTile::CENTRE,
        "a player enters at the tile centre"
    );
    let at = |dx: i32, dy: i32| {
        Point3D::new(
            (i32::from(start.x) + dx) as u16,
            (i32::from(start.y) + dy) as u16,
            start.z,
        )
    };

    let mut walker = Walker(0);
    let east = Direction::East;
    let down = Direction::Down;
    // Facing north, east only turns.
    let (ack, spot) = step(&mut reader, &mut walker, east, 11, fine_facing(east)).await?;
    assert!(matches!(ack, ServerPacket::MoveAck { .. }), "{ack:?}");
    assert_eq!((spot.sub, spot.facing), (SubTile::CENTRE, 0));
    // Half a tile east from the centre reaches the next tile's west edge.
    let (_, spot) = step(&mut reader, &mut walker, east, 11, fine_facing(east)).await?;
    assert_eq!(spot.sub, sub(-11, 0));
    assert_eq!(
        whereabouts(&mut reader).await?,
        (
            at(1, 0),
            FineSpot {
                sub: sub(-11, 0),
                facing: 4
            }
        )
    );
    walker = Walker(0); // the 0x20 restarts the sequence

    // The watcher saw that step, with its spot.
    let mut seen = None;
    while seen.is_none() {
        watcher.last_spot = None;
        if let ServerPacket::MobileMoving { serial, pos, .. } = watcher.read_packet().await?
            && serial == entry.serial
            && pos != start
        {
            seen = Some((pos, watcher.last_spot));
        }
    }
    assert_eq!(
        seen,
        Some((
            at(1, 0),
            Some(FineSpot {
                sub: sub(-11, 0),
                facing: 4
            })
        ))
    );

    // Another half tile stays inside the tile: no tile change.
    let (_, spot) = step(&mut reader, &mut walker, east, 11, fine_facing(east)).await?;
    assert_eq!(spot.sub, SubTile::CENTRE);
    assert_eq!(whereabouts(&mut reader).await?.0, at(1, 0));
    walker = Walker(0);

    // Turned south-east, half a tile from the centre crosses both edges at once.
    step(&mut reader, &mut walker, down, 11, fine_facing(down)).await?;
    let (_, spot) = step(&mut reader, &mut walker, down, 11, fine_facing(down)).await?;
    assert_eq!(spot.sub, sub(-11, -11));
    assert_eq!(whereabouts(&mut reader).await?.0, at(2, 1));
    walker = Walker(0);

    // Back at the centre, five units east, then ten south-east cross only the east edge: the
    // player enters the tile to the east and still faces south-east.
    let (_, spot) = step(&mut reader, &mut walker, down, 11, fine_facing(down)).await?;
    assert_eq!(spot.sub, SubTile::CENTRE);
    step(&mut reader, &mut walker, east, 11, fine_facing(east)).await?;
    let (_, spot) = step(&mut reader, &mut walker, east, 5, fine_facing(east)).await?;
    assert_eq!(spot.sub, sub(5, 0));
    step(&mut reader, &mut walker, down, 11, fine_facing(down)).await?;
    let (_, spot) = step(&mut reader, &mut walker, down, 10, fine_facing(down)).await?;
    assert_eq!(spot.sub, sub(-7, 10), "x crosses east, y stays");
    assert_eq!(
        whereabouts(&mut reader).await?,
        (
            at(3, 1),
            FineSpot {
                sub: sub(-7, 10),
                facing: 6
            }
        )
    );

    drop((reader, watcher));
    shard.shutdown_and_wait().await;
    Ok(())
}

/// In whole-tile mode the policy says so, and a half step or a facing that is not the
/// request's direction is rejected with the authoritative spot; a whole tile walks.
#[tokio::test]
async fn whole_tile_mode_refuses_half_steps() -> Result<(), String> {
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let shard = uohd_shard(UohdMode::WholeTiles).await?;
    let (mut reader, entry) = login_entry(shard.local_addr, "Squarely", "pw", ver).await?;
    assert!(reader.uohd);
    let north = Direction::North;
    let mut walker = Walker(0);
    let (reject, spot) = step(&mut reader, &mut walker, north, 11, fine_facing(north)).await?;
    assert!(
        matches!(reject, ServerPacket::MoveReject { .. }),
        "{reject:?}"
    );
    assert_eq!(spot, FineSpot::centre(north));
    let mut walker = Walker(0);
    let (reject, _) = step(&mut reader, &mut walker, north, 22, 2).await?;
    assert!(
        matches!(reject, ServerPacket::MoveReject { .. }),
        "{reject:?}"
    );
    let mut walker = Walker(0);
    let (ack, spot) = step(&mut reader, &mut walker, north, 22, fine_facing(north)).await?;
    assert!(matches!(ack, ServerPacket::MoveAck { .. }), "{ack:?}");
    assert_eq!(spot.sub, SubTile::CENTRE);
    let (pos, _) = whereabouts(&mut reader).await?;
    assert_eq!((pos.x, pos.y), (entry.pos.x, entry.pos.y - 1));
    drop(reader);
    shard.shutdown_and_wait().await;
    Ok(())
}
