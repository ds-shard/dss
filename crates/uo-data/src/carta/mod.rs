//! The Carta: a map as content with a name, compiled from what a generator grows (RFC-0068).
//!
//! A [`Carta`] is a facet cut in chunks of [`CHUNK_SIDE`]x[`CHUNK_SIDE`] tiles, and each chunk in
//! two *leaves*: its [`Matter`] (what is there, and how high) and its [`Look`] (which art draws
//! it). A leaf has one way to be written and is named by the SHA-256
//! of those bytes, so equal leaves are kept once.
//!
//! Two names tell a carta's story. Its [`Recipe`] says what it was made of (generator, version,
//! seed, documents), and its root ([`Carta::root`]) what came out. **The same recipe always gives
//! the same root**: on any machine, in any order, with any number of threads. The [`lock`] holds
//! the shard's own land to that.
//!
//! [`CartaTerrain`] puts one under the game, which walks and sees by the matter alone.
//!
//! The matter says what form a thing has, not what it is made of. Art cannot tell: the same
//! parapet stands on walls of two woods. The document can, and says so with the parts of a place
//! (RFC-0068, step 4).

mod compiled;
mod digest;
mod file;
mod leaf;
pub mod lock;
mod recipe;
mod terrain;
#[cfg(test)]
mod tests;

pub use compiled::{Block, Carta, Changed};
pub use digest::Digest;
pub use leaf::{Look, Matter, Piece};
pub use recipe::Recipe;
pub use terrain::CartaTerrain;

/// Tiles across a chunk: four blocks of the client, two cells of the shard's grid (RFC-0035).
pub const CHUNK_SIDE: u16 = 32;
/// Blocks across a chunk.
const CHUNK_BLOCKS: u16 = CHUNK_SIDE / crate::map::LAND_BLOCK_SIDE as u16;
/// The way leaves, roots and files are written. It is part of every recipe: change it with any
/// of them.
pub const FORMAT: u16 = 2;

/// The error for bytes or land that no carta can hold.
fn malformed(what: impl Into<String>) -> crate::DataError {
    crate::DataError::Malformed {
        what: format!("carta: {}", what.into()),
    }
}
