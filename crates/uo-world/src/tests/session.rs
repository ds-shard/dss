//! Logging in, accounts, characters, guests and the client versions they speak.

use super::*;

#[tokio::test]
async fn full_login_relay_movement_war_mode_and_speech_loopback() -> Result<(), String> {
    let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    let shard = spawn_shard(cfg)
        .await
        .map_err(|e| format!("spawn_shard failed: {e}"))?;
    let addr = shard.local_addr;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    // 1. Login socket: 0xEF + 0x80 -> 0xA8 -> 0xA0 -> 0x8C
    let mut login_stream = TcpStream::connect(addr)
        .await
        .map_err(|e| format!("login connect failed: {e}"))?;
    let ef = encode_client_packet(&ClientPacket::SeedExtended {
        seed: 0x7F00_0001,
        version: ver,
    })
    .map_err(|e| e.to_string())?;
    let acc = encode_client_packet(&ClientPacket::AccountLogin {
        username: "Aldric".to_string(),
        password: "secret".to_string(),
        next_login_key: 0,
    })
    .map_err(|e| e.to_string())?;
    login_stream
        .write_all(&ef)
        .await
        .map_err(|e| e.to_string())?;
    login_stream
        .write_all(&acc)
        .await
        .map_err(|e| e.to_string())?;

    let (a8_raw, a8_pkt) = read_raw_packet(&mut login_stream, ver).await?;
    assert_eq!(&a8_raw[a8_raw.len() - 4..], &[1, 0, 0, 127]);
    assert!(matches!(
        a8_pkt,
        ServerPacket::ServerList { ref servers, .. }
        if servers.len() == 1 && servers[0].name == "NotATree UO"
    ));

    let sel = encode_client_packet(&ClientPacket::SelectServer { shard_index: 0 })
        .map_err(|e| e.to_string())?;
    login_stream
        .write_all(&sel)
        .await
        .map_err(|e| e.to_string())?;

    let (relay_raw, relay_pkt) = read_raw_packet(&mut login_stream, ver).await?;
    assert_eq!(&relay_raw[1..5], &[127, 0, 0, 1]);
    let (relay_port, auth_id) = match relay_pkt {
        ServerPacket::PlayServerRelay {
            address,
            port,
            auth_id,
        } => {
            assert_eq!(address, Ipv4Addr::LOCALHOST);
            assert_ne!(auth_id, 0);
            (port, auth_id)
        }
        other => return Err(format!("expected 0x8C relay, got {other:?}")),
    };
    drop(login_stream);

    // 2. Fresh Game socket: 4-byte auth_id + 0x91 -> Huffman active!
    let mut game_stream = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, relay_port)))
        .await
        .map_err(|e| format!("game connect failed: {e}"))?;
    let mut game_init = auth_id.to_be_bytes().to_vec();
    game_init.extend(
        encode_client_packet(&ClientPacket::GameServerLogin {
            auth_id,
            username: "Aldric".to_string(),
            password: "secret".to_string(),
        })
        .map_err(|e| e.to_string())?,
    );
    game_stream
        .write_all(&game_init)
        .await
        .map_err(|e| e.to_string())?;

    let mut reader = GameReader::new(game_stream, ver);

    let b9 = reader.read_packet().await?;
    assert!(matches!(
        b9,
        ServerPacket::SupportedFeatures { extended: true, .. }
    ));
    let a9 = reader.read_packet().await?;
    assert!(matches!(
        a9,
        ServerPacket::CharacterList {
            ref characters,
            new_format: true,
            ..
        } if !characters.is_empty() && characters[0].name == "Aldric"
    ));
    let bd = reader.read_packet().await?;
    assert_eq!(bd, ServerPacket::ClientVersionRequest);

    // 3. 0x5D LoginCharacter
    let login_char = encode_client_packet(&ClientPacket::LoginCharacter {
        name: "Aldric".to_string(),
        client_flags: 0,
        slot: 0,
        client_ip: 0x7F00_0001,
    })
    .map_err(|e| e.to_string())?;
    reader
        .stream
        .write_all(&login_char)
        .await
        .map_err(|e| e.to_string())?;

    let confirm = reader.read_packet().await?;
    assert!(matches!(
        confirm,
        ServerPacket::LoginConfirm { pos, .. } if pos == DEFAULT_SPAWN_POS
    ));
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::MapChange {
            facet: Facet::Felucca
        }
    );
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::Season {
            season: 1,
            play_sound: true
        },
        "summer by default, after the map (RFC-0024 §2)"
    );
    let own = match reader.read_packet().await? {
        ServerPacket::DrawGamePlayer { serial, pos, .. } if pos == DEFAULT_SPAWN_POS => serial,
        other => return Err(format!("expected 0x20, got {other:?}")),
    };
    let pack = reader.read_packet().await?;
    assert!(
        matches!(
            pack,
            ServerPacket::WornItem {
                layer: Layer::Backpack,
                graphic: crate::containers::BACKPACK,
                mobile,
                ..
            } if mobile == own
        ),
        "a guest wears a backpack: {pack:?}"
    );
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::PersonalLight {
            serial: own,
            level: 0
        }
    );
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::GlobalLight { level: 0 },
        "a new world starts in the morning"
    );
    assert_eq!(reader.read_packet().await?, ServerPacket::LoginComplete);
    assert!(matches!(
        reader.read_packet().await?,
        ServerPacket::UnicodeMessage { ref text, .. } if text.contains("NotATree UO")
    ));

    // 4. Ping, WarMode, Movement (turn + step + reject + recover), Speech
    let ping =
        encode_client_packet(&ClientPacket::Ping { sequence: 42 }).map_err(|e| e.to_string())?;
    let war = encode_client_packet(&ClientPacket::WarModeRequest { war_mode: true })
        .map_err(|e| e.to_string())?;
    let mv0 = encode_client_packet(&ClientPacket::MoveRequest {
        direction: Direction::East,
        running: false,
        sequence: 0,
        fastwalk_key: 0,
    })
    .map_err(|e| e.to_string())?;
    let mv1 = encode_client_packet(&ClientPacket::MoveRequest {
        direction: Direction::East,
        running: true,
        sequence: 1,
        fastwalk_key: 0,
    })
    .map_err(|e| e.to_string())?;
    let mv_bad = encode_client_packet(&ClientPacket::MoveRequest {
        direction: Direction::East,
        running: false,
        sequence: 99,
        fastwalk_key: 0,
    })
    .map_err(|e| e.to_string())?;
    let mv_rec = encode_client_packet(&ClientPacket::MoveRequest {
        direction: Direction::East,
        running: false,
        sequence: 0,
        fastwalk_key: 0,
    })
    .map_err(|e| e.to_string())?;
    let speech = encode_client_packet(&ClientPacket::UnicodeSpeechRequest {
        speech_type: 0,
        hue: 0x03B2,
        font: 3,
        lang: "ENU".to_string(),
        keywords: Vec::new(),
        text: "Hail NotATree!".to_string(),
    })
    .map_err(|e| e.to_string())?;

    for bytes in [&ping, &war, &mv0, &mv1, &mv_bad, &mv_rec, &speech] {
        reader
            .stream
            .write_all(bytes)
            .await
            .map_err(|e| e.to_string())?;
    }

    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::PingAck { sequence: 42 }
    );
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::WarModeAck { war_mode: true }
    );
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::MoveAck {
            sequence: 0,
            notoriety: Notoriety::Innocent
        }
    );
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::MoveAck {
            sequence: 1,
            notoriety: Notoriety::Innocent
        }
    );
    assert!(matches!(
        reader.read_packet().await?,
        ServerPacket::MoveReject { sequence: 99, .. }
    ));
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::MoveAck {
            sequence: 0,
            notoriety: Notoriety::Innocent
        }
    );
    assert!(matches!(
        reader.read_packet().await?,
        ServerPacket::UnicodeMessage { ref text, ref name, .. }
        if text == "Hail NotATree!" && name == "Aldric"
    ));

    shard.shutdown_and_wait().await;
    Ok(())
}

