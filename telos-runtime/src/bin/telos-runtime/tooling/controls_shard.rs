//! Disposable SHARD ROOT lifecycle for bounded control execution.
//!
//! ONE shard is a single private copy of the source tree, ONE private
//! `CARGO_TARGET_DIR`, and a PRIVATE task lock held for the shard's lifetime.
//! Both the single-recipe `run_control` and the catalogue-group runner allocate
//! through this module, so the two paths share ONE allocation and ONE private
//! lock semantic rather than drifting. The lock file lives inside the shard
//! next to its target (`<shard>/.intent-shard.lock`), so private shard targets
//! serialize only against themselves and never against the shared workspace
//! lane lock — two shards can run in parallel.
//!
//! Acquisition is DEADLINE-BOUNDED and non-blocking: `flock(LOCK_EX|LOCK_NB)` is
//! polled until the whole-invocation deadline, then a typed [`LockDeadline`]
//! refusal is returned instead of blocking past the deadline.
//!
//! The shard is a disposable copy under `RunnerConfig::scratch` (or the system
//! temp dir), never the production tree, and is removed on drop. This is the
//! only place a control run copies a tree or prepares a target.

use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::io::{
    advance_mtime_strictly_forward, allocate_disposable, artifact_digest, copy_tree, hash_tree,
    LOG_DIR_NAME,
};
use super::{
    apply_forward, budget_stage, finish_report, restore_and_verify, run_stage, snapshot_edits,
    terminal_report, Control, ControlReport, RestoreState, RunnerConfig, Stage, StageOutcome,
    Verdict, TARGET_DIR_NAME,
};

/// Name of the private lock file that serializes access to this shard's target.
pub(crate) const SHARD_LOCK_NAME: &str = ".intent-shard.lock";

/// GENERATED RESOURCES: files and directories the RUNNER itself produces inside
/// a shard, never recipe output. They are NAMED here so the pristine manifest
/// and the changed source/binary receipt exclude them explicitly instead of by
/// accident, and so a reader can see exactly what the witness does not cover:
///
/// * `TARGET_DIR_NAME` — the private `CARGO_TARGET_DIR` (compiled artifacts,
///   `.fingerprint`, `incremental` bookkeeping);
/// * `LOG_DIR_NAME` — the per-stage stdout/stderr logs;
/// * `SHARD_LOCK_NAME` — the private task lock.
pub(crate) const GENERATED_RESOURCES: &[&str] = &[TARGET_DIR_NAME, LOG_DIR_NAME, SHARD_LOCK_NAME];

/// The per-recipe MANIFEST + WARM-REBUILD receipt.
///
/// Every field is a WITNESS over the prepared arc, not a claim about the
/// recipe's semantics: `manifest_equal_after_restore` compares a SHA-256
/// manifest of the whole shard copy (GENERATED RESOURCES excluded) pinned
/// BEFORE the baseline stage against the same manifest after restore;
/// `baseline_manifest_equal` compares that same pre-baseline manifest against
/// the tree immediately after baseline, rejecting a baseline write; the
/// freshness fields
/// compare the private target's compiled-artifact digest across the mutation
/// stage, after every mutated file's mtime was advanced strictly forward, so a
/// cache hit is distinguishable from a recompile.
#[derive(Debug, Clone)]
pub(crate) struct WitnessReceipt {
    /// Files hashed into the pristine manifest (a SUPERSET of `edit_set`).
    pub pristine_files: usize,
    /// How many `edit_set` entries the manifest was required to cover.
    pub pristine_edit_set: usize,
    /// Every `edit_set` path was present in the pristine manifest.
    pub edit_set_subset: bool,
    /// The NAMED generated resources excluded from both sides. Read by the
    /// witness gate in the test target; the production binary only writes it.
    #[allow(dead_code)]
    pub exclusions: &'static [&'static str],
    /// The post-restore manifest equals the pristine PRE-BASELINE manifest.
    pub manifest_equal_after_restore: bool,
    /// The BASELINE stage left the copied tree byte-identical to the manifest
    /// pinned BEFORE baseline. `false` means a baseline write laundered the
    /// pristine epoch: the shard is poisoned and the mutation never ran.
    pub baseline_manifest_equal: bool,
    /// Relative paths that differ from the pristine manifest after restore:
    /// added, removed or byte-changed outside `edit_set`.
    pub changed_after_restore: Vec<String>,
    /// One `(path, strictly-forward?)` pair per mutated file.
    pub mtime_advanced: Vec<(String, bool)>,
    /// Digest of the compiled artifacts before the mutation stage.
    pub binary_digest_before: String,
    /// Digest of the compiled artifacts after the mutation stage.
    pub binary_digest_after: String,
    /// At least one compiled artifact existed before the mutation stage.
    pub artifacts_present: bool,
    /// Artifact files whose digest changed across the mutation stage.
    pub changed_binaries: Vec<String>,
    /// The mutation stage changed the compiled artifacts: a recompile.
    pub recompiled: bool,
    /// The route must produce an executable AND it did: the mutation is
    /// witnessed as a recompile, never a cache hit.
    pub freshness_witnessed: bool,
}

