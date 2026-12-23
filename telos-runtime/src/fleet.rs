//! W1 T2 (`docs/SWARM.md` §8) — the fleet supervisor's state file.
//!
//! One file, `--state <absolute>/fleet.toml`: the approved task population and
//! the caps the reconcile tick runs under. This module is read/write and
//! nothing else. Admission, lease reservation and the verdict are the CLI's
//! (W1 T3); a fact that must survive a lost notification belongs in the
//! `EventLog`, not in a file a supervisor may rewrite (Sol, `SWARM.md` §8
//! Open): quarantine, takeover and integration are ledger rows.
//!
//! Three properties are owned here.
//!
//! - **Absolute path.** `--state` that is not absolute is a usage error, the
//!   daemon's own flag discipline (`daemon_cmd.rs:19`): a state path resolved
//!   against a supervisor's working directory is a different state file per
//!   directory, and the two would both believe they hold the fleet.
//! - **Atomic write.** temp file in the same directory → write → `fsync` →
//!   `rename` → `fsync` the directory. A concurrent reader sees the old bytes
//!   or the new bytes, never a truncated file.
//! - **A closed schema.** one `[fleet]` table and `[[task]]` tables. An
//!   unknown key, an unknown section, a repeated key, a repeated task id or a
//!   non-absolute `--state` is a typed refusal; nothing is defaulted silently.
//! - **A receipt is discharged only over a collected scratch.** A task naming
//!   both `scratch` and `receipt` has that scratch removed by `save`, the one
//!   path that makes a receipt durable, and a scratch that survives refuses the
//!   write. The receipt and the files it cites are kept; the copy is the only
//!   disposable thing (storage postmortem §2). [`reserve_scratch`] is the half
//!   before the copy.
//!
//! The parser reads a strict subset of TOML — tables, an array of tables, and
//! bool / int / basic-string / array-of-string values — rather than the `toml`
//! crate. The subset is closed, so a document this module cannot fully
//! understand is refused instead of half-read, and the mode layer takes no new
//! dependency edge for a file only this module reads. The `[[task]]` keys are
//! the schema in `SWARM.md` §8; `receipt` names the receipt *path* for a
//! returned task and is absent until it is written.
//!
//! Invariants that span tasks are reported by [`FleetState::validate`] rather
//! than refused at open: the fold needs to read a doctored file in order to
//! name the violation, and W1 T3 turns these lines into an exit status.

mod budget_lease;
mod fold;
mod scratch;
mod supervisor;
mod tick;

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::host::Refusal;

pub use budget_lease::{
    budgeted_launch, release_after_refusal, require, reserve_for_launch, settle_on_integration,
    settle_reserved, BudgetedLaunch, LeaseRefusal, ReservationGrant, Route,
};
pub use fold::{check, fold, read_vents, Cause, Finding, LeaseHold, Vents, Verdict};
pub use scratch::{
    reserve_scratch, settle_scratch, ScratchQuota, ScratchRefusal, ScratchSettlement,
    WORKSTREAM_QUOTA,
};
pub use supervisor::{supervise, Control, Supervised, Supervision};
pub use tick::{
    launch_policy, tick, tick_gated, tick_with_ledger, Blocker, BlockerCause, LaunchError,
    LaunchGate, LaunchRequest, Launched, TickOutcome, LAUNCH_MIN_FREE_DISK_BYTES,
    LAUNCH_MIN_FREE_INODES,
};

/// `[fleet] target_active` when the file omits it: the measured one-burst
/// width (`crates/intent-cli/tests/fleet/mod.rs:55-60`).
pub const DEFAULT_TARGET_ACTIVE: u32 = 50;
/// `[fleet] floor_active` when omitted. A floor, not a target: below it the
/// refill is urgent, at it the tick is ordinary.
pub const DEFAULT_FLOOR_ACTIVE: u32 = 6;
/// `[fleet] tick_ms` when omitted: the requested reconcile period.
pub const DEFAULT_TICK_MS: u64 = 15_000;
/// `[fleet] stale_after_secs` when omitted. The lead has not fixed a value;
/// this is the quarantine threshold only. An expired lease is NEVER recovered
/// on this number (`SWARM.md` §8 Open): expiry is a reason to *look*, and
/// recovery still needs the previous writer observed stopped.
pub const DEFAULT_STALE_AFTER_SECS: u64 = 900;

