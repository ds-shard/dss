//! Mobiles: bodies, stats, position and movement, view queries, war mode, hiding and hunger.

use super::*;
use crate::spatial_query::SpatialQuery;

impl EcsrWorld {
    /// Spawns a Mobile inheriting from an optional `IsA` prefab (e.g., `"Human"`).
    pub fn spawn_mobile(
        &mut self,
        name: impl Into<String>,
        prefab_name: Option<&str>,
        facet: Facet,
        pos: Point3D,
        body_override: Option<u16>,
    ) -> Result<Serial, EcsrError> {
        let facet_entity = *self
            .facets
            .get(&facet)
            .ok_or(EcsrError::UnknownSerial(Serial::ZERO))?;
        let serial = self.serials.alloc_mobile()?;
        let id = self.spawn_entity(serial, true, prefab_name);
        self.set_component(serial, id, SnapshotComponent::Name(Name(name.into())));
        self.set_component(serial, id, SnapshotComponent::Position(Position(pos)));
        self.set_component(serial, id, SnapshotComponent::Facing(Facing::default()));
        self.set_component(serial, id, SnapshotComponent::WarMode(WarMode::default()));
        self.relate(serial, id, RelationKind::InFacet, facet_entity);
        if let Some(body) = body_override {
            self.set_component(serial, id, SnapshotComponent::Body(Body(body)));
        }
        Ok(serial)
    }

