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
//! The species themselves (stats, counts, nests, loot, their essences and the magic stone) are in
//! the Labyrinth's catalog, `data/labyrinth/floors_1_2.toml` ([`crate::catalog`]); this file keeps
//! how they rise, the veins and the curve. The second floor's creatures (`floor2.rs`) rise and
//! leave their essences by the same rules. **Every number is provisional** (Clara, 2026-12-20):
//! `K` and the fade time here too, placeholders to play with until the RFC sets them. `p0` = 1%
//! and the 5% cap are hers. The veins and the ore in bodies are not: they were picked to build
//! RFC-0044. They are all shard rules: the start of a cycle and the kill hook turn them into
//! logged commands, so a replay never reads them. It does read the floor's land ([`map`]), as it
//! reads any other terrain, and digs it again from the seed the command that starts a cycle
//! carries ([`land_of`]).

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;

use tracing::warn;
use uo_data::dungeon::{
    CycleEchoSummary, DungeonFacet, DungeonManifest, SpaceSpec, SynthesizedDungeon, synthesize,
};
use uo_data::{BlockPos, ClientData};
use uo_db::WorldDb;
use uo_ecsr::{
    CreatureCmd, EcsrWorld, FloorPlan, GameCommand, LabyrinthCmd, LabyrinthCycle, MobileSnapshot,
    NarrowPassage, Opening, Space,
};
use uo_types::{Facet, Notoriety, Point3D, Serial, TileRect};

use crate::catalog::{Catalog, CatalogCreature, Place, Role};
use crate::cavern::{Cavern, Chamber};
use crate::config::ShardConfig;
use crate::content::Content;
use crate::creatures::{self, CreatureSpawn, MAX_SPAWNS_PER_TICK, mix};
use crate::metal_tiers::MetalTier;
use crate::plans::{self, Plans};
use crate::rubble::{self, Heap};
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

/// The block of the facet the citadel's north-west corner lies on: east of the cavern, further
/// than anyone sees.
pub(crate) const CITADEL_BLOCK: BlockPos = BlockPos::new(288, 124);

/// The facet the floor lies on ([`uo_ecsr::floor_facet`] of 1).
const FLOOR1: Facet = Facet::Trammel;
/// Seeds tried for a cycle's floor before it takes the shape the shard opened it with. Of two
/// thousand tried by hand none was refused.
const TRIES: u64 = 8;

/// Facet 1 as a seed digs it.
struct Floor {
    /// The cavern from its north-west corner on, the citadel apart to the east, and void around
    /// both.
    land: DungeonFacet,
    /// What it holds besides.
    built: Built,
}

/// What the map of a floor does not tell.
#[derive(Default)]
pub(crate) struct Built {
    /// Its narrow passages (RFC-0041 §1).
    narrow: Vec<NarrowPassage>,
    /// What lies where its tunnels fell in (RFC-0040 §1).
    heaps: Vec<Heap>,
    /// Its chambers and what joins them (RFC-0040 §1).
    plan: FloorPlan,
}

/// The plan of `dungeon`, whose north-west corner lies at `(west, north)`.
fn plan_of(dungeon: &SynthesizedDungeon, (west, north): (u16, u16)) -> FloorPlan {
    let rect = |at: TileRect| {
        let TileRect {
            min_x,
            min_y,
            max_x,
            max_y,
        } = at;
        TileRect::new(west + min_x, north + min_y, west + max_x, north + max_y)
    };
    let space = |(name, it): (&String, &SpaceSpec)| {
        let area = TileRect::new(it.x, it.y, it.x + it.width - 1, it.y + it.height - 1);
        let space = Space {
            area: rect(area),
            sound_permille: it.acoustics_permille,
        };
        (name.clone(), space)
    };
    let openings = dungeon.corridors().map(|it| {
        let opening = Opening {
            corridor: it.floor.into_iter().map(rect).collect(),
            sound_permille: it.sound_transmission_permille,
            flooded: it.flooded,
        };
        (it.name, opening)
    });
    FloorPlan {
        spaces: dungeon.spaces().iter().map(space).collect(),
        openings: openings.collect(),
    }
}

