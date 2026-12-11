//! The authorization receipt: what an RBAC decision leaves behind.
//!
//! `DecisionReceipt` is margin's receipt and carries margin's fields
//! (`forecast`, `alternatives_considered`, `wallet_contract_checks`,
//! `accounting_entries`, `next_action`). An authorization decision cannot fill
//! those honestly, so this is a second schema rather than a widened first one
//! (decision D2-7): it reuses `rule_versions` and `cedar_decision`, records the
//! principal, resource, action and feature, and hashes with the same
//! keccak256-over-canonical-JSON rule.

use crate::receipt::{canonical_hash_of_value, CedarDecisionView};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

/// Who the decision was about, from the auth context.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthorizationPrincipalView {
    /// `human` | `agent`.
    pub kind: String,
    pub user_id: String,
    pub subject: String,
    /// The API key id, empty for a session.
    pub key_id: String,
    /// The staff row the principal is linked to, empty when it has none.
    pub staff_member_id: String,
    /// The effective feature list.
    pub features: Vec<String>,
}

/// The row about to change.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthorizationResourceView {
    #[serde(rename = "type")]
    pub resource_type: String,
    pub id: String,
    pub owner_principal: String,
    pub source: String,
    pub locked: bool,
}

/// The command-bus write the decision authorized, when there was one.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthorizationCommand {
    pub id: String,
    pub log_entry_id: String,
    pub undo_token: String,
}

/// The audit record the back office reads: one per RBAC decision.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthorizationReceipt {
    pub receipt_id: Uuid,
    pub emitted_at: String,
    pub tenant_id: String,
    pub organization_id: String,
    pub principal: AuthorizationPrincipalView,
    pub resource: AuthorizationResourceView,
    /// `read` | `write` | `approve` | `propose`.
    pub action: String,
    pub required_feature: String,
    pub cedar_decision: CedarDecisionView,
    pub rule_versions: HashMap<String, String>,
    /// `Decision::receipt_hash` as hex: BLAKE3 over
    /// `(allowed, layer, reason, policy_versions)`.
    pub decision_receipt_hash: String,
    /// The peregrine work order the agent ran under, when it did.
    pub work_order_id: Option<String>,
    /// The Open Mercato command the write produced, when there was one.
    pub command: Option<AuthorizationCommand>,
    pub canonical_hash: String,
}

impl AuthorizationReceipt {
    /// keccak256 over the canonical JSON of this receipt minus `canonical_hash`.
    pub fn canonical_hash(&self) -> String {
        canonical_hash_of_value(
            &serde_json::to_value(self).expect("authorization receipt serializes"),
        )
    }

    /// Fill in `canonical_hash`.
    #[must_use]
    pub fn sealed(mut self) -> Self {
        self.canonical_hash = self.canonical_hash();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receipt() -> AuthorizationReceipt {
        let mut rule_versions = HashMap::new();
        rule_versions.insert(
            "cedar_policy_version".to_string(),
            "0123456789abcdef".to_string(),
        );
        AuthorizationReceipt {
            receipt_id: Uuid::new_v4(),
            emitted_at: "2026-12-11T00:00:00Z".into(),
            tenant_id: "tenant-1".into(),
            organization_id: "org-1".into(),
            principal: AuthorizationPrincipalView {
                kind: "agent".into(),
                user_id: "user-1".into(),
                subject: "nexus:agent-1".into(),
                key_id: "key-1".into(),
                staff_member_id: "staff-1".into(),
                features: vec!["staff.timesheets.manage_own".into()],
            },
            resource: AuthorizationResourceView {
                resource_type: "time_entry".into(),
                id: "entry-1".into(),
                owner_principal: "tenant-1:agent:user-1".into(),
                source: "nexus-work-record".into(),
                locked: false,
            },
            action: "write".into(),
            required_feature: "staff.timesheets.manage_own".into(),
            cedar_decision: CedarDecisionView {
                decision: "ALLOW".into(),
                request_digest: "deadbeef".into(),
                determining_policies: vec!["policy0".into()],
            },
            rule_versions,
            decision_receipt_hash: "ab".repeat(32),
            work_order_id: Some("wo-1".into()),
            command: Some(AuthorizationCommand {
                id: "cmd-1".into(),
                log_entry_id: "log-1".into(),
                undo_token: "undo-1".into(),
            }),
            canonical_hash: String::new(),
        }
        .sealed()
    }

    /// The second schema is real: a constructed authorization receipt validates
    /// against it (the same gate the margin receipt has).
    #[test]
    fn authorization_receipt_validates_against_schema() {
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../schemas/authorization-receipt.schema.json"))
                .unwrap();
        let instance = serde_json::to_value(receipt()).unwrap();
        let result = jsonschema::validate(&schema, &instance);
        assert!(result.is_ok(), "schema validation failed: {result:?}");
    }

    #[test]
    fn canonical_hash_is_stable_across_structurally_equal_receipts() {
        let r = receipt();
        let mut same = r.clone();
        same.receipt_id = r.receipt_id;
        same.canonical_hash = same.canonical_hash();
        assert_eq!(r.canonical_hash, same.canonical_hash);
    }

    /// A changed decision changes the hash (the receipt is not a constant).
    #[test]
    fn canonical_hash_changes_with_the_decision() {
        let r = receipt();
        let mut other = r.clone();
        other.cedar_decision.decision = "DENY".into();
        other.canonical_hash = other.canonical_hash();
        assert_ne!(r.canonical_hash, other.canonical_hash);
    }
}
