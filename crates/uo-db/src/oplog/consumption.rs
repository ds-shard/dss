//! Op-log JSON of what a mobile uses up, eats and drinks (codes `180`, `182` and `186`).

use serde::{Deserialize, Serialize};
use uo_ecsr::GameCommand;

use super::{CommandKind, CommandRecord, OpContext, kind::parse_result, parse_payload};
use crate::error::DbError;
use crate::mapping::parse_serial;

/// `{"mobile": "0x00000001", "item": "0x40000002", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConsumeItemJson {
    mobile: String,
    item: String,
    result: String,
}

/// `{"mobile": "0x00000001", "item": "0x40000002", "fill": 3, "stam": 7, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EatJson {
    mobile: String,
    item: String,
    fill: u8,
    stam: u16,
    result: String,
}

/// `{"mobile": "0x00000001", "item": "0x40000002", "until_tick": 6000, "result": "ok"}`. Logs
/// from before #228 have a plain `ConsumeItem` for an antidote, and no protection.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DrinkMiasmaAntidoteJson {
    mobile: String,
    item: String,
    until_tick: u64,
    result: String,
}

/// The payload of one of these commands, `result` being its stored outcome.
pub(super) fn encode(command: &GameCommand, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        GameCommand::ConsumeItem { mobile, item } => serde_json::to_vec(&ConsumeItemJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            result,
        }),
        GameCommand::Eat {
            mobile,
            item,
            fill,
            stam,
        } => serde_json::to_vec(&EatJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            fill: *fill,
            stam: *stam,
            result,
        }),
        GameCommand::DrinkMiasmaAntidote {
            mobile,
            item,
            until_tick,
        } => serde_json::to_vec(&DrinkMiasmaAntidoteJson {
            mobile: mobile.to_string(),
            item: item.to_string(),
            until_tick: *until_tick,
            result,
        }),
        other => Err(serde::ser::Error::custom(format_args!(
            "{other:?} uses nothing up"
        ))),
    }
}

/// Rebuilds the command stored under `kind`.
pub(super) fn decode(
    kind: CommandKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    Ok(match kind {
        CommandKind::ConsumeItem => {
            let json: ConsumeItemJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::ConsumeItem {
                    mobile: serial(&json.mobile)?,
                    item: serial(&json.item)?,
                },
                result: parse_result(&json.result, context)?,
            }
        }
        CommandKind::Eat => {
            let json: EatJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::Eat {
                    mobile: serial(&json.mobile)?,
                    item: serial(&json.item)?,
                    fill: json.fill,
                    stam: json.stam,
                },
                result: parse_result(&json.result, context)?,
            }
        }
        CommandKind::DrinkMiasmaAntidote => {
            let json: DrinkMiasmaAntidoteJson = parse_payload(payload, context)?;
            CommandRecord {
                command: GameCommand::DrinkMiasmaAntidote {
                    mobile: serial(&json.mobile)?,
                    item: serial(&json.item)?,
                    until_tick: json.until_tick,
                },
                result: parse_result(&json.result, context)?,
            }
        }
        other => {
            return Err(context.error(format_args!("{other:?} uses nothing up")));
        }
    })
}
