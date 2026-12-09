//! INT-STOR-T3 (`docs/reviews/opencode-storage-postmortem.md` §2, row T3) — the
//! per-workstream scratch reservation and the receipt-time collector.
//!
//! The scratch half of [`crate::fleet`]: the parent module holds the state
//! file's read/write half (the closed-schema parser, the atomic save, the
//! cross-task invariants) and this module holds what a copy may reserve and
//! what a receipt discharges — the quota, the reservation taken *before* the
//! first copy, the collector that empties the workstream's entry at the
//! receipt, and the settlement `FleetState::save` calls on the mandatory write
//! path. Split out of `fleet.rs` for the line budget; every `pub` item here is
//! re-exported by the parent, so its path there is unchanged by the split.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{
    check_absolute, FleetState, StateError, TaskState, LAUNCH_MIN_FREE_DISK_BYTES,
    LAUNCH_MIN_FREE_INODES,
};
use crate::host::{
    reserve_spendable, Completeness, Field, FsStat, HostStatVfs, Refusal, Source, StatVfs,
};

impl FleetState {
    /// Discharge every returned task's scratch: the settlement half of the
    /// reservation rule, and what [`save`](Self::save) calls. A `receipt` with no
    /// `scratch` wrote no copy and a `scratch` with no `receipt` is work in flight;
    /// neither costs a syscall, and a scratch that survives refuses. Cost: O(R) in
    /// the returned tasks that name a scratch, one `collect` and one `statvfs(2)`
    /// each.
    pub fn settle_receipts(&self) -> Result<Vec<ScratchSettlement>, StateError> {
        let mut out = Vec::new();
        for task in &self.tasks {
            let (Some(scratch), Some(receipt)) = (task.scratch.as_deref(), task.receipt.as_deref())
            else {
                continue;
            };
            let keep = [receipt.to_path_buf()];
            out.push(settle_scratch(
                &task.id,
                scratch,
                WORKSTREAM_QUOTA,
                &keep,
                &HostStatVfs,
            )?);
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// The return → integration half: a lease-holding task whose return carries a
// witness becomes `integrated`, and its scratch is discharged over it.
// ---------------------------------------------------------------------------

/// Release every lease-holding task whose record names a return whose witness
/// verifies. The task ids landed, in file order.
///
/// **A return is observed in two steps and this is the second.** The receipt
/// path is written into the task's record by whoever observed the return —
/// `intent_return`, which appends the durable `fleet_receipt` row
/// (`bin/telos-runtime-mcp/return_tool.rs:136`) — and this function is what *checks*
/// it and makes the transition. A path that is empty, relative, absent from
/// disk or unreadable is not a witness, and a task whose return carries no
/// witness is left exactly as it was: no field written, no file touched.
///
/// Three refusals, each carrying what it saw.
///
/// | the receipt path | refusal |
/// |---|---|
/// | empty | [`StateError::Io`] over the state file, `InvalidInput`: there is no path to name, so the refusal names the file and the task |
/// | relative | [`StateError::NotAbsolute`]: a witness resolved against a supervisor's working directory is a different file per directory (`fleet.rs:9-15`) |
/// | not on disk, or not readable | [`StateError::Io`] over the path, carrying the OS error |
///
/// The empty case is reachable from a caller rather than from the file:
/// `parse` refuses `receipt = ""` (`fleet.rs:862`) and `fold_ledger` accepts
/// `Some("")` on a receipt row without complaint
/// (`bin/telos-runtime-mcp/return_tool.rs:196-198`), so a return handed over the
/// ledger's own representation can carry nothing. A turn that ends `complete`
/// holding nothing is not a completion, and neither is a return holding no
/// receipt.
///
/// **The lease is released by the state transition; the generation is kept.**
/// [`TaskState::holds_lease`] is false for `Integrated` (`fleet.rs:157`), so
/// the slot is free, the owned paths are released and [`FleetState::active`]
/// falls — while `lease` still carries the generation the integration happened
/// at, which is what the `fleet_receipt` row is written with (`tick.rs:840`)
/// and what `reserve`'s "maximum over the whole file plus one" (`tick.rs:579`)
/// needs to keep this attempt distinguishable from the next. This is the
/// refused launch's own rule: it releases to `pending` and keeps its
/// generation (`tick.rs:760-767`).
///
/// Cost: one O(tasks) scan, then per returned task one `open(2)`; the
/// collection and its `statvfs(2)` are the caller's `save`, which discharges
/// the scratch on the same write (`fleet.rs:335`).
pub(super) fn integrate_returns(state: &mut FleetState) -> Result<Vec<String>, StateError> {
    let state_path = state.path.clone();
    let observed: Vec<(usize, String)> = state
        .tasks
        .iter()
        .enumerate()
        .filter(|(_, task)| task.state.holds_lease())
        .filter_map(|(index, task)| {
            task.receipt
                .as_ref()
                .map(|path| (index, path.to_string_lossy().into_owned()))
        })
        .collect();
    let mut landed = Vec::with_capacity(observed.len());
    for (index, receipt) in observed {
        let id = state.tasks[index].id.clone();
        // 1 · The witness names a path. Empty first, so the refusal below has a
        //     task to name and no path to pretend to.
        if receipt.trim().is_empty() {
            return Err(StateError::Io {
                path: state_path.clone(),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!(
                        "fleet_receipt: task `{id}` returned with an empty receipt: a return \
                         carrying no witness is not an integration"
                    ),
                ),
            });
        }
        let witness = PathBuf::from(&receipt);
        // 2 · Absolute, for the reason the state path is: one file per directory
        //     is not one file.
        check_absolute(&witness)?;
        // 3 · On disk and readable. `open(2)`, not `stat(2)`: a receipt nobody
        //     can read is not a receipt.
        fs::File::open(&witness).map_err(|source| StateError::Io {
            path: witness.clone(),
            source,
        })?;
        // 4 · The write, and the first byte of it. Every check is above this
        //     line, so a refusal has written nothing at all.
        let task = &mut state.tasks[index];
        task.state = TaskState::Integrated;
        task.receipt = Some(witness);
        landed.push(id);
    }
    Ok(landed)
}

// ---------------------------------------------------------------------------
// Scratch: the per-workstream reservation and the receipt-time collector
// (`docs/reviews/opencode-storage-postmortem.md` §2, row T3)
// ---------------------------------------------------------------------------

/// What one workstream reserves, and what may not be spent: the ceiling is on the
/// workstream because the workstream holds the copy (§2), and the protected
/// figures are the launch path's own floors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScratchQuota {
    /// Bytes reserved for this workstream's copy.
    pub bytes: u64,
    /// Inodes reserved for it.
    pub inodes: u64,
    /// Bytes that stay free whatever a workstream asks for.
    pub protected_bytes: u64,
    /// Inodes that stay free.
    pub protected_inodes: u64,
}

/// The workstream ceiling: 32 GiB and 250 000 inodes, reserved against what is
/// left after the launch path's floors. The bytes come from the largest copy on
/// record — a 26.4 GB `target/` over a 40 MB source tree (§2) — rounded up to the
/// next gibibyte; inodes are counted too because they are the figure that ran out
/// (btrfs metadata 85%, `df` 463G free, §1 M9). The lead owns both numbers.
pub const WORKSTREAM_QUOTA: ScratchQuota = ScratchQuota {
    bytes: 32 * 1024 * 1024 * 1024,
    inodes: 250_000,
    protected_bytes: LAUNCH_MIN_FREE_DISK_BYTES,
    protected_inodes: LAUNCH_MIN_FREE_INODES,
};

/// The closed set of reasons a scratch was not collected. The capacity refusals
/// are `crate::host`'s; what is here is what the host has no opinion on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScratchRefusal {
    /// The scratch names no workstream directory to collect into: fewer than two
    /// path components, or it exists and is not a directory. The collector empties
    /// an entry, and `/home` is not an entry.
    NotAWorkstream {
        /// The refused path.
        path: PathBuf,
    },
    /// The scratch is a symbolic link, which is never followed out of the root.
    Symlink {
        /// The refused path.
        path: PathBuf,
    },
    /// Scratch survived the collection: the receipt is refused rather than written
    /// over a tree that is still there.
    Survived {
        /// The task whose receipt this settles.
        task: String,
        /// The workstream's scratch entry.
        entry: PathBuf,
        /// What was still there.
        survivors: Vec<PathBuf>,
    },
}

