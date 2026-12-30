//! The Labyrinth's cycle (RFC-0033 §2–3): the cycle itself, the Blue and Red portals on the
//! Dimensional Plaza, the rule of each floor, and how each explorer came in.
//!
//! Invariant 1 of RFC-0033 lives here: a cycle opens both plaza portals onto the same first
//! floor, and the floor has one expulsion tick for everyone, whichever portal they took.
//! Times arrive as arguments (the shard's tick), so a replayed command does the same thing.

use super::*;
use crate::components::{
    BLUE_CLOSES_TICKS, CycleEntry, DESCENT_OPENS_TICKS, FIXED_WEIGHT, FLOOR1_EXPULSION_TICKS,
    FLOOR2_EXPULSION_TICKS, FloorRule, LabyrinthCycle, PortalGate, PortalKind, RED_CLOSES_TICKS,
    RED_OPENS_TICKS,
};

/// The art of a portal: the moongate's.
pub const PORTAL_GRAPHIC: u16 = 0x0F6C;
/// The hue of the Blue portal.
pub const BLUE_PORTAL_HUE: u16 = 0x0063;
/// The hue of the Red portal.
pub const RED_PORTAL_HUE: u16 = 0x0021;

/// The hue of a way down to the next floor (provisional, RFC-0033 §3.3).
pub const DESCENT_HUE: u16 = 0x0489;

/// The hue of a rift.
pub const RIFT_PORTAL_HUE: u16 = 0x0485;
/// The hue of both ends of the way out of a rift.
pub const RIFT_EXIT_HUE: u16 = 0x0481;

/// Where a new cycle puts its two portals (RFC-0033 §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LabyrinthStart {
    /// Which cycle: greater than every cycle before it.
    pub cycle_id: u64,
    /// The facet of the Dimensional Plaza.
    pub plaza: Facet,
    /// Where the Blue portal stands.
    pub blue_at: Point3D,
    /// Where the Red portal stands.
    pub red_at: Point3D,
    /// What the first floor is dug from ([`LabyrinthCycle::floor1_seed`]).
    pub floor1_seed: u64,
}

/// Floor `floor` of the Labyrinth: facet `floor` (RFC-0033 §1), if there is one.
#[must_use]
pub fn floor_facet(floor: u8) -> Option<Facet> {
    if floor == 0 {
        return None;
    }
    Facet::from_id(floor)
}