/// RFC-0017 §3: a client that announces its bits with the `0x91` gets one answer, the bits
/// it announced that the shard uses, after the character list; a repeat gets none. The
/// answer waits for the password check when there is an account database.
#[tokio::test]
async fn the_shard_answers_a_capability_announcement_once() -> Result<(), String> {
    let (dir, path) = temp_db("capabilities")?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let announced = Capabilities::AGENT_SURFACE.union(Capabilities::UI_TREE);
    for db in [Some(path), None] {
        let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
        cfg.db_path = db;
        let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
        let (mut reader, _) =
            game_login_announcing(shard.local_addr, "Ann", "secret", ver, Some(announced)).await?;
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::CapabilitiesAccepted {
                accepted: announced.intersection(SHARD_CAPABILITIES)
            }
        );
        send(&mut reader, &ClientPacket::Capabilities { announced }).await?;
        send(&mut reader, &ClientPacket::Ping { sequence: 7 }).await?;
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::PingAck { sequence: 7 }
        );
        drop(reader);
        shard.shutdown_and_wait().await;
    }
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// RFC-0017 invariant 2: a vanilla client announces nothing and hears nothing about it.
#[tokio::test]
async fn a_vanilla_client_gets_no_capability_answer() -> Result<(), String> {
    let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, _) = game_login(shard.local_addr, "Bo", "pw", ver).await?;
    send(&mut reader, &ClientPacket::Ping { sequence: 3 }).await?;
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::PingAck { sequence: 3 }
    );
    drop(reader);
    shard.shutdown_and_wait().await;
    Ok(())
}