/// `[fleet]` — the caps and switches the reconcile tick runs under. Every key
/// is optional and defaults to the constant of the same name; an unknown key
/// is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FleetConfig {
    /// Slots to hold. A target, not a licence: capacity is bounded by the
    /// user's approval, never raised here.
    pub target_active: u32,
    /// Below this, refill is urgent rather than on the 15 s tick.
    pub floor_active: u32,
    /// Reconcile period in milliseconds.
    pub tick_ms: u64,
    /// Quarantine threshold in seconds. Never a recovery trigger.
    pub stale_after_secs: u64,
    /// The measured negative: `refill = false` with eligible work and free
    /// capacity MUST make `fleet check` report `dispatch_disabled` rather than
    /// pass quietly.
    pub refill: bool,
}

impl Default for FleetConfig {
    fn default() -> Self {
        Self {
            target_active: DEFAULT_TARGET_ACTIVE,
            floor_active: DEFAULT_FLOOR_ACTIVE,
            tick_ms: DEFAULT_TICK_MS,
            stale_after_secs: DEFAULT_STALE_AFTER_SECS,
            refill: true,
        }
    }
}

/// `[[task]] state` — a closed set. A task is dispatched, reserved, running,
/// or returned-and-verified; a lease the supervisor could not recover is not a
/// state here but a quarantine row in the `EventLog`, so a hung writer pins its
/// path through the ledger and not by losing this file's meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskState {
    /// Approved work, not reserved.
    Pending,
    /// A lease is reserved and durable; the launch has not reported yet.
    Leased,
    /// The writer is running under that lease.
    Running,
    /// A verified integration receipt exists for this task (Sol: task/return,
    /// integrated source identity, gate command, exit status, integrator).
    /// Acceptance is a separate act and belongs to the lead.
    Integrated,
}

impl TaskState {
    /// The spelling used in the file.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Leased => "leased",
            Self::Running => "running",
            Self::Integrated => "integrated",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "pending" => Some(Self::Pending),
            "leased" => Some(Self::Leased),
            "running" => Some(Self::Running),
            "integrated" => Some(Self::Integrated),
            _ => None,
        }
    }

    /// Whether the task holds a lease. Counts toward the active figure.
    pub const fn holds_lease(self) -> bool {
        matches!(self, Self::Leased | Self::Running)
    }
}

impl fmt::Display for TaskState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `[[task]]` — one approved task and the paths it exclusively owns. A writer
/// holds its `owned_paths` under lease generation `lease`; two live leases
/// naming one path is the overlap W1 T3 reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetTask {
    /// Task id, unique within the file, and the key `depends_on` names.
    pub id: String,
    /// Ids whose verified integration must precede this task's dispatch.
    pub depends_on: Vec<String>,
    /// Absolute paths this task owns exclusively.
    pub owned_paths: Vec<PathBuf>,
    /// The revision the task was approved against; a launch records the
    /// identity it actually ran at.
    pub base_revision: String,
    /// Lead approval. An unapproved task is never dispatched, whatever else
    /// is true of it.
    pub approved: bool,
    /// See [`TaskState`].
    pub state: TaskState,
    /// Lease generation; `0` is no lease. A held lease with generation `0` is a
    /// refusal, not a reservation.
    pub lease: u64,
    /// Receipt file for a returned task; absent until one is written.
    pub receipt: Option<PathBuf>,
    /// This workstream's disposable copy, `<scratch root>/<workstream>` — what
    /// [`reserve_scratch`] reserved before the copy. With a
    /// [`receipt`](Self::receipt) it is what [`FleetState::save`] collects.
    pub scratch: Option<PathBuf>,
}

impl FleetTask {
    /// A pending, approved task owning `owned_paths`, with no lease.
    pub fn new(
        id: impl Into<String>,
        owned_paths: Vec<PathBuf>,
        base_revision: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            depends_on: Vec::new(),
            owned_paths,
            base_revision: base_revision.into(),
            approved: true,
            state: TaskState::Pending,
            lease: 0,
            receipt: None,
            scratch: None,
        }
    }
}

/// The whole state file: where it lives, the caps, the population in file
/// order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetState {
    /// The absolute path this state was read from or will be written to.
    pub path: PathBuf,
    /// `[fleet]`.
    pub config: FleetConfig,
    /// `[[task]]` tables in file order.
    pub tasks: Vec<FleetTask>,
}

