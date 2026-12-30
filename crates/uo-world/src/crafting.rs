//! Crafting (basic parity front 15, RFC-0028 §3, §5, §6): carpentry from logs, blacksmithy from
//! ingots and Rafdonia's alchemy, with the classic craft menu.
//!
//! Double-clicking a craft tool the player carries opens its skill's craft gump (`0xDD`): the
//! categories on the left, the items of the one picked on the right, notices at the bottom.
//! Picking an item checks that the player has the skill and the resource (and, for a smith, an
//! anvil and a forge in reach), plays the tool and, after [`CRAFT_DELAY_TICKS`], rolls the
//! craft: the chance grows from the skill's chance at the item's lowest skill (a half for
//! carpentry, none for blacksmithy, ModernUO's `GetChanceAtMin`; a half for alchemy) to sure at
//! its highest. A
//! success uses up the resource and puts the item in the backpack; a failure loses half of it.
//! Either goes through one logged `EconomyCmd::Craft`, and the menu opens again with what
//! happened.
//!
//! Like the other planners, the menus and the work under way are the shard's, never saved or
//! logged; a replay re-runs each `Craft` as logged. Rolls hash the crafter and the tick.
//!
//! The menu and the recipes are ModernUO's (`CraftGump.cs`, `DefCarpentry.cs`,
//! `DefBlacksmithy.cs`) before Age of Shadows, the items that need nothing but logs or iron
//! ingots, in normal quality; the smith's recipes are in [`crate::blacksmithy`]. The alchemist's
//! are the shard's own, in [`crate::alchemy`].

use std::collections::BTreeMap;

use serde::Deserialize;
use tracing::{debug, warn};
use uo_ecsr::{EconomyCmd, GameCommand, ItemMade, ItemRoot, UnitsTaken};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{Point3D, Serial};

use crate::creatures::mix;
use crate::gains::{self, ODDS};
use crate::items::ItemType;
use crate::metal_tiers::MetalTier;
use crate::{alchemy, blacksmithy, containers, state::ShardState, weight};

/// Catalog id of `carpintaria` (RFC-0046).
pub(crate) const CARPENTRY: u16 = uo_types::skill_ids::CARPINTARIA;
/// Ticks one craft takes: ModernUO's craft delay of 1.25 s at 20 ticks a second.
pub(crate) const CRAFT_DELAY_TICKS: u64 = 25;
/// Gump id of the craft menu, the same on every open so an answer can be told apart.
pub(crate) const CRAFT_GUMP: u32 = 0x4E54_4346;
/// Salt that keeps craft rolls apart from the other rolls of the same tick.
const CRAFT_SALT: u64 = 0xC4A7_0000_0000_0001;
/// How deep into bags inside the backpack resources are looked for.
const MAX_DEPTH: usize = 8;
/// The menu's text colour, a 15-bit white (ModernUO `LabelColor`).
const LABEL_COLOR: u32 = 0x7FFF;
/// Where the menu opens on the screen.
const MENU_AT: (i32, i32) = (50, 50);

/// Cliloc "You create the item."
const CREATED: u32 = 1_044_154;
/// Cliloc "You failed to create the item, and some of your materials are lost."
const FAILED_LOST: u32 = 1_044_043;
/// Cliloc "You don't have the required skills to attempt this item."
const NO_SKILL: u32 = 1_044_153;
/// Cliloc "You haven't made anything yet."
const NOTHING_YET: u32 = 1_044_165;
/// What the player hears when the tool is not on it.
const TOOL_NOT_ON_YOU: &str = "Para usar a ferramenta, leve-a com você.";
/// What the player hears when it is already crafting.
const BUSY: &str = "Espere um pouco antes da próxima ação.";
/// What the notice says when the item would not fit the backpack's weight.
#[cfg(test)]
const PACK_TOO_HEAVY: &str = "Sua mochila está cheia demais para isso.";
/// What the player sees when crafted gear overflows the backpack and is placed at their feet.
pub(crate) const PLACED_AT_FEET: &str =
    "Sua mochila está cheia: o que você fez ficou no chão, aos seus pés.";

/// A craft skill with a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Craft {
    /// Carpentry, from logs.
    Carpentry,
    /// Blacksmithy, from iron ingots at an anvil and a forge.
    Blacksmithy,
    /// Miasma alchemy, each draught from its own reagent.
    Alchemy,
}

impl Craft {
    /// Every craft with a menu.
    pub(crate) const ALL: [Self; 3] = [Self::Carpentry, Self::Blacksmithy, Self::Alchemy];
}

/// Words the menu shows: a notice, or the name of a category or an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Words {
    /// A cliloc the client looks up.
    Cliloc(u32),
    /// The shard's own words.
    Text(&'static str),
}

/// What a craft uses up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Supply {
    /// Its item type.
    pub item_type: &'static str,
    /// Stones one unit of it weighs, rounded down.
    pub unit_weight: u32,
    /// The notice when it is short.
    pub short: Words,
}

/// Logs.
pub(crate) const LOGS: Supply = Supply {
    item_type: "Log",
    unit_weight: 2,
    short: Words::Cliloc(1_044_351), // You do not have sufficient wood to make that.
};

