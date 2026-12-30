//! Op-log cases: People and vendors.

use uo_ecsr::{CreatureCmd, EconomyCmd, GameCommand, NewStack, UnitsTaken, WornLook};
use uo_types::{Facet, Layer, Point3D, Serial};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    vec![
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::SpawnNpc {
                    name: "Ada the banker".to_string(),
                    key: None,
                    body: 0x0191,
                    hue: 0x83EA,
                    facet: Facet::Felucca,
                    at: Point3D::new(1494, 1627, 10),
                    home: Point3D::new(1494, 1627, 10),
                    range: 1,
                    outfit: vec![WornLook {
                        layer: Layer::Shirt,
                        graphic: 0x1EFD,
                        hue: 0x35,
                    }],
                }),
                Ok(()),
            ),
            kind: 190,
            payload: concat!(
                r#"{"name":"Ada the banker","body":401,"hue":33770,"facet":0,"#,
                r#""at":{"x":1494,"y":1627,"z":10},"home":{"x":1494,"y":1627,"z":10},"range":1,"#,
                r#""outfit":[{"layer":5,"graphic":7933,"hue":53}],"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Economy(EconomyCmd::Buy {
                    buyer: mobile,
                    vendor: Serial::new(0x0000_0002),
                    paid: vec![UnitsTaken {
                        pile: Serial::new(0x4000_0003),
                        amount: 16,
                    }],
                    into: Serial::new(0x4000_0001),
                    wares: vec![NewStack {
                        item_type: "Torch".to_string(),
                        amount: 2,
                        at: Point3D::new(60, 80, 0),
                    }],
                }),
                Ok(()),
            ),
            kind: 191,
            payload: concat!(
                r#"{"buyer":"0x00000001","vendor":"0x00000002","#,
                r#""paid":[{"pile":"0x40000003","amount":16}],"into":"0x40000001","#,
                r#""wares":[{"item_type":"Torch","amount":2,"at":{"x":60,"y":80,"z":0}}],"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Economy(EconomyCmd::Sell {
                    seller: mobile,
                    vendor: Serial::new(0x0000_0002),
                    sold: vec![UnitsTaken {
                        pile: Serial::new(0x4000_0004),
                        amount: 3,
                    }],
                    into: Serial::new(0x4000_0001),
                    paid: vec![NewStack {
                        item_type: "GoldCoin".to_string(),
                        amount: 12,
                        at: Point3D::new(44, 90, 0),
                    }],
                }),
                Ok(()),
            ),
            kind: 192,
            payload: concat!(
                r#"{"seller":"0x00000001","vendor":"0x00000002","#,
                r#""sold":[{"pile":"0x40000004","amount":3}],"into":"0x40000001","#,
                r#""paid":[{"item_type":"GoldCoin","amount":12,"at":{"x":44,"y":90,"z":0}}],"result":"ok"}"#
            ),
        },
    ]
}
