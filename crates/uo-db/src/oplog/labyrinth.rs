//! Op-log JSON of Labyrinth and rift commands (RFC-0033 §1–3; codes `310..=319`).

use super::*;
use crate::mapping::is_zero;
use uo_ecsr::LabyrinthCmd;

/// The stored code of each [`LabyrinthCmd`] in `ops.kind`: on-disk format, never renumbered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LabyrinthKind {
    StartLabyrinthCycle = 310,
    SetPortalState = 311,
    EnterPortal = 312,
    ExpelFloor = 313,
    OpenRift = 314,
    CloseRift = 315,
    OpenRiftExit = 316,
    StandDescent = 317,
    ClearFloor = 318,
    StandAscent = 319,
}

impl LabyrinthKind {
    pub(super) const fn of(command: &LabyrinthCmd) -> Self {
        match command {
            LabyrinthCmd::StartLabyrinthCycle { .. } => Self::StartLabyrinthCycle,
            LabyrinthCmd::SetPortalState { .. } => Self::SetPortalState,
            LabyrinthCmd::EnterPortal { .. } => Self::EnterPortal,
            LabyrinthCmd::ExpelFloor { .. } => Self::ExpelFloor,
            LabyrinthCmd::StandDescent { .. } => Self::StandDescent,
            LabyrinthCmd::StandAscent { .. } => Self::StandAscent,
            LabyrinthCmd::ClearFloor { .. } => Self::ClearFloor,
            LabyrinthCmd::OpenRift { .. } => Self::OpenRift,
            LabyrinthCmd::CloseRift { .. } => Self::CloseRift,
            LabyrinthCmd::OpenRiftExit { .. } => Self::OpenRiftExit,
        }
    }

    pub(crate) const fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            310 => Self::StartLabyrinthCycle,
            311 => Self::SetPortalState,
            312 => Self::EnterPortal,
            313 => Self::ExpelFloor,
            314 => Self::OpenRift,
            315 => Self::CloseRift,
            316 => Self::OpenRiftExit,
            317 => Self::StandDescent,
            318 => Self::ClearFloor,
            319 => Self::StandAscent,
            _ => return None,
        })
    }
}

/// `{"cycle_id": 1, "plaza": 0, "blue_at": {..}, "red_at": {..}, "floor1_seed": 7, "result":
/// "ok"}`; facets by id, as `Teleport` stores them. Without a seed the floor is as the shard
/// opened it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StartLabyrinthCycleJson {
    cycle_id: u64,
    plaza: u8,
    blue_at: PointJson,
    red_at: PointJson,
    #[serde(default, skip_serializing_if = "is_zero")]
    floor1_seed: u64,
    result: String,
}

/// `{"portal": "0x40000001", "open": true, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetPortalStateJson {
    portal: String,
    open: bool,
    result: String,
}

/// `{"mobile": "0x00000001", "portal": "0x40000001", "dest_pos": {..}, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnterPortalJson {
    mobile: String,
    portal: String,
    dest_pos: PointJson,
    result: String,
}

/// `{"facet": 1, "to_facet": 0, "to_pos": {..}, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpelFloorJson {
    facet: u8,
    to_facet: u8,
    to_pos: PointJson,
    result: String,
}

/// The payload of a Labyrinth command, `result` being its stored outcome.
/// `{"explorer": "0x00000001", "at": {..}, "cost_stones": 200, "paid": [{"pile":
/// "0x40000003", "amount": 200}], "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenRiftJson {
    explorer: String,
    at: PointJson,
    cost_stones: u32,
    paid: Vec<UnitsTakenJson>,
    result: String,
}

/// `{"portal": "0x40000009", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseRiftJson {
    portal: String,
    result: String,
}

/// Either end of a way down: `{"at": {..}, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StandWayJson {
    at: PointJson,
    result: String,
}

/// `{"facet": 1, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClearFloorJson {
    facet: u8,
    result: String,
}

/// `{"facet": 1, "at": {..}, "far_end": {..}, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenRiftExitJson {
    facet: u8,
    at: PointJson,
    far_end: PointJson,
    result: String,
}

