//! The note record shape (`design/documents-design.md` §6.1) and the one content
//! hash.
//!
//! Fields serialise exactly as the design spells them; a record is immutable on
//! disk. `author` is `operator` or `agent:<session-id>`; `session` and
//! `created_wall` are required, and an agent record also requires `receipt_id`
//! (§6.3). A record missing provenance is still *readable* (it is evidence that
//! something was written) but [`NoteRecord::has_provenance`] is false and the
//! renderers refuse it, so it never draws as if it had provenance (D5).

use serde::{Deserialize, Serialize};

/// The on-disk record schema version. Additive fields reset nothing; a record
/// with a version this build does not know is surfaced, never silently read.
pub const NOTES_SCHEMA_VERSION: u32 = 1;

/// The one content hash: lowercase hex SHA-256 over the raw bytes.
///
/// Delegates to the store's verified instrument [`crate::store::sha256_hex`] so
/// the note anchor and the W02 edit anchor cannot drift in encoding. The W31
/// controls compare this function with `telos_agent::tools::hash::content_hash`
/// on shared vectors (D10).
pub fn content_hash(bytes: &[u8]) -> String {
    crate::store::sha256_hex(bytes)
}

/// True when `s` is a well-formed [`content_hash`] (64 lowercase hex chars).
pub fn is_content_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Who wrote a note. `agent:<session-id>` is one token on the wire so a reader
/// can tell authorship without a second field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Author {
    Operator,
    Agent { session: String },
}

impl Author {
    /// The wire spelling: `operator` or `agent:<session>`.
    pub fn as_wire(&self) -> String {
        match self {
            Author::Operator => "operator".to_string(),
            Author::Agent { session } => format!("agent:{session}"),
        }
    }

    /// Parse the wire spelling. Anything else is not an author.
    pub fn parse(s: &str) -> Option<Self> {
        if s == "operator" {
            return Some(Author::Operator);
        }
        s.strip_prefix("agent:")
            .filter(|session| !session.is_empty())
            .map(|session| Author::Agent {
                session: session.to_string(),
            })
    }

    /// Whether this is an agent author (`agent:<session>`).
    pub fn is_agent(&self) -> bool {
        matches!(self, Author::Agent { .. })
    }
}

impl Serialize for Author {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.as_wire())
    }
}

impl<'de> Deserialize<'de> for Author {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Author::parse(&s).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "author must be `operator` or `agent:<session>`, got {s:?}"
            ))
        })
    }
}

/// A wall-clock stamp with its clock named. The wall clock is display-only and
/// never feeds a duration (`docs/DIAGNOSTICS.md` §1): it is labelled so a reader
/// can say which clock produced it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabeledWall {
    /// Wall clock milliseconds since the Unix epoch.
    pub wall_unix_ms: i64,
    /// The clock the value came from (e.g. `wall_unix_ms`); never empty.
    pub label: String,
}

impl LabeledWall {
    /// A stamp from the system wall clock, labelled `wall_unix_ms`.
    pub fn from_system(wall_unix_ms: i64) -> Self {
        Self {
            wall_unix_ms,
            label: "wall_unix_ms".to_string(),
        }
    }

    /// A stamp read from a record with its label preserved.
    pub fn labelled(wall_unix_ms: i64, label: impl Into<String>) -> Self {
        Self {
            wall_unix_ms,
            label: label.into(),
        }
    }
}

/// What a record is (`design/documents-design.md` §6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    Highlight,
    Comment,
    Reply,
    Relocate,
    Retract,
    Supersede,
}

impl NoteKind {
    /// Whether a record of this kind is an anchor-bearing annotation (it holds a
    /// body/range a reader shows) rather than a curation pointer.
    pub fn is_annotation(self) -> bool {
        matches!(
            self,
            NoteKind::Highlight | NoteKind::Comment | NoteKind::Reply
        )
    }

    /// The wire spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            NoteKind::Highlight => "highlight",
            NoteKind::Comment => "comment",
            NoteKind::Reply => "reply",
            NoteKind::Relocate => "relocate",
            NoteKind::Retract => "retract",
            NoteKind::Supersede => "supersede",
        }
    }
}