/// RFC-0012: the first login creates the account with its password; the character it gets
/// stays in the world, logged out, and comes back where it left. Another password is
/// refused, and so is a second session for an account already playing.
#[tokio::test]
async fn an_account_keeps_its_password_and_its_character() -> Result<(), String> {
    let (dir, path) = temp_db("accounts")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path.clone());
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    let (mut ann, serial, start) = login_as(shard.local_addr, "Ann", "secret", ver).await?;
    let (_, reply) = account_login(shard.local_addr, "Ann", "secret", ver).await?;
    assert_eq!(
        reply,
        ServerPacket::AccountLoginRejected {
            reason: LoginRejectReason::InUse
        },
        "one session per account"
    );
    // Turn east, then step east.
    assert!(matches!(
        send_move(&mut ann, Direction::East, 0).await?,
        ServerPacket::MoveAck { .. }
    ));
    assert!(matches!(
        send_move(&mut ann, Direction::East, 1).await?,
        ServerPacket::MoveAck { .. }
    ));
    drop(ann);

    let (_, reply) = account_login(shard.local_addr, "Ann", "guess", ver).await?;
    assert_eq!(
        reply,
        ServerPacket::AccountLoginRejected {
            reason: LoginRejectReason::BadPassword
        }
    );
    let (_ann, again, pos) = login_again(shard.local_addr, "Ann", "secret", ver).await?;
    assert_eq!(again, serial, "the same character");
    assert_eq!(
        pos,
        Point3D::new(start.x + 1, start.y, start.z),
        "where it left"
    );
    shard.shutdown_and_wait().await;

    let db = WorldDb::open(&path).map_err(|e| e.to_string())?;
    let account = db
        .find_account("Ann")
        .map_err(|e| e.to_string())?
        .ok_or("the account was created")?;
    let hash = account.password_hash.ok_or("with a password")?;
    assert!(
        hash.starts_with("$argon2id$") && !hash.contains("secret"),
        "{hash}"
    );
    drop(db);
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

/// RFC-0013: an account makes characters on the creation screen, each dressed as asked and
/// in its own slot, picks any of them from the list, and deletes one that is not playing.
#[tokio::test]
async fn an_account_makes_picks_and_deletes_its_characters() -> Result<(), String> {
    let (dir, path) = temp_db("creation")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let addr = shard.local_addr;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let names = |slots: &[CharacterSlot]| -> Vec<String> {
        slots.iter().map(|slot| slot.name.clone()).collect()
    };

    // A new account sees five empty slots and makes a woman.
    let (mut reader, slots) = game_login(addr, "Ann", "secret", ver).await?;
    assert_eq!(names(&slots), ["", "", "", "", ""]);
    let mut ann = creation("  Ann   the Bold ");
    ann.gender_race = 1;
    send(&mut reader, &ClientPacket::CreateCharacter(ann)).await?;
    let entry = read_entry(&mut reader).await?;
    assert_eq!((entry.body, entry.hue), (0x0191, 1020 | 0x8000));
    assert_eq!(
        entry.worn,
        [
            (Layer::Shirt, 0x1517, 0x0030),
            (Layer::Hair, 0x203B, 1120),
            (Layer::Backpack, 0x0E75, 0),
            (Layer::OuterLegs, 0x1516, 0x0040),
        ]
    );
    let first = entry.serial;
    drop(reader);

    // The second character goes in the next slot; the first keeps its clothes.
    let (mut reader, slots) = login_retry(addr, "Ann", "secret", ver).await?;
    assert_eq!(names(&slots), ["Ann the Bold", "", "", "", ""]);
    send(&mut reader, &ClientPacket::CreateCharacter(creation("Bo"))).await?;
    let bo = read_entry(&mut reader).await?;
    assert_ne!(bo.serial, first);
    assert_eq!(bo.body, 0x0190);
    drop(reader);

    let (mut reader, slots) = login_retry(addr, "Ann", "secret", ver).await?;
    assert_eq!(names(&slots), ["Ann the Bold", "Bo", "", "", ""]);
    for (name, popup) in [
        ("ann THE bold", LoginPopup::CharacterExists),
        ("B0", LoginPopup::NameInvalid),
    ] {
        send(&mut reader, &ClientPacket::CreateCharacter(creation(name))).await?;
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::PopupMessage { popup },
            "{name}"
        );
    }
    drop(reader);

    // Deleting needs a slot with a character in it; a typed password must be the account's.
    let (mut reader, _) = login_retry(addr, "Ann", "secret", ver).await?;
    let delete = |password: &str, index: u32| ClientPacket::DeleteCharacter {
        password: password.to_string(),
        index,
        client_ip: 0x7F00_0001,
    };
    for (password, index, reason) in [
        ("guess", 1, DeleteCharacterRefusal::PasswordInvalid),
        ("secret", 3, DeleteCharacterRefusal::CharacterNotFound),
    ] {
        send(&mut reader, &delete(password, index)).await?;
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::CharacterDeleteRefused { reason }
        );
        match reader.read_packet().await? {
            ServerPacket::CharacterListUpdate { characters } => {
                assert_eq!(names(&characters), ["Ann the Bold", "Bo", "", "", ""]);
            }
            other => return Err(format!("expected 0x86, got {other:?}")),
        }
    }
    // ClassicUO leaves the password field blank, which the logged-in session may do.
    send(&mut reader, &delete("", 1)).await?;
    match reader.read_packet().await? {
        ServerPacket::CharacterListUpdate { characters } => {
            assert_eq!(names(&characters), ["Ann the Bold", "", "", "", ""]);
        }
        other => return Err(format!("expected 0x86, got {other:?}")),
    }

    // The freed slot holds nobody now; the first character comes back dressed.
    send(
        &mut reader,
        &ClientPacket::LoginCharacter {
            name: "Bo".to_string(),
            client_flags: 0,
            slot: 1,
            client_ip: 0x7F00_0001,
        },
    )
    .await?;
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::PopupMessage {
            popup: LoginPopup::CharacterNotFound
        }
    );
    send(
        &mut reader,
        &ClientPacket::LoginCharacter {
            name: "Ann the Bold".to_string(),
            client_flags: 0,
            slot: 0,
            client_ip: 0x7F00_0001,
        },
    )
    .await?;
    let again = read_entry(&mut reader).await?;
    assert_eq!(again.serial, first);
    assert_eq!(again.worn, entry.worn);

    // A character in the world cannot be deleted.
    send(&mut reader, &delete("secret", 0)).await?;
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::CharacterDeleteRefused {
            reason: DeleteCharacterRefusal::BeingPlayed
        }
    );
    assert!(matches!(
        reader.read_packet().await?,
        ServerPacket::CharacterListUpdate { .. }
    ));
    drop(reader);

    // The third refused request on one connection closes it.
    let (mut reader, _) = login_retry(addr, "Ann", "secret", ver).await?;
    for _ in 0..3 {
        send(&mut reader, &ClientPacket::CreateCharacter(creation("B0"))).await?;
        assert_eq!(
            reader.read_packet().await?,
            ServerPacket::PopupMessage {
                popup: LoginPopup::NameInvalid
            }
        );
    }
    assert!(
        reader.read_packet().await.is_err(),
        "the connection is closed"
    );
    shard.shutdown_and_wait().await;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

