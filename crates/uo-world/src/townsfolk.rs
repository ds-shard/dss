//! Who serves in the city's buildings (RFC-0033 §1, RFC-0040 §4): the keeper of every shop and
//! public building the island grows, the sign by its door and the anvil and forge of its
//! smithies.
//!
//! Each does what the plaza's townsfolk of the same trade do, at the same prices, so the city
//! gives an explorer more doors to knock on and nothing the plaza does not. The plaza stays as it
//! is: this adds to it.

use uo_data::RafdoniaTerrain;
use uo_data::rafdonia::{Building, BuildingKind, Fixture};
use uo_ecsr::{FIXED_WEIGHT, RuleKey};
use uo_types::{Facet, Point3D};

use crate::config::ShardConfig;
use crate::doors;
use crate::items::{ItemPlacement, ItemType};
use crate::npcs::{NpcRole, NpcSpawn, default_outfit};
use crate::plaza::{ARMOR, STOCK, SUPPLIES, SUPPLY_STOCK, WEAPONS, wares};
use crate::vendors::Ware;

/// Item types and prices.
type Wares = &'static [(&'static str, u32)];

/// What one takes below besides weapons: tools of the gatherers, bandages and food.
const PROVISIONS: [(&str, u32); 6] = [
    ("Pickaxe", 25),
    ("Hatchet", 25),
    (crate::uses::BANDAGE_TYPE, 5),
    ("RefreshPotion", 15),
    ("BreadLoaf", 6),
    ("CookedBird", 17),
];
const BREAD: [(&str, u32); 1] = [("BreadLoaf", 6)];
const SUPPER: [(&str, u32); 2] = [("BreadLoaf", 6), ("CookedBird", 17)];
const CLOTH: [(&str, u32); 1] = [(crate::uses::BANDAGE_TYPE, 5)];
const JOINERY: [(&str, u32); 4] = [
    ("Saw", 15),
    ("Hatchet", 25),
    ("QuarterStaff", 19),
    ("SmithHammer", 21),
];

/// What whoever keeps a building does there: the key and the title they go by, the role they
/// play, and what they sell. The keys are not the plaza's, so whoever thinks there
/// ([`crate::config::MindsConfig`]) thinks alone.
struct Post {
    key: &'static str,
    title: &'static str,
    role: Option<NpcRole>,
    sells: Wares,
    stock: u16,
}

impl Post {
    const fn of(role: NpcRole, key: &'static str) -> Self {
        Self {
            key,
            title: role.title(),
            role: Some(role),
            sells: &[],
            stock: 0,
        }
    }

    const fn shop(key: &'static str, title: &'static str, sells: Wares, stock: u16) -> Self {
        Self {
            key,
            title,
            role: Some(NpcRole::Vendor),
            sells,
            stock,
        }
    }

    /// Somebody who works there and serves nobody yet.
    const fn hand(key: &'static str, title: &'static str) -> Self {
        Self {
            key,
            title,
            role: None,
            sells: &[],
            stock: 0,
        }
    }

