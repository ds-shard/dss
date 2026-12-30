//! What each player sees (RFC-0014, RFC-0021): mobiles and items entering and leaving
//! view, and how they are drawn.

use std::collections::BTreeSet;

use tracing::warn;
use uo_ecsr::{ItemRoot, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::{GroundItem, MobileItem, ServerPacket, WorldItemLayout};
use uo_types::{Facet, Layer, MobileFlags, Notoriety, Point3D, Serial};

use crate::DEFAULT_AOI_RANGE;
use crate::field_of_view::Sight;
use crate::senses::{SHAPE_HUE, SHAPE_NOTORIETY};
use crate::state::ShardState;

impl ShardState {
    /// Mobiles other than `snapshot`'s own within its view range, sorted by serial.
    pub(crate) fn others_in_view(&self, snapshot: &MobileSnapshot) -> BTreeSet<Serial> {
        self.world
            .mobiles_in_range(snapshot.facet, snapshot.pos, DEFAULT_AOI_RANGE)
            .into_iter()
            .filter(|&other| other != snapshot.serial)
            .collect()
    }

    /// Sends `0x78` MobileIncoming for `mobile`, with what it wears, in the item format the
    /// session's client reads. Nothing is sent when the session's player does not see `mobile`
    /// (a ghost, see [`Self::could_see`], or one out of sight, see `field_of_view.rs`), and one it does not make out is a shape (`senses.rs`): its
    /// body and what it rides, in black.
    pub(crate) async fn send_mobile_incoming(&mut self, session: SessionId, mobile: Serial) {
        let snapshot = match self.world.mobile_snapshot(mobile) {
            Ok(snapshot) => snapshot,
            Err(err) => {
                warn!(?session, %mobile, %err, "mobile_snapshot failed for 0x78");
                return;
            }
        };
        let viewer = self.session_to_serial.get(&session).copied();
        if viewer.is_some_and(|viewer| !self.could_see(viewer, &snapshot)) {
            return;
        }
        match self.look(session, &snapshot) {
            Sight::Kept | Sight::Found => {}
            Sight::Lost => {
                self.send_packet(session, ServerPacket::RemoveEntity { serial: mobile })
                    .await;
                return;
            }
            Sight::Unseen => return,
        }
        let shape = viewer.is_some_and(|viewer| !self.makes_out(viewer, &snapshot));
        self.note_shape(session, mobile, shape);
        let item_hues = self
            .sessions
            .get(&session)
            .is_none_or(|s| s.client_version.new_mobile_incoming());
        let items = self
            .world
            .worn_items(mobile)
            .unwrap_or_default()
            .into_iter()
            .filter(|worn| worn.graphic & 0x8000 == 0 && worn.layer != Layer::Bank)
            .filter(|worn| !shape || worn.layer == Layer::Mount)
            .map(|worn| MobileItem {
                serial: worn.serial,
                graphic: worn.graphic,
                layer: worn.layer,
                hue: if shape { SHAPE_HUE } else { worn.hue },
            })
            .collect();
        self.send_packet(
            session,
            ServerPacket::MobileIncoming {
                serial: snapshot.serial,
                body: snapshot.body,
                pos: snapshot.pos,
                direction: snapshot.direction,
                hue: if shape { SHAPE_HUE } else { snapshot.hue },
                flags: mobile_flags(&snapshot),
                notoriety: if shape {
                    SHAPE_NOTORIETY
                } else {
                    self.notoriety_for(viewer, mobile)
                },
                items,
                item_hues,
            },
        )
        .await;
        self.send_poison_bar(session, &snapshot).await;
        self.send_body_scale(session, &snapshot).await;
    }

    /// Shows an item that just appeared on the ground to the players who have it in view.
    pub(crate) async fn announce_item(&mut self, item: Serial) {
        self.announce_item_except(item, None).await;
    }

    /// [`Self::announce_item`], but for `except`, which knows of it already.
    pub(crate) async fn announce_item_except(&mut self, item: Serial, except: Option<SessionId>) {
        let Ok(ground) = self.world.ground_item(item) else {
            return;
        };
        for mobile in self
            .world
            .mobiles_in_range(ground.facet, ground.pos, DEFAULT_AOI_RANGE)
        {
            if let Some(&session) = self.serial_to_session.get(&mobile)
                && Some(session) != except
            {
                self.show_ground_item(session, item, ground.pos).await;
            }
        }
    }

    /// Removes an item that left the ground at `pos` from every client that draws it (`0x1D`):
    /// those of the players who have `pos` in view, unless it was still to be sent to them, and
    /// those that left it behind and were not told yet.
    pub(crate) async fn remove_ground_item_from_view(
        &mut self,
        facet: Facet,
        pos: Point3D,
        item: Serial,
    ) {
        for mobile in self.world.mobiles_in_range(facet, pos, DEFAULT_AOI_RANGE) {
            if let Some(&session) = self.serial_to_session.get(&mobile)
                && self.filling.lost(session, item)
            {
                self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                    .await;
            }
        }
        for session in self.filling.lost_behind(item) {
            self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                .await;
        }
    }

    /// Items lying on the ground within `snapshot`'s view range, sorted by serial.
    pub(crate) fn items_in_view(&self, snapshot: &MobileSnapshot) -> BTreeSet<Serial> {
        self.world
            .items_in_range(snapshot.facet, snapshot.pos, DEFAULT_AOI_RANGE)
            .into_iter()
            .collect()
    }

    /// Sends a World Item for an item lying on the ground (RFC-0021): `0xF3` in the High Seas
    /// layout, which every client the shard serves reads (from `7.0.18.0`, RFC-0036). The body of
    /// somebody its player does not make out goes in black and bare (`senses.rs`).
    pub(crate) async fn send_world_item(&mut self, session: SessionId, item: Serial) {
        self.filling.shown(session, item);
        let ground = match self.world.ground_item(item) {
            Ok(ground) => ground,
            Err(err) => {
                warn!(?session, %item, %err, "ground_item failed for World Item");
                return;
            }
        };
        let is_a_body = ground.graphic == uo_ecsr::CORPSE_GRAPHIC;
        let shape = self.is_a_dark_corpse(session, item);
        if is_a_body {
            self.note_shape(session, item, shape);
        }
        self.send_packet(
            session,
            ServerPacket::WorldItem {
                item: GroundItem {
                    serial: ground.serial,
                    graphic: ground.graphic,
                    amount: ground.amount,
                    pos: ground.pos,
                    direction: 0,
                    hue: if shape { SHAPE_HUE } else { ground.hue },
                    // Every item on the ground can be lifted by a player within reach.
                    flags: GroundItem::MOVABLE,
                },
                layout: WorldItemLayout::HighSeas,
            },
        )
        .await;
        if is_a_body && !shape {
            self.send_corpse_clothing(session, item, ground.amount)
                .await;
        }
    }

    /// Shows a mobile that just appeared to the players who have it in view (`0x78`).
    pub(crate) async fn announce_arrival(&mut self, mobile: Serial) {
        let Ok(snapshot) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        for other in self.others_in_view(&snapshot) {
            if let Some(&session) = self.serial_to_session.get(&other) {
                self.send_mobile_incoming(session, mobile).await;
            }
        }
    }

    /// After `mobile` changed how it is seen (hidden or not): its own player gets it redrawn
    /// (`0x20`); who saw it before (`saw`, from [`Self::sessions_seeing`]) and still does gets
    /// `0x77`, who now sees it gets `0x78`, and who no longer does gets `0x1D`.
    pub(crate) async fn show_change(&mut self, mobile: Serial, saw: &BTreeSet<SessionId>) {
        let Ok(after) = self.world.mobile_snapshot(mobile) else {
            return;
        };
        let own = self.serial_to_session.get(&mobile).copied();
        if let Some(session) = own {
            self.send_draw_game_player(session, &after).await;
        }
        let could_see = self.sessions_that_could_see(&after);
        let sees: BTreeSet<SessionId> = could_see.into_iter().collect();
        for &other in sees.iter().filter(|&&other| Some(other) != own) {
            if saw.contains(&other) {
                // Through `show_moving`, as every `0x77`: its color is the viewer's (RFC-0027).
                if let Some(&viewer) = self.session_to_serial.get(&other) {
                    self.show_moving(other, viewer, &after).await;
                }
            } else {
                self.send_mobile_incoming(other, mobile).await;
            }
        }
        for &other in saw.difference(&sees) {
            if Some(other) != own {
                self.take_out_of_view(other, mobile).await;
            }
        }
    }

    /// Shows the ghosts in `viewer`'s view that do not manifest (see [`Self::sees`]) to its
    /// player after it died (`0x78`), or hides them after it came back to life (`0x1D`).
    pub(crate) async fn reshow_ghosts_to(&mut self, viewer: &MobileSnapshot) {
        let Some(&session) = self.serial_to_session.get(&viewer.serial) else {
            return;
        };
        let dead = self.world.dead(viewer.serial).is_some();
        for other in self.others_in_view(viewer) {
            let hidden_ghost = self.world.dead(other).is_some()
                && self
                    .world
                    .mobile_snapshot(other)
                    .is_ok_and(|ghost| !ghost.war_mode);
            if !hidden_ghost {
                continue;
            }
            if dead {
                self.send_mobile_incoming(session, other).await;
            } else {
                self.send_packet(session, ServerPacket::RemoveEntity { serial: other })
                    .await;
            }
        }
        // The dead see everyone, whatever stands between.
        self.look_around(viewer.serial).await;
    }

    /// `0x1D` for an item `wearer` no longer wears, to everyone who makes out `wearer`: the others
    /// were never told that it wore it. What it rides goes by [`Self::show_dismounted`].
    pub(crate) async fn remove_from_viewers_of(&self, wearer: &MobileSnapshot, item: Serial) {
        for session in self.sessions_seeing(wearer) {
            let viewer = self.session_to_serial.get(&session);
            if viewer.is_some_and(|&viewer| !self.makes_out(viewer, wearer)) {
                continue;
            }
            self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                .await;
        }
    }

    /// `0x2E` for an item `wearer` now wears, to everyone who makes out `wearer`; and what it
    /// rides, in black, to those who see but a shape of it.
    pub(crate) async fn show_worn_item(&self, wearer: Serial, item: Serial) {
        self.show_worn_item_except(wearer, item, None).await;
    }

    /// [`Self::show_worn_item`], but for `except`, which knows of it already.
    pub(crate) async fn show_worn_item_except(
        &self,
        wearer: Serial,
        item: Serial,
        except: Option<SessionId>,
    ) {
        let Ok(snapshot) = self.world.mobile_snapshot(wearer) else {
            return;
        };
        let Some(worn) = self.worn_packet(wearer, item) else {
            return;
        };
        for session in self.sessions_seeing(&snapshot) {
            if Some(session) == except {
                continue;
            }
            let viewer = self.session_to_serial.get(&session);
            let mut shown = worn.clone();
            if viewer.is_some_and(|&viewer| !self.makes_out(viewer, &snapshot))
                && let ServerPacket::WornItem { layer, hue, .. } = &mut shown
            {
                if *layer != Layer::Mount {
                    continue;
                }
                *hue = SHAPE_HUE;
            }
            self.send_packet(session, shown).await;
        }
    }

    /// `0x2E` for `item`, if `wearer` wears it.
    pub(crate) fn worn_packet(&self, wearer: Serial, item: Serial) -> Option<ServerPacket> {
        let worn = self.world.worn_items(wearer).unwrap_or_default();
        let worn = worn.into_iter().find(|worn| worn.serial == item)?;
        Some(ServerPacket::WornItem {
            serial: worn.serial,
            graphic: worn.graphic,
            layer: worn.layer,
            mobile: wearer,
            hue: worn.hue,
        })
    }

    /// The player's own mobile and `target`, if the player may look at it: itself, or a mobile
    /// in view (RFC-0016). A mobile that is put away keeps a place and is on no screen.
    pub(crate) fn visible_to(
        &self,
        session: SessionId,
        target: Serial,
    ) -> Option<(Serial, MobileSnapshot)> {
        let own = *self.session_to_serial.get(&session)?;
        let seen = self.world.mobile_snapshot(target).ok()?;
        if target != own {
            let viewer = self.world.mobile_snapshot(own).ok()?;
            if viewer.facet != seen.facet
                || viewer.pos.chebyshev_distance(seen.pos) > DEFAULT_AOI_RANGE
                || self.world.put_away(target)
                || !self.sees(own, &seen)
            {
                return None;
            }
        }
        Some((own, seen))
    }

    /// Whether `session`'s player sees `item`, wherever it is: on the ground in view, worn by a
    /// mobile in view, carried by the player itself (its bank box only while that is open), or in
    /// a container or a trade window it has open. Nothing is seen on a mobile it does not see, and
    /// on a shape (`senses.rs`) either.
    pub(crate) fn sees_item(&self, session: SessionId, item: Serial) -> bool {
        let (Some(&own), Some(state), Ok(root)) = (
            self.session_to_serial.get(&session),
            self.sessions.get(&session),
            self.world.item_root(item),
        ) else {
            return false;
        };
        if let ItemRoot::Worn { mobile, .. } | ItemRoot::Held { mobile } = root {
            if mobile == own {
                return self.in_bank(item).is_none() || self.bank_is_open(own);
            }
            let Some((_, wearer)) = self.visible_to(session, mobile) else {
                return false;
            };
            if !self.makes_out(own, &wearer) {
                return false;
            }
        }
        if let Ok(contained) = self.world.contained_item(item) {
            let container = contained.container;
            return self.trades.shows(own, item)
                || (state.open_containers.contains(&container)
                    && self.still_open(own, container).is_some());
        }
        match root {
            ItemRoot::Ground { facet, pos, .. } => {
                self.world.mobile_snapshot(own).is_ok_and(|me| {
                    me.facet == facet && me.pos.chebyshev_distance(pos) <= DEFAULT_AOI_RANGE
                })
            }
            // `0x78` shows everything worn but the bank box.
            ItemRoot::Worn { .. } => self.in_bank(item).is_none(),
            ItemRoot::Held { .. } | ItemRoot::Nowhere => false,
        }
    }

    /// `0x77` for `mobile` as `viewer` sees it, in its notoriety color for that viewer, or as a
    /// `shape`. Send it through [`Self::show_moving`].
    pub(crate) fn moving_packet(
        &self,
        mobile: &MobileSnapshot,
        viewer: Serial,
        shape: bool,
    ) -> ServerPacket {
        ServerPacket::MobileMoving {
            serial: mobile.serial,
            body: mobile.body,
            pos: mobile.pos,
            direction: mobile.direction,
            running: mobile.running,
            hue: if shape { SHAPE_HUE } else { mobile.hue },
            flags: mobile_flags(mobile),
            notoriety: if shape {
                SHAPE_NOTORIETY
            } else {
                self.notoriety_for(Some(viewer), mobile.serial)
            },
        }
    }

    /// Sends `0x1D` for `serial` to every player who has it in view. Call it while the mobile is
    /// still where they see it, before it leaves the world.
    pub(crate) async fn remove_from_others_view(&mut self, serial: Serial) {
        let Ok(snapshot) = self.world.mobile_snapshot(serial) else {
            return;
        };
        for other in self.others_in_view(&snapshot) {
            if let Some(&other_session) = self.serial_to_session.get(&other) {
                self.take_out_of_view(other_session, serial).await;
            }
        }
    }
}

/// The mobile flags of `snapshot`: war mode and hidden. Poison is not a flag for the clients the
/// shard serves (from `7.0.18.0`, RFC-0036): they read it from `0x17` (RFC-0029 §4).
pub(crate) const fn mobile_flags(snapshot: &MobileSnapshot) -> u8 {
    let flags = if snapshot.war_mode {
        MobileFlags::WAR_MODE
    } else {
        MobileFlags::EMPTY
    };
    flags
        .with_hidden(snapshot.hidden)
        .with_frozen(snapshot.held)
        .to_wire()
}

/// The color of a name shown over a mobile (ModernUO `Notoriety.Hues`).
pub(crate) const fn notoriety_hue(notoriety: Notoriety) -> u16 {
    match notoriety {
        Notoriety::Innocent => 0x0059,
        Notoriety::Ally => 0x003F,
        Notoriety::CanBeAttacked | Notoriety::Criminal => 0x03B2,
        Notoriety::Enemy => 0x0090,
        Notoriety::Murderer => 0x0022,
        Notoriety::Invulnerable => 0x0035,
    }
}
