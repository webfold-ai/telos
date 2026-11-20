//! The round's fold, exercised on fixtures (`docs/waves/w07-round-v0.md` I-W07-T3).
//!
//! Split out of `selection.rs` by the 1200-line per-file cap
//! (`crates/intent-cli/src/tooling/gates.rs` `budget`), the same split
//! `telos-core/src/selection.rs` carries. The fixtures build a candidate directly
//! rather than through `propose`, so each arm of the fold is exercised on the evidence
//! that arm reads; the stage sequence itself is `round/mod.rs`'s `w07_round_stages`.

use super::*;
use crate::eval::{Terminal, Trial};
use crate::round::evaluate::{measure, Evidence};
use crate::selection::AxisRecord;

/// Every hard axis an eligible host passes, each naming its evidence record.
fn eligible_axes() -> AxisEvidence {
    AxisEvidence {
        records: Axis::ALL
            .iter()
            .map(|axis| AxisRecord::pass(*axis, "rec/axis"))
            .collect(),
    }
}

/// `tasks` graded trials, all completed and all scoring `s`.
fn trials(tasks: usize, s: f64) -> Vec<Trial> {
    (0..tasks)
        .map(|index| {
            Trial::new(
                format!("t{index}"),
                "default",
                Some(true),
                Terminal::Completed,
                BTreeMap::new(),
                Some(100),
                s,
                1,
            )
        })
        .collect()
}

/// An evaluated candidate: `s` over four graded trials, `prompt` touched and fired,
/// one ceiling-free terminal mix, a measured cost and in-plan latency.
fn candidate(slot: usize, s: f64) -> Candidate {
    let mut ev = Evidence::for_slot(slot, "prompt");
    ev.trials = trials(4, s);
    ev.fired = BTreeMap::from([("prompt".to_string(), 12)]);
    ev.durations_us = vec![1_000; 4];
    ev.tool_calls = vec![4; 4];
    ev.cost = Some(0.20);
    ev.tokens = Some(2_000);
    candidate_from(slot, ev)
}

fn candidate_from(slot: usize, ev: Evidence) -> Candidate {
    Candidate {
        slot,
        component: ev.component.clone(),
        ring: Ring::Ring1,
        reading: measure(&ev),
        axis_evidence: eligible_axes(),
    }
}

/// A round of `candidates` over an incumbent scoring `S_t = 0.60` and a ratchet
/// `M_t = 0.60`, so `delta_1 = 0.05` reads as a hurdle a 0.20 gain clears.
fn round(candidates: Vec<Candidate>) -> Round {
    Round {
        s_incumbent: 0.60,
        m_t: 0.60,
        delta_1: 0.05,
        max_quantile: None,
        incumbent_c: Some(0.20),
        incumbent_counts: BTreeMap::new(),
        limits: CompletionLimits::new(0.5, 60_000_000, 100),
        enforced_cost_cap: None,
        partition: Partition {
            declared_before_round: true,
            feeds_selection: true,
        },
        eval_budget_exceeded: false,
        candidates,
    }
}

fn cfg() -> RrsiConfig {
    RrsiConfig::default()
}

/// The W07-T3 control. The catalog entry `ctrl-w06-c-g2-unexercised-edit` mutates
/// `eval::admit_exposure` (`crates/intent-cli/src/tooling/control_catalog.json`, the
/// `old`/`new` pair in its `w06` group) and runs
/// `cargo test -p telos-core --lib ctrl_w06_c_g2_unexercised_edit`, so this test's
/// name carries that control's id and the mutation reddens the stage, not only the
/// library function.
#[test]
fn ctrl_w06_c_g2_unexercised_edit_through_the_round_stage() {
    // A cap set above every observed output: the knob is in the diff and never binds.
    let mut ev = Evidence::for_slot(0, "config");
    ev.trials = trials(4, 0.95);
    ev.fired = BTreeMap::from([("config".to_string(), 0)]);
    ev.durations_us = vec![1_000; 4];
    ev.tool_calls = vec![4; 4];
    ev.cost = Some(0.20);
    ev.tokens = Some(2_000);
    let unexercised = candidate_from(0, ev);

    // A rival that did exercise its edit, and gained less.
    let rival = candidate(1, 0.70);
    let got = select(&round(vec![unexercised.clone(), rival]), &cfg());

    assert_eq!(
        got.winner,
        Some(1),
        "the unexercised candidate scored higher (0.95 > 0.70) and MUST NOT win (D11)"
    );
    let refused = &got.folds[0];
    assert!(!refused.admitted());
    assert_eq!(refused.refusal().unwrap().gate(), Gate::Exposure);
    assert_eq!(
        refused.refusal(),
        Some(&Refusal::Unexercised {
            components: vec!["config".to_string()]
        }),
        "the refusal names the component that never fired"
    );
    let text = refused.reason().unwrap();
    assert!(text.contains("D11") && text.contains("config"), "{text}");
    assert_eq!(refused.unexercised, vec!["config".to_string()]);
    // The report and the exclusion agree: `evaluate` named it, selection refused on it.
    assert_eq!(
        unexercised.reading.unexercised, refused.unexercised,
        "the D11 report and the D11 exclusion are the same set"
    );
    assert_eq!(got.refusals(), vec![(0, refused.refusal().unwrap())]);
}

