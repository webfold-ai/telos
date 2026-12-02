//! `telos-runtime run status <OUT_DIR> [--json]` — the typed state of a run archive.
//!
//! The archive is the one `suite_cmd::run` writes: `eval.json` when the run
//! finished, and one `result.json` per scheduled trial under
//! `<OUT_DIR>/<task>/trial_<k>/` while it is in flight (`suite_cmd/parallel.rs`).
//! This reader walks exactly that layout and reuses the row shapes it finds:
//! `Terminal` and `TerminalMix` are deserialized through their own `Deserialize`
//! impls, so the terminal census here cannot spell a terminal the writer never
//! emits, and `contract_refusals` is read as `Vec<suite::FieldRefusal>`, the type
//! the writer serialized. No second schema is introduced here.
//!
//! **Absence refuses; it is never a zero.** A missing `OUT_DIR` names itself and
//! exits non-zero. So does a directory that holds neither `eval.json` nor one
//! readable trial row — an empty directory is not a run that scored zero, it is
//! not a run. A trial row that cannot be read is named beside the state it
//! withheld (`Phase::Degraded`) rather than skipped, because a skipped row is an
//! absent trial counted as an executed one. `S` is printed only when `eval.json`
//! carries it; an `eval.json` without `S` refuses by name rather than printing
//! `0.0000`.
use crate::evaluation::suite::{self, FieldRefusal};
use crate::fail_usage;
use anyhow::{bail, Context};
use telos_core::eval::{Terminal, TerminalMix};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The run-state schema of this reader's own JSON object. Named so a consumer
/// never has to guess whether a state object came from `run` or from here.
const STATUS_SCHEMA: &str = "intent.run-status/1";

/// Which state the archive is in, as the word both renderings carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// `eval.json` is present: the run finished and this is its recorded state.
    Finished,
    /// No `eval.json`, and at least one trial row has been written: the run is
    /// in flight and what follows is a partial census, never a score.
    Running,
    /// At least one trial row was present but unreadable. The counts below omit
    /// those rows and say so; the rows are named in full.
    Degraded,
}

impl Phase {
    fn as_str(self) -> &'static str {
        match self {
            Phase::Finished => "finished",
            Phase::Running => "running",
            Phase::Degraded => "degraded",
        }
    }
}

/// One trial row that was present but could not be read: its path and why.
#[derive(Debug)]
struct Unreadable {
    path: PathBuf,
    reason: String,
}

/// One task under `OUT_DIR` and the trial indices it has written.
#[derive(Debug)]
struct TaskState {
    id: String,
    trials: Vec<u64>,
}

/// The `eval.json` summary, read through the writer's own shapes.
#[derive(Debug)]
struct EvalState {
    score: f64,
    missing: u64,
    k: Option<u64>,
    n_expected: Option<u64>,
    refusals: Vec<FieldRefusal>,
}

/// The whole typed state of one archive.
#[derive(Debug)]
struct RunState {
    out_dir: PathBuf,
    tasks: Vec<TaskState>,
    trials_executed: usize,
    mix: TerminalMix,
    graded: usize,
    unreadable: Vec<Unreadable>,
    eval: Option<EvalState>,
}

impl RunState {
    fn phase(&self) -> Phase {
        if !self.unreadable.is_empty() {
            return Phase::Degraded;
        }
        match self.eval {
            Some(_) => Phase::Finished,
            None => Phase::Running,
        }
    }

    /// The one JSON object `--json` prints. Every count is the census of the
    /// rows actually read; `eval` is `null` until the run wrote `eval.json`, and
    /// a null `eval` is not a score of zero.
    fn to_json(&self) -> Value {
        json!({
            "schema": STATUS_SCHEMA,
            "out_dir": self.out_dir.display().to_string(),
            "state": self.phase().as_str(),
            "tasks": self.tasks.iter().map(|task| json!({
                "id": task.id,
                "trials": task.trials,
            })).collect::<Vec<Value>>(),
            "tasks_seen": self.tasks.len(),
            "trials_executed": self.trials_executed,
            "terminal_mix": self.mix,
            "graded": self.graded,
            "ungraded": self.trials_executed - self.graded,
            "unreadable_rows": self.unreadable.iter().map(|row| json!({
                "path": row.path.display().to_string(),
                "reason": row.reason,
            })).collect::<Vec<Value>>(),
            "eval": self.eval.as_ref().map(|eval| json!({
                "S": eval.score,
                "missing": eval.missing,
                "k": eval.k,
                "n_expected": eval.n_expected,
                "contract_refusals": eval.refusals,
            })),
        })
    }

