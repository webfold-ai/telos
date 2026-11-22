//! Control-runner consumer for `control_catalog.json`.
//!
//! Each catalogue entry is a recipe: a source mutation plus the acceptance
//! command that must notice it. Running one means baseline (green), seeded
//! mutation (red) then restore (green) inside a throwaway copy of the tree with
//! a private `CARGO_TARGET_DIR`. The budget is a single whole-invocation
//! monotonic ceiling shared by all three stages (and by tree copying and log
//! reads), not a per-stage allowance. A cargo invocation that ran zero tests is
//! refused before any non-zero exit is considered, and a mutation is red only
//! when the acceptance command NAMES the expected test and/or diagnostic and
//! that named signal is observed. Neither a timeout, a missing tool, a build
//! failure nor an unrelated failure can be reported as a pass.

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[path = "controls_classify.rs"]
mod evidence;
use evidence::{classify, tail};
#[allow(unused_imports)]
pub use evidence::{parse_test_counts, read_logs, TestCounts, MAX_READ_BYTES};

#[path = "controls_io.rs"]
mod io;
use io::COPY_CHUNK_BYTES;
pub(crate) use io::{read_file_bounded, write_file_bounded};

// The disposable shard-root lifecycle (one private tree copy, one private
// `CARGO_TARGET_DIR` reused across a group's serial recipes, one private task
// lock) lives in its own declared helper so `controls.rs` stays under the
// 1200-line cap.
#[path = "controls_shard.rs"]
pub(crate) mod shard;

/// The private `CARGO_TARGET_DIR` directory name used inside every disposable
/// control root. Shared by the single-recipe `run_control` and the group
/// `ShardRoot` so the two paths cannot drift.
pub(crate) const TARGET_DIR_NAME: &str = ".intent-control-target";

/// Programs the executor knows how to launch.
pub const SUPPORTED_PROGRAMS: &[&str] = &["cargo", "python3", "bash"];
/// Upper bound on `--budget-seconds`; the accepted whole-invocation ceiling is
/// 540 s. A larger (or zero) request is refused as unbounded.
pub const MAX_BUDGET_SECS: u64 = 540;
/// `cargo` flags that consume the following argument, so it is not a test name.
const CARGO_VALUE_FLAGS: &[&str] = &[
    "-p",
    "--package",
    "--test",
    "--features",
    "-F",
    "--target",
    "--manifest-path",
    "--color",
    "-j",
    "--jobs",
    "--profile",
    "--message-format",
    "--logfile",
];

/// One catalogue entry.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub name: String,
    pub why: String,
    pub group: String,
    pub accept: Vec<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub old: Option<String>,
    #[serde(default)]
    pub new: Option<String>,
    /// Multi-file edit shape: each element is `[path, old, new]`.
    #[serde(default)]
    pub edits: Option<Vec<Vec<String>>>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub expect_output: Option<String>,
}

/// A normalised `(path, old, new)` mutation triple.
#[derive(Debug, Clone, Copy)]
pub struct Edit<'a> {
    pub path: &'a str,
    pub old: &'a str,
    pub new: &'a str,
}

impl Control {
    pub fn program(&self) -> &str {
        self.accept.first().map(String::as_str).unwrap_or("")
    }

