//! Op-log cases: commands on buildings of rooms (RFC-0065 §4, codes 380 to 387).

use uo_ecsr::{
    BoundarySegment, CommandRejection, Enclosure, GameCommand, Permeability, PlannedCell,
    PlannedPortal, PlannedWall, SpaceCell, StructureCmd, StructurePlan, WallPortal, WallPortalKind,
    WallPortalState,
};
use uo_types::{Facet, Point3D, Serial};

use super::{Case, record};

fn hut() -> StructurePlan {
    StructurePlan {
        blueprint: "hut".to_owned(),
        blueprint_hash: [0x5C; 32],
        cells: vec![PlannedCell {
            key: 1,
            name: "hall".to_owned(),
            cell: SpaceCell {
                level: 0,
                min_q: [0, 0],
                max_q: [16, 16],
                floor_z_mm: 0,
                clear_height_mm: 2_500,
                volume_dm3: 40_000,
                enclosure: Enclosure::Indoor,
                playable: true,
                cutaway_group: 1,
            },
        }],
        walls: vec![PlannedWall {
            key: 2,
            wall: BoundarySegment {
                level: 0,
                p0_q: [0, 0],
                p1_q: [16, 0],
                thickness_mm: 200,
                height_mm: 2_500,
                assembly: 1,
                hp: 600,
                max_hp: 600,
                load_bearing: true,
                flammability: 700,
                through: Permeability {
                    sight: 0,
                    sound: 125,
                    gas: 0,
                    heat: 100,
                },
            },
            cells: vec![0],
        }],
        portals: vec![PlannedPortal {
            key: 3,
            name: "front".to_owned(),
            wall: 0,
            portal: WallPortal {
                offset_q: 6,
                width_q: 4,
                sill_mm: 0,
                head_mm: 2_100,
                kind: WallPortalKind::Door,
                state: WallPortalState::Closed,
                leaf: Permeability {
                    sight: 0,
                    sound: 200,
                    gas: 50,
                    heat: 300,
                },
            },
        }],
        walls_on_map: false,
        stairs: Vec::new(),
    }
}

pub(super) fn cases() -> Vec<Case> {
    vec![
        Case {
            record: record(
                GameCommand::Structure(StructureCmd::RaiseStructure {
                    facet: Facet::Trammel,
                    origin: Point3D::new(10, 20, -5),
                    rotation: 3,
                    plan: hut(),
                }),
                Ok(()),
            ),
            kind: 380,
            payload: r#"{"facet":1,"origin":[10,20,-5],"rotation":3,"blueprint":"hut","blueprint_hash":"5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c","cells":[{"key":"0000000000000001","name":"hall","cell":{"level":0,"min_q":[0,0],"max_q":[16,16],"floor_z_mm":0,"clear_height_mm":2500,"volume_dm3":40000,"enclosure":"indoor","playable":true,"cutaway_group":1}}],"walls":[{"key":"0000000000000002","wall":{"level":0,"p0_q":[0,0],"p1_q":[16,0],"thickness_mm":200,"height_mm":2500,"assembly":1,"hp":600,"max_hp":600,"load_bearing":true,"flammability":700,"through":[0,125,0,100]},"cells":[0]}],"portals":[{"key":"0000000000000003","name":"front","wall":0,"portal":{"offset_q":6,"width_q":4,"sill_mm":0,"head_mm":2100,"kind":"door","state":"closed","leaf":[0,200,50,300]}}],"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Structure(StructureCmd::RaiseStructure {
                    facet: Facet::Trammel,
                    origin: Point3D::new(10, 20, -5),
                    rotation: 3,
                    plan: StructurePlan {
                        walls_on_map: true,
                        ..hut()
                    },
                }),
                Ok(()),
            ),
            kind: 380,
            payload: r#"{"facet":1,"origin":[10,20,-5],"rotation":3,"blueprint":"hut","blueprint_hash":"5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c","cells":[{"key":"0000000000000001","name":"hall","cell":{"level":0,"min_q":[0,0],"max_q":[16,16],"floor_z_mm":0,"clear_height_mm":2500,"volume_dm3":40000,"enclosure":"indoor","playable":true,"cutaway_group":1}}],"walls":[{"key":"0000000000000002","wall":{"level":0,"p0_q":[0,0],"p1_q":[16,0],"thickness_mm":200,"height_mm":2500,"assembly":1,"hp":600,"max_hp":600,"load_bearing":true,"flammability":700,"through":[0,125,0,100]},"cells":[0]}],"portals":[{"key":"0000000000000003","name":"front","wall":0,"portal":{"offset_q":6,"width_q":4,"sill_mm":0,"head_mm":2100,"kind":"door","state":"closed","leaf":[0,200,50,300]}}],"walls_on_map":true,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Structure(StructureCmd::SetWallPortal {
                    portal: Serial::new(0x8000_0001),
                    state: WallPortalState::Barricaded,
                }),
                Ok(()),
            ),
            kind: 381,
            payload: r#"{"portal":"0x80000001","state":"barricaded","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Structure(StructureCmd::StrikeWall {
                    wall: Serial::new(0x8000_0002),
                    damage: 40,
                }),
                Ok(()),
            ),
            kind: 382,
            payload: r#"{"wall":"0x80000002","damage":40,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Structure(StructureCmd::SettleAir),
                Err(CommandRejection::Failed),
            ),
            kind: 383,
            payload: r#"{"result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::Structure(StructureCmd::RepairWall {
                    wall: Serial::new(0x8000_0002),
                    amount: 40,
                }),
                Ok(()),
            ),
            kind: 384,
            payload: r#"{"wall":"0x80000002","amount":40,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Structure(StructureCmd::DemolishStructure {
                    structure: Serial::new(0x8000_0003),
                }),
                Ok(()),
            ),
            kind: 385,
            payload: r#"{"structure":"0x80000003","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Structure(StructureCmd::InjectCellAtmosphere {
                    cell: Serial::new(0x8000_0004),
                    smoke_delta: 2_500,
                    heat_delta_milli_c: 150_000,
                }),
                Ok(()),
            ),
            kind: 386,
            payload: r#"{"cell":"0x80000004","smoke_delta":2500,"heat_delta_milli_c":150000,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Structure(StructureCmd::StepStructureAtmosphere),
                Err(CommandRejection::Failed),
            ),
            kind: 387,
            payload: r#"{"result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::Structure(StructureCmd::ApplyAtmosphereHazard {
                    mobile: Serial::new(0x0000_0042),
                    damage: 7,
                }),
                Ok(()),
            ),
            kind: 388,
            payload: r#"{"mobile":"0x00000042","damage":7,"result":"ok"}"#,
        },
    ]
}
