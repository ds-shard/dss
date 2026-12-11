//! Limits on password logins (RFC-0012): how many Argon2 checks run at once, how many
//! wrong passwords an account or an address may send, and how many accounts an address may
//! create. All of it is kept in memory and starts empty at each boot.
//!
//! Every method takes the current time, so the rules are tested without waiting.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// Password checks that may run off the loop at once, on the whole shard.
pub(crate) const MAX_CHECKS_RUNNING: usize = 4;
/// Wrong passwords an account, or an address, may send inside [`FAILURE_WINDOW`].
pub(crate) const MAX_FAILURES: u32 = 5;
/// How long wrong passwords are remembered, and how long a limited account or address waits.
pub(crate) const FAILURE_WINDOW: Duration = Duration::from_secs(10 * 60);
/// Accounts one address may create on first login inside [`CREATION_WINDOW`].
pub(crate) const MAX_NEW_ACCOUNTS: u32 = 3;
/// How long account creations by an address are remembered.
pub(crate) const CREATION_WINDOW: Duration = Duration::from_secs(60 * 60);

/// A count that resets when its window has passed since the first event.
#[derive(Debug, Clone, Copy)]
struct Window {
    since: Instant,
    count: u32,
}

impl Window {
    fn live(self, now: Instant, span: Duration) -> bool {
        now.saturating_duration_since(self.since) < span
    }
}

/// Why a login may not start a password check now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// [`MAX_CHECKS_RUNNING`] checks are already running, or one runs for this address.
    Busy,
    /// Too many wrong passwords for this account or from this address.
    TooManyFailures,
}

/// The shard's login limits.
#[derive(Debug, Default)]
pub(crate) struct LoginGuard {
    running: usize,
    running_by_address: BTreeMap<IpAddr, usize>,
    failures_by_account: BTreeMap<String, Window>,
    failures_by_address: BTreeMap<IpAddr, Window>,
    created_by_address: BTreeMap<IpAddr, Window>,
}

impl LoginGuard {
    /// Whether a check for `username` from `address` may start now. Expired entries are
    /// dropped on the way.
    pub(crate) fn admit(
        &mut self,
        username: &str,
        address: Option<IpAddr>,
        now: Instant,
    ) -> Result<(), Refusal> {
        self.forget_old(now);
        let blocked = |w: Option<&Window>| w.is_some_and(|w| w.count >= MAX_FAILURES);
        if blocked(self.failures_by_account.get(&account_key(username)))
            || blocked(address.and_then(|a| self.failures_by_address.get(&a)))
        {
            return Err(Refusal::TooManyFailures);
        }
        if self.running >= MAX_CHECKS_RUNNING
            || address.is_some_and(|a| self.running_by_address.contains_key(&a))
        {
            return Err(Refusal::Busy);
        }
        Ok(())
    }

    /// Records that a check admitted by [`Self::admit`] started.
    pub(crate) fn started(&mut self, address: Option<IpAddr>) {
        self.running += 1;
        if let Some(a) = address {
            *self.running_by_address.entry(a).or_default() += 1;
        }
    }

    /// Records that a check started with [`Self::started`] finished.
    pub(crate) fn finished(&mut self, address: Option<IpAddr>) {
        self.running = self.running.saturating_sub(1);
        if let Some(a) = address
            && let Some(n) = self.running_by_address.get_mut(&a)
        {
            *n = n.saturating_sub(1);
            if *n == 0 {
                self.running_by_address.remove(&a);
            }
        }
    }

    /// Records a wrong password for `username` from `address`.
    pub(crate) fn failed(&mut self, username: &str, address: Option<IpAddr>, now: Instant) {
        bump(
            &mut self.failures_by_account,
            account_key(username),
            now,
            FAILURE_WINDOW,
        );
        if let Some(a) = address {
            bump(&mut self.failures_by_address, a, now, FAILURE_WINDOW);
        }
    }

    /// Records a right password: the account's wrong passwords are forgotten. The address
    /// keeps its count, so one known account does not open guessing at the others.
    pub(crate) fn succeeded(&mut self, username: &str) {
        self.failures_by_account.remove(&account_key(username));
    }

