//! Bounded process oracle for `domains/evolve`.
//!
//! Rust owns the case table, deadlines, fixed denominator and score. Python is
//! retained only as the language runtime for task solutions. The child process
//! and its descendants are killed as a process group when a case deadline or
//! output bound is reached.

use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[path = "oracle_cases.rs"]
pub mod oracle_cases;
#[path = "oracle_rpc.rs"]
mod oracle_rpc;
// The `mod` path is spelled out because this file is `#[path]`-included whole
// by five integration tests, so a child `mod` must not resolve against the
// including file's directory. `oracle/runner.rs` is the same path either way.
#[path = "oracle/runner.rs"]
mod runner;

use runner::run_case;

// Test-only seam: integration fault-injection tests substitute the evaluator
// script on the current thread to drive evaluator exit timing. Production
// builds never compile this and always run the fixed `oracle_rpc::EVALUATOR`.
#[cfg(test)]
thread_local! {
    pub static TEST_EVALUATOR_SCRIPT: std::cell::RefCell<Option<&'static str>> =
        const { std::cell::RefCell::new(None) };
}

// Test-only seam: substitute a plain process for the sandboxed candidate worker
// so tests can drive the spawned-but-not-ready handshake (host sandbox refusal)
// without a candidate. Production builds never compile this.
#[cfg(test)]
thread_local! {
    pub static TEST_WORKER_COMMAND:
        std::cell::RefCell<Option<(&'static str, &'static [&'static str])>> =
        const { std::cell::RefCell::new(None) };
}

const PYTHON: &str = "python3";

/// Sentinel handed to the evaluator for `Expected::RaisesAnyException`; it can
/// never collide with a Python exception class name.
const ANY_EXCEPTION_ARG: &str = "*";

/// Production budgets. Integration fixtures may construct shorter limits.
#[derive(Clone, Copy, Debug)]
pub struct GradeLimits {
    pub per_check: Duration,
    pub total: Duration,
    pub max_output_bytes: usize,
}

impl GradeLimits {
    pub const fn production() -> Self {
        Self {
            per_check: Duration::from_secs(5),
            total: Duration::from_secs(45),
            max_output_bytes: 64 * 1024,
        }
    }
}

impl Default for GradeLimits {
    fn default() -> Self {
        Self::production()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GradeStatus {
    Complete,
    TotalDeadline,
    /// A trusted-instrument fault. The case results do not measure the
    /// candidate: the instrument could not be run or spoke a broken protocol,
    /// so the whole trial is UNOBSERVED rather than an observed zero. The
    /// per-case `Failed(..)` entries describe the fault; the caller must not
    /// score them as candidate failures.
    GraderFault(CheckFailure),
}

impl GradeStatus {
    /// Canonical `result.json` `oracle_status`. Only `Complete` is a certified
    /// complete grade; a reader classifies any other name as incomplete. A
    /// grader fault carries its cause after a `GraderFault: ` prefix so the
    /// value is both prefix-classifiable and attributable.
    pub fn name(&self) -> String {
        match self {
            Self::Complete => "Complete".into(),
            Self::TotalDeadline => "TotalDeadline".into(),
            Self::GraderFault(failure) => format!("GraderFault: {failure:?}"),
        }
    }

    /// True only for a certified complete grade. Every other status is an
    /// incomplete/unobserved outcome that must not be scored as a candidate
    /// zero.
    pub fn is_complete(&self) -> bool {
        matches!(self, Self::Complete)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CheckResult {
    Passed,
    Failed(CheckFailure),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CheckFailure {
    Timeout,
    NonZeroExit,
    MissingProtocol,
    OutputLimit,
    Spawn(String),
    /// The sandbox spawned but exited before the candidate worker emitted its
    /// first frame, and no candidate `startup_error` frame was observed. This
    /// is host sandbox refusal (infrastructure/instrument), not a candidate
    /// import/syntax failure.
    SandboxRefused,
    /// The case was never executed because the TOTAL grading deadline had
    /// already elapsed. This is not a candidate failure and must not be
    /// certified as an observed zero: the slot is retained for the fixed
    /// denominator but the trial is an incomplete observation.
    Unobserved,
    /// The trusted worker pipeline was LOST: it had already reached its own code
    /// (a bootstrap/readiness frame was observed) and then died, or the channel
    /// to it broke, without the trusted evaluator establishing a candidate
    /// verdict. This is infrastructure loss in the harness's own process path —
    /// never a measurement of the submission — and it carries the retained
    /// per-process evidence needed to attribute it. A `WorkerLost` slot is not a
    /// failed candidate and not an empty one: it is an unattributed observation,
    /// so its trial is reported `GraderFault(..)` and is never certified
    /// `Complete`.
    ///
    /// Boxed so `Result<_, CaseFault>` stays small (clippy `result_large_err`).
    WorkerLost(Box<WorkerLoss>),
}

/// Lifecycle stage at which a worker was observed to be lost. The stage names
/// WHAT the worker had already achieved, so a loss can be attributed to a
/// process and a phase rather than to the candidate. These are the stages the
/// committed relay actually reports before it loses the worker: a sandbox
/// readiness frame (`bootstrapped`) then an import/execute frame (`ready`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    /// No relay frame at all: the host refused before the worker reached its
    /// own code (namespace entry never happened).
    PreBootstrap,
    /// The relay reached its own code but the sandboxed leaf never entered its
    /// namespace.
    Sandbox,
    /// The candidate was imported and its execution was in flight.
    Execute,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Self::PreBootstrap => "pre_bootstrap",
            Self::Sandbox => "sandbox",
            Self::Execute => "execute",
        }
    }
}

/// How a lost process ended. `bwrap` folds a signal into `128+signal`, so a
/// signal-shaped code cannot by itself prove candidate causation; the exit is
/// retained as evidence and the loss stays infrastructure unless the trusted
/// relay's own terminal disposition established otherwise.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProcessEnd {
    Exit(i32),
    Signal(i32),
    Unknown,
}

impl fmt::Display for ProcessEnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exit(code) => write!(f, "exit {code}"),
            Self::Signal(signal) => write!(f, "signal {signal}"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}

/// Retained evidence for one lost worker: which process died, at which
/// lifecycle stage, how it ended, and the bounded stderr that accompanied it.
/// Stderr is diagnostic evidence, not proof of cause.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkerLoss {
    /// `relay` (the trusted framing process) or `evaluator`.
    pub process: &'static str,
    pub stage: Stage,
    /// The path that detected the loss, for example `post_verdict_teardown` or
    /// `post_bootstrap_death`.
    pub path: &'static str,
    pub end: ProcessEnd,
    /// Bounded, retained stderr from the lost process.
    pub stderr: String,
    /// Whether `stderr` was truncated at its bound.
    pub stderr_truncated: bool,
}

impl fmt::Display for WorkerLoss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} lost at stage {} via {} ({}{}): {}",
            self.process,
            self.stage.name(),
            self.path,
            self.end,
            if self.stderr_truncated {
                ", stderr truncated"
            } else {
                ""
            },
            self.stderr.trim()
        )
    }
}

