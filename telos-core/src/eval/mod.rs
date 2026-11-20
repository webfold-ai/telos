//! Pure evaluation cores and harness-effect safeguards (W06).
//!
//! Subsumes the RRSI evaluation protocol under the arXiv:2609.11987 safeguards:
//! - Family-wise delta adjustment `delta_family(m_t, delta_1) = a(m_t) * delta_1`
//! - Treatment exposure tracking (`fired` counts, `unexercised` exclusions)
//! - Two-endpoint grading (`correctness` vs `completion` terminal mix; censoring split)
//! - Missing = 0 with full scheduled denominator (destroyed trials cannot improve S)
//! - Budget-exceeded rounds are report-only and cannot ratchet M_t
//! - Served-model drift pre-flight gate
//! - Cache-inclusive usage composition without double counting
//! - Declared strata and post-hoc partition exclusions
//! - Task-clustered paired significance over naive pooled run-pairs
//! - Claim-level endpoint and usage labelling enforcement

use std::collections::BTreeMap;

use telos_pure_core::pure_core;
use serde::{Deserialize, Serialize};

/// Terminal outcome mix for trial completion (`docs/RECEIPTS.md` `terminal_mix`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Terminal {
    #[default]
    Completed,
    Ceiling,
    AgentError,
    Infra,
}

impl Terminal {
    /// True if the trial was destroyed or crashed by host/infrastructure failure.
    pub fn is_destroyed(&self) -> bool {
        matches!(self, Terminal::Infra)
    }

    /// True if the trial hit a wall-clock or resource ceiling.
    pub fn is_ceiling(&self) -> bool {
        matches!(self, Terminal::Ceiling)
    }
}

/// One evaluation trial sample.
#[derive(Clone, Debug, PartialEq)]
pub struct Trial {
    pub id: String,
    pub stratum: String,
    /// `None` indicates a destroyed or crashed trial (missing = 0).
    pub graded: Option<bool>,
    pub terminal: Terminal,
    pub fired: BTreeMap<String, usize>,
    pub tokens: Option<u64>,
    pub s: f64,
    pub weight: u32,
    /// Fixed-point nanounit score for pure cores (no float in pure_core).
    pub s_fixed: i64,
}

impl Trial {
    /// Construct a trial sample, quantizing `s` into fixed-point nanounits.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<String>,
        stratum: impl Into<String>,
        graded: Option<bool>,
        terminal: Terminal,
        fired: BTreeMap<String, usize>,
        tokens: Option<u64>,
        s: f64,
        weight: u32,
    ) -> Self {
        let s_fixed = if s.is_nan() {
            0
        } else {
            (s * 1_000_000.0).round() as i64
        };
        Self {
            id: id.into(),
            stratum: stratum.into(),
            graded,
            terminal,
            fired,
            tokens,
            s,
            weight,
            s_fixed,
        }
    }
}

/// Distribution moments and aggregates over a set of scheduled trials.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aggregate {
    pub total_trials: usize,
    pub destroyed_trials: usize,
    pub graded_trials: usize,
    pub total_weight: u64,
    pub weighted_sum_fixed: i64,
}

impl Aggregate {
    /// Mean score as a float, computed at the encoding boundary.
    pub fn s(&self) -> f64 {
        if self.total_weight == 0 {
            0.0
        } else {
            (self.weighted_sum_fixed as f64 / self.total_weight as f64) / 1_000_000.0
        }
    }

    /// Fixed-point mean score.
    pub fn mean_fixed(&self) -> i64 {
        if self.total_weight == 0 {
            0
        } else {
            self.weighted_sum_fixed / (self.total_weight as i64)
        }
    }
}

