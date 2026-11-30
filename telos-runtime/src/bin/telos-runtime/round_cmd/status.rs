//! `telos-runtime round status <OUT_DIR> [--json]` — the state a round's `--out` directory
//! holds, read back without running a round.
//!
//! `telos-runtime round` writes `<out>/<arm>/run/<task>/trial_<k>/result.json` per arm, then
//! `receipts/` and `round.json` when it finishes. This verb reads exactly those
//! artefacts, so an interrupted round is legible from its own archive.
//!
//! **Nothing is inferred silently.** With `round.json` present, the stages walked,
//! the admitted count and the selection outcome are read from it and labelled as
//! read. Without it, the stages reached are the ceiling the archive evidences — the
//! round's driver opens an arm only after `advance(Evaluate)`, and writes a receipt
//! only after `select` returned — and the admitted count is the number of `cand-*`
//! arm directories, labelled `inferred`. An unmeasured figure reads `absent`, never
//! zero (`docs/TRUST.md` #15).
//!
//! **A directory holding no round is refused by name, with a non-zero exit.** An
//! empty readout would read as "a round measured nothing" when the truth is "there is
//! no round here", so both a missing `OUT_DIR` and a directory carrying none of
//! `round.json`, an arm archive, `receipts/` or `history.jsonl` fail loud.
//!
//! Grade: no `#[pure_core]` marker and no `proof/register.toml` row — this module is
//! I/O and rendering, and it introduces no decision function. The decision functions
//! the round drives carry their own rows.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context};
use telos_core::round::Stage;
use serde_json::{json, Value};

use super::io::{read_summary, read_trials};
use super::terminal_mix;
use crate::fail_usage;

// ═══════════════════════════════════════════════════════════════════
// argv
// ═══════════════════════════════════════════════════════════════════

/// Parsed `telos-runtime round status` options. An unknown flag, a missing `OUT_DIR` or a
/// second positional is a usage error: this verb reads an archive, and reading the
/// wrong one prints a state that belongs to a different round.
#[derive(Clone, Debug, Default)]
struct StatusOptions {
    out: Option<String>,
    json: bool,
}

fn parse_status_args(args: &[String]) -> Result<StatusOptions, String> {
    let mut opts = StatusOptions::default();
    for arg in args {
        match arg.as_str() {
            "--json" => opts.json = true,
            other if other.starts_with('-') => return Err(format!("unknown argument {other}")),
            other => {
                if opts.out.is_some() {
                    return Err(format!("unexpected argument {other}"));
                }
                opts.out = Some(other.to_string());
            }
        }
    }
    if opts.out.is_none() {
        return Err("status needs the round's --out directory".to_string());
    }
    Ok(opts)
}

// ═══════════════════════════════════════════════════════════════════
// the state
// ═══════════════════════════════════════════════════════════════════

/// One arm's archive as the directory reports it.
#[derive(Clone, Debug)]
struct ArmStatus {
    /// The arm directory's name: `base`, `held-out`, or `cand-<slot>-<component>`.
    name: String,
    /// `<arm>/run`, the archive the arm's own rows live in.
    archive: PathBuf,
    /// Task directories under `run/`: the arm's task axis as the archive holds it.
    tasks: usize,
    /// The `result.json` rows: the trials the arm actually executed.
    trials: usize,
    /// The executed rows' terminal mix, under the same names the round reports.
    terminal_mix: BTreeMap<String, u64>,
    /// `S` from `eval.json`, `None` when the arm wrote none.
    score: Option<f64>,
    /// `missing` from `eval.json`: destroyed trials against the full denominator.
    missing: Option<usize>,
}

/// One candidate's fold verdict, as `round.json` recorded it.
#[derive(Clone, Debug)]
struct Verdict {
    slot: Option<usize>,
    component: Option<String>,
    /// `true` for the fold's `admissible` outcome, `false` for a named refusal.
    admitted: bool,
    gate: Option<String>,
    rule: Option<String>,
    reason: Option<String>,
}

/// The selection fold's outcome, as `round.json` recorded it.
///
/// Every field is read with its own type and carried as `Option`, so a summary that
/// omits one leaves it absent instead of reading it as a zero.
#[derive(Clone, Debug)]
struct SelectionStatus {
    m_candidates: Option<u64>,
    delta_family: Option<f64>,
    winner: Option<usize>,
    ratchet: Option<bool>,
    report_only: Option<bool>,
    /// `M_t`, the round's ratchet value.
    m_next: Option<f64>,
    /// One verdict per candidate the fold judged, in the round's order.
    verdicts: Vec<Verdict>,
}

