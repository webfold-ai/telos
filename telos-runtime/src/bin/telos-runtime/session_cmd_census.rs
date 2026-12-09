//! The record's feature census: which mechanisms emitted a row, and how many.
//!
//! The per-turn log answers "what happened"; this answers "what ran". The kind names
//! are the record's own serialized `EventKind` names, so the census reads from one
//! vocabulary rather than a second list that can drift out of step with the record.

use telos_agent::types::Event;
use serde_json::Value;
use std::collections::BTreeMap;

/// Every mechanism that emitted a row in `events`, and how many. A key present is a
/// mechanism that ran; a key absent is a mechanism that did not, so the census answers
/// "did feature X run" for any mechanism with its own event kind.
pub(super) fn counts(events: &[Event]) -> BTreeMap<String, u64> {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for event in events {
        if let Ok(value) = serde_json::to_value(event) {
            if let Some(kind) = value.get("type").and_then(Value::as_str) {
                *counts.entry(kind.to_string()).or_default() += 1;
            }
        }
    }
    counts
}