    /// The mutation triples regardless of whether the entry used the single
    /// `path`/`old`/`new` shape or the `edits` list shape.
    pub fn edit_set(&self) -> Vec<Edit<'_>> {
        if let Some(edits) = &self.edits {
            edits
                .iter()
                .filter_map(|triple| match triple.as_slice() {
                    [path, old, new] => Some(Edit { path, old, new }),
                    _ => None,
                })
                .collect()
        } else if let (Some(path), Some(old), Some(new)) = (
            self.path.as_deref(),
            self.old.as_deref(),
            self.new.as_deref(),
        ) {
            vec![Edit { path, old, new }]
        } else {
            Vec::new()
        }
    }

    /// The named test this acceptance command expects to fail on the seeded
    /// mutation, taken from a `cargo test ... <filter>` positional argument.
    /// `None` when the command names no test (only the diagnostic marker may
    /// then supply attribution).
    pub fn expected_test(&self) -> Option<&str> {
        if self.program() != "cargo" {
            return None;
        }
        let mut args = self.accept.iter().skip(1);
        // Skip cargo's own subcommand word (`test`).
        if args.next().map(String::as_str) != Some("test") {
            return None;
        }
        let mut named = None;
        let rest: Vec<&str> = args.map(String::as_str).collect();
        let mut index = 0;
        while index < rest.len() {
            let arg = rest[index];
            if arg == "--" {
                index += 1;
                continue;
            }
            if CARGO_VALUE_FLAGS.contains(&arg) {
                index += 2;
                continue;
            }
            if arg.starts_with('-') {
                index += 1;
                continue;
            }
            named = Some(arg);
            index += 1;
        }
        named
    }

    /// The token this row DECLARES the acceptance command must print when the
    /// mutation is caught: an explicit `expect_output` marker, else the test name
    /// the accept command names. `None` when the row declares neither, and such a
    /// row cannot be attributed on a nonzero exit alone.
    pub fn declared_signal(&self) -> Option<&str> {
        self.expect_output
            .as_deref()
            .filter(|marker| !marker.is_empty())
            .or_else(|| self.expected_test())
    }

    /// An acceptance route this runner cannot execute faithfully. Such a recipe
    /// is refused by name rather than certified from a command that never ran.
    pub fn route_reason(&self) -> Option<String> {
        if self.program() == "cargo" && self.accept.get(1).map(String::as_str) != Some("test") {
            let subcommand = self.accept.get(1).map(String::as_str).unwrap_or("");
            return Some(format!(
                "cargo route `cargo {subcommand}` produces no test evidence"
            ));
        }
        if let Some(arg) = self
            .accept
            .iter()
            .find(|arg| arg.contains("lake") || arg.contains("intent-toolchain"))
        {
            return Some(format!(
                "toolchain route cannot be isolated by the control runner: `{arg}`"
            ));
        }
        None
    }

    /// Does the acceptance command point at production source rather than the
    /// throwaway copy? A wrapper carrying the absolute source path would test
    /// the live tree instead of the mutated copy, so it is refused.
    fn references_production_source(&self, root: &Path) -> Option<String> {
        let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let needle = canonical.to_string_lossy().into_owned();
        for arg in &self.accept {
            if !needle.is_empty() && arg.contains(&needle) {
                return Some(format!(
                    "accept command references the production source tree `{needle}`"
                ));
            }
            let path = Path::new(arg);
            if path.is_absolute() {
                if let Ok(resolved) = path.canonicalize() {
                    if resolved != canonical && resolved.starts_with(&canonical) {
                        return Some(format!(
                            "accept command points at production source `{}`",
                            resolved.display()
                        ));
                    }
                }
            }
        }
        None
    }

    /// `None` when this implementation can run the recipe against `root`;
    /// otherwise a fail-closed reason.
    pub fn executable_reason(&self, root: &Path) -> Option<String> {
        if !SUPPORTED_PROGRAMS.contains(&self.program()) {
            return Some(format!("unsupported program `{}`", self.program()));
        }
        if let Some(reason) = self.route_reason() {
            return Some(reason);
        }
        if let Some(reason) = self.references_production_source(root) {
            return Some(reason);
        }
        if self.program() == "python3" {
            if let Some(script) = self.accept.get(1) {
                let base = self
                    .cwd
                    .as_deref()
                    .map(|cwd| root.join(cwd))
                    .unwrap_or_else(|| root.to_path_buf());
                if !base.join(script).is_file() && !root.join(script).is_file() {
                    return Some(format!("missing script `{script}`"));
                }
            }
        }
        if let Some(cwd) = &self.cwd {
            if !root.join(cwd).is_dir() {
                return Some(format!("missing cwd `{cwd}`"));
            }
        }
        for edit in self.edit_set() {
            let path = root.join(edit.path);
            let text = match fs::read_to_string(&path) {
                Ok(text) => text,
                Err(error) => return Some(format!("cannot read `{}`: {error}", edit.path)),
            };
            match text.matches(edit.old).count() {
                0 => return Some(format!("anchor absent in `{}`", edit.path)),
                1 => {}
                count => {
                    return Some(format!(
                        "anchor is not unique ({count} matches) in `{}`",
                        edit.path
                    ))
                }
            }
        }
        if self.edit_set().is_empty() {
            return Some("no mutation edits".to_owned());
        }
        None
    }
}

