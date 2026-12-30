//! Component JSON of what players leave on the ground (RFC-0021 §6).

use serde::{Deserialize, Serialize};
use uo_ecsr::Litter;

use super::ComponentJson;
use crate::error::DbError;

/// `{"until_tick": 72000}`: the tick from which it goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LitterJson {
    until_tick: u64,
}

impl ComponentJson for LitterJson {
    type Domain = Litter;

    fn from_domain(value: &Litter) -> Self {
        Self {
            until_tick: value.until_tick,
        }
    }

    fn into_domain(self, _context: &str) -> Result<Litter, DbError> {
        Ok(Litter {
            until_tick: self.until_tick,
        })
    }
}

/// Its pinned document.
#[cfg(test)]
pub(super) fn samples() -> Vec<(uo_ecsr::SnapshotComponent, &'static str)> {
    let litter = Litter { until_tick: 72_000 };
    vec![(
        uo_ecsr::SnapshotComponent::Litter(litter),
        r#"{"until_tick":72000}"#,
    )]
}
