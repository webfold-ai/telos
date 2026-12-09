//! Tree snapshots and exact revert at message boundaries.
//!
//! A snapshot is the content-addressed tree of a work directory: every regular
//! file's bytes and permission bits, folded into a Merkle-style tree hash
//! (`sha256` over the sorted `(path, mode, blob-digest)` list). Reverting
//! restores the *exact* tree — same bytes, same modes, no extra files — so the
//! post-revert hash equals the captured hash.
//!
//! This is deliberately the git *tree* semantics without a git dependency:
//! `telos-core` keeps its no-git boundary (`docs/ARCHITECTURE.md` §2) and the
//! CI image (`rust:1-slim`) has no git. The subtree format matches what a git
//! tree records (path, mode, blob content); wiring it to real worktrees is
//! W06's isolation, which owns `git`. Empty directories are not recorded (git
//! does not track them either).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::hash::sha256_hex;

/// One regular file in a snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Slash-separated path relative to the snapshot root.
    pub path: String,
    /// Unix permission bits (mode & 0o777) that matter for executable-ness.
    pub mode: u32,
    pub bytes: Vec<u8>,
}

/// A captured tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub root: PathBuf,
    pub entries: Vec<Entry>,
    pub hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotError {
    Io(String),
    NotADirectory(String),
}

impl std::fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SnapshotError::Io(m) => write!(f, "snapshot io: {m}"),
            SnapshotError::NotADirectory(p) => write!(f, "snapshot: {p} is not a directory"),
        }
    }
}

impl std::error::Error for SnapshotError {}

fn io<T>(r: std::io::Result<T>) -> Result<T, SnapshotError> {
    r.map_err(|e| SnapshotError::Io(e.to_string()))
}

/// The tree hash of a set of entries: a blob digest per file, then a digest of
/// the sorted `(path, mode, blob)` tuples. Ordering is imposed here, so two
/// trees with the same content hash the same regardless of walk order.
pub fn tree_hash(entries: &[Entry]) -> String {
    let mut blobs: Vec<String> = entries
        .iter()
        .map(|e| format!("{}\0{:o}\0{}", e.path, e.mode, sha256_hex(&e.bytes)))
        .collect();
    blobs.sort();
    sha256_hex(blobs.join("\n").as_bytes())
}

/// Capture the exact tree under `dir`.
pub fn capture(dir: &Path) -> Result<Snapshot, SnapshotError> {
    if !dir.is_dir() {
        return Err(SnapshotError::NotADirectory(dir.display().to_string()));
    }
    let mut entries = Vec::new();
    walk(dir, dir, &mut entries)?;
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let hash = tree_hash(&entries);
    Ok(Snapshot {
        root: dir.to_path_buf(),
        entries,
        hash,
    })
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<Entry>) -> Result<(), SnapshotError> {
    let read = io(std::fs::read_dir(dir))?;
    for entry in read {
        let entry = io(entry)?;
        let path = entry.path();
        let meta = io(entry.metadata())?;
        if meta.is_dir() {
            walk(root, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| SnapshotError::Io(e.to_string()))?
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = io(std::fs::read(&path))?;
            let mode = mode_of(&meta);
            out.push(Entry {
                path: rel,
                mode,
                bytes,
            });
        }
        // Symlinks and special files are not part of a tree snapshot.
    }
    Ok(())
}

#[cfg(unix)]
fn mode_of(meta: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o777
}

#[cfg(not(unix))]
fn mode_of(_meta: &std::fs::Metadata) -> u32 {
    0
}

