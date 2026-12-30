//! Who serves in the city's buildings (RFC-0033 §1, RFC-0040 §4): the keeper of every shop and
//! public building the island grows, the sign by its door and the anvil and forge of its
//! smithies.
//!
//! Each does what the plaza's townsfolk of the same trade do, at the same prices, so the city
//! gives an explorer more doors to knock on and nothing the plaza does not. The plaza stays as it
//! is: this adds to it.
//!
//! And who lives there: every home has an owner, and some of them (`residents` in `city.toml`) are
//! to be met. They sleep in their own beds, take the air near their doors in the morning and sit
//! at the nearest tavern in the evening (`routines.rs`). Whoever keeps a shop sleeps over it.

use std::sync::Arc;

use uo_data::RafdoniaTerrain;
use uo_data::rafdonia::{Building, BuildingKind, Fixture, RoomUse, STOREY};
use uo_ecsr::{FIXED_WEIGHT, RuleKey};
use uo_types::{Facet, Point3D};

use crate::config::ShardConfig;
use crate::creatures::mix;
use crate::doors;
use crate::items::{ItemPlacement, ItemType};
use crate::npcs::{NpcRole, NpcSpawn, default_outfit};
use crate::plaza_file::Plaza;
use crate::routines::{Activity, Routine, Shift};
use crate::vendors::Ware;

/// The keys of the plaza's vendors ([`crate::plaza_file`]) whose wares the city's shops of the
/// trade sell too.
pub(crate) const PLAZA_SHOPS: [&str; 3] = ["armorer", "weaponsmith", "apothecary"];
/// The keys of whoever keeps the city's other shops, whose wares are in the same file.
pub(crate) const CITY_SHOPS: [&str; 5] = [
    "city_provisioner",
    "city_baker",
    "city_taverner",
    "city_tailor",
    "city_carpenter",
];
/// The plaza's own types a smith works at, which stand in the city's smithies too.
pub(crate) const ANVIL: &str = "TownAnvil";
pub(crate) const FORGE: &str = "TownForge";

/// Item types and prices.
type Wares = &'static [(&'static str, u32)];

/// Units of each ware after a restock, as ModernUO's shops mostly have, and of the supplies,
/// which an explorer buys by the dozen.
const STOCK: u16 = 20;
const SUPPLY_STOCK: u16 = 200;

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
    sells: Sells,
}

/// What a post of the city sells.
enum Sells {
    /// So many of each of these.
    These(Wares, u16),
    /// What the plaza's vendor with this key does, one of [`PLAZA_SHOPS`].
    AsThePlazas(&'static str),
}

impl Post {
    const fn of(role: NpcRole, key: &'static str) -> Self {
        Self {
            key,
            title: role.title(),
            role: Some(role),
            sells: Sells::These(&[], 0),
        }
    }

    const fn shop(key: &'static str, title: &'static str, sells: Sells) -> Self {
        Self {
            key,
            title,
            role: Some(NpcRole::Vendor),
            sells,
        }
    }

    /// Somebody who works there and serves nobody yet.
    const fn hand(key: &'static str, title: &'static str) -> Self {
        Self {
            key,
            title,
            role: None,
            sells: Sells::These(&[], 0),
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
            Kind::Armorer => {
                Self::shop("city_armorer", "the armorer", Sells::AsThePlazas("armorer"))
            }
            Kind::Weaponsmith => Self::shop(
                "city_weaponsmith",
                "the weaponsmith",
                Sells::AsThePlazas("weaponsmith"),
            ),
            Kind::Apothecary => Self::shop(
                "city_apothecary",
                "the apothecary",
                Sells::AsThePlazas("apothecary"),
            ),
            Kind::Provisioner => Self::shop(
                "city_provisioner",
                "the provisioner",
                Sells::These(&PROVISIONS, SUPPLY_STOCK),
            ),
            Kind::Bakery => Self::shop(
                "city_baker",
                "the baker",
                Sells::These(&BREAD, SUPPLY_STOCK),
            ),
            Kind::Tavern => Self::shop(
                "city_taverner",
                "the taverner",
                Sells::These(&SUPPER, SUPPLY_STOCK),
            ),
            Kind::Tailor => Self::shop(
                "city_tailor",
                "the tailor",
                Sells::These(&CLOTH, SUPPLY_STOCK),
            ),
            Kind::Carpenter => Self::shop(
                "city_carpenter",
                "the carpenter",
                Sells::These(&JOINERY, STOCK),
            ),
            Kind::Library => Self::hand("city_librarian", "the librarian"),
            Kind::Barracks => Self::hand("city_guard_captain", "the guard captain"),
            Kind::MageTower => Self::hand("city_tower_mage", "the mage"),
            Kind::Lighthouse => Self::hand("city_lighthouse_keeper", "the lighthouse keeper"),
            Kind::Theatre => Self::hand("city_player", "the player"),
            Kind::Baths => Self::hand("city_bath_attendant", "the bath attendant"),
            Kind::Warehouse => Self::hand("city_storekeeper", "the storekeeper"),
        })
    }

