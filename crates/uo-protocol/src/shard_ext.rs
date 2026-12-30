//! Shard-extension `0xBF` subcommands (RFC-0017 §3, RFC-0033 §1, RFC-0041 §1, RFC-0066 §6).
//!
//! All shard extensions ride inside dynamic packet `0xBF`, so stock servers, proxies and
//! assistants frame them like any other `0xBF` and skip unknown subcommands.

use uo_types::packet_table::{
    BIM_STRUCTURES_SUBCOMMAND, BODY_SCALE_PAYLOAD_LENGTH, BODY_SCALE_SUBCOMMAND,
    CAPABILITIES_PAYLOAD_LENGTH, CAPABILITIES_SUBCOMMAND, FIELD_OF_VIEW_MAX_CONE,
    FIELD_OF_VIEW_PAYLOAD_LENGTH, FIELD_OF_VIEW_SUBCOMMAND, MAP_BASE_SUBCOMMAND,
    MIASMA_GREY_PAYLOAD_LENGTH, MIASMA_GREY_SUBCOMMAND, SKILLS_EXT_SUBCOMMAND,
};
use uo_types::{BODY_SCALE_MAX, BODY_SCALE_MIN, Capabilities, Serial};

use crate::bim_structures::read_bim_structures;
use crate::codec::{PacketReader, PacketWriter, ProtocolError};
use crate::live_map::read_map_bases;
use crate::skills_ext::{read_skills_ext_client, read_skills_ext_server};
use crate::{ClientPacket, ServerPacket};

/// Decodes shard-extension C→S `0xBF` subcommands (`0x4E54`, `0x4E57`).
pub(crate) fn decode_client_0xbf(
    len: u16,
    subcommand: u16,
    r: &mut PacketReader<'_>,
) -> Result<Option<ClientPacket>, ProtocolError> {
    match subcommand {
        CAPABILITIES_SUBCOMMAND => Ok(Some(ClientPacket::Capabilities {
            announced: read_capabilities(r)?,
        })),
        SKILLS_EXT_SUBCOMMAND => Ok(Some(ClientPacket::SkillsExt(read_skills_ext_client(
            len, r,
        )?))),
        _ => Ok(None),
    }
}

/// Decodes shard-extension S→C `0xBF` subcommands (`0x4E54`..=`0x4E57`).
pub(crate) fn decode_server_0xbf(
    len: u16,
    subcommand: u16,
    r: &mut PacketReader<'_>,
) -> Result<Option<ServerPacket>, ProtocolError> {
    match subcommand {
        CAPABILITIES_SUBCOMMAND => Ok(Some(ServerPacket::CapabilitiesAccepted {
            accepted: read_capabilities(r)?,
        })),
        BODY_SCALE_SUBCOMMAND => {
            let (serial, scale_pct) = read_body_scale(len, r)?;
            Ok(Some(ServerPacket::BodyScale { serial, scale_pct }))
        }
        MIASMA_GREY_SUBCOMMAND => Ok(Some(ServerPacket::MiasmaGrey {
            grey: read_miasma_grey(len, r)?,
        })),
        SKILLS_EXT_SUBCOMMAND => Ok(Some(ServerPacket::SkillsExt(read_skills_ext_server(
            len, r,
        )?))),
        FIELD_OF_VIEW_SUBCOMMAND => {
            let (cone, near) = read_field_of_view(len, r)?;
            Ok(Some(ServerPacket::FieldOfView { cone, near }))
        }
        MAP_BASE_SUBCOMMAND => Ok(Some(ServerPacket::MapBases(read_map_bases(r)?))),
        BIM_STRUCTURES_SUBCOMMAND => Ok(Some(ServerPacket::BimStructures(read_bim_structures(
            len, r,
        )?))),
        _ => Ok(None),
    }
}

/// Reads the capability bitset that follows the `0xBF` `0x4E54` subcommand. The payload is
/// exactly [`CAPABILITIES_PAYLOAD_LENGTH`] bytes; anything longer is malformed, not a newer
/// layout.
pub(crate) fn read_capabilities(r: &mut PacketReader<'_>) -> Result<Capabilities, ProtocolError> {
    let bits = r.read_u32_be()?;
    if r.remaining() != 0 {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF capabilities payload length",
            value: u32::try_from(CAPABILITIES_PAYLOAD_LENGTH + r.remaining()).unwrap_or(u32::MAX),
        });
    }
    Ok(Capabilities(bits))
}

/// Encodes the capability subcommand (`0xBF 0x4E54`); both directions share the layout.
pub(crate) fn encode_capabilities(bits: Capabilities) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 5 + CAPABILITIES_PAYLOAD_LENGTH);
    w.write_u16_be(CAPABILITIES_SUBCOMMAND);
    w.write_u32_be(bits.bits());
    w.finish()
}