/// Per-case attribution. A candidate fault is an observed property of the
/// submission (wrong answer, crash, import/syntax error, hang). A grader fault
/// is the trusted instrument failing to produce a verdict; it is not a
/// measurement of the candidate.
#[derive(Clone, Debug, Eq, PartialEq)]
enum CaseFault {
    Candidate(CheckFailure),
    Grader(CheckFailure),
}

/// Fixed-denominator result. `passed <= total` for every constructed value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Grade {
    pub passed: u32,
    pub total: u32,
    pub checks: Vec<CheckResult>,
    pub status: GradeStatus,
    /// Slots that produced an actual CANDIDATE verdict (a pass or a candidate
    /// failure). A trusted-instrument fault and a never-executed slot are
    /// attempted/unattempted instrument work, not candidate observations, so
    /// they never count here.
    pub observed: u32,
}

impl Grade {
    pub fn score(&self) -> f64 {
        f64::from(fixed_score_micros(self.passed, self.total).unwrap_or(0)) / 1_000_000.0
    }

    /// Candidate verdicts observed in the fixed denominator. A run whose
    /// trusted grader faults on every case reports zero observed.
    pub fn observed(&self) -> u32 {
        self.observed
    }

    /// Slots with no candidate verdict: trusted-instrument faults and
    /// never-executed (total-deadline) slots. Reported diagnostically; never
    /// certified as candidate zeros.
    pub fn unobserved(&self) -> u32 {
        self.total.saturating_sub(self.observed)
    }

