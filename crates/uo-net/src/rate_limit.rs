//! Deterministic per-IP connection rate limiter with exponential backoff.
//!
//! Combines ModernUO's `IPLimiter` (concurrent sockets per address) and `Firewall`-style
//! throttling with a sliding attempt window. The limiter never reads a clock itself: every
//! method takes `now: Instant`, so tests drive it with synthetic instants and never sleep.
//!
//! - **Sliding window**: at most `max_attempts_per_window` accepted connections per IP within
//!   `window`. Exceeding it is abuse and earns a *strike*.
//! - **Failures**: the listener reports handshake/protocol failures via
//!   [`IpRateLimiter::record_failure`]; every `failure_threshold` failures earn a strike.
//! - **Backoff**: each strike blocks the IP for `base_backoff * 2^(strikes - 1)`, capped at
//!   `max_backoff`. [`IpRateLimiter::record_success`] clears failures and strikes.
//! - **Concurrency**: at most `max_concurrent_per_ip` live sessions (no strike).
//! - **Bounded memory**: idle entries are forgotten after `forget_after`; when
//!   `max_tracked_ips` is reached even after pruning, new IPs fail open (untracked).

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// Configuration for [`IpRateLimiter`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitConfig {
    /// Master switch; when `false` every connection is allowed and nothing is tracked.
    pub enabled: bool,
    /// Sliding window length for connection attempts.
    pub window: Duration,
    /// Maximum accepted connection attempts per IP within `window`.
    pub max_attempts_per_window: u32,
    /// Maximum simultaneously open sessions per IP (ModernUO `IPLimiter.MaxAddresses`).
    pub max_concurrent_per_ip: u32,
    /// Failed sessions (protocol violation / handshake timeout) per strike.
    pub failure_threshold: u32,
    /// Block duration for the first strike; doubles per subsequent strike.
    pub base_backoff: Duration,
    /// Upper bound for the exponential backoff.
    pub max_backoff: Duration,
    /// Idle time after which an unblocked IP with no live sessions is forgotten.
    pub forget_after: Duration,
    /// Hard cap on tracked IPs (memory bound under address-spraying floods).
    pub max_tracked_ips: usize,
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            window: Duration::from_secs(10),
            max_attempts_per_window: 20,
            max_concurrent_per_ip: 16,
            failure_threshold: 3,
            base_backoff: Duration::from_secs(2),
            max_backoff: Duration::from_secs(300),
            forget_after: Duration::from_secs(600),
            max_tracked_ips: 65_536,
        }
    }
}

/// Why a connection attempt was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenyReason {
    /// The IP is serving an exponential backoff penalty.
    BackedOff {
        /// Remaining penalty.
        retry_after: Duration,
    },
    /// Too many attempts inside the sliding window (a strike was just recorded).
    WindowExceeded {
        /// Penalty imposed by the new strike.
        retry_after: Duration,
    },
    /// Too many simultaneously open sessions from this IP.
    TooManyConcurrent {
        /// Configured limit.
        limit: u32,
    },
}

/// Outcome of [`IpRateLimiter::try_acquire`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateDecision {
    /// Accept the connection; the caller MUST later call [`IpRateLimiter::release`].
    Allow,
    /// Refuse the connection (close the socket without creating a session).
    Deny(DenyReason),
}

#[derive(Debug)]
struct IpEntry {
    attempts: VecDeque<Instant>,
    active: u32,
    failures: u32,
    strikes: u32,
    blocked_until: Option<Instant>,
    last_seen: Instant,
}

impl IpEntry {
    fn new(now: Instant) -> Self {
        Self {
            attempts: VecDeque::new(),
            active: 0,
            failures: 0,
            strikes: 0,
            blocked_until: None,
            last_seen: now,
        }
    }

    fn blocked_remaining(&self, now: Instant) -> Option<Duration> {
        self.blocked_until
            .filter(|until| *until > now)
            .map(|until| until.saturating_duration_since(now))
    }
}

/// Per-IP sliding-window connection limiter with exponential backoff (injectable clock).
#[derive(Debug)]
pub struct IpRateLimiter {
    config: RateLimitConfig,
    entries: HashMap<IpAddr, IpEntry>,
}

impl IpRateLimiter {
    /// Creates an empty limiter.
    #[must_use]
    pub fn new(config: RateLimitConfig) -> Self {
        Self {
            config,
            entries: HashMap::new(),
        }
    }

    /// Active configuration.
    #[must_use]
    pub const fn config(&self) -> &RateLimitConfig {
        &self.config
    }

    /// Number of IPs currently tracked.
    #[must_use]
    pub fn tracked_ips(&self) -> usize {
        self.entries.len()
    }