/// The typed catalogue. Construction is fail-closed: every malformed entry is
/// reported and the whole load is rejected rather than entries being skipped.
#[derive(Debug)]
pub struct Catalog {
    controls: Vec<Control>,
}

impl Catalog {
    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("cannot read control catalogue {}", path.display()))?;
        Self::from_json(&text).with_context(|| format!("control catalogue {}", path.display()))
    }

    pub fn from_json(text: &str) -> Result<Self> {
        let controls: Vec<Control> = serde_json::from_str(text)
            .context("control catalogue does not match the typed schema")?;
        let problems = validate(&controls);
        if !problems.is_empty() {
            bail!(
                "control catalogue rejected: {} problem(s): {}",
                problems.len(),
                problems.join("; ")
            );
        }
        Ok(Self { controls })
    }

    pub fn len(&self) -> usize {
        self.controls.len()
    }

    pub fn get(&self, name: &str) -> Option<&Control> {
        self.controls.iter().find(|control| control.name == name)
    }

    /// The catalogue's controls in declaration order. Borrowed read-only for the
    /// frozen route-binding check in `controls_route`; no mutation is reachable
    /// through this borrow. Consumed by the test-compiled route-contract module
    /// (the same `#[path]`-included pattern as `controls_prototype`), hence the
    /// allowance in the binary.
    #[allow(dead_code)]
    pub fn controls(&self) -> &[Control] {
        &self.controls
    }

    /// Build a catalogue from already-typed controls, running the SAME
    /// fail-closed validation as [`Catalog::from_json`] (a malformed entry is
    /// reported and the whole set rejected). Used by route-binding tests that
    /// must derive a mutated catalogue without re-serialising JSON.
    #[allow(dead_code)]
    pub fn from_controls(controls: Vec<Control>) -> Result<Self> {
        let problems = validate(&controls);
        if !problems.is_empty() {
            bail!(
                "control catalogue rejected: {} problem(s): {}",
                problems.len(),
                problems.join("; ")
            );
        }
        Ok(Self { controls })
    }

    /// Entries this implementation cannot execute against `root`, with reasons.
    pub fn unsupported(&self, root: &Path) -> Vec<(String, String)> {
        let mut unsupported = self
            .controls
            .iter()
            .filter_map(|control| {
                control
                    .executable_reason(root)
                    .map(|reason| (control.name.clone(), reason))
            })
            .collect::<Vec<_>>();
        unsupported.sort();
        unsupported
    }
}

fn validate(controls: &[Control]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, control) in controls.iter().enumerate() {
        let label = if control.name.trim().is_empty() {
            format!("#{index}")
        } else {
            format!("`{}`", control.name)
        };
        if control.name.trim().is_empty() {
            problems.push(format!("{label}: empty control id"));
        } else if !seen.insert(control.name.clone()) {
            problems.push(format!("{label}: duplicate control id"));
        }
        if control.why.trim().is_empty() {
            problems.push(format!("{label}: empty `why`"));
        }
        if control.group.trim().is_empty() {
            problems.push(format!("{label}: empty `group`"));
        }
        if control.accept.is_empty() {
            problems.push(format!("{label}: empty `accept` command"));
        } else if !SUPPORTED_PROGRAMS.contains(&control.program()) {
            problems.push(format!(
                "{label}: unsupported program `{}`",
                control.program()
            ));
        }
        if control.expect_output.as_deref().is_some_and(str::is_empty) {
            problems.push(format!("{label}: empty `expect_output` marker"));
        }
        if let Some(cwd) = &control.cwd {
            if !is_relative_clean(cwd) {
                problems.push(format!("{label}: unsafe `cwd` `{cwd}`"));
            }
        }
        match &control.edits {
            Some(edits) => {
                if control.path.is_some() || control.old.is_some() || control.new.is_some() {
                    problems.push(format!(
                        "{label}: mixes the `edits` shape with `path`/`old`/`new`"
                    ));
                }
                if edits.is_empty() {
                    problems.push(format!("{label}: empty `edits` list"));
                }
                for (slot, triple) in edits.iter().enumerate() {
                    match triple.as_slice() {
                        [path, old, new] => {
                            if !is_relative_clean(path) {
                                problems
                                    .push(format!("{label}: edits[{slot}] unsafe path `{path}`"));
                            }
                            if old.is_empty() {
                                problems.push(format!("{label}: edits[{slot}] has empty `old`"));
                            }
                            if old == new {
                                problems.push(format!(
                                    "{label}: edits[{slot}] `old` equals `new` (no-op mutation)"
                                ));
                            }
                        }
                        other => problems.push(format!(
                            "{label}: edits[{slot}] is not a [path, old, new] triple ({} field(s))",
                            other.len()
                        )),
                    }
                }
            }
            None => match (
                control.path.as_deref(),
                control.old.as_deref(),
                control.new.as_deref(),
            ) {
                (Some(path), Some(old), Some(new)) => {
                    if !is_relative_clean(path) {
                        problems.push(format!("{label}: unsafe path `{path}`"));
                    }
                    if old.is_empty() {
                        problems.push(format!("{label}: empty `old`"));
                    }
                    if old == new {
                        problems.push(format!("{label}: `old` equals `new` (no-op mutation)"));
                    }
                }
                _ => problems.push(format!(
                    "{label}: neither a complete `path`/`old`/`new` mutation nor an `edits` list"
                )),
            },
        }
    }
    problems
}

