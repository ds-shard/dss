//! What a player and a mind make out by the light there is (RFC-0041 §2, `senses.rs`).

use super::law::{PLAZA, law_shard, spawn_player};
use super::portals::sent;
use super::*;
use crate::DEFAULT_AOI_RANGE;
use crate::miasma::MIASMA_LIGHT;
use crate::party::INVITE_TICKS;
use crate::poison::seen_by_others;
use crate::senses::{KEPT_TILES, SHAPE_HUE, SHAPE_NAME, SHAPE_NOTORIETY, sharp_range};
use crate::sky::{DAY_LIGHT, LIGHT_CHECK_TICKS, NIGHT_LIGHT};
use crate::view::notoriety_hue;
use uo_protocol::{MobileItem, PartyRequest, Properties};

const ANN: SessionId = SessionId(1);
const BOB: SessionId = SessionId(2);

/// A shard under the light `light` at any hour, with Ann on the plaza and Bob `away` tiles east.
async fn two_apart(
    light: u8,
    away: u16,
) -> Result<(ShardState, mpsc::Receiver<NetCommand>, Serial, Serial), String> {
    let (mut state, mut rx) = law_shard(None, false)?;
    state.config.sky.fixed_light = Some(light);
    let ann = spawn_player(&mut state, 1, "Ann", ANN)?;
    let bob = spawn_player(&mut state, 2, "Bob", BOB)?;
    walk(&mut state, bob, away).await?;
    state.run_tick(0.05).await;
    sent(&mut rx);
    Ok((state, rx, ann, bob))
}

/// `who` is `away` tiles east of the plaza from now on, and those around are told.
async fn walk(state: &mut ShardState, who: Serial, away: u16) -> Result<(), String> {
    let before = state.world.mobile_snapshot(who);
    let before = state.others_in_view(&before.map_err(|e| e.to_string())?);
    let to = Point3D::new(PLAZA.x + away, PLAZA.y, PLAZA.z);
    let moved = state.world.set_mobile_position(who, Facet::Felucca, to);
    moved.map_err(|e| e.to_string())?;
    state.announce_move(who, &before).await;
    Ok(())
}

/// How `mobile` was last drawn to `session` in `packets`, as a whole: its hue, how it stands
/// with the law, and what it wears.
fn drawn(
    packets: &[(SessionId, ServerPacket)],
    session: SessionId,
    mobile: Serial,
) -> Option<(u16, Notoriety, Vec<MobileItem>)> {
    packets.iter().rev().find_map(|(to, packet)| match packet {
        ServerPacket::MobileIncoming {
            serial,
            hue,
            notoriety,
            items,
            ..
        } if *to == session && *serial == mobile => Some((*hue, *notoriety, items.clone())),
        _ => None,
    })
}

#[tokio::test]
async fn at_night_somebody_far_off_is_a_shape_until_it_comes_near() -> Result<(), String> {
    let (mut state, mut rx, _, bob) = two_apart(NIGHT_LIGHT, sharp_range(NIGHT_LIGHT) + 1).await?;
    state.send_mobile_incoming(ANN, bob).await;
    let far = drawn(&sent(&mut rx), ANN, bob).ok_or("drawn")?;
    assert_eq!(far, (SHAPE_HUE, SHAPE_NOTORIETY, Vec::new()));

    walk(&mut state, bob, sharp_range(NIGHT_LIGHT)).await?;
    let near = drawn(&sent(&mut rx), ANN, bob).ok_or("drawn anew")?;
    assert_ne!(near.0, SHAPE_HUE);
    assert_eq!(near.1, Notoriety::Innocent);
    assert!(!near.2.is_empty(), "what he wears shows");

    // Between two steps on the same side of the line he only moves.
    walk(&mut state, bob, sharp_range(NIGHT_LIGHT) - 1).await?;
    let packets = sent(&mut rx);
    assert_eq!(drawn(&packets, ANN, bob), None);
    assert!(packets.iter().any(|(to, packet)| *to == ANN
        && matches!(packet, ServerPacket::MobileMoving { serial, .. } if *serial == bob)));

    let kept = sharp_range(NIGHT_LIGHT) + KEPT_TILES;
    walk(&mut state, bob, kept + 1).await?;
    let gone_far = drawn(&sent(&mut rx), ANN, bob).ok_or("a shape again")?;
    assert_eq!(gone_far, far);

    walk(&mut state, bob, kept + 2).await?;
    let packets = sent(&mut rx);
    assert_eq!(drawn(&packets, ANN, bob), None);
    let steps = packets.iter().filter_map(|(to, packet)| match packet {
        ServerPacket::MobileMoving {
            serial,
            hue,
            notoriety,
            ..
        } if *to == ANN && *serial == bob => Some((*hue, *notoriety)),
        _ => None,
    });
    let steps: Vec<_> = steps.collect();
    assert_eq!(steps, [(SHAPE_HUE, SHAPE_NOTORIETY)], "a shape moves");
    Ok(())
}

