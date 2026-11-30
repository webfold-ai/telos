//! Bounded catalogue-GROUP execution over `tooling/controls.rs`.
//!
//! `controls::run_control` executes ONE recipe. This module adds the group layer:
//! every recipe in a named group (or `all`) is run one at a time through
//! `run_control` under ONE whole-group wall deadline that is threaded through
//! each call and never reset per recipe. Each recipe yields a receipt; a recipe
//! the runner refuses before a `ControlReport` exists becomes a typed NAMED
//! refusal that still counts against the group denominator, never a silent skip.
//! `GroupReport::verify` is the aggregator: it refuses a report whose receipts
//! do not all carry the same bound source/tool identity, or whose coverage is
//! short of the group size — a missing receipt is a failure, not a smaller
//! denominator.
//!
//! Identity is bound to the CONTENT of the owned sources, the catalogue and the
//! lockfile ([`IDENTITY_FILES`]) via cryptographic SHA-256 over the actual bytes
//! of each file, not to `HEAD`: a `HEAD`-only binding is satisfied by an
//! unrelated dirty tree, and a 64-bit fingerprint by a colliding rewrite. The
//! tool half of the identity resolves each program the catalogue invokes
//! ([`TOOL_PROGRAMS`]) to the executable the runner would actually launch and
//! records its absolute path, the SHA-256 of its bytes and its version.
//!
//! API reality: a group run now owns ONE disposable SHARD ROOT — a single
//! private copy of the source tree and ONE private `CARGO_TARGET_DIR` reused by
//! every serial recipe, guarded by a PRIVATE task lock derived from the shard
//! itself (never the shared workspace lane lock). Each recipe still runs the
//! full baseline -> mutation -> restore triple, and `CARGO_INCREMENTAL=0` is
//! forced so no recipe rides an incremental cache. After every recipe the
//! mutated files are re-read and required to be BYTE-IDENTICAL to their
//! pre-mutation snapshots; a mismatch (or a failed restore) is a POISON
//! BARRIER: the group HALTS immediately and is marked incomplete, so a dirty
//! shard can never fall through as green.

// The group runner is exercised by the `tooling_groups` integration test; the
// binary consumer is not wired yet, so its pub surface is dead code in the bin
// target until `main.rs` routes a group invocation through it.
#![allow(dead_code)]

use anyhow::{bail, Context, Result};
use telos_core::store::hash::{to_hex, Sha256};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::io::AsRawFd;
#[cfg(unix)]
use std::os::unix::process::CommandExt;

use super::controls::shard::{run_control_prepared, ShardRoot};
use super::controls::{
    Catalog, Control, ControlReport, RunnerConfig, Stage, StageOutcome, Verdict,
};

/// Catalogue path, relative to the repository root. Group membership and the
/// identity binding both read this file.
pub const CATALOG_REL: &str = "crates/intent-cli/src/tooling/control_catalog.json";
/// Names accepted for the whole-catalogue mode.
pub const ALL_GROUPS: &[&str] = &["all", "*"];
/// The owned source, catalogue and lockfile whose CONTENT is bound into every
/// receipt's identity: one SHA-256 digest over the actual bytes of each.
pub const IDENTITY_FILES: &[&str] = &[
    "crates/intent-cli/src/tooling/controls.rs",
    "crates/intent-cli/src/tooling/controls_classify.rs",
    "crates/intent-cli/src/tooling/controls_io.rs",
    "crates/intent-cli/src/tooling/controls_shard.rs",
    "crates/intent-cli/src/tooling/controls_group.rs",
    "crates/intent-cli/src/tooling/control_catalog.json",
    "Cargo.lock",
];

/// Maximum characters kept of a matched diagnostic span.
const SPAN_MAX: usize = 240;

/// Maximum bytes captured from stdout and stderr combined during a version probe.
const PROBE_OUTPUT_MAX: usize = 16 * 1024;

/// Minimal catalogue projection: membership only.
#[derive(Debug, Clone, Deserialize)]
struct Membership {
    name: String,
    group: String,
}

