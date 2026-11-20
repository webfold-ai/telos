//! W27 — loop-visibility folds: `outcome` coverage, the `feedback` split
//! invariant and tool estimate/actual pairing.
//!
//! These are pure folds over the durable event log (`docs/DIAGNOSTICS.md` §1,
//! §4). Nothing here invents a number: a missing `Finished` is a named gap, a
//! missing estimate is unknown (never zero), and a held-out-derived feedback
//! signal may never be tagged `Evolve`.

use std::collections::BTreeMap;

use telos_core::calibration::{Actual, Estimate};

use crate::types::{Event, EventKind, OutcomePhase};

// ── T2: outcome coverage ────────────────────────────────────────────────

/// Why a coverage gap exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CoverageGapReason {
    /// A `Started` with no matching `Finished` (the dropped-finish case).
    MissingFinished,
    /// A `Finished` with no matching `Started`.
    UnmatchedFinished,
}

/// One named gap — the subject that could not be paired.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverageGap {
    pub subject: String,
    pub reason: CoverageGapReason,
}

/// The pairing of every generic `outcome` `Started` with its `Finished`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoverageReport {
    pub started: u64,
    pub finished: u64,
    pub paired: u64,
    /// Every unpaired row, named by subject. Empty on a clean run.
    pub gaps: Vec<CoverageGap>,
}

impl CoverageReport {
    /// The fraction of `Started` rows that found a `Finished`. `None` when
    /// there is nothing to pair (unknown, never a fabricated 100%).
    pub fn coverage(&self) -> Option<f64> {
        if self.started == 0 {
            None
        } else {
            Some(self.paired as f64 / self.started as f64)
        }
    }

    /// True only when every `Started` was paired and no stray `Finished` exists.
    pub fn is_complete(&self) -> bool {
        self.gaps.is_empty() && self.started == self.paired && self.finished == self.started
    }
}

/// Fold the generic `outcome` rows into `Started`/`Finished` pairs. Pairing is
/// by subject and count (FIFO-equivalent for coverage); an unpaired row is a
/// named gap, never silently discarded.
pub fn coverage(events: &[Event]) -> CoverageReport {
    let mut started: BTreeMap<String, u64> = BTreeMap::new();
    let mut finished: BTreeMap<String, u64> = BTreeMap::new();
    for event in events {
        if let EventKind::Outcome(o) = &event.kind {
            match o.phase {
                OutcomePhase::Started => *started.entry(o.subject.clone()).or_default() += 1,
                OutcomePhase::Finished => *finished.entry(o.subject.clone()).or_default() += 1,
            }
        }
    }

    let mut gaps = Vec::new();
    let mut paired = 0u64;
    for (subject, n) in &started {
        let f = finished.get(subject).copied().unwrap_or(0);
        paired += (*n).min(f);
        for _ in 0..n.saturating_sub(f) {
            gaps.push(CoverageGap {
                subject: subject.clone(),
                reason: CoverageGapReason::MissingFinished,
            });
        }
    }
    for (subject, n) in &finished {
        let s = started.get(subject).copied().unwrap_or(0);
        for _ in 0..n.saturating_sub(s) {
            gaps.push(CoverageGap {
                subject: subject.clone(),
                reason: CoverageGapReason::UnmatchedFinished,
            });
        }
    }
    gaps.sort_by(|a, b| a.subject.cmp(&b.subject).then(a.reason.cmp(&b.reason)));

    CoverageReport {
        started: started.values().sum(),
        finished: finished.values().sum(),
        paired,
        gaps,
    }
}

// ── T6: tool estimates pair with actuals ────────────────────────────────

/// One scorable estimate/actual pair (positive on both sides).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EstimatePair {
    pub estimate_us: i64,
    pub actual_us: i64,
}

