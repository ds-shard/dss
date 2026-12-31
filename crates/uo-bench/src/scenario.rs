//! Scenario files (RFC-0022 §3): what load to put on a shard, and for how long.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

/// One `crates/uo-bench/scenarios/*.toml` file.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    /// Short name used in reports; defaults to the file stem.
    #[serde(default)]
    pub name: String,
    /// One line on what the scenario stresses.
    #[serde(default)]
    pub description: String,
    /// Timing of the run.
    #[serde(default)]
    pub run: RunSection,
    /// The simulated players.
    #[serde(default)]
    pub load: LoadSection,
    /// The Labyrinth's portals the bots go through, on a shard that plays them.
    #[serde(default)]
    pub portals: Option<PortalSection>,
    /// The bots go down to the Labyrinth's first floor once and hunt its creatures.
    #[serde(default)]
    pub hunt: Option<HuntSection>,
    /// How the shard is started.
    #[serde(default)]
    pub server: ServerSection,
}

/// `[run]`: how long each part of a run lasts.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RunSection {
    /// Seconds after the last bot entered the world before measuring starts.
    pub warmup_s: f64,
    /// Seconds measured.
    pub measure_s: f64,
    /// Most seconds allowed for every bot to enter the world.
    pub login_timeout_s: f64,
}

impl Default for RunSection {
    fn default() -> Self {
        Self {
            warmup_s: 5.0,
            measure_s: 20.0,
            login_timeout_s: 120.0,
        }
    }
}

impl RunSection {
    /// [`Self::warmup_s`] as a duration.
    #[must_use]
    pub fn warmup(&self) -> Duration {
        secs(self.warmup_s)
    }

    /// [`Self::measure_s`] as a duration.
    #[must_use]
    pub fn measure(&self) -> Duration {
        secs(self.measure_s)
    }

    /// [`Self::login_timeout_s`] as a duration.
    #[must_use]
    pub fn login_timeout(&self) -> Duration {
        secs(self.login_timeout_s)
    }
}

/// `[load]`: how many bots there are and what each one does.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LoadSection {
    /// Number of simulated players.
    pub bots: u32,
    /// Milliseconds between two bots starting their login.
    pub login_interval_ms: u64,
    /// Tiles between neighbouring homes; bots walk to their home first. 0 keeps every home
    /// on the spawn point (one crowded town).
    pub spread: u16,
    /// Tiles a bot wanders from its home.
    pub wander: u16,
    /// Milliseconds between two moves; 0 stands still.
    pub move_interval_ms: u64,
    /// Whether moves are sent as runs.
    pub running: bool,
    /// Milliseconds between two pings; 0 sends none.
    pub ping_interval_ms: u64,
    /// Milliseconds between two lines of speech; 0 says nothing.
    pub speech_interval_ms: u64,
}

impl Default for LoadSection {
    fn default() -> Self {
        Self {
            bots: 10,
            login_interval_ms: 20,
            spread: 0,
            wander: 8,
            move_interval_ms: 400,
            running: false,
            ping_interval_ms: 2_000,
            speech_interval_ms: 0,
        }
    }
}

/// `[portals]`: where the Labyrinth's portals stand (RFC-0033 §2.2). Even bots go for the Blue
/// one and odd bots for the Red one, over and over, as a crowd does that waits for them to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortalSection {
    /// The Blue portal's tile.
    pub blue: (u16, u16),
    /// The Red portal's tile.
    pub red: (u16, u16),
    /// Fewest crossings the window must see through each portal: a run with fewer did not play
    /// the scenario, whatever its figures say.
    pub min_crossings: u64,
}

impl PortalSection {
    /// The portal bot `index` goes for.
    #[must_use]
    pub const fn own(&self, index: u32) -> (u16, u16) {
        if index.is_multiple_of(2) {
            self.blue
        } else {
            self.red
        }
    }

    /// The portal bot `index` keeps off, so that each portal gets its half of the crowd in
    /// every run.
    #[must_use]
    pub const fn other(&self, index: u32) -> (u16, u16) {
        if index.is_multiple_of(2) {
            self.red
        } else {
            self.blue
        }
    }

    /// Why the window's `blue` and `red` crossings are too few, or `None` when they are not.
    #[must_use]
    pub fn shortfall(&self, blue: u64, red: u64) -> Option<String> {
        (blue.min(red) < self.min_crossings).then(|| {
            format!(
                "{blue} crossings through the Blue portal and {red} through the Red one, at least {} through each needed",
                self.min_crossings
            )
        })
    }
}

/// `[hunt]`: every bot waits where it is born until all are in the world, goes down through one
/// portal while it stands open, and fights the creatures of the first floor, the nearest first,
/// with the sword a swordsman is born with. The warm-up starts as they go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HuntSection {
    /// The tile of the portal they go down through.
    pub portal: (u16, u16),
    /// Fewest creatures that must be fighting, on average over the window: a run with fewer
    /// measured a floor asleep, whatever its figures say.
    pub min_fighting: u32,
}

