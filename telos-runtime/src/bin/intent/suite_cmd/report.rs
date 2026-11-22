//! Oracle outcome reporting for one suite trial: the per-slot fault receipt,
//! the trial-level fault class, and the census counters the suite run tallies
//! from those two.
//!
//! `oracle_diagnostic` is the only writer of `oracle_fault_receipt` and the only
//! partitioner of the fixed denominator into candidate-verdict slots and
//! harness-fault slots, so a trial's `result.json` and the run-level tally in
//! `eval.json` come from one classification rather than two.

use crate::evaluation::oracle;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// `grading_status` label for an incomplete oracle outcome: the campaign total
/// deadline is a truncated observation, distinct from a trusted-instrument
/// fault.
pub(super) fn grading_label(status: &oracle::GradeStatus) -> &'static str {
    match status {
        oracle::GradeStatus::TotalDeadline => "total_deadline",
        _ => "grader_fault",
    }
}

/// The one trial-level class with no per-slot receipt: `oracle::grade` refused
/// before a single slot ran (unknown task, a path that is not a directory, or
/// empty limits). Each is a host configuration fault of the instrument.
pub(super) const GRADER_ERROR: &str = "grader_error";

/// Trial-level class of an oracle outcome. `candidate_verdict` ONLY for a
/// certified complete grade; every other value names an outcome of the harness's
/// own process path, which is not a measurement of the submission.
fn fault_class(status: &oracle::GradeStatus) -> &'static str {
    match status {
        oracle::GradeStatus::Complete => "candidate_verdict",
        oracle::GradeStatus::TotalDeadline => "total_deadline",
        oracle::GradeStatus::GraderFault(failure) => failure.category(),
    }
}

/// True when a recorded `oracle_fault_class` names an outcome of the harness's
/// own process path rather than a verdict about the submission. `GRADER_ERROR`
/// is included: it is a harness fault that reached no slot, so a slot count
/// alone would read it as a run with no faults.
pub(super) fn is_fault_class(class: &str) -> bool {
    class != "candidate_verdict"
}

/// Per-slot fault classification for one grade, written into the trial's
/// `result.json`.
///
/// `oracle_fault_receipt` names every slot's outcome in slot order without a
/// prose parse (`candidate_pass`, `candidate_fail`, `worker_lost`,
/// `sandbox_refused`, `unobserved`), and `oracle_verdict_slots` /
/// `oracle_harness_fault_slots` partition the fixed denominator so a reader
/// cannot mistake an instrument fault for a candidate result. The partition is
/// derived from `Grade::fault_receipt` here and nowhere else, so the writer and
/// the suite-level census cannot disagree.
pub(super) fn oracle_diagnostic(grade: &oracle::Grade) -> Value {
    let receipt = grade.fault_receipt();
    let verdict_slots = receipt
        .iter()
        .filter(|category| matches!(**category, "candidate_pass" | "candidate_fail"))
        .count() as u32;
    json!({
        "oracle_passed": grade.passed,
        "oracle_total": grade.total,
        "oracle_observed": grade.observed(),
        "oracle_unobserved": grade.unobserved(),
        "oracle_status": grade.status.name(),
        "oracle_fault_class": fault_class(&grade.status),
        "oracle_fault_receipt": receipt,
        "oracle_verdict_slots": verdict_slots,
        "oracle_harness_fault_slots": grade.total.saturating_sub(verdict_slots),
    })
}

/// Mutable counter for one category in a slot histogram. The run-wide census
/// tallies exactly the strings `oracle_diagnostic` wrote, so it introduces no
/// second classifier.
pub(super) fn entry_counter<'a>(map: &'a mut BTreeMap<String, u32>, category: &str) -> &'a mut u32 {
    map.entry(category.to_owned()).or_default()
}

/// Human-readable cause for an incomplete oracle outcome.
pub(super) fn oracle_error_text(status: &oracle::GradeStatus) -> String {
    match status {
        oracle::GradeStatus::TotalDeadline => {
            "grading total deadline reached before every case ran; partial observation only".into()
        }
        oracle::GradeStatus::GraderFault(failure) => format!("trusted grader fault: {failure:?}"),
        oracle::GradeStatus::Complete => "complete".into(),
    }
}

#[cfg(test)]
mod fault_receipt_tests {
    use super::*;
    use crate::evaluation::oracle::{CheckFailure, CheckResult, ProcessEnd, Stage, WorkerLoss};

    fn lost(process: &'static str, end: ProcessEnd) -> CheckFailure {
        CheckFailure::WorkerLost(Box::new(WorkerLoss {
            process,
            stage: Stage::Execute,
            path: "post_bootstrap_death",
            end,
            stderr: "leaf died after bootstrap".into(),
            stderr_truncated: false,
        }))
    }

    /// A relay lost after its own readiness frame: every slot is instrument
    /// loss and the trial is `GraderFault(WorkerLost(..))`.
    fn lost_grade() -> oracle::Grade {
        oracle::Grade {
            passed: 0,
            total: 3,
            checks: vec![
                CheckResult::Failed(lost("relay", ProcessEnd::Exit(7))),
                CheckResult::Failed(lost("relay", ProcessEnd::Signal(9))),
                CheckResult::Failed(lost("evaluator", ProcessEnd::Exit(1))),
            ],
            status: oracle::GradeStatus::GraderFault(lost("relay", ProcessEnd::Exit(7))),
            observed: 0,
        }
    }

