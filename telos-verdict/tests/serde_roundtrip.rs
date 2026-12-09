//! T0 done-bar: "add one meaningful serialization/compatibility check and
//! record its `cargo test` invocation." Run: `cargo test -p telos-verdict`.
//!
//! Meaningful, not trivial: round-trips every one of the six contracts
//! through real JSON, including the two enums with the highest risk of a
//! silent field-name drift (`ActionSpec`, mirrored by hand from
//! `agent_loop::action::CodeAction`; and `EffectStatus`, which encodes the
//! Option<Result<_,_>> three-state shape other crates match against).

use telos_verdict::contracts::{
    ActionReceipt, ActionSource, ActionSpec, CandidateAction, Capability, ContextBundle,
    ContractVerdict, EffectStatus, EvaluationRow, EvidenceItem, Observation, Selector,
};

fn roundtrip<T>(value: &T)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let json = serde_json::to_string(value).expect("serialize");
    let back: T = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(value, &back, "round-trip mismatch for json: {json}");
}

#[test]
fn observation_round_trips() {
    roundtrip(&Observation {
        id: "obs-1".to_string(),
        session_id: "sess-1".to_string(),
        tenant_id: "tenant-1".to_string(),
        source: "mcp:echo_hello".to_string(),
        text: "hi".to_string(),
        confidence: 1.0,
        created_at: 1_800_000_000,
        expires_at: Some(1_800_003_600),
        provenance: "conduit::federation::call_federated".to_string(),
    });
}

#[test]
fn candidate_action_and_action_spec_round_trip_every_variant() {
    let variants = vec![
        ActionSpec::Read {
            paths: vec!["a.rs".to_string(), "b.rs".to_string()],
        },
        ActionSpec::Write {
            path: "a.rs".to_string(),
            content: "fn main() {}".to_string(),
        },
        ActionSpec::Edit {
            path: "a.rs".to_string(),
            old_string: "foo".to_string(),
            new_string: "bar".to_string(),
        },
        ActionSpec::Glob {
            pattern: "**/*.rs".to_string(),
            root: ".".to_string(),
        },
        ActionSpec::Grep {
            pattern: "TODO".to_string(),
            include: Some("*.rs".to_string()),
            root: ".".to_string(),
        },
        ActionSpec::Bash {
            command: "cargo test".to_string(),
        },
        ActionSpec::Think {
            thought: "consider the edge case".to_string(),
        },
    ];
    for (i, action) in variants.into_iter().enumerate() {
        let candidate = CandidateAction {
            id: format!("cand-{i}"),
            session_id: "sess-1".to_string(),
            tenant_id: "tenant-1".to_string(),
            action,
            preconditions: vec!["file exists".to_string()],
            rationale: "test".to_string(),
            source: ActionSource::Derived,
        };
        roundtrip(&candidate);
    }
}

#[test]
fn action_spec_maps_onto_the_real_code_action_shape() {
    let real = agent_loop::action::CodeAction::Bash {
        command: "echo hi".to_string(),
    };
    let spec = ActionSpec::from(&real);
    roundtrip(&spec);
    let back: agent_loop::action::CodeAction = spec.into();
    assert_eq!(real, back);
}

#[test]
fn context_bundle_round_trips() {
    let bundle = ContextBundle {
        task_id: "task-1".to_string(),
        session_id: "sess-1".to_string(),
        query: "what changed in fetch.rs".to_string(),
        evidence: vec![EvidenceItem {
            observation: Observation {
                id: "obs-1".to_string(),
                session_id: "sess-1".to_string(),
                tenant_id: "tenant-1".to_string(),
                source: "file:webfold/src/fetch.rs".to_string(),
                text: "timeout floors at 30s".to_string(),
                confidence: 1.0,
                created_at: 1_800_000_000,
                expires_at: None,
                provenance: "grep".to_string(),
            },
            source_id: "webfold/src/fetch.rs:255".to_string(),
            version: 1,
            why_selected: "directly answers the query".to_string(),
        }],
        token_budget: 4000,
        tokens_used: 128,
    };
    roundtrip(&bundle);
}

#[test]
fn action_receipt_and_effect_status_round_trip_all_three_states() {
    for status in [
        EffectStatus::Unsupported,
        EffectStatus::Failed,
        EffectStatus::Succeeded,
    ] {
        let receipt = ActionReceipt {
            id: "receipt-1".to_string(),
            session_id: "sess-1".to_string(),
            tenant_id: "tenant-1".to_string(),
            action_id: "cand-1".to_string(),
            effect_status: status,
            data: "ok".to_string(),
            error: None,
            preconditions_checked: vec!["exists".to_string()],
            postconditions_checked: vec!["written".to_string()],
            started_at: 1_800_000_000,
            finished_at: 1_800_000_001,
            model_calls: 0,
            provenance: "test".to_string(),
        };
        roundtrip(&receipt);
    }
}

#[test]
fn capability_round_trips_all_contract_verdict_variants() {
    for contract_verdict in [
        ContractVerdict::Pass,
        ContractVerdict::Fail {
            reasons: vec!["accuracy below floor".to_string()],
        },
        ContractVerdict::Inconclusive {
            reason: "not enough witnesses".to_string(),
        },
    ] {
        roundtrip(&Capability {
            id: "cap-1".to_string(),
            name: "route-graph-op".to_string(),
            content_hash: "b3:deadbeef".to_string(),
            contract_verdict,
            version: 2,
            promoted_at: 1_800_000_000,
            rejected_recompile_count: 1,
        });
    }
}

#[test]
fn evaluation_row_round_trips_and_keeps_its_baseline_fields() {
    let row = EvaluationRow {
        task_id: "task-1".to_string(),
        selector: Selector::Verdict,
        quality: 0.94,
        speed_ms: 8.2,
        baseline_selector: Selector::BaselineAgent,
        baseline_quality: 0.91,
        baseline_speed_ms: 410.0,
        model_calls: 0,
        input_tokens: Some(120),
        output_tokens: Some(40),
        reasoning_tokens: None,
        retrieval_overhead_ms: Some(1.1),
        ram_bytes: Some(2_000_000),
        synthetic: true,
    };
    roundtrip(&row);
}