    /// Stable, machine-readable category for each slot, in slot order. A reader
    /// of a receipt classifies a slot without parsing prose: `candidate_pass`,
    /// `candidate_fail`, `worker_lost`, `sandbox_refused` or `unobserved`. Only
    /// the first two are verdicts about the submission; the rest are outcomes of
    /// the harness's own process path and must never be scored as candidate
    /// results.
    ///
    /// The in-tree consumer is `suite_cmd::oracle_diagnostic`, which writes the
    /// receipt into each trial's `result.json` and its category histogram into
    /// the suite's `eval.json`.
    pub fn fault_receipt(&self) -> Vec<&'static str> {
        // A slot left uncategorised would make a receipt silently ambiguous, so
        // the receipt is refused rather than returned with a hole in it. Every
        // `CheckResult` total-ly produces a category, so this is the invariant
        // that a future variant cannot escape.
        debug_assert_eq!(
            self.fault_receipt_unchecked().len(),
            self.total as usize,
            "every slot carries a fault category"
        );
        self.fault_receipt_unchecked()
    }

    fn fault_receipt_unchecked(&self) -> Vec<&'static str> {
        self.checks
            .iter()
            .map(|check| match check {
                CheckResult::Passed => "candidate_pass",
                CheckResult::Failed(failure) => failure.category(),
            })
            .collect()
    }
}

impl CheckFailure {
    /// Category of one slot's outcome. `Candidate`-attributable failures are
    /// observations of the submission; `Spawn`, `SandboxRefused`, `Unobserved`
    /// and `WorkerLost` are the trusted instrument's own faults.
    pub fn category(&self) -> &'static str {
        match self {
            Self::Timeout | Self::NonZeroExit | Self::MissingProtocol | Self::OutputLimit => {
                "candidate_fail"
            }
            Self::WorkerLost(_) => "worker_lost",
            Self::SandboxRefused => "sandbox_refused",
            Self::Spawn(_) | Self::Unobserved => "unobserved",
        }
    }

    /// True when this failure is an observation of the SUBMISSION, so the slot
    /// counts toward `Grade::observed`. Every instrument fault is false.
    pub fn is_candidate_attributable(&self) -> bool {
        self.category() == "candidate_fail"
    }
}

/// Dependency-free integer score core, suitable for real-source extraction.
/// Returns millionths of the fixed-denominator score and refuses invalid counts.
pub const fn fixed_score_micros(passed: u32, total: u32) -> Option<u32> {
    super::decision::fixed_score_micros(passed, total)
}

#[derive(Debug)]
pub enum OracleError {
    UnknownTask(String),
    InvalidPath(PathBuf),
    EmptyLimits,
}

impl fmt::Display for OracleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownTask(task) => write!(f, "unknown evolve task: {task}"),
            Self::InvalidPath(path) => {
                write!(f, "oracle path is not a directory: {}", path.display())
            }
            Self::EmptyLimits => write!(f, "oracle deadlines and output bound must be nonzero"),
        }
    }
}

impl std::error::Error for OracleError {}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Expected {
    True,
    Raises(&'static str),
    /// Any `Exception` subclass raised by the candidate satisfies the case.
    /// This is the frozen grader domain: non-`Exception` aborts (`SystemExit`,
    /// `KeyboardInterrupt`, `GeneratorExit`, custom `BaseException` subclasses),
    /// timeouts, import failures and instrument faults do NOT.
    RaisesAnyException,
}

#[derive(Clone, Debug)]
pub(crate) struct OracleCase {
    expression: String,
    expected: Expected,
}

impl OracleCase {
    /// A case whose expected value came from the TRUSTED REFERENCE, not from
    /// this crate: `call` invokes the candidate and `reference_value` is the
    /// reference's own `repr` of that call's result. The label is never
    /// restated here, so a candidate is graded against the reference's answer.
    /// Used by the Ring 6 (epistemic) randomised slice; the static table uses
    /// the module-private constructors instead.
    #[allow(
        dead_code,
        reason = "Ring 6 slice: reached from tests/oracle_ring6_randomised.rs"
    )]
    pub fn reference_equality(call: &str, reference_value: &str) -> Self {
        Self {
            expression: format!("{call} == {reference_value}"),
            expected: Expected::True,
        }
    }

    /// The graded Python expression.
    #[allow(
        dead_code,
        reason = "Ring 6 slice: reached from tests/oracle_ring6_randomised.rs"
    )]
    pub fn expression(&self) -> &str {
        &self.expression
    }
}

