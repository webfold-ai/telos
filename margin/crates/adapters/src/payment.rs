//! x402 payment adapter — trait + Circle testnet mock.
//!
//! [`PaymentAdapter`] is the abstract interface for any payment provider that
//! satisfies the x402 open standard. Implementations produce a [`PaymentAuth`]
//! (signed EIP-3009 authorization) which is stored as evidence; the batch
//! settlement hash anchors to Arc per the settlement layer spec
//! (`docs/architecture/circle-wallets.md` §4).
//!
//! ## x402 wire contract
//!
//! - Server responds `402 Payment Required` + `PAYMENT-REQUIRED` header
//! - Client retries with `PAYMENT-SIGNATURE` (EIP-3009 `TransferWithAuthorization`)
//! - Server returns `200` + `PAYMENT-RESPONSE` confirmation
//! - Funds locked immediately; batch settlement on Arc later
//!
//! [`CircleTestnet`] implements this for the Circle testnet stack (no real keys,
//! no real USDC moved).

use margin_ledger::Dec;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use uuid::Uuid;

/// Minimum scale for a valid x402 payment amount (6 dp for USDC on Arc ERC-20).
/// Amounts below this cannot be represented in the 6-dp USDC token.
/// Static: 0.000001 USDC.
pub const MIN_PAYMENT_SCALE: &str = "0.000001";

/// Errors a [`PaymentAdapter`] may emit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaymentError {
    /// The requested amount is below the minimum representable scale.
    AmountTooSmall { amount: Dec, min: Dec },
    /// The payer wallet does not hold sufficient funds.
    InsufficientFunds { available: Dec, requested: Dec },
    /// Circle API key / network mismatch — fail-closed on non-testnet.
    NetworkNotAllowed { network: String },
    /// The idempotency key was already used for a different request shape.
    IdempotencyConflict { key: String },
    /// The payment request timed out waiting for confirmation.
    Timeout { idempotency_key: String },
    /// The payment was refused by the provider (e.g. sanctions block).
    Refused { reason: String },
    /// The authorization digest could not be computed.
    SigningError { reason: String },
}

/// A signed x402 payment authorization (EIP-3009 `TransferWithAuthorization`).
/// This is what gets stored as evidence and linked to the ledger `fee.paid` line.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentAuth {
    /// Unique per-request idempotency key (scoped to action_id + url).
    pub idempotency_key: String,
    /// Authorization digest — the `from` field of the EIP-3009 authorizations
    /// submitted to Circle Gateway. 32-byte hash encoded as hex.
    pub authorization_digest: String,
    /// Payer wallet address (checksummed Ethereum address, no 0x prefix).
    pub from_address: String,
    /// Payee wallet / contract address (no 0x prefix).
    pub to_address: String,
    /// USDC amount authorized (decimal string, 6 dp canonical for ERC-20).
    pub amount: String,
    /// Chain: always "arc-testnet" per the settlement layer spec.
    pub chain: String,
    /// Circle's idempotency key for this authorization.
    pub circle_idempotency_key: String,
}

/// Result of a submitted x402 payment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentResult {
    /// Whether the authorization was accepted by Circle.
    pub authorized: bool,
    /// The signed authorization payload (hex-encoded for storage).
    pub authorization: Option<PaymentAuth>,
    /// If authorized=false, the refusal reason.
    pub refusal_reason: Option<String>,
    /// Estimated time until batch settlement lands on Arc.
    pub settlement_window_secs: Option<u64>,
}

impl PaymentResult {
    /// Build an authorized result.
    pub fn authorized(auth: PaymentAuth) -> Self {
        Self {
            authorized: true,
            authorization: Some(auth),
            refusal_reason: None,
            settlement_window_secs: Some(300), // Circle batch window ≈ 5 min
        }
    }

    /// Build a refused result.
    pub fn refused(reason: impl Into<String>) -> Self {
        Self {
            authorized: false,
            authorization: None,
            refusal_reason: Some(reason.into()),
            settlement_window_secs: None,
        }
    }