/// The client calls somebody what it was last told: each time the line is crossed, whoever of the
/// two walked, it is told anew.
#[tokio::test]
async fn the_name_follows_the_picture() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) =
        two_apart(NIGHT_LIGHT, sharp_range(NIGHT_LIGHT) + 1).await?;
    state.send_mobile_incoming(ANN, bob).await;
    for (who, away, name) in [
        (bob, sharp_range(NIGHT_LIGHT), "Bob"),
        (bob, sharp_range(NIGHT_LIGHT) + KEPT_TILES + 1, SHAPE_NAME),
        (ann, KEPT_TILES + 1, "Bob"),
        (ann, 0, SHAPE_NAME),
    ] {
        sent(&mut rx);
        walk(&mut state, who, away).await?;
        let mut packets = sent(&mut rx);
        packets.retain(|(to, _)| *to == ANN);
        let at = |sought: &dyn Fn(&ServerPacket) -> bool| {
            let mut packets = packets.iter();
            packets.position(|(_, packet)| sought(packet))
        };
        let picture = at(
            &|packet| matches!(packet, ServerPacket::MobileIncoming { serial, .. } if *serial == bob),
        );
        let told = at(&|packet| {
            matches!(packet, ServerPacket::MobileStatus { serial, name: told, .. }
                if *serial == bob && told == name)
        });
        assert!(picture.is_some() && told > picture, "{name}: {packets:?}");
    }
    Ok(())
}

/// What a shape wears, puts on or is asked for by its serial never leaves the shard.
#[tokio::test]
async fn nothing_tells_what_a_shape_wears() -> Result<(), String> {
    for (light, shows) in [(DAY_LIGHT, true), (NIGHT_LIGHT, false)] {
        let (mut state, mut rx, _, bob) = two_apart(light, sharp_range(NIGHT_LIGHT) + 1).await?;
        let garment = state
            .world
            .spawn_worn(bob, "iron plate", Layer::InnerTorso, 0x1415, 0);
        let garment = garment.map_err(|e| e.to_string())?;
        let told = |packets: Vec<(SessionId, ServerPacket)>| {
            packets.iter().any(|(to, packet)| {
                *to == ANN
                    && matches!(
                        packet,
                        ServerPacket::WornItem { .. } | ServerPacket::UnicodeMessage { .. }
                    )
            })
        };
        state.show_worn_item(bob, garment).await;
        assert_eq!(told(sent(&mut rx)), shows, "put on");
        state.handle_single_click(ANN, garment).await;
        assert_eq!(told(sent(&mut rx)), shows, "clicked");
        let mut lift = vec![0x07];
        lift.extend(garment.raw().to_be_bytes());
        lift.extend([0, 1]);
        state.handle_lift_request(ANN, &lift).await;
        let packets = sent(&mut rx);
        let worn = |packet: &ServerPacket| matches!(packet, ServerPacket::WornItem { .. });
        let shown = packets.iter().any(|(to, it)| *to == ANN && worn(it));
        assert_eq!(shown, shows, "a lift refused");
        state.handle_lift_request(BOB, &lift).await;
        let gone = (ANN, ServerPacket::RemoveEntity { serial: garment });
        assert_eq!(sent(&mut rx).contains(&gone), shows, "taken off");
    }
    Ok(())
}