    /// Sets a mobile's body graphic and skin hue.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_body(&mut self, mobile: Serial, body: u16, hue: u16) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        self.set_component(mobile, id, SnapshotComponent::Body(Body(body)));
        self.set_component(mobile, id, SnapshotComponent::Hue(Hue(hue)));
        Ok(())
    }

    /// Sets a mobile's own [`Stats`], over its prefab's.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world.
    pub fn set_stats(&mut self, mobile: Serial, stats: Stats) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        self.set_component(mobile, id, SnapshotComponent::Stats(stats));
        Ok(())
    }

    /// Spawns an item with `graphic` and `hue` and has `mobile` wear it at `layer`.
    ///
    /// # Errors
    ///
    /// Returns an error if `mobile` is not a mobile in this world or no item serial is left.
    pub fn spawn_worn(
        &mut self,
        mobile: Serial,
        name: impl Into<String>,
        layer: Layer,
        graphic: u16,
        hue: u16,
    ) -> Result<Serial, EcsrError> {
        self.require_mobile(mobile)?;
        let item = self.spawn_item(name, None, Some(graphic))?;
        let id = self.lookup_id(item)?;
        self.set_component(item, id, SnapshotComponent::Hue(Hue(hue)));
        self.equip_item(item, mobile, layer)?;
        Ok(item)
    }

    /// Despawns `mobile` and, first, everything it wears with what is inside, in serial order
    /// (`equipped_items`), so a replay despawns in the same order. The essences it absorbed
    /// follow it: they are nowhere else.
    pub(super) fn despawn_with_worn(&mut self, mobile: Serial) -> Result<(), EcsrError> {
        let worn: Vec<Serial> = self
            .equipped_items(mobile)?
            .into_iter()
            .map(|(item, _)| item)
            .collect();
        for item in worn {
            self.despawn_with_contents(item)?;
        }
        let absorbed = if self.is_explorer(mobile) {
            self.held_essences(mobile)?
        } else {
            Vec::new()
        };
        self.despawn(mobile)?;
        for (essence, _) in absorbed {
            self.despawn(essence)?;
        }
        Ok(())
    }

    /// Reads inherited-or-overridden [`Stats`] for `entity` (demonstrating Flecs `IsA` traversal).
    pub fn stats_of(&self, serial: Serial) -> Result<Option<Stats>, EcsrError> {
        let id = self.lookup_id(serial)?;
        let view = self.world.entity_from_id(id);
        Ok(view.try_get::<&Stats>(|s| *s))
    }

    /// Reads inherited-or-overridden [`Vitals`] for a mobile, or the defaults when it has none.
    pub fn vitals_of(&self, mobile: Serial) -> Result<Vitals, EcsrError> {
        let id = self.lookup_id(mobile)?;
        let view = self.world.entity_from_id(id);
        Ok(view.try_get::<&Vitals>(|v| *v).unwrap_or_default())
    }

    /// Builds a [`MobileSnapshot`] for wire serialization.
    pub fn mobile_snapshot(&self, serial: Serial) -> Result<MobileSnapshot, EcsrError> {
        let id = self.require_mobile(serial)?;
        let view = self.world.entity_from_id(id);

        let name = view
            .try_get::<&Name>(|n| n.0.clone())
            .unwrap_or_else(|| "Adventurer".to_string());
        let rule_key = view.try_get::<&RuleKey>(Clone::clone);
        let body = view.try_get::<&Body>(|b| b.0).unwrap_or(0x0190);
        let hue = view.try_get::<&Hue>(|h| h.0).unwrap_or(0x03EA);
        let pos = view.try_get::<&Position>(|p| p.0).unwrap_or_default();
        let facing = view.try_get::<&Facing>(|f| *f).unwrap_or_default();
        let war = view.try_get::<&WarMode>(|w| *w).unwrap_or_default();
        let facet = self.facet_of_entity(id).unwrap_or(Facet::Felucca);

        Ok(MobileSnapshot {
            serial,
            name,
            rule_key,
            body,
            hue,
            pos,
            direction: facing.direction,
            running: facing.running,
            facet,
            war_mode: war.active,
            notoriety: war.notoriety,
            hidden: view.owns(Hidden::id()),
            poisoned: view.owns(Poisoned::id()),
            held: view.has((GrappledBy::id(), flecs::Wildcard::ID)),
            body_scale: view
                .try_get::<&BodyScale>(|s| s.pct())
                .unwrap_or(uo_types::BODY_SCALE_DEFAULT),
        })
    }

    /// Queries all mobiles in `facet` within Chebyshev `range` tiles of `center`.
    #[must_use]
    ///
    /// Answered by the [`SpatialGrid`](crate::spatial::SpatialGrid): cost is proportional to the cells overlapping the
    /// search square, not to the number of entities. Results are sorted by serial.
    pub fn mobiles_in_range(&self, facet: Facet, center: Point3D, range: u16) -> Vec<Serial> {
        self.grid.mobiles_in_range(facet, center, range)
    }

    /// Queries every positioned mobile and ground item within `range` of `center`.
    #[must_use]
    pub fn entities_in_range(&self, facet: Facet, center: Point3D, range: u16) -> Vec<Serial> {
        self.grid.entities_in_range(facet, center, range)
    }

    /// The spatial index (read-only).
    #[must_use]
    pub fn grid(&self) -> &crate::spatial::SharedGrid {
        &self.grid
    }

    /// How fed `mobile` is, `0` to [`HUNGER_MAX`]; a mobile with no [`Hunger`] of its own is
    /// full.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile.
    pub fn hunger_of(&self, mobile: Serial) -> Result<u8, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let view = self.world.entity_from_id(id);
        Ok(view.try_get::<&Hunger>(|h| h.0).unwrap_or(HUNGER_MAX))
    }

    /// Where `mobile` stands and which way it faces, or `None` when it is no mobile: what sight
    /// asks of every pair, without the rest of a [`Self::mobile_snapshot`].
    #[must_use]
    pub fn stance(&self, mobile: Serial) -> Option<(Facet, Point3D, Direction)> {
        let id = self.require_mobile(mobile).ok()?;
        let view = self.world.entity_from_id(id);
        let pos = view.try_get::<&Position>(|p| p.0).unwrap_or_default();
        let facing = view.try_get::<&Facing>(|f| f.direction).unwrap_or_default();
        let facet = self.facet_of_entity(id).unwrap_or(Facet::Felucca);
        Some((facet, pos, facing))
    }

    /// How `mobile` is hidden, or `None` when it is in plain sight.
    #[must_use]
    pub fn hidden(&self, mobile: Serial) -> Option<Hidden> {
        let id = self.require_mobile(mobile).ok()?;
        let view = self.world.entity_from_id(id);
        if !view.owns(Hidden::id()) {
            return None;
        }
        view.try_get::<&Hidden>(|h| *h)
    }

    /// Hides `mobile` from sight, able to take `stealth_steps` steps before it shows itself.
    /// Returns whether anything changed.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile.
    pub fn hide(&mut self, mobile: Serial, stealth_steps: u16) -> Result<bool, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let hidden = Hidden { stealth_steps };
        if self.hidden(mobile) == Some(hidden) {
            return Ok(false);
        }
        self.set_component(mobile, id, SnapshotComponent::Hidden(hidden));
        Ok(true)
    }

    /// Brings `mobile` back into plain sight. Returns whether it was hidden.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile.
    pub fn reveal(&mut self, mobile: Serial) -> Result<bool, EcsrError> {
        let id = self.require_mobile(mobile)?;
        if self.hidden(mobile).is_none() {
            return Ok(false);
        }
        self.remove_component(mobile, id, ComponentKind::Hidden);
        Ok(true)
    }

    /// Sets how fed `mobile` is, capped at [`HUNGER_MAX`] (eating, or hunger growing with
    /// time). Returns whether it changed.
    ///
    /// # Errors
    /// An error if `mobile` is not a mobile.
    pub fn set_hunger(&mut self, mobile: Serial, hunger: u8) -> Result<bool, EcsrError> {
        let id = self.require_mobile(mobile)?;
        let hunger = hunger.min(HUNGER_MAX);
        if self.hunger_of(mobile)? == hunger {
            return Ok(false);
        }
        self.set_component(mobile, id, SnapshotComponent::Hunger(Hunger(hunger)));
        Ok(true)
    }

    /// Sets the notoriety a mobile is shown with (yellow for a person the shard plays).
    ///
    /// # Errors
    ///
    /// Returns an error if `serial` is not a mobile in this world.
    pub fn set_notoriety(&mut self, serial: Serial, notoriety: Notoriety) -> Result<(), EcsrError> {
        let id = self.require_mobile(serial)?;
        let mut war = self
            .world
            .entity_from_id(id)
            .try_get::<&WarMode>(|w| *w)
            .unwrap_or_default();
        war.notoriety = notoriety;
        self.set_component(serial, id, SnapshotComponent::WarMode(war));
        Ok(())
    }

    /// Updates a mobile's war mode state.
    pub fn set_war_mode(&mut self, serial: Serial, active: bool) -> Result<(), EcsrError> {
        let id = self.lookup_id(serial)?;
        let mut war = self
            .world
            .entity_from_id(id)
            .try_get::<&WarMode>(|w| *w)
            .unwrap_or_default();
        war.active = active;
        self.set_component(serial, id, SnapshotComponent::WarMode(war));
        Ok(())
    }

    /// Moves or turns a mobile in `direction` following UO's turn-before-step rule.
    ///
    /// If the requested direction differs from current facing, the mobile turns in place
    /// without translating XY; if facing already matches, it steps 1 tile within facet bounds.
    /// Wire movement sequence tracking lives in `uo-world`, keeping `uo-ecsr` protocol-free.
    /// A knocked-out mobile neither turns nor steps (RFC-0033 §6.1), and an item never does: both
    /// are refused before anything changes.
    pub fn move_mobile(
        &mut self,
        serial: Serial,
        direction: Direction,
        running: bool,
    ) -> Result<MobileSnapshot, EcsrError> {
        let id = self.require_mobile(serial)?;
        if self.downed(serial).is_some() {
            return Err(DungeonRefusal::Downed(serial).into());
        }
        let view = self.world.entity_from_id(id);
        let current_facing = view.try_get::<&Facing>(|f| *f).unwrap_or_default();
        let current_pos = view.try_get::<&Position>(|p| p.0).unwrap_or_default();

        let next_pos = if current_facing.direction == direction {
            self.step_target(serial, direction)?
        } else {
            // UO classic rule: turning to a new facing does not translate XY on the turn step.
            current_pos
        };

        if next_pos != current_pos {
            self.end_holds_of(serial);
        }
        self.set_component(serial, id, SnapshotComponent::Position(Position(next_pos)));
        self.set_component(
            serial,
            id,
            SnapshotComponent::Facing(Facing { direction, running }),
        );

        self.mobile_snapshot(serial)
    }

    /// The tile one step towards `direction` takes `serial` to, whatever way it faces, or what
    /// keeps its body from it: it lies knocked out, somebody holds it, a barrier stands there (a ghost
    /// goes through doors), or it
    /// is a giant before a narrow passage. The terrain is not asked: `uo-ecsr` does not know it.
    pub fn step_target(&self, serial: Serial, direction: Direction) -> Result<Point3D, EcsrError> {
        self.step_target_among(self, serial, direction)
    }

    /// [`Self::step_target`], with the buildings of rooms that `rooms` tells of in place of those
    /// standing in this world.
    pub fn step_target_among(
        &self,
        rooms: &impl SpatialQuery,
        serial: Serial,
        direction: Direction,
    ) -> Result<Point3D, EcsrError> {
        let id = self.require_mobile(serial)?;
        if self.downed(serial).is_some() {
            return Err(DungeonRefusal::Downed(serial).into());
        }
        let facet = self.facet_of_entity(id).unwrap_or(Facet::Felucca);
        let (width, height) = facet.dimensions();
        let from = self.world.entity_from_id(id);
        let from = from.try_get::<&Position>(|p| p.0).unwrap_or_default();
        let tile = from.stepped(direction, width, height);
        // Whoever grew inside a passage can still walk out of it.
        if self.body_scale(serial).is_giant()
            && self.is_narrow_passage(facet, tile)
            && !self.is_narrow_passage(facet, from)
        {
            return Err(EcsrError::NarrowPassageBlocked(serial));
        }
        let ghost = self.dead(serial).is_some();
        let bar = self.grid.bar_at(facet, tile);
        // A ghost goes through a door, not through rock.
        let passes = |bar| ghost && self.door(bar).is_some();
        if bar.is_some_and(|bar| !passes(bar)) {
            return Err(EcsrError::Barred(serial));
        }
        if rooms.blocks_step(facet, from, tile, ghost) {
            return Err(EcsrError::Barred(serial));
        }
        if self.grappled_by(serial).is_some() {
            return Err(EcsrError::Grappled(serial));
        }
        Ok(tile)
    }

    /// Moves a mobile to an exact tile (teleport, or a step whose Z was resolved by terrain).
    /// Facing is left untouched.
    pub fn set_mobile_position(
        &mut self,
        mobile: Serial,
        facet: Facet,
        pos: Point3D,
    ) -> Result<(), EcsrError> {
        let id = self.require_mobile(mobile)?;
        let facet_id = self.facet_entity(facet, pos)?;
        let from = self.world.entity_from_id(id).try_get::<&Position>(|p| p.0);
        if from != Some(pos) || self.facet_of_entity(id) != Some(facet) {
            self.end_holds_of(mobile);
        }
        self.set_component(mobile, id, SnapshotComponent::Position(Position(pos)));
        self.relate(mobile, id, RelationKind::InFacet, facet_id);
        Ok(())
    }

    /// Every answer the read queries give, as text, in a fixed order: each prefab, each entity
    /// (with its factions and whom it is hostile to), the characters by account, the creatures
    /// and the size of the spatial grid. Two worlds with the same view read the same to game
    /// code, which a snapshot alone does not show (what an instance shares from its prefab, or
    /// what the grid indexes). Tests compare a live world with a restored or replayed one with it.
    #[must_use]
    pub fn query_view(&self) -> String {
        use core::fmt::Write as _;
        let snapshot = self.snapshot();
        let mut out = String::new();
        for prefab in &snapshot.prefabs {
            let _ = writeln!(
                out,
                "prefab {} {:?} item_type={}",
                prefab.name,
                self.prefab_definition(&prefab.name),
                self.is_item_type(&prefab.name)
            );
        }
        for entity in &snapshot.entities {
            let s = entity.serial;
            let _ = writeln!(
                out,
                "{s} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                self.mobile_snapshot(s),
                self.ground_item(s),
                self.contained_item(s),
                self.item_root(s),
                self.stats_of(s),
                self.vitals_of(s),
                self.hunger_of(s),
                self.hidden(s),
                self.poison_of(s),
                self.miasma_protection(s),
                self.skills_of(s),
                self.worn_items(s),
                self.equipped_items(s),
                self.items_in_container(s),
                self.held_item(s),
                self.lift_origin(s),
                self.player_character(s),
                self.creature(s),
                self.grid.entry_of(s),
            );
            let factions: Vec<&String> = snapshot
                .factions
                .iter()
                .filter(|faction| self.is_member_of(s, faction).unwrap_or(false))
                .collect();
            let hostile: Vec<Serial> = snapshot
                .entities
                .iter()
                .map(|other| other.serial)
                .filter(|&other| self.are_hostile(s, other).unwrap_or(false))
                .collect();
            let _ = writeln!(out, "{s} member_of={factions:?} hostile_to={hostile:?}");
            // `mobile_snapshot` is a mobile's alone: this is what an item is called and looks like.
            let _ = writeln!(
                out,
                "{s} {:?} {:?}",
                self.entity_name(s),
                self.item_stack(s)
            );
            let _ = writeln!(out, "{s} {}", self.explorer_view(s));
        }
        let characters = self.characters();
        let _ = writeln!(out, "characters {characters:?}");
        let mut accounts: Vec<u64> = characters.iter().map(|(_, c)| c.account).collect();
        accounts.sort_unstable();
        accounts.dedup();
        for account in accounts {
            let _ = writeln!(out, "account {account} {:?}", self.characters_of(account));
            let _ = writeln!(out, "epitaphs {:?}", self.epitaphs_of(account));
        }
        let _ = writeln!(out, "creatures {:?}", self.creatures());
        let _ = writeln!(out, "downed {:?}", self.downed_mobiles());
        let _ = writeln!(out, "{}", self.labyrinth_view());
        let _ = writeln!(out, "narrow_passages {:?}", self.narrow_passages());
        let _ = writeln!(out, "grid {} entries", self.grid.len());
        out
    }
}
