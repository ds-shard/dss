//! New land for a running client: UltimaLive's `0x3F` and `0x40` (RFC-0009 §8).
//!
//! Layouts follow `dss-client`'s `UltimaLive.cs` and the reference server in its
//! `tools/editor_shard/bridge/EditorBridge.cs`. Every `0x3F` is dynamic and has its command at
//! byte 13 and a map id at byte 14. What the client needs of a server, in this order:
//!
//! 1. [`LiveMap::Shard`], then [`LiveMap::Maps`] with every map the player can be on: it makes a
//!    copy of those maps' files for the shard and works on that from then on. A map left out has
//!    no land at all. A client with [`uo_types::Capabilities::MAP_DEFS`] is sent a [`MapBase`]
//!    of each map between the two, and fills its copy with that land instead of its install's.
//! 2. [`LiveMap::AskHashes`] with the player on a map, before the first block of it is sent. Only
//!    that makes the client's table of the map's hashes, and a block of a map without one throws
//!    there. A question about a map the player is not on is dropped, and so are blocks of one;
//!    another [`LiveMap::Maps`] throws every table away. The answer is [`MapHashes`].
//! 3. Of a block that differs, always both packets, the land and then the statics: the client
//!    may drop either without counting the block as changed.
//!
//! Two things the hashes cannot settle, so a server must not send the same block over and over:
//! the client leaves the last byte of a file out of its hash (see `uo_data::LiveBlock`), and a
//! block sent with no statics keeps the old ones on screen (ds-shard/dss-client#42).

use uo_types::Facet;
use uo_types::packet_table::{MAP_BASE_ENTRY_LENGTH, MAP_BASE_SUBCOMMAND};

use crate::codec::{PacketReader, PacketWriter, ProtocolError};

/// Bytes of the land of a block, without its header: 64 cells of a little-endian tile id and a z.
pub const LIVE_LAND_BYTES: usize = 192;
/// Bytes of one static of a block, as in `statics{N}.mul`.
pub const LIVE_STATIC_BYTES: usize = 7;
/// Hashes in an answer: the 5×5 blocks around the one asked for.
pub const LIVE_HASHES: usize = 25;
/// Longest shard name [`LiveMap::Shard`] carries; the byte after it ends the string.
pub const LIVE_SHARD_NAME_MAX: usize = 27;

/// Bytes before the payload of any `0x3F`.
const HEADER: usize = 15;
const COMMAND_STATICS: u8 = 0x00;
const COMMAND_MAPS: u8 = 0x01;
const COMMAND_SHARD: u8 = 0x02;
const COMMAND_HASHES: u8 = 0xFF;
/// Bytes of one map in [`LiveMap::Maps`].
const MAP_BYTES: usize = 9;

/// The size of a map in [`LiveMap::Maps`], in tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveMapSize {
    /// Which map.
    pub facet: Facet,
    /// Its width and height.
    pub size: (u16, u16),
    /// Width of the part, from the west, that wraps around at its edge. The client would number
    /// a map's blocks wrongly if the height of that part were not the map's, so it always is.
    pub wrap_width: u16,
}

/// What a map is, all over, before the server sends any of its land (`0xBF 0x4E5D`, RFC-0017 §3).
/// Sent only to sessions that negotiated [`uo_types::Capabilities::MAP_DEFS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapBase {
    /// Which map.
    pub facet: Facet,
    /// The tile of its land.
    pub land: u16,
    /// How high that lies.
    pub z: i8,
}

/// What a server tells the client about its map files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveMap {
    /// `0x3F` command `0x02` (43 bytes): turns live maps on. The name is that of the folder the
    /// client keeps its copy in: 1 to [`LIVE_SHARD_NAME_MAX`] ASCII letters, digits, `-` or `_`.
    Shard(String),
    /// `0x3F` command `0x01`: every map the player can be on, and their sizes. The client cuts
    /// each to the size of its own map 0.
    Maps(Vec<LiveMapSize>),
    /// `0x3F` command `0xFF` (15 bytes): asks for the hashes of the blocks around `block`.
    AskHashes {
        /// The map asked about.
        facet: Facet,
        /// Column-major index of the block in the middle.
        block: u32,
    },
    /// `0x40` (201 bytes): the land of a block.
    Land {
        /// The map the block is on.
        facet: Facet,
        /// Its column-major index.
        block: u32,
        /// Its 64 cells, as in `map{N}.mul`.
        cells: Box<[u8; LIVE_LAND_BYTES]>,
    },
    /// `0x3F` command `0x00`: every static of a block.
    Statics {
        /// The map the block is on.
        facet: Facet,
        /// Its column-major index.
        block: u32,
        /// [`LIVE_STATIC_BYTES`] for each static, as in `statics{N}.mul`.
        records: Vec<u8>,
    },
}

