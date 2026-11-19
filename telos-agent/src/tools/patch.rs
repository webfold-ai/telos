//! `patch` — ordered multi-hunk edits to one file.
//!
//! W02-T1 ships the plain multi-hunk mechanics; W02-T2 adds the content-hash
//! anchor guard (`anchor` + stale rejection) shared with `edit`.

use std::path::Path;

use agent_loop::action::ActionResult;

use super::path_jail;

/// One `old_string` → `new_string` hunk. `old_string` MUST match exactly once in
/// the file at the time the hunk is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub old_string: String,
    pub new_string: String,
}

/// Validated `patch` arguments.
#[derive(Debug)]
pub struct PatchRequest {
    pub path: String,
    /// Whole-file content hash the caller last read. Required: a patch without
    /// an anchor is a validation failure, never an unchecked apply.
    pub anchor: String,
    pub edits: Vec<Hunk>,
}

impl PatchRequest {
    pub fn parse(args: &serde_json::Value) -> Result<Self, String> {
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                "invalid arguments for patch: missing string field \"path\"".to_string()
            })?
            .to_string();
        let anchor = match args.get("anchor").and_then(|v| v.as_str()) {
            Some(anchor) if super::hash::is_anchor(anchor) => anchor.to_string(),
            Some(bad) => {
                return Err(format!(
                    "invalid anchor for patch: {bad:?} is not a lowercase sha256 hex digest"
                ))
            }
            None => {
                return Err(
                    "invalid arguments for patch: missing string field \"anchor\"".to_string(),
                )
            }
        };
        let edits = args
            .get("edits")
            .and_then(|v| v.as_array())
            .ok_or_else(|| {
                "invalid arguments for patch: missing array field \"edits\"".to_string()
            })?;
        if edits.is_empty() {
            return Err("invalid arguments for patch: \"edits\" is empty".into());
        }
        let mut hunks = Vec::with_capacity(edits.len());
        for (i, item) in edits.iter().enumerate() {
            let old_string = item
                .get("old_string")
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    format!("invalid arguments for patch: edits[{i}] missing old_string")
                })?
                .to_string();
            if old_string.is_empty() {
                return Err(format!(
                    "invalid arguments for patch: edits[{i}] old_string is empty"
                ));
            }
            let new_string = item
                .get("new_string")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            hunks.push(Hunk {
                old_string,
                new_string,
            });
        }
        Ok(Self {
            path,
            anchor,
            edits: hunks,
        })
    }
}

pub(crate) fn run(req: &PatchRequest, work_dir: &Path) -> ActionResult {
    let path = match path_jail::resolve_within(work_dir, &req.path) {
        Ok(path) => path,
        Err(reason) => return failed(reason),
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) => return failed(format!("patch failed: could not read {}: {e}", req.path)),
    };
    // Stale-anchor rejection before any hunk is applied.
    if let Err(drift) = super::edit::verify_anchor(&req.anchor, &bytes) {
        return failed(format!("stale anchor for {}: {drift}", req.path));
    }
    let content = match String::from_utf8(bytes) {
        Ok(c) => c,
        Err(_) => return failed(format!("patch failed: {} is not UTF-8", req.path)),
    };
    let patched = match apply_hunks(&content, &req.edits) {
        Ok(c) => c,
        Err(reason) => return failed(format!("patch failed: {reason}")),
    };
    if patched == content {
        return ok(format!("patched {} (no change)", req.path));
    }
    match std::fs::write(&path, &patched) {
        Ok(()) => ok(format!(
            "patched {} ({} hunk{})",
            req.path,
            req.edits.len(),
            if req.edits.len() == 1 { "" } else { "s" }
        )),
        Err(e) => failed(format!("patch failed: could not write {}: {e}", req.path)),
    }
}

/// Apply hunks in order; each `old_string` MUST match exactly once at its turn.
pub fn apply_hunks(content: &str, hunks: &[Hunk]) -> Result<String, String> {
    let mut current = content.to_string();
    for (i, hunk) in hunks.iter().enumerate() {
        let count = current.matches(&hunk.old_string).count();
        if count != 1 {
            return Err(format!(
                "hunk {} matched {} times (expected exactly 1)",
                i + 1,
                count
            ));
        }
        current = current.replacen(&hunk.old_string, &hunk.new_string, 1);
    }
    Ok(current)
}

fn ok(data: String) -> ActionResult {
    ActionResult {
        ok: true,
        data,
        error: None,
    }
}

fn failed(error: String) -> ActionResult {
    ActionResult {
        ok: false,
        data: String::new(),
        error: Some(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunks_apply_in_order() {
        let out = apply_hunks(
            "a\nb\nc\n",
            &[
                Hunk {
                    old_string: "a".into(),
                    new_string: "A".into(),
                },
                Hunk {
                    old_string: "c".into(),
                    new_string: "C".into(),
                },
            ],
        )
        .expect("applies");
        assert_eq!(out, "A\nb\nC\n");
    }

    #[test]
    fn no_match_and_ambiguous_match_are_errors() {
        let err = apply_hunks(
            "x",
            &[Hunk {
                old_string: "zzz".into(),
                new_string: "".into(),
            }],
        )
        .expect_err("no match");
        assert!(err.contains("matched 0 times"), "{err}");
        let err = apply_hunks(
            "x x",
            &[Hunk {
                old_string: "x".into(),
                new_string: "y".into(),
            }],
        )
        .expect_err("ambiguous");
        assert!(err.contains("matched 2 times"), "{err}");
    }

    #[test]
    fn parse_requires_path_anchor_and_edits() {
        let anchor = crate::tools::hash::content_hash(b"");
        assert!(PatchRequest::parse(&serde_json::json!({"path": "a"})).is_err());
        assert!(PatchRequest::parse(&serde_json::json!({"edits": []})).is_err());
        assert!(PatchRequest::parse(
            &serde_json::json!({"path": "a", "anchor": anchor, "edits": []})
        )
        .is_err());
        assert!(PatchRequest::parse(
            &serde_json::json!({"path": "a", "edits": [{"old_string": "x", "new_string": "y"}]})
        )
        .is_err());
        assert!(PatchRequest::parse(&serde_json::json!({
            "path": "a",
            "anchor": anchor,
            "edits": [{"old_string": "x", "new_string": "y"}]
        }))
        .is_ok());
    }
}
