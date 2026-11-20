//! W02-T5 — read-only LSP diagnostics.
//!
//! Diagnostics only; code actions and writes MUST be refused. Control
//! `ctrl-w02-lsp-write` enables a code-action request and requires the refusal
//! test below to redden.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::seam;
use telos_agent::tools::lsp::{LspClient, LspTransport};
use telos_agent::types::{ApprovalMode, ToolCall, Toolset};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-lsp-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("mkdir work dir");
    Dir(p)
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../domains/tiny/fixtures/tools")
        .canonicalize()
        .expect("fixtures dir")
}

fn host(dir: &Path, mode: ApprovalMode) -> telos_agent::SessionHost {
    let mut host = telos_agent::SessionHost::open(
        &dir.join("events.jsonl"),
        dir,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        "lsp",
        None,
    )
    .expect("open host");
    // INTENT-W44: this suite is about diagnostics, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "lsp-fixture");
    host.set_deployment(deployment, authority);
    host
}

fn dispatch(
    host: &mut telos_agent::SessionHost,
    name: &str,
    args: serde_json::Value,
) -> telos_agent::types::ToolResult {
    let call = ToolCall {
        call_id: format!("call_{name}"),
        name: name.into(),
        args,
    };
    seam::dispatch(host, &call, 0).expect("dispatch")
}

/// A transport that replays a fixed response.
struct FixtureTransport(serde_json::Value);

impl LspTransport for FixtureTransport {
    fn request(
        &mut self,
        _method: &str,
        _params: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        Ok(self.0.clone())
    }
}

#[test]
fn fixture_diagnostics_are_parsed_and_reported() {
    let dir = workdir("parse");
    let text = std::fs::read_to_string(fixtures().join("lsp-diagnostics.json")).expect("fixture");
    let payload: serde_json::Value = serde_json::from_str(&text).expect("json");
    let mut host = host(&dir.0, ApprovalMode::Sovereign);
    host.set_lsp_transport(Box::new(FixtureTransport(payload)));
    std::fs::write(dir.0.join("a.rs"), "fn main() {}\n").expect("seed");

    let result = dispatch(
        &mut host,
        "lsp_diagnostics",
        serde_json::json!({"path": "a.rs"}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert!(
        result
            .output
            .contains("a.rs:5:3: error: cannot find value `x` in this scope (rustc)"),
        "{}",
        result.output
    );
    assert!(result.output.contains("unused import"), "{}", result.output);
}

#[test]
fn a_down_server_degrades_to_a_notice() {
    let dir = workdir("down");
    std::fs::write(dir.0.join("a.rs"), "fn main() {}\n").expect("seed");
    let mut host = host(&dir.0, ApprovalMode::Sovereign);
    // no transport installed: the default is the down transport
    let result = dispatch(
        &mut host,
        "lsp_diagnostics",
        serde_json::json!({"path": "a.rs"}),
    );
    assert!(
        result.ok,
        "a down server MUST NOT fail the turn: {:?}",
        result.error
    );
    assert!(
        result.output.contains("no diagnostics"),
        "{}",
        result.output
    );
    assert!(result.output.contains("server"), "{}", result.output);
}

/// W02 fix pass, finding 5: only transport-down is a notice. A response we
/// cannot parse is a typed error, never a success (TRUST #6).
#[test]
fn a_malformed_response_is_a_typed_error_not_a_notice() {
    let dir = workdir("malformed");
    std::fs::write(dir.0.join("a.rs"), "fn main() {}\n").expect("seed");
    let mut host = host(&dir.0, ApprovalMode::Sovereign);
    host.set_lsp_transport(Box::new(FixtureTransport(
        serde_json::json!({"nope": true}),
    )));
    let result = dispatch(
        &mut host,
        "lsp_diagnostics",
        serde_json::json!({"path": "a.rs"}),
    );
    assert!(!result.ok, "a malformed response MUST NOT be a success");
    assert!(
        result
            .error
            .clone()
            .unwrap_or_default()
            .contains("malformed"),
        "{:?}",
        result.error
    );
}

#[test]
fn code_action_requests_are_refused_read_only() {
    let mut client = LspClient::new(FixtureTransport(serde_json::json!({"ok": true})));
    let err = client
        .request("textDocument/codeAction", &serde_json::json!({}))
        .expect_err("a code-action request MUST be refused");
    assert!(err.contains("read-only"), "{err}");
}

#[test]
fn diagnostics_are_read_only_at_the_approval_boundary() {
    let dir = workdir("guarded");
    std::fs::write(dir.0.join("a.rs"), "fn main() {}\n").expect("seed");
    let mut host = host(&dir.0, ApprovalMode::Guarded);
    let result = dispatch(
        &mut host,
        "lsp_diagnostics",
        serde_json::json!({"path": "a.rs"}),
    );
    assert!(
        result.ok,
        "read-only diagnostics must run under Guarded: {:?}",
        result.error
    );
    assert!(!host
        .events()
        .iter()
        .any(|e| e.kind.tag() == "approval_denied"));
}
