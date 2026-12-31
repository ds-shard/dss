//! Entity plumbing every domain builds on: lookups, spawning and despawning entities,
//! components and `(Relationship, Target)` pairs, and the spatial grid's sync.

use super::*;
use crate::components::{
    AbsorbedEssence, AirtightDirty, BlueprintKey, BoundarySegment, BoundedBy, CellAtmosphere,
    ConnectedVia, Connects, CycleEntry, Downed, Epitaph, EssenceDrop, EssenceProps,
    ExecuteCooldown, ExplorerProgress, FirstKill, FloorRule, FragmentStone, HostedIn, InnRest,
    LabyrinthCycle, Litter, MagicStone, MiasmaProtection, NarrowPassage, Opening, PartOfStructure,
    Permadead, PortalGate, Space, SpaceCell, SpeciesKills, StructureRoot, Supports, VerticalLink,
    WallPortal,
};
use crate::tales::{About, Against, Holding, Tale};

pub(super) const TAG_RELATIONS: [RelationKind; 26] = [
    RelationKind::InFacet,
    RelationKind::ContainedIn,
    RelationKind::EquippedBy,
    RelationKind::HostileTo,
    RelationKind::AlliedWith,
    RelationKind::MemberOf,
    RelationKind::HeldBy,
    RelationKind::Targeting,
    RelationKind::Knows,
    RelationKind::TradesWith,
    RelationKind::BackedBy,
    RelationKind::IssuedBy,
    RelationKind::EntangledWith,
    RelationKind::ControlledBy,
    RelationKind::RiddenBy,
    RelationKind::StabledBy,
    RelationKind::GrappledBy,
    RelationKind::FirstKill,
    RelationKind::ConnectedVia,
    RelationKind::About,
    RelationKind::Against,
    RelationKind::PartOfStructure,
    RelationKind::BoundedBy,
    RelationKind::HostedIn,
    RelationKind::Connects,
    RelationKind::Supports,
];

impl EcsrWorld {
    pub(super) fn read_pair_data<T>(&self, subject_id: Entity, target_id: Entity) -> Option<T>
    where
        T: ComponentId<UnderlyingType = T> + ComponentType<Struct> + DataComponent + Clone,
    {
        let q = self
            .world
            .query::<()>()
            .with((T::entity_id(&self.world), target_id))
            .set_src(subject_id)
            .build();
        let mut found = None;
        q.run(|mut it| {
            while it.next() {
                found = Some((*it.field_at::<T>(0, 0usize)).clone());
            }
        });
        found
    }

    /// The name of the prefab `view` is an instance of, if any.
    pub(super) fn prefab_name_of(&self, view: EntityView<'_>) -> Option<String> {
        let prefab = view.target(flecs::IsA::id(), 0)?;
        self.prefabs
            .iter()
            .find_map(|(name, &pid)| (pid == prefab.id()).then(|| name.clone()))
    }

    pub(super) fn require_mobile(&self, serial: Serial) -> Result<Entity, EcsrError> {
        let id = self.lookup_id(serial)?;
        if self.world.entity_from_id(id).has(MobileTag::id()) {
            Ok(id)
        } else {
            Err(EcsrError::NotAMobile(serial))
        }
    }

    pub(super) fn require_item(&self, serial: Serial) -> Result<Entity, EcsrError> {
        let id = self.lookup_id(serial)?;
        if self.world.entity_from_id(id).has(ItemTag::id()) {
            Ok(id)
        } else {
            Err(EcsrError::NotAnItem(serial))
        }
    }

    pub(super) fn require_holding(&self, mobile: Serial, item: Serial) -> Result<(), EcsrError> {
        self.require_mobile(mobile)?;
        self.require_item(item)?;
        if self.held_item(mobile) == Some(item) {
            Ok(())
        } else {
            Err(EcsrError::NotHolding { mobile, item })
        }
    }

    pub(crate) fn facet_entity(&self, facet: Facet, pos: Point3D) -> Result<Entity, EcsrError> {
        let (width, height) = facet.dimensions();
        if pos.x >= width || pos.y >= height {
            return Err(EcsrError::OutOfFacet {
                facet,
                x: pos.x,
                y: pos.y,
            });
        }
        self.facets
            .get(&facet)
            .copied()
            .ok_or(EcsrError::UnknownSerial(Serial::ZERO))
    }