/// Grade a task's solution in `work` against the Rust-owned case table.
///
/// `task_dir` names the task (for example `.../ev09-expr`); no grader Python
/// file is executed. Each case starts a fresh interpreter, imports the
/// candidate inside that process deadline, and contributes exactly one slot
/// to the denominator even when it times out or cannot import.
pub fn grade(task_dir: &Path, work: &Path, limits: GradeLimits) -> Result<Grade, OracleError> {
    let cases = {
        let task = task_name(task_dir)?;
        let cases =
            oracle_cases::cases(task).ok_or_else(|| OracleError::UnknownTask(task.into()))?;
        validate_limits(&limits)?;
        cases
    };
    grade_cases(task_dir, work, limits, cases)
}

/// Grade an EXPLICIT case list for `task_dir`, instead of the public static
/// table. The denominator is `cases.len()`; every other rule (deadlines, the
/// trusted relay, per-case process, attribution) is identical to [`grade`].
///
/// This is the entry point for the Ring 6 (epistemic) slice: a caller draws
/// seeded randomised inputs, labels each one with the TRUSTED REFERENCE's own
/// result, and grades the candidate against those labels. A candidate that
/// memorised the public table cannot transfer, because it never saw the inputs.
pub fn grade_cases(
    task_dir: &Path,
    work: &Path,
    limits: GradeLimits,
    cases: Vec<OracleCase>,
) -> Result<Grade, OracleError> {
    if !task_dir.is_dir() {
        return Err(OracleError::InvalidPath(task_dir.to_path_buf()));
    }
    if !work.is_dir() {
        return Err(OracleError::InvalidPath(work.to_path_buf()));
    }
    validate_limits(&limits)?;
    let task = task_name(task_dir)?;
    let total = u32::try_from(cases.len()).expect("small case list");
    let started = Instant::now();
    let mut checks = Vec::with_capacity(cases.len());
    let mut passed = 0_u32;
    let mut observed = 0_u32;
    let mut grader_fault: Option<CheckFailure> = None;

    for case in cases {
        if started.elapsed() >= limits.total {
            // The TOTAL campaign deadline elapsed before this case ran. The
            // slot keeps its weight in the fixed denominator, but the case was
            // never observed: recording it as a candidate `Timeout` would
            // certify an unexecuted remainder as an observed zero.
            checks.push(CheckResult::Failed(CheckFailure::Unobserved));
            continue;
        }
        let budget = limits
            .per_check
            .min(limits.total.saturating_sub(started.elapsed()));
        let outcome = run_case(work, task, case, budget, limits.max_output_bytes);
        match outcome {
            Ok(()) => {
                passed += 1;
                observed += 1;
                checks.push(CheckResult::Passed);
            }
            Err(CaseFault::Candidate(failure)) => {
                // Only a genuinely candidate-attributable failure is an observed
                // candidate verdict. The taxonomy is enforced HERE, on the real
                // path, rather than only in tests: `run_case` cannot promote an
                // instrument fault into the `Candidate` arm, and if a future
                // fault did land there, this arm refuses to score it.
                debug_assert!(
                    failure.is_candidate_attributable(),
                    "the Candidate arm carries an instrument fault: {failure:?}"
                );
                observed += 1;
                checks.push(CheckResult::Failed(failure));
            }
            Err(CaseFault::Grader(failure)) => {
                // The whole trial is unobserved, but the fixed denominator is
                // still reported: the faulting slot records the instrument
                // failure. The first fault names the trial's cause. A grader
                // fault is NOT a candidate verdict, so it never increments
                // `observed`.
                // Attribution is carried by the ARM, not by the failure code: a
                // trusted-path exit is reported as `Grader(NonZeroExit)` (the
                // evaluator died before evaluating) while a candidate's own
                // nonzero exit is `Candidate(NonZeroExit)`. The code alone never
                // decides attribution, so it is deliberately not asserted here.
                if grader_fault.is_none() {
                    grader_fault = Some(failure.clone());
                }
                checks.push(CheckResult::Failed(failure));
            }
        }
    }

    let status = if let Some(failure) = grader_fault {
        GradeStatus::GraderFault(failure)
    } else if started.elapsed() >= limits.total {
        GradeStatus::TotalDeadline
    } else {
        GradeStatus::Complete
    };
    debug_assert_eq!(checks.len(), total as usize);
    debug_assert!(observed <= total);
    Ok(Grade {
        passed,
        total,
        checks,
        status,
        observed,
    })
}

