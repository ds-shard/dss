//! What bars a tunnel that fell in (RFC-0040 §1), and clearing it.
//!
//! Each tile of a fall has a piece of its own, an item made of something: rock, what is left of a
//! wooden door, a portcullis that came down, or a wall somebody put up and that has cracked, which
//! gives way to a few blows. Whatever breaks matter clears the way: a stone thrown at it, fire where it is of
//! wood, or a pickaxe or an axe, whose blows go on until the piece breaks or the player walks off.
//! Every number here is provisional.

use uo_data::ClientData;
use uo_data::dungeon::{OpeningKind, SynthesizedDungeon};
use uo_ecsr::{EcsrWorld, FIXED_WEIGHT, GameCommand, MaterialProps, StimulusKind};
use uo_types::{Direction, Facet, Point3D, Serial};

use crate::creatures::{mix, snapped};
use crate::items::ItemType;
use crate::noise::NoiseImpulse;
use crate::state::ShardState;

/// Item type of a piece of fallen rock.
const FALLEN_ROCK: &str = "FallenRock";
/// Item type of a piece of a wooden door's wreck.
const WRECK: &str = "Wreck";
/// Item type of a piece of a portcullis that came down.
const PORTCULLIS: &str = "Portcullis";
/// Item type of a piece of a wall that a few blows bring down.
const CRACKED_WALL: &str = "CrackedWall";
/// Boulders as high as a body, which a client lets nobody walk over.
const BOULDERS: [u16; 4] = [0x134F, 0x1350, 0x1351, 0x1352];
/// Broken furniture, as high.
const WRECKAGE: [u16; 2] = [0x0C24, 0x0C25];
/// Its bars.
const BARS: [u16; 1] = [0x06F5];
/// Blocks of a stone wall.
const WALL: [u16; 1] = [0x0080];

/// What a blow is worth, of [`StimulusKind::Kinetic`]: this much, and more for each point of
/// strength.
const BLOW: u16 = 300;
const BLOW_PER_STRENGTH: u16 = 4;
/// How far a blow is heard, in tiles: about as far as somebody running with a load.
const BLOW_HEARD: u16 = 12;

/// Where one tunnel fell in, and with what.
pub(crate) struct Heap {
    item_type: &'static str,
    /// Where each piece lies, and its graphic.
    tiles: Vec<(Point3D, u16)>,
}

/// The heaps of `dungeon`, whose north-west corner lies at `(west, north)`.
pub(crate) fn heaps(
    dungeon: &SynthesizedDungeon,
    (west, north): (u16, u16),
) -> impl Iterator<Item = Heap> {
    dungeon.falls().into_iter().map(move |fall| {
        let (item_type, graphics) = match (fall.kind, fall.material.as_str()) {
            (OpeningKind::Grate, _) => (PORTCULLIS, BARS.as_slice()),
            (OpeningKind::BreakableWall, _) => (CRACKED_WALL, WALL.as_slice()),
            (_, "wood") => (WRECK, WRECKAGE.as_slice()),
            _ => (FALLEN_ROCK, BOULDERS.as_slice()),
        };
        let piece = |(x, y, z): (u16, u16, i8)| {
            let look = mix(u64::from(x) << 16 | u64::from(y)) % graphics.len() as u64;
            let graphic = graphics[usize::try_from(look).unwrap_or(0)];
            (Point3D::new(west + x, north + y, z), graphic)
        };
        Heap {
            item_type,
            tiles: fall.tiles.into_iter().map(piece).collect(),
        }
    })
}

