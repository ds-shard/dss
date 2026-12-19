//! Crafting (basic parity front 15, RFC-0028 §3): carpentry from logs with the classic craft
//! menu.
//!
//! Double-clicking a carpentry tool the player carries opens the craft gump (`0xDD`): the
//! categories on the left, the items of the one picked on the right, notices at the bottom.
//! Picking an item checks that the player has the skill and the logs, plays the saw and, after
//! [`CRAFT_DELAY_TICKS`], rolls the craft: the chance is a half at the item's lowest skill and
//! grows to sure at its highest (ModernUO's `GetChanceAtMin` of 0.5 for carpentry). A success
//! uses up the logs and puts the item in the backpack; a failure loses half of them. Either goes
//! through one logged `GameCommand::Craft`, and the menu opens again with what happened.
//!
//! Like the other planners, the menus and the work under way are the shard's, never saved or
//! logged; a replay re-runs each `Craft` as logged. Rolls hash the crafter and the tick.
//!
//! The menu and the recipes are ModernUO's (`CraftGump.cs`, `DefCarpentry.cs`) before Age of
//! Shadows, the items that need nothing but logs, in plain wood and normal quality.

use std::collections::BTreeMap;

use tracing::{debug, warn};
use uo_ecsr::{GameCommand, ItemMade, ItemRoot, UnitsTaken};
use uo_net::SessionId;
use uo_protocol::ServerPacket;
use uo_types::{Point3D, Serial};

use crate::creatures::mix;
use crate::gains::{self, ODDS};
use crate::items::ItemType;
use crate::{ShardState, containers, weight};

/// Zero-based id of Carpentry.
pub(crate) const CARPENTRY: u8 = 11;
/// Ticks one craft takes: ModernUO's carpentry delay of 1.25 s at 20 ticks a second.
pub(crate) const CRAFT_DELAY_TICKS: u64 = 25;
/// The saw's sound (ModernUO `DefCarpentry.PlayCraftEffect`).
pub(crate) const SAW_SOUND: u16 = 0x23D;
/// Gump id of the craft menu, the same on every open so an answer can be told apart.
pub(crate) const CRAFT_GUMP: u32 = 0x4E54_4346;
/// Item type of the logs carpentry uses.
const LOG: &str = "Log";
/// Weight of one log, in stones (the built-in `Log` type).
const LOG_WEIGHT: u32 = 2;
/// Salt that keeps craft rolls apart from the other rolls of the same tick.
const CRAFT_SALT: u64 = 0xC4A7_0000_0000_0001;
/// How deep into bags inside the backpack logs are looked for.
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
/// Cliloc "You do not have sufficient wood to make that."
const NO_WOOD: u32 = 1_044_351;
/// Cliloc "You haven't made anything yet."
const NOTHING_YET: u32 = 1_044_165;
/// What the player hears when the tool is not on it.
const TOOL_NOT_ON_YOU: &str = "The tool must be on your person to use.";
/// What the player hears when it is already crafting.
const BUSY: &str = "You must wait to perform another action.";
/// What the notice says when the item would not fit the backpack's weight.
const PACK_TOO_HEAVY: &str = "Your backpack is too full to hold that.";

/// One item carpentry makes: what it is, the skill it needs and the logs it uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Recipe {
    /// Item type it makes, built in unless the configuration defines it.
    pub item_type: &'static str,
    /// Name of the built-in type.
    pub name: &'static str,
    /// Cliloc of its name in the menu.
    pub cliloc: u32,
    /// Graphic of the built-in type.
    pub graphic: u16,
    /// Weight of the built-in type, in stones.
    pub weight: u16,
    /// Lowest Carpentry, in tenths, that may try it (a half chance there).
    pub min: u16,
    /// Carpentry, in tenths, from which it never fails.
    pub max: u16,
    /// Logs it uses up.
    pub logs: u16,
}

/// A category of the menu: its cliloc and its items, ten at most so one page shows them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Category {
    /// Cliloc of its name.
    pub cliloc: u32,
    /// Its items.
    pub recipes: &'static [Recipe],
}

const fn recipe(
    item_type: &'static str,
    name: &'static str,
    cliloc: u32,
    graphic: u16,
    weight: u16,
    (min, max): (u16, u16),
    logs: u16,
) -> Recipe {
    Recipe {
        item_type,
        name,
        cliloc,
        graphic,
        weight,
        min,
        max,
        logs,
    }
}

