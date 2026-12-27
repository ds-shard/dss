//! Component JSON of the Labyrinth (RFC-0033 §2–3): its cycles, portals, floor rules and each
//! explorer's entry.

use serde::{Deserialize, Serialize};
use uo_ecsr::{CycleEntry, FloorRule, LabyrinthCycle, PortalGate, PortalKind};
use uo_types::Point3D;

use super::{ComponentJson, PointJson, facet_from_name, facet_name};
use crate::error::DbError;

/// A [`PortalKind`] by name: `"Blue"`, `"Red"`, `"Descent"`, `"Ascent"`, `"Rift"` or `"RiftExit"`.
const fn portal_kind_name(kind: PortalKind) -> &'static str {
    match kind {
        PortalKind::Blue => "Blue",
        PortalKind::Red => "Red",
        PortalKind::Descent => "Descent",
        PortalKind::Ascent => "Ascent",
        PortalKind::Rift => "Rift",
        PortalKind::RiftExit => "RiftExit",
    }
}

/// The [`PortalKind`] named `name`, or an error naming `context`.
fn portal_kind_from_name(name: &str, context: &str) -> Result<PortalKind, DbError> {
    match name {
        "Blue" => Ok(PortalKind::Blue),
        "Red" => Ok(PortalKind::Red),
        "Descent" => Ok(PortalKind::Descent),
        "Ascent" => Ok(PortalKind::Ascent),
        "Rift" => Ok(PortalKind::Rift),
        "RiftExit" => Ok(PortalKind::RiftExit),
        other => Err(DbError::invalid(
            context,
            format_args!("unknown portal kind {other:?}"),
        )),
    }
}

/// Whether a field is left out, as in payloads written before it existed.
#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde calls it so")]
pub(crate) fn is_zero(value: &u64) -> bool {
    *value == 0
}

/// `{"cycle_id": 1, "start_tick": 0, "floor1_expulsion_tick": 144000, "floor1_seed": 7,
/// "fallen": [{"x": 300, "y": 960, "z": 0}], "active": true}`; without a seed the floor is as
/// the shard opened it, and without `fallen` nobody died there for good.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LabyrinthCycleJson {
    cycle_id: u64,
    start_tick: u64,
    floor1_expulsion_tick: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    floor1_seed: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fallen: Vec<PointJson>,
    active: bool,
}

/// `{"kind": "Blue", "opens_tick": 0, "closes_tick": 12000, "target_facet": "Trammel",
/// "random_arrival": true, "open": true}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PortalGateJson {
    kind: String,
    opens_tick: u64,
    closes_tick: u64,
    target_facet: String,
    random_arrival: bool,
    open: bool,
}

/// `{"floor_number": 1, "resets_on_cycle": true, "expulsion_tick": 144000}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FloorRuleJson {
    floor_number: u8,
    resets_on_cycle: bool,
    expulsion_tick: u64,
}

/// `{"cycle_id": 1, "portal": "Red", "entered_tick": 60000}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CycleEntryJson {
    cycle_id: u64,
    portal: String,
    entered_tick: u64,
}

impl ComponentJson for LabyrinthCycleJson {
    type Domain = LabyrinthCycle;

    fn from_domain(value: &LabyrinthCycle) -> Self {
        Self {
            cycle_id: value.cycle_id,
            start_tick: value.start_tick,
            floor1_expulsion_tick: value.floor1_expulsion_tick,
            floor1_seed: value.floor1_seed,
            fallen: value.fallen.iter().copied().map(PointJson::from).collect(),
            active: value.active,
        }
    }

    fn into_domain(self, context: &str) -> Result<LabyrinthCycle, DbError> {
        if self.floor1_expulsion_tick < self.start_tick {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "floor 1 closes at tick {} before the cycle opens at {}",
                    self.floor1_expulsion_tick, self.start_tick
                ),
            ));
        }
        Ok(LabyrinthCycle {
            cycle_id: self.cycle_id,
            start_tick: self.start_tick,
            floor1_expulsion_tick: self.floor1_expulsion_tick,
            floor1_seed: self.floor1_seed,
            fallen: self.fallen.into_iter().map(Point3D::from).collect(),
            active: self.active,
        })
    }
}

impl ComponentJson for PortalGateJson {
    type Domain = PortalGate;

    fn from_domain(value: &PortalGate) -> Self {
        Self {
            kind: portal_kind_name(value.kind).to_string(),
            opens_tick: value.opens_tick,
            closes_tick: value.closes_tick,
            target_facet: facet_name(value.target_facet).to_string(),
            random_arrival: value.random_arrival,
            open: value.open,
        }
    }

    fn into_domain(self, context: &str) -> Result<PortalGate, DbError> {
        if self.closes_tick < self.opens_tick {
            return Err(DbError::invalid(
                context,
                format_args!(
                    "portal closes at tick {} before it opens at {}",
                    self.closes_tick, self.opens_tick
                ),
            ));
        }
        let target_facet = facet_from_name(&self.target_facet).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("unknown target_facet {:?}", self.target_facet),
            )
        })?;
        Ok(PortalGate {
            kind: portal_kind_from_name(&self.kind, context)?,
            opens_tick: self.opens_tick,
            closes_tick: self.closes_tick,
            target_facet,
            random_arrival: self.random_arrival,
            open: self.open,
        })
    }
}