/// Programs the catalogue actually invokes, and therefore the executables bound
/// into every receipt's tool identity: the logical name the runner launches,
/// resolved through [`RunnerConfig::overrides`] first and `PATH` otherwise.
pub const TOOL_PROGRAMS: &[&str] = &["cargo", "python3", "bash"];

/// One resolved executable the catalogue invokes.
///
/// This replaces the former string-valued `tool` label (`program=override;`):
/// the recorded identity is now the executable the runner would actually
/// launch — the absolute path, the SHA-256 of its bytes, and the first line of
/// `--version` when the probe succeeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolRecord {
    /// Logical program name (`cargo`, `python3`, `bash`).
    pub program: String,
    /// Absolute path of the executable the runner would launch.
    pub path: String,
    /// SHA-256 over the resolved executable's actual bytes.
    pub digest: String,
    /// First non-empty line of `<path> --version`, when obtainable.
    pub version: Option<String>,
}

/// The source/tool identity stamped into every receipt of one group run.
///
/// FNV-1a is gone: the binding is cryptographic. Digests come from the
/// workspace's shared SHA-256 (`telos_core::store::sha256_hex`) over the
/// actual bytes read from disk — never a hand-rolled hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolIdentity {
    /// Recipe count of the bound catalogue.
    pub recipes: usize,
    /// Per-file SHA-256 digests (`path -> sha256 hex`) over the ACTUAL bytes of
    /// [`IDENTITY_FILES`], in that order.
    pub files: Vec<(String, String)>,
    /// Aggregate source identity: the recipe count plus every per-file digest.
    pub source: String,
    /// Resolved executable identity per [`TOOL_PROGRAMS`] entry. An
    /// unresolvable program is an error, never a skipped entry.
    pub tool: Vec<ToolRecord>,
}

impl ToolIdentity {
    /// Bind the identity for `root` and `config`.
    ///
    /// Each source digest is `sha256_hex` over the exact bytes of the bound file
    /// at `root`; a missing file is an error, never a skipped entry. Each tool
    /// record resolves the executable the runner would launch — the
    /// [`RunnerConfig::overrides`] path when present, otherwise the first
    /// executable named by `PATH` — then digests its bytes and probes its
    /// version. An unresolvable program is likewise an error.
    pub fn bind(root: &Path, config: &RunnerConfig, catalog: &Catalog) -> Result<Self> {
        let deadline = Instant::now() + config.budget;
        Self::bind_with_deadline(root, config, catalog, deadline)
    }

    /// Bind the identity for `root` and `config` under a caller-provided `deadline`.
    pub fn bind_with_deadline(
        root: &Path,
        config: &RunnerConfig,
        catalog: &Catalog,
        deadline: Instant,
    ) -> Result<Self> {
        let mut files = Vec::with_capacity(IDENTITY_FILES.len());
        for rel in IDENTITY_FILES {
            if Instant::now() >= deadline {
                bail!(
                    "whole-group budget of {:.2}s exhausted during identity binding",
                    config.budget.as_secs_f64()
                );
            }
            let path = root.join(rel);
            let digest = digest_file_within(&path, deadline).with_context(|| {
                format!("identity source `{rel}` is missing at {}", path.display())
            })?;
            let Some(digest) = digest else {
                bail!(
                    "whole-group budget of {:.2}s exhausted while hashing `{rel}`",
                    config.budget.as_secs_f64()
                );
            };
            files.push(((*rel).to_owned(), digest));
        }
        if Instant::now() >= deadline {
            bail!(
                "whole-group budget of {:.2}s exhausted during identity binding",
                config.budget.as_secs_f64()
            );
        }
        let source = format!(
            "recipes={};{}",
            catalog.len(),
            files
                .iter()
                .map(|(path, digest)| format!("{path}={digest}"))
                .collect::<Vec<_>>()
                .join(";")
        );
        let mut tool = Vec::with_capacity(TOOL_PROGRAMS.len());
        for program in TOOL_PROGRAMS {
            tool.push(resolve_tool(program, config, deadline)?);
        }
        Ok(Self {
            recipes: catalog.len(),
            files,
            source,
            tool,
        })
    }
}

