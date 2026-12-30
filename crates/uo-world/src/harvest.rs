//! Gathering (basic parity front 15, RFC-0028 §1–2): mining ore and chopping logs.
//!
//! A tool asks for a target (`0x6C`, ground allowed); the tile picked decides what it gives,
//! by its land or static graphic. Each kind of resource keeps a bank per block of tiles that a
//! harvest takes from and that fills up again a while after the first take. The work takes
//! [`HARVEST_DELAY_TICKS`]; then the skill is checked (and may gain) and, on success, the
//! units go into the backpack through one logged `EconomyCmd::Gather`.
//!
//! Like the other planners, nothing here touches the world: the banks and the work under way
//! are the shard's, never saved or logged (ModernUO does not save its harvest banks either). A
//! replay re-runs each `Gather` as logged. Rolls hash the bank's place and the tick, never a
//! clock.
//!
//! The rules are ModernUO's before Age of Shadows (`Mining.cs`, `Lumberjacking.cs`,
//! `HarvestSystem.cs`), plain logs only; what metal a
//! rock holds is `veins.rs`'s to say.

use std::collections::BTreeMap;

use tracing::debug;
use uo_ecsr::{EconomyCmd, GameCommand, ItemRoot, MobileSnapshot};
use uo_net::SessionId;
use uo_protocol::TargetFlags;
use uo_types::{Facet, Layer, Point3D, SKILL_CAP, Serial};

use crate::bodies::{self, BodyKind};
use crate::creatures::mix;
use crate::items::ItemType;
use crate::metals::Metals;
use crate::recipes::Recipes;
use crate::targeting::{Picked, Purpose};
use crate::{alchemy, blacksmithy, containers, crafting, smelting, tester_box};
use crate::{state::ShardState, weight};

/// Catalog id of `corte_madeira`, the lumberjack's skill (RFC-0046).
pub(crate) const LUMBERJACKING: u16 = uo_types::skill_ids::CORTE_MADEIRA;
/// Catalog id of `mineracao_comum`, the miner's skill (RFC-0046).
pub(crate) const MINING: u16 = uo_types::skill_ids::MINERACAO_COMUM;
/// Ticks one harvest takes: ModernUO's `EffectDelay` of 1.6 s at 20 ticks a second.
pub(crate) const HARVEST_DELAY_TICKS: u64 = 32;
/// Frames of a harvest's swing (ModernUO `HarvestSystem.DoHarvestingEffect`).
pub(crate) const SWING_FRAMES: u16 = 5;
/// Salt that keeps harvest rolls apart from the other rolls of the same tick.
const HARVEST_SALT: u64 = 0x4A2E_5E57_0000_0001;
/// Simulation ticks in a minute.
const TICKS_PER_MINUTE: u64 = 60 * 20;

/// What a tool gathers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Resource {
    /// Iron ore, from mountains and cave floors.
    Ore,
    /// Logs, from trees.
    Wood,
}

/// How one kind of resource is gathered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Definition {
    /// The skill checked.
    pub skill: u16,
    /// Width of a bank, in tiles.
    pub bank_width: u16,
    /// Height of a bank, in tiles.
    pub bank_height: u16,
    /// Least units a bank holds when full.
    pub min_total: u16,
    /// Most units a bank holds when full.
    pub max_total: u16,
    /// Least ticks a bank takes to fill again after its first take.
    pub min_respawn: u64,
    /// Most ticks a bank takes to fill again after its first take.
    pub max_respawn: u64,
    /// How far, in tiles, the tile may be from the player.
    pub max_range: u16,
    /// Units one harvest takes from the bank and gives.
    pub per_harvest: u16,
    /// The swing's action.
    pub action: u16,
    /// Sounds of the swing, one picked a harvest.
    pub sounds: &'static [u16],
    /// The item type the units are.
    pub item_type: &'static str,
    /// The name an item of the type shows.
    pub name: &'static str,
    /// Graphic of the type.
    pub graphic: u16,
    /// Weight of one unit, in stones.
    pub weight: u16,
    /// Asked with the target cursor.
    pub ask: &'static str,
    /// Said when the tile picked gives nothing of this kind.
    pub bad_target: &'static str,
    /// Said when the bank is empty when the work starts.
    pub none_here: &'static str,
    /// Said when the bank emptied while the work went on.
    pub taken: &'static str,
    /// Said when the player moved away while the work went on.
    pub moved_away: &'static str,
    /// Said when the skill check fails.
    pub fail: &'static str,
    /// Said when the units go into the backpack.
    pub success: &'static str,
    /// Said when the backpack cannot hold them; they are lost.
    pub pack_full: &'static str,
    /// Said when the player is already gathering.
    pub busy: &'static str,
}

