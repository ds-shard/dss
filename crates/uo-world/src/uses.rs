//! Using things by double-clicking them (basic parity front 8).
//!
//! `0x06` on an item that is no container looks its graphic up in [`use_of`] and runs what the
//! item does. Like weapons and armor, the kind of item goes by its graphic (RFC-0021: item
//! types share a graphic, never a class). An item is used only from the player's own pack or
//! from the ground within [`USE_REACH`] tiles, and only by the living.
//!
//! Fragment stones ([`crate::fragment`]) and essences ([`crate::essences`]) go by what they are,
//! never by their graphic.
//!
//! Bandages ask for a target (`0x6C`, beneficial), use one bandage up when the work begins and
//! heal when it ends ([`crate::healing`]): Healing and Anatomy on people, Veterinary and Animal
//! Lore on animals and monsters, each checked for a gain when the bandage is done. Potions are
//! drunk and food is eaten at once ([`crate::food`]).

use tracing::debug;
use uo_ecsr::{GameCommand, ItemRoot, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::{ServerPacket, TargetFlags};
use uo_types::{Layer, Point3D, SKILL_CAP, Serial};

use crate::bodies::{self, BodyKind};
use crate::containers::{self, ContainerGump};
use crate::food::{self, Potion};
use crate::healing::{self, Outcome};
use crate::items::ItemType;
use crate::status::has_paperdoll;
use crate::targeting::{Picked, Purpose};
use crate::{alchemy, crafting, gains, harvest, smelting, state::ShardState, weapons};

/// How far, in tiles, an item on the ground may be from the player who uses it (ModernUO
/// `Bandage.Range` before Age of Shadows).
pub(crate) const USE_REACH: u16 = 1;
/// Sound of a bandage that heals (ModernUO `0x57`).
pub(crate) const BANDAGE_SOUND: u16 = 0x57;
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
    /// A potion to drink.
    Potion(Potion),
    /// An alchemy draught (RFC-0033 §7 front 15).
    Alchemy(alchemy::AlchemyKind),
    /// Food that fills this much.
    Food(u8),
    /// A tool that gathers a resource (RFC-0028 §1).
    Harvest(harvest::Resource),
    /// A craft tool: opens its craft's menu (RFC-0028 §3, §5).
    Craft(crafting::Craft),
    /// Ore: asks for the forge to smelt it at (RFC-0028 §4).
    Ore,
    /// Ingots: iron asks for the forge to make steel at (RFC-0044 §7).
    Ingots,
}

/// What an item of `graphic` and type `item_type` does when used, if anything.
pub(crate) fn use_of(graphic: u16, item_type: &str) -> Option<ItemUse> {
    match graphic {
        // Clean bandages, both ways round.
        0x0E21 | 0x0EE9 => Some(ItemUse::Bandage),
        _ if crafting::Craft::of_tool(graphic).is_some() => {
            crafting::Craft::of_tool(graphic).map(ItemUse::Craft)
        }
        _ if smelting::is_ore(graphic) => Some(ItemUse::Ore),
        _ if smelting::is_ingot(graphic) => Some(ItemUse::Ingots),
        _ => match harvest::tool_of(graphic) {
            Some(resource) => Some(ItemUse::Harvest(resource)),
            None => other_use_of(graphic, item_type),
        },
    }
}

