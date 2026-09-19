//! `DefinitionOfDone`, `Check`, `ClaimState`, `VerificationMethod` -- the
//! normative shape is claim-verification-loop.md, not the design-pass
//! sketch that kicked off this crate. Corrected against
//! `docs/claim-verification-loop-v2` (the awesome-rsi-informed revision of
//! the spec, produced after this crate's first pass): every claim record
//! now carries a claim boundary, an evaluator version, and an optional
//! pointer to the prior record for the same claim ("experience"). Several
//! places deliberately deviate from the original design-pass sketch, all to
//! make an invariant the spec states in prose into something the type
//! system actually enforces:
//!
//! - `DefinitionOfDone.checks` is private, not `pub`. §1's own goal is "zero
//!   tasks marked Done on a self-report alone... zero Done-without-a-Check
//!   records." A `pub` field lets any caller truncate it back to `vec![]`
//!   after construction, which would silently defeat `DefinitionOfDone::new`'s
//!   fallible rejection of an empty list. `checks_mut` returns `&mut [Check]`
//!   (a fixed-length slice, not `&mut Vec<Check>`), so the length invariant
//!   established at construction survives for the value's whole lifetime.
//! - `Check.state` is private, not `pub`. §2's "evaluator isolation": "the
//!   claimant MUST NOT be able to alter the evaluator... or re-run the
//!   evaluator against inputs it chooses." A `pub state: ClaimState` field
//!   is trivially inside every caller's trust boundary -- `check.state =
//!   ClaimState::Proved` would be exactly the self-certification the spec
//!   bans. `Check::apply_verification`/`set_anchored` are the only paths to
//!   Proved/Anchored, and `apply_verification` always calls
//!   `evaluator::verify_check` against the `Check`'s own declared
//!   `VerificationMethod` -- never a caller-supplied boolean. `Next` is
//!   exempted (see `set_next_step`): §3's own table says Next's evidence is
//!   "the named step. Nothing else" -- it is a planning annotation, not an
//!   evaluator verdict, so it carries no self-report risk.
//! - Once a `Check` reaches Proved or Anchored, `apply_verification`/
//!   `set_anchored` refuse to run again (`CheckError::AlreadyEvaluated`).
//!   This is v2 §4 step 7's "no retroactive re-grading" rule, enforced
//!   structurally rather than left to caller discipline: a `Check` value is
//!   evaluated once, under one evaluator version, permanently. Retrying a
//!   Refuted (or still-Open) claim means constructing a *new* `Check` and
//!   chaining it to the old one via `with_experience` -- which is also
//!   exactly what makes v2 §4 step 5's "experience" pointer mechanically
//!   real: `anti_loop_violated` counts consecutive Refuted links in that
//!   chain rather than trusting a claimant's own memory of its past
//!   failures (v2 §4 step 5's own stated reason for requiring the pointer).

use crate::evaluator::verify_check;
use serde::de::Error as DeError;
use serde::{Deserialize, Deserializer, Serialize};

/// v2's own evaluator-version-pinning rule (§4 step 7, "Red Queen Gödel
/// Machine... controlled utility evolution"): a claim record MUST keep the
/// evaluator version it was checked under, and MUST NOT be silently
/// re-graded under a newer one. `telos-core`'s own crate version stands in
/// for "the evaluator's version" -- it changes exactly when
/// `evaluator::verify_check`'s logic does.
pub const EVALUATOR_VERSION: &str = env!("CARGO_PKG_VERSION");

/// claim-verification-loop.md §3 -- exactly these five states, no sixth.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ClaimState {
    /// "A machine-checked proof exists and re-runs green, independent of
    /// the claimant." For `VerificationMethod::Command`/`ArtifactExists`,
    /// the proof artifact's own location (§3's "Evidence required" column)
    /// is the `Check`'s own `verification` field -- the command string or
    /// the path -- so it is not duplicated here.
    Proved,
    /// "A benchmark exists, on held-out data, against a named baseline...".
    /// The three columns song's rule REG-1 (and this spec's §2) require.
    Anchored {
        quality: String,
        speed: String,
        baseline: String,
    },
    /// "The claim is not yet evidenced. One specific, named next step
    /// exists to evidence it." §3: "MUST NOT be treated as done."
    Next { step: String },
    /// "The claim is not yet evidenced and no specific next step has been
    /// named." The state every `Check` MUST start in (§4 step 1's implicit
    /// starting point, before classification/evidence-selection has run).
    #[default]
    Open,
    /// "An attempt to evidence the claim produced a located boundary
    /// showing the claim is false, or the claim regressed a held-out check
    /// that previously passed." `module`/`line`/`reason` are the "located
    /// boundary" §2 defines: "the exact module, the exact line, and the
    /// exact reason."
    Refuted {
        module: String,
        line: u32,
        reason: String,
    },
}

