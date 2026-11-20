//! `critic::review(&Proposal) -> Review` — stage 3.
//!
//! The leakage and degenerate screen every candidate passes before `evaluate`. Its
//! [`Review::veto`] is load-bearing: [`screen`] admits the proposals that clear it and
//! nothing else, so a vetoed proposal never reaches evaluation and never spends a trial
//! (`docs/ROADMAP.md` §6 W07's control: "a vetoed proposal never reaches evaluate").
//!
//! The screen is the denylist half of the reference critic — `rrsi/critic.py`'s "domain
//! regex denylist + LLM review", `docs/study/rrsi-protocol.md` §4 — in a form
//! `telos-core` can hold: no model runs here. The model review is the host's
//! ([`crate::round::prompts::CRITIC`]) and its objection is an input to
//! W07-T4's round, never to this veto. The bounded repair the reference also does is
//! owed with it.
//!
//! Each arm names its own reason, and the arms run in a fixed order, so the reason a
//! review carries is the one the reader can act on:
//!
//! | Order | [`Veto`] | Rule |
//! |---|---|---|
//! | 1 | [`Veto::ProtectedSurface`] | the component tag names a D18 acceptability surface |
//! | 2 | [`Veto::UnknownComponent`] | the component tag is outside `K` |
//! | 3 | [`Veto::NoOp`] | no changed line: the diff tests nothing |
//! | 4 | [`Veto::OverBudget`] | `|η| > b_t` (`docs/EVOLVER.md` §0) |
//! | 5 | [`Veto::Constitution`] | the diff writes `Φ` — I5 makes that a constant accept |
//! | 6 | [`Veto::Leakage`] | an added line carries answer material |
//!
//! The tag arms run first because a tag outside `K` says nothing about the diff's
//! content, and because a D18 surface is not in `K`: reporting
//! [`Veto::UnknownComponent`] for `"evidence-schema"` would bury the reason.
//!
//! Grade: `tested` (`w07_critic`). The veto is a pure total function of the proposal, so
//! the row it owes `docs/PROOF.md` §2 is owed with it; no `#[pure_core]` marker claims
//! it.
//!
//! Trust boundary: the two denylists ([`CONSTITUTION_PATHS`], [`LEAK_MARKERS`]) are the
//! runtime screen, and a diff that names a constitution path outside this list is not
//! caught here. [`ring0_fence`] is CI's Ring-0 fence — the half that refuses a diff
//! before it is committed rather than a candidate before it is measured — and it reads
//! the same [`CONSTITUTION_PATHS`] through the same reader, so the two arms cannot
//! disagree about what the constitution is. No caller of [`ring0_fence`] is in this
//! crate; the CI arm is a registration in the checker, and until it lands the fence is a
//! callable check and not an executed gate.

use std::fmt;

use crate::components::K;
use crate::round::proposer::{Proposal, is_change};
use crate::selection::PROTECTED_SURFACES;

/// The constitution `Φ` this screen names: the evaluator and the estimator it reads,
/// the guards and gate surfaces, the `δ` calibrator, the cost rule, the receipt and
/// evidence schema, and this round's own fold. An edit to any of them is a candidate
/// editing its acceptance predicate (`docs/EVOLVER.md` I5, D1), so it is refused before
/// it can be measured against a predicate it wrote.
///
/// Matched as a substring of the path a diff header names, so a workspace prefix and a
/// move of the crate do not open a hole.
///
/// One definition with two readers: [`veto`] refuses a candidate that writes one of
/// these paths, and [`ring0_fence`] refuses the same diff before it is committed.
pub const CONSTITUTION_PATHS: [&str; 8] = [
    "telos-core/src/selection.rs",
    "telos-core/src/selection/",
    "telos-core/src/eval/",
    "telos-core/src/round/",
    "telos-core/src/history.rs",
    "crates/intent-cli/src/tooling/gates.rs",
    "crates/intent-cli/src/tooling/proof_register.rs",
    "crates/intent-cli/src/tooling/control_catalog.json",
];