/// How a craft skill crafts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CraftSystem {
    /// The skill checked, zero-based.
    pub skill: u16,
    /// Cliloc of the menu's title.
    pub title: u32,
    /// The menu.
    pub menu: &'static [Category],
    /// What its items use up, but those whose recipe names its own.
    pub supply: Supply,
    /// Whether the chance at an item's lowest skill is a half (else none).
    pub half_at_min: bool,
    /// The tool's sound.
    pub sound: u16,
    /// Whether it needs an anvil and a forge in reach.
    pub at_anvil: bool,
}

/// Carpentry (ModernUO `DefCarpentry`): the saw's sound 0x23D.
const CARPENTRY_SYSTEM: CraftSystem = CraftSystem {
    skill: CARPENTRY,
    title: 1_044_004, // CARPENTRY MENU
    menu: &CARPENTRY_MENU,
    supply: LOGS,
    half_at_min: true,
    sound: 0x23D,
    at_anvil: false,
};

impl Craft {
    /// How it crafts.
    pub(crate) const fn system(self) -> &'static CraftSystem {
        match self {
            Self::Carpentry => &CARPENTRY_SYSTEM,
            Self::Blacksmithy => &blacksmithy::SYSTEM,
            Self::Alchemy => &alchemy::SYSTEM,
        }
    }

    /// The craft a tool of `graphic` opens, if any.
    pub(crate) const fn of_tool(graphic: u16) -> Option<Self> {
        if is_carpentry_tool(graphic) {
            Some(Self::Carpentry)
        } else if blacksmithy::is_tool(graphic) {
            Some(Self::Blacksmithy)
        } else if graphic == alchemy::MORTAR_GRAPHIC {
            Some(Self::Alchemy)
        } else {
            None
        }
    }
}

/// One item a craft makes: what it is, the skill it needs and the resource it uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Recipe {
    /// Item type it makes, built in unless the configuration defines it.
    pub item_type: &'static str,
    /// Name of the built-in type.
    pub name: &'static str,
    /// Its name in the menu.
    pub label: Words,
    /// Graphic of the built-in type.
    pub graphic: u16,
    /// Weight of the built-in type, in stones.
    pub weight: u16,
    /// Lowest skill, in tenths, that may try it.
    pub min: i16,
    /// Skill, in tenths, from which it never fails.
    pub max: i16,
    /// Units of the resource it uses up.
    pub units: u16,
    /// What it uses up in place of its craft's [`CraftSystem::supply`].
    pub supply: Option<Supply>,
}

/// A category of the menu: its name and its items, ten at most so one page shows them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Category {
    /// Its name.
    pub label: Words,
    /// Its items.
    pub recipes: &'static [Recipe],
}

pub(crate) const fn recipe(
    item_type: &'static str,
    name: &'static str,
    cliloc: u32,
    graphic: u16,
    weight: u16,
    (min, max): (i16, i16),
    units: u16,
) -> Recipe {
    Recipe {
        item_type,
        name,
        label: Words::Cliloc(cliloc),
        graphic,
        weight,
        min,
        max,
        units,
        supply: None,
    }
}

/// The carpentry menu (ModernUO `DefCarpentry.InitCraftList` before Age of Shadows, items made
/// of logs alone).
pub(crate) const CARPENTRY_MENU: [Category; 4] = [
    Category {
        label: Words::Cliloc(1_044_294), // Other
        recipes: &[
            recipe(
                "BarrelStaves",
                "barrel staves",
                1_027_857,
                0x1EB1,
                1,
                (0, 250),
                5,
            ),
            recipe(
                "BarrelLid",
                "barrel lid",
                1_027_608,
                0x1DB8,
                2,
                (110, 360),
                4,
            ),
        ],
    },
    Category {
        label: Words::Cliloc(1_044_291), // Furniture
        recipes: &[
            recipe(
                "FootStool",
                "foot stool",
                1_022_910,
                0x0B5E,
                6,
                (110, 360),
                9,
            ),
            recipe("Stool", "stool", 1_022_602, 0x0A2A, 10, (110, 360), 9),
            recipe(
                "WoodenChair",
                "wooden chair",
                1_044_301,
                0x0B57,
                20,
                (210, 460),
                13,
            ),
            recipe(
                "WoodenBench",
                "wooden bench",
                1_022_860,
                0x0B2D,
                6,
                (526, 776),
                17,
            ),
            recipe(
                "WoodenThrone",
                "wooden throne",
                1_044_304,
                0x0B2E,
                15,
                (526, 776),
                17,
            ),
            recipe("Throne", "throne", 1_044_305, 0x0B33, 20, (736, 986), 19),
            recipe(
                "Nightstand",
                "nightstand",
                1_044_306,
                0x0B35,
                1,
                (421, 671),
                17,
            ),
            recipe(
                "WritingTable",
                "writing table",
                1_022_890,
                0x0B4A,
                1,
                (631, 881),
                17,
            ),
            recipe(
                "LargeTable",
                "large table",
                1_044_308,
                0x0B90,
                1,
                (842, 1092),
                27,
            ),
        ],
    },
    Category {
        label: Words::Cliloc(1_044_292), // Containers
        recipes: &[
            recipe(
                "WoodenBox",
                "wooden box",
                1_023_709,
                0x09AA,
                4,
                (210, 460),
                10,
            ),
            recipe(
                "SmallCrate",
                "small crate",
                1_044_309,
                0x09A9,
                2,
                (100, 350),
                8,
            ),
            recipe(
                "MediumCrate",
                "medium crate",
                1_044_310,
                0x0E3F,
                2,
                (310, 560),
                15,
            ),
            recipe(
                "LargeCrate",
                "large crate",
                1_044_311,
                0x0E3D,
                1,
                (473, 723),
                18,
            ),
            recipe(
                "WoodenChest",
                "wooden chest",
                1_023_650,
                0x0E43,
                2,
                (736, 986),
                20,
            ),
        ],
    },
    Category {
        label: Words::Cliloc(1_044_295), // Staves and Shields
        recipes: &[
            recipe(
                "ShepherdsCrook",
                "shepherd's crook",
                1_023_713,
                0x0E81,
                4,
                (789, 1039),
                7,
            ),
            recipe(
                "QuarterStaff",
                "quarter staff",
                1_023_721,
                0x0E89,
                4,
                (736, 986),
                6,
            ),
            recipe(
                "GnarledStaff",
                "gnarled staff",
                1_025_112,
                0x13F8,
                3,
                (789, 1039),
                7,
            ),
            recipe(
                "WoodenShield",
                "wooden shield",
                1_027_034,
                0x1B7A,
                5,
                (526, 776),
                9,
            ),
        ],
    },
];