impl WitnessReceipt {
    fn empty() -> Self {
        Self {
            pristine_files: 0,
            pristine_edit_set: 0,
            edit_set_subset: false,
            exclusions: GENERATED_RESOURCES,
            manifest_equal_after_restore: false,
            baseline_manifest_equal: false,
            changed_after_restore: Vec::new(),
            mtime_advanced: Vec::new(),
            binary_digest_before: String::new(),
            binary_digest_after: String::new(),
            artifacts_present: false,
            changed_binaries: Vec::new(),
            recompiled: false,
            freshness_witnessed: false,
        }
    }
}

/// The paths excluded from the pristine manifest: the private target plus every
/// NAMED generated resource under the shard copy.
fn shard_exclusions(copy: &Path, target: &Path) -> Vec<PathBuf> {
    let mut excluded = vec![target.to_path_buf()];
    for name in GENERATED_RESOURCES {
        excluded.push(copy.join(name));
    }
    excluded
}

/// The relative manifest keys whose SHA-256 changed (added, removed or
/// byte-different), in sorted order.
fn changed_keys(
    before: &std::collections::BTreeMap<String, String>,
    after: &std::collections::BTreeMap<String, String>,
) -> Vec<String> {
    let mut changed: Vec<String> = before
        .keys()
        .chain(after.keys())
        .filter(|key| before.get(*key) != after.get(*key))
        .cloned()
        .collect();
    changed.sort();
    changed.dedup();
    changed
}

/// One disposable shard root: a private tree copy, its private target and the
/// private task lock guarding that target.
pub(crate) struct ShardRoot {
    root: PathBuf,
    target: PathBuf,
    // Held for the shard's lifetime; released on drop.
    _lock: TaskLock,
}

/// The stage at which a shard could not be prepared before the deadline.
/// `ShardRoot::create` collapses this to `None` for the group layer (which
/// carries its own incomplete reason); the single-control runner maps it to the
/// stage-specific budget diagnostic it reports.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Exhausted {
    BeforeScratch,
    Allocation,
    TreeCopy,
    BeforeTarget,
}

impl Exhausted {
    /// The stage-specific suffix of the whole-invocation budget diagnostic.
    pub(crate) fn detail(self) -> &'static str {
        match self {
            Exhausted::BeforeScratch => "before scratch setup",
            Exhausted::Allocation => "during throwaway allocation",
            Exhausted::TreeCopy => "during tree copy",
            Exhausted::BeforeTarget => "before preparing the private target directory",
        }
    }
}

/// The outcome of preparing a shard under a deadline.
pub(crate) enum ShardCreate {
    Ready(ShardRoot),
    Exhausted(Exhausted),
}

