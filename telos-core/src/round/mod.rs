//! W07 — round v0, the Evolver's first executable round
//! (`docs/waves/w07-round-v0.md`).
//!
//! One round is `analyst → proposer → critic → evaluate → selection`
//! (`docs/ROADMAP.md` §6 W07, `docs/ARCHITECTURE.md` §4). The stage modules are
//! declared here once, in that order, so a later lane fills its own module and
//! never reopens this file; a stage still a stub states its contract here and
//! lands its types with its own task.
//!
//! [`RoundState`] is what every stage reads: `L_t` ([`History`]), the
//! tried-component set `T_t`, the stage the round is at ([`Stage`]) and the round
//! cursor `t`.

// Declaration order is the round order, so `rustfmt`'s alphabetical module
// reordering is switched off for this group.
#[rustfmt::skip]
pub mod analyst;
#[rustfmt::skip]
pub mod proposer;
#[rustfmt::skip]
pub mod critic;
#[rustfmt::skip]
pub mod evaluate;
#[rustfmt::skip]
pub mod selection;
#[rustfmt::skip]
pub mod prompts;

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::history::{History, HistoryStore};

/// The stages of one round, in declaration order.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// `analyst::diagnose` — where the run has no evidence yet.
    #[default]
    Analyst,
    /// `proposer::propose` — bounded edits under the annealed budget `b_t`.
    Proposer,
    /// `critic::review` — the leakage / degenerate screen.
    Critic,
    /// `evaluate` — tasks × k, paired seeds, on the evolve split.
    Evaluate,
    /// `selection` — floor, family-wise `delta_family`, exposure, cost rule.
    Selection,
}

impl Stage {
    /// Every stage in declaration order — the order a round runs them.
    pub const ORDER: [Stage; 5] = [
        Stage::Analyst,
        Stage::Proposer,
        Stage::Critic,
        Stage::Evaluate,
        Stage::Selection,
    ];

    /// The stage's `docs/ROADMAP.md` §6 W07 name.
    pub fn as_str(self) -> &'static str {
        match self {
            Stage::Analyst => "analyst",
            Stage::Proposer => "proposer",
            Stage::Critic => "critic",
            Stage::Evaluate => "evaluate",
            Stage::Selection => "selection",
        }
    }

    /// The stage after this one, or `None` when the round is finished.
    pub fn next(self) -> Option<Stage> {
        let index = Stage::ORDER.iter().position(|s| *s == self)?;
        Stage::ORDER.get(index + 1).copied()
    }
}

/// What every stage of one round reads, and the round's position in the run.
///
/// `tried` is a snapshot of `T_t` taken when the round opens, so every stage of
/// one round reads one set; [`RoundState::refresh_tried`] re-reads it at the
/// analyst of the next round.
pub struct RoundState<S: HistoryStore> {
    /// `L_t`: the edit history (`docs/EVOLVER.md` §0).
    pub history: History<S>,
    /// `T_t`: components with at least one measured edit.
    tried: BTreeSet<String>,
    /// The stage this round is at.
    stage: Stage,
    /// The round cursor: `t`, the round index whose history is `L_t`.
    cursor: i64,
}

impl<S: HistoryStore> RoundState<S> {
    /// Open the round at cursor `cursor` over `history`, at the analyst.
    pub fn new(history: History<S>, cursor: i64) -> Self {
        let tried = history.tried();
        Self {
            history,
            tried,
            stage: Stage::Analyst,
            cursor,
        }
    }

    /// `T_t` as snapshotted when the round opened.
    pub fn tried(&self) -> &BTreeSet<String> {
        &self.tried
    }

    /// The stage this round is at.
    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// The round cursor `t`.
    pub fn cursor(&self) -> i64 {
        self.cursor
    }

    /// Re-read `T_t` from `L_t`. The round driver calls this once per round, at
    /// the analyst: a component measured since the last read stops being untried.
    pub fn refresh_tried(&mut self) {
        self.tried = self.history.tried();
    }