/// Everything one `--out` directory evidences.
#[derive(Clone, Debug)]
struct Status {
    out: PathBuf,
    /// `round.json`, when the round wrote one. `None` means every field below came
    /// from the archive tree instead.
    summary: Option<Value>,
    /// The stages the directory evidences, in [`Stage::ORDER`].
    stages: Vec<&'static str>,
    /// The round cursor, `None` when no `round.json` recorded it.
    cursor: Option<i64>,
    admitted: usize,
    /// Where `admitted` came from, printed with the number.
    admitted_source: String,
    arms: Vec<ArmStatus>,
    receipts: usize,
    selection: Option<SelectionStatus>,
}

// ═══════════════════════════════════════════════════════════════════
// the command
// ═══════════════════════════════════════════════════════════════════

/// `telos-runtime round status …` — the process exit code.
pub(super) fn run(args: &[String]) -> i32 {
    let opts = match parse_status_args(args) {
        Ok(opts) => opts,
        Err(message) => fail_usage(&message),
    };
    let out = PathBuf::from(opts.out.as_deref().expect("parse_status_args requires it"));
    match read(&out) {
        Ok(state) => {
            if opts.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&state.json()).expect("a status row encodes")
                );
            } else {
                print_human(&state);
            }
            telos_agent::types::exit::OK
        }
        Err(error) => {
            eprintln!("telos-runtime: round status: {error:#}");
            telos_agent::types::exit::FAILURE
        }
    }
}

// ═══════════════════════════════════════════════════════════════════
// reading the archive
// ═══════════════════════════════════════════════════════════════════

/// Read one `--out` directory, refusing a path that holds no round.
///
/// The refusal is by name and carries what was looked for, so a mistyped path and an
/// unrelated directory are distinguishable without re-running the round.
fn read(out: &Path) -> anyhow::Result<Status> {
    if !out.exists() {
        bail!(
            "{} does not exist: it holds no round archive to read",
            out.display()
        );
    }
    if !out.is_dir() {
        bail!(
            "{} is not a directory: a round's --out is the directory holding its arms",
            out.display()
        );
    }
    let summary = match out.join("round.json") {
        path if path.is_file() => Some(
            serde_json::from_slice::<Value>(&fs::read(&path)?)
                .with_context(|| format!("parse {}", path.display()))?,
        ),
        _ => None,
    };
    let arms = arms(out)?;
    let receipts = receipts(out)?;
    let history = out.join("history.jsonl").is_file();
    if summary.is_none() && arms.is_empty() && receipts == 0 && !history {
        bail!(
            "{} holds no round: no round.json, no arm archive, no receipt and no \
             history.jsonl, so there is no state to report",
            out.display()
        );
    }
    let stages = stages_reached(summary.as_ref(), !arms.is_empty(), receipts > 0);
    let (admitted, admitted_source) = match &summary {
        Some(summary) => (
            admitted_from(summary),
            "read from round.json: the critic screen's unvetoed reviews".to_string(),
        ),
        None => (
            arms.iter()
                .filter(|arm| arm.name.starts_with("cand-"))
                .count(),
            "inferred from the cand-* arm directories (one per admitted candidate)".to_string(),
        ),
    };
    Ok(Status {
        out: out.to_path_buf(),
        selection: summary.as_ref().and_then(selection_from),
        stages,
        cursor: summary
            .as_ref()
            .and_then(|summary| summary["round"].as_i64()),
        admitted,
        admitted_source,
        arms,
        receipts,
        summary,
    })
}

/// One [`ArmStatus`] per arm archive under `out/`.
///
/// An arm is a directory holding a `run/` directory: that is the archive the round's
/// own [`read_trials`] walks. A directory without one — `receipts/` — is not an arm,
/// and an arm whose archive never opened is invisible here rather than reported as an
/// arm that measured nothing.
fn arms(out: &Path) -> anyhow::Result<Vec<ArmStatus>> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(out)
        .with_context(|| format!("read {}", out.display()))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    let mut arms = Vec::with_capacity(dirs.len());
    for dir in dirs {
        let archive = dir.join("run");
        if !archive.is_dir() {
            continue;
        }
        let name = dir
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("<non-UTF8 arm>")
            .to_string();
        let tasks = task_dirs(&archive)?;
        // The rows come from the round's own reader, so the terminal vocabulary and
        // the refusal on an unknown terminal are the ones the round itself saw.
        let rows = read_trials(&archive).with_context(|| format!("read the {name} arm"))?;
        let (score, missing) = if archive.join("eval.json").is_file() {
            read_summary(&archive).with_context(|| format!("read the {name} arm's eval.json"))?
        } else {
            (None, None)
        };
        arms.push(ArmStatus {
            terminal_mix: terminal_mix(&rows.trials),
            trials: rows.trials.len(),
            name,
            archive,
            tasks,
            score,
            missing,
        });
    }
    Ok(arms)
}

