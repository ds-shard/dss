//! Op-log cases: Collectives, social relations and crises.

use uo_ecsr::{CollectiveRole, CrisisStage, GameCommand, RelationKind, SocialRelation};
use uo_types::{Facet, Point3D, Serial};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    vec![
        Case {
            record: record(
                GameCommand::SpawnCollective {
                    name: "MerchantsGuild".to_string(),
                    kind: "guild".to_string(),
                },
                Ok(()),
            ),
            kind: 120,
            payload: r#"{"name":"MerchantsGuild","kind":"guild","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::SetSocialRelation {
                    subject: mobile,
                    target: Serial::new(0x8000_0000),
                    relation: SocialRelation::CollectiveMember(CollectiveRole::Founder),
                },
                Ok(()),
            ),
            kind: 121,
            payload: r#"{"subject":"0x00000001","target":"0x80000000","relation":"CollectiveMember","role":"founder","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::SetSocialRelation {
                    subject: mobile,
                    target: Serial::new(2),
                    relation: SocialRelation::KnownMurders(3),
                },
                Ok(()),
            ),
            kind: 121,
            payload: r#"{"subject":"0x00000001","target":"0x00000002","relation":"KnownMurders","amount":3,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::RemoveSocialRelation {
                    subject: mobile,
                    target: Serial::new(2),
                    kind: RelationKind::Knows,
                },
                Ok(()),
            ),
            kind: 122,
            payload: r#"{"subject":"0x00000001","target":"0x00000002","relation":"Knows","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::SetCrisisStage {
                    crisis: Serial::new(0x8000_0001),
                    stage: CrisisStage::Peak,
                    intensity: Some(900),
                },
                Ok(()),
            ),
            kind: 123,
            payload: r#"{"crisis":"0x80000001","stage":"peak","intensity":900,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::RecomputeCollectiveAggregates {
                    collective: Serial::new(0x8000_0000),
                },
                Ok(()),
            ),
            kind: 124,
            payload: r#"{"collective":"0x80000000","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::SpawnCrisis {
                    name: "Miasma".to_string(),
                    facet: Some(Facet::Felucca),
                    center: Point3D::new(1500, 1620, 0),
                    radius: 24,
                    intensity: 300,
                    stage: CrisisStage::Seed,
                },
                Ok(()),
            ),
            kind: 125,
            payload: r#"{"name":"Miasma","facet":0,"center":{"x":1500,"y":1620,"z":0},"radius":24,"intensity":300,"stage":"seed","result":"ok"}"#,
        },
    ]
}
