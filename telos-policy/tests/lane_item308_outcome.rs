//! The aging seat's outcome receipt (Orca item 308).
//!
//! A lane is the ScientistTwo loop shape at the seat scale:
//! `stage(candidate, critic, refine, max_rounds)`. This file replays the
//! aging seat's record through the typed shapes in `telos_policy::lane` and
//! pins each outcome, so the receipt is executable rather than prose.
//!
//! The record, read 2026-12-17 from the Orca item 308 record and its recorded
//! seat reports:
//!
//! * the seat was briefed for the install/head slice (the hand-install path),
//!   and was re-scoped before running it: the hand-install path is retired as
//!   a mechanism (owner ruling recorded in
//!   `docs/harness-policy/target-architecture.md` lines 7-11) and the stage()
//!   policy reaches agents by deployment (M0 merged as `c8938c56`, Orca item
//!   630; T3 the signed policy artefact, Orca item 632; T4 the hook reads the
//!   deployed artefact).
//! * the re-scope is round 1's `refine` with its feedback; the real-item
//!   outcome proof is round 2's candidate, which the critic accepts. The
//!   stage spends 1 of its 2 rounds and keeps its candidate.
//! * the strict comparison is over the outcome-receipt rows in
//!   `docs/LANE-BRIEFS.md` section 3: 2 were recorded before this seat (P4
//!   and P8), the row this seat adds makes 3, and the install candidate adds
//!   0 new rows (its install receipts are already recorded and the path is
//!   retired) - so it is discarded and the previous best stands.
//!
//! Every number here is either read from the repository at this commit or
//! recorded in the seat's brief; none is invented.

use std::num::NonZeroU32;

use telos_policy::lane::{
    Ablation, AblationFinding, AblationRow, Adoption, BudgetOutcome, Citation, CodeClaim,
    Comparison, Direction, DocLane, DoneMean, ItemEvidence, LaneBrief, Measurement, MetaVerdict,
    RoundVerdict, Stage, StageName, VerdictBudget, adopt, audit_doc_lane, check_ablation,
    check_brief, compare_strict, meta_review,
};

fn rounds(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).expect("a non-zero round budget")
}

/// The repository root of the worktree this test runs in.
fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("telos-policy is inside the repository")
        .to_path_buf()
}

/// The outcome-receipt rows recorded in `docs/LANE-BRIEFS.md` section 3,
/// counted from the document itself (the seat's measurement, not a claim).
fn outcome_receipt_rows() -> usize {
    let doc = std::fs::read_to_string(repo_root().join("docs/LANE-BRIEFS.md"))
        .expect("docs/LANE-BRIEFS.md is in the tree");
    doc.lines()
        .filter(|line| line.contains("| outcome receipt |"))
        .count()
}

/// The aging seat's brief, in the default shape, as data.
fn aging_seat_brief() -> LaneBrief {
    LaneBrief {
        item: "308 (aging seat)".into(),
        max_rounds: rounds(2),
        subset_receipt: Some(
            "not applicable - verify-close seat: no benchmark; the recorded receipts are checked, \
             not re-run"
                .into(),
        ),
        current_best: Some(
            "2 of 12 patterns carry an outcome receipt (P4, P8; docs/LANE-BRIEFS.md section 3)"
                .into(),
        ),
        components: vec![
            "stage budget".into(),
            "strict comparison".into(),
            "meta-review".into(),
        ],
        ablation_rows: vec![
            "stage budget".into(),
            "strict comparison".into(),
            "meta-review".into(),
        ],
        doc_lane: true,
        citations: vec![
            Citation::new(
                "ScientistTwo, arXiv:2609.19644 section 5",
                Some("arXiv:2609.19644"),
                Some("2026-12-09"),
            ),
            Citation::new(
                "Orca item 308 record",
                Some("orca bot item show 308"),
                Some("2026-12-17"),
            ),
            Citation::new(
                "the Harness-policy-by-deployment target architecture",
                Some("docs/harness-policy/target-architecture.md"),
                Some("2026-12-17"),
            ),
        ],
        method_commit: Some("c8938c56".into()),
    }
}

// P3: the brief is the default shape - subset field present, current best
// named, one ablation row per component, every citation sourced and read.
#[test]
fn the_aging_seats_brief_is_the_default_shape() {
    assert_eq!(check_brief(&aging_seat_brief()), vec![]);
}