/// Whoever paces along the line where a shape begins is drawn once, not at every step; and one
/// who was never made out is a shape there.
#[tokio::test]
async fn pacing_along_the_line_does_not_flicker() -> Result<(), String> {
    let line = sharp_range(NIGHT_LIGHT);
    let (mut state, mut rx, ann, bob) = two_apart(NIGHT_LIGHT, line).await?;
    state.send_mobile_incoming(ANN, bob).await;
    assert_ne!(drawn(&sent(&mut rx), ANN, bob).ok_or("Bob")?.0, SHAPE_HUE);
    let steps = [line + 1, line, line + KEPT_TILES, line, line + 1];
    let told_anew = |packets: &[(SessionId, ServerPacket)]| {
        let of_bob = |packet: &ServerPacket| match packet {
            ServerPacket::MobileIncoming { serial, .. }
            | ServerPacket::MobileStatus { serial, .. } => *serial == bob,
            _ => false,
        };
        packets.iter().any(|(to, it)| *to == ANN && of_bob(it))
    };
    for away in steps {
        walk(&mut state, bob, away).await?;
        assert!(!told_anew(&sent(&mut rx)), "Bob {away} tiles off");
    }
    walk(&mut state, bob, line).await?;
    for away in [1, 0, 1, 0] {
        // Ann steps away from him, for a change.
        let me = state.world.mobile_snapshot(ann);
        let me = me.map_err(|e| e.to_string())?;
        let before = state.others_in_view(&me);
        let to = Point3D::new(PLAZA.x - away, PLAZA.y, PLAZA.z);
        let moved = state.world.set_mobile_position(ann, Facet::Felucca, to);
        moved.map_err(|e| e.to_string())?;
        state.announce_move(ann, &before).await;
        assert!(!told_anew(&sent(&mut rx)), "Ann {away} tiles back");
    }

    // Out of her view and back to the same tile, he is nobody she knows.
    walk(&mut state, bob, DEFAULT_AOI_RANGE + 1).await?;
    walk(&mut state, bob, line + 1).await?;
    let (hue, ..) = drawn(&sent(&mut rx), ANN, bob).ok_or("Bob again")?;
    assert_eq!(hue, SHAPE_HUE);
    Ok(())
}

/// What the client of Ann is told of a body: its colour each time it is drawn, whether it is
/// dressed, and what it is called when she clicks on it and points at it.
async fn told_of_body(
    state: &mut ShardState,
    rx: &mut mpsc::Receiver<NetCommand>,
    corpse: Serial,
) -> (Vec<u16>, bool, Vec<String>) {
    state.handle_single_click(ANN, corpse).await;
    let asked = ClientPacket::PropertiesRequest(vec![corpse]);
    rescue::sends(state, ANN, asked).await;
    let (mut hues, mut dressed, mut names) = (Vec::new(), false, Vec::new());
    for (to, packet) in sent(rx) {
        match packet {
            _ if to != ANN => {}
            ServerPacket::WorldItem { item, .. } if item.serial == corpse => hues.push(item.hue),
            ServerPacket::CorpseClothing { .. } | ServerPacket::ContainerContents { .. } => {
                dressed = true;
            }
            ServerPacket::UnicodeMessage { text, .. } => names.push(text),
            ServerPacket::Properties(Properties { lines, .. }) => names.extend(lines),
            _ => {}
        }
    }
    (hues, dressed, names)
}