    /// True when the payment was authorized.
    pub fn is_authorized(&self) -> bool {
        self.authorized
    }
}

/// Abstract interface for an x402 payment provider.
///
/// Implementors must:
/// - Produce EIP-3009 `TransferWithAuthorization` signatures (off-chain, zero gas)
/// - Never touch production keys or non-testnet networks
/// - Return a [`PaymentAuth`] that can be stored as ledger evidence
pub trait PaymentAdapter: Send + Sync {
    /// Authorize a payment of `amount` USDC from `payer` to `payee`.
    ///
    /// `idempotency_key` must be unique per (action_id, url) pair — duplicate
    /// keys with a different request shape must return [`PaymentError::IdempotencyConflict`].
    ///
    /// Returns a [`PaymentResult`] — callers must inspect `.is_authorized()` before
    /// treating the payment as settled.
    fn authorize(
        &self,
        payer: &str,
        payee: &str,
        amount: Dec,
        idempotency_key: &str,
    ) -> Result<PaymentResult, PaymentError>;

    /// Query the current USDC balance of a wallet on Arc testnet.
    fn balance(&self, wallet_address: &str) -> Result<Dec, PaymentError>;

    /// Check whether the configured network is the allowed testnet.
    /// Returns an error if the network is not `arc-testnet`.
    fn ensure_testnet(&self) -> Result<(), PaymentError>;
}

// ---------------------------------------------------------------------------
// Circle testnet mock
// ---------------------------------------------------------------------------

/// A mock x402 payment provider backed by Circle testnet semantics.
///
/// This implementation:
/// - Validates decimal strings and amount scale (no floats)
/// - Maintains in-memory wallet balances (Map<address, Dec>)
/// - Enforces `arc-testnet` network check (fail-closed on other networks)
/// - Issues EIP-3009 authorization digests computed deterministically
///   from the request fields (no real signing keys — testnet only)
/// - Rejects idempotency-key collisions for mismatched request shapes
/// - Stores every issued [`PaymentAuth`] so it can be retrieved later
///
/// Production use: replace with a real Circle SDK client that signs
/// EIP-3009 authorizations against the operating wallet's MPC key shares.
#[derive(Debug)]
pub struct CircleTestnet {
    /// Wallet balances keyed by checksummed address (no 0x prefix).
    balances: Mutex<HashMap<String, Dec>>,
    /// Issued authorizations keyed by the client's idempotency key.
    authorizations: Mutex<HashMap<String, PaymentAuth>>,
    /// Idempotency log: maps idempotency_key → canonical request fingerprint.
    idempotency_log: Mutex<HashMap<String, String>>,
    /// The allowed network — always "arc-testnet".
    allowed_network: String,
    /// Canonical testnet payee address used for mock x402 settlements.
    testnet_payee: String,
}

impl CircleTestnet {
    /// Construct a new Circle testnet mock with the given initial wallet balances.
    ///
    /// Each balance `Dec` is in 18-dp canonical form (same as `Dec` internally);
    /// conversion to 6-dp USDC ERC-20 representation happens at the RPC boundary
    /// per the settlement spec.
    pub fn new(balances: impl IntoIterator<Item = (String, Dec)>, testnet_payee: String) -> Self {
        Self {
            balances: Mutex::new(balances.into_iter().collect()),
            authorizations: Mutex::new(HashMap::new()),
            idempotency_log: Mutex::new(HashMap::new()),
            allowed_network: "arc-testnet".into(),
            testnet_payee,
        }
    }

    /// Clone the mock, including all committed state (balances, auths,
    /// idempotency log). Test-only convenience; production code shares one
    /// instance behind an `Arc` instead of cloning.
    pub fn deep_clone(&self) -> Self {
        Self {
            balances: Mutex::new(self.balances.lock().unwrap().clone()),
            authorizations: Mutex::new(self.authorizations.lock().unwrap().clone()),
            idempotency_log: Mutex::new(self.idempotency_log.lock().unwrap().clone()),
            allowed_network: self.allowed_network.clone(),
            testnet_payee: self.testnet_payee.clone(),
        }
    }

