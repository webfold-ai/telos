//! Instruction lifecycle: sources, versions, explicit change.
//!
//! An instruction block is assembled from named [`InstructionSource`]s, each one
//! carrying its path, its scope, its bytes, the hash of those bytes and its
//! resolved imports. This module is the pure half of that lifecycle: it compares
//! two source sets and says what happened, and it finds the nested sources a
//! file's own directories carry. The hook that re-reads a file after a read or
//! an edit belongs to `tools/read.rs`; nothing here performs I/O for
//! a caller, and no caller is wired yet.
//!
//! Two rules, each with a test in this file:
//!
//! 1. **Change is explicit, never implicit.** [`diff_sources`] returns
//!    [`InstructionChange::Added`], [`InstructionChange::Replaced`] and
//!    [`InstructionChange::Removed`] as three distinct arms. There is no
//!    "the block grew" arm: an append is a [`InstructionChange::Replaced`] whose
//!    new hash differs, and a source that vanished is a
//!    [`InstructionChange::Removed`] row, not a shorter list. A removal that is
//!    dropped reads as "never discovered" and hides a deleted `AGENTS.md`.
//! 2. **Identity is the path.** The same path with the same `sha256` is no
//!    change at all and is omitted. The same path with a different `sha256` is a
//!    replacement, whatever the bytes happen to be. The same bytes at a
//!    different path are a removal and an addition, because the provenance moved.
//!
//! [`discover_nested`] is the pure lookup the read/edit hook calls later: the
//! nested instruction sources relevant to `file`, discovered under
//! `scope_root`, in one order that does not depend on `read_dir`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::prompt::instructions::{discover_instruction_source, normalize, InstructionSource};

/// Directories read below `scope_root`, `scope_root` itself included.
///
/// A `file` deeper than this under its scope root is refused outright: a partial
/// chain would silently under-report the instructions in force, and a silent
/// under-report is the failure this module exists to remove.
pub const MAX_NESTED_DEPTH: usize = 16;

/// What happened to one instruction source between two source sets.
///
/// Three arms, no default. The lifecycle is a set difference keyed by path, so
/// every source ends in exactly one of these states and a caller that switches
/// over them is total.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstructionChange {
    /// The path is in `next` and was not in `prev`.
    Added,
    /// The path is in both, and the `sha256` differs.
    Replaced,
    /// The path is in `prev` and is not in `next`.
    Removed,
}

/// The explicit difference between two instruction source sets.
///
/// Keyed by [`InstructionSource::path`]. One source per path in each set; a
/// later entry for a path supersedes an earlier one, so a caller that
/// re-discovered a path within one set carries one row, not two.
///
/// | in `prev` | in `next` | row |
/// |---|---|---|
/// | no | yes | [`InstructionChange::Added`] |
/// | yes, same `sha256` | yes | none |
/// | yes, other `sha256` | yes | [`InstructionChange::Replaced`] |
/// | yes | no | [`InstructionChange::Removed`] |
///
/// The result is ordered by path, so the same two sets always yield the same
/// rows in the same order regardless of how either set was built.
pub fn diff_sources(
    prev: &[InstructionSource],
    next: &[InstructionSource],
) -> Vec<(PathBuf, InstructionChange)> {
    let before = index(prev);
    let after = index(next);
    let mut changes: Vec<(PathBuf, InstructionChange)> = after
        .iter()
        .filter_map(|(path, sha256)| match before.get(path) {
            None => Some((path.clone(), InstructionChange::Added)),
            Some(seen) if seen == sha256 => None,
            Some(_) => Some((path.clone(), InstructionChange::Replaced)),
        })
        .collect();
    changes.extend(
        before
            .iter()
            .filter(|(path, _)| !after.contains_key(*path))
            .map(|(path, _)| (path.clone(), InstructionChange::Removed)),
    );
    changes.sort_by(|a, b| a.0.cmp(&b.0));
    changes
}

/// One version per path: a source recorded twice for a path supersedes the
/// earlier one, so a set that re-discovered a path carries one version of it
/// rather than an arbitrary one of two.
fn index(sources: &[InstructionSource]) -> BTreeMap<PathBuf, String> {
    sources
        .iter()
        .map(|source| (source.path.clone(), source.sha256.clone()))
        .collect()
}