/// Whether `graphic` is a carpentry tool (ModernUO `Saw`, `DovetailSaw`, the planes,
/// `DrawKnife`, `Froe`, `Inshave` and `Scorp`).
pub(crate) const fn is_carpentry_tool(graphic: u16) -> bool {
    matches!(
        graphic,
        0x1028 | 0x1029 | 0x102C | 0x102D | 0x1030..=0x1035 | 0x10E4..=0x10E7
    )
}

/// The built-in item type of a craft's tool.
pub(crate) fn tool_type(item_type: &str) -> Option<ItemType> {
    let (name, graphic, weight) = match item_type {
        "Saw" => ("saw", 0x1034, 2),
        blacksmithy::HAMMER => ("smith's hammer", blacksmithy::HAMMER_GRAPHIC, 8),
        alchemy::MORTAR => ("mortar and pestle", alchemy::MORTAR_GRAPHIC, 1),
        _ => return None,
    };
    Some(ItemType {
        item_type: item_type.to_string(),
        name: name.to_string(),
        graphic,
        hue: 0,
        weight,
    })
}

/// The built-in item types of crafting: the tools and what the crafts make, defined when the
/// shard first needs them and the configuration does not define them. Draughts are
/// [`alchemy::builtin_type`]'s, with their hues.
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    if let Some(tool) = tool_type(item_type) {
        return Some(tool);
    }
    let r = [Craft::Carpentry, Craft::Blacksmithy]
        .iter()
        .flat_map(|craft| craft.system().menu)
        .flat_map(|c| c.recipes)
        .find(|r| r.item_type == item_type)?;
    Some(ItemType {
        item_type: item_type.to_string(),
        name: r.name.to_string(),
        graphic: r.graphic,
        hue: 0,
        weight: r.weight,
    })
}

/// Button id of the `index`th entry of a kind (ModernUO `CraftGump.GetButtonID`): kind 0 a
/// category, 1 an item to make, 6 the menu's own buttons.
const fn button(kind: u32, index: u32) -> u32 {
    1 + kind + index * 7
}

/// Button id of the blacksmithy material-tier selector.
#[cfg(test)]
pub(crate) const MATERIAL_BUTTON: u32 = button(6, 0);

/// What a button of the menu asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pressed {
    /// Exit, or the gump was closed.
    Close,
    /// Show this category.
    Category(usize),
    /// Make this item of the category shown.
    Make(usize),
    /// Cycle the crafting material (blacksmithy metal tier).
    CycleMaterial,
    /// Make the last item again.
    MakeLast,
    /// Anything else.
    Other,
}

fn pressed(id: u32) -> Pressed {
    if id == 0 {
        return Pressed::Close;
    }
    let (kind, index) = ((id - 1) % 7, (id - 1) / 7);
    let index = usize::try_from(index).unwrap_or(usize::MAX);
    match (kind, index) {
        (0, i) => Pressed::Category(i),
        (1, i) => Pressed::Make(i),
        (6, 0) => Pressed::CycleMaterial,
        (6, 2) => Pressed::MakeLast,
        _ => Pressed::Other,
    }
}

/// A craft menu a player has open, or will see again when its craft is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Menu {
    /// The player's mobile.
    own: Serial,
    /// The tool that opened it.
    tool: Serial,
    /// Its craft.
    craft: Craft,
    /// Selected metal tier for blacksmithy (`None` = Iron).
    material: Option<MetalTier>,
    /// The category shown.
    category: usize,
    /// What the notice area says.
    notice: Option<Words>,
}

