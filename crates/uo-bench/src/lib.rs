//! Load generator and comparison for the performance pipeline (RFC-0022).
//!
//! `uo-bench run` starts a `uo-server` binary, drives simulated players (bots) against it and
//! writes one JSON [`report::RunReport`] of what the process, the shard and the bots measured.
//! `uo-bench compare` turns the reports of two revisions into a Markdown table.
//! `cargo xtask perf` builds both revisions and alternates their runs.

pub mod bim_scale;
pub mod bot;
pub mod compare;
mod hunt;
pub mod procstat;
pub mod report;
pub mod run;
pub mod scenario;

pub use bim_scale::{BimScaleOptions, BimScaleReport, run_bim_scale};
pub use compare::{CompareOptions, markdown};
pub use report::RunReport;
pub use run::{RunOptions, run};
pub use scenario::Scenario;