/// `0x3F` command `0xFF` from a client (65 bytes): its hashes of the 5×5 blocks around `block`,
/// column by column from the north-west. Past an edge of the map they are of the blocks on its
/// far side, so ask for blocks two away from every edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapHashes {
    /// The map they are of.
    pub facet: Facet,
    /// Column-major index of the block in the middle.
    pub block: u32,
    /// Fletcher-16 of each block's land and statics.
    pub hashes: [u16; LIVE_HASHES],
}

fn out_of_range(field: &'static str, value: usize) -> ProtocolError {
    ProtocolError::FieldOutOfRange {
        field,
        value: u32::try_from(value).unwrap_or(u32::MAX),
    }
}

fn read_facet(r: &mut PacketReader<'_>) -> Result<Facet, ProtocolError> {
    let id = r.read_u8()?;
    Facet::from_id(id).ok_or_else(|| out_of_range("live map id", usize::from(id)))
}

fn nothing_left(r: &PacketReader<'_>) -> Result<(), ProtocolError> {
    match r.remaining() {
        0 => Ok(()),
        left => Err(out_of_range("0x3F bytes left over", left)),
    }
}

/// Starts a `0x3F`: `block` and `count` are what the first ten bytes after the length hold.
fn header(cap: usize, block: u32, count: u32, command: u8, map: u8) -> PacketWriter {
    let mut w = PacketWriter::dynamic(0x3F, cap);
    w.write_u32_be(block);
    w.write_u32_be(count);
    w.write_zeros(2);
    w.write_u8(command);
    w.write_u8(map);
    w
}

fn check_shard_name(name: &str) -> Result<(), ProtocolError> {
    let fits = (1..=LIVE_SHARD_NAME_MAX).contains(&name.len());
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    if fits && name.bytes().all(plain) {
        Ok(())
    } else {
        Err(out_of_range("0x3F shard name", name.len()))
    }
}

/// Encodes a [`LiveMap`].
pub(crate) fn encode_live_map(live: &LiveMap) -> Result<Vec<u8>, ProtocolError> {
    match live {
        LiveMap::Shard(name) => {
            check_shard_name(name)?;
            let mut w = header(43, 0, 0, COMMAND_SHARD, 0);
            w.write_latin1_fixed(name, LIVE_SHARD_NAME_MAX + 1);
            w.finish()
        }
        LiveMap::Maps(maps) => {
            let bytes = maps.len() * MAP_BYTES;
            // The client counts `count * 7 / 9` maps.
            let count = u32::try_from(bytes.div_ceil(7))
                .map_err(|_| out_of_range("0x3F maps", maps.len()))?;
            let mut w = header(HEADER + bytes, 0, count, COMMAND_MAPS, 0);
            for map in maps {
                w.write_u8(map.facet.id());
                if map.wrap_width > map.size.0 {
                    return Err(out_of_range("0x3F wrap width", usize::from(map.wrap_width)));
                }
                for side in [map.size.0, map.size.1, map.wrap_width, map.size.1] {
                    w.write_u16_be(side);
                }
            }
            w.finish()
        }
        LiveMap::AskHashes { facet, block } => {
            header(HEADER, *block, 0, COMMAND_HASHES, facet.id()).finish()
        }
        LiveMap::Land {
            facet,
            block,
            cells,
        } => {
            let mut w = PacketWriter::fixed(0x40, 201);
            w.write_u32_be(*block);
            w.write_bytes(cells.as_slice());
            w.write_zeros(3);
            w.write_u8(facet.id());
            w.finish()
        }
        LiveMap::Statics {
            facet,
            block,
            records,
        } => {
            if records.len() % LIVE_STATIC_BYTES != 0 {
                return Err(out_of_range("0x3F static bytes", records.len()));
            }
            let count = u32::try_from(records.len() / LIVE_STATIC_BYTES)
                .map_err(|_| out_of_range("0x3F statics", records.len()))?;
            let cap = HEADER + records.len();
            let mut w = header(cap, *block, count, COMMAND_STATICS, facet.id());
            w.write_bytes(records);
            w.finish()
        }
    }
}

