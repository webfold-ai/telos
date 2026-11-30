//! `telos-runtime round`'s seams (`docs/waves/w07-round-v0.md` I-W07-T4).
//!
//! `ctrl-w07-c-held-out-in-selection` lives here: the round's selection evidence is
//! built from the evolve arm only, and the test fails the moment a held-out row can
//! reach it. The remaining tests carry the three properties the round's summary would
//! otherwise assert about itself — argv validation before any archive exists, a
//! receipt's hashed core over the raw samples, and the partition that keeps the two
//! populations disjoint.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use telos_core::eval::{Terminal, Trial};
use telos_core::round::evaluate::{measure, Evidence};
use telos_core::round::proposer::{changed_lines, Profile, Proposal};
use telos_core::round::selection::{select, CompletionLimits, Partition, Round};
use telos_core::round::{critic::screen, proposer::propose, Stage};
use telos_core::selection::Ring;
use serde_json::Value;

use super::*;

/// A scratch directory that removes itself, so a failed assertion leaves nothing
/// behind for the next test to read.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "intent-w07t4-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `n` graded trials over `split`'s task ids, all scoring `s`.
fn trials(split: &str, tasks: usize, s: f64) -> Vec<Trial> {
    (0..tasks)
        .map(|index| {
            Trial::new(
                format!("{split}/task_{index}/trial_0"),
                "default",
                Some(true),
                Terminal::Completed,
                BTreeMap::new(),
                None,
                s,
                1,
            )
        })
        .collect()
}

/// An arm over `split`'s rows. `inputs_hash` is a fixed stand-in: the round digests
/// the materialised task bytes, and the property under test is which rows the fold
/// reads, not what the digest is.
fn arm(split: Split, rows: Vec<Trial>) -> Arm {
    let expected = rows.len();
    Arm {
        split,
        suite_dir: PathBuf::from("/nonexistent"),
        out_dir: PathBuf::from("/nonexistent"),
        // In-plan latency and tool counts, so the completion guard reads a
        // measurement on these fixtures rather than refusing an absent one.
        rows: ArmRows {
            trials: rows,
            durations_us: vec![2_570_000; expected],
            tool_calls: vec![Some(1); expected],
        },
        expected,
        missing: Some(0),
        score: Some(0.40),
        inputs_hash: "0".repeat(64),
    }
}

fn proposal(slot: usize, component: &str) -> Proposal {
    let profile = Profile::new(0, 20, 1, 4, 4, 1, Ring::Ring1);
    let seeds = super::diagnosis(&[component.to_string()]);
    let drafts = propose(&seeds, &profile);
    drafts
        .into_iter()
        .find(|draft| draft.component == component && draft.slot == slot)
        .unwrap_or_else(|| Proposal {
            slot,
            t: 0,
            component: component.to_string(),
            hypothesis: String::new(),
            diff: String::new(),
            budget: 4,
            reserved: false,
            ring: Ring::Ring1,
        })
        .with_diff(format!(
            "--- a/{component}.md\n+++ b/{component}.md\n-old\n+new\n"
        ))
}

/// A round over `candidates`' evidence, with the hard axes left unattested exactly as
/// the command leaves them.
fn fold_over(evidences: &[Evidence]) -> telos_core::round::selection::Selection {
    let candidates = evidences
        .iter()
        .map(|evidence| telos_core::round::selection::Candidate {
            slot: evidence.slot,
            component: evidence.component.clone(),
            ring: Ring::Ring1,
            reading: measure(evidence),
            axis_evidence: AxisEvidence::default(),
        })
        .collect();
    select(
        &Round {
            s_incumbent: 0.40,
            m_t: 0.40,
            delta_1: 0.0,
            max_quantile: None,
            incumbent_c: None,
            incumbent_counts: BTreeMap::new(),
            limits: CompletionLimits::new(f64::INFINITY, u64::MAX, u64::MAX),
            enforced_cost_cap: None,
            partition: Partition {
                declared_before_round: true,
                feeds_selection: true,
            },
            eval_budget_exceeded: false,
            candidates,
        },
        &RrsiConfig::default(),
    )
}

// ── the D3 control ──────────────────────────────────────────────────