/// A craft under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Job {
    session: SessionId,
    tool: Serial,
    craft: Craft,
    material: Option<MetalTier>,
    category: usize,
    index: usize,
    done_at: u64,
}

/// The shard's craft menus, the crafts under way and what each crafter made last.
#[derive(Debug, Default)]
pub(crate) struct Crafting {
    menus: BTreeMap<SessionId, Menu>,
    jobs: BTreeMap<Serial, Job>,
    /// The last item each crafter made or tried with each craft, as category and index, for
    /// make last.
    last: BTreeMap<(Serial, Craft), (usize, usize)>,
    /// The metal tier each smith selected (`None` = Iron).
    selected_material: BTreeMap<Serial, Option<MetalTier>>,
}

impl Crafting {
    /// Forgets `session`'s menu, when it leaves.
    pub(crate) fn forget(&mut self, session: SessionId) {
        self.menus.remove(&session);
    }

    /// `own` drops the craft it has under way, and its menu.
    pub(crate) fn stop(&mut self, own: Serial) {
        if let Some(job) = self.jobs.remove(&own) {
            self.menus.remove(&job.session);
        }
    }

    /// Whether nothing is open or under way.
    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.menus.is_empty() && self.jobs.is_empty()
    }

    fn due(&mut self, tick: u64) -> Vec<(Serial, Job)> {
        let due: Vec<Serial> = self
            .jobs
            .iter()
            .filter(|(_, job)| job.done_at <= tick)
            .map(|(&own, _)| own)
            .collect();
        due.into_iter()
            .filter_map(|own| self.jobs.remove(&own).map(|job| (own, job)))
            .collect()
    }
}

/// `text` in the menu's white.
fn white(text: &str) -> String {
    format!("<BASEFONT COLOR=#FFFFFF>{text}</BASEFONT>")
}

/// What `recipe` of `craft` uses up, with `material` picked.
fn supply_of(craft: Craft, material: Option<MetalTier>, recipe: &Recipe) -> Supply {
    let supply = recipe.supply.unwrap_or(craft.system().supply);
    if craft == Craft::Blacksmithy {
        Supply {
            item_type: blacksmithy::resource_for(material),
            ..supply
        }
    } else {
        supply
    }
}

/// The craft menu's layout (ModernUO `CraftGump`, without the parts plain resources do not use)
/// and its texts.
fn menu_layout(menu: &Menu) -> (String, Vec<String>) {
    let mut layout = String::new();
    let mut texts = Vec::new();
    let mut put = |part: String| {
        layout.push_str("{ ");
        layout.push_str(&part);
        layout.push_str(" }");
    };
    let label = |x: u32, y: u32, w: u32, h: u32, cliloc: u32| {
        format!("xmfhtmlgumpcolor {x} {y} {w} {h} {cliloc} 0 0 {LABEL_COLOR}")
    };
    let mut words = |x: u32, y: u32, w: u32, h: u32, words: Words| match words {
        Words::Cliloc(cliloc) => label(x, y, w, h, cliloc),
        Words::Text(text) => {
            texts.push(white(text));
            format!("htmlgump {x} {y} {w} {h} {} 0 0", texts.len() - 1)
        }
    };
    let reply = |x: u32, y: u32, up: u32, down: u32, id: u32| {
        format!("button {x} {y} {up} {down} 1 0 {id}")
    };
    put("page 0".to_string());
    put("resizepic 0 0 5054 530 437".to_string());
    for (x, y, w, h) in [
        (10, 10, 510, 22),
        (10, 292, 150, 45),
        (165, 292, 355, 45),
        (10, 342, 510, 85),
        (10, 37, 200, 250),
        (215, 37, 305, 250),
    ] {
        put(format!("gumppictiled {x} {y} {w} {h} 2624"));
    }
    put("checkertrans 10 10 510 417".to_string());
    let system = menu.craft.system();
    put(label(10, 12, 510, 20, system.title));
    put(label(10, 37, 200, 22, 1_044_010)); // CATEGORIES
    put(label(215, 37, 305, 22, 1_044_011)); // SELECTIONS
    put(label(10, 302, 150, 25, 1_044_012)); // NOTICES
    put(reply(15, 402, 4017, 4019, 0));
    put(label(50, 405, 150, 18, 1_011_441)); // EXIT
    if menu.craft == Craft::Blacksmithy {
        put(reply(15, 362, 4005, 4007, button(6, 0)));
        let metal = blacksmithy::material_label(menu.material);
        put(words(50, 365, 200, 18, Words::Text(metal)));
    }
    put(reply(270, 402, 4005, 4007, button(6, 2)));
    put(label(305, 405, 150, 18, 1_044_013)); // MAKE LAST
    if let Some(notice) = menu.notice {
        put(words(170, 295, 350, 40, notice));
    }
    for (i, category) in (0_u32..).zip(system.menu) {
        put(reply(15, 80 + i * 20, 4005, 4007, button(0, i)));
        put(words(50, 83 + i * 20, 150, 18, category.label));
    }
    let shown = system
        .menu
        .get(menu.category)
        .map_or(&[][..], |c| c.recipes);
    for (i, recipe) in (0_u32..).zip(shown) {
        put(reply(220, 60 + i * 20, 4005, 4007, button(1, i)));
        put(words(255, 63 + i * 20, 220, 18, recipe.label));
    }
    (layout, texts)
}

