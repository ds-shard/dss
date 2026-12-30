//! Bounds-checked little-endian decoding of in-memory client data.

use crate::error::DataError;

/// Sequential decoder over a little-endian byte slice. Every read is bounds-checked and a
/// read past the end yields [`DataError::Malformed`] instead of panicking.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Reader<'a> {
    label: &'static str,
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    /// Starts decoding `bytes`; `label` names the structure in error messages.
    pub(crate) fn new(label: &'static str, bytes: &'a [u8]) -> Self {
        Self {
            label,
            bytes,
            position: 0,
        }
    }

    /// Number of bytes not yet consumed.
    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len() - self.position
    }

    fn truncated(&self, needed: usize) -> DataError {
        DataError::Malformed {
            what: format!(
                "{} is truncated at byte {} (needed {needed} more bytes)",
                self.label, self.position
            ),
        }
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], DataError> {
        let end = self
            .position
            .checked_add(count)
            .ok_or_else(|| self.truncated(count))?;
        let slice = self
            .bytes
            .get(self.position..end)
            .ok_or_else(|| self.truncated(count))?;
        self.position = end;
        Ok(slice)
    }

    /// Reads exactly `N` bytes.
    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N], DataError> {
        let slice = self.take(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(slice);
        Ok(out)
    }

    /// Reads the next `count` bytes as they stand.
    pub(crate) fn bytes(&mut self, count: usize) -> Result<&'a [u8], DataError> {
        self.take(count)
    }

    /// Reads a `u8`.
    pub(crate) fn u8(&mut self) -> Result<u8, DataError> {
        Ok(self.array::<1>()?[0])
    }

    /// Reads a little-endian `u16`.
    pub(crate) fn u16(&mut self) -> Result<u16, DataError> {
        Ok(u16::from_le_bytes(self.array::<2>()?))
    }

    /// Reads a little-endian `u32`.
    pub(crate) fn u32(&mut self) -> Result<u32, DataError> {
        Ok(u32::from_le_bytes(self.array::<4>()?))
    }

    /// Reads a little-endian `u64`.
    pub(crate) fn u64(&mut self) -> Result<u64, DataError> {
        Ok(u64::from_le_bytes(self.array::<8>()?))
    }

    /// Reads a little-endian `i16`.
    pub(crate) fn i16(&mut self) -> Result<i16, DataError> {
        Ok(i16::from_le_bytes(self.array::<2>()?))
    }

    /// Reads a little-endian `i32`.
    pub(crate) fn i32(&mut self) -> Result<i32, DataError> {
        Ok(i32::from_le_bytes(self.array::<4>()?))
    }

    /// Reads a little-endian `i64`.
    pub(crate) fn i64(&mut self) -> Result<i64, DataError> {
        Ok(i64::from_le_bytes(self.array::<8>()?))
    }

    /// Skips `count` bytes.
    pub(crate) fn skip(&mut self, count: usize) -> Result<(), DataError> {
        self.take(count).map(|_| ())
    }
}
