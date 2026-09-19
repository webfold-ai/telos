//! `verify_check` -- the evaluator claim-verification-loop.md §2 and §4
//! step 3 require: "the evaluator is not the claimant"; "the evaluator MUST
//! run outside the trust boundary of the party whose claim it checks."
//!
//! This function's signature is the isolation boundary: it takes only a
//! `&Check`, reads only that `Check`'s own declared `VerificationMethod`,
//! actually executes it, and returns whatever really happened. There is no
//! parameter through which a caller can hand it a pre-computed "this
//! passed" boolean -- `Check::apply_verification` (the only place this
//! function is called from within this crate) does not expose one either.
//!
//! ## What this function honestly cannot do yet
//!
//! `VerificationMethod::ExternalQuery` always returns `Open`. Per §4 step
//! 3: "If no such evaluator is available for this claim, the claim MUST be
//! recorded Open... regardless of how confident the claimant is." Phase 2
//! has no external-evaluator wiring (no ticket system, no second service
//! call with its own isolated trust boundary) -- building one is future
//! work, not something this crate can fake by accepting a "the external
//! system said yes" flag, since that flag would itself be exactly the
//! caller-supplied boolean evaluator isolation bans. This is a genuine,
//! reported gap, not a placeholder.
//!
//! `verify_check` also does not perform claim-verification-loop.md §4 step
//! 4's regression check ("the evaluator MUST also check that the change
//! does not regress any held-out check that previously passed"). That
//! requires a held-out check registry / prior-run history this crate does
//! not yet have a store for. Also a genuine, reported gap -- see the crate
//! root doc comment.

use crate::dod::{Check, ClaimState, VerificationMethod};
use std::process::Command;

pub fn verify_check(check: &Check) -> ClaimState {
    match &check.verification {
        VerificationMethod::Command { cmd, expect_exit } => run_command(cmd, *expect_exit),
        VerificationMethod::ArtifactExists { path } => check_artifact(path),
        VerificationMethod::ExternalQuery { .. } => ClaimState::Open,
    }
}

fn run_command(cmd: &str, expect_exit: i32) -> ClaimState {
    let output = match Command::new("sh").arg("-c").arg(cmd).output() {
        Ok(o) => o,
        Err(e) => {
            return ClaimState::Refuted {
                module: "telos_core::evaluator::run_command".into(),
                line: line!(),
                reason: format!("failed to spawn `{cmd}`: {e}"),
            }
        }
    };
    let actual = output.status.code().unwrap_or(-1);
    if actual == expect_exit {
        ClaimState::Proved
    } else {
        ClaimState::Refuted {
            module: "telos_core::evaluator::run_command".into(),
            line: line!(),
            reason: format!(
                "`{cmd}` exited {actual}, expected {expect_exit}. stderr: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        }
    }
}

fn check_artifact(path: &str) -> ClaimState {
    if std::path::Path::new(path).exists() {
        ClaimState::Proved
    } else {
        ClaimState::Refuted {
            module: "telos_core::evaluator::check_artifact".into(),
            line: line!(),
            reason: format!("artifact not found at `{path}`"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_success_is_proved() {
        let check = Check::new(
            "true exits 0",
            VerificationMethod::Command {
                cmd: "true".into(),
                expect_exit: 0,
            },
        );
        assert_eq!(verify_check(&check), ClaimState::Proved);
    }

    #[test]
    fn command_failure_is_refuted_with_located_boundary() {
        let check = Check::new(
            "false exits 0 (it does not)",
            VerificationMethod::Command {
                cmd: "false".into(),
                expect_exit: 0,
            },
        );
        match verify_check(&check) {
            ClaimState::Refuted { module, reason, .. } => {
                assert_eq!(module, "telos_core::evaluator::run_command");
                assert!(reason.contains("exited 1"));
            }
            other => panic!("expected Refuted, got {other:?}"),
        }
    }

    #[test]
    fn command_wrong_expected_exit_is_refuted() {
        let check = Check::new(
            "exit 7 as if it were 0",
            VerificationMethod::Command {
                cmd: "exit 7".into(),
                expect_exit: 0,
            },
        );
        assert!(matches!(verify_check(&check), ClaimState::Refuted { .. }));
    }

    #[test]
    fn artifact_exists_is_proved_for_a_real_file() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let check = Check::new(
            "the artifact exists",
            VerificationMethod::ArtifactExists {
                path: tmp.path().to_string_lossy().into_owned(),
            },
        );
        assert_eq!(verify_check(&check), ClaimState::Proved);
    }

    #[test]
    fn artifact_missing_is_refuted() {
        let check = Check::new(
            "the artifact exists",
            VerificationMethod::ArtifactExists {
                path: "/definitely/does/not/exist/telos-core-test".into(),
            },
        );
        assert!(matches!(verify_check(&check), ClaimState::Refuted { .. }));
    }

    #[test]
    fn external_query_always_stays_open() {
        let check = Check::new(
            "a human confirmed the deploy",
            VerificationMethod::ExternalQuery {
                description: "ask #ops whether the deploy went out".into(),
            },
        );
        assert_eq!(verify_check(&check), ClaimState::Open);
    }
}
