use evidence_dashboard::{export_snapshot, load_receipts, ExportFormat};
use std::process::Command;
use tempfile::TempDir;

#[test]
fn test_binary_runs_and_produces_html() {
    // Arrange: a temp receipts dir with a minimal cycle receipt
    let dir = TempDir::new().unwrap();
    let receipts_path = dir.path().to_str().unwrap();

    let receipt_json = serde_json::json!({
        "receipt_id": "cycle-9999",
        "cycle_id": 9999,
        "phase": "build",
        "emitted_at": "2026-09-15T12:00:00Z",
        "state_observed": {
            "budget_remaining_usdc": 45.0
        },
        "actions_executed": 2,
        "actions_denied": 1
    });
    let receipt_path = dir.path().join("cycle-9999.json");
    std::fs::write(
        &receipt_path,
        serde_json::to_string_pretty(&receipt_json).unwrap(),
    )
    .unwrap();

    // Act: run the binary using the margin workspace root (computed from CARGO_MANIFEST_DIR)
    let margin_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent() // evidence-dashboard
        .unwrap()
        .parent() // services
        .unwrap()
        .to_path_buf();
    let output = Command::new("cargo")
        .args(["run", "--bin", "evidence-dashboard", "--", receipts_path, "html"])
        .current_dir(&margin_root)
        .output()
        .expect("failed to spawn cargo run");

    // Assert: binary exits 0 and produces HTML output
    assert!(
        output.status.success(),
        "binary failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("<html") || stdout.contains("<!DOCTYPE"),
        "expected HTML output"
    );
}

#[test]
fn test_export_json_format() {
    let dir = TempDir::new().unwrap();
    let receipts_path = dir.path().to_str().unwrap();
    let receipt_json = serde_json::json!({
        "receipt_id": "cycle-9998",
        "cycle_id": 9998,
        "phase": "dogfood",
        "emitted_at": "2026-09-15T12:00:00Z",
        "state_observed": { "budget_remaining_usdc": 44.0 },
        "actions_executed": 1,
        "actions_denied": 0
    });
    std::fs::write(
        dir.path().join("cycle-9998.json"),
        serde_json::to_string_pretty(&receipt_json).unwrap(),
    )
    .unwrap();

    let snapshot = load_receipts(receipts_path).expect("load_receipts failed");
    let json = evidence_dashboard::export_snapshot(&snapshot, ExportFormat::Json)
        .expect("export failed");
    assert!(
        serde_json::from_str::<serde_json::Value>(&json).is_ok(),
        "not valid JSON"
    );
}

#[test]
fn test_export_csv_format() {
    let dir = TempDir::new().unwrap();
    let receipts_path = dir.path().to_str().unwrap();
    let receipt_json = serde_json::json!({
        "receipt_id": "cycle-9997",
        "cycle_id": 9997,
        "phase": "scale",
        "emitted_at": "2026-09-15T12:00:00Z",
        "state_observed": { "budget_remaining_usdc": 43.0 },
        "actions_executed": 3,
        "actions_denied": 2
    });
    std::fs::write(
        dir.path().join("cycle-9997.json"),
        serde_json::to_string_pretty(&receipt_json).unwrap(),
    )
    .unwrap();

    let snapshot = load_receipts(receipts_path).expect("load_receipts failed");
    let csv = evidence_dashboard::export_snapshot(&snapshot, ExportFormat::Csv)
        .expect("export failed");
    assert!(
        csv.lines().next().unwrap().contains("cycle_id"),
        "expected CSV header"
    );
}
