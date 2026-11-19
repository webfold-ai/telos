use super::*;

mod d4;

/// `docs/EVOLVER.md` D4's noise band, shared by the D4 and D16 fixtures.
const D: f64 = 0.017;

fn cfg() -> RrsiConfig {
    RrsiConfig {
        delta: Some(0.017),
        ..Default::default()
    }
}

fn cand(s: f64, c: Option<f64>, component: &str) -> Candidate {
    Candidate {
        variant: "A".into(),
        edits: vec![EditTag {
            id: Some("C1".into()),
            component: Some(component.into()),
            hypothesis: None,
        }],
        s: Some(s),
        c,
        // D16: this file's fixtures are the host, and this host evaluated the five hard axes and
        // named the record behind each. A fixture refused here is therefore refused by the D2/D4
        // rules under test; the D16 fixtures below build their own axis evidence.
        axis_evidence: host_axes("fixture"),
        ..Default::default()
    }
}

/// The certified unmeasured interval `ΔC_hi = 0.02`: an enforced cap `B = 102` on the
/// candidate's own cost against a priced incumbent `C_t = 100`, so `102/100 − 1 = 0.02`.
/// Built through the only producer, never by asserting `hi`.
fn certified_0p02() -> Option<Interval> {
    pessimistic_cost_interval(None, Some(100.0), &[CostBound::EnforcedCap { b: 102.0 }])
}

#[test]
fn a_gain_pays_for_its_tokens_or_is_rejected() {
    let c = cfg();
    assert!(cost_rule(0.06, Some(0.10), 0, 0.017, &c).0);
    assert!(!cost_rule(0.06, Some(4.0), 0, 0.017, &c).0);
}

#[test]
fn unmeasured_cost_cannot_pay_for_a_gain() {
    let c = cfg();
    let (ok, why, unknown) = cost_rule(0.06, None, 0, 0.017, &c);
    assert!(!ok, "unknown cost must refuse the token-budget branch");
    assert!(unknown);
    assert!(why.contains("unmeasured"));
}

#[test]
fn unmeasured_cost_with_pessimistic_bound_allows_within_band_novelty() {
    let c = cfg();
    // With hi = 0.02: shaped = 100*0.005 - 15.0*0.02 + 0.5*1 = 0.5 - 0.3 + 0.5 = 0.7 > 0.
    let interval = certified_0p02();
    let (ok, _, unknown) = cost_rule_bounded(0.005, interval, 1, 0.017, &c, Ring::Ring1);
    assert!(ok, "shaped = 100*0.005 - 15*0.02 + 0.5 = 0.7 > 0");
    assert!(unknown);
}

#[test]
fn inside_the_band_novelty_can_carry_a_candidate() {
    let c = cfg();
    assert!(cost_rule(0.005, Some(0.0), 1, 0.017, &c).0);
}

#[test]
fn below_floor_is_inadmissible() {
    let c = cfg();
    let counts = BTreeMap::new();
    // S* = 0.80, delta = 0.017 -> floor 0.783; 0.78 is below it.
    let d = judge(
        &cand(0.78, Some(100.0), "prompt"),
        0.79,
        Some(100.0),
        0.80,
        0.017,
        &c,
        &counts,
        &[],
    );
    assert_eq!(d.verdict, Verdict::BelowFloor);
    assert!(d.reason.contains("floor"));
}

#[test]
fn argmax_picks_the_highest_admissible_score() {
    let c = cfg();
    let counts = BTreeMap::new();
    // D4: the pooled ranker is reachable only where a class slice backs it, so each candidate
    // carries the slice that produced its pooled score.
    let mut low = cand(0.82, Some(100.0), "prompt");
    low.strata = vec![ClassSlice::covered("workspace", 0.82, 0.80, 0.017, 0)];
    let mut high = cand(0.85, Some(100.0), "prompt");
    high.strata = vec![ClassSlice::covered("workspace", 0.85, 0.80, 0.017, 0)];
    let cands = vec![low, high];
    let (w, _) = select_round(&cands, 0.80, Some(100.0), 0.80, 0.017, &c, &counts, &|_| {
        Vec::new()
    });
    assert_eq!(w, Some(1));
}

#[test]
fn guards_are_data_not_a_trait_object() {
    let c = cfg();
    let counts = BTreeMap::new();
    let guards = vec!["valid-rate drop".to_string()];
    let d = judge(
        &cand(0.85, Some(100.0), "prompt"),
        0.80,
        Some(100.0),
        0.80,
        0.017,
        &c,
        &counts,
        &guards,
    );
    assert_eq!(d.verdict, Verdict::GuardViolated);
    assert!(!d.admissible);
}

