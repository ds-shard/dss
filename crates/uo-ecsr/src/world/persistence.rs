//! Snapshots: the lossless `WorldSnapshot` a world saves to and loads from.

use super::*;
use crate::components::{
    AbsorbedEssence, AirtightDirty, BlueprintKey, BoundarySegment, CellAtmosphere, CycleEntry,
    Downed, Epitaph, EssenceDrop, EssenceProps, ExecuteCooldown, ExplorerProgress, FloorRule,
    FragmentStone, InnRest, LabyrinthCycle, Litter, MagicStone, MiasmaProtection, NarrowPassage,
    Opening, Permadead, PortalGate, Space, SpaceCell, SpeciesKills, StructureRoot, VerticalLink,
    WallPortal,
};
use crate::tales::{Holding, Tale};

impl EcsrWorld {
    /// Exports the whole world as a deterministic, lossless [`WorldSnapshot`].
    ///
    /// Only instance-owned components are written. What an instance shares through `IsA` stays
    /// on the prefab, so restoring re-links the instance instead of copying the template; what
    /// it copied when it spawned is its own and is written with it (RFC-0021).
    #[must_use]
    pub fn snapshot(&self) -> WorldSnapshot {
        let mut prefab_names: Vec<(&String, &Entity)> = self.prefabs.iter().collect();
        prefab_names.sort();
        let prefabs = prefab_names
            .into_iter()
            .map(|(name, &id)| PrefabSnapshot {
                name: name.clone(),
                components: owned_components(self.world.entity_from_id(id)),
            })
            .collect();

        let mut factions: Vec<String> = self.factions.keys().cloned().collect();
        factions.sort();

        let mut serials: Vec<Serial> = self.by_serial.keys().copied().collect();
        serials.sort();
        let mut entities = Vec::with_capacity(serials.len());
        let mut relations = Vec::new();
        for serial in serials {
            let Some(&id) = self.by_serial.get(&serial) else {
                continue;
            };
            let view = self.world.entity_from_id(id);
            let prefab = self.prefab_name_of(view);
            entities.push(SnapshotEntity {
                serial,
                mobile: view.has(MobileTag::id()),
                item: view.has(ItemTag::id()),
                prefab,
                components: owned_components(view),
            });
            for kind in TAG_RELATIONS {
                let mut index = 0;
                while let Some(target) = relation_target(view, kind, index) {
                    index += 1;
                    if let Some(target) = self.relation_target_of(target.id()) {
                        relations.push(SnapshotRelation {
                            subject: serial,
                            kind,
                            target,
                            data: None,
                        });
                    }
                }
            }
        }
        self.collect_pair_relations::<Opinion, _>(RelationKind::Opinion, &mut relations, |op| {
            RelationData::Opinion(op.score())
        });
        self.collect_pair_relations::<Owes, _>(RelationKind::Owes, &mut relations, |ow| {
            RelationData::Owes(ow.amount())
        });
        self.collect_pair_relations::<CollectiveMember, _>(
            RelationKind::CollectiveMember,
            &mut relations,
            |cm| RelationData::CollectiveMember(cm.0),
        );
        self.collect_pair_relations::<SpeciesKills, _>(
            RelationKind::SpeciesKills,
            &mut relations,
            |kills| RelationData::SpeciesKills(kills.0),
        );
        self.collect_pair_relations::<AbsorbedEssence, _>(
            RelationKind::AbsorbedEssence,
            &mut relations,
            |held| RelationData::AbsorbedEssence(*held),
        );
        self.collect_pair_relations::<KnownMurders, _>(
            RelationKind::KnownMurders,
            &mut relations,
            |known| RelationData::KnownMurders(known.0),
        );
        self.collect_pair_relations::<Holding, _>(RelationKind::Holds, &mut relations, |holding| {
            RelationData::Holds(*holding)
        });
        relations.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
        relations.dedup();

        WorldSnapshot {
            format_version: SNAPSHOT_FORMAT_VERSION,
            prefabs,
            factions,
            entities,
            relations,
            cursors: self.serials.cursors(),
        }
    }