    /// A mixed trial: two slots produced a candidate verdict, one slot is
    /// harness loss. This is the case where a single scalar cannot carry the
    /// distinction, so the per-slot receipt must.
    fn mixed_grade() -> oracle::Grade {
        oracle::Grade {
            passed: 1,
            total: 3,
            checks: vec![
                CheckResult::Passed,
                CheckResult::Failed(CheckFailure::Timeout),
                CheckResult::Failed(lost("relay", ProcessEnd::Exit(7))),
            ],
            status: oracle::GradeStatus::GraderFault(lost("relay", ProcessEnd::Exit(7))),
            observed: 2,
        }
    }

    #[test]
    fn a_worker_lost_trial_is_reported_as_a_harness_fault_not_a_candidate_verdict() {
        let diagnostic = oracle_diagnostic(&lost_grade());
        assert_eq!(
            diagnostic["oracle_fault_class"], "worker_lost",
            "a lost worker must not be classed as a candidate verdict: {diagnostic}"
        );
        assert_ne!(
            diagnostic["oracle_fault_class"], "candidate_verdict",
            "a grader fault must never claim the candidate-verdict class: {diagnostic}"
        );
        assert_eq!(diagnostic["oracle_verdict_slots"], 0, "{diagnostic}");
        assert_eq!(diagnostic["oracle_harness_fault_slots"], 3, "{diagnostic}");
        let receipt = diagnostic["oracle_fault_receipt"]
            .as_array()
            .expect("the per-slot receipt is an array");
        assert_eq!(receipt.len(), 3, "{diagnostic}");
        for slot in receipt {
            assert_eq!(
                slot, "worker_lost",
                "a lost worker is never reported as a candidate result: {diagnostic}"
            );
            assert_ne!(
                slot, "candidate_fail",
                "a harness fault reported as a candidate failure is the defect this receipt removes: {diagnostic}"
            );
        }
    }

    #[test]
    fn the_per_slot_receipt_separates_candidate_verdicts_from_harness_loss_positionally() {
        let diagnostic = oracle_diagnostic(&mixed_grade());
        assert_eq!(
            diagnostic["oracle_fault_class"], "worker_lost",
            "{diagnostic}"
        );
        assert_eq!(diagnostic["oracle_verdict_slots"], 2, "{diagnostic}");
        assert_eq!(diagnostic["oracle_harness_fault_slots"], 1, "{diagnostic}");
        assert_eq!(
            diagnostic["oracle_fault_receipt"],
            json!(["candidate_pass", "candidate_fail", "worker_lost"]),
            "each slot keeps its own category in slot order: {diagnostic}"
        );
    }

    #[test]
    fn a_complete_grade_is_the_only_source_of_the_candidate_verdict_class() {
        let complete = oracle::Grade {
            passed: 1,
            total: 2,
            checks: vec![
                CheckResult::Passed,
                CheckResult::Failed(CheckFailure::Timeout),
            ],
            status: oracle::GradeStatus::Complete,
            observed: 2,
        };
        let diagnostic = oracle_diagnostic(&complete);
        assert_eq!(
            diagnostic["oracle_fault_class"], "candidate_verdict",
            "{diagnostic}"
        );
        assert_eq!(diagnostic["oracle_verdict_slots"], 2, "{diagnostic}");
        assert_eq!(diagnostic["oracle_harness_fault_slots"], 0, "{diagnostic}");
    }

    #[test]
    fn a_sandbox_refusal_is_reported_under_its_own_class_not_a_candidate_verdict() {
        let refused = oracle::Grade {
            passed: 0,
            total: 2,
            checks: vec![
                CheckResult::Failed(CheckFailure::SandboxRefused),
                CheckResult::Failed(CheckFailure::SandboxRefused),
            ],
            status: oracle::GradeStatus::GraderFault(CheckFailure::SandboxRefused),
            observed: 0,
        };
        let diagnostic = oracle_diagnostic(&refused);
        assert_eq!(
            diagnostic["oracle_fault_class"], "sandbox_refused",
            "host sandbox refusal is instrument loss, not a candidate result: {diagnostic}"
        );
        assert_eq!(diagnostic["oracle_harness_fault_slots"], 2, "{diagnostic}");
    }

    #[test]
    fn every_class_but_the_candidate_verdict_counts_as_a_harness_fault_trial() {
        // The trial-level census drives `eval.json`'s fault count. A `grader_error`
        // reached no slot, so a slot count alone would read a run of grader
        // faults as a run with none.
        for class in [
            GRADER_ERROR,
            "worker_lost",
            "sandbox_refused",
            "total_deadline",
            "unobserved",
        ] {
            assert!(
                is_fault_class(class),
                "{class} names an instrument outcome, not a candidate verdict"
            );
        }
        assert!(
            !is_fault_class("candidate_verdict"),
            "only a certified complete grade is a candidate verdict"
        );
    }

    #[test]
    fn a_truncated_observation_is_not_certified_a_candidate_verdict() {
        let truncated = oracle::Grade {
            passed: 2,
            total: 5,
            checks: vec![
                CheckResult::Passed,
                CheckResult::Passed,
                CheckResult::Failed(CheckFailure::Unobserved),
                CheckResult::Failed(CheckFailure::Unobserved),
                CheckResult::Failed(CheckFailure::Unobserved),
            ],
            status: oracle::GradeStatus::TotalDeadline,
            observed: 2,
        };
        let diagnostic = oracle_diagnostic(&truncated);
        assert_eq!(
            diagnostic["oracle_fault_class"], "total_deadline",
            "{diagnostic}"
        );
        assert_eq!(diagnostic["oracle_verdict_slots"], 2, "{diagnostic}");
        assert_eq!(diagnostic["oracle_harness_fault_slots"], 3, "{diagnostic}");
    }
}
