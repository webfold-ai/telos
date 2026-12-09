//! T3 — approval modes asserted at the execution boundary (the single
//! dispatch seam). The loop is mode-agnostic; the fixtures below drive a
//! mutating tool call and assert the boundary's decision.
//!
//! Control (C-T3): `fixtures/modes/t03-fixture-mode.json` selects the mode
//! under test. Flipping it to `sovereign` MUST redden the denial tests —
//! with the approval boundary not asserting, the write would execute.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::model_loop::{run_session, LoopLimits, RunConfig};
use telos_agent::providers::mock::MockProvider;
use telos_agent::providers::ModelRef;
use telos_agent::types::{ApprovalMode, EventKind, Toolset, TurnInput};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-t3-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    Dir(p)
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../domains/tiny/fixtures")
}

fn mode_from_fixture() -> ApprovalMode {
    let text = std::fs::read_to_string(fixtures().join("modes/t03-fixture-mode.json"))
        .expect("mode fixture exists");
    let v: serde_json::Value = serde_json::from_str(&text).expect("mode fixture parses");
    match v["mode"].as_str().unwrap_or_default() {
        "guarded" => ApprovalMode::Guarded,
        "sovereign" => ApprovalMode::Sovereign,
        "plan" => ApprovalMode::Plan,
        other => panic!("unknown mode in fixture: {other:?}"),
    }
}

/// One write tool call, then a final message (which the model can only reach
/// if the denial came back as data and the loop continued).
fn write_fixture() -> MockProvider {
    let sse = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\"},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_w\",\"type\":\"function\",\"function\":{\"name\":\"write\",\"arguments\":\"{\\\"path\\\": \\\"secret.txt\\\", \\\"content\\\": \\\"x\\\"}\"}}]},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
        "data: [DONE]\n\n",
        "\u{0}SPLIT\u{0}",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"The write was refused; reporting that.\"},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n",
    );
    let steps: Vec<telos_agent::providers::mock::MockStep> = sse
        .split("\u{0}SPLIT\u{0}")
        .map(|body| telos_agent::providers::mock::MockStep {
            sse: body.to_string(),
            fail_after_bytes: None,
            fail_code: None,
        })
        .collect();
    MockProvider::new(steps).with_seed(4)
}

fn run_with_mode(mode: ApprovalMode) -> (Vec<telos_agent::types::Event>, Dir) {
    let dir = workdir("guarded");
    let mut host = telos_agent::SessionHost::open(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        "t3",
        None,
    )
    .unwrap();
    // INTENT-W44: this suite is about the approval boundary, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) =
        telos_agent::host::stub_deployment(7, "approvals-boundary-fixture");
    host.set_deployment(deployment, authority);
    let mut provider = write_fixture();
    let result = run_session(
        &mut host,
        &mut provider,
        TurnInput::User {
            text: "write secret.txt".into(),
        },
        &RunConfig {
            model: ModelRef::parse("mock/recorded").unwrap(),
            system_prompt: None,
        },
        &LoopLimits::default(),
    )
    .unwrap();
    assert_eq!(
        result.outcome,
        telos_agent::types::SessionOutcome::Complete
    );
    (host.events().to_vec(), dir)
}

#[test]
fn guarded_denies_the_mutating_write_at_the_boundary() {
    let mode = mode_from_fixture();
    assert_eq!(
        mode,
        ApprovalMode::Guarded,
        "the T3 fixture must be guarded (control flips it)"
    );
    let (events, dir) = run_with_mode(mode);

    // the denial is recorded as data with a reason
    let denial = events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ApprovalDenied(d) => Some(d),
            _ => None,
        })
        .next()
        .expect("an approval_denied event must exist under Guarded");
    assert_eq!(denial.call_id, "call_w");
    assert_eq!(denial.name, "write");
    assert_eq!(denial.mode(), ApprovalMode::Guarded);
    assert!(denial.reason.contains("guarded"), "{}", denial.reason);

    // and the tool did NOT execute
    assert!(
        !dir.0.join("secret.txt").exists(),
        "a denied write must not touch the filesystem"
    );

    // never-orphan still holds: exactly one result for the denied call
    let results: Vec<&EventKind> = events
        .iter()
        .map(|e| &e.kind)
        .filter(|k| k.tag() == "tool_result_appended")
        .collect();
    assert_eq!(results.len(), 1);
    match results[0] {
        EventKind::ToolResultAppended(r) => {
            assert_eq!(r.call_id, "call_w");
            assert!(!r.ok);
            assert!(r.error.as_deref().unwrap_or_default().contains("guarded"));
        }
        other => panic!("expected tool_result_appended, got {other:?}"),
    }

    // the loop continued: the final assistant message exists
    let last = events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::AssistantMessage(m) => Some(m.content.clone()),
            _ => None,
        })
        .next_back()
        .unwrap_or_default();
    assert!(last.contains("refused"), "{last}");
}