impl fmt::Display for ScratchRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAWorkstream { path } => {
                write!(f, "not_a_workstream_scratch: {}", path.display())
            }
            Self::Symlink { path } => write!(f, "scratch_is_a_symlink: {}", path.display()),
            Self::Survived {
                task,
                entry,
                survivors,
            } => write!(
                f,
                "scratch_survived_receipt: task `{task}` left {} path(s) under `{}`",
                survivors.len(),
                entry.display()
            ),
        }
    }
}

/// The structural half of a scratch: an absolute path with at least two components
/// and no symbolic link at the entry. One `lstat(2)` and no capacity, so a
/// settlement checks a past reservation's shape without re-deciding it.
fn workstream_dir(entry: &Path) -> Result<PathBuf, StateError> {
    check_absolute(entry)?;
    let refused = |refusal: ScratchRefusal| Err(StateError::Scratch(refusal));
    let Some(root) = entry.parent().filter(|root| root.parent().is_some()) else {
        return refused(ScratchRefusal::NotAWorkstream {
            path: entry.to_path_buf(),
        });
    };
    // The entry's parent is the scratch root: the filesystem every reading here
    // is taken against. An entry that does not exist yet is the state a
    // reservation is taken in.
    let hold = || Ok(root.to_path_buf());
    match fs::symlink_metadata(entry) {
        Ok(meta) if meta.file_type().is_symlink() => refused(ScratchRefusal::Symlink {
            path: entry.to_path_buf(),
        }),
        Ok(meta) if !meta.is_dir() => refused(ScratchRefusal::NotAWorkstream {
            path: entry.to_path_buf(),
        }),
        Ok(_) => hold(),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => hold(),
        Err(source) => Err(StateError::Io {
            path: entry.to_path_buf(),
            source,
        }),
    }
}

