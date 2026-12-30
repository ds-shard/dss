//! Rafdonia's Dimensional Plaza (RFC-0033 §2.2, §6, §7 fronts 6 and 7): the Labyrinth's portals,
//! the townsfolk who serve explorers, and the forge of the town.
//!
//! This is where an expedition ends and the next begins, so all an explorer needs between the
//! two is a few steps away: the Exchange House turns magic stones into gold, the bank keeps what
//! should not go below, and the shops turn gold into weapons, armor, bandages and potions.
//!
//! Who they are, where they stand, what they sell and how they spend the day is in
//! `data/rafdonia/plaza.toml` ([`crate::plaza_file`]); this file puts it around a plaza.

use std::sync::Arc;

use uo_types::{Facet, Point3D};

use crate::config::{LabyrinthPlaza, ShardConfig};
use crate::fauna::rafdonia_fauna;
use crate::items::ItemPlacement;
use crate::npcs::NpcSpawn;
use crate::plaza_file::{Offset, Resident};
use crate::routines::{Activity, Routine, Shift};
use crate::townsfolk;

/// The day of `person`, whose tiles `at` gives; `None` for one who never leaves its post.
fn routine(person: &Resident, at: impl Fn(Offset) -> Point3D) -> Option<Routine> {
    let shifts = person.day.iter().map(|outing| Shift {
        activity: outing.activity,
        from: outing.from * 60,
        until: outing.until * 60,
        at: at(outing.at),
    });
    (!person.day.is_empty()).then(|| Routine {
        who: person.npc.key.as_str().to_string(),
        home: None,
        keeps: Activity::Work,
        called: person.called.clone(),
        shifts: shifts.collect(),
    })
}

/// Plays the plaza of Rafdonia, with its middle at `plaza` on facet 0: characters are explorers,
/// the Labyrinth's Blue and Red portals stand three tiles west and east, the townsfolk of
/// [`ShardConfig::content`] keep their posts north and south, and the town's anvil and forge
/// stand. When the island is grown ([`ShardConfig::rafdonia`]), the city's shops and public
/// buildings are kept too (`townsfolk.rs`) and herds to tame graze in the wild ring. A few of the
/// townsfolk think, unless the config says who does ([`ShardConfig::minds`]).
pub fn play_rafdonia_plaza(config: &mut ShardConfig, plaza: Point3D) {
    let facet = Facet::Felucca;
    let at = |(dx, dy): Offset| {
        Point3D::new(
            plaza.x.saturating_add_signed(dx),
            plaza.y.saturating_add_signed(dy),
            plaza.z,
        )
    };
    let content = Arc::clone(&config.content);
    let town = &content.plaza;
    config.explorers = true;
    if let Some(island) = config.rafdonia.clone() {
        config.creatures.extend(rafdonia_fauna(town, &island));
    }
    config.labyrinth = Some(LabyrinthPlaza {
        facet,
        blue_at: at((-3, 0)),
        red_at: at((3, 0)),
    });
    config.npcs.extend(town.people.iter().map(|it| NpcSpawn {
        facet,
        home: at(it.at),
        ..it.npc.clone()
    }));
    if !config.keep_posts {
        let days = town.people.iter().filter_map(|it| routine(it, at));
        config.routines = days.collect();
    }
    config.minds.who.get_or_insert_with(|| {
        let thinkers = town.people.iter().filter(|it| it.thinks);
        thinkers.map(|it| it.npc.key.as_str().to_string()).collect()
    });
    config.item_types.extend(town.item_types.iter().cloned());
    let things = town.items.iter().map(|(item_type, place)| ItemPlacement {
        item_type: item_type.clone(),
        facet,
        at: at(*place),
        amount: 1,
        hue: None,
    });
    config.items.extend(things);
    if let Some(island) = config.rafdonia.clone() {
        townsfolk::open_the_city(config, &island);
    }
}
