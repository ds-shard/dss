//! A compiled building: cells, the walls between them and the portals in the walls (RFC-0065 §4).
//! Whole numbers only: plan lengths in quanta of 250 mm, heights in millimetres, and what passes
//! through a thing per mille.

/// A quantum of the plan, in millimetres: a quarter of a tile.
pub const QUANTUM_MM: i64 = 250;
/// The step of floors and of clear heights, in millimetres.
pub const LEVEL_STEP_MM: i64 = 500;
/// A tile, in millimetres.
pub const TILE_MM: i64 = 1_000;
/// A tile, in quanta.
pub const TILE_Q: i32 = 4;
/// How far from the origin a building may reach, in quanta: 64 tiles.
pub const MAX_REACH_Q: i32 = 256;

/// How far a cell is shut off from the weather.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Enclosure {
    /// Walled all round and covered.
    Indoor,
    /// Sheltered, but the air of outside comes in: a porch.
    SemiOpen,
    /// A yard.
    Outdoor,
}

/// What a portal is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortalKind {
    /// Walked through, with a leaf.
    Door,
    /// Seen and heard through, not walked through.
    Window,
    /// Walked through, with no leaf.
    Archway,
}

/// How a portal stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PortalState {
    /// Nothing in the way.
    Open,
    /// The leaf is shut.
    Closed,
    /// Shut, and it takes a key.
    Locked,
    /// Shut, with something nailed or piled against it.
    Barricaded,
}

/// What is left of each thing that goes through, per mille.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Transmission {
    /// Light, and so sight.
    pub sight: u16,
    /// Sound, as a factor of its reach.
    pub sound: u16,
    /// Smoke and gas.
    pub gas: u16,
    /// Heat.
    pub heat: u16,
}

/// A room, or a yard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    /// Its id in the blueprint.
    pub id: String,
    /// The key of [`crate::key`] for `cell/<id>`.
    pub key: u64,
    /// Storey.
    pub level: i16,
    /// The corner nearest the origin.
    pub min_q: [i32; 2],
    /// The corner farthest from it.
    pub max_q: [i32; 2],
    /// Where its floor lies.
    pub floor_z_mm: i32,
    /// From floor to ceiling.
    pub clear_height_mm: u32,
    /// The air in it, measured to the axes of its walls.
    pub volume_dm3: u32,
    /// How far it is shut off.
    pub enclosure: Enclosure,
    /// Whether one is meant to walk into it.
    pub playable: bool,
    /// The number of the assembly that covers it, if one does.
    pub cover: Option<u16>,
    /// Cells whose cover the client takes away together share a number.
    pub cutaway_group: u16,
    /// What it is for.
    pub tags: Vec<String>,
}

/// A wall: a straight run of edges between the same two cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wall {
    /// The key of [`crate::key`] for [`Wall::path`].
    pub key: u64,
    /// Storey.
    pub level: i16,
    /// The end that sorts first.
    pub p0_q: [i32; 2],
    /// The other end.
    pub p1_q: [i32; 2],
    /// Half of it lies on each side of the axis.
    pub thickness_mm: u16,
    /// From the floor up.
    pub height_mm: u32,
    /// The number of its assembly.
    pub assembly: u16,
    /// What it takes to break it through.
    pub max_hp: u32,
    /// Whether what lies above may rest on it.
    pub load_bearing: bool,
    /// What burns of it, per mille.
    pub flammability: u16,
    /// What it lets through while it stands.
    pub through: Transmission,
    /// The cells on the two sides of it, by their place in [`Building::cells`], the lower side
    /// first. `None` is outside.
    pub sides: [Option<u16>; 2],
}

impl Wall {
    /// Its canonical path: no two walls of a building have the same.
    #[must_use]
    pub fn path(&self) -> String {
        let ([ax, ay], [bx, by]) = (self.p0_q, self.p1_q);
        format!("wall/{}/{ax},{ay}-{bx},{by}", self.level)
    }