impl ShardRoot {
    /// Group-facing allocation: `Ok(None)` means the whole-group deadline was
    /// reached before the shard was ready, so the caller marks the group
    /// incomplete rather than running a recipe outside a bounded shard.
    pub(crate) fn create(
        source: &Path,
        config: &RunnerConfig,
        label: &str,
        deadline: Instant,
    ) -> Result<Option<Self>> {
        Ok(match Self::prepare(source, config, label, deadline)? {
            ShardCreate::Ready(shard) => Some(shard),
            ShardCreate::Exhausted(_) => None,
        })
    }

    /// Shared allocation for BOTH the single-control and group runners: reserve
    /// one disposable root under `config.scratch` (or the system temp dir), copy
    /// the source tree into it exactly ONCE, create the private
    /// `CARGO_TARGET_DIR` and take the private task lock — each step bounded by
    /// `deadline` and reported as [`ShardCreate`] rather than blocking.
    pub(crate) fn prepare(
        source: &Path,
        config: &RunnerConfig,
        label: &str,
        deadline: Instant,
    ) -> Result<ShardCreate> {
        let base = config.scratch.clone().unwrap_or_else(std::env::temp_dir);
        if Instant::now() >= deadline {
            return Ok(ShardCreate::Exhausted(Exhausted::BeforeScratch));
        }
        fs::create_dir_all(&base).with_context(|| format!("create {}", base.display()))?;
        let Some(root) = allocate_disposable(&base, label, deadline)? else {
            return Ok(ShardCreate::Exhausted(Exhausted::Allocation));
        };
        // From here on, every early return must remove what we allocated.
        let canonical = match root.canonicalize() {
            Ok(canonical) => canonical,
            Err(error) => {
                let _ = fs::remove_dir_all(&root);
                return Err(error)
                    .with_context(|| format!("resolve shard root {}", root.display()));
            }
        };
        // A shard nested in the source (or vice versa) would let a shard recipe
        // rewrite or delete the working tree.
        if canonical.starts_with(source) || source.starts_with(&canonical) {
            let _ = fs::remove_dir_all(&root);
            bail!(
                "refusing to run a control: shard destination `{}` is nested in the source `{}`",
                canonical.display(),
                source.display()
            );
        }
        if !copy_tree(source, &root, source, deadline)? {
            let _ = fs::remove_dir_all(&root);
            return Ok(ShardCreate::Exhausted(Exhausted::TreeCopy));
        }
        let target = root.join(TARGET_DIR_NAME);
        if Instant::now() >= deadline {
            let _ = fs::remove_dir_all(&root);
            return Ok(ShardCreate::Exhausted(Exhausted::BeforeTarget));
        }
        fs::create_dir_all(&target).with_context(|| format!("create {}", target.display()))?;
        let lock = TaskLock::acquire(&root.join(SHARD_LOCK_NAME), deadline)?;
        Ok(ShardCreate::Ready(Self {
            root,
            target,
            _lock: lock,
        }))
    }

    /// The shard tree every recipe runs inside.
    pub(crate) fn path(&self) -> &Path {
        &self.root
    }

    /// The private `CARGO_TARGET_DIR` reused by every recipe of the group.
    pub(crate) fn target(&self) -> &Path {
        &self.target
    }
}

impl Drop for ShardRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// The recipe body of `run_control`, decoupled from throwaway allocation so
/// the group layer runs serial recipes against ONE already-prepared shard root
/// and its private target.
///
/// `copy` is the disposable tree and `target` its private `CARGO_TARGET_DIR`;
/// the caller owns both, the remaining deadline and (for groups) the poison
/// barrier. A restore that does not reproduce the pre-mutation bytes EXACTLY
/// yields `poison = Some(reason)` with a non-green verdict: the group layer
/// MUST halt rather than run a later recipe on a dirty shard.
///
/// This is the thin consumer of [`run_control_witnessed`] for callers that do
/// not need the manifest / warm-rebuild receipt.
pub(crate) fn run_control_prepared(
    control: &Control,
    copy: &Path,
    target: &Path,
    config: &RunnerConfig,
    invocation_start: Instant,
    deadline: Instant,
) -> Result<ControlReport> {
    let (report, _witness) =
        run_control_witnessed(control, copy, target, config, invocation_start, deadline)?;
    Ok(report)
}

