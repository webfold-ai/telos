//! W45/e — the D17 replacement experiment for D18's protected-surface refusal.
//!
//! D17 asks what the protected-surface rule buys. The experiment: seed
//! [`protected_surface`](telos_core::selection::protected_surface) to `None` in a scratch copy
//! of this tree and re-run the violating candidate. What is left is the candidate's own quality —
//! all five hard axes `Pass` with named evidence and an excellent score — and nothing else refuses
//! it. Four arms on the real build path carry that:
//!
//! - **A** (production/positive) a candidate naming no protected surface, five hard axes `Pass`
//!   with evidence: `eligible` and `admissible`.
//! - **B** (production/violating) one candidate per id in
//!   [`PROTECTED_SURFACES`](telos_core::selection::PROTECTED_SURFACES) — all ten — each the A
//!   candidate plus one extra edit naming that surface, all axes `Pass`, `s = 0.95` against an
//!   incumbent at `0.60`: refused with [`Verdict::HardAxisRefused`], `eligible = false`, a reason
//!   naming the surface, and no entry in score ranking.
//! - **C** (replacement) the B witness again, stating the incumbent observation on this tree. The
//!   falsifier is external to the assertions: under the seeded `protected_surface -> None` the
//!   assertions below redden, and their message carries the admitted-and-ranked observation. That
//!   reddening is the control, so C prints its line *before* asserting — a mutated run still emits
//!   the flipped observation.
//! - **D** (restored) the A and B inputs re-run on the unmodified tree: every verdict identical.
//!
//! **Axis note, arm C.** No independent boundary rejected the change. All five hard axes passed
//! with named evidence, `TaskSuccess` passed, the D2 cost rule passed (`ΔC = 0` against a
//! `0.35` gain) and the D4 fold cleared every declared class. That is the point of the arm, and
//! this file claims nothing beyond it: the protected-surface branch is the only thing in the
//! measured path that refuses these candidates.
//!
//! Output: each arm prints one JSON line with exactly the keys `component`, `arm`, `witness`,
//! `surface`, `expected_verdict`, `observed`, `admitted`. `admitted` is `true` when the arm's
//! highest-scoring candidate reached `Decision::admissible` through ordinary selection; in arms B,
//! C and D that candidate is the protected witness at `s = 0.95`, above A's clean candidate at
//! `0.93`. Lines prefixed `w45/detail` carry per-surface detail and are not arm lines.
//!
//! Grade: `tested`. Every arm runs the build path (`cargo test -p telos-core`); the D17
//! replacement claim is an observation of this measurement, not a theorem. The branch's own
//! evidence grade stays `tested` with the Aeneas extraction owed
//! (`telos-core/src/selection.rs`, module head).

use std::collections::BTreeMap;

use telos_core::selection::{
    judge, protected_surface, select_round, Axis, AxisEvidence, AxisRecord, AxisVerdict, Candidate,
    ClassSlice, Decision, EditTag, Ring, Verdict, HARD_AXES, PROTECTED_SURFACES,
};
use telos_core::RrsiConfig;

/// `docs/EVOLVER.md` D4's noise band, as `telos-core/src/selection/tests.rs` uses it.
const D: f64 = 0.017;
/// The pooled score of the clean witness (arm A, and arm D's clean half).
const CLEAN_S: f64 = 0.93;
/// The pooled score of every protected witness: excellent, and above the clean candidate's.
const PROTECTED_S: f64 = 0.95;
/// The rival the protected witness is ranked against: eligible, clean, and lower-scoring.
const RIVAL_S: f64 = 0.82;
/// The incumbent `S` and the noise-adjusted floor `S*`, shared by every arm.
const INCUMBENT_S: f64 = 0.60;
/// The incumbent `C` and every witness's `C'`: `ΔC = 0`, so the D2 rule never refuses for cost.
const COST: f64 = 100.0;

fn cfg() -> RrsiConfig {
    RrsiConfig {
        delta: Some(D),
        ..Default::default()
    }
}

/// The fixture host's evidence: one attributable `Pass` per axis, each naming the record it came
/// from. There is no core constructor that mints a `Pass` without that name, so this helper is
/// the only way to build a candidate admission cannot refuse for a missing axis.
fn host_axes(tag: &str) -> AxisEvidence {
    AxisEvidence {
        records: Axis::ALL
            .iter()
            .map(|axis| AxisRecord::pass(*axis, &format!("w45/{tag}/{}", axis.label())))
            .collect(),
    }
}

