//! Flecs v4 world wrapper implementing Not-a-Tree relational RPG operations and Serial indexing.

use std::collections::HashMap;
use std::fmt;

use flecs_ecs::prelude::*;
use thiserror::Error;
use uo_types::{Direction, Facet, Layer, Notoriety, Point3D, Serial};

use crate::components::{
    AlliedWith, Body, ContainedIn, EquipSlot, EquippedBy, Facing, HostileTo, Hue, InFacet, ItemTag,
    MemberOf, MobileTag, Name, Position, SerialComponent, Stats, Vitals, WarMode, Weight,
};

/// Errors produced by ECSR world operations.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum EcsrError {
    /// Target serial was not found in the world index.
    #[error("unknown entity serial {0}")]
    UnknownSerial(Serial),
    /// Moving a container into itself or one of its descendants would violate acyclicity.
    #[error("containment cycle rejected: cannot place {item} inside {container}")]
    ContainmentCycle {
        /// Item being moved.
        item: Serial,
        /// Target container.
        container: Serial,
    },
    /// Serial allocator exhausted a range.
    #[error("serial space exhausted")]
    SerialSpaceExhausted,
}

/// Monotonic allocator respecting UO's strict Mobile vs. Item serial ranges.
#[derive(Debug, Clone)]
pub struct SerialAllocator {
    next_mobile: u32,
    next_item: u32,
}

impl Default for SerialAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl SerialAllocator {
    /// Creates an allocator starting at the first valid UO mobile & item serials.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_mobile: Serial::MOBILE_MIN,
            next_item: Serial::ITEM_MIN,
        }
    }

    /// Allocates the next Mobile serial (`0x0000_0001..=0x3FFF_FFFF`).
    pub fn alloc_mobile(&mut self) -> Result<Serial, EcsrError> {
        if self.next_mobile > Serial::MOBILE_MAX {
            return Err(EcsrError::SerialSpaceExhausted);
        }
        let s = Serial::new(self.next_mobile);
        self.next_mobile += 1;
        Ok(s)
    }

    /// Allocates the next Item serial (`0x4000_0000..=0x7FFF_FFFF`).
    pub fn alloc_item(&mut self) -> Result<Serial, EcsrError> {
        if self.next_item > Serial::ITEM_MAX {
            return Err(EcsrError::SerialSpaceExhausted);
        }
        let s = Serial::new(self.next_item);
        self.next_item += 1;
        Ok(s)
    }
}

/// Immutable snapshot of a mobile's wire-relevant state for `uo-world` packet serialization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobileSnapshot {
    /// UO mobile serial.
    pub serial: Serial,
    /// Display name.
    pub name: String,
    /// Body graphic ID.
    pub body: u16,
    /// Body hue.
    pub hue: u16,
    /// World coordinates.
    pub pos: Point3D,
    /// Current facing.
    pub direction: Direction,
    /// Running flag.
    pub running: bool,
    /// Facet.
    pub facet: Facet,
    /// War mode active.
    pub war_mode: bool,
    /// Notoriety.
    pub notoriety: Notoriety,
}

/// Flecs v4 ECSR world encapsulating all entities, relationships, prefabs, and serial lookups.
pub struct EcsrWorld {
    world: World,
    serials: SerialAllocator,
    by_serial: HashMap<Serial, Entity>,
    facets: HashMap<Facet, Entity>,
    factions: HashMap<String, Entity>,
    prefabs: HashMap<String, Entity>,
}

impl fmt::Debug for EcsrWorld {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EcsrWorld")
            .field("entity_count", &self.by_serial.len())
            .field("facets", &self.facets.len())
            .field("factions", &self.factions.len())
            .field("prefabs", &self.prefabs.len())
            .finish()
    }
}