    /// Removes every placement of an item: container, equipment, cursor, ground, and the time it
    /// had left there.
    pub(super) fn detach(&mut self, item: Serial, item_id: Entity) {
        for kind in [
            RelationKind::ContainedIn,
            RelationKind::EquippedBy,
            RelationKind::HeldBy,
            RelationKind::InFacet,
        ] {
            self.unrelate_all(item, item_id, kind);
        }
        for kind in [
            ComponentKind::EquipSlot,
            ComponentKind::LiftOrigin,
            ComponentKind::Litter,
            ComponentKind::Position,
        ] {
            self.remove_component(item, item_id, kind);
        }
    }

    // --- Fact-emitting primitives: every world mutation goes through these (RFC-0008). ---

    pub(super) fn record(&mut self, fact: Fact) {
        if let Some(facts) = &mut self.facts {
            facts.push(fact);
        }
    }

    /// Creates a serialised entity with its marker tag and `IsA` link, and indexes it.
    /// An unknown `prefab` is ignored, as the public spawners always did.
    pub(crate) fn spawn_entity(
        &mut self,
        serial: Serial,
        mobile: bool,
        prefab: Option<&str>,
    ) -> Entity {
        let view = self.world.entity().set(SerialComponent(serial));
        if mobile {
            view.add(MobileTag);
        } else {
            view.add(ItemTag);
        }
        let prefab = prefab.and_then(|name| {
            self.prefabs
                .get_key_value(name)
                .map(|(name, &id)| (name.clone(), id))
        });
        if let Some((_, prefab_id)) = &prefab {
            view.is_a(*prefab_id);
        }
        let id = view.id();
        self.by_serial.insert(serial, id);
        self.record(Fact::Spawn {
            serial,
            mobile,
            prefab: prefab.map(|(name, _)| name),
        });
        id
    }

    /// Creates a serialised non-wire social entity (collective or crisis) and indexes it.
    pub(super) fn spawn_social_entity(&mut self, serial: Serial, prefab: Option<&str>) -> Entity {
        let view = self.world.entity().set(SerialComponent(serial));
        let prefab = prefab.and_then(|name| {
            self.prefabs
                .get_key_value(name)
                .map(|(name, &id)| (name.clone(), id))
        });
        if let Some((_, prefab_id)) = &prefab {
            view.is_a(*prefab_id);
        }
        let id = view.id();
        self.by_serial.insert(serial, id);
        self.record(Fact::SpawnSocial {
            serial,
            prefab: prefab.map(|(name, _)| name),
        });
        id
    }

    /// Destroys an entity and unindexes it, emitting nothing (callers record the despawn).
    pub(super) fn despawn_entity(&mut self, serial: Serial) -> Result<(), EcsrError> {
        let id = self
            .by_serial
            .remove(&serial)
            .ok_or(EcsrError::UnknownSerial(serial))?;
        self.world.entity_from_id(id).destruct();
        // The observers saw every component go while the entity was still readable, so they
        // cannot tell a despawn from a removal: drop the entry here (RFC-0033 §4.2).
        self.grid.update(|grid| {
            grid.remove(serial);
            grid.bar(serial, None);
        });
        self.structure_index.remove_entity(serial);
        Ok(())
    }

    pub(crate) fn set_component(
        &mut self,
        serial: Serial,
        id: Entity,
        component: SnapshotComponent,
    ) {
        apply_components(
            self.world.entity_from_id(id),
            core::slice::from_ref(&component),
        );
        self.record(Fact::SetComponent { serial, component });
    }

    /// Removes an instance-owned component; a component the entity does not own is left alone
    /// and emits nothing.
    pub(super) fn remove_component(&mut self, serial: Serial, id: Entity, kind: ComponentKind) {
        if remove_owned_component(self.world.entity_from_id(id), kind) {
            self.record(Fact::RemoveComponent { serial, kind });
        }
    }