/// Mining iron ore (ModernUO `Mining.OreAndStone`, iron only): banks of 8×8 tiles holding 10
/// to 34 units that fill again 10 to 20 minutes after the first take, one ore a harvest.
pub(crate) const MINING_DEFINITION: Definition = Definition {
    skill: MINING,
    bank_width: 8,
    bank_height: 8,
    min_total: 10,
    max_total: 34,
    min_respawn: 10 * TICKS_PER_MINUTE,
    max_respawn: 20 * TICKS_PER_MINUTE,
    max_range: 2,
    per_harvest: 1,
    action: 11,
    sounds: &[0x125, 0x126],
    item_type: "IronOre",
    name: "iron ore",
    graphic: 0x19B9,
    weight: 12,
    ask: "Onde você quer cavar?",
    bad_target: "Não dá para minerar aí.",
    none_here: "Não há metal para minerar aqui.",
    taken: "Alguém chegou ao metal antes de você.",
    moved_away: "Você se afastou demais para continuar minerando.",
    fail: "Você solta umas pedras, mas não acha minério que preste.",
    success: "Você tira um pouco de minério de ferro e guarda na mochila.",
    pack_full: "Sua mochila está cheia, e o minério se perde.",
    busy: "Você já está cavando.",
};

/// Chopping logs (ModernUO `Lumberjacking`, pre-ML): banks of 4×3 tiles holding 20 to 45
/// units that fill again 20 to 30 minutes after the first take, ten logs a harvest.
pub(crate) const LUMBERJACKING_DEFINITION: Definition = Definition {
    skill: LUMBERJACKING,
    bank_width: 4,
    bank_height: 3,
    min_total: 20,
    max_total: 45,
    min_respawn: 20 * TICKS_PER_MINUTE,
    max_respawn: 30 * TICKS_PER_MINUTE,
    max_range: 2,
    per_harvest: 10,
    action: 13,
    sounds: &[0x13E],
    item_type: "Log",
    name: "log",
    graphic: 0x1BDD,
    weight: 2,
    ask: "Em que você quer usar isso?",
    bad_target: "Não dá para usar um machado nisso.",
    none_here: "Não há madeira suficiente aqui.",
    taken: "Não há madeira suficiente aqui.",
    moved_away: "Isso está longe demais.",
    fail: "Você golpeia a árvore por um tempo, mas não tira madeira que preste.",
    success: "Você guarda umas toras na mochila.",
    pack_full: "Não cabe mais madeira na sua mochila!",
    busy: "Você já está cortando lenha.",
};

/// Said when an axe is used from the pack.
pub(crate) const AXE_NOT_EQUIPPED: &str = "Para cortar lenha pra valer, empunhe o machado.";

impl Resource {
    /// How it is gathered.
    pub(crate) const fn definition(self) -> &'static Definition {
        match self {
            Self::Ore => &MINING_DEFINITION,
            Self::Wood => &LUMBERJACKING_DEFINITION,
        }
    }
}

/// What a tool of `graphic` gathers, if anything: pickaxes and shovels dig ore, axes chop
/// wood (ModernUO's `IMiningTool` and `BaseAxe` items, both facings).
pub(crate) const fn tool_of(graphic: u16) -> Option<Resource> {
    match graphic {
        // Pickaxe, shovel.
        0x0E85 | 0x0E86 | 0x0F39 | 0x0F3A => Some(Resource::Ore),
        // Hatchet, executioner's axe, battle axe, axe, double axe, large battle axe,
        // two-handed axe.
        0x0F43..=0x0F4C | 0x13FA | 0x13FB | 0x1442 | 0x1443 => Some(Resource::Wood),
        _ => None,
    }
}

/// Mountain and cave land tiles that hold ore (ModernUO `Mining._mountainCaveTiles`, its
/// `252, 236` pair read as `252..=263`), as inclusive ranges.
const MOUNTAIN_AND_CAVE_LAND: &[(u16, u16)] = &[
    (220, 231),
    (236, 247),
    (252, 263),
    (268, 279),
    (286, 297),
    (321, 324),
    (467, 474),
    (476, 487),
    (492, 495),
    (543, 579),
    (581, 621),
    (1741, 1757),
    (1771, 1790),
    (1801, 1824),
    (1831, 1854),
    (1861, 1884),
    (1981, 2004),
    (2028, 2033),
    (2100, 2105),
    (0x3F39, 0x3F74),
    (0x3F82, 0x3F8F),
    (0x3F91, 0x3FCF),
];

/// Cave floor statics that hold ore (ModernUO `Mining._mountainCaveStaticTiles`). Rafdonia has
/// rock of its own too ([`crate::veins::island_rock`]).
const CAVE_STATICS: (u16, u16) = (0x053B, 0x054F);