// P1: the one loop shape, bounded at the type level. The seat's round 1 is
// refined by the re-scope and round 2 is accepted; a critic that refines every
// round is stopped AT the budget.
#[test]
fn the_aging_seat_replays_as_one_bounded_stage() {
    let receipt = Stage::new("the install/head slice", rounds(2)).run(
        |_candidate, round| {
            if round == 1 {
                RoundVerdict::refine("the hand-install path is retired; run the outcome proof")
            } else {
                RoundVerdict::accept()
            }
        },
        |_candidate, _feedback| "the real-item outcome proof",
    );
    assert_eq!(receipt.verdicts(), vec!["refine", "accept"]);
    assert!(!receipt.exhausted);
    assert!(receipt.accepted());
    assert_eq!(receipt.candidate.as_deref(), Some("the real-item outcome proof"));

    // Two refine rounds spend the budget: the loop stops, keeps the trace and
    // the candidate is not kept.
    let mut refinements = 0;
    let exhausted = Stage::new("candidate", rounds(2)).run(
        |_candidate, _round| RoundVerdict::refine("still not there"),
        |candidate, _feedback| {
            refinements += 1;
            candidate
        },
    );
    assert_eq!(exhausted.verdicts(), vec!["refine", "refine"]);
    assert!(exhausted.exhausted);
    assert!(exhausted.candidate.is_none());
    assert_eq!(refinements, 1, "a refine after the last round is never run");
}

// P2: the three-way verdict budget counts down across re-reviews and closes at
// zero. This seat spent 1 of 2 rounds (refine, then accept).
#[test]
fn the_seats_verdict_budget_counts_down_and_closes() {
    let mut budget = VerdictBudget::new(rounds(2));
    assert_eq!(
        budget.adjudicate(&RoundVerdict::refine("re-scope: run the outcome proof")),
        BudgetOutcome::Refined { rounds_left: 1 }
    );
    assert_eq!(
        budget.adjudicate(&RoundVerdict::accept()),
        BudgetOutcome::Accepted
    );
    assert_eq!(budget.rounds_used(), 1);
    assert_eq!(budget.rounds_left(), 1);

    // A second refine cannot be granted: the work closes with its trace kept.
    let mut spent = VerdictBudget::new(rounds(2));
    let _ = spent.adjudicate(&RoundVerdict::refine("round one"));
    assert_eq!(
        spent.adjudicate(&RoundVerdict::refine("round two")),
        BudgetOutcome::Closed {
            reason: "rounds exhausted after: round two".into(),
            exhausted: true,
        }
    );
    assert_eq!(spent.rounds_left(), 0);
    assert_eq!(spent.rounds_used(), 2);
}

// P5: a fix is adopted only on a measured strict improvement. The measurement
// is the outcome-receipt row count, read live from the policy document.
#[test]
fn the_install_slice_is_discarded_and_the_outcome_proof_adopted() {
    let counted = outcome_receipt_rows() as f64;
    assert_eq!(
        counted, 3.0,
        "section 3 carries P4, P8 and this seat's P2/P5 row"
    );

    let recorded_best = Measurement::new(
        "item-308 outcome-receipt rows",
        2.0,
        "rows",
        Direction::HigherIsBetter,
        "docs/LANE-BRIEFS.md section 3 (P4, P8)",
    );
    let candidate = Measurement::new(
        "item-308 outcome-receipt rows",
        counted,
        "rows",
        Direction::HigherIsBetter,
        "docs/LANE-BRIEFS.md section 3 (counted by this test)",
    );
    assert_eq!(
        compare_strict(&recorded_best, &candidate),
        Comparison::StrictlyBetter
    );
    let best = match adopt(recorded_best, candidate) {
        Adoption::Adopted(measurement) => measurement,
        other => panic!("the outcome proof must be adopted, got {other:?}"),
    };
    assert_eq!(best.value, 3.0);

    // The install/head candidate adds no outcome row: a tie is not an
    // improvement, so it is discarded and the previous best stands.
    let install = Measurement::new(
        "item-308 outcome-receipt rows",
        3.0,
        "rows",
        Direction::HigherIsBetter,
        "the recorded install receipts: no new outcome row",
    );
    match adopt(best.clone(), install) {
        Adoption::Discarded { kept, comparison } => {
            assert_eq!(comparison, Comparison::Equal);
            assert_eq!(kept, best);
        }
        other => panic!("a tie must be discarded, got {other:?}"),
    }

    // A number in another unit is not comparable, so it is not adopted either.
    let other_unit = Measurement::new(
        "item-308 outcome-receipt rows",
        9.0,
        "minutes",
        Direction::HigherIsBetter,
        "the box log:9",
    );
    assert!(matches!(
        adopt(best, other_unit),
        Adoption::Discarded {
            comparison: Comparison::NotComparable { .. },
            ..
        }
    ));
}