    /// Adds `(kind, target)` to the entity (without payload).
    pub(crate) fn relate(
        &mut self,
        serial: Serial,
        id: Entity,
        kind: RelationKind,
        target: Entity,
    ) {
        self.relate_with_data(serial, id, kind, target, None);
    }

    /// Adds `(kind, target)` with optional `data` payload to the entity.
    pub(super) fn relate_with_data(
        &mut self,
        serial: Serial,
        id: Entity,
        kind: RelationKind,
        target: Entity,
        data: Option<RelationData>,
    ) {
        add_relation_with_data(self.world.entity_from_id(id), kind, target, data);
        if self.facts.is_some() {
            if let Some(target) = self.relation_target_of(target) {
                self.record(Fact::AddRelation(SnapshotRelation {
                    subject: serial,
                    kind,
                    target,
                    data,
                }));
            } else {
                debug_assert!(false, "relation target of {serial} has no persistent id");
            }
        }
    }

    /// Removes `(kind, target)` from `id` and records [`Fact::RemoveRelation`] if present.
    pub(super) fn unrelate_pair(
        &mut self,
        serial: Serial,
        id: Entity,
        kind: RelationKind,
        target: Entity,
    ) {
        let view = self.world.entity_from_id(id);
        let mut present = false;
        let mut index = 0;
        while let Some(t) = relation_target(view, kind, index) {
            if t.id() == target {
                present = true;
                break;
            }
            index += 1;
        }
        if !present {
            return;
        }
        remove_relation(view, kind, target);
        if self.facts.is_some() {
            if let Some(target) = self.relation_target_of(target) {
                self.record(Fact::RemoveRelation(SnapshotRelation {
                    subject: serial,
                    kind,
                    target,
                    data: None,
                }));
            } else {
                debug_assert!(false, "relation target of {serial} has no persistent id");
            }
        }
    }

    /// Removes every `(kind, _)` pair of the entity, one fact per removed pair.
    pub(super) fn unrelate_all(&mut self, serial: Serial, id: Entity, kind: RelationKind) {
        let view = self.world.entity_from_id(id);
        let mut targets = Vec::new();
        while let Some(target) =
            relation_target(view, kind, i32::try_from(targets.len()).unwrap_or(i32::MAX))
        {
            targets.push(target.id());
        }
        for target in targets {
            remove_relation(self.world.entity_from_id(id), kind, target);
            if self.facts.is_some()
                && let Some(target) = self.relation_target_of(target)
            {
                self.record(Fact::RemoveRelation(SnapshotRelation {
                    subject: serial,
                    kind,
                    target,
                    data: None,
                }));
            }
        }
    }

    pub(super) fn collect_pair_relations<T, F>(
        &self,
        kind: RelationKind,
        out: &mut Vec<SnapshotRelation>,
        extract: F,
    ) where
        T: ComponentId + ComponentType<Struct> + DataComponent,
        F: Fn(&T::UnderlyingType) -> RelationData,
    {
        let q = self
            .world
            .query::<&SerialComponent>()
            .with((T::entity_id(&self.world), flecs::Wildcard::ID))
            .build();
        q.run(|mut it| {
            while it.next() {
                let target_id = it.pair(1).second_id().id();
                let Some(target_rel) = self.relation_target_of(target_id) else {
                    continue;
                };
                let serials = it.field::<SerialComponent>(0);
                for row in it.iter() {
                    let val = it.field_at::<T>(1, row);
                    out.push(SnapshotRelation {
                        subject: serials[row].0,
                        kind,
                        target: target_rel.clone(),
                        data: Some(extract(&*val)),
                    });
                }
            }
        });
    }

    /// The live entity a persistent relation target names (creating a missing faction).
    pub(super) fn resolve_target(&mut self, target: &RelationTarget) -> Result<Entity, EcsrError> {
        match target {
            RelationTarget::Entity(serial) => self.lookup_id(*serial),
            RelationTarget::Facet(facet) => self
                .facets
                .get(facet)
                .copied()
                .ok_or_else(|| EcsrError::InvalidFact(format!("unknown facet {facet:?}"))),
            RelationTarget::Faction(name) => Ok(self.ensure_faction(name)),
            RelationTarget::Prefab(name) => self
                .prefabs
                .get(name)
                .copied()
                .ok_or_else(|| EcsrError::InvalidFact(format!("unknown prefab {name}"))),
        }
    }