/// [`run_control_prepared`] plus the PRISTINE FILE MANIFEST and WARM-REBUILD
/// witness.
///
/// IMMEDIATELY on entry — BEFORE the baseline stage — this pins a SHA-256
/// manifest of every copied shard file (GENERATED RESOURCES excluded), then
/// re-hashes immediately after baseline and HALTS with a
/// `BASELINE MANIFEST DRIFT` poison if baseline changed anything. Otherwise it
/// pins the digest of the private target's compiled artifacts, advances every
/// mutated file's mtime strictly forward, then requires, after restore:
/// (a) the tree is byte-for-byte equal to the PRE-BASELINE manifest — any
/// added, removed or changed file outside `edit_set` is a rogue write or a
/// dirty sibling and POISONS the shard; and (b) the artifact digest moved, so
/// the mutation stage is witnessed as a RECOMPILE rather than a cache hit.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_control_witnessed(
    control: &Control,
    copy: &Path,
    target: &Path,
    config: &RunnerConfig,
    invocation_start: Instant,
    deadline: Instant,
) -> Result<(ControlReport, WitnessReceipt)> {
    let mut witness = WitnessReceipt::empty();
    // Pin the ABSOLUTE pristine manifest BEFORE the baseline stage. Capturing
    // it only after baseline would let a baseline write launder the pristine
    // epoch, and the post-restore equality would then be blind to it.
    let excluded = shard_exclusions(copy, target);
    let Some(manifest_pristine) = hash_tree(copy, &excluded, deadline)? else {
        return Ok((
            terminal_report(
                control,
                Verdict::Inconclusive,
                Stage::Inconclusive,
                "whole-invocation budget exhausted during the pristine manifest".to_owned(),
                config.budget,
                invocation_start.elapsed(),
            ),
            witness,
        ));
    };
    witness.pristine_files = manifest_pristine.len();
    witness.edit_set_subset = control
        .edit_set()
        .iter()
        .all(|edit| manifest_pristine.contains_key(&edit.path.replace('\\', "/")));

    let Some(snapshots) = snapshot_edits(control, copy, deadline)? else {
        return Ok((
            terminal_report(
                control,
                Verdict::Inconclusive,
                Stage::Inconclusive,
                "whole-invocation budget exhausted during snapshot".to_owned(),
                config.budget,
                invocation_start.elapsed(),
            ),
            witness,
        ));
    };
    witness.pristine_edit_set = control.edit_set().len();

    let baseline = run_stage(
        control,
        copy,
        target,
        config,
        invocation_start,
        deadline,
        "baseline",
        false,
    )?;
    if baseline.verdict != Stage::Green {
        let (verdict, reason) = match baseline.verdict {
            Stage::Green => unreachable!(),
            Stage::Refused => (
                Verdict::Refused,
                "zero-test invocation refused in baseline".to_owned(),
            ),
            Stage::Inconclusive => (
                Verdict::Inconclusive,
                "budget exceeded in baseline".to_owned(),
            ),
            Stage::Red => (Verdict::Fail, "baseline was not green".to_owned()),
        };
        let elapsed = invocation_start.elapsed();
        let detail = format!(
            "{reason} (invocation {:.2}s of {:.2}s budget)",
            elapsed.as_secs_f64(),
            config.budget.as_secs_f64()
        );
        let stage_verdict = baseline.verdict.clone();
        let skipped_stage = |name: &str| StageOutcome {
            stage: name.to_owned(),
            verdict: stage_verdict.clone(),
            exit_code: None,
            elapsed: Duration::ZERO,
            tests_run: 0,
            detail: detail.clone(),
            output_tail: String::new(),
        };
        return Ok((
            ControlReport {
                name: control.name.clone(),
                baseline,
                mutation: skipped_stage("mutation"),
                restore: skipped_stage("restore"),
                verdict,
                detail,
                poison: None,
                elapsed,
                budget: config.budget,
            },
            witness,
        ));
    }

    // Re-hash IMMEDIATELY after the baseline stage and reject ANY change from
    // the pre-baseline manifest: a sibling write during baseline is a dirty
    // shard and MUST halt BEFORE the mutation stage. This is the barrier the
    // post-restore comparison alone cannot provide, because a baseline write
    // would otherwise be present on BOTH sides of that comparison.
    let Some(manifest_after_baseline) = hash_tree(copy, &excluded, deadline)? else {
        return Ok((
            terminal_report(
                control,
                Verdict::Inconclusive,
                Stage::Inconclusive,
                "whole-invocation budget exhausted during the post-baseline manifest".to_owned(),
                config.budget,
                invocation_start.elapsed(),
            ),
            witness,
        ));
    };
    let baseline_changed = changed_keys(&manifest_pristine, &manifest_after_baseline);
    witness.baseline_manifest_equal = baseline_changed.is_empty();
    if !witness.baseline_manifest_equal {
        let poison_reason = format!(
            "BASELINE MANIFEST DRIFT: {} changed during baseline; the shard is dirty",
            baseline_changed.join(", ")
        );
        let skipped = |stage: &str| StageOutcome {
            stage: stage.to_owned(),
            verdict: Stage::Red,
            exit_code: None,
            elapsed: Duration::ZERO,
            tests_run: 0,
            detail: format!("POISON BARRIER: {poison_reason}"),
            output_tail: String::new(),
        };
        let mutation = skipped("mutation");
        let restore = skipped("restore");
        return Ok((
            finish_report(
                control,
                baseline,
                mutation,
                restore,
                Some(poison_reason),
                invocation_start,
                config.budget,
            ),
            witness,
        ));
    }

    // Target/binary digest BEFORE the mutation stage. The mutation stage's own
    // writes are what the freshness comparison witnesses.
    let Some(target_before) = artifact_digest(target, deadline)? else {
        return Ok((
            terminal_report(
                control,
                Verdict::Inconclusive,
                Stage::Inconclusive,
                "whole-invocation budget exhausted during the target digest".to_owned(),
                config.budget,
                invocation_start.elapsed(),
            ),
            witness,
        ));
    };
    witness.artifacts_present = !target_before.files.is_empty();
    witness.binary_digest_before = target_before.digest.clone();

    match apply_forward(control, copy, deadline) {
        Ok(true) => {}
        Ok(false) => {
            let note = "whole-invocation budget exhausted during mutation apply";
            let mutation = budget_stage("mutation", note, config.budget, invocation_start);
            let restore = budget_stage("restore", note, config.budget, invocation_start);
            return Ok((
                finish_report(
                    control,
                    baseline,
                    mutation,
                    restore,
                    None,
                    invocation_start,
                    config.budget,
                ),
                witness,
            ));
        }
        Err(error) => {
            let paths: Vec<&str> = control.edit_set().iter().map(|e| e.path).collect();
            let path_desc = if paths.is_empty() {
                control.path.as_deref().unwrap_or("unknown").to_owned()
            } else {
                paths.join(", ")
            };
            let poison_reason = format!("mutation apply failed on [{path_desc}]: {error:#}");
            let mutation = StageOutcome {
                stage: "mutation".to_owned(),
                verdict: Stage::Red,
                exit_code: None,
                elapsed: Duration::ZERO,
                tests_run: 0,
                detail: format!("POISON BARRIER: {poison_reason}"),
                output_tail: String::new(),
            };
            let restore = StageOutcome {
                stage: "restore".to_owned(),
                verdict: Stage::Red,
                exit_code: None,
                elapsed: Duration::ZERO,
                tests_run: 0,
                detail: format!("POISON BARRIER: {poison_reason}"),
                output_tail: String::new(),
            };
            return Ok((
                finish_report(
                    control,
                    baseline,
                    mutation,
                    restore,
                    Some(poison_reason),
                    invocation_start,
                    config.budget,
                ),
                witness,
            ));
        }
    }

    // WARM REBUILD: advance every mutated file's mtime strictly forward BEFORE
    // the mutation stage, so mtime-based staleness detection cannot skip the
    // rebuild, and record whether each advance held.
    for edit in control.edit_set() {
        let path = copy.join(edit.path);
        let advanced = advance_mtime_strictly_forward(&path, 1)
            .with_context(|| format!("advance mtime on `{}`", path.display()))?;
        witness
            .mtime_advanced
            .push((edit.path.to_owned(), advanced));
    }

    let mutation = match run_stage(
        control,
        copy,
        target,
        config,
        invocation_start,
        deadline,
        "mutation",
        true,
    ) {
        Ok(stage) => stage,
        Err(error) => {
            let paths: Vec<&str> = control.edit_set().iter().map(|e| e.path).collect();
            let path_desc = if paths.is_empty() {
                control.path.as_deref().unwrap_or("unknown").to_owned()
            } else {
                paths.join(", ")
            };
            let poison_reason =
                format!("mutation stage execution failed on [{path_desc}]: {error:#}");
            let mutation = StageOutcome {
                stage: "mutation".to_owned(),
                verdict: Stage::Red,
                exit_code: None,
                elapsed: Duration::ZERO,
                tests_run: 0,
                detail: format!("POISON BARRIER: {poison_reason}"),
                output_tail: String::new(),
            };
            let restore = StageOutcome {
                stage: "restore".to_owned(),
                verdict: Stage::Red,
                exit_code: None,
                elapsed: Duration::ZERO,
                tests_run: 0,
                detail: format!("POISON BARRIER: {poison_reason}"),
                output_tail: String::new(),
            };
            return Ok((
                finish_report(
                    control,
                    baseline,
                    mutation,
                    restore,
                    Some(poison_reason),
                    invocation_start,
                    config.budget,
                ),
                witness,
            ));
        }
    };

    // Target/binary digest AFTER the mutation stage: a changed digest is the
    // recompile witness; an unchanged non-empty target is a cache hit.
    let Some(target_after) = artifact_digest(target, deadline)? else {
        let note = "whole-invocation budget exhausted during the target digest";
        let restore = budget_stage("restore", note, config.budget, invocation_start);
        return Ok((
            finish_report(
                control,
                baseline,
                mutation,
                restore,
                None,
                invocation_start,
                config.budget,
            ),
            witness,
        ));
    };
    witness.binary_digest_after = target_after.digest.clone();
    witness.changed_binaries = changed_keys(&target_before.files, &target_after.files);
    witness.recompiled = witness.artifacts_present && target_before.digest != target_after.digest;
    let expects_executable =
        control.program() == "cargo" && control.accept.get(1).map(String::as_str) == Some("test");
    // A cache hit can only be witnessed when the baseline produced at least one
    // compiled artifact to hit; a route that compiled nothing has no cache and
    // is not failed for lacking a recompile (a non-cargo static check, or a
    // fixture whose acceptance command builds nothing).
    witness.freshness_witnessed =
        !expects_executable || !witness.artifacts_present || witness.recompiled;
    let freshness_poison = if !witness.freshness_witnessed {
        Some(format!(
            "FRESHNESS WITNESS: the private target's {} compiled artifact(s) did not change \
             across the mutation stage (digest {}); the mutation ran a cache hit, not a recompile",
            target_before.files.len(),
            &witness.binary_digest_before[..12],
        ))
    } else {
        None
    };

    let restore_state = match restore_and_verify(&snapshots, deadline) {
        Ok(state) => state,
        Err(error) => {
            let paths: Vec<&str> = control.edit_set().iter().map(|e| e.path).collect();
            let path_desc = if paths.is_empty() {
                control.path.as_deref().unwrap_or("unknown").to_owned()
            } else {
                paths.join(", ")
            };
            RestoreState::Poisoned(format!("restoring [{path_desc}] failed: {error:#}"))
        }
    };

    match restore_state {
        RestoreState::Deadline => {
            let note = "whole-invocation budget exhausted during restore";
            let restore = budget_stage("restore", note, config.budget, invocation_start);
            Ok((
                finish_report(
                    control,
                    baseline,
                    mutation,
                    restore,
                    None,
                    invocation_start,
                    config.budget,
                ),
                witness,
            ))
        }
        RestoreState::Poisoned(reason) => {
            let restore = StageOutcome {
                stage: "restore".to_owned(),
                verdict: Stage::Red,
                exit_code: None,
                elapsed: Duration::ZERO,
                tests_run: 0,
                detail: format!(
                    "POISON BARRIER: {reason} (invocation {:.2}s of {:.2}s budget)",
                    invocation_start.elapsed().as_secs_f64(),
                    config.budget.as_secs_f64()
                ),
                output_tail: String::new(),
            };
            Ok((
                finish_report(
                    control,
                    baseline,
                    mutation,
                    restore,
                    Some(reason),
                    invocation_start,
                    config.budget,
                ),
                witness,
            ))
        }
        RestoreState::Restored => {
            // PRISTINE MANIFEST equality AFTER restore: any added, removed or
            // byte-changed file outside `edit_set` — a rogue write or a dirty
            // sibling — fails the manifest and POISONS the shard.
            let Some(manifest_after) = hash_tree(copy, &excluded, deadline)? else {
                let note = "whole-invocation budget exhausted during the pristine manifest recheck";
                let restore = budget_stage("restore", note, config.budget, invocation_start);
                return Ok((
                    finish_report(
                        control,
                        baseline,
                        mutation,
                        restore,
                        None,
                        invocation_start,
                        config.budget,
                    ),
                    witness,
                ));
            };
            let changed = changed_keys(&manifest_pristine, &manifest_after);
            witness.manifest_equal_after_restore = changed.is_empty();
            witness.changed_after_restore = changed.clone();

            let mut poison_reasons: Vec<String> = Vec::new();
            if let Some(reason) = freshness_poison {
                poison_reasons.push(reason);
            }
            if !changed.is_empty() {
                poison_reasons.push(format!(
                    "PRISTINE MANIFEST DRIFT: {} file(s) outside edit_set changed after restore \
                     ({}); the shard is dirty",
                    changed.len(),
                    changed.join(", ")
                ));
            }
            if !poison_reasons.is_empty() {
                let poison = poison_reasons.join("; ");
                let restore = StageOutcome {
                    stage: "restore".to_owned(),
                    verdict: Stage::Red,
                    exit_code: None,
                    elapsed: Duration::ZERO,
                    tests_run: 0,
                    detail: format!(
                        "POISON BARRIER: {poison} (invocation {:.2}s of {:.2}s budget)",
                        invocation_start.elapsed().as_secs_f64(),
                        config.budget.as_secs_f64()
                    ),
                    output_tail: String::new(),
                };
                return Ok((
                    finish_report(
                        control,
                        baseline,
                        mutation,
                        restore,
                        Some(poison),
                        invocation_start,
                        config.budget,
                    ),
                    witness,
                ));
            }

            let restore = match run_stage(
                control,
                copy,
                target,
                config,
                invocation_start,
                deadline,
                "restore",
                false,
            ) {
                Ok(stage) => stage,
                Err(error) => {
                    let paths: Vec<&str> = control.edit_set().iter().map(|e| e.path).collect();
                    let path_desc = if paths.is_empty() {
                        control.path.as_deref().unwrap_or("unknown").to_owned()
                    } else {
                        paths.join(", ")
                    };
                    let poison_reason =
                        format!("restore stage execution failed on [{path_desc}]: {error:#}");
                    let restore = StageOutcome {
                        stage: "restore".to_owned(),
                        verdict: Stage::Red,
                        exit_code: None,
                        elapsed: Duration::ZERO,
                        tests_run: 0,
                        detail: format!("POISON BARRIER: {poison_reason}"),
                        output_tail: String::new(),
                    };
                    return Ok((
                        finish_report(
                            control,
                            baseline,
                            mutation,
                            restore,
                            Some(poison_reason),
                            invocation_start,
                            config.budget,
                        ),
                        witness,
                    ));
                }
            };
            Ok((
                finish_report(
                    control,
                    baseline,
                    mutation,
                    restore,
                    None,
                    invocation_start,
                    config.budget,
                ),
                witness,
            ))
        }
    }
}

