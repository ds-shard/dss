//! A companion gets an explorer up with a bandage, and may loot what its party lets it (#235,
//! RFC-0043 §3, RFC-0030 §3).

use uo_protocol::{PartyRequest, decode_client_packet};

use super::knockout::replays;
use super::portals::{ANN, BOB, both_below, enters, expel, plaza, run, sent};
use super::*;

/// What `session` was sent, out of `packets`.
pub(super) fn to(session: SessionId, packets: &[(SessionId, ServerPacket)]) -> Vec<ServerPacket> {
    let mine = packets.iter().filter(|(to, _)| *to == session);
    mine.map(|(_, packet)| packet.clone()).collect()
}

/// `session`'s client sends `packet`: it goes through the bytes of the wire and back.
pub(super) async fn sends(state: &mut ShardState, session: SessionId, packet: ClientPacket) {
    let read = encode_client_packet(&packet).and_then(|bytes| decode_client_packet(&bytes));
    assert_eq!(read.as_ref(), Ok(&packet));
    let version = ClientVersion::default();
    state.handle_packet(session, version, packet).await;
}

/// `session` picks `target` with the cursor it was last sent.
pub(super) async fn picks(state: &mut ShardState, session: SessionId, target: Serial) {
    let pick = ClientPacket::TargetResponse {
        cursor_type: uo_protocol::TARGET_OBJECT,
        cursor: state.next_cursor,
        flags: 0,
        serial: target,
        x: 0,
        y: 0,
        z: 0,
        graphic: 0,
    };
    sends(state, session, pick).await;
}

/// Fifty bandages in `healer`'s pack.
pub(super) fn bandages(state: &mut ShardState, healer: Serial) -> Result<Serial, String> {
    state.ensure_backpack(healer);
    let (pack, _) = state.backpack_of(healer).ok_or("a backpack")?;
    trade::put_in(state, pack, crate::uses::BANDAGE_TYPE, 0x0E21, 50)
}

/// `session` double-clicks its `bandages` and picks `patient`.
async fn bandage(state: &mut ShardState, session: SessionId, bandages: Serial, patient: Serial) {
    let click = ClientPacket::DoubleClick {
        serial: bandages,
        paperdoll: false,
    };
    sends(state, session, click).await;
    picks(state, session, patient).await;
}

/// Poison takes the last hits of `mobile`, which knocks it out.
async fn falls(state: &mut ShardState, mobile: Serial) -> Result<(), String> {
    let hits = state.world.vitals_of(mobile).map_err(|e| e.to_string())?;
    state.world.poison(mobile, 0).map_err(|e| e.to_string())?;
    state.poison_pulse(mobile, hits.hits, None, false).await;
    state
        .world
        .downed(mobile)
        .map(|_| ())
        .ok_or("it fell".into())
}

async fn ticks(state: &mut ShardState, ticks: u64) {
    for _ in 0..ticks {
        state.run_tick(0.05).await;
    }
}

/// `member` is asked into Ann's party by her client, and accepts on `session`.
pub(super) async fn joins(state: &mut ShardState, ann: Serial, session: SessionId, member: Serial) {
    let anns = state.serial_to_session[&ann];
    sends(state, anns, ClientPacket::Party(PartyRequest::Add)).await;
    picks(state, anns, member).await;
    let accept = ClientPacket::Party(PartyRequest::Accept(ann));
    sends(state, session, accept).await;
    assert!(state.parties.together(ann, member));
}