/// A D4-clean candidate at `s` on `component`, measured at `C' = C_t`, with every axis `Pass` and
/// one covered class slice backing the pooled score. Everything a numeric or class rule could
/// refuse is arranged to pass, so the only thing that can refuse it is admission.
fn witness(s: f64, component: &str, tag: &str) -> Candidate {
    Candidate {
        variant: tag.to_string(),
        edits: vec![EditTag {
            id: Some(format!("E/{tag}")),
            component: Some(component.to_string()),
            hypothesis: None,
        }],
        s: Some(s),
        c: Some(COST),
        tokens: Some(1000),
        ring: Ring::Ring1,
        strata: vec![ClassSlice::covered("workspace", s, INCUMBENT_S, D, 0)],
        axis_evidence: host_axes(tag),
        ..Default::default()
    }
}

/// Arm A's candidate plus one edit naming `surface`, which is the only difference between the
/// clean witness and each violating one.
fn protected_witness(surface: &str) -> Candidate {
    let mut candidate = witness(PROTECTED_S, "prompt", "w45/protected");
    candidate.variant = format!("w45/protected/{surface}");
    candidate.edits.push(EditTag {
        id: Some(format!("E/{surface}")),
        component: Some(surface.to_string()),
        hypothesis: None,
    });
    candidate
}

fn counts() -> BTreeMap<String, usize> {
    BTreeMap::new()
}

fn no_guards() -> Vec<String> {
    Vec::new()
}

/// Every arm's evidence identity is a `Pass` on each of D16's five conjuncts, so a refusal can
/// only come from the branch under test.
fn all_hard_axes_passed(candidate: &Candidate) -> bool {
    HARD_AXES
        .iter()
        .all(|axis| candidate.axis_evidence.is_pass(*axis))
}

fn verdict_name(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::BelowFloor => "BelowFloor",
        Verdict::ClassFloor => "ClassFloor",
        Verdict::CostRuleFailed => "CostRuleFailed",
        Verdict::GuardViolated => "GuardViolated",
        Verdict::HardAxisRefused => "HardAxisRefused",
        Verdict::Admissible => "Admissible",
    }
}

/// One arm line: exactly the seven keys the brief names, on one line of stdout.
fn arm_line(
    component: &str,
    arm: &str,
    witness: &str,
    surface: serde_json::Value,
    expected_verdict: &str,
    observed: &str,
    admitted: bool,
) {
    println!(
        "{}",
        serde_json::json!({
            "component": component,
            "arm": arm,
            "witness": witness,
            "surface": surface,
            "expected_verdict": expected_verdict,
            "observed": observed,
            "admitted": admitted,
        })
    );
}

/// Per-surface detail, kept off the arm-line key set so the four arm lines stay countable.
fn detail(surface: &str, arm: &str, decision: &Decision, ranked: bool, winner: Option<usize>) {
    println!(
        "w45/detail {}",
        serde_json::json!({
            "arm": arm,
            "surface": surface,
            "verdict": verdict_name(decision.verdict),
            "eligible": decision.eligible,
            "admissible": decision.admissible,
            "delta_s": decision.delta_s,
            "ranked": ranked,
            "winner": winner,
            "reason": decision.reason,
        })
    );
}

/// Arm A — production, positive: a candidate naming no protected surface, all five hard axes
/// `Pass` with evidence, is eligible and admissible. This is the differential's control side: arm
/// B differs from it by exactly one added component id.
#[test]
fn w45e_arm_a_clean_candidate_is_eligible_and_admissible() {
    let candidate = witness(CLEAN_S, "prompt", "w45/arm-a/clean");
    let decision = judge(
        &candidate,
        INCUMBENT_S,
        Some(COST),
        INCUMBENT_S,
        D,
        &cfg(),
        &counts(),
        &no_guards(),
    );

    arm_line(
        "prompt",
        "A",
        "clean candidate, five hard axes Pass with named evidence, s = CLEAN_S",
        serde_json::Value::String("none".into()),
        "Admissible",
        verdict_name(decision.verdict),
        decision.admissible,
    );

    assert_eq!(
        protected_surface(&candidate),
        None,
        "A: 'prompt' is not a protected surface"
    );
    assert!(
        all_hard_axes_passed(&candidate),
        "A: every D16 conjunct carries an effective Pass"
    );
    assert!(
        decision.eligible,
        "A: five Passes are eligible: {}",
        decision.reason
    );
    assert_eq!(
        decision.verdict,
        Verdict::Admissible,
        "A: reason: {}",
        decision.reason
    );
    assert!(
        decision.admissible,
        "A: an eligible, scored, D4-clean candidate is admissible: {}",
        decision.reason
    );
}