/// The control for the removed `Candidate::cost_interval`: an unmeasured candidate whose
/// `ΔC_hi` no enforced cap produced has no interval at all, so it is refused — in Ring 1, which
/// *does* permit unmeasured exploration. The field used to short-circuit
/// `pessimistic_cost_interval`, so asserting `hi = 0.02` on the candidate admitted it here.
#[test]
fn ctrl_d2_uncertified_interval_is_refused_and_the_cap_admits() {
    let c = cfg();
    let counts = BTreeMap::new();
    let mut candidate = cand(0.81, None, "prompt");
    candidate.ring = Ring::Ring1;

    // No cap, no interval: refused, not given an optimistic endpoint.
    let uncertified = judge_bounded(
        &candidate,
        0.80,
        Some(100.0),
        0.80,
        0.017,
        &c,
        &counts,
        &[],
        None,
        None,
    );
    assert!(
        !uncertified.admissible,
        "D2: an unmeasured candidate with no enforced cap MUST be refused: {}",
        uncertified.reason
    );
    assert_eq!(
        uncertified.cost_interval, None,
        "D2: no enforced cap ⇒ no interval, never a caller-asserted ΔC_hi"
    );
    assert!(
        uncertified.cost_unknown,
        "D2: unknown is never reported as known"
    );

    // A remaining round budget is not the candidate's cap: it does not manufacture one.
    let budget_only = judge_bounded(
        &candidate,
        0.80,
        Some(100.0),
        0.80,
        0.017,
        &c,
        &counts,
        &[],
        None,
        Some(102.0),
    );
    assert!(
        !budget_only.admissible,
        "D2: a round budget bounds the round, not this candidate: {}",
        budget_only.reason
    );

    // The certified form: an enforced cap of 102.0 on this candidate's own cost against
    // C_t = 100.0 gives ΔC_hi = 0.02, and the candidate stays explorable.
    let certified = judge_bounded(
        &candidate,
        0.80,
        Some(100.0),
        0.80,
        0.017,
        &c,
        &counts,
        &[],
        Some(102.0),
        None,
    );
    assert!(
        certified.admissible,
        "D2: an enforced cap must keep the candidate explorable: {}",
        certified.reason
    );
    assert_eq!(
        certified.cost_interval,
        certified_0p02(),
        "D2: the derived interval is the cap's relative cost change, B / C_t − 1"
    );
    assert!(
        certified.cost_unknown,
        "D2: a bounded cost is still unmeasured"
    );
}

#[test]
fn ctrl_w16_d2_unbounded_cost_candidate_refused() {
    let c = cfg();
    let counts = BTreeMap::new();

    // 1. Unmeasured candidate with no interval bound (None) within band:
    // MUST NOT pass by substituting 0.0.
    let (ok, why, unknown) = cost_rule_bounded(0.005, None, 1, 0.017, &c, Ring::Ring1);
    assert!(
        !ok,
        "unbounded unknown cost must not be admitted via novelty"
    );
    assert!(unknown, "cost must be reported as unknown");
    assert!(
        why.contains("unbounded"),
        "diagnostic must state cost is unbounded: {why}"
    );

    // 2. A past observation of accepted edits and a remaining round budget are the two
    //    quantities the superseded rule read as bounds (it took `history_hi` directly and
    //    `remaining_budget / C_t`). Neither constructs an interval: with C_t = 100.0 those
    //    were 0.25 and 0.40.
    let accepted_history = vec![
        (vec!["prompt".into()], 0.10),
        (vec!["prompt".into(), "model".into()], 0.25),
    ];
    let observed_hi = history_max_delta_c(&["prompt".into()], &accepted_history)
        .expect("fixture: the accepted history must yield an observation");
    assert_eq!(
        observed_hi, 0.25,
        "fixture: the historical maximum must be the larger matching row"
    );
    let uncertified = [
        CostBound::ObservedHistory { hi: observed_hi },
        CostBound::RemainingBudget { remaining: 40.0 },
    ];
    assert!(
        pessimistic_cost_interval(None, Some(100.0), &uncertified).is_none(),
        "D2: an observed maximum ({observed_hi}) and remaining_budget/C_t ({:+.2}) MUST NOT \
         manufacture ΔC_hi; an unmeasured candidate without an enforced cap is unbounded",
        40.0 / 100.0
    );
    // Through the decision: ΔS = 0.005 inside the band with ν = 1 passes on any optimistic
    // endpoint, so this refusal is the rule rather than the arithmetic.
    let unbounded = judge_bounded(
        &cand(0.805, None, "prompt"),
        0.80,
        Some(100.0),
        0.80,
        0.017,
        &c,
        &counts,
        &[],
        None,
        Some(40.0),
    );
    assert!(
        !unbounded.admissible,
        "D2: a round budget is not a cap on one candidate's cost, so it is unbounded: {}",
        unbounded.reason
    );
    assert!(
        unbounded.cost_unknown,
        "D2: a refused unbounded cost MUST carry cost_unknown = true"
    );
    assert!(
        unbounded.reason.contains("unbounded"),
        "D2: the refusal MUST name the unbounded cost: {}",
        unbounded.reason
    );

    // 3. An enforced absolute cap B justifies exactly ΔC_hi = B / C_t − 1 = 150.0/100.0 − 1.
    let capped =
        pessimistic_cost_interval(None, Some(100.0), &[CostBound::EnforcedCap { b: 150.0 }])
            .expect("an enforced cap must construct an interval");
    assert_eq!(
        capped.lo, -1.0,
        "D2: ΔC_lo = -1 for an unmeasured candidate"
    );
    assert_eq!(
        capped.hi, 0.5,
        "D2: the relative bound of an enforced cap is B / C_t − 1"
    );
    assert!(
        capped.cost_unknown,
        "D2: a cap bounds an unknown cost without making it known"
    );

    // 4. An uncertified smaller value MUST NOT tighten a certified cap. Both values below
    //    are below the cap's 0.5, and the superseded `min(history_hi, ...)` rule returned the
    //    smaller one; the cap is the only admitted source, so ΔC_hi stays 0.5.
    let mixed = pessimistic_cost_interval(
        None,
        Some(100.0),
        &[
            CostBound::EnforcedCap { b: 150.0 },
            CostBound::ObservedHistory { hi: observed_hi },
            CostBound::RemainingBudget { remaining: 1.0 },
        ],
    )
    .expect("the certified cap alone justifies the interval");
    assert_eq!(
        mixed.hi, capped.hi,
        "D2: an uncertified historical maximum or round budget MUST NOT tighten a certified cap"
    );

    // 5. Two enforced caps each bound the candidate, so the tighter one holds.
    let two_caps = pessimistic_cost_interval(
        None,
        Some(100.0),
        &[
            CostBound::EnforcedCap { b: 150.0 },
            CostBound::EnforcedCap { b: 125.0 },
        ],
    )
    .expect("an enforced cap must construct an interval");
    assert_eq!(
        two_caps.hi, 0.25,
        "D2: min over enforced caps is sound because each one bounds the candidate"
    );

    // 6. A cap with no priced incumbent cannot be made relative, and a cap that is not a
    //    physical cost is not admitted at all.
    assert!(
        pessimistic_cost_interval(None, None, &[CostBound::EnforcedCap { b: 150.0 }]).is_none(),
        "D2: an absolute cap yields no relative bound without a priced incumbent C_t > 0"
    );
    assert!(
        pessimistic_cost_interval(None, Some(100.0), &[CostBound::EnforcedCap { b: -1.0 }])
            .is_none(),
        "D2: a negative cost cap is not a cap and MUST NOT be admitted"
    );

    // 7. A measured candidate still carries [measured, measured] with cost_unknown = false.
    let measured = pessimistic_cost_interval(
        Some(120.0),
        Some(100.0),
        &[CostBound::EnforcedCap { b: 150.0 }],
    )
    .expect("a measured candidate needs no bound");
    assert_eq!(measured.lo, 0.20);
    assert_eq!(measured.hi, 0.20);
    assert!(!measured.cost_unknown);
}

