//! W24 — time discipline (`docs/ARCHITECTURE.md` §10, `docs/DIAGNOSTICS.md` §1).
//!
//! The clock triad — `mono_us` (per-run anchored monotonic; the ONLY source of
//! in-run durations), `boot_us` (boot-relative) and `wall_unix_ms` (display and
//! offline reconstruction only) — is sampled *together* and is the substrate the
//! rest of the wave builds on.
//!
//! **Unknown is not zero.** A timing that was not measured is `None` and is
//! omitted from the wire; it is never serialized as `0` and never scored as a
//! zero error (`docs/DIAGNOSTICS.md` §2.5).
//!
//! Aeneas: `classify_gap` ([`gap::classify_gap`]) is an `Aeneas (W24) — owed`
//! item in `docs/PROOF.md`; it is written with integer encodings and a total
//! branch table so it is refinement-ready. The Lean/Aeneas extraction itself is
//! not run here (the refinement is owed); see the wave report.

use std::cell::Cell;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub mod gap;
pub mod task;

pub use gap::{classify_gap, GapClass, GapInput, GapReport, SUSPEND_THRESHOLD_MS};
pub use task::{TaskBoundary, TaskCloseReason, TaskEvent, TaskReport, TaskTracker};

/// The three clock quantities sampled together at every append
/// (`docs/ARCHITECTURE.md` §10). `mono_us` is the only source of in-run
/// durations; `wall_unix_ms` MUST NOT be differenced except for cross-boot /
/// offline intervals, which carry `wall_uncertain`.
///
/// All three are `i64` in the refinement fragment; callers that sample them
/// together preserve the triad invariant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockTriad {
    pub mono_us: i64,
    pub boot_us: i64,
    pub wall_unix_ms: i64,
}

impl ClockTriad {
    pub fn new(mono_us: i64, boot_us: i64, wall_unix_ms: i64) -> Self {
        Self {
            mono_us,
            boot_us,
            wall_unix_ms,
        }
    }
}

/// The run anchor that opens every run (`docs/DIAGNOSTICS.md` §1 `clock_anchor`).
///
/// `mono_source` names the platform mapping; the mapping is a named trust
/// boundary (`docs/TRUST.md`) and MUST be named, never assumed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClockAnchor {
    pub run_id: String,
    pub boot_id: String,
    pub mono_origin_us: i64,
    pub boot_origin_us: i64,
    pub wall_origin_unix_ms: i64,
    pub mono_source: String,
}

impl ClockAnchor {
    /// Open a run from a clock source: sample the triad once, together, and
    /// record the origins and the named monotonic source. `None` when the
    /// platform cannot sample — an anchor MUST NOT carry a fabricated origin.
    pub fn open(source: &dyn ClockSource) -> Option<Self> {
        let t = source.sample()?;
        Some(Self::from_sample(source, t))
    }

    /// Build the anchor from an already-taken sample (so the anchor and the
    /// first event share one triad).
    pub fn from_sample(source: &dyn ClockSource, t: ClockTriad) -> Self {
        Self {
            run_id: source.run_id(),
            boot_id: source.boot_id(),
            mono_origin_us: t.mono_us,
            boot_origin_us: t.boot_us,
            wall_origin_unix_ms: t.wall_unix_ms,
            mono_source: source.mono_source(),
        }
    }
}

/// Direction of a detected wall step (`docs/DIAGNOSTICS.md` §1 `clock_step`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepDirection {
    Forward,
    Backward,
}

/// What kind of discontinuity a [`ClockStep`] reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// `mono_us` went backwards inside a run: the monotonic mapping is broken.
    MonoRegression,
    /// Wall time jumped relative to boot/mono while mono stayed ordered. The
    /// wall step MUST NOT change any in-run duration.
    WallStep,
}

/// A recorded clock discontinuity. Emitting this MUST NOT silently reorder the
/// log: the offending sample is still appended in arrival order
/// (`docs/ARCHITECTURE.md` §10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClockStep {
    /// The last trusted `mono_us` before the discontinuity.
    pub at_mono_us: i64,
    pub wall_before_ms: i64,
    pub wall_after_ms: i64,
    pub direction: StepDirection,
    pub kind: StepKind,
}

/// The outcome of observing one triad against a run's history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockObservation {
    /// The sample continued the run (or opened it).
    Clean(ClockTriad),
    /// The sample broke the mapping; the emitted `clock_step` is appended but
    /// the sample is still consumed in arrival order.
    Step(ClockStep),
}

