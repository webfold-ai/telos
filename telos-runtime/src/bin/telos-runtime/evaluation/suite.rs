//! Frozen suite identity, schema validation, and fixed trial schedules.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const SUITE_SCHEMA: &str = "intent.suite/1";
const SPLITS: &[&str] = &["evolve", "held_out", "smoke", "ood"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskSpec {
    pub id: String,
    pub prompt: String,
    pub stratum: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduledTrial {
    pub task: TaskSpec,
    pub trial: usize,
}

#[derive(Clone, Debug)]
pub struct Suite {
    pub root: PathBuf,
    pub name: String,
    pub version: String,
    pub tasks: BTreeMap<String, TaskSpec>,
    pub splits: BTreeMap<String, Vec<String>>,
    pub strata: BTreeMap<String, Vec<String>>,
}

impl Suite {
    /// Expand a frozen split into the deterministic task-major trial schedule.
    pub fn schedule(&self, split: Option<&str>, k: usize) -> anyhow::Result<Vec<ScheduledTrial>> {
        if k == 0 {
            bail!("k must be positive");
        }
        let task_ids: Vec<String> = match split {
            Some(name) => self
                .splits
                .get(name)
                .with_context(|| format!("unknown suite split {name:?}"))?
                .clone(),
            None => self.tasks.keys().cloned().collect(),
        };
        let mut schedule = Vec::with_capacity(task_ids.len().saturating_mul(k));
        for id in task_ids {
            let task = self
                .tasks
                .get(&id)
                .context("validated suite task disappeared")?;
            for trial in 0..k {
                schedule.push(ScheduledTrial {
                    task: task.clone(),
                    trial,
                });
            }
        }
        Ok(schedule)
    }
}

/// Load and fully validate a frozen suite, including task hashes and exact
/// split/stratum membership. This is the runtime entry point for the runner.
pub fn load_suite(root: impl AsRef<Path>) -> anyhow::Result<Suite> {
    let root = fs::canonicalize(root.as_ref())
        .with_context(|| format!("canonicalize suite {}", root.as_ref().display()))?;
    let registry_path = root.join("suite.json");
    let registry: Value = serde_json::from_slice(
        &fs::read(&registry_path).with_context(|| format!("read {}", registry_path.display()))?,
    )
    .with_context(|| format!("parse {}", registry_path.display()))?;
    validate_registry(&root, &registry, true)
}

fn validate_registry(root: &Path, registry: &Value, check_hashes: bool) -> anyhow::Result<Suite> {
    let tasks_dir = root.join("tasks");
    if !tasks_dir.is_dir() {
        bail!("{}: missing tasks directory", root.display());
    }
    let name = required_string(registry, "name", "suite.json")?;
    if name
        != root
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
    {
        bail!(
            "suite.json name {name:?} does not match directory {:?}",
            root.file_name()
        );
    }
    if required_string(registry, "schema", "suite.json")? != SUITE_SCHEMA {
        bail!("suite.json has unsupported schema");
    }
    let version = required_string(registry, "version", "suite.json")?;
    let frozen_tasks = registry
        .get("tasks")
        .and_then(Value::as_object)
        .context("suite.json.tasks must be an object")?;
    let mut tasks = BTreeMap::new();
    let mut folded = BTreeSet::new();
    for entry in
        fs::read_dir(&tasks_dir).with_context(|| format!("read {}", tasks_dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        let ty = fs::symlink_metadata(&path)?.file_type();
        if ty.is_symlink() {
            bail!(
                "{}: symlinks are not allowed in suite tasks",
                path.display()
            );
        }
        if !ty.is_dir() {
            continue;
        }
        let id = path
            .file_name()
            .and_then(|s| s.to_str())
            .context("non-UTF8 task directory name")?
            .to_owned();
        if !folded.insert(id.to_ascii_lowercase()) {
            bail!("colliding task id {id:?} (case-insensitive collision)");
        }
        let meta_path = path.join("task.json");
        let meta: Value = serde_json::from_slice(
            &fs::read(&meta_path)
                .with_context(|| format!("{}: missing or unreadable task.json", path.display()))?,
        )
        .with_context(|| format!("parse {}", meta_path.display()))?;
        if required_string(&meta, "id", &meta_path.display().to_string())? != id {
            bail!("{}: task id does not match directory", meta_path.display());
        }
        let prompt = required_string(&meta, "prompt", &meta_path.display().to_string())?;
        let stratum = required_string(&meta, "stratum", &meta_path.display().to_string())?;
        for (rel, desc) in [
            ("verify.sh", "verify.sh"),
            ("seed", "seed/"),
            ("hidden/check.py", "hidden/check.py"),
        ] {
            let p = path.join(rel);
            let md = fs::symlink_metadata(&p)
                .with_context(|| format!("{}: missing {desc}", path.display()))?;
            if md.file_type().is_symlink() {
                bail!("{}: symlink is not allowed", p.display());
            }
            if (rel == "seed" && !md.is_dir()) || (rel != "seed" && !md.is_file()) {
                bail!("{}: expected {desc}", path.display());
            }
        }
        let hash = hash_task(&path)?;
        let frozen = frozen_tasks
            .get(&id)
            .with_context(|| format!("{}: task is not frozen", path.display()))?;
        if required_string(frozen, "stratum", "suite.json task")? != stratum {
            bail!(
                "{}: frozen stratum does not match task.json",
                path.display()
            );
        }
        let frozen_hash = required_string(frozen, "sha256", "suite.json task")?;
        if check_hashes && frozen_hash != hash {
            bail!(
                "{}: content hash drifted ({} -> {})",
                path.display(),
                &frozen_hash[..frozen_hash.len().min(12)],
                &hash[..12]
            );
        }
        tasks.insert(
            id.clone(),
            TaskSpec {
                id,
                prompt,
                stratum,
                sha256: hash,
            },
        );
    }
    if tasks.is_empty() {
        bail!(
            "{}: suite must contain at least one task",
            tasks_dir.display()
        );
    }
    if tasks.len() != frozen_tasks.len() {
        let disk: BTreeSet<_> = tasks.keys().collect();
        let frozen: BTreeSet<_> = frozen_tasks.keys().collect();
        bail!(
            "suite task membership differs: on-disk-only={:?}, frozen-only={:?}",
            disk.difference(&frozen).collect::<Vec<_>>(),
            frozen.difference(&disk).collect::<Vec<_>>()
        );
    }

    let splits = parse_membership(registry.get("splits"), "splits")?;
    let mut seen = BTreeSet::new();
    for (split, members) in &splits {
        if !SPLITS.contains(&split.as_str()) {
            bail!("unknown split {split:?}");
        }
        for member in members {
            if !tasks.contains_key(member) {
                bail!("split {split:?} names unknown task {member:?}");
            }
            if !seen.insert(member.clone()) {
                bail!("task {member:?} occurs in more than one split");
            }
        }
    }
    if seen.len() != tasks.len() {
        bail!(
            "every frozen task must belong to exactly one split; missing={:?}",
            tasks
                .keys()
                .filter(|id| !seen.contains(*id))
                .collect::<Vec<_>>()
        );
    }
    let mut strata = parse_membership(registry.get("strata"), "strata")?;
    for members in strata.values_mut() {
        members.sort();
    }
    let mut expected: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for task in tasks.values() {
        expected
            .entry(task.stratum.clone())
            .or_default()
            .push(task.id.clone());
    }
    for ids in expected.values_mut() {
        ids.sort();
    }
    if strata != expected {
        bail!("suite strata mapping does not match task.json assignments");
    }
    Ok(Suite {
        root: root.to_path_buf(),
        name,
        version,
        tasks,
        splits,
        strata,
    })
}

fn parse_membership(
    value: Option<&Value>,
    label: &str,
) -> anyhow::Result<BTreeMap<String, Vec<String>>> {
    let object = value
        .and_then(Value::as_object)
        .with_context(|| format!("suite.json.{label} must be an object"))?;
    let mut result = BTreeMap::new();
    for (key, members) in object {
        let array = members
            .as_array()
            .with_context(|| format!("suite.json.{label}.{key} must be an array"))?;
        let mut ids = Vec::with_capacity(array.len());
        let mut unique = BTreeSet::new();
        for value in array {
            let id = value
                .as_str()
                .with_context(|| format!("suite.json.{label}.{key} entries must be strings"))?
                .to_owned();
            if !unique.insert(id.clone()) {
                bail!("duplicate {label} member {id:?} in {key:?}");
            }
            ids.push(id);
        }
        result.insert(key.clone(), ids);
    }
    Ok(result)
}

fn required_string(value: &Value, key: &str, at: &str) -> anyhow::Result<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .with_context(|| format!("{at}: missing or invalid {key:?}"))
}

/// Stable digest of the frozen suite membership for run receipt binding.
pub fn suite_sha256(suite: &Suite) -> String {
    let mut canonical = Vec::new();
    for (id, task) in &suite.tasks {
        canonical.extend_from_slice(id.as_bytes());
        canonical.push(0);
        canonical.extend_from_slice(task.sha256.as_bytes());
        canonical.push(0);
    }
    telos_core::store::sha256_hex(&canonical)
}

/// Stable digest of the task-major schedule, preserving declared split order.
pub fn schedule_sha256(suite: &Suite, split: Option<&str>, k: usize) -> anyhow::Result<String> {
    let mut canonical = Vec::new();
    for item in suite.schedule(split, k)? {
        canonical.extend_from_slice(item.task.id.as_bytes());
        canonical.push(0);
        canonical.extend_from_slice(item.trial.to_string().as_bytes());
        canonical.push(0);
    }
    Ok(telos_core::store::sha256_hex(&canonical))
}

/// The ONE canonical tree digest: globally sorted POSIX relative path, NUL, bytes, NUL.
///
/// The frozen-suite membership check AND the runner's retained-patch identity MUST both use
/// this function. Two traversals of the same tree (a per-directory DFS versus a global sort of
/// full relative paths) produce different digests, which would let an archive reader disagree
/// with the writer that produced the hash.
pub fn hash_tree(root: &Path) -> anyhow::Result<String> {
    let mut files = Vec::new();
    collect_files(root, root, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut bytes = Vec::new();
    for (relative, path) in files {
        bytes.extend_from_slice(relative.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(
            &fs::read(&path).with_context(|| format!("read {}", path.display()))?,
        );
        bytes.push(0);
    }
    Ok(telos_core::store::sha256_hex(&bytes))
}

/// Python-compatible task digest for frozen suite membership; delegates to [`hash_tree`].
pub fn hash_task(task_dir: &Path) -> anyhow::Result<String> {
    hash_tree(task_dir)
}

fn collect_files(
    root: &Path,
    dir: &Path,
    files: &mut Vec<(String, PathBuf)>,
) -> anyhow::Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let ty = fs::symlink_metadata(&path)?.file_type();
        if ty.is_symlink() {
            bail!(
                "{}: symlinks are not allowed in task content",
                path.display()
            );
        }
        if ty.is_dir() {
            collect_files(root, &path, files)?;
        } else if ty.is_file() {
            let rel = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            if rel.starts_with('/') || rel.split('/').any(|part| part == "..") {
                bail!("task file path escapes task root");
            }
            files.push((rel, path));
        } else {
            bail!("{}: unsupported special file in task", path.display());
        }
    }
    Ok(())
}

/// `telos-runtime suite` CLI: check by default; `--write` is the only mutating mode.
pub fn run(args: &[String]) -> anyhow::Result<()> {
    let mut suite_path = PathBuf::from("domains/evolve");
    let mut write = false;
    let mut solvable = false;
    let mut split = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--suite" | "--split" => {
                let flag = args[i].as_str();
                let value = args
                    .get(i + 1)
                    .with_context(|| format!("{flag} requires a value"))?
                    .clone();
                if flag == "--suite" {
                    suite_path = value.into();
                } else {
                    split = Some(value);
                }
                i += 2;
            }
            "--write" => {
                write = true;
                i += 1;
            }
            "--check" => {
                i += 1;
            }
            "--solvable" => {
                solvable = true;
                i += 1;
            }
            other => bail!("unknown suite option {other:?}"),
        }
    }
    let root = fs::canonicalize(&suite_path)
        .with_context(|| format!("canonicalize {}", suite_path.display()))?;
    if write {
        let registry_path = root.join("suite.json");
        let old: Value = if registry_path.exists() {
            serde_json::from_slice(&fs::read(&registry_path)?)?
        } else {
            json!({})
        };
        let mut tasks = BTreeMap::new();
        let mut strata: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let tasks_dir = root.join("tasks");
        let mut dirs: Vec<PathBuf> = fs::read_dir(&tasks_dir)?
            .map(|e| e.map(|e| e.path()))
            .collect::<Result<_, _>>()?;
        for dir in &dirs {
            if fs::symlink_metadata(dir)?.file_type().is_symlink() {
                bail!("{}: symlink task directory is not allowed", dir.display());
            }
        }
        dirs.retain(|p| p.is_dir());
        dirs.sort();
        for dir in dirs {
            let id = dir
                .file_name()
                .and_then(|s| s.to_str())
                .context("non-UTF8 task id")?
                .to_owned();
            let meta: Value = serde_json::from_slice(&fs::read(dir.join("task.json"))?)?;
            if required_string(&meta, "id", "task.json")? != id {
                bail!("{}: task id mismatch", dir.display());
            }
            let stratum = required_string(&meta, "stratum", "task.json")?;
            let prompt = required_string(&meta, "prompt", "task.json")?;
            tasks.insert(
                id.clone(),
                json!({"stratum": stratum, "sha256": hash_task(&dir)?}),
            );
            strata.entry(stratum).or_default().push(id);
            let _ = prompt;
        }
        let splits = old
            .get("splits")
            .filter(|v| v.is_object())
            .cloned()
            .unwrap_or_else(|| json!({"evolve": tasks.keys().collect::<Vec<_>>()}));
        let registry = json!({"schema": SUITE_SCHEMA, "name": root.file_name().and_then(|s| s.to_str()).unwrap_or_default(), "version": old.get("version").and_then(Value::as_str).unwrap_or("0.1"), "frozen": "membership is the sha256 of each task directory (sorted relative path + bytes)", "strata": strata, "splits": splits, "tasks": tasks});
        validate_registry(&root, &registry, false)?;
        fs::write(
            &registry_path,
            format!("{}\n", serde_json::to_string_pretty(&registry)?),
        )
        .with_context(|| format!("write {}", registry_path.display()))?;
    }
    let suite = load_suite(&root)?;
    if let Some(split) = split.as_deref() {
        let _ = suite.schedule(Some(split), 1)?;
    }
    if solvable {
        bail!("--solvable requires the Rust oracle integration; no Python grader coordinator is available in this slice");
    }
    println!("suite: {} frozen and well-formed", suite.root.display());
    Ok(())
}

