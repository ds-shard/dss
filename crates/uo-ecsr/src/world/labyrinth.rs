//! The Labyrinth's cycle (RFC-0033 §2–3): the cycle itself, the Blue and Red portals on the
//! Dimensional Plaza, the rule of each floor, and how each explorer came in.
//!
//! Invariant 1 of RFC-0033 lives here: a cycle opens both plaza portals onto the same first
//! floor, and the floor has one expulsion tick for everyone, whichever portal they took.
//! Times arrive as arguments (the shard's tick), so a replayed command does the same thing.

use super::*;
use crate::components::{
    BLUE_CLOSES_TICKS, CycleEntry, FLOOR1_EXPULSION_TICKS, FloorRule, LabyrinthCycle, PortalGate,
    PortalKind, RED_CLOSES_TICKS, RED_OPENS_TICKS,
};

/// The art of a portal: the moongate's.
pub const PORTAL_GRAPHIC: u16 = 0x0F6C;
/// The hue of the Blue portal.
pub const BLUE_PORTAL_HUE: u16 = 0x0063;
/// The hue of the Red portal.
pub const RED_PORTAL_HUE: u16 = 0x0021;

/// The hue of a rift.
pub const RIFT_PORTAL_HUE: u16 = 0x0485;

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
            .each(|(serial, cycle)| out.push((serial.0, *cycle)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// The cycle running now, if any.
    #[must_use]
    pub fn active_cycle(&self) -> Option<(Serial, LabyrinthCycle)> {
        self.labyrinth_cycles()
            .into_iter()
            .find(|(_, cycle)| cycle.active)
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
            let gate = self.spawn_item(name, None, Some(PORTAL_GRAPHIC))?;
            let gate_id = self.lookup_id(gate)?;
            self.set_component(gate, gate_id, SnapshotComponent::Hue(Hue(hue)));
            self.set_component(
                gate,
                gate_id,
                SnapshotComponent::PortalGate(PortalGate {
                    kind,
                    opens_tick: opens,
                    closes_tick: closes,
                    target_facet: floor,
                    random_arrival: true,
                    open: opens <= now,
                }),
            );
            self.place_item_on_ground(gate, start.plaza, at)?;
        }
        Ok(serial)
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
        gate.open = open;
        self.set_component(portal, id, SnapshotComponent::PortalGate(gate));
        Ok(())
    }

    /// `mobile` walks through the open `portal` at tick `now` and arrives at `dest` on the
    /// floor it leads to (RFC-0033 §2.2). Through a plaza portal (Blue or Red) it enters the
    /// running cycle, which records how ([`CycleEntry`]); a way down or into a rift keeps that
    /// record and needs it.
    ///
    /// # Errors
    /// An error if `mobile` cannot act, `portal` is not an open portal, no cycle is running,
    /// `mobile` entered this cycle already (plaza portal) or never did (any other), or `dest`
    /// lies off the floor; nothing changes then.
    pub fn enter_portal(
        &mut self,
        mobile: Serial,
        portal: Serial,
        dest: Point3D,
        now: u64,
    ) -> Result<(), EcsrError> {
        let id = self.require_standing(mobile)?;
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
            (false, None) => return Err(DungeonRefusal::NotInCycle(mobile).into()),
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

    /// Closes the floor on `facet` at tick `now`: every character on it is sent to `to` on
    /// `to_facet`, leaves the cycle (RFC-0033 §1, §2.2) and is out of every fight: Rafdonia's law
    /// would weigh the next blow (Invariant 5). Expelling the first floor ends the running
    /// cycle and takes its portals away. Creatures stay until the shard clears the floor for the
    /// next cycle (RFC-0043 §5). Returns the characters sent back, by serial.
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
        let mut expelled = Vec::new();
        for (character, _) in self.characters() {
            let on_floor = self
                .mobile_snapshot(character)
                .is_ok_and(|snapshot| snapshot.facet == facet);
            if on_floor {
                expelled.push(character);
            }
        }
        for &character in &expelled {
            let id = self.lookup_id(character)?;
            self.remove_component(character, id, ComponentKind::CycleEntry);
            self.set_mobile_position(character, to_facet, to)?;
        }
        for (fighter, target) in self.combatants() {
            if expelled.contains(&fighter) || expelled.contains(&target) {
                self.set_combatant(fighter, None)?;
            }
        }
        if rule.floor_number == 1
            && let Some((cycle_serial, mut cycle)) = self.active_cycle()
        {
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
                    PortalKind::Blue | PortalKind::Red | PortalKind::Rift
                ) {
                    self.despawn(gate)?;
                }
            }
        }
        Ok(expelled)
    }

    /// The explorer `explorer`, in the running cycle on a Labyrinth floor, offers `cost` magic
    /// stones (the units `paid`) and a rift opens at `at` beside it (RFC-0033 §1): a way into
    /// a place of the same floor that closes with the floor's expulsion, or sooner when the
    /// shard closes it. One rift stands open at a time. Returns the rift.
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
        if let Some((open, _)) = self
            .portal_gates()
            .into_iter()
            .find(|(_, gate)| gate.kind == PortalKind::Rift)
        {
            return Err(DungeonRefusal::RiftOpen(open).into());
        }
        self.facet_entity(facet, at)?;
        self.take_stones(explorer, cost, paid)?;
        let gate = self.spawn_item("a rift", None, Some(PORTAL_GRAPHIC))?;
        let gate_id = self.lookup_id(gate)?;
        self.set_component(gate, gate_id, SnapshotComponent::Hue(Hue(RIFT_PORTAL_HUE)));
        self.set_component(
            gate,
            gate_id,
            SnapshotComponent::PortalGate(PortalGate {
                kind: PortalKind::Rift,
                opens_tick: now,
                closes_tick: rule.expulsion_tick,
                target_facet: facet,
                random_arrival: true,
                open: true,
            }),
        );
        self.place_item_on_ground(gate, facet, at)?;
        Ok(gate)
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

    const PLAZA: Point3D = Point3D::new(3584, 2048, 0);

    fn start(cycle_id: u64) -> LabyrinthStart {
        LabyrinthStart {
            cycle_id,
            plaza: Facet::Felucca,
            blue_at: PLAZA,
            red_at: Point3D::new(PLAZA.x + 4, PLAZA.y, 0),
        }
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
}
