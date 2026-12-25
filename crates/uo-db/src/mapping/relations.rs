//! Relation payloads (`relations.payload_json` and op-log relation facts): the JSON of the
//! data a non-fragmenting pair carries.

use serde::{Deserialize, Serialize};
use uo_ecsr::{OPINION_MAX, OPINION_MIN, RelationData, RelationKind};

use super::tales::HoldingPayloadJson;
use super::{collective_role_from_name, collective_role_name};
use crate::error::DbError;

/// `{"score": 500}`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpinionPayloadJson {
    score: i16,
}

/// `{"amount": 250}`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OwesPayloadJson {
    amount: u32,
}

/// `{"count": 12}`: kills of a species (RFC-0033).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpeciesKillsPayloadJson {
    count: u32,
}

/// `{"count": 1}`: how many of someone's murders are known (RFC-0038).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct KnownMurdersPayloadJson {
    count: u16,
}

/// `{"taming_progress": 400, "absorbed_tick": 10}`: an absorbed essence (RFC-0033).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AbsorbedEssencePayloadJson {
    taming_progress: u16,
    absorbed_tick: u64,
}

/// `{"role": "founder"}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CollectiveMemberPayloadJson {
    role: String,
}

/// Encodes a [`RelationData`] payload as an optional JSON value for `RelationJson`.
pub(crate) fn encode_relation_data(
    kind: RelationKind,
    data: Option<RelationData>,
) -> Result<Option<serde_json::Value>, DbError> {
    match (kind, data) {
        (RelationKind::Opinion, Some(RelationData::Opinion(score))) => {
            if !(OPINION_MIN..=OPINION_MAX).contains(&score) {
                return Err(DbError::invalid(
                    "Opinion",
                    format_args!("score {score} outside {OPINION_MIN}..={OPINION_MAX}"),
                ));
            }
            Ok(Some(serde_json::to_value(OpinionPayloadJson { score })?))
        }
        (RelationKind::Owes, Some(RelationData::Owes(amount))) => {
            Ok(Some(serde_json::to_value(OwesPayloadJson { amount })?))
        }
        (RelationKind::CollectiveMember, Some(RelationData::CollectiveMember(role))) => {
            Ok(Some(serde_json::to_value(CollectiveMemberPayloadJson {
                role: collective_role_name(role).to_string(),
            })?))
        }
        (RelationKind::SpeciesKills, Some(RelationData::SpeciesKills(count))) => {
            Ok(Some(serde_json::to_value(SpeciesKillsPayloadJson {
                count,
            })?))
        }
        (RelationKind::KnownMurders, Some(RelationData::KnownMurders(count))) => {
            Ok(Some(serde_json::to_value(KnownMurdersPayloadJson {
                count,
            })?))
        }
        (RelationKind::AbsorbedEssence, Some(RelationData::AbsorbedEssence(held))) => {
            Ok(Some(serde_json::to_value(AbsorbedEssencePayloadJson {
                taming_progress: held.taming_progress,
                absorbed_tick: held.absorbed_tick,
            })?))
        }
        (RelationKind::Holds, Some(RelationData::Holds(holding))) => Ok(Some(
            serde_json::to_value(HoldingPayloadJson::from_domain(holding))?,
        )),
        (k, None) if !k.has_data() => Ok(None),
        (k, None) => Err(DbError::invalid(
            k.as_str(),
            "missing required relation payload",
        )),
        (k, Some(_)) => Err(DbError::invalid(
            k.as_str(),
            "relation payload kind mismatch",
        )),
    }
}

/// Encodes a [`RelationData`] payload as optional JSON text for the `relations.payload_json` column.
pub(crate) fn encode_relation_payload_text(
    kind: RelationKind,
    data: Option<RelationData>,
) -> Result<Option<String>, DbError> {
    encode_relation_data(kind, data)?
        .map(|val| serde_json::to_string(&val).map_err(DbError::from))
        .transpose()
}