// ══════════════════════════════════════════════════════════════════════
// The `eval.json` contract (`docs/RECEIPTS.md`; `docs/TRUST.md` #15)
// ══════════════════════════════════════════════════════════════════════
//
// Trust boundary #15: the eval artifact is read by an external harness, and a
// consumer that renders a missing field as zero misreads the run. Two rules
// follow, and both are enforced here rather than left to the writer's care:
// every contract field is PRESENT in an artifact this crate writes, and a
// field whose evidence does not exist carries a NAMED refusal — never a
// default of zero, never a silently omitted key.

/// The contract field paths of `eval.json`, dotted through the nested
/// `endpoints` object (`docs/RECEIPTS.md`; `docs/waves/w06-evaluation-runner.md`
/// "Acceptance"). A path, not a key: `endpoints.correctness_rate` is one
/// required field nested two levels down, and a reader that only checked the
/// top level would pass an artifact that dropped it.
pub const CONTRACT_FIELDS: &[&str] = &[
    "m_candidates",
    "delta_family",
    "fired",
    "unexercised",
    "endpoints.correctness_rate",
    "endpoints.ceiling_hits",
    "endpoints.p90_wall_us",
    "endpoints.tool_calls_median",
    "censored",
    "served_model",
    "usage_semantics",
    "paired_seeds",
];

