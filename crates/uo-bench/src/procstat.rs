//! Reads the server process's resource use from Linux `/proc` (RFC-0022 §1).

use std::path::PathBuf;

/// Name of the thread that runs the simulation tick (`uo-world`'s loop thread).
pub const WORLD_THREAD: &str = "uo-world-loop";

/// One reading of a process's counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProcSample {
    /// CPU time of the whole process (user + system), in clock ticks.
    pub cpu_ticks: u64,
    /// CPU time of the world loop thread, in clock ticks, when it was found.
    pub world_cpu_ticks: Option<u64>,
    /// Resident memory, in KiB.
    pub rss_kib: u64,
    /// Peak resident memory since start, in KiB.
    pub hwm_kib: u64,
    /// Threads.
    pub threads: u64,
    /// Voluntary plus involuntary context switches of the world loop thread.
    pub world_ctx_switches: Option<u64>,
    /// Bytes the process wrote to storage.
    pub write_bytes: Option<u64>,
}

/// Reads `/proc/<pid>` for one process.
#[derive(Debug, Clone)]
pub struct ProcReader {
    root: PathBuf,
    world_thread: Option<PathBuf>,
}

impl ProcReader {
    /// A reader for `pid`, or `None` where there is no `/proc` (not Linux).
    #[must_use]
    pub fn new(pid: u32) -> Option<Self> {
        let root = PathBuf::from(format!("/proc/{pid}"));
        root.join("stat").exists().then_some(Self {
            root,
            world_thread: None,
        })
    }

    /// Reads the counters now.
    ///
    /// # Errors
    /// The process is gone or `/proc` reads fail.
    pub fn sample(&mut self) -> Result<ProcSample, String> {
        let stat = read(&self.root.join("stat"))?;
        let cpu_ticks = cpu_of_stat(&stat).ok_or("malformed /proc/<pid>/stat")?;
        let status = read(&self.root.join("status"))?;
        if self.world_thread.is_none() {
            self.world_thread = self.find_world_thread();
        }
        let (world_cpu_ticks, world_ctx_switches) = match &self.world_thread {
            Some(task) => (
                read(&task.join("stat")).ok().and_then(|s| cpu_of_stat(&s)),
                read(&task.join("status")).ok().map(|s| {
                    status_kib(&s, "voluntary_ctxt_switches:").unwrap_or(0)
                        + status_kib(&s, "nonvoluntary_ctxt_switches:").unwrap_or(0)
                }),
            ),
            None => (None, None),
        };
        let write_bytes = read(&self.root.join("io"))
            .ok()
            .and_then(|io| status_kib(&io, "write_bytes:"));
        Ok(ProcSample {
            cpu_ticks,
            world_cpu_ticks,
            rss_kib: status_kib(&status, "VmRSS:").unwrap_or(0),
            hwm_kib: status_kib(&status, "VmHWM:").unwrap_or(0),
            threads: status_kib(&status, "Threads:").unwrap_or(0),
            world_ctx_switches,
            write_bytes,
        })
    }

    fn find_world_thread(&self) -> Option<PathBuf> {
        let tasks = std::fs::read_dir(self.root.join("task")).ok()?;
        tasks
            .filter_map(Result::ok)
            .map(|t| t.path())
            .find(|t| read(&t.join("comm")).is_ok_and(|c| c.trim() == WORLD_THREAD))
    }
}

fn read(path: &std::path::Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))
}

/// User plus system time from a `stat` line, whose second field (the command) may hold
/// spaces and parentheses.
fn cpu_of_stat(stat: &str) -> Option<u64> {
    let after = &stat[stat.rfind(')')? + 1..];
    let fields: Vec<&str> = after.split_whitespace().collect();
    // After the command come state (field 3) ... utime (14) and stime (15).
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some(utime + stime)
}

/// The first number after `key` in a `status`-style file.
fn status_kib(text: &str, key: &str) -> Option<u64> {
    text.lines()
        .find_map(|l| l.strip_prefix(key))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|n| n.parse().ok())
}

/// Clock ticks per second for `/proc` CPU times (`getconf CLK_TCK`, 100 when unknown).
#[must_use]
pub fn clock_ticks_per_second() -> u64 {
    std::process::Command::new("getconf")
        .arg("CLK_TCK")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_comes_from_utime_and_stime() {
        let stat = "1234 (uo server (x)) S 1 2 3 4 5 6 7 8 9 10 250 50 0 0 20 0 9 0";
        assert_eq!(cpu_of_stat(stat), Some(300));
        assert_eq!(cpu_of_stat("garbage"), None);
    }

    #[test]
    fn status_fields_parse() {
        let status = "Name:\tx\nVmHWM:\t  2048 kB\nVmRSS:\t  1024 kB\nThreads:\t7\n";
        assert_eq!(status_kib(status, "VmRSS:"), Some(1024));
        assert_eq!(status_kib(status, "VmHWM:"), Some(2048));
        assert_eq!(status_kib(status, "Threads:"), Some(7));
        assert_eq!(status_kib(status, "Missing:"), None);
    }

    #[test]
    fn this_process_can_be_sampled() -> Result<(), String> {
        let Some(mut reader) = ProcReader::new(std::process::id()) else {
            return Ok(());
        };
        let sample = reader.sample()?;
        assert!(sample.rss_kib > 0);
        assert!(sample.threads >= 1);
        Ok(())
    }
}