/// Whole-file SHA-256 as a deadline-bounded streaming read. The shared streaming
/// instrument ([`Sha256`]) is extended in modest chunks with a deadline check
/// before the open and after each read, so the digest is the TRUE whole-byte
/// digest — never a per-chunk composition — and a large executable cannot run
/// past the remaining group budget. Only a REGULAR file is hashed (a FIFO or
/// other special file would block between deadline checks), and `Ok(None)` means
/// the deadline passed mid-file, so the caller reports an exhausted budget
/// rather than an incomplete digest.
fn digest_file_within(path: &Path, deadline: Instant) -> Result<Option<String>> {
    use std::io::Read as _;
    const CHUNK: usize = 256 * 1024;
    if Instant::now() >= deadline {
        return Ok(None);
    }
    // A deadline cannot bound a read that blocks before it returns a byte, so
    // anything that is not a regular file is a typed refusal, never a hash.
    let metadata = std::fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    if !metadata.is_file() {
        bail!(
            "{} is not a regular file; refusing to hash a non-regular source",
            path.display()
        );
    }
    let mut file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let read = file
            .read(&mut buf)
            .with_context(|| format!("read {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
        if Instant::now() >= deadline {
            return Ok(None);
        }
    }
    Ok(Some(to_hex(&hasher.finalize())))
}

/// Resolve and digest one executable exactly as the runner would launch it:
/// [`RunnerConfig::overrides`] wins, otherwise `PATH` is searched in order. The
/// first executable hit is recorded — its bytes are read through the resolved
/// path (symlinks followed) while the recorded path stays the one the process
/// is launched from. A program that cannot be resolved is an ERROR, never a
/// skipped entry.
fn resolve_tool(program: &str, config: &RunnerConfig, deadline: Instant) -> Result<ToolRecord> {
    if Instant::now() >= deadline {
        bail!(
            "whole-group budget of {:.2}s exhausted before resolving `{program}`",
            config.budget.as_secs_f64()
        );
    }
    let path = match config.overrides.get(program) {
        Some(overridden) => absolute(Path::new(overridden))?,
        None => search_path(program)?,
    };
    if Instant::now() >= deadline {
        bail!(
            "whole-group budget of {:.2}s exhausted before reading `{program}`",
            config.budget.as_secs_f64()
        );
    }
    let digest = digest_file_within(&path, deadline)
        .with_context(|| format!("resolved `{program}` at {} is unreadable", path.display()))?;
    let Some(digest) = digest else {
        bail!(
            "whole-group budget of {:.2}s exhausted while hashing `{program}`",
            config.budget.as_secs_f64()
        );
    };
    let version = probe_version(&path, program, deadline, config.budget)?;
    Ok(ToolRecord {
        program: program.to_owned(),
        path: path.to_string_lossy().into_owned(),
        digest,
        version,
    })
}

/// Make `path` absolute against the current directory when it is relative.
fn absolute(path: &Path) -> Result<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()
            .context("resolve current directory for a relative tool path")?
            .join(path))
    }
}

/// The first executable named `program` on `PATH`, in order.
fn search_path(program: &str) -> Result<PathBuf> {
    let search = std::env::var_os("PATH")
        .with_context(|| format!("`PATH` is unset; cannot resolve `{program}`"))?;
    for dir in std::env::split_paths(&search) {
        let candidate = dir.join(program);
        if is_executable(&candidate) {
            return absolute(&candidate);
        }
    }
    bail!("program `{program}` is not resolvable as an executable on `PATH`")
}

/// A regular, executable file. `PATH` entries naming a non-executable file are
/// skipped, matching shell resolution.
fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

struct ChildGroup {
    child: Child,
    reaped: bool,
}

impl ChildGroup {
    fn new(child: Child) -> Self {
        Self {
            child,
            reaped: false,
        }
    }

    fn finish(&mut self) {
        if !self.reaped {
            kill_group(&mut self.child);
            self.reaped = true;
        }
    }
}

impl Drop for ChildGroup {
    fn drop(&mut self) {
        self.finish();
    }
}