impl Default for EcsrWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl EcsrWorld {
    /// Initializes a new Flecs v4 world with ECSR relationship traits, facets, and base prefabs.
    #[must_use]
    pub fn new() -> Self {
        let world = World::new();

        // Register Flecs v4 relationship traits — the backbone of "Not-a-Tree" RPG design.
        world.component::<InFacet>().add(flecs::Exclusive);
        world
            .component::<ContainedIn>()
            .add(flecs::Exclusive)
            .add(flecs::Acyclic);
        world.component::<EquippedBy>().add(flecs::Exclusive);
        world.component::<HostileTo>().add(flecs::Symmetric);
        world.component::<AlliedWith>().add(flecs::Symmetric);

        // Create facet entities so `(InFacet, facet_entity)` is a real Entity-Entity pair.
        let mut facets = HashMap::new();
        for facet in [
            Facet::Felucca,
            Facet::Trammel,
            Facet::Ilshenar,
            Facet::Malas,
            Facet::Tokuno,
            Facet::TerMur,
        ] {
            let e = world.entity_named(&format!("Facet::{facet:?}")).id();
            facets.insert(facet, e);
        }

        // Seed archetype prefabs using Flecs `Prefab` + `IsA` inheritance (no OOP trees!).
        let mut prefabs = HashMap::new();
        let human_prefab = world
            .prefab_named("Prefab::Human")
            .set(Body(0x0190))
            .set(Hue(0x03EA))
            .set(Stats {
                str_val: 60,
                dex_val: 50,
                int_val: 40,
            })
            .set(Vitals::default())
            .id();
        prefabs.insert("Human".to_string(), human_prefab);

        let longsword_prefab = world
            .prefab_named("Prefab::IronLongsword")
            .set(Body(0x0F61))
            .set(Hue(0x0000))
            .set(Weight(7))
            .id();
        prefabs.insert("IronLongsword".to_string(), longsword_prefab);

        Self {
            world,
            serials: SerialAllocator::new(),
            by_serial: HashMap::new(),
            facets,
            factions: HashMap::new(),
            prefabs,
        }
    }

    /// Advances the Flecs world by one deterministic simulation tick (`dt_secs`).
    pub fn progress(&self, dt_secs: f32) -> bool {
        self.world.progress_time(dt_secs)
    }

    /// Ensures a named Faction/Guild entity exists and returns its Flecs entity ID.
    pub fn ensure_faction(&mut self, name: &str) -> Entity {
        if let Some(&id) = self.factions.get(name) {
            return id;
        }
        let id = self.world.entity_named(&format!("Faction::{name}")).id();
        self.factions.insert(name.to_string(), id);
        id
    }

    /// Spawns a Mobile inheriting from an optional `IsA` prefab (e.g., `"Human"`).
    pub fn spawn_mobile(
        &mut self,
        name: impl Into<String>,
        prefab_name: Option<&str>,
        facet: Facet,
        pos: Point3D,
        body_override: Option<u16>,
    ) -> Result<Serial, EcsrError> {
        let serial = self.serials.alloc_mobile()?;
        let name_str = name.into();
        let facet_entity = *self
            .facets
            .get(&facet)
            .ok_or(EcsrError::UnknownSerial(Serial::ZERO))?;

        let entity = self
            .world
            .entity()
            .add(MobileTag)
            .set(SerialComponent(serial))
            .set(Name(name_str))
            .set(Position(pos))
            .set(Facing::default())
            .set(WarMode::default())
            .add((InFacet::id(), facet_entity));

        if let Some(prefab_key) = prefab_name
            && let Some(&prefab_id) = self.prefabs.get(prefab_key)
        {
            entity.is_a(prefab_id);
        }

        if let Some(body) = body_override {
            entity.set(Body(body));
        }

        self.by_serial.insert(serial, entity.id());
        Ok(serial)
    }

    /// Spawns an Item inheriting from an optional `IsA` prefab (e.g., `"IronLongsword"`).
    pub fn spawn_item(
        &mut self,
        name: impl Into<String>,
        prefab_name: Option<&str>,
        graphic_override: Option<u16>,
    ) -> Result<Serial, EcsrError> {
        let serial = self.serials.alloc_item()?;
        let entity = self
            .world
            .entity()
            .add(ItemTag)
            .set(SerialComponent(serial))
            .set(Name(name.into()));

        if let Some(prefab_key) = prefab_name
            && let Some(&prefab_id) = self.prefabs.get(prefab_key)
        {
            entity.is_a(prefab_id);
        }
        if let Some(gfx) = graphic_override {
            entity.set(Body(gfx));
        }

        self.by_serial.insert(serial, entity.id());
        Ok(serial)
    }

    /// Despawns an entity and removes its `Serial` from the bi-directional index.
    pub fn despawn(&mut self, serial: Serial) -> Result<(), EcsrError> {
        let id = self
            .by_serial
            .remove(&serial)
            .ok_or(EcsrError::UnknownSerial(serial))?;
        self.world.entity_from_id(id).destruct();
        Ok(())
    }

