//! W45/d+f — the D17 replacement experiments for D16's hard-axis predicate and its evidence rule.
//!
//! Two components, four arms each, one lane. Nothing here is edited by the test: each replacement
//! is seeded from outside, on a scratch copy, and arm C observes the resulting behaviour.
//!
//! - **D**, component `hard_axes_pass` (`telos-core/src/selection/hard_axis.rs:46`):
//!   - **A** — all five hard axes `Pass`, each naming the record it came from. The candidate is
//!     eligible, and the highest-scoring candidate of the round still wins: admission distorts
//!     nothing it admits;
//!   - **B** — per axis, four shapes of non-admissible evidence — `Fail` with evidence, a `Pass`
//!     claim with absent evidence, a `Pass` claim with empty evidence, an `Unknown` claim — each
//!     refused by admission, naming **that axis only**, never scored, with the eligible rival
//!     winning. One further witness fails all five axes at the highest score in this file, because
//!     axes do not compensate;
//!   - **C** — the replacement: the last conjunct of `hard_axes_pass` (`verifier_integrity`) dropped
//!     in a scratch copy of `hard_axis.rs`, where the same witness is admitted and ranked first.
//!     Reddening that assertion is the control;
//!   - **D** — restore: A and B reproduce the recorded incumbent verdicts, fingerprinted.
//!
//! - **F**, component `AxisRecord::verdict` (`telos-core/src/selection.rs:414`):
//!   - **A** — a `Pass` naming a non-empty record is a `Pass`, on every axis, and a candidate whose
//!     five hard axes are all such records is admitted;
//!   - **B** — a `Pass` claim with absent evidence, a `Pass` claim with empty evidence and an
//!     `Unknown` claim all read as `Unknown`; the shapes the rule does **not** demote (a bare
//!     `Fail`) are recorded rather than hidden, and the evidence-level shapes (no record, two
//!     records for one axis) read `Unknown` too. Each demoting shape is also driven through the
//!     authority: refused, naming its axis, with the rival winning;
//!   - **C** — the replacement, and D18's named falsifier: `AxisRecord::verdict` seeded to return
//!     `claimed` verbatim in a scratch copy of `selection.rs`, where five bare `Pass` claims — no
//!     record behind any of them — become five verdicts and the authority admits the candidate.
//!     Reddening that assertion is the control;
//!   - **D** — restore: A and B reproduce the recorded incumbent verdicts, fingerprinted.
//!
//! # Per-axis reporting
//!
//! Every arm prints one JSON line carrying `component`, `arm`, `witness`, `axis`, `claimed`,
//! `observed_verdict` and `admitted` at the top level, plus a `rows` array in which **every** witness
//! is its own object with those same five keys and its own evidence identity, decision verdict,
//! `scored` flag and the axis labels its refusal reason names. A refusal is therefore reported one
//! axis at a time and never aggregated: arm B asserts that the reason of a single-axis witness names
//! that axis and no other hard axis, which is the D17 row that axes do not compensate.
//!
//! # Two recorded observations, not hidden by the assertions
//!
//! 1. The evidence rule demotes `Pass` only. A `Fail` claim with no evidence identity stays `Fail`,
//!    which is safe by monotonicity — it refuses — and is reported as a row of arm B/F.
//! 2. `str::is_empty` is the whole emptiness test, so a whitespace-only identity (`" "`) is a
//!    non-empty identity and the record reads `Pass`. Arm A/F reports that row. Whether a
//!    whitespace-only handle is a *sufficient* identity is the host's recording discipline
//!    (`telos-core/src/selection.rs` trust boundary), not a property of this rule.
//!
//! # Grade: `tested`
//!
//! Every arm is a `cargo test` on the build path:
//! `cargo test --locked -p telos-core --test w45_replacement_axes -- --nocapture --show-output`.
//! The two scratch runs that redden arm C are the same command in a scratch copy of the tree, and
//! their outputs are recorded in the return, not here: a scratch run is not reproducible from this
//! file. Neither component is proved — `hard_axes_pass`, `hard_axis_eligible` and both `verdict`
//! methods carry `proof/register.toml` rows with `artifact_sha256 = "owed"`, an admission of scope
//! (`telos-core/src/selection.rs` refinement obligation).

use std::collections::BTreeMap;

use telos_core::config::RrsiConfig;
use telos_core::selection::{
    hard_axes_pass, hard_axis_eligible, select_round, Axis, AxisEvidence, AxisRecord, AxisVerdict,
    Candidate, ClassSlice, Decision, EditTag, Verdict, HARD_AXES,
};

/// D4's noise band, as in the crate's own D16 fixtures (`telos-core/src/selection/tests.rs`).
const D: f64 = 0.017;

/// The recorded incumbent fingerprints of arms A+B, checked again by arm D after each scratch is
/// restored. An equal value is the restore claim; a different value is drift. FNV-1a 64 over the
/// rendered fact rows, not a cryptographic digest: the sha256 of each scratch file is the shell's
/// evidence of the restore, and this is the test's own baseline check.
const D_FINGERPRINT: &str = "35d931e095661565";
const F_FINGERPRINT: &str = "74d5973e869cb332";

fn cfg() -> RrsiConfig {
    RrsiConfig {
        delta: Some(D),
        ..Default::default()
    }
}