    /// Move to the next stage; `false` when the round is finished, so a driver
    /// cannot run the last stage twice by rewriting the enum.
    pub fn advance(&mut self) -> bool {
        match self.stage.next() {
            Some(next) => {
                self.stage = next;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod w07_state {
    use super::*;
    use crate::config::RrsiConfig;
    use crate::history::{EditRecord, MemStore};

    fn record(component: &str, delta_s: Option<f64>) -> EditRecord {
        EditRecord {
            t: 0,
            component: Some(component.to_string()),
            delta_s,
            ..Default::default()
        }
    }

    fn state_with(records: &[EditRecord]) -> RoundState<MemStore> {
        let mut history = History::new(MemStore::default());
        for rec in records {
            history.store.append(rec.clone()).unwrap();
        }
        RoundState::new(history, 0)
    }

    #[test]
    fn the_stage_order_is_the_round_order() {
        assert_eq!(
            Stage::ORDER.map(Stage::as_str),
            ["analyst", "proposer", "critic", "evaluate", "selection"],
            "declaration order is the ROADMAP order"
        );
        assert_eq!(
            Stage::default(),
            Stage::Analyst,
            "a round opens at the analyst"
        );
        assert_eq!(Stage::Selection.next(), None, "selection ends the round");
    }

    #[test]
    fn a_new_state_opens_at_the_analyst_of_its_cursor() {
        let state = state_with(&[]);
        assert_eq!(state.stage(), Stage::Analyst);
        assert_eq!(state.cursor(), 0);
        assert!(
            state.tried().is_empty(),
            "an empty L_t has no tried component"
        );
    }

    #[test]
    fn advancing_walks_the_stages_then_refuses() {
        let mut state = state_with(&[]);
        for want in [
            Stage::Proposer,
            Stage::Critic,
            Stage::Evaluate,
            Stage::Selection,
        ] {
            assert!(state.advance(), "advance into {want:?}");
            assert_eq!(state.stage(), want);
        }
        assert!(!state.advance(), "selection is the last stage");
        assert_eq!(
            state.stage(),
            Stage::Selection,
            "a refused advance holds the stage"
        );
    }

    #[test]
    fn the_stage_sequence_runs_analyst_to_selection() {
        use crate::components::K;
        use crate::eval::{Terminal, Trial};
        use crate::round::critic::screen;
        use crate::round::evaluate::{measure, Evidence};
        use crate::round::proposer::{propose, Profile};
        use crate::round::selection::{select, Candidate, CompletionLimits, Partition, Round};
        use crate::selection::{Axis, AxisEvidence, AxisRecord, Ring};
        use std::collections::BTreeMap;

        // The round, over the untried panel and two-line prompt edits that clear the
        // critic. Every stage below is the production path; only the host's work (running
        // the tasks, filling the diff, recording the axes) is stood in for.
        let history = History::new(MemStore::default());
        let panel: Vec<String> = K.iter().map(|c| (*c).to_string()).collect();
        let seeds = crate::round::analyst::diagnose(&history, &panel);
        assert_eq!(seeds.untried, panel, "no component is tried yet");

        // m = 4 cuts the candidate set to the first four slots of the panel.
        let profile = Profile::new(0, 20, 1, 4, 4, 1, Ring::Ring1);
        let drafts = propose(&seeds, &profile);
        assert_eq!(drafts.len(), profile.m);
        let filled: Vec<_> = drafts
            .iter()
            .take(2)
            .map(|p| {
                p.with_diff(format!(
                    "--- a/{c}.md\n+++ b/{c}.md\n-old\n+new\n",
                    c = p.component
                ))
            })
            .collect();
        let screened = screen(&filled);
        assert_eq!(screened.admitted.len(), 2, "both drafts clear the critic");

        // Evaluate: the host's trials for each admitted candidate, one of them exercised.
        let axes = AxisEvidence {
            records: Axis::ALL
                .iter()
                .map(|axis| AxisRecord::pass(*axis, "rec/axis"))
                .collect(),
        };
        let measured: Vec<Candidate> = screened
            .admitted
            .iter()
            .enumerate()
            .map(|(index, proposal)| {
                let mut ev = Evidence::for_slot(proposal.slot, &proposal.component);
                ev.trials = (0..4)
                    .map(|i| {
                        Trial::new(
                            format!("t{i}"),
                            "default",
                            Some(true),
                            Terminal::Completed,
                            BTreeMap::new(),
                            Some(100),
                            0.80,
                            1,
                        )
                    })
                    .collect();
                // The first candidate's component fires; the second's never binds, so the
                // second is the round's unexercised edit (D11).
                let fired = if index == 0 { 12 } else { 0 };
                ev.fired = BTreeMap::from([(proposal.component.clone(), fired)]);
                ev.durations_us = vec![1_000; 4];
                ev.tool_calls = vec![4; 4];
                ev.cost = Some(0.20);
                ev.tokens = Some(2_000);
                Candidate {
                    slot: proposal.slot,
                    component: proposal.component.clone(),
                    ring: proposal.ring,
                    reading: measure(&ev),
                    axis_evidence: axes.clone(),
                }
            })
            .collect();

        let round = Round {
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
            candidates: measured,
        };
        let got = select(&round, &RrsiConfig::default());

        // The exercised candidate wins; the unexercised one is refused by name even
        // though it scores identically, and the round ratchets to the winner.
        assert_eq!(got.m_candidates, 2);
        assert_eq!(got.refusals().len(), 1);
        assert_eq!(
            got.refusals()[0].1.gate(),
            crate::round::selection::Gate::Exposure
        );
        let winner = got.winning_fold().expect("one candidate is admissible");
        assert_eq!(winner.unexercised, Vec::<String>::new());
        assert!(got.ratchet);
        assert!(got.m_next > 0.60);

        // The round's stage walks to selection, and the winner is recorded against the
        // history the next round's analyst reads.
        let mut state = RoundState::new(history, 0);
        assert_eq!(state.stage(), Stage::Analyst);
        while state.stage() != Stage::Selection {
            assert!(state.advance(), "the round walks the stages it declared");
        }
        assert!(!state.advance(), "selection is the last stage");
        let winner_slot = got.winner.expect("the round admits a candidate");
        state
            .history
            .store
            .append(EditRecord {
                t: state.cursor(),
                component: Some(got.folds[winner_slot].component.clone()),
                delta_s: Some(0.20),
                ..Default::default()
            })
            .unwrap();
        state.refresh_tried();
        assert_eq!(
            state.tried().len(),
            1,
            "T_t at the next round carries the winner"
        );
    }

    #[test]
    fn the_tried_set_is_the_measured_history() {
        let state = state_with(&[record("prompt", Some(0.02)), record("memory", None)]);
        assert_eq!(
            state.tried().iter().map(String::as_str).collect::<Vec<_>>(),
            ["prompt"],
            "T_t counts measured edits only"
        );
    }

    #[test]
    fn refreshing_picks_up_a_component_measured_since_the_round_opened() {
        let mut state = state_with(&[record("prompt", Some(0.02))]);
        assert_eq!(state.tried().len(), 1);
        state
            .history
            .store
            .append(record("memory", Some(-0.01)))
            .unwrap();
        assert_eq!(
            state.tried().len(),
            1,
            "the snapshot is fixed for the round"
        );
        state.refresh_tried();
        assert_eq!(
            state.tried().iter().map(String::as_str).collect::<Vec<_>>(),
            ["memory", "prompt"]
        );
    }

    #[test]
    fn stage_names_survive_the_wire() {
        for stage in Stage::ORDER {
            let json = serde_json::to_string(&stage).unwrap();
            assert_eq!(json, format!("\"{}\"", stage.as_str()));
            assert_eq!(
                serde_json::from_str::<Stage>(&json).unwrap(),
                stage,
                "{stage:?} round-trips"
            );
        }
    }
}
