//! D4: stratified acceptance (`docs/EVOLVER.md` D4).
//!
//! Split out of `super` to meet the per-file size cap. Every test below is the test it
//! carried in `super`, unchanged, and `use super::*` keeps its fixtures and helpers in
//! scope; only the module path changed, and nothing outside this module names one of
//! these tests.

use super::*;

/// The two-class fixture D4's gate names: class A gains, class B regresses, and the pooled
/// mean improves. Pooled accepts; stratified must refuse.
#[test]
fn ctrl_d4_pooled_gain_with_a_class_regression_is_refused() {
    let c = cfg();
    let counts = BTreeMap::new();
    let (a_before, a_after) = (0.60, 0.90);
    let (b_before, b_after) = (0.80, 0.60);
    let pooled_before = a_before + b_before;
    let pooled_after = a_after + b_after;
    assert!(
        pooled_after > pooled_before,
        "fixture: the pooled mean must improve, else the refusal is vacuous"
    );
    assert!(
        b_after < b_before - D,
        "fixture: class B must regress past its own floor"
    );

    let mut regressing = cand(pooled_after, Some(100.0), "prompt");
    regressing.strata = vec![
        ClassSlice::covered("workspace", a_after, a_before, D, 1),
        ClassSlice::covered("companion", b_after, b_before, D, 0),
    ];
    let (winner, decisions) = select_round(
        &[regressing],
        pooled_before,
        Some(100.0),
        pooled_before,
        D,
        &c,
        &counts,
        &|_| Vec::new(),
    );
    let decision = &decisions[0];
    assert!(
        !decision.admissible,
        "D4: a pooled gain MUST NOT carry a class regression: {}",
        decision.reason
    );
    assert_eq!(decision.verdict, Verdict::ClassFloor);
    assert_eq!(
        winner, None,
        "D4: a class-regressing candidate has no winner"
    );
    assert!(
        decision.reason.contains("companion"),
        "D4: the refusal MUST name the regressing class: {}",
        decision.reason
    );
    let by_class: BTreeMap<&str, ClassOutcome> = decision
        .class_reports
        .iter()
        .map(|r| (r.class.as_str(), r.outcome))
        .collect();
    assert_eq!(by_class["companion"], ClassOutcome::BelowFloor);
    assert_eq!(by_class["workspace"], ClassOutcome::AboveCeiling);
}

/// The same two classes, no regression: the candidate clears every floor and one class
/// reaches its ceiling, so it is admissible and wins.
#[test]
fn d4_two_class_fixture_admits_when_every_floor_is_cleared() {
    let c = cfg();
    let counts = BTreeMap::new();
    let (a_before, a_after) = (0.60, 0.90);
    let (b_before, b_after) = (0.80, 0.82);
    let mut good = cand(a_after + b_after, Some(100.0), "prompt");
    good.strata = vec![
        ClassSlice::covered("workspace", a_after, a_before, D, 1),
        ClassSlice::covered("companion", b_after, b_before, D, 0),
    ];
    let (winner, decisions) = select_round(
        &[good],
        a_before + b_before,
        Some(100.0),
        a_before + b_before,
        D,
        &c,
        &counts,
        &|_| Vec::new(),
    );
    assert!(
        decisions[0].admissible,
        "D4: clearing every floor with one class at its ceiling is admissible: {}",
        decisions[0].reason
    );
    assert_eq!(winner, Some(0));
    assert!(decisions[0].not_loop_covered().is_empty());
}

/// A class with no corpus is reported `not_loop_covered` and blocks nothing, while still
/// leaving the one-class ceiling leg to a class that does have a corpus.
#[test]
fn d4_class_without_a_corpus_is_reported_and_does_not_block() {
    let c = cfg();
    let counts = BTreeMap::new();
    let mut cold = cand(0.86, Some(100.0), "prompt");
    cold.strata = vec![
        ClassSlice::covered("workspace", 0.90, 0.60, D, 0),
        ClassSlice::no_corpus("operator", 1),
    ];
    let (winner, decisions) =
        select_round(&[cold], 0.80, Some(100.0), 0.80, D, &c, &counts, &|_| {
            Vec::new()
        });
    assert!(
        decisions[0].admissible,
        "D4: a class without a corpus MUST NOT block selection: {}",
        decisions[0].reason
    );
    assert_eq!(winner, Some(0));
    assert_eq!(
        decisions[0].not_loop_covered(),
        vec!["operator".to_string()]
    );
}

