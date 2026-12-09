//! INTENT-P1-T3b — the prior-turn context seed: a verified record's
//! conversation projected onto the wire conversation, and bounded by a
//! constant rather than by the record's length.
//!
//! Three decisions live here and nothing else: what a record projects to
//! ([`project_prior_turns`]), where the projected vector is cut
//! ([`bound_prior_turns`]), and what a slice that ended CENSORED projects to for
//! the next slice of a long task ([`project_continuation`]). The loop's wiring —
//! where the seed is spliced between the frozen prefix and this turn's input, and
//! the ladder that later compacts it — stays in `model_loop.rs`, which re-exports
//! every public item, so every path above the split is unchanged.

use super::tool_wire;
use crate::providers::{WireMessage, WireToolCall};
use crate::types::{AgentError, CensorReason, Event, EventKind, TurnInput, TurnStarted};

/// The prior-turn seed cap: at most this many wire messages, so a re-driven
/// turn's context is bounded by a constant, not the record's length.
pub const PRIOR_TURN_MESSAGE_CAP: usize = 24;

/// The continuation seed cap: at most this many wire messages, the task-state
/// block included.
pub const CONTINUATION_MESSAGE_CAP: usize = 8;

/// The continuation task-state cap, in BYTES of the assembled block. It is a
/// separate bound from [`CONTINUATION_MESSAGE_CAP`]: eight small messages and one
/// 1.6 KB block are independent, so neither implies the other.
pub const CONTINUATION_STATE_BYTES: usize = 1_600;

/// The cap on ONE quoted field (`task:`, one effect's result, `last:`), in
/// characters. Every field is bounded by this before the block's own byte budget
/// is applied, so one 50 KB tool output cannot crowd out the rest.
pub const CONTINUATION_QUOTE_CHARS: usize = 240;

/// Project a verified record's prior turns onto the wire conversation, so a
/// continued turn's request carries the exchange before it and not only its own
/// prompt. The record is the source of truth, not an in-memory accumulator:
/// `TurnStarted` user inputs, `AssistantMessage` bodies, `ToolCallRequested`
/// calls and `ToolResultAppended` results, in log order — nothing else is
/// conversation, so claims, outcomes, emissions and folds never enter the wire.
///
/// Dropped, stated: a `ToolCallRequested` with no preceding `AssistantMessage`
/// and any `ToolResultAppended` for the same `call_id` (a `tool` message whose
/// `tool_call_id` matches no projected call is a wire violation, and dropping
/// the pair is the only sound omission); a provider's `provider_extra`, which the
/// record does not carry, so a projected call has `None`; `Steer`, `Scheduled`,
/// `ChildEvent`, `Cancel` and `ModelSwitch`, which are loop control and not user
/// text; and the record's system prompt and instructions, re-derived by the
/// frozen prefix.
///
/// Settled, stated: the wire requires every assistant `tool_calls` entry to be
/// answered by a `tool` message. A turn that ended between the call row and its
/// result row — a crash, a cancel, a lapsed attempt — leaves a call unanswered,
/// and projecting it verbatim is a conversation a provider refuses. The
/// projection appends one SYNTHETIC `tool` result per unanswered call, marked as
/// such, so the record keeps the truth (a call with no result) and the wire stays
/// well-formed.
///
/// Compaction boundary: the seeded vector is at most
/// [`PRIOR_TURN_MESSAGE_CAP`] messages, the marker included; the cut is the
/// earliest turn boundary — an index whose role is `user` — whose surviving
/// suffix still fits ([`bound_prior_turns`]). A `user` index carries no
/// `tool_call_id` and every tool result of the turn it opens follows it, so a cut
/// there cannot orphan a tool result. What is dropped is replaced by ONE `user`
/// marker naming the count, so a truncated history is never indistinguishable
/// from a short one. The seed then enters the loop's own ladder at the first step
/// boundary — inside the pruneable suffix, not `protected_prefix_len` — so a
/// history over [`super::COMPACTION_THRESHOLD_TOKENS`] is compacted there,
/// recording a `Compaction` event.
pub fn project_prior_turns(events: &[Event]) -> Result<Vec<WireMessage>, AgentError> {
    Ok(bound_prior_turns(conversation(events)?))
}