/// A party has six people at most (RFC-0030 §3), the one asked in last too.
#[tokio::test]
async fn a_seventh_is_not_asked_into_a_party() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    joins(&mut state, ann, BOB, bob).await;
    for (nth, name) in (3..).zip(["Cid", "Dan", "Eve"]) {
        let companion = enters(&mut state, SessionId(nth), name)?;
        joins(&mut state, ann, SessionId(nth), companion).await;
    }
    let sixth = enters(&mut state, SessionId(6), "Flo")?;
    let seventh = enters(&mut state, SessionId(7), "Gil")?;
    sends(&mut state, ANN, ClientPacket::Party(PartyRequest::Add)).await;
    sends(&mut state, ANN, ClientPacket::Party(PartyRequest::Add)).await;
    picks(&mut state, ANN, sixth).await;
    sent(&mut rx);
    let full = |rx: &mut mpsc::Receiver<NetCommand>| {
        to(ANN, &sent(rx)).into_iter().any(|packet| {
            let text = "You may only have 6 in your party (this includes candidates).";
            matches!(packet, ServerPacket::UnicodeMessage { text: told, .. } if told == text)
        })
    };
    sends(&mut state, ANN, ClientPacket::Party(PartyRequest::Add)).await;
    assert!(full(&mut rx), "five and an invitation out");
    let accept = ClientPacket::Party(PartyRequest::Accept(ann));
    sends(&mut state, SessionId(6), accept).await;
    assert!(state.parties.together(ann, sixth));
    sends(&mut state, ANN, ClientPacket::Party(PartyRequest::Add)).await;
    picks(&mut state, ANN, seventh).await;
    assert!(full(&mut rx), "six");
    assert!(!state.parties.together(ann, seventh));
    Ok(())
}

/// Cid, a third character of the plaza, in the world with no client yet.
fn cid(state: &mut ShardState) -> Result<Serial, String> {
    let create = GameCommand::CreateCharacter {
        account: 3,
        slot: 0,
        name: "Cid".to_string(),
        look: None,
    };
    let cid = run(state, create)?.ok_or("Cid")?;
    run(state, GameCommand::LogIn { mobile: cid })?;
    Ok(cid)
}

/// The stamina and mana of `mobile`, as its party is sent them.
fn pools(state: &ShardState, mobile: Serial) -> Result<[ServerPacket; 2], String> {
    let vitals = state.world.vitals_of(mobile).map_err(|e| e.to_string())?;
    Ok([
        ServerPacket::UpdateStamina {
            serial: mobile,
            stam_max: vitals.stam_max,
            stam: vitals.stam,
        },
        ServerPacket::UpdateMana {
            serial: mobile,
            mana_max: vitals.mana_max,
            mana: vitals.mana,
        },
    ])
}

/// `session` takes one of `item` out of where it lies.
pub(super) async fn lifts(state: &mut ShardState, session: SessionId, item: Serial) {
    let mut raw = vec![0x07];
    raw.extend(item.raw().to_be_bytes());
    raw.extend(1u16.to_be_bytes());
    let packet_id = 0x07;
    sends(state, session, ClientPacket::Unknown { packet_id, raw }).await;
}

/// How long a bandage takes `healer` on someone else.
fn work(state: &ShardState, healer: Serial) -> u64 {
    let stats = state.world.stats_of(healer).ok().flatten();
    crate::healing::delay_ticks(false, stats.unwrap_or_default().dex_val)
}

