//! W02-T4 — MCP catalog v0: namespaced `server_tool`, registration-time schema
//! validation, one registry shared with the native tools.
//!
//! Control `ctrl-w02-mcp-namespace` drops the `server_` prefix; the collision
//! test below must then redden.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::seam;
use telos_agent::types::{ApprovalMode, ToolCall, Toolset};
use telos_agent::HostBoundary;

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-mcp-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("mkdir work dir");
    Dir(p)
}

fn host(dir: &Path) -> telos_agent::SessionHost {
    let mut host = telos_agent::SessionHost::open(
        &dir.join("events.jsonl"),
        dir,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "mcp",
        None,
    )
    .expect("open host");
    // INTENT-W44: this suite is about the MCP catalog, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "mcp-catalog-fixture");
    host.set_deployment(deployment, authority);
    host
}

fn schema() -> serde_json::Value {
    serde_json::json!({"type": "object", "properties": {"q": {"type": "string"}}, "required": []})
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

#[test]
fn a_registered_mcp_tool_joins_the_one_registry_and_the_wire_specs() {
    let dir = workdir("register");
    let mut host = host(&dir.0);
    let name = host
        .register_mcp_tool("github", "create-issue", "d", schema())
        .expect("register");
    assert_eq!(name, "github_create-issue");
    assert!(host
        .tool_specs()
        .iter()
        .any(|s| s.name == "github_create-issue"));
    // the native tools are still there: one registry, not a second stack
    assert!(host.tool_specs().iter().any(|s| s.name == "read"));
}

#[test]
fn namespacing_prevents_a_collision_with_a_native_tool() {
    let dir = workdir("collision");
    let mut host = host(&dir.0);
    // An MCP tool whose short name is `read` MUST NOT shadow the native `read`.
    let name = host
        .register_mcp_tool("mock", "read", "d", schema())
        .expect("register");
    assert_eq!(name, "mock_read");
    let reads: Vec<&str> = host
        .tool_specs()
        .iter()
        .map(|s| s.name.as_str())
        .filter(|n| *n == "read" || *n == "mock_read")
        .collect();
    assert_eq!(reads, vec!["read", "mock_read"]);

    let result = dispatch(&mut host, "mock_read", serde_json::json!({"q": "x"}));
    assert!(result.ok, "{:?}", result.error);
    assert!(result.output.contains("mcp mock_read"), "{}", result.output);
}

#[test]
fn duplicate_names_are_rejected_at_registration() {
    let dir = workdir("dupe");
    let mut host = host(&dir.0);
    host.register_mcp_tool("srv", "do", "d", schema())
        .expect("first");
    assert!(host.register_mcp_tool("srv", "do", "d", schema()).is_err());
}

/// W02 fix pass, finding 4: a namespaced name can spell a native one
/// (`lsp` + `diagnostics` → `lsp_diagnostics`); registration must reject it so
/// the wire array never carries two specs of the same name.
#[test]
fn mcp_registration_cannot_take_a_native_tool_name() {
    let dir = workdir("native-collision");
    let mut host = host(&dir.0);
    let err = host
        .register_mcp_tool("lsp", "diagnostics", "d", schema())
        .expect_err("a native-name collision MUST be rejected");
    assert!(err.contains("native"), "{err}");
    let specs: Vec<&str> = host
        .tool_specs()
        .iter()
        .map(|s| s.name.as_str())
        .filter(|n| *n == "lsp_diagnostics")
        .collect();
    assert_eq!(specs.len(), 1, "exactly one native lsp_diagnostics spec");

    // A namespace that does not spell a native name still registers.
    let name = host
        .register_mcp_tool("lsp", "diagnose", "d", schema())
        .expect("non-colliding registration");
    assert_eq!(name, "lsp_diagnose");
}

#[test]
fn malformed_mcp_schema_is_rejected_at_registration() {
    let dir = workdir("malformed");
    let mut host = host(&dir.0);
    let err = host
        .register_mcp_tool("srv", "bad", "d", serde_json::json!({"type": "string"}))
        .expect_err("must reject");
    assert!(err.contains("malformed schema"), "{err}");
    assert!(host
        .register_mcp_tool("srv", "bad2", "d", serde_json::json!({"type": "object"}))
        .is_err());
}

#[test]
fn unknown_server_tool_is_unknown_not_executed() {
    let dir = workdir("unknown");
    let mut host = host(&dir.0);
    let result = dispatch(&mut host, "ghost_ping", serde_json::json!({}));
    assert!(!result.ok);
    assert!(
        result
            .error
            .clone()
            .unwrap_or_default()
            .contains("unknown tool"),
        "{:?}",
        result.error
    );
}

#[test]
fn mcp_calls_cross_the_approval_boundary_like_native_tools() {
    let dir = workdir("guarded");
    let mut host = telos_agent::SessionHost::open(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Guarded)),
        Toolset::Coding,
        "mcp-guarded",
        None,
    )
    .expect("open");
    // INTENT-W44: this suite is about the approval boundary, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "mcp-catalog-fixture");
    host.set_deployment(deployment, authority);
    host.register_mcp_tool("srv", "mutate", "d", schema())
        .expect("register");
    // MCP tools are mutating by default (fail-closed danger classification).
    let result = dispatch(&mut host, "srv_mutate", serde_json::json!({}));
    assert!(
        !result.ok,
        "a mutating MCP call MUST be denied under Guarded"
    );
    assert!(host
        .events()
        .iter()
        .any(|e| e.kind.tag() == "approval_denied"));
}
