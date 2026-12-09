//! Wallet + key policy. Testnet keys only — live keys are refused at the
//! adapter boundary (solvent-agent convention: "Live keys refused").

use crate::{ArcError, ArcTransaction};
use sha2::{Digest, Sha256};

/// A spending key. We never store live material in this repo or process; the
/// `live` flag is the kill-switch the adapter checks before anything signs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpendingKey {
    /// "testnet" or "live". Anything else is refused.
    pub kind: KeyKind,
    /// Opaque identifier for the key material (never the material itself).
    pub material_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    Testnet,
    Live,
}

impl SpendingKey {
    pub fn testnet(material_id: impl Into<String>) -> Self {
        SpendingKey {
            kind: KeyKind::Testnet,
            material_id: material_id.into(),
        }
    }

    /// Marked live — the adapter MUST refuse this. Exists so the refusal path
    /// is tested, not because live keys are ever valid here.
    pub fn live(material_id: impl Into<String>) -> Self {
        SpendingKey {
            kind: KeyKind::Live,
            material_id: material_id.into(),
        }
    }

    pub fn is_live(&self) -> bool {
        matches!(self.kind, KeyKind::Live)
    }
}

#[derive(Debug, Clone)]
pub struct Wallet {
    pub address: String,
    pub key: SpendingKey,
}

impl Wallet {
    pub fn testnet(address: impl Into<String>, material_id: impl Into<String>) -> Self {
        Wallet {
            address: address.into(),
            key: SpendingKey::testnet(material_id),
        }
    }

    /// Deterministic synthetic signature over the action digest. Real secp256k1
    /// lands with the testnet RPC wiring in dogfood phase; the shape (sign the
    /// exact digest of the exact intent) is what the invariants bind to.
    pub fn sign(&self, tx: &ArcTransaction) -> Result<crate::chain::SignedTx, ArcError> {
        if self.key.is_live() {
            return Err(ArcError::LiveKeyRefused(self.key.material_id.clone()));
        }
        let mut h = Sha256::new();
        h.update(tx.action_digest.as_bytes());
        h.update(self.key.material_id.as_bytes());
        let sig = format!("0x{}", hex::encode(h.finalize()));
        Ok(crate::chain::SignedTx {
            tx: tx.clone(),
            signature: sig,
        })
    }
}
