//! Op-log JSON of world facts (RFC-0008): spawns, components, relations and factions.

use uo_ecsr::{ComponentKind, RelationTarget, SnapshotRelation};

use super::*;
use crate::mapping::{
    decode_component, decode_components, decode_relation_data, encode_component, encode_components,
    encode_relation_data,
};

/// `{"serial": "0x00000001", "mobile": true, "prefab": "Human"}` (`prefab` may be `null`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnJson {
    serial: String,
    mobile: bool,
    prefab: Option<String>,
}

/// `{"serial": "0x80000000", "prefab": null}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnSocialJson {
    serial: String,
    prefab: Option<String>,
}

/// `{"serial": "0x40000001"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SerialJson {
    serial: String,
}

/// `{"serial": "0x00000001", "type": "Hue", "data": {"hue": 1002}}`; `data` is the
/// component's snapshot encoding.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetComponentJson {
    serial: String,
    #[serde(rename = "type")]
    type_name: String,
    data: serde_json::Value,
}

/// `{"serial": "0x00000001", "type": "Hue"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveComponentJson {
    serial: String,
    #[serde(rename = "type")]
    type_name: String,
}

/// `{"subject": "0x40000002", "relation": "ContainedIn", "object": "serial:0x40000001"}`, with
/// the same relation names and object keys as the `relations` table, and an optional `payload`
/// for data-bearing relations (`Opinion`, `Owes`, `CollectiveMember`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RelationJson {
    subject: String,
    relation: String,
    object: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    payload: Option<serde_json::Value>,
}

impl RelationJson {
    pub(crate) fn of(relation: &SnapshotRelation) -> Result<Self, DbError> {
        Ok(Self {
            subject: relation.subject.to_string(),
            relation: relation.kind.as_str().to_string(),
            object: relation.target.object_key(),
            payload: encode_relation_data(relation.kind, relation.data)?,
        })
    }

    pub(crate) fn of_removal(relation: &SnapshotRelation) -> Self {
        Self {
            subject: relation.subject.to_string(),
            relation: relation.kind.as_str().to_string(),
            object: relation.target.object_key(),
            payload: None,
        }
    }

    /// Rebuilds the relation; `context` names where it was stored in error messages.
    pub(crate) fn into_relation(
        self,
        require_data: bool,
        context: &str,
    ) -> Result<SnapshotRelation, DbError> {
        let kind = RelationKind::parse(&self.relation).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("unknown relation kind {:?}", self.relation),
            )
        })?;
        let data = decode_relation_data(kind, self.payload, require_data, context)?;
        Ok(SnapshotRelation {
            subject: parse_serial(&self.subject, context)?,
            kind,
            target: RelationTarget::parse_object_key(&self.object).ok_or_else(|| {
                DbError::invalid(
                    context,
                    format_args!("unknown relation target {:?}", self.object),
                )
            })?,
            data,
        })
    }
}

/// `{"name": "Britain"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FactionJson {
    name: String,
}

/// The JSON payload of `fact`, as stored in `ops.payload`.
pub(super) fn encode_fact(fact: &Fact) -> Result<Vec<u8>, DbError> {
    let json = match fact {
        Fact::Spawn {
            serial,
            mobile,
            prefab,
        } => serde_json::to_vec(&SpawnJson {
            serial: serial.to_string(),
            mobile: *mobile,
            prefab: prefab.clone(),
        }),
        Fact::SpawnSocial { serial, prefab } => serde_json::to_vec(&SpawnSocialJson {
            serial: serial.to_string(),
            prefab: prefab.clone(),
        }),
        Fact::Despawn { serial } | Fact::ReserveSerial { serial } => {
            serde_json::to_vec(&SerialJson {
                serial: serial.to_string(),
            })
        }
        Fact::SetComponent { serial, component } => serde_json::to_vec(&SetComponentJson {
            serial: serial.to_string(),
            type_name: component.type_name().to_string(),
            data: serde_json::from_str(&encode_component(component)?)?,
        }),
        Fact::RemoveComponent { serial, kind } => serde_json::to_vec(&RemoveComponentJson {
            serial: serial.to_string(),
            type_name: kind.as_str().to_string(),
        }),
        Fact::AddRelation(relation) => serde_json::to_vec(&RelationJson::of(relation)?),
        Fact::RemoveRelation(relation) => serde_json::to_vec(&RelationJson::of_removal(relation)),
        Fact::DefineFaction { name } => serde_json::to_vec(&FactionJson { name: name.clone() }),
        Fact::DefinePrefab { name, components } => serde_json::to_vec(&DefinePrefabJson {
            name: name.clone(),
            components: serde_json::from_str(&encode_components(components, name)?)?,
        }),
    };
    json.map_err(DbError::from)
}

/// Rebuilds the fact stored with `kind` and `payload`.
pub(super) fn decode_fact(kind: i64, payload: &[u8], context: OpContext) -> Result<Fact, DbError> {
    let kind = OpKind::from_code(kind)
        .ok_or_else(|| context.error(format_args!("unknown op kind {kind}")))?;
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    Ok(match kind {
        OpKind::Spawn => {
            let json: SpawnJson = parse_payload(payload, context)?;
            Fact::Spawn {
                serial: serial(&json.serial)?,
                mobile: json.mobile,
                prefab: json.prefab,
            }
        }
        OpKind::SpawnSocial => {
            let json: SpawnSocialJson = parse_payload(payload, context)?;
            Fact::SpawnSocial {
                serial: serial(&json.serial)?,
                prefab: json.prefab,
            }
        }
        OpKind::Despawn => {
            let json: SerialJson = parse_payload(payload, context)?;
            Fact::Despawn {
                serial: serial(&json.serial)?,
            }
        }
        OpKind::SetComponent => {
            let json: SetComponentJson = parse_payload(payload, context)?;
            let data = serde_json::to_string(&json.data)?;
            Fact::SetComponent {
                serial: serial(&json.serial)?,
                component: decode_component(&json.type_name, &data, &context.to_string())
                    .map_err(|err| context.wrap(err))?,
            }
        }
        OpKind::RemoveComponent => {
            let json: RemoveComponentJson = parse_payload(payload, context)?;
            Fact::RemoveComponent {
                serial: serial(&json.serial)?,
                kind: ComponentKind::parse(&json.type_name).ok_or_else(|| {
                    context.error(format_args!("unknown component type {:?}", json.type_name))
                })?,
            }
        }
        OpKind::AddRelation => Fact::AddRelation(decode_relation(payload, true, context)?),
        OpKind::RemoveRelation => Fact::RemoveRelation(decode_relation(payload, false, context)?),
        OpKind::DefineFaction => {
            let json: FactionJson = parse_payload(payload, context)?;
            Fact::DefineFaction { name: json.name }
        }
        OpKind::ReserveSerial => {
            let json: SerialJson = parse_payload(payload, context)?;
            Fact::ReserveSerial {
                serial: serial(&json.serial)?,
            }
        }
        OpKind::DefinePrefab => {
            let json: DefinePrefabJson = parse_payload(payload, context)?;
            let components = serde_json::to_string(&json.components)?;
            Fact::DefinePrefab {
                components: decode_components(&components, &context.to_string())
                    .map_err(|err| context.wrap(err))?,
                name: json.name,
            }
        }
    })
}

fn decode_relation(
    payload: &[u8],
    require_data: bool,
    context: OpContext,
) -> Result<SnapshotRelation, DbError> {
    let json: RelationJson = parse_payload(payload, context)?;
    json.into_relation(require_data, &context.to_string())
        .map_err(|err| context.wrap(err))
}
