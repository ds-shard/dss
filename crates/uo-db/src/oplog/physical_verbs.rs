//! Op-log JSON of universal physical verb commands (RFC-0041 §3; code `351`).

use serde::{Deserialize, Serialize};
use uo_ecsr::{GameCommand, PhysicalAction};
use uo_types::Direction;

use super::{CommandRecord, OpContext, kind::parse_result, parse_payload};
use crate::error::DbError;
use crate::mapping::{PointJson, parse_serial};

/// `{"actor":"0x00000001","action":{"verb":"throw","target":"0x40000001","dest":{"x":10,"y":20,"z":0}},"result":"ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PerformActionJson {
    actor: String,
    action: PhysicalActionJson,
    result: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "verb", rename_all = "snake_case", deny_unknown_fields)]
enum PhysicalActionJson {
    Throw { target: String, dest: PointJson },
    Shove { target: String, direction: u8 },
    Scrutinize { target: String },
    Leap { dest: PointJson },
    Taunt { target: String },
    Grapple { target: String },
    LetGo,
}

/// The payload of a `PerformAction` command, `result` being its stored outcome.
pub(super) fn encode(command: &GameCommand, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        GameCommand::PerformAction { actor, action } => {
            let action = match *action {
                PhysicalAction::Throw { target, dest } => PhysicalActionJson::Throw {
                    target: target.to_string(),
                    dest: dest.into(),
                },
                PhysicalAction::Shove { target, direction } => PhysicalActionJson::Shove {
                    target: target.to_string(),
                    direction: direction as u8,
                },
                PhysicalAction::Scrutinize { target } => PhysicalActionJson::Scrutinize {
                    target: target.to_string(),
                },
                PhysicalAction::Leap { dest } => PhysicalActionJson::Leap { dest: dest.into() },
                PhysicalAction::Taunt { target } => PhysicalActionJson::Taunt {
                    target: target.to_string(),
                },
                PhysicalAction::Grapple { target } => PhysicalActionJson::Grapple {
                    target: target.to_string(),
                },
                PhysicalAction::LetGo => PhysicalActionJson::LetGo,
            };
            serde_json::to_vec(&PerformActionJson {
                actor: actor.to_string(),
                action,
                result,
            })
        }
        other => Err(serde::ser::Error::custom(format_args!(
            "{other:?} is not a physical verb command"
        ))),
    }
}

/// Rebuilds the `PerformAction` command payload.
pub(super) fn decode(payload: &[u8], context: OpContext) -> Result<CommandRecord, DbError> {
    let json: PerformActionJson = parse_payload(payload, context)?;
    let serial = |raw: &str| parse_serial(raw, &context.to_string()).map_err(|e| context.wrap(e));
    let actor = serial(&json.actor)?;
    let action = match json.action {
        PhysicalActionJson::Throw { target, dest } => PhysicalAction::Throw {
            target: serial(&target)?,
            dest: dest.into(),
        },
        PhysicalActionJson::Shove { target, direction } => {
            if direction > 7 {
                return Err(context.error(format_args!("invalid shove direction {direction}")));
            }
            PhysicalAction::Shove {
                target: serial(&target)?,
                direction: Direction::from_wire(direction).0,
            }
        }
        PhysicalActionJson::Scrutinize { target } => PhysicalAction::Scrutinize {
            target: serial(&target)?,
        },
        PhysicalActionJson::Leap { dest } => PhysicalAction::Leap { dest: dest.into() },
        PhysicalActionJson::Taunt { target } => PhysicalAction::Taunt {
            target: serial(&target)?,
        },
        PhysicalActionJson::Grapple { target } => PhysicalAction::Grapple {
            target: serial(&target)?,
        },
        PhysicalActionJson::LetGo => PhysicalAction::LetGo,
    };
    Ok(CommandRecord {
        command: GameCommand::PerformAction { actor, action },
        result: parse_result(&json.result, context)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shove_decode_rejects_invalid_direction_byte() {
        let payload = br#"{"actor":"0x00000001","action":{"verb":"shove","target":"0x00000002","direction":8},"result":"ok"}"#;
        let ctx = OpContext(1);
        assert!(decode(payload, ctx).is_err());
    }
}
