//! Arc adapter — the only path money leaves through, and the only path Arc
//! receipts enter the ledger. Testnet keys only (solvent-agent convention).
//!
//! Responsibilities:
//! 1. Build deterministic Arc transactions (transfers, contract calls) from
//!    decimal-string amounts — never floats.
//! 2. Refuse live/mainnet keys and mainnet chain ids.
//! 3. Convert on-chain receipts into ledger `payment.settled` events carrying
//!    the Arc tx hash as `source_reference` — with **external verification**
//!    (a receipt is only Accepted after the chain client confirms the tx hash
//!    exists with matching amount/recipient). Tool success ≠ verification.
//! 4. Enforce budget/reserve rules client-side before broadcasting: spend only
//!    if lower-bound P&L > 0 and reserve ≥ 10 USDC remains after the action.

use margin_ledger::decimal::Dec;
use margin_ledger::event::{AccountingClass, Currency, Event, EventType, Realization};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

pub mod chain;
pub mod circle_cli;
pub mod wallet;

pub use chain::{MockChain, TestnetChainClient};
pub(crate) use circle_cli::CircleCliClient;
pub use wallet::{SpendingKey, Wallet};

/// Protected reserve, USDC. Hard floor from the money rules.
/// USDC has 6 decimals: 10 USDC = 10_000_000 base units at scale 6.
pub fn protected_reserve_usdc() -> Dec {
    Dec(rust_decimal::Decimal::from_i128_with_scale(10_000_000, 6))
}

/// Bootstrap budget, USDC.
pub fn bootstrap_budget_usdc() -> Dec {
    Dec(rust_decimal::Decimal::from_i128_with_scale(50_000_000, 6))
}

/// Arc tx hash: 0x + 64 hex chars.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TxHash(pub String);

impl TxHash {
    pub fn from_hex(h: &str) -> Result<Self, ArcError> {
        let canon = if let Some(stripped) = h.strip_prefix("0x") {
            stripped.to_string()
        } else {
            h.to_string()
        };
        if canon.len() != 64 || !canon.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(ArcError::MalformedTxHash(h.to_string()));
        }
        if !h.starts_with("0x") {
            return Err(ArcError::MalformedTxHash(h.to_string()));
        }
        Ok(TxHash(h.to_string()))
    }
}

impl fmt::Display for TxHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ArcError {
    /// A live/mainnet key or chain was presented. Refused, never sign.
    LiveKeyRefused(String),
    /// Mainnet chain id presented to a testnet-only adapter.
    MainnetRefused(u64),
    MalformedTxHash(String),
    MalformedAmount(String),
    /// Chain client could not find / confirm the tx. Do NOT book as settled.
    UnverifiedReceipt(String),
    /// Receipt data disagrees with what we intended to send.
    ReceiptMismatch {
        field: &'static str,
    },
    /// Solvency gate failed: lower-bound P&L must stay > 0 and reserve ≥ 10.
    SolvencyGate {
        projected_reserve: Dec,
        projected_pnl_lower_bound: Dec,
    },
    InsufficientSpendable {
        requested: Dec,
        spendable: Dec,
    },
    NonceMismatch {
        expected: u64,
        got: u64,
    },
    BroadcastFailed(String),
}

impl std::error::Error for ArcError {}

impl fmt::Display for ArcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArcError::LiveKeyRefused(k) => write!(f, "live key refused: {}", k),
            ArcError::MainnetRefused(id) => write!(f, "mainnet chain id refused: {}", id),
            ArcError::MalformedTxHash(h) => write!(f, "malformed tx hash: {}", h),
            ArcError::MalformedAmount(a) => write!(f, "malformed amount: {}", a),
            ArcError::UnverifiedReceipt(s) => write!(f, "unverified receipt: {}", s),
            ArcError::ReceiptMismatch { field } => {
                write!(f, "receipt mismatch on {}", field)
            }
            ArcError::SolvencyGate {
                projected_reserve,
                projected_pnl_lower_bound,
            } => write!(
                f,
                "solvency gate failed: reserve={} pnl_lb={}",
                projected_reserve, projected_pnl_lower_bound
            ),
            ArcError::InsufficientSpendable {
                requested,
                spendable,
            } => write!(
                f,
                "insufficient spendable: requested {} > spendable {}",
                requested, spendable
            ),
            ArcError::NonceMismatch { expected, got } => {
                write!(f, "nonce mismatch: expected {} got {}", expected, got)
            }
            ArcError::BroadcastFailed(s) => write!(f, "broadcast failed: {}", s),
        }
    }
}

