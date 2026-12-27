use super::*;

#[test]
fn combat_packets_round_trip_with_their_wire_lengths() {
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    let table = uo_types::packet_table::PacketLengthTable::for_version(version);
    let packets = [
        ServerPacket::ChangeCombatant {
            combatant: Serial::new(0x42),
        },
        ServerPacket::Swing {
            attacker: Serial::new(1),
            defender: Serial::new(2),
        },
        ServerPacket::MobileAnimation {
            serial: Serial::new(1),
            action: 31,
            frame_count: 7,
            repeat_count: 1,
            forward: true,
            repeat: false,
            delay: 0,
        },
        ServerPacket::Damage {
            serial: Serial::new(2),
            amount: 7,
        },
        ServerPacket::UpdateHits {
            serial: Serial::new(2),
            hits_max: 25,
            hits: 13,
        },
        ServerPacket::UpdateMana {
            serial: Serial::new(2),
            mana_max: 40,
            mana: 12,
        },
        ServerPacket::UpdateStamina {
            serial: Serial::new(2),
            stam_max: 60,
            stam: 59,
        },
        ServerPacket::DeathAnimation {
            killed: Serial::new(2),
            corpse: Serial::new(0x4000_0010),
        },
        ServerPacket::DeathStatus { action: 2 },
        ServerPacket::PlaySound {
            sound: 0x6B,
            pos: Point3D::new(1500, 1622, -5),
        },
        ServerPacket::GlobalLight { level: 12 },
        ServerPacket::PersonalLight {
            serial: Serial::new(2),
            level: 0,
        },
        ServerPacket::Season {
            season: 1,
            play_sound: true,
        },
        ServerPacket::PlayMusic { music: 9 },
        ServerPacket::SetWeather {
            kind: 2,
            density: 40,
            temperature: 0xF1,
        },
    ];
    for packet in packets {
        let bytes = encode_server_packet(&packet).expect("encode");
        assert_eq!(
            table.get(bytes[0]),
            uo_types::packet_table::PacketLength::Fixed(bytes.len()),
            "0x{:02X}",
            bytes[0]
        );
        assert_eq!(
            decode_server_packet(&bytes, version).expect("decode"),
            packet
        );
    }
    let swing = encode_server_packet(&ServerPacket::Swing {
        attacker: Serial::new(1),
        defender: Serial::new(2),
    })
    .expect("encode");
    assert_eq!(swing, [0x2F, 0, 0, 0, 0, 1, 0, 0, 0, 2]);
    let animation = encode_server_packet(&ServerPacket::MobileAnimation {
        serial: Serial::new(1),
        action: 31,
        frame_count: 7,
        repeat_count: 1,
        forward: true,
        repeat: false,
        delay: 0,
    })
    .expect("encode");
    assert_eq!(
        &animation[11..],
        &[0, 0, 0],
        "forward is a zero reverse flag"
    );
    let sound = encode_server_packet(&ServerPacket::PlaySound {
        sound: 0x6B,
        pos: Point3D::new(0x05DC, 0x0656, -5),
    })
    .expect("encode");
    assert_eq!(
        sound,
        [
            0x54, 1, 0x00, 0x6B, 0, 0, 0x05, 0xDC, 0x06, 0x56, 0xFF, 0xFB
        ],
        "mode 1 plays once; Z is a signed 16-bit value"
    );
    let light = encode_server_packet(&ServerPacket::PersonalLight {
        serial: Serial::new(0x42),
        level: 9,
    })
    .expect("encode");
    assert_eq!(light, [0x4E, 0, 0, 0, 0x42, 9]);
    let season = encode_server_packet(&ServerPacket::Season {
        season: 3,
        play_sound: false,
    })
    .expect("encode");
    assert_eq!(season, [0xBC, 3, 0], "ModernUO SendSeasonChange");
    let music = encode_server_packet(&ServerPacket::PlayMusic { music: 0x1FFF }).expect("encode");
    assert_eq!(music, [0x6D, 0x1F, 0xFF], "ModernUO SendStopMusic");
    let weather = encode_server_packet(&ServerPacket::SetWeather {
        kind: 0,
        density: 70,
        temperature: 15,
    })
    .expect("encode");
    assert_eq!(weather, [0x65, 0, 70, 15], "ModernUO SendWeather");
    let clothing = ServerPacket::CorpseClothing {
        corpse: Serial::new(0x4000_0010),
        items: vec![
            (Layer::Shirt, Serial::new(0x4000_0002)),
            (Layer::Pants, Serial::new(0x4000_0003)),
        ],
    };
    let bytes = encode_server_packet(&clothing).expect("encode");
    assert_eq!(
        bytes,
        [
            0x89, 0, 18, 0x40, 0, 0, 0x10, 0x06, 0x40, 0, 0, 0x02, 0x05, 0x40, 0, 0, 0x03, 0
        ],
        "each layer one past its number, then a zero"
    );
    assert_eq!(
        decode_server_packet(&bytes, version).expect("decode"),
        clothing
    );

    let attack = ClientPacket::AttackRequest {
        serial: Serial::new(0x42),
    };
    let bytes = encode_client_packet(&attack).expect("encode");
    assert_eq!(bytes, [0x05, 0, 0, 0, 0x42]);
    assert_eq!(decode_client_packet(&bytes).expect("decode"), attack);
    assert!(decode_client_packet(&bytes[..4]).is_err(), "truncated 0x05");
}

