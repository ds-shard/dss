//! Component JSON for `BodyScale`, `NarrowPassage` and the parts of a floor plan (RFC-0041 §1,
//! RFC-0040).

use serde::{Deserialize, Serialize};
use uo_ecsr::{BodyScale, NarrowPassage, Opening, Space};
use uo_types::{BODY_SCALE_MAX, BODY_SCALE_MIN, TileRect};

use super::ComponentJson;
use crate::error::DbError;

/// `{"pct": 150}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BodyScaleJson {
    pct: u16,
}

/// `{"min_x": 10, "min_y": 20, "max_x": 11, "max_y": 30}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NarrowPassageJson {
    min_x: u16,
    min_y: u16,
    max_x: u16,
    max_y: u16,
}

impl ComponentJson for BodyScaleJson {
    type Domain = BodyScale;

    fn from_domain(value: &BodyScale) -> Self {
        Self { pct: value.pct() }
    }

    fn into_domain(self, context: &str) -> Result<BodyScale, DbError> {
        if !(BODY_SCALE_MIN..=BODY_SCALE_MAX).contains(&self.pct) {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "body scale {} outside {BODY_SCALE_MIN}..={BODY_SCALE_MAX}",
                    self.pct
                ),
            ));
        }
        Ok(BodyScale(self.pct))
    }
}

impl ComponentJson for NarrowPassageJson {
    type Domain = NarrowPassage;

    fn from_domain(value: &NarrowPassage) -> Self {
        let [min_x, min_y, max_x, max_y] = value.0.edges();
        Self {
            min_x,
            min_y,
            max_x,
            max_y,
        }
    }

    fn into_domain(self, context: &str) -> Result<NarrowPassage, DbError> {
        let edges = [self.min_x, self.min_y, self.max_x, self.max_y];
        rect(edges, context).map(NarrowPassage)
    }
}

/// The rectangle with these west, north, east and south edges.
fn rect(edges: [u16; 4], context: &str) -> Result<TileRect, DbError> {
    TileRect::from_edges(edges).ok_or_else(|| {
        DbError::invalid(
            context,
            format_args!("edges the wrong way round: {edges:?}"),
        )
    })
}

/// `permille` of a sound, no more than there is.
fn sound(permille: u16, context: &str) -> Result<u16, DbError> {
    if permille > 1_000 {
        let why = format_args!("{permille} per mille of a sound");
        return Err(DbError::invalid(context, why));
    }
    Ok(permille)
}

/// `{"area": [10, 10, 19, 19], "sound_permille": 700}`: the west, north, east and south edge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SpaceJson {
    area: [u16; 4],
    sound_permille: u16,
}

impl ComponentJson for SpaceJson {
    type Domain = Space;

    fn from_domain(value: &Space) -> Self {
        Self {
            area: value.area.edges(),
            sound_permille: value.sound_permille,
        }
    }

    fn into_domain(self, context: &str) -> Result<Space, DbError> {
        Ok(Space {
            area: rect(self.area, context)?,
            sound_permille: sound(self.sound_permille, context)?,
        })
    }
}

/// `{"corridor": [[20, 14, 23, 15]], "sound_permille": 900, "flooded": true}`: the edges of each
/// piece, as in [`SpaceJson`]. `flooded` is there only when it is true.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OpeningJson {
    corridor: Vec<[u16; 4]>,
    sound_permille: u16,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    flooded: bool,
}

impl ComponentJson for OpeningJson {
    type Domain = Opening;

    fn from_domain(value: &Opening) -> Self {
        Self {
            corridor: value.corridor.iter().map(|piece| piece.edges()).collect(),
            sound_permille: value.sound_permille,
            flooded: value.flooded,
        }
    }

    fn into_domain(self, context: &str) -> Result<Opening, DbError> {
        let corridor = self.corridor.into_iter().map(|edges| rect(edges, context));
        Ok(Opening {
            corridor: corridor.collect::<Result<_, _>>()?,
            sound_permille: sound(self.sound_permille, context)?,
            flooded: self.flooded,
        })
    }
}

#[cfg(test)]
pub(super) fn samples() -> Vec<(uo_ecsr::SnapshotComponent, &'static str)> {
    vec![
        (
            uo_ecsr::SnapshotComponent::BodyScale(BodyScale::new(175)),
            r#"{"pct":175}"#,
        ),
        (
            uo_ecsr::SnapshotComponent::NarrowPassage(NarrowPassage::rect(10, 20, 11, 30)),
            r#"{"min_x":10,"min_y":20,"max_x":11,"max_y":30}"#,
        ),
        (
            uo_ecsr::SnapshotComponent::Space(Space {
                area: TileRect::new(10, 10, 19, 19),
                sound_permille: 700,
            }),
            r#"{"area":[10,10,19,19],"sound_permille":700}"#,
        ),
        (
            uo_ecsr::SnapshotComponent::Opening(Opening {
                corridor: vec![TileRect::new(20, 14, 23, 15)],
                sound_permille: 900,
                flooded: false,
            }),
            r#"{"corridor":[[20,14,23,15]],"sound_permille":900}"#,
        ),
        (
            uo_ecsr::SnapshotComponent::Opening(Opening {
                corridor: vec![TileRect::new(20, 14, 23, 15)],
                sound_permille: 300,
                flooded: true,
            }),
            r#"{"corridor":[[20,14,23,15]],"sound_permille":300,"flooded":true}"#,
        ),
    ]
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_ecsr::{BodyScale, NarrowPassage, SnapshotComponent};

    use crate::mapping::{decode_component, encode_component};

    #[test]
    fn body_scale_and_narrow_passage_json_round_trip_and_validate() {
        let scale = SnapshotComponent::BodyScale(BodyScale::new(175));
        let json = encode_component(&scale).expect("encode body scale");
        assert_eq!(json, r#"{"pct":175}"#);
        assert_eq!(
            decode_component("BodyScale", &json, "test").expect("decode body scale"),
            scale
        );
        assert!(decode_component("BodyScale", r#"{"pct":49}"#, "test").is_err());
        assert!(decode_component("BodyScale", r#"{"pct":251}"#, "test").is_err());

        let passage = SnapshotComponent::NarrowPassage(NarrowPassage::rect(10, 20, 11, 30));
        let pjson = encode_component(&passage).expect("encode passage");
        assert_eq!(pjson, r#"{"min_x":10,"min_y":20,"max_x":11,"max_y":30}"#);
        assert_eq!(
            decode_component("NarrowPassage", &pjson, "test").expect("decode passage"),
            passage
        );
        assert!(
            decode_component(
                "NarrowPassage",
                r#"{"min_x":12,"min_y":20,"max_x":11,"max_y":30}"#,
                "test"
            )
            .is_err()
        );
    }

    #[test]
    fn a_part_of_a_floor_plan_with_a_wrong_edge_or_too_much_sound_is_refused() {
        for (kind, json) in [
            ("Space", r#"{"area":[19,10,10,19],"sound_permille":700}"#),
            ("Space", r#"{"area":[10,10,19,19],"sound_permille":1001}"#),
            (
                "Opening",
                r#"{"corridor":[[20,15,23,14]],"sound_permille":900}"#,
            ),
            (
                "Opening",
                r#"{"corridor":[[20,14,23,15]],"sound_permille":1001}"#,
            ),
        ] {
            assert!(decode_component(kind, json, "test").is_err(), "{json}");
        }
    }
}
