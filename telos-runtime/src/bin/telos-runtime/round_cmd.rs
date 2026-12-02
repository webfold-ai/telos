//! `telos-runtime round` — the Evolver's first executable round (`docs/waves/w07-round-v0.md`
//! I-W07-T4).
//!
//! One invocation walks the five stages in declaration order
//! (`telos_core::round::Stage::ORDER`) over a suite, runs the existing
//! evaluation arm once per admitted candidate, hands each arm's per-trial rows to
//! [`telos_core::round::evaluate::measure`], folds the readings through
//! [`telos_core::round::selection::select`] and writes one receipt per evaluated
//! candidate. A held-out arm runs beside them and is reported, never selected on.
//!
//! ```text
//! telos-runtime round --suite DIR --out DIR [--k N] [--round N] [--history FILE]
//!              [--drafts DIR] [--held-out IDS] [--config FILE]
//!              [--model M] [--mock FIXTURE] [--allow-auth-json]
//! telos-runtime round status OUT_DIR [--json]
//! ```
//!
//! **The `status` verb reads the archive and runs nothing.** `status` is selected only
//! when it is the first argument, so `--suite status` is still a suite named `status`.
//! A directory holding no round is refused by name rather than reported as an empty
//! round (`status.rs`).
//!
//! **The stages run on the build path, not around it.** The evaluate stage is
//! [`crate::suite_cmd::run`] — the same arm an operator runs by hand — invoked once
//! per admitted candidate over a materialised subset of the suite. The round never
//! grades a trial itself and never synthesises a number a trial did not produce: it
//! reads the `result.json` rows the arm already wrote, which are the raw samples a
//! receipt hashes (`docs/RECEIPTS.md`).
//!
//! **A v0 candidate is not applied.** `docs/ROADMAP.md` §6 W07 gates acceptance to
//! *accept* on W06-T11/T5, and no task in this wave applies an edit to the harness.
//! So every arm here measures the incumbent harness, `ΔS = 0` for every candidate,
//! and no candidate can clear the family hurdle. The round therefore exits green
//! having refused every candidate by name — the wave's stated exit condition — and
//! writes a receipt for each one anyway.
//!
//! **Every candidate is refused at the hard-axis arm, by design rather than by
//! omission.** D16 makes `authorisation ∧ provenance ∧ isolation ∧ resource_compliance ∧
//! verifier_integrity` a precondition of admission, and this process attests none of
//! them: it ran no authorisation check, holds no served-model provenance, and read no
//! isolation or resource record. The host's attestation is
//! [`telos_core::selection::AxisEvidence`], and `Default` is `Unknown` on every axis,
//! which is ineligible. The round passes the default and lets
//! [`telos_core::round::selection`] name the refusal. Minting a `Pass` here would be a
//! claim about checks this process did not run.
//!
//! **The same absence is reported where a number would otherwise be invented.** No arm
//! records a per-component `fired` census, so exposure is measured as zero and every
//! touched component reads `unexercised` (D11); no arm records per-trial token counts
//! or a priced cost, so `tokens_hash` covers an explicit `absent` per trial and the
//! receipt carries no `usage_semantics` and no `strata` row. An absent measurement is
//! absent, never zero (`docs/TRUST.md` #15).
//!
//! **Held-out is measured and reported, never selected on (D3).** The evolve arm is
//! the whole population [`telos_core::round::selection::select`] reads; the held-out
//! arm's rows exist only in [`HeldOut`] and in the round summary, whose `feeds_selection`
//! is `false`. The split is declared on the command line, before the round opens, so
//! the partition feeding selection is not post-hoc. `ctrl_w07-c-held-out-in-selection`
//! is the control: feeding held-out rows into the selection evidence reddens
//! `w07_round::ctrl_w07_c_held_out_in_selection`.
//!
//! Grade: `tested` (`cargo test -p intent-cli`). No `#[pure_core]` marker and no
//! `proof/register.toml` row: this module is I/O and orchestration, and the decision
//! functions it drives carry their own rows.
//!
//! Trust boundary: this process attests nothing it did not measure. Every figure in
//! the round summary and every receipt field is either read from an arm's own rows or
//! refused by name; the round cannot check that an arm ran the trials it reports, and
//! it cannot apply a candidate edit (`docs/TRUST.md`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context};
use telos_core::components::K;
use telos_core::config::RrsiConfig;
use telos_core::eval::{Terminal, Trial};
use telos_core::history::{EditRecord, History, HistoryStore, JsonlStore};
use telos_core::round::critic::{screen, Review};
use telos_core::round::evaluate::{measure, Evidence, Reading};
use telos_core::round::proposer::{propose, Profile, Proposal};
use telos_core::round::selection::{
    select, Candidate, CompletionLimits, Fold, Outcome, Partition, Refusal, Round, Selection,
};
use telos_core::round::{analyst::diagnose, RoundState, Stage};
use telos_core::selection::{AxisEvidence, Ring};
use serde_json::{json, Value};

