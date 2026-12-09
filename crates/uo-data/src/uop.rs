//! Reader for UOP (`MYP\0`) archives, the container format of Ultima Online client data.
//!
//! An archive is a chain of block tables mapping a 64-bit *name hash* to a payload; payloads
//! are stored verbatim or zlib-deflated. [`UopArchive`] exposes single entries by virtual
//! name, and [`UopFile`] reconstructs a logical data file (for example `map0.mul`) from the
//! archive's numbered chunks.
//!
//! Inflated chunks are kept in a bounded least-recently-used cache. The cache mutex is only
//! held for the lookup and for the insert, never while the archive is being read.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use flate2::read::ZlibDecoder;

use crate::blob::Blob;
use crate::bytes::Reader;
use crate::cache::{CacheStats, LruCache};
use crate::error::DataError;

/// Largest block, stored or inflated, that the reader materialises. It bounds the memory a
/// corrupt length field can make the reader allocate.
pub const MAX_UOP_BLOCK_BYTES: u64 = 64 * 1024 * 1024;
/// Default number of inflated chunks kept per archive.
pub const DEFAULT_CHUNK_CACHE_SIZE: usize = 8;

const HEADER_BYTES: usize = 32;
const TABLE_BLOCK_HEADER_BYTES: u64 = 12;
const TABLE_ENTRY_BYTES: u64 = 34;
const MAGIC: [u8; 4] = *b"MYP\0";
/// Table flag of a payload stored verbatim.
const FLAG_STORED: i16 = 0;
/// Table flag of a zlib-deflated payload.
const FLAG_ZLIB: i16 = 1;

/// One entry of an archive's block table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UopEntry {
    /// Offset of the entry's data record inside the archive.
    pub offset: u64,
    /// Bytes between `offset` and the start of the payload.
    pub header_length: u32,
    /// Size of the payload as stored (the compressed size for deflated entries).
    pub stored_length: u32,
    /// Size of the payload once inflated (equal to `stored_length` when stored verbatim).
    pub plain_length: u32,
    /// Adler-32 checksum recorded for the inflated payload.
    pub adler32: u32,
    /// Whether the payload is a zlib stream.
    pub compressed: bool,
}

/// A UOP archive opened for reading.
#[derive(Debug)]
pub struct UopArchive {
    blob: Blob,
    version: u32,
    entries: HashMap<u64, UopEntry>,
    chunks: Mutex<LruCache<u64, Arc<[u8]>>>,
}