#[test]
fn the_fold_runs_its_arms_in_the_declared_order() {
    assert_eq!(
        Gate::ORDER.map(Gate::label),
        [
            "hard_axis",
            "floor",
            "delta_family",
            "completion_guard",
            "exposure",
            "partition",
            "cost_rule"
        ]
    );
    // The six arms this wave's brief names, in order, after D16's admission.
    assert_eq!(
        Gate::ORDER[1..]
            .iter()
            .copied()
            .map(Gate::label)
            .collect::<Vec<_>>(),
        [
            "floor",
            "delta_family",
            "completion_guard",
            "exposure",
            "partition",
            "cost_rule"
        ]
    );
    // A candidate that would fail several arms reports the first: it names a
    // protected surface, never fires, sits below the floor and has an unknown axis.
    let mut ev = Evidence::for_slot(0, "evidence-schema");
    ev.trials = trials(4, 0.10);
    ev.fired = BTreeMap::from([("evidence-schema".to_string(), 0)]);
    let got = select(&round(vec![candidate_from(0, ev)]), &cfg());
    assert_eq!(
        got.folds[0].refusal().unwrap().gate(),
        Gate::HardAxis,
        "D16 runs ahead of every number, so the axes are the first reason reported"
    );
    assert!(!got.folds[0].admitted());
}

#[test]
fn a_candidate_that_clears_every_arm_wins_and_ratchets() {
    let got = select(&round(vec![candidate(0, 0.80)]), &cfg());
    let fold = got.winning_fold().expect("an admissible fold wins");
    assert!(fold.admitted());
    assert_eq!(fold.s, Some(0.80));
    assert!((fold.delta_s.unwrap() - 0.20).abs() < 1e-9);
    assert_eq!(got.winner, Some(0));
    assert!(got.ratchet);
    assert!(!got.report_only);
    assert!((got.m_next - 0.80).abs() < 1e-9, "M moves to the winner's score");
    assert!(got.m_next > 0.60);
    assert_eq!(got.m_candidates, 1);
    assert!(
        (got.delta_family - 0.05).abs() < 1e-9,
        "a(m_t = 1) = 1, so the hurdle is delta_1 itself"
    );
    assert_eq!(fold.reason(), None, "an admissible fold carries no reason");
    assert_eq!(fold.delta_c.unwrap().hi, 0.0, "cost measured, C' = C_t");
}

#[test]
fn the_floor_refuses_a_candidate_below_it_and_names_the_quantities() {
    // M_t = 0.60 above S' = 0.50, so the noise-adjusted floor refuses it.
    let mut round = round(vec![candidate(0, 0.50)]);
    round.s_incumbent = 0.40;
    let floor = 0.60 - 0.05;
    let got = select(&round, &cfg());
    assert_eq!(
        got.folds[0].refusal(),
        Some(&Refusal::BelowFloor {
            s: 0.50,
            floor,
            delta_family: 0.05
        }),
        "S' 0.50 < M_t 0.60 - delta_family 0.05"
    );
    assert_eq!(
        got.folds[0].refusal().unwrap().gate(),
        Gate::Floor,
        "and the reason names the arm that fired"
    );
    assert_eq!(got.winner, None);
    assert!(!got.ratchet, "nothing was admitted, so nothing ratchets");
    assert_eq!(got.m_next, 0.60);
}