/// RFC-0012: a relay `auth_id` logs in only with the account and password of the `0x80`
/// that earned it, and a connection already in the game cannot log in again.
#[tokio::test]
async fn a_relay_needs_the_login_password_and_a_connection_logs_in_once() -> Result<(), String> {
    let (dir, path) = temp_db("relay-bound")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    let (port, auth_id) = relay_for(shard.local_addr, "Ann", "secret", ver).await?;
    let bad_password = ServerPacket::AccountLoginRejected {
        reason: LoginRejectReason::BadPassword,
    };
    assert_eq!(
        game_login_reply(port, auth_id, "Ann", "guess", ver).await?,
        bad_password,
        "the auth_id alone does not log in"
    );
    let (port, auth_id) = relay_for(shard.local_addr, "Ann", "secret", ver).await?;
    assert_eq!(
        game_login_reply(port, auth_id, "Bob", "secret", ver).await?,
        bad_password,
        "nor with another account's name"
    );

    let (mut ann, _, _) = login_again(shard.local_addr, "Ann", "secret", ver).await?;
    let again = encode_client_packet(&ClientPacket::AccountLogin {
        username: "Bob".to_string(),
        password: "other".to_string(),
        next_login_key: 0,
    })
    .map_err(|e| e.to_string())?;
    ann.stream
        .write_all(&again)
        .await
        .map_err(|e| e.to_string())?;
    let mut closed = false;
    for _ in 0..20 {
        if ann.read_packet().await.is_err() {
            closed = true;
            break;
        }
    }
    assert!(closed, "a second login on a game connection closes it");

    shard.shutdown_and_wait().await;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

/// RFC-0012: after a few wrong passwords the account is refused for a while, even with the
/// right one.
#[tokio::test]
async fn wrong_passwords_block_the_account_for_a_while() -> Result<(), String> {
    let (dir, path) = temp_db("login-limit")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path);
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    let (_, reply) = account_login(shard.local_addr, "Ann", "secret", ver).await?;
    assert!(
        matches!(reply, ServerPacket::ServerList { .. }),
        "{reply:?}"
    );
    for _ in 0..crate::login_guard::MAX_FAILURES {
        let (_, reply) = account_login(shard.local_addr, "Ann", "guess", ver).await?;
        assert_eq!(
            reply,
            ServerPacket::AccountLoginRejected {
                reason: LoginRejectReason::BadPassword
            }
        );
    }
    let (_, reply) = account_login(shard.local_addr, "Ann", "secret", ver).await?;
    assert_eq!(
        reply,
        ServerPacket::AccountLoginRejected {
            reason: LoginRejectReason::Blocked
        }
    );

    shard.shutdown_and_wait().await;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

/// RFC-0012: with auto-creation off, only accounts made beforehand log in; an account made
/// without a password takes the one its first login gives.
#[tokio::test]
async fn without_auto_create_only_known_accounts_log_in() -> Result<(), String> {
    let (dir, path) = temp_db("no-auto-create")?;
    WorldDb::open(&path)
        .and_then(|db| db.upsert_account("Bob", None).map(|_| ()))
        .map_err(|e| e.to_string())?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path.clone());
    cfg.auto_create_accounts = false;
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    let (_, reply) = account_login(shard.local_addr, "Stranger", "pw", ver).await?;
    assert_eq!(
        reply,
        ServerPacket::AccountLoginRejected {
            reason: LoginRejectReason::Invalid
        }
    );
    let (_, reply) = account_login(shard.local_addr, "Bob", "", ver).await?;
    assert_eq!(
        reply,
        ServerPacket::AccountLoginRejected {
            reason: LoginRejectReason::Invalid
        },
        "a first password cannot be empty"
    );
    let (bob, _, _) = login_as(shard.local_addr, "Bob", "hunter2", ver).await?;
    drop(bob);
    let (_, reply) = account_login(shard.local_addr, "Bob", "other", ver).await?;
    assert_eq!(
        reply,
        ServerPacket::AccountLoginRejected {
            reason: LoginRejectReason::BadPassword
        },
        "the first login set the password"
    );
    shard.shutdown_and_wait().await;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

/// notatree-cuo RFC-0002 §4: a test shard makes its seed accounts and their characters at
/// boot, once; a boot that finds them keeps them, and the account keeps its password.
#[tokio::test]
async fn seed_accounts_and_characters_are_made_once_at_boot() -> Result<(), String> {
    let (dir, path) = temp_db("seed-accounts")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path.clone());
    cfg.auto_create_accounts = false;
    cfg.seed_accounts = vec![SeedAccount {
        name: "tester1".to_string(),
        password: "secret1".to_string(),
        characters: vec!["Tester One".to_string(), "Tester Two".to_string()],
    }];
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    for boot in 0..2 {
        let shard = spawn_shard(cfg.clone()).await.map_err(|e| e.to_string())?;
        let (_, characters) = game_login(shard.local_addr, "tester1", "secret1", ver).await?;
        let names: Vec<&str> = characters
            .iter()
            .map(|slot| slot.name.as_str())
            .filter(|name| !name.is_empty())
            .collect();
        assert_eq!(names, ["Tester One", "Tester Two"], "boot {boot}");
        shard.shutdown_and_wait().await;
        cfg.seed_accounts[0].password = "changed".to_string();
    }
    let shard = spawn_shard(cfg.clone()).await.map_err(|e| e.to_string())?;
    let (_, reply) = account_login(shard.local_addr, "tester1", "changed", ver).await?;
    assert_eq!(
        reply,
        ServerPacket::AccountLoginRejected {
            reason: LoginRejectReason::BadPassword
        },
        "a seed never replaces the password of an account that exists"
    );
    shard.shutdown_and_wait().await;
    assert_eq!(
        seed_creations(&path)?,
        2,
        "each seed character was made once, and logged"
    );
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

/// A test shard stopped before its first tick still logs the commands that made its seed
/// characters, so a replay from the boot checkpoint makes them again.
#[tokio::test]
async fn seed_characters_are_logged_by_an_immediate_shutdown() -> Result<(), String> {
    let (dir, path) = temp_db("seed-shutdown")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.db_path = Some(path.clone());
    cfg.tick_interval = Duration::from_secs(3600);
    cfg.seed_accounts = vec![SeedAccount {
        name: "tester1".to_string(),
        password: "secret1".to_string(),
        characters: vec!["Tester One".to_string()],
    }];
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    shard.shutdown_and_wait().await;
    assert_eq!(seed_creations(&path)?, 1);
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

/// A seed account a client could not log in with stops the boot.
#[tokio::test]
async fn a_bad_seed_account_stops_the_boot() -> Result<(), String> {
    let (dir, path) = temp_db("bad-seed")?;
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.seed_accounts = vec![SeedAccount {
        name: "tester".to_string(),
        password: "pw".to_string(),
        characters: Vec::new(),
    }];
    let err = spawn_shard(cfg.clone()).await.err().map(|e| e.to_string());
    assert_eq!(err.as_deref(), Some("seed accounts need a database path"));
    cfg.db_path = Some(path);
    cfg.seed_accounts[0].password = String::new();
    let err = spawn_shard(cfg.clone()).await.err().map(|e| e.kind());
    assert_eq!(err, Some(io::ErrorKind::InvalidInput));
    cfg.seed_accounts[0].password = "pw".to_string();
    cfg.seed_accounts[0].characters = vec!["A".to_string(); 6];
    let err = spawn_shard(cfg).await.err().map(|e| e.kind());
    assert_eq!(err, Some(io::ErrorKind::InvalidInput));
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(())
}

/// A shard that stopped without logging its players out finds them online at boot; nobody
/// plays them, so they are logged out before the first tick.
#[tokio::test]
async fn characters_left_online_are_logged_out_at_boot() -> Result<(), String> {
    let mut db = WorldDb::open_in_memory().map_err(|e| e.to_string())?;
    let (mut world, tick) = build_world(Some(&mut db), None, None).map_err(|e| e.to_string())?;
    let ann = world
        .spawn_character(1, 0, "Ann", Facet::Felucca, DEFAULT_SPAWN_POS)
        .map_err(|e| e.to_string())?;
    world
        .set_character_online(ann, true)
        .map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(8);
    let mut state = ShardState::new(
        ShardConfig::default(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: Some(db),
            world,
            tick,
        },
    );
    state.log_out_characters();
    assert_eq!(
        state.world.player_character(ann).map(|c| c.online),
        Some(false)
    );
    assert!(
        state
            .world
            .mobiles_in_range(Facet::Felucca, DEFAULT_SPAWN_POS, 5)
            .is_empty()
    );
    Ok(())
}

/// A guest who picks a character again gets a new mobile: players in view see the old one
/// removed before the new one arrives (RFC-0014).
#[tokio::test]
async fn a_guest_logging_in_again_is_replaced_in_view() -> Result<(), String> {
    let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut alice, _) = login_entry(shard.local_addr, "Alice", "pw", ver).await?;
    let (mut bob, first) = login_entry(shard.local_addr, "Bob", "pw", ver).await?;
    let arrived = alice.read_packet().await?;
    assert!(
        incoming_items(&arrived, first.serial).is_some(),
        "{arrived:?}"
    );

    send(
        &mut bob,
        &ClientPacket::LoginCharacter {
            name: "Bob".to_string(),
            client_flags: 0,
            slot: 0,
            client_ip: 0x7F00_0001,
        },
    )
    .await?;
    let second = read_entry(&mut bob).await?;
    assert_ne!(second.serial, first.serial);

    assert_eq!(
        alice.read_packet().await?,
        ServerPacket::RemoveEntity {
            serial: first.serial
        }
    );
    let arrived = alice.read_packet().await?;
    assert!(
        incoming_items(&arrived, second.serial).is_some(),
        "{arrived:?}"
    );

    shard.shutdown_and_wait().await;
    Ok(())
}

/// A guest enters with a backpack, as a new account character does, and it opens. Without
/// a database there was none, so every item, tool and craft was out of a guest's reach.
#[tokio::test]
async fn a_guest_enters_with_a_backpack_that_opens() -> Result<(), String> {
    let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;
    let (mut reader, gus) = login_entry(shard.local_addr, "Gus", "pw", ver).await?;
    let pack = gus.backpack.ok_or("a guest wears a backpack")?;
    assert!(gus.worn.contains(&(Layer::Backpack, 0x0E75, 0)));
    while maybe_packet(&mut reader).await?.is_some() {}
    send(
        &mut reader,
        &ClientPacket::DoubleClick {
            serial: pack,
            paperdoll: false,
        },
    )
    .await?;
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::OpenContainer {
            serial: pack,
            gump: 0x3C,
            high_seas: ver.high_seas(),
        }
    );
    shard.shutdown_and_wait().await;
    Ok(())
}

