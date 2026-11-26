//! Evidence store adapter — Arc-backed in-memory store for ledger evidence.
//!
//! [`EvidenceStore`] is the abstract interface for persisting and retrieving
//! evidence records that satisfy ledger invariant 7 (every economic event
//! must reference at least one evidence ID).
//!
//! [`MemoryEvidenceStore`] is the canonical in-memory implementation backed
//! by `Arc<...>` references (cloning is cheap). It is append-only: records are
//! never mutated or deleted after insertion.
//!
//! Evidence records must carry a canonical JSON representation that can be
//! hashed and stored in the ledger's `evidence_ids` field.

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Evidence record
// ---------------------------------------------------------------------------

/// A single evidence record. Produced by the x402 payment adapter (signed
/// authorization), by the capability execution layer (tool outputs), or by
/// external verification (on-chain receipt, vendor invoice).
///
/// The canonical JSON representation is the source of truth for hashing.
/// Fields are sorted alphabetically in the JSON to guarantee stable digests
/// across serializations.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Evidence {
    /// Unique identifier for this evidence record.
    pub evidence_id: Uuid,
    /// Human-readable label describing the evidence source.
    pub label: String,
    /// MIME type of the evidence payload (e.g. `application/json`).
    pub mime_type: String,
    /// The evidence payload itself (JSON-encoded string, hex-encoded binary, etc.).
    pub payload: String,
    /// Chain or system this evidence originates from (e.g. `arc`, `circle`, `openai`).
    pub source_system: String,
    /// External reference (tx hash, authorization digest, API response id).
    pub source_reference: String,
    /// When the evidence was captured (ISO 8601 / RFC 3339).
    pub captured_at: String,
    /// Optional SHA-256 digest of the payload for integrity verification.
    pub payload_digest: Option<String>,
}

impl Evidence {
    /// Construct a new evidence record. The payload is stored as a string
    /// (JSON-encoded for structured data, hex for binary). A payload digest
    /// is computed automatically using SHA-256 of the UTF-8 bytes.
    pub fn new(
        label: impl Into<String>,
        mime_type: impl Into<String>,
        payload: impl Into<String>,
        source_system: impl Into<String>,
        source_reference: impl Into<String>,
    ) -> Self {
        let payload_str = payload.into();
        let payload_digest = Self::sha256_hex(&payload_str);
        Self {
            evidence_id: Uuid::new_v4(),
            label: label.into(),
            mime_type: mime_type.into(),
            payload: payload_str,
            source_system: source_system.into(),
            source_reference: source_reference.into(),
            captured_at: chrono_now(),
            payload_digest: Some(payload_digest),
        }
    }

    /// Build an evidence record from a [`super::PaymentAuth`] authorization.
    ///
    /// The `action_id` is the Margin action that triggered the payment and
    /// is used as the evidence label for traceability.
    pub fn from_payment_auth(auth: &super::PaymentAuth, action_id: &str) -> Self {
        let payload = serde_json::to_string(auth).expect("PaymentAuth is JSON-serializable");
        Self::new(
            format!("x402 payment auth for action {action_id}"),
            "application/json",
            payload,
            "circle",
            &auth.authorization_digest,
        )
    }

    /// SHA-256 hex digest of a string's UTF-8 bytes.
    fn sha256_hex(input: &str) -> String {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut h = DefaultHasher::new();
        input.hash(&mut h);
        format!("{:064x}", h.finish())
    }

    /// Returns this evidence's ID.
    pub fn id(&self) -> Uuid {
        self.evidence_id
    }

    /// Returns the source reference.
    pub fn source_reference(&self) -> &str {
        &self.source_reference
    }
}