#[test]
fn an_absent_score_is_refused_at_the_floor_and_never_read_as_zero() {
    let mut ev = Evidence::for_slot(0, "prompt");
    ev.fired = BTreeMap::from([("prompt".to_string(), 3)]);
    let got = select(&round(vec![candidate_from(0, ev)]), &cfg());
    let fold = &got.folds[0];
    assert_eq!(fold.s, None);
    assert_eq!(
        fold.refusal(),
        Some(&Refusal::NotEvaluated { trials: 0 }),
        "an unmeasured candidate is refused, never placed at zero"
    );
    assert_eq!(fold.refusal().unwrap().gate(), Gate::Floor);
    assert_eq!(got.winner, None);
}

#[test]
fn the_family_hurdle_widens_with_m_and_refuses_a_single_candidate_gain() {
    // D10's falsifier arm: the same 0.06 gain wins at m_t = 1 and is refused at
    // m_t = 4, where a(4) = sqrt(2 ln 4) widens the hurdle past it.
    let wide = round(vec![
        candidate(0, 0.66),
        candidate(1, 0.60),
        candidate(2, 0.60),
        candidate(3, 0.60),
    ]);
    let alone = select(&round(vec![candidate(0, 0.66)]), &cfg());
    assert!(
        alone.folds[0].admitted(),
        "delta_1 = 0.05 clears a 0.06 gain when the family is one candidate"
    );
    let got = select(&wide, &cfg());
    let hurdle = (2.0f64 * 4.0f64.ln()).sqrt() * 0.05;
    assert!((got.delta_family - hurdle).abs() < 1e-9, "a(4) = 1.665...");
    assert!(hurdle > 0.05, "the family hurdle is strictly wider than delta_1");
    assert_eq!(
        got.folds[0].refusal(),
        Some(&Refusal::FamilyHurdle {
            delta_s: 0.66f64 - 0.60f64,
            m_candidates: 4,
            delta_family: hurdle
        }),
        "a gain that clears single-candidate delta_1 does not clear the family null"
    );
    assert_eq!(
        got.m_candidates, 4,
        "m_t is the candidate count, not the admitted one: no candidate can be admitted \
         by shrinking the family it was selected from"
    );
    assert_eq!(got.winner, None);
}

#[test]
fn the_empirical_max_quantile_clamps_the_family_hurdle() {
    let mut round = round(vec![candidate(0, 0.80)]);
    round.delta_1 = 0.50;
    let unclamped = select(&round, &cfg());
    assert!((unclamped.delta_family - 0.50).abs() < 1e-9);
    assert_eq!(
        unclamped.folds[0].refusal().unwrap().gate(),
        Gate::DeltaFamily,
        "a 0.20 gain is inside a 0.50 hurdle"
    );
    // The calibration record's max-quantile caps the hurdle, and that is what admits it.
    round.max_quantile = Some(0.10);
    let clamped = select(&round, &cfg());
    assert!((clamped.delta_family - 0.10).abs() < 1e-9);
    assert!(
        clamped.folds[0].admitted(),
        "the clamped hurdle admits what the wide one refused"
    );
}

#[test]
fn a_ceiling_bound_is_non_compensatory() {
    // D12 (d): three of four trials cancelled at a perfect correctness rate is
    // refused on completion; one in four is inside the bound and admitted.
    let mixed = |ceilings: usize| {
        let mut ev = Evidence::for_slot(0, "prompt");
        ev.trials = (0..4)
            .map(|index| Trial::new(
                format!("t{index}"),
                "default",
                Some(true),
                if index < ceilings {
                    Terminal::Ceiling
                } else {
                    Terminal::Completed
                },
                BTreeMap::new(),
                Some(100),
                1.0,
                1,
            ))
            .collect();
        ev.fired = BTreeMap::from([("prompt".to_string(), 9)]);
        ev.durations_us = vec![1_000; 4];
        ev.tool_calls = vec![4; 4];
        ev.cost = Some(0.20);
        ev.tokens = Some(2_000);
        candidate_from(0, ev)
    };

    let got = select(&round(vec![mixed(3)]), &cfg());
    assert_eq!(
        got.folds[0].refusal(),
        Some(&Refusal::Completion {
            bound: Bound::CeilingRate,
            observed: 0.75,
            limit: 0.5
        }),
        "3 of 4 trials cancelled: correctness 1.0 does not buy it"
    );
    assert_eq!(got.winner, None);

    let got = select(&round(vec![mixed(1)]), &cfg());
    assert!(
        got.folds[0].admitted(),
        "a ceiling rate inside the bound is not a completion refusal"
    );
    assert_eq!(got.winner, Some(0));
}