    /// What it sells, in a city around `plaza`.
    fn wares(&self, plaza: &Plaza) -> Vec<Ware> {
        match self.sells {
            Sells::AsThePlazas(key) => plaza.wares_of(key).to_vec(),
            Sells::These(sold, stock) => {
                let ware = |&(item_type, price): &(&str, u32)| Ware {
                    item_type: item_type.to_string(),
                    price,
                    stock,
                };
                sold.iter().map(ware).collect()
            }
        }
    }
}

/// What whoever keeps a building of `kind` does for players, and what they sell, in a city around
/// `plaza`; `None` where people only live.
pub(crate) fn served_in(plaza: &Plaza, kind: BuildingKind) -> Option<(Option<NpcRole>, Vec<Ware>)> {
    let post = Post::in_a(kind)?;
    Some((post.role, post.wares(plaza)))
}

/// Opens every shop and public building of `island` on facet 0.
pub(crate) fn open_the_city(config: &mut ShardConfig, island: &RafdoniaTerrain) {
    let content = Arc::clone(&config.content);
    config.doors.extend(doors::of_the_city(island));
    for (nth, building) in island.buildings().iter().enumerate() {
        let whose = keeper_of(&content.plaza, building).or_else(|| resident_of(building));
        if let Some(npc) = whose {
            if !config.keep_posts {
                config.routines.extend(day_of(island, building, &npc, nth));
            }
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
                Fixture::Anvil => ANVIL,
                Fixture::Forge => FORGE,
            };
            place(config, item_type, tile);
        }
    }
}

fn keeper_of(plaza: &Plaza, building: &Building) -> Option<NpcSpawn> {
    let post = Post::in_a(building.kind)?;
    let (keeper, tile) = (&building.owner, building.post?);
    let body = if keeper.woman { 0x0191 } else { 0x0190 };
    // By the first name: a family and a title do not fit over one's head.
    let name = keeper.name.split_whitespace().next()?;
    Some(NpcSpawn {
        name: format!("{name} {}", post.title),
        key: RuleKey::of(post.key),
        role: post.role,
        body,
        hue: 0x83EA,
        facet: Facet::Felucca,
        home: Point3D::new(tile.0, tile.1, 0),
        range: 0,
        outfit: default_outfit(body),
        sells: post.wares(plaza),
        buys: Vec::new(),
    })
}

/// The key of everybody who only lives in the city.
const RESIDENT: &str = "city_resident";

/// Whoever is to be met in a home, in the room one walks into.
fn resident_of(building: &Building) -> Option<NpcSpawn> {
    let &(x, y) = building.stands.first()?;
    if !building.lived_in || !building.kind.is_home() {
        return None;
    }
    let body = if building.owner.woman { 0x0191 } else { 0x0190 };
    Some(NpcSpawn {
        name: building.owner.name.clone(),
        key: RuleKey::of(RESIDENT),
        role: None,
        body,
        hue: 0x83EA,
        facet: Facet::Felucca,
        home: Point3D::new(x, y, 0),
        range: 0,
        outfit: default_outfit(body),
        sells: Vec::new(),
        buys: Vec::new(),
    })
}

/// How far from its door somebody goes for a walk or for the evening, in tiles: what a path is
/// found to.
const OUTING: u16 = 24;

