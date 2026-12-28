//! Op-log JSON of the commands on buildings of rooms (RFC-0065 §4; codes `380..=389`).

use serde::{Deserialize, Serialize};
use uo_ecsr::{
    GameCommand, PlannedCell, PlannedPortal, PlannedStair, PlannedWall, StructurePlan,
    WallPortalState,
};
use uo_types::{Facet, Point3D};

use super::{CommandKind, CommandRecord, OpContext, kind::parse_result, parse_payload};
use crate::error::DbError;
use crate::mapping::structures::{
    BoundarySegmentJson, SpaceCellJson, VerticalLinkJson, WallPortalJson, code, hash_text,
    key_text, parse_hash, parse_key,
};
use crate::mapping::{ComponentJson, parse_serial};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CellJson {
    key: String,
    name: String,
    cell: SpaceCellJson,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WallJson {
    key: String,
    wall: BoundarySegmentJson,
    cells: Vec<u16>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PortalJson {
    key: String,
    name: String,
    wall: u16,
    portal: WallPortalJson,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StairJson {
    key: String,
    name: String,
    from_cell: u16,
    to_cell: u16,
    link: VerticalLinkJson,
}

/// `{"facet": 1, "origin": [10, 20, 0], "rotation": 0, "blueprint": "cottage", "blueprint_hash":
/// "ab…", "cells": […], "walls": […], "portals": […], "result": "ok"}`: a part is its key, its
/// name and the same JSON as its component's, measured from the origin; a wall counts the cells it
/// bounds, and a portal its wall, from 0.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RaiseStructureJson {
    facet: u8,
    origin: (u16, u16, i8),
    rotation: u8,
    blueprint: String,
    blueprint_hash: String,
    cells: Vec<CellJson>,
    walls: Vec<WallJson>,
    portals: Vec<PortalJson>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    stairs: Vec<StairJson>,
    result: String,
}

/// `{"portal": "0x80000001", "state": "closed", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetWallPortalJson {
    portal: String,
    state: String,
    result: String,
}

/// `{"wall": "0x80000001", "damage": 40, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StrikeWallJson {
    wall: String,
    damage: u32,
    result: String,
}

/// `{"result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettleAirJson {
    result: String,
}

/// `{"wall": "0x80000001", "amount": 40, "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RepairWallJson {
    wall: String,
    amount: u32,
    result: String,
}

