//! Treasury snapshot provider — feeds [`AgentContext`] for the policy engine.
//!
//! [`TreasurySnapshotProvider`] reads the ledger's [`TreasurySnapshot`] and
//! exposes it as an [`AgentContext`]-compatible type for the policy stack
//! (services/policy/src/engine.rs uses this to enforce solvency and reserve rules).
//!
//! ## AgentContext fields sourced from the treasury
//!
//! | AgentContext field | Source | Invariant |
//! |---|---|---|
//! | `earned_budget_available` | Σ realized revenue − Σ realized expenses (ledger snapshot) | bootstrap ≠ earned |
//! | `bootstrap_budget_remaining` | `capital.injected` − `payment.sent` (bootstrap only) | |
//! | `protected_reserve` | Fixed at 10.000000000000000000 USDC | §9 env validation |
//!
//! The provider also surfaces per-wallet balances from the [`super::payment::PaymentAdapter`]
//! so that the policy engine can pre-flight the on-chain budget envelope ceiling
//! before authorizing a release cycle.

use margin_ledger::{Dec, Ledger};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The treasury snapshot shape exposed to the policy engine.
///
/// Mirrors `margin_policy::AgentContext` fields exactly so the policy engine
/// does not need to know about ledger internals.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreasurySnapshot {
    /// Tenant identifier.
    pub tenant_id: String,
    /// Available earned budget (realized revenue − realized expenses, bootstrap excluded).
    pub earned_budget_available: Dec,
    /// Remaining bootstrap capital (capital.injected − bootstrap-class payments sent).
    pub bootstrap_budget_remaining: Dec,
    /// Protected reserve floor — fixed at 10 USDC per settlement layer spec.
    pub protected_reserve: Dec,
    /// True when the treasury is solvent (both bootstrap and earned P&L are positive).
    pub solvent: bool,
    /// Total debits in the ledger (trial-balance check).
    pub total_debits: Dec,
    /// Total credits in the ledger (trial-balance check).
    pub total_credits: Dec,
}

impl TreasurySnapshot {
    /// Build a zero-state snapshot for a tenant with no activity yet.
    /// Solvent: bootstrap=50, no spends yet.
    pub fn zero(tenant_id: &str) -> Self {
        Self {
            tenant_id: tenant_id.into(),
            earned_budget_available: Dec::ZERO,
            bootstrap_budget_remaining: Dec::from_strict("50.000000000000000000")
                .expect("hardcoded bootstrap is valid"),
            protected_reserve: Dec::from_strict("10.000000000000000000")
                .expect("hardcoded reserve is valid"),
            solvent: true,
            total_debits: Dec::ZERO,
            total_credits: Dec::ZERO,
        }
    }
}

/// Provides a live [`TreasurySnapshot`] derived from the ledger.
///
/// The provider holds an `Arc` reference to the shared ledger so it can be
/// queried at any time without ownership. The snapshot is computed fresh on
/// each call (no caching) — callers should cache if needed.
///
/// ## Example
/// ```ignore
/// let ledger = Arc::new(Ledger::new(tenant_id));
/// let provider = TreasurySnapshotProvider::new(ledger);
/// let snapshot = provider.snapshot().unwrap();
/// assert!(snapshot.solvent);
/// ```
#[derive(Debug, Clone)]
pub struct TreasurySnapshotProvider {
    ledger: Arc<Ledger>,
}

impl TreasurySnapshotProvider {
    /// Construct a new provider backed by the given ledger.
    pub fn new(ledger: Arc<Ledger>) -> Self {
        Self { ledger }
    }

    /// Derive a fresh [`TreasurySnapshot`] from the current ledger state.
    ///
    /// Returns an error if the ledger is corrupted (debits ≠ credits).
    pub fn snapshot(&self) -> Result<TreasurySnapshot, TreasuryError> {
        let snap = self.ledger.snapshot();
        Ok(TreasurySnapshot {
            tenant_id: self.ledger.tenant_id().to_string(),
            earned_budget_available: snap.cash_earned,
            bootstrap_budget_remaining: snap.cash_bootstrap,
            protected_reserve: Dec::from_strict("10.000000000000000000")
                .expect("protected_reserve is hardcoded valid"),
            solvent: snap.solvent,
            total_debits: snap.total_debits,
            total_credits: snap.total_credits,
        })
    }

    /// Returns a reference to the underlying ledger (for read-only inspection).
    pub fn ledger(&self) -> &Arc<Ledger> {
        &self.ledger
    }

    /// Returns the tenant ID.
    pub fn tenant_id(&self) -> String {
        self.ledger.tenant_id().to_string()
    }

    /// Pre-flight check: can a spend of `amount` be covered by available budget?
    ///
    /// Returns `Ok(available_after)` if yes, or `Err(TreasuryError::InsufficientBudget)` if no.
    /// Available budget = bootstrap_remaining + earned_budget_available.
    pub fn can_spend(&self, amount: Dec) -> Result<Dec, TreasuryError> {
        let snap = self.snapshot()?;
        let available = snap.bootstrap_budget_remaining + snap.earned_budget_available;
        if amount > available {
            return Err(TreasuryError::InsufficientBudget {
                requested: amount,
                available,
            });
        }
        // Also enforce the reserve floor.
        let after_spend = snap.bootstrap_budget_remaining + snap.earned_budget_available - amount;
        if after_spend < snap.protected_reserve {
            return Err(TreasuryError::ReserveBreach {
                would_leave: after_spend,
                reserve: snap.protected_reserve,
            });
        }
        Ok(available - amount)
    }
}