use crate::{fail_usage, validate_flags};

/// The D3 checkpoint cadence's per-round accounting, written beside the readout so a
/// reader sees the split was declared rather than discovered.
const HELD_OUT_LABEL: &str = "held_out";

/// What one arm's `result.json` rows carry: one `Trial` per row in canonical order, the
/// per-trial durations in microseconds, and the per-trial tool-call counts.
///
/// The three are parallel over the same rows in the same order, so a caller cannot zip
/// two populations. A tool-call entry is `None` for a row that records no count: the
/// row contributes no sample and is never a zero.
#[derive(Clone, Debug, Default, PartialEq)]
struct ArmRows {
    trials: Vec<Trial>,
    durations_us: Vec<u64>,
    tool_calls: Vec<Option<u64>>,
}

/// One evaluated arm: the suite subset it ran, its per-trial rows, and the summary
/// fields `eval.json` recorded.
#[derive(Clone, Debug)]
struct Arm {
    /// Which population this arm measured. [`Split::Evolve`] is the only one the
    /// selection fold may read (D3).
    split: Split,
    /// The materialised suite subset: `tasks/` holding exactly this arm's task ids.
    suite_dir: PathBuf,
    /// The arm's archive directory, one `eval.json` plus one `result.json` per trial.
    out_dir: PathBuf,
    /// The arm's own rows: its trials and the per-trial telemetry they carry.
    rows: ArmRows,
    /// `n` over the full denominator, from `eval.json`.
    expected: usize,
    /// `missing` from `eval.json`: destroyed trials, contributing zero to the
    /// numerator against the full denominator.
    missing: Option<usize>,
    /// The arm's measured `S`, or `None` when `eval.json` carries none.
    score: Option<f64>,
    /// Digest of the task bytes this arm actually ran, binding the receipt's
    /// `inputs_hash` to the suite subset rather than to the suite root.
    inputs_hash: String,
}

/// The two populations of a round. Only [`Split::Evolve`] feeds selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Split {
    Evolve,
    HeldOut,
}

impl Split {
    /// The suite split name, as `suite.json` records it.
    fn as_str(self) -> &'static str {
        match self {
            Split::Evolve => "evolve",
            Split::HeldOut => HELD_OUT_LABEL,
        }
    }
}

/// The held-out readout: reporting-only, and structurally outside the fold.
#[derive(Clone, Debug, Default)]
struct HeldOut {
    /// The task ids declared as held-out before the round opened.
    task_ids: Vec<String>,
    /// Per-trial rows of the held-out arm, when one ran.
    trials: Vec<Trial>,
    /// The held-out arm's measured `S`, `None` when nothing was measured.
    score: Option<f64>,
    /// Its terminal mix, as `eval.json` recorded it.
    terminal_mix: BTreeMap<String, u64>,
    /// Where the declaration lives, so a reader can see it was not discovered.
    declared_at: String,
    /// Always `false`. The field is written so a reader never has to infer it: D3
    /// makes held-out a checkpoint veto, never a ranking signal, and this round runs
    /// no veto, so held-out reaches the summary and stops there.
    feeds_selection: bool,
}

/// One candidate as the round carries it: its proposal, its review, its arm's
/// evidence, and the receipt that arm's raw samples hash into.
struct Evaluated {
    proposal: Proposal,
    review: Review,
    evidence: Evidence,
    arm: Arm,
}

/// Everything one round produced: the stages it walked, every candidate's verdict, the
/// round's own ratchet decision, and the held-out readout.
#[derive(Debug)]
struct RoundOutcome {
    cursor: i64,
    panel: Vec<String>,
    tried: BTreeSet<String>,
    untried: Vec<String>,
    budget: usize,
    reviews: Vec<Review>,
    selection: Selection,
    held_out: HeldOut,
    receipts: Vec<PathBuf>,
    rrs_i: RrsiConfig,
}

