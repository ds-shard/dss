//! Deterministic fixed-dt tick pipeline built on custom Flecs v4 phases.
//!
//! The eight [`TickPhase`]s are Flecs `Phase` entities chained with `DependsOn`
//! (`Drain → Dispatch → Timers → Ai → Combat → Decay → Flush → Transmit`), so Flecs systems
//! registered to a phase run in that order on every `World::progress`. Each phase also owns a
//! one-phase Flecs pipeline so [`crate::EcsrWorld::tick`] can interleave, per phase, the
//! built-in work, the host hook (which gets `&mut EcsrWorld`) and that phase's Flecs systems.

use flecs_ecs::prelude::*;

use crate::timer::FiredTimer;
use crate::world::EcsrWorld;

/// Default fixed simulation step (20 Hz).
pub const DEFAULT_TICK_DT: f32 = 0.05;

/// One step of the deterministic tick, in execution order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TickPhase {
    /// Pull inbound network events / commands into the simulation.
    Drain,
    /// Apply drained commands to the world (auth, movement, speech, drag-and-drop).
    Dispatch,
    /// Fire due [`crate::TimerWheel`] timers (built-in, before the host hook).
    Timers,
    /// AI / ML / JEV actors decide.
    Ai,
    /// Combat resolution.
    Combat,
    /// Decay, regeneration and other slow world processes.
    Decay,
    /// Compute outbound state (visibility diffs, packet assembly).
    Flush,
    /// Hand outbound packets to the network layer.
    Transmit,
}

impl TickPhase {
    /// Every phase in execution order.
    pub const ALL: [Self; 8] = [
        Self::Drain,
        Self::Dispatch,
        Self::Timers,
        Self::Ai,
        Self::Combat,
        Self::Decay,
        Self::Flush,
        Self::Transmit,
    ];

    /// Stable phase name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Drain => "Drain",
            Self::Dispatch => "Dispatch",
            Self::Timers => "Timers",
            Self::Ai => "Ai",
            Self::Combat => "Combat",
            Self::Decay => "Decay",
            Self::Flush => "Flush",
            Self::Transmit => "Transmit",
        }
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// Singleton component refreshed at the start of every [`EcsrWorld::tick`], readable by Flecs
/// systems (`world.get::<&TickClock>(..)`) instead of any wall clock.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct TickClock {
    /// Tick being processed (first tick is 1).
    pub tick: u64,
    /// Fixed step in seconds.
    pub dt: f32,
}

/// Per-phase hook run by [`EcsrWorld::tick`] with full, choke-point-respecting world access.
///
/// Closures `FnMut(TickPhase, &mut EcsrWorld)` implement it.
pub trait TickHost {
    /// Runs the host's work for `phase` of the current tick.
    fn run_phase(&mut self, phase: TickPhase, world: &mut EcsrWorld);
}

impl<F: FnMut(TickPhase, &mut EcsrWorld)> TickHost for F {
    fn run_phase(&mut self, phase: TickPhase, world: &mut EcsrWorld) {
        self(phase, world);
    }
}

/// What one tick did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TickReport {
    /// Tick number that ran.
    pub tick: u64,
    /// Timers fired in the `Timers` phase, in `(due, insertion)` order.
    pub fired: Vec<FiredTimer>,
}

/// Flecs entities backing the phases: the `Phase` entity and its one-phase pipeline.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PhaseEntities {
    phases: [Entity; 8],
    pipelines: [Entity; 8],
}

impl PhaseEntities {
    /// Registers the phase chain and one pipeline per phase.
    pub(crate) fn register(world: &World) -> Self {
        let mut phases = [Entity::null(); 8];
        let mut pipelines = [Entity::null(); 8];
        let mut previous: Option<Entity> = None;
        for phase in TickPhase::ALL {
            let entity = world
                .entity_named(&format!("Phase::{}", phase.as_str()))
                .add(id::<flecs::pipeline::Phase>());
            if let Some(previous) = previous {
                entity.depends_on(previous);
            }
            let id = entity.id();
            phases[phase.index()] = id;
            pipelines[phase.index()] = world
                .pipeline_named(&format!("Pipeline::{}", phase.as_str()))
                .with(flecs::system::System::ID)
                .with(id)
                .build()
                .entity()
                .id();
            previous = Some(id);
        }
        Self { phases, pipelines }
    }