/// Bob dies where he stands, in a shirt, and everyone around is told.
async fn dies(state: &mut ShardState, bob: Serial) -> Result<Serial, String> {
    let shirt = state
        .world
        .spawn_worn(bob, "shirt", Layer::Shirt, 0x1517, 0);
    shirt.map_err(|e| e.to_string())?;
    state.world.poison(bob, 0).map_err(|e| e.to_string())?;
    let fallen = state.world.mobile_snapshot(bob);
    let fallen = fallen.map_err(|e| e.to_string())?;
    let bite = GameCommand::Combat(CombatCmd::PoisonDamage {
        mobile: bob,
        damage: 500,
        source: None,
    });
    let corpse = state.apply_command(bite).map_err(|e| format!("{e:?}"))?;
    let corpse = corpse.ok_or("Bob died")?;
    state.announce_death(&fallen, corpse).await;
    Ok(corpse)
}

/// The body of who died far off in the dark is a shape as well: neither its name nor what it wore
/// is told until one comes near. From then on one knows whose it is.
#[tokio::test]
async fn the_body_of_a_shape_names_no_one_until_one_comes_near() -> Result<(), String> {
    let line = sharp_range(NIGHT_LIGHT);
    let (mut state, mut rx, ann, bob) = two_apart(NIGHT_LIGHT, line + 1).await?;
    state.send_mobile_incoming(ANN, bob).await;
    let corpse = dies(&mut state, bob).await?;
    let shape = vec![SHAPE_NAME.to_string(); 2];
    let told = told_of_body(&mut state, &mut rx, corpse).await;
    assert_eq!(told, (vec![SHAPE_HUE], false, shape));

    // Somebody by the body takes a shirt off it: nothing she could tell.
    let clothing = state.world.corpse_clothing(corpse);
    let clothing = clothing.map_err(|e| e.to_string())?;
    let &(shirt, _) = clothing.first().ok_or("Bob was dressed")?;
    state.undress_corpse(None, corpse, shirt).await;
    let gone = (ANN, ServerPacket::RemoveEntity { serial: shirt });
    assert!(!sent(&mut rx).contains(&gone));

    walk(&mut state, ann, 1).await?;
    let (hues, dressed, names) = told_of_body(&mut state, &mut rx, corpse).await;
    assert!(hues.len() == 1 && hues[0] != SHAPE_HUE, "{hues:?}");
    assert!(dressed);
    assert_eq!(names.first().map(String::as_str), Some("corpse of Bob"));
    assert!(!names.contains(&SHAPE_NAME.to_string()), "{names:?}");

    // She steps back: she has seen whose it is, and nothing is drawn again.
    walk(&mut state, ann, 0).await?;
    let (hues, _, names) = told_of_body(&mut state, &mut rx, corpse).await;
    assert_eq!(hues, Vec::<u16>::new());
    assert_eq!(names.first().map(String::as_str), Some("corpse of Bob"));
    state.undress_corpse(None, corpse, shirt).await;
    assert!(sent(&mut rx).contains(&gone));
    Ok(())
}

/// Whoever made out who fell knows whose body it is, on the line or by day; and day shows a body
/// that the night hid.
#[tokio::test]
async fn a_body_is_known_to_who_saw_who_fell() -> Result<(), String> {
    let line = sharp_range(NIGHT_LIGHT);
    let (mut state, mut rx, _, bob) = two_apart(NIGHT_LIGHT, line).await?;
    state.send_mobile_incoming(ANN, bob).await;
    walk(&mut state, bob, line + 1).await?;
    let corpse = dies(&mut state, bob).await?;
    let (_, dressed, names) = told_of_body(&mut state, &mut rx, corpse).await;
    assert!(dressed);
    assert_eq!(names.first().map(String::as_str), Some("corpse of Bob"));

    let (mut state, mut rx, ann, bob) = two_apart(NIGHT_LIGHT, line + 1).await?;
    state.send_mobile_incoming(ANN, bob).await;
    let corpse = dies(&mut state, bob).await?;
    sent(&mut rx);
    state.config.sky.fixed_light = Some(DAY_LIGHT);
    let me = state.world.mobile_snapshot(ann);
    let me = me.map_err(|e| e.to_string())?;
    state.send_light(ANN, &me).await;
    let (hues, dressed, names) = told_of_body(&mut state, &mut rx, corpse).await;
    assert!(hues.len() == 1 && hues[0] != SHAPE_HUE, "{hues:?}");
    assert!(dressed);
    assert_eq!(names.first().map(String::as_str), Some("corpse of Bob"));
    Ok(())
}