/// The acceptance of #235: two players make a party, go down, kill a creature of the first
/// floor whose corpse both loot, one falls and the other gets it up with a bandage, and the end
/// of the cycle brings both back to the plaza on their feet.
#[tokio::test]
async fn two_companions_clear_a_corpse_and_come_back_together() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    let stack = bandages(&mut state, bob)?;
    state.ensure_backpack(ann);
    joins(&mut state, ann, BOB, bob).await;
    both_below(&mut state, ann, bob)?;
    ticks(&mut state, 1).await;

    // Ann fights the goblin from her client until it dies.
    let here = state
        .world
        .mobile_snapshot(ann)
        .map_err(|e| e.to_string())?;
    let rule = crate::floor1::creatures(&crate::Content::test_embedded().catalog)
        .into_iter()
        .find(|rule| rule.name == "a goblin")
        .ok_or("the goblin rule")?;
    let spawn = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: rule.name,
        key: Some(rule.key),
        body: rule.body,
        hue: rule.hue,
        facet: here.facet,
        at: here.pos,
        home: here.pos,
        range: 0,
        temper: Temper::Calm,
        stats: rule.stats,
    });
    let goblin = run(&mut state, spawn)?.ok_or("a goblin")?;
    state.world.set_hits(goblin, 1).map_err(|e| e.to_string())?;
    sends(
        &mut state,
        ANN,
        ClientPacket::WarModeRequest { war_mode: true },
    )
    .await;
    sends(
        &mut state,
        ANN,
        ClientPacket::AttackRequest { serial: goblin },
    )
    .await;
    for _ in 0..2_000 {
        if !state.world.contains(goblin) {
            break;
        }
        ticks(&mut state, 1).await;
    }
    assert!(!state.world.contains(goblin), "the goblin fell");
    let corpse = *state.world.corpses().first().ok_or("a corpse")?;
    let one = trade::put_in(&mut state, corpse, "Bread", 0x103B, 1)?;
    let other = trade::put_in(&mut state, corpse, "Bread", 0x103B, 1)?;
    for (session, player, loot) in [(ANN, ann, one), (BOB, bob, other)] {
        lifts(&mut state, session, loot).await;
        assert_eq!(state.world.held_item(player), Some(loot), "both loot");
        run(&mut state, GameCommand::ReturnHeldItem { mobile: player })?;
        assert!(!state.law.is_criminal(player, state.tick));
    }

    // Ann falls, and Bob gets her up.
    falls(&mut state, ann).await?;
    sent(&mut rx);
    bandage(&mut state, BOB, stack, ann).await;
    assert_eq!(state.world.amount_of(stack), Ok(49), "one bandage used up");
    assert!(said(
        &to(ANN, &sent(&mut rx)),
        "Bob : Attempting to get you up."
    ));
    let takes = work(&state, bob);
    ticks(&mut state, takes).await;
    assert!(state.world.downed(ann).is_some(), "it takes its time");
    sent(&mut rx);
    ticks(&mut state, 1).await;
    assert!(state.world.downed(ann).is_none());
    let vitals = state.world.vitals_of(ann).map_err(|e| e.to_string())?;
    assert_eq!(vitals.hits, 1);
    let packets = sent(&mut rx);
    assert!(said(&to(ANN, &packets), "Bob põe você de pé outra vez."));
    assert!(said(&to(BOB, &packets), "Você põe Ann de pé outra vez."));
    // The one raised and its party member, who sees it: its real hits, stamina and mana.
    for session in [ANN, BOB] {
        let got = to(session, &packets);
        for shown in [
            ServerPacket::UpdateHits {
                serial: ann,
                hits_max: vitals.hits_max,
                hits: 1,
            },
            ServerPacket::UpdateStamina {
                serial: ann,
                stam_max: vitals.stam_max,
                stam: vitals.stam,
            },
            ServerPacket::UpdateMana {
                serial: ann,
                mana_max: vitals.mana_max,
                mana: vitals.mana,
            },
        ] {
            assert!(got.contains(&shown), "{session:?}: {shown:?}");
        }
        assert!(
            got.iter().any(|packet| matches!(packet,
                ServerPacket::MobileAnimation { serial, action: 21, forward: false, .. }
                    if *serial == ann)),
            "{session:?} sees her rise"
        );
    }

    // The cycle ends: both are back on the plaza, on their feet and in view of each other.
    expel(&mut state).await?;
    let (facet, _) = state.config.spawn;
    for (player, session, companion) in [(ann, ANN, bob), (bob, BOB, ann)] {
        let back = state
            .world
            .mobile_snapshot(player)
            .map_err(|e| e.to_string())?;
        assert_eq!(back.facet, facet);
        assert!(state.world.dead(player).is_none() && state.world.downed(player).is_none());
        assert!(state.visible_to(session, companion).is_some());
    }
    let db = state.db.as_ref().ok_or("a database")?;
    let logged = db.commands_after(0).map_err(|e| e.to_string())?;
    let rescue = GameCommand::Combat(CombatCmd::ReviveDowned {
        mobile: ann,
        rescuer: bob,
    });
    assert!(logged.iter().any(|op| op.record.command == rescue));
    replays(&state)
}

