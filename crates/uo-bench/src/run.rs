//! One run (RFC-0022 §3–§4): start a `uo-server` binary, bring the bots to steady state,
//! measure a window from three sides, stop everything and write the report.

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::process::{Child, Command};
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, timeout};
use uo_smoke::READ_TIMEOUT;
use uo_world::{DEFAULT_SPAWN_POS, LifeMetrics, MetricsLine};

use crate::bot::{
    BotEvent, BotOutcome, BotPlan, BotStats, Phase, home_of, home_offset, loopback_for, run_bot,
};
use crate::procstat::{ProcReader, clock_ticks_per_second};
use crate::report::{
    MetricSet, REPORT_SCHEMA, RunReport, put_bots, put_crossings, put_life, put_process, put_shard,
};
use crate::scenario::Scenario;

/// Environment variable naming the file `uo-server` appends its metrics to.
pub const METRICS_FILE_ENV: &str = "UO_METRICS_FILE";

/// What to run.
#[derive(Debug, Clone)]
pub struct RunOptions {
    /// The `uo-server` binary.
    pub server: PathBuf,
    /// The scenario.
    pub scenario: Scenario,
    /// Label written into the report (`base`, `head`, ...).
    pub label: String,
    /// Keep the run's directory (database, server log, metrics file) instead of deleting it.
    pub keep: bool,
}

/// Runs one scenario against one server binary.
///
/// # Errors
/// The server would not start or no bot could enter the world.
pub async fn run(options: &RunOptions) -> Result<RunReport, String> {
    let dir = run_dir()?;
    let result = run_in(options, &dir).await;
    if options.keep || result.is_err() {
        eprintln!("[bench] run files kept in {}", dir.display());
    } else {
        let _ = std::fs::remove_dir_all(&dir);
    }
    result
}

fn run_dir() -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("uo-bench-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    Ok(dir)
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn free_port() -> Result<u16, String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .map_err(|e| format!("finding a free port: {e}"))?;
    listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| format!("finding a free port: {e}"))
}

/// Why there is no server to measure.
#[derive(Debug)]
enum NoServer {
    /// It refused the scenario's config: a revision older than one of its keys, or a mistake in it.
    Refused(String),
    /// Anything else.
    Failed(String),
}

impl From<String> for NoServer {
    fn from(error: String) -> Self {
        Self::Failed(error)
    }
}

/// What `uo-server` puts before the reason it refuses a config file.
const CONFIG_REFUSED: &str = "error: config:";

/// The reason in `log` for which a server refused its config, on one line, if it did.
fn config_refusal(log: &str) -> Option<String> {
    let (_, why) = log.split_once(CONFIG_REFUSED)?;
    // TOML errors quote the file first and give the reason last, with every key they know.
    let reason = why.lines().rev().map(str::trim).find(|l| !l.is_empty())?;
    let reason = reason.split(", expected").next().unwrap_or(reason);
    Some(reason.to_string())
}

async fn start_server(options: &RunOptions, dir: &Path, port: u16) -> Result<Child, NoServer> {
    options.scenario.server.check_config()?;
    let server = std::fs::canonicalize(&options.server)
        .map_err(|e| format!("server binary {}: {e}", options.server.display()))?;
    let log = std::fs::File::create(dir.join("server.log")).map_err(|e| e.to_string())?;
    let log_err = log.try_clone().map_err(|e| e.to_string())?;
    let mut command = Command::new(server);
    command
        .current_dir(dir)
        .args(["--ip", "127.0.0.1", "--port", &port.to_string()])
        .env(METRICS_FILE_ENV, dir.join("metrics.jsonl"))
        .env(
            "RUST_LOG",
            std::env::var("UO_BENCH_SERVER_LOG").unwrap_or_else(|_| "warn".to_string()),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err))
        .kill_on_drop(true);
    if !options.scenario.server.land {
        command.arg("--flat");
    }
    if let Some(config) = &options.scenario.server.config {
        let config = std::fs::canonicalize(config)
            .map_err(|e| format!("server config {}: {e}", config.display()))?;
        command.arg("--config").arg(config);
    }
    if options.scenario.server.database() {
        command.arg("--db-path").arg(dir.join("world.db"));
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("starting {}: {e}", options.server.display()))?;

    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if tokio::net::TcpStream::connect(addr).await.is_ok() {
            return Ok(child);
        }
        if let Ok(Some(status)) = child.try_wait() {
            let log = std::fs::read_to_string(dir.join("server.log")).unwrap_or_default();
            return Err(match config_refusal(&log) {
                Some(why) => NoServer::Refused(why),
                None => NoServer::Failed(format!(
                    "the server exited with {status} before listening:\n{}",
                    log_tail(dir)
                )),
            });
        }
        if Instant::now() > deadline {
            return Err(NoServer::Failed(format!(
                "the server did not listen on {addr} within 60 s:\n{}",
                log_tail(dir)
            )));
        }
        sleep(Duration::from_millis(50)).await;
    }
}