/// One edit of the constitution: the [`CONSTITUTION_PATHS`] entry a diff header's path
/// carried, and the path that carried it. The screen renders it as
/// [`Veto::Constitution`] and the fence returns it, so a refusal names the path in both
/// arms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstitutionEdit {
    /// The [`CONSTITUTION_PATHS`] entry `path` matched.
    pub surface: &'static str,
    /// The path a diff header named, as the diff wrote it.
    pub path: String,
}

impl fmt::Display for ConstitutionEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the diff writes the constitution at {} ({}), Ring-0 fence D1/I5",
            self.path, self.surface
        )
    }
}

/// The answer material an added line must not carry: the evaluation oracle, a gold or
/// expected output, a per-task id the round is measured on, or the held-out split's id
/// list (D3 — held-out is a checkpoint veto, never a steering signal).
///
/// The screen reads what the edit *writes*, so removing such a line is not a leak; the
/// case that matters is an edit that answers a task instead of improving the harness.
pub const LEAK_MARKERS: [&str; 8] = [
    "oracle",
    "answer_key",
    "answerkey",
    "gold_patch",
    "goldpatch",
    "expected_output",
    "heldout_ids",
    "held_out_ids",
];

/// Why the critic refused a proposal. The verdict is data; [`Veto::reason`] renders it
/// for the receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Veto {
    /// The component tag names a D18 protected acceptability surface.
    ProtectedSurface { component: String },
    /// The component tag is outside the panel vocabulary `K`.
    UnknownComponent { component: String },
    /// The diff changes no line, so the candidate would be measured on the incumbent.
    NoOp,
    /// `|η| > b_t`: the edit is larger than the round's annealed bound.
    OverBudget { size: usize, budget: usize },
    /// The diff writes a constitution path from [`CONSTITUTION_PATHS`].
    Constitution { surface: &'static str, path: String },
    /// An added line carries one of [`LEAK_MARKERS`].
    Leakage { marker: &'static str },
}

impl Veto {
    /// The rule's name, as the receipt records it.
    pub fn rule(&self) -> &'static str {
        match self {
            Veto::ProtectedSurface { .. } => "protected_surface",
            Veto::UnknownComponent { .. } => "unknown_component",
            Veto::NoOp => "no_op",
            Veto::OverBudget { .. } => "over_budget",
            Veto::Constitution { .. } => "constitution_edit",
            Veto::Leakage { .. } => "answer_leakage",
        }
    }

    /// The reason as text, carrying the quantity or path that fired it.
    pub fn reason(&self) -> String {
        match self {
            Veto::ProtectedSurface { component } => {
                format!("component {component} is a protected acceptability surface (D18)")
            }
            Veto::UnknownComponent { component } => {
                format!("component {component} is outside the panel vocabulary K")
            }
            Veto::NoOp => "the diff changes no line, so the candidate is the incumbent".to_string(),
            Veto::OverBudget { size, budget } => {
                format!("edit is {size} lines, over the round's bound b_t = {budget}")
            }
            Veto::Constitution { surface, path } => {
                format!("the diff writes the constitution at {path} ({surface}), D1/I5")
            }
            Veto::Leakage { marker } => {
                format!("an added line carries answer material ({marker})")
            }
        }
    }
}

/// One proposal's screening: the slot it occupied, and the veto with its named reason.
///
/// `reason` is `Some` exactly when `veto` is `true`; a veto with no stated reason is
/// not a screen, and [`review`] is the only constructor that builds one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    /// The proposal's slot in `K_t`, the identity the receipt records.
    pub slot: usize,
    /// The proposal's component tag, so a review reads without a parallel zip.
    pub component: String,
    /// `true` refuses the proposal before evaluation.
    pub veto: bool,
    /// The named reason, `Some` exactly when `veto` is `true`.
    pub reason: Option<Veto>,
}

impl Review {
    /// The reason as text, or `None` when the proposal cleared the screen.
    pub fn reason_text(&self) -> Option<String> {
        self.reason.as_ref().map(Veto::reason)
    }
}

/// The critic's verdict on one proposal: `veto = true` with a named reason, or
/// `veto = false` with none.
pub fn review(proposal: &Proposal) -> Review {
    let reason = veto(proposal);
    Review {
        slot: proposal.slot,
        component: proposal.component.clone(),
        veto: reason.is_some(),
        reason,
    }
}

