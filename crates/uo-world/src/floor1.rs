//! The Labyrinth's first floor (RFC-0033 §2–3, §7): its creatures, the essence kind each
//! leaves, the magic stones in their corpses, and the resonance drop curve
//! `P(n) = p0 × (1 + n / K)`.
//!
//! The creatures rise with a cycle and only then (RFC-0043 §5): the one before leaves nothing
//! loose, every rule rises at its full count, a few a tick, and whoever dies or is tamed is not
//! replaced until the next cycle, so a cycle's magic stones have an end. Nothing keeps track of
//! how far that got: which creatures rise on a tick follows from the tick the cycle started
//! ([`risen_by`]), so a restart goes on where the log stopped and brings nobody back. The veins
//! of tier ore ([`VEINS`], laid by `lodes.rs`) come and go with them (RFC-0044).
//!
//! The species themselves (stats, counts, loot, their essences and the magic stone) are in the
//! Labyrinth's catalog, `data/labyrinth/floors_1_2.toml` ([`crate::catalog`]); this file keeps
//! where they live, the veins and the curve. **Every number is provisional** (Clara,
//! 2026-12-20): `K` and the fade time here too, placeholders to play with until the RFC sets
//! them. `p0` = 1% and the 5% cap are hers. The veins and the ore in bodies are not: they were
//! picked to build RFC-0044. They are all shard rules: the start of a cycle and the kill hook
//! turn them into logged commands, so a replay never reads them.

use uo_data::ClientData;
use uo_ecsr::{GameCommand, MobileSnapshot};
use uo_types::{Notoriety, Point3D, Serial};

use crate::catalog::{Place, catalog};
use crate::config::ShardConfig;
use crate::creatures::{self, CreatureSpawn, MAX_SPAWNS_PER_TICK, mix};
use crate::metal_tiers::MetalTier;
use crate::portals::ARRIVAL_SPREAD;
use crate::state::ShardState;

/// `p0`, the drop chance of a species' first kill, in hundredths of a percent: 1%.
pub(crate) const DROP_P0_BASIS_POINTS: u32 = 100;
/// `K`, the kills of one species that double the drop chance.
pub(crate) const DROP_K: u32 = 20;
/// The drop chance never passes this, in hundredths of a percent: 5%.
pub(crate) const DROP_CAP_BASIS_POINTS: u32 = 500;
/// How long an essence lies on the floor before it fades: 5 minutes at 20 Hz.
pub(crate) const ESSENCE_FADE_TICKS: u64 = 6_000;
/// The floor-1 tile the creatures gather around and explorers arrive at, and how far the floor
/// reaches from it: where its veins may lie (each species' own spread is its `range` in the
/// catalog). Until floor 1 has a map of its own it borrows a walkable spot of its
/// facet's client map (Trammel's Britain).
pub(crate) const FLOOR1_HOME: Point3D = Point3D::new(1495, 1629, 10);
const FLOOR1_RANGE: u8 = 40;

/// How many veins a cycle lays on the first floor. Their metals follow the shares of the
/// floor's rock, iron left out (`veins.rs`).
pub(crate) const VEINS: u16 = 8;
/// Ore in a laid vein of each metal, least and most.
pub(crate) const VEIN_ORE: [(MetalTier, [u16; 2]); 3] = [
    (MetalTier::Steel, [8, 12]),
    (MetalTier::Lythinium, [3, 5]),
    (MetalTier::Iridium, [2, 3]),
];
/// Nearest and farthest a vein lies from [`FLOOR1_HOME`], in tiles: past wherever explorers
/// arrive, so past the monument, the rift and the portals too, and among the creatures.
pub(crate) const VEIN_DISTANCE: [u16; 2] = [ARRIVAL_SPREAD + 1, FLOOR1_RANGE as u16];

/// Item type of the magic stones floor-1 creatures leave in their corpses. The catalog defines
/// it; the name is fixed because the temple, the tax and the rift count stones by it.
pub(crate) const MAGIC_STONE: &str = "MagicStone";

/// The command that defines [`MAGIC_STONE`], as the catalog writes it: a grade-9 stone, counted
/// by the unit.
pub(crate) fn magic_stone_type() -> GameCommand {
    catalog().define_magic_stone()
}

/// The spawn rules of the floor-1 creatures, added when the shard runs explorers. They rise with
/// each cycle ([`rises_with_a_cycle`]).
pub(crate) fn creatures() -> Vec<CreatureSpawn> {
    let Some(facet) = uo_ecsr::floor_facet(1) else {
        return Vec::new();
    };
    catalog()
        .creatures_of(1, Place::Floor)
        .map(|species| species.spawn_at(facet, FLOOR1_HOME))
        .collect()
}

/// Whether the creatures of `rule` rise only with a cycle: those of the first floor, on a shard
/// that plays the Labyrinth. The spawner of `creatures.rs` keeps all others up.
pub(crate) fn rises_with_a_cycle(config: &ShardConfig, rule: &CreatureSpawn) -> bool {
    (config.explorers || config.labyrinth.is_some()) && Some(rule.facet) == uo_ecsr::floor_facet(1)
}

