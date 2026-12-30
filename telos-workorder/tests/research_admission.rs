#![cfg(feature = "native")]

use telos_workorder::{OutcomeClass, ResearchIntake, SourceManifest, WorkOrder, WorkerReport};

fn research_order() -> WorkOrder {
    let mut wo = WorkOrder::new(
        "bounded research",
        "task-1",
        "test a falsifiable hypothesis",
    )
    .add_scope("compare against a named baseline")
    .add_source("baseline.md");
    wo.outcome_class = OutcomeClass::Research;
    wo.research = Some(ResearchIntake {
        schema_version: 1,
        answers: std::array::from_fn(|i| format!("answer {} with explicit assumptions", i + 1)),
        baseline: "existing implementation, revision abc123".into(),
        held_out_partition: "fixture-v1/test; not used for selection".into(),
        negative_control: "remove the admission guard".into(),
        acceptance: "quality >= baseline, speed and resource columns recorded".into(),
        max_tool_calls: 20,
        max_wall_clock_ms: 60_000,
        max_cost_microunits: 100_000,
        sources: vec!["baseline.md".into()],
        bound_work_order_hash: wo.admission_hash(),
    });
    wo
}

fn read_sources() -> SourceManifest {
    let mut manifest = SourceManifest::new();
    manifest.record("baseline.md");
    manifest
}

#[test]
fn complete_research_intake_is_admitted_through_existing_context_gate() {
    let wo = research_order();
    assert!(read_sources().check_gate(&wo).gate_passes);
    assert!(wo.validate_admission().is_empty());
}

#[test]
fn removing_the_intake_does_not_reclassify_research_as_a_legacy_task() {
    let mut wo = research_order();
    wo.research = None;
    assert!(!read_sources().check_gate(&wo).gate_passes);
    assert!(!wo.validate_admission().is_empty());
}

#[test]
fn every_missing_answer_fails_even_when_sources_were_read() {
    for i in 0..8 {
        let mut wo = research_order();
        wo.research.as_mut().unwrap().answers[i] = " \n ".into();
        let result = read_sources().check_gate(&wo);
        assert!(!result.gate_passes, "question {} was not enforced", i + 1);
        assert!(!result.admission_errors.is_empty());
    }
}

#[test]
fn missing_baseline_partition_control_or_acceptance_is_not_admitted() {
    for field in [
        "baseline",
        "held_out_partition",
        "negative_control",
        "acceptance",
    ] {
        let mut wo = research_order();
        let r = wo.research.as_mut().unwrap();
        match field {
            "baseline" => r.baseline.clear(),
            "held_out_partition" => r.held_out_partition.clear(),
            "negative_control" => r.negative_control.clear(),
            _ => r.acceptance.clear(),
        }
        assert!(!read_sources().check_gate(&wo).gate_passes, "{field}");
    }
}

#[test]
fn zero_budget_unknown_schema_and_oversized_answer_are_rejected() {
    for field in ["tool", "time", "cost", "schema", "answer"] {
        let mut wo = research_order();
        let r = wo.research.as_mut().unwrap();
        match field {
            "tool" => r.max_tool_calls = 0,
            "time" => r.max_wall_clock_ms = 0,
            "cost" => r.max_cost_microunits = 0,
            "schema" => r.schema_version = 2,
            _ => r.answers[0] = "a".repeat(8193),
        }
        assert!(!read_sources().check_gate(&wo).gate_passes, "{field}");
    }
}

#[test]
fn changed_goal_scope_budget_or_sources_invalidates_previous_admission() {
    for field in ["title", "scope", "budget", "sources"] {
        let mut wo = research_order();
        match field {
            "title" => wo.title.push_str(" altered"),
            "scope" => wo.scope.push("new goal".into()),
            "budget" => wo.budget_cap_usdc = Some(2.0),
            _ => wo.mandatory_sources.push("new.md".into()),
        }
        assert!(!wo.validate_admission().is_empty(), "{field}");
    }
}

#[test]
fn research_sources_must_be_required_and_read() {
    let mut wo = research_order();
    wo.research
        .as_mut()
        .unwrap()
        .sources
        .push("uncited.md".into());
    assert!(!read_sources().check_gate(&wo).gate_passes);
    let wo = research_order();
    assert!(!SourceManifest::new().check_gate(&wo).gate_passes);
}

#[test]
fn a_high_worker_score_cannot_bypass_invalid_intake() {
    let mut wo = research_order();
    wo.research.as_mut().unwrap().answers[0].clear();
    let (score, passed, failure) = WorkerReport::score(
        &["baseline.md".into()],
        &wo,
        &["result.json".into()],
        &["cargo test".into()],
        &[],
    );
    assert_eq!(score, 0);
    assert!(!passed);
    assert_eq!(failure.as_deref(), Some("research_admission"));
}

#[test]
fn older_non_research_work_orders_keep_their_hash_and_wire_shape() {
    let wo = WorkOrder::new("legacy", "task-1", "existing contract");
    let wire = serde_json::to_value(&wo).unwrap();
    assert!(wire.get("research").is_none());
    let restored: WorkOrder = serde_json::from_value(wire).unwrap();
    assert!(restored.research.is_none());
    assert!(SourceManifest::new().check_gate(&restored).gate_passes);
    assert_eq!(restored.canonical_hash(), restored.admission_hash());
}