    /// Places `item` inside `container` using the `(ContainedIn, container)` relationship,
    /// rejecting cycles (`A in A` or `A in B in A`).
    pub fn put_in_container(&mut self, item: Serial, container: Serial) -> Result<(), EcsrError> {
        let item_id = self.lookup_id(item)?;
        let container_id = self.lookup_id(container)?;

        if item_id == container_id || self.is_ancestor_container(item_id, container_id) {
            return Err(EcsrError::ContainmentCycle { item, container });
        }

        self.world
            .entity_from_id(item_id)
            .remove((EquippedBy::id(), flecs::Wildcard::id()))
            .add((ContainedIn::id(), container_id));
        Ok(())
    }

    /// Equips `item` onto `mobile` at `layer` using `(EquippedBy, mobile)` + `EquipSlot(layer)`.
    pub fn equip_item(
        &mut self,
        item: Serial,
        mobile: Serial,
        layer: Layer,
    ) -> Result<(), EcsrError> {
        let item_id = self.lookup_id(item)?;
        let mobile_id = self.lookup_id(mobile)?;

        self.world
            .entity_from_id(item_id)
            .remove((ContainedIn::id(), flecs::Wildcard::id()))
            .add((EquippedBy::id(), mobile_id))
            .set(EquipSlot(layer));
        Ok(())
    }

    /// Adds a **symmetric** `(HostileTo, b)` combat edge between `a` and `b`.
    pub fn set_hostile(&mut self, a: Serial, b: Serial) -> Result<(), EcsrError> {
        let a_id = self.lookup_id(a)?;
        let b_id = self.lookup_id(b)?;
        self.world.entity_from_id(a_id).add((HostileTo::id(), b_id));
        Ok(())
    }

    /// Returns `true` if `a` and `b` share a symmetric `HostileTo` relationship.
    pub fn are_hostile(&self, a: Serial, b: Serial) -> Result<bool, EcsrError> {
        let a_id = self.lookup_id(a)?;
        let b_id = self.lookup_id(b)?;
        Ok(self.world.entity_from_id(a_id).has((HostileTo::id(), b_id)))
    }

    /// Adds a non-exclusive `(MemberOf, faction)` relationship to `entity`.
    pub fn join_faction(&mut self, entity: Serial, faction_name: &str) -> Result<(), EcsrError> {
        let entity_id = self.lookup_id(entity)?;
        let faction_id = self.ensure_faction(faction_name);
        self.world
            .entity_from_id(entity_id)
            .add((MemberOf::id(), faction_id));
        Ok(())
    }

    /// Returns `true` if `entity` is a `MemberOf` the named faction.
    pub fn is_member_of(&self, entity: Serial, faction_name: &str) -> Result<bool, EcsrError> {
        let entity_id = self.lookup_id(entity)?;
        let Some(&faction_id) = self.factions.get(faction_name) else {
            return Ok(false);
        };
        Ok(self
            .world
            .entity_from_id(entity_id)
            .has((MemberOf::id(), faction_id)))
    }

    /// Queries all item serials directly `(ContainedIn, container)`.
    pub fn items_in_container(&self, container: Serial) -> Result<Vec<Serial>, EcsrError> {
        let container_id = self.lookup_id(container)?;
        let mut results = Vec::new();
        let q = self
            .world
            .query::<&SerialComponent>()
            .with((ContainedIn::id(), container_id))
            .build();
        q.each(|s| results.push(s.0));
        Ok(results)
    }

    /// Queries all `(item_serial, layer)` pairs `(EquippedBy, mobile)`.
    pub fn equipped_items(&self, mobile: Serial) -> Result<Vec<(Serial, Layer)>, EcsrError> {
        let mobile_id = self.lookup_id(mobile)?;
        let mut results = Vec::new();
        let q = self
            .world
            .query::<(&SerialComponent, &EquipSlot)>()
            .with((EquippedBy::id(), mobile_id))
            .build();
        q.each(|(s, slot)| results.push((s.0, slot.0)));
        Ok(results)
    }

    /// Reads inherited-or-overridden [`Stats`] for `entity` (demonstrating Flecs `IsA` traversal).
    pub fn stats_of(&self, serial: Serial) -> Result<Option<Stats>, EcsrError> {
        let id = self.lookup_id(serial)?;
        let view = self.world.entity_from_id(id);
        Ok(view.try_get::<&Stats>(|s| *s))
    }