/// A wall step is flagged when wall and boot disagree by more than this between
/// two consecutive samples (a second granularity is enough to catch a host
/// sleep/clock warp without firing on ordinary drift).
pub const WALL_STEP_TOLERANCE_MS: i64 = 1_000;

/// Per-run monotonicity watchdog. It never reorders or rewrites the log: on a
/// violation it reports the step and continues from the observed sample.
#[derive(Clone, Debug, Default)]
pub struct RunClock {
    last: Option<ClockTriad>,
    invalid: bool,
}

impl RunClock {
    pub fn new() -> Self {
        Self::default()
    }

    /// True once a `mono_us` regression has been observed in this run.
    pub fn invalid(&self) -> bool {
        self.invalid
    }

    pub fn last(&self) -> Option<ClockTriad> {
        self.last
    }

    pub fn observe(&mut self, sample: ClockTriad) -> ClockObservation {
        match self.last {
            None => {
                self.last = Some(sample);
                ClockObservation::Clean(sample)
            }
            Some(prev) => {
                if sample.mono_us < prev.mono_us {
                    self.invalid = true;
                    self.last = Some(sample);
                    ClockObservation::Step(ClockStep {
                        at_mono_us: prev.mono_us,
                        wall_before_ms: prev.wall_unix_ms,
                        wall_after_ms: sample.wall_unix_ms,
                        direction: if sample.wall_unix_ms >= prev.wall_unix_ms {
                            StepDirection::Forward
                        } else {
                            StepDirection::Backward
                        },
                        kind: StepKind::MonoRegression,
                    })
                } else {
                    let boot_delta_ms = sample.boot_us.saturating_sub(prev.boot_us) / 1_000;
                    let wall_delta_ms = sample.wall_unix_ms.saturating_sub(prev.wall_unix_ms);
                    let skew_ms = wall_delta_ms.saturating_sub(boot_delta_ms);
                    self.last = Some(sample);
                    if skew_ms > WALL_STEP_TOLERANCE_MS {
                        ClockObservation::Step(ClockStep {
                            at_mono_us: prev.mono_us,
                            wall_before_ms: prev.wall_unix_ms,
                            wall_after_ms: sample.wall_unix_ms,
                            direction: StepDirection::Forward,
                            kind: StepKind::WallStep,
                        })
                    } else {
                        ClockObservation::Clean(sample)
                    }
                }
            }
        }
    }
}

/// An in-run duration is *only* ever a monotonic difference. A negative
/// difference is a broken mapping: it is `None` (unknown), never clamped to
/// zero and never taken from wall time.
pub fn duration_us(start: ClockTriad, end: ClockTriad) -> Option<i64> {
    let d = end.mono_us.checked_sub(start.mono_us)?;
    if d < 0 {
        None
    } else {
        Some(d)
    }
}

/// A wall span, in milliseconds. This exists ONLY for cross-boot/offline
/// intervals and results MUST carry `wall_uncertain`; it MUST NOT be used for an
/// in-run duration.
pub fn wall_span_ms(start: ClockTriad, end: ClockTriad) -> Option<i64> {
    let d = end.wall_unix_ms.checked_sub(start.wall_unix_ms)?;
    if d < 0 {
        None
    } else {
        Some(d)
    }
}

/// The host's clock source. Sampled on append and on the `clock_anchor`.
///
/// [`ClockSource::sample`] is fallible: a platform reading that fails yields
/// `None` (unknown) and MUST be omitted, never substituted with `0`
/// (`docs/DIAGNOSTICS.md` §2.5).
pub trait ClockSource: Send {
    fn sample(&self) -> Option<ClockTriad>;
    fn boot_id(&self) -> String;
    fn mono_source(&self) -> String;
    fn run_id(&self) -> String;
    /// Resume: align the monotonic origins so a reopened writer continues the
    /// prior record instead of stepping backward. Default: no-op.
    fn align(&self, _last: ClockTriad) {}
}

/// Deterministic test clock (`domains/tiny/fixtures/clock`). Wall, boot and mono
/// move independently so a wall step can be injected mid-tool. Clones share
/// state, so a test can keep a handle after installing the source.
#[derive(Clone, Debug)]
pub struct FakeClock {
    inner: Arc<FakeInner>,
    boot_id: String,
    run_id: String,
    mono_source: String,
}

#[derive(Debug)]
struct FakeInner {
    mono_us: AtomicI64,
    boot_us: AtomicI64,
    wall_unix_ms: AtomicI64,
}