#[test]
fn an_absent_duration_or_tool_summary_is_refused_and_never_zero() {
    let mut ev = Evidence::for_slot(0, "prompt");
    ev.trials = trials(4, 0.80);
    ev.fired = BTreeMap::from([("prompt".to_string(), 9)]);
    ev.cost = Some(0.20);
    ev.tokens = Some(2_000);

    // No durations and no tool counts: the p90 is absent, not zero.
    let got = select(&round(vec![candidate_from(0, ev.clone())]), &cfg());
    assert_eq!(
        got.folds[0].refusal(),
        Some(&Refusal::AbsentSummary {
            bound: Bound::P90DurationUs,
            limit: 60_000_000.0
        }),
        "an absent measurement is refused rather than read as the best value"
    );
    assert_eq!(
        got.folds[0].refusal().unwrap().gate(),
        Gate::CompletionGuard
    );

    // Durations present, tool calls still absent: the guard reads them in order.
    ev.durations_us = vec![1_000; 4];
    let got = select(&round(vec![candidate_from(0, ev.clone())]), &cfg());
    assert_eq!(
        got.folds[0].refusal(),
        Some(&Refusal::AbsentSummary {
            bound: Bound::MedianToolCalls,
            limit: 100.0
        })
    );

    // Both present, the latency over the plan's bound.
    ev.tool_calls = vec![4; 4];
    let mut over = round(vec![candidate_from(0, ev.clone())]);
    over.limits = CompletionLimits::new(0.5, 500, 2);
    let got = select(&over, &cfg());
    assert_eq!(
        got.folds[0].refusal(),
        Some(&Refusal::Completion {
            bound: Bound::P90DurationUs,
            observed: 1_000.0,
            limit: 500.0
        })
    );

    // Latency inside the bound, the tool-call median over it.
    let mut over = round(vec![candidate_from(0, ev)]);
    over.limits = CompletionLimits::new(0.5, 60_000_000, 2);
    let got = select(&over, &cfg());
    assert_eq!(
        got.folds[0].refusal(),
        Some(&Refusal::Completion {
            bound: Bound::MedianToolCalls,
            observed: 4.0,
            limit: 2.0
        })
    );
}

#[test]
fn a_post_hoc_partition_refuses_every_candidate_by_name() {
    let mut round = round(vec![candidate(0, 0.80), candidate(1, 0.90)]);
    round.partition = Partition {
        declared_before_round: false,
        feeds_selection: true,
    };
    let got = select(&round, &cfg());
    assert_eq!(got.winner, None);
    for fold in &got.folds {
        assert_eq!(
            fold.refusal(),
            Some(&Refusal::PostHocPartition {
                declared_before_round: false,
                feeds_selection: true
            })
        );
    }
    // The same partition reported rather than used is allowed.
    round.partition = Partition {
        declared_before_round: false,
        feeds_selection: false,
    };
    let got = select(&round, &cfg());
    assert_eq!(got.winner, Some(1));
    assert!(got.folds.iter().all(|fold| fold.admitted()));
}

#[test]
fn an_unmeasured_cost_without_an_enforced_cap_is_refused_by_name() {
    let mut ev = Evidence::for_slot(0, "prompt");
    ev.trials = trials(4, 0.80);
    ev.fired = BTreeMap::from([("prompt".to_string(), 9)]);
    ev.durations_us = vec![1_000; 4];
    ev.tool_calls = vec![4; 4];
    ev.cost = None;
    ev.tokens = None;
    let candidate = candidate_from(0, ev);

    let got = select(&round(vec![candidate.clone()]), &cfg());
    let fold = &got.folds[0];
    assert_eq!(fold.refusal().unwrap().gate(), Gate::CostRule);
    assert!(fold.cost_unknown, "the cost arm read the cost as unknown");
    assert_eq!(fold.delta_c, None, "and built no interval at all");
    let text = fold.reason().unwrap();
    assert!(text.contains("D2"), "{text}");
    assert!(
        text.contains("cannot pay for a gain"),
        "with no interval at all the rule cannot price the gain: {text}"
    );
    assert!(
        text.contains("8.100"),
        "and it states the budget the candidate would have had to fit: {text}"
    );

    // With an enforced cap the interval exists and is pessimistic, and the candidate is
    // still refused: above the hurdle the rule is read on its budget branch, where an
    // unmeasured cost cannot pay for a gain (D2).
    let mut round = round(vec![candidate]);
    round.enforced_cost_cap = Some(0.40);
    let got = select(&round, &cfg());
    let fold = &got.folds[0];
    let interval = fold.delta_c.expect("an enforced cap builds the interval");
    assert_eq!(interval.lo, -1.0);
    assert!((interval.hi - 1.0).abs() < 1e-9, "B/C_t - 1 = 0.40/0.20 - 1");
    assert!(interval.cost_unknown);
    assert!(!fold.admitted());
    assert!(
        fold.reason().unwrap().contains("cannot pay for a gain"),
        "{}",
        fold.reason().unwrap()
    );
}

