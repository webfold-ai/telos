//! `evaluate` — stage 4: tasks × k, paired seeds, on the evolve split.
//!
//! The stage maps W06's trial evidence onto the round. It runs no model and reads no
//! filesystem: the host runs the tasks, fills [`Evidence`], and this module reads it
//! through the W06 cores. It is the caller those cores had no caller for —
//! [`aggregate`], [`correctness_rate`], [`classify_terminals`], [`classify_censored`],
//! [`unexercised`], [`percentile`] and [`median`] are read here, and
//! [`crate::round::selection`] reads [`crate::eval::delta_family`],
//! [`crate::eval::admit_exposure`], [`crate::eval::admit_partition`] and
//! [`crate::eval::admit_round_ratchet`].
//!
//! What it reports, and the decision each report is for:
//!
//! | Field | Endpoint | Decision it feeds |
//! |---|---|---|
//! | [`Reading::s`] | `S'`, the pooled weighted mean with `missing = 0` over the full denominator | the selection floor and the family hurdle (D10) |
//! | [`Reading::correctness`] | `correctness_rate` — the patch scored by the offline oracle | reporting only; never the sole admission test |
//! | [`Reading::completion`] | the `TerminalMix` — `completed`, `ceiling`, `agent_error`, `infra` | the non-compensatory completion guard (D12 a, d) |
//! | [`Reading::censored`] | the time-censored / destroyed split | the `ceiling` stratum is reported, not scored as zero (D12 b, c) |
//! | [`Reading::fired`], [`Reading::unexercised`] | per-component `fired` counts over the round | the exposure exclusion (D11) |
//! | [`Reading::p90_duration_us`], [`Reading::median_tool_calls`] | nearest-rank p90 and lower median | the completion guard's latency and tool bounds (D12 d) |
//! | [`Reading::paired`] | the task-clustered paired mean over `tasks × k` | reporting; the pooled alternative is unreachable from here |
//!
//! **An absent measurement stays absent.** `S'` is `None` when the schedule weighted
//! nothing, and the duration and tool summaries are `None` on an empty sample, because
//! [`percentile`] and [`median`] return `None` rather than zero
//! (`docs/TRUST.md` #15). The selection stage refuses a candidate that carries `None`;
//! it never reads it as `0.0`.
//!
//! Grade: `tested` (`w07_evaluate`). No `#[pure_core]` marker and no
//! `proof/register.toml` row: the row this decision function owes `docs/PROOF.md` §2 is
//! owed with it, on the same terms as `analyst::diagnose`.
//!
//! Trust boundary: every figure here is the host's attestation. The stage checks that
//! the evidence is internally consistent — the exposure report agrees with the
//! selection arm's own exclusion, a destroyed trial contributes to the full
//! denominator — and it cannot check that the host ran the trials it reports.
//! Receipt encoding (`docs/RECEIPTS.md`) is W07-T4's and would need
//! `eval::Trial: Serialize`, which this task does not touch.

use std::collections::BTreeMap;

use crate::eval::{
    aggregate, classify_censored, classify_terminals, correctness_rate, evaluate_primary_significance,
    median, percentile, unexercised, Aggregate, CensoredSplit, TerminalMix, Trial,
};

/// One candidate's W06 trial evidence, as the host hands it to the stage.
///
/// A draft that reached `evaluate` carries no evidence here: the caller builds the
/// record from the trials it ran, and a candidate the host never ran is an
/// `Evidence` with no trials, which [`measure`] reports as an absent `S'`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Evidence {
    /// The slot in `K_t` this candidate occupies, so a receipt needs no parallel zip.
    pub slot: usize,
    /// The component tag the round's receipt records for it.
    pub component: String,
    /// The components its edit touches. Exposure is judged over exactly this set (D11).
    pub components: Vec<String>,
    /// `tasks × k` trials, paired seeds, on the evolve split.
    pub trials: Vec<Trial>,
    /// Per-task paired samples against the incumbent's base run.
    pub pairs: Vec<crate::eval::TaskPairSample>,
    /// Per-component `fired` counts across every trial of the round (D11). The stage
    /// narrows this to [`Self::components`]; the round-wide map is the host's record.
    pub fired: BTreeMap<String, usize>,
    /// Wall-clock duration per trial, in microseconds, unsorted (D12 d).
    pub durations_us: Vec<u64>,
    /// Tool calls per trial, unsorted (D12 d).
    pub tool_calls: Vec<u64>,
    /// Measured evaluation cost of this candidate, when usage was recorded (D2, D14).
    /// `None` is unknown, never zero, and the cost rule reads it as unknown.
    pub cost: Option<f64>,
    /// The token count behind [`Self::cost`], for D2's zero-cost validation.
    pub tokens: Option<u64>,
}