/// Tree statics that hold wood (ModernUO `Lumberjacking.m_TreeTiles`), sorted.
const TREES: &[u16] = &[
    0x0CCA, 0x0CCB, 0x0CCC, 0x0CCD, 0x0CCE, 0x0CCF, 0x0CD0, 0x0CD1, 0x0CD2, 0x0CD3, 0x0CD4, 0x0CD5,
    0x0CD6, 0x0CD7, 0x0CD8, 0x0CD9, 0x0CDA, 0x0CDB, 0x0CDC, 0x0CDD, 0x0CDE, 0x0CDF, 0x0CE0, 0x0CE1,
    0x0CE2, 0x0CE3, 0x0CE4, 0x0CE5, 0x0CE6, 0x0CE7, 0x0CE8, 0x0CF8, 0x0CF9, 0x0CFA, 0x0CFB, 0x0CFC,
    0x0CFD, 0x0CFE, 0x0CFF, 0x0D00, 0x0D01, 0x0D02, 0x0D03, 0x0D41, 0x0D42, 0x0D43, 0x0D44, 0x0D45,
    0x0D46, 0x0D47, 0x0D48, 0x0D49, 0x0D4A, 0x0D4B, 0x0D4C, 0x0D4D, 0x0D4E, 0x0D4F, 0x0D50, 0x0D51,
    0x0D52, 0x0D53, 0x0D57, 0x0D58, 0x0D59, 0x0D5A, 0x0D5B, 0x0D5C, 0x0D5D, 0x0D5E, 0x0D5F, 0x0D60,
    0x0D61, 0x0D62, 0x0D63, 0x0D64, 0x0D65, 0x0D66, 0x0D67, 0x0D68, 0x0D69, 0x0D6E, 0x0D6F, 0x0D70,
    0x0D71, 0x0D72, 0x0D73, 0x0D74, 0x0D75, 0x0D76, 0x0D77, 0x0D78, 0x0D79, 0x0D7A, 0x0D7B, 0x0D7C,
    0x0D7D, 0x0D7E, 0x0D7F, 0x0D84, 0x0D85, 0x0D86, 0x0D87, 0x0D88, 0x0D89, 0x0D8A, 0x0D8B, 0x0D8C,
    0x0D8D, 0x0D8E, 0x0D8F, 0x0D90, 0x0D95, 0x0D96, 0x0D97, 0x0D99, 0x0D9A, 0x0D9B, 0x0D9D, 0x0D9E,
    0x0D9F, 0x0DA1, 0x0DA2, 0x0DA3, 0x0DA5, 0x0DA6, 0x0DA7, 0x0DA9, 0x0DAA, 0x0DAB, 0x12B5, 0x12B6,
    0x12B7, 0x12B8, 0x12B9, 0x12BA, 0x12BB, 0x12BC, 0x12BD, 0x12BE, 0x12BF, 0x12C0, 0x12C1, 0x12C2,
    0x12C3, 0x12C4, 0x12C5, 0x12C6, 0x12C7,
];

/// A tile picked with a harvest tool: land, or a static of some graphic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tile {
    /// A land tile of this id.
    Land(u16),
    /// A static of this graphic.
    Static(u16),
}

/// Whether `resource` can be gathered from `tile`.
pub(crate) fn gives(resource: Resource, tile: Tile) -> bool {
    match (resource, tile) {
        (Resource::Ore, Tile::Land(id)) => MOUNTAIN_AND_CAVE_LAND
            .iter()
            .any(|&(low, high)| (low..=high).contains(&id)),
        (Resource::Ore, Tile::Static(graphic)) => {
            (CAVE_STATICS.0..=CAVE_STATICS.1).contains(&graphic)
        }
        (Resource::Wood, Tile::Static(graphic)) => TREES.binary_search(&graphic).is_ok(),
        (Resource::Wood, Tile::Land(_)) => false,
    }
}

/// The odds of a harvest of plain ore or logs: sure failure below 0.0, sure success from
/// 100.0 (ModernUO `HarvestResource(00.0, 00.0, 100.0)`).
pub(crate) const HARVEST_DIFFICULTY: crate::gains::Difficulty = crate::gains::Difficulty::Range {
    min: 0,
    max: SKILL_CAP,
};

/// Which bank a tile draws on: its resource, facet and block of tiles.
type BankKey = (Resource, Facet, u16, u16);

/// One bank of a resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Bank {
    /// Units left.
    current: u16,
    /// Units when full.
    maximum: u16,
    /// The tick it fills again, once something was taken.
    refill_at: Option<u64>,
}

/// Every bank someone gathered from, and the harvests under way.
#[derive(Debug, Default)]
pub(crate) struct Harvesting {
    banks: BTreeMap<BankKey, Bank>,
    work: BTreeMap<Serial, Work>,
}

/// A harvest under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Work {
    /// The tool swung.
    pub tool: Serial,
    /// What it gathers.
    pub resource: Resource,
    /// The facet of the tile.
    pub facet: Facet,
    /// The tile.
    pub pos: Point3D,
    /// The vein a cycle laid (`lodes.rs`) or the piece of a barrier (`rubble.rs`) that is struck;
    /// `None` when the units come from the tile's bank.
    pub struck: Option<Serial>,
    /// The tick it is done.
    pub done_at: u64,
}

fn key(resource: Resource, facet: Facet, pos: Point3D) -> BankKey {
    let def = resource.definition();
    (
        resource,
        facet,
        pos.x / def.bank_width,
        pos.y / def.bank_height,
    )
}