fn validate_limits(limits: &GradeLimits) -> Result<(), OracleError> {
    if limits.per_check.is_zero() || limits.total.is_zero() || limits.max_output_bytes == 0 {
        return Err(OracleError::EmptyLimits);
    }
    Ok(())
}

fn task_name(task_dir: &Path) -> Result<&str, OracleError> {
    task_dir
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| OracleError::UnknownTask(task_dir.display().to_string()))
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Compile-time fixtures: the oracle selects cases only by the task
    // directory's file name, so tests build throwaway task dirs and need no
    // repository layout at run time.
    const EV08_REFERENCE: &str =
        include_str!("../../../../../domains/evolve/reference/ev08-rolling-mean.py");
    const EV11_REFERENCE: &str = include_str!("../../../../../domains/evolve/reference/ev11-tally.py");
    const EV13_PRICING: &str =
        include_str!("../../../../../domains/evolve/reference/ev13-repair/solution/pricing.py");
    const EV13_CART: &str =
        include_str!("../../../../../domains/evolve/reference/ev13-repair/solution/cart.py");
    const EV13_STOCK: &str =
        include_str!("../../../../../domains/evolve/reference/ev13-repair/solution/stock.py");

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    fn scratch(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "intent-oracle-unit-{label}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn task_dir(task: &str) -> PathBuf {
        let directory = scratch("tasks").join(task);
        fs::create_dir_all(&directory).unwrap();
        directory
    }

    fn grade_source(task: &str, source: &str) -> Grade {
        let work = scratch("work");
        fs::write(work.join("solution.py"), source).unwrap();
        let result = grade(&task_dir(task), &work, GradeLimits::production()).unwrap();
        let _ = fs::remove_dir_all(&work);
        result
    }

    /// The ruling's acceptance test: a post-bootstrap leaf death is a HARNESS
    /// fault, never a candidate verdict. Injects a worker that emits the
    /// relay's readiness frame and then dies with a diagnostic, and asserts the
    /// retained worker-loss outcome instead of a `Candidate(NonZeroExit)`.
    #[test]
    fn post_bootstrap_leaf_death_is_not_a_candidate_verdict() {
        // Spawns, emits `{"type":"bootstrapped"}` (the worker's own readiness
        // frame), writes a diagnostic to stderr, then exits 7. It produces NO
        // grade, so the trusted evaluator cannot have certified a verdict: this
        // is infrastructure loss in the harness's process path.
        TEST_WORKER_COMMAND.with(|slot| {
            *slot.borrow_mut() = Some((
                "sh",
                &[
                    "-c",
                    "printf '{\"type\":\"bootstrapped\"}\\n'; \
                     printf 'leaf died after bootstrap\\n' >&2; exit 7",
                ],
            ))
        });
        let work = scratch("work-empty");
        let result = grade(&task_dir("ev01-bounds"), &work, GradeLimits::production());
        TEST_WORKER_COMMAND.with(|slot| *slot.borrow_mut() = None);
        let result = result.unwrap();

        // NOT a candidate verdict: the status is a grader fault, and every slot
        // is categorised `worker_lost`, never `candidate_fail`.
        assert!(
            matches!(
                &result.status,
                GradeStatus::GraderFault(CheckFailure::WorkerLost(_))
            ),
            "a post-bootstrap leaf death must be retained worker loss, got {:?}",
            result.status
        );
        assert!(
            !result.status.is_complete(),
            "a trial with worker loss must not be certified complete"
        );
        assert_ne!(result.status.name(), "Complete");
        assert_eq!(
            result.observed(),
            0,
            "no candidate verdict is observed for a lost worker"
        );
        assert_eq!(result.unobserved(), result.total);
        for category in result.fault_receipt() {
            assert_eq!(
                category, "worker_lost",
                "a lost worker is never categorised as a candidate fault"
            );
        }

        // Retained evidence: which process died, at which stage, how it ended,
        // and its bounded stderr.
        let GradeStatus::GraderFault(CheckFailure::WorkerLost(loss)) = &result.status else {
            panic!("expected retained worker loss, got {:?}", result.status)
        };
        assert_eq!(loss.process, "relay");
        assert!(
            matches!(loss.stage, Stage::Sandbox | Stage::Execute),
            "a post-bootstrap death is attributed to a lifecycle stage, got {}",
            loss.stage.name()
        );
        assert_eq!(
            loss.end,
            ProcessEnd::Exit(7),
            "the worker's own exit code is retained as evidence"
        );
        assert!(
            loss.stderr.contains("leaf died after bootstrap"),
            "the lost worker's diagnostic stderr is retained: {}",
            loss.stderr
        );
    }

    #[test]
    fn all_thirteen_denominators_match_the_former_graders() {
        let expected = [12, 14, 10, 15, 10, 6, 9, 8, 15, 16, 22, 9, 21];
        let tasks = [
            "ev01-bounds",
            "ev02-merge-intervals",
            "ev03-semver",
            "ev04-duration",
            "ev05-csv",
            "ev06-dedupe-last",
            "ev07-topo",
            "ev08-rolling-mean",
            "ev09-expr",
            "ev10-varint",
            "ev11-tally",
            "ev12-perf",
            "ev13-repair",
        ];
        for (task, count) in tasks.into_iter().zip(expected) {
            assert_eq!(oracle_cases::cases(task).unwrap().len(), count, "{task}");
        }
        assert_eq!(expected.iter().sum::<usize>(), 167);
    }

    #[test]
    fn integer_score_primitive_keeps_fixed_denominator() {
        assert_eq!(fixed_score_micros(3, 5), Some(600_000));
        assert_eq!(fixed_score_micros(3, 0), None);
        assert_eq!(fixed_score_micros(6, 5), None);
        let grade = Grade {
            passed: 3,
            total: 5,
            checks: vec![CheckResult::Passed; 3],
            status: GradeStatus::Complete,
            observed: 3,
        };
        assert_eq!(grade.score(), 0.6);
    }

    #[test]
    fn incomplete_statuses_are_named_and_never_certified_complete() {
        let grade = Grade {
            passed: 3,
            total: 5,
            checks: vec![
                CheckResult::Passed,
                CheckResult::Passed,
                CheckResult::Passed,
                CheckResult::Failed(CheckFailure::Unobserved),
                CheckResult::Failed(CheckFailure::Unobserved),
            ],
            status: GradeStatus::TotalDeadline,
            observed: 3,
        };
        assert_eq!(grade.status.name(), "TotalDeadline");
        assert!(!grade.status.is_complete());
        assert_eq!(grade.observed(), 3, "skipped slots are not observed");
        assert_eq!(grade.unobserved(), 2);

        // A grader fault is an attempted instrument call with no candidate
        // verdict: it contributes to `unobserved`, never to `observed`.
        let faulted = Grade {
            passed: 0,
            total: 2,
            checks: vec![
                CheckResult::Failed(CheckFailure::SandboxRefused),
                CheckResult::Failed(CheckFailure::SandboxRefused),
            ],
            status: GradeStatus::GraderFault(CheckFailure::SandboxRefused),
            observed: 0,
        };
        assert_eq!(faulted.observed(), 0);
        assert_eq!(faulted.unobserved(), 2);

        let fault = GradeStatus::GraderFault(CheckFailure::NonZeroExit);
        assert!(
            fault.name().starts_with("GraderFault"),
            "a grader fault is prefix-classifiable: {}",
            fault.name()
        );
        assert!(!fault.is_complete());
        assert_eq!(GradeStatus::Complete.name(), "Complete");
        assert!(GradeStatus::Complete.is_complete());
    }

    #[test]
    fn named_case_accepts_a_subclass_and_a_plain_class_but_rejects_an_unrelated_class() {
        let subclass = format!(
            "class InputError(ValueError):\n    pass\n{}",
            EV08_REFERENCE.replace("raise ValueError", "raise InputError")
        );
        let inherited = grade_source("ev08-rolling-mean", &subclass);
        assert_eq!(
            inherited.passed, 8,
            "a ValueError subclass must satisfy the named case: {inherited:?}"
        );

        let plain = grade_source("ev08-rolling-mean", EV08_REFERENCE);
        assert_eq!(
            plain.passed, 8,
            "a plain ValueError must still satisfy the named case: {plain:?}"
        );

        let unrelated = EV08_REFERENCE.replace("raise ValueError", "raise KeyError");
        let rejected = grade_source("ev08-rolling-mean", &unrelated);
        assert_eq!(
            rejected.passed, 7,
            "an unrelated exception class must not satisfy the named case: {rejected:?}"
        );
        assert_eq!(
            rejected.checks[7],
            CheckResult::Failed(CheckFailure::NonZeroExit)
        );
    }

    #[test]
    fn a_shadow_class_reusing_a_builtin_name_is_not_the_named_contract() {
        // A candidate class that merely reuses the `ValueError` name is not the
        // builtin class: the RPC must carry object identity, not a leaf name.
        let shadow = format!("class ValueError(Exception):\n    pass\n{EV08_REFERENCE}");
        let result = grade_source("ev08-rolling-mean", &shadow);
        assert_eq!(
            result.passed, 7,
            "a shadow class named ValueError must fail the typed requirement: {result:?}"
        );
        assert_eq!(
            result.checks[7],
            CheckResult::Failed(CheckFailure::NonZeroExit)
        );

        // The genuine builtin subclass still satisfies the same named case.
        let genuine = format!(
            "class InputError(ValueError):\n    pass\n{}",
            EV08_REFERENCE.replace("raise ValueError", "raise InputError")
        );
        assert_eq!(
            grade_source("ev08-rolling-mean", &genuine).passed,
            8,
            "a genuine ValueError subclass must satisfy the named case"
        );
    }

    #[test]
    fn a_builtin_value_error_subclass_with_constructor_arguments_is_accepted() {
        // `UnicodeDecodeError` IS a builtin ValueError subclass, but it cannot be
        // constructed with no arguments. Matching must read the carried
        // canonical ancestry rather than instantiate the candidate's class.
        let reference = EV08_REFERENCE.replace(
            "raise ValueError(\"window must be >= 1\")",
            "raise UnicodeDecodeError('utf-8', bytes([255]), 0, 1, 'invalid window')",
        );
        let result = grade_source("ev08-rolling-mean", &reference);
        assert_eq!(
            result.passed, 8,
            "a genuine ValueError subclass must satisfy the named case without zero-arg construction: {result:?}"
        );
    }

    #[test]
    fn broad_case_accepts_constructor_argument_exception_domains() {
        // Unicode exceptions and ExceptionGroup require constructor arguments;
        // the broad frozen domain still follows `isinstance`.
        let unicode = format!(
            "{EV11_REFERENCE}\ndef parse(text):\n    raise UnicodeDecodeError('utf-8', bytes([255]), 0, 1, 'boom')\n"
        );
        assert_eq!(
            grade_source("ev11-tally", &unicode).passed,
            13,
            "UnicodeDecodeError is an Exception subclass and must satisfy the broad case"
        );
        let group = format!(
            "{EV11_REFERENCE}\ndef parse(text):\n    raise ExceptionGroup('boom', [ValueError('v')])\n"
        );
        assert_eq!(
            grade_source("ev11-tally", &group).passed,
            13,
            "ExceptionGroup is an Exception subclass and must satisfy the broad case"
        );
        let base_group = format!(
            "{EV11_REFERENCE}\ndef parse(text):\n    raise BaseExceptionGroup('boom', [KeyboardInterrupt()])\n"
        );
        assert_eq!(
            grade_source("ev11-tally", &base_group).passed,
            10,
            "BaseExceptionGroup is not an Exception subclass and must be refused"
        );
    }

    #[test]
    fn multiple_builtin_ancestors_satisfy_each_named_case() {
        // `class Both(ValueError, KeyError)` is an `isinstance` match for both
        // named requirements; a nearest-builtin-only reconstruction would lose
        // one of them. ev13 owns both a ValueError and a KeyError case.
        let work = scratch("ev13-both");
        let solution = work.join("solution");
        fs::create_dir_all(&solution).unwrap();
        fs::write(solution.join("__init__.py"), "").unwrap();
        fs::write(
            solution.join("common.py"),
            "class Both(ValueError, KeyError):\n    pass\n",
        )
        .unwrap();
        let import_line = "from .common import Both\n";
        fs::write(
            solution.join("pricing.py"),
            format!(
                "{import_line}{}",
                EV13_PRICING.replace("raise ValueError", "raise Both")
            ),
        )
        .unwrap();
        fs::write(
            solution.join("stock.py"),
            format!(
                "{import_line}{}",
                EV13_STOCK.replace("raise ValueError", "raise Both")
            ),
        )
        .unwrap();
        fs::write(
            solution.join("cart.py"),
            format!(
                "{import_line}{}",
                EV13_CART
                    .replace("raise ValueError", "raise Both")
                    .replace(
                        "    def remove(self, sku, quantity=1):\n        price, current = self._items[sku]",
                        "    def remove(self, sku, quantity=1):\n        if sku not in self._items:\n            raise Both('missing')\n        price, current = self._items[sku]",
                    )
            ),
        )
        .unwrap();
        let result = grade(&task_dir("ev13-repair"), &work, GradeLimits::production()).unwrap();
        let _ = fs::remove_dir_all(&work);
        assert_eq!(
            result.passed, 21,
            "a class with ValueError and KeyError ancestors must satisfy both named cases: {result:?}"
        );
    }

    #[test]
    fn shadow_system_exit_is_an_exception_and_a_custom_base_exception_is_refused() {
        // A shadow `SystemExit(Exception)` is a genuine Exception subclass even
        // though it reuses a non-Exception builtin name; the broad case accepts
        // it. A custom `Abort(BaseException)` is outside the frozen domain.
        let shadow =
            format!("class SystemExit(Exception):\n    pass\n{EV11_REFERENCE}\ndef parse(text):\n    raise SystemExit('boom')\n");
        assert_eq!(
            grade_source("ev11-tally", &shadow).passed,
            13,
            "a shadow SystemExit that IS an Exception subclass must satisfy the broad case"
        );
        let abort =
            format!("class Abort(BaseException):\n    pass\n{EV11_REFERENCE}\ndef parse(text):\n    raise Abort('boom')\n");
        assert_eq!(
            grade_source("ev11-tally", &abort).passed,
            10,
            "a BaseException-only subclass must be refused by the broad case"
        );
    }

    #[test]
    fn broad_case_follows_the_frozen_exception_domain() {
        // Accepted: any genuine candidate-raised Exception subclass, including
        // a custom subclass and the frozen grader's `_raises` domain.
        for class in ["ValueError", "KeyError", "TypeError", "NotImplementedError"] {
            let source = format!("{EV11_REFERENCE}\ndef parse(text):\n    raise {class}('boom')\n");
            let result = grade_source("ev11-tally", &source);
            assert_eq!(
                result.passed, 13,
                "{class} is an Exception subclass and must satisfy the broad case: {result:?}"
            );
        }
        let custom = format!(
            "class Boom(Exception):\n    pass\n{}\ndef parse(text):\n    raise Boom('boom')\n",
            EV11_REFERENCE
        );
        assert_eq!(
            grade_source("ev11-tally", &custom).passed,
            13,
            "a custom Exception subclass must satisfy the broad case"
        );

        // Refused: non-Exception aborts and a candidate that never raises.
        for class in ["SystemExit", "KeyboardInterrupt"] {
            let source = format!("{EV11_REFERENCE}\ndef parse(text):\n    raise {class}('boom')\n");
            let result = grade_source("ev11-tally", &source);
            assert_eq!(
                result.passed, 10,
                "{class} is not an Exception subclass and must not satisfy the broad case: {result:?}"
            );
        }
        let abort = format!(
            "class Abort(BaseException):\n    pass\n{}\ndef parse(text):\n    raise Abort('boom')\n",
            EV11_REFERENCE
        );
        assert_eq!(
            grade_source("ev11-tally", &abort).passed,
            10,
            "a BaseException-only subclass must not satisfy the broad case"
        );
        let never = format!("{EV11_REFERENCE}\ndef parse(text):\n    return None\n");
        assert_eq!(
            grade_source("ev11-tally", &never).passed,
            10,
            "a candidate that never raises must not satisfy the broad case"
        );
    }
}