    /// Whether it runs along x.
    #[must_use]
    pub const fn along_x(&self) -> bool {
        self.p0_q[1] == self.p1_q[1]
    }

    /// Its length, in quanta.
    #[must_use]
    pub const fn length_q(&self) -> i32 {
        self.p1_q[0] - self.p0_q[0] + self.p1_q[1] - self.p0_q[1]
    }

    /// Whether outside lies on one side of it.
    #[must_use]
    pub const fn exterior(&self) -> bool {
        self.sides[0].is_none() || self.sides[1].is_none()
    }
}

/// A way through a wall.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Portal {
    /// Its id in the blueprint.
    pub id: String,
    /// The key of [`crate::key`] for `portal/<id>`.
    pub key: u64,
    /// The wall it is in, by its place in [`Building::walls`].
    pub wall: u16,
    /// What it joins, in the order the blueprint names them: a door opens into the second.
    pub sides: [Option<u16>; 2],
    /// From the wall's first end.
    pub offset_q: u16,
    /// How wide it is.
    pub width_q: u16,
    /// Where it begins, over the floor.
    pub sill_mm: u16,
    /// Where it ends, over the floor.
    pub head_mm: u16,
    /// What it is.
    pub kind: PortalKind,
    /// How it stands when the building goes up.
    pub state: PortalState,
    /// What its leaf lets through while shut; an archway has none and lets all through.
    pub leaf: Transmission,
    /// What its leaf is made of.
    pub material: String,
}

/// A vertical passage (stairwell) joining two cells on adjacent storeys (RFC-0065 §4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StairLink {
    /// Its id in the blueprint.
    pub id: String,
    /// The key of [`crate::key`] for `stair/<id>`.
    pub key: u64,
    /// The lower cell, by its place in [`Building::cells`].
    pub from_cell: u16,
    /// The upper cell, by its place in [`Building::cells`].
    pub to_cell: u16,
    /// Clear width of the stairwell, in quanta.
    pub width_q: u16,
    /// Clear headroom over the stair, in millimetres.
    pub clear_height_mm: u32,
    /// What passes between the two storeys through the stairwell, per mille.
    pub through: Transmission,
}

/// A building, compiled for one set of parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Building {
    /// The blueprint's id.
    pub id: String,
    /// The material profile its walls, leaves and floors use.
    pub profile: String,
    /// What its keys were made with.
    pub seed: u64,
    /// The parameters it was compiled for.
    pub params: Vec<(String, i64)>,
    /// The assemblies it uses: the number the client knows each by, and its name.
    pub assemblies: Vec<(u16, String)>,
    /// Its cells, by id.
    pub cells: Vec<Cell>,
    /// Its walls, by storey and ends.
    pub walls: Vec<Wall>,
    /// Its portals, by id.
    pub portals: Vec<Portal>,
    /// Its vertical stair links between storeys, by id.
    pub stairs: Vec<StairLink>,
}

impl Building {
    /// The corners of the rectangle its cells lie in.
    #[must_use]
    pub fn bounds_q(&self) -> ([i32; 2], [i32; 2]) {
        let mut bounds = ([0; 2], [0; 2]);
        for (nth, cell) in self.cells.iter().enumerate() {
            for axis in 0..2 {
                if nth == 0 || cell.min_q[axis] < bounds.0[axis] {
                    bounds.0[axis] = cell.min_q[axis];
                }
                if nth == 0 || cell.max_q[axis] > bounds.1[axis] {
                    bounds.1[axis] = cell.max_q[axis];
                }
            }
        }
        bounds
    }

    /// The name of a side of a wall or a portal.
    #[must_use]
    pub fn side_name(&self, side: Option<u16>) -> &str {
        side.and_then(|nth| self.cells.get(usize::from(nth)))
            .map_or("exterior", |cell| cell.id.as_str())
    }
}