/// Integer family-factor lookup table in permille (x1000).
///
/// Precomputed for small `m` (`a(m) = sqrt(2 ln m)`), clamped to `max_bound`.
/// Monotonically non-decreasing for m >= 1.
#[pure_core]
pub fn family_factor_table(m: u32, max_bound: u32) -> u32 {
    let raw = match m {
        0 | 1 => 1000,
        2 => 1177,
        3 => 1482,
        4 => 1665,
        5 => 1794,
        6 => 1893,
        7 => 1973,
        8 => 2039,
        9 => 2096,
        10 => 2146,
        11 => 2189,
        12 => 2228,
        13 => 2263,
        14 => 2296,
        15 => 2325,
        16 => 2353,
        _ => 2400,
    };
    if max_bound > 0 && raw > max_bound {
        max_bound
    } else {
        raw
    }
}

/// Family-wise delta adjustment: `a(m_t) * delta_1` with `a(m) = sqrt(2 ln m)` for m >= 2.
pub fn delta_family_clamped(m: u32, delta_1: f64, max_quantile: Option<f64>) -> f64 {
    let a = if m <= 1 {
        1.0
    } else {
        (2.0 * (m as f64).ln()).sqrt()
    };
    let hurdle = a * delta_1;
    match max_quantile {
        Some(q) if q > 0.0 => hurdle.min(q),
        _ => hurdle,
    }
}

/// Family-wise delta adjustment for candidate pool size `m`.
pub fn delta_family(m: u32, delta_1: f64) -> f64 {
    delta_family_clamped(m, delta_1, None)
}

/// Pure aggregate core: weighted S, missing = 0 with full denominator.
///
/// Integer/fixed-point moments only; no float inside pure_core.
#[pure_core]
pub fn aggregate(trials: &[Trial]) -> Aggregate {
    let mut total_trials = 0;
    let mut destroyed_trials = 0;
    let mut graded_trials = 0;
    let mut total_weight: u64 = 0;
    let mut weighted_sum_fixed: i64 = 0;

    let mut i = 0;
    while i < trials.len() {
        let t = &trials[i];
        total_trials += 1;
        let w = t.weight as u64;
        total_weight += w;
        if t.graded.is_none() {
            destroyed_trials += 1;
            // Missing = 0: destroyed trial adds 0 to numerator, full weight to denominator.
        } else {
            graded_trials += 1;
            weighted_sum_fixed += (t.weight as i64) * t.s_fixed;
        }
        i += 1;
    }

    Aggregate {
        total_trials,
        destroyed_trials,
        graded_trials,
        total_weight,
        weighted_sum_fixed,
    }
}

/// Terminal outcome counts across trials.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalMix {
    pub completed: usize,
    pub ceiling: usize,
    pub agent_error: usize,
    pub infra: usize,
}

/// Classify terminals across trials.
pub fn classify_terminals(trials: &[Trial]) -> TerminalMix {
    let mut mix = TerminalMix::default();
    for t in trials {
        match t.terminal {
            Terminal::Completed => mix.completed += 1,
            Terminal::Ceiling => mix.ceiling += 1,
            Terminal::AgentError => mix.agent_error += 1,
            Terminal::Infra => mix.infra += 1,
        }
    }
    mix
}

/// Censored trial breakdown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CensoredSplit {
    pub time_censored: usize,
    pub destroyed: usize,
}

/// Classify trials into time-censored (ceiling) vs destroyed (missing).
pub fn classify_censored(trials: &[Trial]) -> CensoredSplit {
    let mut split = CensoredSplit::default();
    for t in trials {
        if t.graded.is_none() {
            split.destroyed += 1;
        } else if t.terminal == Terminal::Ceiling {
            split.time_censored += 1;
        }
    }
    split
}

/// Correctness rate over graded trials only.
pub fn correctness_rate(trials: &[Trial]) -> Option<f64> {
    let mut graded_count = 0;
    let mut passed_count = 0;
    for t in trials {
        if let Some(passed) = t.graded {
            graded_count += 1;
            if passed {
                passed_count += 1;
            }
        }
    }
    if graded_count == 0 {
        None
    } else {
        Some(passed_count as f64 / graded_count as f64)
    }
}