/// A contract field this run could not measure: which field, and why.
///
/// The reason is prose on purpose. A refusal a machine can re-derive is a
/// measurement; a refusal that says only "absent" is indistinguishable from a
/// zero to the reader it exists to protect.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldRefusal {
    /// The refused field, in `CONTRACT_FIELDS` dotted-path spelling.
    pub field: String,
    /// Why no evidence exists. Names the absent input, never a substitute value.
    pub reason: String,
}

/// One contract field's emitted value: a measurement, or a typed refusal.
///
/// `untagged`, so a measured field serializes as its bare value (`0.9`, `2`)
/// and a refused one as `{"field":…,"reason":…}`. A reader that demands a
/// number where none was measured therefore fails to parse rather than
/// substituting one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ContractValue {
    Measured(Value),
    Refused(FieldRefusal),
}

impl ContractValue {
    /// A measured value, from evidence named by the caller.
    pub fn measured(value: Value) -> Self {
        ContractValue::Measured(value)
    }

    /// A named refusal: the field is present, and it carries no number.
    pub fn refused(field: &str, reason: impl Into<String>) -> Self {
        ContractValue::Refused(FieldRefusal {
            field: field.to_owned(),
            reason: reason.into(),
        })
    }

    pub fn is_refusal(&self) -> bool {
        matches!(self, ContractValue::Refused(_))
    }
}

