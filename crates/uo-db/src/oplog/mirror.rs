//! Op-log JSON of the mirror commands: spirits of two facets and entanglement (codes `160..=164`).

use serde::{Deserialize, Serialize};
use uo_ecsr::GameCommand;
use uo_types::{Facet, Serial};

use super::{CommandKind, CommandRecord, OpContext, kind::parse_result, parse_payload};
use crate::error::DbError;
use crate::mapping::{PointJson, parse_serial};

/// `{"name": "Wisp", "body": 58, "material_facet": 0, "mirror_facet": 3, "at": {...},
/// "phase_hue": 1152, "anchor_strength": 1000, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnMirrorSpiritJson {
    name: String,
    body: u16,
    material_facet: u8,
    mirror_facet: u8,
    at: PointJson,
    phase_hue: u16,
    anchor_strength: u16,
    result: String,
}

/// `{"a": "0x40000001", "b": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EntanglePairJson {
    a: String,
    b: String,
    result: String,
}

/// `{"anchor": "0x40000001", "intensity": 400, "reason": "trauma", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PerturbMirrorJson {
    anchor: String,
    intensity: u16,
    reason: String,
    result: String,
}

/// `{"decay": 100, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StepMirrorPhaseJson {
    decay: u16,
    result: String,
}

/// The payload of a mirror command, `result` being its stored outcome.
pub(super) fn encode(command: &GameCommand, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        GameCommand::SpawnMirrorSpirit {
            name,
            body,
            material_facet,
            mirror_facet,
            at,
            phase_hue,
            anchor_strength,
        } => serde_json::to_vec(&SpawnMirrorSpiritJson {
            name: name.clone(),
            body: *body,
            material_facet: material_facet.id(),
            mirror_facet: mirror_facet.id(),
            at: (*at).into(),
            phase_hue: *phase_hue,
            anchor_strength: *anchor_strength,
            result,
        }),
        GameCommand::EntangleEntities { a, b } | GameCommand::SeverEntanglement { a, b } => {
            serde_json::to_vec(&EntanglePairJson {
                a: a.to_string(),
                b: b.to_string(),
                result,
            })
        }
        GameCommand::PerturbMirror {
            anchor,
            intensity,
            reason,
        } => serde_json::to_vec(&PerturbMirrorJson {
            anchor: anchor.to_string(),
            intensity: *intensity,
            reason: reason.clone(),
            result,
        }),
        GameCommand::StepMirrorPhase { decay } => serde_json::to_vec(&StepMirrorPhaseJson {
            decay: *decay,
            result,
        }),
        other => Err(serde::ser::Error::custom(format_args!(
            "{other:?} is not a mirror command"
        ))),
    }
}

/// Rebuilds the mirror command of `kind` from its payload.
pub(super) fn decode(
    kind: CommandKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let serial = |text: &str| -> Result<Serial, DbError> {
        parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err))
    };
    let result = |text: &str| parse_result(text, context);
    Ok(match kind {
        CommandKind::SpawnMirrorSpirit => {
            let json: SpawnMirrorSpiritJson = parse_payload(payload, context)?;
            let material_facet = Facet::from_id(json.material_facet).ok_or_else(|| {
                context.error(format_args!(
                    "unknown material_facet {}",
                    json.material_facet
                ))
            })?;
            let mirror_facet = Facet::from_id(json.mirror_facet).ok_or_else(|| {
                context.error(format_args!("unknown mirror_facet {}", json.mirror_facet))
            })?;
            CommandRecord {
                command: GameCommand::SpawnMirrorSpirit {
                    name: json.name,
                    body: json.body,
                    material_facet,
                    mirror_facet,
                    at: json.at.into(),
                    phase_hue: json.phase_hue,
                    anchor_strength: json.anchor_strength,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::EntangleEntities | CommandKind::SeverEntanglement => {
            let json: EntanglePairJson = parse_payload(payload, context)?;
            let a = serial(&json.a)?;
            let b = serial(&json.b)?;
            CommandRecord {
                command: if matches!(kind, CommandKind::EntangleEntities) {
                    GameCommand::EntangleEntities { a, b }
                } else {
                    GameCommand::SeverEntanglement { a, b }
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::PerturbMirror => {
            let json: PerturbMirrorJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::PerturbMirror {
                    anchor: serial(&json.anchor)?,
                    intensity: json.intensity,
                    reason: json.reason,
                },
                result: result(&json.result)?,
            }
        }
        CommandKind::StepMirrorPhase => {
            let json: StepMirrorPhaseJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::StepMirrorPhase { decay: json.decay },
                result: result(&json.result)?,
            }
        }
        other => {
            return Err(context.error(format_args!("{other:?} is not a mirror command")));
        }
    })
}
