//! Op-log cases: moves to another place at once.

use uo_ecsr::GameCommand;
use uo_types::Serial;
use uo_types::{Facet, Point3D};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    vec![Case {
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
    }]
}