impl UopArchive {
    /// Opens the archive at `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DataError> {
        Self::from_blob(Blob::open(path.as_ref())?, DEFAULT_CHUNK_CACHE_SIZE)
    }

    /// Builds an archive from an in-memory image of a `.uop` file.
    pub fn from_memory(bytes: impl Into<Arc<[u8]>>) -> Result<Self, DataError> {
        Self::from_blob(Blob::memory(bytes), DEFAULT_CHUNK_CACHE_SIZE)
    }

    /// Sets the number of inflated chunks kept in memory (zero disables the cache).
    #[must_use]
    pub fn with_chunk_cache(mut self, capacity: usize) -> Self {
        self.chunks = Mutex::new(LruCache::with_capacity(capacity));
        self
    }

    fn from_blob(blob: Blob, chunk_cache: usize) -> Result<Self, DataError> {
        let malformed = |what: String| DataError::Malformed {
            what: format!("{}: {what}", blob.name().display()),
        };
        let mut header = [0u8; HEADER_BYTES];
        blob.read_at(0, &mut header)?;
        if header[0..4] != MAGIC {
            return Err(malformed(
                "not a UOP archive (missing `MYP\\0` magic)".to_owned(),
            ));
        }
        let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        let mut first = [0u8; 8];
        first.copy_from_slice(&header[12..20]);
        let first_block = i64::from_le_bytes(first);
        let entries = read_table(&blob, first_block)?;
        Ok(Self {
            blob,
            version,
            entries,
            chunks: Mutex::new(LruCache::with_capacity(chunk_cache)),
        })
    }

    /// Path of the archive (or `<memory>` for in-memory images).
    #[must_use]
    pub fn path(&self) -> &Path {
        self.blob.name()
    }

    /// Version field of the archive header.
    #[must_use]
    pub fn version(&self) -> u32 {
        self.version
    }

    /// Number of entries in the archive's block tables.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the archive holds no entry.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The 64-bit name hash stored in UOP block tables: Bob Jenkins' `hashlittle2` with zero
    /// seeds, packed as `(secondary << 32) | primary`.
    #[must_use]
    pub fn hash_name(name: &str) -> u64 {
        let (primary, secondary) = hash_little2(name.as_bytes());
        (u64::from(secondary) << 32) | u64::from(primary)
    }

    /// Table entry stored under the hash of `name`.
    #[must_use]
    pub fn entry(&self, name: &str) -> Option<UopEntry> {
        self.entry_hash(Self::hash_name(name))
    }

    /// Whether the archive holds an entry named `name`.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.entry(name).is_some()
    }

    /// Returns the inflated payload of the entry named `name`.
    pub fn read(&self, name: &str) -> Result<Arc<[u8]>, DataError> {
        self.read_hash(Self::hash_name(name), name)
    }

    /// Occupancy and counters of the inflated-chunk cache.
    pub fn cache_stats(&self) -> Result<CacheStats, DataError> {
        Ok(lock(&self.chunks)?.stats())
    }

    pub(crate) fn entry_hash(&self, hash: u64) -> Option<UopEntry> {
        self.entries.get(&hash).copied()
    }

    /// Returns the inflated payload stored under `hash`; `label` names the entry in errors.
    pub(crate) fn read_hash(&self, hash: u64, label: &str) -> Result<Arc<[u8]>, DataError> {
        // The lock guards only the lookup; it is released before any file access.
        let cached = lock(&self.chunks)?.get(&hash).cloned();
        if let Some(data) = cached {
            return Ok(data);
        }
        let entry = self.require_entry(hash, label)?;
        let data = self.load(entry, label)?;
        // Taken again only to publish the decoded chunk.
        lock(&self.chunks)?.insert(hash, data.clone());
        Ok(data)
    }

    /// Reads part of an entry's inflated payload. Stored payloads are read straight from the
    /// file, deflated ones go through the chunk cache.
    pub(crate) fn read_range(
        &self,
        hash: u64,
        label: &str,
        skip: u64,
        buf: &mut [u8],
    ) -> Result<(), DataError> {
        let entry = self.require_entry(hash, label)?;
        let plain_length = u64::from(entry.plain_length);
        let out_of_range = || DataError::Malformed {
            what: format!(
                "`{}`: range {skip}..{} lies outside entry `{label}` ({} bytes)",
                self.blob.name().display(),
                skip.saturating_add(buf.len() as u64),
                entry.plain_length
            ),
        };
        let Some(end) = skip.checked_add(buf.len() as u64) else {
            return Err(out_of_range());
        };
        if end > plain_length {
            return Err(out_of_range());
        }
        if entry.compressed {
            let data = self.read_hash(hash, label)?;
            let (skip, end) = (skip as usize, end as usize);
            let source = data.get(skip..end).ok_or_else(out_of_range)?;
            buf.copy_from_slice(source);
            Ok(())
        } else {
            let start = self.payload_start(entry).ok_or_else(out_of_range)?;
            let offset = start.checked_add(skip).ok_or_else(out_of_range)?;
            self.blob.read_at(offset, buf)
        }
    }

    fn require_entry(&self, hash: u64, label: &str) -> Result<UopEntry, DataError> {
        self.entry_hash(hash)
            .ok_or_else(|| DataError::MissingEntry {
                path: self.blob.name().to_path_buf(),
                name: label.to_owned(),
            })
    }

    /// File offset of an entry's payload, or `None` when the entry's data range is invalid.
    fn payload_start(&self, entry: UopEntry) -> Option<u64> {
        let start = entry.offset.checked_add(u64::from(entry.header_length))?;
        (start <= self.blob.len()).then_some(start)
    }

    /// Bounds a stored byte range against the file and [`MAX_UOP_BLOCK_BYTES`]; returns its length.
    fn stored_range(&self, start: u64, len: u64) -> Result<usize, DataError> {
        let too_large = || DataError::Malformed {
            what: format!(
                "`{}`: block of {len} bytes is above the {} byte limit",
                self.blob.name().display(),
                MAX_UOP_BLOCK_BYTES
            ),
        };
        if len > MAX_UOP_BLOCK_BYTES {
            return Err(too_large());
        }
        let end = start.checked_add(len).ok_or_else(too_large)?;
        if end > self.blob.len() {
            return Err(DataError::UnexpectedEof {
                path: self.blob.name().to_path_buf(),
                offset: self.blob.len(),
                needed: usize::try_from(end - self.blob.len()).unwrap_or(usize::MAX),
            });
        }
        Ok(len as usize)
    }

    fn load(&self, entry: UopEntry, label: &str) -> Result<Arc<[u8]>, DataError> {
        let malformed = |what: String| DataError::Malformed {
            what: format!("{}: {what}", self.blob.name().display()),
        };
        let start = self.payload_start(entry).ok_or_else(|| {
            malformed(format!(
                "entry `{label}` at offset {} has an invalid data range",
                entry.offset
            ))
        })?;
        if !entry.compressed {
            let len = self.stored_range(start, u64::from(entry.plain_length))?;
            let mut data = vec![0u8; len];
            self.blob.read_at(start, &mut data)?;
            return Ok(data.into());
        }
        let stored_len = self.stored_range(start, u64::from(entry.stored_length))?;
        if u64::from(entry.plain_length) > MAX_UOP_BLOCK_BYTES {
            return Err(malformed(format!(
                "entry `{label}` claims {} inflated bytes, above the {} byte limit",
                entry.plain_length, MAX_UOP_BLOCK_BYTES
            )));
        }
        let mut stored = vec![0u8; stored_len];
        self.blob.read_at(start, &mut stored)?;
        let expected = entry.plain_length as usize;
        // `take` stops the inflater one byte past the declared size, so a deflated stream can
        // never grow the buffer beyond what the table promised.
        let mut inflater = ZlibDecoder::new(stored.as_slice()).take(entry.plain_length as u64 + 1);
        let mut data = Vec::with_capacity(expected);
        inflater
            .read_to_end(&mut data)
            .map_err(|source| DataError::Decompress {
                path: self.blob.name().to_path_buf(),
                entry: label.to_owned(),
                source,
            })?;
        if data.len() != expected {
            return Err(malformed(format!(
                "entry `{label}` inflated to {} bytes, its table entry declares {expected}",
                data.len()
            )));
        }
        Ok(data.into())
    }
}