    /// The human rendering. Reads the same numbers as [`RunState::to_json`]; a
    /// run with no `eval.json` prints the absence of the score, never a zero.
    fn print_human(&self) {
        println!(
            "run {}  state={}",
            self.out_dir.display(),
            self.phase().as_str()
        );
        println!(
            "  tasks seen: {}   trials executed: {}   graded: {}   ungraded: {}",
            self.tasks.len(),
            self.trials_executed,
            self.graded,
            self.trials_executed - self.graded
        );
        // The whole census, every time, so a zero in one category is visibly a
        // zero and not an omission.
        println!(
            "  terminal mix: completed={} ceiling={} agent_error={} infra={}",
            self.mix.completed, self.mix.ceiling, self.mix.agent_error, self.mix.infra
        );
        for task in &self.tasks {
            println!(
                "    {:>24}  trial(s) {}",
                task.id,
                task.trials
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<String>>()
                    .join(",")
            );
        }
        for row in &self.unreadable {
            println!(
                "    UNREADABLE TRIAL ROW: {} ({}) — excluded from every count above",
                row.path.display(),
                row.reason
            );
        }
        match &self.eval {
            None => {
                println!("  S: absent — eval.json is not written yet; a run in flight has no score")
            }
            Some(eval) => {
                let mut parts = vec![format!("S = {:.4}", eval.score)];
                if let Some(k) = eval.k {
                    parts.push(format!("k = {k}"));
                }
                if let Some(expected) = eval.n_expected {
                    parts.push(format!("n_expected = {expected}"));
                }
                parts.push(format!("missing = {}", eval.missing));
                println!("  {}", parts.join("   "));
                // Same wording the writer prints, from the writer's own refusal
                // list: `docs/TRUST.md` #15, a refused field is named and never
                // defaulted.
                println!(
                    "  contract: {}/{} fields measured, {} refused by name (no value defaulted)",
                    suite::CONTRACT_FIELDS.len() - eval.refusals.len(),
                    suite::CONTRACT_FIELDS.len(),
                    eval.refusals.len()
                );
                for refusal in &eval.refusals {
                    println!("    {}: {}", refusal.field, refusal.reason);
                }
            }
        }
    }
}

/// `telos-runtime run status <OUT_DIR> [--json]`. Returns the process exit code.
///
/// Usage faults exit [`exit::USAGE`](telos_agent::types::exit::USAGE); a refusal
/// on the archive itself is an `Err`, which the `run` dispatch turns into a
/// non-zero exit after printing the refusal by name.
pub(super) fn run(args: &[String]) -> anyhow::Result<()> {
    let (out_dir, as_json) = parse(args)?;
    let state = read(&out_dir)?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&state.to_json())?);
    } else {
        state.print_human();
    }
    Ok(())
}

/// Parse `status`'s own argv. Exactly one positional, the archive directory;
/// `--json` is the only flag. Everything else is a usage error by name, before
/// any file is read.
fn parse(args: &[String]) -> anyhow::Result<(PathBuf, bool)> {
    let mut out_dir: Option<String> = None;
    let mut as_json = false;
    for arg in args {
        if arg == "--json" {
            as_json = true;
        } else if arg.starts_with('-') {
            fail_usage(&format!("unknown argument {arg}"));
        } else if out_dir.is_some() {
            fail_usage(&format!(
                "unexpected argument {arg}; `telos-runtime run status` takes one OUT_DIR"
            ));
        } else {
            out_dir = Some(arg.clone());
        }
    }
    let Some(out_dir) = out_dir else {
        fail_usage("`telos-runtime run status` requires <OUT_DIR>");
    };
    Ok((PathBuf::from(out_dir), as_json))
}

/// Read the archive at `out_dir` into one typed state.
///
/// Refuses by name — never an empty state — when `out_dir` does not exist, is not
/// a directory, or holds neither an `eval.json` nor one readable trial row.
fn read(out_dir: &Path) -> anyhow::Result<RunState> {
    if !out_dir.exists() {
        bail!(
            "{}: no such run directory; a run that was never written has no state to report, and an absent run is not a zero-scoring run",
            out_dir.display()
        );
    }
    if !out_dir.is_dir() {
        bail!(
            "{}: not a directory; `telos-runtime run status` reads a run archive directory",
            out_dir.display()
        );
    }
    let eval = match out_dir.join("eval.json").is_file() {
        true => Some(read_eval(&out_dir.join("eval.json"))?),
        false => None,
    };
    let mut state = RunState {
        out_dir: out_dir.to_path_buf(),
        tasks: Vec::new(),
        trials_executed: 0,
        mix: TerminalMix::default(),
        graded: 0,
        unreadable: Vec::new(),
        eval,
    };
    read_trials(out_dir, &mut state)?;
    if state.trials_executed == 0 && state.unreadable.is_empty() {
        bail!(
            "{}: holds neither eval.json nor a <task>/trial_<k>/result.json row; \
             this directory is not a run, and an absent run is not a zero-scoring run",
            out_dir.display()
        );
    }
    Ok(state)
}

