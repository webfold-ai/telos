//! Deadline-bounded filesystem transfers for the control runner.
//!
//! Split out of `controls.rs` so each file stays under the project line cap.
//! Every read, write and copy moves a bounded number of bytes per step and
//! checks the whole-invocation deadline between steps, so one oversized file
//! cannot outrun the ceiling.

use anyhow::{bail, Context, Result};
use telos_core::store::hash::Sha256;
use telos_core::store::to_hex;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// Trees never copied into a throwaway control root. Links under these names
/// are still audited for escapes (see `copy_tree`).
const SKIP_DIRS: &[&str] = &["target", ".git", ".lake"];

static NEXT_DISPOSABLE: AtomicU64 = AtomicU64::new(0);

/// Allocate a fresh, EMPTY disposable directory under `base`, checking the
/// whole-invocation deadline before every attempt. `Ok(None)` means the
/// deadline was reached before a directory could be created. The caller owns
/// the directory (and its removal); the pid plus a process-local serial make
/// the name collision-free for concurrent controls.
///
/// This is the shared allocation instrument for both the single-recipe
/// `Throwaway` and the group `ShardRoot`: same deadline semantics, same
/// naming, one implementation.
pub(crate) fn allocate_disposable(
    base: &Path,
    label: &str,
    deadline: Instant,
) -> Result<Option<PathBuf>> {
    let safe = label
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect::<String>();
    for _ in 0..64 {
        if Instant::now() >= deadline {
            return Ok(None);
        }
        let serial = NEXT_DISPOSABLE.fetch_add(1, Ordering::Relaxed);
        let path = base.join(format!(
            "intent-control-{}-{serial}-{safe}",
            std::process::id()
        ));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(Some(path)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error).with_context(|| format!("create {}", path.display())),
        }
    }
    bail!(
        "could not allocate a throwaway control directory under {}",
        base.display()
    )
}

/// Bytes moved per chunk while copying or snapshotting, so a slow or very large
/// file transfer is interruptible at the whole-invocation deadline.
pub(crate) const COPY_CHUNK_BYTES: usize = 8 * 1024 * 1024;

/// Copy `from` to `to` in bounded chunks, returning `false` if the deadline is
/// reached mid-copy.
pub(crate) fn copy_file_bounded(from: &Path, to: &Path, deadline: Instant) -> Result<bool> {
    let mut input = fs::File::open(from).with_context(|| format!("open {}", from.display()))?;
    let mut output = fs::File::create(to).with_context(|| format!("create {}", to.display()))?;
    let mut buffer = vec![0u8; COPY_CHUNK_BYTES];
    loop {
        if Instant::now() >= deadline {
            return Ok(false);
        }
        let read = input
            .read(&mut buffer)
            .with_context(|| format!("read {}", from.display()))?;
        if read == 0 {
            return Ok(true);
        }
        output
            .write_all(&buffer[..read])
            .with_context(|| format!("write {}", to.display()))?;
    }
}