/// A refusal to read, write or parse the state file. Typed so a caller can
/// distinguish "you named the path wrong" (a usage error) from "the file is
/// not this schema" (data the fold must name, not swallow).
#[derive(Debug)]
pub enum StateError {
    /// `--state` was relative. A usage error, never a default.
    NotAbsolute { path: PathBuf },
    /// The filesystem refused, carrying the path and the OS error.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The bytes are not the closed schema, at a 1-based line.
    Parse {
        path: PathBuf,
        line: usize,
        problem: String,
    },
    /// The fleet ledger refused an append. A row that must survive a crash is
    /// not optional, so a tick that cannot write one is a refused tick, never a
    /// tick that proceeds without the record.
    Ledger { problem: String },
    /// The scratch collection refused, with its own closed set. A receipt is not
    /// written over a scratch tree that is still there.
    Scratch(ScratchRefusal),
    /// The reservation was refused by the host's own admission decision, over the
    /// closed set [`crate::host::Refusal`] fixes.
    Host(Refusal),
}

impl fmt::Display for StateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAbsolute { path } => {
                write!(f, "--state `{}` is not an absolute path", path.display())
            }
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Parse {
                path,
                line,
                problem,
            } => write!(f, "{}:{line}: {problem}", path.display()),
            Self::Ledger { problem } => write!(f, "fleet ledger: {problem}"),
            Self::Scratch(refusal) => write!(f, "scratch: {refusal}"),
            Self::Host(refusal) => write!(f, "scratch: {refusal}"),
        }
    }
}

impl std::error::Error for StateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl FleetState {
    /// Read the state file. The path MUST be absolute; the parent directory is
    /// NOT created, because a supervisor that invents a state directory would
    /// report an empty fleet as an empty world.
    ///
    /// Cost: O(bytes) in one pass, O(tasks) records. The file is small by
    /// construction (one table per approved task), so the whole population is
    /// held in memory; the fold is linear in `tasks` per tick
    /// (`scheduler.rs` is integer-only for the same reason).
    pub fn load(path: &Path) -> Result<Self, StateError> {
        check_absolute(path)?;
        let text = fs::read_to_string(path).map_err(|source| StateError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::parse(&text, path)
    }

    /// Parse state text under `path`. Public so a control can feed a doctored
    /// document through the identical parser without touching a filesystem.
    pub fn parse(text: &str, path: &Path) -> Result<Self, StateError> {
        check_absolute(path)?;
        let (fleet, tasks) = split(text, path)?;
        Ok(Self {
            path: path.to_path_buf(),
            config: read_config(&fleet, path)?,
            tasks: read_tasks(tasks, path)?,
        })
    }

    /// Write the state file atomically: temp file in the same directory, then
    /// `rename`, then an `fsync` of the directory so the new name itself is
    /// durable. A reader that opens the path sees either the previous bytes or
    /// these.
    ///
    /// **A receipt is discharged here**, because this is the only path that
    /// makes one durable: [`FleetState::settle_receipts`] runs before the first byte
    /// is written and a scratch that survives it refuses the write, so the GC at the
    /// receipt is on the mandatory path rather than a call a supervisor may forget
    /// (storage postmortem §2). Nothing is collected unless the file names both a
    /// `receipt` and a `scratch`.
    ///
    /// Cost: O(bytes) written, 2 `fsync` calls, no partial state in between, plus
    /// O(R) in the returned tasks that name a scratch.
    pub fn save(&self) -> Result<(), StateError> {
        check_absolute(&self.path)?;
        self.settle_receipts()?;
        let text = self.to_toml();
        let directory = self.path.parent().ok_or_else(|| StateError::Io {
            path: self.path.clone(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "state path has no parent directory",
            ),
        })?;
        let mut temp = None;
        for attempt in 0..8u32 {
            let candidate = directory.join(format!(
                "{}.tmp.{}.{attempt}",
                file_name(&self.path),
                std::process::id()
            ));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => {
                    temp = Some((candidate, file));
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(source) => {
                    return Err(StateError::Io {
                        path: candidate,
                        source,
                    })
                }
            }
        }
        let (temp_path, mut file) = temp.ok_or_else(|| StateError::Io {
            path: self.path.clone(),
            source: std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "no free temporary state path after 8 attempts",
            ),
        })?;
        let written = file
            .write_all(text.as_bytes())
            .and_then(|()| file.sync_all());
        drop(file);
        if let Err(source) = written {
            let _ = fs::remove_file(&temp_path);
            return Err(StateError::Io {
                path: temp_path,
                source,
            });
        }
        if let Err(source) = fs::rename(&temp_path, &self.path) {
            let _ = fs::remove_file(&temp_path);
            return Err(StateError::Io {
                path: self.path.clone(),
                source,
            });
        }
        // The rename is only durable once the directory entry is flushed.
        if let Ok(handle) = fs::File::open(directory) {
            let _ = handle.sync_all();
        }
        Ok(())
    }