/// Score one trial's correctness; ceiling cancellations with patches are graded by the oracle.
pub fn score_trial_correctness(t: &Trial) -> Option<bool> {
    t.graded
}

/// Return components whose execution count is zero across the round.
pub fn unexercised(fired: &BTreeMap<String, usize>) -> Vec<String> {
    fired
        .iter()
        .filter(|(_, &count)| count == 0)
        .map(|(k, _)| k.clone())
        .collect()
}

/// Admit candidate component edits only if all touched components fired at least once.
pub fn admit_exposure(
    candidate_components: &[String],
    round_fired: &BTreeMap<String, usize>,
) -> Result<(), Vec<String>> {
    let mut unex = Vec::new();
    for comp in candidate_components {
        let count = round_fired.get(comp).copied().unwrap_or(0);
        if count == 0 {
            unex.push(comp.clone());
        }
    }
    if unex.is_empty() {
        Ok(())
    } else {
        Err(unex)
    }
}

/// An evaluation round halted by `eval_budget_exceeded` is report-only and cannot update the ratchet.
pub fn admit_round_ratchet(eval_budget_exceeded: bool, has_winner: bool) -> bool {
    if eval_budget_exceeded {
        return false;
    }
    has_winner
}

/// Pre-flight gate verifying served model identity matches pinned snapshot and route.
pub fn verify_served_model(pinned: &str, served: &str) -> bool {
    let p = pinned.trim();
    let s = served.trim();
    if p.is_empty() || s.is_empty() {
        return false;
    }
    p == s
}

/// Usage semantics capability declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Inclusion {
    CacheInclusive,
    CacheExclusive,
}

/// Error during input token composition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenCompositionError {
    InclusiveUnderflow { raw_in: u64, cache_tokens: u64 },
    Overflow,
}

/// Compose raw input tokens and cache tokens without double counting.
pub fn compose_input_tokens(
    semantics: Inclusion,
    raw_in: u64,
    cache_read: u64,
    cache_write: u64,
) -> Result<u64, TokenCompositionError> {
    let cache_total = cache_read
        .checked_add(cache_write)
        .ok_or(TokenCompositionError::Overflow)?;
    match semantics {
        Inclusion::CacheInclusive => {
            if raw_in < cache_total {
                return Err(TokenCompositionError::InclusiveUnderflow {
                    raw_in,
                    cache_tokens: cache_total,
                });
            }
            Ok(raw_in)
        }
        Inclusion::CacheExclusive => raw_in
            .checked_add(cache_total)
            .ok_or(TokenCompositionError::Overflow),
    }
}

/// Post-hoc stratum partition guard: partitions formed post-hoc must not feed candidate selection.
pub fn admit_partition(declared_before_round: bool, feeds_selection: bool) -> bool {
    if !declared_before_round && feeds_selection {
        return false;
    }
    true
}

/// Paired task sample difference.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskPairSample {
    pub task_id: String,
    pub incumbent_score: f64,
    pub candidate_score: f64,
}

/// Task-clustered mean paired score difference (cluster by task first).
pub fn task_clustered_mean_diff(samples: &[TaskPairSample]) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let mut task_diffs: BTreeMap<String, (f64, usize)> = BTreeMap::new();
    for s in samples {
        let entry = task_diffs.entry(s.task_id.clone()).or_insert((0.0, 0));
        entry.0 += s.candidate_score - s.incumbent_score;
        entry.1 += 1;
    }
    let sum: f64 = task_diffs
        .values()
        .map(|(sum_diff, count)| sum_diff / (*count as f64))
        .sum();
    Some(sum / (task_diffs.len() as f64))
}

/// Naive pooled mean paired score difference across all run pairs.
pub fn naive_pooled_mean_diff(samples: &[TaskPairSample]) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let sum: f64 = samples
        .iter()
        .map(|s| s.candidate_score - s.incumbent_score)
        .sum();
    Some(sum / (samples.len() as f64))
}

/// Significance method declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignificanceMethod {
    TaskClusteredBootstrap,
    NaivePooled,
}