fn is_relative_clean(value: &str) -> bool {
    if value.trim().is_empty() || value.starts_with('~') {
        return false;
    }
    let path = Path::new(value);
    !path.is_absolute()
        && !path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
}

/// Outcome of one accept-command run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    Green,
    Red,
    Inconclusive,
    Refused,
}

/// Overall outcome of a baseline/mutation/restore triple.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail,
    Inconclusive,
    Refused,
}

#[derive(Debug, Clone)]
pub struct StageOutcome {
    pub stage: String,
    pub verdict: Stage,
    pub exit_code: Option<i32>,
    pub elapsed: Duration,
    pub tests_run: usize,
    pub detail: String,
    pub output_tail: String,
}

#[derive(Debug, Clone)]
pub struct ControlReport {
    pub name: String,
    pub baseline: StageOutcome,
    pub mutation: StageOutcome,
    pub restore: StageOutcome,
    pub verdict: Verdict,
    pub detail: String,
    /// `Some(reason)` when the seeded mutation was not restored BYTE-EXACTLY:
    /// the shard is dirty. The group layer MUST halt on a poisoned report and
    /// mark the group incomplete; a poisoned recipe can never fall through as
    /// green.
    pub poison: Option<String>,
    /// Invocation-level wall time and the whole-invocation budget it ran under.
    pub elapsed: Duration,
    pub budget: Duration,
}

impl ControlReport {
    pub fn passed(&self) -> bool {
        self.verdict == Verdict::Pass
    }
}

/// A terminal report for an invocation that ended before (or instead of) the
/// baseline/mutation/restore triple: a refused route or an exhausted budget.
fn terminal_report(
    control: &Control,
    verdict: Verdict,
    stage_verdict: Stage,
    detail: String,
    budget: Duration,
    elapsed: Duration,
) -> ControlReport {
    let detail = format!(
        "{detail} (invocation {:.2}s of {:.2}s budget)",
        elapsed.as_secs_f64(),
        budget.as_secs_f64()
    );
    let stage = |name: &str| StageOutcome {
        stage: name.to_owned(),
        verdict: stage_verdict.clone(),
        exit_code: None,
        elapsed: Duration::ZERO,
        tests_run: 0,
        detail: detail.clone(),
        output_tail: String::new(),
    };
    ControlReport {
        name: control.name.clone(),
        baseline: stage("baseline"),
        mutation: stage("mutation"),
        restore: stage("restore"),
        verdict,
        detail,
        poison: None,
        elapsed,
        budget,
    }
}

/// An inconclusive stage for a phase the invocation never reached.
fn budget_stage(
    name: &str,
    detail: &str,
    budget: Duration,
    invocation_start: Instant,
) -> StageOutcome {
    let elapsed = invocation_start.elapsed();
    StageOutcome {
        stage: name.to_owned(),
        verdict: Stage::Inconclusive,
        exit_code: None,
        elapsed: Duration::ZERO,
        tests_run: 0,
        detail: format!(
            "{detail} (invocation {:.2}s of {:.2}s budget)",
            elapsed.as_secs_f64(),
            budget.as_secs_f64()
        ),
        output_tail: String::new(),
    }
}

