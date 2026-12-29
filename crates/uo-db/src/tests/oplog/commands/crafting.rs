//! Op-log cases: Gathering and crafting.

use uo_ecsr::{CommandRejection, EconomyCmd, GameCommand, ItemMade, UnitsTaken};
use uo_types::{Point3D, Serial};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    vec![
        Case {
            record: record(
                GameCommand::Economy(EconomyCmd::Gather {
                    mobile,
                    item_type: "IronOre".to_string(),
                    amount: 1,
                    into: Serial::new(0x4000_0001),
                    joins: Some(Serial::new(0x4000_0005)),
                    at: Point3D::new(60, 80, 0),
                }),
                Ok(()),
            ),
            kind: 240,
            payload: concat!(
                r#"{"mobile":"0x00000001","item_type":"IronOre","amount":1,"into":"0x40000001","#,
                r#""joins":"0x40000005","at":{"x":60,"y":80,"z":0},"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Economy(EconomyCmd::Gather {
                    mobile,
                    item_type: "Log".to_string(),
                    amount: 10,
                    into: Serial::new(0x4000_0001),
                    joins: None,
                    at: Point3D::new(44, 65, 0),
                }),
                Err(CommandRejection::Failed),
            ),
            kind: 240,
            payload: concat!(
                r#"{"mobile":"0x00000001","item_type":"Log","amount":10,"into":"0x40000001","#,
                r#""at":{"x":44,"y":65,"z":0},"result":"failed"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Economy(EconomyCmd::Craft {
                    mobile,
                    used: vec![UnitsTaken {
                        pile: Serial::new(0x4000_0003),
                        amount: 9,
                    }],
                    made: Some(ItemMade {
                        item_type: "Stool".to_string(),
                        amount: 1,
                        into: Serial::new(0x4000_0001),
                        joins: None,
                        at: Point3D::new(60, 80, 0),
                    }),
                }),
                Ok(()),
            ),
            kind: 241,
            payload: concat!(
                r#"{"mobile":"0x00000001","used":[{"pile":"0x40000003","amount":9}],"#,
                r#""made":{"item_type":"Stool","into":"0x40000001","at":{"x":60,"y":80,"z":0}},"#,
                r#""result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Economy(EconomyCmd::Craft {
                    mobile,
                    used: vec![UnitsTaken {
                        pile: Serial::new(0x4000_0004),
                        amount: 2,
                    }],
                    made: Some(ItemMade {
                        item_type: "IronIngot".to_string(),
                        amount: 4,
                        into: Serial::new(0x4000_0001),
                        joins: Some(Serial::new(0x4000_0006)),
                        at: Point3D::new(60, 80, 0),
                    }),
                }),
                Ok(()),
            ),
            kind: 241,
            payload: concat!(
                r#"{"mobile":"0x00000001","used":[{"pile":"0x40000004","amount":2}],"#,
                r#""made":{"item_type":"IronIngot","amount":4,"into":"0x40000001","#,
                r#""joins":"0x40000006","at":{"x":60,"y":80,"z":0}},"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Economy(EconomyCmd::Craft {
                    mobile,
                    used: vec![UnitsTaken {
                        pile: Serial::new(0x4000_0003),
                        amount: 4,
                    }],
                    made: None,
                }),
                Ok(()),
            ),
            kind: 241,
            payload: r#"{"mobile":"0x00000001","used":[{"pile":"0x40000003","amount":4}],"result":"ok"}"#,
        },
    ]
}
