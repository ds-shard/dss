//! What a player and a mind make out by the light there is (RFC-0041 §2, `senses.rs`).

use super::law::{PLAZA, law_shard, spawn_player};
use super::portals::sent;
use super::*;
use crate::miasma::MIASMA_LIGHT;
use crate::senses::{SHAPE_HUE, SHAPE_NAME, SHAPE_NOTORIETY};
use crate::sky::{DAY_LIGHT, NIGHT_LIGHT};
use uo_protocol::MobileItem;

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
    let (mut state, mut rx, _, bob) = two_apart(NIGHT_LIGHT, 13).await?;
    state.send_mobile_incoming(ANN, bob).await;
    let far = drawn(&sent(&mut rx), ANN, bob).ok_or("drawn")?;
    assert_eq!(far, (SHAPE_HUE, SHAPE_NOTORIETY, Vec::new()));

    walk(&mut state, bob, 12).await?;
    let near = drawn(&sent(&mut rx), ANN, bob).ok_or("drawn anew")?;
    assert_ne!(near.0, SHAPE_HUE);
    assert_eq!(near.1, Notoriety::Innocent);
    assert!(!near.2.is_empty(), "what he wears shows");

    // Between two steps on the same side of the line he only moves.
    walk(&mut state, bob, 11).await?;
    let packets = sent(&mut rx);
    assert_eq!(drawn(&packets, ANN, bob), None);
    assert!(packets.iter().any(|(to, packet)| *to == ANN
        && matches!(packet, ServerPacket::MobileMoving { serial, .. } if *serial == bob)));

    walk(&mut state, bob, 13).await?;
    let gone_far = drawn(&sent(&mut rx), ANN, bob).ok_or("a shape again")?;
    assert_eq!(gone_far, far);
    Ok(())
}

#[tokio::test]
async fn whoever_walks_up_to_a_shape_makes_it_out() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = two_apart(NIGHT_LIGHT, 13).await?;
    state.send_mobile_incoming(ANN, bob).await;
    sent(&mut rx);
    walk(&mut state, ann, 1).await?;
    let packets = sent(&mut rx);
    assert_ne!(drawn(&packets, ANN, bob).ok_or("drawn")?.0, SHAPE_HUE);
    Ok(())
}

#[tokio::test]
async fn the_light_changes_who_is_made_out() -> Result<(), String> {
    let (mut state, mut rx, ann, bob) = two_apart(DAY_LIGHT, 18).await?;
    for (light, shape) in [(NIGHT_LIGHT, true), (DAY_LIGHT, false)] {
        state.config.sky.fixed_light = Some(light);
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

#[tokio::test]
async fn a_shape_has_no_name_and_no_paperdoll() -> Result<(), String> {
    for (light, name) in [(DAY_LIGHT, "Bob"), (NIGHT_LIGHT, SHAPE_NAME)] {
        let (mut state, mut rx, _, bob) = two_apart(light, 13).await?;
        state.handle_single_click(ANN, bob).await;
        state
            .handle_status_request(ANN, uo_protocol::StatusRequest::Status, bob)
            .await;
        state.handle_double_click(ANN, bob, false).await;
        let (lang, text) = ("ENU".to_string(), "hail".to_string());
        state.handle_unicode_speech(BOB, 0, 0, 3, lang, text).await;
        let (mut names, mut dolls) = (Vec::new(), 0);
        for (to, packet) in sent(&mut rx) {
            if to != ANN {
                continue;
            }
            match packet {
                ServerPacket::UnicodeMessage { serial, name, .. }
                | ServerPacket::MobileStatus { serial, name, .. }
                    if serial == bob =>
                {
                    names.push(name);
                }
                ServerPacket::OpenPaperdoll { serial, .. } if serial == bob => dolls += 1,
                _ => {}
            }
        }
        assert_eq!(
            names.len(),
            3,
            "a click, a status bar and a word: {names:?}"
        );
        assert!(names.iter().all(|told| told == name), "{names:?}");
        assert_eq!(dolls, usize::from(name == "Bob"));
    }
    Ok(())
}

#[tokio::test]
async fn ones_party_is_known_in_the_dark() -> Result<(), String> {
    let (mut state, _rx, ann, bob) = two_apart(NIGHT_LIGHT, 13).await?;
    let seen = state.world.mobile_snapshot(bob);
    let seen = seen.map_err(|e| e.to_string())?;
    assert!(!state.makes_out(ann, &seen));
    rescue::joins(&mut state, ann, BOB, bob).await;
    assert!(state.makes_out(ann, &seen));
    Ok(())
}

/// Whoever only sees a shape strike somebody does not know who it was. Whoever is struck does.
#[tokio::test]
async fn a_shape_that_strikes_is_not_known() -> Result<(), String> {
    for (away, knows) in [(8, true), (9, false)] {
        let (mut state, _rx, ann, bob) = two_apart(MIASMA_LIGHT, away).await?;
        let cid = spawn_player(&mut state, 3, "Cid", SessionId(3))?;
        walk(&mut state, cid, away + 9).await?;
        state.harm(bob, cid).await;
        assert_eq!(state.law.knows_criminal(ann, bob, state.tick), knows);
        assert!(state.law.knows_criminal(cid, bob, state.tick));
    }
    Ok(())
}