/// Validates a body scale percentage against [`BODY_SCALE_MIN`]..=[`BODY_SCALE_MAX`].
fn check_body_scale(scale_pct: u16) -> Result<(), ProtocolError> {
    if !(BODY_SCALE_MIN..=BODY_SCALE_MAX).contains(&scale_pct) {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF body scale",
            value: u32::from(scale_pct),
        });
    }
    Ok(())
}

/// Reads the body scale payload that follows the `0xBF` `0x4E55` subcommand:
/// `[0xBF, 0x00, 0x0B, 0x4E, 0x55, serial(4B BE), scale_pct(2B BE)]` (total 11 bytes).
pub(crate) fn read_body_scale(
    len: u16,
    r: &mut PacketReader<'_>,
) -> Result<(Serial, u16), ProtocolError> {
    let expected_len = 5 + BODY_SCALE_PAYLOAD_LENGTH;
    if usize::from(len) != expected_len {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF body scale packet length",
            value: u32::from(len),
        });
    }
    let serial = r.read_serial()?;
    let scale_pct = r.read_u16_be()?;
    if r.remaining() != 0 {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF body scale payload length",
            value: u32::try_from(BODY_SCALE_PAYLOAD_LENGTH + r.remaining()).unwrap_or(u32::MAX),
        });
    }
    check_body_scale(scale_pct)?;
    Ok((serial, scale_pct))
}

/// Encodes a server-to-client body scale update (`0xBF 0x4E55`, 11 bytes).
pub(crate) fn encode_body_scale(serial: Serial, scale_pct: u16) -> Result<Vec<u8>, ProtocolError> {
    check_body_scale(scale_pct)?;
    let mut w = PacketWriter::dynamic(0xBF, 5 + BODY_SCALE_PAYLOAD_LENGTH);
    w.write_u16_be(BODY_SCALE_SUBCOMMAND);
    w.write_serial(serial);
    w.write_u16_be(scale_pct);
    w.finish()
}

/// Reads the miasma payload that follows the `0xBF` `0x4E56` subcommand:
/// `[0xBF, 0x00, 0x06, 0x4E, 0x56, grey]` (total 6 bytes), `grey` `1` or `0`.
pub(crate) fn read_miasma_grey(len: u16, r: &mut PacketReader<'_>) -> Result<bool, ProtocolError> {
    if usize::from(len) != 5 + MIASMA_GREY_PAYLOAD_LENGTH {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF miasma packet length",
            value: u32::from(len),
        });
    }
    let grey = r.read_u8()?;
    if r.remaining() != 0 {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF miasma payload length",
            value: u32::try_from(MIASMA_GREY_PAYLOAD_LENGTH + r.remaining()).unwrap_or(u32::MAX),
        });
    }
    match grey {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(ProtocolError::FieldOutOfRange {
            field: "0xBF miasma grey",
            value: u32::from(other),
        }),
    }
}

/// Encodes a server-to-client miasma update (`0xBF 0x4E56`, 6 bytes).
pub(crate) fn encode_miasma_grey(grey: bool) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 5 + MIASMA_GREY_PAYLOAD_LENGTH);
    w.write_u16_be(MIASMA_GREY_SUBCOMMAND);
    w.write_u8(u8::from(grey));
    w.finish()
}

/// Validates a cone against [`FIELD_OF_VIEW_MAX_CONE`].
fn check_cone(cone: u16) -> Result<(), ProtocolError> {
    if cone > FIELD_OF_VIEW_MAX_CONE {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF field of view cone",
            value: u32::from(cone),
        });
    }
    Ok(())
}

/// Reads the field of view payload that follows the `0xBF` `0x4E5C` subcommand:
/// `[0xBF, 0x00, 0x08, 0x4E, 0x5C, cone(2B BE), near]` (total 8 bytes).
pub(crate) fn read_field_of_view(
    len: u16,
    r: &mut PacketReader<'_>,
) -> Result<(u16, u8), ProtocolError> {
    if usize::from(len) != 5 + FIELD_OF_VIEW_PAYLOAD_LENGTH {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF field of view packet length",
            value: u32::from(len),
        });
    }
    let cone = r.read_u16_be()?;
    let near = r.read_u8()?;
    if r.remaining() != 0 {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF field of view payload length",
            value: u32::try_from(FIELD_OF_VIEW_PAYLOAD_LENGTH + r.remaining()).unwrap_or(u32::MAX),
        });
    }
    check_cone(cone)?;
    Ok((cone, near))
}

