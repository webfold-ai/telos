//! The canonical fold over a session log (`docs/ROADMAP.md` W04): the pure
//! reconstruction of session state from the raw record, and its hash.
//!
//! The one invariant the wave asserts: **every acked `TurnInput` appears
//! exactly once**. The fold is total and deterministic over the serialized
//! event values (as written by `telos-agent`'s JSONL writer); it never reads
//! the clock, the filesystem or map iteration order, so two folds of the same
//! record are byte-identical.
//!
//! A `TurnInput` is *acked* when a `turn_started` event carries it; a claim
//! (`inbox_claimed`) that no `turn_started` has consumed is *pending*
//! recovered work. A duplicated claim id or a second ack for one claim is a
//! structural error, not a silent second entry.

use std::collections::HashSet;
use std::fmt;

use serde_json::Value;

use super::canonical::canonical_json;
use super::hash::sha256_hex;

/// One `TurnInput` in the fold, identified by its claim when it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoldedInput {
    pub claim_id: String,
    pub input: Value,
}

/// The canonical, comparable state of a log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanonicalFold {
    /// Acked inputs in claim order; exactly one entry per acked input.
    pub acked: Vec<FoldedInput>,
    /// Claimed inputs with no ack — recovered work that MUST be re-driven.
    pub pending: Vec<FoldedInput>,
    /// Tool call ids with whether their single result was ok, in call order.
    pub tool_results: Vec<(String, bool)>,
    /// The number of events folded (complete events, torn line excluded).
    pub events: u64,
}

/// A structural violation the fold refuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FoldError {
    /// The same claim id appears twice: write-ahead idempotence was bypassed.
    DoubleClaim(String),
    /// A `turn_started` matched no outstanding claim while the log uses claims.
    UnclaimedAck { seq: u64 },
    /// Two acks carry the same explicit claim id.
    DoubleApply(String),
    /// The event is not an object or has no `seq`.
    Malformed { seq: u64 },
}

impl fmt::Display for FoldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FoldError::DoubleClaim(id) => write!(f, "double claim: {id}"),
            FoldError::UnclaimedAck { seq } => {
                write!(f, "unclaimed ack at seq {seq}: no outstanding claim")
            }
            FoldError::DoubleApply(id) => write!(f, "double apply: claim {id} acked twice"),
            FoldError::Malformed { seq } => write!(f, "malformed event at seq {seq}"),
        }
    }
}

impl std::error::Error for FoldError {}

/// Fold serialized events (one `Value` per log line) into canonical state.
pub fn fold(events: &[Value]) -> Result<CanonicalFold, FoldError> {
    let mut claims: Vec<FoldedInput> = Vec::new();
    let mut seen_claims: HashSet<String> = HashSet::new();
    let mut acked: Vec<FoldedInput> = Vec::new();
    let mut consumed: HashSet<String> = HashSet::new();
    let mut explicit_acked: HashSet<String> = HashSet::new();
    let mut tool_results: Vec<(String, bool)> = Vec::new();
    let mut has_claims = false;

    for event in events {
        let seq = event
            .get("seq")
            .and_then(Value::as_u64)
            .ok_or(FoldError::Malformed { seq: 0 })?;
        match event.get("type").and_then(Value::as_str) {
            Some("inbox_claimed") => {
                has_claims = true;
                let claim_id = event
                    .get("claim_id")
                    .and_then(Value::as_str)
                    .ok_or(FoldError::Malformed { seq })?
                    .to_string();
                if !seen_claims.insert(claim_id.clone()) {
                    return Err(FoldError::DoubleClaim(claim_id));
                }
                let input = event
                    .get("input")
                    .cloned()
                    .ok_or(FoldError::Malformed { seq })?;
                claims.push(FoldedInput { claim_id, input });
            }
            Some("turn_started") => {
                let input = event
                    .get("input")
                    .cloned()
                    .ok_or(FoldError::Malformed { seq })?;
                // Ack an explicit claim id when the event carries one.
                if let Some(id) = event.get("claim_id").and_then(Value::as_str) {
                    if !explicit_acked.insert(id.to_string()) {
                        return Err(FoldError::DoubleApply(id.to_string()));
                    }
                    acked.push(FoldedInput {
                        claim_id: id.to_string(),
                        input,
                    });
                    consumed.insert(id.to_string());
                    continue;
                }
                // Otherwise pair positionally with the first outstanding claim
                // carrying the same input (FIFO: repeats are not collapsed).
                match claims
                    .iter()
                    .find(|c| !consumed.contains(&c.claim_id) && c.input == input)
                {
                    Some(claim) => {
                        consumed.insert(claim.claim_id.clone());
                        acked.push(claim.clone());
                    }
                    None if has_claims => return Err(FoldError::UnclaimedAck { seq }),
                    None => {
                        // A pre-claim (v0-style) ack: its own identity is its
                        // sequence, so it still appears exactly once.
                        let claim_id = format!("unclaimed:{seq}");
                        if !explicit_acked.insert(claim_id.clone()) {
                            return Err(FoldError::DoubleApply(claim_id));
                        }
                        acked.push(FoldedInput { claim_id, input });
                    }
                }
            }
            Some("tool_result_appended") => {
                let call_id = event
                    .get("call_id")
                    .and_then(Value::as_str)
                    .ok_or(FoldError::Malformed { seq })?
                    .to_string();
                let ok = event.get("ok").and_then(Value::as_bool).unwrap_or(false);
                tool_results.push((call_id, ok));
            }
            _ => {}
        }
    }

    let pending: Vec<FoldedInput> = claims
        .into_iter()
        .filter(|c| !consumed.contains(&c.claim_id))
        .collect();
    Ok(CanonicalFold {
        acked,
        pending,
        tool_results,
        events: events.len() as u64,
    })
}

