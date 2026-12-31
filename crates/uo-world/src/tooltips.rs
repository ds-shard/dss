//! Tooltips (`0xD6`, RFC-0010 §3): what a player reads of an item, a creature or a person it
//! points at.
//!
//! Every line is written from the world as it stands, for the one who reads it: nothing here is
//! kept, and a player reads only what its own character could tell. It learns the name of nobody
//! it makes out only as a shape (`senses.rs`), the crimes of nobody it does not know them of, what
//! is in no container it has not opened, and of a monster no more than its bestiary holds.
//!
//! The client asks once for each thing it points at and keeps the answer, so the shard sends a
//! tooltip again when what it says has changed. It looks for that once a second, among the last
//! [`KEPT`] things a client asked about and still sees.

use uo_ecsr::{
    CORPSE_GRAPHIC, EcsrWorld, FIXED_WEIGHT, ItemRoot, ItemStack, MaterialProps, MaterialState,
    MobileSnapshot, PetOrder, PortalKind, SnapshotComponent, Temper, hp_band,
};
use uo_net::SessionId;
use uo_protocol::{Properties, ServerPacket};
use uo_types::{Notoriety, Serial};

use crate::bestiary::color_name;
use crate::content::Content;
use crate::crafting::Craft;
use crate::food::{Potion, TICKS_PER_SECOND};
use crate::harvest::Resource;
use crate::npcs::{self, NpcRole};
use crate::recipes::Draught;
use crate::senses::SHAPE_NAME;
use crate::state::ShardState;
use crate::uses::{self, ItemUse};
use crate::{armor, containers, exchange, gains, metal_tiers, smelting, taming, weapons, weight};

/// How many of the tooltips a client asked for are looked at again.
const KEPT: usize = 32;

/// What a tooltip says of an item, read off the item or off the type a vendor sells.
struct Look {
    name: String,
    stack: ItemStack,
    props: Option<MaterialProps>,
    state: Option<MaterialState>,
}

/// The number of the version of a tooltip that says `lines`: the same for the same lines, and
/// never 0, which the client takes for none. (FNV-1a.)
fn revision(lines: &[String]) -> u32 {
    let mut hash = 0x811C_9DC5_u32;
    for byte in lines.iter().flat_map(|line| line.bytes().chain([0])) {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    hash.max(1)
}

/// `count` of `what`: "1 stone", "5 stones".
fn counted(count: u32, what: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {what}{plural}")
}

/// What using an item does, if it does anything.
const fn told_use(what: ItemUse) -> &'static str {
    match what {
        ItemUse::Bandage => "Use it on a wounded being to heal it",
        ItemUse::Potion(Potion::Heal) => "Drink it to heal",
        ItemUse::Potion(Potion::Refresh) => "Drink it to get your breath back",
        ItemUse::Potion(Potion::Cure(_)) => "Drink it to cure poison",
        ItemUse::Potion(Potion::Poison(_)) => "It poisons whoever drinks it",
        ItemUse::Alchemy(Draught::RestoresSoul(_)) => "Drink it to get soul power back",
        ItemUse::Alchemy(Draught::ShieldsFromMiasma(_)) => {
            "Drink it to stand the miasma for a while"
        }
        ItemUse::Food(_) => "Eat it to quiet your hunger",
        ItemUse::Harvest(Resource::Ore) => "Use it on rock to dig for ore",
        ItemUse::Harvest(Resource::Wood) => "Use it on a tree to cut logs",
        ItemUse::Craft(Craft::Carpentry) => "Use it to work wood",
        ItemUse::Craft(Craft::Blacksmithy) => "Use it to forge metal",
        ItemUse::Craft(Craft::Alchemy) => "Use it to brew draughts",
        ItemUse::Ore => "Use it on a forge to smelt it",
        ItemUse::Ingots => "Use it on a forge to make steel",
    }
}

/// How worn a piece of metal that lost `worn` of `whole` looks, unless it is as new.
fn wear_word(worn: u16, whole: u16) -> Option<&'static str> {
    match u32::from(worn) * 100 / u32::from(whole.max(1)) {
        0 if worn == 0 => None,
        0..25 => Some("Scratched"),
        25..50 => Some("Worn"),
        50..75 => Some("Badly worn"),
        _ => Some("Nearly broken"),
    }
}