/// `ctrl-w07-c-held-out-in-selection` — held-out rows never reach the fold.
///
/// The mutation is [`super::evidence_for`] widened to take the held-out arm and
/// appending its rows. It reddens here twice over: a held-out task id appears in the
/// trial list selection read, and the evidence's own score moves off the evolve
/// aggregate. The arm it needs is built here at 1.00 against the evolve arm's 0.40, so
/// the leak is not a wash — it is a ranking inversion.
#[test]
fn ctrl_w07_c_held_out_in_selection() {
    let evolve = arm(Split::Evolve, trials("evolve", 4, 0.40));
    let held = arm(Split::HeldOut, trials("held-out", 2, 1.00));
    let draft = proposal(0, "prompt");

    let evidence = evidence_for(&draft, &evolve, "prompt");
    let reading = measure(&evidence);
    assert!(
        evidence
            .trials
            .iter()
            .all(|trial| trial.id.starts_with("evolve/")),
        "the selection evidence carries evolve rows only: {:?}",
        evidence
            .trials
            .iter()
            .map(|trial| trial.id.as_str())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        evidence.trials.len(),
        4,
        "the evolve arm's whole population"
    );
    assert_eq!(
        reading.s,
        Some(0.40),
        "S' is the evolve aggregate, not the held-out arm's 1.00"
    );

    // The mutation is not vacuous: held-out really does score higher, so a fold that
    // read it would move `S'` and would name a different trial.
    let leaked = {
        let mut rows = evolve.rows.trials.clone();
        rows.extend(held.rows.trials.iter().cloned());
        Evidence {
            trials: rows,
            ..Evidence::for_slot(0, "prompt")
        }
    };
    let leaked_reading = measure(&leaked);
    // 4 × 0.40 + 2 × 1.00 over 6 rows.
    assert_eq!(leaked_reading.s, Some(0.60), "the pooled mean, not 0.40");
    assert_ne!(
        leaked_reading.s, reading.s,
        "feeding held-out into the evidence MUST change S'"
    );
    assert!(
        leaked
            .trials
            .iter()
            .any(|trial| trial.id.starts_with("held-out/")),
        "and it MUST name a held-out trial in a list selection read"
    );

    // The fold's own view agrees: it refuses at the same arm either way, and the
    // refusal is the hard-axis arm — the arm this process cannot attest — so the
    // control cannot be satisfied by an outcome that merely happens to match.
    let selection = fold_over(std::slice::from_ref(&evidence));
    assert_eq!(selection.m_candidates, 1);
    let refusal = selection.refusals()[0].1.clone();
    assert_eq!(
        refusal.gate(),
        telos_core::round::selection::Gate::HardAxis,
        "the round refuses for the axis it cannot attest, not for the split"
    );
    assert!(
        refusal.reason().contains("authorisation"),
        "the refusal names an axis: {}",
        refusal.reason()
    );
}

// ── argv ────────────────────────────────────────────────────────────

/// Every refusal happens before an archive exists, so `--out` need not be writable
/// and a typo cannot start a round.
#[test]
fn argv_is_validated_before_any_arm_runs() {
    for args in [
        vec![
            "--suite".into(),
            "/nonexistent".into(),
            "--out".into(),
            "/tmp/x".into(),
            "--bogus".into(),
        ],
        vec![
            "--suite".into(),
            "/nonexistent".into(),
            "--out".into(),
            "/tmp/x".into(),
            "stray".into(),
        ],
        vec![
            "--suite".into(),
            "/nonexistent".into(),
            "--out".into(),
            "/tmp/x".into(),
            "--k".into(),
        ],
        vec!["--k".into(), "zero".into()],
        vec!["--k".into(), "0".into()],
        vec!["--round".into(), "later".into()],
        vec!["--mock".into(), "f.json".into()],
    ] {
        let err = parse_args(&args).expect_err(&format!("{args:?} must be refused"));
        assert!(!err.is_empty(), "{args:?} refused with an empty message");
    }
    assert!(
        parse_args(&[
            "--mock".into(),
            "f.json".into(),
            "--model".into(),
            "mock/recorded".into()
        ])
        .is_ok(),
        "--mock is admitted with the model it requires"
    );
}

