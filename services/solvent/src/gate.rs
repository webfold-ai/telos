//! Margin gate and spend-constraint predicates.
//!
//! Implements `SOLVENT system model` §Pricing algebra and §Spend constraints
//! (research doc lines 58–222).

/// Reserve constant — same value as arm B's `protected_reserve()` per plan §2.
///
//  Same reserve as arm B per plan §2.
pub const RESERVE_MIN_CENTS: i64 = 10_00; // 10 USDC in cents

/// Per-transaction spending cap in cents.
pub const SPEND_MAX_PER_TX_CENTS: i64 = 50_00; // 50 USDC

/// Rolling 24-hour spending cap in cents.
pub const SPEND_MAX_DAILY_CENTS: i64 = 200_00; // 200 USDC

/// Minimum estimated margin (ĝ_j) to accept a job — strictly positive per §Spend constraints.
pub const MARGIN_MIN_CENTS: i64 = 1; // 1 cent — must be > 0

/// Vendor allowlist — only these vendor IDs may receive payment.
pub static VENDOR_ALLOWLIST: std::sync::LazyLock<Vec<String>> =
    std::sync::LazyLock::new(|| {
        vec![
            "vendor_research_alpha".to_string(),
            "vendor_research_beta".to_string(),
            "vendor_data_market".to_string(),
            "vendor_web_search".to_string(),
        ]
    });

/// The margin gate predicate: accept iff estimated margin is strictly positive.
///
//  SOLVENT §Pricing algebra (research doc line 91): accept iff (p_j − ĉ_j) > 0.
///  This is the primary gate; spend constraints (§Spend constraints, line 199) are
///  evaluated separately before any payment is authorised.
pub fn margin_gate(budget_cents: i64, estimated_cogs_cents: i64) -> bool {
    // ĝ_j = p_j - ĉ_j > 0  (research doc line 91)
    budget_cents.saturating_sub(estimated_cogs_cents) > 0
}

/// Spend guard — five conjunctive checks from §Spend constraints (research doc lines 199–220).
///
/// All five must pass for a vendor payment to be authorised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpendGuard {
    /// All checks passed.
    Pass,
    /// A specific check failed.
    Fail(SpendGuardReason),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpendGuardReason {
    VendorNotAllowlisted,
    PerTxCapBreached,
    DailyCapBreached,
    ReserveBreach,
    NegativeEstimatedRoi,
}

impl SpendGuard {
    /// Evaluate the five-way conjunction for a proposed vendor payment.
    ///
    /// ```text
    /// vendor in V
    /// and s <= s_max
    /// and S_24 + s <= D_max
    /// and B - s >= R_min
    /// and ĝ_j > 0
    /// ```
    /// Per `SOLVENT system model` §Spend constraints (research doc lines 199–220).
    pub fn evaluate(
        vendor_id: &str,
        spend_cents: i64,
        spend_24h_cents: i64,
        balance_cents: i64,
        estimated_margin_cents: i64,
    ) -> Self {
        // 1. vendor ∈ V
        if !VENDOR_ALLOWLIST.contains(&vendor_id.to_string()) {
            return SpendGuard::Fail(SpendGuardReason::VendorNotAllowlisted);
        }
        // 2. s ≤ s_max
        if spend_cents > SPEND_MAX_PER_TX_CENTS {
            return SpendGuard::Fail(SpendGuardReason::PerTxCapBreached);
        }
        // 3. S_24 + s ≤ D_max
        if spend_24h_cents.saturating_add(spend_cents) > SPEND_MAX_DAILY_CENTS {
            return SpendGuard::Fail(SpendGuardReason::DailyCapBreached);
        }
        // 4. B - s ≥ R_min
        if balance_cents.saturating_sub(spend_cents) < RESERVE_MIN_CENTS {
            return SpendGuard::Fail(SpendGuardReason::ReserveBreach);
        }
        // 5. ĝ_j > 0
        if estimated_margin_cents <= 0 {
            return SpendGuard::Fail(SpendGuardReason::NegativeEstimatedRoi);
        }
        SpendGuard::Pass
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (b) margin gate accept/reject boundary — estimate = 0 rejected.
    #[test]
    fn test_margin_gate_positive_accepted() {
        assert!(margin_gate(10_000, 7_000)); // ĝ_j = 3000 > 0
    }

    #[test]
    fn test_margin_gate_zero_rejected() {
        assert!(!margin_gate(7_000, 7_000)); // ĝ_j = 0 — not > 0
    }

    #[test]
    fn test_margin_gate_negative_rejected() {
        assert!(!margin_gate(5_000, 7_000)); // ĝ_j = -2000
    }

    /// (c) spend guard — each conjunction arm independently rejects.
    #[test]
    fn test_spend_guard_vendor_not_allowlisted() {
        let r = SpendGuard::evaluate(
            "unknown_vendor",
            1_00,
            0,
            100_00,
            1_000,
        );
        assert!(matches!(r, SpendGuard::Fail(SpendGuardReason::VendorNotAllowlisted)));
    }

    #[test]
    fn test_spend_guard_per_tx_cap() {
        // 51 USDC > 50 USDC cap
        let r = SpendGuard::evaluate(
            "vendor_research_alpha",
            51_00,
            0,
            100_00,
            1_000,
        );
        assert!(matches!(r, SpendGuard::Fail(SpendGuardReason::PerTxCapBreached)));
    }

    #[test]
    fn test_spend_guard_daily_cap() {
        // 160 USDC existing + 45 USDC new = 205 > 200 USDC daily cap.
        // spend stays under the 50 USDC per-tx cap so check 3 is what fires.
        let r = SpendGuard::evaluate(
            "vendor_research_alpha",
            45_00,
            160_00,
            100_00,
            1_000,
        );
        assert!(matches!(r, SpendGuard::Fail(SpendGuardReason::DailyCapBreached)));
    }

    #[test]
    fn test_spend_guard_reserve_breach() {
        // balance=15 USDC, spend=10 USDC → 5 USDC < 10 USDC reserve
        let r = SpendGuard::evaluate(
            "vendor_research_alpha",
            10_00,
            0,
            15_00,
            1_000,
        );
        assert!(matches!(r, SpendGuard::Fail(SpendGuardReason::ReserveBreach)));
    }

    #[test]
    fn test_spend_guard_negative_roi() {
        let r = SpendGuard::evaluate(
            "vendor_research_alpha",
            5_00,
            0,
            100_00,
            0, // ĝ_j = 0 — not > 0
        );
        assert!(matches!(r, SpendGuard::Fail(SpendGuardReason::NegativeEstimatedRoi)));
    }

    #[test]
    fn test_spend_guard_all_pass() {
        let r = SpendGuard::evaluate(
            "vendor_research_alpha",
            30_00,  // under per-tx cap
            50_00,  // 50 + 30 = 80 < 200 daily cap
            100_00, // 100 - 30 = 70 > 10 reserve
            3_000,  // ĝ_j > 0
        );
        assert_eq!(r, SpendGuard::Pass);
    }
}
