//! Op-log cases: body scale commands (RFC-0041 §1, codes 350 and 352).

use uo_ecsr::{GameCommand, NarrowPassage};
use uo_types::{Facet, Serial};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    vec![
        Case {
            record: record(
                GameCommand::SetBodyScale {
                    mobile: Serial::new(1),
                    scale_pct: 150,
                },
                Ok(()),
            ),
            kind: 350,
            payload: r#"{"mobile":"0x00000001","scale_pct":150,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::SetNarrowPassages {
                    facet: Facet::Trammel,
                    passages: vec![
                        NarrowPassage::rect(10, 20, 11, 30),
                        NarrowPassage::tile(5, 6),
                    ],
                },
                Ok(()),
            ),
            kind: 352,
            payload: r#"{"facet":1,"passages":[[10,20,11,30],[5,6,5,6]],"result":"ok"}"#,
        },
    ]
}
