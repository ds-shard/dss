//! The Labyrinth's first floor (RFC-0033 §2–3, §7): its creatures, the essence kind each
//! leaves, the magic stones in their corpses, and the resonance drop curve
//! `P(n) = p0 × (1 + n / K)`.
//!
//! **Every number here is provisional** (Clara, 2026-12-20): stats, counts, grades, soul
//! costs, `K` and the fade time are placeholders to play with until the RFC sets them, kept
//! in this one file so they are easy to change. `p0` = 1% and the 5% cap are hers. They are shard rules: the spawner and the
//! kill hook turn them into logged commands, so a replay never reads them.

use uo_ecsr::{
    CreatureStats, DamageRange, EssenceColor, EssenceProps, GameCommand, MobileSnapshot, Stats,
    Temper,
};
use uo_types::{Point3D, Serial};

use crate::creatures::{CreatureSpawn, mix};
use crate::loot::Loot;
use crate::state::ShardState;

/// `p0`, the drop chance of a species' first kill, in hundredths of a percent: 1%.
pub(crate) const DROP_P0_BASIS_POINTS: u32 = 100;
/// `K`, the kills of one species that double the drop chance.
pub(crate) const DROP_K: u32 = 20;
/// The drop chance never passes this, in hundredths of a percent: 5%.
pub(crate) const DROP_CAP_BASIS_POINTS: u32 = 500;
/// How long an essence lies on the floor before it fades: 5 minutes at 20 Hz.
pub(crate) const ESSENCE_FADE_TICKS: u64 = 6_000;
/// The floor-1 tile the creatures gather around and explorers arrive at, and how far the
/// creatures spread. Until floor 1 has a map of its own it borrows a walkable spot of its
/// facet's client map (Trammel's Britain).
pub(crate) const FLOOR1_HOME: Point3D = Point3D::new(1495, 1629, 10);
const FLOOR1_RANGE: u8 = 40;

/// Item type of the grade-9 magic stones floor-1 creatures leave in their corpses.
pub(crate) const MAGIC_STONE: &str = "MagicStone";

/// The command that defines [`MAGIC_STONE`]: a weightless grade-9 stone, counted by the unit.
pub(crate) fn magic_stone_type() -> GameCommand {
    GameCommand::DefineMagicStone {
        item_type: MAGIC_STONE.to_string(),
        name: "magic stone".to_string(),
        graphic: 0x0F10,
        hue: 0,
        weight: 0,
        grade: 9,
    }
}

/// One floor-1 species: its creature and the essence it leaves.
struct Species {
    name: &'static str,
    body: u16,
    count: u16,
    temper: Temper,
    hits: u16,
    stats: [u16; 3],
    damage: [u16; 2],
    essence: &'static str,
    grade: u8,
    color: EssenceColor,
    guardian: bool,
    passive_id: u16,
    active_id: u16,
    soul_cost: u16,
    /// Magic stones in its corpse, fewest and most.
    stones: [u16; 2],
}

/// The floor-1 bestiary (RFC-0033 §7 front 5). Provisional.
const SPECIES: [Species; 5] = [
    Species {
        name: "a goblin",
        body: 0x0011,
        count: 8,
        temper: Temper::Aggressive,
        hits: 40,
        stats: [40, 30, 15],
        damage: [3, 7],
        essence: "Essence_Goblin_Green",
        grade: 9,
        color: EssenceColor::Green,
        guardian: false,
        passive_id: 1,
        active_id: 1,
        soul_cost: 3,
        stones: [1, 3],
    },
    Species {
        name: "a gnome",
        body: 0x0033,
        count: 6,
        temper: Temper::Calm,
        hits: 25,
        stats: [20, 40, 30],
        damage: [2, 5],
        essence: "Essence_Gnome_Yellow",
        grade: 9,
        color: EssenceColor::Yellow,
        guardian: false,
        passive_id: 2,
        active_id: 2,
        soul_cost: 2,
        stones: [1, 2],
    },
    Species {
        name: "a ghoul",
        body: 0x0099,
        count: 5,
        temper: Temper::Aggressive,
        hits: 60,
        stats: [55, 25, 10],
        damage: [5, 10],
        essence: "Essence_Ghoul_Black",
        grade: 9,
        color: EssenceColor::Black,
        guardian: false,
        passive_id: 3,
        active_id: 3,
        soul_cost: 5,
        stones: [2, 4],
    },
    Species {
        name: "a blade wolf",
        body: 0x00E1,
        count: 4,
        temper: Temper::Aggressive,
        hits: 70,
        stats: [60, 70, 20],
        damage: [6, 12],
        essence: "Essence_BladeWolf_White",
        grade: 9,
        color: EssenceColor::White,
        guardian: false,
        passive_id: 4,
        active_id: 4,
        soul_cost: 6,
        stones: [3, 5],
    },
    Species {
        name: "the Deathfiend",
        body: 0x0009,
        count: 1,
        temper: Temper::Aggressive,
        hits: 400,
        stats: [150, 80, 80],
        damage: [15, 25],
        essence: "Essence_Deathfiend_Red",
        grade: 8,
        color: EssenceColor::Red,
        guardian: true,
        passive_id: 5,
        active_id: 5,
        soul_cost: 12,
        stones: [40, 60],
    },
];