/// Recursively copy `source` into `destination`, checking the deadline before
/// every entry and every file chunk. Returns `false` if the deadline is reached.
pub(crate) fn copy_tree(
    source: &Path,
    destination: &Path,
    root: &Path,
    deadline: Instant,
) -> Result<bool> {
    if Instant::now() >= deadline {
        return Ok(false);
    }
    fs::create_dir_all(destination).with_context(|| format!("create {}", destination.display()))?;
    for entry in
        fs::read_dir(source).with_context(|| format!("read directory {}", source.display()))?
    {
        if Instant::now() >= deadline {
            return Ok(false);
        }
        let entry = entry.with_context(|| format!("read entry in {}", source.display()))?;
        let name = entry.file_name();
        let skip = SKIP_DIRS.iter().any(|skip| name.to_string_lossy() == *skip);
        let file_type = entry
            .file_type()
            .with_context(|| format!("stat {}", entry.path().display()))?;

        // Audit every link before the skip list: silently dropping a symlink
        // that escapes the tree would make the copy diverge from the source and
        // can leave a fixture testing the production tree by absolute path.
        if file_type.is_symlink() {
            let resolved = entry.path().canonicalize().with_context(|| {
                format!(
                    "resolve symlink {} (broken or inaccessible links are refused)",
                    entry.path().display()
                )
            })?;
            if !resolved.starts_with(root) {
                bail!(
                    "refusing to copy {}: symlink escapes the source tree to `{}` \
                     (a dropped link could silently test production source)",
                    entry.path().display(),
                    resolved.display()
                );
            }
            if skip {
                continue;
            }
            let link_target = fs::read_link(entry.path())
                .with_context(|| format!("read symlink {}", entry.path().display()))?;
            // An absolute link recreated verbatim would resolve back into the
            // production tree rather than the throwaway copy.
            if link_target.is_absolute() {
                bail!(
                    "refusing to copy absolute symlink {} -> `{}`; it would resolve into \
                     production source, not the copy",
                    entry.path().display(),
                    link_target.display()
                );
            }
            #[cfg(unix)]
            std::os::unix::fs::symlink(&link_target, destination.join(&name))
                .with_context(|| format!("recreate symlink {}", entry.path().display()))?;
            continue;
        }

        if skip {
            continue;
        }
        let target = destination.join(&name);
        if file_type.is_dir() {
            if !copy_tree(&entry.path(), &target, root, deadline)? {
                return Ok(false);
            }
        } else if file_type.is_file() && !copy_file_bounded(&entry.path(), &target, deadline)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Read `path` in bounded chunks, checking the whole-invocation deadline before
/// every chunk. Returns `None` (having consumed nothing further) when the
/// deadline is reached, so an oversized single file cannot outrun the ceiling.
pub(crate) fn read_file_bounded(
    path: &Path,
    deadline: Instant,
    chunk: usize,
) -> Result<Option<Vec<u8>>> {
    let mut file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut data = Vec::new();
    let mut buffer = vec![0u8; chunk.max(1)];
    loop {
        if Instant::now() >= deadline {
            return Ok(None);
        }
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("read {}", path.display()))?;
        if read == 0 {
            return Ok(Some(data));
        }
        data.extend_from_slice(&buffer[..read]);
    }
}

/// Write `bytes` to `path` in bounded chunks, checking the whole-invocation
/// deadline before every chunk. Returns `false` when the deadline is reached
/// mid-write, leaving the (truncated) file for the next restore attempt.
pub(crate) fn write_file_bounded(
    path: &Path,
    bytes: &[u8],
    deadline: Instant,
    chunk: usize,
) -> Result<bool> {
    let mut file = fs::File::create(path).with_context(|| format!("create {}", path.display()))?;
    let step = chunk.max(1);
    let mut written = 0;
    while written < bytes.len() {
        if Instant::now() >= deadline {
            return Ok(false);
        }
        let end = (written + step).min(bytes.len());
        file.write_all(&bytes[written..end])
            .with_context(|| format!("write {}", path.display()))?;
        written = end;
    }
    Ok(true)
}

/// The runner's own per-stage stdout/stderr directory, created inside the
/// prepared shard. Named here so the pristine manifest and the changed-source
/// receipt exclude it by NAME rather than by accident.
pub(crate) const LOG_DIR_NAME: &str = ".intent-control-logs";

/// SHA-256 of a file's bytes, read in bounded chunks and honoured against the
/// whole-invocation deadline. `None` means the deadline was reached before the
/// digest completed; the file was consumed only so far.
pub(crate) fn hash_file_bounded(path: &Path, deadline: Instant) -> Result<Option<String>> {
    let mut file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; COPY_CHUNK_BYTES];
    loop {
        if Instant::now() >= deadline {
            return Ok(None);
        }
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("read {}", path.display()))?;
        if read == 0 {
            return Ok(Some(to_hex(&hasher.finalize())));
        }
        hasher.update(&buffer[..read]);
    }
}