/// Encodes the base of each map (`0xBF 0x4E5D`).
pub(crate) fn encode_map_bases(bases: &[MapBase]) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 5 + bases.len() * MAP_BASE_ENTRY_LENGTH);
    w.write_u16_be(MAP_BASE_SUBCOMMAND);
    for base in bases {
        w.write_u8(base.facet.id());
        w.write_u16_be(base.land);
        w.write_i8(base.z);
    }
    w.finish()
}

/// Reads the base of each map, after the `0xBF 0x4E5D` subcommand: as many as the packet holds,
/// and nothing left over.
pub(crate) fn read_map_bases(r: &mut PacketReader<'_>) -> Result<Vec<MapBase>, ProtocolError> {
    let mut bases = Vec::new();
    while r.remaining() >= MAP_BASE_ENTRY_LENGTH {
        bases.push(MapBase {
            facet: read_facet(r)?,
            land: r.read_u16_be()?,
            z: r.read_i8()?,
        });
    }
    nothing_left(r)?;
    Ok(bases)
}

/// Decodes a `0x3F` from the server, after its id.
pub(crate) fn decode_live_map(r: &mut PacketReader<'_>) -> Result<LiveMap, ProtocolError> {
    let _len = r.read_u16_be()?;
    let block = r.read_u32_be()?;
    let count = r.read_u32_be()? as usize;
    r.skip(2)?;
    let live = match r.read_u8()? {
        COMMAND_STATICS => {
            let facet = read_facet(r)?;
            let bytes = count
                .checked_mul(LIVE_STATIC_BYTES)
                .ok_or_else(|| out_of_range("0x3F statics", count))?;
            let records = r.read_bytes(bytes)?.to_vec();
            LiveMap::Statics {
                facet,
                block,
                records,
            }
        }
        COMMAND_MAPS => {
            r.skip(1)?;
            let mut maps = Vec::new();
            while r.remaining() >= MAP_BYTES {
                let facet = read_facet(r)?;
                let size = (r.read_u16_be()?, r.read_u16_be()?);
                let wrap_width = r.read_u16_be()?;
                let wrap_height = r.read_u16_be()?;
                if wrap_height != size.1 || wrap_width > size.0 {
                    return Err(out_of_range("0x3F wrap", usize::from(wrap_height)));
                }
                maps.push(LiveMapSize {
                    facet,
                    size,
                    wrap_width,
                });
            }
            if count.saturating_mul(7) / MAP_BYTES != maps.len() {
                return Err(out_of_range("0x3F maps", count));
            }
            LiveMap::Maps(maps)
        }
        COMMAND_SHARD => {
            r.skip(1)?;
            let name = r.read_latin1_fixed(LIVE_SHARD_NAME_MAX + 1)?;
            check_shard_name(&name)?;
            LiveMap::Shard(name)
        }
        COMMAND_HASHES => LiveMap::AskHashes {
            facet: read_facet(r)?,
            block,
        },
        other => return Err(out_of_range("0x3F command", usize::from(other))),
    };
    nothing_left(r)?;
    Ok(live)
}

/// Decodes a `0x40`, after its id.
pub(crate) fn decode_live_land(r: &mut PacketReader<'_>) -> Result<LiveMap, ProtocolError> {
    let block = r.read_u32_be()?;
    let mut cells = Box::new([0; LIVE_LAND_BYTES]);
    cells.copy_from_slice(r.read_bytes(LIVE_LAND_BYTES)?);
    r.skip(3)?;
    Ok(LiveMap::Land {
        facet: read_facet(r)?,
        block,
        cells,
    })
}

/// Encodes a client's [`MapHashes`].
pub(crate) fn encode_map_hashes(answer: &MapHashes) -> Result<Vec<u8>, ProtocolError> {
    let cap = HEADER + 2 * LIVE_HASHES;
    let mut w = header(cap, answer.block, 0, COMMAND_HASHES, answer.facet.id());
    for hash in answer.hashes {
        w.write_u16_be(hash);
    }
    w.finish()
}

