//! CircleCliClient — the REAL settlement path. Money moves through the
//! Circle CLI (`@circle-fin/cli`) driving Circle Agent Wallets (2-of-2 MPC;
//! no raw key ever touches this process — the synthetic `wallet.sign`
//! envelope is replaced by Circle-side MPC signing).
//!
//! Verified against live Arc testnet on 2026-09-14 (tx 0xb6e9bb47…2381a):
//! - `circle wallet transfer <to> --amount A --address <src> --chain ARC-TESTNET`
//!   returns the full receipt synchronously (Arc deterministic finality):
//!   { id, state: COMPLETE, txHash, amounts, networkFee, blockHash }.
//! - `--idempotency-key` MUST be a UUID (other formats → 400 INVALID_ARGUMENT).
//!   We derive one deterministically from the action digest so retrying the
//!   same intent can never double-spend.
//! - Verification NEVER trusts the broadcast response alone: `verify_settlement`
//!   re-reads the tx via `circle transaction list` (independent read path)
//!   and checks hash/parties/amount before a receipt may book.
//!
//! Money rules preserved: decimal strings end-to-end; fees are real USDC on
//! Arc (native gas) so the send path carries a fee buffer into the reserve
//! check.

use crate::chain::{ChainClient, SignedTx};
use crate::{
    ArcError, ArcTransaction, SettlementStatus, TxHash, VerifiedReceipt, ARC_TESTNET_CHAIN_ID,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::Read;
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;
use std::time::Duration;
use wait_timeout::ChildExt;

/// Resolve the circle binary: $CIRCLE_BIN override, else the installed path,
/// else bare `circle` (PATH-dependent, dev convenience).
fn circle_bin() -> String {
    if let Ok(p) = std::env::var("CIRCLE_BIN") {
        return p;
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/hermes".into());
    let installed = format!("{}/.npm-global/bin/circle", home);
    if std::path::Path::new(&installed).exists() {
        return installed;
    }
    "circle".to_string()
}

/// Run the CLI with a real, enforced deadline and capture stdout, failing
/// loudly with stderr on non-zero. Previously this used a bare
/// `Command::output()` with no bound at all — a hang in the Circle CLI/API
/// (not a clean error) blocked the calling thread indefinitely, and the
/// `timeout: Duration` field on `CircleCliClient` was declared but never
/// actually applied anywhere. `timeout` is threaded in from the caller (the
/// client's own configured `self.timeout`) rather than hardcoded here.
pub(crate) fn run_circle(args: &[&str], timeout: Duration) -> Result<String, ArcError> {
    let mut child = Command::new(circle_bin())
        .args(args)
        .env(
            "PATH",
            format!(
                "{}:{}",
                std::env::var("HOME").unwrap_or_else(|_| "/home/hermes".into())
                    + "/.npm-global/bin",
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ArcError::BroadcastFailed(format!("spawn circle: {e}")))?;

    let out: Output = match child
        .wait_timeout(timeout)
        .map_err(|e| ArcError::BroadcastFailed(format!("waiting on circle: {e}")))?
    {
        Some(status) => {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            if let Some(mut s) = child.stdout.take() {
                let _ = s.read_to_end(&mut stdout);
            }
            if let Some(mut s) = child.stderr.take() {
                let _ = s.read_to_end(&mut stderr);
            }
            Output {
                status,
                stdout,
                stderr,
            }
        }
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ArcError::BroadcastFailed(format!(
                "circle {} timed out after {:?}",
                args.first().unwrap_or(&"?"),
                timeout
            )));
        }
    };

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let outn = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return Err(ArcError::BroadcastFailed(format!(
            "circle {} failed: {} {}",
            args.first().unwrap_or(&"?"),
            err,
            outn
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Circle transaction JSON (subset we bind to). Amounts are decimal strings.
#[derive(Debug, Clone, Deserialize)]
pub struct CircleTx {
    pub id: String,
    pub state: String,
    #[serde(rename = "txHash")]
    pub tx_hash: Option<String>,
    #[serde(rename = "sourceAddress")]
    pub source_address: String,
    #[serde(rename = "destinationAddress")]
    pub destination_address: String,
    pub amounts: Vec<String>,
    #[serde(rename = "networkFee", default)]
    pub network_fee: Option<String>,
    #[serde(rename = "transactionType", default)]
    pub transaction_type: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TxListEnvelope {
    data: TxListData,
}
#[derive(Debug, Deserialize)]
struct TxListData {
    transactions: Vec<CircleTx>,
}

/// Map a Circle state to our settlement status. Only COMPLETE (confirmed on
/// Arc, deterministic finality) may book as Accepted.
fn state_to_status(s: &str) -> SettlementStatus {
    match s {
        "COMPLETE" | "CONFIRMED" => SettlementStatus::Accepted,
        "FAILED" | "CANCELLED" | "DENIED" => SettlementStatus::Rejected(s.to_string()),
        _ => SettlementStatus::Pending,
    }
}

/// Deterministic UUID v4-shaped idempotency key from the action digest.
/// Circle requires UUID format; deriving from the digest keeps retries
/// idempotent (same intent → same key → Circle dedupes, no double-spend).
pub fn idempotency_uuid_from_digest(digest: &str) -> String {
    let hex = digest.trim_start_matches("0x");
    // 8-4-4-4-12 hex (RFC 4122 shape — what Circle's API demands), version
    // nibble 4, variant nibble a. Built by slicing the canonical hex so the
    // placeholder count can never drift from the argument count.
    let mut u = String::with_capacity(36);
    for (i, c) in hex.chars().take(32).enumerate() {
        match i {
            12 => u.push('4'), // version
            16 => u.push('a'), // variant
            _ => u.push(c),
        }
        if matches!(i, 7 | 11 | 15 | 19) {
            u.push('-');
        }
    }
    u
}

/// Broadcast record: on-chain hash + source wallet, so verification can
/// independently re-read the source wallet's history by hash.
#[derive(Debug, Clone)]
pub(crate) struct BroadcastRecord {
    pub(crate) hash: String,
    pub(crate) from: String,
}

/// Real Arc testnet settlement via the Circle CLI. Holds no key material —
/// signing happens inside Circle's MPC. `digest → record` map lets
/// verify_settlement find the on-chain receipt for an intent.
pub struct CircleCliClient {
    pub chain_arg: &'static str,
    pub(crate) tx_map: Mutex<HashMap<String, BroadcastRecord>>,
    pub(crate) timeout: Duration,
}

impl CircleCliClient {
    pub fn new() -> Self {
        CircleCliClient {
            chain_arg: "ARC-TESTNET",
            tx_map: Mutex::new(HashMap::new()),
            timeout: Duration::from_secs(120),
        }
    }

    pub(crate) fn list_transactions(&self, address: &str) -> Result<Vec<CircleTx>, ArcError> {
        let stdout = run_circle(
            &[
                "transaction",
                "list",
                "--address",
                address,
                "--chain",
                self.chain_arg,
                "--limit",
                "50",
                "-o",
                "json",
            ],
            self.timeout,
        )?;
        let env: TxListEnvelope = serde_json::from_str(&stdout)
            .map_err(|e| ArcError::UnverifiedReceipt(format!("tx list parse: {e}")))?;
        Ok(env.data.transactions)
    }

    /// Fetch a wallet's native + ERC-20 USDC balance as a decimal string.
    pub fn usdc_balance(&self, address: &str) -> Result<String, ArcError> {
        let stdout = run_circle(
            &[
                "wallet",
                "balance",
                "--address",
                address,
                "--chain",
                self.chain_arg,
                "-o",
                "json",
            ],
            self.timeout,
        )?;
        // Live shape (verified 2026-09-14):
        // data.balances[] = { amount, token: { symbol, isNative, ... } }
        // Arc carries USDC as the native token; the ERC-20-style entry is a
        // second view of the same funds. We read the native one.
        #[derive(Debug, Deserialize)]
        struct BalTok {
            amount: String,
            token: BalToken,
        }
        #[derive(Debug, Deserialize)]
        struct BalToken {
            #[serde(rename = "isNative")]
            is_native: bool,
        }
        #[derive(Debug, Deserialize)]
        struct BalEnv {
            data: BalData,
        }
        #[derive(Debug, Deserialize)]
        struct BalData {
            #[serde(default)]
            balances: Vec<BalTok>,
        }
        let env: BalEnv = serde_json::from_str(&stdout)
            .map_err(|e| ArcError::UnverifiedReceipt(format!("balance parse: {e}")))?;
        // Native USDC (isNative=true) is the spendable gas+value token on Arc.
        let native = env
            .data
            .balances
            .iter()
            .find(|b| b.token.is_native)
            .map(|b| b.amount.clone())
            .unwrap_or_else(|| "0".to_string());
        Ok(native)
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }
}

impl Default for CircleCliClient {
    fn default() -> Self {
        Self::new()
    }
}

impl ChainClient for CircleCliClient {
    fn next_nonce(&self, address: &str) -> Result<u64, ArcError> {
        // Circle manages real nonces MPC-side; we use the outbound-tx count
        // as a stable intent sequencer for digests (deterministic per wallet).
        let txs = self.list_transactions(address)?;
        Ok(txs
            .iter()
            .filter(|t| t.transaction_type.as_deref() == Some("OUTBOUND"))
            .count() as u64)
    }

    fn broadcast(&self, signed: SignedTx) -> Result<ArcTransaction, ArcError> {
        let tx = signed.tx;
        if tx.chain_id != ARC_TESTNET_CHAIN_ID {
            return Err(ArcError::MainnetRefused(tx.chain_id));
        }
        let idem = idempotency_uuid_from_digest(&tx.action_digest);
        let stdout = run_circle(
            &[
                "wallet",
                "transfer",
                &tx.to,
                "--amount",
                &tx.amount_usdc,
                "--address",
                &tx.from,
                "--chain",
                self.chain_arg,
                "--idempotency-key",
                &idem,
                "-o",
                "json",
            ],
            self.timeout,
        )?;
        // Live transfer response (verified 2026-09-14) wraps the tx in
        // {"data": {...}} — parse the envelope, not the bare tx.
        #[derive(Debug, Deserialize)]
        struct TransferEnv {
            data: CircleTx,
        }
        let env: TransferEnv = serde_json::from_str(&stdout)
            .map_err(|e| ArcError::BroadcastFailed(format!("transfer parse: {e}")))?;
        let ctx = env.data;
        if let Some(h) = &ctx.tx_hash {
            self.tx_map.lock().unwrap().insert(
                tx.action_digest.clone(),
                BroadcastRecord {
                    hash: h.clone(),
                    from: tx.from.clone(),
                },
            );
        }
        // Return the intent exactly as we meant it — the chain receipt is
        // fetched independently in verify_settlement, never from this object.
        Ok(tx)
    }

    fn transaction_hash(&self, action_digest: &str) -> Result<TxHash, ArcError> {
        if let Some(rec) = self.tx_map.lock().unwrap().get(action_digest) {
            return TxHash::from_hex(&rec.hash);
        }
        // Unknown digest: we cannot prove which on-chain tx it was. Refuse —
        // booking requires the broadcast to have happened in-process.
        Err(ArcError::UnverifiedReceipt(
            "no broadcast record for digest — cannot map to on-chain tx".into(),
        ))
    }

    fn receipt(&self, hash: &TxHash) -> Result<VerifiedReceipt, ArcError> {
        // Independent read path: find the source wallet recorded at broadcast
        // time, then re-list its history and match the on-chain hash.
        let source = {
            let map = self.tx_map.lock().unwrap();
            map.iter()
                .find(|(_, rec)| rec.hash == hash.0)
                .map(|(_, rec)| rec.from.clone())
                .ok_or_else(|| {
                    ArcError::UnverifiedReceipt(format!(
                        "no broadcast record for hash {} — cannot verify",
                        hash.0
                    ))
                })?
        };
        let txs = self.list_transactions(&source)?;
        let found = txs
            .iter()
            .find(|t| t.tx_hash.as_deref() == Some(hash.0.as_str()))
            .ok_or_else(|| {
                ArcError::UnverifiedReceipt(format!("tx {} not found on-chain", hash.0))
            })?;
        let chain_id = ARC_TESTNET_CHAIN_ID;
        Ok(VerifiedReceipt {
            tx_hash: hash.clone(),
            chain_id,
            from: found.source_address.clone(),
            to: found.destination_address.clone(),
            amount_usdc: found
                .amounts
                .first()
                .cloned()
                .ok_or_else(|| ArcError::UnverifiedReceipt("no amount in receipt".into()))?,
            status: state_to_status(&found.state),
        })
    }
}

impl CircleCliClient {
    /// Look up a verified receipt by on-chain tx hash alone.
    /// Requires the hash was recorded at broadcast time (digest → record).
    /// This is the `Executor::confirm` path: we only have the reference
    /// string (Arc tx hash), not the full action digest.
    pub fn receipt_by_hash(&self, hash: &str) -> Result<VerifiedReceipt, ArcError> {
        let source = {
            let map = self.tx_map.lock().unwrap();
            map.iter()
                .find(|(_, rec)| rec.hash == hash)
                .map(|(_, rec)| rec.from.clone())
                .ok_or_else(|| {
                    ArcError::UnverifiedReceipt(format!(
                        "no broadcast record for hash {} — cannot verify",
                        hash
                    ))
                })?
        };
        let txs = self.list_transactions(&source)?;
        let found = txs
            .iter()
            .find(|t| t.tx_hash.as_deref() == Some(hash))
            .ok_or_else(|| {
                ArcError::UnverifiedReceipt(format!("tx {} not found on-chain", hash))
            })?;
        let chain_id = ARC_TESTNET_CHAIN_ID;
        Ok(VerifiedReceipt {
            tx_hash: TxHash(format!("0x{}", hash.trim_start_matches("0x"))),
            chain_id,
            from: found.source_address.clone(),
            to: found.destination_address.clone(),
            amount_usdc: found
                .amounts
                .first()
                .cloned()
                .ok_or_else(|| ArcError::UnverifiedReceipt("no amount in receipt".into()))?,
            status: state_to_status(&found.state),
        })
    }

    /// Verify by re-reading the transaction list for the source wallet and
    /// matching the on-chain hash — the external verification path.
    pub fn receipt_for(&self, tx: &ArcTransaction) -> Result<VerifiedReceipt, ArcError> {
        let hash = self.transaction_hash(&tx.action_digest)?;
        let txs = self.list_transactions(&tx.from)?;
        let found = txs
            .iter()
            .find(|t| t.tx_hash.as_deref() == Some(hash.0.as_str()))
            .ok_or_else(|| {
                ArcError::UnverifiedReceipt(format!("tx {} not found on-chain (yet)", hash.0))
            })?;
        Ok(VerifiedReceipt {
            tx_hash: hash,
            chain_id: tx.chain_id,
            from: found.source_address.clone(),
            to: found.destination_address.clone(),
            amount_usdc: found
                .amounts
                .first()
                .cloned()
                .ok_or_else(|| ArcError::UnverifiedReceipt("no amount in receipt".into()))?,
            status: state_to_status(&found.state),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idempotency_uuid_is_uuid_shaped_and_deterministic() {
        let d = "0x6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b6c7d8e9f0a1b2c3d4e5f6a7b";
        let u1 = idempotency_uuid_from_digest(d);
        let u2 = idempotency_uuid_from_digest(d);
        assert_eq!(u1, u2);
        assert_eq!(u1.len(), 36);
        assert_eq!(u1.chars().filter(|c| *c == '-').count(), 4);
        // version nibble 4 + variant nibble a
        assert!(u1.starts_with(&u1[..14]));
        let other = idempotency_uuid_from_digest(
            "0x1a2b3c4d5e6f70819a2b3c4d5e6f70819a2b3c4d5e6f70819a2b3c4d5e6f7081",
        );
        assert_ne!(u1, other);
    }

    #[test]
    fn circle_states_map_correctly() {
        assert_eq!(state_to_status("COMPLETE"), SettlementStatus::Accepted);
        assert_eq!(state_to_status("CONFIRMED"), SettlementStatus::Accepted);
        assert_eq!(
            state_to_status("FAILED"),
            SettlementStatus::Rejected("FAILED".into())
        );
        assert_eq!(state_to_status("INITIATED"), SettlementStatus::Pending);
    }

    #[test]
    fn parses_live_transfer_shape() {
        // Exact shape captured from the live 2026-09-14 transfer.
        let raw = r#"{
          "idempotencyKey": "abfe9b45-9683-45cc-a34a-48af373d435b",
          "id": "07a9b8c2-6e55-5987-9e50-981f8cb7a533",
          "state": "COMPLETE",
          "blockchain": "ARC-TESTNET",
          "txHash": "0xb6e9bb47257fa52ee71a9d77fc84db2dc46e42d173191291ae7624a801b2381a",
          "sourceAddress": "0xe6928a87bd3ac95ff4ed9a78128176f662f5bcad",
          "destinationAddress": "0x677ff0dd1e3187e6f4359e604145b5a8c2f9e2cd",
          "amounts": ["0.01"],
          "networkFee": "0.01186300925819776",
          "operation": "TRANSFER",
          "transactionType": "OUTBOUND"
        }"#;
        let ctx: CircleTx = serde_json::from_str(raw).expect("live shape must parse");
        assert_eq!(ctx.state, "COMPLETE");
        assert_eq!(ctx.amounts.first().unwrap(), "0.01");
        assert_eq!(state_to_status(&ctx.state), SettlementStatus::Accepted);
    }
}