/// Digs the first floor of `plans` from `seed`.
///
/// The chambers stand where they do for every `seed`; which tunnels join them, and which of
/// those fell in, is the seed's (RFC-0040 §2-3).
///
/// # Errors
/// The seed's cavern has a chamber nobody can reach, reported as
/// [`io::ErrorKind::InvalidData`].
fn dig(plans: &Plans, seed: u64) -> io::Result<Floor> {
    dig_with(plans.cavern.plan(), &plans.citadel, seed)
}

/// [`dig`], with the cavern and the citadel each by a plan of its own.
fn dig_with(cavern: &DungeonManifest, citadel: &DungeonManifest, seed: u64) -> io::Result<Floor> {
    let invalid = |err: &dyn std::fmt::Display| {
        io::Error::new(io::ErrorKind::InvalidData, format!("floor 1: {err}"))
    };
    let (width, height) = FLOOR1.dimensions();
    let mut land = DungeonFacet::new(width, height);
    let mut built = Built::default();
    for (at, plan) in [(BlockPos::new(0, 0), cavern), (CITADEL_BLOCK, citadel)] {
        let dungeon = synthesize(plan, seed, &CycleEchoSummary::default());
        let dungeon = dungeon.map_err(|err| invalid(&err))?;
        let (west, north) = at.origin();
        let passages = dungeon.narrow_passage_rects().into_iter();
        built.narrow.extend(passages.map(|(x0, y0, x1, y1)| {
            NarrowPassage::rect(west + x0, north + y0, west + x1, north + y1)
        }));
        built.heaps.extend(rubble::heaps(&dungeon, at.origin()));
        let FloorPlan { spaces, openings } = plan_of(&dungeon, at.origin());
        built.plan.spaces.extend(spaces);
        built.plan.openings.extend(openings);
        land = land.place(at, dungeon).map_err(|err| invalid(&err))?;
    }
    Ok(Floor { land, built })
}

/// The land of facet 1 as `plans` have it, dug from `seed`.
///
/// # Errors
/// As [`dig`].
pub(crate) fn map(plans: &Plans, seed: u64) -> io::Result<DungeonFacet> {
    dig(plans, seed).map(|floor| floor.land)
}

/// `terrain` with the first floor dug from `seed`, and what the map does not tell of the floor.
///
/// # Errors
/// As [`dig`].
fn dug(terrain: &ClientData, plans: &Plans, seed: u64) -> io::Result<(Arc<ClientData>, Built)> {
    laid(terrain, dig(plans, seed)?)
}

/// `terrain` with `floor` as its first floor, and what the map does not tell of it.
fn laid(terrain: &ClientData, floor: Floor) -> io::Result<(Arc<ClientData>, Built)> {
    let Floor { land, built } = floor;
    let land = terrain.with_land(FLOOR1, Arc::new(land));
    land.map(|land| (Arc::new(land), built))
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, format!("floor 1: {err}")))
}

/// The first floor of a cycle that opens.
pub(crate) struct NextFloor {
    /// What it is dug from; 0 where it is as the shard opened it.
    pub(crate) seed: u64,
    /// The shard's land with it.
    pub(crate) land: Option<Arc<ClientData>>,
    /// What the map does not tell of it.
    pub(crate) built: Built,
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
    plans: &Plans,
    opened: Option<&ClientData>,
) -> io::Result<Option<Arc<ClientData>>> {
    match (last_seed(world), opened) {
        (0, _) | (_, None) => Ok(None),
        (seed, Some(opened)) => dug(opened, plans, seed).map(|(land, _)| Some(land)),
    }
}

/// Why the first floor of a cycle cannot be dug again.
#[derive(Debug)]
pub(crate) enum Undug {
    /// The database cannot give the plan saved with the cycle, or it does not read.
    Saved(String),
    /// The plan reads, and this build digs no floor from it.
    Dug(io::Error),
}

