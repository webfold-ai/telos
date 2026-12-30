use telos_workorder::{SourceManifest, WorkOrder};

#[test]
fn host_supplied_identity_and_observation_times_are_preserved() {
    let id = "123e4567-e89b-12d3-a456-426614174000".parse().unwrap();
    let timestamp = "2026-12-29T01:02:03.123456789Z";
    let mut order = WorkOrder::new_at("Portable work", "nexus", "Requested work", id, timestamp);
    order.mandatory_sources = vec!["source-a".into()];
    assert_eq!(order.id, id);
    assert_eq!(order.compiled_at, timestamp);
    let mut sources = SourceManifest::new();
    sources.record_at("source-a", timestamp, Some(23));
    let observations = serde_json::to_value(&sources).unwrap();
    assert_eq!(observations["reads"][0]["read_at"], timestamp);
    assert_eq!(observations["reads"][0]["lines_fetched"], 23);
    assert!(sources.check_gate(&order).all_mandatory_read);
    let wire = serde_json::to_value(&order).unwrap();
    let restored: WorkOrder = serde_json::from_value(wire).unwrap();
    assert_eq!(restored.id, id);
    assert_eq!(restored.compiled_at, timestamp);
}
