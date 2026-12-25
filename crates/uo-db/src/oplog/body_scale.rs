//! Op-log JSON of body scale commands (RFC-0041 §1; codes `350..=359`, `PerformAction` apart).

use serde::{Deserialize, Serialize};
use uo_ecsr::{GameCommand, NarrowPassage};
use uo_types::Facet;

use super::{CommandKind, CommandRecord, OpContext, kind::parse_result, parse_payload};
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

/// `{"facet": 1, "passages": [[10, 20, 11, 30]], "result": "ok"}`: each one's west, north, east
/// and south edge.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetNarrowPassagesJson {
    facet: u8,
    passages: Vec<[u16; 4]>,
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
        GameCommand::SetNarrowPassages { facet, passages } => {
            let edges = |at: &NarrowPassage| [at.min_x, at.min_y, at.max_x, at.max_y];
            serde_json::to_vec(&SetNarrowPassagesJson {
                facet: facet.id(),
                passages: passages.iter().map(edges).collect(),
                result,
            })
        }
        other => Err(serde::ser::Error::custom(format_args!(
            "{other:?} is not a body scale command"
        ))),
    }
}

/// Rebuilds the body scale command stored under `kind`.
pub(super) fn decode(
    kind: CommandKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let (command, result) = match kind {
        CommandKind::SetBodyScale => {
            let json: SetBodyScaleJson = parse_payload(payload, context)?;
            let mobile = parse_serial(&json.mobile, &context.to_string())
                .map_err(|err| context.wrap(err))?;
            let command = GameCommand::SetBodyScale {
                mobile,
                scale_pct: json.scale_pct,
            };
            (command, json.result)
        }
        CommandKind::SetNarrowPassages => {
            let json: SetNarrowPassagesJson = parse_payload(payload, context)?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("unknown facet {}", json.facet)))?;
            let passage = |[west, north, east, south]: [u16; 4]| {
                if west > east || north > south {
                    return Err(
                        context.error("a narrow passage with its edges the wrong way round")
                    );
                }
                Ok(NarrowPassage::rect(west, north, east, south))
            };
            let passages = json.passages.into_iter().map(passage);
            let command = GameCommand::SetNarrowPassages {
                facet,
                passages: passages.collect::<Result<_, _>>()?,
            };
            (command, json.result)
        }
        other => {
            return Err(context.error(format_args!("{other:?} is not a body scale command")));
        }
    };
    Ok(CommandRecord {
        command,
        result: parse_result(&result, context)?,
    })
}
