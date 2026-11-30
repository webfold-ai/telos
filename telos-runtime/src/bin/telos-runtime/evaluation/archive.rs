//! Archive reader that recomputes scores from result records and the frozen schedule.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context};
use telos_agent::eventlog::{self, ChainStatus};
use telos_core::eval::Terminal;
use serde_json::Value;

use super::decision;
use super::suite::{hash_tree, schedule_sha256, suite_sha256, Suite};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArchiveReport {
    pub run: String,
    pub suite: Option<String>,
    pub k: Option<usize>,
    pub expected: Option<usize>,
    pub observed: usize,
    pub rewards: Vec<f64>,
    pub wall_ms: Vec<u64>,
    pub per_task: BTreeMap<String, TaskSummary>,
    pub score: Option<f64>,
    pub missing: Option<usize>,
    pub models: Vec<String>,
    pub errors: usize,
    pub tools: usize,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cache_read: u64,
    pub usage_unknown: bool,
    pub terminal_mix: BTreeMap<String, usize>,
    pub partial: bool,
    pub selection_eligible: bool,
    pub issues: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaskSummary {
    pub n: usize,
    pub mean_reward: Option<f64>,
    pub wall_ms_median: Option<f64>,
    pub tools_median: Option<f64>,
    pub tokens_out: u64,
}

#[derive(Default)]
struct TrialRecord {
    task: String,
    trial: usize,
    reward: f64,
    /// The reward in the shared integer unit (millionths), when the recorded
    /// reward can be represented. `None` refuses the score transition instead
    /// of inventing a value.
    units: Option<u64>,
    /// Recorded graded evidence. Historical receipts without an explicit
    /// `graded` flag fall back to the absence of an `error` detail; that
    /// reconstruction is evidence, not an invention (see `compare_archive`).
    graded: bool,
    /// True only when the ordered event endpoint replayed cleanly AND the
    /// record is bound to its durable digest sidecar. A `graded` claim that
    /// cannot be bound to a verifiable endpoint is not evidence.
    endpoint_ok: bool,
    wall_ms: Option<u64>,
}

#[derive(Default)]
struct EventStats {
    terminal: Option<String>,
    errors: usize,
    tools: usize,
    tokens_in: u64,
    tokens_out: u64,
    cache_read: u64,
    usage_unknown: bool,
    issue: Option<String>,
}

/// Read a run. If its identity is not bound to the supplied frozen suite and
/// source, return an explicit legacy/partial report that cannot select work.
pub fn compare_archive(run: &Path, suite: Option<&Suite>) -> anyhow::Result<ArchiveReport> {
    let run =
        fs::canonicalize(run).with_context(|| format!("canonicalize run {}", run.display()))?;
    if !run.is_dir() {
        bail!("{} is not an archive directory", run.display());
    }
    let eval_path = run.join("eval.json");
    let evaluation: Option<Value> = if eval_path.is_file() {
        Some(
            serde_json::from_slice(
                &fs::read(&eval_path).with_context(|| format!("read {}", eval_path.display()))?,
            )
            .with_context(|| format!("parse {}", eval_path.display()))?,
        )
    } else {
        None
    };
    let mut report = ArchiveReport {
        run: run.display().to_string(),
        partial: false,
        ..Default::default()
    };
    if evaluation.is_none() {
        report.partial = true;
        report
            .issues
            .push("legacy archive has no eval.json summary".into());
    }
    let eval = evaluation.as_ref();
    let k = eval
        .and_then(|v| v.get("k"))
        .and_then(Value::as_u64)
        .map(|x| x as usize);
    report.k = k;
    report.suite = eval
        .and_then(|v| v.get("job"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    // A row is MODERN if it declares the modern trial schema OR the archive's own
    // manifest is the modern evaluation schema. Keying on the manifest matters:
    // deleting a row's own schema must not launder a modern row into legacy.
    let manifest_modern =
        eval.and_then(|v| v.get("schema")).and_then(Value::as_str) == Some("intent.evaluation/2");
    let all_trials = discover_trials(&run)?;
    let mut records = Vec::new();
    let mut seen = BTreeSet::new();
    let mut any_model = BTreeSet::new();
    let mut endpoints_valid = true;
    let mut oracle_counts_valid = true;
    let mut modern_evidence_valid = true;
    for path in all_trials {
        let fallback_task = path
            .parent()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_owned();
        let trial_dir_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let from_dir = trial_dir_name
            .strip_prefix("trial_")
            .and_then(|s| s.parse::<usize>().ok());
        let result_path = path.join("result.json");
        if !result_path.is_file() {
            report.partial = true;
            endpoints_valid = false;
            report
                .issues
                .push(format!("{}: missing result.json", path.display()));
            let event_stats = read_events(&path.join("events.jsonl"));
            if let Some(terminal) = event_stats.terminal {
                *report.terminal_mix.entry(terminal).or_default() += 1;
            }
            continue;
        }
        let result: Value = serde_json::from_slice(
            &fs::read(&result_path).with_context(|| format!("read {}", result_path.display()))?,
        )
        .with_context(|| format!("parse {}", result_path.display()))?;
        let result_task = result
            .get("task")
            .and_then(Value::as_str)
            .unwrap_or(&fallback_task)
            .to_owned();
        let result_trial = result
            .get("trial")
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .or(from_dir)
            .with_context(|| format!("{}: missing valid trial index", result_path.display()))?;
        if result_task != fallback_task {
            report.issues.push(format!(
                "{}: result task {result_task:?} mismatches directory {fallback_task:?}",
                result_path.display()
            ));
        }
        let task = fallback_task.clone();
        let trial = from_dir.context("trial path lacks a numeric index")?;
        if result_trial != trial {
            report.issues.push(format!(
                "{}: result trial {result_trial} mismatches directory index {trial}",
                result_path.display()
            ));
        }
        if !seen.insert((task.clone(), trial)) {
            report
                .issues
                .push(format!("duplicate trial record {task}/trial_{trial}"));
        }
        let reward = result
            .get("reward")
            .and_then(Value::as_f64)
            .context("result.reward must be numeric")?;
        let graded = result
            .get("graded")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| result.get("error").is_none());
        if !graded && reward != 0.0 {
            report.issues.push(format!(
                "{task}/trial_{trial}: ungraded trial has nonzero reward"
            ));
        }
        // A modern row must carry its typed evidence explicitly. Incomplete
        // grader-fault rows stay legitimate missing observations: this demands
        // identity/status fields, not oracle counts, and the authentic agent
        // terminal is preserved untouched.
        if let Some(issue) = modern_row_evidence(&task, trial, &result, manifest_modern, graded) {
            modern_evidence_valid = false;
            report.partial = true;
            report.issues.push(issue);
        }
        if !reward.is_finite() || !(0.0..=1.0).contains(&reward) {
            report
                .issues
                .push(format!("{task}/trial_{trial}: invalid reward {reward}"));
        }
        let is_modern = result.get("schema").and_then(Value::as_str) == Some("intent.trial/2");
        // Identity binding: a modern row (`intent.trial/2`) that is graded
        // MUST carry typed identity fields (`source_sha256`,
        // `instrument_sha256`, `binary_sha256`) that bind to the eval manifest's
        // values. An absent or wrongly typed identity field is an attributable
        // corruption refusal. Any row whose identity fields differ from the
        // manifest is mixed evidence — its reward cannot be attributed to the
        // claimed run — so the diagnostic names the field and both values and the
        // archive refuses validity, selection and the recomputed score. Fields an
        // unmodern or ungraded row does not carry are not invented; historical rows
        // carry none and stay untouched here (the manifest-side `identity_bound` gate
        // still applies).
        for field in ["source_sha256", "instrument_sha256", "binary_sha256"] {
            match result.get(field) {
                Some(Value::String(row_value)) => {
                    let bound = eval.and_then(|v| v.get(field)).and_then(Value::as_str);
                    if bound != Some(row_value.as_str()) {
                        report.partial = true;
                        report.issues.push(format!(
                            "{task}/trial_{trial}: identity mismatch: {field} row {row_value} != eval.json {}",
                            bound.unwrap_or("<absent>")
                        ));
                    }
                }
                Some(_) => {
                    report.partial = true;
                    report.issues.push(format!(
                        "{task}/trial_{trial}: identity mismatch: {field} is not a string"
                    ));
                }
                None if is_modern && graded => {
                    report.partial = true;
                    report.issues.push(format!(
                        "{task}/trial_{trial}: identity mismatch: missing {field}"
                    ));
                }
                None => {}
            }
        }
        // Retained-patch binding: `patch_sha256` must be the canonical tree
        // digest (`suite::hash_tree`) of the archived patch. A digest that does
        // not bind the retained tree — or a recorded digest with no retained
        // tree to compute over — refuses validity and selection.
        if let Some(recorded) = result.get("patch_sha256").and_then(Value::as_str) {
            let patch_dir = path.join("patch");
            let computed = if patch_dir.is_dir() {
                hash_tree(&patch_dir).ok()
            } else {
                None
            };
            if computed.as_deref() != Some(recorded) {
                report.partial = true;
                report.issues.push(format!(
                    "{task}/trial_{trial}: patch digest mismatch: patch_sha256 {recorded} != hash_tree {}",
                    computed.as_deref().unwrap_or(if patch_dir.is_dir() {
                        "<unreadable patch tree>"
                    } else {
                        "<no retained patch>"
                    })
                ));
            }
        }
        // The shared integer core consumes millionths. Prefer the explicit
        // `reward_millionths` the runner records; a historical `reward` is
        // converted exactly once here. A reward that is not finite and in
        // `[0, 1]` has no integer representation: `None` refuses the transition
        // rather than rounding corruption into a score. When the row records
        // both the displayed `reward` and `reward_millionths`, they must
        // agree — the displayed reward is the display of the integer. A
        // contradiction refuses validity and selection: the recomputed
        // aggregate is built from the integer, so a display that disagrees with
        // it disagrees with the aggregate too.
        let explicit_units = result.get("reward_millionths").and_then(Value::as_u64);
        if let Some(explicit) = explicit_units {
            if reward.is_finite()
                && (0.0..=1.0).contains(&reward)
                && (reward * 1_000_000.0).round() != explicit as f64
            {
                report.partial = true;
                report.issues.push(format!(
                    "{task}/trial_{trial}: reward contradiction: displayed reward {reward} and reward_millionths {explicit} disagree"
                ));
            }
        }
        let units = explicit_units.or_else(|| {
            (reward.is_finite() && (0.0..=1.0).contains(&reward))
                .then(|| (reward * 1_000_000.0).round() as u64)
        });
        // A GRADED trial's recorded reward is the display of the oracle's own
        // pass/total ratio; the runner writes `oracle_passed`/`oracle_total`
        // beside it. The two must agree: a summary whose counts imply a
        // different integer reward than the one it records was altered after
        // grading, so it is partial evidence and cannot be scored.
        //
        // The counts are JSON u64s, but the canonical scoring domain is u32.
        // The shared integer primitive `decision::fixed_score_micros` is CALLED
        // (never restated) and its domain is never widened: a count outside u32
        // is a claim the executing primitive cannot score, so it is corruption,
        // not a case for wider arithmetic. `None` from the primitive (a zero
        // total or `passed > total`) is likewise no valid ratio.
        if graded {
            let annotated = [
                "oracle_status",
                "oracle_passed",
                "oracle_total",
                "grading_status",
            ]
            .iter()
            .any(|key| result.get(key).is_some());
            let passed = result.get("oracle_passed").and_then(Value::as_u64);
            let total = result.get("oracle_total").and_then(Value::as_u64);
            let issue = match (passed, total) {
                (Some(passed), Some(total)) => {
                    match (u32::try_from(passed), u32::try_from(total)) {
                        (Ok(passed), Ok(total)) => {
                            match decision::fixed_score_micros(passed, total) {
                                Some(implied) if units == Some(u64::from(implied)) => None,
                                Some(_) => Some(format!(
                                    "{task}/trial_{trial}: oracle counts {passed}/{total} disagree with recorded reward {}",
                                    units
                                        .map(|u| u.to_string())
                                        .unwrap_or_else(|| "<unrepresentable>".into())
                                )),
                                None => Some(format!(
                                    "{task}/trial_{trial}: oracle counts {passed}/{total} have no valid score ratio (total is zero or passed exceeds total)"
                                )),
                            }
                        }
                        _ => Some(format!(
                            "{task}/trial_{trial}: oracle counts {passed}/{total} exceed the u32 scoring domain"
                        )),
                    }
                }
                _ if annotated => Some(format!(
                    "{task}/trial_{trial}: graded trial declares oracle evidence but its counts are missing or wrongly typed"
                )),
                _ => None,
            };
            if let Some(issue) = issue {
                oracle_counts_valid = false;
                report.partial = true;
                report.issues.push(issue);
            }
        }
        let model = result
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let Some(m) = &model {
            any_model.insert(m.clone());
        }
        let events_path = path.join("events.jsonl");
        let event_stats = read_events(&events_path);
        // Bind the record to its real durable digest sidecar. The fresh runner
        // writes `events.jsonl.chain`; the structural reader alone cannot see a
        // dropped tail. A verified checkpoint is required for acceptance
        // evidence; an unchained legacy record is diagnostic-only.
        let chain = bind_chain(&events_path);
        let endpoint_verifiable = event_stats.issue.is_none() && !chain.corrupt;
        let endpoint_ok = endpoint_verifiable && chain.verified;
        if let Some(issue) = &event_stats.issue {
            report.partial = true;
            report.issues.push(format!("{task}/trial_{trial}: {issue}"));
        }
        if let Some(issue) = &chain.issue {
            report.partial = true;
            report.issues.push(format!("{task}/trial_{trial}: {issue}"));
        }
        // Only a graded claim requires a replayable endpoint. An explicit
        // ungraded infrastructure/metadata refusal is expected to have no
        // event log; it contributes zero to the numerator and one to `missing`
        // under the fixed denominator. A graded claim whose endpoint is torn,
        // structurally broken or chain-corrupt is forged evidence: corruption
        // that refuses validity and selection and cannot reduce `missing`. An
        // unchained record is not corrupt, only unbound: it is excluded from
        // graded evidence (it cannot reduce `missing` or enter the numerator)
        // and cannot support a recomputed score, so it stays diagnostic-only.
        if graded && !endpoint_ok {
            endpoints_valid = false;
            if !endpoint_verifiable {
                report.issues.push(format!(
                    "{task}/trial_{trial}: graded trial lacks a verifiable event endpoint"
                ));
            }
        }
        if let Some(terminal) = &event_stats.terminal {
            if let Some(record_terminal) = result.get("terminal").and_then(Value::as_str) {
                if normalize_terminal(record_terminal) != *terminal {
                    endpoints_valid = false;
                    report.issues.push(format!(
                        "{task}/trial_{trial}: result terminal disagrees with event log"
                    ));
                }
            }
            *report.terminal_mix.entry(terminal.clone()).or_default() += 1;
        } else if let Some(terminal) = result.get("terminal").and_then(Value::as_str) {
            // Old result JSON is typed evidence but cannot prove a clean event endpoint.
            let normalized = normalize_terminal(terminal);
            *report.terminal_mix.entry(normalized).or_default() += 1;
            report.partial = true;
        }
        // The ordered typed scanner is the authority for a MODERN GRADED row; the
        // legacy count reader above is report-only for those rows. A modern row
        // whose actual typed terminal is not a clean completion cannot be scored.
        if graded && (is_modern || manifest_modern) {
            match super::terminal::classify(&events_path) {
                // A model CAP is a GRADEABLE endpoint: the runner already grades
                // cap trials, and patch CORRECTNESS is independent of session
                // COMPLETION. Only genuine AgentError/Infra endpoints are
                // ungradeable; selection stays refused by the completion and
                // calibration guards.
                Ok((Terminal::Completed, _)) | Ok((Terminal::Ceiling, _)) => {}
                Ok((terminal, _)) => {
                    endpoints_valid = false;
                    report.issues.push(format!(
                        "{task}/trial_{trial}: typed terminal scanner classifies {terminal:?}, not a gradeable endpoint"
                    ));
                }
                Err(error) => {
                    endpoints_valid = false;
                    report.issues.push(format!(
                        "{task}/trial_{trial}: ordered typed terminal scan failed: {error:#}"
                    ));
                }
            }
        }
        report.errors += event_stats.errors;
        report.tools += event_stats.tools;
        report.tokens_in += event_stats.tokens_in;
        report.tokens_out += event_stats.tokens_out;
        report.cache_read += event_stats.cache_read;
        report.usage_unknown |= event_stats.usage_unknown;
        records.push(TrialRecord {
            task,
            trial,
            reward,
            units,
            graded,
            endpoint_ok,
            wall_ms: result.get("wall_ms").and_then(Value::as_u64),
        });
    }
    report.models = any_model.into_iter().collect();
    if report.models.len() > 1 {
        report.issues.push(format!(
            "archive contains mixed models: {:?}",
            report.models
        ));
    }
    report.observed = records.len();
    report.rewards = records.iter().map(|r| r.reward).collect();
    report.rewards.sort_by(f64::total_cmp);
    report.wall_ms = records.iter().filter_map(|r| r.wall_ms).collect();
    let mut grouped: BTreeMap<String, Vec<&TrialRecord>> = BTreeMap::new();
    for record in &records {
        grouped.entry(record.task.clone()).or_default().push(record);
    }
    for (task, items) in grouped {
        let mut walls: Vec<f64> = items
            .iter()
            .filter_map(|r| r.wall_ms.map(|v| v as f64))
            .collect();
        let mut task_tools = Vec::new();
        let mut tokens_out = 0;
        for r in &items {
            let events = read_events(
                &run.join(&r.task)
                    .join(format!("trial_{}", r.trial))
                    .join("events.jsonl"),
            );
            task_tools.push(events.tools as f64);
            tokens_out += events.tokens_out;
        }
        walls.sort_by(f64::total_cmp);
        task_tools.sort_by(f64::total_cmp);
        let mean_reward = if items
            .iter()
            .all(|r| r.reward.is_finite() && (0.0..=1.0).contains(&r.reward))
        {
            Some(items.iter().map(|r| r.reward).sum::<f64>() / items.len() as f64)
        } else {
            None
        };
        report.per_task.insert(
            task,
            TaskSummary {
                n: items.len(),
                mean_reward,
                wall_ms_median: median(&walls),
                tools_median: median(&task_tools),
                tokens_out,
            },
        );
    }

    if let (Some(suite), Some(k)) = (suite, k) {
        let split = eval.and_then(|v| v.get("split")).and_then(Value::as_str);
        // The frozen schedule is the only denominator. `expected` is its set and
        // `scheduled` its order; both come from the same expansion.
        let scheduled = suite.schedule(split, k)?;
        let expected: BTreeSet<_> = scheduled
            .iter()
            .map(|item| (item.task.id.clone(), item.trial))
            .collect();
        let actual: BTreeSet<_> = records.iter().map(|r| (r.task.clone(), r.trial)).collect();
        for missing in expected.difference(&actual) {
            report.issues.push(format!(
                "missing scheduled result {}/trial_{}",
                missing.0, missing.1
            ));
        }
        for unexpected in actual.difference(&expected) {
            report.issues.push(format!(
                "unexpected result {}/trial_{}",
                unexpected.0, unexpected.1
            ));
        }
        report.expected = Some(expected.len());
        // Graded/missing accounting is the shared integer core, not a local
        // re-derivation: one `score_step` per frozen schedule slot, so the
        // runner and this reader cannot drift. Every slot advances the fixed
        // denominator (`count`); only an endpoint-verified graded slot adds to
        // the numerator, and only a non-graded slot advances `missing`. A
        // scheduled trial counts as missing unless it carries graded evidence
        // bound to a verifiable event endpoint. An explicit infrastructure or
        // metadata refusal without a retained patch still occupies its
        // registered slot (weight one) and contributes zero to the numerator;
        // that fixed zero is the schedule, not a measured score.
        let by_key: BTreeMap<(String, usize), &TrialRecord> = records
            .iter()
            .map(|r| ((r.task.clone(), r.trial), r))
            .collect();
        let mut state = (0u64, 0u64, 0u64);
        let mut accounting_ok = true;
        let mut units_valid = true;
        for item in &scheduled {
            let key = (item.task.id.clone(), item.trial);
            let (graded, units) = match by_key.get(&key) {
                Some(record) if record.graded && record.endpoint_ok => (true, record.units),
                _ => (false, Some(0)),
            };
            let units = match units {
                Some(units) => units,
                None => {
                    // A graded reward that has no integer representation
                    // refuses the score, but still occupies its slot in
                    // `missing` (the transition sees `graded = true`).
                    units_valid = false;
                    0
                }
            };
            match decision::score_step(state.0, state.1, state.2, graded, units) {
                Some(next) => state = next,
                None => {
                    accounting_ok = false;
                    report
                        .issues
                        .push("score transition overflow; accounting refused".into());
                    break;
                }
            }
        }
        if accounting_ok {
            report.missing = Some(state.2 as usize);
        }
        let rewards_valid = records
            .iter()
            .all(|r| r.reward.is_finite() && (0.0..=1.0).contains(&r.reward));
        let structurally_corrupt = report
            .issues
            .iter()
            .any(|issue| is_corruption_marker(issue));
        if accounting_ok
            && units_valid
            && state.0 > 0
            && actual == expected
            && endpoints_valid
            && rewards_valid
            && oracle_counts_valid
            && modern_evidence_valid
            && !structurally_corrupt
        {
            // Fixed denominator: `count` slots, each weight one millionth; only
            // endpoint-verified graded rewards contribute to the sum.
            report.score = Some(state.1 as f64 / (state.0 as f64 * 1_000_000.0));
        } else {
            report.partial = true;
        }
        report.suite = Some(suite.name.clone());
        let bound_hash = eval
            .and_then(|v| v.get("suite_sha256"))
            .and_then(Value::as_str);
        let schedule_hash = eval
            .and_then(|v| v.get("schedule_sha256"))
            .and_then(Value::as_str);
        let source_hash = eval
            .and_then(|v| v.get("source_sha256"))
            .and_then(Value::as_str);
        let instrument_hash = eval
            .and_then(|v| v.get("instrument_sha256"))
            .and_then(Value::as_str);
        let computed_schedule_hash = schedule_sha256(suite, split, k)?;
        let identity_bound = eval.and_then(|v| v.get("schema")).and_then(Value::as_str)
            == Some("intent.evaluation/2")
            && bound_hash == Some(suite_sha256(suite).as_str())
            && schedule_hash == Some(computed_schedule_hash.as_str())
            && source_hash.is_some_and(valid_digest)
            && instrument_hash.is_some_and(valid_digest);
        if !identity_bound {
            report.partial = true;
            report.issues.push("legacy receipt lacks matching suite, schedule, source, or instrument identity; selection disabled".into());
        }
        report.selection_eligible = false;
        report.issues.push("selection remains disabled until exposure, completion, calibration, and served-model guards are independently verified".into());
    } else {
        report.partial = true;
        report.issues.push(
            "no frozen suite and positive k supplied; complete schedule denominator is unknown"
                .into(),
        );
    }
    if let Some(eval) = eval {
        if let Some(stored) = eval.get("S").and_then(Value::as_f64) {
            if let Some(recomputed) = report.score {
                if !stored.is_finite() || (stored - recomputed).abs() > 1e-12 {
                    report.issues.push(format!(
                        "eval.json S {stored} disagrees with recomputed {recomputed}"
                    ));
                    report.selection_eligible = false;
                }
            } else {
                report.issues.push(
                    "eval.json contains S but the complete scheduled score cannot be recomputed"
                        .into(),
                );
                report.selection_eligible = false;
            }
        }
        if let Some(stored) = eval.get("missing").and_then(Value::as_u64) {
            if report.missing.is_some_and(|m| m as u64 != stored) {
                report
                    .issues
                    .push("eval.json missing count disagrees with schedule".into());
                report.selection_eligible = false;
            }
        }
        if let Some(stored) = eval.get("n_expected").and_then(Value::as_u64) {
            if report.expected.is_some_and(|n| n as u64 != stored) {
                report
                    .issues
                    .push("eval.json denominator disagrees with schedule".into());
                report.selection_eligible = false;
            }
        }
        if let Some(stored) = eval.get("terminal_mix") {
            if let Some(map) = stored.as_object() {
                let mut stored_mix = BTreeMap::new();
                for (key, value) in map {
                    let n = value.as_u64().unwrap_or(u64::MAX) as usize;
                    stored_mix.insert(key.clone(), n);
                }
                let mut actual_mix = report.terminal_mix.clone();
                for key in ["completed", "ceiling", "agent_error", "infra"] {
                    actual_mix.entry(key.into()).or_insert(0);
                }
                if stored_mix != actual_mix {
                    report
                        .issues
                        .push("eval.json terminal_mix disagrees with event evidence".into());
                    report.selection_eligible = false;
                }
            }
        }
    }
    // Untrusted/corrupt data never reaches selection, while legacy records still
    // print as partial diagnostics. Corruption refuses validity and selection;
    // a summary disagreement refuses selection only.
    let corrupt = report
        .issues
        .iter()
        .any(|issue| is_corruption_marker(issue));
    if corrupt
        || report
            .issues
            .iter()
            .any(|issue| issue.contains("disagrees"))
    {
        report.selection_eligible = false;
    }
    if corrupt {
        report.partial = true;
    }
    Ok(report)
}

/// A row that claims the modern trial schema — on its own, OR because the
/// archive manifest is the modern `intent.evaluation/2` (so deleting the row's
/// own schema cannot launder it into legacy) — must carry its typed evidence
/// explicitly. Returns the FIRST missing or mistyped field, named; `None` means
/// the row satisfies the modern contract. Oracle COUNTS are deliberately not
/// required here: an incomplete grader-fault row is a legitimate missing
/// observation whose authentic agent terminal is preserved.
fn modern_row_evidence(
    task: &str,
    trial: usize,
    result: &Value,
    manifest_modern: bool,
    graded: bool,
) -> Option<String> {
    // An incomplete grader-fault/refusal row is a legitimate missing
    // observation, not a modern scored row: it is exempt from this demand.
    if !graded {
        return None;
    }
    let declares_modern = result.get("schema").and_then(Value::as_str) == Some("intent.trial/2");
    // The manifest is the INDEPENDENT discriminator: when it is the modern
    // evaluation schema, a graded row is modern whether or not it still declares
    // its own schema. Legacy is never inferred from the ABSENCE of the very
    // evidence this validation requires, so stripping every modern marker cannot
    // launder a row back into a legacy row.
    if !(declares_modern || manifest_modern) {
        return None;
    }
    let missing = |what: &str| Some(format!("{task}/trial_{trial}: identity mismatch: {what}"));
    if !declares_modern {
        return missing("modern manifest row must declare schema intent.trial/2");
    }
    if result.get("task").and_then(Value::as_str) != Some(task) {
        return missing("task must be present and bind to its directory");
    }
    if result.get("trial").and_then(Value::as_u64) != Some(trial as u64) {
        return missing("trial must be present and bind to its directory");
    }
    if result.get("graded").and_then(Value::as_bool).is_none() {
        return missing("graded must be present and boolean");
    }
    if result.get("terminal").and_then(Value::as_str).is_none() {
        return missing("terminal must be present and a string");
    }
    if result
        .get("reward_millionths")
        .and_then(Value::as_u64)
        .is_none()
    {
        return missing("reward_millionths must be explicit");
    }
    if result.get("model").and_then(Value::as_str).is_none() {
        return missing("model must be present and a string");
    }
    // `source_sha256`/`instrument_sha256`/`binary_sha256` are owned by the
    // manifest-binding check below the call site; only the retained-patch digest
    // is required here, because that check skips a missing or wrongly-typed
    // `patch_sha256` entirely.
    match result.get("patch_sha256") {
        Some(Value::String(value)) if valid_digest(value) => {}
        Some(_) => return missing("patch_sha256 is not a string"),
        None => return missing("missing patch_sha256"),
    }
    match result.get("oracle_status").and_then(Value::as_str) {
        Some("Complete") => {}
        Some(status) => {
            return missing(&format!(
                "a scored modern row must record oracle_status \"Complete\", not {status:?}"
            ))
        }
        None => return missing("oracle_status must be present"),
    }
    None
}

/// Corruption: any of these means the archive cannot be trusted as a valid
/// receipt, so validity (`partial`) and selection MUST both be refused. This is
/// deliberately a structural/endpoint predicate, not a summary comparison.
fn is_corruption_marker(issue: &str) -> bool {
    const MARKERS: &[&str] = &[
        "invalid reward",
        "ungraded trial has nonzero reward",
        "reward contradiction",
        "identity mismatch",
        "patch digest mismatch",
        "graded trial lacks a verifiable event endpoint",
        "duplicate",
        "unexpected result",
        "missing scheduled result",
        "mismatches directory",
        "mixed models",
        "missing result.json",
        "cannot read events",
        "truncated event log",
        "malformed event line",
        "event log is not UTF-8",
        "event sequence discontinuity",
        "event sequence overflow",
        "missing or mixed event schema version",
        "versioned event lacks sequence number",
        "blank event line",
        "unknown terminal reason",
        "event log must contain one turn terminal",
        "turn and session terminal evidence disagree",
        "censor",
        "chain lost tail",
        "chain diverged",
    ];
    MARKERS.iter().any(|marker| issue.contains(marker))
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        None
    } else if values.len().is_multiple_of(2) {
        Some((values[values.len() / 2 - 1] + values[values.len() / 2]) / 2.0)
    } else {
        Some(values[values.len() / 2])
    }
}

fn discover_trials(run: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(run).with_context(|| format!("read {}", run.display()))? {
        let path = entry?.path();
        if fs::symlink_metadata(&path)?.file_type().is_symlink() {
            bail!("{}: symlink in archive", path.display());
        }
        if !path.is_dir() {
            continue;
        }
        for child in fs::read_dir(&path)? {
            let trial = child?.path();
            if fs::symlink_metadata(&trial)?.file_type().is_symlink() {
                bail!("{}: symlink in archive", trial.display());
            }
            if trial.is_dir()
                && trial
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.starts_with("trial_"))
            {
                out.push(trial);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// An unreadable/unverifiable log yields `usage_unknown = true`: absent usage
/// evidence is unknown, never a measured zero.
fn unknown_usage(issue: impl Into<String>) -> EventStats {
    EventStats {
        issue: Some(issue.into()),
        usage_unknown: true,
        ..Default::default()
    }
}

fn read_events(path: &Path) -> EventStats {
    if !path.is_file() {
        return unknown_usage("missing events.jsonl");
    }
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) => return unknown_usage(format!("cannot read events: {e}")),
    };
    if !bytes.is_empty() && !bytes.ends_with(b"\n") {
        return unknown_usage("truncated event log (missing final newline)");
    }
    let text = match std::str::from_utf8(&bytes) {
        Ok(t) => t,
        Err(e) => return unknown_usage(format!("event log is not UTF-8: {e}")),
    };
    let mut stats = EventStats::default();
    let mut version = None;
    let mut expected_seq = Some(0);
    let mut responses = 0usize;
    let mut terminal_count = 0usize;
    let mut session_finished_count = 0usize;
    let mut session_outcome = None;
    let mut active_turn: Option<u64> = None;
    let mut censor: Option<(u64, String)> = None;
    let mut last_type = None;
    for line in text.lines() {
        if line.trim().is_empty() {
            stats.issue = Some("blank event line".into());
            stats.usage_unknown = true;
            return stats;
        }
        let event: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                stats.issue = Some(format!("malformed event line: {e}"));
                stats.usage_unknown = true;
                return stats;
            }
        };
        let v = event.get("v").and_then(Value::as_u64);
        if !matches!(v, Some(0 | 1)) || version.is_some_and(|old| Some(old) != v) {
            stats.issue = Some("missing or mixed event schema version".into());
            stats.usage_unknown = true;
            return stats;
        }
        version = v;
        if let Some(seq) = event.get("seq").and_then(Value::as_u64) {
            if expected_seq.is_some_and(|want| seq != want) {
                stats.issue = Some("event sequence discontinuity".into());
                stats.usage_unknown = true;
                return stats;
            }
            let Some(next) = seq.checked_add(1) else {
                stats.issue = Some("event sequence overflow".into());
                stats.usage_unknown = true;
                return stats;
            };
            expected_seq = Some(next);
        } else if v.unwrap_or(0) > 0 {
            stats.issue = Some("versioned event lacks sequence number".into());
            stats.usage_unknown = true;
            return stats;
        }
        let kind = event
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        last_type = Some(kind.to_owned());
        match kind {
            "response" => {
                responses += 1;
                for (key, bucket) in [
                    ("in_tokens", 0),
                    ("out_tokens", 1),
                    ("cache_read_tokens", 2),
                ] {
                    if let Some(value) = event.get(key).and_then(Value::as_u64) {
                        match bucket {
                            0 => stats.tokens_in += value,
                            1 => stats.tokens_out += value,
                            _ => stats.cache_read += value,
                        }
                    } else {
                        stats.usage_unknown = true;
                    }
                }
            }
            "tool_call_requested" => stats.tools += 1,
            "error_raised" => stats.errors += 1,
            "turn_started" => {
                active_turn = event.get("turn").and_then(Value::as_u64);
            }
            "censor" => {
                let turn = event.get("turn").and_then(Value::as_u64);
                let reason = event.get("reason").and_then(Value::as_str);
                let typed = matches!(
                    reason,
                    Some("wall_clock_deadline" | "model_call_ceiling" | "manual_cancel")
                );
                let Some(turn) = turn.filter(|_| typed) else {
                    stats.issue = Some("censor event lacks a typed turn and reason".into());
                    stats.usage_unknown = true;
                    return stats;
                };
                // Exactly ONE censor bound to the active turn: a second censor
                // is a duplicate, and a censor outside the open turn window
                // (before the start or after the finish) is mis-phased.
                if active_turn != Some(turn) || censor.is_some() {
                    stats.issue = Some("censor event does not bind the single active turn".into());
                    stats.usage_unknown = true;
                    return stats;
                }
                censor = Some((turn, reason.unwrap_or_default().to_owned()));
            }
            "turn_finished" => {
                terminal_count += 1;
                active_turn = None;
                let reason = event
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                stats.terminal = Some(
                    match reason {
                        "complete" => "completed",
                        "cap" => "ceiling",
                        "error" => "infra",
                        "cancelled" => "cancelled",
                        _ => {
                            stats.issue = Some(format!("unknown terminal reason {reason:?}"));
                            stats.usage_unknown = true;
                            return stats;
                        }
                    }
                    .to_owned(),
                );
            }
            "session_finished" => {
                session_finished_count += 1;
                session_outcome = event
                    .get("outcome")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
            }
            _ => {}
        }
    }
    if responses == 0 {
        stats.usage_unknown = true;
    }
    // A typed censor must agree with the terminal pair it accompanies: a
    // model-call ceiling is exactly `cap` + `error`, and a wall-clock deadline
    // or manual cancel is exactly `cancelled` + `cancelled`. A censor that
    // cannot be paired this way is corrupt evidence. Legacy archives carry no
    // censor and are unaffected.
    if stats.issue.is_none() {
        if let Some((_, reason)) = &censor {
            let agrees = match reason.as_str() {
                "model_call_ceiling" => {
                    stats.terminal.as_deref() == Some("ceiling")
                        && session_outcome.as_deref() == Some("error")
                }
                "wall_clock_deadline" | "manual_cancel" => {
                    stats.terminal.as_deref() == Some("cancelled")
                        && session_outcome.as_deref() == Some("cancelled")
                }
                _ => false,
            };
            if !agrees {
                stats.issue =
                    Some("censor reason disagrees with the turn terminal evidence".into());
                stats.terminal = None;
                stats.usage_unknown = true;
                return stats;
            }
        }
    }
    if terminal_count != 1
        || session_finished_count != 1
        || last_type.as_deref() != Some("session_finished")
    {
        stats.issue = Some(
            "event log must contain one turn terminal and end in one session_finished event".into(),
        );
        stats.terminal = None;
    } else if let Some(outcome) = session_outcome {
        let agrees = match stats.terminal.as_deref() {
            Some("completed") => outcome == "complete",
            Some("ceiling") => outcome == "error" || outcome == "cancelled",
            Some("infra") => outcome == "error",
            Some("cancelled") => outcome == "cancelled",
            _ => false,
        };
        if !agrees {
            stats.issue = Some("turn and session terminal evidence disagree".into());
            stats.terminal = None;
        }
    }
    stats
}