/// Where a resource pile of the crafter lies: the pile, its units and the container it is in.
type Pile = (Serial, u16, Serial);

impl ShardState {
    /// Whether `own` carries `tool` and it is still a tool of `craft`.
    fn carries_tool(&self, own: Serial, tool: Serial, craft: Craft) -> bool {
        matches!(self.world.item_root(tool), Ok(ItemRoot::Worn { mobile, .. }) if mobile == own)
            && self
                .world
                .item_graphic(tool)
                .is_ok_and(|graphic| Craft::of_tool(graphic) == Some(craft))
    }

    /// Double-click on a craft tool: opens its craft's menu when the player carries it (and,
    /// for a smith, stands by an anvil and a forge).
    pub(crate) async fn use_craft_tool(
        &mut self,
        session: SessionId,
        own: Serial,
        tool: Serial,
        craft: Craft,
    ) {
        if !self.carries_tool(own, tool, craft) {
            self.tell(session, TOOL_NOT_ON_YOU).await;
            return;
        }
        if self.crafting.jobs.contains_key(&own) {
            self.tell(session, BUSY).await;
            return;
        }
        if craft.system().at_anvil && !self.near_anvil_and_forge(own) {
            self.tell(session, blacksmithy::NOT_NEAR).await;
            return;
        }
        let category = self
            .crafting
            .last
            .get(&(own, craft))
            .map_or(0, |&(category, _)| category);
        let material = if craft == Craft::Blacksmithy {
            self.crafting.selected_material.get(&own).copied().flatten()
        } else {
            None
        };
        self.crafting.menus.insert(
            session,
            Menu {
                own,
                tool,
                craft,
                material,
                category,
                notice: None,
            },
        );
        self.send_craft_menu(session).await;
    }

    async fn send_craft_menu(&self, session: SessionId) {
        let Some(menu) = self.crafting.menus.get(&session) else {
            return;
        };
        let (layout, texts) = menu_layout(menu);
        self.send_packet(
            session,
            ServerPacket::CompressedGump {
                serial: menu.own,
                gump_id: CRAFT_GUMP,
                x: MENU_AT.0,
                y: MENU_AT.1,
                layout,
                texts,
            },
        )
        .await;
    }

    /// `0xB1` for the craft menu: the button `session`'s player pressed. An answer to a menu
    /// the player does not have open is ignored.
    pub(crate) async fn answer_craft_menu(
        &mut self,
        session: SessionId,
        serial: Serial,
        button: u32,
    ) {
        let Some(menu) = self.crafting.menus.get(&session).copied() else {
            debug!(
                ?session,
                button, "answer to a craft menu that is not open ignored"
            );
            return;
        };
        if serial != menu.own || self.crafting.jobs.contains_key(&menu.own) {
            return;
        }
        match pressed(button) {
            Pressed::Close | Pressed::Other => {
                self.crafting.menus.remove(&session);
            }
            Pressed::Category(category) if category < menu.craft.system().menu.len() => {
                if let Some(menu) = self.crafting.menus.get_mut(&session) {
                    menu.category = category;
                    menu.notice = None;
                }
                self.send_craft_menu(session).await;
            }
            Pressed::Category(_) => {}
            Pressed::CycleMaterial if menu.craft == Craft::Blacksmithy => {
                let next = blacksmithy::next_material(menu.material);
                self.crafting.selected_material.insert(menu.own, next);
                if let Some(menu) = self.crafting.menus.get_mut(&session) {
                    menu.material = next;
                    menu.notice = None;
                }
                self.send_craft_menu(session).await;
            }
            Pressed::CycleMaterial => {}
            Pressed::Make(index) => self.start_craft(session, menu.category, index).await,
            Pressed::MakeLast => match self.crafting.last.get(&(menu.own, menu.craft)).copied() {
                Some((category, index)) => self.start_craft(session, category, index).await,
                None => self.renotice(session, Words::Cliloc(NOTHING_YET)).await,
            },
        }
    }

    async fn renotice(&mut self, session: SessionId, notice: Words) {
        if let Some(menu) = self.crafting.menus.get_mut(&session) {
            menu.notice = Some(notice);
        }
        self.send_craft_menu(session).await;
    }

    /// `own`'s effective value in `skill`, in tenths (RFC-0046).
    pub(crate) fn skill_base(&self, own: Serial, skill: u16) -> u16 {
        gains::effective(&self.config.content.skills, &self.world, own, skill)
    }

