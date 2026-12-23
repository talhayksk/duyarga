//! Token-bucket rate limiter and injectable time boundaries (architecture A6).
//!
//! Bucket capacity = `rate_limit_per_sec`; the first request starts with one
//! token so it goes out immediately; tokens refill continuously at
//! `rate_limit_per_sec` per second. Tests inject a fake clock + sleeper; the
//! production sleeper sleeps in short slices and re-checks the stop token.

use crate::cancel::CancellationToken;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub trait Clock: Send + Sync {
    /// Milliseconds since the Unix epoch (monotonic enough for rate accounting).
    fn now_ms(&self) -> u64;
}

/// Production clock (wall clock; elapsed deltas are used only for token refill).
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

pub trait Sleeper: Send + Sync {
    /// Sleeps up to `ms` milliseconds, returning early when the token is cancelled.
    fn sleep_ms(&self, ms: u64, cancel: &CancellationToken);
}

/// Production sleeper: 25 ms slices so a stop is honoured promptly.
pub struct ThreadSleeper;

impl Sleeper for ThreadSleeper {
    fn sleep_ms(&self, ms: u64, cancel: &CancellationToken) {
        let deadline = Instant::now() + Duration::from_millis(ms);
        while !cancel.is_cancelled() {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let slice = (deadline - now).min(Duration::from_millis(25));
            std::thread::sleep(slice);
        }
    }
}

#[derive(Debug)]
pub struct RateLimiter {
    rate_per_sec: f64,
    tokens: f64,
    last_refill_ms: Option<u64>,
}

impl RateLimiter {
    pub fn new(rate_limit_per_sec: u32) -> Self {
        Self {
            rate_per_sec: f64::from(rate_limit_per_sec.max(1)),
            // The first request finds one token ready ("ilk istekte 1 toka").
            tokens: 1.0,
            last_refill_ms: None,
        }
    }

    pub fn rate_per_sec(&self) -> f64 {
        self.rate_per_sec
    }

    /// Waits until one token is available and consumes it. Returns `false`
    /// (without consuming) when the stop token was cancelled while waiting.
    pub fn acquire(&mut self, clock: &dyn Clock, sleeper: &dyn Sleeper, cancel: &CancellationToken) -> bool {
        loop {
            if cancel.is_cancelled() {
                return false;
            }
            let now = clock.now_ms();
            match self.last_refill_ms {
                None => self.last_refill_ms = Some(now),
                Some(prev) => {
                    if now > prev {
                        let elapsed_s = (now - prev) as f64 / 1000.0;
                        self.tokens = (self.tokens + elapsed_s * self.rate_per_sec).min(self.rate_per_sec);
                        self.last_refill_ms = Some(now);
                    }
                }
            }
            if self.tokens >= 1.0 {
                self.tokens -= 1.0;
                return true;
            }
            let deficit = 1.0 - self.tokens;
            let wait_ms = ((deficit / self.rate_per_sec) * 1000.0).ceil() as u64;
            sleeper.sleep_ms(wait_ms.max(1), cancel);
            if cancel.is_cancelled() {
                return false;
            }
        }
    }
}