/// The record's binding to its durable digest sidecar (`events.jsonl.chain`).
struct ChainBinding {
    /// The sidecar is a verified checkpoint covering the whole log and the log
    /// has no torn trailing line.
    verified: bool,
    /// The sidecar proves the record changed or lost an acked tail.
    corrupt: bool,
    issue: Option<String>,
}

/// Cryptographic replay binding for the fresh path. `eventlog::replay`
/// recomputes the digest chain over the exact recorded bytes and compares it to
/// the sidecar. The structural reader alone cannot see a dropped tail, so a
/// graded claim is acceptance evidence only when this returns `verified`.
///
/// - a diverged or lost-tail checkpoint is corruption: validity and selection
///   both refuse;
/// - an absent sidecar (legacy/unchained) is diagnostic-only: it is reported,
///   never counted as graded evidence, but it is not corruption;
/// - a sidecar that lags the log or a torn trailing line is likewise not a
///   verified checkpoint.
fn bind_chain(events: &Path) -> ChainBinding {
    let replay = match eventlog::replay(events) {
        Ok(replay) => replay,
        Err(error) => {
            return ChainBinding {
                verified: false,
                corrupt: false,
                issue: Some(format!("cannot replay event log: {error}")),
            }
        }
    };
    if replay.torn.is_some() {
        return ChainBinding {
            verified: false,
            corrupt: false,
            issue: Some("event log has a torn trailing line; record is diagnostic only".into()),
        };
    }
    match &replay.chain {
        ChainStatus::Verified { covered, found, .. } if covered == found => ChainBinding {
            verified: true,
            corrupt: false,
            issue: None,
        },
        ChainStatus::Verified { covered, found, .. } => ChainBinding {
            verified: false,
            corrupt: false,
            issue: Some(format!(
                "chain checkpoint covers {covered} of {found} events; record is diagnostic only"
            )),
        },
        ChainStatus::Unchained => ChainBinding {
            verified: false,
            corrupt: false,
            issue: Some(
                "event log has no chain sidecar; record is diagnostic only, not acceptance evidence"
                    .into(),
            ),
        },
        ChainStatus::LostTail {
            expected_count,
            found_count,
        } => ChainBinding {
            verified: false,
            corrupt: true,
            issue: Some(format!(
                "chain lost tail: sidecar covers {expected_count} events, log has {found_count}"
            )),
        },
        ChainStatus::Diverged { .. } => ChainBinding {
            verified: false,
            corrupt: true,
            issue: Some("chain diverged: the record changed after the checkpoint".into()),
        },
    }
}

fn normalize_terminal(value: &str) -> String {
    match value {
        "completed" | "complete" => "completed",
        "ceiling" | "cap" => "ceiling",
        "agent_error" => "agent_error",
        "error" | "infra" => "infra",
        "cancelled" | "canceled" => "cancelled",
        _ => "unknown",
    }
    .to_owned()
}

// `run` and its JSON reporter live in `archive_cmd`; the CLI dispatches
// `evaluation::archive_cmd::run`. `median` stays here because `compare_archive`
// also uses it.

#[cfg(test)]
#[path = "tests/archive_censor.rs"]
mod censor_tests;