impl FakeClock {
    pub fn new(triad: ClockTriad) -> Self {
        Self {
            inner: Arc::new(FakeInner {
                mono_us: AtomicI64::new(triad.mono_us),
                boot_us: AtomicI64::new(triad.boot_us),
                wall_unix_ms: AtomicI64::new(triad.wall_unix_ms),
            }),
            boot_id: "boot-fake".into(),
            run_id: "run-fake".into(),
            mono_source: "fake".into(),
        }
    }

    pub fn set_triad(&self, triad: ClockTriad) {
        self.inner.mono_us.store(triad.mono_us, Ordering::SeqCst);
        self.inner.boot_us.store(triad.boot_us, Ordering::SeqCst);
        self.inner
            .wall_unix_ms
            .store(triad.wall_unix_ms, Ordering::SeqCst);
    }

    /// The current triad (inherent; the trait exposes the fallible
    /// [`ClockSource::sample`]).
    pub fn triad(&self) -> ClockTriad {
        ClockTriad {
            mono_us: self.inner.mono_us.load(Ordering::SeqCst),
            boot_us: self.inner.boot_us.load(Ordering::SeqCst),
            wall_unix_ms: self.inner.wall_unix_ms.load(Ordering::SeqCst),
        }
    }

    pub fn advance_mono_us(&self, us: i64) {
        self.inner.mono_us.fetch_add(us, Ordering::SeqCst);
        self.inner.boot_us.fetch_add(us, Ordering::SeqCst);
    }

    pub fn advance_boot_us(&self, us: i64) {
        self.inner.boot_us.fetch_add(us, Ordering::SeqCst);
    }

    /// Step wall time alone — the fixture for C-T1 (wall step mid-tool).
    pub fn step_wall_ms(&self, ms: i64) {
        self.inner.wall_unix_ms.fetch_add(ms, Ordering::SeqCst);
    }
}

impl ClockSource for FakeClock {
    fn sample(&self) -> Option<ClockTriad> {
        Some(self.triad())
    }
    fn boot_id(&self) -> String {
        self.boot_id.clone()
    }
    fn mono_source(&self) -> String {
        self.mono_source.clone()
    }
    fn run_id(&self) -> String {
        self.run_id.clone()
    }
    fn align(&self, last: ClockTriad) {
        self.set_triad(last);
    }
}

/// The platform clock mapping — a **Named trust** boundary (`docs/TRUST.md`):
/// `mono_us` is process-relative [`Instant`] time (monotonic within the
/// process), `boot_us` is **boot-relative** (`CLOCK_BOOTTIME`, `/proc/uptime`
/// fallback) so a same-boot restart after host downtime shows the downtime in
/// the boot gap, and `wall_unix_ms` is [`SystemTime`]. The `boot_id` is read
/// from the OS when available so a same-boot resume is distinguished from a
/// reboot.
///
/// A resumed writer calls [`ClockSource::align`] so its monotonic origin
/// continues the prior record; `boot_us` is NOT aligned — it is the real
/// boot clock, which is what makes a host-up gap visible to `classify_gap`.
#[derive(Debug)]
pub struct OsClock {
    origin: Instant,
    offset_mono_us: Cell<i64>,
    boot_id: String,
    run_id: String,
}

impl OsClock {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
            offset_mono_us: Cell::new(0),
            boot_id: read_boot_id(),
            run_id: format!("run-{}", std::process::id()),
        }
    }
}

impl Default for OsClock {
    fn default() -> Self {
        Self::new()
    }
}

impl ClockSource for OsClock {
    fn sample(&self) -> Option<ClockTriad> {
        let mono_us = self.origin.elapsed().as_micros() as i64 + self.offset_mono_us.get();
        // A wall reading that fails is unknown, not zero: refuse the sample.
        let wall_unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_millis() as i64)?;
        Some(ClockTriad {
            mono_us,
            // True boot-relative; a fallback is the process-relative mono (a
            // named degradation, not a fabricated 0).
            boot_us: boot_clock_us().unwrap_or(mono_us),
            wall_unix_ms,
        })
    }
    fn boot_id(&self) -> String {
        self.boot_id.clone()
    }
    fn mono_source(&self) -> String {
        format!(
            "std::time::Instant (run mono); {} (boot_us)",
            boot_source_label()
        )
    }
    fn run_id(&self) -> String {
        self.run_id.clone()
    }
    fn align(&self, last: ClockTriad) {
        let elapsed = self.origin.elapsed().as_micros() as i64;
        self.offset_mono_us.set(last.mono_us - elapsed);
    }
}

