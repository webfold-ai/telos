//! `DefinitionOfDone`, `Check`, `ClaimState`, `VerificationMethod` -- the
//! normative shape is claim-verification-loop.md, not the design-pass
//! sketch that kicked off this crate. Two places deliberately deviate from
//! that sketch, both to make an invariant the spec states in prose into
//! something the type system actually enforces:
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
//!   bans. `Check::apply_verification` is the only path to Proved/Anchored/
//!   Refuted, and it always calls `evaluator::verify_check` against the
//!   `Check`'s own declared `VerificationMethod` -- never a caller-supplied
//!   boolean. `Next` is exempted (see `set_next_step`): §3's own table says
//!   Next's evidence is "the named step. Nothing else" -- it is a planning
//!   annotation, not an evaluator verdict, so it carries no self-report risk.

use crate::evaluator::verify_check;
use serde::de::Error as DeError;
use serde::{Deserialize, Deserializer, Serialize};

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Check {
    pub statement: String,
    pub verification: VerificationMethod,
    #[serde(default)]
    state: ClaimState,
}

impl Check {
    /// §4 step 1 (implicit) / §3: every `Check`'s `ClaimState` MUST start
    /// as `Open` -- there is no constructor argument for an initial state.
    pub fn new(statement: impl Into<String>, verification: VerificationMethod) -> Self {
        Self {
            statement: statement.into(),
            verification,
            state: ClaimState::Open,
        }
    }

    pub fn state(&self) -> &ClaimState {
        &self.state
    }

    pub fn is_done_eligible(&self) -> bool {
        matches!(self.state, ClaimState::Proved | ClaimState::Anchored { .. })
    }

    /// The only path to Proved/Anchored/Refuted. Runs `verify_check`
    /// against this `Check`'s own `verification` and records exactly what
    /// it returned -- see the module doc comment.
    pub fn apply_verification(&mut self) {
        self.state = verify_check(self);
    }

    /// §3: Next is a planning statement ("the named step. Nothing else."),
    /// not an evaluator verdict -- exempt from evaluator isolation, see the
    /// module doc comment.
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
    }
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
        dod.checks_mut()[0].apply_verification();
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
}