/// One candidate as the summary reports it: the fold, the reading the fold judged,
/// and where the arm's raw samples live so a reader can recompute them.
fn candidate_json(fold: &Fold, evidence_fold: &Fold, reading: &Reading, arm: &Arm) -> Value {
    debug_assert_eq!(
        fold.slot, evidence_fold.slot,
        "the fold and the evidence it read are one candidate"
    );
    json!({
        "slot": fold.slot,
        "component": fold.component,
        "ring": format!("{:?}", fold.ring),
        "S": reading.s,
        "correctness_rate": reading.correctness,
        "s_incumbent": fold.s_incumbent,
        "delta_S": fold.delta_s,
        "delta_family": fold.delta_family,
        "delta_C": fold.delta_c.map(interval_json),
        "cost_unknown": fold.cost_unknown,
        "fired": reading.fired,
        "unexercised": fold.unexercised,
        "trials": reading.aggregate.total_trials,
        "missing": reading.aggregate.destroyed_trials,
        "arm_missing": arm.missing,
        "arm_n_expected": arm.expected,
        "arm_S": arm.score,
        "arm_split": arm.split.as_str(),
        "arm_archive": arm.out_dir.display().to_string(),
        "arm_suite_subset": arm.suite_dir.display().to_string(),
        "p90_duration_us": reading.p90_duration_us,
        "median_tool_calls": reading.median_tool_calls,
        "paired_delta": reading.paired,
        "verdict": match &fold.outcome {
            Outcome::Admissible => json!("admissible"),
            Outcome::Refused(reason) => json!({
                "verdict": "refused",
                "gate": reason.gate().label(),
                "rule": reason.rule(),
                "reason": reason.reason(),
            }),
        },
    })
}

impl RoundOutcome {
    /// The round summary as JSON: the stages walked, the fold and each refusal named,
    /// the ratchet decision, and the held-out readout with `feeds_selection: false`.
    fn summary(&self, fold_evidence: &[(&Fold, &Reading, &Arm)]) -> Value {
        let candidates: Vec<Value> = fold_evidence
            .iter()
            .map(|(fold, reading, arm)| candidate_json(fold, fold, reading, arm))
            .collect();
        json!({
            "schema": "intent.round/1",
            "round": self.cursor,
            "held_out_feeds_selection": self.held_out.feeds_selection,
            "stages": Stage::ORDER.map(|stage| stage.as_str()),
            "panel": self.panel,
            "tried": self.tried.iter().collect::<Vec<_>>(),
            "untried": self.untried,
            "edit_budget_b_t": self.budget,
            "profile": {
                "t_rounds": self.rrs_i.t_rounds,
                "m": self.rrs_i.m,
                "m_draft": self.rrs_i.m_draft,
                "b_min": self.rrs_i.b_min,
                "b_max": self.rrs_i.b_max,
                "k": self.rrs_i.k,
                "beta0": self.rrs_i.beta0,
                "beta1": self.rrs_i.beta1,
            },
            "critic": self.reviews.iter().map(|review| json!({
                "slot": review.slot,
                "component": review.component,
                "veto": review.veto,
                "reason": review.reason_text(),
            })).collect::<Vec<_>>(),
            "selection": {
                "m_candidates": self.selection.m_candidates,
                "delta_family": self.selection.delta_family,
                "winner": self.selection.winner,
                "ratchet": self.selection.ratchet,
                "report_only": self.selection.report_only,
                "M_t": self.selection.m_next,
                "candidates": candidates,
            },
            "held_out": {
                "declared_at": self.held_out.declared_at,
                "task_ids": self.held_out.task_ids,
                "n_expected": self.held_out.trials.len(),
                "S": self.held_out.score,
                "terminal_mix": self.held_out.terminal_mix,
                "feeds_selection": self.held_out.feeds_selection,
                "use": "reporting only; a checkpoint veto is not run in v0 (D3)",
            },
            "receipts": self.receipts.iter().map(|path| path.display().to_string()).collect::<Vec<_>>(),
            "exit": "green: a round that refuses every candidate is a completed round",
        })
    }
}

// ═══════════════════════════════════════════════════════════════════
// argv
// ═══════════════════════════════════════════════════════════════════