/// claim-verification-loop.md §4 step 2: "The claim MUST be evidenced by
/// exactly one of: a proof, a benchmark, or an explicit admission that
/// neither exists yet." For telos-core's first real implementation these
/// map onto: a re-runnable command (closest thing this crate has to a
/// machine-checked proof of a structural claim), a filesystem check for an
/// artifact, or an external system this crate genuinely cannot evaluate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VerificationMethod {
    Command {
        cmd: String,
        expect_exit: i32,
    },
    ArtifactExists {
        path: String,
    },
    /// §4 step 3: "If no such evaluator is available for this claim, the
    /// claim MUST be recorded Open, not Proved or Anchored, regardless of
    /// how confident the claimant is." `evaluator::verify_check` always
    /// returns `Open` for this variant -- see that module's doc comment for
    /// why this crate does not, and honestly cannot yet, auto-resolve it.
    ExternalQuery {
        description: String,
    },
}

/// v2 §4 step 7: a `Check` that already reached Proved or Anchored MUST NOT
/// be silently re-graded. Retrying means constructing a new `Check` chained
/// via `with_experience`, not mutating this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckError {
    AlreadyEvaluated,
}

impl std::fmt::Display for CheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CheckError::AlreadyEvaluated => write!(
                f,
                "this Check already reached Proved or Anchored -- claim-verification-loop.md v2 §4 step 7 bans re-grading it; construct a new Check chained via with_experience instead"
            ),
        }
    }
}

impl std::error::Error for CheckError {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Check {
    pub statement: String,
    pub verification: VerificationMethod,
    #[serde(default)]
    state: ClaimState,
    /// §2 "claim boundary": what this Check's evidence supports, and what it
    /// does not. `None` until the Check reaches Proved or Anchored; §2 MUST
    /// on those two states is enforced by `apply_verification`/`set_anchored`
    /// always setting this in the same step that sets `state`, never apart.
    #[serde(default)]
    boundary: Option<String>,
    /// v2 §4 step 5 "experience": a pointer (the prior Check's persisted
    /// record id, once a caller has one -- see `persist.rs`) to the most
    /// recent prior attempt at this same claim, if any. Read by
    /// `anti_loop_violated`.
    #[serde(default)]
    experience: Option<String>,
    /// v2 §4 step 7: the evaluator version (`EVALUATOR_VERSION`) that
    /// produced this Check's `state`, pinned at evaluation time and never
    /// rewritten.
    #[serde(default)]
    evaluated_by_version: Option<String>,
}

impl Check {
    /// §4 step 1 (implicit) / §3: every `Check`'s `ClaimState` MUST start
    /// as `Open` -- there is no constructor argument for an initial state.
    pub fn new(statement: impl Into<String>, verification: VerificationMethod) -> Self {
        Self {
            statement: statement.into(),
            verification,
            state: ClaimState::Open,
            boundary: None,
            experience: None,
            evaluated_by_version: None,
        }
    }

    /// Chain this Check to the prior attempt's persisted record id. v2 §4
    /// step 5: without this, the anti-loop rule (§5) has no mechanical way
    /// to count three prior Refuted attempts on the same claim.
    pub fn with_experience(mut self, prior_record_id: impl Into<String>) -> Self {
        self.experience = Some(prior_record_id.into());
        self
    }

    pub fn state(&self) -> &ClaimState {
        &self.state
    }

    pub fn boundary(&self) -> Option<&str> {
        self.boundary.as_deref()
    }

    pub fn experience(&self) -> Option<&str> {
        self.experience.as_deref()
    }