/// Whatever happens to the fallen or to the rescuer while the bandage is applied, it ends well:
/// nobody is raised twice, from afar, from the dead, or by someone who fell.
#[tokio::test]
async fn a_rescue_settles_every_race() -> Result<(), String> {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Race {
        Wakes,
        Executed,
        ExecutedForGood,
        Moved,
        LogsOut,
        TwoRescuers,
        RescuerFalls,
        RescuerLogsOut,
        FallsAgain,
        BegunBeforeTheFall,
    }
    for race in [
        Race::Wakes,
        Race::Executed,
        Race::ExecutedForGood,
        Race::Moved,
        Race::LogsOut,
        Race::TwoRescuers,
        Race::RescuerFalls,
        Race::RescuerLogsOut,
        Race::FallsAgain,
        Race::BegunBeforeTheFall,
    ] {
        let (mut state, mut rx, ann, bob) = plaza().await?;
        let stack = bandages(&mut state, bob)?;
        // Anybody rescues anybody: they are in no party.
        let cid = cid(&mut state)?;
        if race == Race::BegunBeforeTheFall {
            state.world.set_hits(ann, 5).map_err(|e| e.to_string())?;
        } else {
            falls(&mut state, ann).await?;
        }
        bandage(&mut state, BOB, stack, ann).await;
        assert!(state.bandaging.work_of(bob).is_some(), "{race:?}");
        let revive = |rescuer| {
            GameCommand::Combat(CombatCmd::ReviveDowned {
                mobile: ann,
                rescuer,
            })
        };
        let execute = GameCommand::Combat(CombatCmd::ExecuteDowned {
            attacker: cid,
            victim: ann,
        });
        ticks(&mut state, 20).await;
        let takes = work(&state, bob);
        match race {
            Race::Wakes => {
                let wakes = state.world.downed(ann).ok_or("down")?.wake_tick;
                let work = state.bandaging.work_of(bob).ok_or("work")?;
                // As if he had begun two seconds before she wakes.
                state.tick = wakes - 40;
                let fall = work.fall;
                state.bandaging.begin(bob, ann, fall, 50, state.tick);
            }
            Race::Executed => drop(run(&mut state, execute)?),
            Race::ExecutedForGood => {
                let id = state
                    .world
                    .explorer_progress(ann)
                    .map_err(|e| e.to_string())?;
                for _ in 0..id.knockout_charges {
                    raise_and_fall(&mut state, ann, cid).await?;
                }
                let since = state.world.downed(ann).map(|downed| downed.since_tick);
                state.bandaging.begin(bob, ann, since, 50, state.tick);
                run(&mut state, execute)?;
                assert!(state.world.permadead(ann).is_some());
            }
            Race::Moved => {
                let (facet, at) = state.config.spawn;
                let away = Point3D::new(at.x + 10, at.y, at.z);
                state
                    .world
                    .set_mobile_position(ann, facet, away)
                    .map_err(|e| e.to_string())?;
            }
            Race::LogsOut => state.handle_disconnect(ANN).await,
            Race::TwoRescuers => drop(run(&mut state, revive(cid))?),
            Race::RescuerFalls => falls(&mut state, bob).await?,
            Race::RescuerLogsOut => state.handle_disconnect(BOB).await,
            Race::FallsAgain => raise_and_fall(&mut state, ann, cid).await?,
            Race::BegunBeforeTheFall => falls(&mut state, ann).await?,
        }
        sent(&mut rx);
        ticks(&mut state, takes + 1).await;
        assert!(state.bandaging.is_idle(), "{race:?}: the bandage is done");
        let packets = to(BOB, &sent(&mut rx));
        let raised = said(&packets, "Você põe Ann de pé outra vez.");
        let down = state.world.downed(ann).is_some();
        let (expected, heard) = match race {
            Race::Executed => ((true, false), "Você põe Ann de pé outra vez."),
            Race::Wakes | Race::TwoRescuers => ((false, false), "You apply the bandages, but"),
            Race::ExecutedForGood => ((false, false), "You cannot heal that."),
            Race::Moved | Race::LogsOut => (
                (false, true),
                "You did not stay close enough to heal your target.",
            ),
            Race::RescuerFalls | Race::RescuerLogsOut => ((false, true), ""),
            Race::FallsAgain | Race::BegunBeforeTheFall => (
                (false, true),
                "Ann desmaiou enquanto você enfaixava. Só uma bandagem nova põe essa pessoa de pé.",
            ),
        };
        assert_eq!((raised, down), expected, "{race:?}");
        let healed = ["You apply the bandages, but", "You finish applying"];
        let told = packets.iter().any(|packet| {
            matches!(packet, ServerPacket::UnicodeMessage { text, .. }
                if text.starts_with(heard)
                    || heard == healed[0] && text.starts_with(healed[1]))
        });
        assert!(told || heard.is_empty(), "{race:?}: {packets:?}");
        replays(&state).map_err(|e| format!("{race:?}: {e}"))?;
    }
    Ok(())
}

