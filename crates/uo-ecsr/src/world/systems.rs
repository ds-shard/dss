//! Flecs systems that plan without mutating (RFC-0033 §4.3, the planner-in-ECS pattern).
//!
//! Each system runs in an explicit phase of [`EcsrWorld::progress`], reads its cached tables
//! and the shard's tick, and only queues [`GameCommand`]s in [`PendingCommands`]. Nothing here
//! writes a component, a relation or a fact (RFC-0033 invariant 2). After `progress`, the
//! shard drains the queue in serial order ([`EcsrWorld::drain_pending_commands`]) and applies
//! each command through its executor, so every change still lands in the op-log and a replay
//! re-runs the logged commands, never the systems.
//!
//! The queue and the clock live beside the Flecs world as shared cells, as the spatial grid
//! does for its observers: a system's closure holds a handle, and nothing in a system calls
//! back into the world while it holds a borrow.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::labyrinth::floor_facet;
use super::observers::Facets;
use super::structures::SharedStructureIndex;
use super::*;
use crate::command::{CombatCmd, GameCommand, LabyrinthCmd, StructureCmd};
use crate::components::{
    ATMOSPHERE_HAZARD_INTERVAL_TICKS, AirtightDirty, CellAtmosphere, Downed,
    FLOOR1_EXPULSION_TICKS, PortalGate, PortalKind,
};

/// Commands the systems queued during one `progress`, each with the serial of the entity it
/// is about (the drain order).
#[derive(Debug, Default, Clone)]
pub(crate) struct PendingCommands(Rc<RefCell<Vec<(Serial, GameCommand)>>>);

impl PendingCommands {
    fn push(&self, about: Serial, command: GameCommand) {
        self.0.borrow_mut().push((about, command));
    }

    /// Takes every queued command, sorted by the serial it is about; commands about one
    /// serial keep the order their systems queued them in. Whoever both the air and a fire hurt
    /// pays for the worse of them alone.
    fn take(&self) -> Vec<GameCommand> {
        let mut queued = std::mem::take(&mut *self.0.borrow_mut());
        queued.sort_by_key(|(about, _)| *about);
        queued.dedup_by(|(_, next), (_, kept)| match (next, kept) {
            (
                GameCommand::Combat(CombatCmd::Hurt { mobile, damage }),
                GameCommand::Combat(CombatCmd::Hurt {
                    mobile: same,
                    damage: worst,
                }),
            ) if mobile == same => {
                *worst = (*worst).max(*damage);
                true
            }
            _ => false,
        });
        queued.into_iter().map(|(_, command)| command).collect()
    }
}

/// The systems' share of the world: the clock they read and the queue they fill.
#[derive(Debug, Default, Clone)]
pub(crate) struct Systems {
    /// The shard's tick for the `progress` running now.
    clock: Rc<Cell<u64>>,
    /// What the systems queued.
    pending: PendingCommands,
}

impl Systems {
    /// Queues `command`, about `about`, as a system would.
    pub(crate) fn plan(&self, about: Serial, command: GameCommand) {
        self.pending.push(about, command);
    }
}

/// Whether what is around a body, smoke, heat or flames, hurts it at `tick`.
pub(crate) const fn is_hazard_tick(tick: u64) -> bool {
    tick % ATMOSPHERE_HAZARD_INTERVAL_TICKS == 1
}