/// The record's conversation, UNBOUNDED: the four conversation event kinds in
/// log order, exactly as [`project_prior_turns`] projected them before any cut.
/// The cut belongs to the caller, so the prior-turn seed and the continuation
/// seed read ONE projection instead of two.
fn conversation(events: &[Event]) -> Result<Vec<WireMessage>, AgentError> {
    let mut messages: Vec<WireMessage> = Vec::new();
    // The projected `AssistantMessage` a `ToolCallRequested` attaches to; none
    // between turns.
    let mut open_assistant: Option<usize> = None;
    for event in events {
        match &event.kind {
            EventKind::TurnStarted(TurnStarted {
                input: TurnInput::User { text },
                ..
            }) => {
                messages.push(plain_wire("user", text.clone()));
                open_assistant = None;
            }
            EventKind::AssistantMessage(assistant) => {
                messages.push(plain_wire("assistant", assistant.content.clone()));
                open_assistant = Some(messages.len() - 1);
            }
            EventKind::ToolCallRequested(call) => {
                if let Some(index) = open_assistant {
                    messages[index].tool_calls.push(WireToolCall {
                        call_id: call.call_id.clone(),
                        name: call.name.clone(),
                        args: call.args.to_string(),
                        provider_extra: None,
                    });
                }
            }
            EventKind::ToolResultAppended(result) => {
                // `tool_wire` is the frozen append format, so a projected result
                // is byte-identical to the message the recorded turn sent.
                let projected = messages
                    .iter()
                    .any(|m| m.tool_calls.iter().any(|c| c.call_id == result.call_id));
                if projected {
                    messages.push(tool_wire(&crate::types::ToolResult {
                        call_id: result.call_id.clone(),
                        ok: result.ok,
                        output: result.output.clone(),
                        error: result.error.clone(),
                    })?);
                }
            }
            _ => {}
        }
    }
    settle_unanswered_calls(&messages)
}

/// The reason on a settlement the record never recorded. `ToolResult::wire`
/// renders `error` and drops `output` when `ok` is false, so the marker lives
/// here — a projected settlement can never be read as a real tool result.
pub(crate) const UNSETTLED_REASON: &str =
    "(synthetic) unsettled_call: no result was recorded; the turn ended before this call settled";

/// Append one synthetic `tool` result after every assistant message carrying a
/// call the record never answered, so the projected conversation stays
/// wire-valid. A synthetic result is inserted IMMEDIATELY after its call, not
/// appended at the end, because the wire pairs a `tool` message with the
/// assistant message that precedes it. `O(messages × calls)`; a record is bounded
/// by the prior-turn caps above.
fn settle_unanswered_calls(messages: &[WireMessage]) -> Result<Vec<WireMessage>, AgentError> {
    let mut settled: Vec<WireMessage> = Vec::with_capacity(messages.len());
    for (index, message) in messages.iter().enumerate() {
        settled.push(message.clone());
        for call in &message.tool_calls {
            let answered = messages[index + 1..]
                .iter()
                .any(|m| m.tool_call_id.as_deref() == Some(call.call_id.as_str()));
            if answered {
                continue;
            }
            settled.push(tool_wire(&crate::types::ToolResult::denied(
                &call.call_id,
                UNSETTLED_REASON,
            ))?);
        }
    }
    Ok(settled)
}

/// One wire message carrying only role and text: a user input, an assistant body, or the marker.
fn plain_wire(role: &str, content: String) -> WireMessage {
    WireMessage {
        role: role.into(),
        content,
        tool_calls: Vec::new(),
        tool_call_id: None,
    }
}