fn lock<T>(cache: &Mutex<LruCache<u64, T>>) -> Result<MutexGuard<'_, LruCache<u64, T>>, DataError> {
    cache.lock().map_err(|_| DataError::CachePoisoned)
}

/// Walks the linked block tables and indexes every present entry by name hash.
fn read_table(blob: &Blob, first_block: i64) -> Result<HashMap<u64, UopEntry>, DataError> {
    let malformed = |what: String| DataError::Malformed {
        what: format!("{}: {what}", blob.name().display()),
    };
    let file_len = blob.len();
    let mut next = first_block;
    let mut visited: HashSet<u64> = HashSet::new();
    let mut entries = HashMap::new();
    while next != 0 {
        if next < 0 {
            return Err(malformed(
                "block table points before the start of the file".to_owned(),
            ));
        }
        let block_offset = next as u64;
        let Some(table_offset) = block_offset.checked_add(TABLE_BLOCK_HEADER_BYTES) else {
            return Err(malformed(format!(
                "block table points to byte {block_offset}, past the end of the file"
            )));
        };
        if table_offset > file_len {
            return Err(malformed(format!(
                "block table points to byte {block_offset}, past the end of the file"
            )));
        }
        if !visited.insert(block_offset) {
            return Err(malformed(format!(
                "block table chain loops back to byte {block_offset}"
            )));
        }
        let mut header = [0u8; 12];
        blob.read_at(block_offset, &mut header)?;
        let mut header = Reader::new("UOP block table header", &header);
        let count = header.i32()?;
        let following = header.i64()?;
        if count < 0 {
            return Err(malformed(format!(
                "block at byte {block_offset} declares a negative entry count"
            )));
        }
        // The entry buffer is sized from the table itself, so the count is checked against
        // the bytes the file really has left before anything is allocated.
        let count = count as u64;
        if count.saturating_mul(TABLE_ENTRY_BYTES) > file_len - table_offset {
            return Err(malformed(format!(
                "block at byte {block_offset} declares {count} entries, more than the file can hold"
            )));
        }
        let mut table = vec![0u8; (count * TABLE_ENTRY_BYTES) as usize];
        blob.read_at(table_offset, &mut table)?;
        let mut reader = Reader::new("UOP block table", &table);
        for _ in 0..count {
            let offset = reader.i64()?;
            let header_length = reader.i32()?;
            let stored_length = reader.i32()?;
            let plain_length = reader.i32()?;
            let hash = reader.u64()?;
            let adler32 = reader.u32()?;
            let flag = reader.i16()?;
            // Entries without data carry an offset of -1 (or 0); an entry with a negative
            // length or an unknown compression scheme cannot be read. Both are absent for
            // every purpose here.
            let readable = offset > 0
                && header_length >= 0
                && stored_length >= 0
                && plain_length >= 0
                && matches!(flag, FLAG_STORED | FLAG_ZLIB);
            if !readable {
                continue;
            }
            entries.insert(
                hash,
                UopEntry {
                    offset: offset as u64,
                    header_length: header_length as u32,
                    stored_length: stored_length as u32,
                    plain_length: plain_length as u32,
                    adler32,
                    compressed: flag == FLAG_ZLIB,
                },
            );
        }
        next = following;
    }
    Ok(entries)
}