    /// The canonical rendering: fixed key order, one space around `=`, double
    /// quotes, arrays as `["a", "b"]`, integers in decimal. Reading back
    /// [`parse`](Self::parse) output and re-rendering gives the same bytes, so
    /// a receipt of the state file is comparable.
    ///
    /// Paths render through `to_string_lossy`. Every path that reached this
    /// state by way of [`parse`](Self::parse) is UTF-8 by construction; a
    /// non-UTF-8 path is outside the contract.
    pub fn to_toml(&self) -> String {
        let config = self.config;
        let mut out = String::new();
        out.push_str("[fleet]\n");
        out.push_str(&format!("target_active = {}\n", config.target_active));
        out.push_str(&format!("floor_active = {}\n", config.floor_active));
        out.push_str(&format!("tick_ms = {}\n", config.tick_ms));
        out.push_str(&format!("stale_after_secs = {}\n", config.stale_after_secs));
        out.push_str(&format!("refill = {}\n", config.refill));
        for task in &self.tasks {
            out.push_str("\n[[task]]\n");
            out.push_str(&format!("id = {}\n", quoted(&task.id)));
            out.push_str(&format!("depends_on = {}\n", quoted_list(&task.depends_on)));
            out.push_str(&format!(
                "owned_paths = {}\n",
                quoted_list(&paths(&task.owned_paths))
            ));
            out.push_str(&format!(
                "base_revision = {}\n",
                quoted(&task.base_revision)
            ));
            out.push_str(&format!("approved = {}\n", task.approved));
            out.push_str(&format!("state = {}\n", quoted(task.state.as_str())));
            out.push_str(&format!("lease = {}\n", task.lease));
            if let Some(receipt) = &task.receipt {
                out.push_str(&format!("receipt = {}\n", quoted(&path_text(receipt))));
            }
            if let Some(scratch) = &task.scratch {
                out.push_str(&format!("scratch = {}\n", quoted(&path_text(scratch))));
            }
        }
        out
    }

    /// One task by id.
    pub fn task(&self, id: &str) -> Option<&FleetTask> {
        self.tasks.iter().find(|task| task.id == id)
    }

    /// Tasks holding a lease. The `active` figure the experiment samples, and
    /// the count the refill compares against `floor_active`.
    pub fn active(&self) -> u32 {
        self.tasks
            .iter()
            .filter(|task| task.state.holds_lease())
            .count() as u32
    }

    /// Cross-task invariants, one line each, for `fleet check` to name and
    /// exit on. Reading a doctored file must be possible; refusing it here
    /// would leave the fold unable to report *which* task is at fault.
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let config = self.config;
        if config.floor_active >= config.target_active {
            problems.push(format!(
                "fleet: floor_active {} >= target_active {}",
                config.floor_active, config.target_active
            ));
        }
        if config.tick_ms == 0 {
            problems.push("fleet: tick_ms is 0".to_string());
        }
        let mut seen: Vec<&str> = Vec::with_capacity(self.tasks.len());
        for task in &self.tasks {
            if seen.contains(&task.id.as_str()) {
                problems.push(format!("task: duplicate id `{}`", task.id));
            } else {
                seen.push(&task.id);
            }
        }
        for task in &self.tasks {
            for dependency in &task.depends_on {
                if !seen.contains(&dependency.as_str()) {
                    problems.push(format!(
                        "task `{}`: depends_on `{}` names no task in the file",
                        task.id, dependency
                    ));
                }
            }
            for path in &task.owned_paths {
                if !path.is_absolute() {
                    problems.push(format!(
                        "task `{}`: owned path `{}` is not absolute",
                        task.id,
                        path.display()
                    ));
                }
            }
            // Collected, so a relative scratch is named here and refused by
            // `save` on the same rule as `--state`.
            if let Some(scratch) = &task.scratch {
                if !scratch.is_absolute() {
                    let shown = scratch.display();
                    problems.push(format!(
                        "task `{}`: scratch `{shown}` is not absolute",
                        task.id
                    ));
                }
            }
            if task.state.holds_lease() && task.lease == 0 {
                problems.push(format!(
                    "task `{}`: state `{}` holds a lease with generation 0",
                    task.id, task.state
                ));
            }
        }
        problems
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "fleet.toml".to_string())
}

