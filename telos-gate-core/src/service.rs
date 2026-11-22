//! The gate's decision path, transport-free: validate, authenticate, decide, record, answer.
//!
//! Order matters and is tested: authentication happens before the body is looked at; the receipt
//! is on disk **before** the answer is returned; any internal failure is a generic `500` (the
//! caller treats every non-200 as a denial, so nothing fails open and nothing internal leaks).

use std::sync::Arc;

use serde_json::{json, Value};

use crate::receipt_log::ReceiptStore;
use crate::util::{constant_time_eq, now_rfc3339, random_hex};
use crate::wire::{GateRequest, GateResponse, ReceiptRef};

/// Longest `reason` returned to the caller (it reaches a model).
pub const MAX_REASON_CHARS: usize = 300;
/// Shortest bearer token the service will start with.
pub const MIN_TOKEN_CHARS: usize = 16;

/// What the policy engine decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineDecision {
    /// Whether every layer permits.
    pub allowed: bool,
    /// The engine's reason (policy text, never user data).
    pub reason: String,
    /// The layer that decided (`cedar`, `zen`, ...), for the receipt.
    pub layer: Option<String>,
    /// Policy bundle hashes the decision was made under (pinned in the receipt).
    pub policy_versions: std::collections::BTreeMap<String, String>,
}

/// The policy engine behind the service. The binary implements it with `telos-policy`.
pub trait Decider: Send + Sync {
    /// Decide. `Err` is an internal failure (answered `500`, which denies at the caller).
    fn decide(&self, req: &GateRequest) -> Result<EngineDecision, String>;
    /// The receipt of record for this decision: the document to persist and its content hash.
    fn receipt(
        &self,
        req: &GateRequest,
        decision: &EngineDecision,
        receipt_id: &str,
        at: &str,
    ) -> Result<(Value, Option<String>), String>;
}

/// An HTTP-agnostic reply: status and a JSON body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
}

fn error(status: u16, kind: &str) -> Reply {
    Reply {
        status,
        body: json!({ "error": kind }).to_string(),
    }
}

fn clean(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        })
        .collect();
    if cleaned.chars().count() <= MAX_REASON_CHARS {
        cleaned
    } else {
        let mut out: String = cleaned.chars().take(MAX_REASON_CHARS - 1).collect();
        out.push('…');
        out
    }
}

/// The service.
pub struct GateService {
    decider: Arc<dyn Decider>,
    store: Arc<dyn ReceiptStore>,
    token: String,
}

