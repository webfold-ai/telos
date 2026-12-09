//! Fork from message N: reconstruct a new session from the parent record at a
//! message boundary, with lineage.
//!
//! Fork reads the same record as resume and replay (`docs/ARCHITECTURE.md`
//! §1.4). It copies the parent events up to and including message N (plus that
//! message's tool call/result completion), renumbers them into a fresh log,
//! stamps the new `session_id`, and records a `forked` lineage event naming
//! the parent and the boundary. Copied claims keep their claim ids and inputs,
//! so `fold(fork)` is fold-identical to `fold(parent prefix)` — the
//! exactly-once invariant survives the copy.
//!
//! Fork is a pure function of the already-read events: appending more events
//! to the live parent log after the fork cannot change the fork's hash.

use serde_json::{json, Value};

use super::fold::{fold, fold_hash, FoldError};

/// A message boundary: the 1-based assistant-message ordinal, the original
/// event seq it ends at, and its index in the event slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Boundary {
    pub message: u64,
    pub seq: u64,
    pub index: usize,
}

/// The reconstructed fork log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkPlan {
    pub events: Vec<Value>,
    pub boundary: Boundary,
    pub parent_session: String,
    /// The parent run id sourced from the `clock_anchor` governing the
    /// boundary, or `None` when the record carries no anchor. Never derived
    /// from `parent_session`: a session id is not a run id.
    pub parent_run_id: Option<String>,
    pub session_id: String,
    /// The fold hash of the fork log — equal to the fold hash of the parent
    /// prefix up to the boundary.
    pub fold_hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForkError {
    /// No assistant message with the requested ordinal.
    MessageNotFound { message: u64 },
    /// The record has no `session_started` to name as parent.
    NoSessionStarted,
    /// The boundary event has no `seq`. The typed writer always stamps one, so
    /// a missing `seq` is a malformed record: refuse rather than default
    /// (`docs/PROOF.md`: unknown is not zero).
    MissingSeq { index: usize },
    /// The folded prefix violates the exactly-once invariant.
    Fold(FoldError),
}