/// The type of a piece, and what it is made of.
pub(crate) fn builtin_type(item_type: &str) -> Option<(ItemType, MaterialProps)> {
    let rock = MaterialProps {
        flammability: 0,
        conductivity: 60,
        brittleness: 350,
        buoyancy: 0,
        porosity: 150,
        thermal_resistance: 950,
        max_integrity: 1_000,
    };
    let wood = MaterialProps {
        flammability: 700,
        conductivity: 20,
        brittleness: 250,
        buoyancy: 650,
        porosity: 450,
        thermal_resistance: 200,
        max_integrity: 500,
    };
    let iron = MaterialProps {
        flammability: 0,
        conductivity: 800,
        brittleness: 100,
        buoyancy: 0,
        porosity: 20,
        thermal_resistance: 700,
        max_integrity: 1_000,
    };
    let cracked = MaterialProps {
        brittleness: 900,
        max_integrity: 600,
        ..rock
    };
    let (name, graphic, props) = match item_type {
        FALLEN_ROCK => ("fallen rock", BOULDERS[0], rock),
        WRECK => ("the wreck of a door", WRECKAGE[0], wood),
        PORTCULLIS => ("a fallen portcullis", BARS[0], iron),
        CRACKED_WALL => ("a cracked wall", WALL[0], cracked),
        _ => return None,
    };
    let piece = ItemType {
        item_type: item_type.to_string(),
        name: name.to_string(),
        graphic,
        hue: 0,
        weight: FIXED_WEIGHT,
    };
    Some((piece, props))
}

/// The walk from `from` to `to` over `terrain`, looking at `nodes` places at most, round the
/// barriers that stand on `facet`. `None` when it finds none.
pub(crate) fn way_round(
    world: &EcsrWorld,
    terrain: &ClientData,
    facet: Facet,
    (from, to): (Point3D, Point3D),
    nodes: usize,
) -> Option<Vec<Direction>> {
    let barriers = world.barriers(facet);
    let barred = |x, y| barriers.contains(&(x, y));
    let way = terrain.find_path_around(facet, from, to, nodes, barred);
    way.ok().flatten()
}

impl ShardState {
    /// Lays `heaps` on the ground of `facet`, a logged `RaiseBarrier` each.
    pub(crate) fn raise_heaps(&mut self, facet: Facet, heaps: Vec<Heap>) {
        for Heap { item_type, tiles } in heaps {
            if self.ensure_builtin_type(item_type) {
                let terrain = self.config.terrain.as_deref();
                let ground = |(at, graphic)| (snapped(terrain, facet, at), graphic);
                let tiles = tiles.into_iter().map(ground).collect();
                // Refused only without a tile, or with one off the facet or barred already: the
                // floor was cleared, and no two heaps share a tile.
                let _ = self.apply_command(GameCommand::RaiseBarrier {
                    item_type: item_type.to_string(),
                    facet,
                    tiles,
                });
            }
        }
    }

    /// Where the piece of a barrier `item` lies, if it is one.
    pub(crate) fn barrier(&self, item: Serial) -> Option<(Facet, Point3D)> {
        let there = || self.world.entity_tile(item).ok();
        self.world.is_barrier(item).then(there)?
    }

    /// `own` strikes the piece of a barrier `piece`, and whoever is near hears it. Whether it
    /// still stands.
    pub(crate) async fn strike_barrier(&mut self, own: Serial, piece: Serial) -> bool {
        let Some((facet, at)) = self.barrier(piece) else {
            return false;
        };
        let stats = self.world.stats_of(own).ok().flatten();
        let strength = stats.map_or(0, |stats| stats.str_val);
        let noted = self.noted(|world| world.matter_in(vec![piece]));
        let _ = self.apply_command(GameCommand::ApplyStimulus {
            facet,
            at,
            radius: 0,
            target: Some(piece),
            kind: StimulusKind::Kinetic,
            intensity: (BLOW + BLOW_PER_STRENGTH.saturating_mul(strength)).min(1_000),
            tick: self.tick,
        });
        self.show_losses(noted).await;
        // Heard from where the striker stands: nobody walks into the piece itself.
        if let Ok((facet, at)) = self.world.entity_tile(own) {
            let reach = BLOW_HEARD;
            self.is_heard(NoiseImpulse { facet, at, reach }, own);
        }
        self.world.contains(piece)
    }
}