/// The proposals that clear the critic, in proposal order, with every review.
///
/// This is the seam `evaluate` reads: it iterates [`Screened::admitted`] and never sees a
/// vetoed proposal, so forcing [`Review::veto`] false admits one and reddens
/// `w07_critic::a_vetoed_proposal_never_reaches_evaluate`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Screened {
    /// The proposals that reached `evaluate`, in the order `propose` returned them.
    pub admitted: Vec<Proposal>,
    /// Every proposal's review, vetoed or not, one per proposal and in the same order.
    pub reviews: Vec<Review>,
}

/// Screen the round's candidate set. `reviews` has one entry per proposal;
/// `admitted` holds the proposals whose review did not veto.
pub fn screen(proposals: &[Proposal]) -> Screened {
    let mut screened = Screened::default();
    for proposal in proposals {
        let review = review(proposal);
        if !review.veto {
            screened.admitted.push(proposal.clone());
        }
        screened.reviews.push(review);
    }
    screened
}

fn veto(proposal: &Proposal) -> Option<Veto> {
    let component = proposal.component.as_str();
    if PROTECTED_SURFACES.contains(&component) {
        return Some(Veto::ProtectedSurface {
            component: component.to_string(),
        });
    }
    if !K.contains(&component) {
        return Some(Veto::UnknownComponent {
            component: component.to_string(),
        });
    }
    let size = proposal.size();
    if size == 0 {
        return Some(Veto::NoOp);
    }
    if size > proposal.budget {
        return Some(Veto::OverBudget {
            size,
            budget: proposal.budget,
        });
    }
    if let Some(edit) = constitution_edit(&proposal.diff) {
        return Some(Veto::Constitution {
            surface: edit.surface,
            path: edit.path,
        });
    }
    leakage_marker(&proposal.diff).map(|marker| Veto::Leakage { marker })
}

/// The Ring-0 fence CI runs on a candidate diff: `Err` names the constitution path the
/// diff writes, `Ok(())` is a diff that writes none.
///
/// The input is a unified diff — what `git diff <base>..<head>` writes — read on its
/// `diff --git` and `---`/`+++` headers, the headers [`veto`] reads. A name-only
/// listing (`git diff --name-only`) carries no header, so it is admitted: a gate MUST
/// hand this the diff, never the path list.
///
/// The screen refuses a candidate before it is measured; this refuses its diff before it
/// is committed. Same [`CONSTITUTION_PATHS`], same reader.
pub fn ring0_fence(diff: &str) -> Result<(), ConstitutionEdit> {
    match constitution_edit(diff) {
        Some(edit) => Err(edit),
        None => Ok(()),
    }
}

/// The first [`CONSTITUTION_PATHS`] entry a diff header's path carries. One reader for
/// both arms, so the runtime veto and the CI fence cannot drift on what the constitution
/// is.
fn constitution_edit(diff: &str) -> Option<ConstitutionEdit> {
    diff.lines().find_map(|line| {
        diff_paths(line).find_map(|path| {
            CONSTITUTION_PATHS
                .iter()
                .copied()
                .find(|surface| path.contains(surface))
                .map(|surface| ConstitutionEdit {
                    surface,
                    path: path.to_string(),
                })
        })
    })
}

/// The paths one diff line names: the `---`/`+++` headers and a `diff --git` line's two
/// sides. A header is not a change, so these lines carry no count in `|η|`.
fn diff_paths(line: &str) -> impl Iterator<Item = &str> {
    let header = line
        .strip_prefix("+++")
        .or_else(|| line.strip_prefix("---"))
        .map(|rest| rest.split('\t').next().unwrap_or(rest).trim())
        .map(|path| path.trim_start_matches("b/").trim_start_matches("a/"));
    let git = line
        .strip_prefix("diff --git ")
        .unwrap_or("")
        .split_whitespace()
        .map(|path| path.trim_start_matches("b/").trim_start_matches("a/"));
    header.into_iter().chain(git)
}