    /// Builds a [`MobileSnapshot`] for wire serialization.
    pub fn mobile_snapshot(&self, serial: Serial) -> Result<MobileSnapshot, EcsrError> {
        let id = self.lookup_id(serial)?;
        let view = self.world.entity_from_id(id);

        let name = view
            .try_get::<&Name>(|n| n.0.clone())
            .unwrap_or_else(|| "Adventurer".to_string());
        let body = view.try_get::<&Body>(|b| b.0).unwrap_or(0x0190);
        let hue = view.try_get::<&Hue>(|h| h.0).unwrap_or(0x03EA);
        let pos = view.try_get::<&Position>(|p| p.0).unwrap_or_default();
        let facing = view.try_get::<&Facing>(|f| *f).unwrap_or_default();
        let war = view.try_get::<&WarMode>(|w| *w).unwrap_or_default();
        let facet = self.facet_of_entity(id).unwrap_or(Facet::Felucca);

        Ok(MobileSnapshot {
            serial,
            name,
            body,
            hue,
            pos,
            direction: facing.direction,
            running: facing.running,
            facet,
            war_mode: war.active,
            notoriety: war.notoriety,
        })
    }

    /// Queries all mobiles in `facet` within Chebyshev `range` tiles of `center`.
    #[must_use]
    pub fn mobiles_in_range(&self, facet: Facet, center: Point3D, range: u16) -> Vec<Serial> {
        let Some(&facet_id) = self.facets.get(&facet) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let q = self
            .world
            .query::<(&SerialComponent, &Position)>()
            .with(MobileTag::id())
            .with((InFacet::id(), facet_id))
            .build();
        q.each(|(s, pos)| {
            if pos.0.chebyshev_distance(center) <= range {
                out.push(s.0);
            }
        });
        out
    }

    /// Updates a mobile's war mode state.
    pub fn set_war_mode(&mut self, serial: Serial, active: bool) -> Result<(), EcsrError> {
        let id = self.lookup_id(serial)?;
        self.world.entity_from_id(id).get::<&mut WarMode>(|w| {
            w.active = active;
        });
        Ok(())
    }

    /// Moves or turns a mobile in `direction` following UO's turn-before-step rule.
    ///
    /// If the requested direction differs from current facing, the mobile turns in place
    /// without translating XY; if facing already matches, it steps 1 tile within facet bounds.
    /// Wire movement sequence tracking lives in `uo-world`, keeping `uo-ecsr` protocol-free.
    pub fn move_mobile(
        &mut self,
        serial: Serial,
        direction: Direction,
        running: bool,
    ) -> Result<MobileSnapshot, EcsrError> {
        let id = self.lookup_id(serial)?;
        let view = self.world.entity_from_id(id);
        let facet = self.facet_of_entity(id).unwrap_or(Facet::Felucca);
        let (width, height) = facet.dimensions();

        let current_facing = view.try_get::<&Facing>(|f| *f).unwrap_or_default();
        let current_pos = view.try_get::<&Position>(|p| p.0).unwrap_or_default();

        let next_pos = if current_facing.direction == direction {
            current_pos.stepped(direction, width, height)
        } else {
            // UO classic rule: turning to a new facing does not translate XY on the turn step.
            current_pos
        };

        view.set(Position(next_pos));
        view.set(Facing { direction, running });

        self.mobile_snapshot(serial)
    }

    fn lookup_id(&self, serial: Serial) -> Result<Entity, EcsrError> {
        self.by_serial
            .get(&serial)
            .copied()
            .ok_or(EcsrError::UnknownSerial(serial))
    }

    fn facet_of_entity(&self, id: Entity) -> Option<Facet> {
        let view = self.world.entity_from_id(id);
        let target = view.target(InFacet::id(), 0)?;
        self.facets
            .iter()
            .find_map(|(&facet, &fid)| (fid == target.id()).then_some(facet))
    }

