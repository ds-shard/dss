//! Op-log cases: universal physical verb commands (RFC-0041 §3, code 351).

use uo_ecsr::{GameCommand, PhysicalAction};
use uo_types::{Direction, Point3D, Serial};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    vec![
        Case {
            record: record(
                GameCommand::PerformAction {
                    actor: Serial::new(1),
                    action: PhysicalAction::Throw {
                        target: Serial::new(0x4000_0001),
                        dest: Point3D::new(103, 100, 0),
                    },
                },
                Ok(()),
            ),
            kind: 351,
            payload: r#"{"actor":"0x00000001","action":{"verb":"throw","target":"0x40000001","dest":{"x":103,"y":100,"z":0}},"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::PerformAction {
                    actor: Serial::new(1),
                    action: PhysicalAction::Shove {
                        target: Serial::new(2),
                        direction: Direction::East,
                    },
                },
                Ok(()),
            ),
            kind: 351,
            payload: r#"{"actor":"0x00000001","action":{"verb":"shove","target":"0x00000002","direction":2},"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::PerformAction {
                    actor: Serial::new(1),
                    action: PhysicalAction::Scrutinize {
                        target: Serial::new(2),
                    },
                },
                Ok(()),
            ),
            kind: 351,
            payload: r#"{"actor":"0x00000001","action":{"verb":"scrutinize","target":"0x00000002"},"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::PerformAction {
                    actor: Serial::new(1),
                    action: PhysicalAction::Leap {
                        dest: Point3D::new(103, 100, 0),
                    },
                },
                Ok(()),
            ),
            kind: 351,
            payload: r#"{"actor":"0x00000001","action":{"verb":"leap","dest":{"x":103,"y":100,"z":0}},"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::PerformAction {
                    actor: Serial::new(1),
                    action: PhysicalAction::Taunt {
                        target: Serial::new(2),
                    },
                },
                Ok(()),
            ),
            kind: 351,
            payload: r#"{"actor":"0x00000001","action":{"verb":"taunt","target":"0x00000002"},"result":"ok"}"#,
        },
    ]
}