/// Registers every planning system (RFC-0033 §4.3); `EcsrWorld::new` calls it once.
pub(super) fn register(
    world: &World,
    facets: &BTreeMap<Facet, Entity>,
    structure_index: &SharedStructureIndex,
) -> Systems {
    let systems = Systems::default();
    let facets: Facets = facets.iter().map(|(&facet, &id)| (id, facet)).collect();

    // A knocked-out mobile wakes by itself once its wake tick has come (RFC-0033 §6.1).
    let (clock, pending) = (Rc::clone(&systems.clock), systems.pending.clone());
    world
        .system_named::<(&SerialComponent, &Downed)>("WakeDowned")
        .with(MobileTag::id())
        .kind(id::<flecs::pipeline::OnUpdate>())
        .each(move |(serial, downed)| {
            if clock.get() >= downed.wake_tick {
                pending.push(
                    serial.0,
                    GameCommand::Combat(CombatCmd::ReviveDowned {
                        mobile: serial.0,
                        rescuer: serial.0,
                    }),
                );
            }
        });

    // A portal opens on its opening tick and closes on its closing tick (RFC-0033 §2.2).
    let (clock, pending) = (Rc::clone(&systems.clock), systems.pending.clone());
    world
        .system_named::<(&SerialComponent, &PortalGate)>("PortalClock")
        .with(ItemTag::id())
        .kind(id::<flecs::pipeline::PreUpdate>())
        .each(move |(serial, gate)| {
            let now = clock.get();
            let due_open = gate.opens_tick <= now && now < gate.closes_tick;
            if due_open != gate.open {
                pending.push(
                    serial.0,
                    GameCommand::Labyrinth(LabyrinthCmd::SetPortalState {
                        portal: serial.0,
                        open: due_open,
                    }),
                );
            }
        });

    // The first floor closes two hours into the cycle and everyone on it goes back to the
    // Blue portal on the plaza (RFC-0033 §2.2). The Blue portal opens with the cycle, so its
    // opening tick is the cycle's start; expelling the floor ends the cycle and takes the
    // portals away, so the system plans it once.
    let (clock, pending) = (Rc::clone(&systems.clock), systems.pending.clone());
    world
        .system_named::<(&SerialComponent, &PortalGate, &Position)>("ExpelFirstFloor")
        .with(ItemTag::id())
        .kind(id::<flecs::pipeline::OnUpdate>())
        .each_entity(move |view, (serial, gate, pos)| {
            let due = gate.opens_tick.saturating_add(FLOOR1_EXPULSION_TICKS);
            if gate.kind != PortalKind::Blue || clock.get() < due {
                return;
            }
            let Some(target) = view.target(InFacet::id(), 0).map(|t| t.id()) else {
                return;
            };
            let plaza = facets
                .iter()
                .find_map(|&(id, facet)| (id == target).then_some(facet));
            if let (Some(to_facet), Some(facet)) = (plaza, floor_facet(1)) {
                pending.push(
                    serial.0,
                    GameCommand::Labyrinth(LabyrinthCmd::ExpelFloor {
                        facet,
                        to_facet,
                        to_pos: pos.0,
                    }),
                );
            }
        });

    // Any dirty BIM-lite room cell schedules a single SettleAir command (RFC-0065 §4).
    let (clock, pending) = (Rc::clone(&systems.clock), systems.pending.clone());
    let last_air_tick = Cell::new(None::<u64>);
    world
        .system_named::<&SerialComponent>("PlanSettleAir")
        .with(AirtightDirty::id())
        .kind(id::<flecs::pipeline::PreUpdate>())
        .each(move |_serial| {
            let now = clock.get();
            if last_air_tick.get() != Some(now) {
                last_air_tick.set(Some(now));
                pending.push(
                    Serial::ZERO,
                    GameCommand::Structure(StructureCmd::SettleAir),
                );
            }
        });

    // Any BIM-lite room with active smoke or heat schedules StepStructureAtmosphere (RFC-0065 §4).
    let (clock, pending) = (Rc::clone(&systems.clock), systems.pending.clone());
    let last_atmo_tick = Cell::new(None::<u64>);
    world
        .system_named::<&SerialComponent>("PlanStepStructureAtmosphere")
        .with(CellAtmosphere::id())
        .kind(id::<flecs::pipeline::OnUpdate>())
        .each(move |_serial| {
            let now = clock.get();
            if last_atmo_tick.get() != Some(now) {
                last_atmo_tick.set(Some(now));
                pending.push(
                    Serial::ZERO,
                    GameCommand::Structure(StructureCmd::StepStructureAtmosphere),
                );
            }
        });

    // Hazardous smoke/heat rooms plan Hurt for their O(1) tracked occupants
    // once per ATMOSPHERE_HAZARD_INTERVAL_TICKS so occupants have time to flee (RFC-0067 Cycle 22).
    let (clock, pending, index) = (
        Rc::clone(&systems.clock),
        systems.pending.clone(),
        structure_index.share(),
    );
    world
        .system_named::<(&SerialComponent, &CellAtmosphere)>("PlanAtmosphereHazards")
        .kind(id::<flecs::pipeline::PostUpdate>())
        .each(move |(cell, atmo)| {
            if !is_hazard_tick(clock.get()) {
                return;
            }
            let damage = EcsrWorld::atmosphere_hazard_damage(*atmo);
            if damage == 0 {
                return;
            }
            for mobile in index.mobiles_in_cell(cell.0) {
                pending.push(
                    mobile,
                    GameCommand::Combat(CombatCmd::Hurt { mobile, damage }),
                );
            }
        });

    systems
}