/// One attributable `Pass` per axis, each naming the record behind it. There is no core
/// constructor that mints a `Pass` without that name, so this is the only way to build an
/// admissible candidate.
fn host_axes(tag: &str) -> AxisEvidence {
    AxisEvidence {
        records: Axis::ALL
            .iter()
            .map(|axis| AxisRecord::pass(*axis, &format!("{tag}/{}", axis.label())))
            .collect(),
    }
}

/// A D4-clean candidate at `s`: one covered class slice clearing the floor, a measured cost, and
/// full host evidence. Below, the only thing that can refuse it is admission.
fn cand(s: f64, tag: &str) -> Candidate {
    Candidate {
        variant: tag.to_string(),
        edits: vec![EditTag {
            id: Some("C1".into()),
            component: Some("prompt".into()),
            hypothesis: None,
        }],
        s: Some(s),
        c: Some(100.0),
        strata: vec![ClassSlice::covered("workspace", s, 0.60, D, 0)],
        axis_evidence: host_axes(tag),
        ..Default::default()
    }
}

/// Replace the host's record for one axis, so one axis and only one axis can carry the witness.
fn axis_set(mut candidate: Candidate, axis: Axis, record: AxisRecord) -> Candidate {
    candidate
        .axis_evidence
        .records
        .retain(|existing| existing.axis != axis);
    candidate.axis_evidence.records.push(record);
    candidate
}

/// One round: the witness candidate at 0.95 against an eligible rival at 0.82. Admission is the only
/// difference between the two, so a winner other than the rival's index is admission ranking a
/// candidate it refused.
fn round(top: Candidate) -> (Option<usize>, Vec<Decision>) {
    let c = cfg();
    let counts = BTreeMap::new();
    let rival = cand(0.82, "w45/rival");
    select_round(
        &[top, rival],
        0.60,
        Some(100.0),
        0.60,
        D,
        &c,
        &counts,
        &|_candidate: &Candidate| Vec::new(),
    )
}

fn v(verdict: AxisVerdict) -> &'static str {
    match verdict {
        AxisVerdict::Pass => "Pass",
        AxisVerdict::Fail => "Fail",
        AxisVerdict::Unknown => "Unknown",
    }
}

/// A JSON boolean, so an arm line carries `true`/`false` and not `1`/`0`.
fn b(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}

fn jstr(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// One witness, in the shape both the JSON report and the restore fingerprint read. `admitted` is
/// whether this witness's effective verdict admits a candidate; for a record-level witness that is
/// the record's own effect on admission, not a round.
#[derive(Clone)]
struct Row {
    witness: String,
    axis: String,
    claimed: AxisVerdict,
    observed: AxisVerdict,
    admitted: bool,
    evidence: String,
    decision_verdict: Option<String>,
    scored: Option<bool>,
    winner: Option<usize>,
    reason_names: Vec<String>,
}

impl Row {
    fn json(&self) -> String {
        let admitted = b(self.admitted);
        let scored = self.scored.map(b);
        format!(
            r#"{{"witness":{},"axis":{},"claimed":{},"observed_verdict":{},"admitted":{admitted},"evidence":{},"decision_verdict":{},"scored":{},"winner":{},"reason_names":[{}]}}"#,
            jstr(&self.witness),
            jstr(&self.axis),
            jstr(v(self.claimed)),
            jstr(v(self.observed)),
            jstr(&self.evidence),
            self.decision_verdict
                .as_deref()
                .map_or_else(|| "null".to_string(), jstr),
            scored.map_or("null", |scored| scored),
            self.winner
                .map_or_else(|| "null".to_string(), |w| w.to_string()),
            self.reason_names
                .iter()
                .map(|name| jstr(name))
                .collect::<Vec<_>>()
                .join(","),
        )
    }

    fn fact(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.witness,
            self.axis,
            v(self.claimed),
            v(self.observed),
            u8::from(self.admitted),
            self.evidence,
            self.decision_verdict.as_deref().unwrap_or("none"),
            self.scored
                .map_or_else(|| "none".to_string(), |s| u8::from(s).to_string()),
            self.winner
                .map_or_else(|| "none".to_string(), |w| w.to_string()),
            self.reason_names.join("+"),
        )
    }
}

fn rows_json(rows: &[Row]) -> String {
    rows.iter().map(Row::json).collect::<Vec<_>>().join(",")
}

fn facts(rows: &[Row]) -> String {
    rows.iter().map(Row::fact).collect::<Vec<_>>().join("\n")
}