/// Take one workstream's reservation **before its first copy**: read the
/// filesystem the scratch root sits on, refuse a ceiling that would break the
/// floors, and create the entry. Nothing is written when the reading refuses, so
/// a refused reservation leaves no directory behind and no copy can follow it.
/// Cost: one `statvfs(2)`, one `lstat(2)`, at most one `mkdir -p` chain.
pub fn reserve_scratch(
    entry: &Path,
    quota: &ScratchQuota,
    stat: &dyn StatVfs,
) -> Result<PathBuf, StateError> {
    let root = workstream_dir(entry)?;
    let reading = stat.statvfs(&root).map_err(|reason| {
        StateError::Host(Refusal::CapacityUnavailable {
            field: format!("scratch.{}.stat", root.display()),
            reason,
            source: Source::StatVfs(root.clone()).to_string(),
        })
    })?;
    reserve_spendable(
        &root.display().to_string(),
        &reading,
        quota.protected_bytes,
        quota.bytes,
        quota.protected_inodes,
        quota.inodes,
    )
    .map_err(StateError::Host)?;
    fs::create_dir_all(entry).map_err(|source| StateError::Io {
        path: entry.to_path_buf(),
        source,
    })?;
    Ok(entry.to_path_buf())
}

/// What one receipt discharged: the entries removed, and the reading taken *after*
/// the removal. The release is by evidence, so the evidence is carried here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScratchSettlement {
    /// The workstream's scratch entry.
    pub entry: PathBuf,
    /// Entries removed. Empty when this receipt had already discharged the entry.
    pub removed: Vec<PathBuf>,
    /// The ceiling reserved for this workstream.
    pub quota: ScratchQuota,
    /// `statvfs(2)` on the scratch root after the removal, with its source and
    /// instant. Never a bare number: an unreadable root is `Unknown`, not zero.
    pub stat: Field<FsStat>,
}

/// The top level of `entry`, as paths. An absent entry is the discharged state,
/// so a receipt is idempotent. Cost: one `readdir(3)`.
fn top_level(entry: &Path) -> Result<Vec<PathBuf>, StateError> {
    let io = |source| StateError::Io {
        path: entry.to_path_buf(),
        source,
    };
    let read = match fs::read_dir(entry) {
        Ok(read) => read,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(io(source)),
    };
    read.map(|child| child.map(|entry| entry.path()).map_err(io))
        .collect()
}