    /// Whether `address` may create another account now.
    pub(crate) fn may_create(&mut self, address: Option<IpAddr>, now: Instant) -> bool {
        self.forget_old(now);
        address.is_none_or(|a| {
            self.created_by_address
                .get(&a)
                .is_none_or(|w| w.count < MAX_NEW_ACCOUNTS)
        })
    }

    /// Records that `address` created an account.
    pub(crate) fn created(&mut self, address: Option<IpAddr>, now: Instant) {
        if let Some(a) = address {
            bump(&mut self.created_by_address, a, now, CREATION_WINDOW);
        }
    }

    fn forget_old(&mut self, now: Instant) {
        self.failures_by_account
            .retain(|_, w| w.live(now, FAILURE_WINDOW));
        self.failures_by_address
            .retain(|_, w| w.live(now, FAILURE_WINDOW));
        self.created_by_address
            .retain(|_, w| w.live(now, CREATION_WINDOW));
    }
}

fn account_key(username: &str) -> String {
    username.trim().to_lowercase()
}

fn bump<K: Ord>(map: &mut BTreeMap<K, Window>, key: K, now: Instant, span: Duration) {
    let window = map.entry(key).or_insert(Window {
        since: now,
        count: 0,
    });
    if !window.live(now, span) {
        *window = Window {
            since: now,
            count: 0,
        };
    }
    window.count = window.count.saturating_add(1);
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    const HOME: Option<IpAddr> = Some(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)));
    const AWAY: Option<IpAddr> = Some(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)));

    #[test]
    fn wrong_passwords_block_the_account_and_the_address_for_a_while() {
        let mut guard = LoginGuard::default();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES {
            assert_eq!(guard.admit("alice", HOME, t0), Ok(()));
            guard.failed("alice", HOME, t0);
        }
        assert_eq!(
            guard.admit("Alice", AWAY, t0),
            Err(Refusal::TooManyFailures)
        );
        assert_eq!(guard.admit("bob", HOME, t0), Err(Refusal::TooManyFailures));
        assert_eq!(guard.admit("bob", AWAY, t0), Ok(()));

        let later = t0 + FAILURE_WINDOW;
        assert_eq!(guard.admit("alice", HOME, later), Ok(()));
    }

    #[test]
    fn a_right_password_clears_the_account_but_not_the_address() {
        let mut guard = LoginGuard::default();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES - 1 {
            guard.failed("alice", HOME, t0);
        }
        guard.succeeded("alice");
        guard.failed("alice", HOME, t0);
        assert_eq!(guard.admit("alice", AWAY, t0), Ok(()));
        assert_eq!(
            guard.admit("carol", HOME, t0),
            Err(Refusal::TooManyFailures)
        );
    }

    #[test]
    fn checks_running_are_capped_on_the_shard_and_per_address() {
        let mut guard = LoginGuard::default();
        let t0 = Instant::now();
        guard.started(HOME);
        assert_eq!(guard.admit("alice", HOME, t0), Err(Refusal::Busy));
        guard.finished(HOME);
        assert_eq!(guard.admit("alice", HOME, t0), Ok(()));

        for _ in 0..MAX_CHECKS_RUNNING {
            guard.started(None);
        }
        assert_eq!(guard.admit("alice", AWAY, t0), Err(Refusal::Busy));
        guard.finished(None);
        assert_eq!(guard.admit("alice", AWAY, t0), Ok(()));
    }

    #[test]
    fn an_address_creates_a_few_accounts_an_hour() {
        let mut guard = LoginGuard::default();
        let t0 = Instant::now();
        for _ in 0..MAX_NEW_ACCOUNTS {
            assert!(guard.may_create(HOME, t0));
            guard.created(HOME, t0);
        }
        assert!(!guard.may_create(HOME, t0));
        assert!(guard.may_create(AWAY, t0));
        assert!(guard.may_create(HOME, t0 + CREATION_WINDOW));
    }
}
