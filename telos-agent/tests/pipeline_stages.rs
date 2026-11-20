//! W02-T7 — one pipeline: validate → policy → sandbox → execute → record for
//! every tool.
//!
//! Control `ctrl-w02-approval-bypass` forces `allow_all` at the boundary; the
//! guarded-denial e2e must then redden (see `scripts/w02-controls.py`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::seam;
use telos_agent::tools::sandbox::SandboxPolicy;
use telos_agent::types::{ApprovalMode, EventKind, ToolCall, Toolset};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-pipe-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("mkdir work dir");
    Dir(p)
}

fn host(dir: &Path, mode: ApprovalMode) -> telos_agent::SessionHost {
    let mut host = telos_agent::SessionHost::open(
        &dir.join("events.jsonl"),
        dir,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        "pipeline",
        None,
    )
    .expect("open host");
    // INTENT-W44: this suite is about the pipeline, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "pipeline-fixture");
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

#[test]
fn unknown_tool_is_validated_before_policy() {
    // Plan withholds execution for every name, but validation runs first: an
    // unknown name is an unknown-tool refusal, not a plan-mode proposal.
    let dir = workdir("validate-first");
    let mut host = host(&dir.0, ApprovalMode::Plan);
    let result = dispatch(&mut host, "definitely_not_a_tool", serde_json::json!({}));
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
fn policy_denial_precedes_argument_validation() {
    // Guarded denies the mutating write before execute/validation, so the
    // denial is the policy reason, not a missing-argument error.
    let dir = workdir("policy-first");
    let mut host = host(&dir.0, ApprovalMode::Guarded);
    let result = dispatch(&mut host, "write", serde_json::json!({"content": "x"}));
    assert!(!result.ok);
    let error = result.error.clone().unwrap_or_default();
    assert!(error.contains("guarded"), "{error:?}");
    assert!(!error.contains("missing string field"), "{error:?}");
}

#[test]
fn a_denial_reason_is_data_on_the_record_and_in_the_result() {
    let dir = workdir("denial-data");
    let mut host = host(&dir.0, ApprovalMode::Guarded);
    let result = dispatch(&mut host, "shell", serde_json::json!({"command": "true"}));
    assert!(!result.ok);
    let denial = host
        .events()
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::ApprovalDenied(d) => Some(d),
            _ => None,
        })
        .expect("approval_denied event");
    assert_eq!(denial.name, "shell");
    assert!(denial.reason.contains("guarded"), "{}", denial.reason);
    assert_eq!(result.error.as_deref(), Some(denial.reason.as_str()));
}

#[test]
fn every_call_records_request_then_result() {
    let dir = workdir("record");
    let mut host = host(&dir.0, ApprovalMode::Sovereign);
    dispatch(
        &mut host,
        "read",
        serde_json::json!({"paths": ["nope.txt"]}),
    );
    let tags: Vec<&str> = host
        .events()
        .iter()
        .filter(|e| {
            matches!(
                e.kind.tag(),
                "tool_call_requested" | "approval_denied" | "tool_result_appended"
            )
        })
        .map(|e| e.kind.tag())
        .collect();
    assert_eq!(tags, vec!["tool_call_requested", "tool_result_appended"]);
}

#[test]
fn the_sandbox_transform_is_applied_before_execute() {
    let dir = workdir("sandbox");
    let mut host = host(&dir.0, ApprovalMode::Sovereign);
    host.set_sandbox(SandboxPolicy::Namespace);
    // The namespace wrapper sets INTENT_SANDBOX=namespace; if the transform were
    // skipped (identity), the expansion would be empty.
    let result = dispatch(
        &mut host,
        "shell",
        serde_json::json!({"command": "printf 'sandbox=%s' \"$INTENT_SANDBOX\""}),
    );
    assert!(result.ok, "{:?}", result.error);
    assert!(
        result.output.contains("sandbox=namespace"),
        "the sandbox transform was not applied: {}",
        result.output
    );
}

#[test]
fn an_unimplemented_sandbox_policy_fails_closed() {
    let dir = workdir("sandbox-unavailable");
    let mut host = host(&dir.0, ApprovalMode::Sovereign);
    host.set_sandbox(SandboxPolicy::Landlock);
    let result = dispatch(&mut host, "shell", serde_json::json!({"command": "true"}));
    assert!(
        !result.ok,
        "an unimplemented sandbox MUST NOT run unsandboxed"
    );
    assert!(
        result
            .error
            .clone()
            .unwrap_or_default()
            .contains("not implemented"),
        "{:?}",
        result.error
    );
}