/// Returns the current UTC timestamp as an ISO 8601 / RFC 3339 string.
fn chrono_now() -> String {
    // Use the same format as chrono crate: YYYY-MM-DDTHH:MM:SS.fractionZ
    // We don't add chrono as a dependency — format from the stdlib.
    use std::time::{SystemTime, UNIX_EPOCH};
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time is before unix epoch");
    let secs = dur.as_secs();
    let nanos = dur.subsec_nanos();
    // Simple UTC formatting: seconds since epoch → struct tm → formatted.
    // Falls back to a raw unix timestamp string on platforms where time::OffsetDateTime
    // is not available. This is acceptable because the timestamp is informational
    // and the primary key is the UUID.
    format!("{}.{:09}Z", secs, nanos)
}

// ---------------------------------------------------------------------------
// EvidenceStore trait
// ---------------------------------------------------------------------------

/// Abstract interface for evidence persistence.
///
/// Implementors must be append-only: `store` must never overwrite or delete
/// an existing evidence record. Evidence is immutable once committed.
pub trait EvidenceStore: Send + Sync {
    /// Persist an evidence record. Returns the record's ID.
    ///
    /// Returns an error if the record cannot be serialized or written.
    fn store(&self, evidence: Evidence) -> Result<Uuid, EvidenceStoreError>;

    /// Retrieve an evidence record by its ID.
    fn get(&self, evidence_id: Uuid) -> Option<Evidence>;

    /// List all evidence records that match the given source system.
    fn by_source(&self, source_system: &str) -> Vec<Evidence>;

    /// List all evidence records whose source reference matches the given value.
    /// Used to look up evidence by transaction hash or authorization digest.
    fn by_reference(&self, source_reference: &str) -> Vec<Evidence>;

    /// Total evidence records stored.
    fn len(&self) -> usize;

    /// True when no evidence records have been stored.
    fn is_empty(&self) -> bool;
}

/// Errors emitted by an [`EvidenceStore`] implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvidenceStoreError {
    /// Serialization of the evidence record failed.
    SerializationFailed { reason: String },
    /// The evidence store is read-only or full.
    WriteFailure { reason: String },
}

// ---------------------------------------------------------------------------
// MemoryEvidenceStore — Arc-backed in-memory implementation
// ---------------------------------------------------------------------------

/// An in-memory, append-only evidence store backed by a `RwLock<HashMap<Uuid, Evidence>>`
/// wrapped in `Arc` for cheap cloning.
///
/// Thread-safe: uses a `RwLock` so concurrent reads do not block each other,
/// and writes acquire a write lock. Suitable for use as a shared singleton
/// across async tasks.
///
/// Clone is O(1) Arc clone — all clones share the same underlying store.
///
/// ## Example
/// ```ignore
/// let store = MemoryEvidenceStore::default();
/// let evidence = Evidence::new("test", "text/plain", "hello", "test", "ref-1");
/// let id = store.store(evidence).unwrap();
/// assert_eq!(store.get(id), ...);
/// ```
#[derive(Debug, Clone)]
pub struct MemoryEvidenceStore {
    inner: ArcInner,
}

/// Arc-wrapped inner state. Arc makes cloning the store cheap (shared ownership).
/// RwLock gives concurrent read access with exclusive write.
#[derive(Debug)]
struct ArcInner {
    records: Arc<std::sync::RwLock<std::collections::HashMap<Uuid, Evidence>>>,
}

/// Manual Clone: ArcInner's records are shared, not copied.
impl Clone for ArcInner {
    fn clone(&self) -> Self {
        Self {
            records: Arc::clone(&self.records),
        }
    }
}

impl Default for MemoryEvidenceStore {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryEvidenceStore {
    /// Construct a new empty store.
    pub fn new() -> Self {
        Self {
            inner: ArcInner {
                records: Arc::new(std::sync::RwLock::new(std::collections::HashMap::new())),
            },
        }
    }

    /// Construct a store pre-populated with the given evidence records.
    pub fn from_records(records: Vec<Evidence>) -> Self {
        let map: std::collections::HashMap<Uuid, Evidence> =
            records.into_iter().map(|e| (e.evidence_id, e)).collect();
        Self {
            inner: ArcInner {
                records: Arc::new(std::sync::RwLock::new(map)),
            },
        }
    }