/// The compaction boundary: the seeded vector is at most
/// [`PRIOR_TURN_MESSAGE_CAP`] messages, the marker included. The cut is the
/// EARLIEST turn boundary (`user` index) whose surviving suffix still fits, so the
/// kept span is the largest that does. `conversation::choose_suffix_cut` answers
/// the opposite query — the latest safe cut no *later* than a target — and cannot
/// bound the RESULT: that rule overshoots the cap by up to one turn, and one turn
/// is not a constant. This scan reads wire role strings only, so it is a named
/// trust boundary as in `WireCompactStep::digest_oldest`, and has no
/// `#[pure_core]` counterpart (recorded as a residual).
fn bound_prior_turns(mut messages: Vec<WireMessage>) -> Vec<WireMessage> {
    let total = messages.len();
    if total <= PRIOR_TURN_MESSAGE_CAP {
        return messages;
    }
    let safe: Vec<bool> = messages.iter().map(|m| m.role == "user").collect();
    // `kept + 1 (the marker) <= cap` puts the cut at or after this index.
    let floor = total + 1 - PRIOR_TURN_MESSAGE_CAP;
    // A record whose newest turn alone exceeds the cap has no boundary in range:
    // it is kept WHOLE and the cap is then not met — reported, never claimed as
    // satisfied. The token ladder is the operative bound there.
    let Some(cut) = (floor..total).find(|index| safe[*index]) else {
        return messages;
    };
    messages.drain(..cut);
    let marker = format!("[compacted: {cut} prior-turn messages coalesced]");
    messages.insert(0, plain_wire("user", marker));
    messages
}

// --------------------------------------------------------------- continuation

/// Project a CENSORED slice's verified record into a CONTINUATION seed: one
/// bounded task-state block, then the newest whole turns.
///
/// The prior-turn seed is a COUNT. When the bounded window discards the head of a
/// long lane, the next slice learns how many messages went and nothing about
/// them; a slice cut at the model-call ceiling therefore resumes with no task
/// state and redoes effects it had already completed. This projection carries
/// three things instead:
///
/// - `task:` — the newest `TurnStarted` user text: the instruction the censored
///   slice was executing;
/// - the effect ledger — every `ToolCallRequested` paired with its
///   `ToolResultAppended`, in completion order, as `name#call_id ok|err` with the
///   result's own text quoted to [`CONTINUATION_QUOTE_CHARS`]; then every
///   requested call with NO result, which may be half-applied and is never
///   reported as completed;
/// - `last:` — the newest non-empty `AssistantMessage` body: the position the
///   slice was at when it stopped.
///
/// Bounded twice, and the shortfall stated rather than silent. The block is at
/// most [`CONTINUATION_STATE_BYTES`] bytes: each quoted field is capped at
/// [`CONTINUATION_QUOTE_CHARS`] characters first, then the OLDEST ledger entries
/// are dropped until the block fits, so the newest working context survives and
/// the section headers name how many entries were dropped. The seed is at most
/// [`CONTINUATION_MESSAGE_CAP`] messages, the block included; when no `user`
/// boundary is in range for the tail, the tail is dropped WHOLE and the block
/// carries the state alone — never a partial exchange.
///
/// Tool pairing, the wire's own requirement: the block is a `user` message with
/// no `tool_calls`, so it introduces no `tool` message that could be orphaned,
/// and the retained tail is cut at a `user` boundary by the rule
/// [`bound_prior_turns`] already states, so a call and its result are kept or
/// dropped together.
///
/// Complexity: `O(b)` over the record's bytes `b` for the conversation, the
/// ledger and the quoted fields, plus the render loop of [`render_block`] —
/// `O(e)` per pass for `e` ledger entries, and one pass per entry the block is
/// over the byte cap by. The seed's size is constant either way.
pub fn project_continuation(events: &[Event]) -> Result<Vec<WireMessage>, AgentError> {
    let projected = conversation(events)?;
    let (dropped, tail) = bound_continuation_tail(projected.len(), projected);
    let Some(block) = continuation_state(events, dropped) else {
        // A record with nothing to carry — no task text, no body, no effect, no
        // discarded span — seeds nothing, so the fresh path stays byte-identical.
        return Ok(Vec::new());
    };
    let mut messages = Vec::with_capacity(tail.len() + 1);
    messages.push(plain_wire("user", block));
    messages.extend(tail);
    Ok(messages)
}