    pub(crate) const fn phase(&self, phase: TickPhase) -> Entity {
        self.phases[phase.index()]
    }

    pub(crate) const fn pipeline(&self, phase: TickPhase) -> Entity {
        self.pipelines[phase.index()]
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use uo_types::{Direction, Facet, Point3D, Serial};

    use super::*;
    use crate::components::Facing;
    use crate::timer::TimerPayload;

    type Log = Rc<RefCell<Vec<String>>>;

    fn log_system(world: &EcsrWorld, phase: TickPhase, log: &Log) {
        let log = Rc::clone(log);
        world
            .phase_system::<()>(phase, &format!("Log{}", phase.as_str()))
            .run(move |mut it| {
                while it.next() {}
                log.borrow_mut().push(format!("flecs:{}", phase.as_str()));
            });
    }

    #[test]
    fn flecs_progress_runs_phases_in_dependency_order() {
        let world = EcsrWorld::new();
        let log: Log = Rc::default();
        // Registered in reverse to prove ordering comes from `DependsOn`, not registration.
        for phase in TickPhase::ALL.into_iter().rev() {
            log_system(&world, phase, &log);
        }
        world.progress(DEFAULT_TICK_DT);
        let expected: Vec<String> = TickPhase::ALL
            .iter()
            .map(|p| format!("flecs:{}", p.as_str()))
            .collect();
        assert_eq!(*log.borrow(), expected);
    }

    #[test]
    fn tick_interleaves_host_and_flecs_per_phase() {
        let mut world = EcsrWorld::new();
        let log: Log = Rc::default();
        for phase in TickPhase::ALL.into_iter().rev() {
            log_system(&world, phase, &log);
        }
        let host_log = Rc::clone(&log);
        let report = world.tick(&mut |phase: TickPhase, _: &mut EcsrWorld| {
            host_log
                .borrow_mut()
                .push(format!("host:{}", phase.as_str()));
        });
        assert_eq!(report.tick, 1);
        let expected: Vec<String> = TickPhase::ALL
            .iter()
            .flat_map(|p| {
                [
                    format!("host:{}", p.as_str()),
                    format!("flecs:{}", p.as_str()),
                ]
            })
            .collect();
        assert_eq!(*log.borrow(), expected);
        assert_eq!(world.current_tick(), 1);
    }

    #[test]
    fn timers_fire_in_timers_phase_and_cancel_on_despawn() {
        let mut world = EcsrWorld::new();
        let pos = Point3D::new(100, 100, 0);
        let a = world
            .spawn_mobile("A", None, Facet::Felucca, pos, None)
            .expect("a");
        let b = world
            .spawn_mobile("B", None, Facet::Felucca, pos, None)
            .expect("b");
        let ta = world
            .schedule_timer(a, 3, TimerPayload { kind: 1, arg: 7 })
            .expect("timer a");
        world
            .schedule_timer(b, 3, TimerPayload { kind: 2, arg: 0 })
            .expect("timer b");
        world.despawn(b).expect("despawn b");
        assert_eq!(world.timers().pending_for(b), 0);

        let mut seen = Vec::new();
        for _ in 0..5 {
            let report = world.tick(&mut |phase: TickPhase, w: &mut EcsrWorld| {
                if phase == TickPhase::Ai {
                    seen.extend(w.fired_timers().iter().map(|f| (w.current_tick(), f.id)));
                }
            });
            assert!(report.fired.iter().all(|f| f.due == report.tick));
        }
        assert_eq!(seen, vec![(3, ta)]);
        assert!(world.timers().is_empty());
    }

    #[test]
    fn targeting_round_trips_and_clears_on_target_despawn() {
        let mut world = EcsrWorld::new();
        let pos = Point3D::new(10, 10, 0);
        let hunter = world
            .spawn_mobile("Hunter", Some("Human"), Facet::Trammel, pos, None)
            .expect("hunter");
        let deer = world
            .spawn_mobile("Deer", None, Facet::Trammel, pos, Some(0x00ED))
            .expect("deer");
        let wolf = world
            .spawn_mobile("Wolf", None, Facet::Trammel, pos, Some(0x00E1))
            .expect("wolf");
        assert_eq!(world.target_of(hunter).expect("t"), None);
        world.set_target(hunter, deer).expect("target deer");
        world.set_target(hunter, wolf).expect("retarget");
        assert_eq!(world.target_of(hunter).expect("t"), Some(wolf));

        let snap = world.snapshot();
        let restored = EcsrWorld::from_snapshot(&snap).expect("restore");
        assert_eq!(restored.target_of(hunter).expect("t"), Some(wolf));
        assert_eq!(restored.snapshot(), snap);

        assert_eq!(world.clear_target(hunter).expect("clear"), Some(wolf));
        assert_eq!(world.target_of(hunter).expect("t"), None);
        world.set_target(hunter, deer).expect("target deer");
        world.despawn(deer).expect("despawn deer");
        assert_eq!(world.target_of(hunter).expect("t"), None);
        assert!(world.set_target(hunter, Serial::new(0x3000_0000)).is_err());
    }

    /// One scripted simulation: Dispatch applies an input script, timers drive steps in `Ai`,
    /// and a Flecs `Decay` system mutates a value component.
    fn simulate(script: &[(u64, Direction)]) -> crate::WorldSnapshot {
        let mut world = EcsrWorld::new();
        world
            .phase_system::<&mut Facing>(TickPhase::Decay, "RunningDecays")
            .each(|facing| facing.running = false);
        let mut mobiles = Vec::new();
        for i in 0..4u16 {
            let serial = world
                .spawn_mobile(
                    format!("m{i}"),
                    Some("Human"),
                    Facet::Felucca,
                    Point3D::new(1000 + i, 1000, 0),
                    None,
                )
                .expect("spawn");
            mobiles.push(serial);
        }
        for (delay, &m) in (2u64..).zip(&mobiles) {
            world
                .schedule_timer(m, delay, TimerPayload { kind: 1, arg: 0 })
                .expect("timer");
        }
        for _ in 0..40 {
            world.tick(&mut |phase: TickPhase, w: &mut EcsrWorld| match phase {
                TickPhase::Dispatch => {
                    let now = w.current_tick();
                    for &(at, dir) in script.iter().filter(|(at, _)| *at == now) {
                        let who = mobiles[usize::try_from(at).expect("idx") % mobiles.len()];
                        w.move_mobile(who, dir, true).expect("move");
                    }
                }
                TickPhase::Ai => {
                    for fired in w.fired_timers().to_vec() {
                        w.move_mobile(fired.target, Direction::East, true)
                            .expect("step");
                        w.schedule_timer(fired.target, 3, fired.payload)
                            .expect("reschedule");
                        if let Some(&other) = mobiles.iter().find(|&&m| m != fired.target) {
                            w.set_target(fired.target, other).expect("target");
                        }
                    }
                }
                _ => {}
            });
        }
        world.snapshot()
    }

    #[test]
    fn same_inputs_give_identical_snapshots() {
        let script = [
            (1, Direction::North),
            (2, Direction::North),
            (5, Direction::West),
            (9, Direction::South),
            (9, Direction::South),
        ];
        let first = simulate(&script);
        assert_eq!(first, simulate(&script));
        assert_ne!(first, simulate(&script[..2]));
        // The Flecs `Decay` system ran after the host's running steps.
        let facings: Vec<&Facing> = first
            .entities
            .iter()
            .flat_map(|e| &e.components)
            .filter_map(|c| match c {
                crate::SnapshotComponent::Facing(f) => Some(f),
                _ => None,
            })
            .collect();
        assert_eq!(facings.len(), 4);
        assert!(facings.iter().all(|f| !f.running));
    }
}