/// What a person of `role` does for whoever comes to it, and the word it listens for.
const fn told_role(role: NpcRole) -> &'static str {
    match role {
        NpcRole::Banker => "Say \"bank\" to open your bank box, or \"balance\"",
        NpcRole::Vendor => "Say \"buy\" or \"sell\" to trade",
        NpcRole::Healer => "Brings back the dead who come near",
        NpcRole::Innkeeper => "Say \"rest\" to recover by the fire",
        NpcRole::Priest => "Say \"recover\" to be mended, or \"remove\" to lose an essence",
        NpcRole::TaxCollector => "Say \"tax\" to hear what you owe, or \"pay tax\"",
        NpcRole::ExchangeBroker => "Say \"exchange\" to turn magic stones into gold",
        NpcRole::GuildOfficer => "Say \"evidence\" to hand in what you found",
        NpcRole::Blacksmith => "Say \"repair\" to have your metal mended",
        NpcRole::Stablemaster => "Say \"stable\" to leave your pets, or \"claim\"",
    }
}

const fn told_order(order: PetOrder) -> &'static str {
    match order {
        PetOrder::Follow(_) => "Following",
        PetOrder::Guard => "Guarding",
        PetOrder::Attack(_) => "Attacking",
        PetOrder::Stay => "Staying",
        PetOrder::Stop => "Waiting",
    }
}

/// What any item that looks like `look` says: its name, what it is good for, how worn it is.
fn look_lines(content: &Content, look: &Look) -> Vec<String> {
    let graphic = look.stack.graphic;
    // The amount of a corpse is the body it was.
    let mut lines = vec![if look.stack.amount > 1 && graphic != CORPSE_GRAPHIC {
        format!("{} {}", look.stack.amount, look.name)
    } else {
        look.name.clone()
    }];
    let state = look.state.as_ref();
    if let Some(mut weapon) = weapons::weapon_of(graphic) {
        if let Some(props) = &look.props {
            weapon.harden(props, state);
        }
        lines.push(format!(
            "Damage {} to {}, speed {}",
            weapon.min_damage, weapon.max_damage, weapon.speed
        ));
        if let Some(skill) = content.skills.get(weapon.skill) {
            lines.push(skill.name.clone());
        }
    }
    if let Some(rating) = armor::rating_of(graphic) {
        let bonus = look
            .props
            .as_ref()
            .map_or(0, |props| metal_tiers::material_armor_bonus(props, state));
        lines.push(format!("Armor {}", rating.saturating_add(bonus)));
    }
    let made_of_iron = look.stack.item_type.as_deref() == Some(smelting::INGOT);
    if let Some(what) = look
        .stack
        .item_type
        .as_deref()
        .and_then(|kind| uses::use_of(&content.recipes, graphic, kind))
        .filter(|&what| what != ItemUse::Ingots || made_of_iron)
    {
        lines.push(told_use(what).to_string());
    }
    if state.is_some_and(|state| state.ignited) {
        lines.push("Burning".to_string());
    }
    lines
}

/// The last line of an item that weighs anything. What nobody can lift is only as heavy as its type
/// says so that it stays where it is.
fn weight_line(look: &Look) -> Option<String> {
    if look.stack.weight == FIXED_WEIGHT {
        return None;
    }
    let stones = weight::pile_weight(&look.stack);
    (stones > 0).then(|| format!("Weight: {}", counted(stones, "stone")))
}

/// What a portal says of where it leads and whether it lets anyone through.
fn portal_lines(world: &EcsrWorld, item: Serial) -> Vec<String> {
    let Some(gate) = world.portal_gate(item) else {
        return Vec::new();
    };
    let leads = match gate.kind {
        PortalKind::Blue | PortalKind::Red => "Leads into the Labyrinth",
        PortalKind::Descent => "Leads down to the next floor",
        PortalKind::Ascent => "Leads back up to the floor above",
        PortalKind::Rift => "Leads into a rift",
        PortalKind::RiftExit => "Leads out of the rift",
    };
    let stands = if gate.open { "Open" } else { "Closed" };
    vec![leads.to_string(), stands.to_string()]
}

impl ShardState {
    /// `0xD6`: the client asks for the tooltips of what its player points at. Each is answered,
    /// since the client asks again on every frame until it is: what its player does not see with a
    /// tooltip that says nothing, whether it is there or not.
    pub(crate) async fn handle_properties_request(
        &mut self,
        session: SessionId,
        asked: Vec<Serial>,
    ) {
        if !self.session_to_serial.contains_key(&session) {
            return;
        }
        for serial in asked {
            let lines = self.tooltip(session, serial).unwrap_or_default();
            let revision = revision(&lines);
            if self.world.contains(serial)
                && let Some(state) = self.sessions.get_mut(&session)
            {
                state.tooltips.retain(|&(kept, _)| kept != serial);
                state.tooltips.push((serial, revision));
                let old = state.tooltips.len().saturating_sub(KEPT);
                state.tooltips.drain(..old);
            }
            let tooltip = Properties {
                serial,
                revision,
                lines,
            };
            self.send_packet(session, ServerPacket::Properties(tooltip))
                .await;
        }
    }