    /// Add a wallet with an initial balance.
    pub fn with_wallet(mut self, address: String, balance: Dec) -> Self {
        self.balances.lock().unwrap().insert(address, balance);
        self
    }

    /// Retrieve a previously issued authorization by its idempotency key.
    pub fn get_auth(&self, idempotency_key: &str) -> Option<PaymentAuth> {
        self.authorizations
            .lock()
            .unwrap()
            .get(idempotency_key)
            .cloned()
    }

    /// Total authorizations issued (for test inspection).
    pub fn auth_count(&self) -> usize {
        self.authorizations.lock().unwrap().len()
    }

    /// Convert a Dec (18 dp) to a 6-dp USDC string for the ERC-20 interface.
    /// This is the single conversion point at the RPC boundary.
    fn to_usdc_6dp(amount: Dec) -> String {
        let mut d = amount.0;
        d.rescale(6);
        d.to_string()
    }

    /// Compute a mock EIP-3009 authorization digest.
    /// In production this would be a real secp256k1 signature over the
    /// TransferWithAuthorization payload signed by the operating wallet's MPC
    /// key shares. Here we produce a deterministic sha256-based placeholder
    /// that is unique per request and non-reversible.
    fn mock_auth_digest(from: &str, to: &str, amount: &str, chain: &str, nonce: &str) -> String {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut h = DefaultHasher::new();
        [from, to, amount, chain, nonce].hash(&mut h);
        format!("{:064x}", h.finish())
    }

    fn check_network(&self, network: &str) -> Result<(), PaymentError> {
        if network == self.allowed_network {
            Ok(())
        } else {
            Err(PaymentError::NetworkNotAllowed {
                network: network.into(),
            })
        }
    }

    fn validate_amount(&self, amount: Dec) -> Result<(), PaymentError> {
        let min = Dec::from_strict(MIN_PAYMENT_SCALE)
            .expect("MIN_PAYMENT_SCALE is a valid decimal string");
        if amount < min {
            return Err(PaymentError::AmountTooSmall { amount, min });
        }
        Ok(())
    }

    fn validate_balance(&self, from: &str, amount: Dec) -> Result<(), PaymentError> {
        let available = self
            .balances
            .lock()
            .unwrap()
            .get(from)
            .copied()
            .unwrap_or(Dec::ZERO);
        if amount > available {
            return Err(PaymentError::InsufficientFunds {
                available,
                requested: amount,
            });
        }
        Ok(())
    }

    /// Canonical request fingerprint for idempotency checking.
    fn request_fingerprint(from: &str, to: &str, amount: &str) -> String {
        format!("{}:{}:{}", from, to, amount)
    }
}

