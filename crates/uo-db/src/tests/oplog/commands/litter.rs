//! Op-log cases: what players leave on the ground.

use uo_ecsr::{CommandRejection, GameCommand, LitterCmd};
use uo_types::Serial;

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let item = Serial::new(0x4000_0001);
    let decay = GameCommand::Litter(LitterCmd::Decay { item });
    vec![
        Case {
            record: record(
                GameCommand::Litter(LitterCmd::Leave {
                    item,
                    until_tick: 72_000,
                }),
                Ok(()),
            ),
            kind: 400,
            payload: r#"{"item":"0x40000001","until_tick":72000,"result":"ok"}"#,
        },
        Case {
            record: record(decay.clone(), Ok(())),
            kind: 401,
            payload: r#"{"item":"0x40000001","result":"ok"}"#,
        },
        Case {
            record: record(decay, Err(CommandRejection::Failed)),
            kind: 401,
            payload: r#"{"item":"0x40000001","result":"failed"}"#,
        },
    ]
}