    /// Why `own` cannot try the recipe of `craft` with `material` now, as a notice, or `None`
    /// when it can.
    fn cannot_craft(
        &self,
        own: Serial,
        craft: Craft,
        material: Option<MetalTier>,
        recipe: &Recipe,
    ) -> Option<Words> {
        let system = craft.system();
        let (min, _) = if craft == Craft::Blacksmithy {
            blacksmithy::skill_range_for(material, recipe)
        } else {
            (recipe.min, recipe.max)
        };
        if i32::from(self.skill_base(own, system.skill)) < i32::from(min) {
            return Some(Words::Cliloc(NO_SKILL));
        }
        let supply = supply_of(craft, material, recipe);
        let units: u32 = self
            .resource_piles(own, supply.item_type)
            .iter()
            .map(|p| u32::from(p.1))
            .sum();
        if units < u32::from(recipe.units) {
            return Some(supply.short);
        }
        if system.at_anvil && !self.near_anvil_and_forge(own) {
            return Some(Words::Cliloc(blacksmithy::NOT_NEAR_CLILOC));
        }
        None
    }

    async fn start_craft(&mut self, session: SessionId, category: usize, index: usize) {
        let Some(menu) = self.crafting.menus.get(&session).copied() else {
            return;
        };
        let craft = menu.craft;
        let Some(recipe) = craft
            .system()
            .menu
            .get(category)
            .and_then(|c| c.recipes.get(index))
        else {
            return;
        };
        if self.world.dead(menu.own).is_some() {
            return;
        }
        if !self.carries_tool(menu.own, menu.tool, craft) {
            self.crafting.menus.remove(&session);
            self.tell(session, TOOL_NOT_ON_YOU).await;
            return;
        }
        if let Some(notice) = self.cannot_craft(menu.own, craft, menu.material, recipe) {
            self.renotice(session, notice).await;
            return;
        }
        self.crafting
            .last
            .insert((menu.own, craft), (category, index));
        self.crafting.jobs.insert(
            menu.own,
            Job {
                session,
                tool: menu.tool,
                craft,
                material: menu.material,
                category,
                index,
                done_at: self.tick + CRAFT_DELAY_TICKS,
            },
        );
        if let Ok(me) = self.world.mobile_snapshot(menu.own) {
            self.play_sound(&me, craft.system().sound).await;
        }
    }

    /// Every pile of `resource` `own` has in its backpack, at any depth, in the order the world
    /// lists them.
    pub(crate) fn resource_piles(&self, own: Serial, resource: &str) -> Vec<Pile> {
        let Some(pack) = self.worn_backpack(own) else {
            return Vec::new();
        };
        let mut piles = Vec::new();
        let mut open = vec![(pack, 0)];
        while let Some((at, depth)) = open.pop() {
            if depth > MAX_DEPTH {
                continue;
            }
            for item in self.world.items_in_container(at).unwrap_or_default() {
                if let Ok(stack) = self.world.item_stack(item)
                    && stack.item_type.as_deref() == Some(resource)
                {
                    piles.push((item, stack.amount.max(1), at));
                }
                open.push((item, depth + 1));
            }
        }
        piles
    }

    /// Ends the crafts whose time has come and shows each crafter its menu again.
    pub(crate) async fn run_crafts(&mut self) {
        let tick = self.tick;
        for (own, job) in self.crafting.due(tick) {
            let Some(notice) = self.finish_craft(own, job).await else {
                self.crafting.menus.remove(&job.session);
                continue;
            };
            if self.serial_to_session.get(&own) == Some(&job.session) {
                self.renotice(job.session, notice).await;
            }
        }
    }

