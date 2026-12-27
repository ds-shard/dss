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

#[cfg(test)]
mod tests {
    use uo_ecsr::{RelationData, RelationKind};
    use uo_types::Serial;

    use super::*;
    use crate::mapping::{decode_relation_payload_text, encode_relation_payload_text};

    fn decoded(json: &str) -> Result<Option<RelationData>, DbError> {
        decode_relation_payload_text(RelationKind::Holds, Some(json), "a holding")
    }

    #[test]
    fn a_holding_keeps_its_pinned_json_shape() {
        let mut words = Words::default();
        for (voice, tick, denies) in [(1, 100, false), (2, 120, true)] {
            assert!(words.add(Word {
                voice: Serial::new(voice),
                tick,
                denies,
            }));
        }
        let holding = RelationData::Holds(Holding {
            words,
            hops: 1,
            since_tick: 120,
        });
        let json = r#"{"hops":1,"since_tick":120,"words":[{"tick":100,"voice":"0x00000001"},{"denies":true,"tick":120,"voice":"0x00000002"}]}"#;
        let encoded = encode_relation_payload_text(RelationKind::Holds, Some(holding));
        assert!(matches!(encoded, Ok(Some(text)) if text == json));
        assert!(matches!(decoded(json), Ok(Some(data)) if data == holding));
    }

    #[test]
    fn a_holding_no_shard_writes_is_refused() {
        let word = |voice: u32| format!(r#"{{"voice":"0x{voice:08X}","tick":1}}"#);
        let of = |words: &[String]| {
            let words = words.join(",");
            format!(r#"{{"words":[{words}],"hops":0,"since_tick":1}}"#)
        };
        let nine: Vec<String> = (1..=9).map(word).collect();
        assert!(decoded(&of(&nine[..8])).is_ok());
        for json in [
            of(&nine),
            of(&[word(1), word(1)]),
            of(&[r#"{"voice":"0x00000001"}"#.to_string()]),
            r#"{"words":[],"hops":0}"#.to_string(),
            "[]".to_string(),
        ] {
            assert!(decoded(&json).is_err(), "{json}");
        }
    }
}