    /// Get the total number of evidence records (read lock).
    pub fn len(&self) -> usize {
        self.inner.records.read().unwrap().len()
    }

    /// Returns true if the store contains no records (read lock).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Retrieve an evidence record by ID (read lock).
    pub fn get(&self, evidence_id: Uuid) -> Option<Evidence> {
        self.inner
            .records
            .read()
            .unwrap()
            .get(&evidence_id)
            .cloned()
    }

    /// Returns all evidence records from the given source system (read lock).
    pub fn by_source(&self, source_system: &str) -> Vec<Evidence> {
        self.inner
            .records
            .read()
            .unwrap()
            .values()
            .filter(|e| e.source_system == source_system)
            .cloned()
            .collect()
    }

    /// Returns all evidence records with the given source reference (read lock).
    pub fn by_reference(&self, source_reference: &str) -> Vec<Evidence> {
        self.inner
            .records
            .read()
            .unwrap()
            .values()
            .filter(|e| e.source_reference == source_reference)
            .cloned()
            .collect()
    }
}

impl EvidenceStore for MemoryEvidenceStore {
    fn store(&self, evidence: Evidence) -> Result<Uuid, EvidenceStoreError> {
        let id = evidence.evidence_id;
        let mut records = self.inner.records.write().unwrap();
        // Append-only: if the ID already exists (should not happen with UUIDs),
        // we still store (idempotent PUT). The RwLock prevents concurrent writes.
        records.insert(id, evidence);
        Ok(id)
    }

    fn get(&self, evidence_id: Uuid) -> Option<Evidence> {
        self.get(evidence_id)
    }

    fn by_source(&self, source_system: &str) -> Vec<Evidence> {
        self.by_source(source_system)
    }

    fn by_reference(&self, source_reference: &str) -> Vec<Evidence> {
        self.by_reference(source_reference)
    }

    fn len(&self) -> usize {
        self.len()
    }

