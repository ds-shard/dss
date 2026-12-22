//! Op-log cases: body scale commands (RFC-0041 §1, code 350).

use uo_ecsr::GameCommand;
use uo_types::Serial;

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    vec![Case {
        record: record(
            GameCommand::SetBodyScale {
                mobile: Serial::new(1),
                scale_pct: 150,
            },
            Ok(()),
        ),
        kind: 350,
        payload: r#"{"mobile":"0x00000001","scale_pct":150,"result":"ok"}"#,
    }]
}