// ── the partition ───────────────────────────────────────────────────

/// The evolve population and the held-out population are disjoint, and a held-out id
/// the suite does not carry is refused by name rather than dropped: a dropped id would
/// shrink the held-out set and read as a smaller readout.
#[test]
fn the_two_populations_are_disjoint_and_an_unknown_id_is_refused() {
    let scratch = Scratch::new("partition");
    for id in ["t01", "t02", "t03"] {
        fs::create_dir_all(scratch.path().join("tasks").join(id)).unwrap();
    }
    let (evolve, held) = partition(scratch.path(), Some("t03, t03")).unwrap();
    assert_eq!(
        held,
        vec!["t03".to_string()],
        "declared once, in argv order"
    );
    assert_eq!(evolve, vec!["t01".to_string(), "t02".to_string()]);
    assert!(
        !evolve.iter().any(|id| held.contains(id)),
        "a task is measured once, in one population"
    );

    let err = partition(scratch.path(), Some("t99")).expect_err("an unknown id is refused");
    assert!(
        format!("{err:#}").contains("t99"),
        "the refusal names the id: {err:#}"
    );
    let err = partition(scratch.path(), Some("t01,t02,t03")).expect_err("an empty evolve split");
    assert!(
        format!("{err:#}").contains("held-out"),
        "the refusal names what emptied: {err:#}"
    );
}

// ── receipts ────────────────────────────────────────────────────────

/// A receipt's hashed core is over the raw samples and the candidate's own edit, and
/// the round's decision fields do not enter it: an additive field must not move
/// `receipt_hash` (`docs/RECEIPTS.md`).
#[test]
fn a_receipt_hashes_the_raw_samples_and_ignores_the_decision_fields() {
    let scratch = Scratch::new("receipt");
    let rows = trials("evolve", 3, 0.5);
    let candidate = Evaluated {
        proposal: proposal(0, "prompt"),
        review: crate::round_cmd::Review {
            slot: 0,
            component: "prompt".to_string(),
            veto: false,
            reason: None,
        },
        evidence: Evidence::for_slot(0, "prompt"),
        arm: arm(Split::Evolve, rows),
    };
    let reading = measure(&candidate.evidence);
    let round_view = fold_over(std::slice::from_ref(&candidate.evidence));
    let fold = round_view.folds[0].clone();
    let path = write_receipt(scratch.path(), 3, &candidate, &reading, &fold, &round_view)
        .expect("write the receipt");

    let value: Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).expect("the receipt is JSON");
    assert_eq!(value["round"], json!(3));
    assert_eq!(value["variant"], json!("0:prompt"));
    assert_eq!(
        value["split"],
        json!("evolve"),
        "the receipt names the population it was measured on"
    );
    assert_eq!(
        value["held_out_feeds_selection"],
        json!(false),
        "D3: the receipt says held-out did not feed selection"
    );
    assert!(
        value["commit"]
            .as_str()
            .unwrap_or_default()
            .starts_with("sha256:diff-"),
        "the commit slot carries the candidate's own edit digest: {}",
        value["commit"]
    );
    assert!(
        value["samples_hash"]
            .as_str()
            .unwrap_or_default()
            .starts_with("sha256:"),
        "the raw rewards are hashed: {}",
        value["samples_hash"]
    );

    // The chain entry is the hash of the core's own canonical bytes, and the additive
    // fields are outside it: the six core keys alone reproduce `receipt_hash`, and
    // stripping every additive key reproduces it again.
    let chain = |value: &Value| {
        format!(
            "sha256:{}",
            telos_core::store::sha256_hex(core_canonical(value).as_bytes())
        )
    };
    assert_eq!(
        value["receipt_hash"],
        json!(chain(&value)),
        "receipt_hash is the chain over the core keys, recomputable from the file"
    );
    let mut stripped = value.clone();
    let object = stripped.as_object_mut().unwrap();
    for field in [
        "S",
        "S_incumbent",
        "delta_S",
        "floor",
        "rule_fired",
        "held_out_feeds_selection",
        "endpoints",
        "fired_census",
        "usage_census",
        "receipt_hash",
    ] {
        object.remove(field);
    }
    assert_eq!(
        value["receipt_hash"],
        json!(chain(&stripped)),
        "additive decision fields MUST NOT move the receipt hash"
    );

    // And the samples hash is not vacuous: a different reward moves it.
    let other = arm(Split::Evolve, trials("evolve", 3, 0.6));
    let mutated = Evaluated {
        arm: other,
        ..candidate
    };
    let mutated_path = write_receipt(scratch.path(), 3, &mutated, &reading, &fold, &round_view)
        .expect("write the second receipt");
    let mutated_value: Value = serde_json::from_slice(&fs::read(mutated_path).unwrap()).unwrap();
    assert_ne!(
        mutated_value["samples_hash"], value["samples_hash"],
        "a mutated raw reward MUST move samples_hash"
    );
}

