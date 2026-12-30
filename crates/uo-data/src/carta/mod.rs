//! The Carta: a map as content with a name, compiled from what a generator grows (RFC-0068).
//!
//! A [`Carta`] is a facet cut in chunks of [`CHUNK_SIDE`]x[`CHUNK_SIDE`] tiles, and each chunk in
//! two *leaves*: its [`Relief`] (how high the ground is and the pieces on it stand) and its
//! [`Look`] (which art draws them). A leaf has one way to be written and is named by the SHA-256
//! of those bytes, so equal leaves are kept once.
//!
//! Two names tell a carta's story. Its [`Recipe`] says what it was made of (generator, version,
//! seed, documents), and its root ([`Carta::root`]) what came out. **The same recipe always gives
//! the same root**: on any machine, in any order, with any number of threads. The [`lock`] holds
//! the shard's own land to that.
//!
//! What a tile is made of is not in it yet: only `tiledata.mul` knows that today. It comes with
//! the walk and the sight that read it (RFC-0068, step 3).

mod compiled;
mod digest;
mod file;
mod leaf;
pub mod lock;
mod recipe;
#[cfg(test)]
mod tests;

pub use compiled::{Carta, Changed};
pub use digest::Digest;
pub use leaf::{Look, Piece, Relief};
pub use recipe::Recipe;

/// Tiles across a chunk: four blocks of the client, two cells of the shard's grid (RFC-0035).
pub const CHUNK_SIDE: u16 = 32;
/// Blocks across a chunk.
const CHUNK_BLOCKS: u16 = CHUNK_SIDE / crate::map::LAND_BLOCK_SIDE as u16;
/// The way leaves, roots and files are written. It is part of every recipe: change it with any
/// of them.
pub const FORMAT: u16 = 1;

/// The error for bytes or land that no carta can hold.
fn malformed(what: impl Into<String>) -> crate::DataError {
    crate::DataError::Malformed {
        what: format!("carta: {}", what.into()),
    }
}