impl Evidence {
    /// An empty record for one slot and component: the host fills it from the trials it
    /// ran. There is no constructor that synthesises a score, so a candidate cannot
    /// arrive at `selection` carrying a number no trial produced.
    pub fn for_slot(slot: usize, component: impl Into<String>) -> Self {
        let component = component.into();
        Self {
            slot,
            component: component.clone(),
            components: vec![component],
            ..Self::default()
        }
    }
}

/// What `evaluate` reports for one candidate: both endpoints, the exposure counts and
/// the paired difference, and nothing derived by judgement.
///
/// Every field is read from the evidence; no field here decides anything. The
/// verdicts belong to [`crate::round::selection`], so a reading can be reported for a
/// candidate selection refused.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// The slot in `K_t` the reading belongs to.
    pub slot: usize,
    /// The component tag, carried so a receipt needs no parallel zip.
    pub component: String,
    /// The weighted moments over the schedule: trials, destroyed trials, graded trials,
    /// total weight and the fixed-point weighted sum (`docs/EVOLVER.md` §0).
    pub aggregate: Aggregate,
    /// `S'`: the pooled weighted mean, `None` when the schedule weighted nothing.
    pub s: Option<f64>,
    /// `correctness_rate` over graded trials — the patch scored by the oracle (D12 a).
    /// `None` when nothing was graded; a ceiling-cancelled trial keeps its patch's grade.
    pub correctness: Option<f64>,
    /// The terminal mix, so `completion` is read separately from `correctness` (D12 a).
    pub completion: TerminalMix,
    /// The time-censored / destroyed split, the strata D12 b and c keep apart.
    pub censored: CensoredSplit,
    /// The components the candidate's edit touches (D11).
    pub components: Vec<String>,
    /// `fired` counts narrowed to [`Self::components`]: a component the candidate did not
    /// touch cannot be unexercised for it (D11).
    pub fired: BTreeMap<String, usize>,
    /// The touched components that never fired. Reported for the receipt, and the set
    /// the exposure arm excludes (D11).
    pub unexercised: Vec<String>,
    /// Nearest-rank p90 wall-clock duration, `None` on an empty sample (D12 d).
    pub p90_duration_us: Option<u64>,
    /// Lower-median tool calls, `None` on an empty sample (D12 d).
    pub median_tool_calls: Option<u64>,
    /// The task-clustered mean paired difference over [`Self::pairs`] (W06 G7). `None`
    /// when the host reported no pairs.
    pub paired: Option<f64>,
    /// Measured cost, carried verbatim so the cost rule validates it once (D2).
    pub cost: Option<f64>,
    /// The token count behind [`Self::cost`].
    pub tokens: Option<u64>,
}

/// Read one candidate's evidence into a [`Reading`].
pub fn measure(evidence: &Evidence) -> Reading {
    let aggregate = aggregate(&evidence.trials);
    // A schedule that weighted nothing measured nothing: the mean is absent, not 0.0.
    let s = if aggregate.total_weight > 0 {
        Some(aggregate.s())
    } else {
        None
    };
    let components = evidence.components.clone();
    // D11 is judged over the components this candidate touched, so the map is narrowed
    // before the zero-count report: a component the edit never touched cannot make this
    // candidate unexercised, and reporting it as such would refuse an innocent edit.
    let fired: BTreeMap<String, usize> = components
        .iter()
        .map(|component| {
            let count = evidence.fired.get(component).copied().unwrap_or(0);
            (component.clone(), count)
        })
        .collect();
    Reading {
        slot: evidence.slot,
        component: evidence.component.clone(),
        correctness: correctness_rate(&evidence.trials),
        completion: classify_terminals(&evidence.trials),
        censored: classify_censored(&evidence.trials),
        unexercised: unexercised(&fired),
        p90_duration_us: percentile(&evidence.durations_us, 90, 100),
        median_tool_calls: median(&evidence.tool_calls),
        paired: evaluate_primary_significance(&evidence.pairs, true).ok(),
        cost: evidence.cost,
        tokens: evidence.tokens,
        s,
        components,
        fired,
        aggregate,
    }
}