    /// The post of a building, or `None` where people only live.
    const fn in_a(kind: BuildingKind) -> Option<Self> {
        use BuildingKind as Kind;
        Some(match kind {
            Kind::House | Kind::Manor => return None,
            Kind::Temple => Self::of(NpcRole::Priest, "city_priest"),
            Kind::Bank => Self::of(NpcRole::Banker, "city_banker"),
            Kind::Exchange => Self::of(NpcRole::ExchangeBroker, "city_exchange_broker"),
            Kind::Guildhall => Self::of(NpcRole::GuildOfficer, "city_guild_officer"),
            Kind::TownHall => Self::of(NpcRole::TaxCollector, "city_tax_collector"),
            Kind::Inn => Self::of(NpcRole::Innkeeper, "city_innkeeper"),
            Kind::Stable => Self::of(NpcRole::Stablemaster, "city_stablemaster"),
            Kind::Smithy => Self::of(NpcRole::Blacksmith, "city_blacksmith"),
            Kind::Armorer => Self::shop("city_armorer", "the armorer", &ARMOR, STOCK),
            Kind::Weaponsmith => Self::shop("city_weaponsmith", "the weaponsmith", &WEAPONS, STOCK),
            Kind::Apothecary => {
                Self::shop("city_apothecary", "the apothecary", &SUPPLIES, SUPPLY_STOCK)
            }
            Kind::Provisioner => Self::shop(
                "city_provisioner",
                "the provisioner",
                &PROVISIONS,
                SUPPLY_STOCK,
            ),
            Kind::Bakery => Self::shop("city_baker", "the baker", &BREAD, SUPPLY_STOCK),
            Kind::Tavern => Self::shop("city_taverner", "the taverner", &SUPPER, SUPPLY_STOCK),
            Kind::Tailor => Self::shop("city_tailor", "the tailor", &CLOTH, SUPPLY_STOCK),
            Kind::Carpenter => Self::shop("city_carpenter", "the carpenter", &JOINERY, STOCK),
            Kind::Library => Self::hand("city_librarian", "the librarian"),
            Kind::Barracks => Self::hand("city_guard_captain", "the guard captain"),
            Kind::MageTower => Self::hand("city_tower_mage", "the mage"),
            Kind::Lighthouse => Self::hand("city_lighthouse_keeper", "the lighthouse keeper"),
            Kind::Theatre => Self::hand("city_player", "the player"),
            Kind::Baths => Self::hand("city_bath_attendant", "the bath attendant"),
            Kind::Warehouse => Self::hand("city_storekeeper", "the storekeeper"),
        })
    }
}

/// What whoever keeps a building of `kind` does for players, and what they sell; `None` where
/// people only live.
pub(crate) fn served_in(kind: BuildingKind) -> Option<(Option<NpcRole>, Vec<Ware>)> {
    let post = Post::in_a(kind)?;
    Some((post.role, wares(post.sells, post.stock)))
}

/// Opens every shop and public building of `island` on facet 0.
pub(crate) fn open_the_city(config: &mut ShardConfig, island: &RafdoniaTerrain) {
    config.doors.extend(doors::of_the_city(island));
    for (nth, building) in island.buildings().iter().enumerate() {
        if let Some(npc) = keeper_of(building) {
            config.npcs.push(npc);
        }
        if let (Some(name), Some((tile, graphic))) = (&building.name, building.sign) {
            let sign = ItemType {
                item_type: format!("Sign_{nth}"),
                name: name.clone(),
                graphic,
                hue: 0,
                weight: FIXED_WEIGHT,
            };
            stand(config, sign, tile);
        }
        for &(fixture, tile) in &building.fixtures {
            // The plaza's own types ([`crate::plaza`]): what a smith works at is the same.
            let item_type = match fixture {
                Fixture::Anvil => "TownAnvil",
                Fixture::Forge => "TownForge",
            };
            place(config, item_type, tile);
        }
    }
}

fn keeper_of(building: &Building) -> Option<NpcSpawn> {
    let post = Post::in_a(building.kind)?;
    let (keeper, tile) = (building.keeper.as_ref()?, building.post?);
    let body = if keeper.woman { 0x0191 } else { 0x0190 };
    Some(NpcSpawn {
        name: format!("{} {}", keeper.name, post.title),
        key: RuleKey::of(post.key),
        role: post.role,
        body,
        hue: 0x83EA,
        facet: Facet::Felucca,
        home: Point3D::new(tile.0, tile.1, 0),
        range: 0,
        outfit: default_outfit(body),
        sells: wares(post.sells, post.stock),
        buys: Vec::new(),
    })
}

fn stand(config: &mut ShardConfig, item_type: ItemType, tile: (u16, u16)) {
    let name = item_type.item_type.clone();
    config.item_types.push(item_type);
    place(config, &name, tile);
}

fn place(config: &mut ShardConfig, item_type: &str, (x, y): (u16, u16)) {
    config.items.push(ItemPlacement {
        item_type: item_type.to_string(),
        facet: Facet::Felucca,
        at: Point3D::new(x, y, 0),
        amount: 1,
        hue: None,
    });
}