fn log_tail(dir: &Path) -> String {
    let log = std::fs::read_to_string(dir.join("server.log")).unwrap_or_default();
    let lines: Vec<&str> = log.lines().collect();
    lines[lines.len().saturating_sub(20)..].join("\n")
}

/// Stops the server as Ctrl-C would, so it saves and writes its last metrics.
async fn stop_server(mut child: Child) -> Result<(), String> {
    if let Some(pid) = child.id() {
        let _ = Command::new("kill")
            .args(["-INT", &pid.to_string()])
            .status()
            .await;
    }
    match timeout(Duration::from_secs(60), child.wait()).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => Err(format!("the server exited with {status}")),
        Ok(Err(e)) => Err(format!("waiting for the server: {e}")),
        Err(_) => {
            let _ = child.kill().await;
            Err("the server did not stop within 60 s of SIGINT; killed".to_string())
        }
    }
}

/// Where each bot is and what it is doing, as the run waits for steady state.
#[derive(Debug, Default)]
struct Roll {
    entered: u32,
    home: u32,
    hunting: u32,
    failed: u32,
    errors: Vec<String>,
}

impl Roll {
    fn settled(&self) -> u32 {
        self.home + self.failed
    }

    fn apply(&mut self, event: BotEvent) {
        match event {
            BotEvent::Entered { .. } => self.entered += 1,
            BotEvent::Home { .. } => self.home += 1,
            BotEvent::Hunting { .. } => self.hunting += 1,
            BotEvent::Failed { index, error } => {
                self.failed += 1;
                if self.errors.len() < 5 {
                    self.errors.push(format!("bot {index}: {error}"));
                }
            }
        }
    }
}

