//! telos-receipt — the canonical `DecisionReceipt` shape (moved from
//! margin's `apps/control-plane/src/receipt.rs`, the one of margin's three
//! non-identical receipt implementations that already matched
//! `schemas/decision-receipt.schema.json (telos-receipt)` field-for-field), plus
//! persistence through the crate's own `ReceiptStore` trait.

pub mod approval;
pub mod authorization;
pub mod persist;
pub mod receipt;
pub mod store;

pub use approval::{
    ApprovalDecision, ApprovalReceipt, ApprovalSurface, ApproverKind, ApproverView, PublicationReview,
};
pub use authorization::{
    AuthorizationCommand, AuthorizationPrincipalView, AuthorizationReceipt,
    AuthorizationResourceView,
};
pub use persist::persist_receipt;
pub use receipt::{
    canonical_hash_of, canonical_hash_of_value, serialize_canonical, CedarDecisionView,
    DecisionReceipt, ExternalVerification, Forecast, ToolInvoked,
};
pub use store::{content_address, Decision, Drawer, MemoryReceiptStore, ReceiptStore, StoreError};

#[cfg(test)]
mod schema_tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;
    use uuid::Uuid;

    /// Phase 1 DoD: "DecisionReceipt MUST validate against
    /// schemas/decision-receipt.schema.json (telos-receipt) ... verified by a test
    /// validating a constructed receipt against the schema with a
    /// JSON-schema validator."
    #[test]
    fn receipt_validates_against_schema() {
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../schemas/decision-receipt.schema.json")).unwrap();

        let mut rule_versions = HashMap::new();
        rule_versions.insert("cedar_policy_version".to_string(), "abc123".to_string());
        rule_versions.insert("jdm_ruleset_version".to_string(), "def456".to_string());
        rule_versions.insert(
            "constraint_engine_version".to_string(),
            env!("CARGO_PKG_VERSION").to_string(),
        );

        let mut receipt = DecisionReceipt {
            receipt_id: Uuid::new_v4(),
            action_id: Uuid::new_v4(),
            tenant_id: Uuid::new_v4(),
            cycle_id: "cycle-1".into(),
            emitted_at: "2026-09-19T00:00:00Z".into(),
            state_observed: json!({}),
            alternatives_considered: vec![],
            forecast: Forecast {
                mean: "1.00".into(),
                lower_bound: "0.50".into(),
                upper_bound: "1.50".into(),
            },
            rule_versions,
            cedar_decision: CedarDecisionView {
                decision: "ALLOW".into(),
                request_digest: "deadbeef".into(),
                determining_policies: vec![],
            },
            wallet_contract_checks: vec![],
            tools_invoked: vec![],
            outputs: json!({}),
            external_verification: vec![],
            accounting_entries: vec![],
            next_action: "scale".into(),
            canonical_hash: String::new(),
        };
        receipt.canonical_hash = canonical_hash_of(&receipt);

        let instance = serde_json::to_value(&receipt).unwrap();
        let result = jsonschema::validate(&schema, &instance);
        assert!(result.is_ok(), "schema validation failed: {result:?}");
    }
}
