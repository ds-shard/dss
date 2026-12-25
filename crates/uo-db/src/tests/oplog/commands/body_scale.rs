//! Op-log cases: body scale commands (RFC-0041 §1, codes 350, 352 and 353).

use uo_ecsr::{GameCommand, NarrowPassage};
use uo_types::{Facet, Point3D, Serial};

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
        Case {
            record: record(
                GameCommand::RaiseBarrier {
                    item_type: "FallenRock".to_string(),
                    facet: Facet::Trammel,
                    tiles: vec![(Point3D::new(10, 20, -5), 4946)],
                },
                Ok(()),
            ),
            kind: 353,
            payload: r#"{"item_type":"FallenRock","facet":1,"tiles":[[10,20,-5,4946]],"result":"ok"}"#,
        },
    ]
}
