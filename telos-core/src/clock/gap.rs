//! `classify_gap` — the total gap classifier for cross-run resume
//! (`docs/ARCHITECTURE.md` §10, `docs/DIAGNOSTICS.md` §1 `resume`).
//!
//! **Aeneas (W24) — owed** per `docs/PROOF.md`: the refinement and its
//! `lake build` control are not yet run in this environment. The algebra is a
//! total map from integer
//! triad deltas and step observations to
//! `{Active, Idle, Suspended, NotRunning, Unknown}`; every branch is total and
//! overflow is `Unknown`, never a panic.
//!
//! Discipline encoded here:
//! - a wall gap is differenced ONLY to detect a cross-boot/offline interval or a
//!   suspend excess; those reports carry `wall_uncertain` and MUST NOT be scored;
//! - a `clock_step` inside the gap invalidates it (`Unknown`);
//! - `Active`/`Idle` report the boot-relative (monotonic) gap as `active_gap_ms`.

use serde::{Deserialize, Serialize};

/// A suspend is declared when wall exceeds the boot-relative advance by more
/// than one minute (`docs/waves/w24-time-awareness.md` T2).
pub const SUSPEND_THRESHOLD_MS: i64 = 60_000;

/// The total classification set (mirrors `agent::IdleClass`, which is the wire
/// spelling). Unknown is a first-class outcome, never a silent default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GapClass {
    /// Same run: the interval is in-run and needs no reconstruction.
    Active,
    /// A distinct run on the same boot: the host stayed up, Intent restarted.
    Idle,
    /// Wall advanced beyond boot by more than the threshold: host suspended.
    Suspended,
    /// A different boot: only wall time separates the runs (offline).
    NotRunning,
    /// The gap cannot be classified from the available integer inputs.
    Unknown,
}

/// Integer inputs to the classifier. Nothing here is a float or a free string.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GapInput {
    /// True when the two samples are in the same run (no run boundary).
    pub same_run: bool,
    /// True when both samples are under the same `boot_id`.
    pub same_boot: bool,
    /// `now.boot_us − prev.boot_us` in milliseconds; `None` when the boot clock
    /// is not comparable (different boot, or no trusted source).
    pub boot_gap_ms: Option<i64>,
    /// `now.wall_unix_ms − prev.wall_unix_ms`; wall-only, display/detection.
    pub wall_gap_ms: i64,
    /// A `clock_step` fired inside the gap: the mapping is not trusted.
    pub clock_step_in_gap: bool,
}

impl Default for GapInput {
    fn default() -> Self {
        Self {
            same_run: true,
            same_boot: true,
            boot_gap_ms: Some(0),
            wall_gap_ms: 0,
            clock_step_in_gap: false,
        }
    }
}

/// The classifier's verdict. Missing sub-intervals stay `None` (unknown ≠ zero).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GapReport {
    pub class: GapClass,
    /// True when the interval is wall-derived and MUST NOT be scored.
    pub wall_uncertain: bool,
    /// The boot-relative (monotonic) gap, when it is trustworthy.
    pub active_gap_ms: Option<i64>,
    /// The suspend excess (`wall − boot` above the threshold).
    pub suspend_ms: Option<i64>,
    /// The wall-only offline interval (different boot).
    pub offline_ms: Option<i64>,
}

impl GapReport {
    fn unknown() -> Self {
        Self {
            class: GapClass::Unknown,
            wall_uncertain: true,
            active_gap_ms: None,
            suspend_ms: None,
            offline_ms: None,
        }
    }
}