/// Cut the conversation for the continuation tail and report how many messages
/// the task-state block accounts for. The cap leaves room for that block; the cut
/// is the earliest `user` boundary whose surviving suffix fits, exactly as
/// [`bound_prior_turns`] cuts. No boundary in range ⇒ the tail goes whole,
/// because a partial exchange orphans a tool result.
fn bound_continuation_tail(
    total: usize,
    mut messages: Vec<WireMessage>,
) -> (usize, Vec<WireMessage>) {
    let cap = CONTINUATION_MESSAGE_CAP.saturating_sub(1);
    if total <= cap {
        return (0, messages);
    }
    let safe: Vec<bool> = messages.iter().map(|m| m.role == "user").collect();
    let floor = total - cap;
    let Some(cut) = (floor..total).find(|index| safe[*index]) else {
        return (total, Vec::new());
    };
    messages.drain(..cut);
    (cut, messages)
}

/// The task-state block: the marker naming the censor and the discarded span, the
/// standing task, the effect ledger and the last body. `None` when the record
/// carries none of them.
fn continuation_state(events: &[Event], dropped: usize) -> Option<String> {
    let task = events.iter().rev().find_map(|e| match &e.kind {
        EventKind::TurnStarted(TurnStarted {
            input: TurnInput::User { text },
            ..
        }) => Some(text.clone()),
        _ => None,
    });
    let last = events.iter().rev().find_map(|e| match &e.kind {
        EventKind::AssistantMessage(assistant) if !assistant.content.is_empty() => {
            Some(assistant.content.clone())
        }
        _ => None,
    });
    let (settled, unsettled) = effect_ledger(events);
    if task.is_none() && last.is_none() && settled.is_empty() && unsettled.is_empty() {
        return None;
    }
    let marker = format!(
        "[continuation: previous slice ended {}{}]",
        censor_label(events),
        drop_label(dropped)
    );
    let mut fixed = Vec::new();
    if let Some(text) = &task {
        fixed.push(format!("task: {}", quote(text, CONTINUATION_QUOTE_CHARS)));
    }
    if let Some(text) = &last {
        fixed.push(format!("last: {}", quote(text, CONTINUATION_QUOTE_CHARS)));
    }
    let totals = (settled.len(), unsettled.len());
    // One list, oldest first: settled, then the calls with no result. The cut
    // drops from the front, so the oldest COMPLETED effect goes first and the
    // possibly-half-applied ones go last.
    let entries: Vec<String> = settled.into_iter().chain(unsettled).collect();
    Some(render_block(&marker, &fixed, &entries, totals))
}

/// Render the block, dropping the oldest ledger entries until it fits
/// [`CONTINUATION_STATE_BYTES`]. Exact, with no reserved slack: each pass drops
/// one entry, so the loop terminates. A ledger whose fixed lines alone exceed the
/// cap is returned as it stands — the same reported-not-satisfied shape as
/// [`bound_prior_turns`], which cannot meet its cap for one oversized turn.
fn render_block(
    marker: &str,
    fixed: &[String],
    entries: &[String],
    (settled_total, unsettled_total): (usize, usize),
) -> String {
    // `from` counts the entries DROPPED, so it starts at zero (keep everything) and
    // rises one entry at a time; `entries.len()` keeps nothing and terminates.
    let mut from = 0usize;
    while from < entries.len() {
        let kept: usize = entries[from..].iter().map(|l| l.len() + 1).sum();
        if fixed_bytes(marker, fixed, settled_total, unsettled_total, from) + kept
            <= CONTINUATION_STATE_BYTES
        {
            break;
        }
        from += 1;
    }
    let mut block = String::new();
    block.push_str(marker);
    block.push('\n');
    for line in fixed {
        block.push_str(line);
        block.push('\n');
    }
    push_section(
        &mut block,
        "settled effects",
        settled_total.saturating_sub(from),
        settled_total,
        "oldest first",
    );
    push_section(
        &mut block,
        "unsettled effects",
        unsettled_total.saturating_sub(from.saturating_sub(settled_total)),
        unsettled_total,
        "requested, no result recorded",
    );
    for line in &entries[from..] {
        block.push_str(line);
        block.push('\n');
    }
    block
}

