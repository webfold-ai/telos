//! `Task` -- step 5/6/7/8 of the completion loop. Durable, DoD-bearing,
//! cross-session: this is the exact distinction
//! docs/specs/claim-verification-loop.md draws against syndesi's
//! `loop_::todos::TodoItem` (ephemeral, session-scoped, no DoD, a read-side
//! projection over an append-only hcom ledger with no persistence of its
//! own). `Task` is the durable side; `todos.rs` is not touched by this
//! crate, per the task brief -- the two connect through the existing
//! optional `telos_task_id` field on `todos.rs`'s `task` event body, which
//! `syndesi` will wire up separately.
//!
//! `status` is private for the same reason `Check.state` is private (see
//! `dod`'s module doc comment): claim-verification-loop.md §4 step 6 --
//! "A `Task` (completion loop step 5) MUST NOT transition to
//! `TaskStatus::Done` unless every `Check` in its `DefinitionOfDone` is
//! recorded Proved or Anchored" -- is a real invariant, not prose, only if
//! nothing can set `status = Done` without going through the check.

use crate::dod::DefinitionOfDone;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum TaskStatus {
    Open,
    InProgress,
    Done,
    Failed { reason: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: Uuid,
    pub plan_id: Uuid,
    pub owner: String,
    pub dod: DefinitionOfDone,
    status: TaskStatus,
    /// §5.3: "This number MUST be attached to the task record, not
    /// discarded after the run." Recording only -- this crate does not
    /// implement the context-injection/TCO measurement layer §5.3
    /// describes (that is the caller's job); see the crate root doc
    /// comment for what Phase 2 does and does not cover here.
    pub tokens_spent: Option<u64>,
    pub context_budget: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskError {
    /// claim-verification-loop.md §4 step 6: the named checks (by
    /// statement) that are not yet Proved/Anchored.
    UnprovedChecks(Vec<String>),
}

impl std::fmt::Display for TaskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TaskError::UnprovedChecks(statements) => write!(
                f,
                "task cannot reach Done: {} check(s) not Proved/Anchored: {}",
                statements.len(),
                statements.join("; ")
            ),
        }
    }
}

impl std::error::Error for TaskError {}

impl Task {
    /// §3: every `Task` starts `Open` -- there is no constructor argument
    /// for an initial status, mirroring `Check::new`'s always-`Open` start.
    pub fn new(plan_id: Uuid, owner: impl Into<String>, dod: DefinitionOfDone) -> Self {
        Self {
            id: Uuid::new_v4(),
            plan_id,
            owner: owner.into(),
            dod,
            status: TaskStatus::Open,
            tokens_spent: None,
            context_budget: None,
        }
    }

    pub fn status(&self) -> &TaskStatus {
        &self.status
    }

    pub fn start(&mut self) {
        self.status = TaskStatus::InProgress;
    }

    /// The only path to `TaskStatus::Done`. §4 step 6's gate, enforced as a
    /// real fallible transition: refuses unless every `Check` in `self.dod`
    /// is `Proved` or `Anchored`.
    pub fn try_mark_done(&mut self) -> Result<(), TaskError> {
        let unproved: Vec<String> = self
            .dod
            .checks()
            .iter()
            .filter(|c| !c.is_done_eligible())
            .map(|c| c.statement.clone())
            .collect();
        if !unproved.is_empty() {
            return Err(TaskError::UnprovedChecks(unproved));
        }
        self.status = TaskStatus::Done;
        Ok(())
    }

    /// §4 step 6: "A `Task` with any Refuted check MUST transition to
    /// `TaskStatus::Failed{reason}`... not silently retry." Scans the DoD
    /// for the first Refuted check and fails the task with its located
    /// boundary as the reason. Returns `false` (no-op) if no check is
    /// Refuted -- callers are expected to call this after running
    /// verification, before attempting `try_mark_done`.
    pub fn fail_on_refutation(&mut self) -> bool {
        let refuted = self.dod.checks().iter().find_map(|c| match c.state() {
            crate::dod::ClaimState::Refuted {
                module,
                line,
                reason,
            } => Some(format!("{}: {module}:{line}: {reason}", c.statement)),
            _ => None,
        });
        match refuted {
            Some(reason) => {
                self.status = TaskStatus::Failed { reason };
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dod::{Check, VerificationMethod};

    fn passing_check() -> Check {
        Check::new(
            "true exits 0",
            VerificationMethod::Command {
                cmd: "true".into(),
                expect_exit: 0,
            },
        )
    }

    fn failing_check() -> Check {
        Check::new(
            "false exits 0 (it does not)",
            VerificationMethod::Command {
                cmd: "false".into(),
                expect_exit: 0,
            },
        )
    }

    #[test]
    fn new_task_starts_open() {
        let dod = DefinitionOfDone::new(vec![passing_check()]).unwrap();
        let task = Task::new(Uuid::new_v4(), "agent-a", dod);
        assert_eq!(*task.status(), TaskStatus::Open);
    }

    #[test]
    fn try_mark_done_fails_with_an_unproved_check() {
        let dod = DefinitionOfDone::new(vec![passing_check()]).unwrap();
        let mut task = Task::new(Uuid::new_v4(), "agent-a", dod);
        // Check is still Open -- never verified.
        let err = task.try_mark_done().unwrap_err();
        assert!(matches!(err, TaskError::UnprovedChecks(v) if v.len() == 1));
        assert_eq!(*task.status(), TaskStatus::Open);
    }

    #[test]
    fn try_mark_done_succeeds_once_every_check_is_proved() {
        let dod = DefinitionOfDone::new(vec![passing_check()]).unwrap();
        let mut task = Task::new(Uuid::new_v4(), "agent-a", dod);
        task.dod.checks_mut()[0].apply_verification().unwrap();
        task.try_mark_done().unwrap();
        assert_eq!(*task.status(), TaskStatus::Done);
    }

    #[test]
    fn try_mark_done_fails_when_one_of_several_checks_is_unproved() {
        let dod = DefinitionOfDone::new(vec![passing_check(), passing_check()]).unwrap();
        let mut task = Task::new(Uuid::new_v4(), "agent-a", dod);
        task.dod.checks_mut()[0].apply_verification().unwrap();
        // checks_mut()[1] left Open.
        let err = task.try_mark_done().unwrap_err();
        assert!(matches!(err, TaskError::UnprovedChecks(v) if v.len() == 1));
    }

    #[test]
    fn fail_on_refutation_moves_task_to_failed_with_located_boundary() {
        let dod = DefinitionOfDone::new(vec![failing_check()]).unwrap();
        let mut task = Task::new(Uuid::new_v4(), "agent-a", dod);
        task.dod.checks_mut()[0].apply_verification().unwrap();
        assert!(task.fail_on_refutation());
        match task.status() {
            TaskStatus::Failed { reason } => {
                assert!(reason.contains("telos_core::evaluator::run_command"));
            }
            other => panic!("expected Failed, got {other:?}"),
        }
    }

    #[test]
    fn fail_on_refutation_is_a_noop_without_a_refuted_check() {
        let dod = DefinitionOfDone::new(vec![passing_check()]).unwrap();
        let mut task = Task::new(Uuid::new_v4(), "agent-a", dod);
        assert!(!task.fail_on_refutation());
        assert_eq!(*task.status(), TaskStatus::Open);
    }
}
