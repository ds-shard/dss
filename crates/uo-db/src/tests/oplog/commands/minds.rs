//! Op-log cases: Minds and the chronicle.

use uo_ecsr::{CausalRecord, CommandRejection, GameCommand, MindAction, MindTier};
use uo_types::{Facet, Point3D, Serial};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    vec![
        Case {
            record: record(
                GameCommand::AssignMind {
                    mobile: Serial::new(1),
                    tier: MindTier::Notable,
                    budget: 5,
                    plan_due_tick: 40,
                },
                Ok(()),
            ),
            kind: 150,
            payload: r#"{"mobile":"0x00000001","tier":"notable","budget":5,"plan_due_tick":40,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::SetMindTier {
                    mobile: Serial::new(1),
                    new_tier: MindTier::Prominent,
                    reason: "rallied militia".to_string(),
                    diegetic_signifier: "Herald proclaims hero".to_string(),
                },
                Ok(()),
            ),
            kind: 151,
            payload: r#"{"mobile":"0x00000001","new_tier":"prominent","reason":"rallied militia","diegetic_signifier":"Herald proclaims hero","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::MindAct {
                    mobile: Serial::new(1),
                    based_on_tick: 10,
                    action: MindAction::AdjustOpinion {
                        target: Serial::new(2),
                        delta: 150,
                    },
                    cause: CausalRecord {
                        provider: "jev-sim".to_string(),
                        release: "jev-1.14.0-sim".to_string(),
                        question: "How should hero respond?".to_string(),
                        digest_hash: 0x1234_5678_9ABC_DEF0,
                        distribution: vec![
                            ("AdjustOpinion".to_string(), 7500),
                            ("Proclaim".to_string(), 2500),
                        ],
                        summary: "Ally aided during skirmish".to_string(),
                        diegetic_signifier: "Aldric salutes Brenna".to_string(),
                    },
                },
                Err(CommandRejection::StaleMindCommand),
            ),
            kind: 152,
            payload: concat!(
                r#"{"mobile":"0x00000001","based_on_tick":10,"action":{"type":"AdjustOpinion","target":"0x00000002","delta":150},"#,
                r#""cause":{"provider":"jev-sim","release":"jev-1.14.0-sim","question":"How should hero respond?","#,
                r#""digest_hash":1311768467463790320,"distribution":[{"label":"AdjustOpinion","bps":7500},{"label":"Proclaim","bps":2500}],"#,
                r#""summary":"Ally aided during skirmish","diegetic_signifier":"Aldric salutes Brenna"},"result":"stale_mind_command"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::RecordChronicle {
                    chronicler: Serial::new(3),
                    facet: Facet::Felucca,
                    at: Point3D::new(1495, 1629, 10),
                    title: "Chronicle of Britain".to_string(),
                    body: "Hero stood firm.".to_string(),
                    source_op_id: 99,
                },
                Ok(()),
            ),
            kind: 153,
            payload: r#"{"chronicler":"0x00000003","facet":0,"at":{"x":1495,"y":1629,"z":10},"title":"Chronicle of Britain","body":"Hero stood firm.","source_op_id":99,"result":"ok"}"#,
        },
    ]
}
