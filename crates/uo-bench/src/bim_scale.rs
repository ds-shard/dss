//! Scale benchmark for BIM-lite buildings (RFC-0065 Cycle 7 / Rafdonia decision).
//!
//! Instantiates `buildings` structures (default 1,900, ~4,400+ portals) inside a [`HeadlessShard`]
//! backed by an on-disk SQLite op-log database and measures:
//! - Resident memory delta (VmRSS via `/proc/self/status`),
//! - SQLite op-log database size on disk and serialized `WorldSnapshot` size,
//! - Idle `run_structures()` tick latency (p50 / p95 / p99 / max µs — verifying zero-write idle),
//! - Active-fire `run_structures()` tick latency with `active_fires` burning buildings,
//! - Spatial query latency (`structure_blocks_step`, `structure_sight_between`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use dss_bim_compiler::{Blueprint, Library, snapshot};
use serde::{Deserialize, Serialize};
use uo_data::rafdonia::RafdoniaTerrain;
use uo_ecsr::{GameCommand, StructureCmd};
use uo_types::{Facet, Point3D};
use uo_world::{HeadlessShard, ShardConfig, convert_rafdonia_building, raise_building};

use crate::procstat::ProcReader;

/// RFC-0065 Option 2 (full Rafdonia migration) budget thresholds.
pub const BUDGET_RSS_DELTA_MIB: u64 = 256;
pub const BUDGET_DB_SIZE_MIB: u64 = 64;
pub const BUDGET_IDLE_TICK_P99_US: u64 = 500;
pub const BUDGET_ACTIVE_TICK_P99_US: u64 = 5_000;

/// Options for `uo-bench bim-scale`.
#[derive(Debug, Clone)]
pub struct BimScaleOptions {
    /// Directory containing `projection.toml`, `profiles/`, and `buildings/`.
    pub blueprints_dir: PathBuf,
    /// Number of structures to raise (Rafdonia target: 1,900).
    pub buildings: usize,
    /// Number of buildings ignited for the active-tick measurement.
    pub active_fires: usize,
    /// Number of ticks sampled for both idle and active phases.
    pub ticks: usize,
    /// When `Some(seed)`, converts and raises real procedural Rafdonia city buildings instead of
    /// tiling the `blueprints/buildings/` catalog (RFC-0065 Cycle 8).
    pub rafdonia_seed: Option<u64>,
}

impl Default for BimScaleOptions {
    fn default() -> Self {
        Self {
            blueprints_dir: PathBuf::from("blueprints"),
            buildings: 1_900,
            active_fires: 20,
            ticks: 100,
            rafdonia_seed: None,
        }
    }
}

/// Summary percentiles in microseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatencyUs {
    pub p50: u64,
    pub p95: u64,
    pub p99: u64,
    pub max: u64,
}

/// Complete report of a `bim-scale` run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BimScaleReport {
    pub buildings: usize,
    pub total_cells: usize,
    pub total_walls: usize,
    pub total_portals: usize,
    pub total_stairs: usize,
    pub raise_elapsed_ms: u64,
    pub rss_before_kib: u64,
    pub rss_after_kib: u64,
    pub rss_delta_kib: u64,
    /// The database once everything raised is in its main file.
    pub db_bytes: u64,
    /// The write-ahead log it went through, on the disk beside it until the checkpoint.
    pub wal_bytes: u64,
    pub snapshot_bytes: u64,
    pub idle_tick_us: LatencyUs,
    pub active_fires: usize,
    pub active_tick_us: LatencyUs,
    pub spatial_query_us: LatencyUs,
    pub rafdonia_option2_go: bool,
}

