//! Op-log cases: explorers, knockouts, executions and first kills (RFC-0033, codes 300..=306).

use uo_ecsr::{CombatCmd, CommandRejection, GameCommand};
use uo_types::Serial;

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    let goblin = Serial::new(0x24);
    vec![
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::KnockoutMobile {
                    mobile,
                    attacker: Some(goblin),
                    wake_tick: 900,
                }),
                Ok(()),
            ),
            kind: 300,
            payload: r#"{"mobile":"0x00000001","attacker":"0x00000024","wake_tick":900,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::KnockoutMobile {
                    mobile,
                    attacker: None,
                    wake_tick: 1_800,
                }),
                Err(CommandRejection::Failed),
            ),
            kind: 300,
            payload: r#"{"mobile":"0x00000001","wake_tick":1800,"result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::ReviveDowned {
                    mobile,
                    rescuer: Serial::new(2),
                }),
                Ok(()),
            ),
            kind: 301,
            payload: r#"{"mobile":"0x00000001","rescuer":"0x00000002","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::ExecuteDowned {
                    attacker: Serial::new(2),
                    victim: mobile,
                }),
                Err(CommandRejection::Failed),
            ),
            kind: 302,
            payload: r#"{"attacker":"0x00000002","victim":"0x00000001","result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::RecoverKnockoutCharge {
                    mobile,
                    cost_stones: 0,
                    paid: Vec::new(),
                }),
                Ok(()),
            ),
            kind: 303,
            payload: r#"{"mobile":"0x00000001","cost_stones":0,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::RecoverKnockoutCharge {
                    mobile,
                    cost_stones: 100,
                    paid: vec![uo_ecsr::UnitsTaken {
                        pile: Serial::new(0x4000_0003),
                        amount: 100,
                    }],
                }),
                Ok(()),
            ),
            kind: 303,
            payload: concat!(
                r#"{"mobile":"0x00000001","cost_stones":100,"#,
                r#""paid":[{"pile":"0x40000003","amount":100}],"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::RecordFirstKill {
                    explorer: mobile,
                    species_prefab: "Goblin".to_string(),
                    xp_awarded: 50,
                },
                Ok(()),
            ),
            kind: 304,
            payload: concat!(
                r#"{"explorer":"0x00000001","species_prefab":"Goblin","xp_awarded":50,"#,
                r#""result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::CountSpeciesKill {
                    explorer: mobile,
                    species_prefab: "Goblin".to_string(),
                },
                Ok(()),
            ),
            kind: 305,
            payload: r#"{"explorer":"0x00000001","species_prefab":"Goblin","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::AwardAchievement {
                    explorer: mobile,
                    achievement_id: 3,
                    xp_awarded: 100,
                },
                Ok(()),
            ),
            kind: 306,
            payload: concat!(
                r#"{"explorer":"0x00000001","achievement_id":3,"xp_awarded":100,"#,
                r#""result":"ok"}"#
            ),
        },
        Case {
            record: record(GameCommand::EnlistExplorer { mobile }, Ok(())),
            kind: 307,
            payload: r#"{"mobile":"0x00000001","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::RestoreSoulPower {
                    explorer: mobile,
                    amount: 10,
                },
                Ok(()),
            ),
            kind: 308,
            payload: r#"{"explorer":"0x00000001","amount":10,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::RestoreSoulPower {
                    explorer: mobile,
                    amount: 10,
                },
                Err(CommandRejection::Failed),
            ),
            kind: 308,
            payload: r#"{"explorer":"0x00000001","amount":10,"result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::SetResting {
                    explorer: mobile,
                    resting: true,
                },
                Ok(()),
            ),
            kind: 309,
            payload: r#"{"explorer":"0x00000001","resting":true,"result":"ok"}"#,
        },
    ]
}
