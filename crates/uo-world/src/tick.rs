//! The deterministic tick: the loop that paces it, the systems it runs in order, and how
//! commands and the facts they cause reach the op-log.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;
use tracing::{debug, error, info, warn};
use uo_db::{CommandRecord, LogEntry};
use uo_ecsr::{CombatCmd, CommandRejection, Fact, GameCommand, LabyrinthCmd};
use uo_types::Serial;

use crate::boot::compact;
use crate::command::CommandRules;
use crate::config::ShardConfig;
use crate::floor1::KeptFloor;
use crate::metrics::ShardMetrics;
use crate::state::{Persistence, ShardEvent, ShardState, without_session_mobiles};
use crate::{atlas, command, metrics, regen};

/// The shard loop's links to its owner: the shutdown signal in, the metrics out (RFC-0022).
pub(crate) struct LoopControl {
    pub(crate) shutdown_rx: watch::Receiver<bool>,
    pub(crate) metrics_tx: watch::Sender<ShardMetrics>,
    /// The broker who asks a model for the townsfolk who think, if any (RFC-0018 §4).
    pub(crate) minds: Option<uo_mind::Link>,
    /// The first floor of the running cycle ([`crate::boot::floor_of_the_cycle`]).
    pub(crate) floor: KeptFloor,
}

/// What a command given after tick `tick` needs to know of a shard set as `config`.
pub(crate) fn rules(config: &ShardConfig, tick: u64) -> CommandRules<'_> {
    CommandRules {
        terrain: config.terrain.as_deref(),
        spawn: config.spawn,
        tick: tick.saturating_add(1),
        content: &config.content,
    }
}

impl ShardState {
    /// Saves the world (minus guest mobiles) as a checkpoint at the current tick when a
    /// database is configured, and reports whether it was written. Facts are flushed at the
    /// end of every tick, so the checkpoint contains every fact logged so far. A written
    /// checkpoint also ends a gap in the log (`lost_since`) and records it, so the lost ticks
    /// are never rebuilt without their facts.
    pub(crate) fn save_world(&mut self) -> bool {
        let Some(db) = self.db.as_mut() else {
            return false;
        };
        let snapshot = without_session_mobiles(self.world.snapshot(), &self.session_mobiles.0);
        let saved = match self.lost_since {
            Some(first_lost) => {
                db.save_checkpoint_after_lost_ticks(&snapshot, self.tick, first_lost)
            }
            None => db.save_checkpoint(&snapshot, self.tick),
        };
        match saved {
            Ok(checkpoint) => {
                debug!(
                    entities = snapshot.entities.len(),
                    tick = checkpoint.tick,
                    last_op = checkpoint.last_op_id,
                    "world checkpoint saved"
                );
                if let Some(first_lost) = self.lost_since.take() {
                    info!(
                        tick = checkpoint.tick,
                        first_lost, "op-log resumed after a checkpoint"
                    );
                }
                true
            }
            Err(err) => {
                // While the log is broken this is retried every tick: report it only once.
                if self.lost_since.is_none() {
                    error!(%err, "world save failed");
                }
                false
            }
        }
    }

    /// Applies the configured history retention to the database, if any. Each run after an
    /// autosave deletes only what aged out since the last one, so it stays short. A failure is
    /// logged and retried after the next autosave: it never stops the shard.
    pub(crate) fn compact_history(&mut self) {
        let (Some(db), Some(retention)) = (self.db.as_mut(), self.config.history_retention) else {
            return;
        };
        compact(db, &retention);
    }

    /// Applies `command` to the world and adds it, with its outcome and the facts it caused, to
    /// the running tick's op-log batch. Returns the mobile it created, if any. This and
    /// `progress` are the only ways the shard changes the world.
    pub(crate) fn apply_command(
        &mut self,
        command: GameCommand,
    ) -> Result<Option<Serial>, CommandRejection> {
        self.metrics.commands_applied += 1;
        // Facts recorded before the command are not its effects.
        self.collect_uncaused_facts();
        if matches!(command, GameCommand::AssignMind { .. }) && !self.world.is_recording_facts() {
            self.world.set_fact_recording(true);
        }
        let rules = rules(&self.config, self.tick);
        let result = command::execute(&mut self.world, rules, &command);
        self.session_mobiles.note(&command, result);
        if result.is_ok()
            && let Some(mobile) = regen::watched_by(&command)
        {
            self.regen.watch(mobile);
        }
        if result.is_ok() {
            self.poisons.note(&self.world, &command, self.tick);
        }
        let facts = if self.world.is_recording_facts() {
            self.take_logged_facts()
        } else {
            Vec::new()
        };
        // Every test of a shard that records facts checks what `execute` promises. A step may
        // turn its mobile before the world refuses it.
        #[cfg(test)]
        assert!(
            result.is_ok()
                || facts.is_empty()
                || matches!(
                    command,
                    GameCommand::Move { .. }
                        | GameCommand::MindAct {
                            action: uo_ecsr::MindAction::StepToward { .. },
                            ..
                        }
                ),
            "{command:?} changed the world and was refused: {facts:?}"
        );
        if self.db.is_none() {
            return result;
        }
        self.pending.push(LogEntry {
            command: Some(CommandRecord {
                command,
                result: result.map(|_| ()),
            }),
            facts,
        });
        result
    }