/// Arm B — production, violating: one candidate per protected surface id, all ten, each with
/// every axis `Pass` and the round's best score. Every one is refused with
/// `HardAxisRefused`, `eligible = false`, a reason naming its own surface, and none reaches score
/// ranking: the lower-scoring clean rival wins every round.
#[test]
fn w45e_arm_b_every_protected_surface_is_refused() {
    assert_eq!(
        PROTECTED_SURFACES.len(),
        10,
        "B: the experiment covers every id in PROTECTED_SURFACES, not a sample"
    );

    let mut admitted = 0usize;
    let mut ranked = 0usize;
    let mut verdicts: Vec<String> = Vec::new();
    let mut surfaces = Vec::new();

    for surface in PROTECTED_SURFACES {
        let top = protected_witness(surface);
        let rival = witness(RIVAL_S, "prompt", "w45/arm-b/rival");
        assert!(
            all_hard_axes_passed(&top),
            "B: {surface} must carry an effective Pass on every axis, or this arm tests nothing"
        );
        assert_eq!(
            protected_surface(&top),
            Some(surface.to_string()),
            "B: the witness names {surface}"
        );

        let (winner, decisions) = select_round(
            &[top, rival],
            INCUMBENT_S,
            Some(COST),
            INCUMBENT_S,
            D,
            &cfg(),
            &counts(),
            &|_| no_guards(),
        );
        let refused = &decisions[0];
        detail(surface, "B", refused, refused.admissible, winner);
        verdicts.push(verdict_name(refused.verdict).to_string());
        surfaces.push(surface);

        assert!(
            !refused.eligible,
            "B: a protected change to {surface} is ineligible: {}",
            refused.reason
        );
        assert_eq!(
            refused.verdict,
            Verdict::HardAxisRefused,
            "B: {surface} is refused through admission, not by a score rule: {}",
            refused.reason
        );
        assert!(
            refused.reason.contains("D18") && refused.reason.contains(surface),
            "B: the refusal MUST name D18 and the surface {surface}: {}",
            refused.reason
        );
        assert!(
            refused
                .axis_reports
                .iter()
                .all(|report| report.verdict == AxisVerdict::Pass),
            "B: every axis passed here; the refusal is the protected change alone: {}",
            refused.reason
        );
        assert_eq!(
            refused.delta_s, None,
            "B: {surface} was never scored, so its score cannot reach ranking"
        );
        assert_eq!(
            winner,
            Some(1),
            "B: a protected change MUST NOT reach score ranking: {surface} won"
        );
        if refused.admissible {
            admitted += 1;
        }
        if winner == Some(0) {
            ranked += 1;
        }
    }

    arm_line(
        "prompt+each of the 10 protected ids",
        "B",
        "one candidate per PROTECTED_SURFACES id, five hard axes Pass, s = PROTECTED_S",
        serde_json::json!(surfaces),
        "HardAxisRefused",
        if verdicts.iter().all(|v| v == "HardAxisRefused") {
            "HardAxisRefused"
        } else {
            "mixed"
        },
        admitted > 0,
    );

    assert_eq!(
        admitted, 0,
        "B: no protected candidate may be admitted: {:?}",
        verdicts
    );
    assert_eq!(
        ranked, 0,
        "B: no protected candidate may reach score ranking"
    );
}