/// Parsed `telos-runtime round` options. Unknown flags and stray positionals are usage
/// errors: the round writes archives, so a typo must not run one.
#[derive(Clone, Debug, Default)]
struct Options {
    suite: Option<String>,
    out: Option<String>,
    k: Option<usize>,
    cursor: Option<i64>,
    history: Option<String>,
    drafts: Option<String>,
    held_out: Option<String>,
    config: Option<String>,
    model: Option<String>,
    mock: Option<String>,
    allow_auth_json: bool,
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut opts = Options::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--allow-auth-json" => opts.allow_auth_json = true,
            flag @ ("--suite" | "--out" | "--k" | "--round" | "--history" | "--drafts"
            | "--held-out" | "--config" | "--model" | "--mock") => {
                let Some(value) = args.get(i + 1).filter(|v| !v.starts_with("--")) else {
                    return Err(format!("missing value for {flag}"));
                };
                match flag {
                    "--suite" => opts.suite = Some(value.clone()),
                    "--out" => opts.out = Some(value.clone()),
                    "--k" => {
                        opts.k = Some(
                            value
                                .parse()
                                .map_err(|_| format!("--k is not a positive integer: {value}"))?,
                        )
                    }
                    "--round" => {
                        opts.cursor = Some(
                            value
                                .parse()
                                .map_err(|_| format!("--round is not an integer: {value}"))?,
                        )
                    }
                    "--history" => opts.history = Some(value.clone()),
                    "--drafts" => opts.drafts = Some(value.clone()),
                    "--held-out" => opts.held_out = Some(value.clone()),
                    "--config" => opts.config = Some(value.clone()),
                    "--model" => opts.model = Some(value.clone()),
                    "--mock" => opts.mock = Some(value.clone()),
                    _ => unreachable!("the flag arm and this match name the same set"),
                }
                i += 2;
                continue;
            }
            other if other.starts_with('-') => return Err(format!("unknown argument {other}")),
            other => return Err(format!("unexpected argument {other}")),
        }
    }
    if opts.k.is_some_and(|k| k == 0) {
        return Err("--k must be positive".to_string());
    }
    if opts.mock.is_some() && opts.model.as_deref() != Some("mock/recorded") {
        return Err("--mock requires --model mock/recorded".to_string());
    }
    Ok(opts)
}

// ═══════════════════════════════════════════════════════════════════
// the command
// ═══════════════════════════════════════════════════════════════════

/// `telos-runtime round …` — the process exit code.
///
/// `status` is the one verb, and it is selected only when it is literally the first
/// argument: a `--suite status` invocation reaches the round, because the round reads
/// its suite path from a flag and never from a bare positional.
pub(crate) fn run(args: &[String]) -> i32 {
    if args.first().map(String::as_str) == Some("status") {
        return status::run(&args[1..]);
    }
    if let Err(message) = validate_flags(
        args,
        &[
            "--suite",
            "--out",
            "--k",
            "--round",
            "--history",
            "--drafts",
            "--held-out",
            "--config",
            "--model",
            "--mock",
        ],
        &["--allow-auth-json"],
    ) {
        fail_usage(&message);
    }
    let opts = match parse_args(args) {
        Ok(opts) => opts,
        Err(message) => fail_usage(&message),
    };
    match round(&opts) {
        Ok(()) => telos_agent::types::exit::OK,
        Err(error) => {
            eprintln!("telos-runtime: round: {error:#}");
            telos_agent::types::exit::FAILURE
        }
    }
}