/// The spawn rules of the floor-1 creatures, added when the shard runs explorers.
pub(crate) fn creatures() -> Vec<CreatureSpawn> {
    let Some(facet) = uo_ecsr::floor_facet(1) else {
        return Vec::new();
    };
    SPECIES
        .iter()
        .map(|species| CreatureSpawn {
            name: species.name.to_string(),
            body: species.body,
            hue: 0,
            temper: species.temper,
            facet,
            home: FLOOR1_HOME,
            range: FLOOR1_RANGE,
            count: species.count,
            loot: vec![Loot {
                item_type: MAGIC_STONE.to_string(),
                chance: 100,
                min: species.stones[0],
                max: species.stones[1],
            }],
            stats: Some(CreatureStats {
                hits: species.hits,
                stats: Stats {
                    str_val: species.stats[0],
                    dex_val: species.stats[1],
                    int_val: species.stats[2],
                },
                damage: DamageRange {
                    min: species.damage[0],
                    max: species.damage[1],
                },
                skills: Vec::new(),
            }),
            poison: None,
        })
        .collect()
}

/// The drop chance after `kills` earlier kills of the species, in hundredths of a percent:
/// `p0 × (1 + n / K)`, capped.
pub(crate) fn drop_chance(kills: u32) -> u32 {
    let chance = DROP_P0_BASIS_POINTS.saturating_mul(DROP_K.saturating_add(kills)) / DROP_K;
    chance.min(DROP_CAP_BASIS_POINTS)
}

fn species_named(name: &str) -> Option<&'static Species> {
    SPECIES.iter().find(|species| species.name == name)
}

fn essence_props(species: &Species) -> EssenceProps {
    EssenceProps {
        grade: species.grade,
        color: species.color,
        is_guardian: species.guardian,
        passive_id: species.passive_id,
        active_ids: [species.active_id, 0, 0, 0],
        soul_cost: species.soul_cost,
    }
}

impl ShardState {
    /// After `explorer` kills the floor-1 creature `fallen`, whose corpse is `corpse`, however it
    /// did ([`Self::fall`]): the kill is counted for its species, and the curve may lay its
    /// essence on the corpse's tile. The species is keyed by its essence kind, which is defined
    /// on first need. Someone dead for good by the time its poison kills earns neither.
    pub(crate) async fn floor1_kill(
        &mut self,
        explorer: Serial,
        fallen: &MobileSnapshot,
        corpse: Serial,
    ) {
        if !self.config.explorers || !self.world.is_explorer(explorer) {
            return;
        }
        let Some(species) = species_named(&fallen.name) else {
            return;
        };
        if self.world.prefab_definition(species.essence).is_none() {
            let _ = self.apply_command(GameCommand::DefineEssence {
                name: species.essence.to_string(),
                props: essence_props(species),
                graphic: 0x1F1C,
                hue: 0,
            });
        }
        let kills = self
            .world
            .species_kills(explorer, species.essence)
            .unwrap_or(0);
        let count = GameCommand::CountSpeciesKill {
            explorer,
            species_prefab: species.essence.to_string(),
        };
        if self.apply_command(count).is_err() {
            return;
        }
        // The planner's roll, as for loot: hashed from the corpse and the tick, never replayed.
        let roll = mix(u64::from(corpse.raw()) ^ self.tick.rotate_left(17)) % 10_000;
        if roll < u64::from(drop_chance(kills))
            && let Ok(Some(essence)) = self.apply_command(GameCommand::SpawnEssenceDrop {
                prefab: species.essence.to_string(),
                facet: fallen.facet,
                pos: fallen.pos,
                expires_tick: self.tick.saturating_add(ESSENCE_FADE_TICKS),
            })
        {
            self.announce_item(essence).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_starts_at_p0_doubles_after_k_kills_and_is_capped() {
        assert_eq!(drop_chance(0), 100);
        assert_eq!(drop_chance(DROP_K), 200);
        assert_eq!(drop_chance(10_000), DROP_CAP_BASIS_POINTS);
    }

    #[test]
    fn every_species_lives_on_floor_1_and_its_essence_has_a_valid_grade() {
        let rules = creatures();
        assert_eq!(rules.len(), SPECIES.len());
        assert!(
            rules
                .iter()
                .all(|rule| Some(rule.facet) == uo_ecsr::floor_facet(1))
        );
        assert!(
            SPECIES
                .iter()
                .all(|s| (uo_ecsr::GRADE_HIGHEST..=uo_ecsr::GRADE_LOWEST).contains(&s.grade))
        );
        assert_eq!(uo_types::Facet::from_id(1), uo_ecsr::floor_facet(1));
    }
}