/// Boot-relative microseconds since boot: `CLOCK_BOOTTIME` first, then
/// `/proc/uptime`. `None` when neither is readable (never a fabricated zero).
fn boot_source_label() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        if boottime_us().is_some() {
            return "CLOCK_BOOTTIME";
        }
        if proc_uptime_us().is_some() {
            return "/proc/uptime";
        }
    }
    "process mono (no boot source; named degradation)"
}

fn boot_clock_us() -> Option<i64> {
    #[cfg(target_os = "linux")]
    {
        if let Some(us) = boottime_us() {
            return Some(us);
        }
        if let Some(us) = proc_uptime_us() {
            return Some(us);
        }
    }
    None
}

#[cfg(target_os = "linux")]
// `time_t`/`c_long` are 64-bit on this target but 32-bit on others; the casts
// keep the conversion correct across libc targets.
#[allow(clippy::unnecessary_cast)]
fn boottime_us() -> Option<i64> {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid, appropriately aligned out-pointer and
    // `clock_gettime` only writes through it.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut ts) };
    if rc != 0 {
        return None;
    }
    Some(ts.tv_sec as i64 * 1_000_000 + ts.tv_nsec as i64 / 1_000)
}

#[cfg(target_os = "linux")]
fn proc_uptime_us() -> Option<i64> {
    let text = std::fs::read_to_string("/proc/uptime").ok()?;
    let secs: f64 = text.split_whitespace().next()?.parse().ok()?;
    if !secs.is_finite() || secs < 0.0 {
        return None;
    }
    Some((secs * 1_000_000.0) as i64)
}

fn read_boot_id() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "boot-unknown".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triad_duration_is_monotonic_only() {
        let a = ClockTriad::new(1_000, 5_000, 1_700_000_000_000);
        let b = ClockTriad::new(1_750, 5_750, 1_700_000_000_000 + 3_600_000);
        // wall moved an hour, mono moved 750µs: the duration is 750µs.
        assert_eq!(duration_us(a, b), Some(750));
    }

    /// C-T1 — a wall step mid-tool MUST leave `duration` unchanged (and is
    /// reported as a `clock_step`, not folded into the duration).
    #[test]
    fn wall_step_mid_tool_leaves_duration_unchanged() {
        let clock = FakeClock::new(ClockTriad::new(100_000, 900_000, 1_700_000_000_000));
        let before = clock.triad();

        let mut run = RunClock::new();
        run.observe(before);
        clock.advance_mono_us(500);
        clock.step_wall_ms(3_600_000); // host clock warps forward one hour
        let after = clock.triad();

        let obs = run.observe(after);
        assert!(
            matches!(obs, ClockObservation::Step(s) if s.kind == StepKind::WallStep),
            "wall step must emit clock_step: {obs:?}"
        );
        assert_eq!(
            duration_us(before, after),
            Some(500),
            "wall time must not enter an in-run duration"
        );
    }

    #[test]
    fn mono_regression_emits_step_and_never_reorders() {
        let mut run = RunClock::new();
        let first = ClockTriad::new(10, 10, 1_000);
        let second = ClockTriad::new(5, 5, 1_001);
        assert!(matches!(run.observe(first), ClockObservation::Clean(_)));
        let obs = run.observe(second);
        assert!(
            matches!(obs, ClockObservation::Step(s) if s.kind == StepKind::MonoRegression),
            "{obs:?}"
        );
        assert!(run.invalid());
        // Unknown, not zero: a regressed difference is not a duration.
        assert_eq!(duration_us(first, second), None);
        // The sample is still the latest observed value (arrival order kept).
        assert_eq!(run.last(), Some(second));
    }

    #[test]
    fn wall_span_is_the_only_wall_difference_and_is_uncertain() {
        let a = ClockTriad::new(0, 0, 1_000);
        let b = ClockTriad::new(0, 0, 14_401_000);
        assert_eq!(wall_span_ms(a, b), Some(14_400_000));
        assert_eq!(duration_us(a, b), Some(0));
    }

    /// `boot_us` MUST be boot-relative, not process-relative, or a same-boot
    /// restart after host downtime reads `Suspended` (MiMo review finding 2).
    #[test]
    fn os_clock_boot_us_is_boot_relative_not_process_relative() {
        let t = OsClock::new().sample().expect("platform clock readable");
        assert!(t.boot_us > 0, "boot clock must be readable: {}", t.boot_us);
        assert!(
            t.boot_us >= t.mono_us,
            "boot_us ({}) MUST be host uptime, at least the process mono ({})",
            t.boot_us,
            t.mono_us
        );
        // A freshly constructed clock has mono ~0 while the host has been up.
        assert!(
            t.boot_us > 1_000_000,
            "host uptime should exceed one second: {}",
            t.boot_us
        );
    }
}
