//! JSON of what people say (RFC-0038 §7): the `Tale` component and the payload of `Holds`.

use serde::{Deserialize, Serialize};
use uo_ecsr::{Holding, MAX_VOICES, Tale, TaleKind, Word, Words};

use super::{ComponentJson, parse_serial};
use crate::error::DbError;

/// `{"kind": "murder", "since_tick": 100}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TaleJson {
    kind: String,
    since_tick: u64,
}

impl ComponentJson for TaleJson {
    type Domain = Tale;

    fn from_domain(value: &Tale) -> Self {
        Self {
            kind: value.kind.as_str().to_string(),
            since_tick: value.since_tick,
        }
    }

    fn into_domain(self, context: &str) -> Result<Tale, DbError> {
        let kind = TaleKind::parse(&self.kind).ok_or_else(|| {
            DbError::invalid(context, format_args!("unknown tale {:?}", self.kind))
        })?;
        Ok(Tale {
            kind,
            since_tick: self.since_tick,
        })
    }
}

/// `{"words": [{"voice": "0x00000001", "tick": 100}, {"voice": "0x00000002", "tick": 120,
/// "denies": true}], "hops": 1, "since_tick": 100}`: `denies` is there only when it is true.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HoldingPayloadJson {
    words: Vec<WordJson>,
    hops: u8,
    since_tick: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WordJson {
    voice: String,
    tick: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    denies: bool,
}

impl HoldingPayloadJson {
    pub(super) fn from_domain(holding: Holding) -> Self {
        let words = holding.words.iter().map(|word| WordJson {
            voice: word.voice.to_string(),
            tick: word.tick,
            denies: word.denies,
        });
        Self {
            words: words.collect(),
            hops: holding.hops,
            since_tick: holding.since_tick,
        }
    }

    pub(super) fn into_domain(self, context: &str) -> Result<Holding, DbError> {
        let mut words = Words::default();
        for WordJson {
            voice,
            tick,
            denies,
        } in self.words
        {
            let word = Word {
                voice: parse_serial(&voice, context)?,
                tick,
                denies,
            };
            if !words.add(word) {
                return Err(DbError::invalid(
                    context,
                    format_args!("{voice} speaks twice, or is past {MAX_VOICES} voices"),
                ));
            }
        }
        Ok(Holding {
            words,
            hops: self.hops,
            since_tick: self.since_tick,
        })
    }
}

#[cfg(test)]
pub(super) fn samples() -> Vec<(uo_ecsr::SnapshotComponent, &'static str)> {
    vec![(
        uo_ecsr::SnapshotComponent::Tale(Tale {
            kind: TaleKind::Murder,
            since_tick: 100,
        }),
        r#"{"kind":"murder","since_tick":100}"#,
    )]
}
