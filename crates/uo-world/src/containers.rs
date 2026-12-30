//! Containers a client can open: which gump each container graphic shows, and where in that
//! gump an item may lie.
//!
//! The gumps and their bounds follow the classic client's art (the same table ModernUO ships as
//! `containers.cfg`). A graphic that is not listed is not a container to the shard: it cannot be
//! opened and nothing can be dropped into it from the client.

use tracing::{debug, warn};
use uo_ecsr::{DropTarget, GameCommand, ItemRoot};
use uo_net::SessionId;
use uo_protocol::{ContainedItem, ServerPacket};
use uo_types::{Layer, Point3D, Serial};

use crate::interactions::{UseTarget, UseTargetHandler};
use crate::state::ShardState;

/// The backpack every character wears (layer `0x15`).
pub(crate) const BACKPACK: u16 = 0x0E75;

/// How far, in tiles, a player may reach to open or fill a container on the ground.
pub(crate) const REACH: u16 = 2;

/// How far, in tiles, a container on the ground, or on a pack animal, stays open once it is: up
/// to here `dss-client` keeps its gump (`MAX_CONTAINER_OPENED_ON_GROUND_RANGE`).
const OPEN_RANGE: u16 = 3;

/// The gump a container opens with, and the area of it where items lie (gump pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ContainerGump {
    /// Gump id sent in `0x24`.
    pub gump: u16,
    x: u16,
    y: u16,
    width: u16,
    height: u16,
}

impl ContainerGump {
    const fn new(gump: u16, x: u16, y: u16, width: u16, height: u16) -> Self {
        Self {
            gump,
            x,
            y,
            width,
            height,
        }
    }

    /// `pos` moved inside the area where items lie, so a client cannot park an item off the gump.
    pub(crate) fn clamp(self, pos: Point3D) -> Point3D {
        Point3D::new(
            pos.x.clamp(self.x, self.x + self.width),
            pos.y.clamp(self.y, self.y + self.height),
            0,
        )
    }

    /// A spot inside the area picked by `seed`, for items the shard puts there itself (loot).
    pub(crate) fn spot(self, seed: u64) -> Point3D {
        let pick = |bits: u64, size: u16| u16::try_from(bits % (u64::from(size) + 1)).unwrap_or(0);
        Point3D::new(
            self.x + pick(seed, self.width),
            self.y + pick(seed >> 16, self.height),
            0,
        )
    }

    /// Where an item with no spot of its own is drawn: a place inside the area that depends
    /// only on its serial, so every client (and every replay) draws it in the same place.
    pub(crate) fn default_spot(self, item: Serial) -> Point3D {
        let n = item.0;
        let x = self.x + u16::try_from(n % u32::from(self.width.max(1))).unwrap_or(0);
        let y = self.y
            + u16::try_from((n / u32::from(self.width.max(1))) % u32::from(self.height.max(1)))
                .unwrap_or(0);
        Point3D::new(x, y, 0)
    }
}

/// The gump `graphic` opens, if it is a container.
pub(crate) fn gump_of(graphic: u16) -> Option<ContainerGump> {
    let gump = match graphic {
        // Backpacks and the bank box.
        0x0E75 | 0x09B0 | 0x0E79 => ContainerGump::new(0x3C, 44, 65, 142, 94),
        // Bag.
        0x0E76 => ContainerGump::new(0x3D, 29, 34, 108, 94),
        // Barrels and baskets.
        0x0E77 | 0x0E7F | 0x0FAE => ContainerGump::new(0x3E, 33, 36, 109, 112),
        // Large wooden chests.
        0x0E40 | 0x0E41 => ContainerGump::new(0x42, 18, 105, 162, 178),
        // Small wooden boxes.
        0x0E7D | 0x09AA => ContainerGump::new(0x43, 16, 51, 168, 73),
        // Wooden crates.
        0x0E3C..=0x0E3F | 0x0E7E | 0x09A9 => ContainerGump::new(0x44, 20, 10, 150, 90),
        // Metal and gold chests.
        0x0E42 | 0x0E43 => ContainerGump::new(0x49, 18, 105, 162, 178),
        0x09AB | 0x0E7C => ContainerGump::new(0x4A, 18, 105, 162, 178),
        // Metal boxes.
        0x09A8 | 0x0E80 => ContainerGump::new(0x4B, 16, 51, 168, 73),
        // Corpses (RFC-0023).
        uo_ecsr::CORPSE_GRAPHIC => ContainerGump::new(0x09, 20, 85, 104, 111),
        _ => return None,
    };
    Some(gump)
}