async fn run_in(options: &RunOptions, dir: &Path) -> Result<RunReport, String> {
    let scenario = &options.scenario;
    let load = scenario.load;
    let port = free_port()?;
    let server = match start_server(options, dir, port).await {
        Ok(server) => server,
        Err(NoServer::Refused(why)) => {
            return Ok(unplayed(
                options,
                format!("the server refused the scenario's config: {why}"),
            ));
        }
        Err(NoServer::Failed(error)) => return Err(error),
    };
    let pid = server.id().unwrap_or(0);
    let mut proc_reader = ProcReader::new(pid);
    let mut notes = Vec::new();
    if proc_reader.is_none() {
        notes.push("no /proc on this system: process metrics are missing".to_string());
    }

    let (phase_tx, phase_rx) = watch::channel(Phase::Warmup);
    let (events_tx, mut events_rx) = mpsc::unbounded_channel();
    let spawn = (DEFAULT_SPAWN_POS.x, DEFAULT_SPAWN_POS.y);
    let mut bots = Vec::new();
    let started = Instant::now();
    for index in 0..load.bots {
        let plan = BotPlan {
            index,
            server: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            local_ip: cfg!(target_os = "linux").then(|| loopback_for(index)),
            home: home_of(index, load.bots, load.spread, spawn),
            home_offset: (scenario.server.land && scenario.hunt.is_none())
                .then(|| home_offset(index, load.bots, load.spread)),
            load,
            portals: scenario.portals,
            hunt: scenario.hunt,
            login_patience: READ_TIMEOUT,
        };
        bots.push(tokio::spawn(run_bot(
            plan,
            phase_rx.clone(),
            events_tx.clone(),
        )));
        if load.login_interval_ms > 0 {
            sleep(Duration::from_millis(load.login_interval_ms)).await;
        }
    }
    drop(events_tx);

    // Steady state: every bot is home or gave up, then the warmup passes.
    let mut roll = Roll::default();
    let deadline = started + scenario.run.login_timeout();
    while roll.settled() < load.bots {
        let left = deadline.saturating_duration_since(Instant::now());
        match timeout(left, events_rx.recv()).await {
            Ok(Some(event)) => roll.apply(event),
            Ok(None) => break,
            Err(_) => {
                notes.push(format!(
                    "only {} of {} bots reached their home within {} s",
                    roll.home, load.bots, scenario.run.login_timeout_s
                ));
                break;
            }
        }
    }
    eprintln!(
        "[bench] {} bots in the world, {} home, {} failed after {:.1} s",
        roll.entered,
        roll.home,
        roll.failed,
        started.elapsed().as_secs_f64()
    );
    if roll.entered == 0 {
        let _ = phase_tx.send(Phase::Stop);
        let _ = stop_server(server).await;
        return Err(format!(
            "no bot entered the world: {}\n{}",
            roll.errors.join("; "),
            log_tail(dir)
        ));
    }
    let _ = phase_tx.send(Phase::Descend);
    sleep(scenario.run.warmup()).await;

    // The measured window.
    let ticks_per_second = clock_ticks_per_second();
    let proc_start = proc_reader.as_mut().and_then(|r| r.sample().ok());
    let window_start_ms = unix_ms();
    let window_start = Instant::now();
    let _ = phase_tx.send(Phase::Measure);
    let mut rss_peak_kib = proc_start.map_or(0, |s| s.rss_kib);
    let measure = scenario.run.measure();
    while window_start.elapsed() < measure {
        let left = measure.saturating_sub(window_start.elapsed());
        sleep(left.min(Duration::from_secs(1))).await;
        if let Some(sample) = proc_reader.as_mut().and_then(|r| r.sample().ok()) {
            rss_peak_kib = rss_peak_kib.max(sample.rss_kib);
        }
    }
    let proc_end = proc_reader.as_mut().and_then(|r| r.sample().ok());
    let seconds = window_start.elapsed().as_secs_f64();
    let window_end_ms = unix_ms();
    let _ = phase_tx.send(Phase::Stop);
    while let Ok(Some(event)) = timeout(Duration::from_millis(10), events_rx.recv()).await {
        roll.apply(event);
    }

    let mut stats = BotStats::default();
    let mut in_world = 0;
    for bot in bots {
        let outcome: BotOutcome = timeout(Duration::from_secs(10), bot)
            .await
            .map_err(|_| "a bot did not stop within 10 s".to_string())?
            .map_err(|e| format!("a bot task failed: {e}"))?;
        if outcome.entered {
            in_world += 1;
            stats.merge(&outcome.stats);
        }
    }
    if let Err(error) = stop_server(server).await {
        notes.push(error);
    }
    if roll.failed > 0 {
        notes.push(format!(
            "{} bots stopped early, for example: {}",
            roll.failed,
            roll.errors.join("; ")
        ));
    }

    let mut set = MetricSet::default();
    if let (Some(start), Some(end)) = (proc_start, proc_end) {
        put_process(
            &mut set,
            &start,
            &end,
            rss_peak_kib,
            seconds,
            ticks_per_second,
        );
    }
    let mut fighting = None;
    match shard_window(&dir.join("metrics.jsonl"), window_start_ms, window_end_ms) {
        Ok(ShardWindow { start, end, lives }) => {
            let span = as_secs(end.unix_ms.saturating_sub(start.unix_ms));
            put_shard(&mut set, &start.metrics, &end.metrics, span.max(0.001));
            fighting = put_life(&mut set, &lives);
        }
        Err(why) => notes.push(format!("shard metrics missing: {why}")),
    }
    put_bots(&mut set, &stats, seconds);
    let shortfall = scenario.portals.and_then(|portals| {
        put_crossings(&mut set, &stats);
        portals.shortfall(stats.blue_crossings, stats.red_crossings)
    });
    let asleep = scenario
        .hunt
        .and_then(|hunt| hunt.shortfall(stats.hunters, load.bots, fighting));
    let stood = walked_shortfall(
        load.move_interval_ms,
        stats.moves_sent,
        stats.moves_accepted,
        stats.move_rejects,
    );
    let shortfall = shortfall.or(asleep).or(stood);

    // Less load can look faster: a run that measured fewer bots, or bots still travelling,
    // is kept for reading but left out of comparisons.
    let dropped = (roll.home < load.bots || roll.failed > 0).then(|| {
        format!(
            "{} of {} bots were home, {} stopped early",
            roll.home.min(load.bots),
            load.bots,
            roll.failed
        )
    });
    let unplayed = shortfall.is_some();
    let reasons: Vec<String> = shortfall.into_iter().chain(dropped).collect();
    let incomplete = (!reasons.is_empty()).then(|| reasons.join("; "));
    if let Some(why) = &incomplete {
        eprintln!("[bench] incomplete run, left out of comparisons: {why}");
    }

    Ok(RunReport {
        schema: REPORT_SCHEMA,
        label: options.label.clone(),
        scenario: scenario.name.clone(),
        bots_planned: load.bots,
        bots_in_world: in_world,
        measured_s: seconds,
        started_unix_ms: window_start_ms,
        metrics: set.0,
        notes,
        incomplete,
        unplayed,
    })
}