    /// Sends again, once a second for each client, the tooltips it asked for that now say
    /// something else. One whose player sees the thing no more is forgotten: its client forgets it
    /// too, and asks again if it comes back.
    pub(crate) async fn run_tooltips(&mut self) {
        let due = |session: SessionId| session.0 % TICKS_PER_SECOND == self.tick % TICKS_PER_SECOND;
        let sessions: Vec<SessionId> = self
            .session_to_serial
            .keys()
            .copied()
            .filter(|&session| due(session))
            .collect();
        for session in sessions {
            let nothing = revision(&[]);
            let Some(state) = self.sessions.get_mut(&session) else {
                continue;
            };
            let kept = std::mem::take(&mut state.tooltips);
            let mut still = Vec::with_capacity(kept.len());
            let mut changed = Vec::new();
            for (serial, told) in kept {
                let Some(lines) = self.tooltip(session, serial) else {
                    if told == nothing && self.world.contains(serial) {
                        still.push((serial, told));
                    }
                    continue;
                };
                let revision = revision(&lines);
                still.push((serial, revision));
                if revision != told {
                    changed.push(Properties {
                        serial,
                        revision,
                        lines,
                    });
                }
            }
            if let Some(state) = self.sessions.get_mut(&session) {
                state.tooltips = still;
            }
            for tooltip in changed {
                self.send_packet(session, ServerPacket::Properties(tooltip))
                    .await;
            }
        }
    }

    /// What the player of `session` reads of `serial`, its name first, or `None` when it does not
    /// see it.
    pub(crate) fn tooltip(&self, session: SessionId, serial: Serial) -> Option<Vec<String>> {
        if let Some(item_type) = self.ware_shown(serial) {
            let look = self.look_of_type(item_type)?;
            let mut lines = look_lines(&self.config.content, &look);
            lines.extend(weight_line(&look));
            return Some(lines);
        }
        if serial.is_item() {
            return self
                .sees_item(session, serial)
                .then(|| self.item_lines(session, serial));
        }
        let (own, seen) = self.visible_to(session, serial)?;
        Some(self.mobile_lines(own, &seen))
    }

    /// What an item of `item_type` looks like new, as a vendor sells it.
    fn look_of_type(&self, item_type: &str) -> Option<Look> {
        let (graphic, hue, name) = self.look_of(item_type)?;
        let mut look = Look {
            name,
            stack: ItemStack {
                item_type: Some(item_type.to_string()),
                graphic,
                hue,
                amount: 1,
                weight: 0,
            },
            props: None,
            state: None,
        };
        for component in self.world.prefab_definition(item_type)? {
            match component {
                SnapshotComponent::Weight(stones) => look.stack.weight = stones.0,
                SnapshotComponent::MaterialProps(props) => look.props = Some(props),
                _ => {}
            }
        }
        Some(look)
    }

    /// What the player of `session` reads of `item`, which it sees.
    fn item_lines(&self, session: SessionId, item: Serial) -> Vec<String> {
        let (Ok(stack), Some(&own)) = (
            self.world.item_stack(item),
            self.session_to_serial.get(&session),
        ) else {
            return Vec::new();
        };
        if self.is_a_dark_corpse(session, item) {
            return vec![SHAPE_NAME.to_string()];
        }
        let look = Look {
            name: self
                .world
                .entity_name(item)
                .unwrap_or_else(|| "an item".to_string()),
            stack,
            props: self.world.material_props(item).ok().flatten(),
            state: self.world.material_state(item).ok().flatten(),
        };
        let mut lines = look_lines(&self.config.content, &look);
        let whole = look.props.as_ref().map_or(0, |props| props.max_integrity);
        let worn = self.world.metal_wear(item).unwrap_or(0);
        lines.extend(wear_word(worn, whole).map(str::to_string));
        lines.extend(self.essence_lines(own, item));
        if let Some(grade) = exchange::stone_grade(&self.world, item) {
            lines.push(format!("Magic stone of grade {grade}"));
        }
        if let Some(stone) = self.world.fragment_stone(item) {
            let left = counted(u32::from(stone.charges), "reading");
            lines.push(format!("{left} of the past left"));
        }
        lines.extend(portal_lines(&self.world, item));
        if self.vein(item).is_some() {
            lines.push("Use a pickaxe on it to dig the metal out".to_string());
        }
        lines.extend(self.contents_line(session, own, item, look.stack.graphic));
        lines.extend(weight_line(&look));
        lines
    }