/// Resolve one dotted contract path inside an eval artifact.
///
/// Refuses, naming the field, when any step of the path is absent or is not an
/// object. A refusal here is the trust-boundary #15 refusal: the reader stops
/// instead of reading a missing measurement as a zero.
pub fn contract_field<'a>(eval: &'a Value, path: &str) -> anyhow::Result<&'a Value> {
    let mut cursor = eval;
    for segment in path.split('.') {
        cursor = cursor.get(segment).with_context(|| {
            format!(
                "eval.json contract field `{path}` is absent at `{segment}`; \
                 a missing field MUST refuse, never default to zero"
            )
        })?;
    }
    Ok(cursor)
}

/// Check every contract field of an artifact and collect its refusals.
///
/// Two outcomes, never one: an absent field is an error naming the field, and a
/// present-but-refused field is returned as a typed problem for the caller to
/// report. A run that measured nothing therefore still produces a complete
/// artifact, and a run that emitted an incomplete one cannot be written.
pub fn verify_contract(eval: &Value) -> anyhow::Result<Vec<FieldRefusal>> {
    let mut refusals = Vec::new();
    for field in CONTRACT_FIELDS {
        let value = contract_field(eval, field)?;
        let Some(ContractValue::Refused(refusal)) = refusal_at(value) else {
            continue;
        };
        if refusal.field != *field {
            bail!(
                "eval.json contract field `{field}` carries a refusal for `{}`; \
                 a field MUST NOT be answered with another field's refusal",
                refusal.field
            );
        }
        refusals.push(refusal.clone());
    }
    Ok(refusals)
}

