//! Op-log cases: Stimuli, chemistry, terrain marks and material prefabs.

use uo_ecsr::{GameCommand, MarkKind, MaterialProps, StimulusKind};
use uo_types::{Facet, Point3D};

use super::{Case, record};

pub(super) fn cases() -> Vec<Case> {
    vec![
        Case {
            record: record(
                GameCommand::ApplyStimulus {
                    facet: Facet::Felucca,
                    at: Point3D::new(100, 100, 0),
                    radius: 1,
                    target: None,
                    kind: StimulusKind::Thermal,
                    intensity: 500,
                    tick: 4,
                },
                Ok(()),
            ),
            kind: 140,
            payload: concat!(
                r#"{"facet":0,"at":{"x":100,"y":100,"z":0},"radius":1,"#,
                r#""kind":"Thermal","intensity":500,"tick":4,"result":"ok"}"#
            ),
        },
        Case {
            record: record(GameCommand::StepChemistryTick { tick: 5 }, Ok(())),
            kind: 141,
            payload: r#"{"tick":5,"result":"ok"}"#,
        },
        Case {
            record: record(
                GameCommand::PlaceTerrainMark {
                    facet: Facet::Felucca,
                    at: Point3D::new(101, 100, 0),
                    mark_kind: MarkKind::Puddle,
                    intensity: 800,
                    created_tick: 5,
                    decay_ticks: 40,
                },
                Ok(()),
            ),
            kind: 142,
            payload: concat!(
                r#"{"facet":0,"at":{"x":101,"y":100,"z":0},"mark_kind":"Puddle","#,
                r#""intensity":800,"created_tick":5,"decay_ticks":40,"result":"ok"}"#
            ),
        },
        Case {
            record: record(
                GameCommand::DefineMaterialPrefab {
                    name: "wax_seal".to_string(),
                    display_name: "wax seal".to_string(),
                    graphic: 0x1004,
                    hue: 0x0021,
                    weight: 1,
                    props: MaterialProps {
                        flammability: 700,
                        conductivity: 0,
                        brittleness: 600,
                        buoyancy: 400,
                        porosity: 50,
                        thermal_resistance: 20,
                        max_integrity: 15,
                    },
                },
                Ok(()),
            ),
            kind: 143,
            payload: concat!(
                r#"{"name":"wax_seal","display_name":"wax seal","graphic":4100,"hue":33,"#,
                r#""weight":1,"props":{"flammability":700,"conductivity":0,"brittleness":600,"#,
                r#""buoyancy":400,"porosity":50,"thermal_resistance":20,"max_integrity":15},"#,
                r#""result":"ok"}"#
            ),
        },
    ]
}