#[test]
fn server_list_0xa8_uses_reversed_ipv4_and_relay_0x8c_uses_normal_ipv4() {
    let ip = Ipv4Addr::new(127, 0, 0, 1);

    let a8 = ServerPacket::ServerList {
        flags: 0x5D,
        servers: vec![ShardEntry {
            index: 0,
            name: "NotATree".to_string(),
            full_percent: 12,
            time_zone: -3,
            address: ip,
        }],
    };
    let a8_bytes = encode_server_packet(&a8).expect("encode 0xA8");
    assert_eq!(a8_bytes.len(), 46);
    // Last 4 bytes of 0xA8 MUST be [1, 0, 0, 127] (reversed!)
    assert_eq!(&a8_bytes[42..46], &[1, 0, 0, 127]);
    assert_eq!(
        decode_server_packet(&a8_bytes, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode"),
        a8
    );

    let relay = ServerPacket::PlayServerRelay {
        address: ip,
        port: 2593,
        auth_id: 0x1234_5678,
    };
    let relay_bytes = encode_server_packet(&relay).expect("encode 0x8C");
    assert_eq!(relay_bytes.len(), 11);
    // Bytes [1..5] of 0x8C MUST be [127, 0, 0, 1] (normal network order!)
    assert_eq!(&relay_bytes[1..5], &[127, 0, 0, 1]);
    assert_eq!(
        decode_server_packet(&relay_bytes, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode"),
        relay
    );
}

#[test]
fn supported_features_0xb9_respects_version_60142_boundary() {
    let legacy = ServerPacket::SupportedFeatures {
        flags: 0x001F,
        extended: false,
    };
    let legacy_bytes = encode_server_packet(&legacy).expect("encode legacy 0xB9");
    assert_eq!(legacy_bytes.len(), 3);
    assert_eq!(
        decode_server_packet(&legacy_bytes, ClientVersion::CV_6050).expect("decode"),
        legacy
    );

    let modern = ServerPacket::SupportedFeatures {
        flags: 0x0003_801F,
        extended: true,
    };
    let modern_bytes = encode_server_packet(&modern).expect("encode modern 0xB9");
    assert_eq!(modern_bytes.len(), 5);
    assert_eq!(
        decode_server_packet(&modern_bytes, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode"),
        modern
    );
}

#[test]
fn unicode_speech_0xad_handles_both_utf16_and_0xc0_keyword_utf8() {
    let plain = ClientPacket::UnicodeSpeechRequest {
        speech_type: 0x00,
        hue: 0x03B2,
        font: 3,
        lang: "ENU".to_string(),
        keywords: vec![],
        text: "Hail Britannia!".to_string(),
    };
    let raw_plain = encode_client_packet(&plain).expect("encode plain 0xAD");
    assert_eq!(decode_client_packet(&raw_plain).expect("decode"), plain);

    let encoded = ClientPacket::UnicodeSpeechRequest {
        speech_type: 0x00,
        hue: 0x03B2,
        font: 3,
        lang: "ENU".to_string(),
        keywords: vec![0x0002, 0x0017],
        text: "bank guards".to_string(),
    };
    let raw_encoded = encode_client_packet(&encoded).expect("encode keyword 0xAD");
    assert_eq!(decode_client_packet(&raw_encoded).expect("decode"), encoded);
}

#[test]
fn compressed_gump_0xdd_roundtrip() {
    let gump = ServerPacket::CompressedGump {
        serial: Serial::new(0x0000_0001),
        gump_id: 0xCAFE_BABE,
        x: 100,
        y: 120,
        layout: "{ page 0 }{ resizepic 0 0 9200 320 200 }{ text 20 20 0 0 }".to_string(),
        texts: vec!["Welcome to NotATree UO!".to_string()],
    };
    let wire = encode_server_packet(&gump).expect("encode 0xDD");
    assert_eq!(
        decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode 0xDD"),
        gump
    );
}

fn creation(skills: Vec<(u8, u8)>) -> CharacterCreation {
    CharacterCreation {
        name: "Lady Ann".to_string(),
        client_flags: 0x0000_00FF,
        profession: 0,
        gender_race: 3,
        strength: 45,
        dexterity: 35,
        intelligence: 10,
        skills,
        skin_hue: 0x83EA,
        hair_graphic: 0x203C,
        hair_hue: 0x044E,
        beard_graphic: 0,
        beard_hue: 0,
        city_index: 0,
        slot: 2,
        client_ip: 0x7F00_0001,
        shirt_hue: 0x0035,
        pants_hue: 0x0099,
    }
}

#[test]
fn create_character_0xf8_and_0x00_roundtrip() {
    let new = ClientPacket::CreateCharacter(creation(vec![(1, 50), (2, 30), (3, 20), (4, 0)]));
    let wire = encode_client_packet(&new).expect("encode 0xF8");
    assert_eq!(wire.len(), CREATE_CHARACTER_EXTENDED_LENGTH);
    assert_eq!(wire[0], 0xF8);
    // Name at byte 10; the slot is the low half of the u32 at byte 94.
    assert_eq!(&wire[10..18], b"Lady Ann");
    assert_eq!(&wire[94..98], &[0, 0, 0, 2]);
    assert_eq!(decode_client_packet(&wire).expect("decode 0xF8"), new);

    let old = ClientPacket::CreateCharacter(creation(vec![(1, 50), (2, 30), (3, 20)]));
    let wire = encode_client_packet(&old).expect("encode 0x00");
    assert_eq!(wire.len(), CREATE_CHARACTER_LENGTH);
    assert_eq!(wire[0], 0x00);
    assert_eq!(decode_client_packet(&wire).expect("decode 0x00"), old);
}

#[test]
fn delete_character_0x83_roundtrip() {
    let pkt = ClientPacket::DeleteCharacter {
        password: String::new(),
        index: 3,
        client_ip: 0x7F00_0001,
    };
    let wire = encode_client_packet(&pkt).expect("encode 0x83");
    assert_eq!(wire.len(), 39);
    assert_eq!(&wire[31..35], &[0, 0, 0, 3]);
    assert_eq!(decode_client_packet(&wire).expect("decode 0x83"), pkt);
}

#[test]
fn character_screens_server_packets_roundtrip() {
    let v = ClientVersion::DEFAULT_CLASSIC_UO;
    let update = ServerPacket::CharacterListUpdate {
        characters: vec![
            CharacterSlot {
                name: "Ann".to_string(),
            },
            CharacterSlot {
                name: String::new(),
            },
            CharacterSlot {
                name: "Bea".to_string(),
            },
            CharacterSlot::default(),
            CharacterSlot::default(),
        ],
    };
    let wire = encode_server_packet(&update).expect("encode 0x86");
    assert_eq!(wire.len(), 4 + 5 * 60);
    assert_eq!(decode_server_packet(&wire, v).expect("decode 0x86"), update);

    for pkt in [
        ServerPacket::CharacterDeleteRefused {
            reason: DeleteCharacterRefusal::BeingPlayed,
        },
        ServerPacket::PopupMessage {
            popup: LoginPopup::NameInvalid,
        },
        ServerPacket::WornItem {
            serial: Serial::new(0x4000_0001),
            graphic: 0x203C,
            layer: Layer::Hair,
            mobile: Serial::new(0x0000_0001),
            hue: 0x044E,
        },
    ] {
        let wire = encode_server_packet(&pkt).expect("encode");
        assert_eq!(decode_server_packet(&wire, v).expect("decode"), pkt);
    }
    let worn = encode_server_packet(&ServerPacket::WornItem {
        serial: Serial::new(0x4000_0001),
        graphic: 0x203C,
        layer: Layer::Hair,
        mobile: Serial::new(0x0000_0001),
        hue: 0x044E,
    })
    .expect("encode 0x2E");
    assert_eq!(worn.len(), 15);
    assert_eq!(worn[8], 0x0B);
}

#[test]
fn character_packets_reject_truncated_frames() {
    let v = ClientVersion::DEFAULT_CLASSIC_UO;
    let client = [
        encode_client_packet(&ClientPacket::CreateCharacter(creation(vec![
            (1, 50),
            (2, 50),
            (3, 0),
            (4, 0),
        ])))
        .expect("encode 0xF8"),
        encode_client_packet(&ClientPacket::CreateCharacter(creation(vec![
            (1, 50),
            (2, 50),
            (3, 0),
        ])))
        .expect("encode 0x00"),
        encode_client_packet(&ClientPacket::DeleteCharacter {
            password: String::new(),
            index: 1,
            client_ip: 0x7F00_0001,
        })
        .expect("encode 0x83"),
    ];
    for wire in &client {
        // Every cut before the last byte loses a field the decoder needs.
        for cut in 1..wire.len() {
            let err = decode_client_packet(&wire[..cut])
                .expect_err("a truncated character request must err");
            assert!(
                matches!(err, ProtocolError::UnexpectedEof { .. }),
                "0x{:02X} cut at {cut}: {err:?}",
                wire[0]
            );
        }
    }

    let server = [
        encode_server_packet(&ServerPacket::CharacterListUpdate {
            characters: vec![CharacterSlot { name: "Ann".into() }; 5],
        })
        .expect("encode 0x86"),
        encode_server_packet(&ServerPacket::CharacterDeleteRefused {
            reason: DeleteCharacterRefusal::BeingPlayed,
        })
        .expect("encode 0x85"),
        encode_server_packet(&ServerPacket::PopupMessage {
            popup: LoginPopup::CharacterExists,
        })
        .expect("encode 0x53"),
        encode_server_packet(&ServerPacket::WornItem {
            serial: Serial::new(0x4000_0001),
            graphic: 0x1517,
            layer: Layer::Shirt,
            mobile: Serial::new(0x0000_0001),
            hue: 0x30,
        })
        .expect("encode 0x2E"),
    ];
    for wire in &server {
        for cut in 1..wire.len() {
            let err = decode_server_packet(&wire[..cut], v)
                .expect_err("a truncated character reply must err");
            assert!(
                matches!(err, ProtocolError::UnexpectedEof { .. }),
                "0x{:02X} cut at {cut}: {err:?}",
                wire[0]
            );
        }
    }
}

#[test]
fn character_packets_handle_malformed_values() {
    let v = ClientVersion::DEFAULT_CLASSIC_UO;
    // A worn item on a layer the client does not know is refused, not guessed.
    let mut worn = encode_server_packet(&ServerPacket::WornItem {
        serial: Serial::new(0x4000_0001),
        graphic: 0x1517,
        layer: Layer::Shirt,
        mobile: Serial::new(0x0000_0001),
        hue: 0x30,
    })
    .expect("encode 0x2E");
    worn[8] = 0xFF;
    assert!(decode_server_packet(&worn, v).is_err());

    // Unknown refusal and popup codes keep a safe meaning instead of failing.
    assert_eq!(
        decode_server_packet(&[0x85, 0x7F], v).expect("decode 0x85"),
        ServerPacket::CharacterDeleteRefused {
            reason: DeleteCharacterRefusal::BadRequest
        }
    );
    assert_eq!(
        decode_server_packet(&[0x53, 0x7F], v).expect("decode 0x53"),
        ServerPacket::PopupMessage {
            popup: LoginPopup::Other(0x7F)
        }
    );

    // A character list that claims more slots than it carries is cut short.
    let list = encode_server_packet(&ServerPacket::CharacterListUpdate {
        characters: vec![CharacterSlot { name: "Ann".into() }],
    })
    .expect("encode 0x86");
    let mut lying = list;
    lying[3] = 7; // five slots on the wire, seven claimed
    assert!(matches!(
        decode_server_packet(&lying, v),
        Err(ProtocolError::UnexpectedEof { .. })
    ));
}

#[test]
fn healthbar_0x17_round_trips_and_rejects_truncation_and_counts() {
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    let packet = ServerPacket::Healthbar {
        serial: Serial::new(0x42),
        color: HEALTHBAR_POISON,
        value: 3,
    };
    let bytes = encode_server_packet(&packet).expect("encode");
    assert_eq!(
        bytes,
        [0x17, 0, 12, 0, 0, 0, 0x42, 0, 1, 0, 1, 3],
        "ModernUO HealthbarPoison"
    );
    assert_eq!(
        decode_server_packet(&bytes, version).expect("decode"),
        packet
    );
    for len in 0..bytes.len() {
        assert!(
            decode_server_packet(&bytes[..len], version).is_err(),
            "a 0x17 cut at {len} must err"
        );
    }
    let mut two = bytes;
    two[8] = 2;
    assert!(matches!(
        decode_server_packet(&two, version),
        Err(ProtocolError::FieldOutOfRange { .. })
    ));
}

#[test]
fn truncated_packet_returns_clean_error_without_panic() {
    let err = decode_client_packet(&[0xEF, 0x01, 0x02]).expect_err("truncated 0xEF must err");
    assert!(matches!(err, ProtocolError::UnexpectedEof { .. }));
}

fn mobile_incoming(item_hues: bool) -> ServerPacket {
    ServerPacket::MobileIncoming {
        serial: Serial::new(0x0000_0002),
        body: 0x0191,
        pos: Point3D::new(1495, 1629, 10),
        direction: Direction::East,
        hue: 0x83EA,
        flags: 0x40,
        notoriety: Notoriety::Innocent,
        items: vec![
            MobileItem {
                serial: Serial::new(0x4000_0001),
                graphic: 0x203B,
                layer: Layer::Hair,
                hue: 0x044E,
            },
            MobileItem {
                serial: Serial::new(0x4000_0002),
                graphic: 0x1517,
                layer: Layer::Shirt,
                hue: 0,
            },
        ],
        item_hues,
    }
}

#[test]
fn mobile_incoming_roundtrips_in_both_item_formats() {
    let new = ClientVersion::DEFAULT_CLASSIC_UO;
    let old = ClientVersion::CV_70300;
    let wire = encode_server_packet(&mobile_incoming(true)).expect("encode new 0x78");
    // 19-byte header, two 9-byte items, 4-byte terminator.
    assert_eq!(wire.len(), 19 + 2 * 9 + 4);
    assert_eq!(&wire[..3], &[0x78, 0x00, 41]);
    assert_eq!(&wire[wire.len() - 4..], &[0, 0, 0, 0]);
    assert_eq!(decode_server_packet(&wire, new), Ok(mobile_incoming(true)));

    // Before 7.0.33.1 a hue follows only an item whose graphic has bit 0x8000.
    let wire = encode_server_packet(&mobile_incoming(false)).expect("encode old 0x78");
    assert_eq!(wire.len(), 19 + 9 + 7 + 4);
    assert_eq!(&wire[23..25], &[0xA0, 0x3B], "hued hair carries the flag");
    assert_eq!(&wire[32..34], &[0x15, 0x17], "an unhued shirt does not");
    assert_eq!(decode_server_packet(&wire, old), Ok(mobile_incoming(false)));
}

#[test]
fn mobile_incoming_rejects_bad_items_and_truncation() {
    let mut flagged = mobile_incoming(true);
    if let ServerPacket::MobileIncoming { items, .. } = &mut flagged {
        items[0].graphic = 0x8001;
    }
    assert!(matches!(
        encode_server_packet(&flagged),
        Err(ProtocolError::FieldOutOfRange { .. })
    ));

    let wire = encode_server_packet(&mobile_incoming(true)).expect("encode 0x78");
    for cut in 1..wire.len() {
        let err = decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO)
            .expect_err("a truncated 0x78 must err");
        assert!(
            matches!(err, ProtocolError::UnexpectedEof { .. }),
            "cut {cut}: {err:?}"
        );
    }

    let mut bad_layer = wire.clone();
    bad_layer[25] = 0xEE;
    assert!(matches!(
        decode_server_packet(&bad_layer, ClientVersion::DEFAULT_CLASSIC_UO),
        Err(ProtocolError::FieldOutOfRange { .. })
    ));
}

#[test]
fn mobile_incoming_with_nothing_worn_is_header_and_terminator() {
    let naked = ServerPacket::MobileIncoming {
        serial: Serial::new(0x0000_0003),
        body: 0x0190,
        pos: Point3D::new(1, 2, -5),
        direction: Direction::North,
        hue: 0,
        flags: 0,
        notoriety: Notoriety::Murderer,
        items: Vec::new(),
        item_hues: true,
    };
    let wire = encode_server_packet(&naked).expect("encode 0x78");
    assert_eq!(wire.len(), 23);
    assert_eq!(
        decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
        Ok(naked)
    );
}

fn skill(id: u16, base: u16, lock: SkillLock) -> SkillEntry {
    SkillEntry {
        id,
        value: base,
        base,
        lock,
        cap: 1000,
    }
}

#[test]
fn skill_list_0x3a_counts_ids_from_one_and_ends_with_zero() {
    let list = ServerPacket::SkillList {
        skills: vec![
            skill(0, 500, SkillLock::Up),
            skill(57, 300, SkillLock::Locked),
        ],
    };
    let wire = encode_server_packet(&list).expect("encode 0x3A list");
    assert_eq!(
        wire,
        [
            0x3A, 0x00, 0x18, 0x02, // id, length, full list with caps
            0x00, 0x01, 0x01, 0xF4, 0x01, 0xF4, 0x00, 0x03, 0xE8, // skill 0 as 1
            0x00, 0x3A, 0x01, 0x2C, 0x01, 0x2C, 0x02, 0x03, 0xE8, // skill 57 as 58
            0x00, 0x00, // end
        ]
    );
    assert_eq!(
        decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
        Ok(list)
    );

    for cut in 1..wire.len() {
        assert!(
            decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
            "a 0x3A cut at {cut} must err"
        );
    }

    let unsendable = ServerPacket::SkillList {
        skills: vec![skill(u16::MAX, 0, SkillLock::Up)],
    };
    assert!(matches!(
        encode_server_packet(&unsendable),
        Err(ProtocolError::FieldOutOfRange { .. })
    ));
}

#[test]
fn skill_update_0x3a_keeps_the_id_zero_based() {
    let update = ServerPacket::SkillUpdate {
        skill: skill(25, 300, SkillLock::Down),
    };
    let wire = encode_server_packet(&update).expect("encode 0x3A update");
    assert_eq!(
        wire,
        [
            0x3A, 0x00, 0x0D, 0xDF, 0x00, 0x19, 0x01, 0x2C, 0x01, 0x2C, 0x01, 0x03, 0xE8
        ]
    );
    assert_eq!(
        decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
        Ok(update)
    );
    for cut in 1..wire.len() {
        assert!(
            decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
            "a 0x3A update cut at {cut} must err"
        );
    }

    let mut bad_lock = wire.clone();
    bad_lock[10] = 0x03;
    assert!(matches!(
        decode_server_packet(&bad_lock, ClientVersion::DEFAULT_CLASSIC_UO),
        Err(ProtocolError::FieldOutOfRange { .. })
    ));
    let mut bad_type = wire;
    bad_type[3] = 0x05;
    assert!(matches!(
        decode_server_packet(&bad_type, ClientVersion::DEFAULT_CLASSIC_UO),
        Err(ProtocolError::FieldOutOfRange { .. })
    ));
}

#[test]
fn text_command_0x12_reads_the_skill_a_player_uses() {
    let wire = [0x12, 0x00, 0x09, 0x24, b'2', b'1', b' ', b'0', 0x00];
    let packet = decode_client_packet(&wire).expect("decode 0x12");
    assert_eq!(
        packet,
        ClientPacket::TextCommand {
            kind: TEXT_COMMAND_USE_SKILL,
            text: "21 0".to_string(),
        }
    );
    assert_eq!(packet.used_skill(), Some(21));
    assert_eq!(encode_client_packet(&packet).expect("encode 0x12"), wire);
    let door = ClientPacket::TextCommand {
        kind: 0x58,
        text: String::new(),
    };
    assert_eq!(door.used_skill(), None);
    let junk = ClientPacket::TextCommand {
        kind: TEXT_COMMAND_USE_SKILL,
        text: "hide".to_string(),
    };
    assert_eq!(junk.used_skill(), None);
    assert!(decode_client_packet(&wire[..3]).is_err());
}

#[test]
fn skill_lock_request_0x3a_round_trips_and_rejects_unknown_locks() {
    let request = ClientPacket::SkillLockRequest {
        skill: 25,
        lock: SkillLock::Locked,
    };
    let wire = encode_client_packet(&request).expect("encode 0x3A request");
    assert_eq!(wire, [0x3A, 0x00, 0x06, 0x00, 0x19, 0x02]);
    assert_eq!(decode_client_packet(&wire), Ok(request));

    assert!(matches!(
        decode_client_packet(&[0x3A, 0x00, 0x06, 0x00, 0x19, 0x07]),
        Err(ProtocolError::FieldOutOfRange { .. })
    ));
    for cut in 1..wire.len() {
        assert!(decode_client_packet(&wire[..cut]).is_err(), "cut {cut}");
    }
}

#[test]
fn status_request_0x34_reads_the_type_and_serial() {
    let wire = [0x34, 0xED, 0xED, 0xED, 0xED, 0x05, 0x00, 0x00, 0x00, 0x01];
    let skills = ClientPacket::StatusRequest {
        request: StatusRequest::Skills,
        serial: Serial(1),
    };
    assert_eq!(decode_client_packet(&wire), Ok(skills.clone()));
    assert_eq!(encode_client_packet(&skills).expect("encode 0x34"), wire);
    for cut in 1..wire.len() {
        assert!(
            decode_client_packet(&wire[..cut]).is_err(),
            "a 0x34 cut at {cut} must err"
        );
    }

    let mut status = wire;
    status[5] = 0x04;
    assert_eq!(
        decode_client_packet(&status),
        Ok(ClientPacket::StatusRequest {
            request: StatusRequest::Status,
            serial: Serial(1),
        })
    );
    let mut odd = wire;
    odd[5] = 0x09;
    let decoded = decode_client_packet(&odd);
    assert_eq!(
        decoded,
        Ok(ClientPacket::StatusRequest {
            request: StatusRequest::Other(0x09),
            serial: Serial(1),
        })
    );
    assert_eq!(
        encode_client_packet(&decoded.expect("decoded")).expect("encode"),
        odd
    );
}

#[test]
fn target_0x6c_round_trips_both_ways_and_tells_a_cancel() {
    let ask = ServerPacket::TargetCursor {
        ground: false,
        cursor: 0x0102_0304,
        flags: TargetFlags::Beneficial,
    };
    let wire = encode_server_packet(&ask).expect("encode 0x6C");
    let mut expected = vec![0x6C, 0, 1, 2, 3, 4, 2];
    expected.extend([0; 12]);
    assert_eq!(wire, expected);
    assert_eq!(
        decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
        Ok(ask)
    );
    let mut odd = wire.clone();
    odd[6] = 9;
    assert!(
        decode_server_packet(&odd, ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
        "unknown flags"
    );

    // ClassicUO's Send_TargetObject: z as a sign-extended 16-bit value.
    let object = [
        0x6C, 0, 0, 0, 0, 7, 2, 0, 0, 0, 0x2A, 0x05, 0xDC, 0x06, 0x56, 0xFF, 0xFB, 0, 0,
    ];
    let answer = ClientPacket::TargetResponse {
        cursor_type: TARGET_OBJECT,
        cursor: 7,
        flags: 2,
        serial: Serial(0x2A),
        x: 0x05DC,
        y: 0x0656,
        z: -5,
        graphic: 0,
    };
    assert_eq!(decode_client_packet(&object), Ok(answer.clone()));
    assert_eq!(encode_client_packet(&answer).expect("encode"), object);
    assert!(!answer.is_target_cancel());

    // ClassicUO's Send_TargetCancel.
    let cancel = [
        0x6C, 0, 0, 0, 0, 7, 3, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0,
    ];
    let decoded = decode_client_packet(&cancel).expect("decode cancel");
    assert!(decoded.is_target_cancel());
    assert_eq!(encode_client_packet(&decoded).expect("encode"), cancel);
    let mut escape = cancel;
    escape[6] = 2;
    assert!(
        decode_client_packet(&escape)
            .expect("decode")
            .is_target_cancel(),
        "ModernUO's test: no serial and x, y at -1"
    );

    for cut in 1..object.len() {
        assert!(
            decode_client_packet(&object[..cut]).is_err(),
            "0x6C cut {cut}"
        );
        assert!(
            decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
            "server 0x6C cut {cut}"
        );
    }
}

#[test]
fn a_gump_answer_carries_its_button_switches_and_texts() {
    // ClassicUO's Send_GumpResponse: two switches on and one text entry "Hi".
    let wire = [
        0xB1, 0x00, 0x27, // id and length
        0x00, 0x00, 0x00, 0x01, // serial
        0x00, 0x00, 0x01, 0x2C, // gump id
        0x00, 0x00, 0x00, 0x05, // button
        0x00, 0x00, 0x00, 0x02, // switch count
        0x00, 0x00, 0x00, 0x0A, 0x00, 0x00, 0x00, 0x0B, // switches
        0x00, 0x00, 0x00, 0x01, // text count
        0x00, 0x03, 0x00, 0x02, 0x00, 0x48, 0x00, 0x69, // id 3, two units, "Hi"
    ];
    assert_eq!(
        usize::from(u16::from_be_bytes([wire[1], wire[2]])),
        wire.len()
    );
    let answer = ClientPacket::GumpResponse {
        serial: Serial(1),
        gump_id: 300,
        button: 5,
        switches: vec![10, 11],
        texts: vec![GumpTextEntry {
            id: 3,
            text: "Hi".to_string(),
        }],
    };
    assert_eq!(decode_client_packet(&wire), Ok(answer.clone()));
    assert_eq!(encode_client_packet(&answer).expect("encode"), wire);

    let closed = ClientPacket::GumpResponse {
        serial: Serial(1),
        gump_id: 300,
        button: 0,
        switches: Vec::new(),
        texts: Vec::new(),
    };
    let closed_wire = encode_client_packet(&closed).expect("encode closed");
    assert_eq!(closed_wire.len(), 23);
    assert_eq!(decode_client_packet(&closed_wire), Ok(closed));

    for cut in 1..wire.len() {
        assert!(
            decode_client_packet(&wire[..cut]).is_err(),
            "0xB1 cut {cut}"
        );
    }
    let mut too_many = wire;
    too_many[18] = 0x09;
    assert!(
        decode_client_packet(&too_many).is_err(),
        "more switches than the frame holds"
    );
}

#[test]
fn double_click_0x06_splits_off_the_paperdoll_bit() {
    let plain = [0x06, 0x00, 0x00, 0x00, 0x05];
    let use_it = ClientPacket::DoubleClick {
        serial: Serial(5),
        paperdoll: false,
    };
    assert_eq!(decode_client_packet(&plain), Ok(use_it.clone()));
    assert_eq!(encode_client_packet(&use_it).expect("encode 0x06"), plain);

    let own = [0x06, 0x80, 0x00, 0x00, 0x01];
    let paperdoll = ClientPacket::DoubleClick {
        serial: Serial(1),
        paperdoll: true,
    };
    assert_eq!(decode_client_packet(&own), Ok(paperdoll.clone()));
    assert_eq!(encode_client_packet(&paperdoll).expect("encode 0x06"), own);

    for cut in 1..plain.len() {
        assert!(
            decode_client_packet(&plain[..cut]).is_err(),
            "0x06 cut {cut}"
        );
    }
}

#[test]
fn single_click_0x09_round_trips() {
    let wire = [0x09, 0x00, 0x00, 0x00, 0x2A];
    let click = ClientPacket::SingleClick { serial: Serial(42) };
    assert_eq!(decode_client_packet(&wire), Ok(click.clone()));
    assert_eq!(encode_client_packet(&click).expect("encode 0x09"), wire);
    for cut in 1..wire.len() {
        assert!(
            decode_client_packet(&wire[..cut]).is_err(),
            "0x09 cut {cut}"
        );
    }
}

#[test]
fn open_paperdoll_0x88_is_66_bytes_with_flags_last() {
    let paperdoll = ServerPacket::OpenPaperdoll {
        serial: Serial(1),
        text: "Aldric".to_string(),
        war_mode: true,
        can_lift: true,
    };
    let wire = encode_server_packet(&paperdoll).expect("encode 0x88");
    assert_eq!(wire.len(), 66);
    assert_eq!(&wire[..5], &[0x88, 0x00, 0x00, 0x00, 0x01]);
    assert_eq!(&wire[5..11], b"Aldric");
    assert!(wire[11..65].iter().all(|&b| b == 0));
    assert_eq!(wire[65], 0x03);
    assert_eq!(
        decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
        Ok(paperdoll)
    );

    let long = ServerPacket::OpenPaperdoll {
        serial: Serial(1),
        text: "x".repeat(80),
        war_mode: false,
        can_lift: false,
    };
    let wire = encode_server_packet(&long).expect("encode a long 0x88");
    assert_eq!(wire.len(), 66, "the text is cut at 60 bytes");
    assert_eq!(wire[65], 0x00);
    for cut in 1..wire.len() {
        assert!(
            decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
            "0x88 cut {cut}"
        );
    }
}

fn own_status() -> ServerPacket {
    ServerPacket::MobileStatus {
        serial: Serial(1),
        name: "Aldric".to_string(),
        hits: 60,
        hits_max: 70,
        can_rename: false,
        details: Some(StatusDetails {
            female: true,
            strength: 45,
            dexterity: 35,
            intelligence: 10,
            stamina: 35,
            stamina_max: 35,
            mana: 10,
            mana_max: 10,
            gold: 0x0102_0304,
            weight_max: 197,
            race: 1,
            stat_cap: 225,
            followers_max: 5,
            ..StatusDetails::default()
        }),
    }
}

#[test]
fn mobile_status_0x11_writes_version_5_for_the_own_bar() {
    let status = own_status();
    let wire = encode_server_packet(&status).expect("encode 0x11");
    assert_eq!(wire.len(), 91, "ModernUO's version-5 length");
    assert_eq!(&wire[..3], &[0x11, 0x00, 0x5B]);
    assert_eq!(&wire[7..13], b"Aldric");
    assert_eq!(&wire[37..43], &[0x00, 0x3C, 0x00, 0x46, 0x00, 0x05]);
    assert_eq!(wire[43], 0x01, "female");
    assert_eq!(&wire[44..46], &[0x00, 45], "strength");
    assert_eq!(&wire[58..62], &[0x01, 0x02, 0x03, 0x04], "gold");
    assert_eq!(&wire[66..69], &[0x00, 197, 0x01], "max weight, race");
    assert_eq!(
        &wire[69..73],
        &[0x00, 225, 0x00, 0x05],
        "stat cap, followers"
    );
    assert_eq!(
        decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
        Ok(status)
    );
    for cut in 1..wire.len() {
        assert!(
            decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
            "0x11 cut {cut}"
        );
    }
    let mut odd_version = wire;
    odd_version[42] = 0x03;
    assert!(matches!(
        decode_server_packet(&odd_version, ClientVersion::DEFAULT_CLASSIC_UO),
        Err(ProtocolError::FieldOutOfRange { .. })
    ));
}

#[test]
fn mobile_status_0x11_writes_version_0_for_another_bar() {
    let other = ServerPacket::MobileStatus {
        serial: Serial(2),
        name: "Bo".to_string(),
        hits: 25,
        hits_max: 25,
        can_rename: false,
        details: None,
    };
    let wire = encode_server_packet(&other).expect("encode compact 0x11");
    assert_eq!(wire.len(), 43);
    assert_eq!(&wire[..3], &[0x11, 0x00, 0x2B]);
    assert_eq!(wire[42], 0x00);
    assert_eq!(
        decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
        Ok(other)
    );
    for cut in 1..wire.len() {
        assert!(
            decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
            "compact 0x11 cut {cut}"
        );
    }
}

fn contained_item(serial: u32, grid_index: u8) -> ContainedItem {
    ContainedItem {
        serial: Serial::new(serial),
        graphic: 0x0EED,
        amount: 250,
        x: 0x4F,
        y: 0x6A,
        grid_index,
        container: Serial::new(0x4000_0001),
        hue: 0x0481,
    }
}

#[test]
fn open_container_0x24_adds_the_high_seas_trailer_from_7_0_9_0() {
    let legacy = ServerPacket::OpenContainer {
        serial: Serial::new(0x4000_0001),
        gump: 0x003C,
        high_seas: false,
    };
    let wire = encode_server_packet(&legacy).expect("encode 0x24");
    assert_eq!(wire, [0x24, 0x40, 0x00, 0x00, 0x01, 0x00, 0x3C]);
    assert_eq!(wire.len(), OPEN_CONTAINER_LENGTH);
    assert_eq!(
        decode_server_packet(&wire, ClientVersion::new(7, 0, 8, 99)),
        Ok(legacy)
    );

    let high_seas = ServerPacket::OpenContainer {
        serial: Serial::new(0x4000_0001),
        gump: 0x003C,
        high_seas: true,
    };
    let wire = encode_server_packet(&high_seas).expect("encode 0x24 HS");
    assert_eq!(wire.len(), OPEN_CONTAINER_HIGH_SEAS_LENGTH);
    assert_eq!(&wire[7..], &[0x00, 0x7D]);
    assert_eq!(
        decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
        Ok(high_seas)
    );
    for cut in 1..wire.len() {
        assert!(
            decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
            "0x24 cut {cut}"
        );
    }
}

#[test]
fn container_item_0x25_writes_the_grid_index_from_6_0_1_7() {
    let grid = ServerPacket::ContainerItem {
        item: contained_item(0x4000_0002, 3),
        grid: true,
    };
    let wire = encode_server_packet(&grid).expect("encode 0x25 grid");
    assert_eq!(wire.len(), ADD_ITEM_TO_CONTAINER_GRID_LENGTH);
    assert_eq!(&wire[..5], &[0x25, 0x40, 0x00, 0x00, 0x02]);
    assert_eq!(&wire[7..14], &[0x00, 0x00, 0xFA, 0x00, 0x4F, 0x00, 0x6A]);
    assert_eq!(wire[14], 3, "grid index before the container");
    assert_eq!(&wire[15..19], &[0x40, 0x00, 0x00, 0x01]);
    assert_eq!(
        decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
        Ok(grid)
    );

    let legacy = ServerPacket::ContainerItem {
        item: contained_item(0x4000_0002, 0),
        grid: false,
    };
    let old = ClientVersion::new(6, 0, 1, 6);
    let wire = encode_server_packet(&legacy).expect("encode 0x25");
    assert_eq!(wire.len(), ADD_ITEM_TO_CONTAINER_LENGTH);
    assert_eq!(&wire[14..18], &[0x40, 0x00, 0x00, 0x01]);
    assert_eq!(decode_server_packet(&wire, old), Ok(legacy));
    for cut in 1..wire.len() {
        assert!(
            decode_server_packet(&wire[..cut], old).is_err(),
            "0x25 cut {cut}"
        );
    }
}

#[test]
fn container_contents_0x3c_counts_its_items() {
    for (grid, version) in [
        (true, ClientVersion::DEFAULT_CLASSIC_UO),
        (false, ClientVersion::new(5, 0, 9, 0)),
    ] {
        let index = u8::from(grid);
        let packet = ServerPacket::ContainerContents {
            items: vec![
                contained_item(0x4000_0002, index),
                contained_item(0x4000_0003, index),
            ],
            grid,
        };
        let wire = encode_server_packet(&packet).expect("encode 0x3C");
        let each = if grid { 20 } else { 19 };
        assert_eq!(wire.len(), 5 + 2 * each);
        assert_eq!(&wire[..5], &[0x3C, 0x00, 5 + 2 * each as u8, 0x00, 0x02]);
        assert_eq!(decode_server_packet(&wire, version), Ok(packet));
        for cut in 1..wire.len() {
            assert!(
                decode_server_packet(&wire[..cut], version).is_err(),
                "0x3C cut {cut}"
            );
        }
    }
    let empty = ServerPacket::ContainerContents {
        items: Vec::new(),
        grid: true,
    };
    let wire = encode_server_packet(&empty).expect("encode empty 0x3C");
    assert_eq!(wire, [0x3C, 0x00, 0x05, 0x00, 0x00]);
    assert_eq!(
        decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO),
        Ok(empty)
    );
    // A count the length does not hold is refused, not read past.
    let mut lying = wire;
    lying[4] = 0x01;
    assert!(decode_server_packet(&lying, ClientVersion::DEFAULT_CLASSIC_UO).is_err());
}

#[test]
fn vendor_sell_list_0x9e() {
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    let list = ServerPacket::VendorSellList {
        vendor: Serial::new(0x0000_0042),
        offers: vec![VendorSellOffer {
            serial: Serial::new(0x4000_0007),
            graphic: 0x0F6B,
            hue: 0,
            amount: 3,
            price: 4,
            name: "torch".to_string(),
        }],
    };
    let wire = encode_server_packet(&list).expect("encode 0x9E");
    assert_eq!(wire.len(), 9 + 14 + 5);
    assert_eq!(
        &wire[..9],
        &[0x9E, 0x00, 28, 0x00, 0x00, 0x00, 0x42, 0x00, 0x01]
    );
    assert_eq!(
        &wire[9..],
        &[
            0x40, 0x00, 0x00, 0x07, 0x0F, 0x6B, 0, 0, 0, 3, 0, 4, 0, 5, b't', b'o', b'r', b'c',
            b'h'
        ]
    );
    assert_eq!(decode_server_packet(&wire, version), Ok(list));
    for cut in 1..wire.len() {
        assert!(
            decode_server_packet(&wire[..cut], version).is_err(),
            "0x9E cut {cut}"
        );
    }
}

#[test]
fn vendor_buy_list_0x74_and_end_vendor_buy_0x3b() {
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    let list = ServerPacket::VendorBuyList {
        container: Serial::new(0x7F00_0000),
        wares: vec![
            VendorWare {
                price: 8,
                name: "torch".to_string(),
            },
            VendorWare {
                price: 1_000,
                name: "1041361".to_string(),
            },
        ],
    };
    let wire = encode_server_packet(&list).expect("encode 0x74");
    assert_eq!(wire.len(), 8 + (4 + 1 + 6) + (4 + 1 + 8));
    assert_eq!(&wire[..8], &[0x74, 0x00, 32, 0x7F, 0x00, 0x00, 0x00, 0x02]);
    assert_eq!(
        &wire[8..19],
        &[0, 0, 0, 8, 6, b't', b'o', b'r', b'c', b'h', 0]
    );
    assert_eq!(decode_server_packet(&wire, version), Ok(list));
    for cut in 1..wire.len() {
        assert!(
            decode_server_packet(&wire[..cut], version).is_err(),
            "0x74 cut {cut}"
        );
    }

    let end = ServerPacket::EndVendorBuy {
        vendor: Serial::new(0x0000_0042),
    };
    let wire = encode_server_packet(&end).expect("encode 0x3B");
    assert_eq!(wire, [0x3B, 0x00, 0x08, 0x00, 0x00, 0x00, 0x42, 0x00]);
    assert_eq!(decode_server_packet(&wire, version), Ok(end));
}

#[test]
fn secure_trade_0x6f_both_ways() {
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    let open = ServerPacket::TradeOpen {
        partner: Serial::new(0x0000_0002),
        mine: Serial::new(0x7E00_0000),
        theirs: Serial::new(0x7E00_0001),
        name: "Bob".to_string(),
    };
    let wire = encode_server_packet(&open).expect("encode 0x6F open");
    assert_eq!(wire.len(), 47, "ModernUO DisplaySecureTrade");
    assert_eq!(&wire[..4], &[0x6F, 0x00, 47, 0]);
    assert_eq!(&wire[16..20], &[1, b'B', b'o', b'b']);
    assert_eq!(decode_server_packet(&wire, version), Ok(open));

    let checks = ServerPacket::TradeChecks {
        container: Serial::new(0x7E00_0000),
        mine: true,
        theirs: false,
    };
    let wire = encode_server_packet(&checks).expect("encode 0x6F update");
    assert_eq!(
        wire,
        [0x6F, 0, 17, 2, 0x7E, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0]
    );
    assert_eq!(decode_server_packet(&wire, version), Ok(checks));
    let close = ServerPacket::TradeClose {
        container: Serial::new(0x7E00_0000),
    };
    let wire = encode_server_packet(&close).expect("encode 0x6F close");
    assert_eq!(wire.len(), 17);
    assert_eq!(decode_server_packet(&wire, version), Ok(close));

    // ClassicUO's Send_TradeResponse: action, container, then the state or the gold.
    let container = Serial::new(0x7E00_0001);
    for action in [
        TradeAction::Cancel,
        TradeAction::Accept(true),
        TradeAction::Accept(false),
        TradeAction::Gold {
            gold: 1_500,
            platinum: 2,
        },
    ] {
        let packet = ClientPacket::SecureTrade { container, action };
        let wire = encode_client_packet(&packet).expect("encode client 0x6F");
        assert_eq!(decode_client_packet(&wire), Ok(packet));
    }
    let accept = [0x6F, 0, 12, 2, 0x7E, 0, 0, 1, 0, 0, 0, 1];
    assert_eq!(
        decode_client_packet(&accept),
        Ok(ClientPacket::SecureTrade {
            container,
            action: TradeAction::Accept(true),
        })
    );
    assert!(decode_client_packet(&[0x6F, 0, 8, 9, 0x7E, 0, 0, 1]).is_err());
}

#[test]
fn party_0xbf_0x06_both_ways() {
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    let (ann, bob) = (Serial::new(1), Serial::new(2));
    let list = ServerPacket::PartyMembers {
        members: vec![ann, bob],
    };
    let wire = encode_server_packet(&list).expect("encode member list");
    assert_eq!(
        wire,
        [0xBF, 0, 15, 0, 6, 1, 2, 0, 0, 0, 1, 0, 0, 0, 2],
        "ModernUO PartyMemberList"
    );
    assert_eq!(decode_server_packet(&wire, version), Ok(list));
    let removed = ServerPacket::PartyRemoved {
        removed: bob,
        members: vec![ann],
    };
    let wire = encode_server_packet(&removed).expect("encode remove");
    assert_eq!(wire.len(), 11 + 4);
    assert_eq!(decode_server_packet(&wire, version), Ok(removed));
    let text = ServerPacket::PartyText {
        from: ann,
        text: "hi".to_string(),
        private: false,
    };
    let wire = encode_server_packet(&text).expect("encode text");
    assert_eq!(wire.len(), 12 + 4);
    assert_eq!(&wire[5..10], &[4, 0, 0, 0, 1]);
    assert_eq!(decode_server_packet(&wire, version), Ok(text));
    let invite = ServerPacket::PartyInvite { leader: ann };
    let wire = encode_server_packet(&invite).expect("encode invite");
    assert_eq!(wire, [0xBF, 0, 10, 0, 6, 7, 0, 0, 0, 1]);
    assert_eq!(decode_server_packet(&wire, version), Ok(invite));

    for request in [
        PartyRequest::Add,
        PartyRequest::Remove(bob),
        PartyRequest::Tell {
            to: bob,
            text: "psst".to_string(),
        },
        PartyRequest::Say("all of you".to_string()),
        PartyRequest::CanLoot(true),
        PartyRequest::Accept(ann),
        PartyRequest::Decline(ann),
    ] {
        let packet = ClientPacket::Party(request);
        let wire = encode_client_packet(&packet).expect("encode party request");
        assert_eq!(decode_client_packet(&wire), Ok(packet));
    }
    // ClassicUO's Send_PartyInviteRequest: command 1 and a zero serial.
    assert_eq!(
        decode_client_packet(&[0xBF, 0, 10, 0, 6, 1, 0, 0, 0, 0]),
        Ok(ClientPacket::Party(PartyRequest::Add))
    );
    assert!(decode_client_packet(&[0xBF, 0, 6, 0, 6, 0x0B]).is_err());
}

fn ground_item(direction: u8, hue: u16, flags: u8) -> GroundItem {
    GroundItem {
        serial: Serial::new(0x4000_0123),
        graphic: 0x0EED,
        amount: 250,
        pos: Point3D::new(1434, 1699, -2),
        direction,
        hue,
        flags,
    }
}

#[test]
fn world_item_layout_follows_the_client_version() {
    assert_eq!(
        WorldItemLayout::for_version(ClientVersion::new(6, 0, 14, 2)),
        WorldItemLayout::Legacy
    );
    assert_eq!(
        WorldItemLayout::for_version(ClientVersion::CV_7000),
        WorldItemLayout::StygianAbyss
    );
    assert_eq!(
        WorldItemLayout::for_version(ClientVersion::new(7, 0, 8, 99)),
        WorldItemLayout::StygianAbyss
    );
    assert_eq!(
        WorldItemLayout::for_version(ClientVersion::CV_7090),
        WorldItemLayout::HighSeas
    );
    assert_eq!(
        WorldItemLayout::for_version(ClientVersion::DEFAULT_CLASSIC_UO),
        WorldItemLayout::HighSeas
    );
}

#[test]
fn world_item_round_trips_in_every_layout() {
    for (layout, version) in [
        (WorldItemLayout::Legacy, ClientVersion::new(6, 0, 14, 2)),
        (WorldItemLayout::StygianAbyss, ClientVersion::CV_7000),
        (WorldItemLayout::HighSeas, ClientVersion::DEFAULT_CLASSIC_UO),
    ] {
        for item in [ground_item(0, 0, 0), ground_item(3, 0x0481, 0x20)] {
            let pkt = ServerPacket::WorldItem { item, layout };
            let wire = encode_server_packet(&pkt).expect("encode world item");
            assert_eq!(
                decode_server_packet(&wire, version).expect("decode world item"),
                pkt,
                "{layout:?}"
            );
        }
    }
}

#[test]
fn legacy_world_item_0x1a_flags_its_optional_fields() {
    let bare = encode_server_packet(&ServerPacket::WorldItem {
        item: ground_item(0, 0, 0),
        layout: WorldItemLayout::Legacy,
    })
    .expect("encode bare 0x1A");
    assert_eq!(
        bare,
        [
            0x1A, 0x00, 0x10, // id, length 16
            0xC0, 0x00, 0x01, 0x23, // serial with the amount bit
            0x0E, 0xED, // graphic
            0x00, 0xFA, // amount
            0x05, 0x9A, // x, no direction
            0x06, 0xA3, // y, no hue, no flags
            0xFE, // z
        ]
    );

    let full = encode_server_packet(&ServerPacket::WorldItem {
        item: ground_item(3, 0x0481, 0x20),
        layout: WorldItemLayout::Legacy,
    })
    .expect("encode full 0x1A");
    assert_eq!(
        full,
        [
            0x1A, 0x00, 0x14, // id, length 20
            0xC0, 0x00, 0x01, 0x23, // serial with the amount bit
            0x0E, 0xED, // graphic
            0x00, 0xFA, // amount
            0x85, 0x9A, // x with the direction bit
            0xC6, 0xA3, // y with the hue and flags bits
            0x03, // direction
            0xFE, // z
            0x04, 0x81, // hue
            0x20, // flags
        ]
    );
}

#[test]
fn legacy_world_item_0x1a_reads_what_other_servers_write() {
    // No amount (reads as one) and a graphic increment, as ClassicUO accepts.
    let wire = [
        0x1A, 0x00, 0x0F, // id, length 15
        0x40, 0x00, 0x00, 0x07, // serial, no amount bit
        0x8E, 0xE9, 0x02, // graphic 0x0EE9 with the increment bit, plus 2
        0x00, 0x10, // x
        0x00, 0x20, // y
        0x05, // z
    ];
    let pkt = decode_server_packet(&wire, ClientVersion::new(5, 0, 9, 0)).expect("decode");
    assert_eq!(
        pkt,
        ServerPacket::WorldItem {
            item: GroundItem {
                serial: Serial::new(0x4000_0007),
                graphic: 0x0EEB,
                amount: 1,
                pos: Point3D::new(0x10, 0x20, 5),
                direction: 0,
                hue: 0,
                flags: 0,
            },
            layout: WorldItemLayout::Legacy,
        }
    );
}

#[test]
fn world_item_0xf3_lengths_come_from_the_packet_table() {
    let item = ground_item(3, 0x0481, 0x20);
    for (layout, version) in [
        (WorldItemLayout::StygianAbyss, ClientVersion::CV_7000),
        (WorldItemLayout::HighSeas, ClientVersion::CV_7090),
    ] {
        let wire =
            encode_server_packet(&ServerPacket::WorldItem { item, layout }).expect("encode 0xF3");
        assert_eq!(
            uo_types::packet_table::PacketLengthTable::for_version(version).get(0xF3),
            uo_types::packet_table::PacketLength::Fixed(wire.len()),
            "{layout:?}"
        );
        assert_eq!(&wire[..4], &[0xF3, 0x00, 0x01, 0x00]);
        assert_eq!(&wire[4..8], &[0x40, 0x00, 0x01, 0x23]);
        // The amount is written twice.
        assert_eq!(&wire[11..15], &[0x00, 0xFA, 0x00, 0xFA]);
    }
}

#[test]
fn world_item_rejects_what_its_wire_cannot_carry() {
    let cases = [
        (
            GroundItem {
                graphic: 0x4000,
                ..ground_item(0, 0, 0)
            },
            WorldItemLayout::Legacy,
        ),
        (
            GroundItem {
                serial: Serial::new(0x8000_0001),
                ..ground_item(0, 0, 0)
            },
            WorldItemLayout::Legacy,
        ),
        (
            GroundItem {
                pos: Point3D::new(0x8000, 10, 0),
                ..ground_item(0, 0, 0)
            },
            WorldItemLayout::HighSeas,
        ),
        (
            GroundItem {
                pos: Point3D::new(10, 0x4000, 0),
                ..ground_item(0, 0, 0)
            },
            WorldItemLayout::StygianAbyss,
        ),
        (
            GroundItem {
                pos: Point3D::new(10, 0x4000, 0),
                ..ground_item(0, 0, 0)
            },
            WorldItemLayout::Legacy,
        ),
    ];
    for (item, layout) in cases {
        assert!(
            matches!(
                encode_server_packet(&ServerPacket::WorldItem { item, layout }),
                Err(ProtocolError::FieldOutOfRange { .. })
            ),
            "{item:?} {layout:?}"
        );
    }
    // Graphics from 0x4000 need 0xF3.
    let high = GroundItem {
        graphic: 0x4000,
        ..ground_item(0, 0, 0)
    };
    encode_server_packet(&ServerPacket::WorldItem {
        item: high,
        layout: WorldItemLayout::HighSeas,
    })
    .expect("0xF3 carries every graphic");
}

#[test]
fn lift_reject_and_drop_ack_round_trip() {
    let v = ClientVersion::DEFAULT_CLASSIC_UO;
    for (reason, code) in [
        (LiftRejectReason::CannotLift, 0),
        (LiftRejectReason::OutOfRange, 1),
        (LiftRejectReason::OutOfSight, 2),
        (LiftRejectReason::NotYours, 3),
        (LiftRejectReason::AlreadyHolding, 4),
    ] {
        let packet = ServerPacket::LiftReject { reason };
        let wire = encode_server_packet(&packet).expect("encode");
        assert_eq!(wire, vec![0x27, code]);
        assert_eq!(decode_server_packet(&wire, v), Ok(packet));
    }
    assert!(decode_server_packet(&[0x27, 5], v).is_err());
    let wire = encode_server_packet(&ServerPacket::DropAck).expect("encode");
    assert_eq!(wire, vec![0x29]);
    assert_eq!(decode_server_packet(&wire, v), Ok(ServerPacket::DropAck));
}

#[test]
fn world_item_rejects_truncation_and_multis() {
    for (layout, version) in [
        (WorldItemLayout::Legacy, ClientVersion::new(6, 0, 14, 2)),
        (WorldItemLayout::StygianAbyss, ClientVersion::CV_7000),
        (WorldItemLayout::HighSeas, ClientVersion::DEFAULT_CLASSIC_UO),
    ] {
        let wire = encode_server_packet(&ServerPacket::WorldItem {
            item: ground_item(3, 0x0481, 0x20),
            layout,
        })
        .expect("encode world item");
        for cut in 1..wire.len() {
            let err = decode_server_packet(&wire[..cut], version)
                .expect_err("a truncated world item must err");
            assert!(
                matches!(err, ProtocolError::UnexpectedEof { .. }),
                "{layout:?} cut {cut}: {err:?}"
            );
        }
    }

    let mut multi = encode_server_packet(&ServerPacket::WorldItem {
        item: ground_item(0, 0, 0),
        layout: WorldItemLayout::HighSeas,
    })
    .expect("encode 0xF3");
    multi[3] = 0x02;
    assert!(matches!(
        decode_server_packet(&multi, ClientVersion::DEFAULT_CLASSIC_UO),
        Err(ProtocolError::FieldOutOfRange { .. })
    ));
}

#[test]
fn resync_request_reads_classicuo_bytes_and_round_trips() {
    // ClassicUO's Send_Resync: the id, then the fixed length zero-filled.
    assert_eq!(
        decode_client_packet(&[0x22, 0x00, 0x00]),
        Ok(ClientPacket::ResyncRequest)
    );
    let wire = encode_client_packet(&ClientPacket::ResyncRequest).expect("encode");
    assert_eq!(wire, vec![0x22, 0x00, 0x00]);
    assert!(decode_client_packet(&[0x22, 0x00]).is_err());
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

    let accepted = Capabilities::AGENT_SURFACE;
    let wire = encode_server_packet(&ServerPacket::CapabilitiesAccepted { accepted })
        .expect("encode S->C capabilities");
    assert_eq!(
        wire,
        vec![0xBF, 0x00, 0x09, 0x4E, 0x54, 0x00, 0x00, 0x00, 0x40]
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
fn a_gump_answer_0xb1_round_trips_and_refuses_forged_counts() {
    let answer = ClientPacket::GumpResponse {
        serial: Serial::new(0x7FFE_0001),
        gump_id: 0x4D47,
        button: 1,
        switches: vec![102],
        texts: vec![GumpTextEntry {
            id: 3,
            text: "Yew".to_string(),
        }],
    };
    let wire = encode_client_packet(&answer).expect("encode");
    assert_eq!(
        wire,
        vec![
            0xB1, 0x00, 0x25, 0x7F, 0xFE, 0x00, 0x01, 0x00, 0x00, 0x4D, 0x47, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x66, 0x00, 0x00, 0x00, 0x01, 0x00,
            0x03, 0x00, 0x03, 0x00, b'Y', 0x00, b'e', 0x00, b'w',
        ]
    );
    assert_eq!(decode_client_packet(&wire).expect("decode"), answer);

    // A count of four billion switches in a 23-byte frame.
    let forged = [
        0xB1, 0x00, 0x17, 0x7F, 0xFE, 0x00, 0x01, 0x00, 0x00, 0x4D, 0x47, 0x00, 0x00, 0x00, 0x01,
        0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00,
    ];
    assert!(decode_client_packet(&forged).is_err());
}

#[test]
fn a_stat_lock_arrow_is_0xbf_0x1a_and_the_answer_0xbf_0x19_type_2() {
    let request = ClientPacket::StatLockRequest {
        stat: Stat::Dex,
        lock: SkillLock::Down,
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
        locks: [SkillLock::Up, SkillLock::Down, SkillLock::Locked],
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
