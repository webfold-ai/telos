//! A tiny durable home for a **derived**, rebuildable store: one `iotadb-log`
//! file, replayed on open.
//!
//! This replaces the SQLite files that the stats store and the memory index used
//! to keep. Both are derived (every run can rebuild them from authoritative
//! events or files), so the store only needs three things: an atomic append, a
//! fresh start, and a rewrite that keeps live records only. No SQLite is linked
//! (RUSTSEC-2026-0459); the framing, torn-tail recovery and fsync policy are
//! `iotadb-log`'s, the same crate `telos-harness` stores keyed harnesses in.
//!
//! Idleness (what `VACUUM` needed an exclusive SQLite lock for) is an advisory
//! `flock` on the data file: every open holds it shared, a rewrite needs it
//! exclusive. It is advisory, so "no process that ignores `flock` has the file
//! open" stays an operator precondition, as it was.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iotadb_log::{FileWriter, FsyncPolicy, Log};

/// Largest payload one record carries. `iotadb-log` allows 1 GiB per frame; the
/// rewrite chunks far below it so a large store never meets that cap.
pub const CHUNK_BYTES: usize = 32 * 1024 * 1024;

/// The advisory lock held on a log file for as long as it is open.
pub struct FileLock {
    file: File,
}

fn flock(file: &File, op: libc::c_int) -> io::Result<()> {
    // SAFETY: `flock` takes a valid fd owned by `file` and an operation flag; it
    // has no memory-safety preconditions beyond the fd being open.
    let rc = unsafe { libc::flock(file.as_raw_fd(), op) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

impl FileLock {
    /// A shared lock, refused (not waited for) when a rewrite holds it exclusive.
    pub fn shared(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        flock(&file, libc::LOCK_SH | libc::LOCK_NB)?;
        Ok(Self { file })
    }

    /// An exclusive lock, retried for `timeout` and then refused with the OS
    /// error. Granted only when no other handle holds the file.
    pub fn exclusive(path: &Path, timeout: Duration) -> io::Result<Self> {
        let file = File::open(path)?;
        let start = Instant::now();
        loop {
            match flock(&file, libc::LOCK_EX | libc::LOCK_NB) {
                Ok(()) => return Ok(Self { file }),
                Err(error) => {
                    if start.elapsed() >= timeout {
                        return Err(error);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = flock(&self.file, libc::LOCK_UN);
    }
}

/// One log file (or nothing, for an in-memory store).
pub struct DerivedLog {
    path: Option<PathBuf>,
    log: Option<Log<FileWriter>>,
    lock: Option<FileLock>,
    read_only: bool,
}

fn io_err(path: &Path, what: &str, e: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("{what} {}: {e}", path.display()))
}

fn open_log(path: &Path) -> io::Result<Log<FileWriter>> {
    let writer = FileWriter::open_append(path)?;
    let (log, report) = Log::open(writer, path.to_path_buf(), FsyncPolicy::EveryRecord)?;
    if report.bytes_dropped > 0 {
        // Reported, not swallowed: a torn tail means a write was interrupted.
        eprintln!(
            "telos-core: recovered {} (dropped {} bytes of torn tail)",
            path.display(),
            report.bytes_dropped
        );
    }
    Ok(log)
}

/// Every record payload in a log file, in order, without taking any lock. A
/// missing file reads as empty.
pub fn read_records(path: &Path) -> io::Result<Vec<Vec<u8>>> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let log = open_log(path)?;
    let mut out = Vec::new();
    for rec in log.read_from(0) {
        let rec = rec.map_err(|e| io_err(path, "corrupt record in", format!("{e:?}")))?;
        out.push(rec.payload);
    }
    Ok(out)
}

impl DerivedLog {
    /// A store with no file: appends are accepted and dropped.
    pub fn memory() -> Self {
        Self {
            path: None,
            log: None,
            lock: None,
            read_only: false,
        }
    }

    /// Open (creating when `read_only` is false) the log at `path`, take the
    /// shared lock, and return its records for replay.
    pub fn open(path: &Path, read_only: bool) -> io::Result<(Self, Vec<Vec<u8>>)> {
        if read_only {
            if !path.is_file() {
                return Err(io_err(path, "no store at", "file does not exist"));
            }
        } else if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        if !read_only && !path.exists() {
            OpenOptions::new().create(true).append(true).open(path)?;
        }
        let lock = FileLock::shared(path)
            .map_err(|e| io_err(path, "store is being reclaimed or locked:", e))?;
        let log = open_log(path)?;
        let mut records = Vec::new();
        for rec in log.read_from(0) {
            let rec = rec.map_err(|e| io_err(path, "corrupt record in", format!("{e:?}")))?;
            records.push(rec.payload);
        }
        Ok((
            Self {
                path: Some(path.to_path_buf()),
                log: Some(log),
                lock: Some(lock),
                read_only,
            },
            records,
        ))
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Append one record and make it durable.
    pub fn append(&mut self, payload: &[u8]) -> io::Result<()> {
        if self.read_only {
            return Err(io::Error::other("store was opened read-only"));
        }
        if let (Some(log), Some(path)) = (self.log.as_mut(), self.path.as_ref()) {
            log.append(payload)
                .map_err(|e| io_err(path, "append to", e))?;
            log.sync().map_err(|e| io_err(path, "sync", e))?;
        }
        Ok(())
    }

    /// The file's size in bytes; `0` for an in-memory store.
    pub fn file_bytes(&self) -> u64 {
        self.path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0)
    }

    /// Start the file over, empty.
    pub fn truncate(&mut self) -> io::Result<()> {
        self.rewrite(std::iter::empty())
    }

    /// Replace the file with exactly `records`: written to a sibling, fsynced,
    /// then renamed over the original, so a crash leaves the old file or the new
    /// one and never a mix. The open lock follows to the new file.
    pub fn rewrite(&mut self, records: impl Iterator<Item = Vec<u8>>) -> io::Result<()> {
        if self.read_only {
            return Err(io::Error::other("store was opened read-only"));
        }
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        rewrite_file(&path, records)?;
        self.log = None;
        self.lock = None;
        self.log = Some(open_log(&path)?);
        self.lock = Some(FileLock::shared(&path)?);
        Ok(())
    }
}

/// Write `records` to a sibling of `path` and rename it over `path`.
pub fn rewrite_file(path: &Path, records: impl Iterator<Item = Vec<u8>>) -> io::Result<()> {
    let tmp = path.with_extension("rewrite");
    let _ = std::fs::remove_file(&tmp);
    {
        let mut log = open_log(&tmp)?;
        for record in records {
            log.append(&record).map_err(|e| io_err(&tmp, "append to", e))?;
        }
        log.sync().map_err(|e| io_err(&tmp, "sync", e))?;
    }
    std::fs::rename(&tmp, path)?;
    if let Some(parent) = path.parent() {
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}