/// The falsifier D4 names: no accepted candidate may leave a covered class below its floor.
/// A pooled score above the pooled floor does not buy that.
#[test]
fn ctrl_d4_a_covered_class_below_its_floor_is_never_accepted() {
    let c = cfg();
    let counts = BTreeMap::new();
    // Pooled floor is cleared: s_star - delta = 1.40 - 0.017, and s = 1.50. Only the
    // per-class floor can refuse this candidate.
    let mut pooled = cand(1.50, Some(100.0), "prompt");
    pooled.strata = vec![
        ClassSlice::covered("workspace", 0.95, 0.60, D, 1),
        ClassSlice::covered("companion", 0.55, 0.80, D, 0),
    ];
    let (winner, decisions) =
        select_round(&[pooled], 1.40, Some(100.0), 1.40, D, &c, &counts, &|_| {
            Vec::new()
        });
    assert_eq!(winner, None);
    assert_eq!(decisions[0].verdict, Verdict::ClassFloor);
    assert!(!decisions[0].admissible);
}

/// A scalar weight breaks a tie; it cannot rescue a class regression. The weighted
/// candidate is refused before the weight is read.
#[test]
fn ctrl_d4_a_scalar_weight_cannot_mask_a_class_regression() {
    let c = cfg();
    let counts = BTreeMap::new();
    let mut heavy = cand(1.50, Some(100.0), "prompt");
    heavy.class_weight = 1e9;
    heavy.strata = vec![
        ClassSlice::covered("workspace", 0.95, 0.60, D, 1),
        ClassSlice::covered("companion", 0.55, 0.80, D, 0),
    ];
    let mut clean = cand(1.67, Some(100.0), "prompt");
    clean.class_weight = 0.0;
    clean.strata = vec![
        ClassSlice::covered("workspace", 0.82, 0.60, D, 1),
        ClassSlice::covered("companion", 0.85, 0.80, D, 0),
    ];
    let (winner, decisions) = select_round(
        &[heavy, clean],
        1.40,
        Some(100.0),
        1.40,
        D,
        &c,
        &counts,
        &|_| Vec::new(),
    );
    assert!(
        !decisions[0].admissible,
        "D4: weight MUST NOT mask a class regression: {}",
        decisions[0].reason
    );
    assert_eq!(
        winner,
        Some(1),
        "D4: the surviving candidate wins whatever the refused one weighs"
    );
}

/// Ranking: the declared class priority decides first (safety-relevant `companion` here),
/// the pooled mean only ranks candidates that tie on the class vector, and the scalar
/// weight only breaks what both leave equal.
#[test]
fn d4_ranks_by_class_priority_then_pooled_mean_then_weight() {
    let c = cfg();
    let counts = BTreeMap::new();
    let slices = |a: f64, b: f64| {
        vec![
            ClassSlice::covered("workspace", a, 0.60, D, 1),
            ClassSlice::covered("companion", b, 0.60, D, 0),
        ]
    };
    // Same class vector (0.30, 0.30): the pooled mean cannot separate them either, so the
    // scalar weight decides. The pooled `s` is the sum of the two class scores, so the
    // pooled numeric judge admits every candidate before D4 runs.
    let pooled = |a: f64, b: f64| a + b;
    let mut by_weight = cand(pooled(0.90, 0.90), Some(100.0), "prompt");
    by_weight.class_weight = 5.0;
    by_weight.strata = slices(0.90, 0.90);
    let mut by_pooled = cand(pooled(0.90, 0.90), Some(100.0), "prompt");
    by_pooled.class_weight = 0.0;
    by_pooled.strata = slices(0.90, 0.90);
    // A better highest-priority class wins even on a worse pooled mean.
    let mut safety_first = cand(pooled(0.70, 0.95), Some(100.0), "prompt");
    safety_first.class_weight = 0.0;
    safety_first.strata = slices(0.70, 0.95);
    let mut volume_first = cand(pooled(0.99, 0.91), Some(100.0), "prompt");
    volume_first.class_weight = 0.0;
    volume_first.strata = slices(0.99, 0.91);

    let round = vec![
        by_weight.clone(),
        by_pooled.clone(),
        safety_first.clone(),
        volume_first.clone(),
    ];
    let (winner, decisions) =
        select_round(&round, 1.20, Some(100.0), 1.20, D, &c, &counts, &|_| {
            Vec::new()
        });
    assert!(
        decisions.iter().all(|d| d.admissible),
        "fixture: every candidate here clears both class floors and a ceiling: {:?}",
        decisions.iter().map(|d| &d.reason).collect::<Vec<_>>()
    );
    let key = |cand: &Candidate| {
        let mut decision = judge_bounded(
            cand,
            1.20,
            Some(100.0),
            1.20,
            D,
            &c,
            &counts,
            &[],
            None,
            None,
        );
        d4_gate(&mut decision, &[]);
        d4_rank_key(&decision)
    };
    // The key is ordered by declared priority, so `companion` (priority 0) is component 0.
    assert!(cmp_d4_key(&key(&safety_first), &key(&volume_first)).is_gt());
    assert!(cmp_d4_key(&key(&by_weight), &key(&by_pooled)).is_gt());
    assert_eq!(
        winner,
        Some(2),
        "D4: the priority-0 class decides: safety_first leads companion 0.95 to 0.91, so it \
         wins over the candidate with the better pooled mean"
    );
}