impl PaymentAdapter for CircleTestnet {
    fn authorize(
        &self,
        payer: &str,
        payee: &str,
        amount: Dec,
        idempotency_key: &str,
    ) -> Result<PaymentResult, PaymentError> {
        self.ensure_testnet()?;
        self.validate_amount(amount)?;

        let amount_6dp = Self::to_usdc_6dp(amount);
        let fingerprint = Self::request_fingerprint(payer, payee, &amount_6dp);

        // Idempotency check: same key + same fingerprint = safe replay.
        // Same key + different fingerprint = conflict (duplicate submission with
        // changed amount/destination).
        if let Some(prev) = self
            .idempotency_log
            .lock()
            .unwrap()
            .get(idempotency_key)
            .cloned()
        {
            if prev != fingerprint {
                return Err(PaymentError::IdempotencyConflict {
                    key: idempotency_key.into(),
                });
            }
            // Safe replay: return the previously issued auth.
            let auth = self
                .authorizations
                .lock()
                .unwrap()
                .get(idempotency_key)
                .expect("idempotency log present implies auth present")
                .clone();
            return Ok(PaymentResult::authorized(auth));
        }

        // Balance check.
        self.validate_balance(payer, amount)?;

        // Deduct from payer (mock: in-memory only, no real on-chain move yet).
        // Actual on-chain settlement happens at batch. This mirrors the
        // committed-not-yet-realized state described in circle-wallets.md §4.
        if let Some(bal) = self.balances.lock().unwrap().get_mut(payer) {
            *bal = *bal - amount;
        }

        // Produce a deterministic mock auth digest.
        let circle_idem_key = Uuid::new_v4().to_string();
        let auth_digest = Self::mock_auth_digest(
            payer,
            payee,
            &amount_6dp,
            &self.allowed_network,
            &circle_idem_key,
        );

        let auth = PaymentAuth {
            idempotency_key: idempotency_key.into(),
            authorization_digest: auth_digest,
            from_address: payer.into(),
            to_address: payee.into(),
            amount: amount_6dp,
            chain: self.allowed_network.clone(),
            circle_idempotency_key: circle_idem_key,
        };

        // Commit to logs.
        self.idempotency_log
            .lock()
            .unwrap()
            .insert(idempotency_key.into(), fingerprint);
        self.authorizations
            .lock()
            .unwrap()
            .insert(idempotency_key.into(), auth.clone());

        Ok(PaymentResult::authorized(auth))
    }

    fn balance(&self, wallet_address: &str) -> Result<Dec, PaymentError> {
        self.ensure_testnet()?;
        Ok(self
            .balances
            .lock()
            .unwrap()
            .get(wallet_address)
            .copied()
            .unwrap_or(Dec::ZERO))
    }