impl std::fmt::Display for Undug {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Saved(why) => write!(f, "floor 1, as saved with it: {why}"),
            Self::Dug(err) => err.fmt(f),
        }
    }
}

/// What a restart gives the first floor back from the last cycle; nothing where the floor is as
/// the shard opened it.
#[derive(Default)]
pub(crate) struct KeptFloor {
    /// The shard's land with the floor in it.
    pub(crate) land: Option<Arc<ClientData>>,
    /// The content of the Labyrinth's floors, where it is not the build's.
    pub(crate) content: Option<Arc<Content>>,
}

/// The first floor of the last cycle of `world`, on the land the shard `opened`, from the
/// documents saved with the cycle in `db` ([`plans::FLOOR1`]): a cycle keeps the floor it started
/// with, and the rules that say where things are on it (RFC-0055 step 3, RFC-0067 §8). A document
/// the build that opened the cycle did not save is taken from `content`, this build's.
///
/// Documents that read but do not go with the rest of `content` still give the land, and the
/// floor has the build's rules.
///
/// # Errors
/// A plan cannot be had or cannot be dug: the document or the table, and why.
pub(crate) fn kept_floor(
    world: &EcsrWorld,
    content: &Content,
    opened: Option<&ClientData>,
    db: Option<&WorldDb>,
) -> Result<KeptFloor, Undug> {
    let cycles = world.labyrinth_cycles().into_iter();
    let last = cycles
        .map(|(_, cycle)| cycle)
        .max_by_key(|cycle| cycle.cycle_id);
    let (Some(opened), Some(cycle)) = (opened, last.filter(|cycle| cycle.floor1_seed != 0)) else {
        return Ok(KeptFloor::default());
    };
    let mut saved = BTreeMap::new();
    for (number, id) in plans::FLOOR1 {
        let Some(db) = db else {
            break;
        };
        let bound = db.load_cycle_place(cycle.cycle_id, cycle.start_tick, number);
        match bound.map_err(|err| Undug::Saved(err.to_string()))? {
            Some((_, _, text)) => {
                let path = plans::path_of(id);
                if content.text(&path) != Some(&text) {
                    saved.insert(path, text);
                }
            }
            None => warn!(
                cycle = cycle.cycle_id,
                "no {id} was saved with the last cycle: its first floor has this build's"
            ),
        }
    }
    let of_the_cycle = |id| {
        let text = saved.get(&plans::path_of(id));
        text.map(|text| plans::rock_plan(id, text).map_err(Undug::Saved))
            .transpose()
    };
    let (cavern, citadel) = (of_the_cycle(plans::CAVERN)?, of_the_cycle(plans::CITADEL)?);
    let floor = dig_with(
        cavern.as_ref().unwrap_or(content.plans.cavern.plan()),
        citadel.as_ref().unwrap_or(&content.plans.citadel),
        cycle.floor1_seed,
    );
    let (land, _) = floor
        .and_then(|floor| laid(opened, floor))
        .map_err(Undug::Dug)?;
    let mut kept = KeptFloor {
        land: Some(land),
        content: None,
    };
    if !saved.is_empty() {
        match content.with(&saved) {
            Ok(content) => kept.content = Some(Arc::new(content)),
            Err(err) => warn!(
                cycle = cycle.cycle_id,
                %err,
                "the last cycle's first floor does not go with this build's data: it keeps its \
                 land and has the build's rules"
            ),
        }
    }
    Ok(kept)
}

/// The spawn rules of the creatures that rise on the Labyrinth's floors with a cycle, as
/// `content` has them.
pub(crate) fn rules_of_the_floors(content: &Content) -> Vec<CreatureSpawn> {
    let mut rules = creatures(content);
    rules.extend(crate::floor2::creatures(content));
    rules
}