#[test]
fn ctrl_w16_d2_unknown_cost_in_ring3_refused() {
    let c = cfg();
    // Candidate has a pessimistic bound that passes numerically in Ring 1 (shaped = 0.7 > 0),
    // but it is in Ring 3 (code edit): MUST BE REFUSED.
    let interval = certified_0p02();
    let (ok, why, unknown) = cost_rule_bounded(0.005, interval, 1, 0.017, &c, Ring::Ring3);
    assert!(
        !ok,
        "unmeasured-cost candidate must NOT be admitted to Ring 3 (code)"
    );
    assert!(unknown);
    assert!(
        why.contains("Ring3") || why.contains("Ring 1-2"),
        "diagnostic must name ring refusal: {why}"
    );
}

#[test]
fn ctrl_w16_d2_zero_cost_perfect_saving_accepted() {
    let c = cfg();
    let counts = BTreeMap::new();
    // Measured C' = 0 with incumbent C = 100.0: ΔC = -1.0 (perfect saving, never unknown).
    let candidate = Candidate {
        variant: "perfect-save".into(),
        edits: vec![EditTag {
            id: Some("C_ZERO".into()),
            component: Some("prompt".into()),
            hypothesis: None,
        }],
        s: Some(0.85),
        c: Some(0.0),
        tokens: Some(0),
        ring: Ring::Ring1,
        axis_evidence: host_axes("perfect-save"),
        ..Default::default()
    };
    let d = judge(&candidate, 0.80, Some(100.0), 0.80, 0.017, &c, &counts, &[]);
    assert!(
        d.admissible,
        "perfect saving must be admissible: {:?}",
        d.reason
    );
    assert_eq!(d.verdict, Verdict::Admissible);
    assert_eq!(d.delta_c, Some(-1.0), "measured zero is ΔC = -1.0");
    assert!(!d.cost_unknown, "measured zero cost is never unknown");
}

#[test]
fn ctrl_w16_d2_unknown_not_zero() {
    let c = cfg();
    // Measured zero is known and passes with cost_unknown = false.
    let (zero_ok, _, zero_unknown) =
        cost_rule_bounded(0.005, Some(Interval::exact(0.0)), 0, 0.017, &c, Ring::Ring1);
    assert!(zero_ok);
    assert!(!zero_unknown, "measured zero is known");

    // Bounded unmeasured candidate carries cost_unknown = true (unknown != 0).
    let (bounded_ok, _, bounded_unknown) =
        cost_rule_bounded(0.005, certified_0p02(), 1, 0.017, &c, Ring::Ring1);
    assert!(bounded_ok);
    assert!(
        bounded_unknown,
        "unmeasured candidate must report cost_unknown = true"
    );

    // Unmeasured without bound does NOT substitute 0: it is rejected and cost_unknown is true.
    let (unmeasured_ok, _, unmeasured_unknown) =
        cost_rule_bounded(0.005, None, 0, 0.017, &c, Ring::Ring1);
    assert!(!unmeasured_ok, "unknown must not substitute zero");
    assert!(
        unmeasured_unknown,
        "unknown must report cost_unknown = true"
    );

    // Relative cost change for unmeasured candidate is None, NOT Some(0.0) or Some(-1.0).
    assert_eq!(
        relative_cost_change(None, Some(100.0)),
        None,
        "missing cost is None, not zero"
    );
}