/// `{"structure": "0x80000001", "result": "ok"}`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DemolishStructureJson {
    structure: String,
    result: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InjectCellAtmosphereJson {
    cell: String,
    smoke_delta: u32,
    heat_delta_milli_c: i32,
    result: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StepStructureAtmosphereJson {
    result: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyAtmosphereHazardJson {
    mobile: String,
    damage: u16,
    result: String,
}

pub(super) fn encode(command: &GameCommand, result: String) -> Result<Vec<u8>, serde_json::Error> {
    match command {
        GameCommand::RaiseStructure {
            facet,
            origin,
            rotation,
            plan,
        } => {
            let cells = plan.cells.iter().map(|it| CellJson {
                key: key_text(it.key),
                name: it.name.clone(),
                cell: SpaceCellJson::from_domain(&it.cell),
            });
            let walls = plan.walls.iter().map(|it| WallJson {
                key: key_text(it.key),
                wall: BoundarySegmentJson::from_domain(&it.wall),
                cells: it.cells.clone(),
            });
            let portals = plan.portals.iter().map(|it| PortalJson {
                key: key_text(it.key),
                name: it.name.clone(),
                wall: it.wall,
                portal: WallPortalJson::from_domain(&it.portal),
            });
            let stairs = plan.stairs.iter().map(|it| StairJson {
                key: key_text(it.key),
                name: it.name.clone(),
                from_cell: it.from_cell,
                to_cell: it.to_cell,
                link: VerticalLinkJson::from_domain(&it.link),
            });
            serde_json::to_vec(&RaiseStructureJson {
                facet: facet.id(),
                origin: (origin.x, origin.y, origin.z),
                rotation: *rotation,
                blueprint: plan.blueprint.clone(),
                blueprint_hash: hash_text(&plan.blueprint_hash),
                cells: cells.collect(),
                walls: walls.collect(),
                portals: portals.collect(),
                stairs: stairs.collect(),
                result,
            })
        }
        GameCommand::SetWallPortal { portal, state } => serde_json::to_vec(&SetWallPortalJson {
            portal: portal.to_string(),
            state: state.as_str().to_owned(),
            result,
        }),
        GameCommand::StrikeWall { wall, damage } => serde_json::to_vec(&StrikeWallJson {
            wall: wall.to_string(),
            damage: *damage,
            result,
        }),
        GameCommand::SettleAir => serde_json::to_vec(&SettleAirJson { result }),
        GameCommand::RepairWall { wall, amount } => serde_json::to_vec(&RepairWallJson {
            wall: wall.to_string(),
            amount: *amount,
            result,
        }),
        GameCommand::DemolishStructure { structure } => {
            serde_json::to_vec(&DemolishStructureJson {
                structure: structure.to_string(),
                result,
            })
        }
        GameCommand::InjectCellAtmosphere {
            cell,
            smoke_delta,
            heat_delta_milli_c,
        } => serde_json::to_vec(&InjectCellAtmosphereJson {
            cell: cell.to_string(),
            smoke_delta: *smoke_delta,
            heat_delta_milli_c: *heat_delta_milli_c,
            result,
        }),
        GameCommand::StepStructureAtmosphere => {
            serde_json::to_vec(&StepStructureAtmosphereJson { result })
        }
        GameCommand::ApplyAtmosphereHazard { mobile, damage } => {
            serde_json::to_vec(&ApplyAtmosphereHazardJson {
                mobile: mobile.to_string(),
                damage: *damage,
                result,
            })
        }
        _ => Err(serde::ser::Error::custom("not a command on a building")),
    }
}

pub(super) fn decode(
    kind: CommandKind,
    payload: &[u8],
    context: OpContext,
) -> Result<CommandRecord, DbError> {
    let place = context.to_string();
    let (command, result) = match kind {
        CommandKind::RaiseStructure => {
            let mut json: RaiseStructureJson = parse_payload(payload, context)?;
            let plan = plan(&mut json, &place).map_err(|err| context.wrap(err))?;
            let facet = Facet::from_id(json.facet)
                .ok_or_else(|| context.error(format_args!("no facet {}", json.facet)))?;
            let (x, y, z) = json.origin;
            let command = GameCommand::RaiseStructure {
                facet,
                origin: Point3D::new(x, y, z),
                rotation: json.rotation,
                plan,
            };
            (command, json.result)
        }
        CommandKind::SetWallPortal => {
            let json: SetWallPortalJson = parse_payload(payload, context)?;
            let portal = parse_serial(&json.portal, &place).map_err(|err| context.wrap(err))?;
            let state = WallPortalState::parse(&json.state);
            let state = code("state of a portal", &json.state, state, &place)
                .map_err(|err| context.wrap(err))?;
            (GameCommand::SetWallPortal { portal, state }, json.result)
        }
        CommandKind::StrikeWall => {
            let json: StrikeWallJson = parse_payload(payload, context)?;
            let wall = parse_serial(&json.wall, &place).map_err(|err| context.wrap(err))?;
            let damage = json.damage;
            (GameCommand::StrikeWall { wall, damage }, json.result)
        }
        CommandKind::SettleAir => {
            let json: SettleAirJson = parse_payload(payload, context)?;
            (GameCommand::SettleAir, json.result)
        }
        CommandKind::RepairWall => {
            let json: RepairWallJson = parse_payload(payload, context)?;
            let wall = parse_serial(&json.wall, &place).map_err(|err| context.wrap(err))?;
            (
                GameCommand::RepairWall {
                    wall,
                    amount: json.amount,
                },
                json.result,
            )
        }
        CommandKind::DemolishStructure => {
            let json: DemolishStructureJson = parse_payload(payload, context)?;
            let structure =
                parse_serial(&json.structure, &place).map_err(|err| context.wrap(err))?;
            (GameCommand::DemolishStructure { structure }, json.result)
        }
        CommandKind::InjectCellAtmosphere => {
            let json: InjectCellAtmosphereJson = parse_payload(payload, context)?;
            let cell = parse_serial(&json.cell, &place).map_err(|err| context.wrap(err))?;
            (
                GameCommand::InjectCellAtmosphere {
                    cell,
                    smoke_delta: json.smoke_delta,
                    heat_delta_milli_c: json.heat_delta_milli_c,
                },
                json.result,
            )
        }
        CommandKind::StepStructureAtmosphere => {
            let json: StepStructureAtmosphereJson = parse_payload(payload, context)?;
            (GameCommand::StepStructureAtmosphere, json.result)
        }
        CommandKind::ApplyAtmosphereHazard => {
            let json: ApplyAtmosphereHazardJson = parse_payload(payload, context)?;
            (
                GameCommand::ApplyAtmosphereHazard {
                    mobile: parse_serial(&json.mobile, &place).map_err(|err| context.wrap(err))?,
                    damage: json.damage,
                },
                json.result,
            )
        }
        other => {
            return Err(context.error(format_args!("{other:?} is not a command on a building")));
        }
    };
    Ok(CommandRecord {
        command,
        result: parse_result(&result, context)?,
    })
}

/// Takes the plan out of `json`.
fn plan(json: &mut RaiseStructureJson, place: &str) -> Result<StructurePlan, DbError> {
    let cell = |it: CellJson| {
        Ok(PlannedCell {
            key: parse_key(&it.key, place)?,
            name: it.name,
            cell: it.cell.into_domain(place)?,
        })
    };
    let wall = |it: WallJson| {
        Ok(PlannedWall {
            key: parse_key(&it.key, place)?,
            wall: it.wall.into_domain(place)?,
            cells: it.cells,
        })
    };
    let portal = |it: PortalJson| {
        Ok(PlannedPortal {
            key: parse_key(&it.key, place)?,
            name: it.name,
            wall: it.wall,
            portal: it.portal.into_domain(place)?,
        })
    };
    let cells = json.cells.drain(..).map(cell);
    let walls = json.walls.drain(..).map(wall);
    let stair = |it: StairJson| {
        Ok(PlannedStair {
            key: parse_key(&it.key, place)?,
            name: it.name,
            from_cell: it.from_cell,
            to_cell: it.to_cell,
            link: it.link.into_domain(place)?,
        })
    };
    let portals = json.portals.drain(..).map(portal);
    let stairs = json.stairs.drain(..).map(stair);
    Ok(StructurePlan {
        blueprint: core::mem::take(&mut json.blueprint),
        blueprint_hash: parse_hash(&json.blueprint_hash, place)?,
        cells: cells.collect::<Result<_, DbError>>()?,
        walls: walls.collect::<Result<_, DbError>>()?,
        portals: portals.collect::<Result<_, DbError>>()?,
        stairs: stairs.collect::<Result<_, DbError>>()?,
    })
}
