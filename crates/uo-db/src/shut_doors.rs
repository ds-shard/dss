//! The doors of a kept world, packed (RFC-0040 §1). The city has thousands, and nearly all stand
//! shut and whole at any time: written out like any item they would be most of every copy that
//! `crate::history` keeps, one every few minutes for a week.
//!
//! ```json
//! {"prefab": "CityDoor", "facet": 0, "matter": [{"type": "MaterialState", "data": {"...": 0}}],
//!  "doors": [[1073741825, 10, 20, 0, 1701, -1, 0]]}
//! ```
//!
//! Each door is its serial, the tile it shuts, its graphic when shut and how far to the east and to
//! the south it stands when open. One that is open, or has anything of its own beyond what every
//! shut door has, is an entity like the others.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use uo_ecsr::{
    Barrier, Body, Door, MaterialState, Position, RelationKind, RelationTarget, SnapshotComponent,
    SnapshotEntity, SnapshotRelation, WorldSnapshot,
};
use uo_types::{Facet, Point3D, Serial};

use crate::error::DbError;
use crate::mapping::{decode_components, encode_components};

/// Shut doors of one type and in one state, on one facet.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShutDoorsJson {
    prefab: String,
    facet: u8,
    matter: serde_json::Value,
    doors: Vec<(u32, u16, u16, i8, u16, i8, i8)>,
}

/// The shut doors among the entities of `snapshot`, packed, and their serials: they and their
/// relations are not written again.
pub(crate) fn pack(
    snapshot: &WorldSnapshot,
) -> Result<(Vec<ShutDoorsJson>, BTreeSet<Serial>), DbError> {
    let mut lies: BTreeMap<Serial, Vec<&SnapshotRelation>> = BTreeMap::new();
    for entity in snapshot.entities.iter().filter(|it| parts(it).is_some()) {
        lies.insert(entity.serial, Vec::new());
    }
    for relation in &snapshot.relations {
        if let Some(own) = lies.get_mut(&relation.subject) {
            own.push(relation);
        }
    }
    let mut packed = BTreeSet::new();
    let mut groups: Vec<((&str, Facet, MaterialState), ShutDoorsJson)> = Vec::new();
    for entity in &snapshot.entities {
        let Some((prefab, door, matter)) = parts(entity) else {
            continue;
        };
        let Some(&[relation]) = lies.get(&entity.serial).map(Vec::as_slice) else {
            continue;
        };
        let &RelationTarget::Facet(facet) = &relation.target else {
            continue;
        };
        if relation.kind != RelationKind::InFacet || relation.data.is_some() {
            continue;
        }
        let kind = (prefab, facet, matter);
        let nth = match groups.iter().position(|(it, _)| *it == kind) {
            Some(nth) => nth,
            None => {
                let state = encode_components(&[SnapshotComponent::MaterialState(matter)], prefab)?;
                let group = ShutDoorsJson {
                    prefab: prefab.to_string(),
                    facet: facet.id(),
                    matter: serde_json::from_str(&state)?,
                    doors: Vec::new(),
                };
                groups.push((kind, group));
                groups.len() - 1
            }
        };
        let (at, (east, south)) = (door.at, door.aside);
        let leaf = (
            entity.serial.raw(),
            at.x,
            at.y,
            at.z,
            door.graphic,
            east,
            south,
        );
        groups[nth].1.doors.push(leaf);
        packed.insert(entity.serial);
    }
    Ok((groups.into_iter().map(|(_, group)| group).collect(), packed))
}

/// The type, the door and the state of `entity`, if it is a shut door and nothing more.
fn parts(entity: &SnapshotEntity) -> Option<(&str, Door, MaterialState)> {
    let [
        SnapshotComponent::Barrier(Barrier),
        SnapshotComponent::Body(body),
        SnapshotComponent::Door(door),
        SnapshotComponent::MaterialState(matter),
        SnapshotComponent::Position(place),
    ] = entity.components.as_slice()
    else {
        return None;
    };
    let shut = (place.0, body.0) == door.stands(false);
    let plain = entity.item && !entity.mobile;
    (shut && plain).then_some((entity.prefab.as_deref()?, *door, *matter))
}

/// Puts the doors of `groups` back among the `entities` and the `relations` of a world; `context`
/// names it in error messages.
pub(crate) fn unpack(
    groups: Vec<ShutDoorsJson>,
    entities: &mut Vec<SnapshotEntity>,
    relations: &mut Vec<SnapshotRelation>,
    context: &str,
) -> Result<(), DbError> {
    if groups.is_empty() {
        return Ok(());
    }
    for group in groups {
        let facet = Facet::from_id(group.facet).ok_or_else(|| {
            DbError::invalid(
                context,
                format_args!("doors on unknown facet {}", group.facet),
            )
        })?;
        let matter = decode_components(&group.matter.to_string(), context)?;
        for (serial, x, y, z, graphic, east, south) in group.doors {
            let serial = Serial::new(serial);
            let door = Door {
                at: Point3D::new(x, y, z),
                graphic,
                aside: (east, south),
            };
            let mut components = vec![
                SnapshotComponent::Barrier(Barrier),
                SnapshotComponent::Body(Body(graphic)),
                SnapshotComponent::Door(door),
            ];
            components.extend(matter.iter().cloned());
            components.push(SnapshotComponent::Position(Position(door.at)));
            entities.push(SnapshotEntity {
                serial,
                mobile: false,
                item: true,
                prefab: Some(group.prefab.clone()),
                components,
            });
            relations.push(SnapshotRelation {
                subject: serial,
                kind: RelationKind::InFacet,
                target: RelationTarget::Facet(facet),
                data: None,
            });
        }
    }
    entities.sort_unstable_by_key(|entity| entity.serial);
    relations.sort_by_cached_key(SnapshotRelation::sort_key);
    Ok(())
}