fn check_absolute(path: &Path) -> Result<(), StateError> {
    if path.is_absolute() {
        Ok(())
    } else {
        Err(StateError::NotAbsolute {
            path: path.to_path_buf(),
        })
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn paths(owned: &[PathBuf]) -> Vec<String> {
    owned.iter().map(|path| path_text(path)).collect()
}

/// A parsed value of the accepted subset. Integers are `i64` and narrowed by
/// the readers, so `lease = -1` is a refusal rather than a wrapped `u64`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Value {
    Bool(bool),
    Int(i64),
    Str(String),
    List(Vec<String>),
}

type Table = BTreeMap<String, Value>;

/// Split the document into its `[fleet]` table and its `[[task]]` tables,
/// refusing anything outside the subset. The first error wins and names its
/// line; nothing is inferred from a document this module cannot fully read.
fn split(text: &str, path: &Path) -> Result<(Table, Vec<Table>), StateError> {
    enum Where {
        None,
        Fleet,
        Task,
    }
    let parse = |line: usize, problem: String| StateError::Parse {
        path: path.to_path_buf(),
        line,
        problem,
    };
    let mut where_ = Where::None;
    let mut seen_fleet = false;
    let mut fleet = Table::new();
    let mut tasks: Vec<Table> = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(header) = trimmed.strip_prefix('[') {
            // One `[` is already consumed, so `[fleet]` arrives as `fleet]`
            // and `[[task]]` as `[task]]`.
            let header = header.trim();
            match header {
                "fleet]" => {
                    if matches!(where_, Where::Fleet) {
                        return Err(parse(line, "repeated `[fleet]` table".to_string()));
                    }
                    if !matches!(where_, Where::None) {
                        return Err(parse(
                            line,
                            "`[fleet]` must precede every `[[task]]`".to_string(),
                        ));
                    }
                    seen_fleet = true;
                    where_ = Where::Fleet;
                }
                "[task]]" => {
                    if matches!(where_, Where::None) {
                        return Err(parse(
                            line,
                            "`[[task]]` must follow the `[fleet]` table".to_string(),
                        ));
                    }
                    tasks.push(Table::new());
                    where_ = Where::Task;
                }
                other => {
                    return Err(parse(
                        line,
                        format!(
                            "unknown section `{other}`; the schema is `[fleet]` and `[[task]]`"
                        ),
                    ))
                }
            }
            continue;
        }
        let (key, value) = split_pair(trimmed).map_err(|problem| parse(line, problem))?;
        let table = match where_ {
            Where::Fleet => &mut fleet,
            Where::Task => tasks
                .last_mut()
                .ok_or_else(|| parse(line, "`key = value` before any table".to_string()))?,
            Where::None => return Err(parse(line, "`key = value` before any table".to_string())),
        };
        if table.insert(key.to_string(), value).is_some() {
            return Err(parse(line, format!("repeated key `{key}`")));
        }
    }
    // An empty `[fleet]` is legal — every key has a documented default — but a
    // document without the table is not a fleet state.
    if !seen_fleet {
        return Err(parse(
            text.lines().count().max(1),
            "no `[fleet]` table: a fleet with no caps is not a fleet".to_string(),
        ));
    }
    Ok((fleet, tasks))
}

fn split_pair(line: &str) -> Result<(&str, Value), String> {
    let (key, rest) = line
        .split_once('=')
        .ok_or_else(|| format!("expected `key = value`, found `{line}`"))?;
    let key = key.trim();
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(format!("`{key}` is not a bare key"));
    }
    Ok((key, parse_value(rest.trim())?))
}