/// What an alchemy draught, potion or food of `graphic` and type `item_type` does.
fn other_use_of(graphic: u16, item_type: &str) -> Option<ItemUse> {
    if let Some(kind) = alchemy::alchemy_of(item_type) {
        return Some(ItemUse::Alchemy(kind));
    }
    match food::potion_of(graphic, item_type) {
        Some(potion) => Some(ItemUse::Potion(potion)),
        None => food::food_fill(graphic).map(ItemUse::Food),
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
        if self.world.fragment_stone(item).is_some() {
            if self.world.dead(own).is_some() {
                self.tell(session, "You cannot do that while you are dead.")
                    .await;
            } else if !self.refuse_the_fallen(session).await {
                self.read_fragment_stone(session, own, item).await;
            }
            return true;
        }
        if self.world.essence_drop(item).is_some() {
            self.absorb(session, own, item).await;
            return true;
        }
        if self.world.door(item).is_some() {
            if self.world.dead(own).is_none() && !self.refuse_the_fallen(session).await {
                self.use_door(session, own, item).await;
            }
            return true;
        }
        let used = self.world.item_stack(item).ok().and_then(|stack| {
            let item_type = stack.item_type.unwrap_or_default();
            use_of(stack.graphic, &item_type)
        });
        let Some(used) = used else {
            return false;
        };
        if self.world.dead(own).is_some() {
            self.tell(session, "You cannot do that while you are dead.")
                .await;
            return true;
        }
        if self.refuse_the_fallen(session).await {
            return true;
        }
        if self.usable_graphic(own, item).is_none() {
            self.tell(session, "You are too far away to do that.").await;
            return true;
        }
        self.reveal(own).await;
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
            ItemUse::Potion(potion) => self.drink(session, own, item, potion).await,
            ItemUse::Alchemy(kind) => self.drink_alchemy(session, own, item, kind).await,
            ItemUse::Food(fill) => self.eat(session, own, item, fill).await,
            ItemUse::Harvest(resource) => {
                self.use_harvest_tool(session, own, item, resource).await;
            }
            ItemUse::Craft(craft) => self.use_craft_tool(session, own, item, craft).await,
            ItemUse::Ore => self.use_ore(session, own, item).await,
            ItemUse::Ingots => self.use_ingots(session, own, item).await,
        }
        true
    }

    /// Whether `mobile` has a hand free to drink with (ModernUO `BasePotion.HasFreeHand`): not
    /// when it holds something in each hand, or a two-handed weapon.
    pub(crate) fn has_free_hand(&self, mobile: Serial) -> bool {
        let worn = self.world.worn_items(mobile).unwrap_or_default();
        let held = |layer: Layer| worn.iter().find(|item| item.layer == layer);
        match held(Layer::TwoHanded) {
            None => true,
            Some(two) => {
                held(Layer::OneHanded).is_none() && weapons::weapon_of(two.graphic).is_none()
            }
        }
    }

    /// The eat-and-drink motion of a human body, for everyone who sees it.
    pub(crate) async fn eat_motion(&self, me: &MobileSnapshot, sound: u16) {
        self.play_sound(me, sound).await;
        if BodyKind::of(me.body) == BodyKind::Human {
            let motion = bodies::Animation {
                action: food::EAT_ACTION,
                frames: 5,
            };
            self.animate(me, motion).await;
        }
    }

    /// `own` drinks `potion` from the bottle `item`: refused without a free hand, with the
    /// pool full, or for a heal potion while the last one is still working. The bottle is used
    /// up (`ConsumeItem`) and the pool filled (`Restore`).
    async fn drink(&mut self, session: SessionId, own: Serial, item: Serial, potion: Potion) {
        if !self.has_free_hand(own) {
            self.tell(session, "You must have a free hand to drink a potion.")
                .await;
            return;
        }
        let vitals = self.world.vitals_of(own).unwrap_or_default();
        let tick = self.tick;
        let (hits, stam) = match potion {
            Potion::Cure(strength) => {
                self.drink_cure(session, own, item, strength).await;
                return;
            }
            Potion::Poison(level) => {
                self.drink_poison(own, item, level).await;
                return;
            }
            Potion::Heal => {
                if vitals.hits >= vitals.hits_max {
                    self.tell(
                        session,
                        "You decide against drinking this potion, as you are already at full health.",
                    )
                    .await;
                    return;
                }
                if self
                    .potion_ready
                    .get(&own)
                    .is_some_and(|&ready| tick < ready)
                {
                    self.tell(
                        session,
                        "You must wait 10 seconds before using another healing potion.",
                    )
                    .await;
                    return;
                }
                (food::heal_potion_hits(own, tick), 0)
            }
            Potion::Refresh => {
                if vitals.stam >= vitals.stam_max {
                    self.tell(
                        session,
                        "You decide against drinking this potion, as you are already at full stamina.",
                    )
                    .await;
                    return;
                }
                (0, food::refresh_stamina(vitals.stam_max))
            }
        };
        if !self.consume(own, item).await {
            return;
        }
        if potion == Potion::Heal {
            self.potion_ready
                .insert(own, tick.saturating_add(food::HEAL_POTION_DELAY_TICKS));
        }
        if self
            .apply_command(GameCommand::Restore {
                actor: own,
                patient: own,
                hits,
                stam,
                mana: 0,
            })
            .is_err()
        {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        if hits > 0 {
            self.announce_hits(&me).await;
        }
        if stam > 0 {
            self.announce_stamina(own).await;
        }
        self.eat_motion(&me, food::DRINK_SOUND).await;
    }

    /// `own` drinks the cure potion `item` of `strength` (RFC-0029 §5): refused when it is not
    /// poisoned; otherwise the bottle is used and the poison goes by [`food::cures`]
    /// (`CurePoison`).
    async fn drink_cure(&mut self, session: SessionId, own: Serial, item: Serial, strength: u8) {
        let Some(level) = self.world.poison_of(own) else {
            self.tell(session, "You are not poisoned.").await;
            return;
        };
        if !self.consume(own, item).await {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        self.eat_motion(&me, food::DRINK_SOUND).await;
        if !food::cures(own, self.tick, strength, level) {
            self.tell(
                session,
                "That potion was not strong enough to cure your ailment!",
            )
            .await;
            return;
        }
        if self
            .apply_command(GameCommand::CurePoison {
                actor: own,
                mobile: own,
            })
            .is_err()
        {
            return;
        }
        self.tell(session, "You feel cured of poison!").await;
        self.play_sound(&me, food::CURE_SOUND).await;
        self.show_poison(own).await;
    }

    /// `own` drinks the poison potion `item` at `level` (RFC-0029 §5): the bottle is used and
    /// the poison takes unless a stronger one is already in it.
    async fn drink_poison(&mut self, own: Serial, item: Serial, level: u8) {
        if !self.consume(own, item).await {
            return;
        }
        if let Ok(me) = self.world.mobile_snapshot(own) {
            self.eat_motion(&me, food::DRINK_SOUND).await;
        }
        self.poison_mobile(own, own, level).await;
    }

    /// `own` eats one unit of the food `item`, which fills `fill` (`Eat`): refused when it is
    /// already full.
    async fn eat(&mut self, session: SessionId, own: Serial, item: Serial, fill: u8) {
        let hunger = self.world.hunger_of(own).unwrap_or(uo_ecsr::HUNGER_MAX);
        if hunger >= uo_ecsr::HUNGER_MAX {
            self.tell(session, "You are simply too full to eat any more!")
                .await;
            return;
        }
        let vitals = self.world.vitals_of(own).unwrap_or_default();
        let tick = self.tick;
        let stam = if vitals.stam < vitals.stam_max {
            food::eat_stamina(own, tick, fill)
        } else {
            0
        };
        let container = self.world.contained_item(item).ok().map(|c| c.container);
        let ground = self.world.ground_item(item).ok();
        if self
            .apply_command(GameCommand::Eat {
                mobile: own,
                item,
                fill,
                stam,
            })
            .is_err()
        {
            return;
        }
        self.show_used(item, container, ground).await;
        let now = self.world.hunger_of(own).unwrap_or(uo_ecsr::HUNGER_MAX);
        self.tell(session, food::after_eating(now)).await;
        if stam > 0 {
            self.announce_stamina(own).await;
        }
        if let Ok(me) = self.world.mobile_snapshot(own) {
            self.eat_motion(&me, food::eat_sound(own, tick)).await;
        }
    }

    /// Every [`food::HUNGER_DECAY_TICKS`], each player character online grows one step
    /// hungrier (`GrowHungry`), in serial order. Guests do not get hungry.
    pub(crate) fn run_hunger(&mut self) {
        if self.tick < self.next_hunger_decay {
            return;
        }
        self.next_hunger_decay = self.tick.saturating_add(food::HUNGER_DECAY_TICKS);
        let mut online: Vec<Serial> = self.session_to_serial.values().copied().collect();
        online.sort_unstable();
        for mobile in online {
            let character = self.world.player_character(mobile).is_some();
            if !character || self.world.hunger_of(mobile).is_ok_and(|hunger| hunger == 0) {
                continue;
            }
            let _ = self.apply_command(GameCommand::GrowHungry { mobile });
        }
    }

    /// The player picked whom to bandage with `bandage`: the bandage must still be in reach,
    /// the patient a living mobile within [`healing::BANDAGE_RANGE`], hurt or knocked out. Then
    /// one bandage is used up and the work begins.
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
            .and_then(|graphic| use_of(graphic, ""))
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
        let fall = self.world.downed(patient).map(|downed| downed.since_tick);
        let vitals = self.world.vitals_of(patient).unwrap_or_default();
        if fall.is_none()
            && vitals.hits >= vitals.hits_max
            && self.world.poison_of(patient).is_none()
        {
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
        let done_at = self.bandaging.begin(healer, patient, fall, dex, self.tick);
        debug!(%healer, %patient, done_at, "bandaging");
        self.tell(session, "You begin applying the bandages.").await;
        if patient != healer
            && let Some(&other) = self.serial_to_session.get(&patient)
        {
            let doing = if fall.is_some() {
                "Attempting to get you up."
            } else {
                "Attempting to heal you."
            };
            self.tell(other, format!("{} : {doing}", me.name)).await;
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
        self.show_used(item, container, ground).await;
        true
    }

    /// Shows the players who see it that a unit of `item` was used up: the stack's new amount
    /// where it lay (in `container` or on the `ground`), or its removal once the last unit is
    /// gone.
    pub(crate) async fn show_used(
        &mut self,
        item: Serial,
        container: Option<Serial>,
        ground: Option<uo_ecsr::GroundItemSnapshot>,
    ) {
        let left = self.world.contains(item);
        match (container, &ground) {
            (Some(container), _) if left => self.show_in_container(container, item).await,
            (None, Some(_)) if left => self.announce_item(item).await,
            _ => self.show_gone(item, container, ground).await,
        }
    }

    /// Shows the players who saw `item` (in `container` or on the `ground`) that it is gone.
    pub(crate) async fn show_gone(
        &mut self,
        item: Serial,
        container: Option<Serial>,
        ground: Option<uo_ecsr::GroundItemSnapshot>,
    ) {
        if let Some(container) = container {
            for (&session, state) in &self.sessions {
                if state.open_containers.contains(&container) {
                    self.send_packet(session, ServerPacket::RemoveEntity { serial: item })
                        .await;
                }
            }
        } else if let Some(ground) = ground {
            self.remove_ground_item_from_view(ground.facet, ground.pos, item)
                .await;
        }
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
    /// within reach, both of them in the game. A patient who lies knocked out gets up
    /// ([`Self::finish_rescue`]); one already healed is told so with no skill check. Otherwise
    /// the roll heals (`Restore`) and both of the healer's skills are checked for a gain.
    pub(crate) async fn run_bandages(&mut self) {
        let tick = self.tick;
        for (healer, work) in self.bandaging.due(tick) {
            let session = self.serial_to_session.get(&healer).copied();
            let alive = self.world.dead(healer).is_none();
            let Ok(me) = self.world.mobile_snapshot(healer) else {
                continue;
            };
            // A character whose player left stays in the world, out of everybody's sight.
            let left = |mobile| {
                let character = self.world.player_character(mobile);
                character.is_some_and(|character| !character.online)
            };
            if left(healer) {
                continue;
            }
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
            let Some(them) = them
                .filter(|them| within(&me, them, healing::BANDAGE_RANGE) && !left(work.patient))
            else {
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
            if let Some(downed) = self.world.downed(work.patient) {
                let begun_since = work.fall == Some(downed.since_tick);
                self.finish_rescue(healer, &them, begun_since).await;
                continue;
            }
            let people = BodyKind::of(them.body) == BodyKind::Human;
            let (primary, secondary) = if people {
                (healing::HEALING, healing::ANATOMY)
            } else {
                (healing::VETERINARY, healing::ANIMAL_LORE)
            };
            let skills = self.world.skills_of(healer).unwrap_or_default();
            let base =
                |skill: u16| gains::effective_in(&self.config.content.skills, &skills, skill);
            let difficulty = gains::Difficulty::Range {
                min: 0,
                max: SKILL_CAP + SKILL_CAP / 5,
            };
            if let Some(level) = self.world.poison_of(work.patient) {
                let cured = healing::cures_poison(
                    healer,
                    tick,
                    base(primary),
                    base(secondary),
                    level,
                    work.slips,
                );
                self.finish_cure(healer, session, &them, cured).await;
                self.use_skill(healer, secondary, difficulty).await;
                self.use_skill(healer, primary, difficulty).await;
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
                        self.threats
                            .healed(&self.world, healer, work.patient, hits, tick);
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
            self.use_skill(healer, secondary, difficulty).await;
            self.use_skill(healer, primary, difficulty).await;
        }
    }

    /// A bandage on the poisoned `patient` is done (RFC-0029 §7): it cures the poison instead
    /// of healing, through `CurePoison`, when `cured` (rolled by [`healing::cures_poison`]).
    /// The healer and a patient other than the healer are told how it went.
    async fn finish_cure(
        &mut self,
        healer: Serial,
        session: Option<SessionId>,
        patient: &MobileSnapshot,
        cured: bool,
    ) {
        if let Some(session) = session {
            self.tell(session, "You finish applying the bandages.")
                .await;
        }
        let cured = cured
            && self
                .apply_command(GameCommand::CurePoison {
                    actor: healer,
                    mobile: patient.serial,
                })
                .is_ok();
        if !cured {
            if let Some(session) = session {
                self.tell(session, "You have failed to cure your target!")
                    .await;
            }
            return;
        }
        if let Some(session) = session {
            let text = if healer == patient.serial {
                "You have been cured of all poisons."
            } else {
                "You have cured the target of all poisons!"
            };
            self.tell(session, text).await;
        }
        if healer != patient.serial
            && let Some(&other) = self.serial_to_session.get(&patient.serial)
        {
            self.tell(other, "You have been cured of all poisons.")
                .await;
        }
        self.play_sound(patient, BANDAGE_SOUND).await;
        self.show_poison(patient.serial).await;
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

impl ShardState {
    /// `0x06`: double-clicking a person in view, or the paperdoll button, opens a paperdoll;
    /// double-clicking a container opens it, and an item that does something is used.
    pub(crate) async fn handle_double_click(
        &mut self,
        session: SessionId,
        serial: Serial,
        paperdoll: bool,
    ) {
        let own = self.session_to_serial.get(&session).copied();
        let deed = own.is_some_and(|own| self.rides_or_gets_off(own, serial));
        if !paperdoll && deed && self.refuse_the_fallen(session).await {
            return;
        }
        if !paperdoll && serial.is_item() {
            if self.open_offered(session, serial).await {
                return;
            }
            if !self.use_item(session, serial).await {
                self.open_container(session, serial).await;
            }
            return;
        }
        if !paperdoll && let Some(&own) = self.session_to_serial.get(&session) {
            if serial == own && self.try_dismount(own).await {
                return;
            }
            if serial != own
                && self.visible_to(session, serial).is_some()
                && (self.try_mount(session, own, serial).await
                    || self.try_open_pack(session, own, serial).await)
            {
                return;
            }
        }
        if !paperdoll && self.use_wall_portal_by_serial(session, serial).await {
            return;
        }
        let target = if paperdoll {
            match self.session_to_serial.get(&session) {
                Some(&own) => own,
                None => return,
            }
        } else {
            serial
        };
        self.open_paperdoll(session, target).await;
    }

    /// Opens the paperdoll of `target` for `session`'s player, if it makes out who that is.
    pub(crate) async fn open_paperdoll(&mut self, session: SessionId, target: Serial) {
        let Some((own, seen)) = self.visible_to(session, target) else {
            debug!(?session, %target, "0x06 double click on nothing in view ignored");
            return;
        };
        if !self.makes_out(own, &seen) {
            self.system_message(session, "You cannot make out who that is.")
                .await;
            return;
        }
        if !has_paperdoll(seen.body) {
            debug!(?session, %target, body = seen.body, "0x06 on a body with no paperdoll");
            return;
        }
        self.send_packet(
            session,
            ServerPacket::OpenPaperdoll {
                serial: target,
                text: seen.name,
                war_mode: seen.war_mode,
                can_lift: target == own,
            },
        )
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bandages_are_used_both_ways_round() {
        assert_eq!(use_of(0x0E21, ""), Some(ItemUse::Bandage));
        assert_eq!(use_of(0x0EE9, ""), Some(ItemUse::Bandage));
        assert_eq!(use_of(containers::BACKPACK, ""), None);
        assert_eq!(use_of(bandage_type().graphic, ""), Some(ItemUse::Bandage));
    }
}