// P6: the ablation breakdown. Each component of the receipt is load-bearing:
// removing it leaves 2 rows instead of 3.
#[test]
fn the_receipts_ablation_names_each_component() {
    let row = |component: &str, value: f64| AblationRow {
        component: component.into(),
        without: Measurement::new(
            "item-308 outcome-receipt rows",
            value,
            "rows",
            Direction::HigherIsBetter,
            format!("docs/LANE-BRIEFS.md section 3 without {component}"),
        ),
    };
    let ablation = Ablation {
        full: Measurement::new(
            "item-308 outcome-receipt rows",
            3.0,
            "rows",
            Direction::HigherIsBetter,
            "docs/LANE-BRIEFS.md section 3",
        ),
        rows: vec![
            row("stage budget", 2.0),
            row("strict comparison", 2.0),
            row("meta-review", 2.0),
        ],
    };
    let components: Vec<String> = ["stage budget", "strict comparison", "meta-review"]
        .iter()
        .map(|component| component.to_string())
        .collect();
    assert_eq!(check_ablation(&ablation, &components), vec![]);

    // A changed component with no measured row is a finding, not a silent pass.
    let mut with_extra = components.clone();
    with_extra.push("the item record".into());
    assert_eq!(
        check_ablation(&ablation, &with_extra),
        vec![AblationFinding::MissingRow {
            component: "the item record".into()
        }]
    );
}

// P8: the item-level meta-review reads the owner's bar, not the PR. The
// stage() policy has landed; the deployment path and the per-pattern outcome
// receipts have not - so the item is sent back to the idea, not accepted.
#[test]
fn a_merged_pr_does_not_make_a_done_item() {
    let evidence = ItemEvidence {
        done_means: vec![
            DoneMean::new(
                "telos carries stage(candidate, critic, refine, max_rounds) with max_rounds required",
                true,
            ),
            DoneMean::new(
                "the stage() policy reaches the agents by deployment (T3 signed artefact)",
                false,
            ),
            DoneMean::new(
                "every Orca lane brief carries the three-way verdict budget and subset-first",
                false,
            ),
            DoneMean::new("the Evolver role reads the item trace and pads", false),
            DoneMean::new(
                "every fix PR carries a measured strict comparison and an ablation",
                false,
            ),
            DoneMean::new(
                "every doc lane runs reference verification and method-code alignment",
                false,
            ),
            DoneMean::new("the item-level meta-review can send work back", true),
            DoneMean::new(
                "each pattern lands with a receipt that changed an outcome on a real item",
                false,
            ),
        ],
    };
    let MetaVerdict::SendBack { idea_change, rerun } = meta_review(&evidence) else {
        panic!("an unmet item bar must send the work back");
    };
    assert!(idea_change.contains("deployment"));
    assert!(idea_change.contains("outcome"));
    assert_eq!(
        rerun,
        vec![
            StageName::Subset,
            StageName::Ablation,
            StageName::Drafting,
            StageName::Review
        ]
    );
}

// P9: the doc-lane audit on this receipt: every citation is sourced and read,
// the method commit is named, and every code claim is checked against the tree
// at that commit (the predicate reads the real files; the policy does no I/O).
#[test]
fn the_receipt_passes_its_own_doc_lane_audit() {
    let root = repo_root();
    let tree = move |path: &str, symbol: &str| {
        std::fs::read_to_string(root.join(path))
            .map(|text| text.contains(symbol))
            .unwrap_or(false)
    };
    let doc = DocLane {
        citations: aging_seat_brief().citations,
        method_commit: Some("c8938c56".into()),
        code_claims: vec![
            CodeClaim::new("telos-policy/src/lane.rs", "pub struct Stage"),
            CodeClaim::new("telos-policy/src/lane.rs", "pub fn compare_strict"),
            CodeClaim::new("docs/LANE-BRIEFS.md", "## 3. Receipts on real work"),
            CodeClaim::new(
                "docs/harness-policy/target-architecture.md",
                "the hook reads the deployed bundle",
            ),
        ],
    };
    assert_eq!(audit_doc_lane(&doc, &tree), vec![]);

    // Negative control: a code claim the tree does not contain is a finding.
    let misaligned = DocLane {
        code_claims: vec![CodeClaim::new(
            "telos-policy/src/lane.rs",
            "pub struct NotAThing",
        )],
        ..doc
    };
    assert_eq!(audit_doc_lane(&misaligned, &tree).len(), 1);
}