/// Why a scenario whose bots were asked to walk did not play when none took a single step.
fn walked_shortfall(
    move_interval_ms: u64,
    moves_sent: u64,
    moves_accepted: u64,
    move_rejects: u64,
) -> Option<String> {
    (move_interval_ms > 0 && moves_accepted == 0).then(|| {
        format!(
            "no bot took a step during the measured window (sent {moves_sent}, rejected {move_rejects})"
        )
    })
}

/// The report of a run that measured nothing, and `why`.
fn unplayed(options: &RunOptions, why: String) -> RunReport {
    RunReport {
        schema: REPORT_SCHEMA,
        label: options.label.clone(),
        scenario: options.scenario.name.clone(),
        bots_planned: options.scenario.load.bots,
        bots_in_world: 0,
        measured_s: 0.0,
        started_unix_ms: unix_ms(),
        metrics: MetricSet::default().0,
        notes: Vec::new(),
        incomplete: Some(why),
        unplayed: true,
    }
}

#[allow(clippy::cast_precision_loss)]
fn as_secs(ms: u64) -> f64 {
    ms as f64 / 1_000.0
}

/// What a metrics file tells of the measured window.
#[derive(Debug)]
struct ShardWindow {
    /// The two snapshots that best bracket it: the last written at or before its start (or the
    /// first after it) and the last written by its end.
    start: MetricsLine,
    end: MetricsLine,
    /// Who was up and fighting, in every snapshot after the first up to the last.
    lives: Vec<LifeMetrics>,
}