/// Bob Jenkins' `hashlittle2` (lookup3) restricted to the byte-at-a-time code path, the only
/// one that matters for UO's ASCII names. Returns `(primary, secondary)`.
fn hash_little2(bytes: &[u8]) -> (u32, u32) {
    let mut a = 0xDEAD_BEEF_u32.wrapping_add(bytes.len() as u32);
    let mut b = a;
    let mut c = a;

    // Full 12-byte blocks are mixed while more than one block remains; the last 12 bytes or
    // fewer always go through the closing mix below.
    let mut body = bytes;
    while body.len() > 12 {
        let Some(block) = body.first_chunk::<12>() else {
            break;
        };
        a = a.wrapping_add(u32::from_le_bytes([block[0], block[1], block[2], block[3]]));
        b = b.wrapping_add(u32::from_le_bytes([block[4], block[5], block[6], block[7]]));
        c = c.wrapping_add(u32::from_le_bytes([
            block[8], block[9], block[10], block[11],
        ]));
        // mix(a, b, c)
        a = a.wrapping_sub(c);
        a ^= c.rotate_left(4);
        c = c.wrapping_add(b);
        b = b.wrapping_sub(a);
        b ^= a.rotate_left(6);
        a = a.wrapping_add(c);
        c = c.wrapping_sub(b);
        c ^= b.rotate_left(8);
        b = b.wrapping_add(a);
        a = a.wrapping_sub(c);
        a ^= c.rotate_left(16);
        c = c.wrapping_add(b);
        b = b.wrapping_sub(a);
        b ^= a.rotate_left(19);
        a = a.wrapping_add(c);
        c = c.wrapping_sub(b);
        c ^= b.rotate_left(4);
        b = b.wrapping_add(a);
        body = &body[12..];
    }

    if body.is_empty() {
        return (c, b);
    }
    // The tail fills `a`, then `b`, then `c` with little-endian words of up to four bytes.
    let mut words = [0u32; 3];
    for (index, &byte) in body.iter().enumerate() {
        words[index / 4] |= u32::from(byte) << (8 * (index % 4));
    }
    a = a.wrapping_add(words[0]);
    b = b.wrapping_add(words[1]);
    c = c.wrapping_add(words[2]);

    // final(a, b, c)
    c ^= b;
    c = c.wrapping_sub(b.rotate_left(14));
    a ^= c;
    a = a.wrapping_sub(c.rotate_left(11));
    b ^= a;
    b = b.wrapping_sub(a.rotate_left(25));
    c ^= b;
    c = c.wrapping_sub(b.rotate_left(16));
    a ^= c;
    a = a.wrapping_sub(c.rotate_left(4));
    b ^= a;
    b = b.wrapping_sub(a.rotate_left(14));
    c ^= b;
    c = c.wrapping_sub(b.rotate_left(24));
    (c, b)
}

/// A logical UO data file (for example `map0.mul`) reconstructed from the numbered chunks of
/// a UOP archive.
///
/// The chunks of the file named `map0.mul` live in `map0LegacyMUL.uop` under the virtual names
/// `build/map0legacymul/00000000.dat`, `build/map0legacymul/00000001.dat`, ... and are laid
/// out back to back.
#[derive(Debug)]
pub struct UopFile {
    logical_name: String,
    chunk_names: Vec<String>,
    chunk_hashes: Vec<u64>,
    archive: Arc<UopArchive>,
}

impl UopFile {
    /// Opens the archive at `path` as the logical file `logical_name` (for example `map0.mul`),
    /// whose chunk `i` is stored as `build/map0legacymul/{i:08}.dat`.
    ///
    /// `chunk_count` is the number of chunks the logical file is made of; every one of them
    /// must exist in the archive.
    pub fn open_legacy_mul(
        path: impl AsRef<Path>,
        logical_name: &str,
        chunk_count: u32,
    ) -> Result<Self, DataError> {
        Self::legacy_mul(Arc::new(UopArchive::open(path)?), logical_name, chunk_count)
    }

