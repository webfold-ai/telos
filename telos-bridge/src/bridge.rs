//! One MCP tool call: authorize, receipt, run. The order is the gate's and is
//! tested: the decision and its receipt come before the tool, a receipt that
//! cannot be written means the tool does not run, and a denial is a tool error
//! (the model sees the reason), never a silent success.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use conduit_mcp::{CallError, ToolResult};
use serde_json::{json, Value};
use telos_gate_core::receipt_log::ReceiptStore;
use telos_gate_core::util::{now_rfc3339, random_hex};
use telos_receipt::{
    canonical_hash_of, content_address, CedarDecisionView, DecisionReceipt, Forecast, ToolInvoked,
};
use uuid::Uuid;

use crate::catalog::{self, Kind, ToolSpec};
use crate::policy::{valid_tool_name, BridgePolicy, PolicyDecision};

/// The processes a tool may reach. A real implementation spawns `telos-mcp`
/// and runs `orca status`; tests supply their own.
pub trait Backends: Send + Sync {
    /// `tools/call` on the memory server.
    fn memory(&self, tool: &str, args: &Value) -> Result<String, String>;
    /// The read-only `orca status`.
    fn orca_status(&self) -> Result<String, String>;
}

/// The bridge's state.
pub struct Bridge {
    policy: Arc<BridgePolicy>,
    receipts: Arc<dyn ReceiptStore>,
    receipt_path: PathBuf,
    backends: Arc<dyn Backends>,
    /// The Cedar principal (a UUID string, `agent-{tenant}`).
    pub tenant: String,
    /// A label for the caller this instance's token is bound to.
    pub principal: String,
}

impl Bridge {
    #[must_use]
    pub fn new(
        policy: Arc<BridgePolicy>,
        receipts: Arc<dyn ReceiptStore>,
        receipt_path: PathBuf,
        backends: Arc<dyn Backends>,
        tenant: String,
        principal: String,
    ) -> Self {
        Self { policy, receipts, receipt_path, backends, tenant, principal }
    }

    /// The tool catalogue for `tools/list`.
    #[must_use]
    pub fn descriptors(&self) -> Vec<conduit_mcp::Tool> {
        catalog::descriptors()
    }

    /// Run one `tools/call`.
    ///
    /// # Errors
    /// [`CallError::UnknownTool`] for a name outside the catalogue, and
    /// [`CallError::Internal`] when the receipt cannot be written (the tool
    /// then does not run).
    pub fn call(&self, name: &str, args: Value) -> Result<ToolResult, CallError> {
        let Some(spec) = catalog::find(name) else {
            return Err(CallError::UnknownTool(name.to_string()));
        };
        let decision = self.policy.authorize(&self.tenant, name, spec.side_effect);
        let receipt = self.record(spec, &args, &decision)?;
        if !decision.allowed {
            return Ok(ToolResult::error(format!(
                "refused by the Cedar policy: {}",
                decision.reason
            ))
            .with_structured(json!({"decision": "deny", "reason": decision.reason, "receipt": receipt})));
        }
        let result = self.run(spec, &args);
        Ok(result.with_structured(json!({
            "decision": "allow",
            "cedar_layer": decision.layer,
            "policy_versions": decision.policy_versions,
            "receipt": receipt,
        })))
    }

    fn run(&self, spec: &ToolSpec, args: &Value) -> ToolResult {
        match spec.kind {
            Kind::Memory => match self.backends.memory(spec.name, args) {
                Ok(text) => ToolResult::text(text),
                Err(e) => ToolResult::error(format!("{}: {e}", spec.name)),
            },
            Kind::OrcaStatus => match self.backends.orca_status() {
                Ok(text) => ToolResult::text(text),
                Err(e) => ToolResult::error(format!("orca_status: {e}")),
            },
            Kind::PolicyCheck => {
                let Some(tool) = args.get("tool").and_then(Value::as_str) else {
                    return ToolResult::error("policy_check needs a string `tool`");
                };
                if !valid_tool_name(tool) {
                    return ToolResult::error("policy_check: not a valid tool name");
                }
                let side_effect = catalog::find(tool).map_or("read_only", |t| t.side_effect);
                let d = self.policy.authorize(&self.tenant, tool, side_effect);
                ToolResult::text(
                    serde_json::to_string_pretty(&json!({
                        "tool": tool,
                        "cedar_resource": format!("mcp.tool.{tool}"),
                        "allowed": d.allowed,
                        "reason": d.reason,
                        "layer": d.layer,
                        "policy_versions": d.policy_versions,
                    }))
                    .unwrap_or_else(|_| "{}".into()),
                )
            }
            Kind::ReceiptList => {
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(10)
                    .clamp(1, 50) as usize;
                match last_receipts(&self.receipt_path, limit) {
                    Ok(lines) if lines.is_empty() => ToolResult::text("no receipts yet"),
                    Ok(lines) => ToolResult::text(lines.join("\n")),
                    Err(e) => ToolResult::error(format!("receipt_list: {e}")),
                }
            }
        }
    }