/// The window from `start_ms` to `end_ms` as the metrics file at `path` tells it.
fn shard_window(path: &Path, start_ms: u64, end_ms: u64) -> Result<ShardWindow, String> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        format!("{e} (a server older than RFC-0022 does not write {METRICS_FILE_ENV})")
    })?;
    let lines: Vec<MetricsLine> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let start = lines
        .iter()
        .rev()
        .find(|l| l.unix_ms <= start_ms)
        .or_else(|| lines.iter().find(|l| l.unix_ms >= start_ms))
        .ok_or("the metrics file is empty")?;
    // Not the snapshot written at shutdown, after the bots left.
    let end = lines
        .iter()
        .rev()
        .find(|l| l.unix_ms <= end_ms && l.unix_ms > start.unix_ms)
        .ok_or("no snapshot was written during the window")?;
    let inside = |line: &&MetricsLine| line.unix_ms > start.unix_ms && line.unix_ms <= end.unix_ms;
    let lives = lines.iter().filter(inside);
    Ok(ShardWindow {
        start: start.clone(),
        end: end.clone(),
        lives: lives.filter_map(|line| line.metrics.life).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use uo_types::{Facet, Point3D};
    use uo_world::{
        LabyrinthPlaza, Landing, ShardConfig, ShardMetrics, play_rafdonia_plaza, spawn_shard,
        stand_in_rafdonia,
    };

    use crate::scenario::{HuntSection, LoadSection, PortalSection};

    #[test]
    fn the_window_is_bracketed_by_snapshots() -> Result<(), String> {
        let dir = run_dir()?;
        let path = dir.join("metrics.jsonl");
        let line = |unix_ms, ticks_run| {
            let metrics = ShardMetrics {
                ticks_run,
                life: Some(LifeMetrics {
                    creatures_fighting: ticks_run,
                    ..LifeMetrics::default()
                }),
                ..ShardMetrics::default()
            };
            serde_json::to_string(&MetricsLine { unix_ms, metrics }).unwrap_or_default()
        };
        let text = [
            line(1_000, 1),
            line(2_000, 2),
            line(3_000, 3),
            line(9_000, 4),
        ]
        .join("\n");
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
        let window = shard_window(&path, 1_500, 3_100)?;
        let (start, end) = (window.start.unix_ms, window.end.unix_ms);
        assert_eq!((start, end), (1_000, 3_000));
        let mut set = MetricSet::default();
        assert_eq!(put_life(&mut set, &window.lives), Some(2.5));
        assert_eq!(
            set.0["shard.life.creatures_fighting.min"].value, 2.0,
            "the one before the window is left out"
        );
        assert_eq!(put_life(&mut set, &[]), None);
        let window = shard_window(&path, 500, 3_100)?;
        assert_eq!(window.start.unix_ms, 1_000);
        assert!(shard_window(&path, 9_500, 9_600).is_err());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// Ends a test that hangs. No test may need it to pass: a busy machine is late (issue #646).
    const PATIENCE: Duration = Duration::from_secs(120);

    /// Bots of `load` against an in-process shard of `config`: they log in as guests, settle,
    /// and are measured for `window`. Returns what they saw.
    async fn drive(
        config: ShardConfig,
        load: LoadSection,
        portals: Option<PortalSection>,
        window: Duration,
    ) -> Result<BotStats, String> {
        let (stats, _) = drive_to(config, load, (portals, None), window).await?;
        Ok(stats)
    }

    /// [`drive`], on a hunt too, once all are down. Returns also who was up and
    /// fighting as the window closed.
    async fn drive_to(
        config: ShardConfig,
        load: LoadSection,
        (portals, hunt): (Option<PortalSection>, Option<HuntSection>),
        window: Duration,
    ) -> Result<(BotStats, LifeMetrics), String> {
        let shard = spawn_shard(config)
            .await
            .map_err(|e| format!("spawn_shard: {e}"))?;
        let server = shard.local_addr;
        let (phase_tx, phase_rx) = watch::channel(Phase::Warmup);
        let (events_tx, mut events_rx) = mpsc::unbounded_channel();
        let spawn = (DEFAULT_SPAWN_POS.x, DEFAULT_SPAWN_POS.y);
        let mut bots = Vec::new();
        for index in 0..load.bots {
            let plan = BotPlan {
                index,
                server,
                local_ip: None,
                home: home_of(index, load.bots, load.spread, spawn),
                home_offset: None,
                load,
                portals,
                hunt,
                login_patience: PATIENCE,
            };
            bots.push(tokio::spawn(run_bot(
                plan,
                phase_rx.clone(),
                events_tx.clone(),
            )));
        }
        let mut roll = Roll::default();
        while roll.settled() < load.bots {
            let event = timeout(PATIENCE, events_rx.recv())
                .await
                .map_err(|_| format!("bots did not settle: {roll:?}"))?
                .ok_or("event channel closed")?;
            roll.apply(event);
        }
        assert_eq!(roll.home, load.bots, "{roll:?}");
        if hunt.is_some() {
            phase_tx.send(Phase::Descend).map_err(|e| e.to_string())?;
            let deadline = Instant::now() + PATIENCE;
            while roll.hunting + roll.failed < load.bots {
                let left = deadline.saturating_duration_since(Instant::now());
                let event = timeout(left, events_rx.recv())
                    .await
                    .map_err(|_| {
                        format!(
                            "only {} of {} bots went down within {PATIENCE:?}",
                            roll.hunting, load.bots
                        )
                    })?
                    .ok_or("event channel closed")?;
                roll.apply(event);
            }
            if roll.failed > 0 {
                return Err(format!(
                    "{} bots failed before going down: {}",
                    roll.failed,
                    roll.errors.join("; ")
                ));
            }
        }
        phase_tx.send(Phase::Measure).map_err(|e| e.to_string())?;
        sleep(window).await;
        let life = shard.metrics().borrow().life.unwrap_or_default();
        phase_tx.send(Phase::Stop).map_err(|e| e.to_string())?;
        let mut stats = BotStats::default();
        for bot in bots {
            let outcome = bot.await.map_err(|e| e.to_string())?;
            assert!(outcome.entered);
            assert_eq!(outcome.error, None);
            stats.merge(&outcome.stats);
        }
        shard.shutdown_and_wait().await;
        Ok((stats, life))
    }

    fn local_config() -> ShardConfig {
        ShardConfig::for_bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
    }

    /// Three bots log in as guests, reach home and time moves and pings during a short window.
    #[tokio::test]
    async fn bots_reach_steady_state_and_measure() -> Result<(), String> {
        let load = LoadSection {
            bots: 3,
            spread: 3,
            wander: 2,
            move_interval_ms: 100,
            ping_interval_ms: 100,
            speech_interval_ms: 150,
            ..LoadSection::default()
        };
        let stats = drive(local_config(), load, None, Duration::from_millis(800)).await?;
        assert_eq!(stats.bots, 3);
        assert!(stats.move_rtt_us.count() > 5, "{stats:?}");
        assert!(stats.ping_rtt_us.count() > 5, "{stats:?}");
        assert!(stats.speech_rtt_us.count() > 0, "{stats:?}");
        assert!(stats.rx_bytes > 0);
        assert_eq!(stats.login_us.count(), 3);
        assert_eq!(stats.blue_crossings + stats.red_crossings, 0);
        let mut set = MetricSet::default();
        put_bots(&mut set, &stats, 0.8);
        assert!(set.0.contains_key("bots.move_rtt.p99"));
        Ok(())
    }

    /// The bundled plaza's portals, asking for one crossing through each.
    const PORTALS: PortalSection = PortalSection {
        blue: (DEFAULT_SPAWN_POS.x - 3, DEFAULT_SPAWN_POS.y),
        red: (DEFAULT_SPAWN_POS.x + 3, DEFAULT_SPAWN_POS.y),
        min_crossings: 1,
    };
    const QUICK_WALKERS: LoadSection = LoadSection {
        bots: 4,
        login_interval_ms: 0,
        spread: 1,
        wander: 1,
        move_interval_ms: 20,
        running: false,
        ping_interval_ms: 0,
        speech_interval_ms: 0,
    };

    /// Four bots on a plaza whose cycle takes two seconds go down through the portal of each,
    /// come back with the floor's end, and are counted.
    #[tokio::test]
    async fn bots_go_down_through_both_portals_and_come_back() -> Result<(), String> {
        let mut config = local_config();
        config.tick_interval = Duration::from_millis(10);
        config.labyrinth = Some(LabyrinthPlaza {
            facet: Facet::Felucca,
            blue_at: Point3D::new(PORTALS.blue.0, PORTALS.blue.1, DEFAULT_SPAWN_POS.z),
            red_at: Point3D::new(PORTALS.red.0, PORTALS.red.1, DEFAULT_SPAWN_POS.z),
        });
        config.labyrinth_hurry = Some(50);
        let stats = drive(config, QUICK_WALKERS, Some(PORTALS), Duration::from_secs(5)).await?;
        let (blue, red) = (stats.blue_crossings, stats.red_crossings);
        assert_eq!(PORTALS.shortfall(blue, red), None, "{stats:?}");
        assert!(stats.expulsions > 0, "{stats:?}");
        assert!(stats.crossing_us.count() > 0, "{stats:?}");
        Ok(())
    }

    /// Bots on the land the nests' scenario plays on wait on its plaza, go down through the Blue
    /// portal, each into a nest, and wake what lives there and fight it.
    #[tokio::test]
    async fn hunting_bots_go_down_and_fight_in_the_nests() -> Result<(), String> {
        let (terrain, island) = stand_in_rafdonia(24_301).map_err(|e| e.to_string())?;
        let plaza = island.plaza();
        let mut config = ShardConfig {
            spawn: (Facet::Felucca, plaza),
            terrain: Some(terrain),
            rafdonia: Some(island),
            live_map: true,
            labyrinth_landing: Some(Landing::Nests),
            ..local_config()
        };
        play_rafdonia_plaza(&mut config, plaza);
        let hunt = HuntSection {
            portal: (plaza.x - 3, plaza.y),
            min_fighting: 1,
        };
        let load = LoadSection {
            bots: 16,
            wander: 40,
            move_interval_ms: 100,
            running: true,
            ..QUICK_WALKERS
        };
        let window = Duration::from_secs(4);
        let (stats, life) = drive_to(config, load, (None, Some(hunt)), window).await?;
        assert_eq!(stats.hunters, 16, "{stats:?}");
        assert!(life.creatures_awake > 0, "{life:?}");
        assert!(life.creatures_fighting > 0, "{life:?}");
        assert!(life.players_fighting > 0, "{life:?}");
        assert!(
            stats.rx_packets.contains_key(&0x40),
            "they are sent the land"
        );
        Ok(())
    }

    /// The same bots where no portal ever opens: nobody crosses, and the run says so.
    #[tokio::test]
    async fn bots_with_no_portal_to_take_are_a_shortfall() -> Result<(), String> {
        let stats = drive(
            local_config(),
            QUICK_WALKERS,
            Some(PORTALS),
            Duration::from_secs(1),
        )
        .await?;
        assert!(stats.moves_sent > 0, "they walked all the same: {stats:?}");
        assert!(
            PORTALS
                .shortfall(stats.blue_crossings, stats.red_crossings)
                .is_some()
        );
        Ok(())
    }

    #[test]
    fn a_refused_config_is_told_from_a_crash() {
        let refused = "error: config: /x/a.server.toml: TOML parse error at line 3, column 1\n  |\n3 | labyrinth_hurry = 300\n  | ^^^^^^^^^^^^^^^\nunknown field `labyrinth_hurry`, expected one of `name`, `ip`\n\n";
        assert_eq!(
            config_refusal(refused).as_deref(),
            Some("unknown field `labyrinth_hurry`")
        );
        assert_eq!(config_refusal("thread 'main' panicked at src/x.rs"), None);
        assert_eq!(config_refusal(""), None);
    }

    #[test]
    fn standing_still_when_asked_to_walk_is_unplayed() {
        assert_eq!(walked_shortfall(0, 0, 0, 0), None);
        assert_eq!(walked_shortfall(200, 10, 5, 5), None);
        let msg = walked_shortfall(200, 100, 0, 100).unwrap_or_default();
        assert!(msg.contains("no bot took a step"), "{msg}");
        assert!(msg.contains("sent 100, rejected 100"), "{msg}");
    }

    #[test]
    fn floor1_nests_portal_matches_default_island() -> Result<(), String> {
        let (_, island) = stand_in_rafdonia(24_301).map_err(|e| e.to_string())?;
        let plaza = island.plaza();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("scenarios/floor1-nests.toml");
        let scenario = Scenario::load(&path)?;
        let hunt = scenario.hunt.ok_or("floor1-nests has no [hunt]")?;
        assert_eq!(hunt.portal, (plaza.x - 3, plaza.y));
        Ok(())
    }
}
