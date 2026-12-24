//! The shard a `uo-server` with no config at all plays: its built-in creatures.

use uo_types::{Facet, Point3D};
use uo_world::{CreatureSpawn, CreatureStats, DamageRange, Loot, Stats, Temper};

/// The creatures of a shard whose config has no `creatures` key: timid rabbits, calm cats and
/// horses to tame and ride (RFC-0032) a few steps from where a new character is born (`uo_world::DEFAULT_SPAWN_POS`), so there
/// is something to fight (RFC-0023) on a shard started with no config at all, and aggressive
/// skeletons and zombies (RFC-0020 §5) in Britain's cemetery, about 150 tiles north-west of
/// the birth tile, so a new character meets them only when it goes looking. The undead carry
/// a little gold (RFC-0023 §8). Each is made of ModernUO's hits, attributes, damage and skills
/// for the same creature, at the middle of its ranges (RFC-0023 §11).
pub(crate) fn default_creatures() -> Vec<CreatureSpawn> {
    const WRESTLING: u16 = uo_types::skill_ids::BRIGA;
    const TACTICS: u16 = uo_types::skill_ids::TATICA_COMBATE;
    let gold = |min, max| {
        vec![Loot {
            item_type: uo_world::GOLD.to_string(),
            chance: 100,
            min,
            max,
        }]
    };
    let rule = |name: &str, body, x, y, range, count, temper, stats| CreatureSpawn {
        name: name.to_string(),
        body,
        hue: 0,
        temper,
        facet: Facet::Felucca,
        home: Point3D::new(x, y, 10),
        range,
        count,
        loot: Vec::new(),
        stats: Some(stats),
        poison: None,
    };
    // Resisting Spells, Tactics and Wrestling, in tenths, as ModernUO gives them. Resisting
    // Spells has no catalog skill yet (RFC-0046), so only the other two are kept.
    let made =
        |hits, str_val, dex_val, int_val, [min, max]: [u16; 2], skills: [u16; 3]| CreatureStats {
            hits,
            stats: Stats {
                str_val,
                dex_val,
                int_val,
            },
            damage: DamageRange { min, max },
            skills: vec![(WRESTLING, skills[2]), (TACTICS, skills[1])],
        };
    vec![
        rule(
            "a rabbit",
            205,
            1500,
            1622,
            6,
            4,
            Temper::Timid,
            made(5, 8, 32, 10, [1, 1], [75, 75, 75]),
        ),
        rule(
            "a cat",
            201,
            1490,
            1634,
            4,
            2,
            Temper::Calm,
            made(6, 9, 35, 5, [1, 1], [50, 40, 50]),
        ),
        // Tamable and ridden (RFC-0032).
        rule(
            "a horse",
            200,
            1505,
            1636,
            6,
            2,
            Temper::Calm,
            made(36, 60, 65, 8, [3, 4], [275, 365, 365]),
        ),
        CreatureSpawn {
            loot: gold(10, 25),
            ..rule(
                "a skeleton",
                50,
                1367,
                1474,
                6,
                3,
                Temper::Aggressive,
                made(41, 68, 65, 28, [3, 7], [525, 525, 500]),
            )
        },
        CreatureSpawn {
            loot: gold(15, 35),
            ..rule(
                "a zombie",
                3,
                1367,
                1474,
                6,
                2,
                Temper::Aggressive,
                made(35, 58, 40, 33, [3, 7], [275, 425, 425]),
            )
        },
        // ModernUO's `GiantSpider`: its bite carries regular poison (RFC-0029 §6).
        CreatureSpawn {
            loot: gold(10, 30),
            poison: Some(1),
            ..rule(
                "a giant spider",
                28,
                1367,
                1474,
                6,
                1,
                Temper::Aggressive,
                made(53, 88, 85, 48, [5, 17], [325, 425, 575]),
            )
        },
    ]
}

/// Plays the plaza of Rafdonia by RFC-0033 (§2.2, §6): characters are explorers, the
/// Labyrinth's Blue and Red portals stand three tiles west and east of the plaza, a priest,
/// a collector, an innkeeper, a blacksmith and a stablemaster keep their posts four tiles north
/// of it, and herds to tame graze in the wild ring when the island is grown. The places are provisional.
pub(crate) fn play_rafdonia_plaza(config: &mut uo_world::ShardConfig, plaza: Point3D) {
    let at = |dx: i32, dy: i32| {
        let along =
            |base: u16, delta: i32| u16::try_from((i32::from(base) + delta).max(0)).unwrap_or(base);
        Point3D::new(along(plaza.x, dx), along(plaza.y, dy), plaza.z)
    };
    config.explorers = true;
    if let Some(island) = config.rafdonia.clone() {
        config.creatures.extend(uo_world::rafdonia_fauna(&island));
    }
    config.labyrinth = Some(uo_world::LabyrinthPlaza {
        facet: Facet::Felucca,
        blue_at: at(-3, 0),
        red_at: at(3, 0),
    });
    for (name, role, home) in [
        ("Ilda the priest", uo_world::NpcRole::Priest, at(-2, -4)),
        (
            "Tobias the innkeeper",
            uo_world::NpcRole::Innkeeper,
            at(2, -4),
        ),
        (
            "Odo the Crown's collector",
            uo_world::NpcRole::TaxCollector,
            at(0, -4),
        ),
        (
            "Brom the blacksmith",
            uo_world::NpcRole::Blacksmith,
            at(4, -4),
        ),
        (
            "Hugo the stablemaster",
            uo_world::NpcRole::Stablemaster,
            at(-4, -4),
        ),
    ] {
        config.npcs.push(uo_world::NpcSpawn {
            name: name.to_string(),
            role: Some(role),
            body: 0x0190,
            hue: 0x83EA,
            facet: Facet::Felucca,
            home,
            range: 0,
            outfit: uo_world::default_outfit(0x0190),
            sells: Vec::new(),
            buys: Vec::new(),
        });
    }
}

/// Hurries the Labyrinth, a test aid ([`uo_world::ShardConfig::labyrinth_hurry`]): each stretch
/// of its timetable lasts at most `ticks`. A shard that does not grow Rafdonia plays its plaza
/// at the birth tile, so a load run needs no client data. It is meant for a flat world: a
/// client's own maps have nothing where the first floor's places are.
pub(crate) fn hurry_labyrinth(config: &mut uo_world::ShardConfig, ticks: u16) {
    if config.labyrinth.is_none() {
        let (_, birth) = config.spawn;
        play_rafdonia_plaza(config, birth);
    }
    config.labyrinth_hurry = Some(ticks);
}
