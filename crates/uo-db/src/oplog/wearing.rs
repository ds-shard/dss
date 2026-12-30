//! Op-log JSON of a mobile that wears one thing in the place of others (code 390).

use serde::{Deserialize, Serialize};
use uo_ecsr::GameCommand;
use uo_types::Layer;

use super::{CommandKind, CommandRecord, OpContext, kind::parse_result, parse_payload};
use crate::error::DbError;
use crate::mapping::parse_serial;

/// `{"mobile": "0x00000001", "item": "0x40000001", "layer": 2, "off": ["0x40000002"], "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SwapWornJson {
    mobile: String,
    item: String,
    layer: u8,
    off: Vec<String>,
    result: String,
}

/// The payload of a [`GameCommand::SwapWorn`], `result` being its stored outcome.
pub(super) fn encode(command: &GameCommand, result: String) -> serde_json::Result<Vec<u8>> {
    let GameCommand::SwapWorn {
        mobile,
        item,
        layer,
        off,
    } = command
    else {
        return Err(serde::ser::Error::custom(format_args!(
            "{command:?} swaps nothing worn"
        )));
    };
    serde_json::to_vec(&SwapWornJson {
        mobile: mobile.to_string(),
        item: item.to_string(),
        layer: layer.to_wire(),
        off: off.iter().map(ToString::to_string).collect(),
        result,
    })
}

/// Rebuilds the command stored under `kind`.
pub(super) fn decode(
    kind: CommandKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    if kind != CommandKind::SwapWorn {
        return Err(context.error(format_args!("{kind:?} swaps nothing worn")));
    }
    let json: SwapWornJson = parse_payload(payload, context)?;
    let serial = |text: &str| parse_serial(text, &context.to_string()).map_err(|e| context.wrap(e));
    let command = GameCommand::SwapWorn {
        mobile: serial(&json.mobile)?,
        item: serial(&json.item)?,
        layer: Layer::from_wire(json.layer)
            .ok_or_else(|| context.error(format_args!("unknown layer {}", json.layer)))?,
        off: json
            .off
            .iter()
            .map(|old| serial(old))
            .collect::<Result<_, _>>()?,
    };
    Ok(CommandRecord {
        command,
        result: parse_result(&json.result, context)?,
    })
}