/// The block's byte cost at a given cut, so the render loop measures instead of
/// guessing: the marker, the fixed lines and both section headers.
fn fixed_bytes(
    marker: &str,
    fixed: &[String],
    settled_total: usize,
    unsettled_total: usize,
    from: usize,
) -> usize {
    let mut bytes = marker.len() + 1;
    bytes += fixed.iter().map(|l| l.len() + 1).sum::<usize>();
    bytes += section_bytes(
        "settled effects",
        settled_total.saturating_sub(from),
        settled_total,
    );
    bytes += section_bytes(
        "unsettled effects",
        unsettled_total.saturating_sub(from.saturating_sub(settled_total)),
        unsettled_total,
    );
    bytes
}

fn section_bytes(label: &str, shown: usize, total: usize) -> usize {
    format!("{label}: showing {shown} of {total} (oldest first)\n").len()
}

fn push_section(block: &mut String, label: &str, shown: usize, total: usize, note: &str) {
    if total == 0 {
        return;
    }
    block.push_str(&format!("{label}: showing {shown} of {total} ({note})\n"));
}

/// The record's effects in completion order: `(settled, unsettled)`, each line
/// `name#call_id ok|err <quoted result>`. One pass to index the requests, one to
/// collect the results and one to name what is left open: `O(events)` time and
/// one map entry per requested call.
fn effect_ledger(events: &[Event]) -> (Vec<String>, Vec<String>) {
    let mut names: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for event in events {
        if let EventKind::ToolCallRequested(call) = &event.kind {
            names
                .entry(call.call_id.as_str())
                .or_insert(call.name.as_str());
        }
    }
    let mut settled: Vec<String> = Vec::new();
    let mut answered: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for event in events {
        if let EventKind::ToolResultAppended(result) = &event.kind {
            // A result no request named is not an effect this record performed:
            // the pairing is dropped, as `project_prior_turns` drops it.
            let Some(name) = names.get(result.call_id.as_str()).copied() else {
                continue;
            };
            let body = if result.ok {
                format!("ok {}", quote(&result.output, CONTINUATION_QUOTE_CHARS))
            } else {
                let error = result
                    .error
                    .as_deref()
                    .filter(|text| !text.is_empty())
                    .unwrap_or("(no message)");
                format!("err {}", quote(error, CONTINUATION_QUOTE_CHARS))
            };
            settled.push(format!("{name}#{} {body}", result.call_id));
            answered.insert(result.call_id.as_str());
        }
    }
    let unsettled = events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::ToolCallRequested(call) if !answered.contains(call.call_id.as_str()) => {
                Some(format!(
                    "{}#{} requested, no result recorded",
                    call.name, call.call_id
                ))
            }
            _ => None,
        })
        .collect();
    (settled, unsettled)
}

/// The censor that ended the slice, or `unfinished` when the newest turn closed
/// with an error and wrote no censor row. Named by a `match` over the three
/// reasons, so a fourth one breaks this build instead of printing a debug name.
fn censor_label(events: &[Event]) -> &'static str {
    let reason = events.iter().rev().find_map(|e| match &e.kind {
        EventKind::Censored(censored) => Some(censored.reason),
        _ => None,
    });
    match reason {
        Some(CensorReason::WallClockDeadline) => "at the wall-clock deadline",
        Some(CensorReason::ModelCallCeiling) => "at the model-call ceiling",
        Some(CensorReason::ManualCancel) => "cancelled by the operator",
        None => "unfinished",
    }
}

/// The discarded span, named on the marker line so the block is never read as the
/// whole of what the slice knew.
fn drop_label(dropped: usize) -> String {
    if dropped == 0 {
        String::new()
    } else {
        format!("; {dropped} earlier wire messages coalesced into this block")
    }
}

