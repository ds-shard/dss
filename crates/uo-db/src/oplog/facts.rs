//! Fact payloads of the op-log: the JSON written for each [`Fact`] and read back.

use super::*;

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