/// The refusal a value carries, if it is one. Nested paths are not searched:
/// a nested refusal is part of that field's own measured value and is reported
/// where it sits.
fn refusal_at(value: &Value) -> Option<ContractValue> {
    let object = value.as_object()?;
    let field = object.get("field")?.as_str()?;
    let reason = object.get("reason")?.as_str()?;
    // Built through the writer's own enum, so the reader and the writer cannot
    // drift on what a refusal looks like on the wire.
    let refusal = ContractValue::Refused(FieldRefusal {
        field: field.to_owned(),
        reason: reason.to_owned(),
    });
    refusal.is_refusal().then_some(refusal)
}

#[cfg(test)]
mod contract_tests {
    use super::*;

    /// A complete artifact, refused only where a base arm has no evidence.
    fn artifact() -> Value {
        json!({
            "m_candidates": {"field": "m_candidates", "reason": "base arm"},
            "delta_family": {"field": "delta_family", "reason": "no delta_1"},
            "fired": {"field": "fired", "reason": "no candidate components"},
            "unexercised": {"field": "unexercised", "reason": "no fired census"},
            "endpoints": {
                "correctness_rate": 0.75,
                "ceiling_hits": 2,
                "p90_wall_us": 450_000_000u64,
                "tool_calls_median": 14
            },
            "censored": {"time_censored": 2, "destroyed": 0},
            "served_model": {"field": "served_model", "reason": "no attestation"},
            "usage_semantics": "observed usage; billed ordering unresolved",
            "paired_seeds": {"within_arm_task_paired": true}
        })
    }