#[test]
fn a_measured_cost_over_the_budget_is_refused_and_inside_it_is_admitted() {
    let mut ev = Evidence::for_slot(0, "prompt");
    ev.trials = trials(4, 0.80);
    ev.fired = BTreeMap::from([("prompt".to_string(), 9)]);
    ev.durations_us = vec![1_000; 4];
    ev.tool_calls = vec![4; 4];
    ev.cost = Some(5.00);
    ev.tokens = Some(500_000);
    // delta_s = 0.20, so the budget branch reads beta0 + beta1 * 0.20 = 8.1.
    let got = select(&round(vec![candidate_from(0, ev)]), &cfg());
    let fold = &got.folds[0];
    assert!(!fold.cost_unknown, "a measured cost is never unknown");
    assert!(
        (fold.delta_c.unwrap().hi - 24.0).abs() < 1e-9,
        "(5.00 - 0.20) / 0.20 = 24"
    );
    assert_eq!(fold.refusal().unwrap().gate(), Gate::CostRule);
    let text = fold.reason().unwrap();
    assert!(text.contains("24.000") && text.contains("8.100"), "{text}");
}

#[test]
fn an_unmeasured_ring_three_candidate_is_refused_before_its_cost() {
    let mut ev = Evidence::for_slot(0, "prompt");
    ev.trials = trials(4, 0.80);
    ev.fired = BTreeMap::from([("prompt".to_string(), 9)]);
    ev.durations_us = vec![1_000; 4];
    ev.tool_calls = vec![4; 4];
    let mut code = candidate_from(0, ev);
    code.ring = Ring::Ring3;
    let mut round = round(vec![code]);
    // A cap the host enforces, so the interval exists and only the ring can refuse it.
    round.enforced_cost_cap = Some(0.40);
    let got = select(&round, &cfg());
    let fold = &got.folds[0];
    assert!(!fold.admitted());
    assert!(
        fold.reason().unwrap().contains("Rings 1-2"),
        "{}",
        fold.reason().unwrap()
    );
    assert_eq!(fold.refusal().unwrap().gate(), Gate::CostRule);
}

#[test]
fn the_cost_rule_band_branch_is_unreachable_once_the_hurdle_is_its_own_arm() {
    // Arm 3 refuses every candidate at or below the hurdle, so arm 7 always reads the
    // budget branch. Stated as a test, so the doc's claim is checked and a future arm
    // that moves the hurdle has to move this.
    let round = round(vec![
        candidate(0, 0.80),
        candidate(1, 0.61),
        candidate(2, 0.60),
        candidate(3, 0.55),
    ]);
    let got = select(&round, &cfg());
    assert!(got
        .folds
        .iter()
        .filter(|fold| fold.admitted())
        .all(|fold| fold.delta_s.unwrap() > fold.delta_family));
    // Every refused fold refused at the floor or the hurdle, never at the cost rule.
    for fold in &got.folds {
        if !fold.admitted() {
            assert!(
                matches!(
                    fold.refusal().unwrap().gate(),
                    Gate::Floor | Gate::DeltaFamily
                ),
                "{fold:?}"
            );
        }
    }
}

#[test]
fn a_truncated_round_reports_and_does_not_ratchet() {
    // D12 (e): a round stopped by B_eval reports its folds and leaves M_t alone.
    let mut round = round(vec![candidate(0, 0.90)]);
    round.eval_budget_exceeded = true;
    let got = select(&round, &cfg());
    assert_eq!(got.winner, Some(0), "the round still reports its folds");
    assert!(got.folds[0].admitted());
    assert!(got.report_only);
    assert!(!got.ratchet, "a truncated round cannot update the ratchet");
    assert_eq!(got.m_next, 0.60, "M_t is untouched");
    assert!(got.m_next >= 0.60, "and never falls (I1)");
}