    pub fn evaluated_by_version(&self) -> Option<&str> {
        self.evaluated_by_version.as_deref()
    }

    pub fn is_done_eligible(&self) -> bool {
        matches!(self.state, ClaimState::Proved | ClaimState::Anchored { .. })
    }

    /// The only path to Proved/Refuted (Anchored needs real quality/speed/
    /// baseline numbers no evaluator here can measure yet -- see
    /// `set_anchored`). Runs `verify_check` against this `Check`'s own
    /// `verification` and records exactly what it returned -- see the
    /// module doc comment. Refuses to run again once already Proved or
    /// Anchored (`CheckError::AlreadyEvaluated`); Open/Next/Refuted may all
    /// still be (re-)evaluated, since only Proved/Anchored are the
    /// terminal, no-re-grading states v2 §4 step 7 protects.
    pub fn apply_verification(&mut self) -> Result<(), CheckError> {
        if self.is_done_eligible() {
            return Err(CheckError::AlreadyEvaluated);
        }
        let outcome = verify_check(self);
        if matches!(outcome, ClaimState::Proved) {
            // A Command/ArtifactExists check is inherently a §2 "structural
            // claim" (it has no quality/speed/baseline comparison) -- this
            // boundary states that scope honestly rather than inventing
            // confidence the check never measured (sanguine AGENTS.md §2:
            // "never invent uncertainty over a checked fact" cuts both ways
            // -- it also bans borrowing more certainty than was checked).
            self.boundary = Some(format!(
                "Supports: the declared verification ({:?}) actually ran and its \
                 real outcome matched what this Check declared. Does not support: \
                 any claim about performance, quality, or downstream effect beyond \
                 this one structural check.",
                self.verification
            ));
        }
        self.evaluated_by_version = Some(EVALUATOR_VERSION.to_string());
        self.state = outcome;
        Ok(())
    }

    /// The only path to `Anchored`. `boundary` is REQUIRED and caller-
    /// supplied, not auto-derived: v2 §2 requires an Anchored boundary to
    /// state which of two questions its evidence answers -- whether the
    /// change itself is good, or whether the change enables better future
    /// changes (the Huxley-Gödel Machine's "Metaproductivity-Performance
    /// Mismatch") -- and only the party who ran the real benchmark knows
    /// which one this measurement actually answers.
    pub fn set_anchored(
        &mut self,
        quality: impl Into<String>,
        speed: impl Into<String>,
        baseline: impl Into<String>,
        boundary: impl Into<String>,
    ) -> Result<(), CheckError> {
        if self.is_done_eligible() {
            return Err(CheckError::AlreadyEvaluated);
        }
        self.state = ClaimState::Anchored {
            quality: quality.into(),
            speed: speed.into(),
            baseline: baseline.into(),
        };
        self.boundary = Some(boundary.into());
        self.evaluated_by_version = Some(EVALUATOR_VERSION.to_string());
        Ok(())
    }

    /// §3: Next is a planning statement ("the named step. Nothing else."),
    /// not an evaluator verdict -- exempt from evaluator isolation, see the
    /// module doc comment. Not evaluator-version-pinned: it carries no
    /// evidence to pin a version to.
    pub fn set_next_step(&mut self, step: impl Into<String>) {
        self.state = ClaimState::Next { step: step.into() };
    }

    /// A located-boundary failure report from a source other than
    /// `verify_check` (e.g. a human reviewer, or a CI system this crate
    /// does not itself run). Reporting failure is not the self-certification
    /// evaluator isolation bans -- §2 bans a claimant certifying its OWN
    /// success, not a third party naming a located boundary.
    pub fn set_refuted(&mut self, module: impl Into<String>, line: u32, reason: impl Into<String>) {
        self.state = ClaimState::Refuted {
            module: module.into(),
            line,
            reason: reason.into(),
        };
        self.evaluated_by_version = Some(EVALUATOR_VERSION.to_string());
    }
}

/// §5's anti-loop rule, made mechanical (v2 §4 step 5's own stated reason
/// for the "experience" pointer): true once `history`, read oldest-first,
/// ends with three consecutive Refuted checks. `history` is whatever a
/// caller assembles by following `experience` pointers back through
/// persisted records -- this crate does not yet perform that lookup itself
/// (see `persist.rs`'s module doc comment), only the counting rule over
/// whatever chain a caller hands it.
pub fn anti_loop_violated(history: &[Check]) -> bool {
    history
        .iter()
        .rev()
        .take(3)
        .filter(|c| matches!(c.state, ClaimState::Refuted { .. }))
        .count()
        == 3
        && history.len() >= 3
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DodError {
    EmptyChecks,
}

impl std::fmt::Display for DodError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DodError::EmptyChecks => write!(
                f,
                "a DefinitionOfDone MUST NOT have an empty checks list (claim-verification-loop.md §1: zero Done-without-a-Check records)"
            ),
        }
    }
}