/// Any item: it opens if it is a container in reach, and nothing else is tried on it.
pub(crate) struct OpenContainer;

impl UseTargetHandler for OpenContainer {
    async fn use_target(shard: &mut ShardState, it: UseTarget) -> bool {
        if !it.target.is_item() {
            return false;
        }
        shard.open_container(it.session, it.target).await;
        true
    }
}

impl ShardState {
    /// The gump of `container` if `mobile` may reach into it: a container it wears (its
    /// backpack, or its bank box while it is open) or carries in one, or one on the ground
    /// within [`REACH`] tiles, or inside one.
    pub(crate) fn reachable_container(
        &self,
        mobile: Serial,
        container: Serial,
    ) -> Option<ContainerGump> {
        self.container_within(mobile, container, REACH)
    }

    /// The gump of `container` if `mobile`, who opened it before, still has it open: it stays so
    /// a tile farther than it can be opened from.
    pub(crate) fn still_open(&self, mobile: Serial, container: Serial) -> Option<ContainerGump> {
        self.container_within(mobile, container, OPEN_RANGE)
            .or_else(|| self.viewable_container(mobile, container))
    }

    /// [`Self::reachable_container`] with the ground and a pack animal reached `range` tiles away.
    fn container_within(
        &self,
        mobile: Serial,
        container: Serial,
        range: u16,
    ) -> Option<ContainerGump> {
        let root = self.world.item_root(container).ok()?;
        let reachable = match root {
            // A bank box and what is in it only while a banker keeps it open (RFC-0025 §3).
            ItemRoot::Worn { mobile: wearer, .. } => {
                (wearer == mobile
                    && (self.in_bank(container).is_none() || self.bank_is_open(mobile)))
                    || self.carries_within(mobile, wearer, range)
            }
            ItemRoot::Ground { facet, pos, .. } => {
                self.world.mobile_snapshot(mobile).is_ok_and(|me| {
                    me.facet == facet
                        && me.pos.x.abs_diff(pos.x) <= range
                        && me.pos.y.abs_diff(pos.y) <= range
                })
            }
            ItemRoot::Held { .. } | ItemRoot::Nowhere => false,
        };
        if !reachable {
            return None;
        }
        gump_of(self.item_graphic(container, root)?)
    }

    /// The graphic of `item`, wherever it is (`root` is where its chain of containers ends).
    fn item_graphic(&self, item: Serial, root: ItemRoot) -> Option<u16> {
        if let Ok(contained) = self.world.contained_item(item) {
            return Some(contained.graphic);
        }
        match root {
            ItemRoot::Ground { item: top, .. } if top == item => {
                self.world.ground_item(item).ok().map(|g| g.graphic)
            }
            ItemRoot::Worn { item: top, mobile } if top == item => self
                .world
                .worn_items(mobile)
                .ok()?
                .into_iter()
                .find(|worn| worn.serial == item)
                .map(|worn| worn.graphic),
            _ => None,
        }
    }

    /// `item` as the client draws it inside its container.
    fn contained_entry(&self, item: Serial, gump: ContainerGump) -> Option<ContainedItem> {
        // An offered item shows in the trade window, not in its owner's backpack (RFC-0030 §1).
        if self.trades.offered_by(item).is_some() {
            return None;
        }
        let contained = self.world.contained_item(item).ok()?;
        let spot = contained.pos.unwrap_or_else(|| gump.default_spot(item));
        Some(ContainedItem {
            serial: item,
            graphic: contained.graphic,
            amount: contained.amount.max(1),
            x: spot.x,
            y: spot.y,
            grid_index: 0,
            container: contained.container,
            hue: contained.hue,
        })
    }

