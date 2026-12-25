//! JSON of what people say (RFC-0038 §7): the `Tale` component and the payload of `Holds`.

use serde::{Deserialize, Serialize};
use uo_ecsr::{Holding, MAX_VOICES, Tale, TaleKind, Voices};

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

/// `{"roots": ["0x00000001"], "denied_by": ["0x00000002"], "hops": 1, "since_tick": 100}`:
/// `denied_by` is left out when nobody denies it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HoldingPayloadJson {
    roots: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    denied_by: Vec<String>,
    hops: u8,
    since_tick: u64,
}

impl HoldingPayloadJson {
    pub(super) fn from_domain(holding: Holding) -> Self {
        let names = |voices: Voices| voices.iter().map(|voice| voice.to_string()).collect();
        Self {
            roots: names(holding.roots),
            denied_by: names(holding.denied_by),
            hops: holding.hops,
            since_tick: holding.since_tick,
        }
    }

    pub(super) fn into_domain(self, context: &str) -> Result<Holding, DbError> {
        let voices = |names: Vec<String>| {
            let mut voices = Voices::default();
            for name in names {
                if !voices.add(parse_serial(&name, context)?) {
                    return Err(DbError::invalid(
                        context,
                        format_args!("{name} is there twice, or is past {MAX_VOICES} voices"),
                    ));
                }
            }
            Ok(voices)
        };
        let (roots, denied_by) = (voices(self.roots)?, voices(self.denied_by)?);
        if let Some(both) = roots.iter().find(|&voice| denied_by.contains(voice)) {
            return Err(DbError::invalid(
                context,
                format_args!("{both} both vouches for a tale and denies it"),
            ));
        }
        Ok(Holding {
            roots,
            denied_by,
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
