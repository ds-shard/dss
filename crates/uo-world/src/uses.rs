//! Using things by double-clicking them (basic parity front 8).
//!
//! `0x06` on an item that is no container looks its graphic up in [`use_of`] and runs what the
//! item does. Like weapons and armor, the kind of item goes by its graphic (RFC-0021: item
//! types share a graphic, never a class). An item is used only from the player's own pack or
//! from the ground within [`USE_REACH`] tiles, and only by the living.
//!
//! Bandages ask for a target (`0x6C`, beneficial), use one bandage up when the work begins and
//! heal when it ends ([`crate::healing`]): Healing and Anatomy on people, Veterinary and Animal
//! Lore on animals and monsters, each checked for a gain when the bandage is done.

use tracing::debug;
use uo_ecsr::{GameCommand, ItemRoot, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::{ServerPacket, TargetFlags};
use uo_types::{Layer, Point3D, SKILL_CAP, Serial};

use crate::bodies::BodyKind;
use crate::containers::{self, ContainerGump};
use crate::healing::{self, Outcome};
use crate::items::ItemType;
use crate::targeting::{Picked, Purpose};
use crate::{ShardState, gains};

/// How far, in tiles, an item on the ground may be from the player who uses it (ModernUO
/// `Bandage.Range` before Age of Shadows).
pub(crate) const USE_REACH: u16 = 1;
/// Sound of a bandage that heals (ModernUO `0x57`).
const BANDAGE_SOUND: u16 = 0x57;
/// Hue of the shard's own messages to a player (the client's default system gray).
const MESSAGE_HUE: u16 = 0x03B2;
/// Item type of clean bandages, defined by the shard when it gives a new healer its own.
pub(crate) const BANDAGE_TYPE: &str = "Bandage";
/// Bandages a character that starts with Healing finds in its pack (ModernUO
/// `CharacterCreation`).
pub(crate) const STARTER_BANDAGES: u16 = 50;

/// What double-clicking an item does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ItemUse {
    /// Clean bandages: ask whom to bandage.
    Bandage,
}

/// What an item of `graphic` does when used, if anything.
pub(crate) const fn use_of(graphic: u16) -> Option<ItemUse> {
    match graphic {
        // Clean bandages, both ways round.
        0x0E21 | 0x0EE9 => Some(ItemUse::Bandage),
        _ => None,
    }
}

/// The built-in type of clean bandages, defined when the shard gives some out and the
/// configuration does not define it.
#[must_use]
pub(crate) fn bandage_type() -> ItemType {
    ItemType {
        item_type: BANDAGE_TYPE.to_string(),
        name: "clean bandage".to_string(),
        graphic: 0x0E21,
        hue: 0,
        weight: 0,
    }
}

/// Whether `a` and `b` stand in the same facet within `range` tiles of each other.
fn within(a: &MobileSnapshot, b: &MobileSnapshot, range: u16) -> bool {
    a.facet == b.facet && a.pos.x.abs_diff(b.pos.x) <= range && a.pos.y.abs_diff(b.pos.y) <= range
}

impl ShardState {
    /// The graphic of `item` if `mobile` may use it: carried in what it wears (its pack), or
    /// on the ground (or inside something there) within [`USE_REACH`] tiles.
    pub(crate) fn usable_graphic(&self, mobile: Serial, item: Serial) -> Option<u16> {
        let root = self.world.item_root(item).ok()?;
        let reachable = match root {
            ItemRoot::Worn { mobile: wearer, .. } => wearer == mobile,
            ItemRoot::Ground { facet, pos, .. } => {
                self.world.mobile_snapshot(mobile).is_ok_and(|me| {
                    me.facet == facet
                        && me.pos.x.abs_diff(pos.x) <= USE_REACH
                        && me.pos.y.abs_diff(pos.y) <= USE_REACH
                })
            }
            ItemRoot::Held { .. } | ItemRoot::Nowhere => false,
        };
        if !reachable {
            return None;
        }
        self.world.item_graphic(item).ok()
    }

    /// A message from the shard to one player, in the client's system gray.
    pub(crate) async fn tell(&self, session: SessionId, text: impl Into<String>) {
        self.send_packet(
            session,
            ServerPacket::UnicodeMessage {
                serial: Serial::MINUS_ONE,
                graphic: 0xFFFF,
                msg_type: 0x00,
                hue: MESSAGE_HUE,
                font: 3,
                lang: "ENU".to_string(),
                name: "System".to_string(),
                text: text.into(),
            },
        )
        .await;
    }

