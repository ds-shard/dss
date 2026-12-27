//! Op-log cases: The Mirror World.

use uo_ecsr::GameCommand;
use uo_types::{Facet, Point3D, Serial};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    let mobile = Serial::new(1);
    vec![
        Case {
            record: record(
                GameCommand::SpawnMirrorSpirit {
                    name: "Shrine Wisp".to_string(),
                    body: 0x003A,
                    material_facet: Facet::Felucca,
                    mirror_facet: Facet::Malas,
                    at: Point3D::new(1495, 1629, 10),
                    phase_hue: 0x0480,
                    anchor_strength: 1000,
                },
                Ok(()),
            ),
            kind: 160,
            payload: concat!(
                r#"{"name":"Shrine Wisp","body":58,"material_facet":0,"mirror_facet":3,"#,
                r#""at":{"x":1495,"y":1629,"z":10},"phase_hue":1152,"anchor_strength":1000,"#,
                r#""result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::EntangleEntities {
                    a: Serial::new(0x4000_0001),
                    b: mobile,
                },
                Ok(()),
            ),
            kind: 161,
            payload: r#"{"a":"0x40000001","b":"0x00000001","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::SeverEntanglement {
                    a: Serial::new(0x4000_0001),
                    b: mobile,
                },
                Ok(()),
            ),
            kind: 162,
            payload: r#"{"a":"0x40000001","b":"0x00000001","result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::PerturbMirror {
                    anchor: Serial::new(0x4000_0001),
                    intensity: 420,
                    reason: "cursed ritual".to_string(),
                },
                Ok(()),
            ),
            kind: 163,
            payload: r#"{"anchor":"0x40000001","intensity":420,"reason":"cursed ritual","result":"ok"}"#,
        },
        Case {
            record: record(GameCommand::StepMirrorPhase { decay: 75 }, Ok(())),
            kind: 164,
            payload: r#"{"decay":75,"result":"ok"}"#,
        },
    ]
}
