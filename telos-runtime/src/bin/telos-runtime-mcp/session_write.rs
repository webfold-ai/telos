//! The write side of the conversation surface: `session_send` and everything one
//! driven turn needs — the providers it dials, the re-opened host it appends
//! through, and the operator answers it submits.
//!
//! Split out of `session_tools.rs` for the 1200-line per-file cap
//! (`crates/intent-cli/src/tooling/gates.rs` `MAX_FILE_LINES`, tooling gate
//! failure #12), the same `#[path]` split
//! `telos-agent/src/host/operator_channel.rs:632` and
//! `crates/intent-tui/src/agents/session.rs` take. `use super::*` rather than a
//! second parameter list: this is one surface, and every layout fact it needs
//! (the five files, the leaf id, the write lock, the fold) is settled by its
//! parent.

use super::*;

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use telos_agent::host::SessionHost;
use telos_agent::types::{SessionOutcome, TurnInput};
use telos_agent::{model_loop, providers};

use crate::options::Options;

// ---------------------------------------------------------------------------
// The provider one turn is driven against
// ---------------------------------------------------------------------------

/// The providers one turn is driven against: a recorded mock fixture (named at
/// `open` by `--mock` on the CLI, read back out of the descriptor here) or the
/// real endpoint. T1's `Provider` (`session_cmd.rs:571`), so an MCP `send` and
/// a CLI `send` reach the same provider for the same session.
enum Provider {
    Mock(providers::mock::MockProvider),
    Real(providers::openai_compat::OpenAiCompat),
}

impl providers::ChatProvider for Provider {
    fn stream_turn(
        &mut self,
        request: &providers::TurnRequest,
    ) -> Result<providers::TurnResponse, providers::retry::ProviderError> {
        match self {
            Provider::Mock(p) => p.stream_turn(request),
            Provider::Real(p) => p.stream_turn(request),
        }
    }
}

/// The provider for `model`, or the diagnostic a refusal carries: a bad model
/// ref or an unreachable credential is named, never a run against nothing.
/// T1's `connect` (`session_cmd.rs:587`).
fn connect(model: &str, mock: Option<&str>, work: &Path) -> Result<(Provider, String), String> {
    if let Some(fixture) = mock {
        return match providers::mock::MockProvider::from_fixture(Path::new(fixture)) {
            Ok(provider) => Ok((Provider::Mock(provider), "mock/recorded".to_string())),
            Err(error) => Err(format!(
                "session_send: recorded fixture {fixture}: {error:#}"
            )),
        };
    }
    let model_ref = providers::ModelRef::parse(model)
        .map_err(|error| format!("session_send: model `{model}`: {error}"))?;
    let opt_in = providers::credentials::ResolverOptIn {
        // No `--allow-auth-json` on this surface: a stdio MCP server reads no
        // operator flag, so the file that flag admits is not admitted here.
        allow_auth_json: false,
        intent_toml: work
            .join("intent.toml")
            .is_file()
            .then(|| work.join("intent.toml")),
    };
    let endpoint_ctx = providers::EndpointCtx {
        google_project: std::env::var("GOOGLE_CLOUD_PROJECT").ok(),
        google_location: std::env::var("GOOGLE_CLOUD_LOCATION").ok(),
        xiaomi_base_url: std::env::var("XIAOMI_BASE_URL").ok(),
        gateway_base_url: None,
    };
    match providers::openai_compat::OpenAiCompat::connect(&model_ref, &endpoint_ctx, &opt_in) {
        Ok((client, provenance)) => {
            eprintln!("telos-runtime-mcp: credential {provenance}");
            Ok((Provider::Real(client), model.to_string()))
        }
        Err(error) => Err(format!("session_send: connect {model}: {error:#}")),
    }
}

// ---------------------------------------------------------------------------
// `session_send`
// ---------------------------------------------------------------------------