/// Collect one workstream's scratch at its receipt: remove every entry of `entry`
/// except those in `keep`, then **read the entry again** and refuse if anything
/// survived. The second read is the check and the removal is the collection, and
/// they are separate statements on purpose: a collector that removed nothing must
/// be caught by the read, and a reader that trusts the remover's own return value
/// cannot tell the two apart. `keep` is never deleted — a receipt and the small
/// files it cites are the evidence, and the copy is the only disposable thing.
///
/// Cost: O(entries) `lstat`/`unlink`/`rmtree` inside `entry` and nothing outside.
fn collect(task: &str, entry: &Path, keep: &[PathBuf]) -> Result<Vec<PathBuf>, StateError> {
    let io = |path: &Path, source| StateError::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut removed = Vec::new();
    for path in top_level(entry)? {
        if keep.iter().any(|kept| kept == &path) {
            continue;
        }
        let meta = fs::symlink_metadata(&path).map_err(|source| io(&path, source))?;
        if meta.is_dir() {
            fs::remove_dir_all(&path).map_err(|source| io(&path, source))?;
        } else {
            fs::remove_file(&path).map_err(|source| io(&path, source))?;
        }
        removed.push(path);
    }
    let survivors: Vec<PathBuf> = top_level(entry)?
        .into_iter()
        .filter(|path| !keep.iter().any(|kept| kept == path))
        .collect();
    if !survivors.is_empty() {
        return Err(StateError::Scratch(ScratchRefusal::Survived {
            task: task.to_string(),
            entry: entry.to_path_buf(),
            survivors,
        }));
    }
    Ok(removed)
}