impl ShardState {
    /// The first floor of cycle `cycle_id`. It has a shape of its own if clients are sent the
    /// shard's land; else it is as the shard opened it, for they walk on the map files they were
    /// given.
    ///
    /// A cavern is some 2000 tiles across and takes under a tick to dig, once every two hours. The
    /// inside of each chamber is drawn the first time somebody needs it, in a few milliseconds.
    pub(crate) fn next_floor1(&self, cycle_id: u64) -> NextFloor {
        let config = &self.config;
        if let (true, Some(island), Some(opened)) =
            (config.live_map, &config.rafdonia, &self.opened_land)
        {
            let shard = mix(island.seed() ^ mix(cycle_id));
            for nth in 0..TRIES {
                let seed = mix(shard ^ nth).max(1);
                match dug(opened, &config.content.plans, seed) {
                    Ok((land, built)) => {
                        return NextFloor {
                            seed,
                            land: Some(land),
                            built,
                        };
                    }
                    Err(err) => warn!(cycle_id, seed, %err, "a shape of the first floor refused"),
                }
            }
        }
        let land = self.opened_land.clone();
        let island = config.rafdonia.as_ref().filter(|_| land.is_some());
        let opened = island.and_then(|island| dig(&config.content.plans, island.seed()).ok());
        NextFloor {
            seed: 0,
            land,
            built: opened.map_or_else(Built::default, |floor| floor.built),
        }
    }

    /// The Labyrinth's floors have the build's content from here on: a cycle opened with it. The
    /// creatures of the last one's give way to its own.
    pub(crate) fn renew_floor_content(&mut self) {
        let ours = Arc::clone(&self.config.content);
        let last = std::mem::replace(&mut self.floor_content, Arc::clone(&ours));
        if Arc::ptr_eq(&last, &ours) || !self.config.explorers {
            return;
        }
        let gone = rules_of_the_floors(&last);
        let rules = &mut self.config.creatures;
        rules.retain(|rule| !gone.contains(rule));
        rules.extend(rules_of_the_floors(&ours));
    }

