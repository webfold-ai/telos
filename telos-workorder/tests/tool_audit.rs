use telos_workorder::{AuditCoverage, ToolAuditCapture, ToolAuditEvent, ToolOutcome};

fn capture() -> ToolAuditCapture {
    ToolAuditCapture {
        schema_version: 1,
        capture_complete: true,
        truncated: false,
        events: vec![ToolAuditEvent {
            sequence: 1,
            call_id: "call-1".into(),
            tool: "query_logs".into(),
            outcome: ToolOutcome::Completed,
            result_sha256: Some("a".repeat(64)),
        }],
    }
}

#[test]
fn completed_retrieval_can_ground_a_citation_but_not_another_tool() {
    let c = capture();
    assert!(c.supports_tool("query_logs"));
    assert!(!c.supports_tool("restart_service"));
    assert_eq!(c.assess().coverage, AuditCoverage::Complete);
    assert!(!c.assess().needs_review);
}

#[test]
fn denied_failed_unknown_and_truncated_results_do_not_masquerade_as_success() {
    for outcome in [
        ToolOutcome::Denied,
        ToolOutcome::Failed,
        ToolOutcome::Unknown,
    ] {
        let mut c = capture();
        c.events[0].outcome = outcome;
        assert!(!c.supports_tool("query_logs"));
        assert!(c.assess().needs_review);
    }
    let mut c = capture();
    c.truncated = true;
    assert_eq!(c.assess().coverage, AuditCoverage::Incomplete);
    c.truncated = false;
    c.capture_complete = false;
    assert_eq!(c.assess().coverage, AuditCoverage::Incomplete);
}

#[test]
fn unknown_schema_duplicate_identity_missing_digest_and_sequence_gaps_fail_closed() {
    for fault in [
        "schema",
        "sequence",
        "duplicate",
        "digest",
        "empty",
        "oversized",
    ] {
        let mut c = capture();
        match fault {
            "schema" => c.schema_version = 2,
            "sequence" => c.events[0].sequence = 2,
            "duplicate" => {
                let mut e = c.events[0].clone();
                e.sequence = 2;
                c.events.push(e);
            }
            "digest" => c.events[0].result_sha256 = None,
            "empty" => c.events[0].call_id = " ".into(),
            _ => c.events = vec![c.events[0].clone(); 513],
        }
        assert!(c.validate().is_err(), "{fault}");
        assert_eq!(c.assess().coverage, AuditCoverage::Incomplete, "{fault}");
        assert_eq!(c.assess().completed_calls, 0, "{fault}");
        assert!(!c.supports_tool("query_logs"), "{fault}");
    }
}

#[test]
fn unknown_fields_are_not_silently_accepted_as_a_new_protocol() {
    let mut wire = serde_json::to_value(capture()).unwrap();
    wire["authorization_granted"] = serde_json::json!(true);
    assert!(serde_json::from_value::<ToolAuditCapture>(wire).is_err());
}