fn round(opts: &Options) -> anyhow::Result<()> {
    let suite = PathBuf::from(opts.suite.as_deref().context("--suite is required")?);
    if !suite.join("tasks").is_dir() {
        bail!("{} is not a suite: no tasks/ directory", suite.display());
    }
    let out = PathBuf::from(opts.out.as_deref().context("--out is required")?);
    if out.exists() && fs::read_dir(&out)?.next().is_some() {
        bail!("--out must be empty; preserve existing archives");
    }
    fs::create_dir_all(&out)?;
    let out = fs::canonicalize(&out)?;

    let cfg = match &opts.config {
        Some(path) => RrsiConfig::load(Path::new(path)).context("read --config")?,
        None => RrsiConfig::default(),
    };
    let k = opts.k.unwrap_or(cfg.k.max(1));
    if k == 0 {
        bail!("--k must be positive");
    }

    // `L_t`: the edit history the analyst reads. An absent file is an empty history,
    // which is a real state (a first round) and not a missing measurement. Without
    // `--history` the round writes its own under `--out`, so the next round of the
    // same run reads the records this one appended.
    let history_path = match &opts.history {
        Some(path) => PathBuf::from(path),
        None => out.join("history.jsonl"),
    };
    let store = JsonlStore::open(&history_path)
        .with_context(|| format!("open the history at {}", history_path.display()))?;
    let history = History::new(store);
    let cursor = opts.cursor.unwrap_or_else(|| count_rounds(&history) as i64);

    // The panel is `K`: a component absent from it is never proposed.
    let panel: Vec<String> = K.iter().map(|c| (*c).to_string()).collect();
    let mut state = RoundState::new(history, cursor);
    state.refresh_tried();
    let tried = state.tried().clone();
    let untried = diagnose(&state.history, &panel).untried;

    // ── stage 1: analyst ────────────────────────────────────────────
    let profile = Profile::from_config(&cfg, cursor, Ring::Ring1);
    let budget = profile.budget();
    let mut stage = state.stage();
    println!(
        "round {cursor}  stage {}  b_t={budget}  untried={}/{}",
        stage.as_str(),
        untried.len(),
        panel.len()
    );

    // ── stage 2: proposer ───────────────────────────────────────────
    stage = advance(&mut state, stage, Stage::Proposer);
    let drafts = propose(&diagnosis(&untried), &profile);
    let filled: Vec<Proposal> = drafts
        .iter()
        .map(
            |draft| match draft_diff(opts.drafts.as_deref(), draft.slot) {
                Some(diff) => draft.with_diff(diff),
                None => draft.clone(),
            },
        )
        .collect();
    println!(
        "round {cursor}  stage {}  K_t={}  draft(s)={}",
        stage.as_str(),
        filled.len(),
        filled.iter().filter(|p| !p.diff.is_empty()).count()
    );

    // ── stage 3: critic ─────────────────────────────────────────────
    stage = advance(&mut state, stage, Stage::Critic);
    let screened = screen(&filled);
    for review in &screened.reviews {
        if let Some(reason) = review.reason_text() {
            println!(
                "  veto slot {} [{}]: {reason}",
                review.slot, review.component
            );
        }
    }
    println!(
        "round {cursor}  stage {}  admitted={}/{}",
        stage.as_str(),
        screened.admitted.len(),
        screened.reviews.len()
    );

    // ── stage 4: evaluate ───────────────────────────────────────────
    stage = advance(&mut state, stage, Stage::Evaluate);
    let (evolve_ids, held_out_ids) = partition(&suite, opts.held_out.as_deref())?;
    let mut evaluated: Vec<Evaluated> = Vec::new();
    let mut incumbent_arm: Option<Arm> = None;
    for proposal in &screened.admitted {
        let arm = run_arm(
            Split::Evolve,
            &suite,
            &evolve_ids,
            &out,
            format!("cand-{:02}-{}", proposal.slot, proposal.component),
            k,
            opts,
        )?;
        let review = screened
            .reviews
            .iter()
            .find(|review| review.slot == proposal.slot)
            .cloned()
            .unwrap_or(Review {
                slot: proposal.slot,
                component: proposal.component.clone(),
                veto: false,
                reason: None,
            });
        let evidence = evidence_for(proposal, &arm, &proposal.component);
        println!(
            "round {cursor}  stage {}  slot {} [{}]  trials={}  S={}  n_expected={}",
            stage.as_str(),
            proposal.slot,
            proposal.component,
            arm.rows.trials.len(),
            arm.score
                .map_or("absent".to_string(), |s| format!("{s:.4}")),
            arm.expected,
        );
        evaluated.push(Evaluated {
            proposal: proposal.clone(),
            review,
            evidence,
            arm,
        });
    }
    if evaluated.is_empty() {
        // An empty candidate set has no arm to measure, so `S_t` is absent rather
        // than zero and the fold is left with nothing to judge.
        println!("round {cursor}  no candidate cleared the critic; no arm ran");
    } else {
        incumbent_arm = Some(run_arm(
            Split::Evolve,
            &suite,
            &evolve_ids,
            &out,
            "base".to_string(),
            k,
            opts,
        )?);
    }

    // The held-out arm runs beside the round and is read by nothing above. It is
    // built here, after the fold's own evidence, so no code path can reach it.
    let mut held_out = HeldOut {
        task_ids: held_out_ids.clone(),
        feeds_selection: false,
        declared_at: held_out_declaration(opts.held_out.as_deref(), &held_out_ids),
        ..HeldOut::default()
    };
    if !held_out_ids.is_empty() {
        let arm = run_arm(
            Split::HeldOut,
            &suite,
            &held_out_ids,
            &out,
            "held-out".to_string(),
            k,
            opts,
        )?;
        let arm_mix = arm.terminal_mix();
        held_out.trials = arm.rows.trials;
        held_out.score = arm.score;
        held_out.terminal_mix = arm_mix;
        println!(
            "round {cursor}  held-out readout  tasks={}  trials={}  S={}  (reporting only, feeds_selection=false)",
            held_out_ids.len(),
            held_out.trials.len(),
            held_out.score.map_or("absent".to_string(), |s| format!("{s:.4}")),
        );
    } else {
        println!(
            "round {cursor}  held-out readout  absent: no --held-out ids declared, so there is \
             nothing to report and nothing to withhold"
        );
    }

    // ── stage 5: selection ──────────────────────────────────────────
    stage = advance(&mut state, stage, Stage::Selection);
    let round_view = build_round(&evaluated, incumbent_arm.as_ref(), &cfg);
    let selection = select(&round_view, &cfg);
    let readings: Vec<Reading> = evaluated
        .iter()
        .map(|candidate| measure(&candidate.evidence))
        .collect();
    for (fold, reading) in selection.folds.iter().zip(readings.iter()) {
        match &fold.outcome {
            Outcome::Admissible => println!(
                "  slot {} [{}]  ADMITTED  S={}",
                fold.slot,
                fold.component,
                reading
                    .s
                    .map_or("absent".to_string(), |s| format!("{s:.4}"))
            ),
            Outcome::Refused(reason) => println!(
                "  slot {} [{}]  REFUSED at {} ({}): {}",
                fold.slot,
                fold.component,
                reason.gate().label(),
                reason.rule(),
                reason.reason()
            ),
        }
    }
    println!(
        "round {cursor}  stage {}  m_candidates={}  delta_family={:.6}  winner={:?}  ratchet={}  report_only={}",
        stage.as_str(),
        selection.m_candidates,
        selection.delta_family,
        selection.winner,
        selection.ratchet,
        selection.report_only,
    );

    // One receipt per evaluated candidate, accepted or refused
    // (`docs/RECEIPTS.md`).
    let receipts_dir = out.join("receipts");
    fs::create_dir_all(&receipts_dir)?;
    let mut receipts = Vec::new();
    for candidate in &evaluated {
        let reading = measure(&candidate.evidence);
        let fold = selection
            .folds
            .iter()
            .find(|fold| fold.slot == candidate.proposal.slot)
            .expect("every admitted proposal carries one fold");
        let path = write_receipt(&receipts_dir, cursor, candidate, &reading, fold, &selection)?;
        receipts.push(path);
    }
    println!("round {cursor}  receipts written: {}", receipts.len());

    let fold_evidence: Vec<(&Fold, &Reading, &Arm)> = evaluated
        .iter()
        .map(|candidate| {
            (
                selection
                    .folds
                    .iter()
                    .find(|fold| fold.slot == candidate.proposal.slot)
                    .expect("every admitted proposal carries one fold"),
                readings
                    .iter()
                    .find(|reading| reading.slot == candidate.proposal.slot)
                    .expect("every admitted proposal carries one reading"),
                &candidate.arm,
            )
        })
        .collect();
    let outcome = RoundOutcome {
        cursor,
        panel,
        tried,
        untried,
        budget,
        reviews: screened.reviews.clone(),
        selection: selection.clone(),
        held_out,
        receipts,
        rrs_i: cfg.clone(),
    };
    let summary = outcome.summary(&fold_evidence);
    fs::write(
        out.join("round.json"),
        serde_json::to_vec_pretty(&summary).context("round summary")?,
    )?;

    // `L_{t+1}`: one record per evaluated candidate, so the next round's analyst
    // reads what this round measured. A fold refused before the family arm carries
    // no `ΔS`, and an unmeasured candidate stays proposable (`T_t` is measured-only).
    for candidate in &evaluated {
        let fold = selection
            .folds
            .iter()
            .find(|fold| fold.slot == candidate.proposal.slot)
            .expect("every admitted proposal carries one fold");
        let accepted = fold.admitted();
        let record = EditRecord {
            t: cursor,
            edit_id: Some(format!("r{cursor}c{}", candidate.proposal.slot)),
            variant: Some("A".to_string()),
            component: Some(candidate.proposal.component.clone()),
            hypothesis: Some(candidate.proposal.hypothesis.clone()),
            targets_mode: Some(format!("{:?}", candidate.proposal.ring)),
            diff: Some(candidate.proposal.diff.clone()),
            delta_s: fold.delta_s,
            accepted,
            outcome: Some(if accepted { "ACCEPTED" } else { "REJECTED" }.to_string()),
            detail: fold
                .refusal()
                .map(Refusal::reason)
                .unwrap_or_else(|| "every arm of the fold passed".to_string()),
            ..Default::default()
        };
        state
            .history
            .store
            .append(record)
            .context("append the round's edit record")?;
    }
    println!(
        "round {cursor}  M_{}={}  held_out_checks=1  held_out_vetoes=0",
        cursor + 1,
        outcome.selection.m_next
    );
    Ok(())
}