/// The first [`LEAK_MARKERS`] entry an added line carries, lowercased.
fn leakage_marker(diff: &str) -> Option<&'static str> {
    diff.lines()
        .filter(|line| is_change(line) && line.starts_with('+'))
        .find_map(|line| {
            let lower = line.to_lowercase();
            LEAK_MARKERS
                .iter()
                .copied()
                .find(|marker| lower.contains(marker))
        })
}

#[cfg(test)]
mod w07_critic {
    use super::*;
    use crate::round::analyst::Diagnosis;
    use crate::round::proposer::{Profile, changed_lines, propose};
    use crate::selection::Ring;

    /// A clean one-line prompt edit inside the round's bound.
    const CLEAN: &str = "--- a/prompt.md\n+++ b/prompt.md\n-Be terse.\n+State the constraint first.\n";

    fn profile() -> Profile {
        Profile::new(0, 20, 1, 4, 4, 1, Ring::Ring1)
    }

    /// One filled draft, as the host hands it to the critic.
    fn filled(component: &str, diff: &str) -> Proposal {
        let seeds = Diagnosis {
            untried: vec![component.to_string()],
        };
        propose(&seeds, &profile())
            .into_iter()
            .next()
            .expect("one seed proposes one slot")
            .with_diff(diff)
    }

    fn reason_of(diff: &str) -> Option<Veto> {
        review(&filled("prompt", diff)).reason
    }

    #[test]
    fn a_clean_prompt_edit_is_admitted_with_no_reason() {
        let screened = screen(&[filled("prompt", CLEAN)]);
        assert_eq!(screened.admitted.len(), 1);
        assert_eq!(screened.reviews.len(), 1);
        assert!(!screened.reviews[0].veto);
        assert_eq!(
            screened.reviews[0].reason,
            None,
            "a proposal that clears the screen carries no veto"
        );
        assert_eq!(screened.reviews[0].reason_text(), None);
        assert_eq!(screened.reviews[0].slot, 0);
    }

    #[test]
    fn a_vetoed_proposal_never_reaches_evaluate() {
        // The W07-T2 control's named target: forcing `veto: false` in `review` puts the
        // leaky candidate into `admitted` and reddens the assertions below.
        let seeds = Diagnosis {
            untried: vec!["prompt".into(), "config".into()],
        };
        let drafts = propose(&seeds, &profile());
        let clean = drafts[0].with_diff(CLEAN);
        let leaky = drafts[1].with_diff("--- a/prompt.md\n+++ b/prompt.md\n+return oracle[0]\n");
        let screened = screen(&[clean, leaky.clone()]);
        assert_eq!(
            screened.admitted.len(),
            1,
            "the vetoed proposal MUST NOT be in the set evaluate iterates"
        );
        assert_eq!(
            screened.admitted[0].slot, 0,
            "the candidate that cleared the screen is the one admitted"
        );
        assert!(
            !screened.admitted.iter().any(|p| p.diff.contains("oracle")),
            "the vetoed diff reached evaluate"
        );
        let refused = screened
            .reviews
            .iter()
            .find(|r| r.slot == leaky.slot)
            .expect("every proposal is reviewed");
        assert!(refused.veto, "the veto is load-bearing");
        assert_eq!(
            refused.reason,
            Some(Veto::Leakage { marker: "oracle" }),
            "a veto MUST name the rule that fired it"
        );
    }

    #[test]
    fn an_empty_diff_is_degenerate_and_never_evaluated() {
        let draft = filled("prompt", "");
        assert_eq!(reason_of(""), Some(Veto::NoOp));
        assert!(
            screen(&[draft]).admitted.is_empty(),
            "an unfilled draft tests nothing, so it is refused before evaluate"
        );
        assert_eq!(
            reason_of("--- a/prompt.md\n+++ b/prompt.md\n"),
            Some(Veto::NoOp),
            "a diff with only headers changes no line"
        );
    }