pub(super) fn encode(command: &LabyrinthCmd, result: String) -> serde_json::Result<Vec<u8>> {
    match command {
        LabyrinthCmd::StartLabyrinthCycle {
            cycle_id,
            plaza,
            blue_at,
            red_at,
            floor1_seed,
        } => serde_json::to_vec(&StartLabyrinthCycleJson {
            cycle_id: *cycle_id,
            plaza: plaza.id(),
            blue_at: (*blue_at).into(),
            red_at: (*red_at).into(),
            floor1_seed: *floor1_seed,
            result,
        }),
        LabyrinthCmd::SetPortalState { portal, open } => serde_json::to_vec(&SetPortalStateJson {
            portal: portal.to_string(),
            open: *open,
            result,
        }),
        LabyrinthCmd::EnterPortal {
            mobile,
            portal,
            dest_pos,
        } => serde_json::to_vec(&EnterPortalJson {
            mobile: mobile.to_string(),
            portal: portal.to_string(),
            dest_pos: (*dest_pos).into(),
            result,
        }),
        LabyrinthCmd::ExpelFloor {
            facet,
            to_facet,
            to_pos,
        } => serde_json::to_vec(&ExpelFloorJson {
            facet: facet.id(),
            to_facet: to_facet.id(),
            to_pos: (*to_pos).into(),
            result,
        }),
        LabyrinthCmd::OpenRift {
            explorer,
            at,
            cost_stones,
            paid,
        } => serde_json::to_vec(&OpenRiftJson {
            explorer: explorer.to_string(),
            at: (*at).into(),
            cost_stones: *cost_stones,
            paid: paid
                .iter()
                .map(|taken| UnitsTakenJson {
                    pile: taken.pile.to_string(),
                    amount: taken.amount,
                })
                .collect(),
            result,
        }),
        LabyrinthCmd::CloseRift { portal } => serde_json::to_vec(&CloseRiftJson {
            portal: portal.to_string(),
            result,
        }),
        LabyrinthCmd::OpenRiftExit { facet, at, far_end } => {
            serde_json::to_vec(&OpenRiftExitJson {
                facet: facet.id(),
                at: (*at).into(),
                far_end: (*far_end).into(),
                result,
            })
        }
        LabyrinthCmd::StandDescent { at } | LabyrinthCmd::StandAscent { at } => {
            serde_json::to_vec(&StandWayJson {
                at: (*at).into(),
                result,
            })
        }
        LabyrinthCmd::ClearFloor { facet } => serde_json::to_vec(&ClearFloorJson {
            facet: facet.id(),
            result,
        }),
    }
}

/// Rebuilds the command stored under `kind`.
pub(super) fn decode(
    kind: LabyrinthKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let serial =
        |text: &str| parse_serial(text, &context.to_string()).map_err(|err| context.wrap(err));
    let facet = |id: u8| {
        Facet::from_id(id).ok_or_else(|| context.error(format_args!("unknown facet {id}")))
    };
    let result = |code: &str| kind::parse_result(code, context);
    Ok(match kind {
        LabyrinthKind::StartLabyrinthCycle => {
            let json: StartLabyrinthCycleJson = parse_payload(payload, context)?;
            let command = GameCommand::Labyrinth(LabyrinthCmd::StartLabyrinthCycle {
                cycle_id: json.cycle_id,
                plaza: facet(json.plaza)?,
                blue_at: json.blue_at.into(),
                red_at: json.red_at.into(),
                floor1_seed: json.floor1_seed,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        LabyrinthKind::SetPortalState => {
            let json: SetPortalStateJson = parse_payload(payload, context)?;
            let command = GameCommand::Labyrinth(LabyrinthCmd::SetPortalState {
                portal: serial(&json.portal)?,
                open: json.open,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        LabyrinthKind::EnterPortal => {
            let json: EnterPortalJson = parse_payload(payload, context)?;
            let command = GameCommand::Labyrinth(LabyrinthCmd::EnterPortal {
                mobile: serial(&json.mobile)?,
                portal: serial(&json.portal)?,
                dest_pos: json.dest_pos.into(),
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        LabyrinthKind::ExpelFloor => {
            let json: ExpelFloorJson = parse_payload(payload, context)?;
            let command = GameCommand::Labyrinth(LabyrinthCmd::ExpelFloor {
                facet: facet(json.facet)?,
                to_facet: facet(json.to_facet)?,
                to_pos: json.to_pos.into(),
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        LabyrinthKind::OpenRift => {
            let json: OpenRiftJson = parse_payload(payload, context)?;
            let paid = json
                .paid
                .iter()
                .map(|taken| {
                    Ok(UnitsTaken {
                        pile: serial(&taken.pile)?,
                        amount: taken.amount,
                    })
                })
                .collect::<Result<_, DbError>>()?;
            let command = GameCommand::Labyrinth(LabyrinthCmd::OpenRift {
                explorer: serial(&json.explorer)?,
                at: json.at.into(),
                cost_stones: json.cost_stones,
                paid,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        LabyrinthKind::CloseRift => {
            let json: CloseRiftJson = parse_payload(payload, context)?;
            let command = GameCommand::Labyrinth(LabyrinthCmd::CloseRift {
                portal: serial(&json.portal)?,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        LabyrinthKind::OpenRiftExit => {
            let json: OpenRiftExitJson = parse_payload(payload, context)?;
            let command = GameCommand::Labyrinth(LabyrinthCmd::OpenRiftExit {
                facet: facet(json.facet)?,
                at: json.at.into(),
                far_end: json.far_end.into(),
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        LabyrinthKind::StandDescent => {
            let json: StandWayJson = parse_payload(payload, context)?;
            let command = GameCommand::Labyrinth(LabyrinthCmd::StandDescent { at: json.at.into() });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        LabyrinthKind::StandAscent => {
            let json: StandWayJson = parse_payload(payload, context)?;
            let command = GameCommand::Labyrinth(LabyrinthCmd::StandAscent { at: json.at.into() });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
        LabyrinthKind::ClearFloor => {
            let json: ClearFloorJson = parse_payload(payload, context)?;
            let command = GameCommand::Labyrinth(LabyrinthCmd::ClearFloor {
                facet: facet(json.facet)?,
            });
            CommandRecord {
                command,
                result: result(&json.result)?,
            }
        }
    })
}