#[cfg(test)]
mod w07_evaluate {
    use super::*;
    use crate::eval::{naive_pooled_mean_diff, task_clustered_mean_diff, TaskPairSample, Terminal};

    fn trial(id: &str, graded: Option<bool>, terminal: Terminal, s: f64) -> Trial {
        Trial::new(id, "default", graded, terminal, BTreeMap::new(), Some(100), s, 1)
    }

    /// Two graded trials and one destroyed one, on a candidate touching `prompt`.
    fn evidence() -> Evidence {
        Evidence {
            trials: vec![
                trial("t1", Some(true), Terminal::Completed, 1.0),
                trial("t2", Some(false), Terminal::Completed, 0.0),
                trial("t3", None, Terminal::Infra, 0.0),
            ],
            durations_us: vec![1_000, 2_000, 10_000],
            tool_calls: vec![4, 6, 9],
            cost: Some(0.20),
            tokens: Some(2_000),
            fired: BTreeMap::from([
                ("prompt".to_string(), 7),
                ("memory".to_string(), 3),
                ("config".to_string(), 0),
            ]),
            pairs: vec![
                TaskPairSample {
                    task_id: "task_1".into(),
                    incumbent_score: 0.0,
                    candidate_score: 1.0,
                },
                TaskPairSample {
                    task_id: "task_2".into(),
                    incumbent_score: 0.5,
                    candidate_score: 0.5,
                },
            ],
            ..Evidence::for_slot(0, "prompt")
        }
    }

    #[test]
    fn both_endpoints_are_reported_and_kept_apart() {
        let got = measure(&evidence());
        // S' is the pooled mean over the full schedule: 1.0 + 0.0 + 0.0 over 3.
        assert!((got.s.unwrap() - 1.0 / 3.0).abs() < 1e-5);
        assert_eq!(
            got.correctness,
            Some(0.5),
            "correctness is scored from the patch over graded trials"
        );
        assert_eq!(got.completion.completed, 2);
        assert_eq!(got.completion.infra, 1);
        assert_eq!(
            (got.completion.completed, got.completion.infra),
            (2, 1),
            "completion is the terminal mix, not the correctness rate"
        );
    }

    #[test]
    fn a_ceiling_cancelled_oracle_passing_trial_keeps_both_readings() {
        // D12 (a): a wall-clock ceiling cancels the agent, and the patch present at
        // cancellation is still graded by the oracle.
        let mut ev = evidence();
        ev.trials = vec![trial("t1", Some(true), Terminal::Ceiling, 1.0)];
        let got = measure(&ev);
        assert_eq!(got.correctness, Some(1.0), "the patch passed the oracle");
        assert_eq!(got.completion.ceiling, 1, "and the trial was cancelled");
        assert_eq!(got.completion.completed, 0);
        assert_eq!(
            got.censored.time_censored, 1,
            "a censored trial is its own stratum, never scored zero"
        );
        assert_eq!(got.censored.destroyed, 0);
    }

    #[test]
    fn a_destroyed_trial_is_missing_zero_over_the_full_denominator() {
        let got = measure(&evidence());
        assert_eq!(got.aggregate.total_trials, 3);
        assert_eq!(got.aggregate.destroyed_trials, 1);
        assert_eq!(got.aggregate.graded_trials, 2);
        assert_eq!(got.aggregate.total_weight, 3);
        assert!(
            (got.s.unwrap() - 1.0 / 3.0).abs() < 1e-5,
            "the destroyed trial adds 0 to the numerator and its full weight to the denominator"
        );
        assert_eq!(got.censored.destroyed, 1);
    }