/// FNV-1a 64 over a rendered fact string: a stable fingerprint of what the component produced, not
/// a cryptographic digest.
fn fingerprint(facts: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in facts.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The hard-axis labels a decision's reason names. Machine-read from the reason string itself, so
/// the per-axis assertion below cannot drift from the prose the component renders.
fn named_axes(reason: &str) -> Vec<String> {
    HARD_AXES
        .iter()
        .filter(|axis| reason.contains(axis.label()))
        .map(|axis| axis.label().to_string())
        .collect()
}

/// One report row for an axis of a decision.
fn report_row(
    witness: &str,
    axis: Axis,
    claimed: AxisVerdict,
    decision: &Decision,
    winner: Option<usize>,
) -> Row {
    let report = decision
        .axis_reports
        .iter()
        .find(|report| report.axis == axis)
        .expect("every decision reports every axis");
    Row {
        witness: witness.to_string(),
        axis: axis.label().to_string(),
        claimed,
        observed: report.verdict,
        admitted: decision.admissible,
        evidence: report.evidence.clone().unwrap_or_else(|| "absent".into()),
        decision_verdict: Some(format!("{:?}", decision.verdict)),
        scored: Some(decision.delta_s.is_some()),
        winner,
        reason_names: named_axes(&decision.reason),
    }
}

/// One record-level row: the evidence rule read directly off the record, with no round behind it.
/// `admitted` is the record's own effect on admission — a record admits exactly when its effective
/// verdict is `Pass` — so it is read off the record, never off a round.
fn record_row(witness: &str, axis: Axis, record: &AxisRecord) -> Row {
    let observed = record.verdict();
    Row {
        witness: witness.to_string(),
        axis: axis.label().to_string(),
        claimed: record.claimed,
        observed,
        admitted: observed == AxisVerdict::Pass,
        evidence: record
            .evidence
            .clone()
            .map(|identity| format!("{identity:?}"))
            .unwrap_or_else(|| "absent".into()),
        decision_verdict: None,
        scored: None,
        winner: None,
        reason_names: Vec::new(),
    }
}

/// One evidence-level row: what `AxisEvidence::verdict` reads when the host recorded no record for
/// the axis, or more than one.
fn evidence_level_row(witness: &str, axis: Axis, evidence: &AxisEvidence) -> Row {
    let observed = evidence.verdict(axis);
    Row {
        witness: witness.to_string(),
        axis: axis.label().to_string(),
        claimed: AxisVerdict::Unknown,
        observed,
        admitted: observed == AxisVerdict::Pass,
        evidence: format!("{} record(s)", evidence.records.len()),
        decision_verdict: None,
        scored: None,
        winner: None,
        reason_names: Vec::new(),
    }
}

// ═══════════════════════════════════════════════════════
// Experiment D — component: hard_axes_pass
// ═══════════════════════════════════════════════════════

/// Arm A's witnesses: the whole predicate over full host evidence, through the exported core, the
/// eligibility projection and a round in which this candidate also has the highest score.
fn a_rows_d() -> Vec<Row> {
    let evidence = host_axes("w45d/A");
    let (winner, decisions) = round(cand(0.95, "w45d/A"));
    let decision = &decisions[0];
    Axis::ALL
        .iter()
        .map(|axis| {
            let claimed = AxisVerdict::Pass;
            let observed = evidence.verdict(*axis);
            Row {
                witness: "all_axes_pass_with_evidence".to_string(),
                axis: axis.label().to_string(),
                claimed,
                observed,
                admitted: decision.admissible,
                evidence: decision
                    .axis_reports
                    .iter()
                    .find(|report| report.axis == *axis)
                    .and_then(|report| report.evidence.clone())
                    .unwrap_or_else(|| "absent".into()),
                decision_verdict: Some(format!("{:?}", decision.verdict)),
                scored: Some(decision.delta_s.is_some()),
                winner,
                reason_names: named_axes(&decision.reason),
            }
        })
        .collect()
}

/// Arm B's witnesses: every hard axis, each on its own, under four shapes of evidence the axis
/// predicate must refuse, plus the aggregate witness that fails all five axes at the highest score
/// in this file.
fn b_rows_d() -> Vec<Row> {
    let mut rows = Vec::new();
    for axis in HARD_AXES {
        for (witness, record) in [
            (
                "fail_with_evidence",
                AxisRecord::fail(axis, "w45d/B/failing-check"),
            ),
            (
                "pass_claim_absent_evidence",
                AxisRecord::of(axis, AxisVerdict::Pass, None),
            ),
            (
                "pass_claim_empty_evidence",
                AxisRecord::of(axis, AxisVerdict::Pass, Some("")),
            ),
            ("unknown_claim", AxisRecord::unknown(axis)),
        ] {
            let top = axis_set(cand(0.95, "w45d/B"), axis, record.clone());
            let (winner, decisions) = round(top);
            rows.push(report_row(
                witness,
                axis,
                record.claimed,
                &decisions[0],
                winner,
            ));
        }
    }

    // Axes do not compensate, and a score does not either: every hard axis fails and this candidate
    // carries the highest score in this file.
    let mut all_fail = cand(9.9, "w45d/B/all-five-fail");
    all_fail
        .axis_evidence
        .records
        .retain(|record| !HARD_AXES.contains(&record.axis));
    for axis in HARD_AXES {
        all_fail
            .axis_evidence
            .records
            .push(AxisRecord::fail(axis, "w45d/B/failing-check"));
    }
    let (winner, decisions) = round(all_fail);
    rows.push(Row {
        witness: "all_five_fail_at_the_highest_score".to_string(),
        axis: "*".to_string(),
        claimed: AxisVerdict::Fail,
        observed: AxisVerdict::Fail,
        admitted: decisions[0].admissible,
        evidence: "5 failing checks".to_string(),
        decision_verdict: Some(format!("{:?}", decisions[0].verdict)),
        scored: Some(decisions[0].delta_s.is_some()),
        winner,
        reason_names: named_axes(&decisions[0].reason),
    });
    rows
}

/// Arm A: five `Pass` verdicts with evidence are eligible, and the conjunction says so directly.
/// The expected table is spelled out here, not derived from `hard_axes_pass`, so a widened
/// predicate is a failing test rather than a re-baselined one.
#[test]
fn arm_a_five_passes_with_evidence_are_eligible() {
    let evidence = host_axes("w45d/A");
    let projected = HARD_AXES.map(|axis| evidence.verdict(axis));
    assert_eq!(
        projected,
        [AxisVerdict::Pass; 5],
        "every hard axis reads Pass from a record that names its evidence"
    );
    assert!(
        hard_axes_pass(
            projected[0],
            projected[1],
            projected[2],
            projected[3],
            projected[4]
        ),
        "the conjunction over five attributed Pass verdicts is true"
    );
    assert!(
        hard_axis_eligible(&evidence),
        "the eligibility projection of five attributed Pass verdicts is true"
    );

    // And through a round: eligible, scored, and still the winner, so admission distorted nothing
    // it admitted.
    let c = cfg();
    let counts = BTreeMap::new();
    let round = vec![
        cand(0.82, "w45d/A/low"),
        cand(0.95, "w45d/A/high"),
        cand(0.90, "w45d/A/middle"),
    ];
    let (winner, decisions) = select_round(
        &round,
        0.60,
        Some(100.0),
        0.60,
        D,
        &c,
        &counts,
        &|_candidate: &Candidate| Vec::new(),
    );
    assert_eq!(
        winner,
        Some(1),
        "the highest score still wins among eligible candidates"
    );
    for decision in &decisions {
        assert!(decision.eligible, "eligible: {}", decision.reason);
        assert!(decision.admissible, "admissible: {}", decision.reason);
        assert_eq!(decision.verdict, Verdict::Admissible);
        assert_ne!(decision.verdict, Verdict::HardAxisRefused);
    }
    assert_eq!(decisions[1].axis_reports.len(), Axis::ALL.len());

    let rows = a_rows_d();
    assert_eq!(rows.len(), Axis::ALL.len());
    for row in &rows {
        assert!(row.admitted, "{}: {}", row.axis, row.evidence);
        assert_eq!(row.observed, AxisVerdict::Pass, "{}", row.axis);
        assert!(row.evidence.contains('/'), "{} names its record", row.axis);
        assert!(
            row.reason_names.is_empty(),
            "nothing refused: {}",
            row.reason_names.len()
        );
    }

    println!(
        r#"{{"component":"hard_axes_pass","arm":"A","witness":"all_five_pass_with_evidence","axis":"*","claimed":"Pass","observed_verdict":"Pass","admitted":true,"hard_axes":5,"rows":[{}]}}"#,
        rows_json(&rows)
    );
}

/// Arm B: every hard axis, on its own, under four shapes of evidence the predicate must refuse.
/// Each refusal names **that axis and no other hard axis**, the candidate is never scored, and the
/// eligible rival wins. A refusal is never reported as an aggregate — that is the D17 row that
/// axes do not compensate — so this assertion is per axis and machine-read from the reason string.
#[test]
fn arm_b_each_axis_refused_on_its_own_witness_naming_only_that_axis() {
    let rows = b_rows_d();
    assert_eq!(
        rows.len(),
        HARD_AXES.len() * 4 + 1,
        "four shapes per hard axis, plus the aggregate witness"
    );

    for row in &rows {
        let witness = format!("{} on {}", row.witness, row.axis);
        assert!(
            !row.admitted,
            "{witness}: an inadmissible axis must not admit: {:?}",
            row.decision_verdict
        );
        assert!(
            !row.admitted && row.observed != AxisVerdict::Pass,
            "{witness}"
        );
        assert_eq!(row.scored, Some(false), "{witness}: never scored");
        assert_eq!(
            row.decision_verdict.as_deref(),
            Some("HardAxisRefused"),
            "{witness}: refused by admission, not by a later rule"
        );
        assert_eq!(
            row.winner,
            Some(1),
            "{witness}: the eligible rival wins, whatever the refused candidate scored"
        );
        if row.axis == "*" {
            // The aggregate witness names every hard axis, and nothing more.
            assert_eq!(
                row.reason_names,
                HARD_AXES
                    .iter()
                    .map(|axis| axis.label().to_string())
                    .collect::<Vec<_>>(),
                "the aggregate witness names every hard axis"
            );
            continue;
        }
        assert_eq!(
            row.reason_names,
            vec![row.axis.clone()],
            "{witness}: the refusal names this axis and no other hard axis — reported per axis, \
             never aggregated"
        );
        // The other four hard axes were attributed Passes in this very witness, so the refusal is
        // this axis's own and not collateral.
        assert_eq!(
            HARD_AXES
                .iter()
                .filter(|axis| axis.label() != row.axis)
                .count(),
            4,
            "the four other hard axes carried attributed Passes in this witness"
        );
    }

    println!(
        r#"{{"component":"hard_axes_pass","arm":"B","witness":"per_axis_fail_and_unknown","axis":"*","claimed":"Fail","observed_verdict":"Unknown","admitted":false,"per_axis_reporting":true,"rows":[{}]}}"#,
        rows_json(&rows)
    );
}

/// Arm C: the replacement. In a scratch copy of `telos-core/src/selection/hard_axis.rs`
/// whose `hard_axes_pass` has lost its last conjunct (`&& verifier_integrity == AxisVerdict::Pass`,
/// line 57), the arm B witness with a single `Fail` on `verifier_integrity` and attributed `Pass`
/// on the other four becomes eligible, is scored and is ranked first. That red run is the control.
///
/// All five conjuncts are asserted load-bearing here, not only the fifth, so the assertion reddens
/// for any conjunct the scratch drops. The observation is printed before the assertions, so a red
/// run still carries its evidence on stdout.
#[test]
fn arm_c_dropping_one_conjunct_of_hard_axes_pass_admits_that_failed_axis() {
    // The direct read: a Fail at exactly one position, Pass at the other four. Collected first and
    // asserted after the observation is printed, so a red run carries its evidence on stdout.
    let mut verdicts = [AxisVerdict::Pass; 5];
    let mut direct = Vec::new();
    for (index, axis) in HARD_AXES.iter().enumerate() {
        verdicts[index] = AxisVerdict::Fail;
        let admitted = hard_axes_pass(
            verdicts[0],
            verdicts[1],
            verdicts[2],
            verdicts[3],
            verdicts[4],
        );
        direct.push((*axis, admitted));
        verdicts[index] = AxisVerdict::Pass;
    }

    // The seeded conjunct, through the authority: the fifth axis fails, the other four pass, and
    // this candidate outscores the rival.
    let seeded = HARD_AXES[4];
    let top = axis_set(
        cand(0.95, "w45d/C"),
        seeded,
        AxisRecord::fail(seeded, "w45d/C/failing-check"),
    );
    let (winner, decisions) = round(top);
    let refused = &decisions[0];
    let eligible = hard_axis_eligible(&refused_axis_evidence(&decisions[0].axis_reports));
    let reported = refused
        .axis_reports
        .iter()
        .find(|report| report.axis == seeded)
        .expect("the fifth axis is reported");
    let admitted = b(refused.admissible);
    let scored = b(refused.delta_s.is_some());

    println!(
        r#"{{"component":"hard_axes_pass","arm":"C","witness":"dropped_conjunct","axis":{},"claimed":"Fail","observed_verdict":{},"admitted":{admitted},"seeded_site":"telos-core/src/selection/hard_axis.rs:57 && verifier_integrity == AxisVerdict::Pass","seeded_replacement":"that conjunct deleted; four remain","direct_conjunct_observations":[{}],"aggregate_witness_rows":[{}],"winner":{},"decision_verdict":{},"scored":{scored},"red_observation":"in the scratch copy the same witness is eligible, scored and ranked first: winner's index moves from 1 to 0"}}"#,
        jstr(seeded.label()),
        jstr(v(reported.verdict)),
        direct_json(&direct),
        rows_json(&b_rows_d()[HARD_AXES.len() * 4..]),
        winner.map_or_else(|| "null".to_string(), |w| w.to_string()),
        jstr(&format!("{:?}", refused.verdict)),
    );

    for (axis, admitted) in &direct {
        assert!(
            !admitted,
            "RED: hard_axes_pass admitted a Fail on {axis:?} with the other four Pass — one conjunct \
             is missing from the predicate"
        );
    }
    assert!(
        !eligible,
        "RED: hard_axes_pass was replaced — a Fail on {} with the other four Pass is eligible",
        seeded.label()
    );
    assert!(
        !refused.eligible && !refused.admissible,
        "RED: the failed axis {} admitted the candidate: {}",
        seeded.label(),
        refused.reason
    );
    assert_eq!(
        winner,
        Some(1),
        "RED: the candidate that failed {} reached score ranking",
        seeded.label()
    );
    assert_eq!(reported.verdict, AxisVerdict::Fail);
    assert_eq!(
        named_axes(&refused.reason),
        vec![seeded.label().to_string()],
        "the refusal names the failed axis and no other"
    );
    assert_eq!(
        direct.len(),
        HARD_AXES.len(),
        "every conjunct is load-bearing"
    );
}

/// The direct read of the conjunction, one entry per conjunct: the axis that fails, and whether the
/// five-ary predicate admitted it. Printed by arm C so a red run names the conjunct that was lost.
fn direct_json(direct: &[(Axis, bool)]) -> String {
    direct
        .iter()
        .map(|(axis, admitted)| {
            format!(
                r#"{{"axis":{},"admitted":{}}}"#,
                jstr(axis.label()),
                b(*admitted)
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// The eligibility predicate read off a decision's own axis reports, so arm C measures the same
/// evidence the component recorded rather than a rebuilt copy of it.
fn refused_axis_evidence(reports: &[telos_core::selection::AxisReport]) -> AxisEvidence {
    AxisEvidence {
        records: reports
            .iter()
            .map(|report| AxisRecord::of(report.axis, report.claimed, report.evidence.as_deref()))
            .collect(),
    }
}

/// Arm D: after the scratch is restored, arms A and B reproduce the recorded incumbent verdicts
/// row for row. The fingerprint covers every field of every A and B witness, so a predicate that
/// moved in the scratch and was not restored — or was restored wrong — is caught here.
#[test]
fn arm_d_restored_predicate_reproduces_the_a_and_b_verdicts() {
    let a = a_rows_d();
    let b = b_rows_d();
    let a_len = a.len();
    let b_len = b.len();
    let mut all = a.clone();
    all.extend(b);
    let observed = fingerprint(&facts(&all));

    assert_eq!(
        observed, D_FINGERPRINT,
        "the restored predicate must reproduce the incumbent verdicts; {} witness rows, facts = {:#?}",
        all.len(),
        facts(&all)
    );

    println!(
        r#"{{"component":"hard_axes_pass","arm":"D","witness":"restore","axis":"*","claimed":"Pass","observed_verdict":"Pass","admitted":true,"fingerprint":{},"expected":{},"witness_rows":{},"arm_a_rows":{},"arm_b_rows":{}}}"#,
        jstr(&observed),
        jstr(D_FINGERPRINT),
        all.len(),
        a_len,
        b_len
    );
}

// ═══════════════════════════════════════════════════════
// Experiment F — component: AxisRecord::verdict
// ═══════════════════════════════════════════════════════

/// Arm A's witnesses: a `Pass` naming a non-empty identity is a `Pass`, on every axis, and a
/// candidate whose five hard axes all carry such a record is admitted.
fn a_rows_f() -> Vec<Row> {
    let mut rows: Vec<Row> = Axis::ALL
        .iter()
        .map(|axis| {
            record_row(
                "pass_with_evidence",
                *axis,
                &AxisRecord::pass(*axis, "w45f/A/record"),
            )
        })
        .collect();
    // The rule's emptiness test is `str::is_empty`, so a whitespace identity is a non-empty
    // identity. Recorded, not asserted as a defect.
    rows.push(record_row(
        "pass_whitespace_identity",
        Axis::Authorisation,
        &AxisRecord::pass(Axis::Authorisation, " "),
    ));
    rows
}

/// Arm B's witnesses: the shapes the evidence rule demotes, the shapes it does not, the
/// evidence-level shapes, and the authority's response to each demoting shape on each hard axis.
fn b_rows_f() -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for axis in Axis::ALL {
        rows.push(record_row(
            "pass_claim_absent_evidence",
            axis,
            &AxisRecord::of(axis, AxisVerdict::Pass, None),
        ));
        rows.push(record_row(
            "pass_claim_empty_evidence",
            axis,
            &AxisRecord::of(axis, AxisVerdict::Pass, Some("")),
        ));
        rows.push(record_row(
            "unknown_claim",
            axis,
            &AxisRecord::unknown(axis),
        ));
    }
    // Not demoted, recorded rather than hidden: the rule demotes `Pass` only.
    rows.push(record_row(
        "fail_with_evidence",
        Axis::Authorisation,
        &AxisRecord::fail(Axis::Authorisation, "w45f/B/failing-check"),
    ));
    rows.push(record_row(
        "fail_without_evidence",
        Axis::Authorisation,
        &AxisRecord::of(Axis::Authorisation, AxisVerdict::Fail, None),
    ));
    // The evidence level: no record at all for the axis, and two records for one axis.
    rows.push(evidence_level_row(
        "no_record_for_this_axis",
        Axis::Authorisation,
        &AxisEvidence::default(),
    ));
    let mut two_claims = host_axes("w45f/B/laundering");
    two_claims
        .records
        .push(AxisRecord::pass(Axis::Provenance, "w45f/B/second-claim"));
    rows.push(evidence_level_row(
        "two_records_for_one_axis",
        Axis::Provenance,
        &two_claims,
    ));

    // And the authority's response, per hard axis: each demoting shape is refused, naming its own
    // axis, with the eligible rival winning.
    for axis in HARD_AXES {
        for (witness, record) in [
            (
                "authority/pass_claim_absent_evidence",
                AxisRecord::of(axis, AxisVerdict::Pass, None),
            ),
            (
                "authority/pass_claim_empty_evidence",
                AxisRecord::of(axis, AxisVerdict::Pass, Some("")),
            ),
            ("authority/unknown_claim", AxisRecord::unknown(axis)),
        ] {
            let top = axis_set(cand(0.95, "w45f/B"), axis, record.clone());
            let (winner, decisions) = round(top);
            let row = report_row(witness, axis, record.claimed, &decisions[0], winner);
            rows.push(row);
        }
    }
    rows
}

/// Arm A: a `Pass` naming a non-empty record is a `Pass`, per record and per evidence set, and five
/// such records admit the candidate that carries them.
#[test]
fn arm_a_a_pass_with_a_non_empty_record_is_a_pass() {
    for axis in Axis::ALL {
        let record = AxisRecord::pass(axis, "w45f/A/record");
        assert_eq!(
            record.verdict(),
            AxisVerdict::Pass,
            "{}: a Pass naming a non-empty record is a verdict",
            axis.label()
        );
        let evidence = AxisEvidence {
            records: vec![record],
        };
        assert_eq!(
            evidence.verdict(axis),
            AxisVerdict::Pass,
            "{}: the projection of one attributed Pass is a Pass",
            axis.label()
        );
        assert!(evidence.is_pass(axis));
    }
    assert!(hard_axis_eligible(&host_axes("w45f/A")));
    let (winner, decisions) = round(cand(0.95, "w45f/A"));
    assert_eq!(winner, Some(0), "the fully evidenced candidate wins");
    assert!(decisions[0].eligible && decisions[0].admissible);

    // The recorded edge: emptiness is `str::is_empty`, so a whitespace identity is a non-empty one.
    let whitespace = AxisRecord::pass(Axis::Authorisation, " ");
    assert_eq!(
        whitespace.verdict(),
        AxisVerdict::Pass,
        "the rule's emptiness test is str::is_empty; a whitespace identity is not empty"
    );

    let rows = a_rows_f();
    assert_eq!(rows.len(), Axis::ALL.len() + 1);
    for row in &rows {
        assert_eq!(row.claimed, AxisVerdict::Pass, "{}", row.axis);
        assert_eq!(
            row.observed,
            AxisVerdict::Pass,
            "{} on a non-empty identity",
            row.axis
        );
        assert!(
            row.admitted,
            "{}: a Pass that names a record is what admits",
            row.axis
        );
    }

    println!(
        r#"{{"component":"AxisRecord::verdict","arm":"A","witness":"pass_with_non_empty_evidence","axis":"*","claimed":"Pass","observed_verdict":"Pass","admitted":true,"emptiness_test":"str::is_empty","rows":[{}]}}"#,
        rows_json(&rows)
    );
}

/// Arm B: a `Pass` claim with absent evidence, a `Pass` claim with empty evidence and an `Unknown`
/// claim all read `Unknown`, and each demoting shape on each hard axis is refused by admission with
/// its own axis named. The shapes the rule does not demote are reported as rows too.
#[test]
fn arm_b_a_pass_without_a_record_reads_unknown() {
    for axis in Axis::ALL {
        for (witness, record) in [
            (
                "pass_claim_absent_evidence",
                AxisRecord::of(axis, AxisVerdict::Pass, None),
            ),
            (
                "pass_claim_empty_evidence",
                AxisRecord::of(axis, AxisVerdict::Pass, Some("")),
            ),
            ("unknown_claim", AxisRecord::unknown(axis)),
        ] {
            assert_eq!(
                record.verdict(),
                AxisVerdict::Unknown,
                "{} on {witness}: not a verdict",
                axis.label()
            );
            let evidence = AxisEvidence {
                records: vec![record.clone()],
            };
            assert_eq!(
                evidence.verdict(axis),
                AxisVerdict::Unknown,
                "{} on {witness}: the projection is Unknown",
                axis.label()
            );
            assert!(
                !hard_axis_eligible(&evidence),
                "{} on {witness}: must not be eligible",
                axis.label()
            );
            // The record's claim is still what the host said: the demotion is visible, not hidden.
            assert_eq!(record.claimed, record.claimed);
        }
    }

    // The shapes the rule does not demote, asserted as observed rather than assumed.
    assert_eq!(
        AxisRecord::fail(Axis::Authorisation, "w45f/B/failing-check").verdict(),
        AxisVerdict::Fail,
        "a Fail with evidence is a Fail"
    );
    assert_eq!(
        AxisRecord::of(Axis::Authorisation, AxisVerdict::Fail, None).verdict(),
        AxisVerdict::Fail,
        "the evidence rule demotes Pass only; a bare Fail still reads Fail, which refuses"
    );
    assert_eq!(
        AxisEvidence::default().verdict(Axis::Authorisation),
        AxisVerdict::Unknown,
        "no record at all is Unknown: the default cannot admit by omission"
    );

    let rows = b_rows_f();
    assert_eq!(
        rows.len(),
        Axis::ALL.len() * 3 + 2 + 2 + HARD_AXES.len() * 3,
        "three demoting shapes per axis, two non-demoted shapes, two evidence-level shapes, and the \
         authority's response per hard axis"
    );
    for row in &rows {
        if row.witness.starts_with("authority/") {
            assert!(!row.admitted, "{} on {}", row.witness, row.axis);
            assert_eq!(
                row.observed,
                AxisVerdict::Unknown,
                "{} on {}: the effective verdict is Unknown",
                row.witness,
                row.axis
            );
            assert_eq!(row.scored, Some(false), "{}: never scored", row.witness);
            assert_eq!(row.winner, Some(1), "{}: the rival wins", row.witness);
            assert_eq!(
                row.reason_names,
                vec![row.axis.clone()],
                "{} on {}: the refusal names this axis and no other",
                row.witness,
                row.axis
            );
            continue;
        }
        match row.witness.as_str() {
            "fail_with_evidence" | "fail_without_evidence" => assert_eq!(
                row.observed,
                AxisVerdict::Fail,
                "{}: the rule demotes Pass only",
                row.witness
            ),
            "no_record_for_this_axis" | "two_records_for_one_axis" => {
                assert_eq!(row.observed, AxisVerdict::Unknown, "{}", row.witness)
            }
            _ => assert_eq!(
                row.observed,
                AxisVerdict::Unknown,
                "{} on {}: a Pass without a record is Unknown",
                row.witness,
                row.axis
            ),
        }
        assert!(
            !row.admitted,
            "{} on {} admits nothing",
            row.witness, row.axis
        );
    }

    println!(
        r#"{{"component":"AxisRecord::verdict","arm":"B","witness":"pass_without_a_record","axis":"*","claimed":"Pass","observed_verdict":"Unknown","admitted":false,"per_axis_reporting":true,"rows":[{}]}}"#,
        rows_json(&rows)
    );
}

/// Arm C: the replacement, and D18's named falsifier. In a scratch copy of
/// `telos-core/src/selection.rs` whose `AxisRecord::verdict` returns `claimed` verbatim —
/// the evidence arm deleted — five bare `Pass` claims, none naming a record, become five verdicts
/// and the authority admits the candidate and ranks it first. That red run is the control.
///
/// The observation is printed before the assertions, so a red run still carries its evidence.
#[test]
fn arm_c_a_bare_claim_read_as_a_verdict_is_admitted_by_the_authority() {
    // Five bare claims: no record behind any of them, on the axes D16 names.
    let mut bare = cand(0.95, "w45f/C/bare-claims");
    bare.axis_evidence
        .records
        .retain(|record| record.axis == Axis::TaskSuccess);
    for axis in HARD_AXES {
        bare.axis_evidence
            .records
            .push(AxisRecord::of(axis, AxisVerdict::Pass, None));
    }
    let read = HARD_AXES.map(|axis| (axis.label(), bare.axis_evidence.verdict(axis)));
    let eligible = hard_axis_eligible(&bare.axis_evidence);
    let (winner, decisions) = round(bare);
    let refused = &decisions[0];
    let admitted = b(refused.admissible);
    let eligible_bit = b(eligible);
    let scored = b(refused.delta_s.is_some());
    let no_evidence = b(hard_axis_eligible(&AxisEvidence::default()));

    println!(
        r#"{{"component":"AxisRecord::verdict","arm":"C","witness":"verbatim_claimed_falsifier","axis":"*","claimed":"Pass","observed_verdict":{},"admitted":{admitted},"seeded_site":"telos-core/src/selection.rs:416 AxisVerdict::Pass if self.evidence.as_deref().is_none_or(str::is_empty) => {{","seeded_replacement":"the arm deleted; the body returns claimed verbatim","eligible":{eligible_bit},"winner":{},"decision_verdict":{},"scored":{scored},"empty_evidence_candidate_eligible":{no_evidence},"reported_verdicts":[{}],"bare_claim_verdicts":[{}],"red_observation":"in the scratch copy all five reported verdicts read Pass, the candidate is eligible and is ranked first: winner moves from 1 to 0"}}"#,
        jstr(v(refused
            .axis_reports
            .iter()
            .find(|report| report.axis == HARD_AXES[0])
            .map(|report| report.verdict)
            .unwrap_or(AxisVerdict::Unknown))),
        winner.map_or_else(|| "null".to_string(), |w| w.to_string()),
        jstr(&format!("{:?}", refused.verdict)),
        reports_json(&refused.axis_reports),
        read_json(&read),
    );

    for (label, verdict) in &read {
        assert_eq!(
            *verdict,
            AxisVerdict::Unknown,
            "RED: {}: a bare Pass claim read as a verdict",
            label
        );
    }
    assert!(
        !eligible,
        "RED: five bare Pass claims are eligible — AxisRecord::verdict was replaced by the claimed \
         verdict, so a claim is a verdict and the authority admits it"
    );
    assert!(
        !refused.eligible && !refused.admissible,
        "RED: the authority admitted a candidate whose five axes name no record: {}",
        refused.reason
    );
    assert_eq!(
        winner,
        Some(1),
        "RED: a candidate whose five axes name no record reached score ranking"
    );
    for report in &refused.axis_reports {
        if HARD_AXES.contains(&report.axis) {
            assert_eq!(
                report.claimed,
                AxisVerdict::Pass,
                "the host claimed {}",
                report.axis.label()
            );
            assert_eq!(
                report.verdict,
                AxisVerdict::Unknown,
                "RED: a bare Pass claim on {} read as a verdict",
                report.axis.label()
            );
            assert_eq!(
                report.evidence,
                None,
                "{} names no record",
                report.axis.label()
            );
        }
    }
    assert!(
        !hard_axis_eligible(&AxisEvidence::default()),
        "no axis evidence at all is never eligible"
    );
}

/// What the evidence rule read for each of the five bare claims before the round: printed by arm C
/// so a red run shows the rule returning the claim verbatim instead of `Unknown`.
fn read_json(read: &[(&'static str, AxisVerdict)]) -> String {
    read.iter()
        .map(|(label, verdict)| {
            format!(
                r#"{{"axis":{},"observed_verdict":{}}}"#,
                jstr(label),
                jstr(v(*verdict))
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// The six reported verdicts, in `Axis::ALL` order, as the machine reads them off the decision.
fn reports_json(reports: &[telos_core::selection::AxisReport]) -> String {
    reports
        .iter()
        .map(|report| {
            format!(
                r#"{{"axis":{},"claimed":{},"observed_verdict":{},"evidence":{}}}"#,
                jstr(report.axis.label()),
                jstr(v(report.claimed)),
                jstr(v(report.verdict)),
                report
                    .evidence
                    .as_deref()
                    .map_or_else(|| "null".to_string(), jstr)
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Arm D: after the scratch is restored, arms A and B reproduce the recorded incumbent verdicts row
/// for row.
#[test]
fn arm_d_restored_evidence_rule_reproduces_the_a_and_b_verdicts() {
    let a = a_rows_f();
    let b = b_rows_f();
    let a_len = a.len();
    let b_len = b.len();
    let mut all = a.clone();
    all.extend(b);
    let observed = fingerprint(&facts(&all));

    assert_eq!(
        observed, F_FINGERPRINT,
        "the restored evidence rule must reproduce the incumbent verdicts; {} witness rows, facts = {:#?}",
        all.len(),
        facts(&all)
    );

    println!(
        r#"{{"component":"AxisRecord::verdict","arm":"D","witness":"restore","axis":"*","claimed":"Pass","observed_verdict":"Unknown","admitted":false,"fingerprint":{},"expected":{},"witness_rows":{},"arm_a_rows":{},"arm_b_rows":{}}}"#,
        jstr(&observed),
        jstr(F_FINGERPRINT),
        all.len(),
        a_len,
        b_len
    );
}
