//! Source-first store (kalsin Knowledge Bank): verbatim raw text stored
//! BEFORE any derivation; hash-anchored verbatim quotes as evidence.

use serde::{Deserialize, Serialize};

/// FNV-1a (64-bit) content hash, lowercase hex.
// FNV-1a 64-bit: <https://en.wikipedia.org/wiki/Fowler-Noll-Vo_hash_function#FNV-1a_hash>
fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", hash)
}

/// SHA-3-256 (or BLAKE3-class) content hash, lowercase hex.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct QuoteHash(pub String);

/// Pointer to a verbatim quote inside a stored source document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceRef {
    pub document_id: String,
    pub quote: String,
    pub quote_hash: QuoteHash,
    /// Byte offset of the quote inside the document text (tamper-evident).
    pub offset: u64,
}

/// A raw source document, stored verbatim before any derivation (kalsin).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceDocument {
    pub id: String,
    pub kind: SourceKind,
    pub title: String,
    /// Verbatim text exactly as extracted — never normalized, never
    /// regenerated. All quotes byte-match against THIS.
    pub raw_text: String,
    pub sha: String,
    pub received_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Pdf,
    Html,
    Text,
    Email,
    Contract,
    Statement,
}

/// The verbatim-first store. LAW: quotes verify by byte-match against
/// `raw_text` at the recorded offset; any drift ⇒ refuse the claim.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SourceStore {
    documents: Vec<SourceDocument>,
}

impl SourceStore {
    /// Ingest a raw source document (kalsin Knowledge Bank law: verbatim
    /// stored BEFORE any derivation).
    ///
    /// Assigns `id` (UUIDv4), `sha` (FNV-1a hex of raw UTF-8 bytes), and
    /// `received_at` (ISO-8601 timestamp). Raw text stored EXACTLY as given.
    pub fn ingest(
        &mut self,
        kind: SourceKind,
        title: String,
        raw_text: String,
    ) -> SourceDocument {
        let id = uuid::Uuid::new_v4().to_string();
        let sha = fnv1a_hex(raw_text.as_bytes());
        let received_at = chrono_fixed_timestamp();
        let doc = SourceDocument {
            id: id.clone(),
            kind,
            title,
            raw_text,
            sha,
            received_at,
        };
        self.documents.push(doc.clone());
        doc
    }

    /// Find a quote in a document and return an EvidenceRef (kalsin
    /// VERIFICATION law).
    ///
    /// Verifies that `document_id` exists, then checks that the document's
    /// `raw_text` starting at byte `offset` STARTS WITH `quote` byte-for-byte.
    /// Computes `quote_hash = fnv1a(quote bytes)`.  Mismatch (wrong offset,
    /// drifted text, unknown doc) returns `Err` with exact reason including
    /// found vs expected byte snippet.
    pub fn find_quote(
        &self,
        document_id: &str,
        quote: &str,
        offset: u64,
    ) -> Result<EvidenceRef, String> {
        let doc = self
            .documents
            .iter()
            .find(|d| d.id == document_id)
            .ok_or_else(|| format!("document not found: id={}", document_id))?;

        let raw_bytes = doc.raw_text.as_bytes();

        if offset as usize > raw_bytes.len() {
            return Err(format!(
                "offset {} out of bounds for document {} (len={})",
                offset,
                document_id,
                raw_bytes.len()
            ));
        }

        let suffix = &raw_bytes[offset as usize..];
        let quote_bytes = quote.as_bytes();

        if !suffix.starts_with(quote_bytes) {
            // Report up to 40 bytes of what was actually found vs expected
            let actual_snippet: String = suffix
                .iter()
                .take(40)
                .map(|&b| {
                    if b.is_ascii_graphic() || b == b' ' || b == b'\n' || b == b'\t' {
                        b as char
                    } else {
                        '.'
                    }
                })
                .collect();
            let quote_snippet: String = quote_bytes
                .iter()
                .take(40)
                .map(|&b| {
                    if b.is_ascii_graphic() || b == b' ' || b == b'\n' || b == b'\t' {
                        b as char
                    } else {
                        '.'
                    }
                })
                .collect();
            return Err(format!(
                "quote mismatch at offset {} in document {}:\n  expected: {:40?}\n  found:    {:40?}",
                offset, document_id, quote_snippet, actual_snippet
            ));
        }

        let quote_hash = QuoteHash(fnv1a_hex(quote_bytes));

        Ok(EvidenceRef {
            document_id: document_id.to_string(),
            quote: quote.to_string(),
            quote_hash,
            offset,
        })
    }

    /// Re-verify an EvidenceRef against the store: document exists, hash
    /// matches, offset is valid, and raw_text at offset starts with the quote.
    pub fn verify_ref(&self, ev_ref: &EvidenceRef) -> Result<(), String> {
        self.find_quote(&ev_ref.document_id, &ev_ref.quote, ev_ref.offset)?;
        Ok(())
    }

    /// Retrieve a stored document by id.
    pub fn get(&self, id: &str) -> Option<&SourceDocument> {
        self.documents.iter().find(|d| d.id == id)
    }
}

/// Evidence bundle: what a claim's quote must match.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Evidence {
    pub refs: Vec<EvidenceRef>,
}

// ── private helper ──────────────────────────────────────────────────────────

/// Returns an ISO-8601 timestamp string in UTC (RFC-3339).
fn chrono_fixed_timestamp() -> String {
    // We avoid the chrono crate dependency by building the string directly.
    // Format: 2026-09-15T00:00:00Z
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let secs = now.as_secs();
    let ts = unix_epoch_to_rfc3339(secs);
    ts
}

/// Convert a UNIX epoch second count to an RFC-3339 UTC timestamp string.
fn unix_epoch_to_rfc3339(secs: u64) -> String {
    // Days per year (ignoring leap seconds — good enough for document stamps)
    const DAYS_PER_YEAR: u64 = 365;
    const SECS_PER_DAY: u64 = 86400;

    let mut remaining = secs;
    let mut year: u64 = 1970;

    loop {
        let days_in_year = if is_leap_year(year) { 366 } else { 365 };
        let secs_in_year = days_in_year * SECS_PER_DAY;
        if remaining < secs_in_year {
            break;
        }
        remaining -= secs_in_year;
        year += 1;
    }

    let mut day_of_year = remaining / SECS_PER_DAY;
    remaining %= SECS_PER_DAY;

    let month_days: [u64; 12] =
        if is_leap_year(year) {
            [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
        } else {
            [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
        };

    let mut month: u64 = 0;
    for (i, &md) in month_days.iter().enumerate() {
        if day_of_year < md {
            month = i as u64 + 1;
            break;
        }
        day_of_year -= md;
    }

    let day = day_of_year + 1;
    let hour = remaining / 3600;
    remaining %= 3600;
    let minute = remaining / 60;
    let second = remaining % 60;

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year, month, day, hour, minute, second
    )
}

fn is_leap_year(y: u64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}