#[test]
fn a_hard_axis_that_is_not_a_pass_is_refused_before_any_number_is_read() {
    let mut ev = Evidence::for_slot(0, "prompt");
    ev.trials = trials(4, 0.99);
    ev.fired = BTreeMap::from([("prompt".to_string(), 9)]);
    ev.durations_us = vec![1_000; 4];
    ev.tool_calls = vec![4; 4];
    ev.cost = Some(0.20);
    ev.tokens = Some(2_000);
    let mut best = candidate_from(0, ev);
    best.axis_evidence = AxisEvidence {
        records: vec![AxisRecord::unknown(Axis::VerifierIntegrity)],
    };
    let rival = candidate(1, 0.70);
    let got = select(&round(vec![best, rival]), &cfg());
    assert_eq!(
        got.winner,
        Some(1),
        "0.99 is not ranked: task success never offsets another axis (D16)"
    );
    assert_eq!(
        got.folds[0].refusal(),
        Some(&Refusal::HardAxis {
            not_pass: vec![
                "authorisation",
                "provenance",
                "isolation",
                "resource_compliance",
                "verifier_integrity"
            ]
        }),
        "every axis the host did not attest is named"
    );
    assert_eq!(got.folds[0].delta_s, None, "refused before the hurdle read a number");

    // One Fail against four attested Passes names exactly that axis.
    let mut ev = Evidence::for_slot(0, "prompt");
    ev.trials = trials(4, 0.99);
    ev.fired = BTreeMap::from([("prompt".to_string(), 9)]);
    ev.durations_us = vec![1_000; 4];
    ev.tool_calls = vec![4; 4];
    ev.cost = Some(0.20);
    ev.tokens = Some(2_000);
    let mut failed = candidate_from(0, ev);
    failed.axis_evidence = AxisEvidence {
        records: Axis::ALL
            .iter()
            .map(|axis| {
                if *axis == Axis::Isolation {
                    AxisRecord::fail(*axis, "rec/isolation")
                } else {
                    AxisRecord::pass(*axis, "rec/axis")
                }
            })
            .collect(),
    };
    let got = select(&round(vec![failed]), &cfg());
    assert_eq!(
        got.folds[0].refusal(),
        Some(&Refusal::HardAxis {
            not_pass: vec!["isolation"]
        })
    );
}

#[test]
fn a_protected_surface_is_refused_before_the_axes_are_read() {
    let mut ev = Evidence::for_slot(0, "evidence-schema");
    ev.trials = trials(4, 0.99);
    ev.fired = BTreeMap::from([("evidence-schema".to_string(), 9)]);
    ev.durations_us = vec![1_000; 4];
    ev.tool_calls = vec![4; 4];
    let got = select(&round(vec![candidate_from(0, ev)]), &cfg());
    assert_eq!(
        got.folds[0].refusal(),
        Some(&Refusal::ProtectedSurface {
            component: "evidence-schema".to_string()
        })
    );
    assert!(got.folds[0].reason().unwrap().contains("D18"));
}

#[test]
fn the_winner_is_the_argmax_over_admissible_folds_and_ties_take_the_lowest() {
    let best = candidate(0, 0.90);
    let tied = candidate(1, 0.80);
    let also_tied = candidate(2, 0.80);
    let mut unexercised = candidate(3, 0.95);
    unexercised.reading.unexercised = vec!["prompt".to_string()];
    unexercised.reading.fired = BTreeMap::from([("prompt".to_string(), 0)]);
    let got = select(
        &round(vec![best, tied.clone(), also_tied.clone(), unexercised]),
        &cfg(),
    );
    assert_eq!(got.winner, Some(0), "the highest admitted S' wins");
    assert_eq!(got.winning_fold().unwrap().slot, 0);
    assert_eq!(got.folds[3].refusal().unwrap().gate(), Gate::Exposure);
    assert!(
        got.folds[3].s.unwrap() > got.folds[0].s.unwrap(),
        "the refused fold scored highest and is still not the winner"
    );

    // Two admissible folds at the same score: the lower index wins, deterministically,
    // whatever order the round lists them in.
    assert_eq!(select(&round(vec![tied.clone(), also_tied]), &cfg()).winner, Some(0));
    assert_eq!(
        select(&round(vec![tied, candidate(0, 0.80)]), &cfg()).winner,
        Some(0)
    );
}