/// Decodes a [`RelationData`] payload from a `serde_json::Value`, validating relation kind and
/// value bounds. When `require_data` is `false` (e.g. `RemoveRelation`), `None` is accepted for
/// data-bearing relations.
pub(crate) fn decode_relation_data(
    kind: RelationKind,
    payload: Option<serde_json::Value>,
    require_data: bool,
    context: &str,
) -> Result<Option<RelationData>, DbError> {
    match (kind, payload) {
        (k, Some(_)) if !k.has_data() => Err(DbError::invalid(
            context,
            "this build cannot read a relation payload",
        )),
        (k, None) if !k.has_data() => Ok(None),
        (k, None) => {
            if require_data {
                Err(DbError::invalid(
                    context,
                    format_args!("missing required relation payload for {}", k.as_str()),
                ))
            } else {
                Ok(None)
            }
        }
        (RelationKind::Opinion, Some(val)) => {
            if !val.is_object() {
                return Err(DbError::invalid(
                    context,
                    "malformed JSON (expected an object)",
                ));
            }
            let parsed: OpinionPayloadJson = serde_json::from_value(val)
                .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
            if !(OPINION_MIN..=OPINION_MAX).contains(&parsed.score) {
                return Err(DbError::invalid(
                    context,
                    format_args!(
                        "opinion score {} outside {OPINION_MIN}..={OPINION_MAX}",
                        parsed.score
                    ),
                ));
            }
            Ok(Some(RelationData::Opinion(parsed.score)))
        }
        (RelationKind::Owes, Some(val)) => {
            if !val.is_object() {
                return Err(DbError::invalid(
                    context,
                    "malformed JSON (expected an object)",
                ));
            }
            let parsed: OwesPayloadJson = serde_json::from_value(val)
                .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
            Ok(Some(RelationData::Owes(parsed.amount)))
        }
        (RelationKind::CollectiveMember, Some(val)) => {
            if !val.is_object() {
                return Err(DbError::invalid(
                    context,
                    "malformed JSON (expected an object)",
                ));
            }
            let parsed: CollectiveMemberPayloadJson = serde_json::from_value(val)
                .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
            let role = collective_role_from_name(&parsed.role).ok_or_else(|| {
                DbError::invalid(
                    context,
                    format_args!("unknown collective role {:?}", parsed.role),
                )
            })?;
            Ok(Some(RelationData::CollectiveMember(role)))
        }
        (RelationKind::SpeciesKills, Some(val)) => {
            if !val.is_object() {
                return Err(DbError::invalid(
                    context,
                    "malformed JSON (expected an object)",
                ));
            }
            let parsed: SpeciesKillsPayloadJson = serde_json::from_value(val)
                .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
            Ok(Some(RelationData::SpeciesKills(parsed.count)))
        }
        (RelationKind::KnownMurders, Some(val)) => {
            if !val.is_object() {
                return Err(DbError::invalid(
                    context,
                    "malformed JSON (expected an object)",
                ));
            }
            let parsed: KnownMurdersPayloadJson = serde_json::from_value(val)
                .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
            Ok(Some(RelationData::KnownMurders(parsed.count)))
        }
        (RelationKind::Holds, Some(val)) => {
            if !val.is_object() {
                return Err(DbError::invalid(
                    context,
                    "malformed JSON (expected an object)",
                ));
            }
            let parsed: HoldingPayloadJson = serde_json::from_value(val)
                .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
            Ok(Some(RelationData::Holds(parsed.into_domain(context)?)))
        }
        (RelationKind::AbsorbedEssence, Some(val)) => {
            if !val.is_object() {
                return Err(DbError::invalid(
                    context,
                    "malformed JSON (expected an object)",
                ));
            }
            let parsed: AbsorbedEssencePayloadJson = serde_json::from_value(val)
                .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
            if parsed.taming_progress > uo_ecsr::ESSENCE_TAMING_MAX {
                return Err(DbError::invalid(
                    context,
                    format_args!(
                        "taming {} exceeds {}",
                        parsed.taming_progress,
                        uo_ecsr::ESSENCE_TAMING_MAX
                    ),
                ));
            }
            Ok(Some(RelationData::AbsorbedEssence(
                uo_ecsr::AbsorbedEssence {
                    taming_progress: parsed.taming_progress,
                    absorbed_tick: parsed.absorbed_tick,
                },
            )))
        }
        _ => unreachable!("handled above"),
    }
}

/// Decodes a [`RelationData`] payload from the `relations.payload_json` column.
pub(crate) fn decode_relation_payload_text(
    kind: RelationKind,
    payload: Option<&str>,
    context: &str,
) -> Result<Option<RelationData>, DbError> {
    let val = match payload {
        None => None,
        Some(text) => {
            if !kind.has_data() {
                return Err(DbError::invalid(
                    context,
                    "this build cannot read a relation payload",
                ));
            }
            if !text.trim_start().starts_with('{') {
                return Err(DbError::invalid(
                    context,
                    "malformed JSON (expected an object)",
                ));
            }
            let parsed: serde_json::Value = serde_json::from_str(text)
                .map_err(|err| DbError::invalid(context, format_args!("malformed JSON ({err})")))?;
            Some(parsed)
        }
    };
    decode_relation_data(kind, val, true, context)
}