/// One append-only note record. Field order and spelling are the design's §6.1
/// shape; a new field is a schema revision, never a silent rewrite of old lines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteRecord {
    pub note_id: String,
    /// Repo-relative path, or absolute for a global document.
    pub doc: String,
    pub anchor: super::anchor::Anchor,
    /// The comment body; may be empty for a bare highlight.
    pub body: String,
    pub kind: NoteKind,
    pub author: Author,
    pub session: String,
    pub created_wall: LabeledWall,
    /// The record this one points at: reply parent, or the target of a
    /// relocate/retract/supersede. `None` for a fresh highlight/comment.
    pub supersedes: Option<String>,
    /// Required when the author is an agent (`design/documents-design.md` §6.1).
    pub receipt_id: Option<String>,
}

impl NoteRecord {
    /// A bare annotation (highlight/comment) by the operator.
    #[allow(clippy::too_many_arguments)]
    pub fn annotation(
        doc: impl Into<String>,
        anchor: super::anchor::Anchor,
        body: impl Into<String>,
        kind: NoteKind,
        author: Author,
        session: impl Into<String>,
        created_wall: LabeledWall,
        note_id: impl Into<String>,
    ) -> Self {
        Self {
            note_id: note_id.into(),
            doc: doc.into(),
            anchor,
            body: body.into(),
            kind,
            author,
            session: session.into(),
            created_wall,
            supersedes: None,
            receipt_id: None,
        }
    }

    /// The provenance law (§2.3, D5): author + session + time, and a receipt
    /// when an agent wrote it. A record that fails this MUST NOT render
    /// interactively.
    pub fn has_provenance(&self) -> bool {
        let author_ok = match &self.author {
            Author::Operator => true,
            Author::Agent { session } => {
                !session.is_empty() && self.receipt_id.as_deref().is_some_and(|r| !r.is_empty())
            }
        };
        author_ok && !self.session.is_empty() && !self.created_wall.label.is_empty()
    }

    /// Validate the record against the schema before it is appended, so a
    /// malformed record never reaches the store.
    pub fn validate(&self) -> Result<(), String> {
        if self.note_id.is_empty() {
            return Err("note_id is empty".into());
        }
        if self.doc.is_empty() {
            return Err("doc is empty".into());
        }
        if self.session.is_empty() {
            return Err("session is required".into());
        }
        if self.created_wall.label.is_empty() {
            return Err("created_wall.label is required".into());
        }
        if let Author::Agent { session } = &self.author {
            if session.is_empty() {
                return Err("agent author requires a session".into());
            }
            if self.receipt_id.as_deref().unwrap_or("").is_empty() {
                return Err("an agent record requires receipt_id".into());
            }
        }
        match self.kind {
            NoteKind::Retract | NoteKind::Supersede | NoteKind::Relocate => {
                if self.supersedes.is_none() {
                    return Err(format!("{} requires supersedes", self.kind.as_str()));
                }
            }
            NoteKind::Reply => {
                if self.supersedes.is_none() {
                    return Err("reply requires its parent in supersedes".into());
                }
            }
            NoteKind::Highlight | NoteKind::Comment => {}
        }
        if !is_content_hash(&self.anchor.file_hash) {
            return Err("anchor.file_hash is not a content hash".into());
        }
        if !is_content_hash(&self.anchor.context_hash) {
            return Err("anchor.context_hash is not a content hash".into());
        }
        if self.anchor.start_byte > self.anchor.end_byte {
            return Err("anchor range is inverted".into());
        }
        Ok(())
    }
}

