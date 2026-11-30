//! Fixed-schedule suite execution through the existing session loop.
use crate::evaluation::{decision, oracle, suite, terminal};
use crate::{drive_session, fail_usage, opt, validate_flags};
use anyhow::{bail, Context};
use telos_agent::orchestrate::receipt::{CensoredSplit, TrialVerdict};
use telos_agent::{policy::Policy, providers};
use telos_core::eval::{median, percentile, Terminal, TerminalMix};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The first scheduled task with no `script.json` when no model was given. A scripted
/// run can only replay a recorded script, so such a task measures nothing and would
/// otherwise be recorded as a missing trial and scored `0.0`. `None` when a model is
/// given (the live path needs no script) or when every task carries one.
fn first_scriptless_without_model(task_dirs: &[PathBuf], model: Option<&str>) -> Option<PathBuf> {
    if model.is_some() {
        return None;
    }
    task_dirs
        .iter()
        .find(|dir| !dir.join("script.json").is_file())
        .cloned()
}

pub(crate) fn run(args: &[String]) -> anyhow::Result<()> {
    // `telos-runtime run status <OUT_DIR> [--json]` is selected on the FIRST argument
    // alone, so `telos-runtime run --suite … --out …` — whose first argument is a flag —
    // reaches the writer below exactly as before. No other positional is a verb:
    // one arriving here is an unexpected argument, refused by `validate_flags`.
    if args.first().map(String::as_str) == Some("status") {
        return status::run(&args[1..]);
    }
    if let Err(message) = validate_flags(
        args,
        &[
            "--suite", "--out", "--k", "--jobs", "--model", "--split", "--mock",
        ],
        &["--allow-auth-json"],
    ) {
        fail_usage(&message);
    }
    let root = std::fs::canonicalize(opt(args, "--suite").context("--suite is required")?)?;
    let output = PathBuf::from(opt(args, "--out").context("--out is required")?);
    std::fs::create_dir_all(&output)?;
    let output = std::fs::canonicalize(output)?;
    if std::fs::read_dir(&output)?.next().is_some() {
        bail!("--out must be empty; preserve existing archives");
    }
    let k: usize = opt(args, "--k")
        .map(|value| value.parse())
        .transpose()
        .context("invalid --k")?
        .unwrap_or(2);
    if k == 0 {
        bail!("--k must be positive");
    }
    // Tasks within one arm are file-disjoint: each trial writes only under its own
    // `--out <id>/trial_<k>/`, so tasks may run concurrently without interleaving
    // evidence. The default is the lane cap of `AGENTS.md` §Rust build bound —
    // eight; `--jobs 1` is the serial path. The fold re-orders results by schedule
    // either way, so every `eval.json` number is identical to a serial run.
    let jobs: usize = opt(args, "--jobs")
        .map(|value| value.parse())
        .transpose()
        .context("invalid --jobs")?
        .unwrap_or(8);
    if jobs == 0 {
        bail!("--jobs must be positive");
    }
    let model = opt(args, "--model");
    let mock = opt(args, "--mock");
    if mock.is_some() && model.as_deref() != Some("mock/recorded") {
        bail!("--mock requires --model mock/recorded");
    }
    let split = opt(args, "--split");
    let frozen = if root.join("suite.json").is_file() {
        Some(suite::load_suite(&root)?)
    } else {
        None
    };
    if frozen.is_none() && split.is_some() {
        bail!("--split requires a frozen registry");
    }
    let selected_split = split
        .as_deref()
        .or_else(|| frozen.as_ref().map(|_| "evolve"));
    let mut task_dirs = Vec::new();
    if let Some(registry) = &frozen {
        for scheduled in registry.schedule(selected_split, 1)? {
            task_dirs.push(root.join("tasks").join(scheduled.task.id));
        }
    } else {
        for entry in std::fs::read_dir(root.join("tasks")).context("read tasks directory")? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                task_dirs.push(entry.path());
            }
        }
        task_dirs.sort();
    }
    let expected = task_dirs
        .len()
        .checked_mul(k)
        .context("schedule overflow")?;
    if expected == 0 {
        bail!("suite schedule is empty");
    }
    // A run with no `--model` is the scripted replay path, which needs a recorded
    // `script.json` for every task. A task without one has nothing to replay, and
    // running it anyway records a missing trial and reports `S = 0.0000` — an
    // absence read as a score (`docs/DIRECTION.md`: absence is an element, never a
    // zero). Refuse the run up front, by name, before a trial is scheduled.
    if let Some(task_dir) = first_scriptless_without_model(&task_dirs, model.as_deref()) {
        bail!(
            "{}: no --model and no script.json to replay; a scripted run needs a \
             recorded script for every task — pass --model PROVIDER/MODEL for a live run",
            task_dir.display()
        );
    }
    let job = format!("suite:{}", root.display());
    let guard =
        telos_agent::model_switch::EvalGuard::begin(job.clone()).map_err(anyhow::Error::msg)?;
    guard.verify_policy_frozen().map_err(anyhow::Error::msg)?;
    // Name the process-owned eval job and the proof that its policy was frozen
    // before dispatch, so a suite run's guard is visible in its diagnostics.
    eprintln!("eval job {job} policy model frozen");
    let source_hash = source_identity()?;
    let instrument_hash = instrument_identity()?;
    let binary_hash = binary_identity()?;
    let mut state = (0u64, 0u64, 0u64);
    let mut terminals = TerminalMix::default();
    let mut per_task = serde_json::Map::new();
    let mut metadata_failure = false;
    // Per-category slot census for the whole run, so `eval.json` distinguishes
    // the harness's own process faults from candidate verdicts without a
    // reader opening any single trial.
    let mut receipt_mix: BTreeMap<String, u32> = BTreeMap::new();
    let mut run_verdict_slots = 0_u32;
    let mut run_fault_slots = 0_u32;
    let mut run_fault_trials = 0_u32;
    // One row per scheduled trial, holding the raw evidence the `eval.json`
    // contract fields are computed from, so each of those numbers is
    // recomputable from the per-trial `result.json` rows the archive reads.
    let mut records: Vec<TrialRecord> = Vec::with_capacity(expected);

    // Validate the task ids and read their metadata up front, sequentially and
    // cheaply, so an unsafe id refuses before a session is scheduled.
    struct TaskSpec {
        id: String,
        dir: PathBuf,
        meta: anyhow::Result<Value>,
    }
    let mut specs: Vec<TaskSpec> = Vec::with_capacity(task_dirs.len());
    for task_dir in task_dirs {
        let id = task_dir
            .file_name()
            .and_then(|value| value.to_str())
            .context("non-UTF8 task id")?
            .to_owned();
        if !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            bail!("unsafe task id");
        }
        let meta: anyhow::Result<Value> = (|| {
            let value: Value = serde_json::from_slice(&std::fs::read(task_dir.join("task.json"))?)?;
            if value["id"].as_str() != Some(id.as_str()) {
                bail!("task id differs from directory");
            }
            Ok(value)
        })();
        metadata_failure |= meta.is_err();
        specs.push(TaskSpec {
            id,
            dir: task_dir,
            meta,
        });
    }

    // Execute the tasks in a bounded pool. Tasks are file-disjoint, so concurrency
    // cannot interleave two trials' evidence; the fold below re-reads the results in
    // `specs` order, so every number `eval.json` carries — and the stdout score
    // lines — match a serial run exactly. Only the wall-clock differs.
    let auth = args.iter().any(|arg| arg == "--allow-auth-json");
    let used_model = model.as_deref().unwrap_or("script/recorded");
    let completed: Vec<std::sync::Mutex<Option<anyhow::Result<TaskRun>>>> =
        specs.iter().map(|_| std::sync::Mutex::new(None)).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(specs.len().max(1)) {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if index >= specs.len() {
                    break;
                }
                let spec = &specs[index];
                let result = run_task(
                    &spec.dir,
                    &spec.id,
                    &spec.meta,
                    &output,
                    k,
                    model.as_deref(),
                    mock.as_deref(),
                    auth,
                    used_model,
                    &source_hash,
                    &instrument_hash,
                    &binary_hash,
                );
                *completed[index].lock().expect("task slot lock") = Some(result);
            });
        }
    });

    for (index, spec) in specs.iter().enumerate() {
        let id = spec.id.as_str();
        let run = completed[index]
            .lock()
            .expect("task slot lock")
            .take()
            .expect("every scheduled task slot is filled")?;
        let TaskRun {
            trials,
            mix,
            fault_trials,
            fault_slots,
            verdict_slots,
        } = run;
        let mut rewards = Vec::with_capacity(trials.len());
        for trial in trials {
            state = decision::score_step(state.0, state.1, state.2, trial.graded, trial.units)
                .context("invalid score transition")?;
            match trial.terminal {
                Terminal::Completed => terminals.completed += 1,
                Terminal::Ceiling => terminals.ceiling += 1,
                Terminal::AgentError => terminals.agent_error += 1,
                Terminal::Infra => terminals.infra += 1,
            }
            rewards.push(trial.reward);
            records.push(TrialRecord {
                task: id.to_owned(),
                graded: trial.graded,
                terminal: trial.terminal,
                wall_us: trial.wall_us,
                tool_calls: trial.detail.get("tool_calls").and_then(Value::as_u64),
                seed_sha256: trial
                    .detail
                    .get("seed_sha256")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                verdicts: slot_verdicts(&trial.detail),
            });
        }
        for (category, count) in &mix {
            *report::entry_counter(&mut receipt_mix, category) += *count;
        }
        run_verdict_slots += verdict_slots;
        run_fault_slots += fault_slots;
        run_fault_trials += fault_trials;
        let mean = rewards.iter().sum::<f64>() / k as f64;
        println!("{id:>24}  S={mean:.3}");
        // A harness fault is reported as its own line, never folded into `S`:
        // the trial and the slots it names are outcomes of the harness's own
        // process path, so a reader must see them beside the score rather than
        // inside it. The whole histogram is printed, so the line needs no
        // second classifier.
        let task_slots = verdict_slots + fault_slots;
        if fault_trials > 0 || fault_slots > 0 {
            let census = if mix.is_empty() {
                "no per-slot receipt".to_owned()
            } else {
                format!(
                    "slot census [{}]",
                    mix.iter()
                        .map(|(category, count)| format!("{category}={count}"))
                        .collect::<Vec<String>>()
                        .join(" ")
                )
            };
            println!(
                "{id:>24}  HARNESS FAULT: {fault_trials}/{k} trial(s) and {fault_slots} of {task_slots} slot(s) are instrument outcomes, not candidate verdicts; {census}"
            );
        }
        per_task.insert(id.into(), json!({"mean":mean,"rewards":rewards}));
    }
    let score = state.1 as f64 / (state.0 as f64 * 1_000_000.0);
    let selection = decision::selection_ready(false, frozen.is_some(), false, state.2 == 0, false);
    let mut receipt = json!({"schema":"intent.evaluation/2","job":"base","k":k,"S":score,
        "n_expected":expected,"missing":state.2,"terminal_mix":terminals,"per_task":per_task,
        "oracle_verdict_slots":run_verdict_slots,
        "oracle_harness_fault_slots":run_fault_slots,
        "oracle_harness_fault_trials":run_fault_trials,
        "oracle_fault_receipt_mix":receipt_mix,
        "suite":frozen.as_ref().map(|value| &value.name),"split":selected_split,
        "suite_version":frozen.as_ref().map(|value| &value.version),
        "strata":frozen.as_ref().map(|value| &value.strata),
        "suite_sha256":frozen.as_ref().map(suite::suite_sha256),
        "schedule_sha256":frozen.as_ref().map(|value| suite::schedule_sha256(value,selected_split,k)).transpose()?,
        "source_sha256":source_hash,"instrument_sha256":instrument_hash,"binary_sha256":binary_hash,
        "selection_eligible":selection,"selection_refusal":"served-model attestation, exposure and calibration evidence absent",
        "score_units":"millionths; each scheduled trial has weight one"});
    for (key, value) in contract_fields(&records, &terminals) {
        receipt[key] = value;
    }
    // The artifact is checked against its own contract BEFORE it is written, so
    // a field this writer failed to emit refuses the run by name here rather
    // than reaching a consumer that would read the absence as zero.
    let refusals = suite::verify_contract(&receipt).context("eval.json contract")?;
    receipt["contract_refusals"] = json!(refusals);
    std::fs::write(
        output.join("eval.json"),
        serde_json::to_vec_pretty(&receipt)?,
    )?;
    if !refusals.is_empty() {
        // Every refusal is printed, and it is printed BEFORE the score line so
        // the run's last line stays the score summary the tail-reading tools
        // already parse: an operator reads which contract fields this arm had
        // no evidence for without opening the artifact.
        println!(
            "contract: {}/{} fields measured, {} refused by name (no value defaulted)",
            suite::CONTRACT_FIELDS.len() - refusals.len(),
            suite::CONTRACT_FIELDS.len(),
            refusals.len()
        );
        for refusal in &refusals {
            println!("  {}: {}", refusal.field, refusal.reason);
        }
    }
    println!(
        "\nS = {score:.4}  ({}/{} trials, {} missing)",
        state.0 - state.2,
        expected,
        state.2
    );
    if run_fault_trials > 0 || run_fault_slots > 0 {
        println!(
            "harness faults: {run_fault_trials} trial(s) and {run_fault_slots} slot(s) are instrument outcomes, never candidate verdicts \
             ({run_verdict_slots} slot(s) are candidate verdicts)"
        );
    }
    if metadata_failure {
        bail!("one or more task metadata records failed; full schedule retained");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn execute_trial(
    task: &Path,
    base: &Path,
    id: &str,
    trial: usize,
    meta: &Value,
    model: Option<&str>,
    mock: Option<&str>,
    auth: bool,
) -> anyhow::Result<(u64, Terminal, bool, Value)> {
    let work = crate::evaluation::isolation::TrialWork::new()?;
    copy_dir(&task.join("seed"), work.as_path())?;
    // The seed bytes this trial starts from, digested with the canonical tree
    // hash BEFORE the session can mutate them: the within-arm half of
    // `paired_seeds`, recomputable by a reader from the trial row alone.
    let seed_sha256 = suite::hash_tree(work.as_path())?;
    let events = base.join("events.jsonl");
    let prompt = meta["prompt"].as_str().unwrap_or(id).to_string();
    match model {
        Some(model) if mock.is_some() => {
            crate::evaluation::isolation::preflight(work.as_path())?;
            let mut provider = providers::mock::MockProvider::from_fixture(Path::new(
                mock.expect("guarded mock"),
            ))?;
            // Harness contract: an evaluation trial measures what a session
            // does when tools execute, so it NAMES `sovereign` here, explicitly
            // and per invocation. It is never a default, never read back from a
            // record, and the name lives in this call site alone.
            drive_session(
                work.as_path(),
                &events,
                model,
                telos_agent::types::ApprovalMode::Sovereign,
                &format!("evaluation:{id}-t{trial}"),
                prompt,
                None,
                true,
                &mut provider,
            )?;
        }
        Some(model) => {
            let model_ref = providers::ModelRef::parse(model)?;
            let context = providers::EndpointCtx {
                google_project: std::env::var("GOOGLE_CLOUD_PROJECT").ok(),
                google_location: std::env::var("GOOGLE_CLOUD_LOCATION").ok(),
                xiaomi_base_url: std::env::var("XIAOMI_BASE_URL").ok(),
                gateway_base_url: None,
            };
            let auth = providers::credentials::ResolverOptIn {
                allow_auth_json: auth,
                intent_toml: None,
            };
            let (mut provider, provenance) =
                providers::openai_compat::OpenAiCompat::connect(&model_ref, &context, &auth)
                    .context("connect evaluation provider")?;
            crate::evaluation::isolation::preflight(work.as_path())?;
            // Harness contract: as above — an evaluation trial names
            // `sovereign` explicitly, per invocation, at this call site.
            drive_session(
                work.as_path(),
                &events,
                model,
                telos_agent::types::ApprovalMode::Sovereign,
                &format!("evaluation:{id}-t{trial}"),
                prompt,
                Some((model_ref.provider, provenance)),
                true,
                &mut provider,
            )?;
        }
        None => {
            let policy = Policy::from_script(&task.join("script.json"))?;
            // Harness contract: as above — a scripted evaluation trial names
            // `sovereign` explicitly, per invocation, at this call site.
            telos_agent::run_scripted_with_sandbox(
                work.as_path(),
                &events,
                id,
                trial as u64,
                policy.actions(),
                64,
                telos_agent::types::ApprovalMode::Sovereign,
                telos_agent::tools::sandbox::SandboxPolicy::Evaluation,
            )?;
        }
    }
    // ONE shared grading source: the retained snapshot whose bytes `patch_hash`
    // digests is also the tree BOTH grading branches execute. Grading the live
    // `work` directory would leave a window after the copy in which a mutation
    // could change the graded bytes without changing the digest, so the recorded
    // `patch_sha256` and the grade could name different bytes.
    let grading_source = base.join("patch");
    copy_dir(work.as_path(), &grading_source)?;
    // Same canonical helper as the suite membership digest (`suite::hash_tree`): the
    // retained patch and the frozen task content are hashed by ONE traversal, so a
    // reader cannot disagree with the writer.
    let patch_hash = suite::hash_tree(&grading_source)?;
    let (terminal, replay) = terminal::classify(&events)?;
    let transcript = telos_agent::transcript::Transcript::from_events(&replay.events);
    std::fs::write(
        base.join("transcript.json"),
        serde_json::to_vec_pretty(&transcript)?,
    )?;
    // The trial's own tool-call count, folded from the transcript the archive
    // already reads. Counted, not estimated: a trial that called no tool has a
    // real zero, and a trial with no transcript has none at all.
    let tool_calls = transcript
        .items
        .iter()
        .filter(|item| {
            matches!(
                item,
                telos_agent::transcript::TranscriptItem::ToolCall { .. }
            )
        })
        .count() as u64;
    if !matches!(terminal, Terminal::Completed | Terminal::Ceiling) {
        return Ok((
            0,
            terminal,
            false,
            json!({"error":"session is not gradeable","patch_sha256":patch_hash,
                "tool_calls":tool_calls,"seed_sha256":seed_sha256}),
        ));
    }
    let started = Instant::now();
    let (score, graded, detail) = if id.starts_with("ev") {
        match oracle::grade(task, &grading_source, oracle::GradeLimits::production()) {
            Ok(grade) => {
                let mut diagnostic = report::oracle_diagnostic(&grade);
                // Only a certified complete grade is an observed measurement.
                // A grader fault or a campaign-level total-deadline skip is
                // INCOMPLETE observation: the agent terminal stays authentic,
                // the denominator is preserved (the caller's `score_step`
                // advances `missing`), and the numerator contributes zero.
                if grade.status.is_complete() {
                    diagnostic["grading_status"] = json!("observed");
                    (
                        oracle::fixed_score_micros(grade.passed, grade.total)
                            .context("invalid oracle counts")? as u64,
                        true,
                        diagnostic,
                    )
                } else {
                    diagnostic["grading_status"] = json!(report::grading_label(&grade.status));
                    diagnostic["oracle_error"] = json!(report::oracle_error_text(&grade.status));
                    (0, false, diagnostic)
                }
            }
            // `grade` refused before any slot ran: an unknown task, a path that
            // is not a directory, or empty limits. Each is a host configuration
            // fault of the instrument, so the row is classed like every other
            // harness fault even though it carries no per-slot receipt.
            Err(error) => (
                0,
                false,
                json!({
                    "grading_status": "grader_fault",
                    "oracle_fault_class": report::GRADER_ERROR,
                    "oracle_verdict_slots": 0,
                    "oracle_harness_fault_slots": 0,
                    "oracle_status": format!("GraderFault: {error:#}"),
                    "oracle_error": format!("{error:#}"),
                }),
            ),
        }
    } else {
        match verify_legacy(task, &grading_source) {
            Ok(units) => (
                units,
                true,
                json!({"grading_status":"observed","oracle":"legacy shell fixture; report only"}),
            ),
            Err(error) => (
                0,
                false,
                json!({
                    "grading_status":"grader_fault",
                    "oracle_fault_class":report::GRADER_ERROR,
                    "oracle_error":format!("{error:#}"),
                    "oracle":"legacy shell fixture; report only",
                }),
            ),
        }
    };
    let mut detail = detail;
    detail["patch_sha256"] = json!(patch_hash);
    detail["tool_calls"] = json!(tool_calls);
    detail["seed_sha256"] = json!(seed_sha256);
    detail["grade_wall_ms"] = json!(started.elapsed().as_millis() as u64);
    Ok((score, terminal, graded, detail))
}

// The oracle diagnostic, its fault classes and the slot census moved to
// `suite_cmd/report.rs`; this module is the suite command and its trial
// execution, and calls into that classification as `report::`.
mod parallel;
mod report;
mod status;
use parallel::{run_task, TaskRun};

/// One scheduled trial's raw evidence, kept so every `eval.json` contract
/// field is a function of the per-trial rows the archive already writes and not
/// of a second tally that could drift from them.
struct TrialRecord {
    task: String,
    /// A certified complete grade; `false` is an incomplete observation, which
    /// the score counts as missing against the full denominator.
    graded: bool,
    terminal: Terminal,
    wall_us: u64,
    /// Tool calls in the trial's own transcript; absent when the trial never
    /// produced one, never zero.
    tool_calls: Option<u64>,
    /// The canonical tree digest of the seed bytes this trial started from,
    /// recorded before the session could mutate them.
    seed_sha256: Option<String>,
    /// One verdict per oracle slot, in receipt order.
    verdicts: Vec<TrialVerdict>,
}

/// One [`TrialVerdict`] per oracle slot, read from the trial's own per-slot
/// receipt. A `candidate_pass`/`candidate_fail` slot is a verdict about the
/// submission; every other slot category is an outcome of the harness's own
/// process path, which stays in the denominator as missing = 0 and is never a
/// verdict that the submission was wrong.
fn slot_verdicts(detail: &Value) -> Vec<TrialVerdict> {
    detail
        .get("oracle_fault_receipt")
        .and_then(Value::as_array)
        .map(|receipt| {
            receipt
                .iter()
                .filter_map(|slot| match slot.as_str() {
                    Some("candidate_pass") => Some(TrialVerdict::Pass),
                    Some("candidate_fail") => Some(TrialVerdict::Fail),
                    // An instrument slot is an observation the grader could not
                    // complete: full denominator, zero numerator.
                    Some(_) => Some(TrialVerdict::Destroyed),
                    None => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A contract field as the JSON the artifact carries: a bare value when it was
/// measured, a named refusal object when it was not.
fn wire(value: suite::ContractValue) -> Value {
    serde_json::to_value(value).expect("a contract value is plain JSON data")
}

/// The `eval.json` contract fields (`suite::CONTRACT_FIELDS`), each computed
/// from the run's evidence or refused by name.
///
/// A field this arm cannot evidence is NOT omitted and NOT zeroed: it carries
/// the [`suite::ContractValue::Refused`] naming the absent input, so a consumer
/// meets a refusal where it would otherwise have read a default
/// (`docs/TRUST.md` #15).
fn contract_fields(
    records: &[TrialRecord],
    terminals: &TerminalMix,
) -> serde_json::Map<String, Value> {
    let mut fields = serde_json::Map::new();

    // `m_t`: this process runs ONE arm and records no candidate pool. Emitting
    // `1` would make `delta_family`'s `a(m_t)` exactly 1.0 — no family-wise
    // widening — which is the `ctrl-w06-c-g1-family-delta` failure read as a
    // measurement.
    fields.insert(
        "m_candidates".into(),
        wire(suite::ContractValue::refused(
            "m_candidates",
            "the runner executes one evaluation arm and records no candidate pool; a(m_t) = 1 would read as no family-wise widening",
        )),
    );
    fields.insert(
        "delta_family".into(),
        wire(suite::ContractValue::refused(
            "delta_family",
            "an evaluation arm measures no incumbent/candidate delta, so delta_1 does not exist and a(m_t) * delta_1 cannot be formed",
        )),
    );
    // Exposure: no candidate edit is under evaluation here, so there is no
    // component census to count. `[]` would read as "nothing was left
    // unexercised", which is a claim about exposure this arm never observed.
    fields.insert(
        "fired".into(),
        wire(suite::ContractValue::refused(
            "fired",
            "no candidate edit is under evaluation in this arm, so no per-component execution census exists; an empty census would read as full exposure",
        )),
    );
    fields.insert(
        "unexercised".into(),
        wire(suite::ContractValue::refused(
            "unexercised",
            "derived from `fired`, which this arm refuses; an empty list would claim every component was exercised",
        )),
    );
    fields.insert("endpoints".into(), endpoints(records, terminals));
    fields.insert(
        "served_model".into(),
        wire(suite::ContractValue::refused(
            "served_model",
            "no served-model attestation exists: each trial records the REQUESTED route, and no provider response carries the served identity, so `verify_served_model` has nothing to compare",
        )),
    );
    fields.insert(
        "usage_semantics".into(),
        wire(suite::ContractValue::refused(
            "usage_semantics",
            "no usage figure is reported by this arm and no inclusion semantics is declared in the source: the `response` row carries token buckets but no `usage_semantics` field, so a consumer cannot compose input tokens without double counting",
        )),
    );
    // The within-arm fact IS measured, from the per-trial seed digests: every
    // trial of a task starts from the same frozen seed tree. Whether an
    // incumbent and a candidate arm share seeds is a cross-arm fact this
    // process never sees, so THAT is what the field refuses.
    fields.insert(
        "paired_seeds".into(),
        wire(suite::ContractValue::refused(
            "paired_seeds",
            format!(
                "one arm cannot attest incumbent/candidate seed pairing; within-arm pairing is measured from the per-trial `seed_sha256`: {}",
                within_arm_seeds(records)
            ),
        )),
    );

    // Censoring is measured, not declared: `time_censored` is a graded trial
    // that hit a ceiling, `destroyed` is every ungraded trial — the same count
    // the receipt reports as `missing`, so the two cannot disagree.
    let mut split = CensoredSplit::new(0, 0);
    for record in records {
        if record.graded {
            if record.terminal.is_ceiling() {
                split.time_censored += 1;
            }
        } else {
            split.destroyed += 1;
        }
    }
    fields.insert(
        "censored".into(),
        serde_json::to_value(split).expect("the censored split is plain JSON data"),
    );
    fields
}
/// What the per-trial seed digests show about within-arm pairing: how many
/// tasks ran, and the largest number of DISTINCT seed digests any one of them
/// saw. One distinct digest per task is the paired schedule; more than one
/// means the arm did not run its trials from one seed, and a task with no
/// digest at all is reported as unmeasured rather than as paired.
fn within_arm_seeds(records: &[TrialRecord]) -> String {
    let mut per_task: BTreeMap<&str, std::collections::BTreeSet<&str>> = BTreeMap::new();
    for record in records {
        if let Some(seed) = record.seed_sha256.as_deref() {
            per_task
                .entry(record.task.as_str())
                .or_default()
                .insert(seed);
        }
    }
    let measured = per_task.values().filter(|seeds| seeds.len() == 1).count();
    let widest = per_task
        .values()
        .map(|seeds| seeds.len())
        .max()
        .unwrap_or(0);
    format!(
        "{measured}/{} task(s) ran every trial from one seed digest (widest census {widest} digest(s))",
        per_task.len()
    )
}

/// The `endpoints` object: the two-endpoint split of the same run — correctness
/// over graded oracle verdicts, completion over the terminal mix — plus the two
/// resource endpoints.
fn endpoints(records: &[TrialRecord], terminals: &TerminalMix) -> Value {
    let verdicts: Vec<TrialVerdict> = records
        .iter()
        .flat_map(|record| record.verdicts.iter().copied())
        .collect();
    let correctness = match telos_agent::orchestrate::receipt::compute_correctness_rate(&verdicts) {
        Some(rate) => wire(suite::ContractValue::measured(json!(rate))),
        // No slot verdict anywhere in the run. 0.0 would read as "every graded
        // slot failed", a claim about the submission this arm never observed.
        None => wire(suite::ContractValue::refused(
            "endpoints.correctness_rate",
            "no trial produced an oracle slot verdict (`oracle_fault_receipt` absent on every trial), so no correctness rate was measured; 0.0 would read as no slot passing",
        )),
    };
    let wall: Vec<u64> = records.iter().map(|record| record.wall_us).collect();
    let calls: Vec<u64> = records
        .iter()
        .filter_map(|record| record.tool_calls)
        .collect();
    let endpoint = |measured: Option<u64>, absent: suite::ContractValue| match measured {
        Some(value) => json!(value),
        None => wire(absent),
    };
    json!({
        "correctness_rate": correctness,
        "terminal_mix": terminals,
        "ceiling_hits": terminals.ceiling,
        "p90_wall_us": endpoint(
            percentile(&wall, 90, 100),
            suite::ContractValue::refused(
                "endpoints.p90_wall_us",
                "no trial recorded a wall-clock measurement, so no percentile exists",
            ),
        ),
        "tool_calls_median": endpoint(
            median(&calls),
            suite::ContractValue::refused(
                "endpoints.tool_calls_median",
                "no trial recorded a tool-call count, so no median exists",
            ),
        ),
    })
}

/// Legacy fixture-only oracle. Frozen Evolve tasks use the Rust oracle.
/// The grader runs in the readonly `/work` sandbox: the graded directory is the
/// RETAINED snapshot (witnessed by the bind source in `/proc/self/mountinfo`,
/// not by same-bytes), the task's read-only assets are bound at `/grader` with
/// `TASK_DIR=/grader`, the 45 s bound is preserved inside the sandbox, and
/// `verify.sh` arrives on stdin (no `sh -c` size limit). Rust-oracle semantics
/// are untouched.
fn verify_legacy(task: &Path, grading_source: &Path) -> anyhow::Result<u64> {
    // The legacy shell grader runs in the SAME hermetic readonly sandbox as the
    // Rust oracle: `grading_command` binds the RETAINED snapshot at `/work`
    // read-only, so the grader cannot see the host tree that owns `--out` (no
    // enclosing repository) and cannot mutate the bytes being graded. The
    // `timeout --signal=KILL 45` bound is preserved INSIDE the sandbox. This is
    // the report-only legacy mock; Rust-oracle semantics are untouched.
    let script = std::fs::read_to_string(task.join("verify.sh"))?;
    // The script is fed on STDIN: `sh` reads it directly, so a large
    // `verify.sh` cannot hit `sh -c`'s `MAX_ARG_STRLEN` limit.
    let mut command = telos_agent::tools::sandbox::grading_command_with_assets(
        grading_source,
        task,
        "timeout",
        &["--signal=KILL", "45", "sh"],
    )
    .map_err(anyhow::Error::msg)?;
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn()?;
    {
        use std::io::Write as _;
        let mut stdin = child
            .stdin
            .take()
            .context("legacy grader stdin is unavailable")?;
        stdin.write_all(script.as_bytes())?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!(
            "legacy oracle failed or exceeded deadline: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let text = String::from_utf8(output.stdout)?;
    let rewards: Vec<_> = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("reward="))
        .collect();
    if rewards.len() != 1 {
        bail!("legacy oracle requires one reward record");
    }
    let reward: f64 = rewards[0].parse()?;
    if !reward.is_finite() || !(0.0..=1.0).contains(&reward) {
        bail!("invalid legacy reward");
    }
    Ok((reward * 1_000_000.0).round() as u64)
}

/// O(files + copied bytes); recursive traversal copies each regular file once.
/// Symlinks and special files refuse rather than escape the trial tree.
pub(crate) fn copy_dir(from: &Path, to: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(to)?;
    if !from.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_dir(&entry.path(), &to.join(entry.file_name()))?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name()))?;
        } else {
            bail!("non-regular trial file {}", entry.path().display());
        }
    }
    Ok(())
}

fn source_identity() -> anyhow::Result<String> {
    Ok(env!("INTENT_SOURCE_SHA256").into())
}

fn instrument_identity() -> anyhow::Result<String> {
    Ok(env!("INTENT_INSTRUMENT_SHA256").into())
}

/// The identity of the binary that is actually running, read once per process.
///
/// A rebuild replaces the path but not the inode this process executes, so a run
/// that reads `current_exe()` mid-flight can fail `ENOENT` on `.../telos-runtime
/// (deleted)`. `/proc/self/exe` resolves to the executing inode and survives the
/// relink, and the once-per-process cache means the first read wins: the hash
/// names the binary that produced the evidence, never whatever now sits at the
/// path (`docs/DIRECTION.md` "measured ≠ landed").
fn binary_identity() -> anyhow::Result<String> {
    static BINARY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if let Some(hash) = BINARY.get() {
        return Ok(hash.clone());
    }
    let hash = telos_core::store::hash::sha256_hex(&exe_bytes()?);
    let _ = BINARY.set(hash.clone());
    Ok(hash)
}

fn exe_bytes() -> anyhow::Result<Vec<u8>> {
    #[cfg(target_os = "linux")]
    if let Ok(bytes) = std::fs::read("/proc/self/exe") {
        return Ok(bytes);
    }
    Ok(std::fs::read(std::env::current_exe()?)?)
}

#[cfg(test)]
mod contract_emit_tests {
    use super::*;

    fn record(
        graded: bool,
        terminal: Terminal,
        wall_us: u64,
        tool_calls: Option<u64>,
        verdicts: &[TrialVerdict],
    ) -> TrialRecord {
        TrialRecord {
            task: "ev01".into(),
            graded,
            terminal,
            wall_us,
            tool_calls,
            seed_sha256: Some("sha256:seed".into()),
            verdicts: verdicts.to_vec(),
        }
    }

    /// One completed trial with two passing and one failing oracle slot, one
    /// ceiling-cancelled trial that still passed, and one destroyed trial.
    fn records() -> Vec<TrialRecord> {
        vec![
            record(
                true,
                Terminal::Completed,
                1_000,
                Some(4),
                &[TrialVerdict::Pass, TrialVerdict::Pass, TrialVerdict::Fail],
            ),
            record(
                true,
                Terminal::Ceiling,
                9_000,
                Some(6),
                &[TrialVerdict::Pass],
            ),
            record(false, Terminal::Infra, 3_000, None, &[]),
        ]
    }

    fn terminals() -> TerminalMix {
        TerminalMix {
            completed: 1,
            ceiling: 1,
            agent_error: 0,
            infra: 1,
        }
    }

    fn artifact(fields: serde_json::Map<String, Value>) -> Value {
        Value::Object(fields)
    }

    #[test]
    fn the_writer_emits_every_contract_field() {
        let complete = artifact(contract_fields(&records(), &terminals()));
        for field in suite::CONTRACT_FIELDS {
            let value = suite::contract_field(&complete, field)
                .unwrap_or_else(|error| panic!("{field} absent from the writer: {error:#}"));
            assert!(
                !value.is_null(),
                "{field} is null; a null is how a missing field reads as a default"
            );
        }
        let refusals =
            suite::verify_contract(&complete).expect("the writer's own artifact verifies");
        // Every refusal is the field's own value: a field is never answered
        // with another field's refusal.
        for refusal in &refusals {
            assert_eq!(
                suite::contract_field(&complete, &refusal.field).expect("present"),
                &json!({"field": refusal.field, "reason": refusal.reason}),
                "{}: the refusal must be this field's own value",
                refusal.field
            );
        }
    }

    #[test]
    fn measured_fields_come_from_the_trial_records() {
        let fields = contract_fields(&records(), &terminals());
        let eval = artifact(fields);
        // correctness_rate = 3 passing slots / 4 verdict-bearing slots; the
        // ceiling-cancelled trial that passed still counts (ctrl-w06-c-g3).
        assert_eq!(
            suite::contract_field(&eval, "endpoints.correctness_rate").expect("rate"),
            &json!(0.75)
        );
        assert_eq!(
            suite::contract_field(&eval, "endpoints.ceiling_hits").expect("ceiling hits"),
            &json!(1)
        );
        // Nearest rank over [1000, 9000, 3000] us: ceil(0.9 * 3) = 3 -> 9000.
        assert_eq!(
            suite::contract_field(&eval, "endpoints.p90_wall_us").expect("p90"),
            &json!(9_000)
        );
        // Median over the two trials that produced a transcript; an even count
        // takes the lower middle, so the median is an observed value (4), never
        // a half-sample average dressed as one.
        assert_eq!(
            suite::contract_field(&eval, "endpoints.tool_calls_median").expect("median"),
            &json!(4)
        );
        assert_eq!(
            suite::contract_field(&eval, "censored").expect("censored"),
            &json!({"time_censored": 1, "destroyed": 1})
        );
        // The same destroyed count the receipt reports as `missing`.
        let destroyed = eval["censored"]["destroyed"].as_u64().expect("destroyed");
        assert_eq!(
            destroyed,
            records().iter().filter(|r| !r.graded).count() as u64
        );
    }

    /// The control `ctrl-w06-c-evaljson-missing-field`: the writer still
    /// COMPUTES `usage_semantics`; dropping it from the artifact must redden
    /// the refusal, by name, rather than reading as a zero.
    #[test]
    fn a_dropped_usage_semantics_refuses_by_name() {
        // Baseline: the writer emits the field, as its own named refusal.
        let emitted = artifact(contract_fields(&records(), &terminals()));
        let value = suite::contract_field(&emitted, "usage_semantics")
            .unwrap_or_else(|error| panic!("usage_semantics is absent from the writer: {error:#}"))
            .clone();
        assert_eq!(
            value["field"],
            json!("usage_semantics"),
            "usage_semantics must be present as its own refusal: {value}"
        );

        // The mutation under test, applied to the writer's own field map: the
        // value above stays computed, the key does not survive the write.
        let mut dropped = contract_fields(&records(), &terminals());
        assert!(
            dropped.remove("usage_semantics").is_some(),
            "usage_semantics: the writer must compute the value it writes"
        );
        let error =
            suite::verify_contract(&artifact(dropped)).expect_err("a dropped field refuses");
        let message = format!("{error:#}");
        assert!(
            message.contains("usage_semantics") && message.contains("never default to zero"),
            "the refusal MUST name the field and the boundary, got: {message}"
        );
    }

    #[test]
    fn an_arm_with_no_oracle_verdicts_refuses_the_correctness_rate() {
        // Every trial destroyed: there is no correctness measurement, and 0.0
        // would read as "nothing passed".
        let fields = contract_fields(&[], &terminals());
        let rate = suite::contract_field(&artifact(fields), "endpoints.correctness_rate")
            .expect("the field is present")
            .clone();
        assert!(rate.is_object(), "a refused rate is not a number: {rate}");
        assert_eq!(rate["field"], json!("endpoints.correctness_rate"));
        assert!(
            rate["reason"].as_str().expect("reason").contains("0.0"),
            "the refusal names the default it refuses: {rate}"
        );
    }

    #[test]
    fn an_arm_with_no_tool_calls_refuses_the_median() {
        let bare = vec![record(
            true,
            Terminal::Completed,
            10,
            None,
            &[TrialVerdict::Pass],
        )];
        let eval = artifact(contract_fields(&bare, &TerminalMix::default()));
        let median_field = suite::contract_field(&eval, "endpoints.tool_calls_median")
            .expect("present")
            .clone();
        assert_eq!(median_field["field"], json!("endpoints.tool_calls_median"));
        // A trial with no transcript contributes no sample; it is never a zero.
        assert_ne!(median_field, json!(0));
    }

    #[test]
    fn exposure_and_drift_fields_refuse_rather_than_read_as_a_measurement() {
        let eval = artifact(contract_fields(&records(), &terminals()));
        for field in ["m_candidates", "delta_family", "fired", "unexercised"] {
            let value = suite::contract_field(&eval, field).expect("present");
            assert!(
                value.is_object(),
                "{field} MUST NOT be a bare number: {value}"
            );
            assert_eq!(value["field"], json!(field), "{field} names itself");
            assert!(
                !value["reason"].as_str().expect("reason").trim().is_empty(),
                "{field} MUST name why"
            );
        }
        // `unexercised: []` is the dangerous default: it reads as full exposure.
        assert_ne!(
            suite::contract_field(&eval, "unexercised").expect("present"),
            &json!([])
        );
    }

    #[test]
    fn slot_receipts_become_verdicts_and_instrument_slots_stay_in_the_denominator() {
        let detail = json!({"oracle_fault_receipt": [
            "candidate_pass", "candidate_fail", "worker_lost", "sandbox_refused", "unobserved"
        ]});
        assert_eq!(
            slot_verdicts(&detail),
            vec![
                TrialVerdict::Pass,
                TrialVerdict::Fail,
                TrialVerdict::Destroyed,
                TrialVerdict::Destroyed,
                TrialVerdict::Destroyed
            ]
        );
        // 1 pass / 5 slots: an instrument loss is missing = 0, not a failure of
        // the submission, and it keeps the full denominator.
        assert_eq!(
            telos_agent::orchestrate::receipt::compute_correctness_rate(&slot_verdicts(&detail)),
            Some(0.2)
        );
        // A trial with no receipt contributes no slot at all.
        assert!(slot_verdicts(&json!({"error": "task metadata"})).is_empty());
    }

    /// A scriptless suite with no model is refused by name before a trial is
    /// scheduled — a missing trial scored `0.0` is an absence read as a score. With a
    /// model there is nothing to refuse (the live path needs no script).
    #[test]
    fn a_scriptless_suite_without_a_model_is_refused_by_name() {
        let dirs = vec![
            PathBuf::from("/nonexistent/ev01"),
            PathBuf::from("/nonexistent/ev02"),
        ];
        assert_eq!(
            first_scriptless_without_model(&dirs, None),
            Some(PathBuf::from("/nonexistent/ev01"))
        );
        assert_eq!(
            first_scriptless_without_model(&dirs, Some("openrouter/stealth/space-bunny-alpha")),
            None,
            "a live run needs no recorded script"
        );
    }
}