/// The instruction sources relevant to `file`, discovered under `scope_root`.
///
/// Every directory from `scope_root` down to the directory holding `file`,
/// outermost first, each contributing the one source its own resolution chose —
/// `discover_instruction_source(dir, None)`, so the import jail, the cycle
/// check and the depth cap are the ones `prompt::instructions` already
/// enforces. A directory with no instruction file contributes nothing, and the
/// nested `AGENTS.md` of a deeper directory reads as a refinement of the one
/// above it.
///
/// `scope_root`'s own instruction file is included: it is relevant to `file` and
/// [`diff_sources`] keys by path, so a caller that also holds the top-level
/// source sees one row for it, not two.
///
/// Returns empty when `file` is not under `scope_root`, when the chain is deeper
/// than [`MAX_NESTED_DEPTH`], and when no directory on it carries an instruction
/// file.
pub fn discover_nested(scope_root: &Path, file: &Path) -> Vec<InstructionSource> {
    let root = normalize(scope_root);
    let target = normalize(file);
    // Every directory from `file`'s own up to `scope_root`, walked by `parent()`
    // and then reversed: the walk terminates because the path does.
    let mut chain: Vec<PathBuf> = Vec::new();
    let mut cursor = target.parent();
    let mut under_root = false;
    while let Some(dir) = cursor {
        chain.push(dir.to_path_buf());
        if dir == root {
            under_root = true;
            break;
        }
        cursor = dir.parent();
    }
    if !under_root || chain.len() > MAX_NESTED_DEPTH {
        return Vec::new();
    }
    chain.reverse();
    chain
        .iter()
        .filter_map(|dir| discover_instruction_source(dir, None))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use telos_core::store::sha256_hex;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn test_dir(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!(
            "intent-lifecycle-{label}-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir_all(&p).expect("create tempdir");
        TempDir(p)
    }

    /// A source shaped exactly as `discover_instruction_source` shapes one, with
    /// no filesystem behind it: `sha256` is the hash of `bytes`.
    fn source(path: &str, body: &[u8]) -> InstructionSource {
        InstructionSource {
            path: PathBuf::from(path),
            scope: crate::prompt::instructions::InstructionScope::Project,
            sha256: sha256_hex(body),
            bytes: body.to_vec(),
            imports: Vec::new(),
            refusals: Vec::new(),
        }
    }

    #[test]
    fn added_replaced_removed_are_explicit() {
        let prev = vec![
            source("/s/AGENTS.md", b"rules v1"),
            source("/s/old/CONVENTIONS.md", b"conventions"),
            source("/s/unchanged/AGENTS.md", b"stable"),
        ];
        let next = vec![
            source("/s/AGENTS.md", b"rules v2"),
            source("/s/unchanged/AGENTS.md", b"stable"),
            source("/s/new/AGENTS.md", b"nested rules"),
        ];

        assert_eq!(
            diff_sources(&prev, &next),
            vec![
                (PathBuf::from("/s/AGENTS.md"), InstructionChange::Replaced),
                (PathBuf::from("/s/new/AGENTS.md"), InstructionChange::Added),
                (
                    PathBuf::from("/s/old/CONVENTIONS.md"),
                    InstructionChange::Removed
                ),
            ],
            "three arms, one row each, ordered by path: {:?}",
            diff_sources(&prev, &next)
        );

        // The order the two sets were built in does not reach the result.
        let mut shuffled = next.clone();
        shuffled.reverse();
        assert_eq!(
            diff_sources(&prev, &shuffled),
            diff_sources(&prev, &next),
            "the rows are ordered by path, not by input order"
        );
    }

    #[test]
    fn a_removal_is_represented_not_dropped() {
        let prev = vec![
            source("/s/AGENTS.md", b"rules"),
            source("/s/deep/AGENTS.md", b"deep rules"),
        ];
        let next = vec![source("/s/AGENTS.md", b"rules")];

        assert_eq!(
            diff_sources(&prev, &next),
            vec![(
                PathBuf::from("/s/deep/AGENTS.md"),
                InstructionChange::Removed
            )],
            "a source only in `prev` is a row, not a shorter `next`"
        );

        // A full teardown is a row per source, never an empty list: an empty
        // list is indistinguishable from "nothing was ever discovered".
        let none: Vec<InstructionSource> = Vec::new();
        assert_eq!(
            diff_sources(&prev, &none),
            vec![
                (PathBuf::from("/s/AGENTS.md"), InstructionChange::Removed),
                (
                    PathBuf::from("/s/deep/AGENTS.md"),
                    InstructionChange::Removed
                ),
            ],
            "every source of a teardown is named"
        );
        assert_eq!(
            diff_sources(&none, &none),
            Vec::new(),
            "nothing discovered, nothing changed"
        );
    }

    #[test]
    fn same_bytes_are_not_a_change() {
        let one = vec![
            source("/s/AGENTS.md", b"rules"),
            source("/s/deep/CLAUDE.md", b"nested"),
        ];

        assert_eq!(
            diff_sources(&one, &one),
            Vec::new(),
            "identical paths and hashes are no change at all"
        );
        assert_eq!(
            diff_sources(&Vec::new(), &one),
            vec![
                (PathBuf::from("/s/AGENTS.md"), InstructionChange::Added),
                (PathBuf::from("/s/deep/CLAUDE.md"), InstructionChange::Added),
            ],
            "the same set against nothing is all additions"
        );

        // Identity is the path, not the bytes: the same body at a new path is a
        // move, reported as the removal plus the addition it is.
        let moved = vec![
            source("/s/AGENTS.md", b"rules"),
            source("/s/moved/AGENTS.md", b"nested"),
        ];
        assert_eq!(
            diff_sources(&one, &moved),
            vec![
                (
                    PathBuf::from("/s/deep/CLAUDE.md"),
                    InstructionChange::Removed
                ),
                (
                    PathBuf::from("/s/moved/AGENTS.md"),
                    InstructionChange::Added
                ),
            ],
            "a changed path is never read as a replacement"
        );

        // A changed body at a stable path is a replacement, in both directions.
        let edited = vec![
            source("/s/AGENTS.md", b"rules v2"),
            source("/s/deep/CLAUDE.md", b"nested"),
        ];
        assert_eq!(
            diff_sources(&one, &edited),
            vec![(PathBuf::from("/s/AGENTS.md"), InstructionChange::Replaced)],
            "different bytes at one path is a replacement"
        );
        assert_eq!(
            diff_sources(&edited, &one),
            vec![(PathBuf::from("/s/AGENTS.md"), InstructionChange::Replaced)],
            "and the replacement is symmetric"
        );
    }

    #[test]
    fn nested_instruction_is_discovered_under_scope() {
        let temp = test_dir("nested");
        let root = temp.0.join("scope");
        std::fs::create_dir_all(root.join("crates/deep/src")).expect("create tree");
        std::fs::write(root.join("AGENTS.md"), b"root rules\n").expect("write root agents");
        // The nested file declares an import, so the source carries the same
        // resolved bytes and refusals the top-level resolution produces.
        std::fs::write(
            root.join("crates/AGENTS.md"),
            b"crate rules\n@import VOICE.md\n",
        )
        .expect("write crate agents");
        std::fs::write(root.join("crates/VOICE.md"), b"crate voice\n").expect("write voice");
        // `AGENTS.md` outranks `CLAUDE.md` in the same directory, as at the top.
        std::fs::write(root.join("crates/deep/CLAUDE.md"), b"deep claude\n").expect("write claude");
        let file = root.join("crates/deep/src/lib.rs");

        let found = discover_nested(&root, &file);
        assert_eq!(
            found.iter().map(|s| s.path.clone()).collect::<Vec<_>>(),
            vec![
                root.join("AGENTS.md"),
                root.join("crates/AGENTS.md"),
                root.join("crates/deep/CLAUDE.md"),
            ],
            "outermost first, one source per directory, the resolution's own pick"
        );
        assert_eq!(
            found[1].imports.len(),
            1,
            "the nested source resolves its declared import: {found:?}"
        );
        assert_eq!(
            found[1].sha256,
            sha256_hex(&found[1].bytes),
            "the nested source's hash covers the resolved bytes"
        );
        assert_eq!(
            find_body(&found, &root.join("crates/AGENTS.md")),
            "crate rules\n@import VOICE.md\n\n# @import VOICE.md\ncrate voice\n",
            "the same resolution as the top level: own bytes with their directive \
             line, then the header, then the imported bytes"
        );

        // Deterministic: two calls over one tree are identical.
        assert_eq!(
            discover_nested(&root, &file),
            found,
            "the same tree yields the byte-identical source list"
        );

        // A directory with no instruction file contributes nothing rather than a
        // fabricated source, and the chain keeps walking past it.
        assert_eq!(
            discover_nested(&root, &root.join("crates/VOICE.md"))
                .iter()
                .map(|s| s.path.clone())
                .collect::<Vec<_>>(),
            vec![root.join("AGENTS.md"), root.join("crates/AGENTS.md")],
            "only the directories that carry an instruction file appear"
        );

        // Nothing outside the scope root is discovered.
        assert!(
            discover_nested(&root.join("crates"), &root.join("AGENTS.md")).is_empty(),
            "a file above the scope root is outside the scope"
        );
        let elsewhere = temp.0.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).expect("create elsewhere");
        assert!(
            discover_nested(&root, &elsewhere.join("file.md")).is_empty(),
            "a file outside the scope root is outside the scope"
        );

        // Past the depth cap the scope is refused whole, not partly discovered.
        let mut deep = root.clone();
        for i in 0..MAX_NESTED_DEPTH {
            deep = deep.join(format!("d{i}"));
        }
        std::fs::create_dir_all(&deep).expect("create deep chain");
        std::fs::write(deep.join("AGENTS.md"), b"deep\n").expect("write deep agents");
        assert!(
            discover_nested(&root, &deep.join("file.md")).is_empty(),
            "a chain deeper than MAX_NESTED_DEPTH is refused, not truncated"
        );
    }

    /// The resolved bytes of the source at `path`, lossily decoded.
    fn find_body(sources: &[InstructionSource], path: &Path) -> String {
        let source = sources
            .iter()
            .find(|s| s.path == path)
            .unwrap_or_else(|| panic!("no source at {}", path.display()));
        String::from_utf8_lossy(&source.bytes).to_string()
    }
}