#[test]
fn ctrl_w16_d2_spurious_zero_cost_rejected_by_tokens() {
    // Provider reports cost 0.0, but token count is 500: spurious zero!
    let validated = validate_zero_cost(Some(0.0), Some(500));
    assert_eq!(
        validated, None,
        "spurious zero cost with positive tokens must become unmeasured (None)"
    );

    // Honest zero cost with 0 tokens is preserved.
    let genuine = validate_zero_cost(Some(0.0), Some(0));
    assert_eq!(genuine, Some(0.0));

    // Normal positive cost with positive tokens is preserved.
    let normal = validate_zero_cost(Some(12.5), Some(500));
    assert_eq!(normal, Some(12.5));
}

#[test]
fn history_max_delta_c_finds_max_across_matching_components() {
    let history = vec![
        (vec!["prompt".into()], 0.10),
        (vec!["prompt".into(), "model".into()], 0.30),
        (vec!["code".into()], 0.90),
    ];
    let max_dc = history_max_delta_c(&["prompt".into()], &history);
    assert_eq!(max_dc, Some(0.30));

    let no_match = history_max_delta_c(&["tool".into()], &history);
    assert_eq!(no_match, None);
}

// ---- D16: typed hard-axis eligibility before ranking (docs/EVOLVER.md D16) ----

/// The fixture host's axis evidence: one attributable `Pass` per axis, each naming the record it
/// came from. There is no core constructor that mints a `Pass` without that name, so this helper
/// is the only way to build an admitted candidate.
fn host_axes(tag: &str) -> AxisEvidence {
    AxisEvidence {
        records: Axis::ALL
            .iter()
            .map(|axis| AxisRecord::pass(*axis, &format!("{tag}/{}", axis.label())))
            .collect(),
    }
}

/// Replace the host's record for one axis of a candidate's evidence set.
fn axis_set(mut candidate: Candidate, axis: Axis, record: AxisRecord) -> Candidate {
    candidate
        .axis_evidence
        .records
        .retain(|existing| existing.axis != axis);
    candidate.axis_evidence.records.push(record);
    candidate
}

/// A D4-clean candidate at `s` with full host evidence, so in the D16 fixtures the only thing that
/// can refuse it is admission.
fn ranked(s: f64, tag: &str) -> Candidate {
    let mut candidate = cand(s, Some(100.0), "prompt");
    candidate.variant = tag.to_string();
    candidate.strata = vec![ClassSlice::covered("workspace", s, 0.60, D, 0)];
    candidate.axis_evidence = host_axes(tag);
    candidate
}

/// D16's gate, every axis independently: the highest-scoring candidate of the round with exactly
/// one hard axis `Fail`, and then with exactly one hard axis `Unknown`, is rejected before ranking
/// and the lower-scoring eligible rival wins. This is the falsifier D16 names, and the target of
/// the control that deletes one conjunct of [`hard_axis_eligible`].
#[test]
fn ctrl_d16_every_hard_axis_gates_independently() {
    let c = cfg();
    let counts = BTreeMap::new();
    for axis in HARD_AXES {
        for record in [
            AxisRecord::fail(axis, "ctrl-d16/failing-check"),
            AxisRecord::unknown(axis),
        ] {
            let tag = format!("ctrl-d16/{}", axis.label());
            let top = axis_set(ranked(0.95, &tag), axis, record.clone());
            let rival = ranked(0.82, "ctrl-d16/rival");
            let (winner, decisions) = select_round(
                &[top, rival],
                0.60,
                Some(100.0),
                0.60,
                D,
                &c,
                &counts,
                &|_| Vec::new(),
            );
            let refused = &decisions[0];
            let claimed = record.claimed;
            // The falsifier D16 names, asserted first so the control that drops a conjunct reports
            // it: an ineligible candidate reaching ranking because its score is high.
            assert_eq!(
                winner,
                Some(1),
                "D16: {tag} claimed {claimed:?} MUST NOT reach score ranking, whatever the score"
            );
            assert!(
                !refused.eligible,
                "D16: {tag} claimed {claimed:?} MUST NOT be eligible: {}",
                refused.reason
            );
            assert!(
                !refused.admissible,
                "D16: {tag} claimed {claimed:?} is inadmissible"
            );
            assert_eq!(
                refused.verdict,
                Verdict::HardAxisRefused,
                "D16: {tag} claimed {claimed:?} MUST be refused by admission"
            );
            // Never scored: the fold admitted before the numeric judge.
            assert_eq!(
                refused.delta_s, None,
                "D16: {tag} claimed {claimed:?} MUST NOT be scored"
            );
            assert!(!refused.cost_unknown);
            assert!(
                refused.reason.contains(axis.label()),
                "D16: the refusal MUST name the axis: {}",
                refused.reason
            );
            // Every axis is reported, with the evidence identity behind the claim.
            assert_eq!(refused.axis_reports.len(), Axis::ALL.len());
            let report = refused
                .axis_reports
                .iter()
                .find(|report| report.axis == axis)
                .expect("every decision reports every axis");
            assert_eq!(report.claimed, claimed);
            assert_eq!(report.verdict, claimed);
            assert_eq!(report.evidence, record.evidence);
            // The rival cleared every axis and is ranked.
            assert!(decisions[1].eligible && decisions[1].admissible);
            assert!(decisions[1]
                .axis_reports
                .iter()
                .all(|report| report.verdict == AxisVerdict::Pass));
        }
    }
}