/// A guest's mobile leaves with everything it wears and carries, whether it logs in again
/// or goes, so no backpack is left in the world with nowhere to be; a horse it rode stays
/// behind, unridden, where it left it.
#[tokio::test]
async fn a_guest_leaves_with_what_it_carries() -> Result<(), String> {
    let (world, tick) = build_world(None, None, None).map_err(|e| e.to_string())?;
    let (tx, _rx) = mpsc::channel(4_096);
    let mut state = ShardState::new(
        ShardConfig::default(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: None,
            world,
            tick,
        },
    );
    let session = SessionId(5);
    state
        .handle_login_character(session, "Gus".to_string(), 0)
        .await;
    let first = *state
        .session_to_serial
        .get(&session)
        .ok_or("the guest is in the world")?;
    let pack = state
        .worn_backpack(first)
        .ok_or("a guest wears a backpack")?;
    let ring = state
        .world
        .spawn_item("Ring", None, None)
        .map_err(|e| e.to_string())?;
    state
        .world
        .put_in_container(ring, pack)
        .map_err(|e| e.to_string())?;

    state
        .handle_login_character(session, "Gus".to_string(), 0)
        .await;
    let second = *state
        .session_to_serial
        .get(&session)
        .ok_or("the guest is back")?;
    assert_ne!(second, first);
    for gone in [first, pack, ring] {
        assert!(
            !state.world.contains(gone),
            "{gone} left with the first mobile"
        );
    }
    let pack = state
        .worn_backpack(second)
        .ok_or("the new mobile wears its own")?;

    let at = state
        .world
        .mobile_snapshot(second)
        .map_err(|e| e.to_string())?
        .pos;
    let horse = state
        .world
        .spawn_mobile("a horse", None, Facet::Felucca, at, Some(0x00C8))
        .map_err(|e| e.to_string())?;
    state
        .world
        .set_creature(
            horse,
            uo_ecsr::Creature {
                home: at,
                range: 5,
                temper: Temper::Calm,
                damage: None,
            },
        )
        .map_err(|e| e.to_string())?;
    state.world.tame(horse, second).map_err(|e| e.to_string())?;
    state
        .world
        .mount(second, horse)
        .map_err(|e| e.to_string())?;
    state.handle_disconnect(session).await;
    for gone in [second, pack] {
        assert!(!state.world.contains(gone), "{gone} left with the guest");
    }
    assert_eq!(state.world.ridden_by(horse), None);
    assert!(
        state
            .world
            .mobiles_in_range(Facet::Felucca, at, 0)
            .contains(&horse),
        "the horse stays where the guest left it"
    );
    Ok(())
}