/// A client that answers a cursor with the serial of somebody out of its player's sight invites
/// nobody, and hears what it would if there were nobody by that serial.
#[tokio::test]
async fn nobody_out_of_sight_is_asked_into_a_party() -> Result<(), String> {
    let nobody = Serial::new(0x00FF_FFF0);
    let mut answers = Vec::new();
    for (away, hides, asked) in [
        (DEFAULT_AOI_RANGE + 1, false, None),
        (1, true, None),
        (1, false, Some(nobody)),
        (1, false, None),
    ] {
        let (mut state, mut rx, ann, bob) = two_apart(DAY_LIGHT, away).await?;
        if hides {
            let hide = GameCommand::Hide {
                mobile: bob,
                stealth_steps: 0,
            };
            state.apply_command(hide).map_err(|e| format!("{e:?}"))?;
        }
        rescue::sends(&mut state, ANN, ClientPacket::Party(PartyRequest::Add)).await;
        sent(&mut rx);
        rescue::picks(&mut state, ANN, asked.unwrap_or(bob)).await;
        let packets = sent(&mut rx);
        let invited = packets.iter().any(|(to, _)| *to == BOB);
        let lines = packets.into_iter().filter_map(|(to, packet)| match packet {
            ServerPacket::UnicodeMessage { text, .. } if to == ANN => Some(text),
            _ => None,
        });
        answers.push((invited, lines.collect::<Vec<_>>()));
        let accept = ClientPacket::Party(PartyRequest::Accept(ann));
        rescue::sends(&mut state, BOB, accept).await;
        assert_eq!(state.parties.together(ann, bob), invited);
    }
    let [far, hidden, nobody, near] = answers.as_slice() else {
        return Err("four answers".to_string());
    };
    assert!(near.0 && !nobody.0);
    assert_eq!((far, hidden), (nobody, nobody));
    Ok(())
}

#[tokio::test]
async fn the_light_changes_who_is_made_out() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = two_apart(DAY_LIGHT, DEFAULT_AOI_RANGE).await?;
    for (light, shape) in [(NIGHT_LIGHT, true), (DAY_LIGHT, false)] {
        let seen = state.world.mobile_snapshot(bob);
        let seen = seen.map_err(|e| e.to_string())?;
        state.config.sky.fixed_light = Some(light);
        assert_eq!(state.makes_out(ann, &seen), shape, "as the screen shows");
        let me = state.world.mobile_snapshot(ann);
        let me = me.map_err(|e| e.to_string())?;
        state.send_light(ANN, &me).await;
        let (hue, ..) = drawn(&sent(&mut rx), ANN, bob).ok_or("drawn anew")?;
        assert_eq!(hue == SHAPE_HUE, shape, "light {light}");
        state.send_light(ANN, &me).await;
        assert_eq!(drawn(&sent(&mut rx), ANN, bob), None, "once is enough");
    }
    Ok(())
}