/// Assemble a report from real stage outcomes and charge the invocation total.
/// A non-empty `poison` dominates the stage verdict: a shard that was not
/// restored byte-exactly is a `Fail` carrying the reason, never a pass.
fn finish_report(
    control: &Control,
    baseline: StageOutcome,
    mutation: StageOutcome,
    restore: StageOutcome,
    poison: Option<String>,
    invocation_start: Instant,
    budget: Duration,
) -> ControlReport {
    let (mut verdict, mut detail) = overall(&baseline, &mutation, &restore);
    if let Some(reason) = &poison {
        verdict = Verdict::Fail;
        detail = format!("POISON BARRIER: {reason}; the shard is dirty and the group must halt");
    }
    let elapsed = invocation_start.elapsed();
    ControlReport {
        name: control.name.clone(),
        baseline,
        mutation,
        restore,
        verdict,
        detail: format!(
            "{detail} (invocation {:.2}s of {:.2}s budget)",
            elapsed.as_secs_f64(),
            budget.as_secs_f64()
        ),
        poison,
        elapsed,
        budget,
    }
}

/// How a command is launched.
#[derive(Debug, Clone)]
pub struct RunnerConfig {
    pub budget: Duration,
    /// Logical program name -> executable path (used by tests for a stub cargo).
    pub overrides: BTreeMap<String, String>,
    /// Parent for throwaway copies; defaults to the system temporary directory.
    pub scratch: Option<PathBuf>,
}

impl Default for RunnerConfig {
    fn default() -> Self {
        Self {
            budget: Duration::from_secs(120),
            overrides: BTreeMap::new(),
            scratch: None,
        }
    }
}

/// Run `id` from `catalog` against `root`, never mutating the working tree.
pub fn run_control(
    catalog: &Catalog,
    id: &str,
    root: &Path,
    config: &RunnerConfig,
) -> Result<ControlReport> {
    let control = catalog
        .get(id)
        .with_context(|| format!("no control `{id}` in the catalogue"))?;
    // A route this runner cannot isolate or execute faithfully is refused by
    // name, never certified from a command that never ran.
    if let Some(route) = control.route_reason() {
        return Ok(terminal_report(
            control,
            Verdict::Refused,
            Stage::Refused,
            format!("unsupported route: {route}"),
            config.budget,
            Duration::ZERO,
        ));
    }
    if let Some(reason) = control.executable_reason(root) {
        bail!("control `{id}` is not executable: {reason}");
    }
    let root = root
        .canonicalize()
        .with_context(|| format!("resolve root {}", root.display()))?;
    // One monotonic ceiling for the whole invocation, checked DURING the shard
    // allocation, copy, snapshot, apply, restore and stage phases as well as at
    // their start. Single-control and group runs share ONE disposable-shard
    // allocator (`shard::ShardRoot`) and its private task lock, so the two paths
    // cannot drift.
    let invocation_start = Instant::now();
    let deadline = invocation_start + config.budget;
    let shard = match shard::ShardRoot::prepare(&root, config, id, deadline) {
        Ok(shard::ShardCreate::Ready(shard)) => shard,
        Ok(shard::ShardCreate::Exhausted(stage)) => {
            return Ok(terminal_report(
                control,
                Verdict::Inconclusive,
                Stage::Inconclusive,
                format!("whole-invocation budget exhausted {}", stage.detail()),
                config.budget,
                invocation_start.elapsed(),
            ))
        }
        Err(error) => {
            // A private shard lock held elsewhere is a TYPED refusal, never a
            // hang and never a pass: report it as `Refused` at the invocation
            // level so the caller sees the same refusal the lock carries.
            if let Some(lock) = error.downcast_ref::<shard::LockDeadline>() {
                return Ok(terminal_report(
                    control,
                    Verdict::Refused,
                    Stage::Refused,
                    lock.to_string(),
                    config.budget,
                    invocation_start.elapsed(),
                ));
            }
            return Err(error);
        }
    };

    shard::run_control_prepared(
        control,
        shard.path(),
        shard.target(),
        config,
        invocation_start,
        deadline,
    )
}

/// A snapshot of one mutation target: its path and the bytes to restore.
type Snapshot = (PathBuf, Vec<u8>);

