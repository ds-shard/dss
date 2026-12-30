//! Op-log cases: poison, and what hurts with nobody behind it.

use uo_ecsr::{CombatCmd, CommandRejection, GameCommand};
use uo_types::Serial;

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    vec![
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::Poison {
                    actor: Serial::new(0x24),
                    mobile,
                    level: 2,
                }),
                Ok(()),
            ),
            kind: 270,
            payload: r#"{"actor":"0x00000024","mobile":"0x00000001","level":2,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::PoisonDamage {
                    mobile,
                    damage: 6,
                    source: None,
                }),
                Ok(()),
            ),
            kind: 271,
            payload: r#"{"mobile":"0x00000001","damage":6,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::PoisonDamage {
                    mobile,
                    damage: 6,
                    source: Some(Serial::new(0x24)),
                }),
                Ok(()),
            ),
            kind: 271,
            payload: r#"{"mobile":"0x00000001","damage":6,"source":"0x00000024","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::CurePoison {
                    actor: mobile,
                    mobile,
                }),
                Err(CommandRejection::Failed),
            ),
            kind: 272,
            payload: r#"{"actor":"0x00000001","mobile":"0x00000001","result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::Combat(CombatCmd::Hurt { mobile, damage: 6 }),
                Ok(()),
            ),
            kind: 273,
            payload: r#"{"mobile":"0x00000001","damage":6,"result":"ok"}"#,
        },
    ]
}