impl std::fmt::Display for ForkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ForkError::MessageNotFound { message } => {
                write!(f, "no assistant message {message} in the record")
            }
            ForkError::NoSessionStarted => write!(f, "record has no session_started event"),
            ForkError::MissingSeq { index } => {
                write!(f, "boundary event at index {index} has no seq")
            }
            ForkError::Fold(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ForkError {}

/// Find the boundary after the N-th (1-based) assistant message: the message
/// itself plus the immediately following tool call/results for that message.
pub fn message_boundary(events: &[Value], message: u64) -> Result<Boundary, ForkError> {
    let mut seen = 0u64;
    let mut found: Option<usize> = None;
    for (i, e) in events.iter().enumerate() {
        if e.get("type").and_then(Value::as_str) == Some("assistant_message") {
            seen += 1;
            if seen == message {
                found = Some(i);
            }
        }
    }
    let start = found.ok_or(ForkError::MessageNotFound { message })?;
    let mut end = start;
    while end + 1 < events.len()
        && matches!(
            events[end + 1].get("type").and_then(Value::as_str),
            Some("tool_call_requested") | Some("tool_result_appended")
        )
    {
        end += 1;
    }
    // No silent default: the typed writer always stamps `seq`, so a missing
    // one is a malformed record, not "index N".
    let seq = events[end]
        .get("seq")
        .and_then(Value::as_u64)
        .ok_or(ForkError::MissingSeq { index: end })?;
    Ok(Boundary {
        message,
        seq,
        index: end,
    })
}

/// Reconstruct a fork from message `message` into session `session_id`.
pub fn fork_plan(events: &[Value], message: u64, session_id: &str) -> Result<ForkPlan, ForkError> {
    let boundary = message_boundary(events, message)?;
    let parent_session = events
        .iter()
        .find(|e| e.get("type").and_then(Value::as_str) == Some("session_started"))
        .and_then(|e| e.get("session_id").and_then(Value::as_str))
        .ok_or(ForkError::NoSessionStarted)?
        .to_string();
    // The parent *run* identity: the `clock_anchor` (W24) governing the
    // boundary. Absent anchor => absent run id; never fall back to the
    // session id.
    let parent_run_id = governing_run_id(events, &boundary);

    let mut plan: Vec<Value> = Vec::with_capacity(boundary.index + 2);
    for event in &events[..=boundary.index] {
        let mut copy = event.clone();
        if copy.get("type").and_then(Value::as_str) == Some("session_started") {
            copy["session_id"] = json!(session_id);
        }
        plan.push(copy);
    }
    // Lineage immediately after the (new) session_started. `parent_run_id` is
    // only written when a real run anchor exists: an omitted field is
    // "unknown", a session id would be a fabricated run identity.
    let mut forked = json!({
        "v": 1,
        "type": "forked",
        "parent_session": parent_session,
        "at_seq": boundary.seq,
        "at_message": message,
    });
    if let Some(run_id) = &parent_run_id {
        forked["parent_run_id"] = json!(run_id);
    }
    plan.insert(1.min(plan.len()), forked);
    for (i, event) in plan.iter_mut().enumerate() {
        event["seq"] = json!(i as u64);
    }

    let folded = fold(&plan).map_err(ForkError::Fold)?;
    Ok(ForkPlan {
        fold_hash: fold_hash(&folded),
        events: plan,
        boundary,
        parent_session,
        parent_run_id,
        session_id: session_id.to_string(),
    })
}

/// The run identity governing `boundary`: the `run_id` of the most recent
/// `clock_anchor` at or before the boundary (W24). `None` when the record has
/// no anchor — unknown, never a session id.
pub fn governing_run_id(events: &[Value], boundary: &Boundary) -> Option<String> {
    events[..=boundary.index]
        .iter()
        .rev()
        .find(|e| e.get("type").and_then(Value::as_str) == Some("clock_anchor"))
        .and_then(|e| e.get("run_id").and_then(Value::as_str))
        .map(str::to_string)
}

/// The fold hash of the parent prefix up to (and including) the boundary.
/// `fork_plan` MUST equal this: identical inputs, fold-identical state.
pub fn prefix_fold_hash(events: &[Value], message: u64) -> Result<String, ForkError> {
    let boundary = message_boundary(events, message)?;
    let folded = fold(&events[..=boundary.index]).map_err(ForkError::Fold)?;
    Ok(fold_hash(&folded))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parent() -> Vec<Value> {
        vec![
            json!({"v":1,"seq":0,"type":"session_started","session_id":"parent",
                   "model":"mock/recorded","approval":"sovereign","toolset":"coding"}),
            json!({"v":1,"seq":1,"type":"inbox_claimed","claim_id":"a",
                   "input":{"kind":"user","text":"one"}}),
            json!({"v":1,"seq":2,"type":"turn_started","turn":0,
                   "input":{"kind":"user","text":"one"}}),
            json!({"v":1,"seq":3,"type":"assistant_message","turn":0,"content":"first"}),
            json!({"v":1,"seq":4,"type":"tool_call_requested","turn":0,"call_id":"c1",
                   "name":"write","args":{}}),
            json!({"v":1,"seq":5,"type":"tool_result_appended","turn":0,"call_id":"c1",
                   "ok":true,"output":"wrote","error":null}),
            json!({"v":1,"seq":6,"type":"assistant_message","turn":0,"content":"second"}),
        ]
    }

    #[test]
    fn fork_at_message_one_is_fold_identical_to_the_parent_prefix() {
        let events = parent();
        let plan = fork_plan(&events, 1, "child").unwrap();
        assert_eq!(plan.boundary.seq, 5, "message 1 plus its tool results");
        assert_eq!(plan.parent_session, "parent");
        assert_eq!(plan.events[0]["session_id"], "child");
        assert_eq!(plan.events[1]["type"], "forked");
        assert_eq!(
            plan.fold_hash,
            prefix_fold_hash(&events, 1).unwrap(),
            "fork must be fold-identical to the parent prefix"
        );
        // The forked lineage names the parent and boundary.
        assert_eq!(plan.events[1]["at_seq"], 5);
        assert_eq!(plan.events[1]["at_message"], 1);
        // Exactly-once survives: one acked input, no pending.
        let folded = fold(&plan.events).unwrap();
        assert_eq!(folded.acked.len(), 1);
        assert!(folded.pending.is_empty());
    }

    #[test]
    fn appending_to_the_parent_after_the_fork_does_not_change_it() {
        let mut events = parent();
        let plan = fork_plan(&events, 2, "child").unwrap();
        let before = plan.fold_hash.clone();
        // The parent keeps running: another input, ack and message.
        events.push(json!({"v":1,"seq":7,"type":"inbox_claimed","claim_id":"b",
                           "input":{"kind":"user","text":"two"}}));
        events.push(json!({"v":1,"seq":8,"type":"turn_started","turn":1,
                           "input":{"kind":"user","text":"two"}}));
        events.push(json!({"v":1,"seq":9,"type":"assistant_message","turn":1,"content":"third"}));
        assert_eq!(plan.fold_hash, before, "a fork is a fixed snapshot");
        // and the fork does not contain message 3
        assert!(plan.events.iter().all(|e| e["content"] != "third"));
    }

    #[test]
    fn missing_message_is_typed_not_panicked() {
        assert_eq!(
            message_boundary(&parent(), 9),
            Err(ForkError::MessageNotFound { message: 9 })
        );
    }

    /// A parent record anchored by W24's `clock_anchor`.
    fn anchored_parent() -> Vec<Value> {
        let mut events = parent();
        events.insert(
            0,
            json!({"v":1,"seq":0,"type":"clock_anchor","run_id":"run-42",
                   "boot_id":"boot-1","mono_origin_us":0,"boot_origin_us":0,
                   "wall_origin_unix_ms":0,"mono_source":"test"}),
        );
        for (i, event) in events.iter_mut().enumerate() {
            event["seq"] = json!(i as u64);
        }
        events
    }

    /// Fix 1 (review F2): the lineage MUST NOT fabricate a run id from a
    /// session id. With a real `clock_anchor` it uses the recorded run id;
    /// without one the field is omitted.
    #[test]
    fn fork_never_invents_a_run_id() {
        let anchored = anchored_parent();
        let plan = fork_plan(&anchored, 1, "child").unwrap();
        assert_eq!(plan.parent_run_id.as_deref(), Some("run-42"));
        assert_eq!(plan.events[1]["parent_run_id"], "run-42");
        assert_ne!(
            plan.events[1]["parent_run_id"], "parent",
            "a session id MUST NOT be used as a run id"
        );

        // No anchor (legacy / anchor never landed): absent, not aliased.
        let plan = fork_plan(&parent(), 1, "child").unwrap();
        assert_eq!(plan.parent_run_id, None);
        assert!(
            plan.events[1].get("parent_run_id").is_none(),
            "the field must be omitted, never fabricated: {}",
            plan.events[1]
        );
    }

    /// Fix 5 (review F8): a boundary event without `seq` is a typed refusal,
    /// never a silent `index as seq` default.
    #[test]
    fn boundary_without_seq_is_typed_not_defaulted() {
        let events = vec![
            json!({"v":1,"seq":0,"type":"session_started","session_id":"p",
                   "model":"mock/recorded","approval":"sovereign","toolset":"coding"}),
            json!({"v":1,"type":"assistant_message","turn":0,"content":"first"}),
        ];
        assert_eq!(
            message_boundary(&events, 1),
            Err(ForkError::MissingSeq { index: 1 })
        );
    }

    /// The governing run is the anchor at or before the boundary, not the last
    /// anchor in the whole record (a later run must not bleed into the fork).
    #[test]
    fn governing_run_is_the_anchor_before_the_boundary() {
        let mut events = anchored_parent();
        // Append a second run anchor and a later message.
        let n = events.len() as u64;
        events.push(
            json!({"v":1,"seq":n,"type":"clock_anchor","run_id":"run-99",
                           "boot_id":"boot-2","mono_origin_us":0,"boot_origin_us":0,
                           "wall_origin_unix_ms":0,"mono_source":"test"}),
        );
        events.push(json!({"v":1,"seq":n+1,"type":"assistant_message","turn":1,"content":"later"}));
        let plan = fork_plan(&events, 1, "child").unwrap();
        assert_eq!(
            plan.parent_run_id.as_deref(),
            Some("run-42"),
            "the fork at message 1 belongs to the first run"
        );
    }
}