    /// Builds the logical file `logical_name` (for example `map0.mul`) from an opened archive.
    /// Chunk `i` must be stored as `build/map0legacymul/{i:08}.dat`.
    pub fn legacy_mul(
        archive: Arc<UopArchive>,
        logical_name: &str,
        chunk_count: u32,
    ) -> Result<Self, DataError> {
        let stem = logical_name
            .rsplit_once('.')
            .map_or(logical_name, |(stem, _)| stem);
        if stem.is_empty() {
            return Err(DataError::Malformed {
                what: format!(
                    "logical file name `{logical_name}` has no name before its extension"
                ),
            });
        }
        let prefix = format!("build/{}legacymul/", stem.to_ascii_lowercase());
        Self::with_chunk_names(archive, logical_name, &prefix, "dat", chunk_count)
    }

    /// Builds the logical file `logical_name` from an opened archive in which chunk `i` is
    /// stored under `{chunk_prefix}{i:08}.{chunk_extension}`.
    pub fn with_chunk_names(
        archive: Arc<UopArchive>,
        logical_name: &str,
        chunk_prefix: &str,
        chunk_extension: &str,
        chunk_count: u32,
    ) -> Result<Self, DataError> {
        let chunk_names: Vec<String> = (0..chunk_count)
            .map(|index| format!("{chunk_prefix}{index:08}.{chunk_extension}"))
            .collect();
        let chunk_hashes: Vec<u64> = chunk_names
            .iter()
            .map(String::as_str)
            .map(UopArchive::hash_name)
            .collect();
        let file = Self {
            logical_name: logical_name.to_owned(),
            chunk_names,
            chunk_hashes,
            archive,
        };
        for (index, hash) in file.chunk_hashes.iter().enumerate() {
            if file.archive.entry_hash(*hash).is_none() {
                return Err(DataError::MissingEntry {
                    path: file.archive.path().to_path_buf(),
                    name: format!(
                        "{logical_name} chunk {index} (`{}`)",
                        file.chunk_names[index]
                    ),
                });
            }
        }
        match file.chunk_length(0) {
            Some(length) if length > 0 => Ok(file),
            _ => Err(DataError::Malformed {
                what: format!(
                    "`{}`: first chunk of `{logical_name}` is empty",
                    file.archive.path().display()
                ),
            }),
        }
    }

    /// Name of the logical file this object reconstructs.
    #[must_use]
    pub fn logical_name(&self) -> &str {
        &self.logical_name
    }

    /// Number of chunks the file is made of.
    #[must_use]
    pub fn chunk_count(&self) -> u32 {
        self.chunk_hashes.len() as u32
    }

    /// Virtual name of chunk `index` inside the archive.
    #[must_use]
    pub fn chunk_name(&self, index: u32) -> &str {
        self.chunk_names
            .get(index as usize)
            .map_or("", String::as_str)
    }

    /// Inflated length of chunk `index`, or `None` when the chunk is absent.
    #[must_use]
    pub fn chunk_length(&self, index: u32) -> Option<u64> {
        let hash = *self.chunk_hashes.get(index as usize)?;
        self.archive
            .entry_hash(hash)
            .map(|entry| u64::from(entry.plain_length))
    }

    /// Hashes of the chunk names, in chunk order.
    #[must_use]
    pub(crate) fn chunk_hashes(&self) -> &[u64] {
        &self.chunk_hashes
    }

    /// Archive that stores the chunks.
    #[must_use]
    pub(crate) fn archive(&self) -> &Arc<UopArchive> {
        &self.archive
    }

    /// Returns the inflated chunk `index`.
    pub fn read_chunk(&self, index: u32) -> Result<Arc<[u8]>, DataError> {
        let hash = self.chunk_hash(index)?;
        self.archive.read_hash(hash, self.chunk_name(index))
    }