    #[test]
    fn a_complete_artifact_carries_every_contract_field() {
        let refusals = verify_contract(&artifact()).expect("complete artifact verifies");
        let names: Vec<&str> = refusals.iter().map(|r| r.field.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "m_candidates",
                "delta_family",
                "fired",
                "unexercised",
                "served_model"
            ]
        );
        for refusal in &refusals {
            assert!(
                !refusal.reason.trim().is_empty(),
                "{}: a refusal MUST name why",
                refusal.field
            );
        }
    }

    #[test]
    fn a_nested_contract_field_is_reached_by_its_path() {
        let eval = artifact();
        assert_eq!(
            contract_field(&eval, "endpoints.correctness_rate").expect("nested field"),
            &json!(0.75)
        );
        assert!(contract_field(&eval, "endpoints.absent_field").is_err());
    }

    /// The control `ctrl-w06-c-evaljson-missing-field`: a writer that computes
    /// a field and drops it from the artifact MUST redden here, by name.
    #[test]
    fn a_missing_field_refuses_never_defaults() {
        let mut eval = artifact();
        // The value is still computed — the refusal is about the WRITE, not the
        // computation, so the mutation under test drops the key alone.
        let computed = "observed usage; billed ordering unresolved";
        assert!(!computed.is_empty());
        eval.as_object_mut()
            .expect("object")
            .remove("usage_semantics");

        let error = verify_contract(&eval).expect_err("a dropped field refuses");
        let message = format!("{error:#}");
        assert!(
            message.contains("usage_semantics"),
            "the refusal MUST name the field, got: {message}"
        );
        assert!(
            message.contains("never default to zero"),
            "the refusal MUST state the boundary, got: {message}"
        );
    }

    #[test]
    fn a_dropped_nested_field_refuses_by_name() {
        let mut eval = artifact();
        eval["endpoints"]
            .as_object_mut()
            .expect("endpoints object")
            .remove("tool_calls_median");
        let error = verify_contract(&eval).expect_err("a dropped nested field refuses");
        assert!(
            format!("{error:#}").contains("endpoints.tool_calls_median"),
            "got: {error:#}"
        );
    }

    #[test]
    fn a_field_answered_with_another_fields_refusal_is_refused() {
        let mut eval = artifact();
        eval["usage_semantics"] = json!({"field": "served_model", "reason": "wrong field"});
        let error = verify_contract(&eval).expect_err("a swapped refusal refuses");
        assert!(
            format!("{error:#}").contains("MUST NOT be answered"),
            "got: {error:#}"
        );
    }

    #[test]
    fn a_measured_field_is_not_a_refusal() {
        let value = ContractValue::measured(json!(0));
        assert!(!value.is_refusal());
        assert_eq!(value, ContractValue::Measured(json!(0)));
        // A real zero is a measurement and stays a bare number on the wire.
        assert_eq!(serde_json::to_value(&value).expect("serialize"), json!(0));
    }

    #[test]
    fn a_refusal_names_its_field_on_the_wire() {
        let value = ContractValue::refused("paired_seeds", "cross-arm pairing unattested");
        let wire = serde_json::to_value(&value).expect("serialize");
        assert_eq!(wire["field"], json!("paired_seeds"));
        assert_eq!(wire["reason"], json!("cross-arm pairing unattested"));
        assert!(value.is_refusal());
        let ContractValue::Refused(refusal) = &value else {
            panic!("a refusal must be the refused variant");
        };
        assert_eq!(refusal.field, "paired_seeds");
    }
}
