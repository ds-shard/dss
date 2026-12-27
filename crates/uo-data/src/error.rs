//! Errors reported by the client-data readers and terrain resolvers.

use std::path::PathBuf;

use thiserror::Error;
use uo_types::Facet;

/// Failure raised while opening or querying Ultima Online client data.
///
/// Every reader returns this type instead of panicking: client data files are untrusted input.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DataError {
    /// A client data file could not be opened or read.
    #[error("cannot read `{}`: {source}", path.display())]
    Io {
        /// File that caused the failure.
        path: PathBuf,
        /// Underlying operating-system error.
        source: std::io::Error,
    },
    /// An exported file could not be created or written.
    #[error("cannot write `{}`: {source}", path.display())]
    Write {
        /// File that caused the failure.
        path: PathBuf,
        /// Underlying operating-system error.
        source: std::io::Error,
    },
    /// The facet has no map or statics in this client data set.
    #[error("facet {facet:?} is not supported by this client data set")]
    UnsupportedFacet {
        /// Facet that was queried.
        facet: Facet,
    },
    /// A tile coordinate lies outside its facet.
    #[error("tile ({x}, {y}) lies outside facet {facet:?}")]
    OutOfBounds {
        /// Facet that was queried.
        facet: Facet,
        /// Requested X coordinate.
        x: u16,
        /// Requested Y coordinate.
        y: u16,
    },
    /// A file or block does not follow the expected client-data layout.
    #[error("malformed client data: {what}")]
    Malformed {
        /// Human-readable description of the structural problem.
        what: String,
    },
    /// A world project's file does not hold the edit it should.
    #[error("map edits: `{}`: {what}", path.display())]
    MapEdits {
        /// File that caused the failure.
        path: PathBuf,
        /// What is wrong with it.
        what: String,
    },
    /// A read ran past the end of a file.
    #[error("`{}` ends at byte {offset}; {needed} more bytes were needed", path.display())]
    UnexpectedEof {
        /// File that is too short.
        path: PathBuf,
        /// Length of the file, in bytes.
        offset: u64,
        /// Number of bytes that were missing.
        needed: usize,
    },
    /// A zlib-compressed UOP entry could not be inflated.
    #[error("cannot inflate `{entry}` of `{}`: {source}", path.display())]
    Decompress {
        /// Archive that holds the entry.
        path: PathBuf,
        /// Name of the entry that failed to inflate.
        entry: String,
        /// Error reported by the inflater.
        source: std::io::Error,
    },
    /// A UOP archive has no entry with the requested name.
    #[error("`{}` has no entry named `{name}`", path.display())]
    MissingEntry {
        /// Archive that was searched.
        path: PathBuf,
        /// Virtual name that was not found.
        name: String,
    },
    /// A thread panicked while holding a cache lock, so the cache can no longer be used.
    #[error("a client data cache lock was poisoned by an earlier panic")]
    CachePoisoned,
}