/// The day of `npc`, who keeps `building` or lives there, the `nth` of the city: `None` for one who
/// has nowhere to go.
fn day_of(
    island: &RafdoniaTerrain,
    building: &Building,
    npc: &NpcSpawn,
    nth: usize,
) -> Option<Routine> {
    let luck = mix(nth as u64);
    // Not all at one hour: up to an hour and a half later, by the half hour.
    let later = |by: u32| u16::try_from((luck >> by) % 4).unwrap_or(0) * 30;
    let shift = |activity, (from, until): (u16, u16), by, (x, y), z| {
        let day = |minute: u16| (minute + later(by)) % (24 * 60);
        Shift {
            activity,
            from: day(from * 60),
            until: day(until * 60),
            at: Point3D::new(x, y, z),
        }
    };
    let resident = building.kind.is_home();
    let mut shifts = Vec::new();
    if let Some((storey, at)) = building.bedside {
        let z = i8::try_from(storey).unwrap_or(0) * STOREY;
        shifts.push(shift(Activity::Sleep, (22, 5), 0, at, z));
    }
    if resident {
        let nook = |usage| {
            building
                .nooks
                .iter()
                .find(|it| it.0 == usage)
                .map(|it| it.1)
        };
        if let Some(at) = nook(RoomUse::Kitchen) {
            shifts.push(shift(Activity::Cook, (11, 13), 12, at, 0));
        }
        if let Some(at) = nook(RoomUse::Study) {
            shifts.push(shift(Activity::Read, (15, 17), 14, at, 0));
        }
        let near = |bounds: (u16, u16, u16, u16)| {
            let (x, y) = building.door;
            let (west, north, east, south) = bounds;
            x.abs_diff(x.clamp(west, east))
                .max(y.abs_diff(y.clamp(north, south)))
        };
        // Its own tile there, as far as there are enough.
        let seat = |stands: &[(u16, u16)]| {
            let index = usize::try_from(luck >> 16).unwrap_or(0);
            (!stands.is_empty()).then(|| stands[index % stands.len()])
        };
        let places = island
            .places()
            .iter()
            .filter(|it| it.district == building.district);
        let place = places
            .filter(|it| !it.stands.is_empty())
            .min_by_key(|it| near(it.bounds));
        let place = place.filter(|it| near(it.bounds) <= OUTING);
        let air = place.and_then(|it| seat(&it.stands));
        shifts.push(shift(
            Activity::Stroll,
            (7, 9),
            4,
            air.unwrap_or(building.door),
            0,
        ));

        let inns = island.buildings().iter();
        let inns = inns.filter(|it| matches!(it.kind, BuildingKind::Tavern | BuildingKind::Inn));
        let inns = inns.filter(|it| it.district == building.district && !it.stands.is_empty());
        let inn = inns.min_by_key(|it| near(it.bounds));
        let inn = inn.filter(|it| near(it.bounds) <= OUTING);
        if let Some(seat) = inn.and_then(|it| seat(&it.stands)) {
            shifts.push(shift(Activity::Company, (18, 20), 8, seat, 0));
        }
    }
    (!shifts.is_empty()).then(|| Routine {
        who: npc.key.as_str().to_string(),
        home: Some(npc.home),
        keeps: if resident {
            Activity::Home
        } else {
            Activity::Work
        },
        called: Vec::new(),
        shifts,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// `data/rafdonia/plaza.toml` says what the tables of this file say, entry by entry (RFC-0055
    /// step 5a). It goes with them.
    #[test]
    fn the_file_says_what_the_tables_say() {
        let plaza = &crate::Content::test_embedded().plaza;
        let mut compared = 0;
        for kind in BuildingKind::ALL {
            let Some(post) = Post::in_a(kind) else {
                continue;
            };
            let of_its_own = matches!(post.sells, Sells::These(sold, _) if !sold.is_empty());
            assert_eq!(CITY_SHOPS.contains(&post.key), of_its_own, "{}", post.key);
            if of_its_own {
                assert_eq!(plaza.shops.get(post.key), Some(&post.wares(plaza)));
                compared += 1;
            }
        }
        assert_eq!((compared, plaza.shops.len()), (5, 5));
    }
}