impl std::error::Error for DodError {}

#[derive(Debug, Clone, Serialize)]
pub struct DefinitionOfDone {
    checks: Vec<Check>,
}

impl DefinitionOfDone {
    /// Fallible: rejects an empty `checks` list. See the module doc comment
    /// for why the field itself is private, not just this constructor.
    pub fn new(checks: Vec<Check>) -> Result<Self, DodError> {
        if checks.is_empty() {
            return Err(DodError::EmptyChecks);
        }
        Ok(Self { checks })
    }

    pub fn checks(&self) -> &[Check] {
        &self.checks
    }

    /// A fixed-length view -- callers can mutate individual `Check`s (e.g.
    /// call `apply_verification`) but cannot grow or shrink the list, so
    /// the non-empty invariant survives every mutation.
    pub fn checks_mut(&mut self) -> &mut [Check] {
        &mut self.checks
    }

    /// claim-verification-loop.md §4 step 6's gate condition: every `Check`
    /// is `Proved` or `Anchored`.
    pub fn all_satisfied(&self) -> bool {
        self.checks.iter().all(Check::is_done_eligible)
    }
}

impl<'de> Deserialize<'de> for DefinitionOfDone {
    /// Deserializing untrusted/round-tripped bytes goes through the same
    /// fallible gate as construction -- a persisted record with zero checks
    /// (corrupted, or forged) MUST NOT silently become a valid DoD.
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Raw {
            checks: Vec<Check>,
        }
        let raw = Raw::deserialize(deserializer)?;
        DefinitionOfDone::new(raw.checks).map_err(DeError::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_check_starts_open() {
        let c = Check::new(
            "the crate builds",
            VerificationMethod::Command {
                cmd: "true".into(),
                expect_exit: 0,
            },
        );
        assert_eq!(*c.state(), ClaimState::Open);
        assert!(!c.is_done_eligible());
    }

    #[test]
    fn dod_rejects_empty_checks() {
        let err = DefinitionOfDone::new(vec![]).unwrap_err();
        assert_eq!(err, DodError::EmptyChecks);
    }

    #[test]
    fn dod_accepts_nonempty_checks() {
        let c = Check::new(
            "artifact exists",
            VerificationMethod::ArtifactExists {
                path: "/does/not/matter/for/this/test".into(),
            },
        );
        let dod = DefinitionOfDone::new(vec![c]).unwrap();
        assert_eq!(dod.checks().len(), 1);
    }

    #[test]
    fn dod_all_satisfied_false_until_checks_pass() {
        let c = Check::new(
            "true always exits 0",
            VerificationMethod::Command {
                cmd: "true".into(),
                expect_exit: 0,
            },
        );
        let mut dod = DefinitionOfDone::new(vec![c]).unwrap();
        assert!(!dod.all_satisfied());
        dod.checks_mut()[0].apply_verification().unwrap();
        assert!(dod.all_satisfied());
    }

    #[test]
    fn deserializing_empty_checks_list_fails() {
        let json = r#"{"checks":[]}"#;
        let result: Result<DefinitionOfDone, _> = serde_json::from_str(json);
        assert!(result.is_err());
    }

    #[test]
    fn dod_round_trips_through_json() {
        let c = Check::new(
            "true always exits 0",
            VerificationMethod::Command {
                cmd: "true".into(),
                expect_exit: 0,
            },
        );
        let dod = DefinitionOfDone::new(vec![c]).unwrap();
        let json = serde_json::to_string(&dod).unwrap();
        let back: DefinitionOfDone = serde_json::from_str(&json).unwrap();
        assert_eq!(back.checks().len(), 1);
        assert_eq!(back.checks()[0].statement, "true always exits 0");
    }

    /// v2 §2: "A Proved or Anchored claim recorded with no claim boundary
    /// MUST NOT be treated as complete."
    #[test]
    fn proved_check_carries_a_boundary() {
        let mut c = Check::new(
            "true exits 0",
            VerificationMethod::Command {
                cmd: "true".into(),
                expect_exit: 0,
            },
        );
        c.apply_verification().unwrap();
        assert_eq!(*c.state(), ClaimState::Proved);
        assert!(c.boundary().is_some());
    }

    /// v2 §4 step 7: no retroactive re-grading of a Proved/Anchored Check.
    #[test]
    fn already_evaluated_check_refuses_re_verification() {
        let mut c = Check::new(
            "true exits 0",
            VerificationMethod::Command {
                cmd: "true".into(),
                expect_exit: 0,
            },
        );
        c.apply_verification().unwrap();
        assert_eq!(
            c.apply_verification().unwrap_err(),
            CheckError::AlreadyEvaluated
        );
    }

    /// A Refuted check may still be (re-)evaluated -- only Proved/Anchored
    /// are the terminal, no-re-grading states.
    #[test]
    fn refuted_check_may_be_re_evaluated() {
        let mut c = Check::new(
            "false exits 0 (it does not)",
            VerificationMethod::Command {
                cmd: "false".into(),
                expect_exit: 0,
            },
        );
        c.apply_verification().unwrap();
        assert!(matches!(c.state(), ClaimState::Refuted { .. }));
        assert!(c.apply_verification().is_ok());
    }

    /// v2 §4 step 5: `set_anchored` requires a caller-supplied boundary
    /// (auto-derivation is wrong here -- only the party who ran the real
    /// benchmark knows what it does and does not establish).
    #[test]
    fn anchored_check_carries_the_caller_supplied_boundary() {
        let mut c = Check::new(
            "the new rule denies more true violations",
            VerificationMethod::ExternalQuery {
                description: "benchmark comparison".into(),
            },
        );
        c.set_anchored(
            "0.94 precision",
            "12ms p50",
            "v1.2.0 baseline: 0.81 precision, 15ms p50",
            "Supports: this specific rule change, on this held-out set. Does not \
             support: any claim about the rule's effect on unseen traffic patterns.",
        )
        .unwrap();
        assert!(matches!(c.state(), ClaimState::Anchored { .. }));
        assert!(c.boundary().unwrap().contains("Does not support"));
        assert_eq!(c.evaluated_by_version(), Some(EVALUATOR_VERSION));
    }

    /// v2 §4 step 5: the experience pointer is what makes §5's anti-loop
    /// rule mechanically countable rather than trusting a claimant's memory.
    #[test]
    fn anti_loop_violated_after_three_chained_refutations() {
        let make_refuted = || {
            let mut c = Check::new(
                "false exits 0 (it does not)",
                VerificationMethod::Command {
                    cmd: "false".into(),
                    expect_exit: 0,
                },
            );
            c.apply_verification().unwrap();
            c
        };
        let first = make_refuted();
        let second = make_refuted().with_experience("record-1");
        let third = make_refuted().with_experience("record-2");

        assert!(!anti_loop_violated(std::slice::from_ref(&first)));
        assert!(!anti_loop_violated(&[first.clone(), second.clone()]));
        assert!(anti_loop_violated(&[first, second, third]));
    }

    #[test]
    fn anti_loop_not_violated_if_a_recent_attempt_succeeded() {
        let mut refuted = Check::new(
            "false exits 0 (it does not)",
            VerificationMethod::Command {
                cmd: "false".into(),
                expect_exit: 0,
            },
        );
        refuted.apply_verification().unwrap();
        let mut proved = Check::new(
            "true exits 0",
            VerificationMethod::Command {
                cmd: "true".into(),
                expect_exit: 0,
            },
        )
        .with_experience("record-1");
        proved.apply_verification().unwrap();

        assert!(!anti_loop_violated(&[refuted.clone(), refuted, proved]));
    }
}