/// Snapshot each mutation target with a deadline-checked, chunked read.
fn snapshot_edits(
    control: &Control,
    dir: &Path,
    deadline: Instant,
) -> Result<Option<Vec<Snapshot>>> {
    let mut snapshots = Vec::new();
    for edit in control.edit_set() {
        if Instant::now() >= deadline {
            return Ok(None);
        }
        let path = dir.join(edit.path);
        match read_file_bounded(&path, deadline, COPY_CHUNK_BYTES)? {
            Some(bytes) => snapshots.push((path, bytes)),
            None => return Ok(None),
        }
    }
    Ok(Some(snapshots))
}

/// Returns `false` if the deadline was reached before the mutation was applied.
fn apply_forward(control: &Control, dir: &Path, deadline: Instant) -> Result<bool> {
    for edit in control.edit_set() {
        if Instant::now() >= deadline {
            return Ok(false);
        }
        let path = dir.join(edit.path);
        let Some(bytes) = read_file_bounded(&path, deadline, COPY_CHUNK_BYTES)? else {
            return Ok(false);
        };
        let text = String::from_utf8(bytes)
            .with_context(|| format!("mutation target {} is not UTF-8", path.display()))?;
        let count = text.matches(edit.old).count();
        if count != 1 {
            bail!(
                "seeded mutation anchor matched {count} time(s) in {} (expected exactly 1)",
                edit.path
            );
        }
        let mutated = text.replacen(edit.old, edit.new, 1);
        if !write_file_bounded(&path, mutated.as_bytes(), deadline, COPY_CHUNK_BYTES)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Result of restoring every mutated file from its pre-mutation snapshot.
pub(crate) enum RestoreState {
    /// Every file was rewritten and re-read byte-for-byte identical.
    Restored,
    /// The deadline was reached before a complete write/read-back.
    Deadline,
    /// A file could not be rewritten, or was not byte-identical after rewrite:
    /// the shard is dirty and the group layer must halt.
    Poisoned(String),
}

/// Restore every mutated file from its pre-mutation snapshot and then RE-READ
/// it to require full PRE/POST BYTE EQUALITY.
///
/// A write that cannot finish inside the deadline is `Deadline` (the existing
/// budget path). A failed write, a failed read-back, or bytes that differ from
/// the snapshot byte-for-byte is `Poisoned`: the shard can no longer be trusted
/// for a later recipe.
pub(crate) fn restore_and_verify(
    snapshots: &[Snapshot],
    deadline: Instant,
) -> Result<RestoreState> {
    for (path, bytes) in snapshots {
        match write_file_bounded(path, bytes, deadline, COPY_CHUNK_BYTES) {
            Ok(true) => {}
            Ok(false) => return Ok(RestoreState::Deadline),
            Err(error) => {
                return Ok(RestoreState::Poisoned(format!(
                    "restoring `{}` failed: {error:#}",
                    path.display()
                )))
            }
        }
    }
    for (path, bytes) in snapshots {
        let found = match read_file_bounded(path, deadline, COPY_CHUNK_BYTES) {
            Ok(Some(found)) => found,
            Ok(None) => return Ok(RestoreState::Deadline),
            Err(error) => {
                return Ok(RestoreState::Poisoned(format!(
                    "reading back `{}` failed: {error:#}",
                    path.display()
                )))
            }
        };
        if found != *bytes {
            return Ok(RestoreState::Poisoned(format!(
                "`{}` is not byte-exact after restore: {} byte(s) on disk vs {} pre-mutation byte(s)",
                path.display(),
                found.len(),
                bytes.len()
            )));
        }
    }
    Ok(RestoreState::Restored)
}

#[allow(clippy::too_many_arguments)]
fn run_stage(
    control: &Control,
    dir: &Path,
    target: &Path,
    config: &RunnerConfig,
    invocation_start: Instant,
    deadline: Instant,
    stage: &str,
    expect_red: bool,
) -> Result<StageOutcome> {
    if Instant::now() >= deadline {
        return Ok(StageOutcome {
            stage: stage.to_owned(),
            verdict: Stage::Inconclusive,
            exit_code: None,
            elapsed: Duration::ZERO,
            tests_run: 0,
            detail: format!(
                "whole-invocation budget of {}s already exhausted (invocation {:.2}s)",
                config.budget.as_secs_f64(),
                invocation_start.elapsed().as_secs_f64()
            ),
            output_tail: String::new(),
        });
    }
    let program = config
        .overrides
        .get(control.program())
        .cloned()
        .unwrap_or_else(|| control.program().to_owned());
    let cwd = match &control.cwd {
        Some(cwd) => dir.join(cwd),
        None => dir.to_path_buf(),
    };
    let log_dir = dir.join(".intent-control-logs");
    fs::create_dir_all(&log_dir).with_context(|| format!("create {}", log_dir.display()))?;
    let out_path = log_dir.join(format!("{stage}.out"));
    let err_path = log_dir.join(format!("{stage}.err"));
    let out =
        fs::File::create(&out_path).with_context(|| format!("create {}", out_path.display()))?;
    let err =
        fs::File::create(&err_path).with_context(|| format!("create {}", err_path.display()))?;

    let mut command = Command::new(&program);
    command
        .args(control.accept.iter().skip(1))
        .current_dir(&cwd)
        .env("CARGO_TARGET_DIR", target)
        .env("CARGO_TERM_COLOR", "never")
        .env("CARGO_INCREMENTAL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }

    let started = Instant::now();
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return Ok(StageOutcome {
                stage: stage.to_owned(),
                verdict: Stage::Inconclusive,
                exit_code: None,
                elapsed: started.elapsed(),
                tests_run: 0,
                detail: format!("cannot spawn `{program}`: {error}"),
                output_tail: String::new(),
            })
        }
    };
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                // The ceiling is the whole-invocation deadline, not a fresh
                // per-stage allowance, so descendants cannot extend it.
                if Instant::now() >= deadline {
                    timed_out = true;
                    kill_tree(&mut child);
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => {
                kill_tree(&mut child);
                return Ok(StageOutcome {
                    stage: stage.to_owned(),
                    verdict: Stage::Inconclusive,
                    exit_code: None,
                    elapsed: started.elapsed(),
                    tests_run: 0,
                    detail: format!("waiting on `{program}` failed: {error}"),
                    output_tail: String::new(),
                });
            }
        }
    };
    let elapsed = started.elapsed();
    // The read is bounded (tail only) and its cost is charged against the same
    // whole-invocation ceiling.
    let output = read_logs(&out_path, &err_path);
    let timed_out = timed_out || Instant::now() >= deadline;
    let exit_code = status.and_then(|status| status.code());
    let (verdict, detail, tests_run) = classify(
        control.program(),
        config.budget,
        timed_out,
        exit_code,
        &output,
        control.expect_output.as_deref(),
        control.expected_test(),
        expect_red,
    );
    // A row declaring NO expected-diagnostic token can never be attributed: its
    // verdict would rest on a nonzero exit alone, which cannot distinguish a
    // caught mutation from a non-compiling mutation, a renamed test or a missing
    // binary. Refused BY NAME, and any such refusal names BOTH halves of the
    // comparison: the token declared and what was observed. Applied after the
    // timeout and zero-test refusals so a transport fault still reports itself.
    if expect_red && control.declared_signal().is_none() {
        return Ok(StageOutcome {
            stage: stage.to_owned(),
            verdict: Stage::Refused,
            exit_code,
            elapsed,
            tests_run: 0,
            detail:
                "declares no expected-diagnostic token; a nonzero exit alone cannot distinguish a \
                 caught mutation from a build failure, a renamed test or a missing binary (set \
                 `expect_output` or name the test in `accept`)"
                    .to_owned(),
            output_tail: tail(&output),
        });
    }
    let detail = if expect_red && verdict == Stage::Refused {
        format!(
            "{detail}; expected token `{}`, observed exit {:?} and {} byte(s) of output with no \
             such token",
            control.declared_signal().unwrap_or("(none declared)"),
            exit_code,
            output.len()
        )
    } else {
        detail.to_owned()
    };
    let detail = format!(
        "{detail} (invocation {:.2}s of {:.2}s budget)",
        invocation_start.elapsed().as_secs_f64(),
        config.budget.as_secs_f64()
    );
    Ok(StageOutcome {
        stage: stage.to_owned(),
        verdict,
        exit_code,
        elapsed,
        tests_run,
        detail,
        output_tail: tail(&output),
    })
}

fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn overall(
    baseline: &StageOutcome,
    mutation: &StageOutcome,
    restore: &StageOutcome,
) -> (Verdict, String) {
    if [baseline, mutation, restore]
        .iter()
        .any(|stage| stage.verdict == Stage::Inconclusive)
    {
        let stages = [baseline, mutation, restore]
            .iter()
            .filter(|stage| stage.verdict == Stage::Inconclusive)
            .map(|stage| stage.stage.clone())
            .collect::<Vec<_>>()
            .join(", ");
        return (
            Verdict::Inconclusive,
            format!("budget exceeded in {stages}"),
        );
    }
    if [baseline, mutation, restore]
        .iter()
        .any(|stage| stage.verdict == Stage::Refused)
    {
        let stages = [baseline, mutation, restore]
            .iter()
            .filter(|stage| stage.verdict == Stage::Refused)
            .map(|stage| stage.stage.clone())
            .collect::<Vec<_>>()
            .join(", ");
        return (
            Verdict::Refused,
            format!("zero-test invocation refused in {stages}"),
        );
    }
    if baseline.verdict != Stage::Green {
        return (Verdict::Fail, "baseline was not green".to_owned());
    }
    if mutation.verdict != Stage::Red {
        return (
            Verdict::Fail,
            "seeded mutation was not detected (mutation stage not red)".to_owned(),
        );
    }
    if restore.verdict != Stage::Green {
        return (Verdict::Fail, "restore was not green".to_owned());
    }
    (
        Verdict::Pass,
        "baseline green, mutation red, restore green".to_owned(),
    )
}