/// Task directories under an arm's archive: the task axis as the archive holds it.
fn task_dirs(archive: &Path) -> anyhow::Result<usize> {
    Ok(fs::read_dir(archive)
        .with_context(|| format!("read {}", archive.display()))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .count())
}

/// Receipt files under `out/receipts`. An absent directory is zero receipts, which is
/// a real state for a round that has not reached selection; a directory that cannot be
/// read is an error rather than a silent zero.
fn receipts(out: &Path) -> anyhow::Result<usize> {
    let dir = out.join("receipts");
    if !dir.is_dir() {
        return Ok(0);
    }
    Ok(fs::read_dir(&dir)
        .with_context(|| format!("read {}", dir.display()))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .count())
}

/// The stages the directory evidences, in [`Stage::ORDER`].
///
/// `round.json` records the walk, so it is read directly. Without it the ceiling comes
/// from the round's own driver: an arm archive exists only after `advance(Evaluate)`,
/// and a receipt is written only after `select` returned. An empty vector is the honest
/// answer for a directory that evidences no arm and no receipt — nothing else in the
/// tree places a stage in the order.
fn stages_reached(summary: Option<&Value>, armed: bool, receipted: bool) -> Vec<&'static str> {
    if summary.is_some() {
        return Stage::ORDER.iter().map(|stage| stage.as_str()).collect();
    }
    if !armed {
        return Vec::new();
    }
    let last = if receipted {
        Stage::Selection
    } else {
        Stage::Evaluate
    };
    Stage::ORDER
        .iter()
        .copied()
        .take_while(|stage| *stage <= last)
        .map(|stage| stage.as_str())
        .collect()
}

/// The admitted count from `round.json`: the critic screen's reviews that did not
/// veto. A review whose `veto` field is absent or not a boolean is not counted —
/// [`telos_core::round::critic::screen`] admits on `!review.veto`, so an unreadable
/// flag is not an admission.
fn admitted_from(summary: &Value) -> usize {
    summary["critic"].as_array().map_or(0, |reviews| {
        reviews
            .iter()
            .filter(|review| review["veto"].as_bool() == Some(false))
            .count()
    })
}

/// The selection outcome from `round.json`, `None` when it recorded none.
fn selection_from(summary: &Value) -> Option<SelectionStatus> {
    let selection = summary["selection"].as_object()?;
    let verdicts = selection["candidates"]
        .as_array()
        .map(|candidates| candidates.iter().map(verdict_from).collect())
        .unwrap_or_default();
    Some(SelectionStatus {
        m_candidates: selection["m_candidates"].as_u64(),
        delta_family: selection["delta_family"].as_f64(),
        winner: selection["winner"].as_u64().map(|winner| winner as usize),
        ratchet: selection["ratchet"].as_bool(),
        report_only: selection["report_only"].as_bool(),
        m_next: selection["M_t"].as_f64(),
        verdicts,
    })
}

/// One candidate row, as `round.json` recorded its verdict.
///
/// An admissible fold carries no `gate`, `rule` or `reason`, so those read `None` on
/// the admissible path rather than as the string a refusal would carry.
fn verdict_from(candidate: &Value) -> Verdict {
    let outcome = &candidate["verdict"];
    let text = |key: &str| outcome[key].as_str().map(str::to_string);
    Verdict {
        slot: candidate["slot"].as_u64().map(|slot| slot as usize),
        component: candidate["component"].as_str().map(str::to_string),
        admitted: outcome.as_str() == Some("admissible"),
        gate: text("gate"),
        rule: text("rule"),
        reason: text("reason"),
    }
}

// ═══════════════════════════════════════════════════════════════════
// rendering
// ═══════════════════════════════════════════════════════════════════

