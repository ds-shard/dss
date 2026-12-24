//! The Labyrinth's first floor (RFC-0033 §2–3, §7): its creatures, the essence kind each
//! leaves, the magic stones in their corpses, and the resonance drop curve
//! `P(n) = p0 × (1 + n / K)`.
//!
//! The creatures rise with a cycle and only then (RFC-0043 §5): the one before leaves nothing
//! loose, every rule rises at its full count, a few a tick, and whoever dies or is tamed is not
//! replaced until the next cycle, so a cycle's magic stones have an end. Nothing keeps track of
//! how far that got: which creatures rise on a tick follows from the tick the cycle started
//! ([`risen_by`]), so a restart goes on where the log stopped and brings nobody back. Ghouls
//! rise with them where explorers died for good in the cycle before ([`echo`]). The veins
//! of tier ore ([`VEINS`], laid by `lodes.rs`) come and go with them (RFC-0044).
//!
//! **Every number here is provisional** (Clara, 2026-12-20): stats, counts, grades, soul
//! costs, `K` and the fade time are placeholders to play with until the RFC sets them, kept
//! in this one file so they are easy to change. `p0` = 1% and the 5% cap are hers. The veins and
//! the ore in bodies are not: they were picked to build RFC-0044. They are all shard rules: the
//! start of a cycle and the kill hook turn them into logged commands, so a replay never reads
//! them. It does read the floor's land ([`map`]), as it reads any other terrain, and digs it
//! again from the seed the command that starts a cycle carries ([`land_of`]).

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, LazyLock};

use tracing::warn;
use uo_data::dungeon::{
    CycleEchoSummary, DungeonFacet, DungeonManifest, ManifestError, synthesize,
};
use uo_data::{BlockPos, ClientData};
use uo_ecsr::{
    CreatureStats, DamageRange, EcsrWorld, EssenceColor, EssenceProps, GameCommand, LabyrinthCycle,
    MobileSnapshot, Stats, Temper,
};
use uo_types::{Facet, Notoriety, Point3D, Serial};

use crate::bestiary::Page;
use crate::cavern::{self, Chamber};
use crate::config::ShardConfig;
use crate::creatures::{self, CreatureSpawn, MAX_SPAWNS_PER_TICK, mix};
use crate::gains;
use crate::loot::Loot;
use crate::metal_tiers::{MetalTier, ore_type_for};
use crate::state::ShardState;

/// `p0`, the drop chance of a species' first kill, in hundredths of a percent: 1%.
pub(crate) const DROP_P0_BASIS_POINTS: u32 = 100;
/// `K`, the kills of one species that double the drop chance.
pub(crate) const DROP_K: u32 = 20;
/// The drop chance never passes this, in hundredths of a percent: 5%.
pub(crate) const DROP_CAP_BASIS_POINTS: u32 = 500;
/// How long an essence lies on the floor before it fades: 5 minutes at 20 Hz.
pub(crate) const ESSENCE_FADE_TICKS: u64 = 6_000;
/// The middle of the floor and of its Monument Hall. Creatures, veins and explorers have places
/// of their own around it (`cavern.rs`).
pub(crate) const FLOOR1_HOME: Point3D = Point3D::new(1024, 1024, 0);

/// The plan of the citadel a rift leads to.
const CITADEL: &str = include_str!("../../../data/floors/bloody_citadel.toml");
/// The block of the facet the citadel's north-west corner lies on: east of the cavern, further
/// than anyone sees.
const CITADEL_BLOCK: BlockPos = BlockPos::new(288, 124);

/// The facet the floor lies on ([`uo_ecsr::floor_facet`] of 1).
const FLOOR1: Facet = Facet::Trammel;
/// Seeds tried for a cycle's floor before it takes the shape the shard opened it with. Of two
/// thousand tried by hand none was refused.
const TRIES: u64 = 8;