/// Discharge one workstream: collect its scratch, then read the scratch root back
/// with `statvfs(2)` after the removal, so a settlement reports the filesystem the
/// copy left, and an unreadable root is `Unknown` rather than `0`.
pub fn settle_scratch(
    task: &str,
    entry: &Path,
    quota: ScratchQuota,
    keep: &[PathBuf],
    stat: &dyn StatVfs,
) -> Result<ScratchSettlement, StateError> {
    let root = workstream_dir(entry)?;
    let removed = collect(task, entry, keep)?;
    let at = SystemTime::now();
    let source = Source::StatVfs(root.clone());
    let reading = match stat.statvfs(&root) {
        Ok(value) => Field::known(value, Completeness::Complete, source, at),
        Err(reason) => Field::unknown(reason, source, at),
    };
    Ok(ScratchSettlement {
        entry: entry.to_path_buf(),
        removed,
        quota,
        stat: reading,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fleet::{check, tick, tick_with_ledger, FleetTask, LaunchRequest};
    use crate::fleet_ledger::{fold_ledger, Ledger};
    use telos_agent::eventlog::EventLog;

    /// A fixture root under the temp dir, named for the test so two unit tests
    /// in one process cannot collide, and removed on drop.
    struct Root(PathBuf);

    impl Root {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("intent-st1a-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("the fixture root");
            Self(path)
        }

        fn join(&self, tail: &str) -> PathBuf {
            self.0.join(tail)
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Two tasks: one lease-holding, one pending. `target_active = 2`, so a
    /// landed task's freed slot is visible as capacity in the same tick rather
    /// than being masked by the cap.
    fn two_tasks(root: &Root) -> String {
        format!(
            "[fleet]\ntarget_active = 2\nfloor_active = 1\ntick_ms = 15000\n\
             stale_after_secs = 900\nrefill = true\n\n\
             [[task]]\nid = \"t-returned\"\ndepends_on = []\n\
             owned_paths = [\"{}\"]\nbase_revision = \"af3ad9a\"\napproved = true\n\
             state = \"running\"\nlease = 4\n\
             receipt = \"{}\"\n\
             scratch = \"{}\"\n\n\
             [[task]]\nid = \"t-next\"\ndepends_on = []\n\
             owned_paths = [\"{}\"]\nbase_revision = \"af3ad9a\"\napproved = true\n\
             state = \"pending\"\nlease = 0\n",
            root.join("a.rs").display(),
            root.join("receipts/t-returned.json").display(),
            root.join("scratch/t-returned").display(),
            root.join("b.rs").display(),
        )
    }

    /// The task's own bytes in a state file, so a control can assert the
    /// transition reached the disk rather than only the in-memory copy.
    fn on_disk(state_path: &Path, id: &str) -> FleetTask {
        FleetState::load(state_path)
            .expect("the state file loads")
            .task(id)
            .expect("the task is in the file")
            .clone()
    }

    fn bytes(path: &Path) -> Vec<u8> {
        fs::read(path).expect("the state file is readable")
    }

    /// The landing half: a lease-holding task whose receipt names a readable
    /// file on disk becomes `integrated`, keeps its generation, has its scratch
    /// discharged, frees `active()`, and the freed slot is launchable in the
    /// same tick. The durable `fleet_receipt` row now has a non-test writer.
    #[test]
    fn fleet_return_with_a_witness_releases_the_lease_and_discharges_its_scratch() {
        let root = Root::new("witness");
        let receipt = root.join("receipts/t-returned.json");
        fs::create_dir_all(receipt.parent().expect("the receipts dir")).expect("the receipts dir");
        fs::write(&receipt, "{\"task\":\"t-returned\"}\n").expect("the receipt exists");
        let scratch = root.join("scratch/t-returned");
        fs::create_dir_all(scratch.join("target")).expect("the workstream scratch");
        fs::write(scratch.join("target/copy.bin"), b"disposable").expect("the copy");
        let state_path = root.join("fleet.toml");
        fs::write(&state_path, two_tasks(&root)).expect("the state file");
        let before = bytes(&state_path);

        let mut state = FleetState::load(&state_path).expect("the state file loads");
        assert_eq!(state.active(), 1, "the returned task holds the only lease");
        let log_path = root.join("events.jsonl");
        let mut log = EventLog::create(&log_path).expect("the ledger");
        let outcome = {
            let mut ledger = Ledger::new(&mut log);
            let mut launch = |_: &LaunchRequest| Ok(None);
            tick_with_ledger(&mut state, &mut launch, None, Some(&mut ledger))
                .expect("a witnessed return lands")
        };

        assert_eq!(outcome.integrated, ["t-returned"], "one task landed");
        assert_eq!(
            outcome.capacity, 2,
            "the landing freed the slot before capacity was read"
        );
        assert_eq!(
            outcome.active, 1,
            "only the task launched this tick holds a lease"
        );
        assert_eq!(
            outcome
                .launched
                .iter()
                .map(|l| l.task.as_str())
                .collect::<Vec<_>>(),
            ["t-next"],
            "the freed slot was filled in the same tick"
        );

        // On disk: integrated, the receipt recorded, the generation kept, the
        // scratch path still named.
        let task = on_disk(&state_path, "t-returned");
        assert_eq!(
            task.state,
            TaskState::Integrated,
            "the state file shows the landing"
        );
        assert_eq!(
            task.receipt.as_deref(),
            Some(receipt.as_path()),
            "the receipt is recorded"
        );
        assert_eq!(
            task.lease, 4,
            "the generation the landing happened at is kept"
        );
        assert_ne!(before, bytes(&state_path), "the file changed");

        // The scratch is discharged over the receipt, and the receipt is kept.
        assert!(!scratch.join("target").exists(), "the copy was collected");
        assert!(
            scratch.exists(),
            "the workstream entry itself is not removed"
        );
        assert!(receipt.exists(), "the receipt is the evidence and is kept");

        // `fold` no longer reports the returned task as lease-holding, and the
        // dependency gate sees a receipt.
        let verdict = check(&state_path).expect("the fold reads");
        assert!(
            verdict
                .refusals
                .iter()
                .all(|finding| finding.cause != crate::fleet::Cause::AcceptedWithoutReceipt),
            "an integrated task with a receipt is not a refusal: {:?}",
            verdict.refusals
        );

        // The durable row: the return is reconstructible from the log alone.
        let fold = fold_ledger(EventLog::open(&log_path).expect("reopen").events());
        let record = fold
            .record("t-returned")
            .expect("the landed task has a record");
        assert_eq!(
            record.receipt.as_deref(),
            Some(receipt.to_str().expect("utf-8")),
            "the receipt row was written by the tick that landed the task"
        );
    }

    /// The refusal half, over a path that exists in the file and nowhere else.
    #[test]
    fn fleet_return_naming_a_path_absent_from_disk_is_refused() {
        let root = Root::new("absent");
        let state_path = root.join("fleet.toml");
        fs::write(&state_path, two_tasks(&root)).expect("the state file");
        let before = bytes(&state_path);
        let mut state = FleetState::load(&state_path).expect("the state file loads");
        let active = state.active();
        assert_eq!(active, 1, "the task holds a lease before the return");

        let mut launch = |_: &LaunchRequest| Ok(None);
        let error = tick(&mut state, &mut launch).expect_err("a receipt naming nothing is refused");
        let StateError::Io { path, source } = &error else {
            panic!("an unreadable receipt is an Io refusal naming it, got {error}");
        };
        assert_eq!(
            path,
            &root.join("receipts/t-returned.json"),
            "the refusal names the receipt"
        );
        assert_eq!(source.kind(), std::io::ErrorKind::NotFound, "{error}");

        assert_eq!(
            before,
            bytes(&state_path),
            "the file is byte-identical to the load"
        );
        assert_eq!(state.active(), active, "no slot was freed");
        assert_eq!(
            state.task("t-returned").expect("the task").state,
            TaskState::Running
        );
    }

    /// A receipt that is not a path is refused before it is opened, so a
    /// working-directory-relative witness can never be resolved against
    /// whatever directory the supervisor happened to run in.
    #[test]
    fn fleet_return_naming_a_relative_path_is_refused() {
        let root = Root::new("relative");
        let state_path = root.join("fleet.toml");
        fs::write(
            &state_path,
            two_tasks(&root).replace(
                &root.join("receipts/t-returned.json").display().to_string(),
                "receipts/t-returned.json",
            ),
        )
        .expect("the state file");
        let before = bytes(&state_path);
        let mut state = FleetState::load(&state_path).expect("the state file loads");

        let mut launch = |_: &LaunchRequest| Ok(None);
        let error = tick(&mut state, &mut launch).expect_err("a relative receipt is refused");
        let StateError::NotAbsolute { path } = &error else {
            panic!("a relative receipt is refused as not-absolute, got {error}");
        };
        // The path the refusal carries is the one the caller named, not one
        // resolved against the working directory: nothing on this path touches
        // the filesystem before the guard.
        assert_eq!(path.as_path(), Path::new("receipts/t-returned.json"));
        assert_eq!(
            before,
            bytes(&state_path),
            "the file is byte-identical to the load"
        );
        assert_eq!(
            state.task("t-returned").expect("the task").state,
            TaskState::Running
        );
    }

    /// The same check the file half makes, reached directly: an empty receipt
    /// never reaches [`integrate_returns`] through `parse` — `receipt = ""` is
    /// refused at load, `fleet.rs:862` — but the parser is not the only caller,
    /// and `fold_ledger` accepts `Some("")` on a receipt row
    /// (`fleet_ledger.rs:438-444`). The guard is on this function, so it is
    /// here that the empty case is decided.
    #[test]
    fn fleet_return_naming_an_empty_receipt_is_refused() {
        let root = Root::new("empty");
        let state_path = root.join("fleet.toml");
        let text = format!(
            "[fleet]\ntarget_active = 2\nfloor_active = 1\ntick_ms = 15000\n\
             stale_after_secs = 900\nrefill = true\n\n\
             [[task]]\nid = \"t-returned\"\ndepends_on = []\n\
             owned_paths = [\"{}\"]\nbase_revision = \"af3ad9a\"\napproved = true\n\
             state = \"running\"\nlease = 4\n",
            root.join("a.rs").display(),
        );
        fs::write(&state_path, &text).expect("the state file");
        let before = bytes(&state_path);
        let mut state = FleetState::load(&state_path).expect("the state file loads");
        let task = state
            .tasks
            .iter_mut()
            .find(|task| task.id == "t-returned")
            .expect("the task is in the file");
        task.receipt = Some(PathBuf::new());

        let error = super::integrate_returns(&mut state).expect_err("an empty receipt is refused");
        let StateError::Io { source, .. } = &error else {
            panic!("an empty receipt is refused before it is opened, got {error}");
        };
        assert_eq!(source.kind(), std::io::ErrorKind::InvalidInput, "{error}");
        assert_eq!(
            state.task("t-returned").expect("the task").state,
            TaskState::Running,
            "the task stays as it was"
        );
        assert_eq!(
            before,
            bytes(&state_path),
            "the file is byte-identical to the load"
        );
    }
}
