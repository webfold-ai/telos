//! `proposer::propose(seeds, profile) -> Vec<Proposal>` — stage 2.
//!
//! The stage turns the analyst's untried components into the round's candidate set
//! `K_t = {θ_t ⊕ η_i}` (`docs/EVOLVER.md` §0): one bounded edit per slot, under three
//! bounds it reads rather than invents.
//!
//! | Bound | Source |
//! |---|---|
//! | `b_t`, the annealed edit budget | [`Profile::budget`] → [`crate::schedule::edit_budget`] |
//! | `m`, the candidate count of the round | [`Profile::m`] (`RrsiConfig::m`) |
//! | `m_draft`, the reserve for untried components | [`Profile::m_draft`] (`RrsiConfig::m_draft`) |
//!
//! `b_t = 0` admits no edit, so a round whose anneal has decayed to zero proposes
//! nothing at all: `|η| ≤ b_t` is the validity condition of an edit (`docs/EVOLVER.md`
//! §0) and no edit meets it.
//!
//! **A draft carries no diff.** This is the pure part of the stage: it fixes the
//! candidate set — which component each slot edits, under which bound, with which
//! hypothesis — and the diff arrives from the model draft the host renders from
//! [`crate::round::prompts::PROPOSER`] ([`Proposal::with_diff`]). The critic screens
//! the filled proposal, so an unfilled draft is refused as degenerate and never reaches
//! `evaluate`. Rendering the prompt and filling the diff are host concerns and land
//! with W07-T4's executable round.
//!
//! Grade: `tested` (`w07_proposer`). No `#[pure_core]` marker and no `proof/register.toml`
//! row: the row this decision function owes `docs/PROOF.md` §2 is owed with it, on the
//! same terms as `analyst::diagnose`.
//!
//! Trust boundary: nothing here runs a model, reads git or touches the filesystem. The
//! bound is stamped onto each proposal, and [`crate::round::critic::review`] compares
//! the filled diff against that stamp, so a diff grown after the stamp is vetoed.

use crate::config::RrsiConfig;
use crate::round::analyst::Diagnosis;
use crate::schedule::edit_budget;
use crate::selection::Ring;

/// The round's proposal parameters: where the round is in the run and the three bounds
/// its candidate set is cut to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    /// `t`: the round cursor, the same integer `L_t` records carry.
    pub cursor: i64,
    /// `T`: the run's round horizon (`RrsiConfig::t_rounds`).
    pub horizon: usize,
    /// `b_min`, the floor of the anneal.
    pub b_min: usize,
    /// `b_max`, the ceiling of the anneal.
    pub b_max: usize,
    /// `m`: how many candidates the round may hold.
    pub m: usize,
    /// `m_draft`: how many of those slots the reserve fills from untried components
    /// (`docs/ARCHITECTURE.md` §4).
    pub m_draft: usize,
    /// The ring candidates are proposed in (D1, D2, D18).
    pub ring: Ring,
}

impl Profile {
    /// A profile from its parts.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cursor: i64,
        horizon: usize,
        b_min: usize,
        b_max: usize,
        m: usize,
        m_draft: usize,
        ring: Ring,
    ) -> Self {
        Self {
            cursor,
            horizon,
            b_min,
            b_max,
            m,
            m_draft,
            ring,
        }
    }

    /// A profile reading the registered hyperparameters of `cfg`, at round `cursor`.
    ///
    /// The anneal's arguments are `cfg`'s own `b_min`, `b_max` and `t_rounds`, so no
    /// number in this stage is invented here.
    pub fn from_config(cfg: &RrsiConfig, cursor: i64, ring: Ring) -> Self {
        Self {
            cursor,
            horizon: cfg.t_rounds,
            b_min: cfg.b_min,
            b_max: cfg.b_max,
            m: cfg.m,
            m_draft: cfg.m_draft,
            ring,
        }
    }

    /// `b_t` at this round's cursor: the annealed edit budget, read from
    /// [`edit_budget`] so the round and the schedule agree by construction.
    pub fn budget(&self) -> usize {
        edit_budget(
            self.cursor.max(0) as usize,
            self.horizon,
            self.b_min,
            self.b_max,
        )
    }
}