/// Walk `<OUT_DIR>/<task>/trial_<k>/result.json` in `(task, trial)` order and
/// fold every readable row into the census. A trial directory with no row yet is
/// a trial in flight, not an unreadable row; a row that is there but will not
/// parse is named and excluded.
fn read_trials(out_dir: &Path, state: &mut RunState) -> anyhow::Result<()> {
    let mut task_dirs: Vec<PathBuf> = std::fs::read_dir(out_dir)
        .with_context(|| format!("read {}", out_dir.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<PathBuf>, std::io::Error>>()?
        .into_iter()
        .filter(|path| path.is_dir())
        .collect();
    task_dirs.sort();
    for task_dir in task_dirs {
        let id = task_dir
            .file_name()
            .and_then(|name| name.to_str())
            .context("non-UTF8 task directory name")?
            .to_owned();
        let mut trial_dirs: Vec<PathBuf> = std::fs::read_dir(&task_dir)
            .with_context(|| format!("read {}", task_dir.display()))?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<PathBuf>, std::io::Error>>()?
            .into_iter()
            .filter(|path| path.is_dir())
            .filter(|dir| dir.join("result.json").is_file())
            .collect();
        trial_dirs.sort();
        let mut task = TaskState {
            id: id.clone(),
            trials: Vec::new(),
        };
        for trial_dir in trial_dirs {
            let row = trial_dir.join("result.json");
            match read_row(&row) {
                Ok((index, terminal, graded)) => {
                    match terminal {
                        Terminal::Completed => state.mix.completed += 1,
                        Terminal::Ceiling => state.mix.ceiling += 1,
                        Terminal::AgentError => state.mix.agent_error += 1,
                        Terminal::Infra => state.mix.infra += 1,
                    }
                    if graded {
                        state.graded += 1;
                    }
                    state.trials_executed += 1;
                    task.trials.push(index);
                }
                Err(reason) => state.unreadable.push(Unreadable { path: row, reason }),
            }
        }
        if !task.trials.is_empty() {
            task.trials.sort_unstable();
            state.tasks.push(task);
        }
    }
    Ok(())
}

/// One trial row: its index, its terminal and whether it was graded.
///
/// `Terminal` is deserialized through its own `Deserialize` impl, so an unknown
/// terminal word is refused here instead of being folded into some default
/// census. Every refusal names the row path and the reason.
fn read_row(path: &Path) -> Result<(u64, Terminal, bool), String> {
    let value: Value =
        serde_json::from_slice(&std::fs::read(path).map_err(|error| format!("read: {error}"))?)
            .map_err(|error| format!("parse: {error}"))?;
    let index = value["trial"]
        .as_u64()
        .ok_or_else(|| "result.json carries no trial index".to_owned())?;
    let terminal: Terminal = serde_json::from_value(value["terminal"].clone())
        .map_err(|error| format!("unknown or absent terminal: {error}"))?;
    let graded = value["graded"]
        .as_bool()
        .ok_or_else(|| "result.json carries no `graded` flag".to_owned())?;
    Ok((index, terminal, graded))
}

/// The `eval.json` summary, read through the writer's own types.
///
/// `S` and `missing` are required and refuse by name when absent: an `eval.json`
/// without them is not an artifact this writer produced, and printing `0.0000`
/// for it would turn a refusal into a score. `k` and `n_expected` are reported
/// only when the artifact carries them.
fn read_eval(path: &Path) -> anyhow::Result<EvalState> {
    let value: Value = serde_json::from_slice(
        &std::fs::read(path).with_context(|| format!("read {}", path.display()))?,
    )
    .with_context(|| format!("parse {}", path.display()))?;
    let score = value["S"].as_f64().with_context(|| {
        format!(
            "{}: `S` is absent; a score that was never written MUST refuse, never print 0.0000",
            path.display()
        )
    })?;
    let missing = value["missing"].as_u64().with_context(|| {
        format!(
            "{}: `missing` is absent; the trial denominator MUST refuse, never print 0",
            path.display()
        )
    })?;
    let refusals: Vec<FieldRefusal> =
        serde_json::from_value(value.get("contract_refusals").cloned().with_context(|| {
            format!(
                "{}: `contract_refusals` is absent; the contract's refusals MUST refuse, \
                 never print an empty list that reads as every field measured",
                path.display()
            )
        })?)
        .with_context(|| format!("{}: `contract_refusals`", path.display()))?;
    Ok(EvalState {
        score,
        missing,
        k: value["k"].as_u64(),
        n_expected: value["n_expected"].as_u64(),
        refusals,
    })
}

#[cfg(test)]
mod status_tests {
    use super::*;

    /// A run archive holding two tasks: `ev01` with two completed, graded
    /// trials, and `ev02` with one ceiling trial and one row that will not parse.
    /// The row shapes are the writer's own (`suite_cmd/parallel.rs`).
    fn archive(root: &Path) {
        let write = |path: PathBuf, value: Value| {
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
            std::fs::write(path, serde_json::to_vec_pretty(&value).expect("json")).expect("write");
        };
        let row = |task: &str, trial: u64, terminal: &str, graded: bool| {
            json!({"schema":"intent.trial/2","task":task,"trial":trial,
                "reward":1.0,"reward_millionths":1_000_000,"graded":graded,
                "terminal":terminal,"model":"script/recorded","wall_ms":8})
        };
        write(
            root.join("ev01/trial_0/result.json"),
            row("ev01", 0, "completed", true),
        );
        write(
            root.join("ev01/trial_1/result.json"),
            row("ev01", 1, "completed", true),
        );
        write(
            root.join("ev02/trial_0/result.json"),
            row("ev02", 0, "ceiling", true),
        );
        write(
            root.join("ev02/trial_1/result.json"),
            json!({"task":"ev02"}),
        );
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("intent-run-status-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch");
        dir
    }

    #[test]
    fn an_in_flight_run_reports_its_partial_census_and_no_score() {
        let dir = scratch("in-flight");
        archive(&dir);
        let state = read(&dir).expect("the archive is readable");
        assert_eq!(state.phase(), Phase::Degraded, "one row is unreadable");
        assert_eq!(state.tasks_seen_count(), 2);
        assert_eq!(state.trials_executed, 3, "the unreadable row is excluded");
        // All THREE readable rows are graded. `parallel.rs` grades a `ceiling`
        // trial like any other gradeable terminal — only `agent_error`/`infra`
        // return early with `graded:false` — so the ceiling row is graded and
        // the census must count it. The one row that is NOT graded is the torn
        // one, and it is excluded from the census entirely rather than counted
        // as ungraded.
        assert_eq!(
            state.graded, 3,
            "every readable row is graded, the torn row is excluded"
        );
        assert_eq!(state.mix.completed, 2);
        assert_eq!(state.mix.ceiling, 1);
        assert_eq!(state.mix.infra, 0);
        assert_eq!(state.unreadable.len(), 1);
        // No `eval.json`: the state is a census and the score is absent, never 0.
        let json = state.to_json();
        assert_eq!(json["state"], json!("degraded"));
        assert!(
            json["eval"].is_null(),
            "an unfinished run has no eval object"
        );
        assert!(state.eval.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    impl RunState {
        /// Task count, used by the tests only.
        fn tasks_seen_count(&self) -> usize {
            self.tasks.len()
        }
    }

    #[test]
    fn a_finished_run_reports_s_and_the_refusals_eval_json_recorded() {
        let dir = scratch("finished");
        archive(&dir);
        let eval = json!({"schema":"intent.evaluation/2","job":"base","k":2,"S":0.75,
            "n_expected":4,"missing":1,"terminal_mix":TerminalMix::default(),
            "contract_refusals":[{"field":"m_candidates","reason":"one arm records no pool"}]});
        std::fs::write(
            dir.join("eval.json"),
            serde_json::to_vec_pretty(&eval).expect("json"),
        )
        .expect("write");
        let state = read(&dir).expect("the archive is readable");
        // The unreadable row still degrades the state; the recorded score is
        // reported as what `eval.json` says, which is not this reader's census.
        assert_eq!(state.phase(), Phase::Degraded);
        let json = state.to_json();
        assert_eq!(json["eval"]["S"], json!(0.75));
        assert_eq!(json["eval"]["missing"], json!(1));
        assert_eq!(json["eval"]["k"], json!(2));
        assert_eq!(
            json["eval"]["contract_refusals"][0]["field"],
            json!("m_candidates")
        );
        assert_eq!(
            json["eval"]["contract_refusals"][0]["reason"],
            json!("one arm records no pool")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_clean_finished_run_reads_finished_and_carries_the_terminal_mix() {
        let dir = scratch("clean");
        archive(&dir);
        std::fs::remove_file(dir.join("ev02/trial_1/result.json")).expect("drop the torn row");
        std::fs::write(
            dir.join("eval.json"),
            serde_json::to_vec_pretty(&json!({"k":2,"S":0.0,"missing":0,
                "contract_refusals":[]}))
            .expect("json"),
        )
        .expect("write");
        let state = read(&dir).expect("the archive is readable");
        assert_eq!(state.phase(), Phase::Finished);
        assert_eq!(state.unreadable.len(), 0);
        let json = state.to_json();
        assert_eq!(json["terminal_mix"]["completed"], json!(2));
        assert_eq!(json["terminal_mix"]["ceiling"], json!(1));
        assert_eq!(json["schema"], json!(STATUS_SCHEMA));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The refusal the whole surface exists for: an absent run is not a
    /// zero-scoring run, and neither is a directory that holds no run at all.
    #[test]
    fn an_absent_or_empty_archive_refuses_by_name() {
        let dir = scratch("absent");
        let missing = dir.join("never-written");
        let error = format!("{:#}", read(&missing).expect_err("an absent run refuses"));
        assert!(
            error.contains("never-written") && error.contains("not a zero-scoring run"),
            "the refusal names the directory and the boundary, got: {error}"
        );

        let empty = dir.join("empty");
        std::fs::create_dir_all(&empty).expect("mkdir");
        let error = format!("{:#}", read(&empty).expect_err("an empty dir is not a run"));
        assert!(
            error.contains("eval.json") && error.contains("not a zero-scoring run"),
            "an empty directory refuses as an absent run, got: {error}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The other direction of the same boundary: an `eval.json` that carries no
    /// `S` is not this writer's artifact, and reading it as `0.0000` would be a
    /// refusal printed as a score.
    #[test]
    fn an_eval_json_without_a_score_refuses_by_name() {
        let dir = scratch("no-score");
        archive(&dir);
        std::fs::write(
            dir.join("eval.json"),
            serde_json::to_vec_pretty(&json!({"k":2,"missing":0,"contract_refusals":[]}))
                .expect("json"),
        )
        .expect("write");
        let error = format!(
            "{:#}",
            read(&dir).expect_err("a scoreless artifact refuses")
        );
        assert!(
            error.contains("`S` is absent") && error.contains("never print 0.0000"),
            "the refusal names the field and the default it refuses, got: {error}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An `eval.json` with no `contract_refusals` is a refusal the reader must
    /// not turn into an empty list — an empty list reads as "every contract field
    /// measured".
    #[test]
    fn an_eval_json_without_contract_refusals_refuses_by_name() {
        let dir = scratch("no-refusals");
        archive(&dir);
        std::fs::write(
            dir.join("eval.json"),
            serde_json::to_vec_pretty(&json!({"k":2,"S":0.5,"missing":0})).expect("json"),
        )
        .expect("write");
        let error = format!(
            "{:#}",
            read(&dir).expect_err("a refusal-less artifact refuses")
        );
        assert!(
            error.contains("`contract_refusals` is absent") && error.contains("refuse"),
            "the refusal names the field, got: {error}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A row whose terminal word is not one the writer emits refuses that row by
    /// name instead of being folded into a default census.
    #[test]
    fn an_unknown_terminal_word_is_named_and_excluded() {
        let dir = scratch("unknown-terminal");
        archive(&dir);
        std::fs::write(
            dir.join("ev02/trial_1/result.json"),
            serde_json::to_vec_pretty(&json!({"task":"ev02","trial":1,"graded":true,
                "terminal":"triumph"}))
            .expect("json"),
        )
        .expect("write");
        let state = read(&dir).expect("the archive is still readable");
        assert_eq!(state.unreadable.len(), 1);
        assert!(
            state.unreadable[0].reason.contains("terminal"),
            "the exclusion names the field that would not parse, got: {}",
            state.unreadable[0].reason
        );
        assert_eq!(
            state.mix.completed + state.mix.ceiling + state.mix.agent_error + state.mix.infra,
            3,
            "the unreadable row is in no census"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