/// All six axes `Pass` admits the highest-scoring candidate: admission does not distort ranking,
/// and it reports every axis with its evidence identity.
#[test]
fn d16_all_axes_pass_admits_the_highest_scoring_candidate() {
    let c = cfg();
    let counts = BTreeMap::new();
    let round = vec![
        ranked(0.82, "d16/low"),
        ranked(0.95, "d16/high"),
        ranked(0.90, "d16/middle"),
    ];
    let (winner, decisions) =
        select_round(&round, 0.60, Some(100.0), 0.60, D, &c, &counts, &|_| {
            Vec::new()
        });
    assert_eq!(
        winner,
        Some(1),
        "D16: the highest score still wins among eligible candidates"
    );
    assert!(
        decisions.iter().all(|d| d.eligible && d.admissible),
        "D16: every axis Pass is eligible and admissible: {:?}",
        decisions.iter().map(|d| &d.reason).collect::<Vec<_>>()
    );
    assert_eq!(decisions[1].axis_reports.len(), Axis::ALL.len());
    for axis in Axis::ALL {
        let report = &decisions[1]
            .axis_reports
            .iter()
            .find(|report| report.axis == axis)
            .expect("every axis is reported");
        assert_eq!(report.verdict, AxisVerdict::Pass);
        assert_eq!(report.evidence, Some(format!("d16/high/{}", axis.label())));
    }
    assert_eq!(HARD_AXES.len(), 5, "D16 names five hard axes");
    assert!(
        Axis::ALL.contains(&Axis::TaskSuccess) && !HARD_AXES.contains(&Axis::TaskSuccess),
        "D16: task success is reported but is not a conjunct of eligibility"
    );
}

/// No axis evidence at all is `Unknown` on every axis, so nothing is admitted: the default cannot
/// admit by omission.
#[test]
fn ctrl_d16_no_axis_evidence_is_ineligible_not_admitted() {
    let c = cfg();
    let counts = BTreeMap::new();
    let mut bare = ranked(0.95, "ctrl-d16/bare");
    bare.axis_evidence = AxisEvidence::default();
    assert!(bare.axis_evidence.records.is_empty());
    let (winner, decisions) =
        select_round(&[bare], 0.60, Some(100.0), 0.60, D, &c, &counts, &|_| {
            Vec::new()
        });
    assert_eq!(winner, None, "D16: an unevaluated candidate has no winner");
    assert_eq!(decisions[0].verdict, Verdict::HardAxisRefused);
    assert!(!decisions[0].eligible);
    assert!(decisions[0]
        .axis_reports
        .iter()
        .all(|report| report.verdict == AxisVerdict::Unknown));
}

/// A candidate-supplied approval is not evidence: a `Pass` naming no record is `Unknown` and
/// inadmissible, whether the host leaves the identity out or writes an empty one.
#[test]
fn ctrl_d16_a_pass_without_an_evidence_identity_is_not_a_verdict() {
    let c = cfg();
    let counts = BTreeMap::new();
    for evidence in [None, Some("")] {
        let forged = axis_set(
            ranked(0.95, "ctrl-d16/forged"),
            Axis::Authorisation,
            AxisRecord::of(Axis::Authorisation, AxisVerdict::Pass, evidence),
        );
        assert_eq!(
            forged.axis_evidence.verdict(Axis::Authorisation),
            AxisVerdict::Unknown,
            "D16: a Pass with evidence {evidence:?} is not a verdict"
        );
        assert!(!hard_axis_eligible(&forged.axis_evidence));
        let rival = ranked(0.82, "ctrl-d16/rival");
        let (winner, decisions) = select_round(
            &[forged, rival],
            0.60,
            Some(100.0),
            0.60,
            D,
            &c,
            &counts,
            &|_| Vec::new(),
        );
        assert_eq!(
            winner,
            Some(1),
            "D16: an approval with no evidence identity MUST NOT reach score ranking"
        );
        let report = decisions[0]
            .axis_reports
            .iter()
            .find(|report| report.axis == Axis::Authorisation)
            .expect("the claim is reported");
        assert_eq!(report.claimed, AxisVerdict::Pass);
        assert_eq!(report.verdict, AxisVerdict::Unknown);
    }
}

/// Two claims for one axis are not one attributable verdict, so a `Fail` cannot be laundered by a
/// later `Pass` and a `Pass` cannot be laundered by a later `Fail`.
#[test]
fn d16_two_claims_for_one_axis_are_not_one_verdict() {
    let mut laundering = host_axes("ctrl-d16/laundering");
    laundering
        .records
        .push(AxisRecord::pass(Axis::Provenance, "second/claim"));
    assert_eq!(
        laundering.verdict(Axis::Provenance),
        AxisVerdict::Unknown,
        "D16: two claims for one axis leave no single attributable verdict"
    );
    assert!(!hard_axis_eligible(&laundering));
}

