//! Recovery: the state a resume reconstructs from the record.
//!
//! A resume MUST read the same record as replay and evaluation
//! (`docs/ARCHITECTURE.md` §1.4). It never re-derives from side state: the
//! fold ([`super::fold`]) yields the acked inputs and the pending claims, and
//! the caller (which owns the I/O and the digest chain) decides whether a torn
//! or lost tail is recoverable or a typed refusal.
//!
//! Invariant: a torn trailing line was never acked (the writer flushes the
//! line and only then returns), so dropping it cannot double-apply anything;
//! a claim whose ack is missing becomes *pending* work, not lost input.

use serde_json::Value;

use super::fold::{fold, fold_hash, CanonicalFold, FoldError, FoldedInput};

/// The recovered state of one session log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovery {
    pub fold: CanonicalFold,
    pub fold_hash: String,
    /// Why the single tolerated torn trailing line was dropped, if any. The
    /// line was never acked; reporting it keeps the recovery auditable.
    pub torn_tail: Option<String>,
}

impl Recovery {
    /// Inputs claimed but not acked — the work a resume must re-drive.
    pub fn pending(&self) -> &[FoldedInput] {
        &self.fold.pending
    }

    /// True when no claimed work is outstanding.
    pub fn is_settled(&self) -> bool {
        self.fold.pending.is_empty() && self.torn_tail.is_none()
    }
}

/// Recover from serialized events. `torn_tail` is the reader's report of a
/// dropped trailing line (already excluded from `events`).
pub fn recover(events: &[Value], torn_tail: Option<String>) -> Result<Recovery, FoldError> {
    let fold = fold(events)?;
    let fold_hash = fold_hash(&fold);
    Ok(Recovery {
        fold,
        fold_hash,
        torn_tail,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn torn_tail_does_not_double_count_and_pending_is_preserved() {
        let events = vec![
            json!({"v":1,"seq":0,"type":"inbox_claimed","claim_id":"a",
                   "input":{"kind":"user","text":"one"}}),
            json!({"v":1,"seq":1,"type":"turn_started","turn":0,
                   "input":{"kind":"user","text":"one"}}),
            json!({"v":1,"seq":2,"type":"inbox_claimed","claim_id":"b",
                   "input":{"kind":"user","text":"two"}}),
        ];
        let recovered = recover(&events, Some("partial JSON".into())).unwrap();
        assert_eq!(
            recovered.fold.acked.len(),
            1,
            "the acked input counted once"
        );
        assert_eq!(recovered.pending().len(), 1);
        assert_eq!(recovered.pending()[0].claim_id, "b");
        assert!(!recovered.is_settled());
        // The same complete events without the torn report fold identically:
        // the tear changes nothing about the fold hash.
        let clean = recover(&events, None).unwrap();
        assert_eq!(clean.fold_hash, recovered.fold_hash);
    }
}