    /// The first floor is `built` like this until the next cycle: no giant goes through its narrow
    /// passages (a logged `SetNarrowPassages`), nobody past where its tunnels fell in until they
    /// are cleared, and sounds go round by its openings (a logged `SetFloorPlan`). What the last
    /// cycle left on its ground is gone by now.
    pub(crate) fn build_floor1(&mut self, built: Built) {
        let Built {
            narrow,
            heaps,
            plan,
        } = built;
        self.raise_heaps(FLOOR1, heaps);
        let standing = self.world.narrow_passages().into_iter();
        let standing = standing.filter(|&(_, facet, _)| facet == FLOOR1);
        let standing: BTreeSet<NarrowPassage> = standing.map(|(.., passage)| passage).collect();
        if standing != narrow.iter().copied().collect() {
            // Refused only if one lies off the facet, which `dig` would have refused.
            let _ = self.apply_command(GameCommand::SetNarrowPassages {
                facet: FLOOR1,
                passages: narrow,
            });
        }
        if self.world.floor_plan(FLOOR1) != plan {
            // Refused only if part of it lies off the facet, as above, or lets more sound through
            // than there is, which no plan does.
            let _ = self.apply_command(GameCommand::SetFloorPlan {
                facet: FLOOR1,
                plan,
            });
        }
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
pub(crate) const VEINS: u16 = 4;
/// Ore in a laid vein of each metal, least and most.
pub(crate) const VEIN_ORE: [(MetalTier, [u16; 2]); 2] =
    [(MetalTier::Lythinium, [3, 5]), (MetalTier::Iridium, [2, 3])];

/// Item type of the magic stones floor-1 creatures leave in their corpses. The catalog defines
/// it; the name is fixed because the temple, the tax and the rift count stones by it.
pub(crate) const MAGIC_STONE: &str = "MagicStone";

/// The command that defines [`MAGIC_STONE`], as the catalog writes it: a grade-9 stone, counted
/// by the unit.
pub(crate) fn magic_stone_type(catalog: &Catalog) -> GameCommand {
    catalog.define_magic_stone()
}

/// The species of the floor, in the catalog's order.
fn species(catalog: &Catalog) -> impl Iterator<Item = &CatalogCreature> {
    catalog.creatures_of(1, Place::Floor)
}

/// `count` creatures shared out among `nests`, each with how many of them live there.
pub(crate) fn shared(
    count: u16,
    nests: impl ExactSizeIterator<Item = Chamber>,
) -> Vec<(Chamber, u16)> {
    let among = u16::try_from(nests.len()).unwrap_or(u16::MAX).max(1);
    let (each, over) = (count / among, count % among);
    let nests = (0..).zip(nests);
    nests
        .map(|(nth, nest)| (nest, each + u16::from(nth < over)))
        .collect()
}

/// The nests of `species`, each with how many of it live there. The guardian, which has none of
/// its own, has one rule in every great nest, of which a cycle follows one ([`lies_elsewhere`]).
fn homes(cavern: &Cavern, species: &CatalogCreature) -> Vec<(Chamber, u16)> {
    match &species.nest {
        Some(nest) => shared(species.count(), cavern.nests(nest)),
        None => cavern.lairs().iter().map(|&lair| (lair, 1)).collect(),
    }
}

/// Whether `rule` is the guardian's in a great nest it does not rise in, in the cycle that
/// started at `start_tick`.
fn lies_elsewhere(content: &Content, rule: &CreatureSpawn, start_tick: u64) -> bool {
    let at_home = |lair: Chamber| lair.middle == rule.home;
    let cavern = &content.plans.cavern;
    content
        .catalog
        .on_a_floor(rule.key.as_str())
        .is_some_and(|species| species.nest.is_none())
        && cavern.lairs().iter().copied().any(at_home)
        && !cavern.lair(start_tick).is_some_and(at_home)
}

/// How many of the species that rises where explorers died ([`Role::Echo`], RFC-0040 §3) each
/// death brings, and the most that rise in one chamber. Provisional.
pub(crate) const ECHO_PER_DEATH: u16 = 3;
pub(crate) const ECHO_MOST: u16 = 12;

/// The rules of whatever an echo raises, wherever it was, for their loot
/// ([`Content::echo_rules`]).
pub(crate) fn echo_rules(catalog: &Catalog, cavern: &Cavern) -> Vec<CreatureSpawn> {
    let species = catalog.of_role(Role::Echo).into_iter();
    species
        .flat_map(|species| {
            let chambers = cavern.lodes().iter();
            chambers.map(|&chamber| species.living_in(chamber, ECHO_PER_DEATH))
        })
        .collect()
}

/// What rises on the first floor beside its own creatures because of those who died there for
/// good in the cycle before `cycle_id` (RFC-0040 §3): [`Role::Echo`], in the chamber nearest to where
/// each fell. No one rises in the four empty corners, nor for a death in the citadel, which is no
/// part of the cavern.
fn echo(content: &Content, world: &EcsrWorld, cycle_id: u64) -> Vec<CreatureSpawn> {
    let cycles = world.labyrinth_cycles().into_iter().map(|(_, cycle)| cycle);
    let before = cycles
        .filter(|cycle| cycle.cycle_id < cycle_id)
        .max_by_key(|cycle| cycle.cycle_id);
    let mut deaths: BTreeMap<(u16, u16), u16> = BTreeMap::new();
    for fallen in before.map(|cycle| cycle.fallen).unwrap_or_default() {
        if fallen.x < CITADEL_BLOCK.x * 8
            && let Some(Chamber { middle, .. }) = content.plans.cavern.nearest(fallen)
        {
            let count = deaths.entry((middle.x, middle.y)).or_default();
            *count = count.saturating_add(1);
        }
    }
    let rules = content.echo_rules.iter().filter_map(|rule| {
        let deaths = deaths.get(&(rule.home.x, rule.home.y))?;
        Some(CreatureSpawn {
            count: deaths.saturating_mul(ECHO_PER_DEATH).min(ECHO_MOST),
            ..rule.clone()
        })
    });
    rules.collect()
}

/// The spawn rules of the floor-1 creatures, one for each nest, added when the shard runs
/// explorers. They rise with each cycle ([`rises_on`]).
pub(crate) fn creatures(content: &Content) -> Vec<CreatureSpawn> {
    species(&content.catalog)
        .flat_map(|species| {
            homes(&content.plans.cavern, species)
                .into_iter()
                .map(move |(nest, count)| species.living_in(nest, count))
        })
        .collect()
}

/// Whether the creatures of `rule` rise on the floor `floor_number` with a cycle and only then
/// (RFC-0043 §5), on a shard that plays the Labyrinth.
pub(crate) fn rises_on(floor_number: u8, config: &ShardConfig, rule: &CreatureSpawn) -> bool {
    (config.explorers || config.labyrinth.is_some())
        && Some(rule.facet) == uo_ecsr::floor_facet(floor_number)
}

/// Whether the creatures of `rule` rise with a cycle, on either floor. The spawner of
/// `creatures.rs` keeps all others up.
pub(crate) fn rises_with_a_cycle(config: &ShardConfig, rule: &CreatureSpawn) -> bool {
    (1..=2).any(|floor_number| rises_on(floor_number, config, rule))
}

/// The creatures of `rules` that rise `since` ticks after a floor begins to fill: counting every creature of
/// every rule in order, the first [`MAX_SPAWNS_PER_TICK`] rise at once, the next ones a
/// tick later, and so on until all have. How many live has no part in it.
pub(crate) fn risen_by<'a>(
    world: &EcsrWorld,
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
            Some(creatures::birth(world, terrain, rule, home, seed))
        })
        .collect()
}