fn parse_value(text: &str) -> Result<Value, String> {
    if let Some(rest) = text.strip_prefix('[') {
        let rest = rest.trim_start();
        if let Some(rest) = rest.strip_prefix(']') {
            trailing_ok(rest)?;
            return Ok(Value::List(Vec::new()));
        }
        let mut items = Vec::new();
        let mut rest = rest;
        loop {
            rest = rest.trim_start();
            let Some(after) = rest.strip_prefix('"') else {
                return Err(format!("array element is not a quoted string: `{rest}`"));
            };
            let (item, tail) = basic_string(after)?;
            items.push(item);
            rest = tail.trim_start();
            if let Some(tail) = rest.strip_prefix(',') {
                rest = tail;
                continue;
            }
            let Some(tail) = rest.strip_prefix(']') else {
                return Err("array is not closed with `]`".to_string());
            };
            trailing_ok(tail)?;
            return Ok(Value::List(items));
        }
    }
    if let Some(rest) = text.strip_prefix('"') {
        let (item, tail) = basic_string(rest)?;
        trailing_ok(tail)?;
        return Ok(Value::Str(item));
    }
    match text {
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        _ => {}
    }
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("`{text}` is not a bool, integer, or quoted string"));
    }
    let value: i64 = text
        .parse()
        .map_err(|_| format!("`{text}` is not an i64"))?;
    trailing_ok("")?;
    Ok(Value::Int(value))
}

/// A basic string after its opening quote. `\"` and `\\` are the only
/// escapes; anything else is refused rather than guessed at.
fn basic_string(text: &str) -> Result<(String, &str), String> {
    let mut out = String::new();
    let mut rest = text;
    loop {
        let Some(at) = rest.find(['"', '\\']) else {
            return Err("string is not closed with `\"`".to_string());
        };
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix('"') {
            return Ok((out, after));
        }
        let escape = &rest[1..2];
        match escape {
            "\"" | "\\" => {
                out.push_str(escape);
                rest = &rest[2..];
            }
            other => {
                return Err(format!(
                    "unsupported escape `\\{other}`; the subset allows `\\\"` and `\\\\`"
                ))
            }
        }
    }
}

/// Only whitespace or a comment may follow a value on its line.
fn trailing_ok(rest: &str) -> Result<(), String> {
    let rest = rest.trim_start();
    if rest.is_empty() || rest.starts_with('#') {
        Ok(())
    } else {
        Err(format!("unexpected text after value: `{rest}`"))
    }
}

fn read_config(fleet: &Table, path: &Path) -> Result<FleetConfig, StateError> {
    let parse = |problem: String| StateError::Parse {
        path: path.to_path_buf(),
        line: 1,
        problem,
    };
    let mut config = FleetConfig::default();
    let allowed = [
        "target_active",
        "floor_active",
        "tick_ms",
        "stale_after_secs",
        "refill",
    ];
    for key in fleet.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(parse(format!("unknown `[fleet]` key `{key}`")));
        }
    }
    if let Some(value) = fleet.get("target_active") {
        config.target_active = u32_of(value, "target_active").map_err(&parse)?;
    }
    if let Some(value) = fleet.get("floor_active") {
        config.floor_active = u32_of(value, "floor_active").map_err(&parse)?;
    }
    if let Some(value) = fleet.get("tick_ms") {
        config.tick_ms = u64_of(value, "tick_ms").map_err(&parse)?;
    }
    if let Some(value) = fleet.get("stale_after_secs") {
        config.stale_after_secs = u64_of(value, "stale_after_secs").map_err(&parse)?;
    }
    if let Some(value) = fleet.get("refill") {
        config.refill = match value {
            Value::Bool(refill) => *refill,
            other => return Err(parse(format!("`refill` is a bool, not {}", kind(other)))),
        };
    }
    Ok(config)
}

