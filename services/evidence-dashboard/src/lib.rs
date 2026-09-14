//! Evidence dashboard — aggregates receipts, ledger events, and policy decisions
//! for reviewer visibility during the Margin hackathon demo window.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Dashboard snapshot of all receipts for a given cycle window.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardSnapshot {
    pub cycles: Vec<CycleSummary>,
    pub total_receipts: usize,
    pub total_actions_executed: usize,
    pub total_actions_denied: usize,
    pub phase: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CycleSummary {
    pub cycle_id: u32,
    pub receipts: usize,
    pub actions_executed: usize,
    pub actions_denied: usize,
    pub phase: String,
    pub budget_remaining: f64,
}

/// Load receipts from the run/receipts/ directory for all cycles.
pub fn load_receipts(path: &str) -> Result<DashboardSnapshot, String> {
    let mut cycles: BTreeMap<u32, CycleSummary> = BTreeMap::new();

    let entries = std::fs::read_dir(path)
        .map_err(|e| format!("failed to read receipts dir: {}", e))?;

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("cycle-") || !name.ends_with(".json") {
            continue;
        }
        let content = std::fs::read_to_string(entry.path())
            .map_err(|e| format!("failed to read {}: {}", name, e))?;
        let v: serde_json::Value = serde_json::from_str(&content)
            .map_err(|e| format!("failed to parse {}: {}", name, e))?;

        let cycle_id = v.get("cycle_id")
            .and_then(|v| v.as_number())
            .and_then(|n| n.as_u64())
            .unwrap_or(0) as u32;

        let receipts = 1; // each file is one receipt
        let actions_executed = v.get("actions_executed")
            .and_then(|v| v.as_number())
            .and_then(|n| n.as_u64())
            .unwrap_or(0) as usize;
        let actions_denied = v.get("actions_denied")
            .and_then(|v| v.as_number())
            .and_then(|n| n.as_u64())
            .unwrap_or(0) as usize;
        let phase = v.get("phase")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();

        let budget_remaining = v.get("state_observed")
            .and_then(|v| v.get("budget_remaining_usdc"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);

        let summary = cycles.entry(cycle_id).or_insert(CycleSummary {
            cycle_id,
            receipts: 0,
            actions_executed: 0,
            actions_denied: 0,
            phase: phase.clone(),
            budget_remaining,
        });
        summary.receipts += receipts;
        summary.actions_executed += actions_executed;
        summary.actions_denied += actions_denied;
    }

    let cycle_list: Vec<CycleSummary> = cycles.into_values().collect();
    let total_receipts = cycle_list.iter().map(|c| c.receipts).sum();
    let total_actions_executed = cycle_list.iter().map(|c| c.actions_executed).sum();
    let total_actions_denied = cycle_list.iter().map(|c| c.actions_denied).sum();
    let phase = cycle_list.last()
        .map(|c| c.phase.clone())
        .unwrap_or_else(|| "build".to_string());

    Ok(DashboardSnapshot {
        cycles: cycle_list,
        total_receipts,
        total_actions_executed,
        total_actions_denied,
        phase,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dashboard_snapshot_structure() {
        // Arrange — path that doesn't exist should give a clean error
        let result = load_receipts("/nonexistent/path/to/receipts");
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.contains("failed to read receipts dir"));
    }

    #[test]
    fn test_cycle_summary_fields() {
        let summary = CycleSummary {
            cycle_id: 1,
            receipts: 3,
            actions_executed: 2,
            actions_denied: 1,
            phase: "build".to_string(),
            budget_remaining: 45.0,
        };
        assert_eq!(summary.cycle_id, 1);
        assert_eq!(summary.receipts, 3);
        assert_eq!(summary.actions_executed, 2);
        assert_eq!(summary.actions_denied, 1);
        assert_eq!(summary.phase, "build");
        assert!((summary.budget_remaining - 45.0).abs() < f64::EPSILON);
    }
}