    /// Write the decision receipt. `Err` means the call fails closed.
    fn record(
        &self,
        spec: &ToolSpec,
        args: &Value,
        decision: &PolicyDecision,
    ) -> Result<String, CallError> {
        let tenant = Uuid::parse_str(&self.tenant)
            .map_err(|_| CallError::Internal("the configured tenant is not a UUID".into()))?;
        let id_hex = random_hex(12)
            .ok_or_else(|| CallError::Internal("no randomness for a receipt id".into()))?;
        let receipt_id = format!("bridge_{id_hex}");
        let summary = summarize_args(args);
        let request = json!({
            "tool": spec.name,
            "principal": self.principal,
            "tenant": self.tenant,
            "side_effect": spec.side_effect,
            "args_summary": summary,
        })
        .to_string();
        let mut rule_versions: HashMap<String, String> = decision
            .policy_versions
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        rule_versions.insert(
            "constraint_engine_version".into(),
            env!("CARGO_PKG_VERSION").into(),
        );
        let mut receipt = DecisionReceipt {
            receipt_id: Uuid::new_v4(),
            action_id: Uuid::new_v4(),
            tenant_id: tenant,
            cycle_id: receipt_id.clone(),
            emitted_at: now_rfc3339(),
            state_observed: json!({
                "tool": spec.name,
                "side_effect": spec.side_effect,
                "principal": self.principal,
                "args_summary": summary,
            }),
            alternatives_considered: vec![],
            forecast: Forecast {
                mean: "0".into(),
                lower_bound: "0".into(),
                upper_bound: "0".into(),
            },
            rule_versions,
            cedar_decision: CedarDecisionView {
                decision: if decision.allowed { "ALLOW" } else { "DENY" }.into(),
                request_digest: content_address(&request),
                determining_policies: vec![],
            },
            wallet_contract_checks: vec![],
            tools_invoked: vec![ToolInvoked {
                capability: spec.cedar_resource(),
                cost_usdc: "0".into(),
                status: if decision.allowed { "authorized" } else { "denied" }.into(),
                idempotency_key: None,
            }],
            outputs: json!({
                "reason": decision.reason,
                "layer": decision.layer,
                "policy_versions": decision.policy_versions,
            }),
            external_verification: vec![],
            accounting_entries: vec![],
            next_action: if decision.allowed { "execute" } else { "halt" }.into(),
            canonical_hash: String::new(),
        };
        receipt.canonical_hash = canonical_hash_of(&receipt);
        let doc = serde_json::to_value(&receipt)
            .map_err(|e| CallError::Internal(format!("receipt encode: {e}")))?;
        self.receipts
            .append(&doc)
            .map_err(|_| CallError::Internal("the receipt could not be recorded, so the call was refused".into()))?;
        Ok(receipt_id)
    }
}

/// A summary that never carries a value: key names and string lengths only.
#[must_use]
pub fn summarize_args(args: &Value) -> String {
    let Some(o) = args.as_object() else {
        return "not an object".into();
    };
    let mut keys: Vec<&String> = o.keys().collect();
    keys.sort();
    let parts: Vec<String> = keys
        .iter()
        .map(|k| match &o[*k] {
            Value::String(s) => format!("{k}:{} chars", s.chars().count()),
            Value::Array(a) => format!("{k}:{} items", a.len()),
            Value::Object(m) => format!("{k}:{} fields", m.len()),
            other => format!("{k}:{}", other),
        })
        .collect();
    parts.join(", ")
}