    /// How much is in a container the player carries or has open; of any other it cannot tell.
    fn contents_line(
        &self,
        session: SessionId,
        own: Serial,
        item: Serial,
        graphic: u16,
    ) -> Option<String> {
        containers::gump_of(graphic)?;
        let carried = matches!(
            self.world.item_root(item),
            Ok(ItemRoot::Worn { mobile, .. } | ItemRoot::Held { mobile }) if mobile == own
        );
        let open = self
            .sessions
            .get(&session)
            .is_some_and(|state| state.open_containers.contains(&item));
        if !carried && !(open && self.still_open(own, item).is_some()) {
            return None;
        }
        let inside = self.world.items_in_container(item).ok()?.len();
        let inside = counted(u32::try_from(inside).unwrap_or(u32::MAX), "item");
        let stones = counted(weight::contents_weight(&self.world, item), "stone");
        Some(format!("Holds {inside}, {stones}"))
    }

    /// What `own` reads of an essence that lies where its creature fell: its colour, and what the
    /// bestiary says of it once it holds the creature.
    fn essence_lines(&self, own: Serial, item: Serial) -> Vec<String> {
        let (Some(props), Some(kind)) = (
            self.world.essence_props(item),
            self.world.essence_kind(item),
        ) else {
            return Vec::new();
        };
        let mut lines = vec![format!("A {} essence", color_name(props.color))];
        let known = self.world.species_known_to(own).contains(&kind);
        if let Some(page) = self.config.content.catalog.page(&kind).filter(|_| known) {
            lines.push(format!("Left by {}", page.name));
            lines.push(format!("Grade {}", props.grade));
            lines.push(format!("Takes {} soul power to hold", props.soul_cost));
        }
        lines
    }

    /// What `own` reads of a mobile it sees.
    fn mobile_lines(&self, own: Serial, seen: &MobileSnapshot) -> Vec<String> {
        let mut lines = vec![self.name_to(own, seen)];
        if !self.makes_out(own, seen) {
            return lines;
        }
        let serial = seen.serial;
        let creature = self.world.creature(serial);
        let mut say = |line: &str| lines.push(line.to_string());
        if self.world.dead(serial).is_some() {
            say("Dead");
            return lines;
        }
        // As the colour of its name says it, to those who know (RFC-0027).
        match self.notoriety_for(Some(own), serial) {
            Notoriety::Murderer if creature.is_none() => say("Murderer"),
            Notoriety::Criminal if creature.is_none() => say("Criminal"),
            _ => {}
        }
        if self.world.downed(serial).is_some() {
            say("Knocked out");
        } else if let Ok(vitals) = self.world.vitals_of(serial) {
            match hp_band(vitals.hits, vitals.hits_max) {
                "injured" => say("Injured"),
                "wounded" => say("Badly wounded"),
                "critical" => say("Close to death"),
                _ => {}
            }
        }
        if seen.poisoned {
            say("Poisoned");
        }
        if seen.held {
            say("Held fast");
        }
        if self.parties.together(own, serial) {
            say("In your party");
        }
        if let Some(role) =
            npcs::rule_of(&self.world, &self.config.npcs, serial).and_then(|npc| npc.role)
        {
            say(told_role(role));
        } else if let Some(creature) = creature {
            match self.world.controlled_by(serial) {
                Some(master) if master == own => {
                    say("Your pet");
                    if let Some(order) = self.world.pet_order(serial) {
                        say(told_order(order));
                    }
                }
                Some(_) => say("Tame"),
                None => {
                    if creature.temper == Temper::Aggressive {
                        say("Attacks on sight");
                    }
                    if let Some(min) = taming::min_skill(seen.body) {
                        let skill = gains::effective(
                            &self.config.content.skills,
                            &self.world,
                            own,
                            taming::ANIMAL_TAMING,
                        );
                        say(if taming::no_chance(skill, min) {
                            "Too wild for you to tame"
                        } else {
                            "You could tame it"
                        });
                    }
                }
            }
            lines.extend(self.species_lines(own, seen));
        }
        lines
    }

    /// What the bestiary of the explorer `own` holds of a creature of the Labyrinth (RFC-0045 §1).
    fn species_lines(&self, own: Serial, seen: &MobileSnapshot) -> Vec<String> {
        if !self.world.is_explorer(own) {
            return Vec::new();
        }
        let Some(kind) = seen
            .rule_key
            .as_ref()
            .and_then(|key| self.config.content.catalog.essence_of(seen.facet.id(), key))
        else {
            return Vec::new();
        };
        if !self.world.species_known_to(own).contains(&kind.id) {
            return vec!["Not in your bestiary".to_string()];
        }
        let Some(page) = self.config.content.catalog.page(&kind.id) else {
            return Vec::new();
        };
        let [least, most] = page.damage;
        let mut lines = vec![
            format!("Grade {}, {} essence", page.grade, color_name(page.color)),
            format!("{} hits, damage {least} to {most}", page.hits),
        ];
        let kills = self.world.species_kills(own, &kind.id).unwrap_or(0);
        if kills > 0 {
            lines.push(format!("You have killed {kills}"));
        }
        lines
    }
}
