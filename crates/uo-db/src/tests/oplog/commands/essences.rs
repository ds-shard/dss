//! Op-log cases: essences and the fragment stone (RFC-0033, codes 320..=327 and 330..=333).

use uo_ecsr::{CommandRejection, EconomyCmd, EssenceColor, EssenceProps, GameCommand, UnitsTaken};
use uo_types::{Facet, Point3D, Serial};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let (explorer, essence) = (Serial::new(1), Serial::new(0x4000_0002));
    vec![
        Case {
            record: record(
                GameCommand::DefineEssence {
                    name: "Essence_Goblin_Green".to_string(),
                    props: EssenceProps {
                        grade: 9,
                        color: EssenceColor::Green,
                        is_guardian: false,
                        passive_id: 7,
                        active_ids: [21, 0, 0, 0],
                        soul_cost: 5,
                    },
                    graphic: 0x1F19,
                    hue: 0x0044,
                },
                Ok(()),
            ),
            kind: 320,
            payload: concat!(
                r#"{"name":"Essence_Goblin_Green","props":{"grade":9,"color":"Green","#,
                r#""is_guardian":false,"passive_id":7,"active_ids":[21,0,0,0],"soul_cost":5},"#,
                r#""graphic":7961,"hue":68,"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::SpawnEssenceDrop {
                    prefab: "Essence_Goblin_Green".to_string(),
                    facet: Facet::Trammel,
                    pos: Point3D::new(40, 50, 0),
                    expires_tick: 5_000,
                },
                Ok(()),
            ),
            kind: 321,
            payload: concat!(
                r#"{"prefab":"Essence_Goblin_Green","facet":1,"pos":{"x":40,"y":50,"z":0},"#,
                r#""expires_tick":5000,"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::AbsorbEssence { explorer, essence },
                Err(CommandRejection::Failed),
            ),
            kind: 322,
            payload: r#"{"explorer":"0x00000001","essence":"0x40000002","result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::AdvanceEssenceTaming {
                    explorer,
                    essence,
                    delta: 25,
                },
                Ok(()),
            ),
            kind: 323,
            payload: r#"{"explorer":"0x00000001","essence":"0x40000002","delta":25,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::RemoveEssence {
                    explorer,
                    essence,
                    temple_fee: 100,
                    paid: vec![uo_ecsr::UnitsTaken {
                        pile: Serial::new(0x4000_0005),
                        amount: 100,
                    }],
                },
                Ok(()),
            ),
            kind: 324,
            payload: concat!(
                r#"{"explorer":"0x00000001","essence":"0x40000002","temple_fee":100,"#,
                r#""paid":[{"pile":"0x40000005","amount":100}],"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::DefineMagicStone {
                    item_type: "MagicStone".to_string(),
                    name: "magic stone".to_string(),
                    graphic: 0x0F10,
                    hue: 0,
                    weight: 0,
                    grade: 9,
                },
                Ok(()),
            ),
            kind: 325,
            payload: concat!(
                r#"{"item_type":"MagicStone","name":"magic stone","graphic":3856,"hue":0,"#,
                r#""weight":0,"grade":9,"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::CastEssenceActive {
                    explorer,
                    essence,
                    active_slot: 0,
                    target: Some(Serial::new(3)),
                    taming_delta: 50,
                },
                Ok(()),
            ),
            kind: 326,
            payload: concat!(
                r#"{"explorer":"0x00000001","essence":"0x40000002","active_slot":0,"#,
                r#""target":"0x00000003","taming_delta":50,"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::CastInnateActive {
                    creature: Serial::new(4),
                    color: EssenceColor::Green,
                    grade: 9,
                    target: explorer,
                },
                Ok(()),
            ),
            kind: 328,
            payload: concat!(
                r#"{"creature":"0x00000004","color":"Green","grade":9,"#,
                r#""target":"0x00000001","result":"ok"}"#
            ),
        },
        Case {
            record: record(GameCommand::FadeEssence { essence }, Ok(())),
            kind: 327,
            payload: r#"{"essence":"0x40000002","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::InspectFragmentStone {
                    mobile: explorer,
                    stone: essence,
                    target_tick: 4_000,
                    radius: 6,
                },
                Ok(()),
            ),
            kind: 330,
            payload: concat!(
                r#"{"mobile":"0x00000001","stone":"0x40000002","target_tick":4000,"#,
                r#""radius":6,"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::ChargeFragmentStone {
                    item: essence,
                    charges: 3,
                    lookback_ticks: 6_000,
                },
                Ok(()),
            ),
            kind: 331,
            payload: r#"{"item":"0x40000002","charges":3,"lookback_ticks":6000,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Economy(EconomyCmd::AssessAnnualTax {
                    polity: Serial::new(0x8000_0001),
                    resident: explorer,
                    amount: 250,
                }),
                Ok(()),
            ),
            kind: 332,
            payload: r#"{"polity":"0x80000001","resident":"0x00000001","amount":250,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Economy(EconomyCmd::PayTax {
                    resident: explorer,
                    polity: Serial::new(0x8000_0001),
                    amount: 250,
                    paid: vec![UnitsTaken {
                        pile: essence,
                        amount: 250,
                    }],
                }),
                Ok(()),
            ),
            kind: 333,
            payload: concat!(
                r#"{"resident":"0x00000001","polity":"0x80000001","amount":250,"#,
                r#""paid":[{"pile":"0x40000002","amount":250}],"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Economy(EconomyCmd::RepairGear {
                    mobile: explorer,
                    item: Serial::new(0x4000_0009),
                    cost_stones: 7,
                    paid: vec![UnitsTaken {
                        pile: essence,
                        amount: 7,
                    }],
                }),
                Ok(()),
            ),
            kind: 334,
            payload: concat!(
                r#"{"mobile":"0x00000001","item":"0x40000009","cost_stones":7,"#,
                r#""paid":[{"pile":"0x40000002","amount":7}],"result":"ok"}"#
            ),
        },
    ]
}