fn read_tasks(tables: Vec<Table>, path: &Path) -> Result<Vec<FleetTask>, StateError> {
    let parse = |problem: String| StateError::Parse {
        path: path.to_path_buf(),
        line: 1,
        problem,
    };
    const REQUIRED: [&str; 7] = [
        "id",
        "depends_on",
        "owned_paths",
        "base_revision",
        "approved",
        "state",
        "lease",
    ];
    let mut tasks = Vec::with_capacity(tables.len());
    for owned in tables {
        let table = &owned;
        for key in table.keys() {
            if !REQUIRED.contains(&key.as_str()) && key != "receipt" && key != "scratch" {
                return Err(parse(format!("unknown `[[task]]` key `{key}`")));
            }
        }
        for key in REQUIRED {
            if !table.contains_key(key) {
                return Err(parse(format!("`[[task]]` is missing `{key}`")));
            }
        }
        let state_text = match table.get("state") {
            Some(Value::Str(text)) => text.clone(),
            Some(other) => return Err(parse(format!("`state` is a string, not {}", kind(other)))),
            None => unreachable!("required key checked above"),
        };
        let Some(state) = TaskState::parse(&state_text) else {
            return Err(parse(format!(
                "unknown `state` `{state_text}`; one of pending, leased, running, integrated"
            )));
        };
        let receipt = path_of(table, "receipt").map_err(&parse)?;
        // Absent until the task's files are written; with a `receipt` it is what
        // `FleetState::save` collects, so a relative one is named by `validate`.
        let scratch = path_of(table, "scratch").map_err(&parse)?;
        tasks.push(FleetTask {
            id: non_empty(string_of(table, "id").map_err(&parse)?, "id")
                .map_err(&parse)?
                .to_string(),
            depends_on: list_of(table, "depends_on").map_err(&parse)?,
            owned_paths: list_of(table, "owned_paths")
                .map_err(&parse)?
                .into_iter()
                .map(|path| non_empty(&path, "owned_paths element").map(PathBuf::from))
                .collect::<Result<Vec<_>, _>>()
                .map_err(&parse)?,
            base_revision: string_of(table, "base_revision")
                .map_err(&parse)?
                .to_string(),
            approved: match table.get("approved") {
                Some(Value::Bool(approved)) => *approved,
                Some(other) => {
                    return Err(parse(format!("`approved` is a bool, not {}", kind(other))))
                }
                None => unreachable!("required key checked above"),
            },
            state,
            lease: u64_of(
                table.get("lease").expect("required key checked above"),
                "lease",
            )
            .map_err(&parse)?,
            receipt,
            scratch,
        });
    }
    Ok(tasks)
}

/// An optional path key: absent, or one non-empty string. `receipt` and `scratch`
/// are read by this one function so a non-string is refused identically.
fn path_of(table: &Table, key: &str) -> Result<Option<PathBuf>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(Value::Str(text)) => Ok(Some(non_empty(text, key)?.into())),
        Some(other) => Err(format!("`{key}` is a string, not {}", kind(other))),
    }
}

fn non_empty<'a>(text: &'a str, what: &str) -> Result<&'a str, String> {
    if text.is_empty() {
        Err(format!("`{what}` is empty"))
    } else {
        Ok(text)
    }
}

fn string_of<'a>(table: &'a Table, key: &str) -> Result<&'a str, String> {
    match table.get(key) {
        Some(Value::Str(text)) => Ok(text),
        Some(other) => Err(format!("`{key}` is a string, not {}", kind(other))),
        None => Err(format!("`{key}` is missing")),
    }
}

fn list_of(table: &Table, key: &str) -> Result<Vec<String>, String> {
    match table.get(key) {
        Some(Value::List(items)) => Ok(items.clone()),
        Some(other) => Err(format!(
            "`{key}` is an array of strings, not {}",
            kind(other)
        )),
        None => Err(format!("`{key}` is missing")),
    }
}

fn u32_of(value: &Value, key: &str) -> Result<u32, String> {
    u64_of(value, key)
        .and_then(|value| u32::try_from(value).map_err(|_| format!("`{key}` {value} is not a u32")))
}

fn u64_of(value: &Value, key: &str) -> Result<u64, String> {
    match value {
        Value::Int(value) => {
            u64::try_from(*value).map_err(|_| format!("`{key}` {value} is not a u64"))
        }
        other => Err(format!("`{key}` is an integer, not {}", kind(other))),
    }
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Bool(_) => "a bool",
        Value::Int(_) => "an integer",
        Value::Str(_) => "a string",
        Value::List(_) => "an array",
    }
}

fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn quoted_list(items: &[String]) -> String {
    if items.is_empty() {
        return "[]".to_string();
    }
    let mut out = String::from("[");
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&quoted(item));
    }
    out.push(']');
    out
}
