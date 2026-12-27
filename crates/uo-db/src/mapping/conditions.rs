//! Component JSON for the state a mobile is in for a while: hunger, poison, the antidote that
//! keeps the miasma off it (RFC-0033 §7) and the name a master took from it (RFC-0032 §6).

use serde::{Deserialize, Serialize};
use uo_ecsr::{
    Barrier, Door, HUNGER_MAX, Hunger, MiasmaProtection, POISON_LEVEL_MAX, Poisoned, WildName,
};
use uo_types::Point3D;

use super::ComponentJson;
use crate::error::DbError;

/// `{"level": 1}`: how strong the poison in a mobile is, `0` (Lesser) to `4` (Lethal).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PoisonedJson {
    level: u8,
}

/// `{"hunger": 14}`: how fed a mobile is, `0` (starving) to `20` (full).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HungerJson {
    hunger: u8,
}

/// `{"until_tick": 6000}`: the first tick the miasma dims it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MiasmaProtectionJson {
    until_tick: u64,
}

/// `{"wild_name": "a pack horse"}`: what a renamed pet was called before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WildNameJson {
    wild_name: String,
}

impl ComponentJson for WildNameJson {
    type Domain = WildName;

    fn from_domain(value: &WildName) -> Self {
        Self {
            wild_name: value.0.clone(),
        }
    }

    fn into_domain(self, _context: &str) -> Result<WildName, DbError> {
        Ok(WildName(self.wild_name))
    }
}

impl ComponentJson for PoisonedJson {
    type Domain = Poisoned;

    fn from_domain(value: &Poisoned) -> Self {
        Self { level: value.level }
    }

    fn into_domain(self, context: &str) -> Result<Poisoned, DbError> {
        if self.level > POISON_LEVEL_MAX {
            return Err(DbError::invalid(
                context,
                format_args!("poison level {} is above {POISON_LEVEL_MAX}", self.level),
            ));
        }
        Ok(Poisoned { level: self.level })
    }
}

impl ComponentJson for HungerJson {
    type Domain = Hunger;

    fn from_domain(value: &Hunger) -> Self {
        Self { hunger: value.0 }
    }

    fn into_domain(self, context: &str) -> Result<Hunger, DbError> {
        if self.hunger > HUNGER_MAX {
            return Err(DbError::invalid(
                context,
                format_args!("hunger {} is above {HUNGER_MAX}", self.hunger),
            ));
        }
        Ok(Hunger(self.hunger))
    }
}

impl ComponentJson for MiasmaProtectionJson {
    type Domain = MiasmaProtection;

    fn from_domain(value: &MiasmaProtection) -> Self {
        Self {
            until_tick: value.until_tick,
        }
    }

    fn into_domain(self, _context: &str) -> Result<MiasmaProtection, DbError> {
        Ok(MiasmaProtection {
            until_tick: self.until_tick,
        })
    }
}

/// `{}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BarrierJson {}

impl ComponentJson for BarrierJson {
    type Domain = Barrier;

    fn from_domain(_: &Barrier) -> Self {
        Self {}
    }

    fn into_domain(self, _context: &str) -> Result<Barrier, DbError> {
        Ok(Barrier)
    }
}

/// `{"at": [10, 20, 0], "graphic": 1701, "aside": [-1, 0]}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DoorJson {
    at: (u16, u16, i8),
    graphic: u16,
    aside: (i8, i8),
}

impl ComponentJson for DoorJson {
    type Domain = Door;

    fn from_domain(door: &Door) -> Self {
        Self {
            at: (door.at.x, door.at.y, door.at.z),
            graphic: door.graphic,
            aside: door.aside,
        }
    }

    fn into_domain(self, _context: &str) -> Result<Door, DbError> {
        let (x, y, z) = self.at;
        Ok(Door {
            at: Point3D::new(x, y, z),
            graphic: self.graphic,
            aside: self.aside,
        })
    }
}

/// One pinned document per component here.
#[cfg(test)]
pub(super) fn samples() -> Vec<(uo_ecsr::SnapshotComponent, &'static str)> {
    use uo_ecsr::SnapshotComponent;
    vec![
        (SnapshotComponent::Hunger(Hunger(14)), r#"{"hunger":14}"#),
        (
            SnapshotComponent::Poisoned(Poisoned { level: 3 }),
            r#"{"level":3}"#,
        ),
        (
            SnapshotComponent::MiasmaProtection(MiasmaProtection { until_tick: 6_000 }),
            r#"{"until_tick":6000}"#,
        ),
        (SnapshotComponent::Barrier(Barrier), "{}"),
        (
            SnapshotComponent::Door(Door {
                at: Point3D::new(10, 20, 0),
                graphic: 1701,
                aside: (-1, 0),
            }),
            r#"{"at":[10,20,0],"graphic":1701,"aside":[-1,0]}"#,
        ),
        (
            SnapshotComponent::WildName(WildName("a pack horse".to_string())),
            r#"{"wild_name":"a pack horse"}"#,
        ),
    ]
}