/// The drop chance after `kills` earlier kills of the species, in hundredths of a percent:
/// `p0 × (1 + n / K)`, capped.
pub(crate) fn drop_chance(kills: u32) -> u32 {
    let chance = DROP_P0_BASIS_POINTS.saturating_mul(DROP_K.saturating_add(kills)) / DROP_K;
    chance.min(DROP_CAP_BASIS_POINTS)
}

impl ShardState {
    /// Takes away what the cycle before left on the first floor: what is left of its veins, and
    /// all that lies loose ([`Self::clear_floor`]).
    pub(crate) async fn clear_floor1(&mut self) {
        self.clear_veins().await;
        self.clear_floor(FLOOR1).await;
    }

    /// `floor` starts anew (RFC-0033 §1): its creatures go ([`Self::clear_creatures`]), and
    /// whatever lies on the ground, corpses and terrain marks too (a logged `ClearFloor`).
    pub(crate) async fn clear_floor(&mut self, floor: Facet) {
        self.clear_creatures(floor).await;
        let lay: Vec<_> = self
            .world
            .loose_on(floor)
            .into_iter()
            .filter_map(|item| self.world.ground_item(item).ok())
            .collect();
        if lay.is_empty()
            || self
                .apply_command(GameCommand::Labyrinth(LabyrinthCmd::ClearFloor {
                    facet: floor,
                }))
                .is_err()
        {
            return;
        }
        self.combat
            .corpses_gone(&lay.iter().map(|item| item.serial).collect());
        for item in lay {
            self.law.corpse_gone(item.serial);
            self.remove_ground_item_from_view(floor, item.pos, item.serial)
                .await;
        }
    }