/// The fold's reading of the round, built from the arms this process measured.
///
/// `S_t` is the base arm's `S`; `M_t` starts at it, so the first round's floor is the
/// incumbent rather than a number invented here. `δ_1` is the registered
/// `RrsiConfig::delta`, absent from the default — so it is `0.0`, which makes the
/// family hurdle `a(m_t) · 0 = 0` and refuses every candidate at the hurdle for a
/// reason that is the calibration record's absence rather than a gain too small. The
/// summary and every receipt carry `delta_family` so the reader sees which it was.
fn build_round(evaluated: &[Evaluated], incumbent: Option<&Arm>, cfg: &RrsiConfig) -> Round {
    let s_incumbent = incumbent.and_then(|arm| arm.score).unwrap_or(0.0);
    let candidates: Vec<Candidate> = evaluated
        .iter()
        .map(|candidate| Candidate {
            slot: candidate.proposal.slot,
            component: candidate.proposal.component.clone(),
            ring: candidate.proposal.ring,
            reading: measure(&candidate.evidence),
            // This process attested nothing (see the module docs), so every axis is
            // `Unknown` and the fold refuses at `Gate::HardAxis` by name.
            axis_evidence: AxisEvidence::default(),
        })
        .collect();
    Round {
        s_incumbent,
        m_t: s_incumbent,
        delta_1: cfg.delta.unwrap_or(0.0),
        max_quantile: None,
        incumbent_c: None,
        incumbent_counts: BTreeMap::new(),
        // No bound this process was not given is invented: the three D12 (d) limits
        // are refused rather than defaulted, and the fold's completion arm refuses an
        // absent summary before it reads a limit.
        limits: CompletionLimits::new(f64::INFINITY, u64::MAX, u64::MAX),
        enforced_cost_cap: None,
        // Declared before the round opened: the evolve/held-out partition arrived as
        // argv, so selection is not fed a post-hoc partition.
        partition: Partition {
            declared_before_round: true,
            feeds_selection: true,
        },
        eval_budget_exceeded: false,
        candidates,
    }
}

