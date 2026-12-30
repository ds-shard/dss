//! What a carta was made of.

use std::collections::BTreeMap;

use toml::Value;

use super::{Digest, FORMAT, malformed};
use crate::error::DataError;

/// What a carta was made of: everything that decides what comes out, and nothing else. No date,
/// path or machine is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    generator: String,
    version: u32,
    seed: u64,
    size: (u16, u16),
    inputs: BTreeMap<String, Digest>,
}

impl Recipe {
    /// Land of `size`, `(width, height)` in tiles, that `version` of `generator` grows from
    /// `seed`, so far from no document. The size counts: Rafdonia has another coast on a facet of
    /// another size.
    #[must_use]
    pub fn new(generator: &str, version: u32, seed: u64, size: (u16, u16)) -> Self {
        Self {
            generator: generator.to_owned(),
            version,
            seed,
            size,
            inputs: BTreeMap::new(),
        }
    }

    /// With the document `name`, by what it says: comments and the order of keys do not count.
    /// The order of a list does, for a generator may go by it.
    ///
    /// # Errors
    /// `source` is not TOML.
    pub fn with_document(mut self, name: &str, source: &str) -> Result<Self, DataError> {
        let table: toml::Table = source
            .parse()
            .map_err(|err| malformed(format!("document `{name}`: {err}")))?;
        let mut said = Vec::new();
        say(&Value::Table(table), &mut said);
        self.inputs.insert(name.to_owned(), Digest::of(&said));
        Ok(self)
    }

    /// The generator's name.
    #[must_use]
    pub fn generator(&self) -> &str {
        &self.generator
    }

    /// The generator's version.
    #[must_use]
    pub const fn version(&self) -> u32 {
        self.version
    }

    /// The seed.
    #[must_use]
    pub const fn seed(&self) -> u64 {
        self.seed
    }

    /// `(width, height)` of the land, in tiles.
    #[must_use]
    pub const fn size(&self) -> (u16, u16) {
        self.size
    }

    /// The name of this recipe. It covers [`FORMAT`], so land written another way is made of
    /// something else.
    #[must_use]
    pub fn digest(&self) -> Digest {
        let mut bytes = b"RECIPE".to_vec();
        bytes.extend(FORMAT.to_le_bytes());
        text(&self.generator, &mut bytes);
        bytes.extend(self.version.to_le_bytes());
        bytes.extend(self.seed.to_le_bytes());
        bytes.extend(self.size.0.to_le_bytes());
        bytes.extend(self.size.1.to_le_bytes());
        for (name, digest) in &self.inputs {
            text(name, &mut bytes);
            bytes.extend(digest.0);
        }
        Digest::of(&bytes)
    }
}

/// Writes `it` with its length before it, so that no two texts run into each other.
fn text(it: &str, out: &mut Vec<u8>) {
    out.extend((it.len() as u64).to_le_bytes());
    out.extend(it.as_bytes());
}

/// Writes `value` the one way there is to write it: its kind, its size and what it holds.
fn say(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::String(it) => {
            out.push(b's');
            text(it, out);
        }
        Value::Integer(it) => {
            out.push(b'i');
            out.extend(it.to_le_bytes());
        }
        Value::Float(it) => {
            out.push(b'f');
            out.extend(it.to_bits().to_le_bytes());
        }
        Value::Boolean(it) => out.extend([b'b', u8::from(*it)]),
        Value::Datetime(it) => {
            out.push(b'd');
            text(&it.to_string(), out);
        }
        Value::Array(it) => {
            out.push(b'a');
            out.extend((it.len() as u64).to_le_bytes());
            it.iter().for_each(|value| say(value, out));
        }
        Value::Table(it) => {
            out.push(b't');
            out.extend((it.len() as u64).to_le_bytes());
            // `toml` may be built to keep the order of the file, so it is not trusted to sort.
            for (key, value) in it.iter().collect::<BTreeMap<_, _>>() {
                text(key, out);
                say(value, out);
            }
        }
    }
}