/// RFC-0036: the shard serves clients from 7.0.18. An older one is disconnected at its seed,
/// before any reply; 7.0.18 itself gets the server list.
#[tokio::test]
async fn a_client_older_than_7_0_18_is_disconnected_at_login() -> Result<(), String> {
    let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;

    for old in [
        ClientVersion::new(6, 0, 5, 0),
        ClientVersion::new(7, 0, 17, 0),
    ] {
        let refused = account_login(shard.local_addr, "OldHero", "pw", old).await;
        assert_eq!(
            refused.map(|(_, reply)| reply),
            Err("unexpected EOF on raw login stream".to_string()),
            "{old}"
        );
    }
    let (_, reply) = account_login(
        shard.local_addr,
        "NewHero",
        "pw",
        uo_net::MIN_CLIENT_VERSION,
    )
    .await?;
    assert!(
        matches!(reply, ServerPacket::ServerList { .. }),
        "{reply:?}"
    );

    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn strict_auth_mode_rejects_unknown_auth_id() -> Result<(), String> {
    let mut cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    cfg.dev_accept_any_auth = false;
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    let mut stream = TcpStream::connect(shard.local_addr)
        .await
        .map_err(|e| e.to_string())?;
    let fake_auth = 0x1234_5678u32;
    let mut init = fake_auth.to_be_bytes().to_vec();
    init.extend(
        encode_client_packet(&ClientPacket::GameServerLogin {
            auth_id: fake_auth,
            username: "Intruder".to_string(),
            password: "bad".to_string(),
        })
        .map_err(|e| e.to_string())?,
    );
    stream.write_all(&init).await.map_err(|e| e.to_string())?;

    let mut reader = GameReader::new(stream, ver);
    assert_eq!(
        reader.read_packet().await?,
        ServerPacket::AccountLoginRejected {
            reason: LoginRejectReason::BadComm
        }
    );

    shard.shutdown_and_wait().await;
    Ok(())
}

#[tokio::test]
async fn empty_username_is_rejected_on_account_login() -> Result<(), String> {
    let cfg = ShardConfig::for_bind(SocketAddr::from(([127, 0, 0, 1], 0)));
    let shard = spawn_shard(cfg).await.map_err(|e| e.to_string())?;
    let ver = ClientVersion::DEFAULT_CLASSIC_UO;

    let mut stream = TcpStream::connect(shard.local_addr)
        .await
        .map_err(|e| e.to_string())?;
    let mut init = encode_client_packet(&ClientPacket::SeedExtended {
        seed: 0x0A00_0001,
        version: ver,
    })
    .map_err(|e| e.to_string())?;
    init.extend(
        encode_client_packet(&ClientPacket::AccountLogin {
            username: String::new(),
            password: String::new(),
            next_login_key: 0,
        })
        .map_err(|e| e.to_string())?,
    );
    stream.write_all(&init).await.map_err(|e| e.to_string())?;

    let (_raw, pkt) = read_raw_packet(&mut stream, ver).await?;
    assert_eq!(
        pkt,
        ServerPacket::AccountLoginRejected {
            reason: LoginRejectReason::Invalid
        }
    );

    shard.shutdown_and_wait().await;
    Ok(())
}

#[test]
fn auth_id_generator_avoids_reserved_sentinels() {
    assert!(!is_valid_auth_id(0x0000_0000));
    assert!(!is_valid_auth_id(0xFFFF_FFFF));
    assert!(!is_valid_auth_id(0xEF00_0001));
    assert!(!is_valid_auth_id(0xEFFF_FFFF));
    assert!(is_valid_auth_id(0x1234_5678));

    let (tx, _rx) = mpsc::channel(1);
    let mut state = ShardState::new(
        ShardConfig::default(),
        SocketAddr::from(([127, 0, 0, 1], 2593)),
        Ipv4Addr::LOCALHOST,
        tx,
        Persistence {
            db: None,
            world: EcsrWorld::new(),
            tick: 0,
        },
    );
    for _ in 0..10_000 {
        let id = state.next_auth_id();
        assert!(is_valid_auth_id(id));
        let issued = state.pending_auth.insert(
            id,
            PendingAuth {
                username: String::new(),
                client_version: ClientVersion::DEFAULT_CLASSIC_UO,
                account: None,
                digest: None,
                issued: Instant::now(),
            },
        );
        assert!(issued.is_none(), "auth_id 0x{id:08X} handed out twice");
    }
}

/// The creation screen offers the place where characters are really born, on the tile the shard
/// was told.
#[tokio::test]
async fn the_creation_screen_names_the_birthplace() -> Result<(), String> {
    let (mut state, mut rx, ..) = portals::plaza().await?;
    let version = ClientVersion::DEFAULT_CLASSIC_UO;
    let tile = Point3D::new(3595, 2069, 0);
    state.config.spawn = (Facet::Felucca, tile);
    portals::sent(&mut rx);
    state
        .finish_game_login(SessionId(70), "Newcomer".to_string(), version, None)
        .await;
    let mut offered = Vec::new();
    for (_, packet) in portals::sent(&mut rx) {
        if let ServerPacket::CharacterList { cities, .. } = packet {
            offered.extend(cities);
        }
    }
    let [born] = &offered[..] else {
        return Err(format!("one place, not {offered:?}"));
    };
    assert_eq!((born.facet, born.location), state.config.spawn);
    assert_eq!(
        (born.city.as_str(), born.building.as_str()),
        ("Dimensional Plaza", "Rafdonia")
    );
    Ok(())
}

/// A world saved on other land has its people where this land may be sea. Whoever has no ground
/// to stand on comes in where characters are born; whoever has some stays. Pets come too, those
/// that follow and those that have no ground of their own.
#[tokio::test]
async fn a_character_with_no_ground_under_it_comes_in_where_characters_are_born()
-> Result<(), String> {
    let (mut state, _rx) = law::law_shard(None, false)?;
    let born = Point3D::new(5, 5, 0);
    state.config.terrain = Some(tiny_terrain()?);
    state.config.spawn = (Facet::Felucca, born);
    let places = [
        ((Facet::Felucca, Point3D::new(20, 20, 0)), None),
        ((Facet::Felucca, Point3D::new(11, 10, 0)), Some(born)),
        ((Facet::Felucca, Point3D::new(1495, 1629, 10)), Some(born)),
        ((Facet::Malas, Point3D::new(20, 20, 0)), Some(born)),
    ];
    let meadow = (Facet::Felucca, Point3D::new(22, 20, 0));
    for (account, ((facet, at), moved)) in (1..).zip(places) {
        let session = SessionId(account);
        let made = GameCommand::CreateCharacter {
            account,
            slot: 0,
            name: format!("Wanderer {account}"),
            look: None,
        };
        let mobile = portals::run(&mut state, made)?.ok_or("a character")?;
        let mut pets = Vec::new();
        for order in [
            uo_ecsr::PetOrder::Guard,
            uo_ecsr::PetOrder::Stay,
            uo_ecsr::PetOrder::Stay,
        ] {
            let horse = GameCommand::SpawnCreature {
                name: "Dusk".to_string(),
                body: 0x00C8,
                hue: 0,
                facet: Facet::Felucca,
                at: born,
                home: born,
                range: 0,
                temper: uo_ecsr::Temper::Calm,
                stats: None,
            };
            let creature = portals::run(&mut state, horse)?.ok_or("a horse")?;
            let tame = GameCommand::Tame {
                tamer: mobile,
                creature,
            };
            portals::run(&mut state, tame)?;
            let told = GameCommand::OrderPet {
                master: mobile,
                pet: creature,
                order,
            };
            portals::run(&mut state, told)?;
            pets.push(creature);
        }
        let there = (facet, at);
        let places = [there, there, there, meadow];
        for (who, (facet, to)) in [mobile].iter().chain(&pets).zip(places) {
            let left = GameCommand::Teleport {
                mobile: *who,
                facet,
                to,
            };
            portals::run(&mut state, left)?;
        }
        state.sessions.entry(session).or_default().account = Some(account);
        state
            .handle_login_character(session, String::new(), 0)
            .await;
        assert_eq!(state.session_to_serial.get(&session), Some(&mobile));
        let came = moved.map_or(there, |to| (Facet::Felucca, to));
        for (who, expected) in [mobile].iter().chain(&pets).zip([came, came, came, meadow]) {
            assert_eq!(state.world.entity_placement(*who), Some(expected), "{at:?}");
        }
    }
    Ok(())
}

/// A world saved on other land has its people where this land may be sea. Whoever has no ground
/// to stand on comes in where characters are born; whoever has some stays. Pets come too, those
/// that follow and those that have no ground of their own.
#[tokio::test]
async fn a_character_with_no_ground_under_it_comes_in_where_characters_are_born()
-> Result<(), String> {
    let (mut state, _rx) = law::law_shard(None, false)?;
    let born = Point3D::new(5, 5, 0);
    state.config.terrain = Some(tiny_terrain()?);
    state.config.spawn = (Facet::Felucca, born);
    let places = [
        ((Facet::Felucca, Point3D::new(20, 20, 0)), None),
        ((Facet::Felucca, Point3D::new(11, 10, 0)), Some(born)),
        ((Facet::Felucca, Point3D::new(1495, 1629, 10)), Some(born)),
        ((Facet::Malas, Point3D::new(20, 20, 0)), Some(born)),
    ];
    let meadow = (Facet::Felucca, Point3D::new(22, 20, 0));
    for (account, ((facet, at), moved)) in (1..).zip(places) {
        let session = SessionId(account);
        let made = GameCommand::CreateCharacter {
            account,
            slot: 0,
            name: format!("Wanderer {account}"),
            look: None,
        };
        let mobile = portals::run(&mut state, made)?.ok_or("a character")?;
        let mut pets = Vec::new();
        for order in [
            uo_ecsr::PetOrder::Guard,
            uo_ecsr::PetOrder::Stay,
            uo_ecsr::PetOrder::Stay,
        ] {
            let horse = GameCommand::SpawnCreature {
                name: "Dusk".to_string(),
                body: 0x00C8,
                hue: 0,
                facet: Facet::Felucca,
                at: born,
                home: born,
                range: 0,
                temper: uo_ecsr::Temper::Calm,
                stats: None,
            };
            let creature = portals::run(&mut state, horse)?.ok_or("a horse")?;
            let tame = GameCommand::Tame {
                tamer: mobile,
                creature,
            };
            portals::run(&mut state, tame)?;
            let told = GameCommand::OrderPet {
                master: mobile,
                pet: creature,
                order,
            };
            portals::run(&mut state, told)?;
            pets.push(creature);
        }
        let there = (facet, at);
        let places = [there, there, there, meadow];
        for (who, (facet, to)) in [mobile].iter().chain(&pets).zip(places) {
            let left = GameCommand::Teleport {
                mobile: *who,
                facet,
                to,
            };
            portals::run(&mut state, left)?;
        }
        state.sessions.entry(session).or_default().account = Some(account);
        state
            .handle_login_character(session, String::new(), 0)
            .await;
        assert_eq!(state.session_to_serial.get(&session), Some(&mobile));
        let came = moved.map_or(there, |to| (Facet::Felucca, to));
        for (who, expected) in [mobile].iter().chain(&pets).zip([came, came, came, meadow]) {
            assert_eq!(state.world.entity_placement(*who), Some(expected), "{at:?}");
        }
    }
    Ok(())
}