/// `session_send` — admit one turn and report what it settled.
///
/// The turn is the existing loop: one write-ahead claim, then
/// `run_session_with_prior_turns` over a host re-opened for append, with the
/// record's earlier turns projected by `project_prior_turns` — the shape
/// `telos-runtime agent -c` and T1's `reopen` take. No second loop, no second claim,
/// no re-projection. The loop runs under a wall-clock deadline of
/// [`SEND_WAIT_MS`], so the bound is the loop's own.
///
/// **`until` decides what the caller waits under.** `"settle"` (the default)
/// drives the turn and, if it stops at an unanswered cut-in, submits whatever
/// answer is already on disk and drives again — T1's `--until settle` redrive
/// loop (`session_cmd.rs:776-789`) without its poll. `"approval"` returns as
/// soon as the turn stops at a decision, which is the shape an
/// approval-driven conversation wants: poll `session_status`, answer with
/// `session_answer`, send again.
///
/// **A turn that is not settled when the answer is produced is answered
/// `running` with the cursor, never an error** (`intent_launch`'s own
/// `outcome: null, waited: true` shape): the claim is durable and the record is
/// readable, so the dispatch happened.
pub(crate) fn session_send(
    _options: &Options,
    arguments: &Value,
) -> Result<(Value, String), String> {
    closed_set("session_send", arguments, &SEND_ARGUMENTS)?;
    let input_id = match arguments.get("input_id") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .filter(|s| {
                    !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_graphic())
                })
                .ok_or("session_send: invalid input_id")?,
        ),
    };
    let mut text = required_text("session_send", arguments, "text")?;
    if input_id.is_some() {
        // Managed admission retains whitespace; match the exact admitted body.
        text = arguments["text"].as_str().unwrap().to_string();
    }
    let mut until = match optional_text("session_send", arguments, "until")?.as_deref() {
        None | Some("settle") => Until::Settle,
        Some("approval") => Until::Approval,
        Some(other) => {
            return Err(format!(
                "session_send: unknown until `{other}` (settle|approval); the bound a caller \
                 waits under is named, not guessed"
            ))
        }
    };
    let work = work_of("session_send", arguments)?;
    let id = required_text("session_send", arguments, "session_id")?;
    let session = Session::locate(&work, &id)?;
    if !session.events().is_file() {
        return Err("unknown_session: record absent".into());
    }
    let _writer = WriterLock::take(&session)?;
    let resumed = session.identified()?;
    session.require_open()?;
    let pending = telos_agent::eventlog::pending_claims(&resumed.events);
    if session.is_managed() && input_id.is_none() {
        return Err("session_send: managed session requires an admitted input_id".into());
    }
    let mut existing_claim = false;
    if let Some(input_id) = input_id {
        if text.len() > telos_runtime::session_endpoint::MAX_TEXT_BYTES {
            return Err("session_send: text exceeds managed input bound".into());
        }
        let claim = resumed.events.iter().find_map(|event| match &event.kind {
            EventKind::InboxClaimed(claim) if claim.claim_id == input_id => Some(claim),
            _ => None,
        });
        if let Some(claim) = claim {
            existing_claim = true;
            if claim.input != (TurnInput::User { text: text.clone() }) {
                return Err("session_send: input_id_conflict".into());
            }
            // TurnStarted is a durable ack, NOT a completion receipt. Never
            // re-execute an acknowledged input, even after an ambiguous crash.
            if !pending.iter().any(|claim| claim.claim_id == input_id) {
                let fold = Fold::of(&resumed.events);
                let cursor = fold.events.saturating_sub(1);
                return Ok((
                    json!({
                        "session_id": session.id, "input_id": input_id, "replayed": true,
                        "input_state": "acknowledged", "event_cursor": cursor,
                        "state": if fold.open_turn.is_some() { "outcome_unknown" } else { "recorded" },
                    }),
                    format!("acknowledged input; read session_events through cursor {cursor}"),
                ));
            }
        } else if session.is_managed() {
            return Err(
                "session_send: unknown_input_id; admit it through the managed contract first"
                    .into(),
            );
        }
        // Local sessions may use a new stable key; managed sessions consume
        // an existing claim. Neither may jump ahead of an unresolved input.
        if pending.len() != usize::from(existing_claim)
            || Fold::of(&resumed.events).open_turn.is_some()
        {
            return Err("session_send: unresolved input or turn requires recovery".into());
        }
        until = Until::Approval;
    } else if !pending.is_empty() {
        return Err("session_send: pending admitted input requires its input_id".into());
    }
    let Some(started) = resumed.events.iter().find_map(|event| match &event.kind {
        EventKind::SessionStarted(started) => Some(started),
        _ => None,
    }) else {
        return Err(format!(
            "unknown_session: {} has no session_started to name a mode and model",
            session.events().display()
        ));
    };
    let (mode, model) = (started.approval, started.model.clone());
    let (mut provider, _model_str) = connect(&model, session.mock().as_deref(), &session.work)?;

    // One writer over this record for the whole drive: the append seam and the
    // operator channel belong to the host this call re-opens.
    let mut host = reopen(&session, mode)?;
    // W47/T2R: the channel is ARMED, exactly as T1 arms it in `send`
    // (`session_cmd.rs:632-636`), and the arming is what makes an answer a
    // decision here. `set_answer_source` gives the ask a place to read a verdict
    // from — this session's own `answers.jsonl`, the same rows T1's `session
    // answer` and `session send --until settle` read — and `set_approval_wait`
    // puts the verdict path on that source at all, so the refusal names the wait
    // that ran out instead of reading as an empty queue. Unarmed, the queue is
    // empty whatever is on disk, so `session_answer` wrote a row no ask could
    // ever consume and the catalog's own `send -> answer -> send` sequence could
    // not reach an allow: the ask was denied by the absent verdict, the turn's
    // summary read as settled, and the next send asked the same call again with
    // nothing to take.
    //
    // **The wait is T1's `--until approval` bound of ZERO under both `until`
    // values.** T1's `--until settle` waits `--answer-timeout` because that
    // process is about to exit; this server is long-lived, so blocking inside
    // `Approver::verdict` would refuse every other tool of the server for the
    // length of the wait. The source is therefore read ONCE per ask — a bounded
    // read of the answers record, not a poll — and settling stays this surface's
    // documented redrive below.
    host.set_answer_source(Some(answer_source(&session)));
    host.set_approval_wait(Some(Duration::ZERO));
    write_state(&session, "running", None);
    let started_at = Instant::now();
    let mut redrives = 0u32;
    let (outcome, awaiting, final_message) = loop {
        let prior = model_loop::project_prior_turns(host.events()).map_err(|error| {
            format!("session_send: project the session's prior turns: {error:#}")
        })?;
        let ordinal = host.events().len() as u64;
        let input = TurnInput::User { text: text.clone() };
        // The write-ahead claim, before the loop: a crash between the claim and
        // the ack leaves recoverable pending work rather than a lost input (W04 T2).
        match input_id {
            Some(id) if !existing_claim => {
                host.claim_with_id(id, &input)
                    .map_err(|error| format!("session_send: claim input {id}: {error}"))?;
            }
            Some(_) => {} // The managed admission wrote the one claim.
            None => {
                host.claim(ordinal, &input)
                    .map_err(|error| format!("session_send: claim turn {ordinal}: {error}"))?;
            }
        }
        let run = drive(&mut host, &model, input, &prior, &mut provider);
        let (outcome, final_message, _run_turns) = match run {
            Ok(run) => run,
            Err(error) => {
                drop(host);
                let after = session.identified()?;
                let fold = Fold::of(&after.events);
                let cursor = fold.events.saturating_sub(1);
                return Err(format!(
                    "{error} (session {} recorded {cursor} event(s))",
                    session.id
                ));
            }
        };
        let fold_now = Fold::of(host.events());
        let Some(call) = awaiting_call(&host, &fold_now).cloned() else {
            break (outcome, None, final_message);
        };
        if until == Until::Approval {
            break (outcome, Some(call), final_message);
        }
        redrives += 1;
        let answered = submit_answer(&mut host, &session, &call)?;
        if redrives > MAX_REDRIVES || !answered {
            // No answer on disk: this server does not poll for one. The turn is
            // durable and the record is readable, so the caller answers and
            // sends again.
            break (outcome, Some(call), final_message);
        }
    };
    drop(host);
    let waited_ms = u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX);
    let after = session.identified()?;
    let fold = Fold::of(&after.events);
    let cursor = fold.events.saturating_sub(1);
    let state = if awaiting.is_some() {
        "awaiting_approval"
    } else {
        fold.record_state()
    };
    let settled = awaiting.is_none() && fold.open_turn.is_none();
    write_state(
        &session,
        state,
        awaiting.as_ref().map(|call| call.call_id.as_str()),
    );
    let answer = json!({
        "session_id": session.id,
        "input_id": input_id,
        "replayed": false,
        "record_path": session.events().display().to_string(),
        "state": state,
        "settled": settled,
        "until": until.as_str(),
        "outcome": outcome_name(outcome),
        "censored": fold.censored,
        "final_message": final_message,
        "turns": fold.turns,
        "events": fold.events,
        "event_cursor": cursor,
        "waited_ms": waited_ms,
        "wait_bound_ms": SEND_WAIT_MS,
        "awaiting": awaiting.as_ref().map(asked_json),
        "redrives": redrives,
    });
    let text = match (settled, outcome_name(outcome)) {
        (true, "complete") => {
            format!("settled · complete · {cursor} event(s) · cursor {cursor} · {waited_ms} ms")
        }
        (true, other) => format!("settled · {other} · {cursor} event(s) · cursor {cursor}"),
        _ => format!(
            "running · {cursor} event(s) · cursor {cursor} · {waited_ms} ms under a \
             {SEND_WAIT_MS} ms bound; read the rest with session_events"
        ),
    };
    Ok((answer, text))
}