/// `rescuer` raises `mobile`, which falls once more.
async fn raise_and_fall(
    state: &mut ShardState,
    mobile: Serial,
    rescuer: Serial,
) -> Result<(), String> {
    run(
        state,
        GameCommand::Combat(CombatCmd::ReviveDowned { mobile, rescuer }),
    )?;
    ticks(state, 1).await;
    falls(state, mobile).await
}

/// The clock's own wake is shown as a rescue is: whoever is near sees the fallen get up. A
/// rider sits on its mount all along, so it does not rise from the ground.
#[tokio::test]
async fn whoever_wakes_by_itself_is_seen_to_get_up() -> Result<(), String> {
    for riding in [false, true] {
        let (mut state, mut rx, ann, _) = plaza().await?;
        if riding {
            let (facet, at) = state.config.spawn;
            let horse = GameCommand::Creature(CreatureCmd::SpawnCreature {
                name: "a horse".to_string(),
                key: Some(RuleKey::of("horse")),
                body: 0x00C8,
                hue: 0,
                facet,
                at,
                home: at,
                range: 0,
                temper: Temper::Calm,
                stats: None,
            });
            let horse = run(&mut state, horse)?.ok_or("a horse")?;
            let tame = GameCommand::Creature(CreatureCmd::Tame {
                tamer: ann,
                creature: horse,
            });
            run(&mut state, tame)?;
            let mount = GameCommand::Creature(CreatureCmd::Mount {
                rider: ann,
                mount: horse,
            });
            run(&mut state, mount)?;
        }
        falls(&mut state, ann).await?;
        state.tick = state.world.downed(ann).ok_or("down")?.wake_tick;
        sent(&mut rx);
        ticks(&mut state, 1).await;
        assert!(state.world.downed(ann).is_none());
        let packets = sent(&mut rx);
        assert!(said(&to(ANN, &packets), "You wake up."));
        for session in [ANN, BOB] {
            let got = to(session, &packets);
            let hits = got.iter().any(|packet| {
                matches!(packet, ServerPacket::UpdateHits { serial, hits, .. }
                    if *serial == ann && *hits > 0)
            });
            assert!(hits, "{session:?}: {got:?}");
            let rises = got.iter().any(|packet| {
                matches!(packet, ServerPacket::MobileAnimation { serial, .. } if *serial == ann)
            });
            assert_eq!(rises, !riding, "{session:?}: {got:?}");
        }
    }
    Ok(())
}