    pub(crate) fn serial_of(&self, id: Entity) -> Option<Serial> {
        self.world
            .entity_from_id(id)
            .try_get::<&SerialComponent>(|s| s.0)
    }

    pub(super) fn relation_target_of(&self, id: Entity) -> Option<RelationTarget> {
        if let Some(facet) = self
            .facets
            .iter()
            .find_map(|(&facet, &fid)| (fid == id).then_some(facet))
        {
            return Some(RelationTarget::Facet(facet));
        }
        if let Some(name) = self
            .factions
            .iter()
            .find_map(|(name, &fid)| (fid == id).then(|| name.clone()))
        {
            return Some(RelationTarget::Faction(name));
        }
        if let Some(name) = self
            .prefabs
            .iter()
            .find_map(|(name, &pid)| (pid == id).then(|| name.clone()))
        {
            return Some(RelationTarget::Prefab(name));
        }
        self.serial_of(id).map(RelationTarget::Entity)
    }

    pub(crate) fn lookup_id(&self, serial: Serial) -> Result<Entity, EcsrError> {
        self.by_serial
            .get(&serial)
            .copied()
            .ok_or(EcsrError::UnknownSerial(serial))
    }

    pub(crate) fn facet_of_entity(&self, id: Entity) -> Option<Facet> {
        let view = self.world.entity_from_id(id);
        let target = view.target(InFacet::id(), 0)?;
        self.facets
            .iter()
            .find_map(|(&facet, &fid)| (fid == target.id()).then_some(facet))
    }
}

pub(super) fn validate_relation_data(
    kind: RelationKind,
    data: Option<RelationData>,
) -> Result<(), String> {
    match (kind, data) {
        (RelationKind::Opinion, Some(RelationData::Opinion(score))) => {
            if (OPINION_MIN..=OPINION_MAX).contains(&score) {
                Ok(())
            } else {
                Err(format!(
                    "Opinion score {score} outside {OPINION_MIN}..={OPINION_MAX}"
                ))
            }
        }
        (RelationKind::Owes, Some(RelationData::Owes(_)))
        | (RelationKind::CollectiveMember, Some(RelationData::CollectiveMember(_)))
        | (RelationKind::SpeciesKills, Some(RelationData::SpeciesKills(_)))
        | (RelationKind::AbsorbedEssence, Some(RelationData::AbsorbedEssence(_)))
        | (RelationKind::KnownMurders, Some(RelationData::KnownMurders(_)))
        | (RelationKind::Holds, Some(RelationData::Holds(_))) => Ok(()),
        (k, Some(d)) if k.has_data() => Err(format!(
            "relation {} expected its own payload, got {:?}",
            k.as_str(),
            d.kind().as_str()
        )),
        (k, None) if k.has_data() => Err(format!("relation {} requires a payload", k.as_str())),
        (k, Some(_)) => Err(format!(
            "tag relation {} cannot carry a payload",
            k.as_str()
        )),
        (_, None) => Ok(()),
    }
}