    /// Reads exactly `buf.len()` bytes of the logical file starting at `offset`. All chunks
    /// but the last have the size of chunk 0.
    pub fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), DataError> {
        let stride = self.chunk_length(0).ok_or_else(|| DataError::Malformed {
            what: format!("`{}` has no chunks", self.logical_name),
        })?;
        let chunk = offset / stride;
        let hash = self.chunk_hash(u32::try_from(chunk).map_err(|_| self.past_end(buf.len()))?)?;
        let within = offset % stride;
        self.archive
            .read_range(hash, &self.logical_name, within, buf)
    }

    fn chunk_hash(&self, index: u32) -> Result<u64, DataError> {
        self.chunk_hashes
            .get(index as usize)
            .copied()
            .ok_or_else(|| DataError::Malformed {
                what: format!(
                    "`{}` has {} chunks; chunk {index} does not exist",
                    self.logical_name,
                    self.chunk_count()
                ),
            })
    }

    fn past_end(&self, needed: usize) -> DataError {
        let stride = self.chunk_length(0).unwrap_or(0);
        DataError::UnexpectedEof {
            path: self.archive.path().to_path_buf(),
            offset: stride * u64::from(self.chunk_count()),
            needed,
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::testdata::{UopEntryDef, uop_image};

    const MAP_CHUNK: &str = "build/map0legacymul/00000000.dat";

    fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|index| (index * 7 % 251) as u8).collect()
    }

    #[test]
    fn hash_matches_the_name_hashes_stored_by_the_client() {
        // Values read from the block tables of the 7.0.116.0 `map*LegacyMUL.uop` files.
        assert_eq!(UopArchive::hash_name(MAP_CHUNK), 0xDBB7_AFA4_33A3_764B);
        assert_eq!(
            UopArchive::hash_name("build/map4legacymul/00000000.dat"),
            0xDEA3_9C86_55BA_717C
        );
    }

    #[test]
    fn hash_matches_lookup3_reference_vectors() {
        // Bob Jenkins' lookup3.c driver: hashlittle2 with zero seeds.
        assert_eq!(UopArchive::hash_name(""), 0xDEAD_BEEF_DEAD_BEEF);
        assert_eq!(
            UopArchive::hash_name("Four score and seven years ago"),
            (0xCE72_26E6_u64 << 32) | 0x1777_0551
        );
    }

    #[test]
    fn reads_stored_and_deflated_entries_by_name_in_both_layouts() {
        for data_first in [false, true] {
            let plain = pattern(5000);
            let image = uop_image(
                &[
                    UopEntryDef::stored("build/plain/00000000.dat", plain.clone()),
                    UopEntryDef::compressed("build/deflated/00000000.dat", plain.clone()),
                    UopEntryDef {
                        hash: Some(0x1234_5678_9ABC_DEF0),
                        name: String::new(),
                        data: vec![9u8; 4],
                        compress: false,
                        header_length: 137,
                    },
                ],
                data_first,
                2,
            );
            let archive = UopArchive::from_memory(image).expect("synthetic archive opens");
            assert_eq!(archive.len(), 3);
            assert_eq!(archive.version(), 5);
            assert!(!archive.is_empty());

            let stored = archive
                .read("build/plain/00000000.dat")
                .expect("stored entry");
            assert_eq!(&*stored, &plain);
            let deflated = archive
                .read("build/deflated/00000000.dat")
                .expect("deflated entry");
            assert_eq!(&*deflated, &plain);
            let by_hash = archive
                .read_hash(0x1234_5678_9ABC_DEF0, "custom")
                .expect("entry with fixed hash");
            assert_eq!(&*by_hash, &[9, 9, 9, 9]);

            let entry = archive.entry("build/deflated/00000000.dat").expect("entry");
            assert!(entry.compressed);
            assert_eq!(entry.plain_length, 5000);
            assert!(entry.stored_length < 5000);
            assert_eq!(entry.header_length, 12);
            assert!(archive.contains("build/deflated/00000000.dat"));
            assert_eq!(archive.path(), Path::new(crate::blob::MEMORY_LABEL));
        }
    }

    #[test]
    fn range_reads_do_not_touch_the_chunk_cache_for_stored_entries() {
        let plain = pattern(392);
        let image = uop_image(&[UopEntryDef::stored(MAP_CHUNK, plain.clone())], true, 1000);
        let archive = UopArchive::from_memory(image).expect("synthetic archive opens");
        let hash = UopArchive::hash_name(MAP_CHUNK);
        let mut buf = [0u8; 196];
        archive
            .read_range(hash, MAP_CHUNK, 196, &mut buf)
            .expect("second block");
        assert_eq!(&buf, &plain[196..392]);
        let stats = archive.cache_stats().expect("cache lock");
        assert_eq!(stats.misses, 0, "stored payloads bypass the chunk cache");

        // Ranges beyond the entry are rejected without reading or touching the buffer.
        buf[0] = 1;
        assert!(archive.read_range(hash, MAP_CHUNK, 197, &mut buf).is_err());
        assert!(
            archive
                .read_range(hash, MAP_CHUNK, u64::MAX, &mut buf)
                .is_err()
        );
        assert!(
            archive
                .read_range(0xDEAD_BEEF_DEAD_BEEF, "missing", 0, &mut buf)
                .is_err()
        );
        assert_eq!(
            buf[0], 1,
            "the buffer is left untouched on a rejected range"
        );
    }

    #[test]
    fn missing_names_are_errors_not_panics() {
        let image = uop_image(
            &[UopEntryDef::stored(MAP_CHUNK, vec![1, 2, 3])],
            false,
            1000,
        );
        let archive = UopArchive::from_memory(image).expect("synthetic archive opens");
        assert!(!archive.contains("build/map0legacymul/00000001.dat"));
        assert!(matches!(
            archive.read("build/map0legacymul/00000001.dat"),
            Err(DataError::MissingEntry { .. })
        ));
        assert!(archive.entry("").is_none());
    }

    #[test]
    fn chunk_cache_is_bounded_and_reuses_inflated_chunks() {
        let entries: Vec<UopEntryDef> = (0..4)
            .map(|index| {
                UopEntryDef::compressed(
                    &format!("build/map0legacymul/{index:08}.dat"),
                    pattern(10_000),
                )
            })
            .collect();
        let archive = UopArchive::from_memory(uop_image(&entries, false, 10))
            .expect("synthetic archive opens")
            .with_chunk_cache(2);

        let read = |index: u32| {
            let name = format!("build/map0legacymul/{index:08}.dat");
            let data = archive.read(&name).expect("chunk");
            assert_eq!(&*data, &pattern(10_000));
        };
        read(0);
        read(1);
        read(2); // evicts chunk 0
        let stats = archive.cache_stats().expect("cache lock");
        assert_eq!(
            (stats.hits, stats.misses, stats.evictions, stats.entries),
            (0, 3, 1, 2)
        );
        read(1); // hit; chunk 1 becomes the most recently used
        read(3); // evicts chunk 2
        read(1); // still cached
        let stats = archive.cache_stats().expect("cache lock");
        assert_eq!(
            (
                stats.hits,
                stats.misses,
                stats.evictions,
                stats.entries,
                stats.capacity
            ),
            (2, 4, 2, 2, 2)
        );
    }

    #[test]
    fn zero_sized_chunk_cache_still_reads() {
        let entries: Vec<UopEntryDef> = (0..3)
            .map(|index| UopEntryDef::compressed(&format!("c{index}"), vec![index as u8; 64]))
            .collect();
        let archive = UopArchive::from_memory(uop_image(&entries, false, 10))
            .expect("synthetic archive opens")
            .with_chunk_cache(0);
        for index in 0..3u8 {
            assert_eq!(
                &*archive.read(&format!("c{index}")).expect("chunk"),
                &[index; 64]
            );
        }
        let stats = archive.cache_stats().expect("cache lock");
        assert_eq!((stats.entries, stats.misses), (0, 3));
    }

    #[test]
    fn rejects_bad_magic_and_truncated_files() {
        let good = uop_image(&[UopEntryDef::stored(MAP_CHUNK, vec![7; 32])], false, 1000);

        let mut bad_magic = good.clone();
        bad_magic[0] = b'X';
        assert!(matches!(
            UopArchive::from_memory(bad_magic),
            Err(DataError::Malformed { .. })
        ));

        // Truncated inside the header, the table or the payload.
        for len in [0usize, 4, 12, 31, 32, 40, 77] {
            assert!(
                UopArchive::from_memory(good[..len].to_vec()).is_err(),
                "a {len}-byte file must not open"
            );
        }

        let entry = UopArchive::from_memory(good.clone())
            .expect("archive opens")
            .entry(MAP_CHUNK)
            .expect("entry");
        let payload_end = (entry.offset + u64::from(entry.plain_length)) as usize;
        let truncated = UopArchive::from_memory(good[..payload_end - 1].to_vec())
            .expect("a file truncated inside the payload still opens; reads fail lazily");
        assert!(matches!(
            truncated.read(MAP_CHUNK),
            Err(DataError::UnexpectedEof { .. })
        ));
    }

    #[test]
    fn rejects_tables_that_leave_or_loop_through_the_file() {
        let good = uop_image(&[UopEntryDef::stored(MAP_CHUNK, vec![7; 32])], false, 1000);

        let mut outside = good.clone();
        outside[12..20].copy_from_slice(&i64::MAX.to_le_bytes());
        assert!(UopArchive::from_memory(outside).is_err());

        let mut negative = good.clone();
        negative[12..20].copy_from_slice(&(-8i64).to_le_bytes());
        assert!(UopArchive::from_memory(negative).is_err());

        // The only table block points back at itself instead of ending the chain.
        let mut looping = good.clone();
        looping[36..44].copy_from_slice(&32i64.to_le_bytes());
        assert!(matches!(
            UopArchive::from_memory(looping),
            Err(DataError::Malformed { what }) if what.contains("loops")
        ));

        let mut huge_count = good.clone();
        huge_count[32..36].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(UopArchive::from_memory(huge_count).is_err());

        let mut negative_count = good;
        negative_count[32..36].copy_from_slice(&(-1i32).to_le_bytes());
        assert!(UopArchive::from_memory(negative_count).is_err());
    }

    #[test]
    fn corrupt_deflated_data_and_lying_lengths_are_errors() {
        let broken = uop_image(
            &[UopEntryDef::compressed(MAP_CHUNK, pattern(2048))],
            false,
            1000,
        );
        let entry = UopArchive::from_memory(broken.clone())
            .expect("opens")
            .entry(MAP_CHUNK)
            .expect("entry");
        let start = (entry.offset + u64::from(entry.header_length)) as usize;

        let mut corrupt = broken.clone();
        corrupt[start] ^= 0xFF;
        assert!(matches!(
            UopArchive::from_memory(corrupt)
                .expect("opens")
                .read(MAP_CHUNK),
            Err(DataError::Decompress { .. })
        ));

        // Table entry: offset(8) header(4) stored(4) plain(4); the plain length lies.
        let plain_length_at = 32 + 12 + 8 + 4 + 4;
        let mut lying = broken.clone();
        lying[plain_length_at..plain_length_at + 4].copy_from_slice(&4096u32.to_le_bytes());
        assert!(matches!(
            UopArchive::from_memory(lying)
                .expect("opens")
                .read(MAP_CHUNK),
            Err(DataError::Malformed { .. })
        ));

        // A declared size above the limit is refused before any allocation.
        let mut bomb = uop_image(
            &[UopEntryDef::compressed(MAP_CHUNK, pattern(16))],
            false,
            1000,
        );
        bomb[plain_length_at..plain_length_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(
            UopArchive::from_memory(bomb)
                .expect("opens")
                .read(MAP_CHUNK)
                .is_err()
        );
    }

    #[test]
    fn virtual_file_reassembles_numbered_chunks() {
        let chunk = |tag: u8| vec![tag; 392];
        let image = uop_image(
            &[
                // Chunks are stored out of order on purpose.
                UopEntryDef::stored("build/map2legacymul/00000001.dat", chunk(2)),
                UopEntryDef::compressed("build/map2legacymul/00000000.dat", chunk(1)),
                UopEntryDef::stored("build/map2legacymul/00000002.dat", vec![3; 196]),
            ],
            true,
            1,
        );
        let archive = Arc::new(UopArchive::from_memory(image).expect("archive opens"));
        let file = UopFile::legacy_mul(archive, "map2.mul", 3).expect("virtual file opens");
        assert_eq!(file.logical_name(), "map2.mul");
        assert_eq!(file.chunk_count(), 3);
        assert_eq!(file.chunk_name(1), "build/map2legacymul/00000001.dat");
        assert_eq!(file.chunk_name(3), "");
        assert_eq!(file.chunk_length(0), Some(392));
        assert_eq!(file.chunk_length(2), Some(196));
        assert_eq!(file.chunk_length(3), None);
        assert_eq!(&*file.read_chunk(1).expect("chunk"), &chunk(2));

        let mut buf = [0u8; 196];
        file.read_at(392, &mut buf).expect("second chunk");
        assert_eq!(buf, [2u8; 196]);
        file.read_at(784, &mut buf).expect("last, shorter chunk");
        assert_eq!(buf, [3u8; 196]);
        file.read_at(196, &mut buf).expect("deflated chunk");
        assert_eq!(buf, [1u8; 196]);
        // The last chunk is shorter than the stride: reading past its end is rejected.
        assert!(file.read_at(980, &mut buf).is_err());
        assert!(file.read_at(1176, &mut buf).is_err());
    }

    #[test]
    fn virtual_file_requires_every_chunk() {
        let image = uop_image(
            &[UopEntryDef::stored(
                "build/map0legacymul/00000000.dat",
                vec![1; 392],
            )],
            false,
            1000,
        );
        let archive = Arc::new(UopArchive::from_memory(image).expect("archive opens"));
        assert!(matches!(
            UopFile::legacy_mul(Arc::clone(&archive), "map0.mul", 2),
            Err(DataError::MissingEntry { .. })
        ));
        assert!(UopFile::legacy_mul(Arc::clone(&archive), "map0.mul", 1).is_ok());
        assert!(UopFile::legacy_mul(Arc::clone(&archive), "map0.mul", 0).is_err());
        assert!(UopFile::legacy_mul(Arc::clone(&archive), ".mul", 1).is_err());
        assert!(
            UopFile::legacy_mul(archive, "MAP0.mul", 1).is_ok(),
            "names are case-folded"
        );

        let empty = Arc::new(UopArchive::from_memory(uop_image(&[], false, 10)).expect("opens"));
        assert!(UopFile::legacy_mul(empty, "map0.mul", 0).is_err());
    }
}
