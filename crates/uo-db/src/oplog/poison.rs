//! Op-log JSON of the poison commands (RFC-0029; codes `270..=272`).

use serde::{Deserialize, Serialize};
use uo_ecsr::GameCommand;

use super::{CommandKind, CommandRecord, OpContext, kind::parse_result, parse_payload};
use crate::error::DbError;
use crate::mapping::parse_serial;

/// `{"actor": "0x00000001", "mobile": "0x00000002", "level": 1, "result": "ok"}`; `level`
/// is 0 (lesser) through 4 (lethal).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PoisonJson {
    actor: String,
    mobile: String,
    level: u8,
    result: String,
}

/// `{"mobile": "0x00000001", "damage": 4, "source": "0x00000024", "result": "ok"}`; no `source`
/// when nobody known poisoned it, and in every log from before RFC-0043.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PoisonDamageJson {
    mobile: String,
    damage: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    result: String,
}

/// `{"actor": "0x00000001", "mobile": "0x00000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CurePoisonJson {
    actor: String,
    mobile: String,
    result: String,
}

/// The payload of a poison command, `result` being its stored outcome.
pub(super) fn encode(command: &GameCommand, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        GameCommand::Poison {
            actor,
            mobile,
            level,
        } => serde_json::to_vec(&PoisonJson {
            actor: actor.to_string(),
            mobile: mobile.to_string(),
            level: *level,
            result,
        }),
        GameCommand::PoisonDamage {
            mobile,
            damage,
            source,
        } => serde_json::to_vec(&PoisonDamageJson {
            mobile: mobile.to_string(),
            damage: *damage,
            source: source.map(|source| source.to_string()),
            result,
        }),
        GameCommand::CurePoison { actor, mobile } => serde_json::to_vec(&CurePoisonJson {
            actor: actor.to_string(),
            mobile: mobile.to_string(),
            result,
        }),
        other => Err(serde::ser::Error::custom(format_args!(
            "{other:?} is not a poison command"
        ))),
    }
}

/// Rebuilds the poison command stored under `kind`.
pub(super) fn decode(
    kind: CommandKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    Ok(match kind {
        CommandKind::Poison => {
            let json: PoisonJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Poison {
                    actor: serial(&json.actor)?,
                    mobile: serial(&json.mobile)?,
                    level: json.level,
                },
                result: parse_result(&json.result, context)?,
            }
        }
        CommandKind::PoisonDamage => {
            let json: PoisonDamageJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::PoisonDamage {
                    mobile: serial(&json.mobile)?,
                    damage: json.damage,
                    source: json.source.as_deref().map(serial).transpose()?,
                },
                result: parse_result(&json.result, context)?,
            }
        }
        CommandKind::CurePoison => {
            let json: CurePoisonJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::CurePoison {
                    actor: serial(&json.actor)?,
                    mobile: serial(&json.mobile)?,
                },
                result: parse_result(&json.result, context)?,
            }
        }
        other => {
            return Err(context.error(format_args!("{other:?} is not a poison command")));
        }
    })
}