impl EcsrWorld {
    /// Advances the Flecs world by one deterministic simulation tick, `tick`, of `dt_secs`:
    /// the planning systems read the world as it stands and queue commands for
    /// [`Self::drain_pending_commands`]; nothing in the world changes.
    pub fn progress(&self, tick: u64, dt_secs: f32) -> bool {
        self.systems.clock.set(tick);
        self.world.progress_time(dt_secs)
    }

    /// The commands the last [`Self::progress`] queued, in the order to apply them: by the
    /// serial each is about.
    #[must_use]
    pub fn drain_pending_commands(&self) -> Vec<GameCommand> {
        self.systems.pending.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::DOWNED_TICKS;
    use crate::world::LabyrinthStart;

    /// RFC-0033 invariant 2: a `progress` changes nothing and records nothing; it only queues
    /// commands, which the shard applies.
    #[test]
    fn progress_only_queues_commands() {
        let mut w = EcsrWorld::new();
        let plaza = Point3D::new(100, 100, 0);
        let ann = w
            .spawn_mobile("Ann", Some("Human"), Facet::Felucca, plaza, None)
            .unwrap_or_else(|e| panic!("spawn: {e}"));
        let bob = w
            .spawn_mobile("Bob", Some("Human"), Facet::Felucca, plaza, None)
            .unwrap_or_else(|e| panic!("spawn: {e}"));
        w.knock_out(ann, None, 0, DOWNED_TICKS)
            .unwrap_or_else(|e| panic!("knock out: {e}"));
        w.knock_out(bob, None, 0, DOWNED_TICKS * 2)
            .unwrap_or_else(|e| panic!("knock out: {e}"));
        w.start_labyrinth_cycle(
            LabyrinthStart {
                cycle_id: 1,
                plaza: Facet::Felucca,
                blue_at: plaza,
                red_at: Point3D::new(plaza.x + 4, plaza.y, 0),
                floor1_seed: 0,
            },
            0,
        )
        .unwrap_or_else(|e| panic!("cycle: {e}"));
        w.set_fact_recording(true);
        let before = w.snapshot();

        w.progress(DOWNED_TICKS - 1, 0.05);
        assert!(w.drain_pending_commands().is_empty(), "nobody is due yet");
        w.progress(crate::components::BLUE_CLOSES_TICKS, 0.05);
        let queued = w.drain_pending_commands();
        assert_eq!(w.snapshot(), before, "progress changes nothing");
        assert!(w.drain_facts().is_empty(), "and records nothing");

        let blue = w
            .portal_gates()
            .into_iter()
            .find(|(_, gate)| gate.kind == crate::components::PortalKind::Blue)
            .map(|(serial, _)| serial)
            .unwrap_or_else(|| panic!("blue portal"));
        assert_eq!(
            queued,
            vec![
                GameCommand::Combat(CombatCmd::ReviveDowned {
                    mobile: ann,
                    rescuer: ann
                }),
                GameCommand::Combat(CombatCmd::ReviveDowned {
                    mobile: bob,
                    rescuer: bob
                }),
                GameCommand::Labyrinth(LabyrinthCmd::SetPortalState {
                    portal: blue,
                    open: false
                }),
            ],
            "by serial: the mobiles, then the portal item"
        );
        assert!(
            w.drain_pending_commands().is_empty(),
            "a drain empties the queue"
        );
    }

    #[test]
    fn the_red_portal_opens_and_both_close_on_their_ticks() {
        let mut w = EcsrWorld::new();
        let plaza = Point3D::new(100, 100, 0);
        w.start_labyrinth_cycle(
            LabyrinthStart {
                cycle_id: 1,
                plaza: Facet::Felucca,
                blue_at: plaza,
                red_at: Point3D::new(plaza.x + 4, plaza.y, 0),
                floor1_seed: 0,
            },
            0,
        )
        .unwrap_or_else(|e| panic!("cycle: {e}"));
        let mut opened = Vec::new();
        for tick in [0, 11_999, 12_000, 59_999, 60_000, 71_999, 72_000] {
            w.progress(tick, 0.05);
            for command in w.drain_pending_commands() {
                if let GameCommand::Labyrinth(LabyrinthCmd::SetPortalState { portal, open }) =
                    command
                {
                    let kind = w.portal_gate(portal).map(|gate| gate.kind);
                    opened.push((tick, kind, open));
                    w.set_portal_open(portal, open)
                        .unwrap_or_else(|e| panic!("apply: {e}"));
                }
            }
        }
        use crate::components::PortalKind::{Blue, Red};
        assert_eq!(
            opened,
            vec![
                (12_000, Some(Blue), false),
                (60_000, Some(Red), true),
                (72_000, Some(Red), false),
            ]
        );
    }

    #[test]
    fn the_first_floor_is_expelled_to_the_blue_portal_two_hours_in() {
        let mut w = EcsrWorld::new();
        let plaza = Point3D::new(100, 100, 0);
        w.start_labyrinth_cycle(
            LabyrinthStart {
                cycle_id: 1,
                plaza: Facet::Felucca,
                blue_at: plaza,
                red_at: Point3D::new(plaza.x + 4, plaza.y, 0),
                floor1_seed: 0,
            },
            0,
        )
        .unwrap_or_else(|e| panic!("cycle: {e}"));
        let expulsions = |w: &EcsrWorld| -> Vec<GameCommand> {
            w.drain_pending_commands()
                .into_iter()
                .filter(|command| {
                    matches!(
                        command,
                        GameCommand::Labyrinth(LabyrinthCmd::ExpelFloor { .. })
                    )
                })
                .collect()
        };
        w.progress(FLOOR1_EXPULSION_TICKS - 1, 0.05);
        assert!(expulsions(&w).is_empty(), "not yet");
        w.progress(FLOOR1_EXPULSION_TICKS, 0.05);
        let floor = floor_facet(1).unwrap_or_else(|| panic!("floor 1"));
        assert_eq!(
            expulsions(&w),
            vec![GameCommand::Labyrinth(LabyrinthCmd::ExpelFloor {
                facet: floor,
                to_facet: Facet::Felucca,
                to_pos: plaza,
            })]
        );
        w.expel_floor(floor, Facet::Felucca, plaza, FLOOR1_EXPULSION_TICKS)
            .unwrap_or_else(|e| panic!("expel: {e}"));
        w.progress(FLOOR1_EXPULSION_TICKS + 1, 0.05);
        assert!(expulsions(&w).is_empty(), "the cycle is over: planned once");
    }
}