impl GateService {
    /// `token` is the bearer token callers must present (at least [`MIN_TOKEN_CHARS`]).
    pub fn new(
        decider: Arc<dyn Decider>,
        store: Arc<dyn ReceiptStore>,
        token: &str,
    ) -> Result<GateService, &'static str> {
        if token.chars().count() < MIN_TOKEN_CHARS
            || token.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err("the token must be at least 16 characters with no whitespace");
        }
        Ok(GateService {
            decider,
            store,
            token: token.to_string(),
        })
    }

    fn authorized(&self, header: Option<&str>) -> bool {
        let Some(v) = header else { return false };
        let Some(presented) = v.strip_prefix("Bearer ") else {
            return false;
        };
        constant_time_eq(presented.trim().as_bytes(), self.token.as_bytes())
    }

    /// Route one request.
    pub fn handle(
        &self,
        method: &str,
        path: &str,
        authorization: Option<&str>,
        body: &[u8],
    ) -> Reply {
        match path {
            "/healthz" => {
                if method == "GET" {
                    Reply {
                        status: 200,
                        body: r#"{"status":"ok"}"#.into(),
                    }
                } else {
                    error(405, "method_not_allowed")
                }
            }
            "/v1/gate" => {
                if method != "POST" {
                    return error(405, "method_not_allowed");
                }
                if !self.authorized(authorization) {
                    return error(401, "unauthorized");
                }
                self.gate(body)
            }
            _ => error(404, "not_found"),
        }
    }

    fn gate(&self, body: &[u8]) -> Reply {
        let req: GateRequest = match serde_json::from_slice(body) {
            Ok(r) => r,
            Err(_) => return error(400, "bad_request"),
        };
        if let Err(field) = req.validate() {
            return Reply {
                status: 400,
                body: json!({"error": "bad_request", "detail": field}).to_string(),
            };
        }
        let Ok(decision) = self.decider.decide(&req) else {
            return error(500, "internal");
        };
        let Some(id_hex) = random_hex(12) else {
            return error(500, "internal");
        };
        let receipt_id = format!("telos_{id_hex}");
        let Ok((document, hash)) =
            self.decider
                .receipt(&req, &decision, &receipt_id, &now_rfc3339())
        else {
            return error(500, "internal");
        };
        // Durable before we answer: an answer the caller acted on always has a receipt on disk.
        if self.store.append(&document).is_err() {
            return error(500, "internal");
        }
        let response = GateResponse {
            decision: if decision.allowed { "allow" } else { "deny" }.to_string(),
            reason: if decision.allowed {
                None
            } else {
                Some(clean(&decision.reason))
            },
            ticket: None,
            receipt: Some(ReceiptRef {
                id: receipt_id,
                hash,
            }),
        };
        match serde_json::to_string(&response) {
            Ok(body) => Reply { status: 200, body },
            Err(_) => error(500, "internal"),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::wire::tests_support::FIXTURE_REQUEST;
    use std::sync::Mutex;

    pub const TOKEN: &str = "gate-test-token-0123456789";

    /// Allows everything except the tool `rm_everything`; the receipt hash is a fixed string.
    pub struct TestDecider {
        pub fail_decide: bool,
        pub fail_receipt: bool,
        pub seen: Mutex<Vec<GateRequest>>,
    }
    impl TestDecider {
        pub fn new() -> Arc<TestDecider> {
            Arc::new(TestDecider {
                fail_decide: false,
                fail_receipt: false,
                seen: Mutex::new(Vec::new()),
            })
        }
    }
    impl Decider for TestDecider {
        fn decide(&self, req: &GateRequest) -> Result<EngineDecision, String> {
            self.seen.lock().unwrap().push(req.clone());
            if self.fail_decide {
                return Err("engine exploded password=hunter2".into());
            }
            if req.tool == "rm_everything" {
                Ok(EngineDecision {
                    allowed: false,
                    reason: "cedar policy denies\u{7}".into(),
                    layer: Some("cedar".into()),
                    policy_versions: Default::default(),
                })
            } else {
                Ok(EngineDecision {
                    allowed: true,
                    reason: "all layers permit".into(),
                    layer: Some("cedar".into()),
                    policy_versions: Default::default(),
                })
            }
        }
        fn receipt(
            &self,
            req: &GateRequest,
            d: &EngineDecision,
            id: &str,
            at: &str,
        ) -> Result<(Value, Option<String>), String> {
            if self.fail_receipt {
                return Err("no".into());
            }
            Ok((
                json!({"receipt_id": id, "emitted_at": at, "tool": req.tool, "allowed": d.allowed,
                       "args_summary": req.args_summary, "canonical_hash": "0xfeed"}),
                Some("0xfeed".into()),
            ))
        }
    }

    #[derive(Default)]
    pub struct MemStore {
        pub items: Mutex<Vec<Value>>,
        pub fail: bool,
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

    pub fn service(d: Arc<TestDecider>, s: Arc<MemStore>) -> GateService {
        GateService::new(d, s, TOKEN).unwrap()
    }

    fn auth() -> String {
        format!("Bearer {TOKEN}")
    }

    #[test]
    fn allow_records_a_receipt_then_answers_with_its_id_and_hash() {
        let (d, s) = (TestDecider::new(), Arc::new(MemStore::default()));
        let svc = service(d.clone(), s.clone());
        let r = svc.handle(
            "POST",
            "/v1/gate",
            Some(&auth()),
            FIXTURE_REQUEST.as_bytes(),
        );
        assert_eq!(r.status, 200, "{}", r.body);
        let resp: GateResponse = serde_json::from_str(&r.body).unwrap();
        assert_eq!(resp.decision, "allow");
        assert_eq!(resp.reason, None);
        let receipt = resp.receipt.unwrap();
        assert!(receipt.id.starts_with("telos_") && receipt.id.len() == 6 + 24);
        assert_eq!(receipt.hash.as_deref(), Some("0xfeed"));
        let stored = s.items.lock().unwrap().clone();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0]["receipt_id"], receipt.id);
        assert_eq!(d.seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn deny_carries_a_cleaned_reason_and_is_also_recorded() {
        let (d, s) = (TestDecider::new(), Arc::new(MemStore::default()));
        let svc = service(d, s.clone());
        let body = FIXTURE_REQUEST.replace("argocd_sync", "rm_everything");
        let r = svc.handle("POST", "/v1/gate", Some(&auth()), body.as_bytes());
        assert_eq!(r.status, 200);
        let resp: GateResponse = serde_json::from_str(&r.body).unwrap();
        assert_eq!(resp.decision, "deny");
        assert_eq!(resp.reason.as_deref(), Some("cedar policy denies"));
        assert_eq!(
            s.items.lock().unwrap().len(),
            1,
            "a denial leaves a receipt too"
        );
    }

    #[test]
    fn authentication_comes_before_anything_else() {
        let (d, s) = (TestDecider::new(), Arc::new(MemStore::default()));
        let svc = service(d.clone(), s.clone());
        for header in [
            None,
            Some("Bearer wrong-token-of-the-wrong-sort"),
            Some("bearer gate-test-token-0123456789"),
            Some("Basic Z2F0ZS10ZXN0"),
            Some(""),
            Some("Bearer "),
        ] {
            let r = svc.handle("POST", "/v1/gate", header, b"not even json");
            assert_eq!(r.status, 401, "{header:?}");
            assert_eq!(r.body, r#"{"error":"unauthorized"}"#);
        }
        assert!(d.seen.lock().unwrap().is_empty() && s.items.lock().unwrap().is_empty());
    }

    #[test]
    fn malformed_requests_are_400_and_never_reach_the_engine() {
        let (d, s) = (TestDecider::new(), Arc::new(MemStore::default()));
        let svc = service(d.clone(), s.clone());
        for body in [
            "",
            "{",
            "[]",
            r#"{"version":1}"#,
            &FIXTURE_REQUEST.replace("\"version\":1", "\"version\":9"),
            &FIXTURE_REQUEST.replace("destructive", "catastrophic"),
            &FIXTURE_REQUEST.replace("sre-mcp", "a b"),
        ] {
            let r = svc.handle("POST", "/v1/gate", Some(&auth()), body.as_bytes());
            assert_eq!(r.status, 400, "{body}");
        }
        assert!(d.seen.lock().unwrap().is_empty());
        assert!(s.items.lock().unwrap().is_empty());
    }

    #[test]
    fn internal_failures_are_a_generic_500_that_leaks_nothing() {
        let svc = service(
            Arc::new(TestDecider {
                fail_decide: true,
                fail_receipt: false,
                seen: Mutex::new(vec![]),
            }),
            Arc::new(MemStore::default()),
        );
        let r = svc.handle(
            "POST",
            "/v1/gate",
            Some(&auth()),
            FIXTURE_REQUEST.as_bytes(),
        );
        assert_eq!(
            (r.status, r.body.as_str()),
            (500, r#"{"error":"internal"}"#)
        );
        let svc = service(
            Arc::new(TestDecider {
                fail_decide: false,
                fail_receipt: true,
                seen: Mutex::new(vec![]),
            }),
            Arc::new(MemStore::default()),
        );
        assert_eq!(
            svc.handle(
                "POST",
                "/v1/gate",
                Some(&auth()),
                FIXTURE_REQUEST.as_bytes()
            )
            .status,
            500
        );
    }

    #[test]
    fn if_the_receipt_cannot_be_written_there_is_no_allow() {
        let store = Arc::new(MemStore {
            items: Mutex::new(vec![]),
            fail: true,
        });
        let svc = service(TestDecider::new(), store);
        let r = svc.handle(
            "POST",
            "/v1/gate",
            Some(&auth()),
            FIXTURE_REQUEST.as_bytes(),
        );
        assert_eq!(r.status, 500);
        assert!(!r.body.contains("allow"));
    }

    #[test]
    fn routing_methods_and_health() {
        let svc = service(TestDecider::new(), Arc::new(MemStore::default()));
        assert_eq!(svc.handle("GET", "/healthz", None, b"").status, 200);
        assert_eq!(svc.handle("POST", "/healthz", None, b"").status, 405);
        assert_eq!(
            svc.handle("GET", "/v1/gate", Some(&auth()), b"").status,
            405
        );
        assert_eq!(
            svc.handle("POST", "/v1/other", Some(&auth()), b"").status,
            404
        );
        assert_eq!(svc.handle("POST", "/", None, b"").status, 404);
    }

    #[test]
    fn weak_tokens_are_refused_at_construction() {
        for t in [
            "",
            "short",
            "has a space in the middle of it",
            "tab\there-0123456789",
        ] {
            assert!(
                GateService::new(TestDecider::new(), Arc::new(MemStore::default()), t).is_err(),
                "{t:?}"
            );
        }
    }

    #[test]
    fn a_long_reason_is_clipped() {
        assert_eq!(clean(&"x".repeat(1000)).chars().count(), MAX_REASON_CHARS);
        assert_eq!(clean("a\nb\u{202e}c\u{200b}d"), "abcd");
    }
}
