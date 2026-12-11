//! Decision receipt types + canonical keccak256 hashing, per
//! schemas/decision-receipt.schema.json (telos-receipt) (snake_case). Moved
//! verbatim from margin's apps/control-plane/src/receipt.rs — this was
//! already the one shape, of margin's three non-identical receipt
//! implementations, that matched the schema field-for-field.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha3::{Digest, Keccak256};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CedarDecisionView {
    pub decision: String,
    pub request_digest: String,
    pub determining_policies: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolInvoked {
    pub capability: String,
    pub cost_usdc: String,
    pub status: String,
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalVerification {
    pub kind: String,
    pub reference: String,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Forecast {
    pub mean: String,
    pub lower_bound: String,
    pub upper_bound: String,
}

/// Append-only decision receipt. `canonical_hash` is keccak256 over the
/// canonical JSON of the receipt with the hash field itself removed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionReceipt {
    pub receipt_id: Uuid,
    pub action_id: Uuid,
    pub tenant_id: Uuid,
    pub cycle_id: String,
    pub emitted_at: String,
    pub state_observed: Value,
    pub alternatives_considered: Vec<Value>,
    pub forecast: Forecast,
    pub rule_versions: HashMap<String, String>,
    pub cedar_decision: CedarDecisionView,
    pub wallet_contract_checks: Vec<Value>,
    pub tools_invoked: Vec<ToolInvoked>,
    pub outputs: Value,
    pub external_verification: Vec<ExternalVerification>,
    pub accounting_entries: Vec<String>,
    pub next_action: String,
    pub canonical_hash: String,
}

/// keccak256 of the canonical JSON (sorted keys, no whitespace) of the
/// receipt minus its `canonical_hash` field. "0x" + 64 hex chars.
pub fn canonical_hash_of(r: &DecisionReceipt) -> String {
    canonical_hash_of_value(&serde_json::to_value(r).expect("receipt serializes"))
}

/// The one hashing rule every receipt in this crate uses: keccak256 over the
/// canonical JSON of a receipt-shaped value with its `canonical_hash` field
/// removed. Shared so a second receipt schema (the authorization receipt) hashes
/// exactly like the first instead of re-deriving the rule.
pub fn canonical_hash_of_value(v: &Value) -> String {
    let mut v = v.clone();
    if let Some(obj) = v.as_object_mut() {
        obj.remove("canonical_hash");
    }
    let digest = Keccak256::digest(serialize_canonical(&v).as_bytes());
    format!("0x{}", hex::encode(digest))
}

/// Canonical JSON: objects with sorted keys, no whitespace, serde_json
/// string escaping. Arrays keep their order.
pub fn serialize_canonical(v: &Value) -> String {
    match v {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .iter()
                .map(|k| format!("\"{}\":{}", k, serialize_canonical(&map[k.as_str()])))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(serialize_canonical).collect();
            format!("[{}]", parts.join(","))
        }
        Value::String(s) => serde_json::to_string(s).expect("string escapes"),
        other => other.to_string(),
    }
}