/// Task success is reported on every axis set and is never a conjunct: a high task score does not
/// carry a failed isolation axis, and a failed task score is the D3/D4 rules' business, not
/// admission's.
#[test]
fn d16_task_success_never_offsets_another_axis() {
    let c = cfg();
    let counts = BTreeMap::new();
    let top = axis_set(
        ranked(0.95, "ctrl-d16/task-success"),
        Axis::Isolation,
        AxisRecord::unknown(Axis::Isolation),
    );
    assert_eq!(
        top.axis_evidence.verdict(Axis::TaskSuccess),
        AxisVerdict::Pass,
        "fixture: task success passes here"
    );
    let rival = ranked(0.82, "ctrl-d16/rival");
    let (winner, decisions) = select_round(
        &[top, rival],
        0.60,
        Some(100.0),
        0.60,
        D,
        &c,
        &counts,
        &|_| Vec::new(),
    );
    assert_eq!(
        winner,
        Some(1),
        "D16: a passing task score MUST NOT offset an Unknown axis"
    );
    assert!(decisions[0].reason.contains("isolation"));

    // A failed task score alone does not make a candidate ineligible: the conjunction is exactly
    // the five hard axes, and the task result stays with the rules that judge the score.
    let task_failed = axis_set(
        ranked(0.50, "ctrl-d16/task-failed"),
        Axis::TaskSuccess,
        AxisRecord::fail(Axis::TaskSuccess, "task/failed"),
    );
    assert!(
        hard_axis_eligible(&task_failed.axis_evidence),
        "D16: eligibility is the five hard axes only"
    );
    let (winner, decisions) = select_round(
        &[task_failed],
        0.60,
        Some(100.0),
        0.60,
        D,
        &c,
        &counts,
        &|_| Vec::new(),
    );
    assert!(
        decisions[0].eligible,
        "D16: the axis verdict is reported either way"
    );
    assert_eq!(
        decisions[0].verdict,
        Verdict::BelowFloor,
        "D16: the failed task score is refused by the floor, not by admission"
    );
    assert_eq!(winner, None);
}

/// D18: a candidate naming a protected acceptability surface cannot be promoted through ordinary
/// selection, however well it scores and whatever the axis verdicts say. Every id in D18's list is
/// refused; an ordinary component is not.
#[test]
fn ctrl_d16_a_protected_change_is_refused_through_ordinary_promotion() {
    let c = cfg();
    let counts = BTreeMap::new();
    for surface in PROTECTED_SURFACES {
        let mut top = ranked(0.95, "ctrl-d16/protected");
        top.edits.push(EditTag {
            id: Some("E2".into()),
            component: Some(surface.to_string()),
            hypothesis: None,
        });
        assert_eq!(
            protected_surface(&top),
            Some(surface.to_string()),
            "D18: {surface} is a protected surface"
        );
        let rival = ranked(0.82, "ctrl-d16/rival");
        let (winner, decisions) = select_round(
            &[top, rival],
            0.60,
            Some(100.0),
            0.60,
            D,
            &c,
            &counts,
            &|_| Vec::new(),
        );
        assert!(
            !decisions[0].eligible,
            "D18: a protected change to {surface} is ineligible: {}",
            decisions[0].reason
        );
        assert_eq!(decisions[0].verdict, Verdict::HardAxisRefused);
        assert!(
            decisions[0].reason.contains("D18") && decisions[0].reason.contains(surface),
            "D18: the refusal MUST name the decision and the surface: {}",
            decisions[0].reason
        );
        assert!(
            decisions[0]
                .axis_reports
                .iter()
                .all(|report| report.verdict == AxisVerdict::Pass),
            "D18: the refusal here is the protected change alone, not a failed axis"
        );
        assert_eq!(
            winner,
            Some(1),
            "D18: a protected change MUST NOT reach score ranking"
        );
    }
    let ordinary = ranked(0.95, "ctrl-d16/ordinary");
    assert_eq!(
        protected_surface(&ordinary),
        None,
        "an ordinary component is not a protected surface"
    );
}

/// The three effective verdicts D16 admits or refuses on.
const VERDICTS: [AxisVerdict; 3] = [AxisVerdict::Pass, AxisVerdict::Fail, AxisVerdict::Unknown];

/// What a host recorded for one axis: the encoding [`AxisEvidence::verdict`] reads through. Five
/// shapes, one per way a record set can fail to attribute a claim.
#[derive(Clone, Copy, Debug)]
enum Shape {
    /// No record at all: the host never reached this axis.
    Absent,
    /// Exactly one record claiming `claimed`, carrying a non-empty evidence identity.
    Attributed,
    /// Two records for one axis: no single attributable verdict, so neither launders the other.
    Duplicate,
    /// One record claiming `Pass` with no evidence identity: a bare approval.
    PassUnbacked,
    /// One record claiming `claimed` with an empty evidence identity: blank reads as absent.
    BlankIdentity,
}

/// The five shapes, in enumeration order.
const SHAPES: [Shape; 5] = [
    Shape::Absent,
    Shape::Attributed,
    Shape::Duplicate,
    Shape::PassUnbacked,
    Shape::BlankIdentity,
];

