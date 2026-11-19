//! Output spill: tool output over a threshold goes to a store, and the event
//! carries a pointer, not the bytes (`docs/ARCHITECTURE.md` §6, "output
//! truncation to a spill store").
//!
//! The store lives at `<work dir>/.intent/spill/<content-hash>.txt`, inside the
//! path jail, so the model retrieves it with the ordinary `read` tool (the
//! pointer is a work-dir-relative path). The file name is the shared
//! [`content_hash`] of the spilled bytes: identical output deduplicates and the
//! pointer can be verified.
//!
//! The event (`ToolResultAppended.output`) always carries the truncated preview
//! plus the marker and pointer — never the full payload.

use std::path::{Path, PathBuf};

use super::hash::content_hash;

/// Default threshold in bytes. Output at or below this stays inline; strictly
/// over it spills. Pinned so the boundary is testable.
pub(crate) const SPILL_THRESHOLD_BYTES: usize = 16 * 1024;

/// Work-dir-relative directory the model can `read` the pointer from.
pub(crate) const SPILL_DIR: &str = ".intent/spill";

/// Preview length kept inline before the marker.
const PREVIEW_BYTES: usize = 1024;

/// The result of spilling: the event text and, when spilled, the pointer.
#[derive(Debug, PartialEq, Eq)]
pub struct Spilled {
    pub text: String,
    pub pointer: Option<String>,
    pub spilled_bytes: usize,
}

/// Spill `data` when it is strictly larger than `threshold`.
///
/// `Err` means the store could not be written; the caller MUST surface that as a
/// failure rather than falling back to putting the bytes in the event.
pub(crate) fn maybe_spill(
    data: &str,
    work_dir: &Path,
    threshold: usize,
) -> Result<Spilled, String> {
    if data.len() <= threshold {
        return Ok(Spilled {
            text: data.to_string(),
            pointer: None,
            spilled_bytes: 0,
        });
    }
    let id = content_hash(data.as_bytes());
    let pointer = format!("{SPILL_DIR}/{id}.txt");
    let dir = spill_dir(work_dir);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return Err(format!(
            "spill failed: could not create {}: {e}",
            dir.display()
        ));
    }
    let path = dir.join(format!("{id}.txt"));
    if !path.exists() {
        if let Err(e) = std::fs::write(&path, data) {
            return Err(format!(
                "spill failed: could not write {}: {e}",
                path.display()
            ));
        }
    }
    let preview = char_boundary_prefix(data, PREVIEW_BYTES);
    let text = format!(
        "{preview}\n… [output spilled: {} bytes → {pointer}]",
        data.len()
    );
    Ok(Spilled {
        text,
        pointer: Some(pointer),
        spilled_bytes: data.len(),
    })
}

/// The absolute spill directory for a work dir.
pub(crate) fn spill_dir(work_dir: &Path) -> PathBuf {
    work_dir.join(".intent").join("spill")
}

fn char_boundary_prefix(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// True when a call is the explicit retrieval of spill bytes: a `read` whose
/// every path **resolves** inside the canonical spill dir. This is not a string
/// prefix check: the path is resolved with the same predicate as every other
/// file tool and must land inside [`spill_dir`], so
/// `.intent/spill/../big.txt` (or `.intent/spill-evil/…`) is NOT a retrieval and
/// still spills. Retrieval returns the stored bytes; the spill guard exists to
/// keep *unrequested* volume out of the log, not to make the store unreadable.
pub(crate) fn is_retrieval(call: &crate::types::ToolCall, work_dir: &Path) -> bool {
    if call.name != "read" {
        return false;
    }
    let paths: Vec<&str> = match call.args.get("paths").and_then(|v| v.as_array()) {
        Some(list) => match list.iter().map(|v| v.as_str()).collect::<Option<Vec<_>>>() {
            Some(paths) if !paths.is_empty() => paths,
            _ => return false,
        },
        None => match call.args.get("path").and_then(|v| v.as_str()) {
            Some(path) => vec![path],
            None => return false,
        },
    };
    // The store must exist for a read to be its retrieval; then every path must
    // resolve (symlinks and `..` included) to a location *inside* it.
    let Ok(spill_real) = std::fs::canonicalize(spill_dir(work_dir)) else {
        return false;
    };
    paths
        .iter()
        .all(|p| match super::path_jail::resolve_within(work_dir, p) {
            Ok(resolved) => resolved.starts_with(&spill_real),
            Err(_) => false,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workdir(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("intent-spill-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn at_the_threshold_stays_inline() {
        let dir = workdir("boundary");
        let data = "x".repeat(SPILL_THRESHOLD_BYTES);
        let spilled = maybe_spill(&data, &dir, SPILL_THRESHOLD_BYTES).expect("no spill");
        assert_eq!(spilled.pointer, None);
        assert_eq!(spilled.text.len(), SPILL_THRESHOLD_BYTES);
        assert!(!spill_dir(&dir).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_byte_over_spills_with_a_pointer_and_marker() {
        let dir = workdir("over");
        let data = "y".repeat(SPILL_THRESHOLD_BYTES + 1);
        let spilled = maybe_spill(&data, &dir, SPILL_THRESHOLD_BYTES).expect("spill");
        let pointer = spilled.pointer.expect("pointer");
        assert!(pointer.starts_with(SPILL_DIR), "{pointer}");
        assert!(spilled.text.contains("output spilled"), "{}", spilled.text);
        assert!(spilled.text.contains(&pointer), "{}", spilled.text);
        // the full payload is on disk, never in the event text
        let stored = std::fs::read_to_string(dir.join(&pointer)).expect("stored");
        assert_eq!(stored.len(), data.len());
        assert!(spilled.text.len() < data.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn identical_output_deduplicates_on_the_content_hash() {
        let dir = workdir("dedup");
        let data = "z".repeat(SPILL_THRESHOLD_BYTES + 5);
        let a = maybe_spill(&data, &dir, SPILL_THRESHOLD_BYTES).expect("a");
        let b = maybe_spill(&data, &dir, SPILL_THRESHOLD_BYTES).expect("b");
        assert_eq!(a.pointer, b.pointer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn read_call(path: &str) -> crate::types::ToolCall {
        crate::types::ToolCall {
            call_id: "c".into(),
            name: "read".into(),
            args: serde_json::json!({"paths": [path]}),
        }
    }

    #[test]
    fn retrieval_requires_containment_not_a_spelling() {
        let dir = workdir("retrieval");
        std::fs::create_dir_all(spill_dir(&dir)).unwrap();
        std::fs::write(spill_dir(&dir).join("x.txt"), "stored").unwrap();
        std::fs::create_dir_all(dir.join(".intent")).unwrap();
        std::fs::write(dir.join(".intent/big.txt"), "not the store").unwrap();

        assert!(is_retrieval(&read_call(".intent/spill/x.txt"), &dir));
        // `..` spells the prefix but resolves outside the store
        assert!(!is_retrieval(&read_call(".intent/spill/../big.txt"), &dir));
        // a sibling whose name merely starts with the prefix is not the store
        assert!(!is_retrieval(&read_call(".intent/spill-evil/x.txt"), &dir));
        // a non-read call is never retrieval
        let mut call = read_call(".intent/spill/x.txt");
        call.name = "write".into();
        assert!(!is_retrieval(&call, &dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