    fn is_ancestor_container(&self, candidate_ancestor: Entity, mut current: Entity) -> bool {
        let mut hops = 0usize;
        while hops < 128 {
            let Some(parent) = self
                .world
                .entity_from_id(current)
                .target(ContainedIn::id(), 0)
            else {
                return false;
            };
            if parent.id() == candidate_ancestor {
                return true;
            }
            current = parent.id();
            hops += 1;
        }
        false
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn flecs_relationships_not_a_tree_semantics() {
        let mut world = EcsrWorld::new();

        // 1. Prefab inheritance via flecs::IsA (no OOP class hierarchy)
        let hero = world
            .spawn_mobile(
                "Aldric",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(1495, 1629, 10),
                None,
            )
            .expect("spawn hero");
        let orc = world
            .spawn_mobile(
                "Grishnak",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(1500, 1629, 10),
                Some(0x0011),
            )
            .expect("spawn orc");

        let hero_stats = world.stats_of(hero).expect("stats").expect("inherited");
        assert_eq!(hero_stats.str_val, 60);

        // 2. Symmetric HostileTo relationship: setting hero -> orc automatically implies orc -> hero!
        world.set_hostile(hero, orc).expect("set hostile");
        assert!(world.are_hostile(hero, orc).expect("hero->orc"));
        assert!(world.are_hostile(orc, hero).expect("symmetric orc->hero"));

        // 3. Non-exclusive multi-faction membership (Not-a-Tree!)
        world.join_faction(hero, "OrderOfSilver").expect("join 1");
        world.join_faction(hero, "ArcaneGuild").expect("join 2");
        assert!(world.is_member_of(hero, "OrderOfSilver").expect("member 1"));
        assert!(world.is_member_of(hero, "ArcaneGuild").expect("member 2"));

        // 4. Containment + Acyclic cycle rejection + Equipment transition
        let bag = world
            .spawn_item("Backpack", None, Some(0x0E75))
            .expect("bag");
        let pouch = world
            .spawn_item("Pouch", None, Some(0x0E79))
            .expect("pouch");
        let sword = world
            .spawn_item("Runic Longsword", Some("IronLongsword"), None)
            .expect("sword");

        world.put_in_container(pouch, bag).expect("pouch in bag");
        world
            .put_in_container(sword, pouch)
            .expect("sword in pouch");
        assert_eq!(world.items_in_container(pouch).expect("items"), vec![sword]);

        // Reject placing bag inside pouch (cycle!)
        let err = world
            .put_in_container(bag, pouch)
            .expect_err("must reject containment cycle");
        assert!(matches!(err, EcsrError::ContainmentCycle { .. }));

        // Equip sword onto hero (automatically leaves pouch container)
        world
            .equip_item(sword, hero, Layer::OneHanded)
            .expect("equip");
        assert!(
            world
                .items_in_container(pouch)
                .expect("pouch empty")
                .is_empty()
        );
        assert_eq!(
            world.equipped_items(hero).expect("equipped"),
            vec![(sword, Layer::OneHanded)]
        );

        // 5. AOI query scoped by (InFacet, Felucca)
        let nearby = world.mobiles_in_range(Facet::Felucca, Point3D::new(1495, 1629, 10), 18);
        assert_eq!(nearby.len(), 2);
        let trammel = world.mobiles_in_range(Facet::Trammel, Point3D::new(1495, 1629, 10), 18);
        assert!(trammel.is_empty());
    }

    #[test]
    fn movement_turns_in_place_then_steps_one_tile() {
        let mut world = EcsrWorld::new();
        let hero = world
            .spawn_mobile(
                "Walker",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(100, 100, 0),
                None,
            )
            .expect("spawn");

        // Initial facing is North. Requesting East first turns in place without translating XY.
        let turn = world
            .move_mobile(hero, Direction::East, false)
            .expect("turn");
        assert_eq!(turn.pos, Point3D::new(100, 100, 0));
        assert_eq!(turn.direction, Direction::East);
        assert!(!turn.running);

        // Next East step advances X by +1 and preserves running flag.
        let step = world
            .move_mobile(hero, Direction::East, true)
            .expect("step");
        assert_eq!(step.pos, Point3D::new(101, 100, 0));
        assert_eq!(step.direction, Direction::East);
        assert!(step.running);

        // Changing direction to South turns in place again without advancing Y.
        let turn_south = world
            .move_mobile(hero, Direction::South, false)
            .expect("turn south");
        assert_eq!(turn_south.pos, Point3D::new(101, 100, 0));
        assert_eq!(turn_south.direction, Direction::South);

        // Subsequent South step advances Y by +1.
        let step_south = world
            .move_mobile(hero, Direction::South, false)
            .expect("step south");
        assert_eq!(step_south.pos, Point3D::new(101, 101, 0));
    }
}