/// The creatures of `rules` that rise `since` ticks into a cycle: counting every creature of
/// every rule in order, the first [`MAX_SPAWNS_PER_TICK`] rise as it starts, the next ones a
/// tick later, and so on until all have. How many live has no part in it.
fn risen_by<'a>(
    terrain: Option<&ClientData>,
    rules: impl Iterator<Item = &'a CreatureSpawn>,
    since: u64,
    tick: u64,
) -> Vec<GameCommand> {
    let before = usize::try_from(since)
        .unwrap_or(usize::MAX)
        .saturating_mul(MAX_SPAWNS_PER_TICK);
    rules
        .flat_map(|rule| std::iter::repeat_n(rule, usize::from(rule.count)))
        .enumerate()
        .skip(before)
        .take(MAX_SPAWNS_PER_TICK)
        .filter_map(|(place, rule)| {
            let home = creatures::standable_home(terrain, rule)?;
            let seed = mix(mix(tick) ^ place as u64);
            Some(creatures::birth(terrain, rule, home, seed))
        })
        .collect()
}

/// The drop chance after `kills` earlier kills of the species, in hundredths of a percent:
/// `p0 × (1 + n / K)`, capped.
pub(crate) fn drop_chance(kills: u32) -> u32 {
    let chance = DROP_P0_BASIS_POINTS.saturating_mul(DROP_K.saturating_add(kills)) / DROP_K;
    chance.min(DROP_CAP_BASIS_POINTS)
}

/// The essence kind the floor-1 species named `name` leaves, if it is one and leaves any.
fn essence_of(name: &str) -> Option<&'static str> {
    catalog()
        .creatures_of(1, Place::Floor)
        .find(|species| species.name() == name)
        .and_then(|species| species.essence.as_deref())
}

impl ShardState {
    /// Sends away the creatures the cycle before left loose on the first floor: every one with
    /// no master, however it came there, and what is left of its veins. The people the shard
    /// keeps at a post stay (RFC-0026).
    pub(crate) async fn clear_floor1(&mut self) {
        self.clear_veins().await;
        let floor = uo_ecsr::floor_facet(1);
        for (mobile, _) in self.world.creatures() {
            let there = self.world.mobile_snapshot(mobile).is_ok_and(|creature| {
                Some(creature.facet) == floor && creature.notoriety != Notoriety::Invulnerable
            });
            if there && self.world.controlled_by(mobile).is_none() {
                self.remove_from_others_view(mobile).await;
                let _ = self.apply_command(GameCommand::DespawnCreature { mobile });
            }
        }
    }

    /// The creatures of the first floor that rise on this tick of the cycle that started at
    /// `start_tick` ([`risen_by`]) and the vein it lays, shown to whoever is there.
    pub(crate) async fn raise_floor1(&mut self, start_tick: u64) {
        // The tick this one is logged as, as `start_tick` was (`CommandRules::tick`).
        let Some(since) = self.tick.saturating_add(1).checked_sub(start_tick) else {
            return;
        };
        let rules = &self.config.creatures;
        let risen = risen_by(
            self.config.terrain.as_deref(),
            rules
                .iter()
                .filter(|rule| rises_with_a_cycle(&self.config, rule)),
            since,
            self.tick,
        );
        for command in risen {
            if let Ok(Some(creature)) = self.apply_command(command) {
                self.announce_arrival(creature).await;
            }
        }
        self.lay_vein(start_tick, since).await;
    }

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
        let Some(essence) = essence_of(&fallen.name) else {
            return;
        };
        if self.world.prefab_definition(essence).is_none()
            && let Some(kind) = catalog().essence(essence)
        {
            let _ = self.apply_command(kind.define());
        }
        let kills = self.world.species_kills(explorer, essence).unwrap_or(0);
        let count = GameCommand::CountSpeciesKill {
            explorer,
            species_prefab: essence.to_string(),
        };
        if self.apply_command(count).is_err() {
            return;
        }
        // The planner's roll, as for loot: hashed from the corpse and the tick, never replayed.
        let roll = mix(u64::from(corpse.raw()) ^ self.tick.rotate_left(17)) % 10_000;
        if roll < u64::from(drop_chance(kills))
            && let Ok(Some(essence)) = self.apply_command(GameCommand::SpawnEssenceDrop {
                prefab: essence.to_string(),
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
        assert_eq!(rules.len(), catalog().creatures_of(1, Place::Floor).count());
        assert!(!rules.is_empty());
        // None of them spreads past the floor's reach, where the veins lie.
        assert!(rules.iter().all(|rule| rule.range <= FLOOR1_RANGE));
        assert!(
            rules
                .iter()
                .all(|rule| Some(rule.facet) == uo_ecsr::floor_facet(1))
        );
        // Every floor-1 species leaves an essence of a valid grade.
        assert!(catalog().creatures_of(1, Place::Floor).all(|species| {
            species
                .essence
                .as_deref()
                .and_then(|id| catalog().essence(id))
                .is_some_and(|kind| {
                    (uo_ecsr::GRADE_HIGHEST..=uo_ecsr::GRADE_LOWEST).contains(&kind.props.grade)
                })
        }));
        assert_eq!(uo_types::Facet::from_id(1), uo_ecsr::floor_facet(1));
    }
}
