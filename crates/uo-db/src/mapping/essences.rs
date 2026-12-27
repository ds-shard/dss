//! Component JSON of essences and stones (RFC-0033 §3).

use serde::{Deserialize, Serialize};
use uo_ecsr::{
    EssenceColor, EssenceDrop, EssenceProps, FragmentStone, GRADE_HIGHEST, GRADE_LOWEST, MagicStone,
};

use super::ComponentJson;
use crate::error::DbError;

/// An [`EssenceColor`] by name.
pub(crate) const fn essence_color_name(color: EssenceColor) -> &'static str {
    match color {
        EssenceColor::White => "White",
        EssenceColor::Yellow => "Yellow",
        EssenceColor::Red => "Red",
        EssenceColor::Green => "Green",
        EssenceColor::Black => "Black",
        EssenceColor::Blue => "Blue",
        EssenceColor::Rainbow => "Rainbow",
    }
}

/// The [`EssenceColor`] named `name`, or an error naming `context`.
pub(crate) fn essence_color_from_name(name: &str, context: &str) -> Result<EssenceColor, DbError> {
    Ok(match name {
        "White" => EssenceColor::White,
        "Yellow" => EssenceColor::Yellow,
        "Red" => EssenceColor::Red,
        "Green" => EssenceColor::Green,
        "Black" => EssenceColor::Black,
        "Blue" => EssenceColor::Blue,
        "Rainbow" => EssenceColor::Rainbow,
        other => {
            return Err(DbError::invalid(
                context,
                format_args!("unknown essence color {other:?}"),
            ));
        }
    })
}

/// A grade from 9 (lowest) to 1 (highest), or an error naming `context`.
fn checked_grade(grade: u8, context: &str) -> Result<u8, DbError> {
    if (GRADE_HIGHEST..=GRADE_LOWEST).contains(&grade) {
        Ok(grade)
    } else {
        Err(DbError::invalid(
            context,
            format_args!("grade {grade} outside {GRADE_LOWEST}..={GRADE_HIGHEST}"),
        ))
    }
}

/// `{"grade": 9, "color": "Green", "is_guardian": false, "passive_id": 7,
/// "active_ids": [21, 0, 0, 0], "soul_cost": 5}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EssencePropsJson {
    grade: u8,
    color: String,
    is_guardian: bool,
    passive_id: u16,
    active_ids: [u16; 4],
    soul_cost: u16,
}

/// `{"expires_tick": 5000}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EssenceDropJson {
    expires_tick: u64,
}

/// `{"grade": 8}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MagicStoneJson {
    grade: u8,
}

/// `{"charges": 3, "lookback_ticks": 72000}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FragmentStoneJson {
    charges: u8,
    lookback_ticks: u64,
}

impl ComponentJson for EssencePropsJson {
    type Domain = EssenceProps;

    fn from_domain(value: &EssenceProps) -> Self {
        Self {
            grade: value.grade,
            color: essence_color_name(value.color).to_string(),
            is_guardian: value.is_guardian,
            passive_id: value.passive_id,
            active_ids: value.active_ids,
            soul_cost: value.soul_cost,
        }
    }

    fn into_domain(self, context: &str) -> Result<EssenceProps, DbError> {
        Ok(EssenceProps {
            grade: checked_grade(self.grade, context)?,
            color: essence_color_from_name(&self.color, context)?,
            is_guardian: self.is_guardian,
            passive_id: self.passive_id,
            active_ids: self.active_ids,
            soul_cost: self.soul_cost,
        })
    }
}

impl ComponentJson for EssenceDropJson {
    type Domain = EssenceDrop;

    fn from_domain(value: &EssenceDrop) -> Self {
        Self {
            expires_tick: value.expires_tick,
        }
    }

    fn into_domain(self, _context: &str) -> Result<EssenceDrop, DbError> {
        Ok(EssenceDrop {
            expires_tick: self.expires_tick,
        })
    }
}

impl ComponentJson for MagicStoneJson {
    type Domain = MagicStone;

    fn from_domain(value: &MagicStone) -> Self {
        Self { grade: value.grade }
    }

    fn into_domain(self, context: &str) -> Result<MagicStone, DbError> {
        Ok(MagicStone {
            grade: checked_grade(self.grade, context)?,
        })
    }
}

impl ComponentJson for FragmentStoneJson {
    type Domain = FragmentStone;

    fn from_domain(value: &FragmentStone) -> Self {
        Self {
            charges: value.charges,
            lookback_ticks: value.lookback_ticks,
        }
    }

    fn into_domain(self, _context: &str) -> Result<FragmentStone, DbError> {
        Ok(FragmentStone {
            charges: self.charges,
            lookback_ticks: self.lookback_ticks,
        })
    }
}

impl EssencePropsJson {
    /// The props as stored in a command payload.
    pub(crate) fn of(props: &EssenceProps) -> Self {
        Self::from_domain(props)
    }

    /// The props a command payload stored.
    pub(crate) fn props(self, context: &str) -> Result<EssenceProps, DbError> {
        self.into_domain(context)
    }
}

/// Pinned JSON of every essence and stone component, for the mapping test.
#[cfg(test)]
pub(super) fn samples() -> Vec<(uo_ecsr::SnapshotComponent, &'static str)> {
    use uo_ecsr::SnapshotComponent;
    vec![
        (
            SnapshotComponent::EssenceProps(EssenceProps {
                grade: 9,
                color: EssenceColor::Green,
                is_guardian: false,
                passive_id: 7,
                active_ids: [21, 0, 0, 0],
                soul_cost: 5,
            }),
            concat!(
                r#"{"grade":9,"color":"Green","is_guardian":false,"passive_id":7,"#,
                r#""active_ids":[21,0,0,0],"soul_cost":5}"#
            ),
        ),
        (
            SnapshotComponent::EssenceDrop(EssenceDrop {
                expires_tick: 5_000,
            }),
            r#"{"expires_tick":5000}"#,
        ),
        (
            SnapshotComponent::MagicStone(MagicStone { grade: 8 }),
            r#"{"grade":8}"#,
        ),
        (
            SnapshotComponent::FragmentStone(FragmentStone {
                charges: 3,
                lookback_ticks: 72_000,
            }),
            r#"{"charges":3,"lookback_ticks":72000}"#,
        ),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn impossible_essence_values_are_refused() {
        let context = "component of entity 0x40000001";
        let decode = |name, json| super::super::decode_component(name, json, context);
        let grade = r#"{"grade":0,"color":"Green","is_guardian":false,"passive_id":7,"active_ids":[21,0,0,0],"soul_cost":5}"#;
        assert!(decode("EssenceProps", grade).is_err());
        let color = r#"{"grade":9,"color":"Mauve","is_guardian":false,"passive_id":7,"active_ids":[21,0,0,0],"soul_cost":5}"#;
        assert!(decode("EssenceProps", color).is_err());
        assert!(decode("MagicStone", r#"{"grade":11}"#).is_err());
    }
}
