//! Fresh trial terminal attribution through the versioned event replay.
use std::path::Path;

use telos_agent::eventlog::{self, ChainStatus, Replay};
use telos_agent::types::{CensorReason, EventKind, SessionOutcome, TurnFinish};
use telos_core::eval::Terminal;

use super::decision;

/// Kinds that mean the session is *executing again*: a model request/response,
/// a tool call/result, a stream row, a turn boundary. The closure window
/// between the matching `TurnFinished` and the final `SessionFinished`
/// legitimately carries `task_close`, `outcome` and clock/observation rows, so
/// those are not refused; only resuming execution is.
fn resumes_execution(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::AssistantMessage(_)
            | EventKind::ToolCallRequested(_)
            | EventKind::ToolResultAppended(_)
            | EventKind::ApprovalDenied(_)
            | EventKind::StreamRetry(_)
            | EventKind::ErrorRaised(_)
            | EventKind::Request(_)
            | EventKind::Resume(_)
            | EventKind::Forked(_)
            | EventKind::StreamDispatch(_)
            | EventKind::StreamState(_)
            | EventKind::StreamResult(_)
            | EventKind::StreamCancel(_)
            | EventKind::StreamWait(_)
            | EventKind::Note(_)
            | EventKind::Edit(_)
            | EventKind::PromptBlock(_)
            | EventKind::Response(_)
            | EventKind::Job(_)
    )
}

/// The only ordered protocol a gradeable fresh trial admits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Before the single `SessionStarted` (clock/observation rows may precede).
    Opening,
    /// After `SessionStarted`, before the turn starts.
    Started,
    /// Inside the admitted single turn, before its matching `TurnFinished`.
    InTurn,
    /// After the matching `TurnFinished`, before the final `SessionFinished`.
    Closing,
    /// After the final `SessionFinished`; no event may follow.
    Finished,
}

/// Linear in log bytes/events; replay parses and hashes each complete line.
/// The fresh-trial protocol contains one input and one terminal pair. Historical
/// unchained records belong to the diagnostic archive reader, not this path.
///
/// The scanner admits exactly one ordered protocol and nothing else:
/// `session-start → turn-start → matching turn-finish → final session-finish`.
/// It establishes the pure [`decision::terminal_code`] premise `session_closed`
/// only when that order holds, the turn-finish matches the started turn index,
/// the session's turn count is the single-turn schedule, and no event resumes
/// execution after the turn-finish. Completion/cap/cancel attribution still
/// comes from the matched finish and the final outcome.
pub fn classify(path: &Path) -> anyhow::Result<(Terminal, Replay)> {
    let replay = eventlog::replay(path)?;

    let mut phase = Phase::Opening;
    let mut violations = false;
    let mut sessions = 0u64;
    let mut turn_start: Option<u64> = None;
    let mut turn_finish: Option<(u64, TurnFinish)> = None;
    let mut finish_count = 0u64;
    let mut session_finish: Option<(u64, SessionOutcome)> = None;
    // The single active-turn censor, if any. A second `censor` (duplicate), a
    // `censor` outside the admitted turn window (mis-phased/stale), or one whose
    // typed reason disagrees with the matched finish/outcome is a violation.
    let mut censor: Option<CensorReason> = None;

    for event in &replay.events {
        match phase {
            Phase::Opening => match &event.kind {
                EventKind::SessionStarted(_) => {
                    sessions += 1;
                    phase = Phase::Started;
                }
                EventKind::TurnStarted(_)
                | EventKind::TurnFinished(_)
                | EventKind::SessionFinished(_)
                | EventKind::Censored(_) => violations = true,
                other if resumes_execution(other) => violations = true,
                _ => {}
            },
            Phase::Started => match &event.kind {
                EventKind::SessionStarted(_) => violations = true,
                EventKind::TurnStarted(value) => {
                    turn_start = Some(value.turn);
                    phase = Phase::InTurn;
                }
                EventKind::TurnFinished(_) | EventKind::SessionFinished(_) => violations = true,
                EventKind::Censored(_) => violations = true,
                other if resumes_execution(other) => violations = true,
                _ => {}
            },
            Phase::InTurn => match &event.kind {
                EventKind::SessionStarted(_) | EventKind::TurnStarted(_) => violations = true,
                EventKind::SessionFinished(_) => violations = true,
                EventKind::Censored(value) => {
                    // The censor must bind the single active turn exactly once.
                    if turn_start != Some(value.turn) || censor.is_some() {
                        violations = true;
                    } else {
                        censor = Some(value.reason);
                    }
                }
                EventKind::TurnFinished(value) => {
                    finish_count += 1;
                    if turn_start == Some(value.turn) {
                        turn_finish = Some((value.turn, value.reason));
                        phase = Phase::Closing;
                    } else {
                        violations = true;
                    }
                }
                _ => {}
            },
            Phase::Closing => match &event.kind {
                EventKind::SessionFinished(value) => {
                    if value.turns != 1 {
                        violations = true;
                    }
                    session_finish = Some((value.turns, value.outcome));
                    phase = Phase::Finished;
                }
                EventKind::SessionStarted(_)
                | EventKind::TurnStarted(_)
                | EventKind::TurnFinished(_)
                | EventKind::InboxClaimed(_)
                | EventKind::Censored(_) => violations = true,
                other if resumes_execution(other) => violations = true,
                _ => {}
            },
            Phase::Finished => violations = true,
        }
    }

    // A `censor` carries a typed cause that must agree with the matched
    // turn/session terminal: a model-call ceiling is exactly `Cap` + `Error`,
    // and a wall-clock deadline or manual cancel is exactly `Cancelled` +
    // `Cancelled`. Any censor resolved against `Complete` (or the wrong pair)
    // refuses the protocol. The four-case terminal mapping is unchanged.
    if let Some(reason) = censor {
        let (expected_finish, expected_outcome) = match reason {
            CensorReason::ModelCallCeiling => (TurnFinish::Cap, SessionOutcome::Error),
            CensorReason::WallClockDeadline | CensorReason::ManualCancel => {
                (TurnFinish::Cancelled, SessionOutcome::Cancelled)
            }
        };
        let finish_agrees = turn_finish.is_some_and(|(_, finish)| finish == expected_finish);
        let outcome_agrees = session_finish.is_some_and(|(_, outcome)| outcome == expected_outcome);
        if !finish_agrees || !outcome_agrees {
            violations = true;
        }
    }

    let outcome = session_finish
        .as_ref()
        .map(|(_, outcome)| match outcome {
            SessionOutcome::Complete => 0,
            SessionOutcome::Cancelled => 1,
            SessionOutcome::Error => 2,
        })
        .unwrap_or(255);
    let finish = turn_finish
        .as_ref()
        .map(|(_, reason)| match reason {
            TurnFinish::Complete => 0,
            TurnFinish::Cap => 1,
            TurnFinish::Cancelled => 2,
            TurnFinish::Error => 3,
        })
        .unwrap_or(255);
    let session_closed = !violations && sessions == 1 && phase == Phase::Finished;

    let code = decision::terminal_code(
        matches!(&replay.chain, ChainStatus::Verified { covered, found, .. } if covered == found),
        replay.torn.is_some(),
        finish_count,
        session_closed,
        finish,
        outcome,
    );
    let terminal = match code {
        0 => Terminal::Completed,
        1 => Terminal::Ceiling,
        2 => Terminal::AgentError,
        _ => Terminal::Infra,
    };
    Ok((terminal, replay))
}