/// A shared edit MUST clear every class floor, including the classes the round is scoring
/// that this candidate does not report.
#[test]
fn ctrl_d4_a_shared_edit_must_carry_every_round_class() {
    let c = cfg();
    let counts = BTreeMap::new();
    let mut shared = cand(0.95, Some(100.0), "prompt");
    shared.shared_edit = true;
    shared.strata = vec![ClassSlice::covered("workspace", 0.90, 0.60, D, 0)];
    let mut partial = cand(0.90, Some(100.0), "prompt");
    partial.strata = vec![
        ClassSlice::covered("workspace", 0.90, 0.60, D, 0),
        ClassSlice::covered("companion", 0.85, 0.60, D, 1),
    ];
    let (winner, decisions) = select_round(
        &[shared.clone(), partial],
        0.60,
        Some(100.0),
        0.60,
        D,
        &c,
        &counts,
        &|_| Vec::new(),
    );
    assert!(
        !decisions[0].admissible,
        "D4: a shared edit scored on a subset of the round's classes MUST be refused: {}",
        decisions[0].reason
    );
    assert!(decisions[0].reason.contains("shared edit"));
    assert!(
        decisions[1].admissible,
        "D4: the candidate carrying every round class clears the floors: {}",
        decisions[1].reason
    );
    assert_eq!(winner, Some(1));

    // The same shared edit with both slices clears every floor and is admitted.
    let mut whole = shared.clone();
    whole
        .strata
        .push(ClassSlice::covered("companion", 0.85, 0.60, D, 1));
    let (winner, decisions) =
        select_round(&[whole], 0.60, Some(100.0), 0.60, D, &c, &counts, &|_| {
            Vec::new()
        });
    assert!(
        decisions[0].admissible,
        "D4: a shared edit clearing every class floor is admissible: {}",
        decisions[0].reason
    );
    assert_eq!(winner, Some(0));
}

/// A covered class with no finite measurement is a refusal, not a pass: unknown MUST NOT
/// help. A candidate with no slice at all has no class evidence, so the pooled mean alone
/// is refused.
#[test]
fn ctrl_d4_unmeasured_class_evidence_is_refused_not_assumed() {
    let c = cfg();
    let counts = BTreeMap::new();
    let mut missing = cand(0.90, Some(100.0), "prompt");
    missing.strata = vec![ClassSlice {
        class: "workspace".into(),
        corpus: CorpusState::Covered,
        s_prime: None,
        m: Some(0.60),
        delta: Some(D),
        priority: 0,
    }];
    let (_, decisions) = select_round(&[missing], 0.60, Some(100.0), 0.60, D, &c, &counts, &|_| {
        Vec::new()
    });
    assert!(
        !decisions[0].admissible,
        "D4: a covered class with no measurement MUST refuse: {}",
        decisions[0].reason
    );
    assert_eq!(decisions[0].verdict, Verdict::ClassFloor);

    // No slice at all: the pooled mean is not evidence for any class.
    let bare = cand(0.90, Some(100.0), "prompt");
    let (winner, decisions) =
        select_round(&[bare], 0.60, Some(100.0), 0.60, D, &c, &counts, &|_| {
            Vec::new()
        });
    assert_eq!(winner, None);
    assert!(
        decisions[0].reason.contains("not_loop_covered"),
        "D4: the refusal MUST report the uncovered classes: {}",
        decisions[0].reason
    );
}

/// The ceiling leg: clearing every floor without any class reaching `M_u + δ_u` is not an
/// improvement in any class, so it is refused.
#[test]
fn d4_requires_one_class_at_or_above_its_ceiling() {
    let c = cfg();
    let counts = BTreeMap::new();
    let mut flat = cand(0.81, Some(100.0), "prompt");
    flat.strata = vec![ClassSlice::covered("workspace", 0.805, 0.80, D, 0)];
    let (winner, decisions) =
        select_round(&[flat], 0.80, Some(100.0), 0.80, D, &c, &counts, &|_| {
            Vec::new()
        });
    assert!(
        !decisions[0].admissible,
        "D4: no class at its ceiling is not a gain in any class: {}",
        decisions[0].reason
    );
    assert_eq!(decisions[0].verdict, Verdict::ClassFloor);
    assert_eq!(winner, None);
}