/// CLI entry point, mirroring `gates::run`. This is not wired into `main.rs`.
pub fn run(args: &[String]) -> Result<()> {
    let mut root = None::<PathBuf>;
    let mut catalog_path = None::<PathBuf>;
    let mut control = None::<String>;
    let mut budget = 120u64;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => {
                index += 1;
                root = Some(PathBuf::from(
                    args.get(index).context("--root requires a path")?,
                ));
            }
            "--catalog" => {
                index += 1;
                catalog_path = Some(PathBuf::from(
                    args.get(index).context("--catalog requires a path")?,
                ));
            }
            "--control" => {
                index += 1;
                control = Some(args.get(index).context("--control requires an id")?.clone());
            }
            "--budget-seconds" => {
                index += 1;
                budget = args
                    .get(index)
                    .context("--budget-seconds requires an integer")?
                    .parse()
                    .context("--budget-seconds must be an integer")?;
                if budget == 0 || budget > MAX_BUDGET_SECS {
                    bail!(
                        "--budget-seconds must be between 1 and {MAX_BUDGET_SECS}; \
                         an unbounded budget is refused"
                    );
                }
            }
            option => bail!("unknown controls option `{option}`"),
        }
        index += 1;
    }
    let root = root.context("controls requires explicit --root DIR")?;
    let catalog_path = catalog_path
        .unwrap_or_else(|| root.join("crates/intent-cli/src/tooling/control_catalog.json"));
    let catalog = Catalog::load(&catalog_path)?;
    let Some(id) = control else {
        let unsupported = catalog.unsupported(&root);
        println!(
            "controls: {} executable, {} unsupported of {}",
            catalog.len() - unsupported.len(),
            unsupported.len(),
            catalog.len()
        );
        for (name, reason) in unsupported {
            println!("  unsupported {name}: {reason}");
        }
        return Ok(());
    };
    let config = RunnerConfig {
        budget: Duration::from_secs(budget),
        ..RunnerConfig::default()
    };
    let report = run_control(&catalog, &id, &root, &config)?;
    for stage in [&report.baseline, &report.mutation, &report.restore] {
        println!(
            "  {:>8} {:?} exit={:?} tests={} {:.2}s: {}",
            stage.stage,
            stage.verdict,
            stage.exit_code,
            stage.tests_run,
            stage.elapsed.as_secs_f64(),
            stage.detail
        );
        if stage.verdict != Stage::Green && !stage.output_tail.is_empty() {
            println!("           output tail: {}", stage.output_tail.trim_end());
        }
    }
    println!("{}: {:?} — {}", report.name, report.verdict, report.detail);
    println!(
        "invocation {:.2}s of {:.2}s budget",
        report.elapsed.as_secs_f64(),
        report.budget.as_secs_f64()
    );
    if report.passed() {
        Ok(())
    } else {
        bail!("control `{}` {:?}", report.name, report.verdict)
    }
}
