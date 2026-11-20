//! The result witness a `Complete` turn must carry (row EMPTY-COMPLETION).
//!
//! A turn can end `TurnFinish::Complete` having said nothing: the provider
//! returns a response with no tool calls and no text, the loop settles it, and
//! the record reads `turn_finished{complete}` / `session_finished{complete}`.
//! That is the shape a live fleet dispatch produced on 2026-10-05 — outcome
//! `complete`, no result witness, `host.rs` +69 and `tools/path_jail.rs` +107 on
//! disk. Under a fan-out an unwitnessed completion is an unlogged landing: there
//! is no witness, so there is no gate, so a red task reads as done.
//!
//! So the contract here is narrow and record-derived: **a turn that ends
//! `Complete` MUST carry a witness, and a completion with no witness is refused
//! as [`EmptyCompletion`] rather than settled as `Complete`.** Three arms of
//! [`CompletionWitness`] satisfy it, all read out of the turn's own record:
//!
//! - [`CompletionWitness::ModelSwitch`] — the turn's result IS a recorded model
//!   switch (W25). It changed no task file, and the switch row says so.
//! - [`CompletionWitness::Paths`] — a SUCCEEDED call in this turn carried a
//!   path. This is an over-approximation on purpose: it can name a path the turn
//!   only read, and it never omits a path a succeeded call carried. The unsafe
//!   direction is the other one — claiming "changed none" while something
//!   changed — and a name-keyed write allowlist cannot close that, because
//!   `bash` writes too.
//! - [`CompletionWitness::Statement`] — no succeeded call carried a path, and
//!   the turn's closing text stands as its statement that it changed none.
//!
//! An empty closing text with no path and no switch is not a statement, and that
//! is the whole refusal.
//!
//! The witness is a property of the RECORD, so it survives a restart: a surface
//! reading a log can re-derive it with [`witness`] and never has to trust the
//! session's return value alone. The refusal itself is typed in two places —
//! [`EmptyCompletion`] for the caller, and an `ErrorRaised` row carrying
//! [`EMPTY_COMPLETION`] as its `code`, which is what makes it loop-visible.

use crate::types::{AgentError, ErrorRaised, Event, EventKind, Host, TurnFinish};

/// The refusal code a refused completion carries in the record. Stable, because
/// a surface branches on the `ErrorRaised.code` string and the harness greps
/// for it; a code that drifts is a silent un-logged landing again.
pub const EMPTY_COMPLETION: &str = "empty_completion";

/// The result witness a `Complete` turn carries. Every arm is derived from the
/// turn's own record, so a witness cannot be asserted by prose alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompletionWitness {
    /// A recorded model switch is this turn's result. It names the model the
    /// turn moved from and the one it moved to, both already in the record.
    ModelSwitch { old: String, new: String },
    /// Paths a succeeded call in this turn carried, in record order and
    /// deduplicated. An over-approximation of what the turn changed: it may
    /// name a path the turn only read, and it never omits one.
    Paths(Vec<String>),
    /// No succeeded call carried a path, so the turn's closing text is its
    /// statement that it changed none. Never empty — an empty text witnesses
    /// nothing and is refused.
    Statement(String),
}

impl CompletionWitness {
    /// The code this witness is reported under, for an `ErrorRaised` row.
    pub fn code(&self) -> &'static str {
        match self {
            CompletionWitness::ModelSwitch { .. } => "witness_model_switch",
            CompletionWitness::Paths(_) => "witness_paths",
            CompletionWitness::Statement(_) => "witness_statement",
        }
    }
}

/// The typed refusal a `Complete` turn with no witness earns.
///
/// Carries the turn it refused, so a caller naming the refusal also names where
/// the empty completion happened. [`EMPTY_COMPLETION`] is its [`code`], and the
/// settlement appends that code as an `ErrorRaised` row before the turn closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptyCompletion {
    /// The turn whose completion carried no witness.
    pub turn: u64,
}

impl EmptyCompletion {
    /// The refusal's stable code: the same string the record's `ErrorRaised`
    /// row carries, so the typed refusal and the log line cannot disagree.
    pub const CODE: &'static str = EMPTY_COMPLETION;

    /// This refusal's code.
    pub fn code(&self) -> &'static str {
        Self::CODE
    }
}

impl std::fmt::Display for EmptyCompletion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "empty_completion: turn {} finished complete with no result witness — no recorded \
             model switch, no succeeded call carrying a path, and no closing text to stand as a \
             statement that it changed none",
            self.turn
        )
    }
}