/// Encodes how a player sees (`0xBF 0x4E5C`, 8 bytes).
pub(crate) fn encode_field_of_view(cone: u16, near: u8) -> Result<Vec<u8>, ProtocolError> {
    check_cone(cone)?;
    let mut w = PacketWriter::dynamic(0xBF, 5 + FIELD_OF_VIEW_PAYLOAD_LENGTH);
    w.write_u16_be(FIELD_OF_VIEW_SUBCOMMAND);
    w.write_u16_be(cone);
    w.write_u8(near);
    w.finish()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_types::{BODY_SCALE_MAX, BODY_SCALE_MIN, Capabilities, ClientVersion, Facet, Serial};

    use crate::{
        ClientPacket, MapBase, ProtocolError, ServerPacket, decode_client_packet,
        decode_server_packet, encode_client_packet, encode_server_packet,
    };

    #[test]
    fn map_bases_are_four_bytes_each_and_no_more() {
        let bases = vec![
            MapBase {
                facet: Facet::Felucca,
                land: 0x00A8,
                z: -5,
            },
            MapBase {
                facet: Facet::Trammel,
                land: 0x0244,
                z: 0,
            },
        ];
        let packet = ServerPacket::MapBases(bases);
        let wire = encode_server_packet(&packet).expect("encode");
        assert_eq!(
            wire,
            [
                0xBF, 0x00, 0x0D, 0x4E, 0x5D, 0, 0x00, 0xA8, 0xFB, 1, 0x02, 0x44, 0
            ]
        );
        let version = ClientVersion::DEFAULT_CLASSIC_UO;
        assert_eq!(decode_server_packet(&wire, version), Ok(packet));

        let cut = [0xBF, 0x00, 0x08, 0x4E, 0x5D, 0, 0x00, 0xA8];
        assert!(decode_server_packet(&cut, version).is_err());
        let no_such_map = [0xBF, 0x00, 0x09, 0x4E, 0x5D, 200, 0x00, 0xA8, 0];
        assert!(decode_server_packet(&no_such_map, version).is_err());
    }

    #[test]
    fn capabilities_0xbf_roundtrip_both_directions() {
        let announced = Capabilities::AGENT_SURFACE.union(Capabilities::UI_TREE);
        let wire = encode_client_packet(&ClientPacket::Capabilities { announced })
            .expect("encode C->S capabilities");
        assert_eq!(
            wire,
            vec![0xBF, 0x00, 0x09, 0x4E, 0x54, 0x00, 0x00, 0x00, 0x41]
        );
        assert_eq!(
            decode_client_packet(&wire).expect("decode C->S capabilities"),
            ClientPacket::Capabilities { announced }
        );

        let accepted = Capabilities::AGENT_SURFACE.union(Capabilities::BODY_SCALE);
        let wire = encode_server_packet(&ServerPacket::CapabilitiesAccepted { accepted })
            .expect("encode S->C capabilities");
        assert_eq!(
            wire,
            vec![0xBF, 0x00, 0x09, 0x4E, 0x54, 0x00, 0x00, 0x01, 0x40]
        );
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO)
                .expect("decode S->C capabilities"),
            ServerPacket::CapabilitiesAccepted { accepted }
        );
    }

    #[test]
    fn capabilities_0xbf_keeps_unnamed_bits() {
        let announced = Capabilities(0x8000_0001);
        let wire = encode_client_packet(&ClientPacket::Capabilities { announced }).expect("encode");
        assert_eq!(
            decode_client_packet(&wire).expect("decode"),
            ClientPacket::Capabilities { announced }
        );
    }

    #[test]
    fn capabilities_0xbf_truncated_and_overlong_err() {
        let wire = encode_client_packet(&ClientPacket::Capabilities {
            announced: Capabilities::AGENT_SURFACE,
        })
        .expect("encode");
        // Cuts inside the bitset lose bytes; cuts before it lose the subcommand.
        for cut in 3..wire.len() {
            let err = decode_client_packet(&wire[..cut]).expect_err("a cut payload must err");
            assert!(
                matches!(err, ProtocolError::UnexpectedEof { .. }),
                "cut at {cut}: {err:?}"
            );
            let err = decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO)
                .expect_err("a cut answer must err");
            assert!(
                matches!(err, ProtocolError::UnexpectedEof { .. }),
                "cut at {cut}: {err:?}"
            );
        }

        let mut long = wire.clone();
        long.push(0);
        long[2] = 10;
        assert!(matches!(
            decode_client_packet(&long),
            Err(ProtocolError::FieldOutOfRange { value: 5, .. })
        ));
        assert!(matches!(
            decode_server_packet(&long, ClientVersion::DEFAULT_CLASSIC_UO),
            Err(ProtocolError::FieldOutOfRange { value: 5, .. })
        ));
    }

    #[test]
    fn body_scale_0xbf_4e55_roundtrip_and_bounds() {
        let serial = Serial::new(0x0000_1234);
        let wire = encode_server_packet(&ServerPacket::BodyScale {
            serial,
            scale_pct: 150,
        })
        .expect("encode body scale");
        assert_eq!(
            wire,
            vec![
                0xBF, 0x00, 0x0B, 0x4E, 0x55, 0x00, 0x00, 0x12, 0x34, 0x00, 0x96
            ]
        );
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO)
                .expect("decode body scale"),
            ServerPacket::BodyScale {
                serial,
                scale_pct: 150
            }
        );

        for pct in [BODY_SCALE_MIN, 100, BODY_SCALE_MAX] {
            let w = encode_server_packet(&ServerPacket::BodyScale {
                serial,
                scale_pct: pct,
            })
            .expect("valid edge scale");
            assert_eq!(
                decode_server_packet(&w, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode edge"),
                ServerPacket::BodyScale {
                    serial,
                    scale_pct: pct
                }
            );
        }
    }

    #[test]
    fn body_scale_0xbf_4e55_rejects_malformed_and_out_of_range() {
        let serial = Serial::new(0x0000_0001);
        for bad in [0, 49, 251, u16::MAX] {
            assert!(matches!(
                encode_server_packet(&ServerPacket::BodyScale {
                    serial,
                    scale_pct: bad
                }),
                Err(ProtocolError::FieldOutOfRange {
                    field: "0xBF body scale",
                    ..
                })
            ));
            let mut raw = vec![
                0xBF, 0x00, 0x0B, 0x4E, 0x55, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
            ];
            raw[9..11].copy_from_slice(&bad.to_be_bytes());
            assert!(matches!(
                decode_server_packet(&raw, ClientVersion::DEFAULT_CLASSIC_UO),
                Err(ProtocolError::FieldOutOfRange {
                    field: "0xBF body scale",
                    ..
                })
            ));
        }

        let wire = encode_server_packet(&ServerPacket::BodyScale {
            serial,
            scale_pct: 120,
        })
        .expect("encode");
        for cut in 3..wire.len() {
            assert!(
                decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
                "cut at {cut} must err"
            );
        }

        // Declared header length mismatch (too short or too long).
        let mut bad_len = wire.clone();
        bad_len[2] = 0x0A;
        assert!(matches!(
            decode_server_packet(&bad_len, ClientVersion::DEFAULT_CLASSIC_UO),
            Err(ProtocolError::FieldOutOfRange {
                field: "0xBF body scale packet length",
                value: 10
            })
        ));
        let mut trailing = wire;
        trailing.push(0x00);
        trailing[2] = 0x0C;
        assert!(matches!(
            decode_server_packet(&trailing, ClientVersion::DEFAULT_CLASSIC_UO),
            Err(ProtocolError::FieldOutOfRange {
                field: "0xBF body scale packet length",
                value: 12
            })
        ));
    }

    #[test]
    fn miasma_grey_0xbf_4e56_roundtrip() {
        for (grey, byte) in [(true, 1), (false, 0)] {
            let packet = ServerPacket::MiasmaGrey { grey };
            let wire = encode_server_packet(&packet).expect("encode miasma");
            assert_eq!(wire, vec![0xBF, 0x00, 0x06, 0x4E, 0x56, byte]);
            assert_eq!(
                decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO)
                    .expect("decode miasma"),
                packet
            );
        }
    }

    #[test]
    fn miasma_grey_0xbf_4e56_rejects_malformed_and_out_of_range() {
        let decode = |raw: &[u8]| decode_server_packet(raw, ClientVersion::DEFAULT_CLASSIC_UO);
        for bad in [2, u8::MAX] {
            assert_eq!(
                decode(&[0xBF, 0x00, 0x06, 0x4E, 0x56, bad]),
                Err(ProtocolError::FieldOutOfRange {
                    field: "0xBF miasma grey",
                    value: u32::from(bad),
                })
            );
        }

        let wire = [0xBF, 0x00, 0x06, 0x4E, 0x56, 0x01];
        for cut in 1..wire.len() {
            assert!(
                matches!(
                    decode(&wire[..cut]),
                    Err(ProtocolError::UnexpectedEof { .. })
                ),
                "cut at {cut} must err"
            );
        }

        // A header that says another length, with and without the bytes to back it.
        for raw in [
            &[0xBF, 0x00, 0x05, 0x4E, 0x56][..],
            &[0xBF, 0x00, 0x05, 0x4E, 0x56, 0x01],
            &[0xBF, 0x00, 0x07, 0x4E, 0x56, 0x01, 0x00],
        ] {
            assert_eq!(
                decode(raw),
                Err(ProtocolError::FieldOutOfRange {
                    field: "0xBF miasma packet length",
                    value: u32::from(raw[2]),
                })
            );
        }
        assert_eq!(
            decode(&[0xBF, 0x00, 0x06, 0x4E, 0x56, 0x01, 0x00]),
            Err(ProtocolError::FieldOutOfRange {
                field: "0xBF miasma payload length",
                value: 2,
            })
        );
    }

    #[test]
    fn a_field_of_view_is_0xbf_0x4e5c_and_no_wider_than_all_around() {
        let packet = ServerPacket::FieldOfView { cone: 144, near: 7 };
        let wire = encode_server_packet(&packet).expect("encode");
        assert_eq!(wire, vec![0xBF, 0x00, 0x08, 0x4E, 0x5C, 0x00, 0x90, 0x07]);
        let decode = |raw: &[u8]| decode_server_packet(raw, ClientVersion::new(7, 0, 107, 0));
        assert_eq!(decode(&wire).expect("decode"), packet);
        for cone in [0, 360] {
            let packet = ServerPacket::FieldOfView { cone, near: 0 };
            let wire = encode_server_packet(&packet).expect("encode");
            assert_eq!(decode(&wire).expect("decode"), packet);
        }

        let too_wide = Err(ProtocolError::FieldOutOfRange {
            field: "0xBF field of view cone",
            value: 361,
        });
        let packet = ServerPacket::FieldOfView { cone: 361, near: 7 };
        assert_eq!(encode_server_packet(&packet), too_wide);
        assert_eq!(
            decode(&[0xBF, 0x00, 0x08, 0x4E, 0x5C, 0x01, 0x69, 0x07]).map(|_| Vec::new()),
            too_wide
        );
        for cut in 1..wire.len() {
            assert!(decode(&wire[..cut]).is_err(), "cut at {cut} must err");
        }
        for raw in [
            &[0xBF, 0x00, 0x07, 0x4E, 0x5C, 0x00, 0x90][..],
            &[0xBF, 0x00, 0x09, 0x4E, 0x5C, 0x00, 0x90, 0x07, 0x00],
            &[0xBF, 0x00, 0x08, 0x4E, 0x5C, 0x00, 0x90, 0x07, 0x00],
        ] {
            assert!(decode(raw).is_err(), "{raw:?}");
        }
    }

    #[test]
    fn a_stat_lock_arrow_is_0xbf_0x1a_and_the_answer_0xbf_0x19_type_2() {
        let request = ClientPacket::StatLockRequest {
            stat: uo_types::Stat::Dex,
            lock: uo_types::SkillLock::Down,
        };
        let wire = encode_client_packet(&request).expect("encode");
        assert_eq!(wire, vec![0xBF, 0x00, 0x07, 0x00, 0x1A, 0x01, 0x01]);
        assert_eq!(decode_client_packet(&wire).expect("decode"), request);
        assert!(
            decode_client_packet(&[0xBF, 0x00, 0x07, 0x00, 0x1A, 0x03, 0x00]).is_err(),
            "no fourth stat"
        );
        assert!(
            decode_client_packet(&[0xBF, 0x00, 0x07, 0x00, 0x1A, 0x00, 0x03]).is_err(),
            "no fourth lock"
        );

        let locks = ServerPacket::StatLocks {
            serial: Serial::new(0x0000_0002),
            locks: [
                uo_types::SkillLock::Up,
                uo_types::SkillLock::Down,
                uo_types::SkillLock::Locked,
            ],
        };
        let wire = encode_server_packet(&locks).expect("encode");
        assert_eq!(
            wire,
            vec![
                0xBF,
                0x00,
                0x0C,
                0x00,
                0x19,
                0x02,
                0x00,
                0x00,
                0x00,
                0x02,
                0x00,
                0b0000_0110
            ]
        );
        assert_eq!(
            decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode"),
            locks
        );
    }

    #[test]
    fn other_0xbf_subcommands_stay_general_info() {
        let wire = encode_client_packet(&ClientPacket::GeneralInfo {
            subcommand: 0x0B,
            payload: b"ENU\0".to_vec(),
        })
        .expect("encode");
        assert!(matches!(
            decode_client_packet(&wire).expect("decode"),
            ClientPacket::GeneralInfo {
                subcommand: 0x0B,
                ..
            }
        ));
    }
}
