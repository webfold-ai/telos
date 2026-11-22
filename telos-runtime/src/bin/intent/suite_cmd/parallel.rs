//! One task's trial loop, split from `suite_cmd.rs` at the 1200-line cap.
//!
//! `run_task` is the unit the bounded pool in `suite_cmd::run` schedules: every
//! trial of one task, in order, writing each trial's `result.json` and returning
//! the raw evidence the serial fold accumulates. It is disjoint per task — it
//! touches only `output/<id>/trial_<k>/` — which is what makes the pool safe.
use super::*;

/// One graded trial's contribution to a task, returned from the pool so `run` can
/// accumulate it in schedule order rather than in completion order.
pub(super) struct TrialDone {
    pub(super) reward: f64,
    pub(super) units: u64,
    pub(super) terminal: Terminal,
    pub(super) graded: bool,
    pub(super) detail: Value,
    pub(super) wall_us: u64,
}

/// Every trial of one task plus the task's own slot census, so the serial fold
/// needs no mutable state shared between tasks.
pub(super) struct TaskRun {
    pub(super) trials: Vec<TrialDone>,
    pub(super) mix: BTreeMap<String, u32>,
    pub(super) fault_trials: u32,
    pub(super) fault_slots: u32,
    pub(super) verdict_slots: u32,
}

/// Run every trial of one task and write each trial's `result.json`. Disjoint from
/// every other task — it touches only `output/<id>/trial_<k>/` — which is why tasks
/// may run concurrently without interleaving two trials' evidence.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_task(
    task_dir: &Path,
    id: &str,
    meta: &anyhow::Result<Value>,
    output: &Path,
    k: usize,
    model: Option<&str>,
    mock: Option<&str>,
    auth: bool,
    used_model: &str,
    source_hash: &str,
    instrument_hash: &str,
    binary_hash: &str,
) -> anyhow::Result<TaskRun> {
    let mut run = TaskRun {
        trials: Vec::with_capacity(k),
        mix: BTreeMap::new(),
        fault_trials: 0,
        fault_slots: 0,
        verdict_slots: 0,
    };
    for trial in 0..k {
        let base = output.join(id).join(format!("trial_{trial}"));
        std::fs::create_dir_all(&base)?;
        let started = Instant::now();
        let outcome = match meta {
            Ok(meta) => execute_trial(task_dir, &base, id, trial, meta, model, mock, auth),
            Err(error) => Err(anyhow::anyhow!("task metadata: {error:#}")),
        };
        let (units, terminal, graded, detail) = match outcome {
            Ok(result) => result,
            Err(error) => (
                0,
                Terminal::Infra,
                false,
                json!({"error": format!("{error:#}")}),
            ),
        };
        let reward = units as f64 / 1_000_000.0;
        // Census the slot categories the oracle wrote. A trial with no receipt was
        // not routed to the Rust oracle (a legacy fixture or an early refusal), so
        // it contributes no slots; the classification itself happens once, in
        // `oracle_diagnostic`, and this loop only tallies what it wrote.
        if let Some(receipt) = detail.get("oracle_fault_receipt").and_then(Value::as_array) {
            for entry in receipt.iter().filter_map(Value::as_str) {
                *report::entry_counter(&mut run.mix, entry) += 1;
            }
        }
        run.verdict_slots += detail
            .get("oracle_verdict_slots")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        run.fault_slots += detail
            .get("oracle_harness_fault_slots")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        // A trial can be a harness fault with NO slot to count: `grade` refused
        // before the denominator existed. The trial-level class is counted
        // separately, so a run of grader faults cannot read as a run with none.
        if let Some(class) = detail.get("oracle_fault_class").and_then(Value::as_str) {
            if report::is_fault_class(class) {
                run.fault_trials += 1;
            }
        }
        // One clock read per trial: `wall_ms` is the same measurement as
        // `p90_wall_us`, truncated, so the two cannot disagree.
        let wall_us = started.elapsed().as_micros() as u64;
        let mut result = json!({"schema":"intent.trial/2", "task":id,"trial":trial,"reward":reward,
            "reward_millionths":units,"graded":graded,"terminal":terminal,"model":used_model,
            "wall_ms":wall_us / 1000,"source_sha256":source_hash,
            "instrument_sha256":instrument_hash,"binary_sha256":binary_hash});
        for (key, value) in detail.as_object().context("trial detail is an object")? {
            result[key] = value.clone();
        }
        std::fs::write(
            base.join("result.json"),
            serde_json::to_vec_pretty(&result)?,
        )?;
        run.trials.push(TrialDone {
            reward,
            units,
            terminal,
            graded,
            detail,
            wall_us,
        });
    }
    Ok(run)
}