pub(super) fn relation_target(
    view: EntityView<'_>,
    kind: RelationKind,
    index: i32,
) -> Option<EntityView<'_>> {
    match kind {
        RelationKind::InFacet => view.target(InFacet::id(), index),
        RelationKind::ContainedIn => view.target(ContainedIn::id(), index),
        RelationKind::EquippedBy => view.target(EquippedBy::id(), index),
        RelationKind::HostileTo => view.target(HostileTo::id(), index),
        RelationKind::AlliedWith => view.target(AlliedWith::id(), index),
        RelationKind::MemberOf => view.target(MemberOf::id(), index),
        RelationKind::HeldBy => view.target(HeldBy::id(), index),
        RelationKind::Targeting => view.target(Targeting::id(), index),
        RelationKind::Knows => view.target(Knows::id(), index),
        RelationKind::Opinion => view.target(Opinion::id(), index),
        RelationKind::Owes => view.target(Owes::id(), index),
        RelationKind::TradesWith => view.target(TradesWith::id(), index),
        RelationKind::CollectiveMember => view.target(CollectiveMember::id(), index),
        RelationKind::BackedBy => view.target(BackedBy::id(), index),
        RelationKind::IssuedBy => view.target(IssuedBy::id(), index),
        RelationKind::EntangledWith => view.target(EntangledWith::id(), index),
        RelationKind::ControlledBy => view.target(ControlledBy::id(), index),
        RelationKind::RiddenBy => view.target(RiddenBy::id(), index),
        RelationKind::StabledBy => view.target(StabledBy::id(), index),
        RelationKind::GrappledBy => view.target(GrappledBy::id(), index),
        RelationKind::FirstKill => view.target(FirstKill::id(), index),
        RelationKind::SpeciesKills => view.target(SpeciesKills::id(), index),
        RelationKind::AbsorbedEssence => view.target(AbsorbedEssence::id(), index),
        RelationKind::KnownMurders => view.target(KnownMurders::id(), index),
        RelationKind::ConnectedVia => view.target(ConnectedVia::id(), index),
        RelationKind::About => view.target(About::id(), index),
        RelationKind::Against => view.target(Against::id(), index),
        RelationKind::Holds => view.target(Holding::id(), index),
        RelationKind::PartOfStructure => view.target(PartOfStructure::id(), index),
        RelationKind::BoundedBy => view.target(BoundedBy::id(), index),
        RelationKind::HostedIn => view.target(HostedIn::id(), index),
        RelationKind::Connects => view.target(Connects::id(), index),
        RelationKind::Supports => view.target(Supports::id(), index),
    }
}

pub(super) fn has_relation(view: EntityView<'_>, kind: RelationKind, target: Entity) -> bool {
    match kind {
        RelationKind::InFacet => view.has((InFacet::id(), target)),
        RelationKind::ContainedIn => view.has((ContainedIn::id(), target)),
        RelationKind::EquippedBy => view.has((EquippedBy::id(), target)),
        RelationKind::HostileTo => view.has((HostileTo::id(), target)),
        RelationKind::AlliedWith => view.has((AlliedWith::id(), target)),
        RelationKind::MemberOf => view.has((MemberOf::id(), target)),
        RelationKind::HeldBy => view.has((HeldBy::id(), target)),
        RelationKind::Targeting => view.has((Targeting::id(), target)),
        RelationKind::Knows => view.has((Knows::id(), target)),
        RelationKind::Opinion => view.has((Opinion::id(), target)),
        RelationKind::Owes => view.has((Owes::id(), target)),
        RelationKind::TradesWith => view.has((TradesWith::id(), target)),
        RelationKind::CollectiveMember => view.has((CollectiveMember::id(), target)),
        RelationKind::BackedBy => view.has((BackedBy::id(), target)),
        RelationKind::IssuedBy => view.has((IssuedBy::id(), target)),
        RelationKind::EntangledWith => view.has((EntangledWith::id(), target)),
        RelationKind::ControlledBy => view.has((ControlledBy::id(), target)),
        RelationKind::RiddenBy => view.has((RiddenBy::id(), target)),
        RelationKind::StabledBy => view.has((StabledBy::id(), target)),
        RelationKind::GrappledBy => view.has((GrappledBy::id(), target)),
        RelationKind::FirstKill => view.has((FirstKill::id(), target)),
        RelationKind::SpeciesKills => view.has((SpeciesKills::id(), target)),
        RelationKind::AbsorbedEssence => view.has((AbsorbedEssence::id(), target)),
        RelationKind::KnownMurders => view.has((KnownMurders::id(), target)),
        RelationKind::ConnectedVia => view.has((ConnectedVia::id(), target)),
        RelationKind::About => view.has((About::id(), target)),
        RelationKind::Against => view.has((Against::id(), target)),
        RelationKind::Holds => view.has((Holding::id(), target)),
        RelationKind::PartOfStructure => view.has((PartOfStructure::id(), target)),
        RelationKind::BoundedBy => view.has((BoundedBy::id(), target)),
        RelationKind::HostedIn => view.has((HostedIn::id(), target)),
        RelationKind::Connects => view.has((Connects::id(), target)),
        RelationKind::Supports => view.has((Supports::id(), target)),
    }
}

