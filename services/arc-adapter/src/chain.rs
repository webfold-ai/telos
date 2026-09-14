//! Chain client abstraction: the adapter never trusts the broadcast tool's
//! success message — settlement is only Accepted after the chain itself
//! confirms the tx hash with matching amount/recipient.
//!
//! `MockChain` is the deterministic in-memory chain used by tests and the
//! seeded demo mode (clearly synthetic). `TestnetChainClient` is the real
//! Arc testnet RPC path.

use crate::{ArcError, ArcTransaction, SettlementStatus, TxHash, VerifiedReceipt};

pub trait ChainClient {
    fn next_nonce(&self, address: &str) -> Result<u64, ArcError>;
    /// Broadcast a signed tx; returns the exact tx we intended to send.
    fn broadcast(&self, signed: SignedTx) -> Result<ArcTransaction, ArcError>;
    /// Map the intent digest to the on-chain tx hash.
    fn transaction_hash(&self, action_digest: &str) -> Result<TxHash, ArcError>;
    /// Fetch + verify the on-chain receipt for a hash.
    fn receipt(&self, hash: &TxHash) -> Result<VerifiedReceipt, ArcError>;
}

/// Signed transaction envelope. Signature covers the action digest.
#[derive(Debug, Clone, PartialEq)]
pub struct SignedTx {
    pub tx: ArcTransaction,
    /// hex signature over `tx.action_digest`, produced by the testnet key.
    pub signature: String,
}

/// Deterministic in-memory chain for tests + seeded demo mode (synthetic).
pub struct MockChain {
    pub chain_id: u64,
    nonces: std::sync::Mutex<std::collections::HashMap<String, u64>>,
    intents: std::sync::Mutex<std::collections::HashMap<String, TxHash>>,
    receipts: std::sync::Mutex<std::collections::HashMap<String, VerifiedReceipt>>,
    /// Optional failure injection: every broadcast fails with this message.
    pub fail_broadcasts: std::sync::atomic::AtomicBool,
}

impl MockChain {
    pub fn new(chain_id: u64) -> Self {
        MockChain {
            chain_id,
            nonces: Default::default(),
            intents: Default::default(),
            receipts: Default::default(),
            fail_broadcasts: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Test hook: mark a hash Rejected (reverted) to exercise the not-found /
    /// reverted path.
    pub fn revert(&self, digest: &str, reason: &str) {
        if let Ok(mut intents) = self.intents.lock() {
            if let Some(hash) = intents.get(digest).cloned() {
                drop(intents);
                if let Ok(mut receipts) = self.receipts.lock() {
                    if let Some(r) = receipts.get_mut(&hash.0) {
                        r.status = SettlementStatus::Rejected(reason.to_string());
                    }
                }
            }
        }
    }

    /// Test hook: flip every Pending receipt to Accepted (chain confirmed).
    pub fn confirm_all(&self) {
        if let Ok(mut receipts) = self.receipts.lock() {
            for r in receipts.values_mut() {
                if r.status == SettlementStatus::Pending {
                    r.status = SettlementStatus::Accepted;
                }
            }
        }
    }
}

impl ChainClient for MockChain {
    fn next_nonce(&self, address: &str) -> Result<u64, ArcError> {
        let mut nonces = self
            .nonces
            .lock()
            .map_err(|_| ArcError::BroadcastFailed("mock poisoned".into()))?;
        let n = nonces.entry(address.to_string()).or_insert(0);
        let cur = *n;
        *n += 1;
        Ok(cur)
    }

    fn broadcast(&self, signed: SignedTx) -> Result<ArcTransaction, ArcError> {
        if self
            .fail_broadcasts
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(ArcError::BroadcastFailed("injected failure".into()));
        }
        // Deterministic synthetic hash from the intent digest — clearly not a
        // real chain hash, and unique per intent.
        let digest = &signed.tx.action_digest;
        let hash = TxHash(format!(
            "0x{}{}",
            &digest.trim_start_matches("0x")[..4],
            &digest.trim_start_matches("0x")[4..]
        ));
        let hash = TxHash::from_hex(&hash.0).expect("digest-derived hash is valid hex");
        let receipt = VerifiedReceipt {
            tx_hash: hash.clone(),
            chain_id: signed.tx.chain_id,
            from: signed.tx.from.clone(),
            to: signed.tx.to.clone(),
            amount_usdc: signed.tx.amount_usdc.clone(),
            status: SettlementStatus::Pending,
        };
        if let Ok(mut intents) = self.intents.lock() {
            intents.insert(digest.clone(), hash.clone());
        }
        if let Ok(mut receipts) = self.receipts.lock() {
            receipts.insert(hash.0.clone(), receipt);
        }
        Ok(signed.tx)
    }

    fn transaction_hash(&self, action_digest: &str) -> Result<TxHash, ArcError> {
        self.intents
            .lock()
            .ok()
            .and_then(|i| i.get(action_digest).cloned())
            .ok_or_else(|| ArcError::UnverifiedReceipt("unknown digest".into()))
    }

    fn receipt(&self, hash: &TxHash) -> Result<VerifiedReceipt, ArcError> {
        let r = self
            .receipts
            .lock()
            .ok()
            .and_then(|m| m.get(&hash.0).cloned())
            .ok_or_else(|| ArcError::UnverifiedReceipt(format!("no receipt for {}", hash)))?;
        Ok(r)
    }
}

/// Real Arc testnet RPC client. Stub: wired in dogfood phase when testnet
/// funds + endpoint are provisioned; refuses non-testnet chain ids at the
/// adapter constructor already.
pub struct TestnetChainClient {
    pub rpc_url: String,
    pub chain_id: u64,
}

impl ChainClient for TestnetChainClient {
    fn next_nonce(&self, _address: &str) -> Result<u64, ArcError> {
        Err(ArcError::BroadcastFailed(
            "testnet RPC not provisioned until dogfood phase".into(),
        ))
    }
    fn broadcast(&self, _signed: SignedTx) -> Result<ArcTransaction, ArcError> {
        Err(ArcError::BroadcastFailed(
            "testnet RPC not provisioned until dogfood phase".into(),
        ))
    }
    fn transaction_hash(&self, _action_digest: &str) -> Result<TxHash, ArcError> {
        Err(ArcError::BroadcastFailed(
            "testnet RPC not provisioned until dogfood phase".into(),
        ))
    }
    fn receipt(&self, hash: &TxHash) -> Result<VerifiedReceipt, ArcError> {
        let _ = hash;
        Err(ArcError::BroadcastFailed(
            "testnet RPC not provisioned until dogfood phase".into(),
        ))
    }
}
