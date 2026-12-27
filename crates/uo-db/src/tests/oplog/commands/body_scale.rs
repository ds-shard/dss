//! Op-log cases: body scale commands (RFC-0041 §1, codes 350 and 352 to 356).

use uo_ecsr::{Door, FloorPlan, GameCommand, NarrowPassage, Opening, Space};
use uo_types::{Facet, Point3D, Serial, TileRect};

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
        Case {
            record: record(
                GameCommand::HangDoors {
                    item_type: "CityDoor".to_string(),
                    facet: Facet::Felucca,
                    doors: vec![Door {
                        at: Point3D::new(10, 20, 0),
                        graphic: 1701,
                        aside: (-1, 0),
                    }],
                },
                Ok(()),
            ),
            kind: 355,
            payload: r#"{"item_type":"CityDoor","facet":0,"doors":[[10,20,0,1701,-1,0]],"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::SetDoor {
                    door: Serial::new(0x4000_0001),
                    open: true,
                },
                Ok(()),
            ),
            kind: 356,
            payload: r#"{"door":"0x40000001","open":true,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::ClearAway {
                    item: Serial::new(0x4000_0001),
                },
                Ok(()),
            ),
            kind: 357,
            payload: r#"{"item":"0x40000001","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::SetFloorPlan {
                    facet: Facet::Trammel,
                    plan: FloorPlan {
                        spaces: vec![(
                            "hall".to_string(),
                            Space {
                                area: TileRect::new(10, 10, 19, 19),
                                sound_permille: 700,
                            },
                        )],
                        openings: vec![(
                            "grate".to_string(),
                            Opening {
                                corridor: vec![TileRect::new(20, 14, 23, 15)],
                                sound_permille: 900,
                                flooded: false,
                            },
                        )],
                    },
                },
                Ok(()),
            ),
            kind: 354,
            payload: r#"{"facet":1,"spaces":[["hall",[10,10,19,19],700]],"openings":[["grate",[[20,14,23,15]],900]],"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::SetFloorPlan {
                    facet: Facet::Trammel,
                    plan: FloorPlan {
                        spaces: vec![(
                            "hall".to_string(),
                            Space {
                                area: TileRect::new(10, 10, 19, 19),
                                sound_permille: 700,
                            },
                        )],
                        openings: vec![(
                            "grate".to_string(),
                            Opening {
                                corridor: vec![TileRect::new(20, 14, 23, 15)],
                                sound_permille: 900,
                                flooded: true,
                            },
                        )],
                    },
                },
                Ok(()),
            ),
            kind: 354,
            payload: r#"{"facet":1,"spaces":[["hall",[10,10,19,19],700]],"openings":[["grate",[[20,14,23,15]],900]],"flooded":[0],"result":"ok"}"#,
        },
    ]
}