    /// Rebuilds a world from a [`WorldSnapshot`] (the inverse of [`Self::snapshot`]).
    ///
    /// # Errors
    /// [`EcsrError::InvalidSnapshot`] for an unknown format version, duplicate or
    /// out-of-range serials, unknown prefabs, or relations to unknown entities.
    pub fn from_snapshot(snapshot: &WorldSnapshot) -> Result<Self, EcsrError> {
        let invalid = |what: String| EcsrError::InvalidSnapshot(what);
        if snapshot.format_version != SNAPSHOT_FORMAT_VERSION {
            return Err(invalid(format!(
                "format version {} (expected {SNAPSHOT_FORMAT_VERSION})",
                snapshot.format_version
            )));
        }
        let mut world = Self::new();
        // A saved prefab owns exactly what it owned when saved, so a seeded one that was
        // redefined does not get back what `new()` gave it.
        for prefab in &snapshot.prefabs {
            world.define_prefab_unrecorded(&prefab.name, &prefab.components);
        }
        for name in &snapshot.factions {
            world.ensure_faction(name);
        }

        let mut seen = BTreeSet::new();
        for entity in &snapshot.entities {
            let serial = entity.serial;
            let range_ok = (entity.mobile && !entity.item && serial.is_mobile())
                || (entity.item && !entity.mobile && serial.is_item())
                || (!entity.mobile && !entity.item && serial.is_social());
            if !range_ok {
                return Err(invalid(format!(
                    "{serial} has an inconsistent mobile/item/social kind"
                )));
            }
            if !seen.insert(serial) {
                return Err(invalid(format!("{serial} appears twice")));
            }
            let view = world.world.entity().set(SerialComponent(serial));
            if entity.mobile {
                view.add(MobileTag);
            } else if entity.item {
                view.add(ItemTag);
            }
            if let Some(prefab) = &entity.prefab {
                let &prefab_id = world
                    .prefabs
                    .get(prefab)
                    .ok_or_else(|| invalid(format!("{serial} uses unknown prefab {prefab}")))?;
                view.is_a(prefab_id);
            }
            apply_components(view, &entity.components);
            world.by_serial.insert(serial, view.id());
        }

        for relation in &snapshot.relations {
            validate_relation_data(relation.kind, relation.data).map_err(invalid)?;
            let subject = world
                .by_serial
                .get(&relation.subject)
                .copied()
                .ok_or_else(|| invalid(format!("relation from unknown {}", relation.subject)))?;
            let target = match &relation.target {
                RelationTarget::Entity(serial) => world
                    .by_serial
                    .get(serial)
                    .copied()
                    .ok_or_else(|| invalid(format!("relation to unknown {serial}")))?,
                RelationTarget::Facet(facet) => *world
                    .facets
                    .get(facet)
                    .ok_or_else(|| invalid(format!("unknown facet {facet:?}")))?,
                RelationTarget::Faction(name) => world.ensure_faction(name),
                RelationTarget::Prefab(name) => *world
                    .prefabs
                    .get(name)
                    .ok_or_else(|| invalid(format!("relation to unknown prefab {name}")))?,
            };
            add_relation_with_data(
                world.world.entity_from_id(subject),
                relation.kind,
                target,
                relation.data,
            );
        }

        world.serials = SerialAllocator::from_cursors(snapshot.cursors);
        Ok(world)
    }
}

