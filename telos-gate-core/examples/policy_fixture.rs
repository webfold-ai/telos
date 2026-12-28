//! Test-only authority. It exercises the actual GateService binding route and file log.
//! It deliberately does not claim to run Cedar/Zen or produce real canonical hashes.
use serde_json::{json, Value};
use std::{net::TcpListener, path::Path, sync::Arc};
use telos_gate_core::{
    http::{start, Limits},
    receipt_log::{FileReceiptLog, ReceiptStore},
    service::{Decider, EngineDecision, GateService},
    wire::GateRequest,
};

const TENANT: &str = "123e4567-e89b-12d3-a456-426614174000";

struct FixtureDecider;
impl Decider for FixtureDecider {
    fn decide(&self, request: &GateRequest) -> Result<EngineDecision, String> {
        if request.tool == "policy_timeout" {
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
        if request.tool == "policy_error" {
            return Err("test fixture error".into());
        }
        let allowed = request.tool != "deny_tool";
        Ok(EngineDecision {
            allowed,
            reason: if allowed {
                "fixture allows".into()
            } else {
                "fixture denies\u{7}".into()
            },
            layer: Some("fixture".into()),
            policy_versions: [("fixture".into(), "v1".into())].into(),
        })
    }
    fn receipt(
        &self,
        request: &GateRequest,
        decision: &EngineDecision,
        id: &str,
        at: &str,
    ) -> Result<(Value, Option<String>), String> {
        let hash = format!("0x{}", "a".repeat(64));
        let tenant = if request.tool == "wrong_tenant" {
            "223e4567-e89b-12d3-a456-426614174000"
        } else {
            TENANT
        };
        Ok((
            json!({
                "receipt_id": "f4f3b096-542a-4813-a998-f67c0ca4e003",
                "action_id": "fd7ea994-f8b1-4c41-bb7f-e90eeb5f2b20",
                "tenant_id": tenant, "cycle_id":id, "emitted_at":at,
                "canonical_hash":hash,
                "state_observed": {
                    "tool":request.tool,"side_effect":request.side_effect,
                    "integration":request.integration,"caller":request.caller,
                    "investigation_id":request.investigation_id,"args_summary":request.args_summary,
                },
                "cedar_decision":{"decision": if decision.allowed { "ALLOW" } else { "DENY" }},
                "tools_invoked":[{"capability":format!("mcp.tool.{}", request.tool),
                    "status": if decision.allowed { "authorized" } else { "denied" }}],
                "next_action": if decision.allowed { "execute" } else { "halt" },
                "outputs":{"reason":decision.reason,"layer":decision.layer},
                "rule_versions":decision.policy_versions,
            }),
            Some(hash),
        ))
    }
}

struct FixtureStore(FileReceiptLog);
impl ReceiptStore for FixtureStore {
    fn append(&self, document: &Value) -> std::io::Result<()> {
        if document["state_observed"]["tool"] == "source_write_failure" {
            return Err(std::io::Error::other("fixture write failure"));
        }
        self.0.append(document)
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let address = args.next().expect("fixture listen address");
    let path = args.next().expect("fixture receipt log path");
    let service = GateService::new(
        Arc::new(FixtureDecider),
        Arc::new(FixtureStore(
            FileReceiptLog::open(Path::new(&path)).unwrap(),
        )),
        "test-native-gate-token-0123456789",
    )
    .unwrap()
    .with_policy_binding("test-policy-token-0123456789", TENANT)
    .unwrap();
    start(
        TcpListener::bind(address).unwrap(),
        Arc::new(service),
        Limits::default(),
    )
    .unwrap()
    .wait();
}