impl std::error::Error for EmptyCompletion {}

impl From<EmptyCompletion> for AgentError {
    /// The transport a caller receives. `AgentError` carries no refusal arm of
    /// its own and this crate does not add one here: the code is preserved in
    /// the message AND in the `ErrorRaised` row the settlement appends, and
    /// `AgentError::Provider` is the arm that already carries a typed `code`.
    fn from(refusal: EmptyCompletion) -> Self {
        AgentError::Provider {
            code: refusal.code().to_string(),
            message: refusal.to_string(),
        }
    }
}

/// Derive this turn's result witness from the record, or refuse it.
///
/// `events` is the whole session log and `turn` is the turn settling. The scan
/// starts after the LAST `TurnStarted`, so a prior turn's switch, tool call or
/// assistant message can never witness this one — a resumed session appends to
/// one record and the witness is per-turn.
pub fn witness(
    events: &[Event],
    turn: u64,
    closing_text: &str,
) -> Result<CompletionWitness, EmptyCompletion> {
    let since = events
        .iter()
        .rposition(|e| matches!(e.kind, EventKind::TurnStarted(_)))
        .map_or(0, |at| at + 1);
    let slice = &events[since..];

    if let Some(switch) = slice.iter().rev().find_map(|e| match &e.kind {
        EventKind::ModelSwitch(m) => Some(CompletionWitness::ModelSwitch {
            old: m.old.clone(),
            new: m.new.clone(),
        }),
        _ => None,
    }) {
        return Ok(switch);
    }

    let settled: std::collections::BTreeSet<&String> = slice
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ToolResultAppended(r) if r.turn == turn && r.ok => Some(&r.call_id),
            _ => None,
        })
        .collect();
    let mut paths: Vec<String> = Vec::new();
    for event in slice {
        let EventKind::ToolCallRequested(call) = &event.kind else {
            continue;
        };
        if call.turn != turn || !settled.contains(&call.call_id) {
            continue;
        }
        for key in ["path", "file_path"] {
            if let Some(value) = call.args.get(key).and_then(serde_json::Value::as_str) {
                if !paths.iter().any(|seen| seen == value) {
                    paths.push(value.to_string());
                }
            }
        }
        if let Some(list) = call.args.get("paths").and_then(serde_json::Value::as_array) {
            for value in list.iter().filter_map(serde_json::Value::as_str) {
                if !paths.iter().any(|seen| seen == value) {
                    paths.push(value.to_string());
                }
            }
        }
    }
    if !paths.is_empty() {
        return Ok(CompletionWitness::Paths(paths));
    }

    if !closing_text.trim().is_empty() {
        return Ok(CompletionWitness::Statement(closing_text.to_string()));
    }

    Err(EmptyCompletion { turn })
}

/// The settlement gate, called by [`super::finish`] before it appends
/// `TurnFinished`.
///
/// A `reason` that is not `Complete` passes through untouched: a cancelled,
/// capped or errored turn carries no result to witness, and the cap is the
/// continuation path's business. A `Complete` turn is witnessed by
/// [`witness`], and an unwitnessed one is refused: the refusal is appended as an
/// `ErrorRaised` row carrying [`EMPTY_COMPLETION`] and the returned reason is
/// [`TurnFinish::Error`], so the record closes — never hangs open — and reads as
/// a failure rather than as a finished task.
///
/// The caller settles `TurnFinished{Error}` / `SessionFinished{Error}` from the
/// returned reason. A refused completion therefore returns
/// `Ok(RunResult { outcome: Error, .. })` like every other failed settlement,
/// and the refusal is read from the `ErrorRaised` row; [`EmptyCompletion`]
/// converts into an [`AgentError`] for a caller that would rather branch on the
/// error.
pub fn admit_complete(
    host: &mut impl Host,
    turn: u64,
    reason: TurnFinish,
    closing_text: &str,
) -> Result<TurnFinish, AgentError> {
    if reason != TurnFinish::Complete {
        return Ok(reason);
    }
    match witness(host.events(), turn, closing_text) {
        Ok(_) => Ok(TurnFinish::Complete),
        Err(refusal) => {
            host.append(EventKind::ErrorRaised(ErrorRaised {
                turn,
                code: refusal.code().to_string(),
                message: refusal.to_string(),
            }))?;
            Ok(TurnFinish::Error)
        }
    }
}