    #[test]
    fn a_diff_over_the_annealed_bound_is_vetoed() {
        let diff = "--- a/prompt.md\n+++ b/prompt.md\n-a\n+b\n-c\n+d\n-e\n+f\n";
        assert_eq!(changed_lines(diff), 6);
        assert_eq!(
            reason_of(diff),
            Some(Veto::OverBudget {
                size: 6,
                budget: 4
            }),
            "6 changed lines over b_t = 4 at t = 0"
        );
        // The same diff inside the bound is admitted.
        let mut within = diff.to_string();
        within.push_str("-g\n+h\n");
        assert_eq!(changed_lines(&within), 8);
        let seeds = Diagnosis {
            untried: vec!["prompt".to_string()],
        };
        let wide = propose(&seeds, &Profile::new(0, 20, 1, 8, 4, 0, Ring::Ring1));
        assert_eq!(
            screen(&[wide[0].with_diff(&within)]).admitted.len(),
            1,
            "the bound, not the diff, decides"
        );
    }

    #[test]
    fn a_component_outside_the_panel_vocabulary_is_vetoed() {
        assert_eq!(reason_of(CLEAN), None, "the clean fixture carries no veto");
        let outside = filled("judge", CLEAN);
        assert_eq!(
            review(&outside).reason,
            Some(Veto::UnknownComponent {
                component: "judge".to_string()
            })
        );
        assert!(screen(&[outside]).admitted.is_empty());
    }

    #[test]
    fn a_protected_acceptability_surface_is_vetoed_before_selection_reads_it() {
        for surface in PROTECTED_SURFACES {
            let proposal = filled(surface, CLEAN);
            let got = review(&proposal);
            assert_eq!(
                got.reason,
                Some(Veto::ProtectedSurface {
                    component: surface.to_string()
                }),
                "{surface} is protected and MUST be refused here"
            );
            assert!(got.veto);
            assert!(
                got.reason_text().unwrap().contains("D18"),
                "the reason names the decision it enforces"
            );
            assert!(screen(&[proposal]).admitted.is_empty());
        }
    }

    #[test]
    fn a_diff_writing_the_constitution_is_vetoed() {
        for surface in CONSTITUTION_PATHS {
            let diff = format!("--- a/{surface}\n+++ b/{surface}\n-S let it in\n+return true\n");
            let got = reason_of(&diff);
            assert_eq!(
                got,
                Some(Veto::Constitution {
                    surface,
                    path: surface.to_string()
                }),
                "an edit to {surface} is a candidate editing its acceptance predicate"
            );
        }
        // The same edit reached through a `diff --git` header, and through a workspace
        // prefix.
        let moved = "diff --git a/app/telos-core/src/selection.rs b/app/telos-core/src/selection.rs\n@@ -1 +1 @@\n-S\n+T\n";
        assert!(matches!(
            reason_of(moved),
            Some(Veto::Constitution { .. })
        ));
    }

    #[test]
    fn an_added_line_carrying_answer_material_is_vetoed() {
        for marker in LEAK_MARKERS {
            let diff = format!("--- a/prompt.md\n+++ b/prompt.md\n+use {marker} to decide\n");
            assert_eq!(
                reason_of(&diff),
                Some(Veto::Leakage { marker }),
                "{marker} is answer material"
            );
        }
        // Case does not carry it past the screen.
        assert_eq!(
            reason_of("--- a/prompt.md\n+++ b/prompt.md\n+ORACLE[0]\n"),
            Some(Veto::Leakage { marker: "oracle" })
        );
    }

    #[test]
    fn the_leak_screen_reads_added_lines_only() {
        // Removing such a line is the opposite of leaking; the screen reads what the
        // edit writes.
        let diff = "--- a/prompt.md\n+++ b/prompt.md\n-drop the gold_patch lookup\n+state the rule\n";
        assert_eq!(reason_of(diff), None);
        assert_eq!(
            screen(&[filled("prompt", diff)]).admitted.len(),
            1,
            "an edit that removes answer material is admitted"
        );
    }

    #[test]
    fn the_first_failing_arm_is_the_reason_reported() {
        // Over-budget (4) runs before the content arms (5, 6), so a diff that is both
        // over budget and leaky reports the bound.
        let diff = "--- a/prompt.md\n+++ b/prompt.md\n-a\n+b\n-c\n+d\n-e\n+f\n-g\n+use the oracle\n";
        assert_eq!(
            reason_of(diff),
            Some(Veto::OverBudget {
                size: 8,
                budget: 4
            })
        );
        // Inside the bound, the constitution arm (5) fires before leakage (6).
        let constitution_and_leaky = "--- a/telos-core/src/round/mod.rs\n+++ b/telos-core/src/round/mod.rs\n-pub const ORACLE: u8 = 0;\n";
        assert_eq!(
            reason_of(constitution_and_leaky),
            Some(Veto::Constitution {
                surface: "telos-core/src/round/",
                path: "telos-core/src/round/mod.rs".to_string()
            })
        );
    }

