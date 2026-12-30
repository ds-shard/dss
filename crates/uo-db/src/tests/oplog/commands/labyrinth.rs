//! Op-log cases: the Labyrinth's cycle and its portals (RFC-0033, codes 310..=317).

use uo_ecsr::{CommandRejection, GameCommand, LabyrinthCmd, UnitsTaken};
use uo_types::{Facet, Point3D, Serial};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let portal = Serial::new(0x4000_0010);
    vec![
        Case {
            record: record(
                GameCommand::Labyrinth(LabyrinthCmd::StartLabyrinthCycle {
                    cycle_id: 1,
                    plaza: Facet::Felucca,
                    blue_at: Point3D::new(3584, 2048, 0),
                    red_at: Point3D::new(3588, 2048, 0),
                    floor1_seed: 0,
                }),
                Ok(()),
            ),
            kind: 310,
            payload: concat!(
                r#"{"cycle_id":1,"plaza":0,"blue_at":{"x":3584,"y":2048,"z":0},"#,
                r#""red_at":{"x":3588,"y":2048,"z":0},"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Labyrinth(LabyrinthCmd::StartLabyrinthCycle {
                    cycle_id: 2,
                    plaza: Facet::Felucca,
                    blue_at: Point3D::new(3584, 2048, 0),
                    red_at: Point3D::new(3588, 2048, 0),
                    floor1_seed: u64::MAX,
                }),
                Ok(()),
            ),
            kind: 310,
            payload: concat!(
                r#"{"cycle_id":2,"plaza":0,"blue_at":{"x":3584,"y":2048,"z":0},"#,
                r#""red_at":{"x":3588,"y":2048,"z":0},"#,
                r#""floor1_seed":18446744073709551615,"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Labyrinth(LabyrinthCmd::SetPortalState { portal, open: true }),
                Ok(()),
            ),
            kind: 311,
            payload: r#"{"portal":"0x40000010","open":true,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Labyrinth(LabyrinthCmd::EnterPortal {
                    mobile: Serial::new(1),
                    portal,
                    dest_pos: Point3D::new(100, 120, 5),
                }),
                Err(CommandRejection::Failed),
            ),
            kind: 312,
            payload: concat!(
                r#"{"mobile":"0x00000001","portal":"0x40000010","#,
                r#""dest_pos":{"x":100,"y":120,"z":5},"result":"failed"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Labyrinth(LabyrinthCmd::StandDescent {
                    at: Point3D::new(1525, 1629, 10),
                }),
                Ok(()),
            ),
            kind: 317,
            payload: r#"{"at":{"x":1525,"y":1629,"z":10},"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Labyrinth(LabyrinthCmd::StandAscent {
                    at: Point3D::new(88, 156, 0),
                }),
                Ok(()),
            ),
            kind: 319,
            payload: r#"{"at":{"x":88,"y":156,"z":0},"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Labyrinth(LabyrinthCmd::ClearFloor {
                    facet: Facet::Trammel,
                }),
                Ok(()),
            ),
            kind: 318,
            payload: r#"{"facet":1,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Labyrinth(LabyrinthCmd::ExpelFloor {
                    facet: Facet::Trammel,
                    to_facet: Facet::Felucca,
                    to_pos: Point3D::new(3584, 2048, 0),
                }),
                Ok(()),
            ),
            kind: 313,
            payload: r#"{"facet":1,"to_facet":0,"to_pos":{"x":3584,"y":2048,"z":0},"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Labyrinth(LabyrinthCmd::OpenRift {
                    explorer: Serial::new(1),
                    at: Point3D::new(1497, 1629, 10),
                    cost_stones: 200,
                    paid: vec![UnitsTaken {
                        pile: Serial::new(0x4000_0003),
                        amount: 200,
                    }],
                }),
                Ok(()),
            ),
            kind: 314,
            payload: concat!(
                r#"{"explorer":"0x00000001","at":{"x":1497,"y":1629,"z":10},"cost_stones":200,"#,
                r#""paid":[{"pile":"0x40000003","amount":200}],"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Labyrinth(LabyrinthCmd::CloseRift { portal }),
                Ok(()),
            ),
            kind: 315,
            payload: r#"{"portal":"0x40000010","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Labyrinth(LabyrinthCmd::OpenRiftExit {
                    facet: Facet::Trammel,
                    at: Point3D::new(594, 2227, 0),
                    far_end: Point3D::new(1497, 1628, 10),
                }),
                Ok(()),
            ),
            kind: 316,
            payload: concat!(
                r#"{"facet":1,"at":{"x":594,"y":2227,"z":0},"#,
                r#""far_end":{"x":1497,"y":1628,"z":10},"result":"ok"}"#
            ),
        },
    ]
}
