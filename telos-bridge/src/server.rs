//! The MCP endpoint over HTTP: bearer auth first, then `conduit-mcp`'s one
//! dispatch, then the bridge's governed call.

use std::sync::Arc;

use conduit_mcp::{route_value, Describe, Routed, ServerInfo};
use serde_json::Value;
use telos_gate_core::util::constant_time_eq;

use crate::bridge::Bridge;
use crate::http::{Endpoint, Reply, Request};
use crate::slot::Token;

impl Describe for Bridge {
    fn info(&self) -> ServerInfo {
        let mut info = ServerInfo::new("telos-bridge", env!("CARGO_PKG_VERSION"));
        info.instructions = Some(
            "The governed Telos/Orca bridge. Every call is Cedar-authorized and receipted. \
             Read-only tools: memory_recall, policy_check, receipt_list, orca_status. \
             The one writing tool is memory_record."
                .into(),
        );
        info
    }

    fn tools(&self) -> Vec<conduit_mcp::Tool> {
        self.descriptors()
    }
}

/// The HTTP endpoint.
pub struct McpEndpoint {
    bridge: Arc<Bridge>,
    token: Token,
}

impl McpEndpoint {
    #[must_use]
    pub fn new(bridge: Arc<Bridge>, token: Token) -> Self {
        Self { bridge, token }
    }

    fn authorized(&self, header: Option<&str>) -> bool {
        let Some(v) = header else { return false };
        let Some(presented) = v.strip_prefix("Bearer ") else {
            return false;
        };
        constant_time_eq(presented.trim().as_bytes(), self.token.as_bytes())
    }