/// Cliloc of the menu's title, "CARPENTRY MENU".
const CARPENTRY_TITLE: u32 = 1_044_004;

/// The carpentry menu (ModernUO `DefCarpentry.InitCraftList` before Age of Shadows, items made
/// of logs alone).
pub(crate) const CARPENTRY_MENU: [Category; 4] = [
    Category {
        cliloc: 1_044_294, // Other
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
        cliloc: 1_044_291, // Furniture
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
        cliloc: 1_044_292, // Containers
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
        cliloc: 1_044_295, // Staves and Shields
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

/// The built-in item types of crafting: the saw and what carpentry makes, defined when the
/// shard first needs them and the configuration does not define them.
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    let (name, graphic, weight) = if item_type == "Saw" {
        ("saw", 0x1034, 2)
    } else {
        let r = CARPENTRY_MENU
            .iter()
            .flat_map(|c| c.recipes)
            .find(|r| r.item_type == item_type)?;
        (r.name, r.graphic, r.weight)
    };
    Some(ItemType {
        item_type: item_type.to_string(),
        name: name.to_string(),
        graphic,
        hue: 0,
        weight,
    })
}

/// Button id of the `index`th entry of a kind (ModernUO `CraftGump.GetButtonID`): kind 0 a
/// category, 1 an item to make, 6 the menu's own buttons.
const fn button(kind: u32, index: u32) -> u32 {
    1 + kind + index * 7
}

/// What a button of the menu asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pressed {
    /// Exit, or the gump was closed.
    Close,
    /// Show this category.
    Category(usize),
    /// Make this item of the category shown.
    Make(usize),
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
        (6, 2) => Pressed::MakeLast,
        _ => Pressed::Other,
    }
}

/// What the notice area of the menu says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Notice {
    /// A cliloc the client looks up.
    Cliloc(u32),
    /// The shard's own words.
    Text(&'static str),
}

/// A craft menu a player has open, or will see again when its craft is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Menu {
    /// The player's mobile.
    own: Serial,
    /// The tool that opened it.
    tool: Serial,
    /// The category shown.
    category: usize,
    /// What the notice area says.
    notice: Option<Notice>,
}

/// A craft under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Job {
    session: SessionId,
    tool: Serial,
    category: usize,
    index: usize,
    done_at: u64,
}

/// The shard's craft menus, the crafts under way and what each crafter made last.
#[derive(Debug, Default)]
pub(crate) struct Crafting {
    menus: BTreeMap<SessionId, Menu>,
    jobs: BTreeMap<Serial, Job>,
    /// The last item each crafter made or tried, as category and index, for make last.
    last: BTreeMap<Serial, (usize, usize)>,
}

impl Crafting {
    /// Forgets `session`'s menu, when it leaves.
    pub(crate) fn forget(&mut self, session: SessionId) {
        self.menus.remove(&session);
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

/// The craft menu's layout (ModernUO `CraftGump`, without the parts carpentry in plain wood
/// does not use) and its texts.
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
    put(label(10, 12, 510, 20, CARPENTRY_TITLE));
    put(label(10, 37, 200, 22, 1_044_010)); // CATEGORIES
    put(label(215, 37, 305, 22, 1_044_011)); // SELECTIONS
    put(label(10, 302, 150, 25, 1_044_012)); // NOTICES
    put(reply(15, 402, 4017, 4019, 0));
    put(label(50, 405, 150, 18, 1_011_441)); // EXIT
    put(reply(270, 402, 4005, 4007, button(6, 2)));
    put(label(305, 405, 150, 18, 1_044_013)); // MAKE LAST
    match menu.notice {
        Some(Notice::Cliloc(cliloc)) => put(label(170, 295, 350, 40, cliloc)),
        Some(Notice::Text(text)) => {
            put(format!("htmlgump 170 295 350 40 {} 0 0", texts.len()));
            texts.push(format!("<BASEFONT COLOR=#FFFFFF>{text}</BASEFONT>"));
        }
        None => {}
    }
    for (i, category) in (0_u32..).zip(&CARPENTRY_MENU) {
        put(reply(15, 80 + i * 20, 4005, 4007, button(0, i)));
        put(label(50, 83 + i * 20, 150, 18, category.cliloc));
    }
    let shown = CARPENTRY_MENU
        .get(menu.category)
        .map_or(&[][..], |c| c.recipes);
    for (i, recipe) in (0_u32..).zip(shown) {
        put(reply(220, 60 + i * 20, 4005, 4007, button(1, i)));
        put(label(255, 63 + i * 20, 220, 18, recipe.cliloc));
    }
    (layout, texts)
}

/// Where a log pile of the crafter lies: the pile, its units and the container it is in.
type Pile = (Serial, u16, Serial);

impl ShardState {
    /// Whether `own` carries `tool` and it is still a carpentry tool.
    fn carries_tool(&self, own: Serial, tool: Serial) -> bool {
        matches!(self.world.item_root(tool), Ok(ItemRoot::Worn { mobile, .. }) if mobile == own)
            && self.world.item_graphic(tool).is_ok_and(is_carpentry_tool)
    }