/// The client's loot switch (RFC-0030 §3): while it is on, the party loots its owner's corpse
/// without crime. It is off until switched on, and covers nobody outside the party.
#[tokio::test]
async fn a_party_loots_whoever_lets_it() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = plaza().await?;
    state.ensure_backpack(bob);
    let (facet, at) = state.config.spawn;
    let switch = |can| ClientPacket::Party(PartyRequest::CanLoot(can));
    sends(&mut state, ANN, switch(true)).await;
    assert!(said(&to(ANN, &sent(&mut rx)), "You are not in a party."));
    let allow = "You have chosen to allow your party to loot your corpse.";
    let prevent = "You have chosen to prevent your party from looting your corpse.";

    // The corpse of someone who died innocent, as if it were Ann's.
    let prey = run(
        &mut state,
        GameCommand::Creature(CreatureCmd::SpawnCreature {
            name: "a rabbit".to_string(),
            key: Some(RuleKey::of("rabbit")),
            body: 0x00CD,
            hue: 0,
            facet,
            at,
            home: at,
            range: 0,
            temper: Temper::Calm,
            stats: None,
        }),
    )?
    .ok_or("a rabbit")?;
    let strike = GameCommand::Combat(CombatCmd::Strike {
        attacker: ann,
        defender: prey,
        damage: 10_000,
    });
    let corpse = run(&mut state, strike)?.ok_or("a corpse")?;
    state.law.corpse_fell(&state.world, ann, corpse, state.tick);
    let bread = trade::put_in(&mut state, corpse, "Bread", 0x103B, 9)?;

    // Bob loots with the switch off, then on, once Ann left the party, and in her next one.
    for (step, crime) in [
        ("off", true),
        ("on", false),
        ("left", true),
        ("next", false),
    ] {
        match step {
            "off" => joins(&mut state, ann, BOB, bob).await,
            "on" => {
                sends(&mut state, ANN, switch(false)).await;
                assert!(said(&to(ANN, &sent(&mut rx)), prevent));
                sends(&mut state, ANN, switch(true)).await;
                assert!(said(&to(ANN, &sent(&mut rx)), allow));
            }
            "left" => {
                let leave = ClientPacket::Party(PartyRequest::Remove(ann));
                sends(&mut state, ANN, leave).await;
            }
            _ => joins(&mut state, ann, BOB, bob).await,
        }
        // Past any earlier crime.
        state.tick += crate::law::CRIMINAL_TICKS;
        assert!(!state.law.is_criminal(bob, state.tick), "{step}");
        lifts(&mut state, BOB, bread).await;
        assert!(state.world.held_item(bob).is_some(), "{step}: in his hand");
        assert_eq!(state.law.is_criminal(bob, state.tick), crime, "{step}");
        run(&mut state, GameCommand::ReturnHeldItem { mobile: bob })?;
    }
    Ok(())
}

/// The loot switch holds from party to party, as dss-client remembers it, until its owner leaves
/// the game. Members are shown each other's stamina and mana when one joins and when a status bar
/// is asked for; others are not.
#[tokio::test]
async fn the_loot_switch_holds_until_its_owner_leaves_the_game() -> Result<(), String> {
    const CID: SessionId = SessionId(3);
    let (mut state, mut rx, ann, bob) = plaza().await?;
    let cid = cid(&mut state)?;
    state.sessions.entry(CID).or_default().account = Some(3);
    state.session_to_serial.insert(CID, cid);
    state.serial_to_session.insert(cid, CID);
    let ask = ClientPacket::StatusRequest {
        request: uo_protocol::StatusRequest::Status,
        serial: ann,
    };
    let shown = |packets: &[ServerPacket], wanted: &[ServerPacket]| {
        wanted.iter().all(|packet| packets.contains(packet))
    };

    sent(&mut rx);
    sends(&mut state, BOB, ask.clone()).await;
    let anns = pools(&state, ann)?;
    let packets = to(BOB, &sent(&mut rx));
    assert!(!packets.is_empty(), "her status bar");
    assert!(!packets.contains(&anns[0]) && !packets.contains(&anns[1]));
    joins(&mut state, ann, BOB, bob).await;
    let packets = sent(&mut rx);
    assert!(shown(&to(BOB, &packets), &anns), "the newcomer");
    assert!(shown(&to(ANN, &packets), &pools(&state, bob)?), "the rest");
    sends(&mut state, BOB, ask).await;
    assert!(shown(&to(BOB, &sent(&mut rx)), &anns), "asked for");

    joins(&mut state, ann, CID, cid).await;
    let switch = ClientPacket::Party(PartyRequest::CanLoot(true));
    sends(&mut state, BOB, switch).await;
    assert!(state.parties.may_loot(bob, cid));
    let leave = ClientPacket::Party(PartyRequest::Remove(bob));
    sends(&mut state, BOB, leave).await;
    assert!(!state.parties.may_loot(bob, cid), "he left");
    assert!(state.parties.together(ann, cid), "the party goes on");
    joins(&mut state, ann, BOB, bob).await;
    assert!(state.parties.may_loot(bob, cid), "his client says so still");
    state.handle_disconnect(BOB).await;
    state.session_to_serial.insert(BOB, bob);
    state.serial_to_session.insert(bob, BOB);
    joins(&mut state, ann, BOB, bob).await;
    assert!(state.parties.together(bob, cid), "back in the party");
    assert!(!state.parties.may_loot(bob, cid), "off again");
    Ok(())
}