    fn mcp(&self, request: Request<'_>) -> Reply {
        // Authentication before the body is looked at, like the gate service.
        if !self.authorized(request.header("authorization")) {
            return Reply::json(401, r#"{"error":"unauthorized"}"#);
        }
        let parsed: Value = match serde_json::from_slice(request.body) {
            Ok(v) => v,
            Err(_) => return Reply::json(400, r#"{"error":"bad_request"}"#),
        };
        // A client that names a protocol revision this core does not speak is
        // told so; the header is optional on the first request.
        if let Some(version) = request.header("mcp-protocol-version") {
            if !conduit_mcp::SUPPORTED_PROTOCOLS.contains(&version) {
                return Reply::json(400, r#"{"error":"unsupported_protocol_version"}"#);
            }
        }
        match route_value(self.bridge.as_ref(), &parsed) {
            Routed::Silent => Reply::json(202, ""),
            Routed::Reply(v) => Reply::json(200, v.to_string()),
            Routed::Call { id, name, arguments } => {
                let outcome = self.bridge.call(&name, arguments);
                Reply::json(200, conduit_mcp::call_response(id, outcome).to_string())
            }
        }
    }
}

impl Endpoint for McpEndpoint {
    fn handle(&self, request: Request<'_>) -> Reply {
        match (request.method, request.path) {
            ("GET", "/healthz") => Reply::json(200, r#"{"status":"ok"}"#),
            ("POST", "/mcp") => self.mcp(request),
            ("GET" | "DELETE" | "PUT", "/mcp") => {
                Reply::json(405, r#"{"error":"method_not_allowed"}"#)
            }
            _ => Reply::json(404, r#"{"error":"not_found"}"#),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::Backends;
    use crate::policy::BridgePolicy;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    use telos_gate_core::receipt_log::ReceiptStore;

    const TOKEN: &str = "synthetic-bridge-token-0123456789abcdef0123456789abcdef";
    const OTHER: &str = "another-principal-token-0123456789abcdef0123456789ab";

    #[derive(Default)]
    struct Fake {
        memory: AtomicUsize,
        orca: AtomicUsize,
    }
    impl Backends for Fake {
        fn memory(&self, tool: &str, _args: &Value) -> Result<String, String> {
            self.memory.fetch_add(1, Ordering::SeqCst);
            Ok(format!("{tool}: synthetic memory answer"))
        }
        fn orca_status(&self) -> Result<String, String> {
            self.orca.fetch_add(1, Ordering::SeqCst);
            Ok("appRunning: true".into())
        }
    }

    #[derive(Default)]
    struct Store(Mutex<Vec<Value>>);
    impl ReceiptStore for Store {
        fn append(&self, r: &Value) -> std::io::Result<()> {
            self.0.lock().unwrap().push(r.clone());
            Ok(())
        }
    }

    fn endpoint() -> (McpEndpoint, Arc<Fake>, Arc<Store>) {
        let backends = Arc::new(Fake::default());
        let store = Arc::new(Store::default());
        let bridge = Arc::new(Bridge::new(
            Arc::new(BridgePolicy::embedded().unwrap()),
            store.clone(),
            std::env::temp_dir().join("telos-bridge-test-receipts.jsonl"),
            backends.clone(),
            "00000000-0000-0000-0000-000000000001".into(),
            "test-console".into(),
        ));
        (
            McpEndpoint::new(bridge, crate::slot::Token::for_test(TOKEN)),
            backends,
            store,
        )
    }

    fn request<'a>(method: &'a str, path: &'a str, body: &'a [u8], headers: &'a [(String, String)]) -> Request<'a> {
        Request { method, path, headers, body }
    }

    fn post(e: &McpEndpoint, auth: Option<&str>, body: &str) -> Reply {
        let headers = vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("authorization".to_string(), auth.unwrap_or("").to_string()),
        ];
        e.handle(request("POST", "/mcp", body.as_bytes(), &headers))
    }

    #[test]
    fn no_token_and_a_bogus_token_are_401_before_anything_else() {
        let (e, b, s) = endpoint();
        for auth in [None, Some("Bearer wrong-token-that-is-long-enough-0123456789"), Some("Basic abc"), Some("Bearer ")] {
            let r = post(&e, auth, "not even json");
            assert_eq!(r.status, 401, "{auth:?}");
            assert_eq!(r.body, r#"{"error":"unauthorized"}"#);
            assert!(!r.body.contains(TOKEN));
        }
        assert_eq!(b.memory.load(Ordering::SeqCst) + b.orca.load(Ordering::SeqCst), 0);
        assert!(s.0.lock().unwrap().is_empty());
    }

    #[test]
    fn a_token_of_a_different_principal_is_refused() {
        let (e, _, _) = endpoint();
        let r = post(&e, Some(&format!("Bearer {OTHER}")), "{}");
        assert_eq!(r.status, 401);
    }

    #[test]
    fn initialize_and_tools_list_work_with_the_right_token() {
        let (e, _, _) = endpoint();
        let auth = format!("Bearer {TOKEN}");
        let r = post(&e, Some(&auth), r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#);
        assert_eq!(r.status, 200, "{}", r.body);
        assert!(r.body.contains("\"name\":\"telos-bridge\""), "{}", r.body);
        let r = post(&e, Some(&auth), r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        for name in ["memory_recall", "memory_record", "policy_check", "receipt_list", "orca_status"] {
            assert!(r.body.contains(name), "{name} missing: {}", r.body);
        }
        assert!(!r.body.contains("memory_forget"));
    }

    #[test]
    fn an_allowed_call_runs_and_a_denied_tool_is_refused_by_policy() {
        let (e, b, s) = endpoint();
        let auth = format!("Bearer {TOKEN}");
        let r = post(&e, Some(&auth), r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"orca_status","arguments":{}}}"#);
        assert_eq!(r.status, 200);
        assert!(r.body.contains("appRunning"), "{}", r.body);
        assert_eq!(b.orca.load(Ordering::SeqCst), 1);
        // policy_check names a tool outside the allowlist: the answer carries the reason.
        let r = post(&e, Some(&auth), r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"policy_check","arguments":{"tool":"memory_forget"}}}"#);
        assert_eq!(r.status, 200);
        let outer: Value = serde_json::from_str(&r.body).unwrap();
        let inner: Value = serde_json::from_str(outer["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(inner["allowed"], false);
        assert_eq!(inner["layer"], "cedar");
        // Unknown tool: a JSON-RPC protocol error, no tool run.
        let r = post(&e, Some(&auth), r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"memory_forget","arguments":{}}}"#);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["error"]["code"], -32602);
        // orca_status and policy_check were receipted; the unknown tool was not.
        assert_eq!(s.0.lock().unwrap().len(), 2);
        assert!(!r.body.contains(TOKEN));
    }

    #[test]
    fn routing_and_methods() {
        let (e, _, _) = endpoint();
        let empty: &[(String, String)] = &[];
        assert_eq!(e.handle(request("GET", "/healthz", b"", empty)).status, 200);
        assert_eq!(e.handle(request("GET", "/mcp", b"", empty)).status, 405);
        assert_eq!(e.handle(request("DELETE", "/mcp", b"", empty)).status, 405);
        assert_eq!(e.handle(request("POST", "/other", b"", empty)).status, 404);
        assert_eq!(post(&e, Some(&format!("Bearer {TOKEN}")), "not json").status, 400);
    }
}