    /// Adds the facts recorded since the last command (if any) to the batch, with no cause.
    pub(crate) fn collect_uncaused_facts(&mut self) {
        if !self.world.is_recording_facts() {
            return;
        }
        let facts = self.take_logged_facts();
        if !facts.is_empty() && self.db.is_some() {
            self.pending.push(LogEntry {
                command: None,
                facts,
            });
        }
    }

    /// Drains the recorded facts, feeding the raw stream to [`crate::MindScheduler`] before filtering
    /// out guest/session mobiles for op-log persistence (RFC-0018 §2).
    pub(crate) fn take_logged_facts(&mut self) -> Vec<Fact> {
        let facts = self.world.drain_facts();
        if !facts.is_empty() {
            self.mind_scheduler
                .observe_facts(&facts, self.tick.saturating_add(1), &self.world);
        }
        if self.db.is_some() {
            self.session_mobiles.loggable(facts)
        } else {
            Vec::new()
        }
    }

    /// Appends the batch of the tick that just ran (its commands, the facts they caused, then
    /// the facts no command caused) to the op-log.
    ///
    /// If the append fails, a checkpoint is saved instead, so recovery never replays a log
    /// with a gap in it. If that fails too, the log is marked broken: nothing more is appended
    /// (a later fact could depend on the lost batch) and every tick retries the checkpoint
    /// until one is written. Recovery meanwhile still finds a consistent prefix of the log.
    pub(crate) fn flush_tick(&mut self) {
        self.collect_uncaused_facts();
        let entries = std::mem::take(&mut self.pending);
        self.readings.watch(self.tick, &entries);
        let Some(db) = self.db.as_mut() else {
            return;
        };
        if self.lost_since.is_some() {
            self.save_world();
            return;
        }
        self.metrics.oplog_entries += u64::try_from(entries.len()).unwrap_or(u64::MAX);
        if let Err(err) = db.append_tick(self.tick, &entries) {
            error!(%err, tick = self.tick, "op-log append failed; saving a checkpoint instead");
            if !self.save_world() {
                error!(
                    tick = self.tick,
                    "op-log stopped until a checkpoint can be saved; retrying every tick"
                );
                self.lost_since = Some(self.tick);
            }
        }
    }