/// The land of facet 1: the cavern from its north-west corner on, the citadel apart to the east,
/// and void around both.
///
/// The chambers stand where they do for every `seed`; which tunnels join them, and which of
/// those fell in, is the seed's (RFC-0040 §2-3).
///
/// # Errors
/// The seed's cavern has a chamber nobody can reach, reported as
/// [`io::ErrorKind::InvalidData`].
pub(crate) fn map(seed: u64) -> io::Result<DungeonFacet> {
    let invalid = |err: &dyn std::fmt::Display| {
        io::Error::new(io::ErrorKind::InvalidData, format!("floor 1: {err}"))
    };
    let dig = |plan: Result<DungeonManifest, ManifestError>| {
        let plan = plan.map_err(|err| invalid(&err))?;
        synthesize(&plan, seed, &CycleEchoSummary::default()).map_err(|err| invalid(&err))
    };
    let cavern = dig(cavern::plan())?;
    let citadel = dig(DungeonManifest::from_toml(CITADEL))?;
    let (width, height) = FLOOR1.dimensions();
    DungeonFacet::new(width, height)
        .place(BlockPos::new(0, 0), cavern)
        .and_then(|floor| floor.place(CITADEL_BLOCK, citadel))
        .map_err(|err| invalid(&err))
}

/// `terrain` with the first floor dug from `seed`.
///
/// # Errors
/// As [`map`].
fn dug(terrain: &ClientData, seed: u64) -> io::Result<Arc<ClientData>> {
    let floor = Arc::new(map(seed)?);
    let land = terrain.with_land(FLOOR1, floor);
    land.map(Arc::new)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, format!("floor 1: {err}")))
}

/// What the last cycle's floor was dug from ([`uo_ecsr::LabyrinthCycle::floor1_seed`]); 0
/// before the first, and where the floor keeps the shape the shard opened it with.
fn last_seed(world: &EcsrWorld) -> u64 {
    let cycles = world.labyrinth_cycles().into_iter();
    cycles
        .map(|(_, cycle)| cycle)
        .max_by_key(|cycle| cycle.cycle_id)
        .map_or(0, |cycle| cycle.floor1_seed)
}

/// The land `world` is on, given the one the shard opened: with the first floor of its last
/// cycle. `None` when that is the one it opened.
///
/// # Errors
/// As [`map`]: only on a build that digs otherwise than the one that started the cycle.
pub(crate) fn land_of(
    world: &EcsrWorld,
    opened: Option<&ClientData>,
) -> io::Result<Option<Arc<ClientData>>> {
    match (last_seed(world), opened) {
        (0, _) | (_, None) => Ok(None),
        (seed, Some(opened)) => dug(opened, seed).map(Some),
    }
}

impl ShardState {
    /// The first floor of cycle `cycle_id`: what it is dug from, and the shard's land with it.
    /// It has a shape of its own if clients are sent the shard's land; else it is as the shard
    /// opened it, for they walk on the map files they were given.
    ///
    /// A cavern is some 2000 tiles across and takes under a tick to dig, once every two hours.
    pub(crate) fn next_floor1(&self, cycle_id: u64) -> (u64, Option<Arc<ClientData>>) {
        let config = &self.config;
        if let (true, Some(island), Some(opened)) =
            (config.live_map, &config.rafdonia, &self.opened_land)
        {
            let shard = mix(island.seed() ^ mix(cycle_id));
            for nth in 0..TRIES {
                let seed = mix(shard ^ nth).max(1);
                match dug(opened, seed) {
                    Ok(land) => return (seed, Some(land)),
                    Err(err) => warn!(cycle_id, seed, %err, "a shape of the first floor refused"),
                }
            }
        }
        (0, self.opened_land.clone())
    }

    /// The shard stands on `land` from now on, in which only the first floor may be new.
    pub(crate) fn lay_floor1(&mut self, land: Arc<ClientData>) {
        let old = self.config.terrain.replace(Arc::clone(&land));
        if !old.is_some_and(|old| Arc::ptr_eq(&old, &land)) {
            self.live_land.forget_map(FLOOR1);
        }
    }
}