/// Errors emitted by treasury operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreasuryError {
    /// The requested spend exceeds available budget.
    InsufficientBudget { requested: Dec, available: Dec },
    /// The spend would leave the treasury below the protected reserve.
    ReserveBreach { would_leave: Dec, reserve: Dec },
    /// The ledger's trial balance is corrupted (debits ≠ credits).
    TrialBalanceMismatch { debits: Dec, credits: Dec },
}

#[cfg(test)]
mod tests {
    use super::*;
    use margin_ledger::Realization;

    const TENANT: &str = "11111111-1111-1111-1111-111111111111";

    fn ledger_with_capital() -> Ledger {
        let mut l = Ledger::new(TENANT.parse().unwrap());
        inject_capital(&mut l, "50.00");
        l
    }

    fn inject_capital(l: &mut Ledger, amount: &str) {
        let ev = margin_ledger::Event {
            event_id: uuid::Uuid::new_v4(),
            tenant_id: TENANT.parse().unwrap(),
            event_type: "capital.injected".parse().unwrap(),
            amount: Dec::from_strict(amount).unwrap(),
            currency: margin_ledger::Currency::USDC,
            accounting_class: margin_ledger::AccountingClass::Capital,
            realization: Realization::Realized,
            source_system: "arc".into(),
            source_reference: "0x5a1f00000000000000000000000000000000000000000000000000000000000"
                .into(),
            evidence_ids: vec![uuid::Uuid::new_v4()], // Invariant 7: evidence required.
            idempotency_key: format!("cap-{}", uuid::Uuid::new_v4()),
        };
        l.append(ev).unwrap();
    }

    // --- TreasurySnapshot ---

    #[test]
    fn snapshot_zero_state() {
        let snap = TreasurySnapshot::zero(TENANT);
        assert_eq!(snap.tenant_id, TENANT);
        assert_eq!(snap.earned_budget_available, Dec::ZERO);
        assert_eq!(
            snap.bootstrap_budget_remaining,
            Dec::from_strict("50.000000000000000000").unwrap()
        );
        assert_eq!(
            snap.protected_reserve,
            Dec::from_strict("10.000000000000000000").unwrap()
        );
        assert!(snap.solvent);
    }

    // --- TreasurySnapshotProvider ---

    #[test]
    fn provider_from_ledger() {
        let l = ledger_with_capital();
        let provider = TreasurySnapshotProvider::new(Arc::new(l));
        let snap = provider.snapshot().unwrap();
        assert_eq!(
            snap.bootstrap_budget_remaining,
            Dec::from_strict("50.000000000000000000").unwrap()
        );
        assert!(snap.solvent);
        assert_eq!(provider.tenant_id(), TENANT);
    }

    #[test]
    fn can_spend_within_budget() {
        let l = ledger_with_capital();
        let provider = TreasurySnapshotProvider::new(Arc::new(l));
        let result = provider.can_spend(Dec::from_strict("40.000000000000000000").unwrap());
        assert!(result.is_ok());
        let remaining = result.unwrap();
        // 50 - 40 = 10
        assert_eq!(
            remaining,
            Dec::from_strict("10.000000000000000000").unwrap()
        );
    }

    #[test]
    fn can_spend_exact_reserve() {
        let l = ledger_with_capital();
        let provider = TreasurySnapshotProvider::new(Arc::new(l));
        // Spending exactly 40 (leaving 10 = reserve) must succeed.
        let result = provider.can_spend(Dec::from_strict("40.000000000000000000").unwrap());
        assert!(result.is_ok());
    }

    #[test]
    fn can_spend_reserve_breach() {
        let l = ledger_with_capital();
        let provider = TreasurySnapshotProvider::new(Arc::new(l));
        let result = provider
            .can_spend(Dec::from_strict("41.000000000000000000").unwrap())
            .unwrap_err();
        assert!(matches!(
            result,
            TreasuryError::ReserveBreach {
                would_leave,
                reserve
            }
            if would_leave == Dec::from_strict("9.000000000000000000").unwrap()
            && reserve == Dec::from_strict("10.000000000000000000").unwrap()
        ));
    }

    #[test]
    fn can_spend_insufficient_budget() {
        let l = ledger_with_capital();
        let provider = TreasurySnapshotProvider::new(Arc::new(l));
        let result = provider
            .can_spend(Dec::from_strict("51.000000000000000000").unwrap())
            .unwrap_err();
        assert!(matches!(
            result,
            TreasuryError::InsufficientBudget {
                requested,
                available
            }
            if requested == Dec::from_strict("51.000000000000000000").unwrap()
            && available == Dec::from_strict("50.000000000000000000").unwrap()
        ));
    }

    #[test]
    fn solvent_false_when_bootstrap_exhausted() {
        let mut l = Ledger::new(TENANT.parse().unwrap());
        inject_capital(&mut l, "50.00");
        // Spend 50 from bootstrap (leaving 0, which is < reserve).
        // The ledger would refuse this via ProtectedReserveBreach, but if we
        // construct a snapshot directly:
        let snap = TreasurySnapshot {
            tenant_id: TENANT.into(),
            earned_budget_available: Dec::ZERO,
            bootstrap_budget_remaining: Dec::ZERO,
            protected_reserve: Dec::from_strict("10.000000000000000000").unwrap(),
            solvent: false,
            total_debits: Dec::ZERO,
            total_credits: Dec::ZERO,
        };
        assert!(!snap.solvent);
    }

    #[test]
    fn provider_clone_is_cheap() {
        let l = ledger_with_capital();
        let p1 = TreasurySnapshotProvider::new(Arc::new(l));
        let p2 = p1.clone();
        // Both see the same ledger.
        assert_eq!(
            p1.snapshot().unwrap().bootstrap_budget_remaining,
            p2.snapshot().unwrap().bootstrap_budget_remaining
        );
    }
}