    /// Runs one simulation tick: applies every queued event in arrival order, then advances
    /// the Flecs world by the fixed `dt_secs` (RFC-0008 §2) and applies what its systems
    /// planned (RFC-0033 §4.3).
    ///
    /// Each step is timed as a named phase of [`ShardMetrics::phases_us`] (RFC-0022); a new
    /// step gets a phase of its own.
    pub(crate) async fn run_tick(&mut self, dt_secs: f32) {
        let start = std::time::Instant::now();
        let mut lap = start;
        self.hurry_labyrinth();
        self.run_held_steps().await;
        while let Some((_seq, event)) = self.inbox.pop_front() {
            self.metrics.events_applied += 1;
            match event {
                ShardEvent::Net(event) => self.handle_event(event).await,
                ShardEvent::Password(check) => self.handle_password_check(check).await,
                ShardEvent::Reading(reading) => self.show_reading(*reading).await,
            }
            self.deliver_events().await;
        }
        self.metrics.lap("events", &mut lap);
        self.run_trades().await;
        self.run_parties().await;
        self.run_items().await;
        self.run_litter().await;
        self.run_doors().await;
        self.run_breaches().await;
        self.run_tester_box().await;
        self.metrics.lap("items", &mut lap);
        self.run_fading_essences().await;
        self.metrics.lap("essences", &mut lap);
        self.run_routines().await;
        self.run_intrusions().await;
        self.run_creatures().await;
        self.metrics.lap("creatures", &mut lap);
        self.run_law().await;
        self.run_gossip().await;
        self.metrics.lap("law", &mut lap);
        self.run_combat().await;
        self.run_executions().await;
        self.run_essence_casts().await;
        self.run_rests().await;
        self.run_grapples().await;
        self.run_labyrinth().await;
        self.run_guide().await;
        self.metrics.lap("combat", &mut lap);
        self.run_regen().await;
        self.metrics.lap("regen", &mut lap);
        self.run_poison().await;
        self.metrics.lap("poison", &mut lap);
        self.run_targets().await;
        self.run_bandages().await;
        self.run_taming().await;
        self.run_harvests().await;
        self.run_crafts().await;
        self.run_hunger();
        self.run_skill_decay().await;
        self.metrics.lap("uses", &mut lap);
        self.run_sky().await;
        self.run_weather().await;
        self.run_windows().await;
        self.run_tooltips().await;
        self.metrics.lap("sky", &mut lap);
        if !self.structures_booted {
            self.raise_configured_structures();
        }
        self.run_chemistry().await;
        self.run_marks().await;
        self.metrics.lap("chemistry", &mut lap);
        self.run_minds().await;
        self.metrics.lap("minds", &mut lap);
        // The systems plan for the tick their commands are applied at (`CommandRules::tick`),
        // including BIM-lite SettleAir, StepStructureAtmosphere and Hurt.
        self.world.progress(self.tick.saturating_add(1), dt_secs);
        self.metrics.lap("progress", &mut lap);
        self.run_planned().await;
        self.tick_fire_warnings().await;
        self.tick_fire_collapses().await;
        self.tick_collapses().await;
        self.run_city_fires().await;
        self.tick_wake_sleep();
        self.sync_bim_sessions().await;
        self.metrics.lap("planned", &mut lap);
        self.run_fire_sight().await;
        self.metrics.lap("fire_sight", &mut lap);
        self.run_filling().await;
        self.metrics.lap("filling", &mut lap);
        self.run_live_map().await;
        self.metrics.lap("live_map", &mut lap);
        // Whatever the steps above published is heard before the tick is logged.
        self.deliver_events().await;
        self.tick += 1;
        self.elapsed += 1;
        self.flush_tick();
        self.start_readings();
        self.metrics.lap("oplog", &mut lap);
        self.metrics.finish_tick(start);
    }

    /// Applies what the Flecs systems planned during `progress` (RFC-0033 §4.3), in the
    /// serial order they come in, each through [`Self::apply_command`] so it is logged. The
    /// players a floor's expulsion moved are shown where they arrive, the pets left on the floor
    /// go after them, the portals it took away leave the plaza's screens, and whoever wakes from
    /// a knockout is seen to get up. Whom smoke and heat hurt is seen to lose hits, fall or die.
    pub(crate) async fn run_planned(&mut self) {
        for command in self.world.drain_pending_commands() {
            if let GameCommand::Combat(CombatCmd::Hurt { mobile, damage }) = command {
                self.hurt(mobile, damage).await;
                continue;
            }
            let (expelled, portals) = match &command {
                GameCommand::Labyrinth(LabyrinthCmd::ExpelFloor { facet, .. }) => {
                    (self.players_on(*facet), self.portals_standing())
                }
                _ => (Vec::new(), Vec::new()),
            };
            let returning = match &command {
                GameCommand::Labyrinth(LabyrinthCmd::ExpelFloor { facet, .. }) => {
                    self.explorers_inside(*facet)
                }
                _ => Vec::new(),
            };
            let closing = match &command {
                GameCommand::Labyrinth(LabyrinthCmd::ExpelFloor {
                    facet,
                    to_facet,
                    to_pos,
                }) => Some((*facet, *to_facet, *to_pos)),
                _ => None,
            };
            let way_down = match &command {
                GameCommand::Labyrinth(LabyrinthCmd::SetPortalState { portal, open: true }) => {
                    self.is_closed_descent(*portal)
                }
                _ => false,
            };
            let woken = match &command {
                GameCommand::Combat(CombatCmd::ReviveDowned { mobile, .. }) => Some(*mobile),
                _ => None,
            };
            if self.apply_command(command).is_ok() {
                if way_down {
                    self.announce_descents().await;
                }
                if let Some(woken) = woken {
                    self.tell_mobile(woken, "You wake up.").await;
                    self.got_up(woken).await;
                }
                self.hide_fallen_portals(portals).await;
                for leaving in expelled {
                    self.show_expelled(leaving).await;
                }
                if let Some((floor, facet, to)) = closing {
                    self.cast_out_pets(floor, facet, to).await;
                }
                self.welcome_back(returning).await;
            }
        }
    }
}

