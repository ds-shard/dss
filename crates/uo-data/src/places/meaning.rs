//! The hash of what a document says, whatever way it is written (RFC-0067 §8).

use serde::Serialize;
use toml::Value;

use super::Fault;
use crate::dungeon::manifest::Fnv1a64;

/// Tables whose order says something: a building's storeys go from the ground up.
const IN_ORDER: &str = "storeys";
/// Lists of plain values whose order says nothing.
const ANY_ORDER: [&str; 3] = ["open_air", "points", "states"];

/// Hashes `document` as it was read, so with every measure it leaves out filled in.
pub(super) fn hash(document: &impl Serialize) -> Result<u64, Fault> {
    let value = Value::try_from(document).map_err(|err| Fault::new("document", err.to_string()))?;
    let mut hash = Fnv1a64::new();
    hash.write_str(&canonical("", &value));
    Ok(hash.finish())
}

/// `value`, found under `key`, written the one way there is to write it.
fn canonical(key: &str, value: &Value) -> String {
    match value {
        Value::String(it) => format!("{}:{it}", it.len()),
        Value::Table(it) => {
            // A list with nothing in it says as much as none.
            let said = it
                .iter()
                .filter(|(_, value)| !matches!(value, Value::Array(it) if it.is_empty()));
            let mut said: Vec<String> = said
                .map(|(key, value)| format!("{}:{key}={}", key.len(), canonical(key, value)))
                .collect();
            said.sort_unstable();
            format!("{{{}}}", said.join(","))
        }
        Value::Array(it) => {
            let tables = it.iter().all(Value::is_table);
            let mut each: Vec<String> = it.iter().map(|it| canonical("", it)).collect();
            if (tables && key != IN_ORDER) || ANY_ORDER.contains(&key) {
                each.sort_unstable();
            }
            format!("[{}]", each.join(","))
        }
        Value::Integer(it) => it.to_string(),
        Value::Boolean(it) => it.to_string(),
        // No document has any of these; they are here to be told apart if one ever does.
        Value::Float(it) => format!("f{}", it.to_bits()),
        Value::Datetime(it) => format!("d{it}"),
    }
}