impl ComponentJson for FloorRuleJson {
    type Domain = FloorRule;

    fn from_domain(value: &FloorRule) -> Self {
        Self {
            floor_number: value.floor_number,
            resets_on_cycle: value.resets_on_cycle,
            expulsion_tick: value.expulsion_tick,
        }
    }

    fn into_domain(self, context: &str) -> Result<FloorRule, DbError> {
        if uo_ecsr::floor_facet(self.floor_number).is_none() {
            return Err(DbError::invalid(
                context,
                format_args!("the Labyrinth has no floor {}", self.floor_number),
            ));
        }
        Ok(FloorRule {
            floor_number: self.floor_number,
            resets_on_cycle: self.resets_on_cycle,
            expulsion_tick: self.expulsion_tick,
        })
    }
}

impl ComponentJson for CycleEntryJson {
    type Domain = CycleEntry;

    fn from_domain(value: &CycleEntry) -> Self {
        Self {
            cycle_id: value.cycle_id,
            portal: portal_kind_name(value.portal).to_string(),
            entered_tick: value.entered_tick,
        }
    }

    fn into_domain(self, context: &str) -> Result<CycleEntry, DbError> {
        Ok(CycleEntry {
            cycle_id: self.cycle_id,
            portal: portal_kind_from_name(&self.portal, context)?,
            entered_tick: self.entered_tick,
        })
    }
}

/// Pinned JSON of every Labyrinth component, for the mapping test.
#[cfg(test)]
pub(super) fn samples() -> Vec<(uo_ecsr::SnapshotComponent, &'static str)> {
    use uo_ecsr::SnapshotComponent;
    use uo_types::Facet;
    vec![
        (
            SnapshotComponent::LabyrinthCycle(LabyrinthCycle {
                cycle_id: 1,
                start_tick: 0,
                floor1_expulsion_tick: 144_000,
                floor1_seed: 0,
                fallen: Vec::new(),
                active: true,
            }),
            r#"{"cycle_id":1,"start_tick":0,"floor1_expulsion_tick":144000,"active":true}"#,
        ),
        (
            SnapshotComponent::LabyrinthCycle(LabyrinthCycle {
                cycle_id: 2,
                start_tick: 0,
                floor1_expulsion_tick: 144_000,
                floor1_seed: u64::MAX,
                fallen: vec![Point3D::new(300, 960, 0), Point3D::new(1024, 1700, -2)],
                active: true,
            }),
            concat!(
                r#"{"cycle_id":2,"start_tick":0,"floor1_expulsion_tick":144000,"#,
                r#""floor1_seed":18446744073709551615,"#,
                r#""fallen":[{"x":300,"y":960,"z":0},{"x":1024,"y":1700,"z":-2}],"active":true}"#
            ),
        ),
        (
            SnapshotComponent::PortalGate(PortalGate {
                kind: PortalKind::Red,
                opens_tick: 60_000,
                closes_tick: 72_000,
                target_facet: Facet::Trammel,
                random_arrival: true,
                open: false,
            }),
            concat!(
                r#"{"kind":"Red","opens_tick":60000,"closes_tick":72000,"#,
                r#""target_facet":"Trammel","random_arrival":true,"open":false}"#
            ),
        ),
        (
            SnapshotComponent::PortalGate(PortalGate {
                kind: PortalKind::RiftExit,
                opens_tick: 144_000,
                closes_tick: 144_000,
                target_facet: Facet::Trammel,
                random_arrival: false,
                open: false,
            }),
            concat!(
                r#"{"kind":"RiftExit","opens_tick":144000,"closes_tick":144000,"#,
                r#""target_facet":"Trammel","random_arrival":false,"open":false}"#
            ),
        ),
        (
            SnapshotComponent::FloorRule(FloorRule {
                floor_number: 1,
                resets_on_cycle: true,
                expulsion_tick: 144_000,
            }),
            r#"{"floor_number":1,"resets_on_cycle":true,"expulsion_tick":144000}"#,
        ),
        (
            SnapshotComponent::CycleEntry(CycleEntry {
                cycle_id: 1,
                portal: PortalKind::Blue,
                entered_tick: 10,
            }),
            r#"{"cycle_id":1,"portal":"Blue","entered_tick":10}"#,
        ),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn impossible_labyrinth_values_are_refused() {
        let context = "component of entity 0x80000001";
        let decode = |name, json| super::super::decode_component(name, json, context);
        let cycle = r#"{"cycle_id":1,"start_tick":10,"floor1_expulsion_tick":9,"active":true}"#;
        assert!(decode("LabyrinthCycle", cycle).is_err());
        let gate = r#"{"kind":"Green","opens_tick":0,"closes_tick":1,"target_facet":"Trammel","random_arrival":true,"open":true}"#;
        assert!(decode("PortalGate", gate).is_err());
        let gate = r#"{"kind":"Blue","opens_tick":2,"closes_tick":1,"target_facet":"Trammel","random_arrival":true,"open":true}"#;
        assert!(decode("PortalGate", gate).is_err());
        let floor = r#"{"floor_number":0,"resets_on_cycle":true,"expulsion_tick":1}"#;
        assert!(decode("FloorRule", floor).is_err());
    }
}