/// Chain id for Arc testnet. The adapter refuses anything else.
/// Verified against the Circle blockchain registry 2026-09-14:
/// ARC-TESTNET → EVM chain id 5042002 (the previous value 241_601_946 was
/// wrong and would have refused every real broadcast — same bug class as the
/// supervisor epoch-freeze incident).
pub const ARC_TESTNET_CHAIN_ID: u64 = 5_042_002;

/// An unsigned, deterministic Arc transaction. Amounts are decimal strings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArcTransaction {
    pub chain_id: u64,
    pub nonce: u64,
    pub from: String,
    pub to: String,
    /// Decimal string, 6 dp canonical. Never a float.
    pub amount_usdc: String,
    /// Deterministic digest of the exact intent — authorization decisions bind
    /// to this (no execution without a decision bound to the action digest).
    pub action_digest: String,
}

impl ArcTransaction {
    /// Canonical digest over the exact fields we intend to execute. Changing
    /// any field changes the digest, so a receipt can never be replayed against
    /// a different intent.
    pub fn compute_digest(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.chain_id.to_le_bytes());
        h.update(self.nonce.to_le_bytes());
        h.update(self.from.as_bytes());
        h.update(self.to.as_bytes());
        h.update(self.amount_usdc.as_bytes());
        let out = h.finalize();
        format!("0x{}", hex::encode(out))
    }
}

/// Status of an outbound transfer as observed **on chain** (not from the
/// broadcast tool's success message).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SettlementStatus {
    /// Broadcast but not yet confirmed. Book nothing.
    Pending,
    /// Confirmed on chain with matching amount/recipient. Book settled.
    Accepted,
    /// Reverted or not found. Book nothing; surface for replan.
    Rejected(String),
}

/// What the chain told us, post-verification, about one tx hash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerifiedReceipt {
    pub tx_hash: TxHash,
    pub chain_id: u64,
    pub from: String,
    pub to: String,
    pub amount_usdc: String,
    pub status: SettlementStatus,
}

/// Solvency snapshot the adapter requires before any spend.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SolvencySnapshot {
    /// Cash spendable now (bootstrap + earned − committed), decimal string.
    pub spendable_usdc: Dec,
    /// Lower-bound P&L of the whole portfolio including this action.
    pub pnl_lower_bound_usdc: Dec,
    /// True when the 10 USDC protected reserve must be kept intact.
    pub reserve_enforced: bool,
}

/// The adapter: builds txs, gates them on solvency, signs with a testnet key,
/// broadcasts, then verifies externally before emitting ledger events.
pub struct ArcAdapter<C: chain::ChainClient> {
    wallet: Wallet,
    chain: C,
    chain_id: u64,
}

impl<C: chain::ChainClient> fmt::Debug for ArcAdapter<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ArcAdapter")
            .field("address", &self.wallet.address)
            .field("chain_id", &self.chain_id)
            .finish()
    }
}

impl<C: chain::ChainClient> ArcAdapter<C> {
    /// Construct with a testnet wallet. Live keys are refused here, at the
    /// boundary — they can never reach `sign`.
    pub fn new(wallet: Wallet, chain: C, chain_id: u64) -> Result<Self, ArcError> {
        if wallet.key.is_live() {
            return Err(ArcError::LiveKeyRefused(wallet.key.material_id.clone()));
        }
        if chain_id != ARC_TESTNET_CHAIN_ID {
            return Err(ArcError::MainnetRefused(chain_id));
        }
        Ok(ArcAdapter {
            wallet,
            chain,
            chain_id,
        })
    }

    /// Access the chain client (test hooks: confirm_all, revert).
    pub fn chain(&self) -> &C {
        &self.chain
    }

