//! Op-log JSON of body scale commands, of what stops bodies and of floor plans (RFC-0041 §1,
//! RFC-0040; codes `350..=359`, `PerformAction` apart).

use serde::{Deserialize, Serialize};
use uo_ecsr::{FloorPlan, GameCommand, NarrowPassage, Opening, Space};
use uo_types::{Facet, Point3D, TileRect};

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

/// `{"facet": 1, "spaces": [["hall", [10, 10, 19, 19], 700]], "openings": [["grate", [[20, 14, 23,
/// 15]], 900]], "flooded": [0], "result": "ok"}`: the name, the floor (each piece's west, north,
/// east and south edge) and what is left of a sound there, per mille; and which openings miasma
/// fills, counted from 0, if any.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetFloorPlanJson {
    facet: u8,
    spaces: Vec<(String, [u16; 4], u16)>,
    openings: Vec<(String, Vec<[u16; 4]>, u16)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    flooded: Vec<usize>,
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
            let edges = |at: &NarrowPassage| at.0.edges();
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
        GameCommand::SetFloorPlan { facet, plan } => {
            let space =
                |(name, it): &(String, Space)| (name.clone(), it.area.edges(), it.sound_permille);
            let opening = |(name, it): &(String, Opening)| {
                let corridor = it.corridor.iter().map(|piece| piece.edges());
                (name.clone(), corridor.collect(), it.sound_permille)
            };
            let flooded = plan.openings.iter().enumerate();
            let flooded = flooded.filter(|(_, (_, it))| it.flooded);
            serde_json::to_vec(&SetFloorPlanJson {
                facet: facet.id(),
                spaces: plan.spaces.iter().map(space).collect(),
                openings: plan.openings.iter().map(opening).collect(),
                flooded: flooded.map(|(nth, _)| nth).collect(),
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
    let rect = |edges: [u16; 4]| {
        TileRect::from_edges(edges)
            .ok_or_else(|| context.error(format_args!("edges the wrong way round: {edges:?}")))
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
            let passages = json.passages.into_iter();
            let passages = passages.map(|edges| rect(edges).map(NarrowPassage));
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
        CommandKind::SetFloorPlan => {
            let json: SetFloorPlanJson = parse_payload(payload, context)?;
            let space = |(name, area, sound_permille)| {
                let area = rect(area)?;
                Ok((
                    name,
                    Space {
                        area,
                        sound_permille,
                    },
                ))
            };
            let opening = |(name, corridor, sound_permille): (_, Vec<_>, _)| {
                let corridor = corridor.into_iter().map(rect).collect::<Result<_, _>>()?;
                Ok((
                    name,
                    Opening {
                        corridor,
                        sound_permille,
                        flooded: false,
                    },
                ))
            };
            let spaces = json.spaces.into_iter().map(space);
            let openings = json.openings.into_iter().map(opening);
            let mut openings = openings.collect::<Result<Vec<_>, DbError>>()?;
            for nth in json.flooded {
                let (_, opening) = openings
                    .get_mut(nth)
                    .ok_or_else(|| context.error(format_args!("no opening {nth} to flood")))?;
                opening.flooded = true;
            }
            let command = GameCommand::SetFloorPlan {
                facet: facet(json.facet)?,
                plan: FloorPlan {
                    spaces: spaces.collect::<Result<_, DbError>>()?,
                    openings,
                },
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