/// The six core keys as `ReceiptCore::canonical` renders them, read back out of an
/// encoded receipt so the chain entry is recomputable from the file alone.
fn core_canonical(value: &Value) -> String {
    // A string field renders as its contents, not as JSON: `ReceiptCore::canonical`
    // formats the Rust value, so a reader recomputing the chain must unquote it.
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_string();
    format!(
        "round={}\nvariant={}\ncommit={}\ninputs_hash={}\nsamples_hash={}\ntokens_hash={}\n",
        value["round"].as_u64().unwrap_or_default(),
        text("variant"),
        text("commit"),
        text("inputs_hash"),
        text("samples_hash"),
        text("tokens_hash"),
    )
}

/// The arm's own `result.json` rows become the round's evidence, in canonical order,
/// with the per-trial telemetry the completion guard reads. A row with no tool-call
/// count contributes no sample rather than a zero.
#[test]
fn an_arm_row_becomes_a_trial_and_its_telemetry() {
    let scratch = Scratch::new("rows");
    let trial_dir = scratch.path().join("t01").join("trial_0");
    fs::create_dir_all(&trial_dir).unwrap();
    fs::write(
        trial_dir.join("result.json"),
        serde_json::to_vec(&json!({
            "schema": "intent.trial/2",
            "task": "t01",
            "trial": 0,
            "reward": 1.0,
            "reward_millionths": 1_000_000,
            "graded": true,
            "terminal": "completed",
            "wall_ms": 2570,
            "tool_calls": 3,
        }))
        .unwrap(),
    )
    .unwrap();
    let second = scratch.path().join("t02").join("trial_0");
    fs::create_dir_all(&second).unwrap();
    fs::write(
        second.join("result.json"),
        serde_json::to_vec(&json!({
            "schema": "intent.trial/2",
            "task": "t02",
            "trial": 0,
            "reward": 0.0,
            "reward_millionths": 0,
            // A destroyed trial: `Trial::graded` is `None` for it, which is what
            // `aggregate` counts as missing against the full denominator.
            "graded": Value::Null,
            "terminal": "infra",
            "wall_ms": 10,
        }))
        .unwrap(),
    )
    .unwrap();

    let rows = read_trials(scratch.path()).expect("read the arm");
    let trials = &rows.trials;
    let durations_us = &rows.durations_us;
    let tool_calls = &rows.tool_calls;
    assert_eq!(trials.len(), 2, "one trial per result.json row");
    assert_eq!(
        trials.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        ["t01/trial_0", "t02/trial_0"],
        "canonical (task, trial) order, not directory order"
    );
    assert_eq!(trials[0].s, 1.0);
    assert_eq!(trials[0].terminal, Terminal::Completed);
    assert_eq!(trials[0].graded, Some(true));
    assert_eq!(trials[1].terminal, Terminal::Infra);
    assert_eq!(trials[1].graded, None, "a destroyed trial carries no grade");
    assert_eq!(
        durations_us,
        &vec![2_570_000, 10_000],
        "wall_ms read as microseconds, once per trial"
    );
    assert_eq!(
        tool_calls,
        &vec![Some(3), None],
        "a row with no tool-call count contributes no sample, never a zero"
    );

    // The arm carries the telemetry the rows recorded, so the round's evidence is the
    // arm's own measurement rather than a fixture's constant.
    let read = Arm {
        split: Split::Evolve,
        suite_dir: PathBuf::from("/nonexistent"),
        out_dir: PathBuf::from("/nonexistent"),
        rows: ArmRows {
            trials: rows.trials,
            durations_us: rows.durations_us,
            tool_calls: rows.tool_calls,
        },
        expected: 2,
        missing: Some(1),
        score: Some(0.5),
        inputs_hash: "0".repeat(64),
    };
    let draft = proposal(0, "prompt");
    let evidence = evidence_for(&draft, &read, "prompt");
    let reading = measure(&evidence);
    assert_eq!(reading.aggregate.total_trials, 2);
    assert_eq!(
        reading.aggregate.destroyed_trials, 1,
        "the infra trial is destroyed"
    );
    assert_eq!(
        reading.s,
        Some(0.5),
        "missing = 0 over the full denominator: 1.0 + 0.0 over 2"
    );
    assert_eq!(
        reading.p90_duration_us,
        Some(2_570_000),
        "the completion guard reads the arm's own clock, not an absent summary"
    );
    assert_eq!(
        reading.median_tool_calls,
        Some(3),
        "and its own tool-call census, from the one row that carries one"
    );
}