pub(super) fn remove_relation(view: EntityView<'_>, kind: RelationKind, target: Entity) {
    match kind {
        RelationKind::InFacet => view.remove((InFacet::id(), target)),
        RelationKind::ContainedIn => view.remove((ContainedIn::id(), target)),
        RelationKind::EquippedBy => view.remove((EquippedBy::id(), target)),
        RelationKind::HostileTo => view.remove((HostileTo::id(), target)),
        RelationKind::AlliedWith => view.remove((AlliedWith::id(), target)),
        RelationKind::MemberOf => view.remove((MemberOf::id(), target)),
        RelationKind::HeldBy => view.remove((HeldBy::id(), target)),
        RelationKind::Targeting => view.remove((Targeting::id(), target)),
        RelationKind::Knows => view.remove((Knows::id(), target)),
        RelationKind::Opinion => view.remove((Opinion::id(), target)),
        RelationKind::Owes => view.remove((Owes::id(), target)),
        RelationKind::TradesWith => view.remove((TradesWith::id(), target)),
        RelationKind::CollectiveMember => view.remove((CollectiveMember::id(), target)),
        RelationKind::BackedBy => view.remove((BackedBy::id(), target)),
        RelationKind::IssuedBy => view.remove((IssuedBy::id(), target)),
        RelationKind::EntangledWith => view.remove((EntangledWith::id(), target)),
        RelationKind::ControlledBy => view.remove((ControlledBy::id(), target)),
        RelationKind::RiddenBy => view.remove((RiddenBy::id(), target)),
        RelationKind::StabledBy => view.remove((StabledBy::id(), target)),
        RelationKind::GrappledBy => view.remove((GrappledBy::id(), target)),
        RelationKind::FirstKill => view.remove((FirstKill::id(), target)),
        RelationKind::SpeciesKills => view.remove((SpeciesKills::id(), target)),
        RelationKind::AbsorbedEssence => view.remove((AbsorbedEssence::id(), target)),
        RelationKind::KnownMurders => view.remove((KnownMurders::id(), target)),
        RelationKind::ConnectedVia => view.remove((ConnectedVia::id(), target)),
        RelationKind::About => view.remove((About::id(), target)),
        RelationKind::Against => view.remove((Against::id(), target)),
        RelationKind::Holds => view.remove((Holding::id(), target)),
        RelationKind::PartOfStructure => view.remove((PartOfStructure::id(), target)),
        RelationKind::BoundedBy => view.remove((BoundedBy::id(), target)),
        RelationKind::HostedIn => view.remove((HostedIn::id(), target)),
        RelationKind::Connects => view.remove((Connects::id(), target)),
        RelationKind::Supports => view.remove((Supports::id(), target)),
    };
}