pub(crate) async fn run_shard_loop(
    config: ShardConfig,
    local_addr: SocketAddr,
    advertise_ip: Ipv4Addr,
    mut net_handle: uo_net::NetHandle,
    control: LoopControl,
    persistence: Persistence,
    seeds: &[(u64, Vec<String>)],
) {
    let LoopControl {
        mut shutdown_rx,
        metrics_tx,
        minds,
        floor,
    } = control;
    let dt_secs = config.tick_interval.as_secs_f32().max(0.001);
    let tick_interval = config.tick_interval.max(Duration::from_millis(1));
    let max_catch_up = config.max_catch_up_ticks;
    let mut autosave = tokio::time::interval(config.autosave_interval.max(Duration::from_secs(1)));
    autosave.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    autosave.tick().await; // the first tick fires immediately

    let commands_tx = net_handle.commands_tx.clone();
    let mut state = ShardState::on(
        floor,
        config,
        local_addr,
        advertise_ip,
        commands_tx,
        persistence,
    );
    state.thinkers.connect(minds);
    atlas::redraw(&state.config, &state.floor_content, atlas::Part::Whole);
    state.log_out_characters();
    state.give_rule_keys();
    state.follow_the_content();
    state.hang_doors();
    state.raise_configured_structures();
    state.know_breaches();
    state.seed_characters(seeds);
    let mut deadline = Instant::now() + tick_interval;

    // `biased;` polls in a fixed order (shutdown, tick, events, autosave) instead of tokio's
    // random pick, and events only enter the inbox: the world changes only inside `run_tick`.
    loop {
        tokio::select! {
            biased;
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    info!("uo-world shard loop shutting down");
                    break;
                }
            }
            () = tokio::time::sleep_until(deadline) => {
                state.run_tick(dt_secs).await;
                let (next, skipped) =
                    next_tick_deadline(deadline, Instant::now(), tick_interval, max_catch_up);
                if skipped > 0 {
                    warn!(tick = state.tick, skipped, "shard loop fell behind; skipped ticks");
                    state.metrics.ticks_skipped += skipped;
                    state.elapsed += skipped;
                }
                deadline = next;
                if state.tick.is_multiple_of(metrics::PUBLISH_EVERY_TICKS) {
                    metrics_tx.send_replace(state.metrics_snapshot());
                }
            }
            maybe_event = net_handle.events_rx.recv() => {
                match maybe_event {
                    Some(event) => state.enqueue(event),
                    None => {
                        info!("uo-net event channel closed; exiting shard loop");
                        break;
                    }
                }
            }
            Some(check) = state.checks_rx.recv() => state.enqueue_check(check),
            Some(reading) = state.readings.done_rx.recv() => {
                state.push_event(ShardEvent::Reading(Box::new(reading)));
            }
            _ = autosave.tick(), if state.db.is_some() => {
                let started = std::time::Instant::now();
                if state.save_world() {
                    state.compact_history();
                }
                state.metrics.autosaves += 1;
                state.metrics.autosave_us.record_duration(started.elapsed());
            }
        }
    }

    // Apply what already arrived (disconnects especially), and log the commands still waiting
    // for a tick (the seed characters of a shard stopped before its first tick), then log out
    // whoever is still playing, in a tick of its own so the op-log has it, before the final save.
    if !state.inbox.is_empty() || !state.pending.is_empty() {
        state.run_tick(dt_secs).await;
    }
    // What a stone was asked and nobody will see now costs no charge.
    let given_back = state.give_back_readings();
    if state.log_out_characters() + given_back > 0 {
        state.run_tick(dt_secs).await;
    }
    state.save_world();
    metrics_tx.send_replace(state.metrics_snapshot());
    net_handle.shutdown();
}

/// Deadline of the tick after the one due at `deadline`, given that it finished at `now`.
///
/// A late loop runs the following ticks back-to-back (their deadlines are already past) until
/// it is at most `max_catch_up` ticks behind; ticks beyond that are skipped, and the count is
/// returned so the skip is visible. Simulation time is the tick count, so skipping only slows
/// the world relative to wall time and never changes what a replay computes.
pub(crate) fn next_tick_deadline(
    deadline: Instant,
    now: Instant,
    interval: Duration,
    max_catch_up: u32,
) -> (Instant, u64) {
    let next = deadline + interval;
    let behind = now.saturating_duration_since(next);
    let allowed = interval.saturating_mul(max_catch_up);
    if behind <= allowed {
        return (next, 0);
    }
    let excess = behind - allowed;
    let interval_nanos = interval.as_nanos().max(1);
    let skipped = excess.as_nanos().div_ceil(interval_nanos);
    let skipped_u32 = u32::try_from(skipped).unwrap_or(u32::MAX);
    (
        next + interval.saturating_mul(skipped_u32),
        u64::try_from(skipped).unwrap_or(u64::MAX),
    )
}