/// How many veins a cycle lays on the first floor. Their metals follow the shares of the
/// floor's rock, iron left out (`veins.rs`).
pub(crate) const VEINS: u16 = 8;
/// Ore in a laid vein of each metal, least and most.
pub(crate) const VEIN_ORE: [(MetalTier, [u16; 2]); 3] = [
    (MetalTier::Steel, [8, 12]),
    (MetalTier::Lythinium, [3, 5]),
    (MetalTier::Iridium, [2, 3]),
];

/// Ore a creature may leave in its corpse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OreDrop {
    /// The metal.
    tier: MetalTier,
    /// Chance of it, in percent.
    chance: u8,
    /// Units, fewest and most.
    ore: [u16; 2],
}

impl OreDrop {
    /// The line of a spawn rule's loot that rolls it.
    fn loot(self) -> Loot {
        Loot {
            item_type: ore_type_for(self.tier).to_string(),
            chance: self.chance,
            min: self.ore[0],
            max: self.ore[1],
        }
    }
}

/// What the floor's common creatures leave now and then.
const STRAY_STEEL: OreDrop = OreDrop {
    tier: MetalTier::Steel,
    chance: 10,
    ore: [1, 2],
};
/// What the Deathfiend always leaves.
const DEATHFIEND_ORE: OreDrop = OreDrop {
    tier: MetalTier::Lythinium,
    chance: 100,
    ore: [2, 4],
};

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
    /// The tag its nests have in the floor's plan. The guardian has none of its own: it rises in
    /// one of the great nests ([`cavern::lair`]).
    nest: &'static str,
    /// How many a cycle brings, shared out evenly among the nests.
    count: u16,
    temper: Temper,
    hits: u16,
    stats: [u16; 3],
    damage: [u16; 2],
    /// Wrestling and Tactics, in points: ModernUO's for the creature closest to it (a skeleton,
    /// a zombie, a ghoul, a dire wolf), and a master's for the guardian.
    fighting: [u16; 2],
    essence: &'static str,
    grade: u8,
    color: EssenceColor,
    guardian: bool,
    passive_id: u16,
    active_id: u16,
    soul_cost: u16,
    /// Magic stones in its corpse, fewest and most.
    stones: [u16; 2],
    /// Ore its corpse may hold.
    ore: OreDrop,
}

/// The floor-1 bestiary (RFC-0033 §7 front 5). Provisional.
const SPECIES: [Species; 5] = [
    Species {
        name: "a goblin",
        body: 0x0011,
        nest: "goblin_pack",
        count: 80,
        temper: Temper::Aggressive,
        hits: 40,
        stats: [40, 30, 15],
        damage: [3, 7],
        fighting: [50, 50],
        essence: "Essence_Goblin_Green",
        grade: 9,
        color: EssenceColor::Green,
        guardian: false,
        passive_id: 1,
        active_id: 1,
        soul_cost: 3,
        stones: [1, 3],
        ore: STRAY_STEEL,
    },
    Species {
        name: "a gnome",
        body: 0x0033,
        nest: "gnome_conclave",
        count: 60,
        temper: Temper::Calm,
        hits: 25,
        stats: [20, 40, 30],
        damage: [2, 5],
        fighting: [35, 35],
        essence: "Essence_Gnome_Yellow",
        grade: 9,
        color: EssenceColor::Yellow,
        guardian: false,
        passive_id: 2,
        active_id: 2,
        soul_cost: 2,
        stones: [1, 2],
        ore: STRAY_STEEL,
    },
    Species {
        name: "a ghoul",
        body: 0x0099,
        nest: "ghoul_brood",
        count: 48,
        temper: Temper::Aggressive,
        hits: 60,
        stats: [55, 25, 10],
        damage: [5, 10],
        fighting: [55, 55],
        essence: "Essence_Ghoul_Black",
        grade: 9,
        color: EssenceColor::Black,
        guardian: false,
        passive_id: 3,
        active_id: 3,
        soul_cost: 5,
        stones: [2, 4],
        ore: STRAY_STEEL,
    },
    Species {
        name: "a blade wolf",
        body: 0x00E1,
        nest: "bladewolf_pack",
        count: 40,
        temper: Temper::Aggressive,
        hits: 70,
        stats: [60, 70, 20],
        damage: [6, 12],
        fighting: [70, 60],
        essence: "Essence_BladeWolf_White",
        grade: 9,
        color: EssenceColor::White,
        guardian: false,
        passive_id: 4,
        active_id: 4,
        soul_cost: 6,
        stones: [3, 5],
        ore: STRAY_STEEL,
    },
    Species {
        name: "the Deathfiend",
        body: 0x0009,
        nest: "",
        count: 1,
        temper: Temper::Aggressive,
        hits: 400,
        stats: [150, 80, 80],
        damage: [15, 25],
        fighting: [90, 90],
        essence: "Essence_Deathfiend_Red",
        grade: 8,
        color: EssenceColor::Red,
        guardian: true,
        passive_id: 5,
        active_id: 5,
        soul_cost: 12,
        stones: [40, 60],
        ore: DEATHFIEND_ORE,
    },
];