    /// Double-click on a carpentry tool: opens the craft menu when the player carries it.
    pub(crate) async fn use_carpentry_tool(
        &mut self,
        session: SessionId,
        own: Serial,
        tool: Serial,
    ) {
        if !self.carries_tool(own, tool) {
            self.tell(session, TOOL_NOT_ON_YOU).await;
            return;
        }
        if self.crafting.jobs.contains_key(&own) {
            self.tell(session, BUSY).await;
            return;
        }
        let category = self
            .crafting
            .last
            .get(&own)
            .map_or(0, |&(category, _)| category);
        self.crafting.menus.insert(
            session,
            Menu {
                own,
                tool,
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
            Pressed::Category(category) if category < CARPENTRY_MENU.len() => {
                if let Some(menu) = self.crafting.menus.get_mut(&session) {
                    menu.category = category;
                    menu.notice = None;
                }
                self.send_craft_menu(session).await;
            }
            Pressed::Category(_) => {}
            Pressed::Make(index) => self.start_craft(session, menu.category, index).await,
            Pressed::MakeLast => match self.crafting.last.get(&menu.own).copied() {
                Some((category, index)) => self.start_craft(session, category, index).await,
                None => self.renotice(session, Notice::Cliloc(NOTHING_YET)).await,
            },
        }
    }

    async fn renotice(&mut self, session: SessionId, notice: Notice) {
        if let Some(menu) = self.crafting.menus.get_mut(&session) {
            menu.notice = Some(notice);
        }
        self.send_craft_menu(session).await;
    }

    /// Why `own` cannot try the recipe now, as a notice, or `None` when it can.
    fn cannot_craft(&self, own: Serial, recipe: &Recipe) -> Option<Notice> {
        let base = self
            .world
            .skills_of(own)
            .ok()
            .and_then(|skills| skills.get(CARPENTRY))
            .map_or(0, |value| value.base);
        if base < recipe.min {
            return Some(Notice::Cliloc(NO_SKILL));
        }
        let logs: u32 = self.log_piles(own).iter().map(|p| u32::from(p.1)).sum();
        if logs < u32::from(recipe.logs) {
            return Some(Notice::Cliloc(NO_WOOD));
        }
        None
    }

    async fn start_craft(&mut self, session: SessionId, category: usize, index: usize) {
        let Some(menu) = self.crafting.menus.get(&session).copied() else {
            return;
        };
        let Some(recipe) = CARPENTRY_MENU
            .get(category)
            .and_then(|c| c.recipes.get(index))
        else {
            return;
        };
        if self.world.dead(menu.own).is_some() {
            return;
        }
        if !self.carries_tool(menu.own, menu.tool) {
            self.crafting.menus.remove(&session);
            self.tell(session, TOOL_NOT_ON_YOU).await;
            return;
        }
        if let Some(notice) = self.cannot_craft(menu.own, recipe) {
            self.renotice(session, notice).await;
            return;
        }
        self.crafting.last.insert(menu.own, (category, index));
        self.crafting.jobs.insert(
            menu.own,
            Job {
                session,
                tool: menu.tool,
                category,
                index,
                done_at: self.tick + CRAFT_DELAY_TICKS,
            },
        );
        if let Ok(me) = self.world.mobile_snapshot(menu.own) {
            self.play_sound(&me, SAW_SOUND).await;
        }
    }

    /// Every log pile `own` has in its backpack, at any depth, in the order the world lists
    /// them.
    fn log_piles(&self, own: Serial) -> Vec<Pile> {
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
                    && stack.item_type.as_deref() == Some(LOG)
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
    async fn finish_craft(&mut self, own: Serial, job: Job) -> Option<Notice> {
        let recipe = CARPENTRY_MENU.get(job.category)?.recipes.get(job.index)?;
        if self.world.dead(own).is_some() || !self.carries_tool(own, job.tool) {
            return None;
        }
        if let Some(notice) = self.cannot_craft(own, recipe) {
            return Some(notice);
        }
        let pack = self.worn_backpack(own)?;
        let base = self
            .world
            .skills_of(own)
            .ok()
            .and_then(|skills| skills.get(CARPENTRY))
            .map_or(0, |value| value.base);
        let chance = craft_chance(base, recipe);
        let seed = mix(u64::from(own.raw()) ^ mix(self.tick ^ CRAFT_SALT));
        let success = mix(seed) % ODDS < chance;
        if success {
            let after = weight::contents_weight(&self.world, pack)
                .saturating_sub(u32::from(recipe.logs) * LOG_WEIGHT)
                + u32::from(recipe.weight);
            if after > weight::BACKPACK_MAX_WEIGHT {
                return Some(Notice::Text(PACK_TOO_HEAVY));
            }
            if !self.ensure_builtin_type(recipe.item_type) {
                warn!(
                    item_type = recipe.item_type,
                    "a craft's item type could not be defined"
                );
                return None;
            }
        }
        self.use_skill(
            own,
            CARPENTRY,
            gains::Difficulty::Direct { chance, success },
        )
        .await;
        let lose = if success {
            recipe.logs
        } else {
            (recipe.logs / 2).max(1)
        };
        let piles = self.log_piles(own);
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
        let spot = Serial::new(own.raw() ^ (self.tick as u32));
        let at = containers::gump_of(containers::BACKPACK)
            .map_or(Point3D::new(44, 65, 0), |gump| gump.default_spot(spot));
        let made = success.then(|| ItemMade {
            item_type: recipe.item_type.to_string(),
            amount: 1,
            into: pack,
            joins: None,
            at,
        });
        let crafted = match self.apply_command(GameCommand::Craft {
            mobile: own,
            used: used.clone(),
            made,
        }) {
            Ok(crafted) => crafted,
            Err(err) => {
                warn!(%own, ?err, "a craft failed to apply");
                return None;
            }
        };
        let touched: Vec<(Serial, Serial)> = piles
            .iter()
            .filter(|p| used.iter().any(|u| u.pile == p.0))
            .map(|&(pile, _, container)| (pile, container))
            .collect();
        self.show_units_used(&touched).await;
        if let Some(item) = crafted {
            self.show_in_container(pack, item).await;
        }
        if let Some(&session) = self.serial_to_session.get(&own) {
            self.send_status(session, own, own).await;
        }
        Some(Notice::Cliloc(if success { CREATED } else { FAILED_LOST }))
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

/// The chance, out of [`ODDS`], that Carpentry `base` makes `recipe`: a half at its lowest
/// skill growing to sure at its highest, none below (ModernUO `CraftItem.GetSuccessChance`).
fn craft_chance(base: u16, recipe: &Recipe) -> u64 {
    if base < recipe.min {
        return 0;
    }
    if base >= recipe.max {
        return ODDS;
    }
    let half = ODDS / 2;
    half + half * u64::from(base - recipe.min) / u64::from(recipe.max - recipe.min)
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
        assert_eq!(craft_chance(109, &stool), 0);
        assert_eq!(craft_chance(110, &stool), ODDS / 2);
        assert_eq!(craft_chance(235, &stool), ODDS * 3 / 4);
        assert_eq!(craft_chance(360, &stool), ODDS);
    }

    #[test]
    fn every_category_fits_one_page_and_every_item_is_a_type() {
        for category in &CARPENTRY_MENU {
            assert!(category.recipes.len() <= 10);
            for r in category.recipes {
                assert!(r.min < r.max && r.logs > 0, "{}", r.item_type);
                assert_eq!(
                    builtin_type(r.item_type).map(|t| t.graphic),
                    Some(r.graphic)
                );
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
            category: 1,
            notice: Some(Notice::Text(PACK_TOO_HEAVY)),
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
}