/// What a caller asked `session_send` to wait under.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Until {
    Settle,
    Approval,
}

impl Until {
    fn as_str(self) -> &'static str {
        match self {
            Self::Settle => "settle",
            Self::Approval => "approval",
        }
    }
}

/// Drive the one loop over an already-claimed input under the wall-clock bound,
/// with the same `RunConfig` T1's `drive_turn` builds — including the shared
/// `DEFAULT_SYSTEM_PROMPT`. `until: "approval"` is honoured by the caller: it
/// drives to the first decision and stops there, which is the loop's own
/// cancellation-free way of not waiting.
fn drive<P: providers::ChatProvider>(
    host: &mut SessionHost,
    model: &str,
    input: TurnInput,
    prior: &[providers::WireMessage],
    provider: &mut P,
) -> Result<(SessionOutcome, String, u64), String> {
    let config = model_loop::RunConfig {
        model: providers::ModelRef::parse(model)
            .map_err(|error| format!("session_send: model `{model}`: {error}"))?,
        system_prompt: Some(DEFAULT_SYSTEM_PROMPT.into()),
    };
    let mut limits = model_loop::LoopLimits::from_env();
    limits.wall_clock_deadline = Some(Instant::now() + Duration::from_millis(SEND_WAIT_MS));
    let result = model_loop::run_session_with_prior_turns(
        host,
        provider,
        input,
        &config,
        &limits,
        &Default::default(),
        prior,
    )
    .map_err(|error| format!("session_send: {error}"))?;
    Ok((result.outcome, result.final_message, result.turns))
}