impl Species {
    /// Its nests, each with how many of it live there. The guardian has one rule in every great
    /// nest, of which a cycle follows one ([`lies_elsewhere`]).
    fn homes(&self) -> Vec<(Chamber, u16)> {
        if self.guardian {
            return cavern::lairs().iter().map(|&lair| (lair, 1)).collect();
        }
        let nests = cavern::nests(self.nest);
        let among = u16::try_from(nests.len()).unwrap_or(u16::MAX).max(1);
        let (each, over) = (self.count / among, self.count % among);
        let nests = (0..).zip(nests);
        nests
            .map(|(nth, nest)| (nest, each + u16::from(nth < over)))
            .collect()
    }
}

/// Whether `rule` is the guardian's in a great nest it does not rise in, in the cycle that
/// started at `start_tick`.
fn lies_elsewhere(rule: &CreatureSpawn, start_tick: u64) -> bool {
    let at_home = |lair: Chamber| lair.middle == rule.home;
    species_named(&rule.name).is_some_and(|species| species.guardian)
        && cavern::lairs().iter().copied().any(at_home)
        && !cavern::lair(start_tick).is_some_and(at_home)
}

/// The species that rises where explorers died: the floor's undead (RFC-0040 §3).
const ECHO_SPECIES: &str = "a ghoul";
/// How many of it each death brings, and the most that rise in one chamber. Provisional.
const ECHO_PER_DEATH: u16 = 3;
const ECHO_MOST: u16 = 12;

/// The rule an echo's ghouls have in each chamber they may rise in: they are ghouls like the
/// others, but for where they live.
static ECHO_RULES: LazyLock<Vec<CreatureSpawn>> = LazyLock::new(|| {
    let species = species_named(ECHO_SPECIES).into_iter();
    species
        .flat_map(|species| {
            let chambers = cavern::lodes().iter();
            chambers.map(|&chamber| rule(species, chamber, ECHO_PER_DEATH))
        })
        .collect()
});

/// The rules of whatever an echo raises, wherever it was, for their loot.
pub(crate) fn echo_rules() -> &'static [CreatureSpawn] {
    &ECHO_RULES
}

/// What rises on the first floor beside its own creatures because of those who died there for
/// good in the cycle before `cycle_id` (RFC-0040 §3): ghouls, in the chamber nearest to where
/// each fell. No one rises where explorers arrive, nor for a death in the citadel, which is no
/// part of the cavern.
fn echo(world: &EcsrWorld, cycle_id: u64) -> Vec<CreatureSpawn> {
    let cycles = world.labyrinth_cycles().into_iter().map(|(_, cycle)| cycle);
    let before = cycles
        .filter(|cycle| cycle.cycle_id < cycle_id)
        .max_by_key(|cycle| cycle.cycle_id);
    let mut deaths: BTreeMap<(u16, u16), u16> = BTreeMap::new();
    for fallen in before.map(|cycle| cycle.fallen).unwrap_or_default() {
        if fallen.x < CITADEL_BLOCK.x * 8
            && let Some(Chamber { middle, .. }) = cavern::nearest(fallen)
        {
            let count = deaths.entry((middle.x, middle.y)).or_default();
            *count = count.saturating_add(1);
        }
    }
    let rules = ECHO_RULES.iter().filter_map(|rule| {
        let deaths = deaths.get(&(rule.home.x, rule.home.y))?;
        Some(CreatureSpawn {
            count: deaths.saturating_mul(ECHO_PER_DEATH).min(ECHO_MOST),
            ..rule.clone()
        })
    });
    rules.collect()
}