/// Pair one declared estimate with one measured actual. A missing or
/// non-positive estimate is unknown: `None`, never a zero. A non-positive
/// actual is likewise not scorable (log-ratio undefined). This is the W20
/// calibration-note rule at the tool boundary.
pub fn pair_estimate(estimate_us: Option<i64>, actual_us: Option<i64>) -> Option<EstimatePair> {
    let estimate = estimate_us.filter(|v| *v > 0)?;
    let actual = actual_us.filter(|v| *v > 0)?;
    Some(EstimatePair {
        estimate_us: estimate,
        actual_us: actual,
    })
}

/// The tool calibration fold: `estimate`/`actual` rows paired by subject.
/// Actuals without a usable estimate land in `unmeasured` — counted, never
/// scored as zero.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolCalibration {
    pub pairs: Vec<(Estimate, Actual)>,
    pub unmeasured: Vec<String>,
}

/// Fold `estimate`/`actual` rows into scorable pairs. Rows are joined by
/// `subject` (the tool call id); an actual with no matching estimate is
/// `unmeasured`.
pub fn tool_calibration(events: &[Event]) -> ToolCalibration {
    let mut estimates: BTreeMap<String, Estimate> = BTreeMap::new();
    let mut actuals: Vec<Actual> = Vec::new();
    for event in events {
        match &event.kind {
            EventKind::Estimate(e) => {
                estimates.insert(e.subject.clone(), e.clone());
            }
            EventKind::Actual(a) => actuals.push(a.clone()),
            _ => {}
        }
    }
    let mut out = ToolCalibration::default();
    for actual in actuals {
        match estimates.get(&actual.subject) {
            Some(estimate) => out.pairs.push((estimate.clone(), actual)),
            None => out.unmeasured.push(actual.subject.clone()),
        }
    }
    out
}

/// Scored/unknown/degenerate counts for a tool calibration fold, using W24's
/// integer counting rule.
pub fn tool_counts(cal: &ToolCalibration) -> telos_core::calibration::Counts {
    telos_core::calibration::count(&cal.pairs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::OutcomeEvent;

    fn started(subject: &str) -> Event {
        Event::new(
            0,
            EventKind::Outcome(OutcomeEvent {
                subject: subject.into(),
                phase: OutcomePhase::Started,
                class: None,
                duration_us: None,
            }),
        )
    }

    fn finished(subject: &str) -> Event {
        Event::new(
            1,
            EventKind::Outcome(OutcomeEvent {
                subject: subject.into(),
                phase: OutcomePhase::Finished,
                class: None,
                duration_us: Some(500),
            }),
        )
    }

    #[test]
    fn a_clean_pair_is_one_hundred_percent() {
        let events = vec![started("a"), finished("a"), started("b"), finished("b")];
        let report = coverage(&events);
        assert_eq!(report.coverage(), Some(1.0));
        assert!(report.is_complete());
        assert!(report.gaps.is_empty());
    }

    #[test]
    fn a_dropped_finished_is_a_named_gap_never_silent() {
        let events = vec![started("a"), finished("a"), started("dropped")];
        let report = coverage(&events);
        assert_eq!(report.started, 2);
        assert_eq!(report.finished, 1);
        assert_eq!(report.coverage(), Some(0.5));
        assert_eq!(
            report.gaps,
            vec![CoverageGap {
                subject: "dropped".into(),
                reason: CoverageGapReason::MissingFinished,
            }]
        );
    }

    #[test]
    fn an_empty_log_has_unknown_coverage_not_zero() {
        let report = coverage(&[]);
        assert_eq!(report.coverage(), None);
    }

    #[test]
    fn a_missing_estimate_is_unknown_not_zero() {
        assert_eq!(pair_estimate(None, Some(10)), None);
        assert_eq!(pair_estimate(Some(0), Some(10)), None);
        assert_eq!(pair_estimate(Some(-5), Some(10)), None);
        assert_eq!(pair_estimate(Some(10), None), None);
        assert_eq!(
            pair_estimate(Some(10), Some(25)),
            Some(EstimatePair {
                estimate_us: 10,
                actual_us: 25
            })
        );
    }
}
