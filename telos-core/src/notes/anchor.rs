//! The anchor rule (`design/documents-design.md` §6.2) — the load-bearing data
//! invariant of W31.
//!
//! On opening a document every note is validated against the bytes on disk and
//! lands in exactly one of three states:
//!
//! 1. **fresh** — `file_hash` equals the current hash; attach at the recorded
//!    `start_byte..end_byte`;
//! 2. **relocated** — the hash differs but the stored `quote` occurs exactly
//!    once within `±RELOCATE_WINDOW_LINES` of the recorded line; attach at the
//!    new range and record the move;
//! 3. **orphaned** — the quote is absent or ambiguous. The note renders with its
//!    stored quote and hash; it is never hidden, deleted or re-attached to a
//!    guess.
//!
//! The window and the context length are single versioned constants, changed
//! only with a receipt (`design/documents-design.md` §12.3); the context hash
//! carries the rule version in its input so a rule change moves every context
//! hash rather than silently reinterpreting old ones.

use serde::{Deserialize, Serialize};

use super::record::content_hash;

/// The number of lines either side of the recorded line in which a moved quote
/// is looked for. A single versioned constant (§12.3).
pub const RELOCATE_WINDOW_LINES: usize = 8;

/// The number of context lines hashed before and after an anchored range.
pub const CONTEXT_K: usize = 3;

/// The anchor-rule version, folded into [`context_hash`].
pub const ANCHOR_RULE_VERSION: u32 = 1;

/// A content-hash anchor (`design/documents-design.md` §6.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    /// Whole-file content hash using the one W02/W31 vocabulary.
    pub file_hash: String,
    pub start_byte: usize,
    pub end_byte: usize,
    /// 1-based line of `start_byte`, recorded for the relocation window.
    pub start_line: usize,
    /// The selected text, byte-exact; the fallback matcher.
    pub quote: String,
    /// Hash of `CONTEXT_K` lines before and after the range, versioned.
    pub context_hash: String,
}

impl Anchor {
    /// Build an anchor from a file and a byte range. `bytes` must be the bytes
    /// the range indexes; the quote is sliced from them, never supplied by the
    /// caller, so it cannot disagree with the range.
    pub fn from_range(bytes: &[u8], start_byte: usize, end_byte: usize) -> Option<Self> {
        if start_byte > end_byte || end_byte > bytes.len() {
            return None;
        }
        let starts = line_starts(bytes);
        let start_line = line_of_byte(&starts, start_byte);
        let end_line = line_of_byte(&starts, end_byte);
        let quote = std::str::from_utf8(&bytes[start_byte..end_byte])
            .ok()?
            .to_string();
        Some(Self {
            file_hash: content_hash(bytes),
            start_byte,
            end_byte,
            start_line,
            quote,
            context_hash: context_hash(bytes, start_line, end_line, CONTEXT_K),
        })
    }

    /// The stored quote as bytes, for the relocation matcher.
    pub fn quote_bytes(&self) -> &[u8] {
        self.quote.as_bytes()
    }
}

/// Byte offset of each line start, 0-based; the first element is always 0.
pub fn line_starts(bytes: &[u8]) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'\n' && i + 1 < bytes.len() {
            starts.push(i + 1);
        }
    }
    starts
}

/// The 1-based line containing `byte`. A byte at end-of-file belongs to the last
/// line (so `end_byte` == `len` is not out of range).
pub fn line_of_byte(starts: &[usize], byte: usize) -> usize {
    match starts.binary_search(&byte) {
        Ok(index) => index + 1,
        Err(index) => index.max(1),
    }
}

/// The byte range of a 1-based inclusive line span, clamped to the file. The
/// end is the start of the line after `end_line`, or end-of-file.
pub fn line_span(
    bytes: &[u8],
    starts: &[usize],
    start_line: usize,
    end_line: usize,
) -> (usize, usize) {
    let total = starts.len();
    let s = start_line.clamp(1, total.max(1)) - 1;
    let e = end_line.clamp(1, total.max(1));
    let from = starts.get(s).copied().unwrap_or(0);
    let to = if e < total { starts[e] } else { bytes.len() };
    (from, to.max(from))
}