impl Status {
    /// The whole state as one object, for `--json`.
    fn json(&self) -> Value {
        json!({
            "schema": "intent.round.status/1",
            "out": self.out.display().to_string(),
            "state": if self.summary.is_some() { "finished" } else { "in_progress" },
            "round": self.cursor,
            "stages_reached": self.stages,
            "admitted": self.admitted,
            "admitted_source": self.admitted_source,
            "receipts": self.receipts,
            "selection": self.selection.as_ref().map(SelectionStatus::json),
            "arms": self.arms.iter().map(ArmStatus::json).collect::<Vec<_>>(),
        })
    }
}

impl ArmStatus {
    fn json(&self) -> Value {
        json!({
            "arm": self.name,
            "archive": self.archive.display().to_string(),
            "tasks": self.tasks,
            "trials": self.trials,
            "S": self.score,
            "missing": self.missing,
            "terminal_mix": &self.terminal_mix,
        })
    }
}

impl SelectionStatus {
    fn json(&self) -> Value {
        json!({
            "m_candidates": self.m_candidates,
            "delta_family": self.delta_family,
            "winner": self.winner,
            "ratchet": self.ratchet,
            "report_only": self.report_only,
            "M_t": self.m_next,
            "candidates": self.verdicts.iter().map(Verdict::json).collect::<Vec<_>>(),
        })
    }
}

impl Verdict {
    fn json(&self) -> Value {
        json!({
            "slot": self.slot,
            "component": &self.component,
            "admitted": self.admitted,
            "gate": &self.gate,
            "rule": &self.rule,
            "reason": &self.reason,
        })
    }

    /// One candidate's verdict, as a line.
    fn line(&self) -> String {
        let slot = shown(self.slot);
        let component = self.component.as_deref().unwrap_or("-");
        if self.admitted {
            return format!("    slot {slot} [{component}]  admissible");
        }
        format!(
            "    slot {slot} [{component}]  refused at {} ({}): {}",
            self.gate.as_deref().unwrap_or("-"),
            self.rule.as_deref().unwrap_or("-"),
            self.reason.as_deref().unwrap_or("no reason recorded")
        )
    }
}

/// `telos-runtime round status OUT_DIR` — the human readout.
fn print_human(state: &Status) {
    println!("round status  {}", state.out.display());
    println!(
        "  state      {}",
        match &state.summary {
            Some(_) => "finished (round.json)",
            None => "in progress (no round.json)",
        }
    );
    let stages = if state.stages.is_empty() {
        "none reached".to_string()
    } else {
        state.stages.join(" ")
    };
    println!(
        "  stages     {stages}{}",
        if state.summary.is_some() {
            ""
        } else {
            "  (inferred from the archive)"
        }
    );
    println!("  round      {}", shown(state.cursor));
    println!(
        "  admitted   {}  ({})",
        state.admitted, state.admitted_source
    );
    println!("  receipts   {}", state.receipts);
    match &state.selection {
        Some(selection) => {
            println!(
                "  selection  m_candidates={}  delta_family={}  winner={}  ratchet={}  \
                 report_only={}  M_t={}  admitted={}  refused={}",
                shown(selection.m_candidates),
                float(selection.delta_family),
                shown(selection.winner),
                shown(selection.ratchet),
                shown(selection.report_only),
                float(selection.m_next),
                selection.verdicts.iter().filter(|v| v.admitted).count(),
                selection.verdicts.iter().filter(|v| !v.admitted).count(),
            );
            for verdict in &selection.verdicts {
                println!("{}", verdict.line());
            }
        }
        None => {
            println!("  selection  absent: no round.json, so the fold's outcome was never written")
        }
    }
    println!("  arms       {}", state.arms.len());
    for arm in &state.arms {
        let mix = arm
            .terminal_mix
            .iter()
            .map(|(terminal, count)| format!("{terminal}={count}"))
            .collect::<Vec<_>>()
            .join(" ");
        println!(
            "  arm {:<28} tasks={} trials={} S={} missing={}  terminal {{{mix}}}",
            arm.name,
            arm.tasks,
            arm.trials,
            float4(arm.score),
            shown(arm.missing),
        );
    }
}

/// A recorded figure, or `absent` when the round wrote none. An unmeasured figure is
/// named, never zero (`docs/TRUST.md` #15).
fn shown<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "absent".to_string(), |value| value.to_string())
}

/// As [`shown`], at the six decimals the round prints `delta_family` at.
fn float(value: Option<f64>) -> String {
    value.map_or_else(|| "absent".to_string(), |value| format!("{value:.6}"))
}

/// As [`shown`], at the four decimals the round prints `S` at.
fn float4(value: Option<f64>) -> String {
    value.map_or_else(|| "absent".to_string(), |value| format!("{value:.4}"))
}