/// An arm row whose terminal the round does not know is refused by name rather than
/// read as `completed`.
#[test]
fn an_unknown_terminal_is_refused_by_name() {
    let scratch = Scratch::new("terminal");
    let trial_dir = scratch.path().join("t01").join("trial_0");
    fs::create_dir_all(&trial_dir).unwrap();
    fs::write(
        trial_dir.join("result.json"),
        serde_json::to_vec(&json!({
            "task": "t01", "trial": 0, "terminal": "cancelled",
        }))
        .unwrap(),
    )
    .unwrap();
    let err = read_trials(scratch.path()).expect_err("an unknown terminal is refused");
    assert!(
        format!("{err:#}").contains("cancelled"),
        "the refusal names the value it did not recognise: {err:#}"
    );
}

/// A receipt names the exposure it could not observe rather than claiming it.
#[test]
fn a_receipt_reports_absent_exposure_and_absent_usage() {
    let scratch = Scratch::new("absent");
    let candidate = Evaluated {
        proposal: proposal(0, "prompt"),
        review: crate::round_cmd::Review {
            slot: 0,
            component: "prompt".to_string(),
            veto: false,
            reason: None,
        },
        evidence: Evidence::for_slot(0, "prompt"),
        arm: arm(Split::Evolve, trials("evolve", 2, 0.5)),
    };
    let reading = measure(&candidate.evidence);
    let selection = fold_over(std::slice::from_ref(&candidate.evidence));
    let path = write_receipt(
        scratch.path(),
        0,
        &candidate,
        &reading,
        &selection.folds[0],
        &selection,
    )
    .expect("write the receipt");
    let value: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();

    assert!(
        value.get("fired").is_none(),
        "no component census exists, so `fired` is omitted rather than an empty map that \
         would read as full exposure: {}",
        value
    );
    assert!(
        value["fired_census"]
            .as_str()
            .unwrap_or_default()
            .contains("absent"),
        "and the omission is named in the receipt: {}",
        value["fired_census"]
    );
    assert_eq!(
        value["unexercised"],
        json!(["prompt"]),
        "and the component the round could not observe firing is named (D11)"
    );
    for field in ["usage_semantics", "served_model", "strata"] {
        assert!(
            value.get(field).is_none(),
            "no {field} exists for this arm, so the receipt omits it rather than inventing one"
        );
    }
    assert!(
        value["usage_census"]
            .as_str()
            .unwrap_or_default()
            .contains("absent"),
        "and the omission is named in the receipt: {}",
        value["usage_census"]
    );
}

// ── the stages ──────────────────────────────────────────────────────