/// Evaluate primary significance; naive pooled run-pairs are refused.
pub fn evaluate_primary_significance(
    samples: &[TaskPairSample],
    use_task_clustering: bool,
) -> Result<f64, &'static str> {
    if !use_task_clustering {
        return Err("naive pooled run-pairs MUST NOT serve as primary significance statement");
    }
    task_clustered_mean_diff(samples).ok_or("no samples")
}

/// Nearest-rank percentile over integer samples, `numerator/denominator` in
/// (0, 1]. Integer arithmetic only, so the summary is exact at every boundary.
///
/// `None` on an empty sample: an absent measurement stays absent and MUST NOT
/// become zero (`docs/TRUST.md` #15, the same rule `telos-core::clock`'s
/// unknown figures follow).
#[pure_core]
pub fn percentile(samples: &[u64], numerator: u32, denominator: u32) -> Option<u64> {
    if samples.is_empty() || denominator == 0 || numerator == 0 || numerator > denominator {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let count = sorted.len() as u64;
    // Nearest rank: the smallest 1-based rank at or above numerator/denominator
    // of the sample count, clamped into range.
    let rank = (numerator as u64 * count)
        .div_ceil(denominator as u64)
        .clamp(1, count);
    Some(sorted[(rank - 1) as usize])
}

/// Median of integer samples; the lower of the two middles for an even count.
/// `None` on an empty sample, for the same reason as [`percentile`].
#[pure_core]
pub fn median(samples: &[u64]) -> Option<u64> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let count = sorted.len();
    let index = if count.is_multiple_of(2) {
        count / 2 - 1
    } else {
        count / 2
    };
    Some(sorted[index])
}

/// Required cost label when ledger-to-bill reconciliation is absent.
pub const OBSERVED_USAGE_LABEL: &str = "observed usage; billed ordering unresolved";