/// `CONTEXT_K` lines before and after `start_line..=end_line`, joined with
/// `\n`, hashed with the one content-hash function. The rule version is part of
/// the hashed input so a rule change moves the value.
pub fn context_hash(bytes: &[u8], start_line: usize, end_line: usize, k: usize) -> String {
    let starts = line_starts(bytes);
    let from_line = start_line.saturating_sub(k).max(1);
    let to_line = end_line.saturating_add(k);
    let (from, to) = line_span(bytes, &starts, from_line, to_line);
    let mut input = format!("notes-context-v{ANCHOR_RULE_VERSION}\u{1f}").into_bytes();
    input.extend_from_slice(&bytes[from..to]);
    content_hash(&input)
}

/// Every occurrence of `needle` in `haystack`, byte offsets, non-overlapping
/// scans stepping one byte so overlapping candidates are still counted.
fn occurrences(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let last = haystack.len() - needle.len();
    let mut i = 0usize;
    while i <= last {
        if &haystack[i..i + needle.len()] == needle {
            out.push(i);
        }
        i += 1;
    }
    out
}

/// Why a note could not be attached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrphanReason {
    /// The quote is not present in the relocation window (or anywhere).
    QuoteAbsent,
    /// The quote occurs more than once in the window: attaching would guess.
    QuoteAmbiguous,
}

impl OrphanReason {
    pub fn as_str(self) -> &'static str {
        match self {
            OrphanReason::QuoteAbsent => "quote absent",
            OrphanReason::QuoteAmbiguous => "quote ambiguous",
        }
    }
}

/// The outcome of validating one anchor against the file on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// `file_hash` matched; attach at the recorded range.
    Fresh { start_byte: usize, end_byte: usize },
    /// The file changed and the quote matched exactly once nearby; attach at the
    /// new range and record the move.
    Relocated {
        start_byte: usize,
        end_byte: usize,
        start_line: usize,
    },
    /// No honest attachment exists.
    Orphaned { reason: OrphanReason },
}

/// Validate `anchor` against `bytes` (`design/documents-design.md` §6.2).
pub fn resolve(anchor: &Anchor, bytes: &[u8]) -> Resolution {
    if anchor.file_hash == content_hash(bytes) {
        return Resolution::Fresh {
            start_byte: anchor.start_byte,
            end_byte: anchor.end_byte,
        };
    }
    let starts = line_starts(bytes);
    let from_line = anchor
        .start_line
        .saturating_sub(RELOCATE_WINDOW_LINES)
        .max(1);
    let to_line = anchor.start_line.saturating_add(RELOCATE_WINDOW_LINES);
    let (from, to) = line_span(bytes, &starts, from_line, to_line);
    let hits = occurrences(&bytes[from..to], anchor.quote_bytes());
    match hits.as_slice() {
        [one] => {
            let start_byte = from + one;
            let end_byte = start_byte + anchor.quote_bytes().len();
            let start_line = line_of_byte(&starts, start_byte);
            Resolution::Relocated {
                start_byte,
                end_byte,
                start_line,
            }
        }
        [] => Resolution::Orphaned {
            reason: OrphanReason::QuoteAbsent,
        },
        _ => Resolution::Orphaned {
            reason: OrphanReason::QuoteAmbiguous,
        },
    }
}

/// The three visible anchor states (`design/documents-design.md` §6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorState {
    Fresh,
    Relocated,
    Orphaned,
}

impl Resolution {
    pub fn state(&self) -> AnchorState {
        match self {
            Resolution::Fresh { .. } => AnchorState::Fresh,
            Resolution::Relocated { .. } => AnchorState::Relocated,
            Resolution::Orphaned { .. } => AnchorState::Orphaned,
        }
    }
}

/// Validated attachment of a record: its state plus the byte range the reader
/// highlights, or `None` for an orphan (nothing is attached; the note renders in
/// the orphaned section with its stored quote).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub state: AnchorState,
    pub start_byte: Option<usize>,
    pub end_byte: Option<usize>,
    pub reason: Option<OrphanReason>,
}

