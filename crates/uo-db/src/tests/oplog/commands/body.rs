//! Op-log cases: Using items up, healing, food, drink and hunger, hiding.

use uo_ecsr::{CommandRejection, GameCommand};
use uo_types::Serial;

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    vec![
        Case {
            record: record(
                GameCommand::ConsumeItem {
                    mobile,
                    item: Serial::new(0x4000_0002),
                },
                Ok(()),
            ),
            kind: 180,
            payload: r#"{"mobile":"0x00000001","item":"0x40000002","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Restore {
                    actor: mobile,
                    patient: Serial::new(2),
                    hits: 12,
                    stam: 3,
                    mana: 0,
                },
                Err(CommandRejection::Failed),
            ),
            kind: 181,
            payload: concat!(
                r#"{"actor":"0x00000001","patient":"0x00000002","hits":12,"stam":3,"mana":0,"#,
                r#""result":"failed"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Eat {
                    mobile,
                    item: Serial::new(0x4000_0003),
                    fill: 3,
                    stam: 7,
                },
                Ok(()),
            ),
            kind: 182,
            payload: r#"{"mobile":"0x00000001","item":"0x40000003","fill":3,"stam":7,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::GrowHungry { mobile },
                Err(CommandRejection::Failed),
            ),
            kind: 183,
            payload: r#"{"mobile":"0x00000001","result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::Hide {
                    mobile,
                    stealth_steps: 0,
                },
                Ok(()),
            ),
            kind: 184,
            payload: r#"{"mobile":"0x00000001","stealth_steps":0,"result":"ok"}"#,
        },
        Case {
            record: record(GameCommand::Reveal { mobile }, Ok(())),
            kind: 185,
            payload: r#"{"mobile":"0x00000001","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::DrinkMiasmaAntidote {
                    mobile,
                    item: Serial::new(0x4000_0002),
                    until_tick: 6_000,
                },
                Ok(()),
            ),
            kind: 186,
            payload: concat!(
                r#"{"mobile":"0x00000001","item":"0x40000002","until_tick":6000,"#,
                r#""result":"ok"}"#
            ),
        },
    ]
}