#[test]
fn guarded_still_allows_read_only_tools() {
    let dir = workdir("readok");
    std::fs::write(dir.0.join("note.txt"), "read me").unwrap();
    let mut host = telos_agent::SessionHost::open(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Guarded)),
        Toolset::Coding,
        "t3",
        None,
    )
    .unwrap();
    // INTENT-W44: this suite is about the approval boundary, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) =
        telos_agent::host::stub_deployment(7, "approvals-boundary-fixture");
    host.set_deployment(deployment, authority);
    // drive the boundary directly: this is the seam under test
    let call = telos_agent::types::ToolCall {
        call_id: "call_r".into(),
        name: "read".into(),
        args: serde_json::json!({"paths": ["note.txt"]}),
    };
    let result = telos_agent::seam::dispatch(&mut host, &call, 0).unwrap();
    assert!(
        result.ok,
        "read is read-only and must run under Guarded: {:?}",
        result.error
    );
    let denied = host
        .events()
        .iter()
        .any(|e| e.kind.tag() == "approval_denied");
    assert!(!denied, "no denial for a read-only call");
}

/// G2-T4: plan mode executes nothing, but the record is a proposal rather than a
/// denial — the operator is asked to approve a plan, not to consider an error.
/// The refusal the model reads back is unchanged, so only the event differs.
#[test]
fn plan_mode_proposes_a_plan_and_executes_nothing_including_reads() {
    let dir = workdir("plan");
    std::fs::write(dir.0.join("note.txt"), "read me").unwrap();
    let mut host = telos_agent::SessionHost::open(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Plan)),
        Toolset::Coding,
        "t3",
        None,
    )
    .unwrap();
    // INTENT-W44: this suite is about the approval boundary, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) =
        telos_agent::host::stub_deployment(7, "approvals-boundary-fixture");
    host.set_deployment(deployment, authority);
    for (name, args) in [
        ("read", serde_json::json!({"paths": ["note.txt"]})),
        ("bash", serde_json::json!({"command": "true"})),
    ] {
        let call = telos_agent::types::ToolCall {
            call_id: format!("call_{name}"),
            name: name.into(),
            args,
        };
        let result = telos_agent::seam::dispatch(&mut host, &call, 0).unwrap();
        assert!(!result.ok, "{name} must not execute under Plan");
        assert!(
            result
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("plan mode"),
            "{name}: {:?}",
            result.error
        );
    }
    assert_eq!(
        host.events()
            .iter()
            .filter(|e| e.kind.tag() == "plan_proposed")
            .count(),
        2,
        "one proposal per call Plan mode withheld"
    );
    assert!(
        !host
            .events()
            .iter()
            .any(|e| e.kind.tag() == "approval_denied"),
        "plan mode proposes; it does not deny"
    );
    // never-orphan across proposals
    let transcript = telos_agent::transcript::Transcript::from_events(host.events());
    assert!(transcript.orphan_violation().is_none());
}

#[test]
fn sovereign_fixture_flip_would_execute_the_write() {
    // The control's other half, asserted mechanically: under Sovereign the
    // same stream executes the write and produces NO denial events. If the
    // boundary stopped asserting, Guarded would behave like this — which is
    // exactly what the denial test above forbids.
    let (events, dir) = run_with_mode(ApprovalMode::Sovereign);
    assert!(
        dir.0.join("secret.txt").exists(),
        "sovereign executes the write"
    );
    assert!(
        !events.iter().any(|e| e.kind.tag() == "approval_denied"),
        "sovereign emits no denials"
    );
}
