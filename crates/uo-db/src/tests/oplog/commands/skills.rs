//! Op-log cases: Skill and stat gains and locks.

use uo_ecsr::GameCommand;
use uo_types::Serial;
use uo_types::{SkillLock, Stat};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    vec![
        Case {
            record: record(
                GameCommand::GainSkill {
                    mobile,
                    skill: uo_types::skill_ids::BRIGA,
                    amount: 3,
                    lower: true,
                },
                Ok(()),
            ),
            kind: 170,
            payload: r#"{"mobile":"0x00000001","id":15,"amount":3,"lower":true,"result":"ok"}"#,
        },
        // A gain logged in the 58-skill era (RFC-0015) names its old id, and reads back as a
        // legacy id that raises no catalog skill (RFC-0046).
        Case {
            record: record(
                GameCommand::GainSkill {
                    mobile,
                    skill: uo_types::skill_ids::legacy(43),
                    amount: 3,
                    lower: true,
                },
                Ok(()),
            ),
            kind: 170,
            payload: r#"{"mobile":"0x00000001","skill":43,"amount":3,"lower":true,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::GainStat {
                    mobile,
                    stat: Stat::Dex,
                    atrophy: true,
                },
                Ok(()),
            ),
            kind: 171,
            payload: r#"{"mobile":"0x00000001","stat":1,"atrophy":true,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::SetStatLock {
                    mobile,
                    stat: Stat::Int,
                    lock: SkillLock::Down,
                },
                Ok(()),
            ),
            kind: 172,
            payload: r#"{"mobile":"0x00000001","stat":2,"lock":1,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::DecaySkill {
                    mobile,
                    skill: 250,
                    amount: 1,
                    floor: 700,
                },
                Ok(()),
            ),
            kind: 173,
            payload: r#"{"mobile":"0x00000001","id":250,"amount":1,"floor":700,"result":"ok"}"#,
        },
        // A decay logged with #358's classic ids reads back as a legacy id (RFC-0046).
        Case {
            record: record(
                GameCommand::DecaySkill {
                    mobile,
                    skill: uo_types::skill_ids::legacy(43),
                    amount: 1,
                    floor: 700,
                },
                Ok(()),
            ),
            kind: 173,
            payload: r#"{"mobile":"0x00000001","skill":43,"amount":1,"floor":700,"result":"ok"}"#,
        },
    ]
}