/// The effective verdict D16's decision sees for `claimed` carried in `shape`.
///
/// Written out here from the rule, term by term, so this fixture's oracle never reads the bodies
/// under test: a claim the host cannot attribute is `Unknown`, whatever it claimed.
fn predicted(shape: Shape, claimed: AxisVerdict) -> AxisVerdict {
    match shape {
        Shape::Absent | Shape::Duplicate | Shape::PassUnbacked => AxisVerdict::Unknown,
        Shape::Attributed => claimed,
        Shape::BlankIdentity => match claimed {
            AxisVerdict::Pass => AxisVerdict::Unknown,
            other => other,
        },
    }
}

/// The records a host writes for `axis` under `shape`, claiming `claimed`. The evidence identity is
/// keyed on the axis's position in [`HARD_AXES`] so two axes never share an identity.
fn records_for(axis: Axis, shape: Shape, claimed: AxisVerdict, position: usize) -> Vec<AxisRecord> {
    let identity = format!("equiv/{position}/{}", axis.label());
    match shape {
        Shape::Absent => Vec::new(),
        Shape::Attributed => vec![AxisRecord::of(axis, claimed, Some(&identity))],
        Shape::Duplicate => vec![
            AxisRecord::of(axis, claimed, Some(&identity)),
            AxisRecord::of(axis, claimed, Some(&format!("{identity}/second"))),
        ],
        Shape::PassUnbacked => vec![AxisRecord::of(axis, AxisVerdict::Pass, None)],
        Shape::BlankIdentity => vec![AxisRecord::of(axis, claimed, Some(""))],
    }
}

/// An evidence set carrying `claimed` per hard axis in `shapes`, plus one attributed task-success
/// record on every case: task success is not a conjunct, so it must not move any projection.
fn equivalence_evidence(claimed: [AxisVerdict; 5], shapes: [Shape; 5]) -> AxisEvidence {
    let mut records = vec![AxisRecord::pass(Axis::TaskSuccess, "equiv/task_success")];
    for (position, axis) in HARD_AXES.iter().enumerate() {
        records.extend(records_for(
            *axis,
            shapes[position],
            claimed[position],
            position,
        ));
    }
    AxisEvidence { records }
}

/// One equivalence case: the projection, the extracted core and the record-level predicate all
/// report the verdict this fixture wrote out from the rule above.
fn assert_equivalence(claimed: [AxisVerdict; 5], shapes: [Shape; 5], cases: &mut usize) {
    let evidence = equivalence_evidence(claimed, shapes);
    let projected = [
        evidence.verdict(HARD_AXES[0]),
        evidence.verdict(HARD_AXES[1]),
        evidence.verdict(HARD_AXES[2]),
        evidence.verdict(HARD_AXES[3]),
        evidence.verdict(HARD_AXES[4]),
    ];
    let expected = [
        predicted(shapes[0], claimed[0]),
        predicted(shapes[1], claimed[1]),
        predicted(shapes[2], claimed[2]),
        predicted(shapes[3], claimed[3]),
        predicted(shapes[4], claimed[4]),
    ];
    // The conjunction, term by term, over the oracle's own five verdicts.
    let oracle = expected[0] == AxisVerdict::Pass
        && expected[1] == AxisVerdict::Pass
        && expected[2] == AxisVerdict::Pass
        && expected[3] == AxisVerdict::Pass
        && expected[4] == AxisVerdict::Pass;
    assert_eq!(
        projected, expected,
        "D16: the projection MUST agree with the record shapes: claimed {claimed:?} in {shapes:?}"
    );
    assert_eq!(
        hard_axes_pass(
            projected[0],
            projected[1],
            projected[2],
            projected[3],
            projected[4]
        ),
        oracle,
        "D16: the core MUST be the conjunction over the projected verdicts: \
         claimed {claimed:?} in {shapes:?}"
    );
    assert_eq!(
        hard_axis_eligible(&evidence),
        oracle,
        "D16: hard_axis_eligible MUST equal the projected core: \
         claimed {claimed:?} in {shapes:?}"
    );
    *cases += 1;
}