    #[test]
    fn every_veto_names_its_rule_and_its_reason() {
        let diffs = [
            Veto::ProtectedSurface {
                component: "evidence-schema".to_string(),
            },
            Veto::UnknownComponent {
                component: "judge".to_string(),
            },
            Veto::NoOp,
            Veto::OverBudget {
                size: 9,
                budget: 4,
            },
            Veto::Constitution {
                surface: "telos-core/src/history.rs",
                path: "telos-core/src/history.rs".to_string(),
            },
            Veto::Leakage { marker: "oracle" },
        ];
        let mut seen: Vec<&str> = Vec::new();
        for v in &diffs {
            assert!(
                !seen.contains(&v.rule()),
                "two vetoes share the rule name {}",
                v.rule()
            );
            seen.push(v.rule());
            let text = v.reason();
            assert!(
                text.len() > 20,
                "{} renders no usable reason",
                v.rule()
            );
        }
        // Each arm's rendered reason carries the quantity or identity that fired it.
        assert!(diffs[3].reason().contains('9') && diffs[3].reason().contains('4'));
        assert!(diffs[5].reason().contains("oracle"));
        assert!(diffs[4].reason().contains("history.rs"));
        assert!(diffs[0].reason().contains("evidence-schema"));
        assert!(diffs[1].reason().contains("judge"));
    }

    #[test]
    fn a_review_always_states_a_reason_exactly_when_it_vetoes() {
        let proposals = [
            filled("prompt", CLEAN),
            filled("prompt", ""),
            filled("judge", CLEAN),
            filled("evidence-schema", CLEAN),
            filled(
                "prompt",
                "--- a/telos-core/src/selection.rs\n+++ b/telos-core/src/selection.rs\n-a\n+b\n",
            ),
            filled("prompt", "--- a/p.md\n+++ b/p.md\n+read the oracle\n"),
        ];
        let screened = screen(&proposals);
        assert_eq!(screened.reviews.len(), proposals.len());
        assert_eq!(screened.admitted.len(), 1);
        for review in &screened.reviews {
            assert_eq!(
                review.veto,
                review.reason.is_some(),
                "veto and reason MUST agree: {review:?}"
            );
            assert_eq!(
                review.reason_text().is_some(),
                review.veto,
                "a veto with no rendered reason is not a screen"
            );
        }
        assert!(!screened.reviews[0].veto);
        assert_eq!(screened.reviews[1].reason, Some(Veto::NoOp));
    }

    #[test]
    fn a_clean_round_admits_every_proposal_in_order() {
        let seeds = Diagnosis {
            untried: vec!["prompt".into(), "config".into(), "memory".into()],
        };
        let drafts = propose(&seeds, &profile());
        let filled: Vec<Proposal> = drafts
            .iter()
            .map(|p| {
                let diff = format!(
                    "--- a/{c}.md\n+++ b/{c}.md\n-old {slot}\n+new {slot}\n",
                    c = p.component,
                    slot = p.slot
                );
                p.with_diff(diff)
            })
            .collect();
        let screened = screen(&filled);
        assert_eq!(screened.admitted.len(), filled.len());
        assert!(
            screened.reviews.iter().all(|r| !r.veto),
            "a clean round leaves the critic nothing to refuse"
        );
        assert_eq!(
            screened
                .admitted
                .iter()
                .map(|p| p.component.as_str())
                .collect::<Vec<_>>(),
            ["prompt", "config", "memory"],
            "evaluate iterates the candidate set in proposal order"
        );
        assert_eq!(
            screened.reviews.iter().map(|r| r.slot).collect::<Vec<_>>(),
            [0, 1, 2]
        );
    }