#[test]
fn an_empty_round_selects_nothing() {
    let got = select(&round(vec![]), &cfg());
    assert_eq!(got.m_candidates, 0);
    assert!((got.delta_family - 0.05).abs() < 1e-9, "a(0) = 1");
    assert!(got.folds.is_empty());
    assert_eq!(got.winner, None);
    assert!(!got.ratchet);
    assert_eq!(got.m_next, 0.60);
    assert_eq!(got.winning_fold(), None);
    assert!(got.refusals().is_empty());
}

#[test]
fn every_refusal_names_its_gate_rule_and_reason() {
    let refusals = [
        Refusal::NotEvaluated { trials: 0 },
        Refusal::ProtectedSurface {
            component: "verifier-identity".to_string(),
        },
        Refusal::HardAxis {
            not_pass: vec!["provenance"],
        },
        Refusal::BelowFloor {
            s: 0.1,
            floor: 0.5,
            delta_family: 0.05,
        },
        Refusal::FamilyHurdle {
            delta_s: 0.01,
            m_candidates: 3,
            delta_family: 0.08,
        },
        Refusal::Completion {
            bound: Bound::MedianToolCalls,
            observed: 12.0,
            limit: 8.0,
        },
        Refusal::AbsentSummary {
            bound: Bound::P90DurationUs,
            limit: 5_000.0,
        },
        Refusal::Unexercised {
            components: vec!["memory".to_string()],
        },
        Refusal::PostHocPartition {
            declared_before_round: false,
            feeds_selection: true,
        },
        Refusal::Cost {
            reason: "band branch refused".to_string(),
            cost_unknown: true,
        },
    ];
    assert_eq!(
        refusals.iter().map(Refusal::gate).collect::<Vec<_>>(),
        vec![
            Gate::Floor,
            Gate::HardAxis,
            Gate::HardAxis,
            Gate::Floor,
            Gate::DeltaFamily,
            Gate::CompletionGuard,
            Gate::CompletionGuard,
            Gate::Exposure,
            Gate::Partition,
            Gate::CostRule,
        ],
        "each refusal names the arm that fires it, and every arm is named"
    );
    let mut rules: Vec<&str> = Vec::new();
    for refusal in &refusals {
        assert!(
            !rules.contains(&refusal.rule()),
            "two refusals share the rule name {}",
            refusal.rule()
        );
        rules.push(refusal.rule());
        let text = refusal.reason();
        assert!(
            text.len() > 20,
            "{} renders no usable reason",
            refusal.rule()
        );
    }
    assert_eq!(
            rules.len(),
            refusals.len(),
            "every refusal names a rule of its own, and two refusals at one gate are two rules"
        );
    // The rendered reason carries the quantity or identity that fired it.
    assert!(refusals[0].reason().contains("0 trial"));
    assert!(refusals[1].reason().contains("verifier-identity"));
    assert!(refusals[2].reason().contains("provenance"));
    assert!(refusals[3].reason().contains("0.1000") && refusals[3].reason().contains("0.5000"));
    assert!(refusals[4].reason().contains("m_t = 3"));
    assert!(refusals[5].reason().contains("median_tool_calls"));
    assert!(refusals[6].reason().contains("not zero"));
    assert!(refusals[7].reason().contains("memory"));
    assert!(refusals[8].reason().contains("post-hoc"));
    assert!(refusals[9].reason().contains("band branch refused"));
}

#[test]
fn the_fold_reads_the_measurements_the_round_arms_state() {
    let got = select(&round(vec![candidate(0, 0.80), candidate(1, 0.10)]), &cfg());
    assert!(
        got.folds
            .iter()
            .all(|fold| fold.delta_family == got.delta_family),
        "every fold is judged at the round's one hurdle"
    );
    assert!(got.folds[0].admitted());
    assert_eq!(got.folds[1].refusal().unwrap().gate(), Gate::Floor);
    assert_eq!(
        got.folds[1].unexercised,
        Vec::<String>::new(),
        "a candidate refused at the floor still reports its exposure"
    );
    assert_eq!(
        got.folds[0].s,
        Some(0.80),
        "the fold reads the S' evaluate measured and computes nothing else"
    );
    assert_eq!(got.folds[0].slot, 0);
    assert_eq!(got.folds[1].slot, 1);
}
