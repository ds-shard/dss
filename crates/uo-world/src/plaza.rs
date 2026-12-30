//! Rafdonia's Dimensional Plaza (RFC-0033 §2.2, §6, §7 fronts 6 and 7): the Labyrinth's portals,
//! the townsfolk who serve explorers, and the forge of the town.
//!
//! This is where an expedition ends and the next begins, so all an explorer needs between the
//! two is a few steps away: the Exchange House turns magic stones into gold, the bank keeps what
//! should not go below, and the shops turn gold into weapons, armor, bandages and potions.
//!
//! **Every place, ware and price here is provisional** (RFC-0033 §3.3). Prices are ModernUO's
//! (`SBInfo`), but for the [`HEAL_POTION`] it does not sell. The shops stop at chainmail: iron
//! plate, and every metal above iron, is the players' smiths' to make at the forge.

use uo_ecsr::{FIXED_WEIGHT, RuleKey};
use uo_types::{Facet, Point3D};

use crate::config::{LabyrinthPlaza, ShardConfig};
use crate::fauna::rafdonia_fauna;
use crate::items::{ItemPlacement, ItemType};
use crate::npcs::{NpcRole, NpcSpawn, default_outfit};
use crate::routines::{Activity, Routine, Shift};
use crate::townsfolk;
use crate::vendors::Ware;

/// A heal potion, at twice ModernUO's price for a lesser one.
const HEAL_POTION: (&str, u32) = ("HealPotion", 30);

/// What the armorer sells: item type and price in gold. No shields: they stop no blow yet.
pub(crate) const ARMOR: [(&str, u32); 10] = [
    ("RingmailGloves", 93),
    ("RingmailLegs", 90),
    ("RingmailArms", 85),
    ("RingmailChest", 121),
    ("ChainCoif", 17),
    ("ChainLegs", 149),
    ("ChainChest", 143),
    ("Bascinet", 18),
    ("Helmet", 31),
    ("NorseHelm", 18),
];

/// What the weaponsmith sells, with the tools of the trades beside the weapons.
pub(crate) const WEAPONS: [(&str, u32); 16] = [
    ("Dagger", 21),
    ("Katana", 33),
    ("Longsword", 55),
    ("VikingSword", 55),
    ("Kryss", 32),
    ("Spear", 31),
    ("Mace", 28),
    ("WarHammer", 25),
    ("QuarterStaff", 19),
    ("Axe", 40),
    ("BattleAxe", 26),
    ("Bardiche", 60),
    ("SmithHammer", 21),
    ("Pickaxe", 25),
    ("Hatchet", 25),
    ("Saw", 15),
];

/// What the apothecary sells, with the alchemist's tool beside the potions.
pub(crate) const SUPPLIES: [(&str, u32); 7] = [
    (crate::uses::BANDAGE_TYPE, 5),
    HEAL_POTION,
    ("RefreshPotion", 15),
    ("CurePotion", 15),
    (crate::alchemy::MORTAR, 8),
    ("BreadLoaf", 6),
    ("CookedBird", 17),
];

/// Units of each ware after a restock, as ModernUO's shops mostly have, and of the supplies,
/// which an explorer buys by the dozen.
pub(crate) const STOCK: u16 = 20;
pub(crate) const SUPPLY_STOCK: u16 = 200;

/// Someone who keeps a post on the plaza: key (RFC-0053), name, role, offset of the post from the plaza's
/// middle, wares and their stock.
type Resident = (
    &'static str,
    &'static str,
    NpcRole,
    (i16, i16),
    &'static [(&'static str, u32)],
    u16,
);

/// The townsfolk: who serves explorers for stones to the north, who trades to the south.
/// Vendors stand further apart than one hears "buy" from the next.
const RESIDENTS: [Resident; 10] = [
    (
        "priest",
        "Ilda the priest",
        NpcRole::Priest,
        (-2, -4),
        &[],
        0,
    ),
    (
        "innkeeper",
        "Tobias the innkeeper",
        NpcRole::Innkeeper,
        (2, -4),
        &[],
        0,
    ),
    (
        "tax_collector",
        "Odo the Crown's collector",
        NpcRole::TaxCollector,
        (0, -4),
        &[],
        0,
    ),
    (
        "blacksmith",
        "Brom the blacksmith",
        NpcRole::Blacksmith,
        (4, -4),
        &[],
        0,
    ),
    (
        "stablemaster",
        "Hugo the stablemaster",
        NpcRole::Stablemaster,
        (-4, -4),
        &[],
        0,
    ),
    (
        "exchange_broker",
        "Livia the exchange broker",
        NpcRole::ExchangeBroker,
        (-2, 4),
        &[],
        0,
    ),
    ("banker", "Ruy the banker", NpcRole::Banker, (2, 4), &[], 0),
    (
        "armorer",
        "Petra the armorer",
        NpcRole::Vendor,
        (-6, 5),
        &ARMOR,
        STOCK,
    ),
    (
        "weaponsmith",
        "Goran the weaponsmith",
        NpcRole::Vendor,
        (0, 6),
        &WEAPONS,
        STOCK,
    ),
    (
        "apothecary",
        "Nadia the apothecary",
        NpcRole::Vendor,
        (6, 5),
        &SUPPLIES,
        SUPPLY_STOCK,
    ),
];