/// First non-empty line of `<path> --version`, read from stdout then stderr.
///
/// Execution is bounded by `deadline` and output capture by [`PROBE_OUTPUT_MAX`].
/// Descendant processes are placed into a process group and killed on completion
/// or timeout. A probe that exceeds `deadline` returns an error (never a silent
/// `None`), while a probe that finishes within budget but yields no usable output
/// returns `Ok(None)`: the path and digest are load-bearing evidence, the version
/// is best-effort.
fn probe_version(
    path: &Path,
    program: &str,
    deadline: Instant,
    budget: Duration,
) -> Result<Option<String>> {
    if Instant::now() >= deadline {
        bail!(
            "whole-group budget of {:.2}s exhausted during `{program}` version probe",
            budget.as_secs_f64()
        );
    }
    let mut cmd = Command::new(path);
    cmd.arg("--version");
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    #[cfg(unix)]
    cmd.process_group(0);

    let child = match cmd.spawn() {
        Ok(child) => child,
        Err(_) => return Ok(None),
    };
    let mut group = ChildGroup::new(child);
    let mut stdout = group.child.stdout.take();
    let mut stderr = group.child.stderr.take();

    #[cfg(unix)]
    {
        if let Some(ref s) = stdout {
            let fd = s.as_raw_fd();
            unsafe {
                let flags = libc::fcntl(fd, libc::F_GETFL, 0);
                if flags >= 0 {
                    libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
                }
            }
        }
        if let Some(ref s) = stderr {
            let fd = s.as_raw_fd();
            unsafe {
                let flags = libc::fcntl(fd, libc::F_GETFL, 0);
                if flags >= 0 {
                    libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
                }
            }
        }
    }

    let mut stdout_buf = Vec::new();
    let mut stderr_buf = Vec::new();
    let mut stdout_done = stdout.is_none();
    let mut stderr_done = stderr.is_none();

    loop {
        if Instant::now() >= deadline {
            group.finish();
            bail!(
                "whole-group budget of {:.2}s exhausted during `{program}` version probe",
                budget.as_secs_f64()
            );
        }

        if let Some(ref mut out) = stdout {
            if !stdout_done {
                let mut buf = [0u8; 1024];
                match out.read(&mut buf) {
                    Ok(0) => stdout_done = true,
                    Ok(n) => {
                        let take = n.min(PROBE_OUTPUT_MAX.saturating_sub(stdout_buf.len()));
                        stdout_buf.extend_from_slice(&buf[..take]);
                        if stdout_buf.len() >= PROBE_OUTPUT_MAX {
                            stdout_done = true;
                            stdout = None;
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(_) => stdout_done = true,
                }
            }
        }

        if let Some(ref mut err) = stderr {
            if !stderr_done {
                let mut buf = [0u8; 1024];
                match err.read(&mut buf) {
                    Ok(0) => stderr_done = true,
                    Ok(n) => {
                        let take = n.min(PROBE_OUTPUT_MAX.saturating_sub(stderr_buf.len()));
                        stderr_buf.extend_from_slice(&buf[..take]);
                        if stderr_buf.len() >= PROBE_OUTPUT_MAX {
                            stderr_done = true;
                            stderr = None;
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(_) => stderr_done = true,
                }
            }
        }

        match group.child.try_wait() {
            Ok(Some(_status)) => {
                if let Some(ref mut out) = stdout {
                    if !stdout_done {
                        let mut buf = [0u8; 1024];
                        while stdout_buf.len() < PROBE_OUTPUT_MAX {
                            match out.read(&mut buf) {
                                Ok(0) => break,
                                Ok(n) => {
                                    let take = n.min(PROBE_OUTPUT_MAX - stdout_buf.len());
                                    stdout_buf.extend_from_slice(&buf[..take]);
                                }
                                Err(_) => break,
                            }
                        }
                    }
                }
                if let Some(ref mut err) = stderr {
                    if !stderr_done {
                        let mut buf = [0u8; 1024];
                        while stderr_buf.len() < PROBE_OUTPUT_MAX {
                            match err.read(&mut buf) {
                                Ok(0) => break,
                                Ok(n) => {
                                    let take = n.min(PROBE_OUTPUT_MAX - stderr_buf.len());
                                    stderr_buf.extend_from_slice(&buf[..take]);
                                }
                                Err(_) => break,
                            }
                        }
                    }
                }
                group.finish();
                break;
            }
            Ok(None) => {
                let now = Instant::now();
                if now >= deadline {
                    group.finish();
                    bail!(
                        "whole-group budget of {:.2}s exhausted during `{program}` version probe",
                        budget.as_secs_f64()
                    );
                }
                let rem = deadline.saturating_duration_since(now);
                #[cfg(unix)]
                {
                    let mut poll_fds = Vec::with_capacity(2);
                    if let Some(ref out) = stdout {
                        if !stdout_done {
                            poll_fds.push(libc::pollfd {
                                fd: out.as_raw_fd(),
                                events: libc::POLLIN,
                                revents: 0,
                            });
                        }
                    }
                    if let Some(ref err) = stderr {
                        if !stderr_done {
                            poll_fds.push(libc::pollfd {
                                fd: err.as_raw_fd(),
                                events: libc::POLLIN,
                                revents: 0,
                            });
                        }
                    }
                    let timeout_ms = rem.as_millis().min(10) as libc::c_int;
                    if !poll_fds.is_empty() {
                        unsafe {
                            libc::poll(
                                poll_fds.as_mut_ptr(),
                                poll_fds.len() as libc::nfds_t,
                                timeout_ms,
                            );
                        }
                    } else {
                        std::thread::sleep(rem.min(Duration::from_millis(10)));
                    }
                }
                #[cfg(not(unix))]
                {
                    std::thread::sleep(rem.min(Duration::from_millis(10)));
                }
            }
            Err(_) => {
                group.finish();
                bail!("waiting on `{program}` version probe failed");
            }
        }
    }

    let stream = if stdout_buf.iter().any(|byte| !byte.is_ascii_whitespace()) {
        &stdout_buf
    } else {
        &stderr_buf
    };
    let version = String::from_utf8_lossy(stream)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned);
    Ok(version)
}

/// Per-stage receipt: verdict, exit code, elapsed and executed-test count.
#[derive(Debug, Clone)]
pub struct StageReceipt {
    pub verdict: Stage,
    pub exit_code: Option<i32>,
    pub elapsed: Duration,
    pub tests_run: usize,
    pub detail: String,
}

/// Per-recipe receipt. `identity` is the source/tool identity the recipe was
/// produced under; the aggregator requires every receipt to agree with the
/// report identity.
#[derive(Debug, Clone)]
pub struct RecipeReceipt {
    pub name: String,
    pub group: String,
    /// The logical acceptance command (`accept` joined).
    pub route: String,
    /// The resolved executable path actually launched.
    pub program: String,
    pub identity: ToolIdentity,
    pub baseline: StageReceipt,
    pub mutation: StageReceipt,
    pub restore: StageReceipt,
    pub verdict: Verdict,
    /// `Some(reason)` when the recipe could not be executed at all.
    pub refusal: Option<String>,
    /// `Some(reason)` when this recipe's restore was not byte-exact: the shard
    /// was poisoned and the group halted. Never present on a passing receipt.
    pub poison: Option<String>,
    /// The matched named diagnostic/test span from the mutation stage, when one
    /// was observed.
    pub diagnostic_span: Option<String>,
}

impl RecipeReceipt {
    /// Tests executed across the baseline, mutation and restore stages.
    pub fn tests_run(&self) -> usize {
        self.baseline.tests_run + self.mutation.tests_run + self.restore.tests_run
    }

    /// Wall time spent inside this recipe's three stages.
    pub fn elapsed(&self) -> Duration {
        self.baseline.elapsed + self.mutation.elapsed + self.restore.elapsed
    }
}

/// Aggregate of one bounded group invocation.
#[derive(Debug, Clone)]
pub struct GroupReport {
    pub group: String,
    /// The number of recipes in the group (the coverage denominator).
    pub expected: usize,
    /// The recipe names the group must account for, in catalogue order.
    pub expected_names: Vec<String>,
    pub receipts: Vec<RecipeReceipt>,
    /// True only when every recipe is accounted for AND the group deadline never
    /// truncated execution.
    pub complete: bool,
    pub incomplete_reason: Option<String>,
    pub elapsed: Duration,
    pub budget: Duration,
    pub identity: ToolIdentity,
}

impl GroupReport {
    /// Recipes that ran the full baseline/mutation/restore triple.
    pub fn completed(&self) -> usize {
        self.receipts
            .iter()
            .filter(|receipt| matches!(receipt.verdict, Verdict::Pass | Verdict::Fail))
            .count()
    }

    /// Recipes refused by name (route, stale anchor, or a typed runner refusal).
    pub fn refused(&self) -> usize {
        self.count_verdict(Verdict::Refused)
    }

    /// Recipes whose invocation ran out of the whole-group budget.
    pub fn inconclusive(&self) -> usize {
        self.count_verdict(Verdict::Inconclusive)
    }

    fn count_verdict(&self, want: Verdict) -> usize {
        self.receipts
            .iter()
            .filter(|receipt| receipt.verdict == want)
            .count()
    }

    /// Coverage as `(receipts, expected)`.
    pub fn coverage(&self) -> (usize, usize) {
        (self.receipts.len(), self.expected)
    }

    /// The aggregator. Refuses:
    /// * missing coverage — fewer receipts than recipes in the group;
    /// * a report marked incomplete by a truncated whole-group budget;
    /// * duplicate or out-of-group receipt names;
    /// * any receipt whose source/tool identity differs from the report's.
    pub fn verify(&self) -> Result<()> {
        if self.receipts.len() != self.expected {
            bail!(
                "group `{}` coverage incomplete: {} receipt(s) for {} recipe(s)",
                self.group,
                self.receipts.len(),
                self.expected
            );
        }
        if !self.complete {
            bail!(
                "group `{}` report is marked incomplete: {}",
                self.group,
                self.incomplete_reason.as_deref().unwrap_or("unknown")
            );
        }
        let mut seen = BTreeSet::new();
        for receipt in &self.receipts {
            if !seen.insert(receipt.name.as_str()) {
                bail!(
                    "group `{}` has a duplicate receipt for `{}`",
                    self.group,
                    receipt.name
                );
            }
        }
        let expected: BTreeSet<&str> = self.expected_names.iter().map(String::as_str).collect();
        if seen != expected {
            bail!(
                "group `{}` receipts do not match the group membership",
                self.group
            );
        }
        for receipt in &self.receipts {
            if receipt.identity != self.identity {
                bail!(
                    "receipt `{}` carries a different source/tool identity than the report",
                    receipt.name
                );
            }
        }
        Ok(())
    }
}

/// Run every recipe in `group_or_all` (or the whole catalogue for `all`/`*`)
/// against `root`, one at a time, under ONE whole-group deadline.
///
/// Deterministic refusals (unsupported route, stale anchor, missing script) are
/// classified up front and always emitted as receipts, so a budget that expires
/// early cannot silently drop them. Executable recipes then run in catalogue
/// order; each receives the *remaining* group budget, never a fresh allowance.
/// When the deadline expires the loop stops and the report is marked incomplete
/// with the number actually completed.
pub fn run_group(
    catalog: &Catalog,
    group_or_all: &str,
    root: &Path,
    config: &RunnerConfig,
) -> Result<GroupReport> {
    let root = root
        .canonicalize()
        .with_context(|| format!("resolve group root {}", root.display()))?;
    let start = Instant::now();
    let deadline = start + config.budget;
    let identity = ToolIdentity::bind_with_deadline(&root, config, catalog, deadline)?;
    let membership = load_membership(&root)?;
    let selected = select(&membership, group_or_all)?;
    for member in &selected {
        if catalog.get(&member.name).is_none() {
            bail!(
                "catalogue member `{}` (group `{}`) is absent from the typed catalogue",
                member.name,
                member.group
            );
        }
    }

    // Phase 1: deterministic refusals (cheap, no budget consumed).
    let mut refusals: BTreeMap<String, RecipeReceipt> = BTreeMap::new();
    let mut executable: Vec<&Membership> = Vec::new();
    for member in &selected {
        let control = catalog.get(&member.name).expect("membership was checked");
        let reason = control
            .route_reason()
            .or_else(|| control.executable_reason(&root));
        match reason {
            Some(reason) => {
                let program = resolved_program(control, config);
                refusals.insert(
                    member.name.clone(),
                    refusal_receipt(control, &member.group, reason, &identity, program),
                );
            }
            None => executable.push(member),
        }
    }

    // Phase 2: execute the rest in catalogue order under the shared deadline,
    // inside ONE disposable shard root with ONE private target. The shard copy
    // and target are created once and reused by every serial recipe; a PRIVATE
    // task lock derived from the shard serializes that target, and
    // `CARGO_INCREMENTAL=0` (forced in `run_stage`) stops a recipe riding an
    // incremental cache. A restore that is not byte-exact POISONS the shard:
    // the loop halts and the group is marked incomplete.
    let mut executed: BTreeMap<String, RecipeReceipt> = BTreeMap::new();
    let mut incomplete_reason = None;
    if !executable.is_empty() {
        match ShardRoot::create(&root, config, "group", deadline)? {
            None => {
                incomplete_reason = Some(format!(
                    "whole-group budget of {:.2}s exhausted before the disposable shard root was ready",
                    config.budget.as_secs_f64()
                ));
            }
            Some(shard) => {
                for member in executable {
                    if Instant::now() >= deadline {
                        incomplete_reason = Some(format!(
                            "whole-group budget of {:.2}s exhausted before `{}`",
                            config.budget.as_secs_f64(),
                            member.name
                        ));
                        break;
                    }
                    let control = catalog.get(&member.name).expect("membership was checked");
                    let program = resolved_program(control, config);
                    let recipe_config = RunnerConfig {
                        budget: deadline.saturating_duration_since(Instant::now()),
                        overrides: config.overrides.clone(),
                        scratch: config.scratch.clone(),
                    };
                    let (receipt, poison) = match run_control_prepared(
                        control,
                        shard.path(),
                        shard.target(),
                        &recipe_config,
                        start,
                        deadline,
                    ) {
                        Ok(report) => {
                            let poison = report.poison.clone();
                            (
                                receipt_from_report(
                                    control,
                                    &member.group,
                                    report,
                                    &identity,
                                    program,
                                ),
                                poison,
                            )
                        }
                        Err(error) => {
                            let paths: Vec<&str> =
                                control.edit_set().iter().map(|e| e.path).collect();
                            let path_desc = if paths.is_empty() {
                                control.path.as_deref().unwrap_or("unknown").to_owned()
                            } else {
                                paths.join(", ")
                            };
                            let poison_reason = format!(
                                "recipe `{}` failed on [{path_desc}]: {error:#}",
                                member.name
                            );
                            let mut receipt = refusal_receipt(
                                control,
                                &member.group,
                                format!("{error:#}"),
                                &identity,
                                program,
                            );
                            receipt.verdict = Verdict::Fail;
                            receipt.poison = Some(poison_reason.clone());
                            (receipt, Some(poison_reason))
                        }
                    };
                    executed.insert(member.name.clone(), receipt);
                    if let Some(reason) = poison {
                        incomplete_reason = Some(format!(
                            "POISON BARRIER: `{}` left the shard un-restored ({reason}); the group halted and is incomplete",
                            member.name
                        ));
                        break;
                    }
                    if Instant::now() >= deadline {
                        incomplete_reason = Some(format!(
                            "whole-group budget of {:.2}s exhausted during `{}`",
                            config.budget.as_secs_f64(),
                            member.name
                        ));
                        break;
                    }
                }
            }
        }
    }

    // Phase 3: assemble in catalogue order; a recipe with neither a refusal nor
    // an execution has no receipt and therefore fails coverage.
    let mut receipts = Vec::with_capacity(selected.len());
    for member in &selected {
        if let Some(receipt) = refusals.remove(&member.name) {
            receipts.push(receipt);
        } else if let Some(receipt) = executed.remove(&member.name) {
            receipts.push(receipt);
        }
    }
    let expected = selected.len();
    let complete = receipts.len() == expected && incomplete_reason.is_none();
    Ok(GroupReport {
        group: group_or_all.to_owned(),
        expected,
        expected_names: selected.iter().map(|member| member.name.clone()).collect(),
        receipts,
        complete,
        incomplete_reason,
        elapsed: start.elapsed(),
        budget: config.budget,
        identity,
    })
}

/// Read group membership from the catalogue at `root`.
fn load_membership(root: &Path) -> Result<Vec<Membership>> {
    let path = root.join(CATALOG_REL);
    let text = fs::read_to_string(&path)
        .with_context(|| format!("cannot read control catalogue {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| {
        format!(
            "control catalogue {} membership is malformed",
            path.display()
        )
    })
}

/// Select recipes for `group`, preserving catalogue order. `all`/`*` selects the
/// whole catalogue; an unknown group is refused rather than silently empty.
fn select<'a>(membership: &'a [Membership], group: &str) -> Result<Vec<&'a Membership>> {
    if ALL_GROUPS.contains(&group) {
        if membership.is_empty() {
            bail!("control catalogue has no recipes");
        }
        return Ok(membership.iter().collect());
    }
    let selected: Vec<&Membership> = membership
        .iter()
        .filter(|member| member.group == group)
        .collect();
    if selected.is_empty() {
        bail!("no recipes in control group `{group}`");
    }
    Ok(selected)
}

fn resolved_program(control: &Control, config: &RunnerConfig) -> String {
    config
        .overrides
        .get(control.program())
        .cloned()
        .unwrap_or_else(|| control.program().to_owned())
}

fn stage_receipt(outcome: &StageOutcome) -> StageReceipt {
    StageReceipt {
        verdict: outcome.verdict.clone(),
        exit_code: outcome.exit_code,
        elapsed: outcome.elapsed,
        tests_run: outcome.tests_run,
        detail: outcome.detail.clone(),
    }
}

fn receipt_from_report(
    control: &Control,
    group: &str,
    report: ControlReport,
    identity: &ToolIdentity,
    program: String,
) -> RecipeReceipt {
    let diagnostic_span = diagnostic_span(control, &report.mutation);
    let verdict = report.verdict.clone();
    let refusal = (verdict == Verdict::Refused).then(|| report.detail.clone());
    RecipeReceipt {
        name: control.name.clone(),
        group: group.to_owned(),
        route: control.accept.join(" "),
        program,
        identity: identity.clone(),
        baseline: stage_receipt(&report.baseline),
        mutation: stage_receipt(&report.mutation),
        restore: stage_receipt(&report.restore),
        verdict,
        refusal,
        poison: report.poison,
        diagnostic_span,
    }
}

fn refusal_receipt(
    control: &Control,
    group: &str,
    reason: String,
    identity: &ToolIdentity,
    program: String,
) -> RecipeReceipt {
    let stage = |name: &str| StageReceipt {
        verdict: Stage::Refused,
        exit_code: None,
        elapsed: Duration::ZERO,
        tests_run: 0,
        detail: format!("{name} refused before execution: {reason}"),
    };
    RecipeReceipt {
        name: control.name.clone(),
        group: group.to_owned(),
        route: control.accept.join(" "),
        program,
        identity: identity.clone(),
        baseline: stage("baseline"),
        mutation: stage("mutation"),
        restore: stage("restore"),
        verdict: Verdict::Refused,
        refusal: Some(reason),
        poison: None,
        diagnostic_span: None,
    }
}

/// The first mutation-stage line naming the expected test or diagnostic marker,
/// length-capped. `None` when no named signal was observed.
fn diagnostic_span(control: &Control, mutation: &StageOutcome) -> Option<String> {
    let output = &mutation.output_tail;
    let line = control
        .expect_output
        .as_deref()
        .filter(|marker| !marker.is_empty())
        .and_then(|marker| output.lines().find(|line| line.contains(marker)))
        .or_else(|| {
            control.expected_test().and_then(|test| {
                output
                    .lines()
                    .find(|line| line.trim_end().contains("FAILED") && line.contains(test))
            })
        })?;
    let trimmed = line.trim();
    let mut end = trimmed.len().min(SPAN_MAX);
    while end < trimmed.len() && !trimmed.is_char_boundary(end) {
        end += 1;
    }
    Some(trimmed[..end].to_owned())
}