impl BimScaleReport {
    /// Saves the JSON report to `path`.
    ///
    /// # Errors
    /// Writing or serializing fails.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("creating {}: {e}", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| format!("writing {}: {e}", path.display()))
    }

    /// Formats the report as a Markdown summary table with RFC-0065 budget verdicts.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let rss_mib = self.rss_delta_kib as f64 / 1024.0;
        let db_mib = self.db_bytes as f64 / (1024.0 * 1024.0);
        let wal_mib = self.wal_bytes as f64 / (1024.0 * 1024.0);
        let snap_mib = self.snapshot_bytes as f64 / (1024.0 * 1024.0);
        let per_bldg_kib = if self.buildings > 0 {
            self.rss_delta_kib as f64 / self.buildings as f64
        } else {
            0.0
        };
        let verdict = if self.rafdonia_option2_go {
            "GO (Option 2 — Rafdonia migration within RFC-0065 budget)"
        } else {
            "HOLD (Option 1 — keep hybrid until budget gates pass)"
        };
        format!(
            "## BIM-Lite Scale Benchmark (RFC-0065 Cycle 7)\n\n\
             - **Buildings:** {} ({} cells, {} walls, {} portals, {} stairs)\n\
             - **Raise time:** {} ms\n\
             - **Verdict:** **{verdict}**\n\n\
             | Metric | Measured | RFC-0065 Gate | Status |\n\
             | :--- | ---: | ---: | :---: |\n\
             | VmRSS delta | {rss_mib:.2} MiB ({per_bldg_kib:.1} KiB/bldg) | <= {BUDGET_RSS_DELTA_MIB} MiB | {} |\n\
             | SQLite op-log DB | {db_mib:.2} MiB | <= {BUDGET_DB_SIZE_MIB} MiB | {} |\n\
             | SQLite write-ahead log, until its checkpoint | {wal_mib:.2} MiB | informational | — |\n\
             | In-memory snapshot JSON | {snap_mib:.2} MiB | informational | — |\n\
             | Idle tick `run_structures` (p50 / p99 / max) | {} / {} / {} µs | p99 <= {BUDGET_IDLE_TICK_P99_US} µs | {} |\n\
             | Active tick ({} fires, p50 / p99 / max) | {} / {} / {} µs | p99 <= {BUDGET_ACTIVE_TICK_P99_US} µs | {} |\n\
             | Spatial step+sight probe (p50 / p99 / max) | {} / {} / {} µs | informational | — |\n",
            self.buildings,
            self.total_cells,
            self.total_walls,
            self.total_portals,
            self.total_stairs,
            self.raise_elapsed_ms,
            pass_label(self.rss_delta_kib <= BUDGET_RSS_DELTA_MIB * 1024),
            pass_label(self.db_bytes <= BUDGET_DB_SIZE_MIB * 1024 * 1024),
            self.idle_tick_us.p50,
            self.idle_tick_us.p99,
            self.idle_tick_us.max,
            pass_label(self.idle_tick_us.p99 <= BUDGET_IDLE_TICK_P99_US),
            self.active_fires,
            self.active_tick_us.p50,
            self.active_tick_us.p99,
            self.active_tick_us.max,
            pass_label(self.active_tick_us.p99 <= BUDGET_ACTIVE_TICK_P99_US),
            self.spatial_query_us.p50,
            self.spatial_query_us.p99,
            self.spatial_query_us.max,
        )
    }
}

fn pass_label(ok: bool) -> &'static str {
    if ok { "PASS" } else { "OVER" }
}

fn percentiles(samples: &mut [u64]) -> LatencyUs {
    if samples.is_empty() {
        return LatencyUs {
            p50: 0,
            p95: 0,
            p99: 0,
            max: 0,
        };
    }
    samples.sort_unstable();
    let at = |num: usize, den: usize| -> u64 {
        let idx = (samples.len().saturating_sub(1) * num) / den;
        samples[idx]
    };
    LatencyUs {
        p50: at(50, 100),
        p95: at(95, 100),
        p99: at(99, 100),
        max: *samples.last().unwrap_or(&0),
    }
}

fn compile_catalog(blueprints_dir: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let library = Library::open(blueprints_dir)?;
    let buildings_dir = blueprints_dir.join("buildings");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&buildings_dir)
        .map_err(|e| format!("reading {}: {e}", buildings_dir.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect();
    paths.sort();
    if paths.is_empty() {
        return Err(format!("no blueprints in {}", buildings_dir.display()));
    }
    let mut compiled = Vec::with_capacity(paths.len());
    for path in paths {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("reading {}: {e}", path.display()))?;
        let source = Blueprint::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let out = library.compile(&source, &BTreeMap::new(), 7)?;
        let building = out.sound().map_err(|findings| {
            format!("{}: blueprint is not sound: {findings:?}", path.display())
        })?;
        compiled.push((building.id.clone(), snapshot::encode(&building)));
    }
    Ok(compiled)
}