    #[test]
    fn an_absent_score_is_absent_and_never_zero() {
        let empty = Evidence::for_slot(3, "prompt");
        let got = measure(&empty);
        assert_eq!(got.s, None, "no scheduled weight is no measurement");
        assert_eq!(got.correctness, None);
        assert_eq!(got.aggregate.total_trials, 0);
        assert_eq!(got.completion, TerminalMix::default());
        assert_eq!(
            got.p90_duration_us, None,
            "an empty duration sample is absent, not zero"
        );
        assert_eq!(got.median_tool_calls, None);
        assert_eq!(got.paired, None);
    }

    #[test]
    fn the_latency_summaries_are_integer_and_unsorted_safe() {
        let mut ev = evidence();
        ev.durations_us = vec![9_000, 1_000, 10_000, 2_000, 3_000];
        ev.tool_calls = vec![9, 1, 4, 6];
        let got = measure(&ev);
        assert_eq!(
            got.p90_duration_us,
            Some(10_000),
            "ceil(0.9 * 5) = rank 5 of the sorted sample"
        );
        assert_eq!(
            got.median_tool_calls,
            Some(4),
            "the lower of the two middles, so the median is always observed"
        );
    }

    #[test]
    fn the_unexercised_report_names_the_zero_fired_touched_component() {
        let got = measure(&evidence());
        assert_eq!(
            got.fired,
            BTreeMap::from([("prompt".to_string(), 7)]),
            "the report is narrowed to the components this candidate touched"
        );
        assert!(
            got.unexercised.is_empty(),
            "prompt fired 7 times, so the edit was exercised"
        );
        // The same edit touching a knob that never binds is reported unexercised, and a
        // component the edit never touched cannot make it unexercised.
        let mut ev = evidence();
        ev.components = vec!["config".to_string(), "subagent".to_string()];
        ev.fired = BTreeMap::from([
            ("config".to_string(), 0),
            ("subagent".to_string(), 4),
            ("prompt".to_string(), 0),
        ]);
        let got = measure(&ev);
        assert_eq!(got.unexercised, vec!["config".to_string()]);
        assert_eq!(
            got.fired,
            BTreeMap::from([("config".to_string(), 0), ("subagent".to_string(), 4)]),
            "a touched component absent from the round's map reads as never fired"
        );
    }

    #[test]
    fn the_paired_endpoint_is_task_clustered_and_cannot_be_pooled() {
        // The W06 G7 adversarial fixture: task 1 gains +1.0 over ten trials, nine other
        // tasks each lose 0.2 once. Pooling reads +0.43, clustering reads -0.08.
        let mut ev = evidence();
        ev.pairs = Vec::new();
        for _ in 0..10 {
            ev.pairs.push(TaskPairSample {
                task_id: "task_1".into(),
                incumbent_score: 0.0,
                candidate_score: 1.0,
            });
        }
        for i in 2..=10 {
            ev.pairs.push(TaskPairSample {
                task_id: format!("task_{i}"),
                incumbent_score: 0.2,
                candidate_score: 0.0,
            });
        }
        let got = measure(&ev);
        assert!(
            got.paired.unwrap() < 0.0,
            "the stage reads the task-clustered mean: a loss where pooling reads a gain"
        );
        assert_eq!(got.paired, task_clustered_mean_diff(&ev.pairs));
        assert!(
            naive_pooled_mean_diff(&ev.pairs).unwrap() > 0.0,
            "the pooled reading is the opposite sign, so the stage's endpoint is the one that holds"
        );
    }

    #[test]
    fn the_reading_carries_the_slot_identity_and_the_measured_cost() {
        let mut ev = evidence();
        ev.slot = 2;
        ev.cost = None;
        ev.tokens = None;
        let got = measure(&ev);
        assert_eq!(got.slot, 2);
        assert_eq!(got.component, "prompt");
        assert_eq!(got.components, vec!["prompt".to_string()]);
        assert_eq!(
            (got.cost, got.tokens),
            (None, None),
            "unrecorded usage is unknown, carried as None for the cost rule"
        );
    }
}