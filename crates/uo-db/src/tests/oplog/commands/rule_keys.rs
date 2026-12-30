//! Op-log cases: what the shard's rules know an entity by, and what they spawned before the keys.

use uo_ecsr::{CommandRejection, CreatureCmd, GameCommand, RuleKey, Temper};
use uo_types::{Facet, Point3D, Serial};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let at = Point3D::new(100, 200, 0);
    let set = || GameCommand::SetRuleKey {
        entity: Serial::new(0x8000_0000),
        key: RuleKey::of("crown"),
    };
    vec![
        Case {
            record: record(set(), Ok(())),
            kind: 370,
            payload: r#"{"entity":"0x80000000","key":"crown","result":"ok"}"#,
        },
        Case {
            record: record(set(), Err(CommandRejection::Failed)),
            kind: 370,
            payload: r#"{"entity":"0x80000000","key":"crown","result":"failed"}"#,
        },
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::SpawnCreature {
                    name: "a goblin".to_string(),
                    key: Some(RuleKey::of("goblin")),
                    body: 17,
                    hue: 0,
                    facet: Facet::Trammel,
                    at,
                    home: at,
                    range: 5,
                    temper: Temper::Calm,
                    stats: None,
                }),
                Ok(()),
            ),
            kind: 109,
            payload: concat!(
                r#"{"name":"a goblin","key":"goblin","body":17,"hue":0,"facet":1,"#,
                r#""at":{"x":100,"y":200,"z":0},"home":{"x":100,"y":200,"z":0},"range":5,"#,
                r#""result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::Creature(CreatureCmd::SpawnNpc {
                    name: "Ada the banker".to_string(),
                    key: Some(RuleKey::of("banker")),
                    body: 401,
                    hue: 33_770,
                    facet: Facet::Felucca,
                    at,
                    home: at,
                    range: 1,
                    outfit: Vec::new(),
                }),
                Ok(()),
            ),
            kind: 190,
            payload: concat!(
                r#"{"name":"Ada the banker","key":"banker","body":401,"hue":33770,"facet":0,"#,
                r#""at":{"x":100,"y":200,"z":0},"home":{"x":100,"y":200,"z":0},"range":1,"#,
                r#""outfit":[],"result":"ok"}"#
            ),
        },
    ]
}
