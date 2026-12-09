//! Thin positional-I/O layer shared by every reader.
//!
//! Parsers in this crate run on byte slices; this module is the only place that touches the
//! filesystem. Reads are positional (`pread`-style), so a blob can be shared between threads
//! without holding any lock while the operating system performs I/O.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::error::DataError;

/// Label used for byte ranges that were supplied by the caller instead of read from disk.
pub(crate) const MEMORY_LABEL: &str = "<memory>";

/// Largest file that is loaded into memory in one piece (`tiledata.mul` is about 3 MiB).
const MAX_WHOLE_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// A readable byte range: an open client data file, or an in-memory image of one.
#[derive(Debug, Clone)]
pub(crate) struct Blob {
    name: PathBuf,
    len: u64,
    inner: BlobInner,
}

#[derive(Debug, Clone)]
enum BlobInner {
    File(Arc<File>),
    Memory(Arc<[u8]>),
}

impl Blob {
    /// Opens `path` for positional reads.
    pub(crate) fn open(path: &Path) -> Result<Self, DataError> {
        let io_error = |source| DataError::Io {
            path: path.to_path_buf(),
            source,
        };
        let file = File::open(path).map_err(io_error)?;
        let len = file.metadata().map_err(io_error)?.len();
        Ok(Self {
            name: path.to_path_buf(),
            len,
            inner: BlobInner::File(Arc::new(file)),
        })
    }

    /// Wraps bytes that were supplied by the caller.
    pub(crate) fn memory(bytes: impl Into<Arc<[u8]>>) -> Self {
        let bytes: Arc<[u8]> = bytes.into();
        Self {
            name: PathBuf::from(MEMORY_LABEL),
            len: bytes.len() as u64,
            inner: BlobInner::Memory(bytes),
        }
    }

    /// File name (or [`MEMORY_LABEL`] for in-memory images), used in error messages.
    pub(crate) fn name(&self) -> &Path {
        &self.name
    }

    /// Length in bytes.
    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    fn eof(&self, missing: u64) -> DataError {
        DataError::UnexpectedEof {
            path: self.name.clone(),
            offset: self.len,
            needed: usize::try_from(missing).unwrap_or(usize::MAX),
        }
    }

    /// Reads exactly `buf.len()` bytes starting at `offset`.
    pub(crate) fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), DataError> {
        let length = buf.len() as u64;
        let Some(end) = offset.checked_add(length) else {
            return Err(self.eof(u64::MAX));
        };
        if end > self.len {
            return Err(self.eof(end - self.len));
        }
        match &self.inner {
            BlobInner::File(file) => {
                read_exact_at(file, offset, buf).map_err(|source| DataError::Io {
                    path: self.name.clone(),
                    source,
                })
            }
            BlobInner::Memory(bytes) => {
                let Ok(start) = usize::try_from(offset) else {
                    return Err(self.eof(length));
                };
                let source = bytes
                    .get(start..start + buf.len())
                    .ok_or_else(|| self.eof(length))?;
                buf.copy_from_slice(source);
                Ok(())
            }
        }
    }

    /// Returns the whole content. Whole-file loads are capped so that a corrupt length cannot
    /// trigger an unbounded allocation.
    pub(crate) fn read_all(&self) -> Result<Vec<u8>, DataError> {
        if self.len > MAX_WHOLE_FILE_BYTES {
            return Err(DataError::Malformed {
                what: format!(
                    "`{}` is too large to load whole ({} bytes)",
                    self.name.display(),
                    self.len
                ),
            });
        }
        let mut out = vec![0u8; self.len as usize];
        self.read_at(0, &mut out)?;
        Ok(out)
    }
}

/// Reads exactly `buf.len()` bytes at `offset` without moving the file cursor.
#[cfg(unix)]
fn read_exact_at(file: &File, offset: u64, buf: &mut [u8]) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(buf, offset)
}

/// Reads exactly `buf.len()` bytes at `offset` without moving the file cursor.
#[cfg(windows)]
fn read_exact_at(file: &File, offset: u64, buf: &mut [u8]) -> io::Result<()> {
    use std::os::windows::fs::FileExt as _;
    let mut done = 0usize;
    while done < buf.len() {
        let read = file.seek_read(&mut buf[done..], offset + done as u64)?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "unexpected end of file",
            ));
        }
        done += read;
    }
    Ok(())
}

/// Reads exactly `buf.len()` bytes at `offset` without moving the file cursor.
#[cfg(not(any(unix, windows)))]
fn read_exact_at(_file: &File, _offset: u64, _buf: &mut [u8]) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "positional file reads are not available on this platform",
    ))
}