/// Decodes a `0x3F` from a client, after its id. Hashes are its only one.
pub(crate) fn decode_map_hashes(r: &mut PacketReader<'_>) -> Result<MapHashes, ProtocolError> {
    let _len = r.read_u16_be()?;
    let block = r.read_u32_be()?;
    r.skip(6)?;
    let command = r.read_u8()?;
    if command != COMMAND_HASHES {
        return Err(out_of_range(
            "0x3F command from a client",
            usize::from(command),
        ));
    }
    let facet = read_facet(r)?;
    let mut hashes = [0; LIVE_HASHES];
    for hash in &mut hashes {
        *hash = r.read_u16_be()?;
    }
    nothing_left(r)?;
    Ok(MapHashes {
        facet,
        block,
        hashes,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_types::ClientVersion;

    use super::*;
    use crate::{
        ClientPacket, ServerPacket, decode_client_packet, decode_server_packet,
        encode_client_packet, encode_server_packet,
    };

    fn sent(live: LiveMap) -> Vec<u8> {
        encode_server_packet(&ServerPacket::LiveMap(live)).expect("encode")
    }

    fn read(wire: &[u8]) -> Result<ServerPacket, ProtocolError> {
        decode_server_packet(wire, ClientVersion::DEFAULT_CLASSIC_UO)
    }

    fn all() -> Vec<LiveMap> {
        let mut cells = Box::new([0; LIVE_LAND_BYTES]);
        cells[..3].copy_from_slice(&[0x44, 0x02, 0xFB]);
        cells[191] = 7;
        let trammel = LiveMapSize {
            facet: Facet::Trammel,
            size: (7168, 4096),
            wrap_width: 5120,
        };
        let six = [0, 1, 2, 3, 4, 5].map(|id| LiveMapSize {
            facet: Facet::from_id(id).expect("a map"),
            ..trammel
        });
        vec![
            LiveMap::Shard("Rafdonia".to_string()),
            LiveMap::Maps(Vec::new()),
            LiveMap::Maps(vec![trammel]),
            LiveMap::Maps(six.to_vec()),
            LiveMap::AskHashes {
                facet: Facet::Trammel,
                block: 0x0001_0203,
            },
            LiveMap::Land {
                facet: Facet::Trammel,
                block: 0x0001_0203,
                cells,
            },
            LiveMap::Statics {
                facet: Facet::Trammel,
                block: 0x0001_0203,
                records: vec![0xCD, 0x0C, 1, 2, 0xFE, 0x21, 0x04],
            },
            LiveMap::Statics {
                facet: Facet::Felucca,
                block: 0,
                records: Vec::new(),
            },
        ]
    }

    /// The offsets `UltimaLive.cs` seeks to.
    #[test]
    fn the_bytes_are_where_the_client_reads_them() {
        let [shard, _, one, six, ask, land, statics, bare] =
            <[LiveMap; 8]>::try_from(all()).expect("eight").map(sent);
        assert_eq!((shard.len(), shard[13]), (43, 0x02));
        assert_eq!(&shard[15..24], b"Rafdonia\0");

        assert_eq!((one.len(), one[13]), (24, 0x01));
        assert_eq!(one[15..], [1, 0x1C, 0, 0x10, 0, 0x14, 0, 0x10, 0]);
        for (wire, maps) in [(&one, 1), (&six, 6)] {
            let counted = u32::from_be_bytes([wire[7], wire[8], wire[9], wire[10]]) * 7 / 9;
            assert_eq!(counted, maps, "as the client counts them");
        }

        let mut asked = vec![0x3F, 0, 15, 0, 1, 2, 3];
        asked.extend([0, 0, 0, 0, 0, 0, 0xFF, 1]);
        assert_eq!(ask, asked);

        assert_eq!((land.len(), land[0]), (201, 0x40));
        assert_eq!(land[1..5], [0, 1, 2, 3]);
        assert_eq!((&land[5..8], land[196]), (&[0x44, 0x02, 0xFB][..], 7));
        assert_eq!(land[197..], [0, 0, 0, 1]);

        assert_eq!((statics.len(), statics[13], statics[14]), (22, 0x00, 1));
        assert_eq!(statics[3..11], [0, 1, 2, 3, 0, 0, 0, 1]);
        assert_eq!(statics[15..], [0xCD, 0x0C, 1, 2, 0xFE, 0x21, 0x04]);
        assert_eq!((bare.len(), &bare[7..11]), (15, &[0, 0, 0, 0][..]));
    }

    #[test]
    fn every_live_map_packet_roundtrips_and_a_cut_one_errs() {
        for live in all() {
            let wire = sent(live.clone());
            assert_eq!(read(&wire), Ok(ServerPacket::LiveMap(live.clone())));
            for cut in 1..wire.len() {
                assert!(read(&wire[..cut]).is_err(), "{live:?} cut at {cut}");
            }
        }
    }

    #[test]
    fn what_the_client_would_not_take_is_never_sent() {
        let long = "R".repeat(LIVE_SHARD_NAME_MAX + 1);
        for name in ["", "a/b", "..", "a b", "Rafdônia", &long] {
            let live = ServerPacket::LiveMap(LiveMap::Shard(name.to_string()));
            assert!(encode_server_packet(&live).is_err(), "{name:?}");
        }
        let halves = LiveMap::Statics {
            facet: Facet::Felucca,
            block: 0,
            records: vec![0; 8],
        };
        assert!(encode_server_packet(&ServerPacket::LiveMap(halves)).is_err());
        let huge = LiveMap::Statics {
            facet: Facet::Felucca,
            block: 0,
            records: vec![0; 7 * 9_363],
        };
        assert!(encode_server_packet(&ServerPacket::LiveMap(huge)).is_err());
        let wrapped = LiveMap::Maps(vec![LiveMapSize {
            facet: Facet::Trammel,
            size: (2048, 2048),
            wrap_width: 2049,
        }]);
        assert!(encode_server_packet(&ServerPacket::LiveMap(wrapped)).is_err());
    }

    /// One byte of a good packet changed at a time.
    #[test]
    fn a_malformed_live_map_packet_errs() {
        let [_, _, one, _, ask, _, statics, _] =
            <[LiveMap; 8]>::try_from(all()).expect("eight").map(sent);
        for (name, wire, at, byte) in [
            ("more statics than there are", &statics, 7, 0xFF),
            ("fewer statics than there are", &statics, 10, 0),
            ("a map that is not", &statics, 14, 6),
            ("a count that is not of these maps", &one, 10, 9),
            ("a wrap height that is not the map's", &one, 22, 1),
            ("a command that is not", &ask, 13, 0x03),
        ] {
            let mut bad = wire.clone();
            assert_ne!(bad[at], byte, "{name}");
            bad[at] = byte;
            assert!(read(&bad).is_err(), "{name}");
        }
        let mut long = ask.clone();
        long.push(0);
        assert!(read(&long).is_err(), "a byte too many");
    }

    #[test]
    fn hashes_roundtrip_and_anything_else_from_a_client_errs() {
        let mut hashes = [0; LIVE_HASHES];
        for (nth, hash) in (0..).zip(&mut hashes) {
            *hash = 0x0100 + nth;
        }
        let answer = ClientPacket::MapHashes(MapHashes {
            facet: Facet::Trammel,
            block: 0x0001_0203,
            hashes,
        });
        let wire = encode_client_packet(&answer).expect("encode");
        assert_eq!((wire.len(), wire[13], wire[14]), (65, 0xFF, 1));
        assert_eq!(wire[15..19], [0x01, 0x00, 0x01, 0x01]);
        assert_eq!(wire[63..], [0x01, 0x18]);
        assert_eq!(decode_client_packet(&wire), Ok(answer));

        for cut in 1..wire.len() {
            assert!(decode_client_packet(&wire[..cut]).is_err(), "cut at {cut}");
        }
        let mut long = wire.clone();
        long.push(0);
        assert!(decode_client_packet(&long).is_err(), "a byte too many");
        for (at, byte) in [(13, 0x00), (14, 6)] {
            let mut bad = wire.clone();
            bad[at] = byte;
            assert!(decode_client_packet(&bad).is_err(), "byte {at} = {byte}");
        }
    }
}
