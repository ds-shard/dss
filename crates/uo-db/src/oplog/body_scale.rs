//! Op-log JSON of body scale commands (RFC-0041 §1; codes `350..=359`).

use serde::{Deserialize, Serialize};
use uo_ecsr::GameCommand;

use super::{CommandRecord, OpContext, kind::parse_result, parse_payload};
use crate::error::DbError;
use crate::mapping::parse_serial;

/// `{"mobile": "0x00000001", "scale_pct": 150, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetBodyScaleJson {
    mobile: String,
    scale_pct: u16,
    result: String,
}

/// The payload of a body scale command, `result` being its stored outcome.
pub(super) fn encode(command: &GameCommand, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        GameCommand::SetBodyScale { mobile, scale_pct } => serde_json::to_vec(&SetBodyScaleJson {
            mobile: mobile.to_string(),
            scale_pct: *scale_pct,
            result,
        }),
        other => Err(serde::ser::Error::custom(format_args!(
            "{other:?} is not a body scale command"
        ))),
    }
}

/// Rebuilds the `SetBodyScale` command payload.
pub(super) fn decode(payload: &[u8], context: OpContext) -> Result<CommandRecord, DbError> {
    let json: SetBodyScaleJson = parse_payload(payload, context)?;
    let mobile =
        parse_serial(&json.mobile, &context.to_string()).map_err(|err| context.wrap(err))?;
    Ok(CommandRecord {
        command: GameCommand::SetBodyScale {
            mobile,
            scale_pct: json.scale_pct,
        },
        result: parse_result(&json.result, context)?,
    })
}
