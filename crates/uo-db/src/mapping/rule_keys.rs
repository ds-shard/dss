//! Component JSON for what the shard's rules know an entity by (RFC-0053).

use serde::{Deserialize, Serialize};
use uo_ecsr::RuleKey;

use super::ComponentJson;
use crate::error::DbError;

/// `{"key": "goblin"}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RuleKeyJson {
    key: String,
}

/// The key `text`, or why it is not one.
pub(crate) fn parse(text: &str) -> Result<RuleKey, String> {
    RuleKey::new(text).ok_or_else(|| format!("{text:?} is no rule key"))
}

impl ComponentJson for RuleKeyJson {
    type Domain = RuleKey;

    fn from_domain(value: &RuleKey) -> Self {
        Self {
            key: value.to_string(),
        }
    }

    fn into_domain(self, context: &str) -> Result<RuleKey, DbError> {
        parse(&self.key).map_err(|why| DbError::invalid(context, why))
    }
}

/// One pinned document per component here.
#[cfg(test)]
pub(super) fn samples() -> Vec<(uo_ecsr::SnapshotComponent, &'static str)> {
    vec![(
        uo_ecsr::SnapshotComponent::RuleKey(RuleKey::of("goblin")),
        r#"{"key":"goblin"}"#,
    )]
}
