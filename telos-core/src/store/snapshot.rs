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

/// Digest-only descriptor for a regular file in the existing snapshot tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDescriptor {
    pub path: String,
    pub mode: u32,
    pub size: usize,
    pub sha256: String,
}

/// Snapshot transfer receipt. No durable store or network service is created here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RestoreReceipt {
    pub objects_fetched: usize,
    pub bytes_fetched: usize,
    pub files_written: usize,
    pub bytes_written: usize,
}

impl Snapshot {
    /// Export digest-only metadata without introducing a second tree identity.
    pub fn descriptors(&self) -> Vec<FileDescriptor> {
        self.entries
            .iter()
            .map(|entry| FileDescriptor {
                path: entry.path.clone(),
                mode: entry.mode,
                size: entry.bytes.len(),
                sha256: sha256_hex(&entry.bytes),
            })
            .collect()
    }
}

/// Restore an approved digest-pinned snapshot into a new private workspace.
/// Fetch each distinct object once and write independent mutable files (never
/// hardlink a writable agent workspace to a shared cache). The caller owns
/// transport authorization/response limits and must control the destination
/// parent exclusively. Failure removes the created workspace; no existing
/// directory is overwritten. The memory bound is one object plus metadata.
#[cfg(unix)]
pub fn restore_verified<F>(
    dir: &Path,
    descriptors: &[FileDescriptor],
    expected_tree_hash: &str,
    max_object: usize,
    max_output: usize,
    mut fetch: F,
) -> Result<RestoreReceipt, SnapshotError>
where
    F: FnMut(&str, usize) -> Result<Vec<u8>, SnapshotError>,
{
    use std::collections::BTreeSet;
    use std::io::Write;
    let refuse = |message: &str| SnapshotError::Io(message.to_owned());
    let mut paths = BTreeSet::new();
    let mut tuples = Vec::with_capacity(descriptors.len());
    let mut groups: BTreeMap<&str, Vec<&FileDescriptor>> = BTreeMap::new();
    let mut total = 0usize;
    for entry in descriptors {
        if entry.path.is_empty()
            || entry.path.len() > 4096
            || entry.path.contains('\\')
            || entry.path.chars().any(char::is_control)
            || entry
                .path
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..")
            || entry.mode > 0o777
            || entry.sha256.len() != 64
            || !entry
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || !paths.insert(entry.path.as_str())
        {
            return Err(refuse("invalid snapshot descriptor"));
        }
        if entry.size > max_object {
            return Err(refuse("snapshot object too large"));
        }
        total = total
            .checked_add(entry.size)
            .filter(|n| *n <= max_output)
            .ok_or_else(|| refuse("snapshot output budget exceeded"))?;
        tuples.push(format!(
            "{}\0{:o}\0{}",
            entry.path, entry.mode, entry.sha256
        ));
        let group = groups.entry(&entry.sha256).or_default();
        if group.first().is_some_and(|first| first.size != entry.size) {
            return Err(refuse("contradictory snapshot object sizes"));
        }
        group.push(entry);
    }
    for path in &paths {
        for (position, _) in path.match_indices('/') {
            if paths.contains(&path[..position]) {
                return Err(refuse("snapshot file/directory collision"));
            }
        }
    }
    tuples.sort();
    if sha256_hex(tuples.join("\n").as_bytes()) != expected_tree_hash {
        return Err(refuse("snapshot root mismatch"));
    }
    use std::os::unix::fs::DirBuilderExt;
    io(std::fs::DirBuilder::new().mode(0o700).create(dir))?;
    let result = (|| {
        let mut receipt = RestoreReceipt::default();
        for (digest, entries) in groups {
            let bytes = fetch(digest, entries[0].size)?;
            if bytes.len() != entries[0].size || sha256_hex(&bytes) != digest {
                return Err(refuse("snapshot content mismatch"));
            }
            receipt.objects_fetched += 1;
            receipt.bytes_fetched += bytes.len();
            for entry in entries {
                let dest = dir.join(&entry.path);
                if let Some(parent) = dest.parent() {
                    io(std::fs::create_dir_all(parent))?;
                }
                let mut file = io(std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&dest))?;
                io(file.write_all(&bytes))?;
                set_mode(&dest, entry.mode)?;
                receipt.files_written += 1;
                receipt.bytes_written += bytes.len();
            }
        }
        Ok(receipt)
    })();
    if result.is_err() {
        io(std::fs::remove_dir_all(dir))?;
    }
    result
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
    #[cfg(unix)]
    #[test]
    fn transfer_restores_exact_tree_with_one_fetch_per_digest() {
        let source = tmp("transfer-source");
        for i in 0..64 {
            write(&source, &format!("p/{i}"), b"shared bytes");
        }
        let snapshot = capture(&source).unwrap();
        let parent = tmp("transfer-target");
        let target = parent.join("new");
        let mut calls = 0;
        let receipt = restore_verified(
            &target,
            &snapshot.descriptors(),
            &snapshot.hash,
            64,
            4096,
            |_, _| {
                calls += 1;
                Ok(b"shared bytes".to_vec())
            },
        )
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(receipt.files_written, 64);
        assert_eq!(receipt.objects_fetched, 1);
        assert_eq!(receipt.bytes_fetched, 12);
        assert_eq!(capture(&target).unwrap().hash, snapshot.hash);
        write(&target, "p/0", b"changed");
        assert_eq!(std::fs::read(target.join("p/1")).unwrap(), b"shared bytes");
        assert!(restore_verified(
            &target,
            &snapshot.descriptors(),
            &snapshot.hash,
            64,
            4096,
            |_, _| unreachable!()
        )
        .is_err());
        std::fs::remove_dir_all(source).unwrap();
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn transfer_rejects_wrong_root_bytes_path_and_budget() {
        let source = tmp("transfer-bad-source");
        write(&source, "a", b"abc");
        let snapshot = capture(&source).unwrap();
        let parent = tmp("transfer-bad-target");
        let dest = parent.join("new");
        let desc = snapshot.descriptors();
        assert!(restore_verified(&dest, &desc, "bad-root", 3, 3, |_, _| unreachable!()).is_err());
        assert!(
            restore_verified(&dest, &desc, &snapshot.hash, 2, 3, |_, _| unreachable!()).is_err()
        );
        assert!(
            restore_verified(&dest, &desc, &snapshot.hash, 3, 3, |_, _| Ok(
                b"xyz".to_vec()
            ))
            .is_err()
        );
        assert!(!dest.exists());
        let mut bad = desc;
        bad[0].path = "../escape".into();
        assert!(
            restore_verified(&dest, &bad, &snapshot.hash, 3, 3, |_, _| unreachable!()).is_err()
        );
        assert!(!dest.exists());
        std::fs::remove_dir_all(source).unwrap();
        std::fs::remove_dir_all(parent).unwrap();
    }
}