/// A roll for the bank `key` at `tick`, salted by `what`.
fn roll(key: BankKey, tick: u64, what: u64) -> u64 {
    let (resource, facet, bx, by) = key;
    let place = (u64::from(resource as u8) << 56)
        | (u64::from(facet as u8) << 48)
        | (u64::from(bx) << 24)
        | u64::from(by);
    mix(mix(place ^ HARVEST_SALT) ^ tick.wrapping_mul(0x9E37_79B9) ^ what)
}

/// A value from `min` to `max`, both included, by `roll`.
fn between(roll: u64, min: u64, max: u64) -> u64 {
    min + roll % (max.saturating_sub(min) + 1)
}

impl Harvesting {
    /// Units the bank of `resource` at `pos` holds at `tick`: a bank never touched is full
    /// (its size rolled now), and one whose time came is full again.
    pub(crate) fn available(
        &mut self,
        resource: Resource,
        facet: Facet,
        pos: Point3D,
        tick: u64,
    ) -> u16 {
        let key = key(resource, facet, pos);
        let def = resource.definition();
        let bank = self.banks.entry(key).or_insert_with(|| {
            let total = between(
                roll(key, tick, 1),
                u64::from(def.min_total),
                u64::from(def.max_total),
            );
            let total = u16::try_from(total).unwrap_or(def.max_total);
            Bank {
                current: total,
                maximum: total,
                refill_at: None,
            }
        });
        if bank.refill_at.is_some_and(|at| tick >= at) {
            bank.current = bank.maximum;
            bank.refill_at = None;
        }
        bank.current
    }

    /// Takes `amount` from the bank of `resource` at `pos`. The first take from a full bank
    /// sets when it fills again (ModernUO `HarvestBank.Consume`).
    pub(crate) fn take(
        &mut self,
        resource: Resource,
        facet: Facet,
        pos: Point3D,
        amount: u16,
        tick: u64,
    ) {
        self.available(resource, facet, pos, tick);
        let key = key(resource, facet, pos);
        let def = resource.definition();
        if let Some(bank) = self.banks.get_mut(&key) {
            if bank.refill_at.is_none() {
                let wait = between(roll(key, tick, 2), def.min_respawn, def.max_respawn);
                bank.refill_at = Some(tick.saturating_add(wait));
            }
            bank.current = bank.current.saturating_sub(amount);
        }
    }

    /// Whether `mobile` is gathering.
    pub(crate) fn busy(&self, mobile: Serial) -> bool {
        self.work.contains_key(&mobile)
    }

    /// `mobile` starts gathering. Returns the tick it is done.
    pub(crate) fn begin(&mut self, mobile: Serial, work: Work) -> u64 {
        let done_at = work.done_at;
        self.work.insert(mobile, work);
        done_at
    }

    /// `mobile` stops gathering.
    pub(crate) fn stop(&mut self, mobile: Serial) {
        self.work.remove(&mobile);
    }

    /// The harvests done at `tick`, by ascending mobile, removed from the planner.
    pub(crate) fn due(&mut self, tick: u64) -> Vec<(Serial, Work)> {
        let done: Vec<Serial> = self
            .work
            .iter()
            .filter(|(_, work)| work.done_at <= tick)
            .map(|(&mobile, _)| mobile)
            .collect();
        done.into_iter()
            .filter_map(|mobile| self.work.remove(&mobile).map(|work| (mobile, work)))
            .collect()
    }

    /// Whether no one is gathering.
    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.work.is_empty()
    }
}

/// The sound of a swing at `tick`.
pub(crate) fn swing_sound(resource: Resource, mobile: Serial, tick: u64) -> u16 {
    let sounds = resource.definition().sounds;
    let pick = mix(u64::from(mobile.raw()) ^ tick ^ HARVEST_SALT) % sounds.len() as u64;
    sounds[usize::try_from(pick).unwrap_or(0)]
}

/// A tool a new character finds in its pack for a starting skill (ModernUO
/// `CharacterCreation`): a pickaxe for Mining, a hatchet for Lumberjacking, a saw for
/// Carpentry, a smith's hammer for Blacksmithy, a mortar and pestle for Alchemy.
pub(crate) const STARTER_TOOLS: [(u16, &str); 5] = [
    (MINING, "Pickaxe"),
    (LUMBERJACKING, "Hatchet"),
    (crafting::CARPENTRY, "Saw"),
    (blacksmithy::BLACKSMITH, blacksmithy::HAMMER),
    (alchemy::ALCHEMY, alchemy::MORTAR),
];