    /// Current strike count for `ip` (0 if untracked).
    #[must_use]
    pub fn strikes(&self, ip: IpAddr) -> u32 {
        self.entries.get(&ip).map_or(0, |e| e.strikes)
    }

    /// Remaining backoff for `ip` at `now`, if blocked.
    #[must_use]
    pub fn blocked_for(&self, ip: IpAddr, now: Instant) -> Option<Duration> {
        self.entries.get(&ip).and_then(|e| e.blocked_remaining(now))
    }

    /// Backoff for the given strike count: `base * 2^(strikes - 1)`, capped at `max_backoff`.
    #[must_use]
    pub fn backoff_for(&self, strikes: u32) -> Duration {
        let exp = strikes.saturating_sub(1).min(31);
        self.config
            .base_backoff
            .checked_mul(1u32 << exp)
            .unwrap_or(self.config.max_backoff)
            .min(self.config.max_backoff)
    }

    /// Decides whether a new connection from `ip` may proceed at `now`.
    pub fn try_acquire(&mut self, ip: IpAddr, now: Instant) -> RateDecision {
        if !self.config.enabled {
            return RateDecision::Allow;
        }
        if !self.entries.contains_key(&ip) && self.entries.len() >= self.config.max_tracked_ips {
            self.prune(now);
            if self.entries.len() >= self.config.max_tracked_ips {
                // Fail open rather than locking out legitimate players under an address flood.
                return RateDecision::Allow;
            }
        }

        let window = self.config.window;
        let max_attempts = self.config.max_attempts_per_window as usize;
        let max_concurrent = self.config.max_concurrent_per_ip;
        let entry = self.entries.entry(ip).or_insert_with(|| IpEntry::new(now));
        entry.last_seen = now;

        if let Some(retry_after) = entry.blocked_remaining(now) {
            return RateDecision::Deny(DenyReason::BackedOff { retry_after });
        }
        while entry
            .attempts
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) >= window)
        {
            entry.attempts.pop_front();
        }
        if entry.attempts.len() >= max_attempts {
            entry.attempts.clear();
            let retry_after = self.strike(ip, now);
            return RateDecision::Deny(DenyReason::WindowExceeded { retry_after });
        }
        if entry.active >= max_concurrent {
            return RateDecision::Deny(DenyReason::TooManyConcurrent {
                limit: max_concurrent,
            });
        }
        entry.attempts.push_back(now);
        entry.active += 1;
        RateDecision::Allow
    }

    /// Releases one live session previously admitted by [`Self::try_acquire`].
    pub fn release(&mut self, ip: IpAddr, now: Instant) {
        if let Some(entry) = self.entries.get_mut(&ip) {
            entry.active = entry.active.saturating_sub(1);
            entry.last_seen = now;
        }
    }

    /// Records a failed/abusive session. Returns the backoff imposed if this crossed the
    /// failure threshold (which also resets the failure counter).
    pub fn record_failure(&mut self, ip: IpAddr, now: Instant) -> Option<Duration> {
        if !self.config.enabled {
            return None;
        }
        let threshold = self.config.failure_threshold.max(1);
        let entry = self.entries.get_mut(&ip)?;
        entry.failures += 1;
        entry.last_seen = now;
        (entry.failures >= threshold).then(|| self.strike(ip, now))
    }

    /// Records a session that completed its handshake: clears failures and strikes.
    pub fn record_success(&mut self, ip: IpAddr) {
        if let Some(entry) = self.entries.get_mut(&ip) {
            entry.failures = 0;
            entry.strikes = 0;
        }
    }

    /// Forgets idle, unblocked IPs with no live sessions.
    pub fn prune(&mut self, now: Instant) {
        let forget_after = self.config.forget_after;
        self.entries.retain(|_, e| {
            e.active > 0
                || e.blocked_remaining(now).is_some()
                || now.saturating_duration_since(e.last_seen) < forget_after
        });
    }

    fn strike(&mut self, ip: IpAddr, now: Instant) -> Duration {
        let strikes = self.entries.get(&ip).map_or(0, |e| e.strikes) + 1;
        let backoff = self.backoff_for(strikes);
        if let Some(entry) = self.entries.get_mut(&ip) {
            entry.strikes = strikes;
            entry.failures = 0;
            entry.blocked_until = Some(now + backoff);
        }
        backoff
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    const IP: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
    const OTHER: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));

    fn cfg() -> RateLimitConfig {
        RateLimitConfig {
            window: Duration::from_secs(10),
            max_attempts_per_window: 3,
            max_concurrent_per_ip: 100,
            failure_threshold: 2,
            base_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(8),
            forget_after: Duration::from_secs(60),
            ..RateLimitConfig::default()
        }
    }

    #[test]
    fn sliding_window_admits_then_denies_then_slides() {
        let mut rl = IpRateLimiter::new(cfg());
        let t0 = Instant::now();
        for i in 0..3 {
            assert_eq!(
                rl.try_acquire(IP, t0 + Duration::from_secs(i)),
                RateDecision::Allow
            );
        }
        // 4th attempt within the window: strike 1 => 1s backoff.
        assert_eq!(
            rl.try_acquire(IP, t0 + Duration::from_secs(3)),
            RateDecision::Deny(DenyReason::WindowExceeded {
                retry_after: Duration::from_secs(1)
            })
        );
        assert!(matches!(
            rl.try_acquire(IP, t0 + Duration::from_millis(3500)),
            RateDecision::Deny(DenyReason::BackedOff { .. })
        ));
        // Other IPs are unaffected.
        assert_eq!(rl.try_acquire(OTHER, t0), RateDecision::Allow);
        // Backoff expired and the window was reset by the strike.
        assert_eq!(
            rl.try_acquire(IP, t0 + Duration::from_secs(4)),
            RateDecision::Allow
        );
        assert_eq!(rl.strikes(IP), 1);
    }

    #[test]
    fn old_attempts_leave_the_window() {
        let mut rl = IpRateLimiter::new(cfg());
        let t0 = Instant::now();
        for _ in 0..3 {
            assert_eq!(rl.try_acquire(IP, t0), RateDecision::Allow);
        }
        assert_eq!(
            rl.try_acquire(IP, t0 + Duration::from_secs(10)),
            RateDecision::Allow
        );
        assert_eq!(rl.strikes(IP), 0);
    }

    #[test]
    fn repeated_failures_back_off_exponentially_with_cap() {
        let mut rl = IpRateLimiter::new(RateLimitConfig {
            max_attempts_per_window: 1000,
            ..cfg()
        });
        let mut now = Instant::now();
        let mut imposed = Vec::new();
        for _ in 0..6 {
            assert_eq!(rl.try_acquire(IP, now), RateDecision::Allow);
            rl.release(IP, now);
            assert_eq!(rl.record_failure(IP, now), None);
            let backoff = rl.record_failure(IP, now).unwrap_or_default();
            imposed.push(backoff.as_secs());
            assert_eq!(rl.blocked_for(IP, now), Some(backoff));
            now += backoff;
            assert_eq!(rl.blocked_for(IP, now), None);
        }
        assert_eq!(imposed, vec![1, 2, 4, 8, 8, 8]);

        rl.record_success(IP);
        assert_eq!(rl.strikes(IP), 0);
        assert_eq!(rl.backoff_for(rl.strikes(IP) + 1), Duration::from_secs(1));
        assert_eq!(rl.backoff_for(u32::MAX), Duration::from_secs(8));
    }

    #[test]
    fn concurrent_cap_and_release() {
        let mut rl = IpRateLimiter::new(RateLimitConfig {
            max_concurrent_per_ip: 2,
            max_attempts_per_window: 100,
            ..cfg()
        });
        let t0 = Instant::now();
        assert_eq!(rl.try_acquire(IP, t0), RateDecision::Allow);
        assert_eq!(rl.try_acquire(IP, t0), RateDecision::Allow);
        assert_eq!(
            rl.try_acquire(IP, t0),
            RateDecision::Deny(DenyReason::TooManyConcurrent { limit: 2 })
        );
        rl.release(IP, t0);
        assert_eq!(rl.try_acquire(IP, t0), RateDecision::Allow);
        assert_eq!(rl.strikes(IP), 0);
    }

    #[test]
    fn prune_forgets_idle_ips_and_cap_fails_open() {
        let mut rl = IpRateLimiter::new(RateLimitConfig {
            max_tracked_ips: 1,
            ..cfg()
        });
        let t0 = Instant::now();
        assert_eq!(rl.try_acquire(IP, t0), RateDecision::Allow);
        // Table full and IP still live: OTHER is admitted untracked.
        assert_eq!(rl.try_acquire(OTHER, t0), RateDecision::Allow);
        assert_eq!(rl.tracked_ips(), 1);
        rl.release(IP, t0);
        rl.prune(t0 + Duration::from_secs(59));
        assert_eq!(rl.tracked_ips(), 1);
        rl.prune(t0 + Duration::from_secs(60));
        assert_eq!(rl.tracked_ips(), 0);
    }

    #[test]
    fn disabled_limiter_allows_everything() {
        let mut rl = IpRateLimiter::new(RateLimitConfig {
            enabled: false,
            ..cfg()
        });
        let t0 = Instant::now();
        for _ in 0..100 {
            assert_eq!(rl.try_acquire(IP, t0), RateDecision::Allow);
            assert_eq!(rl.record_failure(IP, t0), None);
        }
        assert_eq!(rl.tracked_ips(), 0);
    }
}