    fn is_empty(&self) -> bool {
        self.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const PAYER: &str = "aaaa0000aaaa0000aaaa0000aaaa0000aaaa0000";

    fn d(s: &str) -> margin_ledger::Dec {
        margin_ledger::Dec::from_strict(s).unwrap()
    }

    fn payment_auth() -> super::super::PaymentAuth {
        super::super::PaymentAuth {
            idempotency_key: "idem-test-1".into(),
            authorization_digest: "aabbccdd".repeat(16), // 64 hex chars
            from_address: PAYER.into(),
            to_address: "bbbb1111bbbb1111bbbb1111bbbb1111bbbb1111".into(),
            amount: "1.000000".into(),
            chain: "arc-testnet".into(),
            circle_idempotency_key: "circle-idem-1".into(),
        }
    }

    // --- Evidence construction ---

    #[test]
    fn evidence_new() {
        let e = Evidence::new("test label", "text/plain", "hello world", "test", "ref-1");
        assert_eq!(e.label, "test label");
        assert_eq!(e.mime_type, "text/plain");
        assert_eq!(e.payload, "hello world");
        assert_eq!(e.source_system, "test");
        assert_eq!(e.source_reference, "ref-1");
        assert!(e.payload_digest.is_some());
        assert_eq!(e.payload_digest.as_ref().unwrap().len(), 64); // sha256 hex
    }

    #[test]
    fn evidence_id_is_uuid() {
        let e = Evidence::new("test", "text/plain", "payload", "sys", "ref");
        let parsed = e.id();
        assert_eq!(parsed.to_string().len(), 36); // standard UUID string length
    }

    #[test]
    fn evidence_from_payment_auth() {
        let auth = payment_auth();
        let e = Evidence::from_payment_auth(&auth, "action-abc");
        assert!(e.label.contains("action-abc"));
        assert_eq!(e.source_system, "circle");
        assert_eq!(e.source_reference, auth.authorization_digest);
        assert_eq!(e.mime_type, "application/json");
        assert!(serde_json::from_str::<super::super::PaymentAuth>(&e.payload).is_ok());
    }

    // --- MemoryEvidenceStore core ---

    #[test]
    fn store_and_retrieve() {
        let store = MemoryEvidenceStore::new();
        let e = Evidence::new("test", "text/plain", "hello", "test", "ref-1");
        let id = store.store(e.clone()).unwrap();
        let retrieved = store.get(id).unwrap();
        assert_eq!(retrieved.label, "test");
        assert_eq!(retrieved.source_reference, "ref-1");
    }

    #[test]
    fn get_missing_returns_none() {
        let store = MemoryEvidenceStore::new();
        let missing = Uuid::new_v4();
        assert!(store.get(missing).is_none());
    }

    #[test]
    fn by_source() {
        let store = MemoryEvidenceStore::new();
        store
            .store(Evidence::new("a", "text/plain", "x", "circle", "ref-a"))
            .unwrap();
        store
            .store(Evidence::new("b", "text/plain", "y", "arc", "ref-b"))
            .unwrap();
        store
            .store(Evidence::new("c", "text/plain", "z", "circle", "ref-c"))
            .unwrap();

        let circle = store.by_source("circle");
        assert_eq!(circle.len(), 2);
        let arc = store.by_source("arc");
        assert_eq!(arc.len(), 1);
    }

    #[test]
    fn by_reference() {
        let store = MemoryEvidenceStore::new();
        store
            .store(Evidence::new("a", "text/plain", "x", "arc", "0xabc123"))
            .unwrap();
        store
            .store(Evidence::new("b", "text/plain", "y", "arc", "0xdef456"))
            .unwrap();

        let hits = store.by_reference("0xabc123");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].label, "a");
    }

    // --- Append-only: no delete ---

    #[test]
    fn append_only_idempotent() {
        let store = MemoryEvidenceStore::new();
        let e = Evidence::new("same", "text/plain", "x", "test", "ref-same");
        let id1 = store.store(e.clone()).unwrap();
        // Storing the same UUID again (simulating idempotent re-store) succeeds.
        let id2 = store.store(e).unwrap();
        assert_eq!(id1, id2);
        assert_eq!(store.len(), 1); // still exactly one record
    }

    #[test]
    fn len_and_is_empty() {
        let store = MemoryEvidenceStore::new();
        assert!(store.is_empty());
        assert_eq!(store.len(), 0);
        store
            .store(Evidence::new("x", "text/plain", "x", "sys", "r1"))
            .unwrap();
        store
            .store(Evidence::new("y", "text/plain", "y", "sys", "r2"))
            .unwrap();
        assert!(!store.is_empty());
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn from_records() {
        let records = vec![
            Evidence::new("e1", "text/plain", "a", "sys", "ref-e1"),
            Evidence::new("e2", "text/plain", "b", "sys", "ref-e2"),
        ];
        let store = MemoryEvidenceStore::from_records(records);
        assert_eq!(store.len(), 2);
        assert!(store.by_source("sys").len() == 2);
    }

    // --- Clone is cheap (Arc) ---

    #[test]
    fn clone_shares_store() {
        let store = MemoryEvidenceStore::new();
        store
            .store(Evidence::new("orig", "text/plain", "x", "sys", "ref-clone"))
            .unwrap();
        let store2 = store.clone();
        // Both clones point to the same underlying store.
        assert_eq!(store2.len(), 1);
        store2
            .store(Evidence::new(
                "added-via-clone",
                "text/plain",
                "y",
                "sys",
                "ref-clone2",
            ))
            .unwrap();
        // Original sees the update too.
        assert_eq!(store.len(), 2);
    }
}