/// Which of the townsfolk think before they speak to who comes near (RFC-0018), by key (RFC-0053):
/// the few whose posts everyone passes.
const THINKERS: [&str; 3] = ["weaponsmith", "priest", "innkeeper"];

/// The town's anvil and forge, by Brom's post: whoever stands between them reaches both.
const WORKSHOP: [(&str, &str, u16, (i16, i16)); 2] = [
    ("TownAnvil", "anvil", 0x0FAF, (6, -5)),
    ("TownForge", "forge", 0x0FB1, (6, -3)),
];

/// What a shop sells: item types and prices, `stock` of each.
pub(crate) fn wares(sold: &[(&str, u32)], stock: u16) -> Vec<Ware> {
    sold.iter()
        .map(|&(item_type, price)| Ware {
            item_type: item_type.to_string(),
            price,
            stock,
        })
        .collect()
}

/// Where the townsfolk sit at the inn, a few steps behind the innkeeper and near enough to hear
/// each other: one seat each, in the order of [`DAYS`].
const SEATS: [(i16, i16); 9] = [
    (0, -9),
    (4, -9),
    (1, -8),
    (3, -8),
    (0, -11),
    (4, -11),
    (1, -12),
    (3, -12),
    (2, -10),
];

/// A day: whose it is and what else it is called; when it eats, sits with the others and sleeps,
/// from and until, in hours; and where it sleeps, by the plaza's edge.
type Day = (
    &'static str,
    &'static [&'static str],
    [(u16, u16); 3],
    (i16, i16),
);

/// The days of those who leave their posts for a meal, the evening and the night. They
/// eat in turns, and not at noon: a portal to the Labyrinth opens about then on Rafdonia's own
/// land, and explorers come before lunch. The innkeeper's day is in [`routines`].
const DAYS: [Day; 9] = [
    (
        "priest",
        &["sacerdotisa", "sacerdote", "padre", "templo", "priest"],
        [(14, 15), (20, 22), (23, 5)],
        (-6, -20),
    ),
    (
        "tax_collector",
        &["cobrador", "coletor", "imposto", "collector"],
        [(10, 11), (18, 22), (22, 7)],
        (0, -20),
    ),
    (
        "blacksmith",
        &["ferreiro", "ferreira", "forja", "blacksmith"],
        [(15, 16), (19, 22), (22, 6)],
        (12, -20),
    ),
    (
        "stablemaster",
        &["estabulo", "cavalarico", "estribeiro", "stablemaster"],
        [(16, 17), (19, 21), (21, 5)],
        (-12, -20),
    ),
    (
        "exchange_broker",
        &["cambista", "cambio", "corretora", "corretor", "broker"],
        [(10, 11), (18, 21), (22, 7)],
        (-6, 20),
    ),
    (
        "banker",
        &["banqueiro", "banqueira", "banco", "banker", "bank"],
        [(14, 15), (19, 22), (23, 6)],
        (6, 20),
    ),
    (
        "armorer",
        &["armadura", "armaduras", "armeiro", "armeira", "armorer"],
        [(15, 16), (19, 22), (22, 6)],
        (-14, 20),
    ),
    (
        "weaponsmith",
        &["arma", "armas", "weaponsmith"],
        [(16, 17), (20, 23), (23, 7)],
        (0, 20),
    ),
    (
        "apothecary",
        &["botica", "boticario", "boticaria", "pocoes", "apothecary"],
        [(14, 15), (18, 21), (21, 6)],
        (14, 20),
    ),
];

/// The day of everybody on the plaza, whose tiles `at` gives. The inn is open late: its keeper
/// sees to the shops in the afternoon and sleeps there from 3 to 9.
fn routines(at: impl Fn((i16, i16)) -> Point3D) -> Vec<Routine> {
    let shift = |activity, (from, until): (u16, u16), place| Shift {
        activity,
        from: from * 60,
        until: until * 60,
        at: at(place),
    };
    let called = |names: &[&str]| names.iter().map(ToString::to_string).collect();
    let mut routines: Vec<Routine> = DAYS
        .iter()
        .zip(SEATS)
        .map(
            |(&(who, names, [eats, sits, sleeps], home), seat)| Routine {
                who: who.to_string(),
                home: None,
                keeps: Activity::Work,
                called: called(names),
                shifts: vec![
                    shift(Activity::Eat, eats, seat),
                    shift(Activity::Company, sits, seat),
                    shift(Activity::Sleep, sleeps, home),
                ],
            },
        )
        .collect();
    routines.push(Routine {
        who: "innkeeper".to_string(),
        home: None,
        keeps: Activity::Work,
        called: called(&["estalajadeiro", "estalagem", "taverna", "innkeeper", "inn"]),
        shifts: vec![
            shift(Activity::Errand, (17, 18), (3, 8)),
            shift(Activity::Sleep, (3, 9), (2, -5)),
        ],
    });
    routines
}