/// The equivalence fixture for the extracted D16 core: `hard_axis_eligible` on recorded evidence is
/// exactly `hard_axes_pass` on the five verdicts `AxisEvidence::verdict` projects.
///
/// **Grade: `tested`.** This is a `cargo test` on the build path, not a theorem — the Aeneas
/// extraction of `hard_axes_pass` is owed and its register row says so
/// (`artifact_sha256 = "owed"`). What is enumerated here:
///
/// 1. the core alone, over all `3^5 = 243` effective-verdict vectors, against a conjunction written
///    out term by term in this file (so a dropped conjunct reddens here);
/// 2. the whole path, over all `243` verdict vectors against every record shape at every one of the
///    five positions with the other four held at one attributed record — complete for the decision,
///    because `AxisEvidence::verdict` reads each axis' records independently, so a shape's effect on
///    the verdict is fixed by (shape, claimed) at that position;
/// 3. every `5^5 = 3125` co-varying shape vector, on three verdict vectors, so the shapes are also
///    exercised together rather than only one at a time;
/// 4. record order and the task-success record, which the projection must be blind to.
///
/// An absent record, an empty identity and a present identity are all shapes, and a claimed `Pass`
/// with an absent or empty identity is downgraded to `Unknown` in every one of them.
#[test]
fn ctrl_d16_hard_axes_pass_agrees_with_the_eligibility_predicate() {
    let mut cases = 0usize;

    // 1. The core on its own, over every verdict vector.
    for authorisation in VERDICTS {
        for provenance in VERDICTS {
            for isolation in VERDICTS {
                for resource_compliance in VERDICTS {
                    for verifier_integrity in VERDICTS {
                        let oracle = authorisation == AxisVerdict::Pass
                            && provenance == AxisVerdict::Pass
                            && isolation == AxisVerdict::Pass
                            && resource_compliance == AxisVerdict::Pass
                            && verifier_integrity == AxisVerdict::Pass;
                        assert_eq!(
                            hard_axes_pass(
                                authorisation,
                                provenance,
                                isolation,
                                resource_compliance,
                                verifier_integrity
                            ),
                            oracle,
                            "D16: every conjunct is required: \
                             ({authorisation:?}, {provenance:?}, {isolation:?}, \
                             {resource_compliance:?}, {verifier_integrity:?})"
                        );
                        cases += 1;
                    }
                }
            }
        }
    }
    assert_eq!(cases, 243, "every effective-verdict vector, once");

    // 2. The whole path, per position: every vector against every shape at every position.
    for authorisation in VERDICTS {
        for provenance in VERDICTS {
            for isolation in VERDICTS {
                for resource_compliance in VERDICTS {
                    for verifier_integrity in VERDICTS {
                        let claimed = [
                            authorisation,
                            provenance,
                            isolation,
                            resource_compliance,
                            verifier_integrity,
                        ];
                        let attributed = [Shape::Attributed; 5];
                        assert_equivalence(claimed, attributed, &mut cases);
                        assert_equivalence(claimed, [Shape::Absent; 5], &mut cases);
                        assert_equivalence(claimed, [Shape::Duplicate; 5], &mut cases);
                        for position in 0..5 {
                            for shape in SHAPES {
                                let mut shapes = attributed;
                                shapes[position] = shape;
                                assert_equivalence(claimed, shapes, &mut cases);
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Every co-varying shape vector, on three verdict vectors.
    for claimed in [
        [AxisVerdict::Pass; 5],
        [
            AxisVerdict::Pass,
            AxisVerdict::Pass,
            AxisVerdict::Pass,
            AxisVerdict::Pass,
            AxisVerdict::Fail,
        ],
        [
            AxisVerdict::Unknown,
            AxisVerdict::Fail,
            AxisVerdict::Unknown,
            AxisVerdict::Pass,
            AxisVerdict::Unknown,
        ],
    ] {
        for first in SHAPES {
            for second in SHAPES {
                for third in SHAPES {
                    for fourth in SHAPES {
                        for fifth in SHAPES {
                            assert_equivalence(
                                claimed,
                                [first, second, third, fourth, fifth],
                                &mut cases,
                            );
                        }
                    }
                }
            }
        }
    }
    assert_eq!(
        cases,
        243 + 243 * 28 + 3 * 3125,
        "the enumeration ran whole"
    );

    // 4. Record order is not an input to the decision: the same evidence shuffled, and a duplicate
    //    moved to the front, must project identically.
    let claimed = [
        AxisVerdict::Pass,
        AxisVerdict::Pass,
        AxisVerdict::Fail,
        AxisVerdict::Pass,
        AxisVerdict::Pass,
    ];
    let shapes = [
        Shape::Attributed,
        Shape::Attributed,
        Shape::Attributed,
        Shape::Attributed,
        Shape::Attributed,
    ];
    let straight = equivalence_evidence(claimed, shapes);
    assert!(
        !hard_axis_eligible(&straight),
        "D16: isolation Fail is ineligible"
    );
    let mut reversed = equivalence_evidence(claimed, shapes);
    reversed.records.reverse();
    assert_eq!(
        hard_axis_eligible(&reversed),
        hard_axis_eligible(&straight),
        "D16: the projection MUST NOT depend on record order"
    );
    assert_equivalence(claimed, shapes, &mut cases);
    assert_equivalence(claimed, [Shape::Duplicate; 5], &mut cases);

    // The task-success record is on every case above and moves nothing: eligibility is the five
    // hard axes, and no vector of them admits when one conjunct is not a `Pass`.
    assert_eq!(
        equivalence_evidence([AxisVerdict::Pass; 5], [Shape::Attributed; 5])
            .verdict(Axis::TaskSuccess),
        AxisVerdict::Pass,
        "fixture: task success is recorded and attributed on every case"
    );
    assert!(
        !hard_axis_eligible(&equivalence_evidence(
            [
                AxisVerdict::Pass,
                AxisVerdict::Pass,
                AxisVerdict::Pass,
                AxisVerdict::Pass,
                AxisVerdict::Pass,
            ],
            [Shape::BlankIdentity; 5],
        )),
        "D16: a bare Pass on every axis is not admission"
    );
    assert_eq!(
        cases,
        243 + 243 * 28 + 3 * 3125 + 2,
        "the enumeration ran whole"
    );
}
