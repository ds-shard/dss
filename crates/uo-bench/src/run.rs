//! One run (RFC-0022 §3–§4): start a `uo-server` binary, bring the bots to steady state,
//! measure a window from three sides, stop everything and write the report.

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::process::{Child, Command};
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, timeout};
use uo_world::{DEFAULT_SPAWN_POS, MetricsLine};

use crate::bot::{BotEvent, BotOutcome, BotPlan, BotStats, Phase, home_of, loopback_for, run_bot};
use crate::procstat::{ProcReader, clock_ticks_per_second};
use crate::report::{MetricSet, REPORT_SCHEMA, RunReport, put_bots, put_process, put_shard};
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

async fn start_server(options: &RunOptions, dir: &Path, port: u16) -> Result<Child, String> {
    options.scenario.server.check_config()?;
    let server = std::fs::canonicalize(&options.server)
        .map_err(|e| format!("server binary {}: {e}", options.server.display()))?;
    let log = std::fs::File::create(dir.join("server.log")).map_err(|e| e.to_string())?;
    let log_err = log.try_clone().map_err(|e| e.to_string())?;
    let mut command = Command::new(server);
    command
        .current_dir(dir)
        .args(["--ip", "127.0.0.1", "--port", &port.to_string(), "--flat"])
        .env(METRICS_FILE_ENV, dir.join("metrics.jsonl"))
        .env(
            "RUST_LOG",
            std::env::var("UO_BENCH_SERVER_LOG").unwrap_or_else(|_| "warn".to_string()),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err))
        .kill_on_drop(true);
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
            return Err(format!(
                "the server exited with {status} before listening:\n{}",
                log_tail(dir)
            ));
        }
        if Instant::now() > deadline {
            return Err(format!(
                "the server did not listen on {addr} within 60 s:\n{}",
                log_tail(dir)
            ));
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
    let server = start_server(options, dir, port).await?;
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
            load,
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
    match shard_window(&dir.join("metrics.jsonl"), window_start_ms, window_end_ms) {
        Ok((start, end)) => {
            let span = as_secs(end.unix_ms.saturating_sub(start.unix_ms));
            put_shard(&mut set, &start.metrics, &end.metrics, span.max(0.001));
        }
        Err(why) => notes.push(format!("shard metrics missing: {why}")),
    }
    put_bots(&mut set, &stats, seconds);

    // Less load can look faster: a run that measured fewer bots, or bots still travelling,
    // is kept for reading but left out of comparisons.
    let incomplete = (roll.home < load.bots || roll.failed > 0).then(|| {
        format!(
            "{} of {} bots were home, {} stopped early",
            roll.home.min(load.bots),
            load.bots,
            roll.failed
        )
    });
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
    })
}

#[allow(clippy::cast_precision_loss)]
fn as_secs(ms: u64) -> f64 {
    ms as f64 / 1_000.0
}

/// The two snapshots in a metrics file that best bracket the window from `start_ms` to
/// `end_ms`: the last written at or before the start (or the first after it) and the last
/// written by the end.
fn shard_window(
    path: &Path,
    start_ms: u64,
    end_ms: u64,
) -> Result<(MetricsLine, MetricsLine), String> {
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
    Ok((start.clone(), end.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use uo_world::{ShardConfig, ShardMetrics, spawn_shard};

    use crate::scenario::LoadSection;

    #[test]
    fn the_window_is_bracketed_by_snapshots() -> Result<(), String> {
        let dir = run_dir()?;
        let path = dir.join("metrics.jsonl");
        let line = |unix_ms, ticks_run| {
            let metrics = ShardMetrics {
                ticks_run,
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
        let (start, end) = shard_window(&path, 1_500, 3_100)?;
        assert_eq!((start.unix_ms, end.unix_ms), (1_000, 3_000));
        let (start, _) = shard_window(&path, 500, 3_100)?;
        assert_eq!(start.unix_ms, 1_000);
        assert!(shard_window(&path, 9_500, 9_600).is_err());
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// Three bots against an in-process shard: they log in as guests, reach home and time
    /// moves and pings during a short window.
    #[tokio::test]
    async fn bots_reach_steady_state_and_measure() -> Result<(), String> {
        let shard = spawn_shard(ShardConfig::for_bind(SocketAddr::from((
            Ipv4Addr::LOCALHOST,
            0,
        ))))
        .await
        .map_err(|e| format!("spawn_shard: {e}"))?;
        let server = shard.local_addr;
        let load = LoadSection {
            bots: 3,
            spread: 3,
            wander: 2,
            move_interval_ms: 100,
            ping_interval_ms: 100,
            speech_interval_ms: 150,
            ..LoadSection::default()
        };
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
                load,
            };
            bots.push(tokio::spawn(run_bot(
                plan,
                phase_rx.clone(),
                events_tx.clone(),
            )));
        }
        let mut roll = Roll::default();
        while roll.settled() < load.bots {
            let event = timeout(Duration::from_secs(20), events_rx.recv())
                .await
                .map_err(|_| format!("bots did not settle: {roll:?}"))?
                .ok_or("event channel closed")?;
            roll.apply(event);
        }
        assert_eq!(roll.home, 3, "{roll:?}");
        phase_tx.send(Phase::Measure).map_err(|e| e.to_string())?;
        sleep(Duration::from_millis(800)).await;
        phase_tx.send(Phase::Stop).map_err(|e| e.to_string())?;
        let mut stats = BotStats::default();
        for bot in bots {
            let outcome = bot.await.map_err(|e| e.to_string())?;
            assert!(outcome.entered);
            assert_eq!(outcome.error, None);
            stats.merge(&outcome.stats);
        }
        shard.shutdown_and_wait().await;
        assert_eq!(stats.bots, 3);
        assert!(stats.move_rtt_us.count() > 5, "{stats:?}");
        assert!(stats.ping_rtt_us.count() > 5, "{stats:?}");
        assert!(stats.speech_rtt_us.count() > 0, "{stats:?}");
        assert!(stats.rx_bytes > 0);
        assert_eq!(stats.login_us.count(), 3);
        let mut set = MetricSet::default();
        put_bots(&mut set, &stats, 0.8);
        assert!(set.0.contains_key("bots.move_rtt.p99"));
        Ok(())
    }
}
