//! W09 T4 — deterministic wake-on-event with bounded waits.
//!
//! A wait is a bounded sleep ladder: it polls the named sources, sleeps a
//! NAMED slice ([`WAKE_POLL_INTERVAL_MS`]), and returns [`WakeReason::Event`]
//! the moment a source fires or [`WakeReason::Timeout`] at the named deadline.
//! It never spins (a zero-length slice would be a busy loop) and never blocks
//! unboundedly. The clock is injected through [`Sleeper`], so tests drive
//! logical time without sleeping.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The named deadline for a bounded wait (ms).
pub const WAKE_TIMEOUT_MS: u64 = 5_000;
/// The named sleep slice between polls (ms). MUST be non-zero: a zero slice is
/// a busy-poll loop.
pub const WAKE_POLL_INTERVAL_MS: u64 = 50;

/// Why a bounded wait returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeReason {
    /// A watched source fired.
    Event,
    /// The named deadline elapsed with no event.
    Timeout,
}

/// A sleep sink. Production sleeps; tests advance a logical clock.
pub trait Sleeper {
    fn sleep_ms(&mut self, ms: u64);
}

/// The real wall-clock sleeper.
pub struct RealSleeper;

impl Sleeper for RealSleeper {
    fn sleep_ms(&mut self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// A deterministic sleeper that records the slices it was asked for.
#[derive(Debug, Default)]
pub struct FakeSleeper {
    pub calls: Vec<u64>,
    pub total_ms: u64,
}

impl Sleeper for FakeSleeper {
    fn sleep_ms(&mut self, ms: u64) {
        self.calls.push(ms);
        self.total_ms = self.total_ms.saturating_add(ms);
    }
}

impl FakeSleeper {
    pub fn sleeps(&self) -> usize {
        self.calls.len()
    }
}

/// Wait up to `timeout_ms` for `poll` to become true, sleeping in named slices.
/// The poll runs before the first sleep, so an already-fired event returns
/// without sleeping. Returns [`WakeReason::Event`] on the first true poll and
/// [`WakeReason::Timeout`] once the deadline is spent.
pub fn wait_bounded(
    sleeper: &mut impl Sleeper,
    timeout_ms: u64,
    mut poll: impl FnMut() -> bool,
) -> WakeReason {
    if poll() {
        return WakeReason::Event;
    }
    let mut remaining = timeout_ms;
    while remaining > 0 {
        // `.max(1)` is a belt-and-braces guard: the named slice MUST be positive
        // or the wait would never make progress.
        let step = WAKE_POLL_INTERVAL_MS.max(1).min(remaining);
        sleeper.sleep_ms(step);
        if poll() {
            return WakeReason::Event;
        }
        remaining -= step;
    }
    WakeReason::Timeout
}

/// A watched file's mtime. `poll` returns true exactly when the mtime changed
/// since the previous poll and updates the watermark.
#[derive(Clone, Debug)]
pub struct FileChange {
    path: PathBuf,
    last: Option<SystemTime>,
}

impl FileChange {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let last = mtime(&path);
        Self { path, last }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Poll the source: true on the first observed change.
    pub fn poll(&mut self) -> bool {
        let now = mtime(&self.path);
        let changed = now != self.last;
        if changed {
            self.last = now;
        }
        changed
    }
}

fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn an_already_fired_event_returns_without_sleeping() {
        let mut fake = FakeSleeper::default();
        assert_eq!(wait_bounded(&mut fake, 100, || true), WakeReason::Event);
        assert!(fake.calls.is_empty(), "no sleep before the first poll");
    }

    /// The bounded-wait contract. `scripts/w09-controls.py` sets
    /// `WAKE_POLL_INTERVAL_MS` to 0 and requires this test red (a zero slice is
    /// a busy-poll loop), without ever hanging.
    #[test]
    fn wake_sleep_is_bounded_and_not_a_busy_poll() {
        // The named slice MUST be non-zero; a 0ms slice is a busy loop. This is
        // a compile-time invariant so the seeded-removal control cannot even
        // build the busy-poll shape.
        const {
            assert!(
                WAKE_POLL_INTERVAL_MS >= 1,
                "a 0ms poll slice is a busy loop"
            )
        };
        let mut fake = FakeSleeper::default();
        let reason = wait_bounded(&mut fake, 200, || false);
        assert_eq!(reason, WakeReason::Timeout);
        assert!(fake.total_ms >= 200, "the deadline is fully waited");
        assert!(fake.sleeps() >= 1, "a timeout still slept a named slice");
        assert!(
            fake.calls.iter().all(|ms| *ms > 0),
            "every slice must be positive: {:?}",
            fake.calls
        );
    }

    #[test]
    fn a_file_change_wakes_the_wait() {
        let dir = std::env::temp_dir().join(format!("intent-w09-wake-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("watched.txt");
        std::fs::write(&file, b"a").expect("write");
        // The mtime is set EXPLICITLY on both sides. The contract is "a content
        // change fires the wake"; the filesystem's timestamp granularity is
        // not the contract, and on a filesystem whose clock ticks coarsely two
        // writes inside one tick share one mtime — so a test that relied on the
        // write alone was testing the filesystem's clock, not this code, and
        // it failed on any host whose mtime granularity is coarser than the
        // write. The wake mechanism polls mtime; the test now moves the mtime
        // it polls.
        let first = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        set_mtime(&file, first);
        let mut watch = FileChange::new(&file);
        assert!(!watch.poll(), "unchanged file does not fire");
        std::fs::write(&file, b"b").expect("write");
        set_mtime(&file, first + Duration::from_secs(1));
        assert!(watch.poll(), "a content write fires the wake");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Set a file's modification time, so a test can move the mtime a poller
    /// reads without depending on the clock's granularity.
    fn set_mtime(path: &Path, at: SystemTime) {
        let file = std::fs::File::options()
            .write(true)
            .open(path)
            .expect("open for mtime");
        file.set_times(std::fs::FileTimes::new().set_modified(at))
            .expect("set mtime");
    }
}