    /// `0x06` on an item: opens it (`0x24`, then its contents in `0x3C`) if it is a container
    /// the player can reach. Anything else is ignored for now.
    pub(crate) async fn open_container(&mut self, session: SessionId, container: Serial) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        let Some(gump) = self.viewable_container(own, container) else {
            debug!(?session, %container, "0x06 on an item that is no container in reach");
            return;
        };
        let items: Vec<ContainedItem> = self
            .world
            .items_in_container(container)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| self.contained_entry(item, gump))
            .collect();
        self.send_packet(
            session,
            ServerPacket::OpenContainer {
                serial: container,
                gump: gump.gump,
                high_seas: true,
            },
        )
        .await;
        self.send_packet(
            session,
            ServerPacket::ContainerContents { items, grid: true },
        )
        .await;
        if let Some(state) = self.sessions.get_mut(&session) {
            state.open_containers.insert(container);
        }
    }

    /// Where a `0x08` drop on `target` (an item or a mobile, not the ground) puts the held item:
    /// the player's own backpack when dropped on the player, a container in reach at the
    /// clicked spot, or the container of an item in reach that it was dropped on. `None` when
    /// the drop is refused.
    pub(crate) fn container_drop_target(
        &self,
        mobile: Serial,
        target: Serial,
        spot: Point3D,
    ) -> Option<DropTarget> {
        if target == mobile {
            let pack = self
                .world
                .worn_items(mobile)
                .ok()?
                .into_iter()
                .find(|worn| worn.layer == Layer::Backpack)?;
            return Some(DropTarget::Container {
                container: pack.serial,
                pos: None,
            });
        }
        if !target.is_item() {
            return None;
        }
        let container = match self.reachable_container(mobile, target) {
            Some(_) => target,
            None => self.world.contained_item(target).ok()?.container,
        };
        let gump = self.reachable_container(mobile, container)?;
        Some(DropTarget::Container {
            container,
            pos: Some(gump.clamp(spot)),
        })
    }

    /// After `item` went into `container`: shows it (`0x25`) to every player who has the
    /// container open and may still look inside. For any other it is closed.
    pub(crate) async fn show_in_container(&mut self, container: Serial, item: Serial) {
        self.show_in_container_except(container, item, None).await;
    }

    /// [`Self::show_in_container`], but for `except`, which knows of it already: its window
    /// stays open on its screen even out of reach.
    pub(crate) async fn show_in_container_except(
        &mut self,
        container: Serial,
        item: Serial,
        except: Option<SessionId>,
    ) {
        let viewers: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, state)| state.open_containers.contains(&container))
            .map(|(&session, _)| session)
            .filter(|&session| Some(session) != except)
            .collect();
        for session in viewers {
            let gump = self
                .session_to_serial
                .get(&session)
                .and_then(|&own| self.still_open(own, container));
            let Some(gump) = gump else {
                if let Some(state) = self.sessions.get_mut(&session) {
                    state.open_containers.remove(&container);
                }
                continue;
            };
            let Some(entry) = self.contained_entry(item, gump) else {
                continue;
            };
            self.send_packet(
                session,
                ServerPacket::ContainerItem {
                    item: entry,
                    grid: true,
                },
            )
            .await;
        }
    }

    /// What puts `item` back in `container` on a client that has it open: `0x25`, and `0x89` for
    /// what a corpse wears, as in [`Self::send_corpse_clothing`].
    pub(crate) fn contained_packets(&self, container: Serial, item: Serial) -> Vec<ServerPacket> {
        let gump = self.world.item_graphic(container).ok().and_then(gump_of);
        let Some(entry) = gump.and_then(|gump| self.contained_entry(item, gump)) else {
            return Vec::new();
        };
        let mut packets = vec![ServerPacket::ContainerItem {
            item: entry,
            grid: true,
        }];
        let of_a_person = self.world.ground_item(container).is_ok_and(|corpse| {
            crate::bodies::BodyKind::of(corpse.amount) == crate::bodies::BodyKind::Human
        });
        let clothing = self.world.corpse_clothing(container).unwrap_or_default();
        if of_a_person && let Some(&(_, layer)) = clothing.iter().find(|&&(worn, _)| worn == item) {
            packets.push(ServerPacket::CorpseClothing {
                corpse: container,
                items: vec![(layer, item)],
            });
        }
        packets
    }

    /// After `lifter` took `item` out of `container`: removes it (`0x1D`) for every other
    /// player who has the container open. The lifter's client already moved it to the cursor.
    /// `0x89` and `0x3C` for what `corpse` still wears, so the session's client draws it on the
    /// body (RFC-0023 §6). Only a human corpse is dressed, as ModernUO's corpses; a creature's
    /// body has no clothes to draw.
    pub(crate) async fn send_corpse_clothing(&self, session: SessionId, corpse: Serial, body: u16) {
        if crate::bodies::BodyKind::of(body) != crate::bodies::BodyKind::Human {
            return;
        }
        let clothing = self.world.corpse_clothing(corpse).unwrap_or_default();
        if clothing.is_empty() {
            return;
        }
        let Some(gump) = gump_of(uo_ecsr::CORPSE_GRAPHIC) else {
            return;
        };
        let items: Vec<ContainedItem> = clothing
            .iter()
            .filter_map(|&(item, _)| self.contained_entry(item, gump))
            .collect();
        self.send_packet(
            session,
            ServerPacket::CorpseClothing {
                corpse,
                items: clothing
                    .into_iter()
                    .map(|(item, layer)| (layer, item))
                    .collect(),
            },
        )
        .await;
        self.send_packet(
            session,
            ServerPacket::ContainerContents { items, grid: true },
        )
        .await;
    }

    /// After `item`, which `corpse` wore, was lifted (by `lifter`) or destroyed: `0x1D` to
    /// everyone else who makes out the corpse, whose client drew it on the body.
    pub(crate) async fn undress_corpse(
        &self,
        lifter: Option<SessionId>,
        corpse: Serial,
        item: Serial,
    ) {
        let Ok(ground) = self.world.ground_item(corpse) else {
            return;
        };
        for seer in self
            .world
            .mobiles_in_range(ground.facet, ground.pos, crate::DEFAULT_AOI_RANGE)
        {
            let Some(&session) = self.serial_to_session.get(&seer) else {
                continue;
            };
            let has_it_open = self
                .sessions
                .get(&session)
                .is_some_and(|state| state.open_containers.contains(&corpse));
            let told = !has_it_open && !self.is_a_dark_corpse(session, corpse);
            if Some(session) != lifter && told {
                self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                    .await;
            }
        }
    }

    pub(crate) async fn hide_from_container(
        &self,
        lifter: SessionId,
        container: Serial,
        item: Serial,
    ) {
        for (&session, state) in &self.sessions {
            if session != lifter && state.open_containers.contains(&container) {
                self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                    .await;
            }
        }
    }

    /// Gives a player with no backpack a new one, through the op-log: a guest, whose mobile is
    /// made bare on each login, or an account character made before backpacks were part of the
    /// starting outfit.
    pub(crate) fn ensure_backpack(&mut self, mobile: Serial) {
        let has_one = self
            .world
            .worn_items(mobile)
            .map_or(true, |worn| worn.iter().any(|w| w.layer == Layer::Backpack));
        if has_one {
            return;
        }
        if let Err(err) = self.apply_command(GameCommand::GiveWornItem {
            mobile,
            layer: Layer::Backpack,
            graphic: BACKPACK,
            hue: 0,
        }) {
            warn!(%mobile, ?err, "could not give a character its backpack");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_backpack_opens_the_backpack_gump() -> Result<(), String> {
        let gump = gump_of(BACKPACK).ok_or("a backpack is a container")?;
        assert_eq!(gump.gump, 0x3C);
        assert_eq!(gump_of(0x0EED), None, "gold coins are not a container");
        Ok(())
    }

    #[test]
    fn spots_stay_inside_the_gump() -> Result<(), String> {
        let gump = gump_of(BACKPACK).ok_or("a backpack is a container")?;
        assert_eq!(
            gump.clamp(Point3D::new(0, 500, 9)),
            Point3D::new(44, 159, 0)
        );
        assert_eq!(gump.clamp(Point3D::new(60, 80, 0)), Point3D::new(60, 80, 0));
        for serial in [0x4000_0001, 0x4000_1234, 0x7FFF_FFFF] {
            let spot = gump.default_spot(Serial::new(serial));
            assert_eq!(gump.clamp(spot), spot, "{serial:#x}");
        }
        Ok(())
    }
}
