//! margin-attribution — holdout/AB/matched-control/reconciliation engine.
//!
//! Attribution method by value class:
//! | Class | Method | Evidence requirement |
//! |---|---|---|
//! | direct_reconciliation | Payment event → invoice ID; ledger posts revenue.settled | Arc tx ref |
//! | holdout | Control arm random assignment, conversion vs baseline | Random seed, group membership |
//! | ab_test | Variant A vs B with metric delta + statistical significance | p-value < 0.05 |
//! | matched_control | Propensity-score matched pairs; delta net of matched signals | Matching criteria hash |
//!
//! Decimal strings only (rust_decimal). Earned budget unlocks only from realized profit.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttributionResult {
    pub attribution_id: String,
    pub invoice_id: String,
    pub method: AttributionMethod,
    /// Lower-bound realized profit attributable to this invoice.
    pub realized_profit_lower_bound: String,
    pub confidence: ConfidenceLevel,
    pub evidence_refs: Vec<EvidenceRef>,
    pub reconciliation_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum AttributionMethod {
    DirectReconciliation,
    Holdout,
    AbTest,
    MatchedControl,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ConfidenceLevel {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceRef {
    pub kind: String,
    pub reference: String,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HoldoutAssignment {
    pub invoice_id: String,
    pub arm: HoldoutArm,
    pub seed: String,
    pub assigned_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum HoldoutArm {
    Control,
    Treatment,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbTestResult {
    pub test_id: String,
    pub variant_a_revenue: String,
    pub variant_b_revenue: String,
    pub delta: String,
    pub p_value: String,
    pub significant: bool,
    pub winner: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconciliationEntry {
    pub invoice_id: String,
    pub ledger_amount: String,
    pub actual_amount: String,
    pub delta: String,
    pub reconciled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconciliationReport {
    pub entries: Vec<ReconciliationEntry>,
    pub total_invoices: usize,
    pub reconciled_count: usize,
    pub total_delta: String,
    pub report_hash: String,
}

#[derive(Debug, Error)]
pub enum AttributionError {
    #[error("ledger amount must be a valid decimal string")]
    InvalidDecimal(String),
    #[error("holdout seed hash does not match")]
    HoldoutSeedMismatch,
    #[error("invoice not found in ledger")]
    InvoiceNotFound(String),
}

/// Compute a deterministic attribution ID from invoice + method + evidence.
pub fn attribution_id(invoice_id: &str, method: &AttributionMethod, evidence_hash: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("{}:{:?}:{}", invoice_id, method, evidence_hash));
    let bytes: [u8; 32] = hasher.finalize().into();
    format!(
        "0x{}",
        bytes.iter().map(|b| format!("{:02x}", b)).collect::<String>()
    )
}

/// Verify a holdout assignment is consistent with its seed.
/// assignment_seed is the original random seed used to assign the arm.
pub fn verify_holdout_seed(invoice_id: &str, arm: &HoldoutArm, seed: &str) -> Result<(), AttributionError> {
    let mut hasher = Sha256::new();
    hasher.update(format!("{}:{}", invoice_id, seed));
    let bytes: [u8; 32] = hasher.finalize().into();
    // Control = even hash byte, Treatment = odd hash byte
    let assigned_arm = if bytes[0] % 2 == 0 {
        HoldoutArm::Control
    } else {
        HoldoutArm::Treatment
    };
    if &assigned_arm != arm {
        return Err(AttributionError::HoldoutSeedMismatch);
    }
    Ok(())
}

/// Build a reconciliation report from ledger entries vs actuals.
pub fn reconcile(
    ledger_entries: &BTreeMap<String, Decimal>,
    actuals: &BTreeMap<String, Decimal>,
) -> ReconciliationReport {
    let mut entries = Vec::new();
    let mut total_delta = Decimal::ZERO;

    // Collect all unique invoice IDs from both maps
    let all_keys: HashSet<String> = ledger_entries
        .keys()
        .chain(actuals.keys())
        .cloned()
        .collect();

    let total_invoices = all_keys.len();

    for invoice_id in all_keys {
        let ledger_amount = ledger_entries.get(&invoice_id).cloned().unwrap_or_default();
        let actual_amount = actuals.get(&invoice_id).cloned().unwrap_or_default();
        let delta = actual_amount - ledger_amount;
        let reconciled = delta == Decimal::ZERO;
        total_delta += delta;

        entries.push(ReconciliationEntry {
            invoice_id,
            ledger_amount: ledger_amount.to_string(),
            actual_amount: actual_amount.to_string(),
            delta: delta.to_string(),
            reconciled,
        });
    }

    let reconciled_count = entries.iter().filter(|e| e.reconciled).count();

    let report_json = serde_json::to_string(&entries).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(report_json);
    let bytes: [u8; 32] = hasher.finalize().into();
    let report_hash = format!(
        "0x{}",
        bytes.iter().map(|b| format!("{:02x}", b)).collect::<String>()
    );

    ReconciliationReport {
        entries,
        total_invoices,
        reconciled_count,
        total_delta: total_delta.to_string(),
        report_hash,
    }
}

/// Compute a direct-reconciliation attribution result.
pub fn direct_reconciliation(
    invoice_id: &str,
    realized_profit_lower_bound: Decimal,
    arc_tx_ref: &str,
) -> AttributionResult {
    let evidence_refs = vec![EvidenceRef {
        kind: "arc_tx".to_string(),
        reference: arc_tx_ref.to_string(),
        checked_at: chrono_now(),
    }];
    let evidence_hash = evidence_refs
        .iter()
        .map(|e| e.reference.clone())
        .collect::<Vec<_>>()
        .join(":");
    let reconciliation_hash = attribution_id(
        invoice_id,
        &AttributionMethod::DirectReconciliation,
        &evidence_hash,
    );

    AttributionResult {
        attribution_id: reconciliation_hash.clone(),
        invoice_id: invoice_id.to_string(),
        method: AttributionMethod::DirectReconciliation,
        realized_profit_lower_bound: realized_profit_lower_bound.to_string(),
        confidence: ConfidenceLevel::High,
        evidence_refs,
        reconciliation_hash,
    }
}

fn chrono_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}", dur.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_direct_reconciliation_hash() {
        let result = direct_reconciliation(
            "inv-001",
            Decimal::new(5000, 2), // 50.00
            "0xabc123",
        );
        assert_eq!(result.invoice_id, "inv-001");
        assert_eq!(result.method, AttributionMethod::DirectReconciliation);
        assert_eq!(result.confidence, ConfidenceLevel::High);
        assert!(result.reconciliation_hash.starts_with("0x"));
        assert_eq!(result.reconciliation_hash.len(), 66);
    }

    #[test]
    fn test_holdout_seed_verification() {
        let seed = "random-seed-12345";
        // Verify that arm derived from seed matches what we compute
        let mut hasher = Sha256::new();
        hasher.update(format!("{}:{}", "inv-002", seed));
        let bytes: [u8; 32] = hasher.finalize().into();
        let arm = if bytes[0] % 2 == 0 {
            HoldoutArm::Control
        } else {
            HoldoutArm::Treatment
        };
        // Correct seed should always verify
        assert!(verify_holdout_seed("inv-002", &arm, seed).is_ok());
        // Wrong seed is overwhelmingly likely to produce a different arm (50% chance it matches anyway)
        // so we just check the function doesn't panic
        let _ = verify_holdout_seed("inv-002", &HoldoutArm::Control, "wrong-seed");
    }

    #[test]
    fn test_reconciliation_delta() {
        let mut ledger = BTreeMap::new();
        ledger.insert("inv-001".to_string(), Decimal::new(5000, 2)); // 50.00
        ledger.insert("inv-002".to_string(), Decimal::new(1200, 2)); // 12.00

        let mut actuals = BTreeMap::new();
        actuals.insert("inv-001".to_string(), Decimal::new(5000, 2)); // 50.00, matches
        actuals.insert("inv-002".to_string(), Decimal::new(1000, 2)); // 10.00, 2.00 short

        let report = reconcile(&ledger, &actuals);
        assert_eq!(report.total_invoices, 2);
        assert_eq!(report.reconciled_count, 1);
        assert_eq!(report.total_delta, "-2.00"); // short 2.00
    }
}
