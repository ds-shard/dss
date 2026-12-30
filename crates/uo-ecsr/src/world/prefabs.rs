//! Prefabs and item types (RFC-0021): `IsA` templates the shard defines from its config.

use super::*;

impl EcsrWorld {
    /// Creates the prefab `name`, or redefines it, with exactly `components` (an item type,
    /// RFC-0021). Components the prefab had and the list leaves out are removed. Instances see
    /// the change for what they share (`Name`, `Body`, `Hue`, `Weight`) and keep their own copy
    /// of the rest. Redefining a prefab as it already is changes nothing and records nothing.
    ///
    /// # Errors
    /// [`EcsrError::InvalidPrefab`] for a name [`is_valid_prefab_name`] refuses, a component
    /// listed twice, or a component only an instance can have (`Position`, `EquipSlot`,
    /// `LiftOrigin`, `PlayerCharacter`, `Amount`).
    pub fn define_prefab(
        &mut self,
        name: &str,
        components: &[SnapshotComponent],
    ) -> Result<(), EcsrError> {
        let components = checked_prefab_definition(name, components)?;
        if self.prefab_definition(name).as_ref() == Some(&components) {
            return Ok(());
        }
        self.define_prefab_unrecorded(name, &components);
        self.record(Fact::DefinePrefab {
            name: name.to_string(),
            components,
        });
        Ok(())
    }

    /// Defines item type `name` with `components` ([`Self::define_prefab`]), which may only
    /// be an item's look: `Name`, `Body`, `Hue`, `Weight`. A prefab that already owns more,
    /// like the `Human` the players spawn from, is never turned into an item type.
    ///
    /// # Errors
    /// [`EcsrError::InvalidPrefab`] as for [`Self::define_prefab`] or for a component that is
    /// not part of an item's look, and [`EcsrError::NotAnItemType`] for a prefab that is not
    /// one; all before anything changes.
    pub fn define_item_type(
        &mut self,
        name: &str,
        components: &[SnapshotComponent],
    ) -> Result<(), EcsrError> {
        if let Some(component) = components
            .iter()
            .find(|c| !ITEM_TYPE_KINDS.contains(&c.kind()))
        {
            return Err(EcsrError::InvalidPrefab(format!(
                "item type {name} cannot carry {}",
                component.type_name()
            )));
        }
        if self.prefabs.contains_key(name) && !self.is_item_type(name) {
            return Err(EcsrError::NotAnItemType(name.to_string()));
        }
        self.define_prefab(name, components)
    }

    /// Whether prefab `name` exists and is an item type: it owns nothing but an item's look.
    #[must_use]
    pub fn is_item_type(&self, name: &str) -> bool {
        self.prefab_definition(name)
            .is_some_and(|components| is_item_type_definition(&components))
    }

    /// Whether prefab `name` exists and can be spawned as a ground item or document
    /// (look components plus optional inherited [`MaterialProps`]).
    #[must_use]
    pub fn is_spawnable_item(&self, name: &str) -> bool {
        self.prefab_definition(name)
            .is_some_and(|components| is_spawnable_item_definition(&components))
    }

    /// The components prefab `name` owns, sorted by type name, or `None` if there is no such
    /// prefab.
    #[must_use]
    pub fn prefab_definition(&self, name: &str) -> Option<Vec<SnapshotComponent>> {
        self.prefabs
            .get(name)
            .map(|&id| owned_components(self.world.entity_from_id(id)))
    }

    /// Every prefab with the components it owns, by name.
    #[must_use]
    pub fn prefab_definitions(&self) -> Vec<PrefabSnapshot> {
        let mut prefabs: Vec<PrefabSnapshot> = self
            .prefabs
            .iter()
            .map(|(name, &id)| PrefabSnapshot {
                name: name.clone(),
                components: owned_components(self.world.entity_from_id(id)),
            })
            .collect();
        prefabs.sort_by(|a, b| a.name.cmp(&b.name));
        prefabs
    }

    /// Creates or redefines a prefab with exactly `components` (already checked, or read from a
    /// snapshot), recording nothing.
    pub(super) fn define_prefab_unrecorded(
        &mut self,
        name: &str,
        components: &[SnapshotComponent],
    ) {
        let id = match self.prefabs.get(name) {
            Some(&id) => id,
            None => {
                let id = self.world.prefab_named(&format!("Prefab::{name}")).id();
                self.prefabs.insert(name.to_string(), id);
                id
            }
        };
        let view = self.world.entity_from_id(id);
        for kind in ComponentKind::ALL {
            if !components.iter().any(|c| c.kind() == kind) {
                remove_owned_component(view, kind);
            }
        }
        apply_components(view, components);
    }
}

/// Whether a prefab owning `components` is an item type.
pub(super) fn is_item_type_definition(components: &[SnapshotComponent]) -> bool {
    components
        .iter()
        .all(|c| ITEM_TYPE_KINDS.contains(&c.kind()))
}

/// Whether a prefab owning `components` can be spawned as a ground item.
pub(super) fn is_spawnable_item_definition(components: &[SnapshotComponent]) -> bool {
    components
        .iter()
        .all(|c| ITEM_SPAWNABLE_KINDS.contains(&c.kind()))
}

/// Checks a prefab definition and returns its components sorted by type name.
pub(super) fn checked_prefab_definition(
    name: &str,
    components: &[SnapshotComponent],
) -> Result<Vec<SnapshotComponent>, EcsrError> {
    if !is_valid_prefab_name(name) {
        return Err(EcsrError::InvalidPrefab(format!("bad name {name:?}")));
    }
    let mut sorted = components.to_vec();
    sorted.sort_by_key(SnapshotComponent::type_name);
    for pair in sorted.windows(2) {
        if pair[0].kind() == pair[1].kind() {
            return Err(EcsrError::InvalidPrefab(format!(
                "{name} sets {} twice",
                pair[0].type_name()
            )));
        }
    }
    if let Some(component) = sorted.iter().find(|c| INSTANCE_ONLY.contains(&c.kind())) {
        return Err(EcsrError::InvalidPrefab(format!(
            "{name} cannot carry {}",
            component.type_name()
        )));
    }
    Ok(sorted)
}