    /// Rolls a craft that is done and applies it. `None` when the player died or lost its tool.
    async fn finish_craft(&mut self, own: Serial, job: Job) -> Option<Words> {
        let system = job.craft.system();
        let recipe = system.menu.get(job.category)?.recipes.get(job.index)?;
        if self.world.dead(own).is_some() || !self.carries_tool(own, job.tool, job.craft) {
            return None;
        }
        if let Some(notice) = self.cannot_craft(own, job.craft, job.material, recipe) {
            return Some(notice);
        }
        let pack = self.worn_backpack(own)?;
        let (min, max) = if job.craft == Craft::Blacksmithy {
            blacksmithy::skill_range_for(job.material, recipe)
        } else {
            (recipe.min, recipe.max)
        };
        let supply = supply_of(job.craft, job.material, recipe);
        let made_type = if job.craft == Craft::Blacksmithy {
            blacksmithy::crafted_type_for(job.material, recipe.item_type)
        } else {
            recipe.item_type.to_string()
        };
        let base = self.skill_base(own, system.skill);
        let chance = craft_chance_range(base, min, max, system.half_at_min);
        let seed = mix(u64::from(own.raw()) ^ mix(self.tick ^ CRAFT_SALT));
        let success = mix(seed) % ODDS < chance;
        let overflow = if success {
            let after = weight::contents_weight(&self.world, pack)
                .saturating_sub(u32::from(recipe.units) * supply.unit_weight)
                + u32::from(recipe.weight);
            if !self.ensure_builtin_type(&made_type) {
                warn!(
                    item_type = %made_type,
                    "a craft's item type could not be defined"
                );
                return None;
            }
            after > weight::BACKPACK_MAX_WEIGHT
        } else {
            false
        };
        self.use_skill(
            own,
            system.skill,
            gains::Difficulty::Direct { chance, success },
        )
        .await;
        let lose = if success {
            recipe.units
        } else {
            (recipe.units / 2).max(1)
        };
        let piles = self.resource_piles(own, supply.item_type);
        let mut used = Vec::new();
        let mut left = lose;
        for &(pile, amount, _) in &piles {
            if left == 0 {
                break;
            }
            let take = amount.min(left);
            used.push(UnitsTaken { pile, amount: take });
            left -= take;
        }
        let touched: Vec<(Serial, Serial)> = piles
            .iter()
            .filter(|p| used.iter().any(|u| u.pile == p.0))
            .map(|&(pile, _, container)| (pile, container))
            .collect();
        if success && overflow {
            let Ok(me) = self.world.mobile_snapshot(own) else {
                return None;
            };
            if let Err(err) = self.apply_command(GameCommand::Economy(EconomyCmd::Craft {
                mobile: own,
                used,
                made: None,
            })) {
                warn!(%own, ?err, "an overflowing craft failed to consume materials");
                return None;
            }
            let ground_item = match self.apply_command(GameCommand::SpawnItem {
                item_type: made_type,
                facet: me.facet,
                at: me.pos,
                amount: 1,
                hue: None,
            }) {
                Ok(Some(item)) => item,
                Ok(None) => return None,
                Err(err) => {
                    warn!(%own, ?err, "an overflowing craft failed to drop at feet");
                    return None;
                }
            };
            self.show_units_used(&touched).await;
            self.announce_item(ground_item).await;
            if let Some(&session) = self.serial_to_session.get(&own) {
                self.send_status(session, own, own).await;
                self.tell(session, PLACED_AT_FEET).await;
            }
            return Some(Words::Text(PLACED_AT_FEET));
        }
        let spot = Serial::new(own.raw() ^ (self.tick as u32));
        let at = containers::gump_of(containers::BACKPACK)
            .map_or(Point3D::new(44, 65, 0), |gump| gump.default_spot(spot));
        // Draughts pile up; what the other crafts make does not stack.
        let joins = (success && job.craft == Craft::Alchemy)
            .then(|| self.look_of(&made_type))
            .flatten()
            .and_then(|(graphic, hue, _)| {
                self.stack_to_join_hue(pack, &made_type, graphic, hue, 1)
            });
        let made = success.then_some(ItemMade {
            item_type: made_type,
            amount: 1,
            into: pack,
            joins,
            at,
        });
        let crafted = match self.apply_command(GameCommand::Economy(EconomyCmd::Craft {
            mobile: own,
            used,
            made,
        })) {
            Ok(crafted) => crafted,
            Err(err) => {
                warn!(%own, ?err, "a craft failed to apply");
                return None;
            }
        };
        self.show_units_used(&touched).await;
        if let Some(item) = crafted {
            self.show_in_container(pack, item).await;
        }
        if let Some(&session) = self.serial_to_session.get(&own) {
            self.send_status(session, own, own).await;
        }
        Some(Words::Cliloc(if success { CREATED } else { FAILED_LOST }))
    }
}

impl ShardState {
    /// Shows whoever has each `(pile, container)`'s container open what a craft left of the
    /// pile: the units left, or that it is gone.
    pub(crate) async fn show_units_used(&mut self, piles: &[(Serial, Serial)]) {
        for &(pile, container) in piles {
            if self.world.contains(pile) {
                self.show_in_container(container, pile).await;
                continue;
            }
            let viewers: Vec<SessionId> = self
                .sessions
                .iter()
                .filter(|(_, s)| s.open_containers.contains(&container))
                .map(|(&s, _)| s)
                .collect();
            for viewer in viewers {
                self.send_packet(viewer, ServerPacket::RemoveEntity { serial: pile })
                    .await;
            }
        }
    }
}

/// The chance, out of [`ODDS`], that skill `base` makes `recipe`: a half at its lowest skill
/// when `half_at_min`, else none, growing to sure at its highest, and none below
/// (ModernUO `CraftItem.GetSuccessChance`).
#[cfg(test)]
fn craft_chance(base: u16, recipe: &Recipe, half_at_min: bool) -> u64 {
    craft_chance_range(base, recipe.min, recipe.max, half_at_min)
}