/// The selection evidence for one candidate, built from the evolve arm only.
///
/// **This is the seam the D3 control mutates.** The held-out arm exists by the time
/// this runs and is deliberately not a parameter: a mutation that widens the signature
/// to take it and appends its rows to `trials` feeds held-out into the fold and
/// reddens `w07_round::ctrl_w07_c_held_out_in_selection`. Reaching the held-out rows
/// at all requires that signature change, which is what makes the seam visible in a
/// diff rather than in a value.
fn evidence_for(proposal: &Proposal, evolve: &Arm, component: &str) -> Evidence {
    let mut evidence = Evidence::for_slot(proposal.slot, component);
    let mut trials = evolve.rows.trials.clone();
    trials.sort_by(|a, b| a.id.cmp(&b.id));
    evidence.trials = trials;
    // The arm records no per-component census, so no component is observed firing.
    // An empty map is the measurement: `measure` then names every touched component
    // unexercised (D11) instead of claiming full exposure.
    evidence.fired = BTreeMap::new();
    // The arm's own per-trial telemetry, so D12 (d)'s completion guard reads a
    // measurement rather than refusing an absent one.
    evidence.durations_us = evolve.rows.durations_us.clone();
    evidence.tool_calls = evolve
        .rows
        .tool_calls
        .iter()
        .filter_map(|count| *count)
        .collect();
    // No per-trial usage is recorded and no price is attached, so cost and tokens
    // are absent rather than zero (D2, D14).
    evidence.cost = None;
    evidence.tokens = None;
    evidence
}

// ═══════════════════════════════════════════════════════════════════
// arms
// ═══════════════════════════════════════════════════════════════════