impl EcsrWorld {
    /// Every Labyrinth cycle, by serial.
    #[must_use]
    pub fn labyrinth_cycles(&self) -> Vec<(Serial, LabyrinthCycle)> {
        let mut out = Vec::new();
        self.queries
            .labyrinth_cycles
            .each(|(serial, cycle)| out.push((serial.0, cycle.clone())));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// The cycle running now, if any.
    #[must_use]
    pub fn active_cycle(&self) -> Option<(Serial, LabyrinthCycle)> {
        let mut active = None;
        self.queries.labyrinth_cycles.each(|(serial, cycle)| {
            if cycle.active {
                active = Some((serial.0, cycle.clone()));
            }
        });
        active
    }

    /// The cycle running now, if any, keeps the place where `mobile` falls if that is on its
    /// first floor.
    pub(super) fn mourn(&mut self, mobile: Serial) {
        let Some((facet, at)) = self.entity_placement(mobile) else {
            return;
        };
        if floor_facet(1) != Some(facet) {
            return;
        }
        if let Some((serial, mut cycle)) = self.active_cycle()
            && let Ok(id) = self.lookup_id(serial)
        {
            cycle.fallen.push(at);
            self.set_component(serial, id, SnapshotComponent::LabyrinthCycle(cycle));
        }
    }

    /// Every portal standing in the world, by serial.
    #[must_use]
    pub fn portal_gates(&self) -> Vec<(Serial, PortalGate)> {
        let mut out = Vec::new();
        self.queries
            .portal_gates
            .each(|(serial, gate)| out.push((serial.0, *gate)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// The portal `serial` is, if it is one.
    #[must_use]
    pub fn portal_gate(&self, serial: Serial) -> Option<PortalGate> {
        let id = self.by_serial.get(&serial)?;
        self.world
            .entity_from_id(*id)
            .try_get::<&PortalGate>(|gate| *gate)
    }

    /// The rule of every Labyrinth floor, by serial.
    #[must_use]
    pub fn floor_rules(&self) -> Vec<(Serial, FloorRule)> {
        let mut out = Vec::new();
        self.queries
            .floor_rules
            .each(|(serial, rule)| out.push((serial.0, *rule)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// The rule of the floor on `facet`, if it is a Labyrinth floor.
    #[must_use]
    pub fn floor_rule(&self, facet: Facet) -> Option<(Serial, FloorRule)> {
        self.floor_rules()
            .into_iter()
            .find(|(_, rule)| floor_facet(rule.floor_number) == Some(facet))
    }

    /// How `mobile` entered the Labyrinth, if it did and has not been expelled since.
    #[must_use]
    pub fn cycle_entry(&self, mobile: Serial) -> Option<CycleEntry> {
        let id = self.by_serial.get(&mobile)?;
        self.world
            .entity_from_id(*id)
            .try_get::<&CycleEntry>(|entry| *entry)
    }

    /// Opens cycle `start.cycle_id` at tick `now` (RFC-0033 §2.2): the Blue portal opens at
    /// once until [`BLUE_CLOSES_TICKS`], the Red one waits for [`RED_OPENS_TICKS`] and closes
    /// at [`RED_CLOSES_TICKS`], both onto the first floor, which expels everyone at
    /// [`FLOOR1_EXPULSION_TICKS`]. Returns the cycle's serial.
    ///
    /// # Errors
    /// An error if a cycle is running, `cycle_id` is not greater than every earlier cycle's,
    /// or a portal's tile lies off the plaza's facet; nothing changes then.
    pub fn start_labyrinth_cycle(
        &mut self,
        start: LabyrinthStart,
        now: u64,
    ) -> Result<Serial, EcsrError> {
        let cycles = self.labyrinth_cycles();
        if let Some((_, cycle)) = cycles.iter().find(|(_, cycle)| cycle.active) {
            return Err(DungeonRefusal::CycleRunning(cycle.cycle_id).into());
        }
        if let Some(last) = cycles.iter().map(|(_, cycle)| cycle.cycle_id).max()
            && start.cycle_id <= last
        {
            return Err(DungeonRefusal::CycleNotNew {
                cycle_id: start.cycle_id,
                last,
            }
            .into());
        }
        self.facet_entity(start.plaza, start.blue_at)?;
        self.facet_entity(start.plaza, start.red_at)?;
        let floor = floor_facet(1).ok_or(DungeonRefusal::NoSuchFloor(1))?;
        let expulsion = now.saturating_add(FLOOR1_EXPULSION_TICKS);

        let serial = self.serials.alloc_social()?;
        let id = self.spawn_social_entity(serial, None);
        self.set_component(
            serial,
            id,
            SnapshotComponent::LabyrinthCycle(LabyrinthCycle {
                cycle_id: start.cycle_id,
                start_tick: now,
                floor1_expulsion_tick: expulsion,
                floor1_seed: start.floor1_seed,
                fallen: Vec::new(),
                active: true,
            }),
        );
        let rule = FloorRule {
            floor_number: 1,
            resets_on_cycle: true,
            expulsion_tick: expulsion,
        };
        match self.floor_rule(floor) {
            Some((rule_serial, _)) => {
                let rule_id = self.lookup_id(rule_serial)?;
                self.set_component(rule_serial, rule_id, SnapshotComponent::FloorRule(rule));
            }
            None => {
                let rule_serial = self.serials.alloc_social()?;
                let rule_id = self.spawn_social_entity(rule_serial, None);
                self.set_component(rule_serial, rule_id, SnapshotComponent::FloorRule(rule));
            }
        }
        for (kind, at, hue, opens, closes) in [
            (
                PortalKind::Blue,
                start.blue_at,
                BLUE_PORTAL_HUE,
                now,
                now.saturating_add(BLUE_CLOSES_TICKS),
            ),
            (
                PortalKind::Red,
                start.red_at,
                RED_PORTAL_HUE,
                now.saturating_add(RED_OPENS_TICKS),
                now.saturating_add(RED_CLOSES_TICKS),
            ),
        ] {
            let name = match kind {
                PortalKind::Blue => "a blue portal",
                _ => "a red portal",
            };
            let gate = PortalGate {
                kind,
                opens_tick: opens,
                closes_tick: closes,
                target_facet: floor,
                random_arrival: true,
                open: opens <= now,
            };
            self.stand_portal((name, hue), gate, start.plaza, at)?;
        }
        Ok(serial)
    }

    /// Puts the portal `gate`, with its name and hue, at `at` on `facet`. Returns its item.
    fn stand_portal(
        &mut self,
        (name, hue): (&str, u16),
        gate: PortalGate,
        facet: Facet,
        at: Point3D,
    ) -> Result<Serial, EcsrError> {
        let portal = self.spawn_item(name, None, Some(PORTAL_GRAPHIC))?;
        let id = self.lookup_id(portal)?;
        self.set_component(portal, id, SnapshotComponent::Hue(Hue(hue)));
        self.set_component(portal, id, SnapshotComponent::PortalGate(gate));
        self.place_item_on_ground(portal, facet, at)?;
        Ok(portal)
    }

    /// A way down to the second floor stands at `at` on the first floor, for the running cycle
    /// (RFC-0033 §2.2): closed until [`DESCENT_OPENS_TICKS`] into the cycle, when its clock
    /// opens it (`world/systems.rs`), and gone with the first floor's expulsion. Returns it.
    ///
    /// # Errors
    /// An error if no cycle is running or `at` lies off the first floor; nothing changes then.
    pub fn stand_descent(&mut self, at: Point3D) -> Result<Serial, EcsrError> {
        let (_, cycle) = self.active_cycle().ok_or(DungeonRefusal::NoCycle)?;
        let floor = floor_facet(1).ok_or(DungeonRefusal::NoSuchFloor(1))?;
        let below = floor_facet(2).ok_or(DungeonRefusal::NoSuchFloor(2))?;
        self.facet_entity(floor, at)?;
        let gate = PortalGate {
            kind: PortalKind::Descent,
            opens_tick: cycle.start_tick.saturating_add(DESCENT_OPENS_TICKS),
            closes_tick: cycle.floor1_expulsion_tick,
            target_facet: below,
            random_arrival: true,
            open: false,
        };
        self.stand_portal(("a way down", DESCENT_HUE), gate, floor, at)
    }

    /// The lower end of a way down stands at `at` on the second floor, for the running cycle
    /// (RFC-0045 §4): it leads back up to the first floor, opens and closes with the ways down
    /// ([`Self::stand_descent`]) and goes with them. Until then the floor may still hold an
    /// earlier cycle's explorers, whom [`Self::enter_portal`] lets through no portal of this
    /// one. Returns it.
    ///
    /// # Errors
    /// An error if no cycle is running or `at` lies off the second floor; nothing changes then.
    pub fn stand_ascent(&mut self, at: Point3D) -> Result<Serial, EcsrError> {
        let (_, cycle) = self.active_cycle().ok_or(DungeonRefusal::NoCycle)?;
        let above = floor_facet(1).ok_or(DungeonRefusal::NoSuchFloor(1))?;
        let floor = floor_facet(2).ok_or(DungeonRefusal::NoSuchFloor(2))?;
        self.facet_entity(floor, at)?;
        let gate = PortalGate {
            kind: PortalKind::Ascent,
            opens_tick: cycle.start_tick.saturating_add(DESCENT_OPENS_TICKS),
            closes_tick: cycle.floor1_expulsion_tick,
            target_facet: above,
            random_arrival: true,
            open: false,
        };
        self.stand_portal(("a way back up", DESCENT_HUE), gate, floor, at)
    }

    /// The floor on `facet`, below the first, takes the running cycle's explorers: its rule
    /// expels them at the cycle's start plus the floor's hours (RFC-0033 §2.2), whenever they
    /// came down. While the rule of an earlier cycle stands, nobody else goes down.
    fn hold_floor(&mut self, facet: Facet) -> Result<(), EcsrError> {
        let (_, cycle) = self.active_cycle().ok_or(DungeonRefusal::NoCycle)?;
        let floor_number = facet.id();
        if floor_facet(floor_number) != Some(facet) || floor_number != 2 {
            return Err(DungeonRefusal::NotAFloor(facet).into());
        }
        let rule = FloorRule {
            floor_number,
            resets_on_cycle: true,
            expulsion_tick: cycle.start_tick.saturating_add(FLOOR2_EXPULSION_TICKS),
        };
        match self.floor_rule(facet) {
            Some((_, held)) if held == rule => Ok(()),
            Some((_, held)) => Err(DungeonRefusal::FloorHeld {
                facet,
                expulsion_tick: held.expulsion_tick,
            }
            .into()),
            None => {
                let serial = self.serials.alloc_social()?;
                let id = self.spawn_social_entity(serial, None);
                self.set_component(serial, id, SnapshotComponent::FloorRule(rule));
                Ok(())
            }
        }
    }

    /// Every portal of `kind` standing in the world, by serial.
    #[must_use]
    pub fn portals_of(&self, kind: PortalKind) -> Vec<Serial> {
        let gates = self.portal_gates().into_iter();
        gates
            .filter(|(_, gate)| gate.kind == kind)
            .map(|(portal, _)| portal)
            .collect()
    }

    /// Opens or closes `portal` (the shard does it on the portal's ticks).
    ///
    /// # Errors
    /// An error if `portal` is not a portal or is already in that state.
    pub fn set_portal_open(&mut self, portal: Serial, open: bool) -> Result<(), EcsrError> {
        let id = self.lookup_id(portal)?;
        let mut gate = self
            .portal_gate(portal)
            .ok_or(DungeonRefusal::NotAPortal(portal))?;
        if gate.open == open {
            return Err(DungeonRefusal::PortalAlready { portal, open }.into());
        }
        if open && gate.kind == PortalKind::Descent {
            self.hold_floor(gate.target_facet)?;
        }
        gate.open = open;
        self.set_component(portal, id, SnapshotComponent::PortalGate(gate));
        Ok(())
    }

    /// `mobile` walks through the open `portal` at tick `now` and arrives at `dest` on the
    /// floor it leads to (RFC-0033 §2.2). Through a plaza portal (Blue or Red) it enters the
    /// running cycle, which records how ([`CycleEntry`]); a way down, back up or into a rift
    /// keeps that record and needs it. The way out of a rift (RFC-0043 §6) asks for nothing but to be
    /// awake: the dead walk out of it too.
    ///
    /// # Errors
    /// An error if `mobile` cannot act or is held, `portal` is not an open portal, no cycle is running,
    /// `mobile` entered this cycle already (plaza portal) or never did (any other way in), or
    /// `dest` lies off the floor; nothing changes then.
    pub fn enter_portal(
        &mut self,
        mobile: Serial,
        portal: Serial,
        dest: Point3D,
        now: u64,
    ) -> Result<(), EcsrError> {
        let way_out = self
            .portal_gate(portal)
            .is_some_and(|gate| gate.kind == PortalKind::RiftExit);
        let id = if way_out {
            self.require_awake(mobile)?
        } else {
            self.require_standing(mobile)?
        };
        // Whoever is held takes no step, and this is one (RFC-0041 §3).
        if self.grappled_by(mobile).is_some() {
            return Err(EcsrError::Grappled(mobile));
        }
        let gate = self
            .portal_gate(portal)
            .ok_or(DungeonRefusal::NotAPortal(portal))?;
        if !gate.open {
            return Err(DungeonRefusal::PortalClosed(portal).into());
        }
        let (_, cycle) = self.active_cycle().ok_or(DungeonRefusal::NoCycle)?;
        let entry = self
            .cycle_entry(mobile)
            .filter(|entry| entry.cycle_id == cycle.cycle_id);
        let through_plaza = matches!(gate.kind, PortalKind::Blue | PortalKind::Red);
        match (through_plaza, entry) {
            (true, Some(_)) => {
                return Err(DungeonRefusal::AlreadyEntered {
                    mobile,
                    cycle_id: cycle.cycle_id,
                }
                .into());
            }
            (false, None) if !way_out => return Err(DungeonRefusal::NotInCycle(mobile).into()),
            _ => {}
        }
        self.facet_entity(gate.target_facet, dest)?;
        if through_plaza {
            self.set_component(
                mobile,
                id,
                SnapshotComponent::CycleEntry(CycleEntry {
                    cycle_id: cycle.cycle_id,
                    portal: gate.kind,
                    entered_tick: now,
                }),
            );
            if self.is_explorer(mobile) {
                let mut progress = self.explorer_progress(mobile)?;
                progress.cycles_entered = progress.cycles_entered.saturating_add(1);
                self.set_component(mobile, id, SnapshotComponent::ExplorerProgress(progress));
            }
        }
        self.set_mobile_position(mobile, gate.target_facet, dest)
    }

    /// Closes the floor on `facet` at tick `now`: every player on it (a character, or a guest who
    /// came in through a portal) is sent to `to` on `to_facet`, leaves the cycle (RFC-0033 §1,
    /// §2.2) and is out of every fight: Rafdonia's law would weigh the next blow (Invariant 5).
    /// Expelling the first floor ends the running cycle and takes its portals away, both ends of
    /// its ways down too; whoever went down stays on the second floor until that floor's own expulsion,
    /// which takes the floor's rule away. Creatures and what lies on the ground stay until the
    /// shard clears the floor ([`Self::clear_floor`]). What anybody lifted there and still has on
    /// the cursor is theirs to keep: put back, it lands at their feet and not on the floor that is
    /// about to be cleared. Returns the players sent back, by serial.
    ///
    /// # Errors
    /// An error if `facet` is not a Labyrinth floor, its expulsion tick has not come, or `to`
    /// lies off `to_facet`; nothing changes then.
    pub fn expel_floor(
        &mut self,
        facet: Facet,
        to_facet: Facet,
        to: Point3D,
        now: u64,
    ) -> Result<Vec<Serial>, EcsrError> {
        let (_, rule) = self
            .floor_rule(facet)
            .ok_or(DungeonRefusal::NotAFloor(facet))?;
        if now < rule.expulsion_tick {
            return Err(DungeonRefusal::TooSoonToExpel {
                facet,
                expulsion_tick: rule.expulsion_tick,
            }
            .into());
        }
        self.facet_entity(to_facet, to)?;
        let expelled: Vec<Serial> = self
            .by_serial
            .iter()
            .filter(|&(_, id)| {
                let mobile = self.world.entity_from_id(*id);
                mobile.has(PlayerCharacter::id())
                    || (mobile.has(CycleEntry::id()) && !mobile.has(Creature::id()))
            })
            .map(|(&player, _)| player)
            .filter(|&player| {
                self.mobile_snapshot(player)
                    .is_ok_and(|snapshot| snapshot.facet == facet)
            })
            .collect();
        for &character in &expelled {
            let id = self.lookup_id(character)?;
            self.remove_component(character, id, ComponentKind::CycleEntry);
            self.set_mobile_position(character, to_facet, to)?;
        }
        self.forget_lifted_from(facet)?;
        for (fighter, target) in self.combatants() {
            if expelled.contains(&fighter) || expelled.contains(&target) {
                self.set_combatant(fighter, None)?;
            }
        }
        if rule.floor_number != 1 {
            if let Some((rule_serial, _)) = self.floor_rule(facet) {
                self.despawn(rule_serial)?;
            }
        } else if let Some((cycle_serial, mut cycle)) = self.active_cycle() {
            cycle.active = false;
            let cycle_id = self.lookup_id(cycle_serial)?;
            self.set_component(
                cycle_serial,
                cycle_id,
                SnapshotComponent::LabyrinthCycle(cycle),
            );
            for (gate, portal) in self.portal_gates() {
                if matches!(
                    portal.kind,
                    PortalKind::Blue
                        | PortalKind::Red
                        | PortalKind::Descent
                        | PortalKind::Ascent
                        | PortalKind::Rift
                        | PortalKind::RiftExit
                ) {
                    self.despawn(gate)?;
                }
            }
        }
        Ok(expelled)
    }

    /// Whatever is on a cursor and was lifted off the ground of `facet`, or out of something lying
    /// there, has no place to go back to: a rollback puts it at its holder's feet.
    fn forget_lifted_from(&mut self, facet: Facet) -> Result<(), EcsrError> {
        let held: Vec<(Serial, Entity)> = self
            .by_serial
            .iter()
            .filter(|&(_, id)| self.world.entity_from_id(*id).has(LiftOrigin::id()))
            .map(|(&item, &id)| (item, id))
            .collect();
        for (item, id) in held {
            let from = match self.lift_origin(item)? {
                Some(LiftOrigin::Ground { .. }) => self.facet_of_entity(id),
                Some(LiftOrigin::Container { container }) => match self.item_root(container) {
                    Ok(ItemRoot::Ground { facet, .. }) => Some(facet),
                    _ => None,
                },
                Some(LiftOrigin::Equipped { .. }) | None => None,
            };
            if from == Some(facet) {
                self.remove_component(item, id, ComponentKind::LiftOrigin);
            }
        }
        Ok(())
    }

    /// What a cycle leaves on the ground of `facet`, corpses, terrain marks and pieces of
    /// barriers too, by serial: all but portals and other things of [`FIXED_WEIGHT`].
    #[must_use]
    pub fn loose_on(&self, facet: Facet) -> Vec<Serial> {
        let loose = |item: &Serial| {
            self.lookup_id(*item).is_ok_and(|id| {
                let item = self.world.entity_from_id(id);
                !item.has(PortalGate::id())
                    && (item.owns(Barrier::id())
                        || item.try_get::<&Weight>(|w| w.0) != Some(FIXED_WEIGHT))
            })
        };
        let mut lay = self.items_in_range(facet, Point3D::new(0, 0, 0), u16::MAX);
        lay.retain(loose);
        lay.sort_unstable();
        lay
    }

    /// Takes away what lies loose on the Labyrinth floor on `facet` ([`Self::loose_on`]) and
    /// everything in it (RFC-0033 §1).
    ///
    /// # Errors
    /// An error if `facet` is not a Labyrinth floor; nothing changes then.
    pub fn clear_floor(&mut self, facet: Facet) -> Result<(), EcsrError> {
        if floor_facet(facet.id()) != Some(facet) {
            return Err(DungeonRefusal::NotAFloor(facet).into());
        }
        for item in self.loose_on(facet) {
            self.despawn_with_contents(item)?;
        }
        Ok(())
    }

    /// The explorer `explorer`, in the running cycle on a Labyrinth floor, offers `cost` magic
    /// stones (the units `paid`) and a rift opens at `at` beside it (RFC-0033 §1): a way into
    /// a place of the same floor that closes with the floor's expulsion, or sooner when the
    /// shard closes it. One rift stands open at a time, and the way out of the last one
    /// ([`Self::open_rift_exit`]) goes. Returns the rift.
    ///
    /// # Errors
    /// An error if `explorer` cannot act, is not in the running cycle or on a floor, a rift
    /// stands open, or `paid` is not exactly `cost` magic stones it carries; nothing changes.
    pub fn open_rift(
        &mut self,
        explorer: Serial,
        at: Point3D,
        cost: u32,
        paid: &[UnitsTaken],
        now: u64,
    ) -> Result<Serial, EcsrError> {
        self.require_standing(explorer)?;
        let (_, cycle) = self.active_cycle().ok_or(DungeonRefusal::NoCycle)?;
        if self
            .cycle_entry(explorer)
            .is_none_or(|entry| entry.cycle_id != cycle.cycle_id)
        {
            return Err(DungeonRefusal::NotInCycle(explorer).into());
        }
        let facet = self.mobile_snapshot(explorer)?.facet;
        let (_, rule) = self
            .floor_rule(facet)
            .ok_or(DungeonRefusal::NotAFloor(facet))?;
        if let Some(&open) = self.portals_of(PortalKind::Rift).first() {
            return Err(DungeonRefusal::RiftOpen(open).into());
        }
        self.facet_entity(facet, at)?;
        self.take_stones(explorer, cost, paid)?;
        for end in self.portals_of(PortalKind::RiftExit) {
            self.despawn(end)?;
        }
        let gate = PortalGate {
            kind: PortalKind::Rift,
            opens_tick: now,
            closes_tick: rule.expulsion_tick,
            target_facet: facet,
            random_arrival: true,
            open: true,
        };
        self.stand_portal(("a rift", RIFT_PORTAL_HUE), gate, facet, at)
    }

    /// The rift `portal` closes and is gone: its guardian fell (RFC-0033 §1).
    ///
    /// # Errors
    /// An error if `portal` is not a rift.
    pub fn close_rift(&mut self, portal: Serial) -> Result<(), EcsrError> {
        if self
            .portal_gate(portal)
            .is_none_or(|gate| gate.kind != PortalKind::Rift)
        {
            return Err(DungeonRefusal::NotARift(portal).into());
        }
        self.despawn(portal)
    }

    /// The way out of the rift whose guardian fell opens on the floor on `facet` at tick `now`
    /// (RFC-0043 §6): an open portal at `at`, inside the rift's place, and its other end at
    /// `far_end`, which never opens. Both stand until the floor's expulsion or the next
    /// [`Self::open_rift`]; ones that stood already go. Returns the end at `at`.
    ///
    /// # Errors
    /// An error if no cycle is running, `facet` is not a Labyrinth floor, a rift stands open, or
    /// either end lies off the floor; nothing changes then.
    pub fn open_rift_exit(
        &mut self,
        facet: Facet,
        at: Point3D,
        far_end: Point3D,
        now: u64,
    ) -> Result<Serial, EcsrError> {
        self.active_cycle().ok_or(DungeonRefusal::NoCycle)?;
        let (_, rule) = self
            .floor_rule(facet)
            .ok_or(DungeonRefusal::NotAFloor(facet))?;
        if let Some(&open) = self.portals_of(PortalKind::Rift).first() {
            return Err(DungeonRefusal::RiftOpen(open).into());
        }
        self.facet_entity(facet, at)?;
        self.facet_entity(facet, far_end)?;
        for end in self.portals_of(PortalKind::RiftExit) {
            self.despawn(end)?;
        }
        let closes_tick = rule.expulsion_tick.max(now);
        let gate = PortalGate {
            kind: PortalKind::RiftExit,
            opens_tick: now,
            closes_tick,
            target_facet: facet,
            random_arrival: false,
            open: true,
        };
        // It opens as it closes, so its clock never opens it (`world/systems.rs`).
        let shut = PortalGate {
            opens_tick: closes_tick,
            open: false,
            ..gate
        };
        let look = ("a way out of the rift", RIFT_EXIT_HUE);
        let exit = self.stand_portal(look, gate, facet, at)?;
        self.stand_portal(look, shut, facet, far_end)?;
        Ok(exit)
    }

    /// What the Labyrinth queries say, for [`Self::query_view`].
    pub(super) fn labyrinth_view(&self) -> String {
        format!(
            "labyrinth {:?} {:?} {:?} {:?}",
            self.labyrinth_cycles(),
            self.active_cycle(),
            self.portal_gates(),
            self.floor_rules(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::LabyrinthCmd;

    const PLAZA: Point3D = Point3D::new(3584, 2048, 0);

    fn start(cycle_id: u64) -> LabyrinthStart {
        LabyrinthStart {
            cycle_id,
            plaza: Facet::Felucca,
            blue_at: PLAZA,
            red_at: Point3D::new(PLAZA.x + 4, PLAZA.y, 0),
            floor1_seed: 7,
        }
    }

    /// `mobile` falls until it is dead for good.
    fn lose(w: &mut EcsrWorld, mobile: Serial, now: u64) {
        while w.permadead(mobile).is_none() {
            w.knock_out(mobile, None, now, now)
                .unwrap_or_else(|e| panic!("knock out: {e}"));
            if w.downed(mobile).is_some() {
                w.revive_downed(mobile, mobile, now)
                    .unwrap_or_else(|e| panic!("wake: {e}"));
            }
        }
    }

    #[test]
    fn only_a_floor_is_cleared() {
        let mut w = EcsrWorld::new();
        let at = Point3D::new(300, 960, 0);
        let floor = floor_facet(1).unwrap_or_else(|| panic!("floor 1"));
        for facet in [Facet::Felucca, floor] {
            w.spawn_ground_item("IronLongsword", facet, at, 1, None)
                .unwrap_or_else(|e| panic!("sword: {e}"));
        }
        assert!(matches!(
            w.clear_floor(Facet::Felucca),
            Err(EcsrError::Dungeon(DungeonRefusal::NotAFloor(
                Facet::Felucca
            )))
        ));
        w.start_labyrinth_cycle(start(1), 10)
            .unwrap_or_else(|e| panic!("start: {e}"));
        let way = w
            .stand_descent(at)
            .unwrap_or_else(|e| panic!("a way down: {e}"));
        w.clear_floor(floor)
            .unwrap_or_else(|e| panic!("clear: {e}"));
        assert_eq!(w.items_in_range(Facet::Felucca, at, 0).len(), 1);
        assert_eq!(w.items_in_range(floor, at, 0), [way], "portals stay");
    }

    #[test]
    fn a_cycle_keeps_where_explorers_died_for_good_on_its_first_floor() {
        let mut w = EcsrWorld::new();
        let floor = floor_facet(1).unwrap_or_else(|| panic!("floor 1"));
        let (here, there) = (Point3D::new(300, 960, 0), Point3D::new(1024, 1700, 0));
        let fallen = |w: &EcsrWorld| {
            let cycles = w.labyrinth_cycles().into_iter();
            cycles.map(|(_, cycle)| cycle.fallen).collect::<Vec<_>>()
        };
        let place = |w: &mut EcsrWorld, name: &str, facet: Facet, at: Point3D| {
            let explorer = explorer(w, name);
            w.set_mobile_position(explorer, facet, at)
                .unwrap_or_else(|e| panic!("place {name}: {e}"));
            explorer
        };
        let early = place(&mut w, "Early", floor, here);
        lose(&mut w, early, 5);
        w.start_labyrinth_cycle(start(1), 10)
            .unwrap_or_else(|e| panic!("start: {e}"));
        let above = place(&mut w, "Above", Facet::Felucca, PLAZA);
        lose(&mut w, above, 20);
        assert_eq!(fallen(&w), [vec![]], "neither before it nor elsewhere");

        let ann = place(&mut w, "Ann", floor, here);
        w.knock_out(ann, None, 30, 30)
            .unwrap_or_else(|e| panic!("knock out: {e}"));
        assert_eq!(fallen(&w), [vec![]], "whoever is out may still wake");
        w.revive_downed(ann, ann, 30)
            .unwrap_or_else(|e| panic!("wake: {e}"));
        lose(&mut w, ann, 31);
        let bob = place(&mut w, "Bob", floor, there);
        lose(&mut w, bob, 40);
        assert_eq!(fallen(&w), [vec![here, there]]);

        w.set_character_online(ann, false)
            .and_then(|()| w.delete_character(ann))
            .unwrap_or_else(|e| panic!("delete: {e}"));
        w.expel_floor(floor, Facet::Felucca, PLAZA, 144_010)
            .unwrap_or_else(|e| panic!("expel: {e}"));
        w.start_labyrinth_cycle(start(2), 150_000)
            .unwrap_or_else(|e| panic!("next cycle: {e}"));
        assert_eq!(fallen(&w), [vec![here, there], vec![]], "each its own");
    }

    fn explorer(w: &mut EcsrWorld, name: &str) -> Serial {
        let serial = w
            .spawn_character(1, 0, name, Facet::Felucca, PLAZA)
            .unwrap_or_else(|e| panic!("spawn {name}: {e}"));
        w.set_character_online(serial, true)
            .unwrap_or_else(|e| panic!("online {name}: {e}"));
        serial
    }

    fn refusal(err: EcsrError) -> DungeonRefusal {
        match err {
            EcsrError::Dungeon(refusal) => refusal,
            other => panic!("not a dungeon refusal: {other}"),
        }
    }

    fn gate_of(w: &EcsrWorld, kind: PortalKind) -> (Serial, PortalGate) {
        w.portal_gates()
            .into_iter()
            .find(|(_, gate)| gate.kind == kind)
            .unwrap_or_else(|| panic!("no {kind:?} portal"))
    }

    /// The floor is expelled to where the Blue portal stands, so no one may carry one off.
    #[test]
    fn a_portal_cannot_be_picked_up_or_thrown() {
        let mut w = EcsrWorld::new();
        w.start_labyrinth_cycle(start(1), 0)
            .unwrap_or_else(|e| panic!("start: {e}"));
        let ann = explorer(&mut w, "Ann");
        let (blue, _) = gate_of(&w, PortalKind::Blue);
        assert_eq!(w.lift_item(ann, blue), Err(EcsrError::NotLiftable(blue)));
        let to = Point3D::new(PLAZA.x + 2, PLAZA.y, 0);
        assert!(w.throw_target(ann, blue, to, 0).is_err());
        assert_eq!(w.ground_item(blue).map(|item| item.pos), Ok(PLAZA));
    }

    /// RFC-0033 §2.2: Blue 0..12 000, Red 60 000..72 000, both onto floor 1, which expels at
    /// 144 000; one instance, two portals, one expulsion tick (invariant 1).
    #[test]
    fn a_cycle_opens_two_portals_onto_one_floor_on_the_rfc_schedule() {
        assert_eq!(
            (
                BLUE_CLOSES_TICKS,
                RED_OPENS_TICKS,
                RED_CLOSES_TICKS,
                FLOOR1_EXPULSION_TICKS
            ),
            (12_000, 60_000, 72_000, 144_000)
        );
        let mut w = EcsrWorld::new();
        let x = 5_000;
        let cycle = w
            .start_labyrinth_cycle(start(1), x)
            .unwrap_or_else(|e| panic!("start: {e}"));
        let (serial, running) = w.active_cycle().unwrap_or_else(|| panic!("no cycle"));
        assert_eq!(serial, cycle);
        assert_eq!(
            running,
            LabyrinthCycle {
                cycle_id: 1,
                start_tick: x,
                floor1_expulsion_tick: x + 144_000,
                floor1_seed: 7,
                fallen: Vec::new(),
                active: true,
            }
        );
        let (_, blue) = gate_of(&w, PortalKind::Blue);
        let (_, red) = gate_of(&w, PortalKind::Red);
        assert_eq!(
            (blue.opens_tick, blue.closes_tick, blue.open),
            (x, x + 12_000, true)
        );
        assert_eq!(
            (red.opens_tick, red.closes_tick, red.open),
            (x + 60_000, x + 72_000, false)
        );
        let floor = floor_facet(1).unwrap_or_else(|| panic!("floor 1"));
        assert_eq!(blue.target_facet, floor);
        assert_eq!(red.target_facet, floor, "one instance, two portals");
        let (_, rule) = w.floor_rule(floor).unwrap_or_else(|| panic!("no rule"));
        assert_eq!(rule.expulsion_tick, running.floor1_expulsion_tick);
        assert!(rule.resets_on_cycle);
        assert_eq!(
            refusal(
                w.start_labyrinth_cycle(start(2), x)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::CycleRunning(1),
            "one cycle at a time"
        );
    }

    #[test]
    fn pioneers_and_latecomers_share_the_floor_and_its_expulsion() {
        let mut w = EcsrWorld::new();
        let x = 0;
        w.start_labyrinth_cycle(start(1), x)
            .unwrap_or_else(|e| panic!("start: {e}"));
        let (pioneer, latecomer) = (explorer(&mut w, "Pioneer"), explorer(&mut w, "Late"));
        w.enlist_explorer(pioneer)
            .unwrap_or_else(|e| panic!("enlist: {e}"));
        let (blue, _) = gate_of(&w, PortalKind::Blue);
        let (red, _) = gate_of(&w, PortalKind::Red);
        let floor = floor_facet(1).unwrap_or_else(|| panic!("floor 1"));
        let inside = Point3D::new(100, 100, 0);
        w.enter_portal(pioneer, blue, inside, x + 10)
            .unwrap_or_else(|e| panic!("blue: {e}"));
        assert_eq!(
            refusal(
                w.enter_portal(latecomer, red, inside, x + 10)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::PortalClosed(red)
        );
        assert_eq!(
            refusal(
                w.enter_portal(pioneer, blue, inside, x + 20)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::AlreadyEntered {
                mobile: pioneer,
                cycle_id: 1
            }
        );
        w.set_portal_open(blue, false)
            .unwrap_or_else(|e| panic!("close blue: {e}"));
        w.set_portal_open(red, true)
            .unwrap_or_else(|e| panic!("open red: {e}"));
        w.enter_portal(latecomer, red, inside, x + 60_000)
            .unwrap_or_else(|e| panic!("red: {e}"));
        let entry = |m| w.cycle_entry(m).map(|e| (e.portal, e.entered_tick));
        assert_eq!(entry(pioneer), Some((PortalKind::Blue, x + 10)));
        assert_eq!(entry(latecomer), Some((PortalKind::Red, x + 60_000)));
        for m in [pioneer, latecomer] {
            assert_eq!(w.mobile_snapshot(m).map(|s| s.facet).ok(), Some(floor));
        }
        assert_eq!(
            w.explorer_progress(pioneer).map(|p| p.cycles_entered).ok(),
            Some(1),
            "an enlisted explorer counts one residence cycle"
        );
        assert!(
            !w.is_explorer(latecomer),
            "nothing to count for the latecomer"
        );

        assert!(matches!(
            refusal(
                w.expel_floor(floor, Facet::Felucca, PLAZA, x + 143_999)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::TooSoonToExpel { .. }
        ));
        let expelled = w
            .expel_floor(floor, Facet::Felucca, PLAZA, x + 144_000)
            .unwrap_or_else(|e| panic!("expel: {e}"));
        assert_eq!(expelled, vec![pioneer, latecomer]);
        for m in [pioneer, latecomer] {
            assert_eq!(
                w.mobile_snapshot(m).map(|s| (s.facet, s.pos)).ok(),
                Some((Facet::Felucca, PLAZA))
            );
            assert_eq!(w.cycle_entry(m), None);
        }
        assert_eq!(
            w.active_cycle(),
            None,
            "the cycle ends with its first floor"
        );
        assert!(w.portal_gates().is_empty(), "its portals are gone");
        w.start_labyrinth_cycle(start(2), x + 200_000)
            .unwrap_or_else(|e| panic!("next cycle: {e}"));
        assert_eq!(w.floor_rules().len(), 1, "floor 1 keeps one rule");
        assert_eq!(
            w.floor_rule(floor).map(|(_, rule)| rule.expulsion_tick),
            Some(x + 200_000 + 144_000)
        );
    }

    #[test]
    fn whoever_is_held_enters_no_portal() {
        let mut w = EcsrWorld::new();
        w.start_labyrinth_cycle(start(1), 0)
            .unwrap_or_else(|e| panic!("start: {e}"));
        let (ann, bob) = (explorer(&mut w, "Ann"), explorer(&mut w, "Bob"));
        let (blue, _) = gate_of(&w, PortalKind::Blue);
        w.grapple(ann, bob).unwrap_or_else(|e| panic!("hold: {e}"));
        let before = w.snapshot();
        let inside = Point3D::new(100, 100, 0);
        assert_eq!(
            w.enter_portal(bob, blue, inside, 10),
            Err(EcsrError::Grappled(bob))
        );
        assert_eq!(
            w.snapshot(),
            before,
            "nothing changed, the hold least of all"
        );
        w.let_go(ann).unwrap_or_else(|e| panic!("let go: {e}"));
        w.enter_portal(bob, blue, inside, 11)
            .unwrap_or_else(|e| panic!("blue: {e}"));
    }

    #[test]
    fn the_labyrinth_survives_a_snapshot() {
        let mut w = EcsrWorld::new();
        w.start_labyrinth_cycle(start(1), 7)
            .unwrap_or_else(|e| panic!("start: {e}"));
        let pioneer = explorer(&mut w, "Pioneer");
        let (blue, _) = gate_of(&w, PortalKind::Blue);
        w.enter_portal(pioneer, blue, Point3D::new(10, 10, 0), 8)
            .unwrap_or_else(|e| panic!("blue: {e}"));
        let restored =
            EcsrWorld::from_snapshot(&w.snapshot()).unwrap_or_else(|e| panic!("restore: {e}"));
        assert_eq!(restored.snapshot(), w.snapshot());
        assert_eq!(restored.labyrinth_view(), w.labyrinth_view());
        assert_eq!(restored.cycle_entry(pioneer), w.cycle_entry(pioneer));
    }

    #[test]
    fn an_offering_opens_one_rift_that_closes_with_its_guardian_or_the_floor() {
        let mut w = EcsrWorld::new();
        let x = 0;
        w.start_labyrinth_cycle(start(1), x)
            .unwrap_or_else(|e| panic!("start: {e}"));
        let ann = explorer(&mut w, "Ann");
        w.enlist_explorer(ann)
            .unwrap_or_else(|e| panic!("enlist: {e}"));
        w.define_magic_stone("MagicStone", ("magic stone", 0x0F10, 0, 0), 9)
            .unwrap_or_else(|e| panic!("stone: {e}"));
        let pack = w
            .spawn_item("a backpack", None, Some(0x0E75))
            .unwrap_or_else(|e| panic!("pack: {e}"));
        w.equip_item(pack, ann, Layer::Backpack)
            .unwrap_or_else(|e| panic!("equip: {e}"));
        let pile = w
            .spawn_item_in("MagicStone", pack, Point3D::new(40, 40, 0), 450, None)
            .unwrap_or_else(|e| panic!("pile: {e}"));
        let paid = [UnitsTaken { pile, amount: 200 }];
        let at = Point3D::new(102, 100, 0);
        assert_eq!(
            refusal(
                w.open_rift(ann, at, 200, &paid, x + 20)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::NotInCycle(ann),
            "only from inside the cycle"
        );
        let (blue, _) = gate_of(&w, PortalKind::Blue);
        let floor = floor_facet(1).unwrap_or_else(|| panic!("floor 1"));
        w.enter_portal(ann, blue, Point3D::new(100, 100, 0), x + 10)
            .unwrap_or_else(|e| panic!("blue: {e}"));
        let rift = w
            .open_rift(ann, at, 200, &paid, x + 20)
            .unwrap_or_else(|e| panic!("offer: {e}"));
        let (_, gate) = gate_of(&w, PortalKind::Rift);
        assert!(gate.open);
        assert_eq!(gate.target_facet, floor);
        assert_eq!(gate.closes_tick, x + FLOOR1_EXPULSION_TICKS);
        assert_eq!(w.item_stack(pile).map(|s| s.amount).ok(), Some(250));
        assert_eq!(
            refusal(
                w.open_rift(ann, at, 200, &paid, x + 30)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::RiftOpen(rift),
            "one rift at a time"
        );
        assert_eq!(
            refusal(w.close_rift(blue).err().unwrap_or_else(|| panic!())),
            DungeonRefusal::NotARift(blue)
        );
        w.close_rift(rift).unwrap_or_else(|e| panic!("close: {e}"));
        assert!(w.portal_gate(rift).is_none(), "gone with its guardian");

        let again = w
            .open_rift(ann, at, 200, &paid, x + 40)
            .unwrap_or_else(|e| panic!("offer again: {e}"));
        w.expel_floor(floor, Facet::Felucca, PLAZA, x + FLOOR1_EXPULSION_TICKS)
            .unwrap_or_else(|e| panic!("expel: {e}"));
        assert!(w.portal_gate(again).is_none(), "gone with the floor");
    }

    const INSIDE: Point3D = Point3D::new(300, 300, 0);
    const OUTSIDE: Point3D = Point3D::new(102, 100, 0);

    /// Ann, an explorer in the running cycle with 200 magic stones: the units to offer.
    fn explorer_with_stones(w: &mut EcsrWorld) -> (Serial, [UnitsTaken; 1]) {
        w.start_labyrinth_cycle(start(1), 0)
            .unwrap_or_else(|e| panic!("start: {e}"));
        let ann = explorer(w, "Ann");
        w.enlist_explorer(ann)
            .unwrap_or_else(|e| panic!("enlist: {e}"));
        w.define_magic_stone("MagicStone", ("magic stone", 0x0F10, 0, 0), 9)
            .unwrap_or_else(|e| panic!("stone: {e}"));
        let pack = w
            .spawn_item("a backpack", None, Some(0x0E75))
            .unwrap_or_else(|e| panic!("pack: {e}"));
        w.equip_item(pack, ann, Layer::Backpack)
            .unwrap_or_else(|e| panic!("equip: {e}"));
        let pile = w
            .spawn_item_in("MagicStone", pack, Point3D::new(40, 40, 0), 200, None)
            .unwrap_or_else(|e| panic!("pile: {e}"));
        let (blue, _) = gate_of(w, PortalKind::Blue);
        w.enter_portal(ann, blue, Point3D::new(100, 100, 0), 10)
            .unwrap_or_else(|e| panic!("blue: {e}"));
        (ann, [UnitsTaken { pile, amount: 200 }])
    }

    /// RFC-0043 §6: the way out lets anyone awake out, the dead and whoever has no entry too,
    /// its other end lets nobody in, and its clock never opens that one.
    #[test]
    fn the_way_out_of_a_rift_only_leads_out() {
        let mut w = EcsrWorld::new();
        let (ann, _) = explorer_with_stones(&mut w);
        let floor = floor_facet(1).unwrap_or_else(|| panic!("floor 1"));
        let exit = w
            .open_rift_exit(floor, INSIDE, OUTSIDE, 20)
            .unwrap_or_else(|e| panic!("way out: {e}"));
        let ends = w.portals_of(PortalKind::RiftExit);
        assert_eq!(ends.len(), 2);
        let far = ends
            .into_iter()
            .find(|&end| end != exit)
            .unwrap_or_else(|| panic!("a far end"));
        let place = |w: &EcsrWorld, end| w.ground_item(end).map(|item| (item.facet, item.pos));
        assert_eq!(place(&w, exit), Ok((floor, INSIDE)));
        assert_eq!(place(&w, far), Ok((floor, OUTSIDE)));

        for tick in [20, 21, 60_000, FLOOR1_EXPULSION_TICKS - 1] {
            w.progress(tick, 0.05);
            for command in w.drain_pending_commands() {
                if let crate::GameCommand::Labyrinth(LabyrinthCmd::SetPortalState {
                    portal, ..
                }) = command
                {
                    assert!(portal != exit && portal != far, "at {tick}: {command:?}");
                }
            }
        }
        let refused = |w: &mut EcsrWorld, mobile, portal| {
            let gone = w.enter_portal(mobile, portal, OUTSIDE, 30);
            refusal(gone.err().unwrap_or_else(|| panic!("it went")))
        };
        assert_eq!(refused(&mut w, ann, far), DungeonRefusal::PortalClosed(far));
        w.enter_portal(ann, exit, OUTSIDE, 30)
            .unwrap_or_else(|e| panic!("out: {e}"));
        assert_eq!(w.mobile_snapshot(ann).map(|m| m.pos), Ok(OUTSIDE));

        let stray = explorer(&mut w, "Stray");
        w.knock_out(stray, None, 30, 50)
            .unwrap_or_else(|e| panic!("knock out: {e}"));
        assert_eq!(refused(&mut w, stray, exit), DungeonRefusal::Downed(stray));
        w.revive_downed(stray, stray, 50)
            .unwrap_or_else(|e| panic!("wake: {e}"));
        w.kill(stray).unwrap_or_else(|e| panic!("kill: {e}"));
        assert_eq!(w.cycle_entry(stray), None);
        w.enter_portal(stray, exit, OUTSIDE, 60)
            .unwrap_or_else(|e| panic!("a ghost with no entry walks out: {e}"));
    }

    /// Both ends go with the next offering and with the floor, and a rift and a way out never
    /// stand together.
    #[test]
    fn the_way_out_stands_until_the_next_rift_or_the_expulsion() {
        let mut w = EcsrWorld::new();
        let floor = floor_facet(1).unwrap_or_else(|| panic!("floor 1"));
        let early = w.open_rift_exit(floor, INSIDE, OUTSIDE, 0);
        assert_eq!(early, Err(DungeonRefusal::NoCycle.into()));
        let (ann, paid) = explorer_with_stones(&mut w);
        let open = |w: &mut EcsrWorld, now| {
            w.open_rift_exit(floor, INSIDE, OUTSIDE, now)
                .unwrap_or_else(|e| panic!("way out: {e}"))
        };
        open(&mut w, 20);
        let restored =
            EcsrWorld::from_snapshot(&w.snapshot()).unwrap_or_else(|e| panic!("restore: {e}"));
        assert_eq!(restored.labyrinth_view(), w.labyrinth_view());

        let rift = w
            .open_rift(ann, OUTSIDE, 200, &paid, 30)
            .unwrap_or_else(|e| panic!("offer: {e}"));
        assert_eq!(w.portals_of(PortalKind::RiftExit), [], "gone, both ends");
        let beside = w.open_rift_exit(floor, INSIDE, OUTSIDE, 40);
        assert_eq!(beside, Err(DungeonRefusal::RiftOpen(rift).into()));
        w.close_rift(rift).unwrap_or_else(|e| panic!("close: {e}"));
        open(&mut w, 50);
        open(&mut w, 60);
        assert_eq!(w.portals_of(PortalKind::RiftExit).len(), 2, "one way out");
        w.expel_floor(floor, Facet::Felucca, PLAZA, FLOOR1_EXPULSION_TICKS)
            .unwrap_or_else(|e| panic!("expel: {e}"));
        assert_eq!(w.portal_gates(), []);
    }

    /// A shard without a database plays guests, who are no characters: the floor's expulsion
    /// takes them like anyone else who came in through a portal, and leaves its creatures.
    #[test]
    fn a_guest_is_expelled_like_anyone_else() {
        let mut w = EcsrWorld::new();
        w.start_labyrinth_cycle(start(1), 0)
            .unwrap_or_else(|e| panic!("start: {e}"));
        let floor = floor_facet(1).unwrap_or_else(|| panic!("floor 1"));
        let spawn = |w: &mut EcsrWorld, name| {
            w.spawn_mobile(name, Some("Human"), Facet::Felucca, PLAZA, None)
                .unwrap_or_else(|e| panic!("spawn {name}: {e}"))
        };
        let (guest, goblin) = (spawn(&mut w, "Guest"), spawn(&mut w, "a goblin"));
        let creature = Creature {
            home: OUTSIDE,
            range: 0,
            temper: crate::Temper::Calm,
            damage: None,
        };
        w.set_creature(goblin, creature)
            .unwrap_or_else(|e| panic!("creature: {e}"));
        let (blue, _) = gate_of(&w, PortalKind::Blue);
        for mobile in [guest, goblin] {
            w.enter_portal(mobile, blue, OUTSIDE, 10)
                .unwrap_or_else(|e| panic!("blue: {e}"));
        }
        let expelled = w.expel_floor(floor, Facet::Felucca, PLAZA, FLOOR1_EXPULSION_TICKS);
        assert_eq!(expelled, Ok(vec![guest]));
        assert_eq!(w.cycle_entry(guest), None);
        assert_eq!(w.mobile_snapshot(goblin).map(|m| m.facet), Ok(floor));
    }

    /// Stands one way down on the first floor of the running cycle and returns it.
    fn descent(w: &mut EcsrWorld) -> Serial {
        w.stand_descent(Point3D::new(120, 100, 0))
            .unwrap_or_else(|e| panic!("descent: {e}"))
    }

    /// RFC-0045 §4: the lower end of a way down opens with it, takes back up only who is in the
    /// running cycle, as often as they like, and goes with the first floor's expulsion.
    #[test]
    fn whoever_went_down_goes_back_up_while_the_first_floor_is_open() {
        let mut w = EcsrWorld::new();
        let landing = Point3D::new(200, 200, 0);
        assert_eq!(
            refusal(
                w.stand_ascent(landing)
                    .err()
                    .unwrap_or_else(|| panic!("no cycle"))
            ),
            DungeonRefusal::NoCycle
        );
        let x = 5_000;
        w.start_labyrinth_cycle(start(1), x)
            .unwrap_or_else(|e| panic!("start: {e}"));
        let ann = explorer(&mut w, "Ann");
        let (blue, _) = gate_of(&w, PortalKind::Blue);
        w.enter_portal(ann, blue, Point3D::new(100, 100, 0), x + 10)
            .unwrap_or_else(|e| panic!("blue: {e}"));
        let down = descent(&mut w);
        let up = w
            .stand_ascent(landing)
            .unwrap_or_else(|e| panic!("ascent: {e}"));
        let (first, second) = (
            floor_facet(1).unwrap_or_else(|| panic!("floor 1")),
            floor_facet(2).unwrap_or_else(|| panic!("floor 2")),
        );
        let gate = |w: &EcsrWorld, portal| {
            w.portal_gate(portal)
                .unwrap_or_else(|| panic!("a gate: {portal}"))
        };
        assert_eq!(
            gate(&w, up),
            PortalGate {
                kind: PortalKind::Ascent,
                target_facet: first,
                ..gate(&w, down)
            },
            "it opens and closes with the way down"
        );
        assert_eq!(w.ground_item(up).map(|item| item.facet), Ok(second));
        assert!(
            !w.loose_on(second).contains(&up),
            "it stays as the floor is cleared of the last cycle"
        );

        for portal in [down, up] {
            w.set_portal_open(portal, true)
                .unwrap_or_else(|e| panic!("open: {e}"));
        }
        let above = Point3D::new(121, 100, 0);
        for now in [x + 72_000, x + 72_100] {
            w.enter_portal(ann, down, landing, now)
                .unwrap_or_else(|e| panic!("down: {e}"));
            w.enter_portal(ann, up, above, now + 1)
                .unwrap_or_else(|e| panic!("up: {e}"));
            assert_eq!(
                w.mobile_snapshot(ann).map(|s| (s.facet, s.pos)).ok(),
                Some((first, above))
            );
        }
        assert_eq!(
            w.cycle_entry(ann).map(|e| e.portal),
            Some(PortalKind::Blue),
            "going up keeps how she came in"
        );
        let stranger = explorer(&mut w, "Stranger");
        assert_eq!(
            refusal(
                w.enter_portal(stranger, up, above, x + 72_000)
                    .err()
                    .unwrap_or_else(|| panic!("a stranger went up"))
            ),
            DungeonRefusal::NotInCycle(stranger)
        );

        let sent_back = w
            .expel_floor(first, Facet::Felucca, PLAZA, x + 144_000)
            .unwrap_or_else(|e| panic!("expel the first: {e}"));
        assert_eq!(sent_back, vec![ann], "whoever is up goes with the first");
        assert!(w.portals_of(PortalKind::Ascent).is_empty(), "ways up go");
    }

    /// RFC-0033 §2.2: a way down opens an hour in and leads to the second floor, which keeps
    /// whoever went down after the first floor's expulsion and expels them three hours into the
    /// cycle; its rule goes with them.
    #[test]
    fn a_way_down_keeps_its_explorers_an_hour_past_the_first_floor() {
        assert_eq!(
            (DESCENT_OPENS_TICKS, FLOOR2_EXPULSION_TICKS),
            (72_000, 216_000)
        );
        let mut w = EcsrWorld::new();
        assert_eq!(
            refusal(
                w.stand_descent(Point3D::new(120, 100, 0))
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::NoCycle
        );
        let x = 5_000;
        w.start_labyrinth_cycle(start(1), x)
            .unwrap_or_else(|e| panic!("start: {e}"));
        let (ann, bob) = (explorer(&mut w, "Ann"), explorer(&mut w, "Bob"));
        let (blue, _) = gate_of(&w, PortalKind::Blue);
        let (first, second) = (
            floor_facet(1).unwrap_or_else(|| panic!("floor 1")),
            floor_facet(2).unwrap_or_else(|| panic!("floor 2")),
        );
        for m in [ann, bob] {
            w.enter_portal(m, blue, Point3D::new(100, 100, 0), x + 10)
                .unwrap_or_else(|e| panic!("blue: {e}"));
        }
        let down = descent(&mut w);
        let gate = w.portal_gate(down).unwrap_or_else(|| panic!("a gate"));
        assert_eq!(
            gate,
            PortalGate {
                kind: PortalKind::Descent,
                opens_tick: x + 72_000,
                closes_tick: x + 144_000,
                target_facet: second,
                random_arrival: true,
                open: false,
            }
        );
        assert_eq!(w.ground_item(down).map(|item| item.facet), Ok(first));
        assert_eq!(w.floor_rule(second), None, "nobody holds the floor yet");

        w.progress(x + 71_999, 0.05);
        let opens = |w: &EcsrWorld| {
            w.drain_pending_commands()
                .into_iter()
                .filter(|c| matches!(c, crate::GameCommand::Labyrinth(LabyrinthCmd::SetPortalState { portal, open: true }) if *portal == down))
                .count()
        };
        assert_eq!(opens(&w), 0, "not before the hour");
        w.progress(x + 72_000, 0.05);
        assert_eq!(opens(&w), 1, "its clock opens it");
        w.set_portal_open(down, true)
            .unwrap_or_else(|e| panic!("open: {e}"));
        let rule = FloorRule {
            floor_number: 2,
            resets_on_cycle: true,
            expulsion_tick: x + 216_000,
        };
        assert_eq!(w.floor_rule(second).map(|(_, r)| r), Some(rule));

        let below = Point3D::new(200, 200, 0);
        w.enter_portal(ann, down, below, x + 72_000)
            .unwrap_or_else(|e| panic!("down: {e}"));
        assert_eq!(
            w.mobile_snapshot(ann).map(|s| (s.facet, s.pos)).ok(),
            Some((second, below))
        );
        assert_eq!(
            w.cycle_entry(ann).map(|e| e.portal),
            Some(PortalKind::Blue),
            "going down keeps how she came in"
        );
        let stranger = explorer(&mut w, "Stranger");
        assert_eq!(
            refusal(
                w.enter_portal(stranger, down, below, x + 72_000)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::NotInCycle(stranger)
        );

        let sent_back = w
            .expel_floor(first, Facet::Felucca, PLAZA, x + 144_000)
            .unwrap_or_else(|e| panic!("expel the first: {e}"));
        assert_eq!(sent_back, vec![bob], "Ann is below");
        assert_eq!(w.active_cycle(), None);
        let first_rule = w.floor_rule(first);
        assert!(first_rule.is_some(), "the first floor keeps its rule");
        w.expel_floor(first, Facet::Felucca, PLAZA, x + 144_001)
            .unwrap_or_else(|e| panic!("expel an empty first floor: {e}"));
        assert_eq!(w.floor_rule(first), first_rule, "with no cycle running too");
        assert!(w.portals_of(PortalKind::Descent).is_empty(), "ways down go");
        assert_eq!(w.mobile_snapshot(ann).map(|s| s.facet).ok(), Some(second));
        assert!(w.cycle_entry(ann).is_some());

        assert!(matches!(
            refusal(
                w.expel_floor(second, Facet::Felucca, PLAZA, x + 215_999)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::TooSoonToExpel { .. }
        ));
        let sent_back = w
            .expel_floor(second, Facet::Felucca, PLAZA, x + 216_000)
            .unwrap_or_else(|e| panic!("expel the second: {e}"));
        assert_eq!(sent_back, vec![ann]);
        assert_eq!(
            w.mobile_snapshot(ann).map(|s| (s.facet, s.pos)).ok(),
            Some((Facet::Felucca, PLAZA))
        );
        assert_eq!(w.cycle_entry(ann), None);
        assert_eq!(w.floor_rule(second), None, "the rule goes with them");
    }

    /// With cycles back to back, the next cycle's ways down wait until the second floor has
    /// expelled the last cycle's explorers: one rule per floor, one expulsion for everyone on it.
    #[test]
    fn the_next_way_down_waits_for_the_floor_below_to_empty() {
        let mut w = EcsrWorld::new();
        w.start_labyrinth_cycle(start(1), 0)
            .unwrap_or_else(|e| panic!("start: {e}"));
        let first_way = descent(&mut w);
        w.set_portal_open(first_way, true)
            .unwrap_or_else(|e| panic!("open: {e}"));
        let (first, second) = (
            floor_facet(1).unwrap_or_else(|| panic!("floor 1")),
            floor_facet(2).unwrap_or_else(|| panic!("floor 2")),
        );
        w.expel_floor(first, Facet::Felucca, PLAZA, 144_000)
            .unwrap_or_else(|e| panic!("expel: {e}"));

        w.start_labyrinth_cycle(start(2), 144_000)
            .unwrap_or_else(|e| panic!("start 2: {e}"));
        let next_way = descent(&mut w);
        assert_eq!(
            refusal(
                w.set_portal_open(next_way, true)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::FloorHeld {
                facet: second,
                expulsion_tick: 216_000,
            }
        );
        assert_eq!(w.portal_gate(next_way).map(|g| g.open), Some(false));
        w.expel_floor(second, Facet::Felucca, PLAZA, 216_000)
            .unwrap_or_else(|e| panic!("expel the second: {e}"));
        w.set_portal_open(next_way, true)
            .unwrap_or_else(|e| panic!("open the next: {e}"));
        assert_eq!(
            w.floor_rule(second).map(|(_, r)| r.expulsion_tick),
            Some(144_000 + 216_000)
        );
    }
}
