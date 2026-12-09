//! Chain client abstraction: the adapter never trusts the broadcast tool's
//! success message — settlement is only Accepted after the chain itself
//! confirms the tx hash with matching amount/recipient.
//!
//! `MockChain` is the deterministic in-memory chain used by tests and the
//! seeded demo mode (clearly synthetic). `TestnetChainClient` is the real
//! Arc testnet RPC path.

use crate::{
    ArcError, ArcTransaction, CircleCliClient, SettlementStatus, TxHash, VerifiedReceipt,
    ARC_TESTNET_CHAIN_ID,
};
use crate::circle_cli::{
    run_circle, BroadcastRecord, CircleTx, idempotency_uuid_from_digest,
};
use serde::Deserialize;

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

/// Real Arc testnet RPC client via Circle CLI.
/// Uses `circle transaction` commands to query on-chain state.
/// Chain ID is enforced at the adapter constructor; this client refuses
/// anything that isn't `ARC_TESTNET_CHAIN_ID` at the RPC layer.
pub struct TestnetChainClient {
    pub(crate) cli: CircleCliClient,
    pub chain_id: u64,
}

impl TestnetChainClient {
    /// Construct from the configured Arc testnet chain ID.
    /// The CLI path is discovered from the `circle` binary on `PATH`.
    pub fn new(chain_id: u64) -> Self {
        Self {
            cli: CircleCliClient::new(),
            chain_id,
        }
    }

    /// Pre-flight balance check used by the smoke test. Exposes the raw
    /// USDC balance read so the test can assert sufficient funds exist
    /// before attempting a real send.
    pub fn preflight_balance(&self, address: &str) -> Result<String, ArcError> {
        self.cli.usdc_balance(address)
    }
}

impl ChainClient for TestnetChainClient {
    fn next_nonce(&self, address: &str) -> Result<u64, ArcError> {
        // Circle manages real nonces MPC-side; we use the outbound-tx count
        // as a stable intent sequencer for digests (deterministic per wallet).
        self.cli
            .list_transactions(address)
            .map(|txs| {
                txs.iter()
                    .filter(|t| t.transaction_type.as_deref() == Some("OUTBOUND"))
                    .count() as u64
            })
    }

    fn broadcast(&self, signed: SignedTx) -> Result<ArcTransaction, ArcError> {
        if signed.tx.chain_id != ARC_TESTNET_CHAIN_ID {
            return Err(ArcError::MainnetRefused(signed.tx.chain_id));
        }
        let idem = idempotency_uuid_from_digest(&signed.tx.action_digest);
        let stdout = run_circle(
            &[
                "wallet",
                "transfer",
                &signed.tx.to,
                "--amount",
                &signed.tx.amount_usdc,
                "--address",
                &signed.tx.from,
                "--chain",
                self.cli.chain_arg,
                "--idempotency-key",
                &idem,
                "-o",
                "json",
            ],
            self.cli.timeout,
        )?;
        #[derive(Debug, Deserialize)]
        struct TransferEnv {
            data: CircleTx,
        }
        let env: TransferEnv = serde_json::from_str(&stdout)
            .map_err(|e| ArcError::BroadcastFailed(format!("transfer parse: {e}")))?;
        let ctx = env.data;
        if let Some(h) = &ctx.tx_hash {
            self.cli.tx_map.lock().unwrap().insert(
                signed.tx.action_digest.clone(),
                BroadcastRecord {
                    hash: h.clone(),
                    from: signed.tx.from.clone(),
                },
            );
        }
        Ok(signed.tx)
    }

    fn transaction_hash(&self, action_digest: &str) -> Result<TxHash, ArcError> {
        if let Some(rec) = self.cli.tx_map.lock().unwrap().get(action_digest) {
            return TxHash::from_hex(&rec.hash);
        }
        Err(ArcError::UnverifiedReceipt(
            "no broadcast record for digest — cannot map to on-chain tx".into(),
        ))
    }

    fn receipt(&self, hash: &TxHash) -> Result<VerifiedReceipt, ArcError> {
        self.cli.receipt_by_hash(&hash.0)
    }
}