/// Total classifier. Every integer combination maps to exactly one verdict;
/// malformed (negative) gaps and untrusted mappings are `Unknown`.
pub fn classify_gap(input: &GapInput) -> GapReport {
    if input.clock_step_in_gap || input.wall_gap_ms < 0 {
        return GapReport::unknown();
    }

    if input.same_run {
        // In-run: only the monotonic gap is meaningful.
        return match input.boot_gap_ms {
            Some(boot) if boot >= 0 => GapReport {
                class: GapClass::Active,
                wall_uncertain: false,
                active_gap_ms: Some(boot),
                suspend_ms: None,
                offline_ms: None,
            },
            _ => GapReport::unknown(),
        };
    }

    if input.same_boot {
        let Some(boot) = input.boot_gap_ms.filter(|b| *b >= 0) else {
            return GapReport::unknown();
        };
        let Some(excess) = input.wall_gap_ms.checked_sub(boot) else {
            return GapReport::unknown();
        };
        if excess > SUSPEND_THRESHOLD_MS {
            GapReport {
                class: GapClass::Suspended,
                // The excess is wall-derived; the interval must not be scored.
                wall_uncertain: true,
                active_gap_ms: Some(boot),
                suspend_ms: Some(excess),
                offline_ms: None,
            }
        } else {
            GapReport {
                class: GapClass::Idle,
                wall_uncertain: false,
                active_gap_ms: Some(boot),
                suspend_ms: None,
                offline_ms: None,
            }
        }
    } else {
        // Different boot: only wall time separates the runs. Not scorable.
        GapReport {
            class: GapClass::NotRunning,
            wall_uncertain: true,
            active_gap_ms: None,
            suspend_ms: None,
            offline_ms: Some(input.wall_gap_ms),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gap(same_run: bool, same_boot: bool, boot_ms: Option<i64>, wall_ms: i64) -> GapInput {
        GapInput {
            same_run,
            same_boot,
            boot_gap_ms: boot_ms,
            wall_gap_ms: wall_ms,
            clock_step_in_gap: false,
        }
    }

    #[test]
    fn same_run_gap_is_active_from_boot() {
        let r = classify_gap(&gap(true, true, Some(720_000), 720_100));
        assert_eq!(r.class, GapClass::Active);
        assert_eq!(r.active_gap_ms, Some(720_000));
        assert!(!r.wall_uncertain);
    }

    #[test]
    fn restart_same_boot_is_idle() {
        let r = classify_gap(&gap(false, true, Some(720_000), 720_050));
        assert_eq!(r.class, GapClass::Idle);
        assert_eq!(r.active_gap_ms, Some(720_000));
        assert!(!r.wall_uncertain);
    }

    /// C-T2 — wall advances 4 h while boot advances 12 m: the marker MUST report
    /// a suspend, not a 4 h active gap.
    #[test]
    fn suspend_wall_gap_is_not_active() {
        let wall = 4 * 3_600_000i64; // 4 h
        let boot = 12 * 60_000i64; // 12 m
        let r = classify_gap(&gap(false, true, Some(boot), wall));
        assert_eq!(r.class, GapClass::Suspended);
        assert_eq!(
            r.active_gap_ms,
            Some(boot),
            "active is the boot gap, not wall"
        );
        assert_eq!(r.suspend_ms, Some(wall - boot));
        assert!(r.wall_uncertain, "wall-derived interval must not be scored");
    }

    #[test]
    fn different_boot_is_not_running_and_wall_uncertain() {
        let r = classify_gap(&gap(false, false, None, 86_400_000));
        assert_eq!(r.class, GapClass::NotRunning);
        assert_eq!(r.offline_ms, Some(86_400_000));
        assert!(r.wall_uncertain);
        assert_eq!(r.active_gap_ms, None);
    }

    #[test]
    fn a_clock_step_in_the_gap_is_unknown() {
        let mut i = gap(false, true, Some(720_000), 720_100);
        i.clock_step_in_gap = true;
        assert_eq!(classify_gap(&i).class, GapClass::Unknown);
    }

    #[test]
    fn classification_is_total_over_a_grid() {
        // Any integer combination yields a verdict (no panic), and a negative
        // wall gap is Unknown, never a negative duration.
        for same_run in [true, false] {
            for same_boot in [true, false] {
                for boot in [None, Some(-1), Some(0), Some(60_000), Some(14_400_000)] {
                    for wall in [-5, 0, 59_999, 60_001, 14_400_000] {
                        let r = classify_gap(&gap(same_run, same_boot, boot, wall));
                        if wall < 0 {
                            assert_eq!(r.class, GapClass::Unknown);
                        }
                        if let (Some(a), true) = (r.active_gap_ms, r.wall_uncertain) {
                            // even an uncertain report never fabricates an
                            // active gap from wall
                            assert!(a >= 0);
                        }
                    }
                }
            }
        }
    }
}