/// One proposal: a candidate slot of the round and the bounded edit `η_i` it holds.
///
/// The diff is empty on a draft from [`propose`] and filled by the host
/// ([`Proposal::with_diff`]) before the critic screens it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Proposal {
    /// The slot's index in `K_t`, `0..m`.
    pub slot: usize,
    /// `t`: the round that produced this proposal.
    pub t: i64,
    /// `l_i`: the component in `K` this edit touches, the seed it came from.
    pub component: String,
    /// The hypothesis the round will test, as `L_t` records it per edit.
    pub hypothesis: String,
    /// `η_i`: the diff, empty on a draft.
    pub diff: String,
    /// The `b_t` the slot was cut under. The critic compares `size()` against this
    /// stamp, so a diff grown after drafting is measured against the bound that cut it.
    pub budget: usize,
    /// `true` when this slot came from the reserve for untried components
    /// (`m_draft` of `m`).
    pub reserved: bool,
    /// The ring the candidate lives in.
    pub ring: Ring,
}

/// `|η|`: the number of changed lines in a diff — the `+`/`-` lines that are not the
/// `+++`/`---` headers, over the same population [`crate::components::text_only`]
/// reads. A header is not a change, and a `+`/`-` with nothing after it is not one
/// either.
pub fn changed_lines(diff: &str) -> usize {
    diff.lines().filter(|line| is_change(line)).count()
}

/// Is this diff line a change rather than a header or a bare marker?
pub fn is_change(line: &str) -> bool {
    (line.starts_with('+') || line.starts_with('-'))
        && !line.starts_with("+++")
        && !line.starts_with("---")
        && !line[1..].trim().is_empty()
}

impl Proposal {
    /// `|η|`: the number of changed lines in the diff.
    pub fn size(&self) -> usize {
        changed_lines(&self.diff)
    }

    /// `|η| ≤ budget`, the validity condition of an edit (`docs/EVOLVER.md` §0).
    pub fn within(&self, budget: usize) -> bool {
        self.size() <= budget
    }

    /// The proposal with its diff filled in, everything else unchanged: the host's
    /// draft. `size()` is computed from the diff, so a filled proposal carries no
    /// stale size.
    pub fn with_diff(&self, diff: impl Into<String>) -> Self {
        let mut filled = self.clone();
        filled.diff = diff.into();
        filled
    }
}

/// The round's candidate set `K_t`: one draft per untried seed, in seed order, cut to
/// the first `m` slots and refused outright when `b_t` is zero.
///
/// The reserve marks the first `m_draft` filled slots. It is unconditional in v0
/// because every seed the analyst returns is untried by construction
/// (`analyst::diagnose` proposes only components absent from `history.tried()`), so a
/// stall-flag conjunct over the reserve has nothing to condition on yet; the flag lands
/// with the analyst's D6 ranker, which chooses the corpus and can propose tried
/// components.
pub fn propose(seeds: &Diagnosis, profile: &Profile) -> Vec<Proposal> {
    let budget = profile.budget();
    if budget == 0 {
        // `|η| <= 0` admits no edit, so the round has no candidate set.
        return Vec::new();
    }
    seeds
        .untried
        .iter()
        .take(profile.m)
        .enumerate()
        .map(|(slot, component)| Proposal {
            slot,
            t: profile.cursor,
            component: component.clone(),
            hypothesis: draft_hypothesis(component, budget),
            diff: String::new(),
            budget,
            reserved: slot < profile.m_draft,
            ring: profile.ring,
        })
        .collect()
}

fn draft_hypothesis(component: &str, budget: usize) -> String {
    format!("{component}: one bounded draft edit of at most {budget} lines")
}