/// Runs the BIM-lite scale benchmark.
///
/// # Errors
/// Blueprint compilation, temporary DB creation, or shard command application fails.
pub async fn run_bim_scale(options: &BimScaleOptions) -> Result<BimScaleReport, String> {
    let catalog = if options.rafdonia_seed.is_none() {
        compile_catalog(&options.blueprints_dir)?
    } else {
        Vec::new()
    };
    let mut proc_reader = ProcReader::new(std::process::id());
    let rss_before_kib = proc_reader
        .as_mut()
        .and_then(|r| r.sample().ok())
        .map_or(0, |s| s.rss_kib);

    let db_path = std::env::temp_dir().join(format!(
        "uo-bench-bim-scale-{}-{}.db",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    let _ = std::fs::remove_file(&db_path);

    let config = ShardConfig {
        db_path: Some(db_path.clone()),
        ..ShardConfig::default()
    };
    let mut shard = HeadlessShard::open(config).map_err(|e| format!("creating shard: {e:?}"))?;

    let raise_start = Instant::now();
    let mut raised_serials = Vec::with_capacity(options.buildings);
    let mut total_cells = 0usize;
    let mut total_walls = 0usize;
    let mut total_portals = 0usize;
    let mut total_stairs = 0usize;

    if let Some(seed) = options.rafdonia_seed {
        let terrain = RafdoniaTerrain::new(seed, 6_144, 4_096)
            .map_err(|e| format!("building Rafdonia terrain: {e}"))?;
        let city_buildings = terrain.buildings();
        let cap = options.buildings.min(city_buildings.len());
        for (idx, bldg) in city_buildings.iter().take(cap).enumerate() {
            let Some(converted) = convert_rafdonia_building(idx, bldg) else {
                continue;
            };
            let origin = converted.origin;
            let cmd = GameCommand::Structure(StructureCmd::RaiseStructure {
                facet: Facet::Trammel,
                origin,
                rotation: 0,
                plan: converted.plan,
            });
            if let Ok(Some(serial)) = shard.apply_command(cmd) {
                if let Some(s) = shard.world().structure(serial) {
                    total_cells += s.cells.len();
                    total_walls += s.walls.len();
                    total_portals += s.portals.len();
                    total_stairs += s.stairs.len();
                }
                raised_serials.push((serial, origin));
            }
        }
    } else {
        // Lay buildings out on a non-overlapping grid across Trammel (spacing 24 tiles).
        let cols = 50usize;
        let spacing = 24u16;
        for idx in 0..options.buildings {
            let (_, bytes) = &catalog[idx % catalog.len()];
            let col = (idx % cols) as u16;
            let row = (idx / cols) as u16;
            let origin = Point3D::new(200 + col * spacing, 200 + row * spacing, 0);
            let rotation = (idx % 4) as u8;
            let cmd = raise_building(bytes, Facet::Trammel, origin, rotation)
                .map_err(|e| format!("raise_building #{idx}: {e}"))?;
            let serial = shard
                .apply_command(cmd)
                .map_err(|e| format!("apply_command #{idx}: {e:?}"))?
                .ok_or_else(|| format!("raise_building #{idx} returned no serial"))?;
            if let Some(s) = shard.world().structure(serial) {
                total_cells += s.cells.len();
                total_walls += s.walls.len();
                total_portals += s.portals.len();
                total_stairs += s.stairs.len();
            }
            raised_serials.push((serial, origin));
        }
    }
    let raise_elapsed_ms = u64::try_from(raise_start.elapsed().as_millis()).unwrap_or(u64::MAX);

    let rss_after_kib = proc_reader
        .as_mut()
        .and_then(|r| r.sample().ok())
        .map_or(rss_before_kib, |s| s.rss_kib);
    let rss_delta_kib = rss_after_kib.saturating_sub(rss_before_kib);

    // The shard writes what it applied when a tick ends, and SQLite keeps it in the write-ahead
    // log until a checkpoint: before both, the file of the database is empty.
    shard.step_default_tick().await;
    let size = |path: &Path| {
        let meta = std::fs::metadata(path);
        meta.map(|it| it.len())
            .map_err(|e| format!("measuring {}: {e}", path.display()))
    };
    let wal_bytes = size(&db_path.with_extension("db-wal"))?;
    let db = shard.db().ok_or("the shard has no database")?;
    db.checkpoint()
        .map_err(|e| format!("checkpointing {}: {e}", db_path.display()))?;
    let db_bytes = size(&db_path)?;
    let snapshot_bytes =
        u64::try_from(format!("{:?}", shard.world().snapshot()).len()).unwrap_or(u64::MAX);

    // Phase 1: Idle ticks (no active atmosphere)
    let mut idle_samples = Vec::with_capacity(options.ticks);
    for _ in 0..options.ticks {
        let t0 = Instant::now();
        shard.run_structures();
        idle_samples.push(u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX));
    }

    // Phase 2: Spatial queries (step + sight across raised buildings)
    let mut spatial_samples = Vec::with_capacity(options.ticks);
    for idx in 0..options.ticks {
        let (_, origin) = raised_serials[idx % raised_serials.len()];
        let from = Point3D::new(origin.x + 2, origin.y + 2, 0);
        let to = Point3D::new(origin.x + 3, origin.y + 2, 0);
        let t0 = Instant::now();
        let _ = shard
            .world()
            .structure_blocks_step(Facet::Trammel, from, to, false);
        let _ = shard
            .world()
            .structure_sight_between(Facet::Trammel, from, to);
        spatial_samples.push(u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX));
    }

    // Phase 3: Active fires (inject smoke + heat into `active_fires` buildings)
    let active_count = options.active_fires.min(raised_serials.len());
    for &(serial, _) in &raised_serials[..active_count] {
        if let Some(cell) = shard
            .world()
            .structure(serial)
            .and_then(|s| s.cells.first().map(|c| c.serial))
        {
            shard
                .apply_command(GameCommand::Structure(StructureCmd::InjectCellAtmosphere {
                    cell,
                    smoke_delta: 20_000,
                    heat_delta_milli_c: 200_000,
                }))
                .map_err(|e| format!("inject atmosphere: {e:?}"))?;
        }
    }
    let mut active_samples = Vec::with_capacity(options.ticks);
    for _ in 0..options.ticks {
        let t0 = Instant::now();
        shard.run_structures();
        active_samples.push(u64::try_from(t0.elapsed().as_micros()).unwrap_or(u64::MAX));
    }

    drop(shard);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(db_path.with_extension("db-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("db-shm"));

    let idle_tick_us = percentiles(&mut idle_samples);
    let active_tick_us = percentiles(&mut active_samples);
    let spatial_query_us = percentiles(&mut spatial_samples);
    let rafdonia_option2_go = rss_delta_kib <= BUDGET_RSS_DELTA_MIB * 1024
        && db_bytes <= BUDGET_DB_SIZE_MIB * 1024 * 1024
        && idle_tick_us.p99 <= BUDGET_IDLE_TICK_P99_US
        && active_tick_us.p99 <= BUDGET_ACTIVE_TICK_P99_US;

    Ok(BimScaleReport {
        buildings: raised_serials.len(),
        total_cells,
        total_walls,
        total_portals,
        total_stairs,
        raise_elapsed_ms,
        rss_before_kib,
        rss_after_kib,
        rss_delta_kib,
        db_bytes,
        wal_bytes,
        snapshot_bytes,
        idle_tick_us,
        active_fires: active_count,
        active_tick_us,
        spatial_query_us,
        rafdonia_option2_go,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bim_scale_smoke_small_town() -> Result<(), String> {
        let blueprints_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../blueprints");
        let report = run_bim_scale(&BimScaleOptions {
            blueprints_dir,
            buildings: 10,
            active_fires: 2,
            ticks: 10,
            rafdonia_seed: None,
        })
        .await?;
        assert_eq!(report.buildings, 10);
        assert!(report.total_cells >= 20);
        assert!(report.total_portals >= 30);
        assert!(report.total_stairs >= 2);
        // Ten buildings are written, not only the empty tables of a new database.
        let one = run_bim_scale(&BimScaleOptions {
            blueprints_dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../blueprints"),
            buildings: 1,
            active_fires: 0,
            ticks: 1,
            rafdonia_seed: None,
        })
        .await?;
        assert!(one.db_bytes > 0 && report.db_bytes > one.db_bytes);
        assert!(report.wal_bytes > 0);
        let md = report.to_markdown();
        assert!(md.contains("BIM-Lite Scale Benchmark"));
        Ok(())
    }
}