/// Removes `kind` if the entity owns it; returns whether it did.
pub(super) fn remove_owned_component(view: EntityView<'_>, kind: ComponentKind) -> bool {
    macro_rules! remove_owned {
        ($ty:ident) => {{
            let owned = view.owns(<$ty>::id());
            if owned {
                view.remove(<$ty>::id());
            }
            owned
        }};
    }
    match kind {
        ComponentKind::Name => remove_owned!(Name),
        ComponentKind::RuleKey => remove_owned!(RuleKey),
        ComponentKind::Position => remove_owned!(Position),
        ComponentKind::Facing => remove_owned!(Facing),
        ComponentKind::Body => remove_owned!(Body),
        ComponentKind::Hue => remove_owned!(Hue),
        ComponentKind::EquipSlot => remove_owned!(EquipSlot),
        ComponentKind::Weight => remove_owned!(Weight),
        ComponentKind::Stats => remove_owned!(Stats),
        ComponentKind::Vitals => remove_owned!(Vitals),
        ComponentKind::WarMode => remove_owned!(WarMode),
        ComponentKind::LiftOrigin => remove_owned!(LiftOrigin),
        ComponentKind::PlayerCharacter => remove_owned!(PlayerCharacter),
        ComponentKind::Skills => remove_owned!(Skills),
        ComponentKind::Creature => remove_owned!(Creature),
        ComponentKind::Amount => remove_owned!(Amount),
        ComponentKind::Collective => {
            let removed = remove_owned!(Collective);
            if removed {
                view.remove(CollectiveTag::id());
            }
            removed
        }
        ComponentKind::Crisis => {
            let removed = remove_owned!(Crisis);
            if removed {
                view.remove(CrisisTag::id());
            }
            removed
        }
        ComponentKind::Mind => remove_owned!(Mind),
        ComponentKind::ChronicleEntry => remove_owned!(ChronicleEntry),
        ComponentKind::ClaimRecord => remove_owned!(ClaimRecord),
        ComponentKind::AuthoritySeal => remove_owned!(AuthoritySeal),
        ComponentKind::MaterialProps => remove_owned!(MaterialProps),
        ComponentKind::MaterialState => remove_owned!(MaterialState),
        ComponentKind::TerrainMark => remove_owned!(TerrainMark),
        ComponentKind::MirrorSpirit => remove_owned!(MirrorSpirit),
        ComponentKind::Dead => remove_owned!(Dead),
        ComponentKind::Murders => remove_owned!(Murders),
        ComponentKind::Hunger => remove_owned!(Hunger),
        ComponentKind::PetOrder => remove_owned!(PetOrder),
        ComponentKind::WildName => remove_owned!(WildName),
        ComponentKind::StatLocks => remove_owned!(StatLocks),
        ComponentKind::Hidden => remove_owned!(Hidden),
        ComponentKind::Poisoned => remove_owned!(Poisoned),
        ComponentKind::MiasmaProtection => remove_owned!(MiasmaProtection),
        ComponentKind::Barrier => remove_owned!(Barrier),
        ComponentKind::Door => remove_owned!(Door),
        ComponentKind::ExplorerProgress => remove_owned!(ExplorerProgress),
        ComponentKind::Downed => remove_owned!(Downed),
        ComponentKind::Permadead => remove_owned!(Permadead),
        ComponentKind::Epitaph => remove_owned!(Epitaph),
        ComponentKind::ExecuteCooldown => remove_owned!(ExecuteCooldown),
        ComponentKind::InnRest => remove_owned!(InnRest),
        ComponentKind::LabyrinthCycle => remove_owned!(LabyrinthCycle),
        ComponentKind::PortalGate => remove_owned!(PortalGate),
        ComponentKind::FloorRule => remove_owned!(FloorRule),
        ComponentKind::CycleEntry => remove_owned!(CycleEntry),
        ComponentKind::EssenceProps => remove_owned!(EssenceProps),
        ComponentKind::EssenceDrop => remove_owned!(EssenceDrop),
        ComponentKind::MagicStone => remove_owned!(MagicStone),
        ComponentKind::FragmentStone => remove_owned!(FragmentStone),
        ComponentKind::Litter => remove_owned!(Litter),
        ComponentKind::BodyScale => remove_owned!(BodyScale),
        ComponentKind::NarrowPassage => remove_owned!(NarrowPassage),
        ComponentKind::Space => remove_owned!(Space),
        ComponentKind::Opening => remove_owned!(Opening),
        ComponentKind::Tale => remove_owned!(Tale),
        ComponentKind::StructureRoot => remove_owned!(StructureRoot),
        ComponentKind::BlueprintKey => remove_owned!(BlueprintKey),
        ComponentKind::SpaceCell => remove_owned!(SpaceCell),
        ComponentKind::BoundarySegment => remove_owned!(BoundarySegment),
        ComponentKind::WallPortal => remove_owned!(WallPortal),
        ComponentKind::AirtightDirty => remove_owned!(AirtightDirty),
        ComponentKind::CellAtmosphere => remove_owned!(CellAtmosphere),
        ComponentKind::VerticalLink => remove_owned!(VerticalLink),
    }
}