    /// Sends away every creature with no master on `floor`, however it came there. The people
    /// the shard keeps at a post stay (RFC-0026).
    pub(crate) async fn clear_creatures(&mut self, floor: Facet) {
        for (mobile, _) in self.world.creatures() {
            let there = self.world.mobile_snapshot(mobile).is_ok_and(|creature| {
                creature.facet == floor && creature.notoriety != Notoriety::Invulnerable
            });
            if there && self.world.controlled_by(mobile).is_none() {
                self.remove_from_others_view(mobile).await;
                let _ = self.apply_command(GameCommand::Creature(CreatureCmd::DespawnCreature {
                    mobile,
                }));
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
        let content = &self.floor_content;
        let echo = echo(content, &self.world, cycle.cycle_id);
        let rules = &self.config.creatures;
        let risen = risen_by(
            &self.world,
            self.config.terrain.as_deref(),
            rules
                .iter()
                .filter(|rule| rises_on(1, &self.config, rule))
                .filter(|rule| !lies_elsewhere(content, rule, start_tick))
                .chain(&echo),
            since,
            self.tick,
        );
        self.bring(risen).await;
        self.lay_vein(start_tick, since).await;
    }

    /// Runs `births`, and shows each creature they bring to whoever is there.
    pub(crate) async fn bring(&mut self, births: Vec<GameCommand>) {
        for command in births {
            if let Ok(Some(creature)) = self.apply_command(command) {
                self.announce_arrival(creature).await;
            }
        }
    }

    /// After the death of `fallen`, a creature of either floor, whose corpse is `corpse`, however
    /// it died ([`Self::fall`]): the kill is counted for each of `learners`, and the curve of the
    /// one that had killed the most of its species may lay its essence on the corpse's tile. The
    /// species is keyed by its essence kind, which is defined on first need. Someone dead for good
    /// by the time its poison kills earns neither.
    pub(crate) async fn floor_kill(
        &mut self,
        learners: &[Serial],
        fallen: &MobileSnapshot,
        corpse: Serial,
    ) {
        let explorers = learners.iter().any(|&one| self.world.is_explorer(one));
        if !self.config.explorers || !explorers {
            return;
        }
        let catalog = &self.config.content.catalog;
        let key = fallen.rule_key.as_ref();
        let species = key.and_then(|key| catalog.on_a_floor(key.as_str()));
        let essence = species.and_then(|species| species.essence.as_deref());
        let Some(kind) = essence.and_then(|essence| catalog.essence(essence)) else {
            return;
        };
        let (kind_id, kind_grade, define_cmd) = (kind.id.clone(), kind.props.grade, kind.define());
        if self.world.prefab_definition(&kind_id).is_none() {
            let _ = self.apply_command(define_cmd);
        }
        let Some(kills) = self
            .count_kills(learners, &fallen.name, &kind_id, kind_grade)
            .await
        else {
            return;
        };
        // The planner's roll, as for loot: hashed from the corpse and the tick, never replayed.
        let roll = mix(u64::from(corpse.raw()) ^ self.tick.rotate_left(17)) % 10_000;
        if roll < u64::from(drop_chance(kills))
            && let Ok(Some(essence)) = self.apply_command(GameCommand::SpawnEssenceDrop {
                prefab: kind_id,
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
        let content = crate::Content::default_embedded();
        let catalog = &content.catalog;
        let rules = creatures(&content);
        assert_eq!(
            rules.len(),
            4 * species(catalog).count(),
            "a rule in each nest"
        );
        // The guardian follows one of its rules a cycle.
        for start_tick in [0, 5, 900] {
            let rising = rules
                .iter()
                .filter(|rule| !lies_elsewhere(&content, rule, start_tick));
            let rising: u16 = rising.map(|rule| rule.count).sum();
            assert_eq!(
                rising,
                species(catalog).map(CatalogCreature::count).sum::<u16>()
            );
            assert_eq!(rising, 229, "RFC-0045 §3");
        }
        assert!(
            rules
                .iter()
                .all(|rule| Some(rule.facet) == uo_ecsr::floor_facet(1))
        );
        assert!(species(catalog).all(|species| {
            let essence = species.essence.as_deref();
            essence.is_some_and(|id| catalog.essence(id).is_some())
        }));
        assert_eq!(uo_types::Facet::from_id(1), uo_ecsr::floor_facet(1));
    }
}