    /// `0x06` on an item: opens a container in reach, or uses an item that does something.
    /// Returns whether the item was one to use (in reach or not).
    pub(crate) async fn use_item(&mut self, session: SessionId, item: Serial) -> bool {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return false;
        };
        let graphic = self.world.item_graphic(item).ok().and_then(use_of);
        let Some(used) = graphic else {
            return false;
        };
        if self.world.dead(own).is_some() {
            self.tell(session, "You cannot do that while you are dead.")
                .await;
            return true;
        }
        if self.usable_graphic(own, item).is_none() {
            self.tell(session, "You are too far away to do that.").await;
            return true;
        }
        match used {
            ItemUse::Bandage => {
                self.tell(session, "Who will you use the bandages on?")
                    .await;
                self.ask_target(
                    session,
                    Purpose::Bandage { bandage: item },
                    TargetFlags::Beneficial,
                    false,
                )
                .await;
            }
        }
        true
    }

    /// The player picked whom to bandage with `bandage`: the bandage must still be in reach,
    /// the patient a living, hurt mobile within [`healing::BANDAGE_RANGE`]. Then one bandage
    /// is used up and the work begins.
    pub(crate) async fn bandage_target(
        &mut self,
        session: SessionId,
        bandage: Serial,
        picked: Picked,
    ) {
        let Some(&healer) = self.session_to_serial.get(&session) else {
            return;
        };
        let Picked::Object(patient) = picked else {
            self.tell(session, "Bandages can not be used on that.")
                .await;
            return;
        };
        if self.world.dead(healer).is_some() {
            return;
        }
        if self
            .usable_graphic(healer, bandage)
            .and_then(use_of)
            .is_none()
        {
            self.tell(session, "You are too far away to do that.").await;
            return;
        }
        let (Ok(me), Ok(them)) = (
            self.world.mobile_snapshot(healer),
            self.world.mobile_snapshot(patient),
        ) else {
            self.tell(session, "Bandages can not be used on that.")
                .await;
            return;
        };
        if !within(&me, &them, healing::BANDAGE_RANGE) {
            self.tell(session, "You are too far away to do that.").await;
            return;
        }
        if self.world.dead(patient).is_some() {
            self.tell(session, "You cannot heal that.").await;
            return;
        }
        let vitals = self.world.vitals_of(patient).unwrap_or_default();
        if vitals.hits >= vitals.hits_max {
            self.tell(session, "That being is not damaged!").await;
            return;
        }
        if !self.consume(healer, bandage).await {
            return;
        }
        let dex = self
            .world
            .stats_of(healer)
            .ok()
            .flatten()
            .map_or(0, |s| s.dex_val);
        let done_at = self.bandaging.begin(healer, patient, dex, self.tick);
        debug!(%healer, %patient, done_at, "bandaging");
        self.tell(session, "You begin applying the bandages.").await;
        if patient != healer
            && let Some(&other) = self.serial_to_session.get(&patient)
        {
            self.tell(other, format!("{} : Attempting to heal you.", me.name))
                .await;
        }
    }

    /// `mobile` uses up one unit of `item` (`ConsumeItem`) and the players who see it are
    /// shown the change: the stack's new amount where it lies, or its removal (`0x1D`) once the
    /// last unit is gone. Returns whether the unit was used up.
    pub(crate) async fn consume(&mut self, mobile: Serial, item: Serial) -> bool {
        let container = self.world.contained_item(item).ok().map(|c| c.container);
        let ground = self.world.ground_item(item).ok();
        if self
            .apply_command(GameCommand::ConsumeItem { mobile, item })
            .is_err()
        {
            return false;
        }
        let left = self.world.contains(item);
        match (container, ground) {
            (Some(container), _) if left => self.show_in_container(container, item).await,
            (Some(container), _) => {
                for (&session, state) in &self.sessions {
                    if state.open_containers.contains(&container) {
                        self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                            .await;
                    }
                }
            }
            (None, Some(_)) if left => self.announce_item(item).await,
            (None, Some(ground)) => {
                self.remove_ground_item_from_view(ground.facet, ground.pos, item)
                    .await;
            }
            (None, None) => {}
        }
        true
    }

    /// A blow landed on `mobile`: if it was bandaging, its fingers slip.
    pub(crate) async fn slip_bandage(&mut self, mobile: Serial) {
        if self.bandaging.slip(mobile)
            && let Some(&session) = self.serial_to_session.get(&mobile)
        {
            self.tell(session, "Your fingers slip!").await;
        }
    }

    /// Finishes the bandages done this tick: the healer must be alive and the patient alive and
    /// within reach; a patient already healed is told so with no skill check. Otherwise the
    /// roll heals (`Restore`) and both of the healer's skills are checked for a gain.
    pub(crate) async fn run_bandages(&mut self) {
        let tick = self.tick;
        for (healer, work) in self.bandaging.due(tick) {
            let session = self.serial_to_session.get(&healer).copied();
            let alive = self.world.dead(healer).is_none();
            let Ok(me) = self.world.mobile_snapshot(healer) else {
                continue;
            };
            if !alive {
                if let Some(session) = session {
                    self.tell(
                        session,
                        "You were unable to finish your work before you died.",
                    )
                    .await;
                }
                continue;
            }
            let them = self.world.mobile_snapshot(work.patient).ok();
            let Some(them) = them.filter(|them| within(&me, them, healing::BANDAGE_RANGE)) else {
                if let Some(session) = session {
                    self.tell(
                        session,
                        "You did not stay close enough to heal your target.",
                    )
                    .await;
                }
                continue;
            };
            if self.world.dead(work.patient).is_some() {
                if let Some(session) = session {
                    self.tell(session, "You cannot heal that.").await;
                }
                continue;
            }
            let vitals = self.world.vitals_of(work.patient).unwrap_or_default();
            if vitals.hits >= vitals.hits_max {
                if let Some(session) = session {
                    self.tell(session, "You heal what little damage your patient had.")
                        .await;
                }
                continue;
            }
            let people = BodyKind::of(them.body) == BodyKind::Human;
            let (primary, secondary) = if people {
                (healing::HEALING, healing::ANATOMY)
            } else {
                (healing::VETERINARY, healing::ANIMAL_LORE)
            };
            let skills = self.world.skills_of(healer).unwrap_or_default();
            let base = |skill: u8| skills.get(skill).map_or(0, |value| value.base);
            let outcome = healing::finish(
                healer,
                tick,
                base(primary),
                base(secondary),
                work.slips,
                vitals.hits_max,
                !people,
            );
            match outcome {
                Outcome::Healed { hits, barely } => {
                    if self
                        .apply_command(GameCommand::Restore {
                            actor: healer,
                            patient: work.patient,
                            hits,
                            stam: 0,
                            mana: 0,
                        })
                        .is_ok()
                    {
                        if let Some(session) = session {
                            let text = if barely {
                                "You apply the bandages, but they barely help."
                            } else {
                                "You finish applying the bandages."
                            };
                            self.tell(session, text).await;
                        }
                        self.announce_hits(&them).await;
                        self.play_sound(&them, BANDAGE_SOUND).await;
                    }
                }
                Outcome::Failed => {
                    if let Some(session) = session {
                        self.tell(session, "You apply the bandages, but they barely help.")
                            .await;
                    }
                }
            }
            let difficulty = gains::Difficulty::Range {
                min: 0,
                max: SKILL_CAP + SKILL_CAP / 5,
            };
            self.use_skill(healer, secondary, difficulty).await;
            self.use_skill(healer, primary, difficulty).await;
        }
    }

    /// Puts [`STARTER_BANDAGES`] bandages in a new healer's pack, defining the bandage type
    /// first when the configuration has none.
    pub(crate) fn give_starter_bandages(&mut self, mobile: Serial) {
        let Some(backpack) = self.world.worn_items(mobile).ok().and_then(|worn| {
            worn.into_iter()
                .find(|item| item.layer == Layer::Backpack)
                .map(|item| item.serial)
        }) else {
            return;
        };
        if !self.world.is_item_type(BANDAGE_TYPE) {
            let t = bandage_type();
            if self
                .apply_command(GameCommand::DefineItemType {
                    item_type: t.item_type,
                    name: t.name,
                    graphic: t.graphic,
                    hue: t.hue,
                    weight: t.weight,
                })
                .is_err()
            {
                return;
            }
        }
        let gump: Option<ContainerGump> = containers::gump_of(containers::BACKPACK);
        let at = gump.map_or(Point3D::new(44, 65, 0), |gump| gump.default_spot(mobile));
        let _ = self.apply_command(GameCommand::SpawnItemIn {
            item_type: BANDAGE_TYPE.to_string(),
            container: backpack,
            at,
            amount: STARTER_BANDAGES,
            hue: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bandages_are_used_both_ways_round() {
        assert_eq!(use_of(0x0E21), Some(ItemUse::Bandage));
        assert_eq!(use_of(0x0EE9), Some(ItemUse::Bandage));
        assert_eq!(use_of(containers::BACKPACK), None);
        assert_eq!(use_of(bandage_type().graphic), Some(ItemUse::Bandage));
    }
}