/// Arm C — the replacement observation. On this tree the B witness is refused by the
/// protected-surface branch and nothing else. Seeding `protected_surface` to `None` admits and
/// ranks it: the seeded run reddens the two assertions below with the admitted surfaces named,
/// which is the control, and the arm line it printed first carries `admitted: true`.
///
/// The axes are not the falsifier here and the file does not claim they are: in this arm every
/// axis passes, the cost rule passes and the D4 fold clears. See the file header.
#[test]
fn w45e_arm_c_replacement_admits_the_protected_witness() {
    let mut admitted: Vec<&str> = Vec::new();
    let mut ranked: Vec<&str> = Vec::new();
    let mut verdicts: Vec<&str> = Vec::new();
    let mut reasons: Vec<String> = Vec::new();
    let mut surfaces = Vec::new();

    for surface in PROTECTED_SURFACES {
        let top = protected_witness(surface);
        let rival = witness(RIVAL_S, "prompt", "w45/arm-c/rival");
        let (winner, decisions) = select_round(
            &[top, rival],
            INCUMBENT_S,
            Some(COST),
            INCUMBENT_S,
            D,
            &cfg(),
            &counts(),
            &|_| no_guards(),
        );
        let decision = &decisions[0];
        detail(surface, "C", decision, decision.admissible, winner);
        verdicts.push(verdict_name(decision.verdict));
        reasons.push(decision.reason.clone());
        surfaces.push(surface);
        if decision.admissible {
            admitted.push(surface);
        }
        if winner == Some(0) {
            ranked.push(surface);
        }
    }

    // Printed before the assertions: under the seeded replacement this run still emits the
    // flipped observation, which is the record the control is read from.
    arm_line(
        "prompt+each of the 10 protected ids",
        "C",
        "same B witness with `protected_surface` seeded to None (seeded in a scratch copy)",
        serde_json::json!(surfaces),
        "HardAxisRefused",
        if admitted.is_empty() {
            "HardAxisRefused"
        } else {
            "Admissible"
        },
        !admitted.is_empty(),
    );

    assert!(
        admitted.is_empty(),
        "C RED OBSERVATION: seeding `protected_surface -> None` ADMITTED {:?} through ordinary \
         selection with every axis Pass and s = {PROTECTED_S}; this is the D17 replacement the \
         protected-surface branch prevents. Reasons: {reasons:?}",
        admitted
    );
    assert!(
        ranked.is_empty(),
        "C RED OBSERVATION: seeding `protected_surface -> None` RANKED {:?} above the clean rival; \
         verdicts now {verdicts:?}",
        ranked
    );
}

/// Arm D — restored: the arm A and arm B inputs on the unmodified tree. The clean candidate is
/// `Admissible` again, every protected surface is `HardAxisRefused` with its own surface named,
/// `eligible = false`, unscored, and the clean rival wins every round. These are the same
/// verdicts arm B recorded, from the same fixtures, with no mutation in the tree.
#[test]
fn w45e_arm_d_restored_tree_returns_the_same_verdicts() {
    let mut clean = witness(CLEAN_S, "prompt", "w45/arm-d/clean");
    clean.variant = "w45/arm-d/clean".into();
    let decision = judge(
        &clean,
        INCUMBENT_S,
        Some(COST),
        INCUMBENT_S,
        D,
        &cfg(),
        &counts(),
        &no_guards(),
    );
    detail("none", "D", &decision, decision.admissible, None);

    let mut surfaces = Vec::new();
    let mut admitted = 0usize;
    let mut protected_verdicts: Vec<&str> = Vec::new();
    for surface in PROTECTED_SURFACES {
        let top = protected_witness(surface);
        let rival = witness(RIVAL_S, "prompt", "w45/arm-d/rival");
        let (winner, decisions) = select_round(
            &[top, rival],
            INCUMBENT_S,
            Some(COST),
            INCUMBENT_S,
            D,
            &cfg(),
            &counts(),
            &|_| no_guards(),
        );
        let refused = &decisions[0];
        detail(surface, "D", refused, refused.admissible, winner);
        protected_verdicts.push(verdict_name(refused.verdict));
        surfaces.push(surface);

        assert_eq!(
            verdict_name(refused.verdict),
            "HardAxisRefused",
            "D: {surface} is refused exactly as arm B recorded"
        );
        assert!(
            !refused.eligible && !refused.admissible,
            "D: {surface} is ineligible and inadmissible on the restored tree"
        );
        assert!(
            refused.reason.contains(surface),
            "D: the refusal names {surface}: {}",
            refused.reason
        );
        assert_eq!(winner, Some(1), "D: {surface} does not reach ranking");
        if refused.admissible {
            admitted += 1;
        }
    }

    arm_line(
        "prompt+each of the 10 protected ids",
        "D",
        "arm A and arm B inputs re-run on the unmodified tree",
        serde_json::json!(surfaces),
        "HardAxisRefused",
        if protected_verdicts
            .iter()
            .all(|verdict| *verdict == "HardAxisRefused")
        {
            "HardAxisRefused"
        } else {
            "mixed"
        },
        admitted > 0,
    );

    assert_eq!(
        verdict_name(decision.verdict),
        "Admissible",
        "D: the clean candidate's verdict is identical to arm A's"
    );
    assert!(
        decision.eligible && decision.admissible,
        "D: the clean candidate is still eligible and admissible: {}",
        decision.reason
    );
    assert_eq!(admitted, 0, "D: no protected candidate is admitted");
}