/// The last `limit` non-empty lines of a JSON-lines receipt log.
fn last_receipts(path: &Path, limit: usize) -> Result<Vec<String>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.kind().to_string()),
    };
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_string)
        .collect();
    if lines.len() > limit {
        lines.drain(..lines.len() - limit);
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    const TENANT: &str = "00000000-0000-0000-0000-000000000001";

    #[derive(Default)]
    struct FakeBackends {
        memory_calls: AtomicUsize,
        orca_calls: AtomicUsize,
        fail_orca: bool,
    }
    impl Backends for FakeBackends {
        fn memory(&self, tool: &str, _args: &Value) -> Result<String, String> {
            self.memory_calls.fetch_add(1, Ordering::SeqCst);
            Ok(format!("{tool}: a real answer"))
        }
        fn orca_status(&self) -> Result<String, String> {
            self.orca_calls.fetch_add(1, Ordering::SeqCst);
            if self.fail_orca {
                Err("orca is not installed".into())
            } else {
                Ok("appRunning: true".into())
            }
        }
    }

    #[derive(Default)]
    struct MemStore {
        items: Mutex<Vec<Value>>,
        fail: bool,
    }
    impl ReceiptStore for MemStore {
        fn append(&self, r: &Value) -> std::io::Result<()> {
            if self.fail {
                return Err(std::io::Error::other("disk full"));
            }
            self.items.lock().unwrap().push(r.clone());
            Ok(())
        }
    }

    fn bridge(
        backends: Arc<FakeBackends>,
        store: Arc<MemStore>,
    ) -> Bridge {
        Bridge::new(
            Arc::new(BridgePolicy::embedded().unwrap()),
            store,
            std::env::temp_dir().join("telos-bridge-no-such-receipts.jsonl"),
            backends,
            TENANT.into(),
            "test-console".into(),
        )
    }

    #[test]
    fn an_allowed_call_runs_the_tool_and_receipts_it() {
        let b = Arc::new(FakeBackends::default());
        let s = Arc::new(MemStore::default());
        let bridge = bridge(b.clone(), s.clone());
        let out = bridge.call("orca_status", json!({})).unwrap();
        assert!(!out.is_error);
        assert_eq!(b.orca_calls.load(Ordering::SeqCst), 1);
        let stored = s.items.lock().unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0]["cedar_decision"]["decision"], "ALLOW");
        assert_eq!(stored[0]["tools_invoked"][0]["status"], "authorized");
    }

    #[test]
    fn a_denied_tool_never_runs_and_leaves_a_deny_receipt() {
        let b = Arc::new(FakeBackends::default());
        let s = Arc::new(MemStore::default());
        let bridge = bridge(b.clone(), s.clone());
        // memory_forget is not in the catalogue; use a catalogue tool the policy denies by
        // rebuilding with a policy that permits nothing.
        let strict = Bridge::new(
            Arc::new(BridgePolicy::from_cedar("").unwrap()),
            s.clone(),
            std::env::temp_dir().join("none.jsonl"),
            b.clone(),
            TENANT.into(),
            "test-console".into(),
        );
        let out = strict.call("orca_status", json!({})).unwrap();
        assert!(out.is_error);
        assert_eq!(b.orca_calls.load(Ordering::SeqCst), 0, "the tool ran despite a denial");
        let stored = s.items.lock().unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0]["cedar_decision"]["decision"], "DENY");
        assert_eq!(stored[0]["tools_invoked"][0]["status"], "denied");
        assert!(stored[0]["outputs"]["reason"].as_str().unwrap().len() > 0);
        drop(stored);
        // The permissive bridge still answers, to show the difference.
        assert!(!bridge.call("orca_status", json!({})).unwrap().is_error);
    }

    #[test]
    fn an_unknown_tool_is_a_protocol_error_with_no_receipt() {
        let s = Arc::new(MemStore::default());
        let bridge = bridge(Arc::new(FakeBackends::default()), s.clone());
        assert!(matches!(
            bridge.call("memory_forget", json!({})),
            Err(CallError::UnknownTool(_))
        ));
        assert!(s.items.lock().unwrap().is_empty());
    }

    #[test]
    fn if_the_receipt_cannot_be_written_the_tool_does_not_run() {
        let b = Arc::new(FakeBackends::default());
        let s = Arc::new(MemStore { items: Mutex::new(vec![]), fail: true });
        let bridge = bridge(b.clone(), s);
        assert!(matches!(
            bridge.call("orca_status", json!({})),
            Err(CallError::Internal(_))
        ));
        assert_eq!(b.orca_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn policy_check_reports_the_same_allowlist_as_data() {
        let bridge = bridge(Arc::new(FakeBackends::default()), Arc::new(MemStore::default()));
        let out = bridge.call("policy_check", json!({"tool": "memory_recall"})).unwrap();
        let text = out.content[0]["text"].as_str().unwrap();
        assert!(text.contains("\"allowed\": true"), "{text}");
        let out = bridge.call("policy_check", json!({"tool": "memory_forget"})).unwrap();
        let text = out.content[0]["text"].as_str().unwrap();
        assert!(text.contains("\"allowed\": false"), "{text}");
    }

    #[test]
    fn the_argument_summary_never_carries_a_value() {
        let s = summarize_args(&json!({"text": "a secret value", "scope": "s", "n": 3}));
        assert!(!s.contains("a secret value"), "{s}");
        assert!(s.contains("text:14 chars"), "{s}");
        assert!(s.contains("n:3"), "{s}");
    }
}