/// Restore `dir` to exactly the snapshot tree: every recorded file written
/// with its bytes and mode, every unrecorded file removed.
pub fn revert(dir: &Path, snapshot: &Snapshot) -> Result<(), SnapshotError> {
    let wanted: BTreeMap<&str, &Entry> = snapshot
        .entries
        .iter()
        .map(|e| (e.path.as_str(), e))
        .collect();

    // Remove files that are not in the snapshot.
    let mut existing = Vec::new();
    collect_existing(dir, dir, &mut existing)?;
    for rel in &existing {
        if !wanted.contains_key(rel.as_str()) {
            io(std::fs::remove_file(dir.join(rel)))?;
        }
    }

    // Write (or overwrite) every recorded file.
    for entry in &snapshot.entries {
        let dest = dir.join(&entry.path);
        if let Some(parent) = dest.parent() {
            io(std::fs::create_dir_all(parent))?;
        }
        io(std::fs::write(&dest, &entry.bytes))?;
        set_mode(&dest, entry.mode)?;
    }

    // Drop directories that became empty (empty dirs are not tracked).
    prune_empty_dirs(dir, true)?;
    Ok(())
}

fn collect_existing(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), SnapshotError> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in io(std::fs::read_dir(dir))? {
        let entry = io(entry)?;
        let path = entry.path();
        let meta = io(entry.metadata())?;
        if meta.is_dir() {
            collect_existing(root, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| SnapshotError::Io(e.to_string()))?
                .to_string_lossy()
                .replace('\\', "/");
            out.push(rel);
        }
    }
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), SnapshotError> {
    use std::os::unix::fs::PermissionsExt;
    io(std::fs::set_permissions(
        path,
        std::fs::Permissions::from_mode(mode),
    ))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<(), SnapshotError> {
    Ok(())
}

fn prune_empty_dirs(dir: &Path, keep_root: bool) -> Result<bool, SnapshotError> {
    let mut empty = true;
    for entry in io(std::fs::read_dir(dir))? {
        let entry = io(entry)?;
        let path = entry.path();
        if io(entry.metadata())?.is_dir() {
            if !prune_empty_dirs(&path, false)? {
                empty = false;
            }
        } else {
            empty = false;
        }
    }
    if empty && !keep_root {
        io(std::fs::remove_dir(dir))?;
    }
    Ok(empty)
}

/// True when `dir` is byte-for-byte the snapshot tree.
pub fn matches(dir: &Path, snapshot: &Snapshot) -> Result<bool, SnapshotError> {
    Ok(capture(dir)?.hash == snapshot.hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(label: &str) -> PathBuf {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p =
            std::env::temp_dir().join(format!("intent-snap-{label}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn write(dir: &Path, rel: &str, bytes: &[u8]) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    #[test]
    fn revert_restores_the_exact_tree_hash() {
        let dir = tmp("exact");
        write(&dir, "a.txt", b"hello\n");
        write(&dir, "sub/b.txt", b"world\n");
        let snapshot = capture(&dir).unwrap();

        // Mutate a byte and add an extra file; the tree hash must notice.
        write(&dir, "a.txt", b"hullo\n");
        write(&dir, "extra.txt", b"extra\n");
        assert_ne!(capture(&dir).unwrap().hash, snapshot.hash);

        revert(&dir, &snapshot).unwrap();
        assert_eq!(capture(&dir).unwrap().hash, snapshot.hash);
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"hello\n");
        assert!(!dir.join("extra.txt").exists(), "extra file removed");
    }

    #[test]
    fn hash_is_order_independent_but_content_sensitive() {
        let a = Entry {
            path: "a".into(),
            mode: 0o644,
            bytes: b"x".to_vec(),
        };
        let b = Entry {
            path: "b".into(),
            mode: 0o644,
            bytes: b"y".to_vec(),
        };
        assert_eq!(
            tree_hash(&[a.clone(), b.clone()]),
            tree_hash(&[b, a.clone()])
        );
        let mut changed = a;
        changed.bytes = b"z".to_vec();
        assert_ne!(
            tree_hash(&[changed]),
            tree_hash(&[Entry {
                path: "a".into(),
                mode: 0o644,
                bytes: b"x".to_vec(),
            }])
        );
    }
}
