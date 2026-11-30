//! How often one source may try a pairing code.
//!
//! `/pair` is reachable before admission, and the code is short. A wrong guess costs the guesser
//! (a pause that doubles with each miss) and costs the pairing window nothing, so a stranger can
//! slow itself down but cannot burn the window of a device its owner is pairing.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use harnix_contract::sync::lock;

/// Tries one source gets per [`WINDOW`].
pub(crate) const MAX_PER_WINDOW: usize = 5;
const WINDOW: Duration = Duration::from_secs(60);
/// Misses in a row that are free; the next one starts the pause.
const FREE_MISSES: u32 = 2;
const MAX_BACKOFF: Duration = Duration::from_secs(300);
/// Sources remembered. Past it the idle ones go first; a flood of sources cannot grow the table.
const MAX_SOURCES: usize = 4096;

#[derive(Default)]
struct Source {
    tries: Vec<Instant>,
    misses: u32,
    blocked_until: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct PairLimit {
    by_source: Mutex<HashMap<Option<IpAddr>, Source>>,
}

impl PairLimit {
    /// Take one try for `source`. `Err` is how long until it may try again.
    pub fn take(&self, source: Option<IpAddr>, now: Instant) -> Result<(), Duration> {
        let mut all = lock(&self.by_source);
        if all.len() >= MAX_SOURCES && !all.contains_key(&source) {
            all.retain(|_, s| {
                s.tries.retain(|t| now.saturating_duration_since(*t) < WINDOW);
                !s.tries.is_empty() || s.blocked_until.is_some_and(|b| b > now)
            });
            if all.len() >= MAX_SOURCES {
                return Err(WINDOW);
            }
        }
        let entry = all.entry(source).or_default();
        if let Some(until) = entry.blocked_until.filter(|b| *b > now) {
            return Err(until - now);
        }
        entry.tries.retain(|t| now.saturating_duration_since(*t) < WINDOW);
        if entry.tries.len() >= MAX_PER_WINDOW {
            return Err(WINDOW - now.saturating_duration_since(entry.tries[0]));
        }
        entry.tries.push(now);
        Ok(())
    }

    /// The try missed: the pause before the next grows.
    pub fn missed(&self, source: Option<IpAddr>, now: Instant) {
        let mut all = lock(&self.by_source);
        let entry = all.entry(source).or_default();
        entry.misses += 1;
        if entry.misses > FREE_MISSES {
            let doublings = (entry.misses - FREE_MISSES - 1).min(10);
            let pause = Duration::from_secs(1u64 << doublings).min(MAX_BACKOFF);
            entry.blocked_until = Some(now + pause);
        }
    }

    /// The try paired a device: the source starts clean.
    pub fn paired(&self, source: Option<IpAddr>) {
        lock(&self.by_source).remove(&source);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(last: u8) -> Option<IpAddr> {
        Some(IpAddr::from([10, 0, 0, last]))
    }

    #[test]
    fn a_source_gets_a_few_tries_a_minute() {
        let limit = PairLimit::default();
        let t0 = Instant::now();
        for _ in 0..MAX_PER_WINDOW {
            assert!(limit.take(ip(1), t0).is_ok());
        }
        assert!(limit.take(ip(1), t0).is_err());
        // Another source is not held up by it, and a minute later this one is free again.
        assert!(limit.take(ip(2), t0).is_ok());
        assert!(limit.take(ip(1), t0 + WINDOW + Duration::from_secs(1)).is_ok());
    }

    #[test]
    fn misses_pause_the_source_longer_each_time() {
        let limit = PairLimit::default();
        let t0 = Instant::now();
        limit.missed(ip(1), t0);
        limit.missed(ip(1), t0);
        assert!(limit.take(ip(1), t0).is_ok(), "the first misses are free");
        limit.missed(ip(1), t0);
        let first = limit.take(ip(1), t0).unwrap_err();
        limit.missed(ip(1), t0);
        let second = limit.take(ip(1), t0).unwrap_err();
        assert!(second > first, "{first:?} then {second:?}");
        assert!(limit.take(ip(1), t0 + second + Duration::from_millis(1)).is_ok());
        limit.paired(ip(1));
        assert!(limit.take(ip(1), t0).is_ok());
    }
}