pub(super) fn add_relation_with_data(
    view: EntityView<'_>,
    kind: RelationKind,
    target: Entity,
    data: Option<RelationData>,
) {
    match (kind, data) {
        (RelationKind::InFacet, _) => {
            view.add((InFacet::id(), target));
        }
        (RelationKind::ContainedIn, _) => {
            view.add((ContainedIn::id(), target));
        }
        (RelationKind::EquippedBy, _) => {
            view.add((EquippedBy::id(), target));
        }
        (RelationKind::HostileTo, _) => {
            view.add((HostileTo::id(), target));
        }
        (RelationKind::AlliedWith, _) => {
            view.add((AlliedWith::id(), target));
        }
        (RelationKind::MemberOf, _) => {
            view.add((MemberOf::id(), target));
        }
        (RelationKind::HeldBy, _) => {
            view.add((HeldBy::id(), target));
        }
        (RelationKind::Targeting, _) => {
            view.add((Targeting::id(), target));
        }
        (RelationKind::Knows, _) => {
            view.add((Knows::id(), target));
        }
        (RelationKind::Opinion, Some(RelationData::Opinion(score))) => {
            view.set_first(Opinion::new(score), target);
        }
        (RelationKind::Opinion, _) => {
            view.set_first(Opinion::default(), target);
        }
        (RelationKind::Owes, Some(RelationData::Owes(amount))) => {
            view.set_first(Owes::new(amount), target);
        }
        (RelationKind::Owes, _) => {
            view.set_first(Owes::default(), target);
        }
        (RelationKind::TradesWith, _) => {
            view.add((TradesWith::id(), target));
        }
        (RelationKind::CollectiveMember, Some(RelationData::CollectiveMember(role))) => {
            view.set_first(CollectiveMember(role), target);
        }
        (RelationKind::CollectiveMember, _) => {
            view.set_first(CollectiveMember::default(), target);
        }
        (RelationKind::BackedBy, _) => {
            view.add((BackedBy::id(), target));
        }
        (RelationKind::IssuedBy, _) => {
            view.add((IssuedBy::id(), target));
        }
        (RelationKind::EntangledWith, _) => {
            view.add((EntangledWith::id(), target));
        }
        (RelationKind::ControlledBy, _) => {
            view.add((ControlledBy::id(), target));
        }
        (RelationKind::RiddenBy, _) => {
            view.add((RiddenBy::id(), target));
        }
        (RelationKind::StabledBy, _) => {
            view.add((StabledBy::id(), target));
        }
        (RelationKind::GrappledBy, _) => {
            view.add((GrappledBy::id(), target));
        }
        (RelationKind::FirstKill, _) => {
            view.add((FirstKill::id(), target));
        }
        (RelationKind::KnownMurders, Some(RelationData::KnownMurders(count))) => {
            view.set_first(KnownMurders(count), target);
        }
        (RelationKind::KnownMurders, _) => {
            view.set_first(KnownMurders::default(), target);
        }
        (RelationKind::SpeciesKills, Some(RelationData::SpeciesKills(count))) => {
            view.set_first(SpeciesKills(count), target);
        }
        (RelationKind::SpeciesKills, _) => {
            view.set_first(SpeciesKills::default(), target);
        }
        (RelationKind::AbsorbedEssence, Some(RelationData::AbsorbedEssence(held))) => {
            view.set_first(held, target);
        }
        (RelationKind::AbsorbedEssence, _) => {
            view.set_first(AbsorbedEssence::default(), target);
        }
        (RelationKind::ConnectedVia, _) => {
            view.add((ConnectedVia::id(), target));
        }
        (RelationKind::PartOfStructure, _) => {
            view.add((PartOfStructure::id(), target));
        }
        (RelationKind::BoundedBy, _) => {
            view.add((BoundedBy::id(), target));
        }
        (RelationKind::HostedIn, _) => {
            view.add((HostedIn::id(), target));
        }
        (RelationKind::Connects, _) => {
            view.add((Connects::id(), target));
        }
        (RelationKind::Supports, _) => {
            view.add((Supports::id(), target));
        }
        (RelationKind::About, _) => {
            view.add((About::id(), target));
        }
        (RelationKind::Against, _) => {
            view.add((Against::id(), target));
        }
        (RelationKind::Holds, Some(RelationData::Holds(holding))) => {
            view.set_first(holding, target);
        }
        (RelationKind::Holds, _) => {
            view.set_first(Holding::default(), target);
        }
    }
}