/// The critic's veto is load-bearing on this path: an empty draft changes no line, so
/// it never reaches an arm and costs no trial.
#[test]
fn a_draft_with_no_diff_never_reaches_evaluate() {
    let profile = Profile::new(0, 20, 1, 4, 4, 1, Ring::Ring1);
    let drafts = propose(
        &super::diagnosis(&["prompt".into(), "memory".into()]),
        &profile,
    );
    assert_eq!(drafts.len(), 2);
    assert!(drafts.iter().all(|draft| changed_lines(&draft.diff) == 0));

    let screened = screen(&drafts);
    assert!(
        screened.admitted.is_empty(),
        "an empty diff tests nothing, so the critic refuses it"
    );
    assert_eq!(screened.reviews.len(), 2);
    for review in &screened.reviews {
        assert!(review.veto);
        assert_eq!(
            review.reason.as_ref().map(|reason| reason.rule()),
            Some("no_op"),
            "the refusal is named: {:?}",
            review.reason_text()
        );
    }

    // Filling the diff admits it, so the veto is the screen and not the shape of the
    // proposal.
    let filled: Vec<Proposal> = drafts
        .iter()
        .map(|draft| proposal(draft.slot, &draft.component))
        .collect();
    assert_eq!(screen(&filled).admitted.len(), filled.len());
}

/// The round walks `Stage::ORDER` and no further: the driver's cursor comes from the
/// enum, not from a hand-maintained list.
#[test]
fn the_round_walks_the_declared_stage_order_and_stops() {
    let mut state = telos_core::round::RoundState::new(
        telos_core::history::History::new(telos_core::history::MemStore::default()),
        0,
    );
    let mut walked = vec![state.stage()];
    while state.advance() {
        walked.push(state.stage());
    }
    assert_eq!(walked, Stage::ORDER.to_vec());
    assert_eq!(walked.last(), Some(&Stage::Selection));
    assert!(!state.advance(), "selection ends the round");
}

/// The `--out` guard: an existing archive is never written into.
#[test]
fn a_non_empty_out_is_refused() {
    let scratch = Scratch::new("out");
    let suite = scratch.path().join("suite");
    fs::create_dir_all(suite.join("tasks").join("t01")).unwrap();
    fs::create_dir_all(scratch.path().join("out").join("keep")).unwrap();
    let opts = Options {
        suite: Some(suite.display().to_string()),
        out: Some(scratch.path().join("out").display().to_string()),
        ..Options::default()
    };
    let err = round(&opts).expect_err("a populated --out is refused");
    assert!(
        format!("{err:#}").contains("must be empty"),
        "the refusal names the guard: {err:#}"
    );
    assert!(
        !suite.join("tasks").join("t01").join("keep").exists(),
        "the refusal precedes every write into the archive"
    );
}

/// A suite path that is not a suite is refused before any directory is created.
#[test]
fn a_directory_without_tasks_is_not_a_suite() {
    let scratch = Scratch::new("nosuite");
    let opts = Options {
        suite: Some(scratch.path().display().to_string()),
        out: Some(scratch.path().join("out").display().to_string()),
        ..Options::default()
    };
    let err = round(&opts).expect_err("no tasks/ means no suite");
    assert!(
        format!("{err:#}").contains("tasks"),
        "the refusal names what is missing: {err:#}"
    );
    assert!(
        !scratch.path().join("out").exists(),
        "the refusal precedes every write"
    );
}

/// `Terminal` is compared and rendered by the arm reader; the split vocabulary's own
/// names are what `eval.json` writes, so the round's readout uses those.
#[test]
fn the_terminal_mix_uses_the_suite_vocabulary() {
    let rows = vec![
        Trial::new(
            "a",
            "default",
            Some(true),
            Terminal::Completed,
            BTreeMap::new(),
            None,
            1.0,
            1,
        ),
        Trial::new(
            "b",
            "default",
            Some(true),
            Terminal::Ceiling,
            BTreeMap::new(),
            None,
            0.0,
            1,
        ),
        Trial::new(
            "c",
            "default",
            None,
            Terminal::Infra,
            BTreeMap::new(),
            None,
            0.0,
            1,
        ),
    ];
    let mix = arm(Split::Evolve, rows).terminal_mix();
    assert_eq!(mix.get("completed"), Some(&1));
    assert_eq!(mix.get("ceiling"), Some(&1));
    assert_eq!(mix.get("infra"), Some(&1));
    assert!(
        !mix.contains_key("agent_error"),
        "a terminal the arm never hit is absent, not a zero"
    );
}