/// Plays the plaza of Rafdonia, with its middle at `plaza` on facet 0: characters are explorers,
/// the Labyrinth's Blue and Red portals stand three tiles west and east, the townsfolk keep
/// their posts north and south, and the town's anvil and forge stand. When the island is grown
/// ([`ShardConfig::rafdonia`]), the city's shops and public buildings are kept too
/// (`townsfolk.rs`) and herds to tame graze in the wild ring. A few of the townsfolk think,
/// unless the config says who does ([`ShardConfig::minds`]).
pub fn play_rafdonia_plaza(config: &mut ShardConfig, plaza: Point3D) {
    let facet = Facet::Felucca;
    let at = |(dx, dy): (i16, i16)| {
        Point3D::new(
            plaza.x.saturating_add_signed(dx),
            plaza.y.saturating_add_signed(dy),
            plaza.z,
        )
    };
    config.explorers = true;
    if let Some(island) = config.rafdonia.clone() {
        config.creatures.extend(rafdonia_fauna(&island));
    }
    config.labyrinth = Some(LabyrinthPlaza {
        facet,
        blue_at: at((-3, 0)),
        red_at: at((3, 0)),
    });
    for (key, name, role, post, sold, stock) in RESIDENTS {
        config.npcs.push(NpcSpawn {
            name: name.to_string(),
            key: RuleKey::of(key),
            role: Some(role),
            body: 0x0190,
            hue: 0x83EA,
            facet,
            home: at(post),
            range: 0,
            outfit: default_outfit(0x0190),
            sells: wares(sold, stock),
            buys: Vec::new(),
        });
    }
    if !config.keep_posts {
        config.routines = routines(at);
    }
    let thinkers = || THINKERS.map(str::to_string).to_vec();
    config.minds.who.get_or_insert_with(thinkers);
    for (item_type, name, graphic, place) in WORKSHOP {
        config.item_types.push(ItemType {
            item_type: item_type.to_string(),
            name: name.to_string(),
            graphic,
            hue: 0,
            weight: FIXED_WEIGHT,
        });
        config.items.push(ItemPlacement {
            item_type: item_type.to_string(),
            facet,
            at: at(place),
            amount: 1,
            hue: None,
        });
    }
    if let Some(island) = config.rafdonia.clone() {
        townsfolk::open_the_city(config, &island);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plaza_file::{Offset, Plaza};

    /// `data/rafdonia/plaza.toml` says what the tables of this file say, entry by entry
    /// (RFC-0055 step 5a). It goes with them.
    #[test]
    fn the_file_says_what_the_tables_say() -> Result<(), String> {
        let Plaza {
            people,
            item_types,
            items,
            ..
        } = &crate::Content::test_embedded().plaza;

        assert_eq!(people.len(), RESIDENTS.len());
        for (person, (key, name, role, at, sold, stock)) in people.iter().zip(RESIDENTS) {
            let expected = NpcSpawn {
                name: name.to_string(),
                key: RuleKey::of(key),
                role: Some(role),
                body: 0x0190,
                hue: 0x83EA,
                facet: Facet::Felucca,
                home: Point3D::new(0, 0, 0),
                range: 0,
                outfit: default_outfit(0x0190),
                sells: wares(sold, stock),
                buys: Vec::new(),
            };
            assert_eq!(person.npc, expected);
            assert_eq!(person.at, at, "{key}");
            assert_eq!(person.thinks, THINKERS.contains(&key), "{key}");
        }

        let middle = Point3D::new(1200, 1200, 0);
        let at = |offset: Offset| crate::plaza_file::place(middle, offset);
        let days = routines(at);
        assert_eq!(days.len(), people.len());
        for day in days {
            let person = people.iter().find(|it| it.npc.key.as_str() == day.who);
            let person = person.ok_or_else(|| format!("no {}", day.who))?;
            assert_eq!(person.called, day.called, "{}", day.who);
            let shifts: Vec<Shift> = (person.day.iter())
                .map(|it| Shift {
                    activity: it.activity,
                    from: it.from * 60,
                    until: it.until * 60,
                    at: at(it.at),
                })
                .collect();
            assert_eq!(shifts, day.shifts, "{}", day.who);
        }

        assert_eq!((item_types.len(), items.len()), (2, 2));
        for (nth, (item_type, name, graphic, at)) in WORKSHOP.into_iter().enumerate() {
            let expected = ItemType {
                item_type: item_type.to_string(),
                name: name.to_string(),
                graphic,
                hue: 0,
                weight: FIXED_WEIGHT,
            };
            assert_eq!(item_types[nth], expected);
            assert_eq!(items[nth], (item_type.to_string(), at));
        }
        Ok(())
    }
}
