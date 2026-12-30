//! Versioned, tenant-bound bridge to the existing native PolicyEngine.
//!
//! This is an internal capability, not a second authorizer. The native service
//! evaluates through its existing Decider and persists its canonical receipt.
//! The Worker validates this envelope, persists the SAME document in its own
//! durable store, and only then exposes the ordinary GateResponse to its caller.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::service::{decision_reply, EngineDecision, Reply};
use crate::util::rfc3339_from_unix;
use crate::wire::GateRequest;

pub const PATH: &str = "/internal/v1/gate/evaluate";
// Includes the JSON envelope and leaves headroom below a DO KV value's 128 KiB cap.
pub const MAX_POLICY_BYTES: usize = 120 * 1024;

pub fn valid_tenant(value: &str) -> bool {
    value.len() == 36
        && value != "00000000-0000-0000-0000-000000000000"
        && value.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == b'-'
            } else {
                c.is_ascii_digit() || (b'a'..=b'f').contains(&c)
            }
        })
}

pub fn valid_receipt_id(value: &str) -> bool {
    value.strip_prefix("telos_").is_some_and(|suffix| {
        suffix.len() == 24
            && suffix
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    })
}

fn valid_hash(value: &str) -> bool {
    value
        .strip_prefix("0x")
        .is_some_and(|suffix| suffix.len() == 64 && suffix.bytes().all(|c| c.is_ascii_hexdigit()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationRequest {
    pub version: u32,
    pub tenant: String,
    pub receipt_id: String,
    pub unix_seconds: i64,
    pub request: GateRequest,
}

impl EvaluationRequest {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != 1
            || !valid_tenant(&self.tenant)
            || !valid_receipt_id(&self.receipt_id)
            || !(0..=253_402_300_799).contains(&self.unix_seconds)
        {
            return Err("invalid policy envelope");
        }
        self.request.validate()
    }

    pub fn emitted_at(&self) -> String {
        rfc3339_from_unix(self.unix_seconds)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationResponse {
    pub version: u32,
    pub request: EvaluationRequest,
    pub decision: EngineDecision,
    pub document: Value,
    pub hash: Option<String>,
}

impl EvaluationResponse {
    /// Validate identity, request and receipt consistency from a trusted binding.
    /// The policy authority owns canonical hashing; this is not signature verification.
    pub fn validate_for(&self, expected: &EvaluationRequest) -> Result<(), &'static str> {
        expected.validate()?;
        if self.version != 1 || &self.request != expected {
            return Err("policy response does not match request");
        }
        let hash = self
            .hash
            .as_deref()
            .filter(|h| valid_hash(h))
            .ok_or("invalid receipt hash")?;
        let doc = &self.document;
        let outcome = if self.decision.allowed {
            "ALLOW"
        } else {
            "DENY"
        };
        let tool_status = if self.decision.allowed {
            "authorized"
        } else {
            "denied"
        };
        let next = if self.decision.allowed {
            "execute"
        } else {
            "halt"
        };
        let expected_state = json!({
            "tool": expected.request.tool,
            "side_effect": expected.request.side_effect,
            "integration": expected.request.integration,
            "caller": expected.request.caller,
            "investigation_id": expected.request.investigation_id,
            "args_summary": expected.request.args_summary,
        });
        if doc["cycle_id"] != expected.receipt_id
            || doc["tenant_id"] != expected.tenant
            || doc["emitted_at"] != expected.emitted_at()
            || doc["canonical_hash"] != hash
            || doc["state_observed"] != expected_state
            || doc["cedar_decision"]["decision"] != outcome
            || doc["next_action"] != next
            || doc["tools_invoked"].as_array().map(Vec::len) != Some(1)
            || doc["tools_invoked"][0]["capability"]
                != format!("mcp.tool.{}", expected.request.tool)
            || doc["tools_invoked"][0]["status"] != tool_status
            || doc["outputs"]["reason"] != self.decision.reason
            || doc["outputs"]["layer"]
                != serde_json::to_value(&self.decision.layer).map_err(|_| "invalid layer")?
        {
            return Err("inconsistent policy receipt");
        }
        if !doc["receipt_id"].as_str().is_some_and(valid_tenant)
            || !doc["action_id"].as_str().is_some_and(valid_tenant)
        {
            return Err("invalid canonical receipt identity");
        }
        if self.decision.policy_versions.is_empty()
            || self
                .decision
                .policy_versions
                .iter()
                .any(|(name, version)| version.is_empty() || doc["rule_versions"][name] != *version)
        {
            return Err("missing policy versions");
        }
        Ok(())
    }

    /// Return only after the durable adapter acknowledges this exact tenant/id/hash.
    pub fn acknowledged_reply(
        &self,
        acknowledgement: &PersistedReceipt,
    ) -> Result<Reply, &'static str> {
        self.validate_for(&self.request)?;
        if !acknowledgement.persisted
            || acknowledgement.tenant != self.request.tenant
            || acknowledgement.receipt_id != self.request.receipt_id
            || Some(&acknowledgement.hash) != self.hash.as_ref()
        {
            return Err("receipt persistence was not acknowledged");
        }
        Ok(decision_reply(
            &self.decision,
            self.request.receipt_id.clone(),
            self.hash.clone(),
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersistedReceipt {
    pub persisted: bool,
    pub tenant: String,
    pub receipt_id: String,
    pub hash: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::{check_head, parse_request};
    use crate::wire::tests_support::FIXTURE_REQUEST;

    fn request() -> EvaluationRequest {
        EvaluationRequest {
            version: 1,
            tenant: "123e4567-e89b-12d3-a456-426614174000".into(),
            receipt_id: "telos_0123456789abcdef01234567".into(),
            unix_seconds: 1_798_502_400,
            request: parse_request(FIXTURE_REQUEST.as_bytes()).unwrap(),
        }
    }

    fn response() -> EvaluationResponse {
        let request = request();
        let decision = EngineDecision {
            allowed: true,
            reason: "all layers permit".into(),
            layer: Some("cedar".into()),
            policy_versions: [("cedar_policy_version".into(), "fixture".into())].into(),
        };
        let hash = format!("0x{}", "a".repeat(64));
        let document = json!({
            "receipt_id": "f4f3b096-542a-4813-a998-f67c0ca4e003",
            "action_id": "fd7ea994-f8b1-4c41-bb7f-e90eeb5f2b20",
            "cycle_id": request.receipt_id, "tenant_id": request.tenant,
            "emitted_at": request.emitted_at(), "canonical_hash": hash,
            "state_observed": {
                "tool": request.request.tool, "side_effect": request.request.side_effect,
                "integration": request.request.integration, "caller": request.request.caller,
                "investigation_id": request.request.investigation_id,
                "args_summary": request.request.args_summary,
            },
            "cedar_decision": {"decision":"ALLOW"},
            "tools_invoked": [{"capability":"mcp.tool.argocd_sync","status":"authorized"}],
            "next_action":"execute",
            "outputs":{"reason":decision.reason,"layer":decision.layer},
            "rule_versions":decision.policy_versions,
        });
        EvaluationResponse {
            version: 1,
            request,
            decision,
            document,
            hash: Some(hash),
        }
    }

    #[test]
    fn common_validator_preserves_authentication_and_wire_contract() {
        assert_eq!(
            check_head("POST", "/v1/gate", None, "fixture-token-0123456789")
                .unwrap_err()
                .status,
            401
        );
        assert!(check_head(
            "POST",
            "/v1/gate",
            Some("Bearer fixture-token-0123456789"),
            "fixture-token-0123456789"
        )
        .is_ok());
        assert_eq!(
            parse_request(FIXTURE_REQUEST.as_bytes()).unwrap(),
            request().request
        );
        assert!(parse_request(
            FIXTURE_REQUEST
                .replace("\"version\":1", "\"version\":2")
                .as_bytes()
        )
        .is_err());
    }

    #[test]
    fn policy_reply_is_bound_to_exact_tenant_request_and_receipt() {
        let result = response();
        assert!(result.validate_for(&request()).is_ok());
        let mut expected = request();
        expected.tenant = "223e4567-e89b-12d3-a456-426614174000".into();
        assert!(result.validate_for(&expected).is_err());
        let mut expected = request();
        expected.request.side_effect = "read_only".into();
        assert!(result.validate_for(&expected).is_err());
        for key in ["tenant_id", "cycle_id", "canonical_hash", "next_action"] {
            let mut changed = result.clone();
            changed.document[key] = json!("wrong");
            assert!(changed.validate_for(&request()).is_err(), "{key}");
        }
        let mut changed = result.clone();
        changed.decision.allowed = false;
        assert!(changed.validate_for(&request()).is_err());
        let mut changed = result;
        changed.decision.policy_versions.clear();
        assert!(changed.validate_for(&request()).is_err());
    }

    #[test]
    fn there_is_no_allow_without_exact_durable_acknowledgement() {
        let result = response();
        let mut acknowledgement = PersistedReceipt {
            persisted: false,
            tenant: result.request.tenant.clone(),
            receipt_id: result.request.receipt_id.clone(),
            hash: result.hash.clone().unwrap(),
        };
        assert!(result.acknowledged_reply(&acknowledgement).is_err());
        acknowledgement.persisted = true;
        assert_eq!(
            result.acknowledged_reply(&acknowledgement).unwrap().status,
            200
        );
        acknowledgement.receipt_id.push('0');
        assert!(result.acknowledged_reply(&acknowledgement).is_err());
    }

    #[test]
    fn malformed_envelopes_and_unknown_fields_fail_closed() {
        let mut request = request();
        request.tenant = "123e4567-e89b-12d3-a456-42661417400Z".into();
        assert!(request.validate().is_err());
        request.tenant = "00000000-0000-0000-0000-000000000000".into();
        assert!(request.validate().is_err());
        let mut value = serde_json::to_value(response()).unwrap();
        value["extra"] = json!(true);
        assert!(serde_json::from_value::<EvaluationResponse>(value).is_err());
    }
}
