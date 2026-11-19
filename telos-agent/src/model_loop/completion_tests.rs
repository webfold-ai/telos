//! a turn that settles `Complete` carrying nothing is
//! refused, and a witnessed one passes. Split out of `model_loop_tests.rs`
// because that file is at the 1200-line per-file cap
//! (`MAX_FILE_LINES`, `crates/intent-cli/src/tooling/gates.rs`).
//!
//! Everything here is a fixture over the real loop: `Scripted` scripts the
//! provider, `open_host` opens a real record in a real work dir, and every
//! assertion reads the record the loop wrote.

use super::*;

// ---------------------------------------------------------------- //
// The control for row a turn that settles `Complete` carrying
// nothing is refused (`empty_completion`) and closes `Error`. Reproduced on a
// live fleet dispatch 2026-10-05 — outcome `complete`, no witness, work on disk.

fn empty_completion_codes(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ErrorRaised(r) if r.code == EMPTY_COMPLETION => Some(r.code.clone()),
            _ => None,
        })
        .collect()
}

fn finished_reasons(events: &[Event]) -> Vec<TurnFinish> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::TurnFinished(f) => Some(f.reason),
            _ => None,
        })
        .collect()
}

/// A response with no tool calls and no text: the provider settles the turn and
/// says nothing. This is the shape the live dispatch produced.
fn silent() -> TurnResponse {
    TurnResponse {
        finish: "stop".into(),
        ..TurnResponse::default()
    }
}

#[test]
fn complete_without_a_witness_is_refused_and_closes_error() {
    let dir = workdir("empty-completion");
    let mut host = open_host(&dir.0, "ses_empty", crate::types::ApprovalMode::Sovereign);
    let mut provider = Scripted::new(vec![silent()]);

    let result = run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "DO-THE-WORK".into(),
        },
        &config(),
        &LoopLimits::default(),
    )
    .expect("the run returns; the refusal is in the record, not a hang");

    assert_eq!(
        result.outcome,
        SessionOutcome::Error,
        "a turn that ended complete carrying nothing is not a completed turn"
    );
    assert_eq!(
        finished_reasons(host.events()),
        vec![TurnFinish::Error],
        "the turn closes, and closes as a failure"
    );
    assert_eq!(
        empty_completion_codes(host.events()),
        vec![EMPTY_COMPLETION.to_string()],
        "the refusal is type-visible in the record"
    );
    // The record's own authority: a reader can re-derive the refusal from the
    // log alone, without the return value.
    assert_eq!(
        completion::witness(host.events(), 0, "").unwrap_err(),
        EmptyCompletion { turn: 0 }
    );
    assert_eq!(result.final_message, "");
}

#[test]
fn complete_with_a_statement_witness_passes() {
    let dir = workdir("statement-witness");
    let mut host = open_host(
        &dir.0,
        "ses_statement",
        crate::types::ApprovalMode::Sovereign,
    );
    let mut provider = Scripted::new(vec![text("changed none: nothing to do")]);

    let result = run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "LOOK-AT-IT".into(),
        },
        &config(),
        &LoopLimits::default(),
    )
    .expect("a witnessed completion runs");

    assert_eq!(result.outcome, SessionOutcome::Complete);
    assert_eq!(finished_reasons(host.events()), vec![TurnFinish::Complete]);
    assert!(empty_completion_codes(host.events()).is_empty());
    assert_eq!(
        completion::witness(host.events(), 0, &result.final_message),
        Ok(CompletionWitness::Statement(
            "changed none: nothing to do".into()
        ))
    );
}

/// The live shape: the work IS on disk and the closing answer is silent. The
/// witness is the record's own path list, so the landing is loggable even
/// though the harness has no text to print.
#[test]
fn complete_after_a_write_is_witnessed_by_the_paths_it_touched() {
    let dir = workdir("paths-witness");
    let mut host = open_host(&dir.0, "ses_paths", crate::types::ApprovalMode::Sovereign);
    let mut provider = Scripted::new(vec![
        calling("", vec![write_call("call_w", "answer.txt", FACT)]),
        silent(),
    ]);

    let result = run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "WRITE-THE-ANSWER".into(),
        },
        &config(),
        &LoopLimits::default(),
    )
    .expect("a completion witnessed by its paths runs");

    assert_eq!(result.outcome, SessionOutcome::Complete);
    assert_eq!(finished_reasons(host.events()), vec![TurnFinish::Complete]);
    assert!(empty_completion_codes(host.events()).is_empty());
    assert_eq!(
        completion::witness(host.events(), 0, ""),
        Ok(CompletionWitness::Paths(vec!["answer.txt".into()]))
    );
    assert!(
        dir.0.join("answer.txt").exists(),
        "the witness names a file the turn really wrote"
    );
}

/// A turn that is not ending `Complete` carries no result to witness, so the
/// gate is a no-op on those reasons and cannot refuse a cancelled or capped run.
#[test]
fn a_non_complete_reason_is_never_refused_for_a_missing_witness() {
    for reason in [TurnFinish::Cancelled, TurnFinish::Error, TurnFinish::Cap] {
        let dir = workdir("pass-through");
        let mut host = open_host(&dir.0, "ses_other", crate::types::ApprovalMode::Sovereign);
        assert_eq!(
            completion::admit_complete(&mut host, 0, reason, "")
                .expect("a non-Complete reason carries no result and is never refused"),
            reason
        );
        assert!(
            empty_completion_codes(host.events()).is_empty(),
            "{reason:?}: a pass-through appends no refusal row"
        );
    }
}

/// A prior turn's rows are on the same record, so the scan is bounded by the
/// LAST `TurnStarted`: a resumed session must not inherit its predecessor's
/// witness.
#[test]
fn a_prior_turns_rows_never_witness_this_turn() {
    let dir = workdir("turn-scoped");
    let mut host = open_host(&dir.0, "ses_scoped", crate::types::ApprovalMode::Sovereign);
    let mut first = Scripted::new(vec![calling("", vec![write_call("call_a", "a.txt", FACT)])]);
    run_session(
        &mut host,
        &mut first,
        TurnInput::User {
            text: "FIRST".into(),
        },
        &config(),
        &LoopLimits::default(),
    )
    .expect("the first turn runs");

    let mut second = Scripted::new(vec![silent()]);
    let result = run_session(
        &mut host,
        &mut second,
        TurnInput::User {
            text: "SECOND".into(),
        },
        &config(),
        &LoopLimits::default(),
    )
    .expect("the second turn returns");

    assert_eq!(
        result.outcome,
        SessionOutcome::Error,
        "the second turn's silence is not witnessed by the first turn's write"
    );
    assert_eq!(
        finished_reasons(host.events()),
        vec![TurnFinish::Complete, TurnFinish::Error]
    );
    assert_eq!(empty_completion_codes(host.events()).len(), 1);
}
