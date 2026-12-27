//! Op-log cases: teleporters, moongates and UOHD tile crossings.

use uo_ecsr::{CommandRejection, GameCommand};
use uo_types::Serial;
use uo_types::{Direction, Facet, Point3D};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    let step = |result| {
        record(
            GameCommand::Step {
                mobile,
                toward: Direction::East,
            },
            result,
        )
    };
    vec![
        Case {
            record: step(Ok(())),
            kind: 211,
            payload: r#"{"mobile":"0x00000001","toward":2,"result":"ok"}"#,
        },
        Case {
            record: step(Err(CommandRejection::Blocked)),
            kind: 211,
            payload: r#"{"mobile":"0x00000001","toward":2,"result":"blocked"}"#,
        },
        Case {
            record: record(
                GameCommand::Teleport {
                    mobile,
                    facet: Facet::Trammel,
                    to: Point3D::new(5394, 127, -3),
                },
                Ok(()),
            ),
            kind: 210,
            payload: r#"{"mobile":"0x00000001","facet":1,"to":{"x":5394,"y":127,"z":-3},"result":"ok"}"#,
        },
    ]
}
