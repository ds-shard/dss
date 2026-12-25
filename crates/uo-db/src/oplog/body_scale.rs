//! Op-log JSON of body scale commands and of what stops bodies (RFC-0041 §1, RFC-0040; codes `350..=359`, `PerformAction` apart).

use serde::{Deserialize, Serialize};
use uo_ecsr::{GameCommand, NarrowPassage};
use uo_types::{Facet, Point3D};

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

/// `{"item_type": "FallenRock", "facet": 1, "tiles": [[10, 20, -5, 4946]], "result": "ok"}`: where
/// each piece lies, and its graphic.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RaiseBarrierJson {
    item_type: String,
    facet: u8,
    tiles: Vec<(u16, u16, i8, u16)>,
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
        GameCommand::RaiseBarrier {
            item_type,
            facet,
            tiles,
        } => {
            let piece = |&(at, graphic): &(Point3D, u16)| (at.x, at.y, at.z, graphic);
            serde_json::to_vec(&RaiseBarrierJson {
                item_type: item_type.clone(),
                facet: facet.id(),
                tiles: tiles.iter().map(piece).collect(),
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
    let facet = |id: u8| {
        Facet::from_id(id).ok_or_else(|| context.error(format_args!("unknown facet {id}")))
    };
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
                facet: facet(json.facet)?,
                passages: passages.collect::<Result<_, _>>()?,
            };
            (command, json.result)
        }
        CommandKind::RaiseBarrier => {
            let json: RaiseBarrierJson = parse_payload(payload, context)?;
            let tiles = json.tiles.into_iter();
            let piece = |(x, y, z, graphic)| (Point3D::new(x, y, z), graphic);
            let command = GameCommand::RaiseBarrier {
                item_type: json.item_type,
                facet: facet(json.facet)?,
                tiles: tiles.map(piece).collect(),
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