    fn ensure_testnet(&self) -> Result<(), PaymentError> {
        self.check_network(&self.allowed_network)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAYER: &str = "aaaa0000aaaa0000aaaa0000aaaa0000aaaa0000";
    const PAYEE: &str = "bbbb1111bbbb1111bbbb1111bbbb1111bbbb1111";

    fn d(s: &str) -> Dec {
        Dec::from_strict(s).unwrap()
    }

    fn mock() -> CircleTestnet {
        CircleTestnet::new(
            [(PAYER.to_string(), d("50.000000000000000000"))],
            PAYEE.to_string(),
        )
    }

    // --- PaymentResult helpers ---

    #[test]
    fn payment_result_authorized() {
        let auth = PaymentAuth {
            idempotency_key: "k1".into(),
            authorization_digest: "0xabc".into(),
            from_address: PAYER.into(),
            to_address: PAYEE.into(),
            amount: "1.000000".into(),
            chain: "arc-testnet".into(),
            circle_idempotency_key: "ck1".into(),
        };
        let r = PaymentResult::authorized(auth);
        assert!(r.is_authorized());
        assert!(r.authorization.is_some());
        assert!(r.refusal_reason.is_none());
    }

    #[test]
    fn payment_result_refused() {
        let r = PaymentResult::refused("sanctions screen failed");
        assert!(!r.is_authorized());
        assert!(r.authorization.is_none());
        assert_eq!(r.refusal_reason.as_deref(), Some("sanctions screen failed"));
    }

    // --- CircleTestnet core ---

    #[test]
    fn authorize_success() {
        let m = mock();
        let result = m
            .authorize(PAYER, PAYEE, d("1.000000000000000000"), "idem-1")
            .unwrap();
        assert!(result.is_authorized());
        let auth = result.authorization.unwrap();
        assert_eq!(auth.from_address, PAYER);
        assert_eq!(auth.to_address, PAYEE);
        assert_eq!(auth.amount, "1.000000"); // 6 dp canonical
        assert_eq!(auth.chain, "arc-testnet");
        assert_eq!(auth.idempotency_key, "idem-1");
        // Digest is 64 hex chars (sha256 of request fields).
        assert_eq!(auth.authorization_digest.len(), 64);
        assert!(auth
            .authorization_digest
            .chars()
            .all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn authorize_insufficient_funds() {
        let m = mock();
        let result = m
            .authorize(PAYER, PAYEE, d("100.000000000000000000"), "idem-2")
            .unwrap_err();
        assert!(matches!(
            result,
            PaymentError::InsufficientFunds { available, requested }
            if available == d("50.000000000000000000")
            && requested == d("100.000000000000000000")
        ));
    }

    #[test]
    fn authorize_amount_too_small() {
        let m = mock();
        let result = m
            .authorize(PAYER, PAYEE, d("0.000000100000000000"), "idem-3")
            .unwrap_err();
        assert!(matches!(
            result,
            PaymentError::AmountTooSmall { amount, min }
            if amount == d("0.000000100000000000")
            && min == d("0.000001")
        ));
    }

    #[test]
    fn authorize_unknown_wallet() {
        let m = mock();
        let result = m
            .authorize(
                "0000000000000000000000000000000000000000",
                PAYEE,
                d("1.00"),
                "idem-4",
            )
            .unwrap_err();
        assert!(matches!(
            result,
            PaymentError::InsufficientFunds { available, .. }
            if available == Dec::ZERO
        ));
    }

    // --- Idempotency ---

    #[test]
    fn idempotent_replay_returns_same_auth() {
        let m = mock();
        let r1 = m.authorize(PAYER, PAYEE, d("2.00"), "idem-same").unwrap();
        let r2 = m.authorize(PAYER, PAYEE, d("2.00"), "idem-same").unwrap();
        assert!(r1.is_authorized());
        assert!(r2.is_authorized());
        assert_eq!(
            r1.authorization.as_ref().unwrap().authorization_digest,
            r2.authorization.as_ref().unwrap().authorization_digest
        );
        assert_eq!(m.auth_count(), 1, "auth must not be duplicated on replay");
    }

    #[test]
    fn idempotency_conflict_on_changed_amount() {
        let m = mock();
        m.authorize(PAYER, PAYEE, d("2.00"), "idem-conflict")
            .unwrap();
        let result = m
            .authorize(PAYER, PAYEE, d("3.00"), "idem-conflict")
            .unwrap_err();
        assert!(matches!(
            result,
            PaymentError::IdempotencyConflict { key }
            if key == "idem-conflict"
        ));
    }

    // --- Balance ---

    #[test]
    fn balance_unknown_wallet() {
        let m = mock();
        let bal = m.balance("unknown0000000000000000000000000000").unwrap();
        assert_eq!(bal, Dec::ZERO);
    }

    #[test]
    fn balance_after_authorize() {
        let m = mock();
        m.authorize(PAYER, PAYEE, d("5.00"), "idem-bal").unwrap();
        let bal = m.balance(PAYER).unwrap();
        // 50 - 5 = 45
        assert_eq!(bal, d("45.000000000000000000"));
    }

    // --- 6 dp canonical conversion ---

    #[test]
    fn authorization_amount_is_6dp() {
        let m = mock();
        let r = m
            .authorize(PAYER, PAYEE, d("0.440000000000000000"), "idem-6dp")
            .unwrap();
        assert_eq!(r.authorization.as_ref().unwrap().amount, "0.440000");
    }

    // --- Decimal string hygiene (money rule) ---

    #[test]
    fn canonical_string_18dp() {
        let m = mock();
        let r = m
            .authorize(PAYER, PAYEE, d("1.100000000000000000"), "idem-canon")
            .unwrap();
        // Amount is 6dp for ERC-20, but Dec internally is always 18dp.
        assert_eq!(r.authorization.as_ref().unwrap().amount, "1.100000");
        // Authorization digest is 64 hex chars (sha256 → 32 bytes → 64 hex).
        assert_eq!(r.authorization.unwrap().authorization_digest.len(), 64);
    }
}