impl HuntSection {
    /// Why a window with `hunters` of `bots` on the floor all along and `fighting` creatures
    /// in a fight on average did not play the scenario, or `None` when it did.
    #[must_use]
    pub fn shortfall(&self, hunters: u32, bots: u32, fighting: Option<f64>) -> Option<String> {
        if hunters < bots {
            return Some(format!(
                "{hunters} of {bots} bots were on the first floor for the whole window"
            ));
        }
        match fighting {
            None => Some("the server does not tell how many creatures fight".to_string()),
            Some(fighting) if fighting < f64::from(self.min_fighting) => Some(format!(
                "{fighting:.1} creatures were fighting on average, at least {} needed",
                self.min_fighting
            )),
            Some(_) => None,
        }
    }
}

/// `[server]`: how the shard is started.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ServerSection {
    /// A `uo-server.toml` passed as `--config`, relative to the scenario file. Its address,
    /// database and terrain are overridden by the bench.
    pub config: Option<PathBuf>,
    /// Whether the shard runs with a database (accounts, op-log, autosave).
    pub database: Option<bool>,
    /// Whether the shard may have land of its own, if its config asks for it. Otherwise it is
    /// started on flat ground, whatever the config says.
    pub land: bool,
}

impl ServerSection {
    /// Whether the shard gets a database (default `true`).
    #[must_use]
    pub fn database(&self) -> bool {
        self.database.unwrap_or(true)
    }

    /// Checks the server config the scenario names, if any: it must not name a database
    /// itself, because the bench decides whether there is one and gives it a fresh file in
    /// the run's directory. A `db_path` there would be used whenever the bench passes no
    /// `--db-path` (`database = false`), writing bench accounts into someone's world.
    ///
    /// # Errors
    /// The config cannot be read, is not TOML, or sets `db_path`.
    pub fn check_config(&self) -> Result<(), String> {
        let Some(path) = &self.config else {
            return Ok(());
        };
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("server config {}: {e}", path.display()))?;
        let table: toml::Table =
            toml::from_str(&text).map_err(|e| format!("server config {}: {e}", path.display()))?;
        if table.contains_key("db_path") {
            return Err(format!(
                "server config {}: remove `db_path`; the bench gives each run its own database (`[server] database`)",
                path.display()
            ));
        }
        Ok(())
    }
}

impl Scenario {
    /// Parses a scenario from TOML text; `path` names it and resolves relative paths.
    ///
    /// # Errors
    /// The text is not a valid scenario.
    pub fn parse(text: &str, path: &Path) -> Result<Self, String> {
        let mut scenario: Self =
            toml::from_str(text).map_err(|e| format!("{}: {e}", path.display()))?;
        if scenario.name.is_empty() {
            scenario.name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("scenario")
                .to_string();
        }
        if let Some(config) = &scenario.server.config
            && config.is_relative()
            && let Some(dir) = path.parent()
        {
            scenario.server.config = Some(dir.join(config));
        }
        scenario
            .validate()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(scenario)
    }

    /// Reads and parses the scenario file at `path`.
    ///
    /// # Errors
    /// The file cannot be read or is not a valid scenario.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("reading {}: {e}", path.display()))?;
        let scenario = Self::parse(&text, path)?;
        scenario
            .server
            .check_config()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(scenario)
    }

    fn validate(&self) -> Result<(), String> {
        let run = &self.run;
        for (name, value) in [
            ("run.warmup_s", run.warmup_s),
            ("run.measure_s", run.measure_s),
            ("run.login_timeout_s", run.login_timeout_s),
        ] {
            if !value.is_finite() || value < 0.0 {
                return Err(format!("{name} must be a finite number of seconds >= 0"));
            }
        }
        if run.measure_s <= 0.0 {
            return Err("run.measure_s must be > 0".to_string());
        }
        if self.load.bots == 0 {
            return Err("load.bots must be at least 1".to_string());
        }
        if self.load.bots > MAX_BOTS {
            return Err(format!("load.bots must be at most {MAX_BOTS}"));
        }
        if let Some(portals) = &self.portals {
            if portals.blue == portals.red {
                return Err("portals.blue and portals.red must be two tiles".to_string());
            }
            if portals.min_crossings == 0 {
                return Err("portals.min_crossings must be at least 1".to_string());
            }
        }
        if let Some(hunt) = &self.hunt {
            if self.portals.is_some() {
                return Err("[hunt] and [portals] are two scenarios".to_string());
            }
            if hunt.min_fighting == 0 {
                return Err("hunt.min_fighting must be at least 1".to_string());
            }
        }
        Ok(())
    }
}