#[cfg(test)]
mod w07_proposer {
    use super::*;
    use crate::components::K;
    use crate::history::{EditRecord, History, HistoryStore, MemStore};

    fn profile(b_min: usize, b_max: usize, m: usize, m_draft: usize) -> Profile {
        Profile::new(0, 20, b_min, b_max, m, m_draft, Ring::Ring1)
    }

    fn seeds(names: &[&str]) -> Diagnosis {
        Diagnosis {
            untried: names.iter().map(|n| (*n).to_string()).collect(),
        }
    }

    fn diagnosis_of(panel: &[&str], tried: &[&str]) -> Diagnosis {
        let mut history = History::new(MemStore::default());
        for component in tried {
            history
                .store
                .append(EditRecord {
                    t: 0,
                    component: Some((*component).to_string()),
                    delta_s: Some(0.01),
                    ..Default::default()
                })
                .unwrap();
        }
        let panel: Vec<String> = panel.iter().map(|c| (*c).to_string()).collect();
        crate::round::analyst::diagnose(&history, &panel)
    }

    #[test]
    fn an_untried_seed_yields_one_draft_slot() {
        let got = propose(&seeds(&["prompt"]), &profile(1, 4, 2, 1));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].slot, 0);
        assert_eq!(got[0].component, "prompt");
        assert_eq!(got[0].t, 0);
        assert_eq!(got[0].ring, Ring::Ring1);
        assert_eq!(got[0].budget, 4, "b_t at t=0 of T=20 is b_max");
        assert!(
            got[0].hypothesis.contains("prompt"),
            "the draft states the hypothesis it will be measured on: {}",
            got[0].hypothesis
        );
    }

    #[test]
    fn a_draft_carries_no_diff_until_the_host_fills_it() {
        let got = propose(&seeds(&["prompt"]), &profile(1, 4, 2, 1));
        assert_eq!(got[0].diff, "", "propose is pure; the diff is the model draft");
        assert_eq!(got[0].size(), 0);
        let filled = got[0].with_diff("--- a/prompt.md\n+++ b/prompt.md\n-old\n+new\n");
        assert_eq!(filled.size(), 2, "one removed and one added line");
        assert!(filled.within(4));
    }

    #[test]
    fn the_annealed_budget_is_the_stamp_on_every_draft() {
        for t in 0..20i64 {
            let profile = Profile::new(t, 20, 1, 4, 4, 1, Ring::Ring1);
            let want = edit_budget(t as usize, 20, 1, 4);
            let got = propose(&seeds(K), &profile);
            assert!(
                got.iter().all(|p| p.budget == want),
                "round {t}: every draft MUST carry b_t = {want}"
            );
            assert!(got.iter().all(|p| p.within(p.budget)));
        }
    }

    #[test]
    fn a_zero_budget_round_proposes_nothing() {
        // Removing `if budget == 0` reddens this: an edit is valid only while
        // |η| <= b_t, so a round whose anneal has reached zero has no candidate set.
        let got = propose(&seeds(K), &profile(0, 0, 9, 2));
        assert!(
            got.is_empty(),
            "b_t = 0 admits no edit, so K_t is empty"
        );
        // The zero comes from the bound, not from the panel.
        assert!(!seeds(K).untried.is_empty());
    }

    #[test]
    fn the_candidate_set_never_exceeds_m() {
        let got = propose(&seeds(K), &profile(1, 4, 2, 1));
        assert_eq!(got.len(), 2, "K_t is cut to m = 2 of the 9 panel components");
        assert_eq!(got[0].component, "prompt", "seed order is kept");
        assert_eq!(got[1].component, "control_flow");
        let wide = propose(&seeds(K), &profile(1, 4, 9, 0));
        assert_eq!(wide.len(), K.len());
    }

    #[test]
    fn the_reserve_fills_the_first_m_draft_slots() {
        let got = propose(&seeds(&["prompt", "config", "memory"]), &profile(1, 4, 4, 2));
        assert_eq!(got.len(), 3);
        assert_eq!(
            got.iter().map(|p| p.reserved).collect::<Vec<_>>(),
            [true, true, false],
            "m_draft = 2 of m = 4 slots are the reserve"
        );
        assert!(got[..2].iter().all(|p| p.reserved && p.t == 0));
    }

    #[test]
    fn a_round_without_a_reserve_marks_no_slot() {
        let got = propose(&seeds(&["prompt", "config"]), &profile(1, 4, 4, 0));
        assert!(
            got.iter().all(|p| !p.reserved),
            "m_draft = 0 reserves nothing"
        );
    }

    #[test]
    fn a_tried_component_is_never_proposed_and_seed_order_is_kept() {
        let diagnosis = diagnosis_of(K, &["memory", "skill"]);
        let got = propose(&diagnosis, &profile(1, 4, 9, 0));
        assert!(
            !got.iter().any(|p| p.component == "memory" || p.component == "skill"),
            "the analyst's history conditioning reaches the candidate set"
        );
        assert_eq!(
            got.iter().map(|p| p.component.as_str()).collect::<Vec<_>>(),
            ["prompt", "control_flow", "config", "output_plumbing", "context_mgmt", "client_tool", "subagent"],
            "K_t follows the analyst's panel order"
        );
    }

    #[test]
    fn an_exhausted_panel_proposes_nothing() {
        assert!(propose(&seeds(&[]), &profile(1, 4, 9, 2)).is_empty());
    }

    #[test]
    fn a_diff_grown_after_drafting_is_measured_against_the_stamped_bound() {
        let draft = propose(&seeds(&["prompt"]), &profile(1, 1, 1, 0))[0].clone();
        assert_eq!(draft.budget, 1);
        let grown = draft.with_diff(
            "--- a/prompt.md\n+++ b/prompt.md\n-a\n+b\n-c\n+d\n-e\n+f\n",
        );
        assert_eq!(grown.size(), 6, "size() is computed, never stamped");
        assert!(
            !grown.within(grown.budget),
            "a diff grown past b_t MUST fail the validity condition"
        );
    }

    #[test]
    fn the_profile_reads_the_registered_hyperparameters() {
        let cfg = RrsiConfig::default();
        let profile = Profile::from_config(&cfg, 3, Ring::Ring2);
        assert_eq!(profile.horizon, cfg.t_rounds);
        assert_eq!((profile.b_min, profile.b_max), (cfg.b_min, cfg.b_max));
        assert_eq!((profile.m, profile.m_draft), (cfg.m, cfg.m_draft));
        assert_eq!(profile.ring, Ring::Ring2);
        assert_eq!(profile.cursor, 3);
        assert_eq!(
            profile.budget(),
            edit_budget(3, cfg.t_rounds, cfg.b_min, cfg.b_max),
            "b_t is read from the schedule, not recomputed here"
        );
    }

    #[test]
    fn a_negative_cursor_reads_the_round_zero_budget() {
        let profile = Profile::new(-4, 20, 1, 4, 2, 0, Ring::Ring1);
        assert_eq!(profile.budget(), 4, "t clamps at 0, where b_t = b_max");
        let got = propose(&seeds(&["prompt"]), &profile);
        assert_eq!(got[0].t, -4, "the receipted cursor is the round's own");
    }

    #[test]
    fn a_seed_outside_the_panel_vocabulary_still_proposes_and_is_left_to_the_critic() {
        // The proposer does not screen: the critic owns the veto, so a bad tag must
        // reach it rather than be dropped here.
        let got = propose(&seeds(&["judge"]), &profile(1, 4, 2, 0));
        assert_eq!(got[0].component, "judge");
        assert!(
            crate::round::critic::review(&got[0].with_diff("-a\n+b\n")).veto,
            "and the critic refuses it"
        );
    }
}