/// A relative, `/`-separated manifest key for `path` under `root`.
fn relative_key(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// SHA-256 MANIFEST of every regular file (and recreated symlink) under `root`,
/// keyed by its relative path. Every path equal to or below an entry of
/// `excluded` is skipped by NAME — those are the runner's GENERATED RESOURCES,
/// never recipe output. Entries are visited with `lstat` so a symlink is hashed
/// as its link target and never followed out of the tree. `None` means the
/// deadline was reached before the manifest completed.
pub(crate) fn hash_tree(
    root: &Path,
    excluded: &[PathBuf],
    deadline: Instant,
) -> Result<Option<BTreeMap<String, String>>> {
    let mut manifest = BTreeMap::new();
    if !walk_hash(root, root, excluded, deadline, &mut manifest)? {
        return Ok(None);
    }
    Ok(Some(manifest))
}

fn walk_hash(
    root: &Path,
    dir: &Path,
    excluded: &[PathBuf],
    deadline: Instant,
    out: &mut BTreeMap<String, String>,
) -> Result<bool> {
    if Instant::now() >= deadline {
        return Ok(false);
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        // A directory that does not exist yet contributes nothing.
        Err(_) => return Ok(true),
    };
    for entry in entries {
        if Instant::now() >= deadline {
            return Ok(false);
        }
        let entry = entry.with_context(|| format!("read entry in {}", dir.display()))?;
        let path = entry.path();
        if excluded
            .iter()
            .any(|excluded| path == *excluded || path.starts_with(excluded))
        {
            continue;
        }
        let file_type = entry
            .file_type()
            .with_context(|| format!("stat {}", path.display()))?;
        if file_type.is_symlink() {
            let link =
                fs::read_link(&path).with_context(|| format!("read link {}", path.display()))?;
            let digest =
                telos_core::store::sha256_hex(format!("link:{}", link.display()).as_bytes());
            out.insert(relative_key(root, &path), digest);
        } else if file_type.is_dir() {
            if !walk_hash(root, &path, excluded, deadline, out)? {
                return Ok(false);
            }
        } else if file_type.is_file() {
            match hash_file_bounded(&path, deadline)? {
                Some(digest) => {
                    out.insert(relative_key(root, &path), digest);
                }
                None => return Ok(false),
            }
        }
    }
    Ok(true)
}

/// A digest of the private target's COMPILED ARTIFACTS, plus the per-artifact
/// digests that produced it. Only files that could be a produced executable or
/// library (executable bit, or a compiled-library extension) are digested; the
/// target's volatile bookkeeping (`.fingerprint`, `incremental`, `.d`, `.json`)
/// is not a binary and cannot witness a recompile.
#[derive(Debug, Clone)]
pub(crate) struct ArtifactDigest {
    pub digest: String,
    pub files: BTreeMap<String, String>,
}

impl ArtifactDigest {
    fn empty() -> Self {
        Self {
            digest: telos_core::store::sha256_hex(b""),
            files: BTreeMap::new(),
        }
    }
}

/// Digest the compiled artifacts under `target`. `None` means the deadline was
/// reached before the walk completed. A missing target is an empty digest, not
/// an error: a shard whose baseline compiled nothing has no artifact to witness.
pub(crate) fn artifact_digest(target: &Path, deadline: Instant) -> Result<Option<ArtifactDigest>> {
    if !target.is_dir() {
        return Ok(Some(ArtifactDigest::empty()));
    }
    let mut files = BTreeMap::new();
    if !walk_artifacts(target, target, deadline, &mut files)? {
        return Ok(None);
    }
    let mut canonical = String::new();
    for (path, digest) in &files {
        canonical.push_str(path);
        canonical.push('\0');
        canonical.push_str(digest);
        canonical.push('\n');
    }
    Ok(Some(ArtifactDigest {
        digest: telos_core::store::sha256_hex(canonical.as_bytes()),
        files,
    }))
}

fn walk_artifacts(
    root: &Path,
    dir: &Path,
    deadline: Instant,
    out: &mut BTreeMap<String, String>,
) -> Result<bool> {
    if Instant::now() >= deadline {
        return Ok(false);
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return Ok(true),
    };
    for entry in entries {
        if Instant::now() >= deadline {
            return Ok(false);
        }
        let entry = entry.with_context(|| format!("read entry in {}", dir.display()))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .with_context(|| format!("stat {}", path.display()))?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if !walk_artifacts(root, &path, deadline, out)? {
                return Ok(false);
            }
        } else if file_type.is_file() && is_compiled_artifact(&path) {
            match hash_file_bounded(&path, deadline)? {
                Some(digest) => {
                    out.insert(relative_key(root, &path), digest);
                }
                None => return Ok(false),
            }
        }
    }
    Ok(true)
}

/// Could this file be a produced executable or library? Cargo's test and bin
/// artifacts are extensionless executables; libraries carry a compiled-library
/// extension. Bookkeeping files are explicitly not artifacts.
fn is_compiled_artifact(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    if matches!(
        extension,
        "rlib" | "rmeta" | "so" | "dylib" | "dll" | "a" | "wasm"
    ) {
        return true;
    }
    if !extension.is_empty() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = path.metadata() {
            return metadata.is_file() && (metadata.permissions().mode() & 0o111) != 0;
        }
    }
    false
}

/// Advance `path`'s mtime STRICTLY FORWARD (into the future) and report whether
/// the advance held. A mutated file whose mtime is not newer than the artifact
/// built from the previous bytes lets mtime-based staleness detection skip the
/// rebuild; advancing it strictly forward is the precondition for witnessing a
/// recompile rather than a cache hit.
pub(crate) fn advance_mtime_strictly_forward(path: &Path, step_secs: u64) -> Result<bool> {
    let before = fs::metadata(path)
        .with_context(|| format!("stat {}", path.display()))?
        .modified()
        .with_context(|| format!("read mtime {}", path.display()))?;
    let when = SystemTime::now() + Duration::from_secs(step_secs.max(1));
    let file = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .with_context(|| format!("open {} for mtime", path.display()))?;
    file.set_modified(when)
        .with_context(|| format!("set mtime on {}", path.display()))?;
    drop(file);
    let after = fs::metadata(path)
        .with_context(|| format!("stat {}", path.display()))?
        .modified()
        .with_context(|| format!("read mtime {}", path.display()))?;
    Ok(after > before)
}