    /// Full outbound path: solvency gate → build → sign → broadcast.
    /// Returns the Pending receipt; booking happens only after
    /// `verify_settlement` reports Accepted.
    pub fn send(
        &mut self,
        to: String,
        amount: Dec,
        solvency: &SolvencySnapshot,
    ) -> Result<ArcTransaction, ArcError> {
        // Solvency gate, in order, before anything is built or signed.
        // First: the money must exist at all.
        if amount > solvency.spendable_usdc {
            return Err(ArcError::InsufficientSpendable {
                requested: amount,
                spendable: solvency.spendable_usdc,
            });
        }
        // Then: protected reserve must survive the action.
        let projected_reserve = solvency.spendable_usdc - amount;
        if solvency.reserve_enforced && projected_reserve < protected_reserve_usdc() {
            return Err(ArcError::SolvencyGate {
                projected_reserve,
                projected_pnl_lower_bound: solvency.pnl_lower_bound_usdc,
            });
        }
        // Then: lower-bound P&L must stay strictly positive.
        if solvency.pnl_lower_bound_usdc <= Dec(rust_decimal::Decimal::ZERO) {
            return Err(ArcError::SolvencyGate {
                projected_reserve,
                projected_pnl_lower_bound: solvency.pnl_lower_bound_usdc,
            });
        }

        let nonce = self.chain.next_nonce(&self.wallet.address)?;
        let tx = ArcTransaction {
            chain_id: self.chain_id,
            nonce,
            from: self.wallet.address.clone(),
            to,
            amount_usdc: amount.to_canonical_string(),
            action_digest: String::new(), // set below
        };
        let mut tx = tx;
        tx.action_digest = tx.compute_digest();
        #[allow(unused_mut)]
        let mut tx = tx;
        let signed = self.wallet.sign(&tx)?;
        self.chain.broadcast(signed)
    }

    /// External verification: ask the chain (not the broadcast tool) whether
    /// the tx settled with the amount/recipient we intended.
    pub fn verify_settlement(&self, tx: &ArcTransaction) -> Result<VerifiedReceipt, ArcError> {
        let hash = self.chain.transaction_hash(&tx.action_digest)?;
        let receipt = self.chain.receipt(&hash)?;
        if receipt.chain_id != tx.chain_id {
            return Err(ArcError::ReceiptMismatch { field: "chain_id" });
        }
        if receipt.from != tx.from || receipt.to != tx.to {
            return Err(ArcError::ReceiptMismatch { field: "party" });
        }
        // Circle echoes amounts in normalized form ("0.01"), not our canonical
        // 18dp string ("0.010000000000000000"). Compare as decimals — string
        // equality would reject every legitimate settlement.
        let receipt_amt = Dec::from_strict(&receipt.amount_usdc)
            .map_err(|_| ArcError::MalformedAmount(receipt.amount_usdc.clone()))?;
        let intent_amt = Dec::from_strict(&tx.amount_usdc)
            .map_err(|_| ArcError::MalformedAmount(tx.amount_usdc.clone()))?;
        if receipt_amt != intent_amt {
            return Err(ArcError::ReceiptMismatch { field: "amount" });
        }
        Ok(receipt)
    }

    /// Convert a verified Accepted receipt into a ledger event. The Arc tx
    /// hash becomes the `source_reference` the ledger requires for
    /// `payment.settled` (invariant 4). Evidence = the verified receipt.
    pub fn to_ledger_event(
        &self,
        receipt: &VerifiedReceipt,
        tenant_id: uuid::Uuid,
    ) -> Result<Event, ArcError> {
        if receipt.status != SettlementStatus::Accepted {
            return Err(ArcError::UnverifiedReceipt(format!(
                "status {:?} — only Accepted receipts may book",
                receipt.status
            )));
        }
        let amount = Dec::from_strict(&receipt.amount_usdc)
            .map_err(|_| ArcError::MalformedAmount(receipt.amount_usdc.clone()))?;
        let evidence_id = uuid::Uuid::new_v4();
        Ok(Event {
            event_id: uuid::Uuid::new_v4(),
            tenant_id,
            event_type: EventType::PaymentSettled,
            amount,
            currency: Currency::USDC,
            accounting_class: AccountingClass::Expense,
            realization: Realization::Realized,
            source_system: "arc".to_string(),
            source_reference: receipt.tx_hash.0.clone(),
            evidence_ids: vec![evidence_id],
            // Idempotency: one ledger event per Arc tx hash. Retrying the same
            // settlement can never double-book.
            idempotency_key: format!("arc:{}", receipt.tx_hash.0),
        })
    }
}

/// Concrete impl for the production Circle CLI path: `confirm_by_hash` calls the
/// `CircleCliClient::receipt_by_hash` method which re-reads the on-chain receipt.
impl ArcAdapter<CircleCliClient> {
    /// Confirm a settlement by on-chain tx hash alone.
    /// Returns `true` if the tx exists on Arc and settled with status Accepted.
    pub fn confirm_by_hash(&self, hash: &str) -> bool {
        self.chain
            .receipt_by_hash(hash)
            .map(|r| r.status == SettlementStatus::Accepted)
            .unwrap_or(false)
    }
}
