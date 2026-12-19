//! Chronicle books: what the chronicler writes into the world.

use super::*;

impl EcsrWorld {
    /// Spawns a physical readable UO chronicle book item (`"chronicle_book"`, UO art graphic
    /// `0x0FF2 < 0x4000`) on the ground at `pos` in `facet` carrying a [`ChronicleEntry`].
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_chronicle_book(
        &mut self,
        chronicler: Serial,
        facet: Facet,
        pos: Point3D,
        title: String,
        body: String,
        recorded_tick: u64,
        source_op_id: i64,
    ) -> Result<Serial, EcsrError> {
        self.lookup_id(chronicler)?;
        if !self.is_spawnable_item("chronicle_book") {
            self.define_material_prefab(
                "chronicle_book",
                "Chronicle Book",
                0x0FF2,
                0x0482,
                1,
                PARCHMENT_PROPS,
            )?;
        }
        let item = self.spawn_ground_item("chronicle_book", facet, pos, 1, None)?;
        let id = self.lookup_id(item)?;
        self.set_component(item, id, SnapshotComponent::Name(Name(title.clone())));
        self.set_component(
            item,
            id,
            SnapshotComponent::ChronicleEntry(ChronicleEntry {
                title,
                body,
                recorded_tick,
                source_op_id,
            }),
        );
        Ok(item)
    }

    /// Reads the [`ChronicleEntry`] of `item`, if it has one.
    pub fn chronicle_entry(&self, item: Serial) -> Result<Option<ChronicleEntry>, EcsrError> {
        let id = self.lookup_id(item)?;
        Ok(self
            .world
            .entity_from_id(id)
            .try_get::<&ChronicleEntry>(|c| c.clone()))
    }

    /// Every entity carrying a [`ChronicleEntry`], sorted by serial.
    #[must_use]
    pub fn chronicle_entries(&self) -> Vec<(Serial, ChronicleEntry)> {
        let mut out = Vec::new();
        self.world
            .query::<(&SerialComponent, &ChronicleEntry)>()
            .build()
            .each(|(serial, entry)| out.push((serial.0, entry.clone())));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }
}