/// Components the entity owns itself (not inherited through `IsA`), sorted by type name.
pub(super) fn owned_components(view: EntityView<'_>) -> Vec<SnapshotComponent> {
    let mut out = Vec::new();
    macro_rules! owned {
        ($ty:ident) => {
            if view.owns(<$ty>::id())
                && let Some(value) = view.try_get::<&$ty>(|c| c.clone())
            {
                out.push(SnapshotComponent::$ty(value));
            }
        };
    }
    owned!(Name);
    owned!(RuleKey);
    owned!(Position);
    owned!(Facing);
    owned!(Body);
    owned!(Hue);
    owned!(EquipSlot);
    owned!(Weight);
    owned!(Stats);
    owned!(Vitals);
    owned!(WarMode);
    owned!(LiftOrigin);
    owned!(PlayerCharacter);
    owned!(Creature);
    owned!(Amount);
    owned!(Collective);
    owned!(Crisis);
    owned!(Mind);
    owned!(ChronicleEntry);
    owned!(ClaimRecord);
    owned!(AuthoritySeal);
    owned!(MaterialProps);
    owned!(MaterialState);
    owned!(TerrainMark);
    owned!(MirrorSpirit);
    owned!(Dead);
    owned!(Murders);
    owned!(Hunger);
    owned!(PetOrder);
    owned!(WildName);
    owned!(StatLocks);
    owned!(Hidden);
    owned!(Poisoned);
    owned!(MiasmaProtection);
    // A tag: there is no value to read.
    if view.owns(Barrier::id()) {
        out.push(SnapshotComponent::Barrier(Barrier));
    }
    owned!(Door);
    owned!(ExplorerProgress);
    owned!(Downed);
    owned!(Permadead);
    owned!(Epitaph);
    owned!(ExecuteCooldown);
    owned!(InnRest);
    owned!(LabyrinthCycle);
    owned!(PortalGate);
    owned!(FloorRule);
    owned!(CycleEntry);
    owned!(EssenceProps);
    owned!(EssenceDrop);
    owned!(MagicStone);
    owned!(FragmentStone);
    owned!(Litter);
    owned!(BodyScale);
    owned!(NarrowPassage);
    owned!(Space);
    owned!(Opening);
    owned!(Tale);
    owned!(StructureRoot);
    owned!(BlueprintKey);
    owned!(SpaceCell);
    owned!(BoundarySegment);
    owned!(WallPortal);
    if view.owns(AirtightDirty::id()) {
        out.push(SnapshotComponent::AirtightDirty(AirtightDirty));
    }
    owned!(CellAtmosphere);
    owned!(VerticalLink);
    if view.owns(<Skills>::id())
        && let Some(value) = view.try_get::<&Skills>(Clone::clone)
    {
        out.push(SnapshotComponent::Skills(Box::new(value)));
    }
    out.sort_by_key(SnapshotComponent::type_name);
    out
}