/// Most bots one bench drives; each gets its own loopback address (RFC-0022 §3).
pub const MAX_BOTS: u32 = 60_000;

fn secs(value: f64) -> Duration {
    Duration::from_secs_f64(value.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_config_must_not_name_a_database() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("uo-bench-db-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let config = dir.join("x.server.toml");
        std::fs::write(&config, "db_path = \"live.db\"\n").map_err(|e| e.to_string())?;
        let scenario = dir.join("x.toml");
        std::fs::write(
            &scenario,
            "[server]\nconfig = \"x.server.toml\"\ndatabase = false\n",
        )
        .map_err(|e| e.to_string())?;
        let refused = Scenario::load(&scenario);
        std::fs::write(&config, "name = \"Bench\"\n").map_err(|e| e.to_string())?;
        let accepted = Scenario::load(&scenario);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(refused.is_err_and(|e| e.contains("remove `db_path`")));
        assert!(accepted.is_ok());
        Ok(())
    }

    #[test]
    fn defaults_fill_a_minimal_scenario() -> Result<(), String> {
        let s = Scenario::parse("[load]\nbots = 3\n", Path::new("/x/tiny.toml"))?;
        assert_eq!(s.name, "tiny");
        assert_eq!(s.load.bots, 3);
        assert_eq!(s.load.move_interval_ms, 400);
        assert!(s.server.database());
        assert_eq!(s.run.measure(), Duration::from_secs(20));
        Ok(())
    }

    #[test]
    fn server_config_resolves_against_the_scenario_file() -> Result<(), String> {
        let s = Scenario::parse(
            "[server]\nconfig = \"town.server.toml\"\ndatabase = false\n",
            Path::new("/repo/scenarios/town.toml"),
        )?;
        assert_eq!(
            s.server.config,
            Some(PathBuf::from("/repo/scenarios/town.server.toml"))
        );
        assert!(!s.server.database());
        Ok(())
    }

    #[test]
    fn bad_scenarios_are_refused() {
        let path = Path::new("bad.toml");
        assert!(Scenario::parse("[load]\nbots = 0\n", path).is_err());
        assert!(Scenario::parse("[run]\nmeasure_s = 0\n", path).is_err());
        assert!(Scenario::parse("[run]\nwarmup_s = -1\n", path).is_err());
        assert!(Scenario::parse("unknown = 1\n", path).is_err());
        let portals = |red: &str, min: u32| {
            let text = format!("[portals]\nblue = [1, 2]\nred = {red}\nmin_crossings = {min}\n");
            Scenario::parse(&text, path)
        };
        assert!(portals("[3, 2]", 1).is_ok());
        assert!(portals("[1, 2]", 1).is_err(), "one tile for both portals");
        assert!(portals("[3, 2]", 0).is_err(), "nothing to prove");
    }

    #[test]
    fn each_portal_needs_its_own_crossings() {
        let portals = PortalSection {
            blue: (1, 2),
            red: (3, 2),
            min_crossings: 40,
        };
        assert_eq!(portals.shortfall(40, 41), None);
        assert!(portals.shortfall(100, 39).is_some());
        assert!(portals.shortfall(0, 100).is_some());
    }

    #[test]
    fn a_hunt_needs_every_bot_and_a_fight() {
        let hunt = HuntSection {
            portal: (1, 2),
            min_fighting: 30,
        };
        assert_eq!(hunt.shortfall(100, 100, Some(30.0)), None);
        assert!(hunt.shortfall(99, 100, Some(90.0)).is_some());
        assert!(hunt.shortfall(100, 100, Some(29.9)).is_some());
        assert!(hunt.shortfall(100, 100, None).is_some());
        let parse = |min: u32| {
            let text = format!("[hunt]\nportal = [1, 2]\nmin_fighting = {min}\n");
            Scenario::parse(&text, Path::new("hunt.toml"))
        };
        assert!(parse(1).is_ok());
        assert!(parse(0).is_err(), "nothing to prove");
    }

    #[test]
    fn bundled_scenarios_parse() -> Result<(), String> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("scenarios");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            let is_scenario = path.extension().is_some_and(|e| e == "toml")
                && !path.to_string_lossy().ends_with(".server.toml");
            if is_scenario {
                let s = Scenario::load(&path)?;
                if let Some(config) = &s.server.config {
                    assert!(
                        config.exists(),
                        "{} names missing {}",
                        path.display(),
                        config.display()
                    );
                }
                // A step takes 400 ms walking and 200 ms running, and the shard holds one that
                // comes sooner: the scenario would measure its own wait.
                let step_ms = if s.load.running { 200 } else { 400 };
                assert!(
                    s.load.move_interval_ms == 0 || s.load.move_interval_ms >= step_ms,
                    "{}: bots outrun the shard's pace",
                    path.display()
                );
                seen += 1;
            }
        }
        assert!(seen >= 3);
        Ok(())
    }
}