impl Attachment {
    pub fn from_resolution(resolution: &Resolution) -> Self {
        match resolution {
            Resolution::Fresh {
                start_byte,
                end_byte,
            } => Self {
                state: AnchorState::Fresh,
                start_byte: Some(*start_byte),
                end_byte: Some(*end_byte),
                reason: None,
            },
            Resolution::Relocated {
                start_byte,
                end_byte,
                ..
            } => Self {
                state: AnchorState::Relocated,
                start_byte: Some(*start_byte),
                end_byte: Some(*end_byte),
                reason: None,
            },
            Resolution::Orphaned { reason } => Self {
                state: AnchorState::Orphaned,
                start_byte: None,
                end_byte: None,
                reason: Some(*reason),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "alpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\n";

    #[test]
    fn a_matching_hash_is_fresh_and_round_trips_the_quote() {
        let bytes = DOC.as_bytes();
        let anchor = Anchor::from_range(bytes, 6, 11).expect("anchor");
        assert_eq!(anchor.quote, "bravo");
        assert_eq!(anchor.start_line, 2);
        let resolution = resolve(&anchor, bytes);
        assert_eq!(
            resolution,
            Resolution::Fresh {
                start_byte: 6,
                end_byte: 11
            }
        );
        // The quote reproduces the selected bytes exactly.
        assert_eq!(
            &bytes[anchor.start_byte..anchor.end_byte],
            anchor.quote.as_bytes()
        );
    }

    #[test]
    fn an_inserted_line_relocates_inside_the_window() {
        let bytes = DOC.as_bytes();
        let anchor = Anchor::from_range(bytes, 6, 11).expect("anchor");
        let changed = format!("zero\n{DOC}");
        let resolution = resolve(&anchor, changed.as_bytes());
        match resolution {
            Resolution::Relocated {
                start_byte,
                end_byte,
                start_line,
            } => {
                assert_eq!(&changed.as_bytes()[start_byte..end_byte], b"bravo");
                assert_eq!(start_line, 3);
            }
            other => panic!("expected relocation, got {other:?}"),
        }
    }

    #[test]
    fn a_deleted_or_ambiguous_quote_is_orphaned_never_guessed() {
        let bytes = DOC.as_bytes();
        let anchor = Anchor::from_range(bytes, 6, 11).expect("anchor");
        // The quote is gone.
        let gone = "zero\none\ntwo\n";
        assert_eq!(
            resolve(&anchor, gone.as_bytes()),
            Resolution::Orphaned {
                reason: OrphanReason::QuoteAbsent
            }
        );
        // The quote is ambiguous inside the window.
        let ambiguous = "bravo\nbravo\nbravo\n";
        assert_eq!(
            resolve(&anchor, ambiguous.as_bytes()),
            Resolution::Orphaned {
                reason: OrphanReason::QuoteAmbiguous
            }
        );
    }

    #[test]
    fn a_quote_outside_the_window_is_orphaned_not_re_attached() {
        let bytes = DOC.as_bytes();
        let anchor = Anchor::from_range(bytes, 0, 5).expect("anchor");
        // `alpha` moved far away (beyond the ±window lines); it MUST orphan
        // rather than re-attach to a guess.
        let moved = format!("{}\nalpha\n", "filler\n".repeat(40));
        assert!(matches!(
            resolve(&anchor, moved.as_bytes()),
            Resolution::Orphaned {
                reason: OrphanReason::QuoteAbsent
            }
        ));
    }

    #[test]
    fn context_hash_covers_the_rule_version_and_changes_with_context() {
        let bytes = DOC.as_bytes();
        let a = context_hash(bytes, 2, 2, CONTEXT_K);
        assert!(super::super::record::is_content_hash(&a));
        let b = context_hash(bytes, 5, 5, CONTEXT_K);
        assert_ne!(a, b);
        assert_eq!(a, context_hash(bytes, 2, 2, CONTEXT_K), "pure and stable");
    }
}
