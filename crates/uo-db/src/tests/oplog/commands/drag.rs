//! Op-log cases: dragging and wearing things.

use uo_ecsr::{CommandRejection, DragCmd, GameCommand};
use uo_types::{Layer, Serial};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let swap = |off| {
        GameCommand::Drag(DragCmd::SwapWorn {
            mobile: Serial::new(1),
            item: Serial::new(0x4000_0001),
            layer: Layer::TwoHanded,
            off,
        })
    };
    let (sword, shield) = (Serial::new(0x4000_0002), Serial::new(0x4000_0003));
    vec![
        Case {
            record: record(swap(vec![sword, shield]), Ok(())),
            kind: 390,
            payload: concat!(
                r#"{"mobile":"0x00000001","item":"0x40000001","layer":2,"#,
                r#""off":["0x40000002","0x40000003"],"result":"ok"}"#
            ),
        },
        Case {
            record: record(swap(vec![shield]), Err(CommandRejection::Failed)),
            kind: 390,
            payload: concat!(
                r#"{"mobile":"0x00000001","item":"0x40000001","layer":2,"#,
                r#""off":["0x40000003"],"result":"failed"}"#
            ),
        },
    ]
}