/// Whoever comes from the light into the dark is told of the dark first, so nobody it finds there
/// is drawn as it is and then as a shape.
#[tokio::test]
async fn the_light_comes_before_the_picture() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = two_apart(DAY_LIGHT, 60).await?;
    state.config.sky.fixed_light = Some(NIGHT_LIGHT);
    walk(&mut state, ann, 60 - (sharp_range(NIGHT_LIGHT) + 1)).await?;
    let mut packets = sent(&mut rx);
    packets.retain(|(to, _)| *to == ANN);
    let mut told = packets.iter().filter_map(|(_, packet)| match packet {
        ServerPacket::GlobalLight { level } => Some(u16::from(*level)),
        ServerPacket::MobileIncoming { serial, hue, .. } if *serial == bob => Some(*hue),
        _ => None,
    });
    let first = [told.next(), told.next(), told.next()];
    let night = u16::from(NIGHT_LIGHT);
    assert_eq!(first, [Some(night), Some(SHAPE_HUE), None], "{packets:?}");
    Ok(())
}

#[tokio::test]
async fn a_shape_has_no_name_and_no_paperdoll() -> Result<(), String> {
    // Test in miasma light so the shape stands past sharp sight (16) yet within speech range (18).
    for (light, name) in [(DAY_LIGHT, "Bob"), (MIASMA_LIGHT, SHAPE_NAME)] {
        let (mut state, mut rx, _, bob) = two_apart(light, sharp_range(MIASMA_LIGHT) + 1).await?;
        state.handle_single_click(ANN, bob).await;
        state
            .handle_status_request(ANN, uo_protocol::StatusRequest::Status, bob)
            .await;
        state.handle_double_click(ANN, bob, false).await;
        let (lang, text) = ("ENU".to_string(), "hail".to_string());
        state.handle_unicode_speech(BOB, 0, 0, 3, lang, text).await;
        let seen = state.world.mobile_snapshot(bob);
        let seen = seen.map_err(|e| e.to_string())?;
        state.announce_poison(&seen, 0).await;
        let hue = notoriety_hue(if name == SHAPE_NAME {
            SHAPE_NOTORIETY
        } else {
            Notoriety::Innocent
        });
        let (mut names, mut dolls) = (Vec::new(), 0);
        for (to, packet) in sent(&mut rx) {
            if to != ANN {
                continue;
            }
            match packet {
                ServerPacket::UnicodeMessage {
                    serial,
                    name: told,
                    text,
                    hue: colour,
                    ..
                } if serial == bob => {
                    if text == told {
                        assert_eq!(colour, hue, "the click's label");
                    }
                    if text.contains("looks ill") {
                        assert_eq!(text, seen_by_others(0, name));
                    }
                    names.push(told);
                }
                ServerPacket::MobileStatus { serial, name, .. } if serial == bob => {
                    names.push(name);
                }
                ServerPacket::OpenPaperdoll { serial, .. } if serial == bob => dolls += 1,
                _ => {}
            }
        }
        assert_eq!(
            names.len(),
            4,
            "a click, a bar, a word and poison: {names:?}"
        );
        assert!(names.iter().all(|told| told == name), "{names:?}");
        assert_eq!(dolls, usize::from(name == "Bob"));
    }
    Ok(())
}

/// Nobody learns who a shape is by asking it into a party, nor by what a vendor says to it.
#[tokio::test]
async fn an_invitation_nobody_answers_names_no_one() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) =
        two_apart(NIGHT_LIGHT, sharp_range(NIGHT_LIGHT) + 1).await?;
    rescue::sends(&mut state, ANN, ClientPacket::Party(PartyRequest::Add)).await;
    rescue::picks(&mut state, ANN, bob).await;
    // Day breaks before it runs out, and she sees him: the answer still names whom she asked.
    state.say_to(ANN, bob, "Greetings.").await;
    state.config.sky.fixed_light = Some(DAY_LIGHT);
    let me = state.world.mobile_snapshot(ann);
    let me = me.map_err(|e| e.to_string())?;
    state.tell_light(ANN, &me).await;
    state.tick += INVITE_TICKS + 1;
    state.run_parties().await;
    let mut lines = Vec::new();
    for (to, packet) in sent(&mut rx) {
        if let ServerPacket::UnicodeMessage { name, text, .. } = packet
            && to == ANN
        {
            assert!(!name.contains("Bob") && !text.contains("Bob"), "{text}");
            lines.push(format!("{name}: {text}"));
        }
    }
    let declined = |line: &String| line.ends_with("a shape : Does not wish to join the party.");
    assert!(lines.iter().any(declined), "{lines:?}");
    assert!(lines.contains(&"a shape: Greetings.".to_string()));
    assert!(!state.parties.together(ann, bob));
    Ok(())
}