/// The Crockford base32 alphabet (no I/L/O/U) used by the design's ULID ids.
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Mint a 26-character ULID-shaped id: 48-bit millisecond timestamp (10 chars)
/// followed by 80 bits derived from `entropy` (16 chars).
///
/// The entropy is supplied by the caller (the serialized record and the current
/// line count), so id generation needs no OS RNG and stays reproducible in a
/// test while remaining unique per record.
pub fn new_note_id(wall_unix_ms: i64, entropy: &[u8]) -> String {
    let ms = (wall_unix_ms.max(0) as u64) & 0x0000_ffff_ffff_ffff;
    let digest = crate::store::sha256(entropy);
    let mut out = String::with_capacity(26);
    // 10 characters cover the 48-bit timestamp (50 bits, top two zero).
    let mut time = ms;
    let mut chars = [0u8; 10];
    for slot in chars.iter_mut().rev() {
        *slot = CROCKFORD[(time & 0x1f) as usize];
        time >>= 5;
    }
    for c in chars {
        out.push(c as char);
    }
    // 16 characters = 80 bits from the digest.
    for i in 0..16 {
        let bit = i * 5;
        let byte = bit / 8;
        let shift = bit % 8;
        let hi = digest[byte] as u16;
        let lo = if byte + 1 < digest.len() {
            digest[byte + 1] as u16
        } else {
            0
        };
        let value = ((hi << 8) | lo) >> (16 - shift - 5);
        out.push(CROCKFORD[(value & 0x1f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::anchor::Anchor;
    use crate::notes::context_hash;

    fn anchor() -> Anchor {
        Anchor {
            file_hash: content_hash(b"hello\n"),
            start_byte: 0,
            end_byte: 5,
            start_line: 1,
            quote: "hello".into(),
            context_hash: context_hash(b"hello\n", 1, 1, crate::notes::CONTEXT_K),
        }
    }

    fn record() -> NoteRecord {
        NoteRecord::annotation(
            "src/lib.rs",
            anchor(),
            "look here",
            NoteKind::Comment,
            Author::Operator,
            "ses_1",
            LabeledWall::from_system(1),
            "01ARZ3NDEKTSV4RRFFQ69G5FAV",
        )
    }

    #[test]
    fn record_round_trips_with_the_design_field_names() {
        let rec = record();
        let value = serde_json::to_value(&rec).expect("serialize");
        let obj = value.as_object().expect("object");
        for field in [
            "note_id",
            "doc",
            "anchor",
            "body",
            "kind",
            "author",
            "session",
            "created_wall",
            "supersedes",
            "receipt_id",
        ] {
            assert!(obj.contains_key(field), "missing design field {field}");
        }
        assert_eq!(value["author"], serde_json::json!("operator"));
        assert_eq!(value["kind"], serde_json::json!("comment"));
        let back: NoteRecord = serde_json::from_value(value).expect("replay");
        assert_eq!(back, rec);
        rec.validate().expect("valid record");
    }

    #[test]
    fn author_wire_spellings_round_trip() {
        assert_eq!(Author::parse("operator"), Some(Author::Operator));
        assert_eq!(
            Author::parse("agent:ses_9"),
            Some(Author::Agent {
                session: "ses_9".into()
            })
        );
        assert_eq!(
            Author::parse("agent:"),
            None,
            "an empty session is not an author"
        );
        assert_eq!(Author::parse("someone"), None);
        assert_eq!(
            Author::Agent {
                session: "ses_9".into()
            }
            .as_wire(),
            "agent:ses_9"
        );
    }

    #[test]
    fn provenance_requires_receipt_for_agents() {
        let mut rec = record();
        assert!(rec.has_provenance());
        rec.author = Author::Agent {
            session: "ses_1".into(),
        };
        assert!(
            !rec.has_provenance(),
            "an agent record without a receipt MUST NOT render"
        );
        assert!(rec.validate().is_err());
        rec.receipt_id = Some("rcpt_1".into());
        assert!(rec.has_provenance());
        rec.session.clear();
        assert!(!rec.has_provenance(), "session is required");
    }

    #[test]
    fn malformed_records_are_rejected_before_append() {
        let mut rec = record();
        rec.anchor.file_hash = "not-a-hash".into();
        assert!(rec.validate().is_err());
        let mut rec = record();
        rec.anchor.start_byte = 9;
        rec.anchor.end_byte = 2;
        assert!(rec.validate().is_err());
        let mut rec = record();
        rec.kind = NoteKind::Retract;
        assert!(rec.validate().is_err(), "retract needs a target");
    }

    #[test]
    fn ulid_ids_are_26_crockford_chars_unique_per_entropy_and_time() {
        let a = new_note_id(1_700_000_000_000, b"a");
        let b = new_note_id(1_700_000_000_000, b"b");
        assert_eq!(a.len(), 26);
        assert_ne!(a, b);
        assert!(a.chars().all(|c| CROCKFORD.contains(&(c as u8))));
        // The timestamp prefix is monotone with the clock.
        let later = new_note_id(1_700_000_001_000, b"a");
        assert!(later > a, "a later wall clock sorts after an earlier id");
    }
}
