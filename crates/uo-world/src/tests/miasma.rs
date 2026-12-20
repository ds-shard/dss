//! The witch's miasma dimming a player's view on Rafdonia (RFC-0033 §1).

use uo_data::{BlockPos, RafdoniaTerrain};

use super::*;
use crate::miasma::{MIASMA_GREY_THRESHOLD, MIASMA_LIGHT};

/// The first grey cell east of the island's centre, on the centre's row of cells: the tile
/// just west of it is clear, the cell itself is grey.
fn edge_of_the_grey(island: &RafdoniaTerrain) -> Result<Point3D, String> {
    let (ox, oy) = island.origin();
    let side = uo_data::rafdonia::ISLAND_SIDE / 2;
    let row = (oy + side) / 8;
    let first = (ox + side) / 8;
    (first..(ox + 2 * side) / 8)
        .find(|&bx| {
            island.cell_miasma(BlockPos::new(bx, row)) >= MIASMA_GREY_THRESHOLD
                && island.cell_miasma(BlockPos::new(bx - 1, row)) < MIASMA_GREY_THRESHOLD
        })
        .map(|bx| Point3D::new(bx * 8, row * 8 + 4, 0))
        .ok_or_else(|| "no grey cell east of the centre".to_string())
}

/// A player stepping into a grey cell sees the light drop to the miasma's and its personal
/// light put back to 0; stepping out, the day comes back.
#[tokio::test]
async fn walking_into_the_grey_dims_the_light_and_out_restores_it() -> Result<(), String> {
    let (width, height) = Facet::Felucca.dimensions();
    let island = Arc::new(RafdoniaTerrain::new(0x5EED, width, height).map_err(|e| e.to_string())?);
    let grey = edge_of_the_grey(&island)?;
    let clear = Point3D::new(grey.x - 1, grey.y, 0);
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    // A flat world (no client data) keeps every step; only the island's miasma counts here.
    cfg.rafdonia = Some(island);
    cfg.spawn = (Facet::Felucca, clear);
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, entry) = login_entry(shard.local_addr, "Wanderer", "pw", ver).await?;
    assert_eq!(
        entry.light,
        Some(crate::sky::DAY_LIGHT),
        "clear air at 8 AM"
    );

    let mut lights = Vec::new();
    // Turn east, step into the grey; turn west, step back out.
    for (sequence, direction) in [
        Direction::East,
        Direction::East,
        Direction::West,
        Direction::West,
    ]
    .into_iter()
    .enumerate()
    {
        send(
            &mut reader,
            &ClientPacket::MoveRequest {
                direction,
                running: false,
                sequence: u8::try_from(sequence).map_err(|e| e.to_string())?,
                fastwalk_key: 0,
            },
        )
        .await?;
    }
    send(&mut reader, &ClientPacket::Ping { sequence: 7 }).await?;
    loop {
        match reader.read_packet().await? {
            ServerPacket::GlobalLight { level } => lights.push(("global", level)),
            ServerPacket::PersonalLight { serial, level } if serial == entry.serial => {
                lights.push(("personal", level));
            }
            ServerPacket::MoveReject { .. } => return Err("a step was refused".to_string()),
            ServerPacket::PingAck { .. } => break,
            _ => {}
        }
    }
    assert_eq!(
        lights,
        [
            ("personal", 0),
            ("global", MIASMA_LIGHT),
            ("global", crate::sky::DAY_LIGHT),
        ],
        "into the grey and out again"
    );
    drop(reader);
    shard.shutdown_and_wait().await;
    Ok(())
}
