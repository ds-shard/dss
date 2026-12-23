//! Component JSON of explorers (RFC-0033 §3, §6): progression, `Downed`, `Permadead` and the
//! execution cooldown.

use serde::{Deserialize, Serialize};
use uo_ecsr::{Downed, ExecuteCooldown, ExplorerProgress, Permadead};

use super::{ComponentJson, parse_serial};
use crate::error::DbError;

/// `{"level": 1, "xp": 0, "soul_power": 15, "soul_power_max": 15, "knockout_charges": 3,
/// "knockout_max": 3, "temple_recoveries": 1, "essences_removed": 1, "cycles_entered": 12}`;
/// the last three are left out at 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExplorerProgressJson {
    level: u8,
    xp: u32,
    soul_power: u16,
    soul_power_max: u16,
    knockout_charges: u8,
    knockout_max: u8,
    #[serde(default, skip_serializing_if = "is_zero")]
    temple_recoveries: u16,
    #[serde(default, skip_serializing_if = "is_zero")]
    essences_removed: u16,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    cycles_entered: u32,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if signature"
)]
const fn is_zero(n: &u16) -> bool {
    *n == 0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if signature"
)]
const fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

/// `{"since_tick": 100, "wake_tick": 1000}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DownedJson {
    since_tick: u64,
    wake_tick: u64,
}

/// `{"died_tick": 100, "cause": "0x00000002"}`; `cause` is left out when nobody killed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PermadeadJson {
    died_tick: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cause: Option<String>,
}

/// `{"until_tick": 1728100}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExecuteCooldownJson {
    until_tick: u64,
}

impl ComponentJson for ExplorerProgressJson {
    type Domain = ExplorerProgress;

    fn from_domain(value: &ExplorerProgress) -> Self {
        Self {
            level: value.level,
            xp: value.xp,
            soul_power: value.soul_power,
            soul_power_max: value.soul_power_max,
            knockout_charges: value.knockout_charges,
            knockout_max: value.knockout_max,
            temple_recoveries: value.temple_recoveries,
            essences_removed: value.essences_removed,
            cycles_entered: value.cycles_entered,
        }
    }

    fn into_domain(self, context: &str) -> Result<ExplorerProgress, DbError> {
        if self.knockout_charges > self.knockout_max {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "{} knockout charges exceed the most it can hold, {}",
                    self.knockout_charges, self.knockout_max
                ),
            ));
        }
        if self.soul_power > self.soul_power_max {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "soul power {} exceeds its most, {}",
                    self.soul_power, self.soul_power_max
                ),
            ));
        }
        Ok(ExplorerProgress {
            level: self.level,
            xp: self.xp,
            soul_power: self.soul_power,
            soul_power_max: self.soul_power_max,
            knockout_charges: self.knockout_charges,
            knockout_max: self.knockout_max,
            temple_recoveries: self.temple_recoveries,
            essences_removed: self.essences_removed,
            cycles_entered: self.cycles_entered,
        })
    }
}

impl ComponentJson for DownedJson {
    type Domain = Downed;

    fn from_domain(value: &Downed) -> Self {
        Self {
            since_tick: value.since_tick,
            wake_tick: value.wake_tick,
        }
    }

    fn into_domain(self, context: &str) -> Result<Downed, DbError> {
        if self.wake_tick < self.since_tick {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "wake tick {} is before the fall at {}",
                    self.wake_tick, self.since_tick
                ),
            ));
        }
        Ok(Downed {
            since_tick: self.since_tick,
            wake_tick: self.wake_tick,
        })
    }
}

impl ComponentJson for PermadeadJson {
    type Domain = Permadead;

    fn from_domain(value: &Permadead) -> Self {
        Self {
            died_tick: value.died_tick,
            cause: value.cause_serial.map(|serial| serial.to_string()),
        }
    }

    fn into_domain(self, context: &str) -> Result<Permadead, DbError> {
        Ok(Permadead {
            died_tick: self.died_tick,
            cause_serial: self
                .cause
                .map(|text| parse_serial(&text, context))
                .transpose()?,
        })
    }
}

impl ComponentJson for ExecuteCooldownJson {
    type Domain = ExecuteCooldown;

    fn from_domain(value: &ExecuteCooldown) -> Self {
        Self {
            until_tick: value.until_tick,
        }
    }

    fn into_domain(self, _context: &str) -> Result<ExecuteCooldown, DbError> {
        Ok(ExecuteCooldown {
            until_tick: self.until_tick,
        })
    }
}

/// Pinned JSON of every explorer component, for the mapping test.
#[cfg(test)]
pub(super) fn samples() -> Vec<(uo_ecsr::SnapshotComponent, &'static str)> {
    use uo_ecsr::SnapshotComponent;
    use uo_types::Serial;
    vec![
        (
            SnapshotComponent::ExplorerProgress(ExplorerProgress {
                level: 2,
                xp: 150,
                soul_power: 40,
                soul_power_max: 60,
                knockout_charges: 1,
                knockout_max: 3,
                temple_recoveries: 0,
                essences_removed: 0,
                cycles_entered: 0,
            }),
            concat!(
                r#"{"level":2,"xp":150,"soul_power":40,"soul_power_max":60,"#,
                r#""knockout_charges":1,"knockout_max":3}"#
            ),
        ),
        (
            SnapshotComponent::ExplorerProgress(ExplorerProgress {
                level: 1,
                xp: 0,
                soul_power: 15,
                soul_power_max: 15,
                knockout_charges: 3,
                knockout_max: 3,
                temple_recoveries: 2,
                essences_removed: 1,
                cycles_entered: 12,
            }),
            concat!(
                r#"{"level":1,"xp":0,"soul_power":15,"soul_power_max":15,"#,
                r#""knockout_charges":3,"knockout_max":3,"temple_recoveries":2,"#,
                r#""essences_removed":1,"cycles_entered":12}"#
            ),
        ),
        (
            SnapshotComponent::Downed(Downed {
                since_tick: 100,
                wake_tick: 1_000,
            }),
            r#"{"since_tick":100,"wake_tick":1000}"#,
        ),
        (
            SnapshotComponent::Permadead(Permadead {
                died_tick: 100,
                cause_serial: Some(Serial::new(2)),
            }),
            r#"{"died_tick":100,"cause":"0x00000002"}"#,
        ),
        (
            SnapshotComponent::Permadead(Permadead {
                died_tick: 7,
                cause_serial: None,
            }),
            r#"{"died_tick":7}"#,
        ),
        (
            SnapshotComponent::ExecuteCooldown(ExecuteCooldown {
                until_tick: 1_728_100,
            }),
            r#"{"until_tick":1728100}"#,
        ),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn impossible_explorer_values_are_refused() {
        let context = "component of entity 0x00000001";
        let charges = r#"{"level":1,"xp":0,"soul_power":0,"soul_power_max":0,"knockout_charges":4,"knockout_max":3}"#;
        let soul = r#"{"level":1,"xp":0,"soul_power":9,"soul_power_max":8,"knockout_charges":3,"knockout_max":3}"#;
        for json in [charges, soul] {
            assert!(super::super::decode_component("ExplorerProgress", json, context).is_err());
        }
        let downed = r#"{"since_tick":10,"wake_tick":9}"#;
        assert!(super::super::decode_component("Downed", downed, context).is_err());
        let cause = r#"{"died_tick":1,"cause":"nobody"}"#;
        assert!(super::super::decode_component("Permadead", cause, context).is_err());
    }
}