pub(super) fn apply_components(view: EntityView<'_>, components: &[SnapshotComponent]) {
    for component in components {
        match component.clone() {
            SnapshotComponent::Name(c) => {
                view.set(c);
            }
            SnapshotComponent::RuleKey(c) => {
                view.set(c);
            }
            SnapshotComponent::Position(c) => {
                view.set(c);
            }
            SnapshotComponent::Facing(c) => {
                view.set(c);
            }
            SnapshotComponent::Body(c) => {
                view.set(c);
            }
            SnapshotComponent::Hue(c) => {
                view.set(c);
            }
            SnapshotComponent::EquipSlot(c) => {
                view.set(c);
            }
            SnapshotComponent::Weight(c) => {
                view.set(c);
            }
            SnapshotComponent::Stats(c) => {
                view.set(c);
            }
            SnapshotComponent::Vitals(c) => {
                view.set(c);
            }
            SnapshotComponent::WarMode(c) => {
                view.set(c);
            }
            SnapshotComponent::LiftOrigin(c) => {
                view.set(c);
            }
            SnapshotComponent::PlayerCharacter(c) => {
                view.set(c);
            }
            SnapshotComponent::Skills(c) => {
                view.set(*c);
            }
            SnapshotComponent::Creature(c) => {
                view.set(c);
            }
            SnapshotComponent::Amount(c) => {
                view.set(c);
            }
            SnapshotComponent::Collective(c) => {
                view.add(CollectiveTag).set(c);
            }
            SnapshotComponent::Crisis(c) => {
                view.add(CrisisTag).set(c);
            }
            SnapshotComponent::Mind(c) => {
                view.set(c);
            }
            SnapshotComponent::ChronicleEntry(c) => {
                view.set(c);
            }
            SnapshotComponent::ClaimRecord(c) => {
                view.set(c);
            }
            SnapshotComponent::AuthoritySeal(c) => {
                view.set(c);
            }
            SnapshotComponent::MaterialProps(c) => {
                view.set(c);
            }
            SnapshotComponent::MaterialState(c) => {
                view.set(c);
            }
            SnapshotComponent::TerrainMark(c) => {
                view.set(c);
            }
            SnapshotComponent::MirrorSpirit(c) => {
                view.set(c);
            }
            SnapshotComponent::StatLocks(c) => {
                view.set(c);
            }
            SnapshotComponent::Dead(c) => {
                view.set(c);
            }
            SnapshotComponent::Murders(c) => {
                view.set(c);
            }
            SnapshotComponent::Hunger(c) => {
                view.set(c);
            }
            SnapshotComponent::PetOrder(c) => {
                view.set(c);
            }
            SnapshotComponent::WildName(c) => {
                view.set(c);
            }
            SnapshotComponent::Hidden(c) => {
                view.set(c);
            }
            SnapshotComponent::Poisoned(c) => {
                view.set(c);
            }
            SnapshotComponent::MiasmaProtection(c) => {
                view.set(c);
            }
            SnapshotComponent::Barrier(Barrier) => {
                view.add(Barrier::id());
            }
            SnapshotComponent::Door(c) => {
                view.set(c);
            }
            SnapshotComponent::ExplorerProgress(c) => {
                view.set(c);
            }
            SnapshotComponent::Downed(c) => {
                view.set(c);
            }
            SnapshotComponent::Permadead(c) => {
                view.set(c);
            }
            SnapshotComponent::Epitaph(c) => {
                view.set(c);
            }
            SnapshotComponent::Tale(c) => {
                view.set(c);
            }
            SnapshotComponent::StructureRoot(c) => {
                view.set(c);
            }
            SnapshotComponent::BlueprintKey(c) => {
                view.set(c);
            }
            SnapshotComponent::SpaceCell(c) => {
                view.set(c);
            }
            SnapshotComponent::BoundarySegment(c) => {
                view.set(c);
            }
            SnapshotComponent::WallPortal(c) => {
                view.set(c);
            }
            SnapshotComponent::AirtightDirty(AirtightDirty) => {
                view.add(AirtightDirty::id());
            }
            SnapshotComponent::CellAtmosphere(c) => {
                view.set(c);
            }
            SnapshotComponent::VerticalLink(c) => {
                view.set(c);
            }
            SnapshotComponent::ExecuteCooldown(c) => {
                view.set(c);
            }
            SnapshotComponent::InnRest(c) => {
                view.set(c);
            }
            SnapshotComponent::LabyrinthCycle(c) => {
                view.set(c);
            }
            SnapshotComponent::PortalGate(c) => {
                view.set(c);
            }
            SnapshotComponent::FloorRule(c) => {
                view.set(c);
            }
            SnapshotComponent::CycleEntry(c) => {
                view.set(c);
            }
            SnapshotComponent::EssenceProps(c) => {
                view.set(c);
            }
            SnapshotComponent::EssenceDrop(c) => {
                view.set(c);
            }
            SnapshotComponent::MagicStone(c) => {
                view.set(c);
            }
            SnapshotComponent::FragmentStone(c) => {
                view.set(c);
            }
            SnapshotComponent::Litter(c) => {
                view.set(c);
            }
            SnapshotComponent::BodyScale(c) => {
                view.set(c);
            }
            SnapshotComponent::NarrowPassage(c) => {
                view.set(c);
            }
            SnapshotComponent::Space(c) => {
                view.set(c);
            }
            SnapshotComponent::Opening(c) => {
                view.set(c);
            }
        };
    }
}
