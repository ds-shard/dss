//! Component JSON for `BodyScale` and `NarrowPassage` (RFC-0041 §1, RFC-0040).

use serde::{Deserialize, Serialize};
use uo_ecsr::{BodyScale, NarrowPassage};
use uo_types::{BODY_SCALE_MAX, BODY_SCALE_MIN};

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
        Self {
            min_x: value.min_x,
            min_y: value.min_y,
            max_x: value.max_x,
            max_y: value.max_y,
        }
    }

    fn into_domain(self, context: &str) -> Result<NarrowPassage, DbError> {
        if self.min_x > self.max_x || self.min_y > self.max_y {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "narrow passage bounds inverted: ({},{})..=({},{})",
                    self.min_x, self.min_y, self.max_x, self.max_y
                ),
            ));
        }
        Ok(NarrowPassage {
            min_x: self.min_x,
            min_y: self.min_y,
            max_x: self.max_x,
            max_y: self.max_y,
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
}