fn craft_chance_range(base: u16, min: i16, max: i16, half_at_min: bool) -> u64 {
    let (base, min, max) = (i64::from(base), i64::from(min), i64::from(max));
    if base < min {
        return 0;
    }
    if base >= max {
        return ODDS;
    }
    let at_min = if half_at_min { ODDS / 2 } else { 0 };
    let grown = (ODDS - at_min) * u64::try_from(base - min).unwrap_or(0)
        / u64::try_from(max - min).unwrap_or(1);
    at_min + grown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_name_what_they_ask() {
        assert_eq!(pressed(0), Pressed::Close);
        assert_eq!(pressed(button(0, 3)), Pressed::Category(3));
        assert_eq!(pressed(button(1, 0)), Pressed::Make(0));
        assert_eq!(pressed(button(1, 8)), Pressed::Make(8));
        assert_eq!(pressed(button(6, 2)), Pressed::MakeLast);
        assert_eq!(pressed(button(2, 1)), Pressed::Other);
    }

    #[test]
    fn the_chance_is_a_half_at_the_lowest_skill_and_sure_at_the_highest() {
        let stool = CARPENTRY_MENU[1].recipes[1];
        assert_eq!(stool.item_type, "Stool");
        assert_eq!(craft_chance(109, &stool, true), 0);
        assert_eq!(craft_chance(110, &stool, true), ODDS / 2);
        assert_eq!(craft_chance(235, &stool, true), ODDS * 3 / 4);
        assert_eq!(craft_chance(360, &stool, true), ODDS);
        // A smith's chance starts at none, and a negative lowest skill lets a novice try.
        let buckler = recipe("Buckler", "buckler", 1, 1, 1, (-250, 250), 10);
        assert_eq!(craft_chance(0, &buckler, false), ODDS / 2);
        assert_eq!(craft_chance(250, &buckler, false), ODDS);
    }

    #[test]
    fn every_category_fits_one_page_and_every_item_is_a_type() {
        for category in Craft::ALL.iter().flat_map(|craft| craft.system().menu) {
            assert!(category.recipes.len() <= 10);
            for r in category.recipes {
                assert!(r.min < r.max && r.units > 0, "{}", r.item_type);
                let made = builtin_type(r.item_type).or_else(|| alchemy::builtin_type(r.item_type));
                assert_eq!(made.map(|t| t.graphic), Some(r.graphic));
            }
        }
        assert!(is_carpentry_tool(0x1034) && is_carpentry_tool(0x10E7));
        assert!(!is_carpentry_tool(0x0F44));
        assert_eq!(builtin_type("Saw").map(|t| t.graphic), Some(0x1034));
    }

    #[test]
    fn the_menu_lists_the_categories_and_the_items_of_the_one_shown() {
        let menu = Menu {
            own: Serial::new(1),
            tool: Serial::new(0x4000_0001),
            craft: Craft::Carpentry,
            material: None,
            category: 1,
            notice: Some(Words::Text(PACK_TOO_HEAVY)),
        };
        let (layout, texts) = menu_layout(&menu);
        assert!(layout.starts_with("{ page 0 }{ resizepic 0 0 5054 530 437 }"));
        assert!(layout.contains("{ xmfhtmlgumpcolor 50 83 150 18 1044294 0 0 32767 }"));
        assert!(
            layout.contains("{ button 220 80 4005 4007 1 0 9 }"),
            "the stool, second"
        );
        assert!(layout.contains("{ xmfhtmlgumpcolor 255 83 220 18 1022602 0 0 32767 }"));
        assert!(layout.contains("{ htmlgump 170 295 350 40 0 0 0 }"));
        assert_eq!(texts.len(), 1);
    }

    /// `data/recipes.toml` says what the tables of the three crafts say, entry by entry (RFC-0055
    /// step 5c). It goes with them.
    #[test]
    fn the_file_says_what_the_tables_say() {
        use crate::recipes::{self, Draught};
        let words = |it: Words| match it {
            Words::Cliloc(cliloc) => recipes::Words::Cliloc(cliloc),
            Words::Text(text) => recipes::Words::Text(text.into()),
        };
        let supply = |it: Supply| recipes::Supply {
            item_type: it.item_type.to_string(),
            unit_weight: it.unit_weight,
            short: words(it.short),
        };
        let mut compared = 0;
        for craft in Craft::ALL {
            let (new, old) = (
                crate::Content::test_embedded().recipes.of(craft),
                craft.system(),
            );
            assert_eq!(
                (new.skill, new.title, new.sound),
                (old.skill, old.title, old.sound)
            );
            assert_eq!(new.menu.len(), old.menu.len());
            for (new, old) in new.menu.iter().zip(old.menu) {
                assert_eq!(new.label, words(old.label));
                assert_eq!(new.recipes.len(), old.recipes.len());
                for (new, old) in new.recipes.iter().zip(old.recipes) {
                    let draught = alchemy::alchemy_of(old.item_type).map(|kind| {
                        let old = alchemy::recipe_for(kind);
                        match kind {
                            alchemy::AlchemyKind::MagicWater => {
                                assert_eq!(old.protection_ticks, 0);
                                Draught::RestoresSoul(old.soul_power_gain)
                            }
                            alchemy::AlchemyKind::MiasmaAntidote => {
                                assert_eq!(old.soul_power_gain, 0);
                                Draught::ShieldsFromMiasma(old.protection_ticks)
                            }
                        }
                    });
                    let item = builtin_type(old.item_type)
                        .or_else(|| alchemy::builtin_type(old.item_type));
                    let expected = recipes::Recipe {
                        item: item.expect("a type"),
                        label: words(old.label),
                        min: old.min,
                        max: old.max,
                        supply: supply(old.supply.unwrap_or(craft.system().supply)),
                        units: old.units,
                        draught,
                    };
                    assert_eq!(*new, expected);
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 20 + 48 + 2);
    }
}