/// Typed refusal for the private shard lock: acquisition could not complete
/// before the whole-invocation deadline. Emitted instead of blocking past the
/// deadline, so an exhausted lock is a NAMED refusal and never a hang.
#[derive(Debug)]
pub(crate) struct LockDeadline {
    /// The lock file that stayed held by another process.
    pub path: PathBuf,
    /// How long acquisition was attempted before refusing.
    pub waited: Duration,
}

/// Marker carried by every [`LockDeadline`] message, so a consumer (and its
/// gate) can attribute the refusal to the deadline lock and nothing else.
pub(crate) const LOCK_DEADLINE_DIAGNOSTIC: &str = "private shard lock deadline refusal";

impl std::fmt::Display for LockDeadline {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{LOCK_DEADLINE_DIAGNOSTIC}: `{}` was still held after {:.2}s",
            self.path.display(),
            self.waited.as_secs_f64()
        )
    }
}

impl std::error::Error for LockDeadline {}

/// An advisory `flock` held for the shard's lifetime. The lock file lives
/// inside the shard next to its target, so it serializes only this shard:
/// private shard targets get private task locks, never the workspace lane lock.
///
/// Acquisition is `LOCK_EX|LOCK_NB` polled against `deadline`; a lock held
/// elsewhere becomes a typed [`LockDeadline`] refusal at the deadline rather
/// than a blocking `LOCK_EX` that could hang past it.
pub(crate) struct TaskLock {
    file: fs::File,
}

impl TaskLock {
    pub(crate) fn acquire(path: &Path, deadline: Instant) -> Result<Self> {
        let file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(path)
            .with_context(|| format!("open shard lock {}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            let fd = file.as_raw_fd();
            let started = Instant::now();
            loop {
                if Instant::now() >= deadline {
                    return Err(anyhow::Error::new(LockDeadline {
                        path: path.to_path_buf(),
                        waited: started.elapsed(),
                    }));
                }
                // Non-blocking: a lock held elsewhere returns EWOULDBLOCK and is
                // retried until the deadline, never waited on indefinitely.
                let rc = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) };
                if rc == 0 {
                    return Ok(Self { file });
                }
                let error = std::io::Error::last_os_error();
                let would_block = matches!(
                    error.raw_os_error(),
                    Some(code) if code == libc::EWOULDBLOCK || code == libc::EAGAIN
                );
                if !would_block {
                    return Err(error).with_context(|| format!("flock {}", path.display()));
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if !remaining.is_zero() {
                    std::thread::sleep(remaining.min(Duration::from_millis(10)));
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = deadline;
            Ok(Self { file })
        }
    }
}

impl Drop for TaskLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            unsafe {
                libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
            }
        }
    }
}