fn outcome_name(outcome: SessionOutcome) -> &'static str {
    match outcome {
        SessionOutcome::Complete => "complete",
        SessionOutcome::Error => "error",
        SessionOutcome::Cancelled => "cancelled",
    }
}

/// The channel's answer source for one session, T1's `answer_source`
/// (`session_cmd_awaiting.rs:230`): on every ask, the operator's recorded
/// verdict for the exact `call_id` being decided, or `None` while nobody has
/// answered it. One read of the answers record per ask — never a poll, and never
/// a wait, because the armed wait is zero.
///
/// **Only an unanswered ask reaches here**, and that is a property of the
/// channel, not of this closure: W47/T3's suspended verdict path drains the
/// answer queue when it wakes (`operator_channel.rs`, `await_answer`), so a
/// verdict an in-flight ask already consumed cannot answer the next one. A
/// stale `allow` row therefore never widens a later ask of its own name.
/// The verdict one answer row carries. T1's `verdict_of`
/// (`session_cmd_awaiting.rs:131`): a zero-turn window grants nothing, so the
/// call is allowed for itself alone rather than granted a window that cannot
/// exist, and a refusal carries the operator's own reason. Pure over the row, so
/// the armed source below and the redrive's `submit_answer` read one answer the
/// same way.
pub(super) fn verdict_of(row: &Value) -> telos_agent::host::OperatorVerdict {
    let target = row
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let grant = row.get("window").and_then(Value::as_u64).and_then(|turns| {
        telos_agent::seam::GrantWindow::new(target, turns)
            .map(|window| telos_agent::host::OperatorVerdict::Grant { window })
    });
    if row.get("verdict").and_then(Value::as_str) == Some("allow") {
        grant.unwrap_or_else(|| telos_agent::host::OperatorVerdict::Allow {
            target: target.to_string(),
        })
    } else {
        telos_agent::host::OperatorVerdict::Deny(
            row.get("reason")
                .and_then(Value::as_str)
                .unwrap_or("denied by the operator")
                .to_string(),
        )
    }
}