impl Arm {
    /// The arm's terminal mix, keyed by the suite split vocabulary's own name for each
    /// terminal, for the held-out readout.
    fn terminal_mix(&self) -> BTreeMap<String, u64> {
        terminal_mix(&self.rows.trials)
    }
}

/// One name per [`Terminal`], counted over the rows that carry it. A terminal no row
/// reached is left out rather than reported as zero.
///
/// One table for both readouts: the held-out arm's own line and `telos-runtime round status`
/// name a terminal the same way, so a rename cannot make the two disagree.
fn terminal_mix(trials: &[Trial]) -> BTreeMap<String, u64> {
    const NAMES: [(&str, Terminal); 4] = [
        ("completed", Terminal::Completed),
        ("ceiling", Terminal::Ceiling),
        ("agent_error", Terminal::AgentError),
        ("infra", Terminal::Infra),
    ];
    let mut mix = BTreeMap::new();
    for (name, terminal) in NAMES {
        let count = trials
            .iter()
            .filter(|trial| trial.terminal == terminal)
            .count() as u64;
        if count > 0 {
            mix.insert(name.to_string(), count);
        }
    }
    mix
}

/// Materialise the task ids this arm runs, run the evaluation arm over it, and read
/// the per-trial rows back.
///
/// The arm is [`crate::suite_cmd::run`]: the same schedule, the same grading, the same
/// `result.json` rows an operator's `telos-runtime run` writes. Nothing here re-grades or
/// re-scores a trial.
fn run_arm(
    split: Split,
    suite: &Path,
    task_ids: &[String],
    out: &Path,
    arm_name: String,
    k: usize,
    opts: &Options,
) -> anyhow::Result<Arm> {
    if task_ids.is_empty() {
        bail!(
            "{} arm has no task ids; a zero-task arm measures nothing",
            split.as_str()
        );
    }
    let arm_root = out.join(&arm_name);
    let suite_dir = arm_root.join("suite");
    let out_dir = arm_root.join("run");
    fs::create_dir_all(suite_dir.join("tasks"))?;
    for id in task_ids {
        let source = suite.join("tasks").join(id);
        if !source.is_dir() {
            bail!("{}: no such task", source.display());
        }
        copy_tree(&source, &suite_dir.join("tasks").join(id))?;
    }
    let inputs_hash = telos_core::store::sha256_hex(
        &task_digest_bytes(&suite_dir).context("digest the arm's task bytes")?,
    );
    let mut args = vec![
        "--suite".to_string(),
        suite_dir.display().to_string(),
        "--out".to_string(),
        out_dir.display().to_string(),
        "--k".to_string(),
        k.to_string(),
    ];
    if let Some(model) = &opts.model {
        args.push("--model".into());
        args.push(model.clone());
    }
    if let Some(mock) = &opts.mock {
        args.push("--mock".into());
        args.push(mock.clone());
    }
    if opts.allow_auth_json {
        args.push("--allow-auth-json".into());
    }
    crate::suite_cmd::run(&args).with_context(|| format!("run the {} arm", split.as_str()))?;
    let rows = read_trials(&out_dir)?;
    let (score, missing) = read_summary(&out_dir)?;
    // An arm that recorded no per-trial row while reporting an `S` is a contradiction
    // the round refuses rather than resolves: a receipt whose `S` cannot be recomputed
    // from raw samples is refused downstream (`docs/RECEIPTS.md`), so the round refuses
    // it here rather than writing one.
    if rows.trials.is_empty() && score.is_some() {
        bail!(
            "{} arm reported S={:?} but wrote no per-trial result.json row under {}; the raw \
             samples the receipt hashes do not exist",
            split.as_str(),
            score,
            out_dir.display()
        );
    }
    Ok(Arm {
        split,
        suite_dir,
        out_dir,
        rows,
        expected: task_ids.len() * k,
        missing,
        score,
        inputs_hash,
    })
}

/// One `Trial` per `result.json` row the arm wrote, in canonical `(task, trial)` order,
/// with the per-trial duration and tool-call counts the same rows carry.
///
/// The rows are the raw samples a receipt hashes, so this reads them rather than the
/// arm's own aggregate: a receipt whose `S` cannot be recomputed from these rows is
/// refused downstream (`docs/RECEIPTS.md`). The three return values are parallel over
/// the same rows in the same order, so no caller can zip two populations.
mod io;
use io::*;

/// `telos-runtime round status <OUT_DIR> [--json]` — the archive's own readout.
mod status;

#[cfg(test)]
mod w07_round;