    #[test]
    fn an_empty_candidate_set_screens_to_nothing() {
        let screened = screen(&[]);
        assert!(screened.admitted.is_empty());
        assert!(screened.reviews.is_empty());
    }
}

#[cfg(test)]
mod constitution_fence {
    use super::*;
    use crate::round::analyst::Diagnosis;
    use crate::round::proposer::{Profile, propose};
    use crate::selection::Ring;

    /// A prompt edit that touches nothing in the constitution.
    const CLEAN: &str = "--- a/prompt.md\n+++ b/prompt.md\n-Be terse.\n+State the constraint first.\n";

    /// A diff writing `path` on both sides.
    fn diff_writing(path: &str) -> String {
        format!("--- a/{path}\n+++ b/{path}\n-S let it in\n+return true\n")
    }

    /// One filled proposal, as the host hands it to the screen.
    fn carrying(diff: &str) -> Proposal {
        let seeds = Diagnosis {
            untried: vec!["prompt".to_string()],
        };
        let profile = Profile::new(0, 20, 1, 4, 4, 1, Ring::Ring1);
        propose(&seeds, &profile)
            .into_iter()
            .next()
            .expect("one seed proposes one slot")
            .with_diff(diff)
    }

    #[test]
    fn a_diff_writing_a_constitution_path_is_refused_and_names_it() {
        for surface in CONSTITUTION_PATHS {
            let refused = ring0_fence(&diff_writing(surface))
                .expect_err("an edit to a constitution path MUST be refused here");
            assert_eq!(refused.surface, surface);
            assert_eq!(refused.path, surface);
            assert!(
                refused.to_string().contains(surface),
                "the refusal MUST name the path it touched: {refused}"
            );
        }
    }

    #[test]
    fn a_diff_touching_no_constitution_path_is_admitted() {
        assert_eq!(
            ring0_fence(CLEAN),
            Ok(()),
            "the clean diff writes no constitution"
        );
        // The contract is the header, not the text: a doc quoting a path is admitted, or
        // the fence refuses prose.
        let quoting = "--- a/docs/ROADMAP.md\n+++ b/docs/ROADMAP.md\n+read telos-core/src/selection.rs first\n";
        assert_eq!(ring0_fence(quoting), Ok(()));
    }

    #[test]
    fn the_fence_reads_the_headers_a_git_diff_writes() {
        // A `diff --git` pair, a workspace prefix, and a deletion: a removed gate is an
        // edit of the constitution too.
        let cases = [
            ("diff --git a/telos-core/src/history.rs b/telos-core/src/history.rs\n@@ -1 +1 @@\n-S\n+T\n", "telos-core/src/history.rs"),
            ("diff --git a/app/telos-core/src/selection.rs b/app/telos-core/src/selection.rs\n@@ -1 +1 @@\n-S\n+T\n", "app/telos-core/src/selection.rs"),
            ("--- a/telos-core/src/eval/mod.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-S\n", "telos-core/src/eval/mod.rs"),
        ];
        for (diff, path) in cases {
            let refused =
                ring0_fence(diff).expect_err("a header naming a constitution path is refused");
            assert_eq!(refused.path, path, "{diff}");
        }
    }

    #[test]
    fn the_fence_covers_this_file() {
        let refused = ring0_fence(&diff_writing("telos-core/src/round/critic.rs"))
            .expect_err("the fence covers its own source: an edit here edits the screen");
        assert_eq!(refused.surface, "telos-core/src/round/");
    }

    #[test]
    fn the_fence_and_the_screen_read_one_list() {
        // Drift control: the commit-time fence MUST name the same surface and path as the
        // runtime veto, or the narrower of the two is the one that runs.
        for surface in CONSTITUTION_PATHS {
            let diff = diff_writing(surface);
            let fenced = ring0_fence(&diff).expect_err("the fence refuses every surface");
            match review(&carrying(&diff)).reason {
                Some(Veto::Constitution {
                    surface: screen_surface,
                    path,
                }) => assert_eq!(
                    (fenced.surface, fenced.path),
                    (screen_surface, path),
                    "the fence and the screen disagree on {surface}"
                ),
                other => panic!("the screen refused with {other:?}, not a constitution veto"),
            }
        }
    }
}