/// One field quoted to at most `cap` CHARACTERS, cut at a character boundary and
/// naming what it dropped, so a truncated fact is never read as the whole one.
/// `O(text)`.
fn quote(text: &str, cap: usize) -> String {
    let count = text.chars().count();
    if count <= cap {
        return text.to_string();
    }
    let kept: String = text.chars().take(cap).collect();
    format!("{kept}…(+{} more chars)", count - cap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{AssistantMessage, ToolCallRequested, ToolResultAppended};

    fn ev(seq: u64, kind: EventKind) -> Event {
        Event::with_context(seq, kind, None, None)
    }

    fn user(seq: u64, text: &str) -> Event {
        ev(
            seq,
            EventKind::TurnStarted(TurnStarted {
                turn: 0,
                input: TurnInput::User { text: text.into() },
            }),
        )
    }

    fn assistant(seq: u64, content: &str) -> Event {
        ev(
            seq,
            EventKind::AssistantMessage(AssistantMessage {
                turn: 0,
                content: content.into(),
                reasoning: None,
            }),
        )
    }

    fn call(seq: u64, call_id: &str) -> Event {
        ev(
            seq,
            EventKind::ToolCallRequested(ToolCallRequested {
                turn: 0,
                call_id: call_id.into(),
                name: "write".into(),
                args: serde_json::json!({ "path": "x" }),
            }),
        )
    }

    fn result(seq: u64, call_id: &str, output: &str) -> Event {
        ev(
            seq,
            EventKind::ToolResultAppended(ToolResultAppended {
                turn: 0,
                call_id: call_id.into(),
                ok: true,
                output: output.into(),
                error: None,
            }),
        )
    }

    /// A turn that ended between the call row and its result row would project an
    /// assistant message with an unanswered tool call — a conversation a provider
    /// refuses. The projection settles it with a SYNTHETIC result, and says so.
    #[test]
    fn an_unanswered_call_is_settled_and_marked_synthetic() {
        let record = vec![user(0, "go"), assistant(1, "CALLING"), call(2, "call_1")];
        let projected = project_prior_turns(&record).expect("project");
        let roles: Vec<&str> = projected.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(roles, vec!["user", "assistant", "tool"], "{roles:?}");
        assert_eq!(projected[1].tool_calls.len(), 1);
        assert_eq!(projected[2].tool_call_id.as_deref(), Some("call_1"));
        assert!(
            projected[2].content.contains("(synthetic)"),
            "the settlement MUST be marked synthetic, got {:?}",
            projected[2].content
        );
        assert!(
            projected[2].content.contains("unsettled_call"),
            "and MUST name the cause, got {:?}",
            projected[2].content
        );
    }

    /// A call whose result IS recorded is not settled twice, and the provider
    /// sees the real result.
    #[test]
    fn a_settled_call_is_not_settled_twice() {
        let record = vec![
            user(0, "go"),
            assistant(1, "CALLING"),
            call(2, "call_1"),
            result(3, "call_1", "real-output"),
        ];
        let projected = project_prior_turns(&record).expect("project");
        let tools: Vec<&WireMessage> = projected.iter().filter(|m| m.role == "tool").collect();
        assert_eq!(tools.len(), 1, "exactly one tool message");
        assert_eq!(tools[0].content, "real-output");
    }

    /// The invariant, across both shapes: every projected call is answered
    /// exactly once, so a crash mid-turn cannot orphan one.
    #[test]
    fn every_projected_call_is_answered_exactly_once() {
        let record = vec![
            user(0, "go"),
            assistant(1, "A"),
            call(2, "call_1"),
            result(3, "call_1", "one"),
            assistant(4, "B"),
            call(5, "call_2"),
        ];
        let projected = project_prior_turns(&record).expect("project");
        let answered: Vec<&str> = projected
            .iter()
            .filter_map(|m| m.tool_call_id.as_deref())
            .collect();
        for message in &projected {
            for c in &message.tool_calls {
                let hits = answered
                    .iter()
                    .filter(|id| **id == c.call_id.as_str())
                    .count();
                assert_eq!(hits, 1, "call {} answered {hits} times", c.call_id);
            }
        }
    }
}