/// The canonical fold hash: a digest of the folded state, not of the bytes.
pub fn fold_hash(fold: &CanonicalFold) -> String {
    let encoded = serde_json::json!({
        "acked": fold
            .acked
            .iter()
            .map(|f| serde_json::json!({"claim": f.claim_id, "input": f.input}))
            .collect::<Vec<_>>(),
        "pending": fold
            .pending
            .iter()
            .map(|f| serde_json::json!({"claim": f.claim_id, "input": f.input}))
            .collect::<Vec<_>>(),
        "tools": fold.tool_results,
    });
    sha256_hex(canonical_json(&encoded).as_bytes())
}

/// Fold and hash in one step.
pub fn fold_of(events: &[Value]) -> Result<(CanonicalFold, String), FoldError> {
    let f = fold(events)?;
    let h = fold_hash(&f);
    Ok((f, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn claimed(seq: u64, id: &str, text: &str) -> Value {
        json!({"v":1,"seq":seq,"type":"inbox_claimed","claim_id":id,
               "input":{"kind":"user","text":text}})
    }

    fn acked(seq: u64, text: &str) -> Value {
        json!({"v":1,"seq":seq,"type":"turn_started","turn":0,
               "input":{"kind":"user","text":text}})
    }

    #[test]
    fn every_acked_input_appears_exactly_once() {
        let events = vec![
            claimed(0, "a", "one"),
            acked(1, "one"),
            claimed(2, "b", "two"),
            acked(3, "two"),
        ];
        let (fold, hash) = fold_of(&events).unwrap();
        assert_eq!(fold.acked.len(), 2);
        assert!(fold.pending.is_empty());
        assert_eq!(fold.acked[0].claim_id, "a");
        assert_eq!(fold.acked[1].claim_id, "b");
        // determinism: same record, same hash
        assert_eq!(fold_of(&events).unwrap().1, hash);
        // and order-independence is NOT claimed: a different order changes it
        let mut reordered = events.clone();
        reordered.swap(0, 2);
        let reordered_hash = fold_of(&reordered).map(|(_, h)| h);
        assert!(reordered_hash.is_err() || reordered_hash.unwrap() != hash);
    }

    #[test]
    fn double_claim_and_unclaimed_ack_are_refused() {
        let dup = vec![claimed(0, "a", "one"), claimed(1, "a", "one")];
        assert_eq!(fold(&dup), Err(FoldError::DoubleClaim("a".into())));

        let unclaimed = vec![claimed(0, "a", "one"), acked(1, "one"), acked(2, "stray")];
        assert_eq!(fold(&unclaimed), Err(FoldError::UnclaimedAck { seq: 2 }));
    }

    #[test]
    fn pending_claims_are_recovered_work_not_lost() {
        let events = vec![
            claimed(0, "a", "one"),
            claimed(1, "b", "two"),
            acked(2, "one"),
        ];
        let fold = fold(&events).unwrap();
        assert_eq!(fold.acked.len(), 1);
        assert_eq!(fold.pending.len(), 1);
        assert_eq!(fold.pending[0].claim_id, "b");
    }

    #[test]
    fn removing_an_acked_input_changes_the_hash() {
        let events = vec![
            claimed(0, "a", "one"),
            acked(1, "one"),
            claimed(2, "b", "two"),
            acked(3, "two"),
        ];
        let full = fold_of(&events).unwrap().1;
        let dropped: Vec<Value> = events
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != 3)
            .map(|(_, v)| v.clone())
            .collect();
        let after = fold_of(&dropped).unwrap().1;
        assert_ne!(full, after, "a deleted acked input must change the fold");
    }
}