#[allow(clippy::type_complexity, reason = "the channel's answer-source shape")]
fn answer_source(
    session: &Session,
) -> Box<
    dyn FnMut(&telos_agent::host::PendingRequest) -> Option<telos_agent::host::OperatorVerdict>
        + Send,
> {
    let session = session.clone();
    Box::new(move |request: &telos_agent::host::PendingRequest| {
        answer_for(&session, request.call_id())
            .ok()
            .flatten()
            .map(|row| verdict_of(&row))
    })
}

/// The decision this turn left owed, read from the operator channel's OWN
/// settled decisions ([`SessionHost::decisions`], `DecidedBy::NoAnswer`), not
/// from a log substring, and matched against the record's own pending call.
/// T1's `awaiting_decision` (`session_cmd_awaiting.rs:247`).
///
/// **`NoAnswer` is the absent verdict, armed or not** — an empty queue and an
/// exhausted wait are the same class (`operator_channel.rs`, `verdict`), which is
/// what makes one arm here correct for both. `DecidedBy::Operator` is
/// deliberately not matched: an operator's own `deny` is a decision that was made,
/// not one that is owed. What the arming changes is not this classification but
/// whether the ask could have been ALLOWED: unarmed, the queue is empty whatever
/// `answers.jsonl` says, so the denial text read as an empty queue and no
/// recorded answer could decide a later ask.
fn awaiting_call<'a>(host: &SessionHost, fold: &'a Fold) -> Option<&'a Asked> {
    let call_id =
        host.decisions()
            .into_iter()
            .rev()
            .find_map(|decision| match decision.outcome() {
                telos_agent::host::Outcome::Denied {
                    decided_by: telos_agent::host::DecidedBy::NoAnswer,
                    ..
                } => Some(decision.call_id().to_string()),
                _ => None,
            })?;
    pending_call(fold).filter(|call| call.call_id == call_id)
}