/// Who joins one's party far off in the dark is drawn as it is soon after, though nobody moves.
#[tokio::test]
async fn ones_party_is_known_in_the_dark() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) =
        two_apart(NIGHT_LIGHT, sharp_range(NIGHT_LIGHT) + 1).await?;
    state.send_mobile_incoming(ANN, bob).await;
    state.send_mobile_incoming(BOB, ann).await;
    let seen = state.world.mobile_snapshot(bob);
    let seen = seen.map_err(|e| e.to_string())?;
    assert!(!state.makes_out(ann, &seen));
    sent(&mut rx);
    rescue::joins(&mut state, ann, BOB, bob).await;
    let packets = sent(&mut rx);
    assert!(packets.iter().any(|(to, packet)| *to == BOB
        && matches!(packet, ServerPacket::UnicodeMessage { text, .. }
            if text.starts_with("a shape : You are invited"))));
    assert!(state.makes_out(ann, &seen));
    for _ in 0..=LIGHT_CHECK_TICKS {
        state.run_tick(0.05).await;
    }
    let packets = sent(&mut rx);
    assert_ne!(drawn(&packets, ANN, bob).ok_or("Bob")?.0, SHAPE_HUE);
    assert_ne!(drawn(&packets, BOB, ann).ok_or("Ann")?.0, SHAPE_HUE);
    Ok(())
}

#[tokio::test]
async fn ones_pet_is_known_in_the_dark() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = two_apart(NIGHT_LIGHT, sharp_range(NIGHT_LIGHT) + 1).await?;
    let at = Point3D::new(PLAZA.x, PLAZA.y + sharp_range(NIGHT_LIGHT) + 1, PLAZA.z);
    let horse = GameCommand::Creature(CreatureCmd::SpawnCreature {
        name: "a horse".to_string(),
        key: Some(RuleKey::of("horse")),
        body: 0x00C8,
        hue: 0,
        facet: Facet::Felucca,
        at,
        home: at,
        range: 4,
        temper: uo_ecsr::Temper::Calm,
        stats: None,
    });
    let horse = state.apply_command(horse).map_err(|e| format!("{e:?}"))?;
    let horse = horse.ok_or("a horse")?;
    let tame = GameCommand::Creature(CreatureCmd::Tame {
        tamer: ann,
        creature: horse,
    });
    state.apply_command(tame).map_err(|e| format!("{e:?}"))?;
    let seen = state.world.mobile_snapshot(horse);
    let seen = seen.map_err(|e| e.to_string())?;
    assert!(state.makes_out(ann, &seen));
    assert!(!state.makes_out(bob, &seen));
    Ok(())
}

/// Whoever only sees a shape strike somebody does not know who it was. Whoever is struck does.
#[tokio::test]
async fn a_shape_that_strikes_is_not_known() -> Result<(), String> {
    for (away, knows) in [
        (sharp_range(MIASMA_LIGHT), true),
        (sharp_range(MIASMA_LIGHT) + 1, false),
    ] {
        let (mut state, _rx, ann, bob) = two_apart(MIASMA_LIGHT, away).await?;
        let cid = spawn_player(&mut state, 3, "Cid", SessionId(3))?;
        walk(&mut state, cid, away + 9).await?;
        state.harm(bob, cid).await;
        assert_eq!(state.law.knows_criminal(ann, bob, state.tick), knows);
        assert!(state.law.knows_criminal(cid, bob, state.tick));
    }
    Ok(())
}