/// Enforce that public claims carry completion endpoints and reconciled cost labelling.
pub fn claim_requires_endpoints(has_completion: bool, cost_label: Option<&str>) -> bool {
    if !has_completion {
        return false;
    }
    match cost_label {
        Some(label) => label.trim() == OBSERVED_USAGE_LABEL,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_w06_c_g1_family_delta() {
        let delta_1 = 0.020;
        assert!((delta_family(1, delta_1) - delta_1).abs() < 1e-9);

        // For m >= 2, delta_family MUST be strictly greater than delta_1.
        let m = 4;
        let delta_f = delta_family(m, delta_1);
        let expected_a = (2.0 * (m as f64).ln()).sqrt();
        assert!(delta_f > delta_1, "hurdle must widen for m >= 2 candidates");
        assert!((delta_f - expected_a * delta_1).abs() < 1e-9);

        // Clamped version respects empirical max-quantile when given.
        let clamped = delta_family_clamped(4, delta_1, Some(0.025));
        assert!((clamped - 0.025).abs() < 1e-9);
    }

    #[test]
    fn ctrl_w06_c_g2_unexercised_edit() {
        let mut fired = BTreeMap::new();
        fired.insert("prompt_cap".to_string(), 0);
        fired.insert("tool_selection".to_string(), 12);

        let unex = unexercised(&fired);
        assert_eq!(unex, vec!["prompt_cap".to_string()]);

        let res = admit_exposure(&["prompt_cap".to_string()], &fired);
        assert_eq!(res, Err(vec!["prompt_cap".to_string()]));

        let res_ok = admit_exposure(&["tool_selection".to_string()], &fired);
        assert!(res_ok.is_ok());
    }

    #[test]
    fn ctrl_w06_c_g3_ceiling_pass() {
        // Ceiling-cancelled run with an oracle-passing patch.
        let trial = Trial::new(
            "t1",
            "default",
            Some(true),
            Terminal::Ceiling,
            BTreeMap::new(),
            Some(100),
            1.0,
            1,
        );

        assert_eq!(score_trial_correctness(&trial), Some(true));

        let mix = classify_terminals(std::slice::from_ref(&trial));
        assert_eq!(mix.ceiling, 1);
        assert_eq!(mix.completed, 0);

        let cens = classify_censored(std::slice::from_ref(&trial));
        assert_eq!(cens.time_censored, 1);
        assert_eq!(cens.destroyed, 0);

        let rate = correctness_rate(&[trial]);
        assert_eq!(rate, Some(1.0));
    }

    #[test]
    fn ctrl_w06_c_g3b_truncated_round_no_ratchet() {
        // Round halted by eval_budget_exceeded MUST NOT update the ratchet M_t.
        assert!(!admit_round_ratchet(true, true));
        assert!(!admit_round_ratchet(true, false));
        assert!(admit_round_ratchet(false, true));
    }

    #[test]
    fn ctrl_w06_c_g4_served_model_drift() {
        let pinned = "claude-3-5-sonnet-20241022";
        assert!(verify_served_model(pinned, "claude-3-5-sonnet-20241022"));
        assert!(!verify_served_model(pinned, "claude-3-5-sonnet-latest"));
        assert!(!verify_served_model(pinned, ""));
    }

    #[test]
    fn ctrl_w06_c_g5_cache_inclusive() {
        // 1000 total input tokens, of which 700 are cache read, 250 cache write.
        // In CacheInclusive, total input tokens is 1000, NOT 1000 + 950 = 1950.
        let composed = compose_input_tokens(Inclusion::CacheInclusive, 1000, 700, 250).unwrap();
        assert_eq!(composed, 1000);

        // Exclusive mode sums them.
        let exclusive = compose_input_tokens(Inclusion::CacheExclusive, 1000, 700, 250).unwrap();
        assert_eq!(exclusive, 1950);

        // Inclusive underflow error if raw < cache total.
        let err = compose_input_tokens(Inclusion::CacheInclusive, 500, 700, 250);
        assert!(matches!(
            err,
            Err(TokenCompositionError::InclusiveUnderflow { .. })
        ));
    }

    #[test]
    fn ctrl_w06_c_g6_post_hoc_partition() {
        // Post-hoc stratum partition MUST NOT feed candidate selection.
        assert!(!admit_partition(false, true));
        // Post-hoc report-only partition is allowed.
        assert!(admit_partition(false, false));
        // Pre-declared partition feeding selection is allowed.
        assert!(admit_partition(true, true));
    }

    #[test]
    fn ctrl_w06_c_g7_task_clustered() {
        // Adversarial fixture: Task 1 has 10 trials with gain +1.0.
        // Tasks 2..10 (9 tasks) have 1 trial each with loss -0.2.
        let mut samples = Vec::new();
        for _ in 0..10 {
            samples.push(TaskPairSample {
                task_id: "task_1".to_string(),
                incumbent_score: 0.0,
                candidate_score: 1.0,
            });
        }
        for i in 2..=10 {
            samples.push(TaskPairSample {
                task_id: format!("task_{i}"),
                incumbent_score: 0.2,
                candidate_score: 0.0,
            });
        }

        // Task-clustered mean: (1.0 + 9 * (-0.2)) / 10 = -0.08 (loss!).
        let clustered = task_clustered_mean_diff(&samples).unwrap();
        assert!(clustered < 0.0);

        // Naive pooled mean: (10 * 1.0 + 9 * (-0.2)) / 19 = +8.2 / 19 = +0.43 (fake gain!).
        let pooled = naive_pooled_mean_diff(&samples).unwrap();
        assert!(pooled > 0.0);

        // Primary significance rejects naive pooling.
        assert!(evaluate_primary_significance(&samples, false).is_err());
        let res = evaluate_primary_significance(&samples, true).unwrap();
        assert_eq!(res, clustered);
    }

    #[test]
    fn ctrl_w06_c_g8_claim_level() {
        assert!(claim_requires_endpoints(true, Some(OBSERVED_USAGE_LABEL)));
        assert!(!claim_requires_endpoints(false, Some(OBSERVED_USAGE_LABEL)));
        assert!(!claim_requires_endpoints(true, None));
        assert!(!claim_requires_endpoints(true, Some("unreconciled")));
    }

    #[test]
    fn aggregate_missing_zero_full_denominator() {
        let t1 = Trial::new(
            "t1",
            "default",
            Some(true),
            Terminal::Completed,
            BTreeMap::new(),
            None,
            1.0,
            1,
        );
        let t2 = Trial::new(
            "t2",
            "default",
            Some(false),
            Terminal::Completed,
            BTreeMap::new(),
            None,
            0.0,
            1,
        );
        // Destroyed trial: graded is None.
        let t3 = Trial::new(
            "t3",
            "default",
            None,
            Terminal::Infra,
            BTreeMap::new(),
            None,
            0.0,
            1,
        );

        let agg = aggregate(&[t1, t2, t3]);
        assert_eq!(agg.total_trials, 3);
        assert_eq!(agg.destroyed_trials, 1);
        assert_eq!(agg.graded_trials, 2);
        assert_eq!(agg.total_weight, 3);
        // S = (1.0 + 0.0 + 0.0) / 3 = 0.333333...
        assert!((agg.s() - (1.0 / 3.0)).abs() < 1e-5);
    }

    #[test]
    fn integer_summaries_refuse_an_empty_sample() {
        // No sample is an absent measurement, never zero.
        assert_eq!(percentile(&[], 90, 100), None);
        assert_eq!(median(&[]), None);
        assert_eq!(percentile(&[7], 0, 100), None);
        assert_eq!(percentile(&[7], 101, 100), None);
        assert_eq!(percentile(&[7], 90, 0), None);
    }

    #[test]
    fn nearest_rank_percentile_and_lower_median() {
        let ten: Vec<u64> = (1..=10).collect();
        // Nearest rank: ceil(0.9 * 10) = 9 -> the 9th smallest sample.
        assert_eq!(percentile(&ten, 90, 100), Some(9));
        assert_eq!(percentile(&ten, 50, 100), Some(5));
        assert_eq!(percentile(&[42], 90, 100), Some(42));
        // Unsorted input sorts first; ties are values, not positions.
        assert_eq!(percentile(&[9, 1, 5, 3, 7], 90, 100), Some(9));
        // Even counts take the lower middle, so the median is always observed.
        assert_eq!(median(&[4, 1, 3, 2]), Some(2));
        assert_eq!(median(&[3, 1, 2]), Some(2));
    }

    /// The two fixtures above are MEAN-BLIND: `median(&[4,1,3,2]) == 2` equals
    /// `floor(mean) == 2`, and so does `median(&[3,1,2]) == 2`, so a mutation
    /// that returned the mean for every percentile and median passes them both.
    /// A tail sample separates the two: with `[1,1,1,10]` the mean is 3 and no
    /// quantile is, and `floor` instead of `div_ceil` puts p90 at rank 3 (1)
    /// rather than rank 4 (10).
    #[test]
    fn a_tail_sample_separates_mean_from_p50_and_p99() {
        let x = [1u64, 1, 1, 10];
        assert_eq!(percentile(&x, 50, 100), Some(1));
        assert_eq!(median(&x), Some(1));
        // Nearest rank: ceil(0.9 * 4) = 4 and ceil(0.99 * 4) = 4, the largest.
        assert_eq!(percentile(&x, 90, 100), Some(10));
        assert_eq!(percentile(&x, 99, 100), Some(10));

        let mean = x.iter().sum::<u64>() / x.len() as u64;
        assert_eq!(mean, 3, "floor(13 / 4)");
        assert_ne!(mean, median(&x).unwrap());
        assert_ne!(mean, percentile(&x, 50, 100).unwrap());
        assert_ne!(mean, percentile(&x, 90, 100).unwrap());
        assert_ne!(mean, percentile(&x, 99, 100).unwrap());
    }
}