/// The spawn rules of the floor-1 creatures, one for each nest, added when the shard runs
/// explorers. They rise with each cycle ([`rises_with_a_cycle`]).
pub(crate) fn creatures() -> Vec<CreatureSpawn> {
    let homes = |species: &'static Species| {
        let homes = species.homes().into_iter();
        homes.map(move |(nest, count)| (species, nest, count))
    };
    SPECIES
        .iter()
        .flat_map(homes)
        .map(|(species, nest, count)| rule(species, nest, count))
        .collect()
}

/// The skills of a creature that fights with `wrestling` and `tactics`, in points: how often it
/// lands a blow or dodges one, and how hard it strikes (RFC-0023 §5).
pub(crate) fn fighting([wrestling, tactics]: [u16; 2]) -> Vec<(u16, u16)> {
    vec![
        (gains::TACTICS, tactics * 10),
        (gains::WRESTLING, wrestling * 10),
    ]
}

/// The spawn rule of `count` of `species` that live in `chamber`.
fn rule(species: &Species, chamber: Chamber, count: u16) -> CreatureSpawn {
    CreatureSpawn {
        name: species.name.to_string(),
        body: species.body,
        hue: 0,
        temper: species.temper,
        facet: FLOOR1,
        home: chamber.middle,
        range: chamber.reach,
        count,
        loot: vec![
            Loot {
                item_type: MAGIC_STONE.to_string(),
                chance: 100,
                min: species.stones[0],
                max: species.stones[1],
            },
            species.ore.loot(),
        ],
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
            skills: fighting(species.fighting),
        }),
        poison: None,
    }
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

fn species_named(name: &str) -> Option<&'static Species> {
    SPECIES.iter().find(|species| species.name == name)
}

/// What the bestiary says of the species whose essence is `essence`, if it is one of this floor's.
pub(crate) fn page(essence: &str) -> Option<Page> {
    let species = SPECIES.iter().find(|species| species.essence == essence)?;
    Some(Page {
        name: species.name.to_string(),
        grade: species.grade,
        color: species.color,
        hits: species.hits,
        damage: species.damage,
        stones: species.stones,
    })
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

    /// The creatures of the first floor that rise on this tick of `cycle` ([`risen_by`]), its
    /// own and then the [`echo`]'s, and the vein it lays, shown to whoever is there.
    pub(crate) async fn raise_floor1(&mut self, cycle: &LabyrinthCycle) {
        let start_tick = cycle.start_tick;
        // The tick this one is logged as, as `start_tick` was (`CommandRules::tick`).
        let Some(since) = self.tick.saturating_add(1).checked_sub(start_tick) else {
            return;
        };
        let echo = echo(&self.world, cycle.cycle_id);
        let rules = &self.config.creatures;
        let risen = risen_by(
            self.config.terrain.as_deref(),
            rules
                .iter()
                .filter(|rule| rises_with_a_cycle(&self.config, rule))
                .filter(|rule| !lies_elsewhere(rule, start_tick))
                .chain(&echo),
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
        let Some(kills) = self
            .count_kill(explorer, species.name, species.essence, species.grade)
            .await
        else {
            return;
        };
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
        assert_eq!(rules.len(), 4 * SPECIES.len(), "a rule in each nest");
        // The guardian follows one of its rules a cycle.
        for start_tick in [0, 5, 900] {
            let rising = rules
                .iter()
                .filter(|rule| !lies_elsewhere(rule, start_tick));
            let rising: u16 = rising.map(|rule| rule.count).sum();
            assert_eq!(
                rising,
                SPECIES.iter().map(|species| species.count).sum::<u16>()
            );
            assert_eq!(rising, 229, "RFC-0045 §3");
        }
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