/// The built-in item types of gathering: the resources and the starter tools, defined when the
/// shard first needs them and the configuration does not define them.
pub(crate) fn builtin_type(item_type: &str) -> Option<ItemType> {
    let (name, graphic, weight) = match item_type {
        "IronOre" => (
            MINING_DEFINITION.name,
            MINING_DEFINITION.graphic,
            MINING_DEFINITION.weight,
        ),
        "Log" => (
            LUMBERJACKING_DEFINITION.name,
            LUMBERJACKING_DEFINITION.graphic,
            LUMBERJACKING_DEFINITION.weight,
        ),
        "Pickaxe" => ("pickaxe", 0x0E86, 11),
        "Hatchet" => ("hatchet", 0x0F44, 4),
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

/// The built-in type `item_type` of whichever system has one: gathering's, crafting's, the recipes',
/// smelting's, the tester's box's, the fragment stone, the rift's, the veins or the Labyrinth
/// catalog's (monster parts).
pub(crate) fn any_builtin_type(
    catalog: &crate::catalog::Catalog,
    recipes: &Recipes,
    metals: &Metals,
    item_type: &str,
) -> Option<ItemType> {
    let made = recipes.builtin_type(item_type);
    made.or_else(|| not_crafted_type(catalog, metals, item_type))
}

/// [`any_builtin_type`] of every system but the recipes, which make none of these.
pub(crate) fn not_crafted_type(
    catalog: &crate::catalog::Catalog,
    metals: &Metals,
    item_type: &str,
) -> Option<ItemType> {
    builtin_type(item_type)
        .or_else(|| crafting::builtin_type(item_type))
        .or_else(|| smelting::builtin_type(metals, item_type))
        .or_else(|| tester_box::builtin_type(item_type))
        .or_else(|| crate::fragment::builtin_type(item_type))
        .or_else(|| crate::rift::builtin_type(item_type))
        .or_else(|| crate::lodes::builtin_type(metals, item_type))
        .or_else(|| crate::breaches::builtin_type(item_type))
        .or_else(|| catalog.builtin_type(item_type))
}

/// The shard's own type `item_type` and what it is made of, if it is made of something: a metal's
/// ore, ingot or gear, what bars a tunnel, or a wall of the city.
pub(crate) fn builtin_matter(
    recipes: &Recipes,
    metals: &Metals,
    item_type: &str,
) -> Option<(ItemType, uo_ecsr::MaterialProps)> {
    crate::metal_tiers::material_builtin_type(recipes, metals, item_type)
        .or_else(|| crate::rubble::builtin_type(item_type))
        .or_else(|| crate::breaches::builtin_wall(item_type))
}

/// The command that defines the shard's own type `item_type`: the magic stone of `catalog`, one of
/// [`builtin_matter`], or one of [`any_builtin_type`].
pub(crate) fn builtin_command(
    catalog: &crate::catalog::Catalog,
    recipes: &Recipes,
    metals: &Metals,
    item_type: &str,
) -> Option<GameCommand> {
    if item_type == crate::floor1::MAGIC_STONE {
        return Some(crate::floor1::magic_stone_type(catalog));
    }
    if let Some((t, props)) = builtin_matter(recipes, metals, item_type) {
        return Some(GameCommand::DefineMaterialPrefab {
            name: t.item_type,
            display_name: t.name,
            graphic: t.graphic,
            hue: t.hue,
            weight: t.weight,
            props,
        });
    }
    any_builtin_type(catalog, recipes, metals, item_type).map(|t| t.define())
}

/// Whether `a` stands in `facet` within `range` tiles of `pos`.
fn near(me: &MobileSnapshot, facet: Facet, pos: Point3D, range: u16) -> bool {
    me.facet == facet && me.pos.x.abs_diff(pos.x) <= range && me.pos.y.abs_diff(pos.y) <= range
}

impl ShardState {
    /// Defines `item_type` as [`builtin_command`] does, unless the world already has it: a type
    /// of a saved world follows what defines it as the shard boots
    /// ([`Self::follow_the_content`]). Returns whether the type exists now.
    pub(crate) fn ensure_builtin_type(&mut self, item_type: &str) -> bool {
        if self.world.is_spawnable_item(item_type) {
            return true;
        }
        let content = &self.config.content;
        let define = builtin_command(
            &content.catalog,
            &content.recipes,
            &content.metals,
            item_type,
        );
        define.is_some_and(|define| self.apply_command(define).is_ok())
    }

    /// The backpack `mobile` wears, if any.
    pub(crate) fn worn_backpack(&self, mobile: Serial) -> Option<Serial> {
        self.world.worn_items(mobile).ok().and_then(|worn| {
            worn.into_iter()
                .find(|item| item.layer == Layer::Backpack)
                .map(|item| item.serial)
        })
    }

    /// Puts the tools of [`STARTER_TOOLS`] for the starting skills `skills` in a new
    /// character's pack.
    pub(crate) fn give_starter_tools(&mut self, mobile: Serial, skills: &[(u16, u16)]) {
        let Some(backpack) = self.worn_backpack(mobile) else {
            return;
        };
        for (skill, item_type) in STARTER_TOOLS {
            if !skills.iter().any(|&(id, base)| id == skill && base > 0) {
                continue;
            }
            if !self.ensure_builtin_type(item_type) {
                continue;
            }
            let gump = containers::gump_of(containers::BACKPACK);
            let spot = Serial::new(mobile.raw() ^ u32::from(skill));
            let at = gump.map_or(Point3D::new(44, 65, 0), |gump| gump.default_spot(spot));
            let _ = self.apply_command(GameCommand::SpawnItemIn {
                item_type: item_type.to_string(),
                container: backpack,
                at,
                amount: 1,
                hue: None,
            });
        }
    }

    /// `own` double-clicked the harvest tool `tool`: an axe must be in its hands, then the
    /// target cursor asks where to gather.
    pub(crate) async fn use_harvest_tool(
        &mut self,
        session: SessionId,
        own: Serial,
        tool: Serial,
        resource: Resource,
    ) {
        if resource == Resource::Wood && !self.wields(own, tool) {
            self.tell(session, AXE_NOT_EQUIPPED).await;
            return;
        }
        self.tell(session, resource.definition().ask).await;
        self.ask_target(
            session,
            Purpose::Harvest { tool, resource },
            TargetFlags::Neutral,
            true,
        )
        .await;
    }

    /// Whether `mobile` wears `item` itself, not inside its pack.
    fn wields(&self, mobile: Serial, item: Serial) -> bool {
        matches!(
            self.world.item_root(item),
            Ok(ItemRoot::Worn { item: worn, mobile: wearer }) if worn == item && wearer == mobile
        )
    }

    /// Whether `own` still has `tool` to gather `resource` with: in reach, and in its hands
    /// for an axe.
    fn still_has_tool(&self, own: Serial, tool: Serial, resource: Resource) -> bool {
        self.usable_graphic(own, tool).and_then(tool_of) == Some(resource)
            && (resource == Resource::Ore || self.wields(own, tool))
    }

    /// Swings the tool: the player's animation and the sound.
    async fn swing_tool(&mut self, me: &MobileSnapshot, resource: Resource) {
        if BodyKind::of(me.body) == BodyKind::Human {
            let swing = bodies::Animation {
                action: resource.definition().action,
                frames: SWING_FRAMES,
            };
            self.animate(me, swing).await;
        }
        let sound = swing_sound(resource, me.serial, self.tick);
        self.play_sound(me, sound).await;
    }

    /// What the player picked with a harvest tool, as a tile: a land tile is looked up in the
    /// map, so without client data only statics can be gathered from; with it, a static must
    /// stand on the tile picked.
    pub(crate) fn picked_tile(&self, facet: Facet, pos: Point3D, graphic: u16) -> Option<Tile> {
        let data = self.config.terrain.as_deref();
        if graphic == 0 {
            let land = data?.land(facet, pos.x, pos.y).ok()?;
            return Some(Tile::Land(land.id));
        }
        if let Some(data) = data {
            let statics = data.statics(facet, pos.x, pos.y).ok()?;
            if !statics.iter().any(|tile| tile.id == graphic) {
                return None;
            }
        }
        Some(Tile::Static(graphic))
    }

    /// Where the laid vein `item` lies in `facet`, if a tool that gathers `resource` digs it.
    fn picked_vein(&self, resource: Resource, facet: Facet, item: Serial) -> Option<Point3D> {
        let (_, there, pos) = self.vein(item)?;
        (resource == Resource::Ore && there == facet).then_some(pos)
    }

    /// Units left at `pos` in `facet`: in the laid `vein`, or without one in the tile's bank.
    fn units_left(
        &mut self,
        resource: Resource,
        facet: Facet,
        pos: Point3D,
        vein: Option<Serial>,
    ) -> u16 {
        match vein {
            Some(vein) => self.world.amount_of(vein).unwrap_or(0),
            None => self.harvesting.available(resource, facet, pos, self.tick),
        }
    }

    /// The player picked where to gather with `tool`: the tile must give `resource`, or be a
    /// laid vein's, lie within reach and hold enough; or it is a piece of a barrier within reach,
    /// which any of the tools breaks, as it does a wall of the city. Then the swing starts and the work is timed.
    pub(crate) async fn harvest_target(
        &mut self,
        session: SessionId,
        tool: Serial,
        resource: Resource,
        picked: Picked,
    ) {
        let Some(&own) = self.session_to_serial.get(&session) else {
            return;
        };
        let def = resource.definition();
        if self.world.dead(own).is_some() || !self.still_has_tool(own, tool, resource) {
            return;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return;
        };
        let mut wall = None;
        let (spot, struck) = match picked {
            Picked::Ground { pos, graphic } => {
                let tile = self.picked_tile(me.facet, pos, graphic);
                let island_rock = |tile| {
                    resource == Resource::Ore
                        && crate::veins::island_rock(&self.config, me.facet, tile)
                };
                let given = tile.is_some_and(|tile| gives(resource, tile) || island_rock(tile));
                if !given {
                    wall = self.wall_of_the_city(me.facet, pos, graphic);
                }
                (given.then_some(pos).or(wall), None)
            }
            Picked::Object(item) => {
                let barrier = self.barrier(item).filter(|&(facet, _)| facet == me.facet);
                let vein = || self.picked_vein(resource, me.facet, item);
                (barrier.map(|(_, at)| at).or_else(vein), Some(item))
            }
        };
        let Some(pos) = spot else {
            self.tell(session, def.bad_target).await;
            return;
        };
        if !near(&me, me.facet, pos, def.max_range) {
            self.tell(session, "Isso está longe demais.").await;
            return;
        }
        let gathers = wall.is_none() && !struck.is_some_and(|item| self.world.is_barrier(item));
        if gathers && self.units_left(resource, me.facet, pos, struck) < def.per_harvest {
            self.tell(session, def.none_here).await;
            return;
        }
        if self.harvesting.busy(own) {
            self.tell(session, def.busy).await;
            return;
        }
        let struck = match wall {
            Some(floor) => match self.loosen_wall(own, floor).await {
                Some(piece) => Some(piece),
                None => return,
            },
            None => struck,
        };
        let done_at = self.harvesting.begin(
            own,
            Work {
                tool,
                resource,
                facet: me.facet,
                pos,
                struck,
                done_at: self.tick.saturating_add(HARVEST_DELAY_TICKS),
            },
        );
        debug!(%own, ?resource, ?pos, done_at, "harvesting");
        self.swing_tool(&me, resource).await;
    }

    /// Finishes the harvests done this tick: the player must be alive, still have its tool,
    /// stand within reach of the tile, and the bank or the laid vein still hold enough. Then the
    /// skill is checked (and may gain); on success the units join a matching stack in the
    /// backpack, or make a new one, through `Gather`, and the bank or the vein gives them up.
    pub(crate) async fn run_harvests(&mut self) {
        let tick = self.tick;
        for (own, work) in self.harvesting.due(tick) {
            let def = work.resource.definition();
            let text = match self.finish_harvest(own, work).await {
                Finished::Gone => continue,
                Finished::MovedAway => def.moved_away,
                // Somebody else finished the vein or broke the piece.
                Finished::Taken if work.struck.is_some() => "Não sobrou nada.",
                Finished::Taken => def.taken,
                Finished::Failed => def.fail,
                Finished::Struck { stands: true } => continue,
                Finished::Struck { stands: false } => {
                    "Você quebra o que restava, e o caminho está livre."
                }
                Finished::PackFull if work.struck.is_some() => {
                    "Sua mochila está cheia, e o minério fica no veio."
                }
                Finished::PackFull => def.pack_full,
                Finished::Gathered(None) => def.success,
                Finished::Gathered(Some(metal)) => {
                    if let Some(&session) = self.serial_to_session.get(&own) {
                        let name = &self.config.content.metals.of(metal).name;
                        self.tell(
                            session,
                            format!("Você tira um pouco de minério de {name} e guarda na mochila."),
                        )
                        .await;
                    }
                    continue;
                }
            };
            if let Some(&session) = self.serial_to_session.get(&own) {
                self.tell(session, text).await;
            }
        }
    }

    async fn finish_harvest(&mut self, own: Serial, work: Work) -> Finished {
        let def = work.resource.definition();
        if self.world.dead(own).is_some() || !self.still_has_tool(own, work.tool, work.resource) {
            return Finished::Gone;
        }
        let Ok(me) = self.world.mobile_snapshot(own) else {
            return Finished::Gone;
        };
        if !near(&me, work.facet, work.pos, def.max_range) {
            return Finished::MovedAway;
        }
        let tick = self.tick;
        if let Some(piece) = work.struck.filter(|&item| self.world.is_barrier(item)) {
            let stands = self.strike_barrier(own, piece).await;
            if stands {
                let done_at = tick.saturating_add(HARVEST_DELAY_TICKS);
                self.harvesting.begin(own, Work { done_at, ..work });
                self.swing_tool(&me, work.resource).await;
            }
            return Finished::Struck { stands };
        }
        if self.units_left(work.resource, work.facet, work.pos, work.struck) < def.per_harvest {
            return Finished::Taken;
        }
        let metal = match work.resource {
            Resource::Ore => {
                let vein = match work.struck {
                    Some(vein) => self.vein(vein).map(|(tier, ..)| tier),
                    None => {
                        let (_, _, bx, by) = key(work.resource, work.facet, work.pos);
                        crate::veins::vein_metal(&self.config, work.facet, (bx, by))
                    }
                };
                let mining = self.skill_base(own, def.skill);
                crate::veins::dug_metal(&self.config.content.metals, vein, mining)
            }
            Resource::Wood => None,
        };
        let (item_type, hue) = match metal {
            Some(tier) => (
                crate::metal_tiers::ore_type_for(tier),
                self.config.content.metals.of(tier).hue,
            ),
            None => (def.item_type, 0),
        };
        if !self.use_skill(own, def.skill, HARVEST_DIFFICULTY).await {
            return Finished::Failed;
        }
        let Some(pack) = self.worn_backpack(own) else {
            return Finished::PackFull;
        };
        let added = u32::from(def.weight) * u32::from(def.per_harvest);
        if weight::contents_weight(&self.world, pack) + added > weight::BACKPACK_MAX_WEIGHT {
            return Finished::PackFull;
        }
        if !self.ensure_builtin_type(item_type) {
            return Finished::Gone;
        }
        let joins = self.stack_to_join_hue(pack, item_type, def.graphic, hue, def.per_harvest);
        let gump = containers::gump_of(containers::BACKPACK);
        let spot = Serial::new(own.raw() ^ (tick as u32));
        let at = gump.map_or(Point3D::new(44, 65, 0), |gump| gump.default_spot(spot));
        // The laid vein first: if it gives nothing up, nothing is gathered.
        if let Some(vein) = work.struck
            && !self.consume(own, vein).await
        {
            return Finished::Gone;
        }
        let gathered = self.apply_command(GameCommand::Economy(EconomyCmd::Gather {
            mobile: own,
            item_type: item_type.to_string(),
            amount: def.per_harvest,
            into: pack,
            joins,
            at,
        }));
        let Ok(Some(stack)) = gathered else {
            return Finished::Gone;
        };
        if work.struck.is_none() {
            self.harvesting
                .take(work.resource, work.facet, work.pos, def.per_harvest, tick);
        }
        self.show_in_container(pack, stack).await;
        if let Some(&session) = self.serial_to_session.get(&own) {
            self.send_status(session, own, own).await;
        }
        Finished::Gathered(metal)
    }

    /// The stack directly in `pack` that `amount` units of `item_type` with `hue` join, when
    /// the type stacks (tile data, RFC-0025 §1).
    pub(crate) fn stack_to_join_hue(
        &self,
        pack: Serial,
        item_type: &str,
        graphic: u16,
        hue: u16,
        amount: u16,
    ) -> Option<Serial> {
        if !self.stackable(graphic) {
            return None;
        }
        self.world
            .items_in_container(pack)
            .ok()?
            .into_iter()
            .find(|&item| {
                self.world.item_stack(item).is_ok_and(|stack| {
                    stack.item_type.as_deref() == Some(item_type)
                        && stack.hue == hue
                        && u32::from(stack.amount) + u32::from(amount)
                            <= u32::from(uo_ecsr::MAX_STACK)
                })
            })
    }
}

/// How a harvest ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Finished {
    /// The player died, left or lost its tool: nothing to say.
    Gone,
    /// It walked out of reach of the tile.
    MovedAway,
    /// The bank emptied meanwhile.
    Taken,
    /// It struck a piece of a barrier, which still stands and is struck again, or broke.
    Struck { stands: bool },
    /// The skill check failed.
    Failed,
    /// The backpack could not hold the units; they are lost.
    PackFull,
    /// The units are in the backpack: of this metal's ore, or iron ore and logs for `None`.
    Gathered(Option<crate::metal_tiers::MetalTier>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_gather_by_graphic() {
        assert_eq!(tool_of(0x0E86), Some(Resource::Ore));
        assert_eq!(tool_of(0x0F39), Some(Resource::Ore));
        assert_eq!(tool_of(0x0F43), Some(Resource::Wood));
        assert_eq!(tool_of(0x13FB), Some(Resource::Wood));
        assert_eq!(tool_of(0x0E21), None);
    }

    #[test]
    fn ore_lies_in_mountains_and_caves_and_wood_in_trees() {
        assert!(gives(Resource::Ore, Tile::Land(220)));
        assert!(gives(Resource::Ore, Tile::Land(260)));
        assert!(!gives(Resource::Ore, Tile::Land(3)), "grass holds no ore");
        assert!(gives(Resource::Ore, Tile::Static(0x053B)));
        assert!(!gives(Resource::Ore, Tile::Static(0x0CCA)));
        assert!(gives(Resource::Wood, Tile::Static(0x0CCA)));
        assert!(gives(Resource::Wood, Tile::Static(0x12C7)));
        assert!(!gives(Resource::Wood, Tile::Land(220)));
        assert!(TREES.windows(2).all(|pair| pair[0] < pair[1]), "sorted");
    }

    #[test]
    fn a_bank_empties_and_fills_again_after_its_wait() {
        let mut banks = Harvesting::default();
        let at = Point3D::new(100, 100, 0);
        let full = banks.available(Resource::Ore, Facet::Felucca, at, 0);
        assert!((10..=34).contains(&full));
        assert_eq!(
            banks.available(Resource::Ore, Facet::Felucca, Point3D::new(103, 103, 0), 5),
            full,
            "the same 8x8 block shares a bank"
        );
        for _ in 0..full {
            banks.take(Resource::Ore, Facet::Felucca, at, 1, 10);
        }
        assert_eq!(banks.available(Resource::Ore, Facet::Felucca, at, 11), 0);
        assert_eq!(
            banks.available(
                Resource::Ore,
                Facet::Felucca,
                at,
                10 + 10 * TICKS_PER_MINUTE - 1
            ),
            0,
            "not before ten minutes"
        );
        assert_eq!(
            banks.available(
                Resource::Ore,
                Facet::Felucca,
                at,
                10 + 20 * TICKS_PER_MINUTE
            ),
            full,
            "full again within twenty"
        );
        assert!(
            banks.available(Resource::Wood, Facet::Felucca, at, 0) >= 20,
            "each resource has its own banks"
        );
    }
}
