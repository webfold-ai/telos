//! W24 — durations, estimates and calibration (`docs/DIAGNOSTICS.md` §2.5).
//!
//! Estimates are optional declarations (`expect_us` on `bash`/`task_start`, or a
//! model-declared estimate); scoring is the log-ratio `ln(actual/predicted)`
//! with `typical_factor = exp(mean_abs_log_err)` and empirical interval
//! coverage. The **counting rule and the unknown exclusion are Aeneas (W24) —
//! owed** (`docs/PROOF.md`; refinement not yet run): integer counts, total over
//! unknowns. The `ln`/`exp` arithmetic is **Named trust** (floats at the edge).
//!
//! **Unknown ≠ zero.** A missing declared estimate or a missing actual MUST NOT
//! contribute `n` or error; when nothing is scored, `typical_factor` is `None`,
//! never `1.0`. `wall_uncertain` intervals form a separate stratum and MUST NOT
//! be scored.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Who declared an estimate (`docs/DIAGNOSTICS.md` §1 `estimate.source`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstimateSource {
    ModelDeclared,
    Heuristic,
}

/// One time estimate declaration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Estimate {
    /// `bash` / `task_start` / a model scope.
    pub scope: String,
    pub subject: String,
    /// The optional declared point estimate; `None` is unknown (not zero).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_us: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lo_us: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hi_us: Option<i64>,
    pub source: EstimateSource,
}

/// One measured actual.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Actual {
    pub subject: String,
    /// `None` is unknown (not zero).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_us: Option<i64>,
    /// True for a cross-boot/offline interval: counted, never scored.
    pub wall_uncertain: bool,
}

/// The integer counting rule (Aeneas W24). Every pair lands in exactly one
/// bucket; `scored` is the only bucket that contributes error.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// Pairs with a usable prediction and a measured, positive actual.
    pub scored: u64,
    /// Missing (or invalid) estimate/actual: excluded, never scored as zero.
    /// A non-positive *prediction* is invalid and lands here.
    pub unknown: u64,
    /// `wall_uncertain` pairs: a separate stratum, never scored.
    pub wall_uncertain: u64,
    /// Measured but not log-scorable: a positive prediction with a non-positive
    /// *actual* (`ln` is undefined), so it is neither scored nor unknown.
    pub degenerate: u64,
    /// Pairs with both interval bounds and a measured actual.
    pub intervals: u64,
    /// Intervals whose actual fell inside `[lo, hi]`.
    pub covered: u64,
}

/// The calibration report. `None` means unknown (no scored sample), never zero.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    pub counts: Counts,
    pub mean_abs_log_err: Option<f64>,
    pub typical_factor: Option<f64>,
    pub coverage: Option<f64>,
}

/// Stratum key: wall-derived intervals MUST NOT mix with monotonic ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stratum {
    Monotonic,
    WallUncertain,
}

/// Count one stratum (or all pairs) with the Aeneas counting rule.
pub fn count(pairs: &[(Estimate, Actual)]) -> Counts {
    count_stratum(pairs, None)
}

pub fn count_stratum(pairs: &[(Estimate, Actual)], wall: Option<bool>) -> Counts {
    let mut c = Counts::default();
    for (e, a) in pairs {
        if let Some(want) = wall {
            if a.wall_uncertain != want {
                continue;
            }
        }
        if a.wall_uncertain {
            c.wall_uncertain += 1;
        } else {
            match (e.declared_us, a.elapsed_us) {
                (Some(p), Some(x)) if p > 0 && x > 0 => c.scored += 1,
                (Some(p), Some(_)) if p <= 0 => c.unknown += 1,
                (Some(_), Some(_)) => c.degenerate += 1,
                _ => c.unknown += 1,
            }
        }
        if !a.wall_uncertain {
            if let (Some(lo), Some(hi), Some(x)) = (e.lo_us, e.hi_us, a.elapsed_us) {
                c.intervals += 1;
                if lo <= x && x <= hi {
                    c.covered += 1;
                }
            }
        }
    }
    c
}

/// Score one stratum. `ln`/`exp` — Named trust, floats at the edge only.
pub fn calibrate(pairs: &[(Estimate, Actual)]) -> Calibration {
    score(pairs, None)
}

/// The two disjoint strata (`docs/DIAGNOSTICS.md` §2.5).
pub fn calibrate_strata(pairs: &[(Estimate, Actual)]) -> BTreeMap<Stratum, Calibration> {
    let mut map = BTreeMap::new();
    map.insert(Stratum::Monotonic, score(pairs, Some(false)));
    map.insert(Stratum::WallUncertain, score(pairs, Some(true)));
    map
}

fn score(pairs: &[(Estimate, Actual)], wall: Option<bool>) -> Calibration {
    let counts = count_stratum(pairs, wall);
    let mut sum = 0.0f64;
    let mut n = 0u64;
    for (e, a) in pairs {
        if let Some(want) = wall {
            if a.wall_uncertain != want {
                continue;
            }
        }
        // A wall-uncertain interval is NEVER scored.
        if a.wall_uncertain {
            continue;
        }
        if let (Some(p), Some(x)) = (e.declared_us, a.elapsed_us) {
            if p > 0 && x > 0 {
                sum += ((x as f64) / (p as f64)).ln().abs();
                n += 1;
            }
        }
    }
    let mean_abs_log_err = if n > 0 { Some(sum / n as f64) } else { None };
    let typical_factor = mean_abs_log_err.map(f64::exp);
    let coverage = if counts.intervals > 0 {
        Some(counts.covered as f64 / counts.intervals as f64)
    } else {
        None
    };
    Calibration {
        counts,
        mean_abs_log_err,
        typical_factor,
        coverage,
    }
}

// ═══════════════════════════════════════════════
// W24 T6 — deterministic `durations`/`estimates` rebuild
// ═══════════════════════════════════════════════

/// One raw duration observation (`docs/DIAGNOSTICS.md` §2.5 `durations`).
/// `duration_us` is `None` when unknown; `wall_unix_ms` is carried so a test can
/// prove it does not enter the aggregate key and MUST NOT be used to rebuild.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DurationEvent {
    pub subject_kind: String,
    pub subject_key: String,
    pub model: String,
    pub outcome_class: String,
    pub duration_us: Option<i64>,
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall_unix_ms: Option<i64>,
}

/// The aggregate key. It contains NO wall clock and no map-iteration order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DurationKey {
    pub subject_kind: String,
    pub subject_key: String,
    pub model: String,
    pub outcome_class: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DurationAgg {
    pub n: u64,
    pub sum_us: i64,
    pub sumsq_us2: i128,
    pub last_us: Option<i64>,
    pub last_seq: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DurationRow {
    #[serde(flatten)]
    pub key: DurationKey,
    #[serde(flatten)]
    pub agg: DurationAgg,
}

/// The `durations` table, ordered by key (BTreeMap order — deterministic).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Durations {
    pub rows: Vec<DurationRow>,
}

fn duration_key(e: &DurationEvent) -> DurationKey {
    DurationKey {
        subject_kind: e.subject_kind.clone(),
        subject_key: e.subject_key.clone(),
        model: e.model.clone(),
        outcome_class: e.outcome_class.clone(),
    }
}

/// Rebuild the `durations` table from raw events. A `None` duration is unknown
/// and contributes no `n` (unknown ≠ zero, `docs/DIAGNOSTICS.md` §2.5).
pub fn rebuild_durations(events: &[DurationEvent]) -> Durations {
    let mut map: BTreeMap<DurationKey, DurationAgg> = BTreeMap::new();
    for e in events {
        let Some(d) = e.duration_us else {
            continue;
        };
        if d < 0 {
            continue;
        }
        let agg = map.entry(duration_key(e)).or_default();
        agg.n += 1;
        agg.sum_us = agg.sum_us.saturating_add(d);
        agg.sumsq_us2 += (d as i128) * (d as i128);
        // Order-stable tie rule: the record with the greatest `seq` wins; on an
        // equal `seq`, the greater duration wins. Neither depends on input or
        // map iteration order.
        let wins = agg.n == 1
            || e.seq > agg.last_seq
            || (e.seq == agg.last_seq && agg.last_us.is_none_or(|last| d > last));
        if wins {
            agg.last_seq = e.seq;
            agg.last_us = Some(d);
        }
    }
    Durations {
        rows: map
            .into_iter()
            .map(|(key, agg)| DurationRow { key, agg })
            .collect(),
    }
}

/// Serialized rebuild — two calls over the same raw set are byte-identical.
pub fn durations_json(events: &[DurationEvent]) -> Result<String, serde_json::Error> {
    serde_json::to_string(&rebuild_durations(events))
}

/// One estimate aggregate row; keys carry no wall clock.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EstimateKey {
    pub scope: String,
    pub subject: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EstimateRow {
    #[serde(flatten)]
    pub key: EstimateKey,
    pub counts: Counts,
    pub typical_factor: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Estimates {
    pub rows: Vec<EstimateRow>,
}

/// Rebuild the `estimates` table. Wall-uncertain pairs stay in their own stratum
/// inside `counts` and are never scored.
pub fn rebuild_estimates(pairs: &[(Estimate, Actual)]) -> Estimates {
    let mut map: BTreeMap<EstimateKey, Vec<(Estimate, Actual)>> = BTreeMap::new();
    for (e, a) in pairs {
        map.entry(EstimateKey {
            scope: e.scope.clone(),
            subject: e.subject.clone(),
        })
        .or_default()
        .push((e.clone(), a.clone()));
    }
    Estimates {
        rows: map
            .into_iter()
            .map(|(key, group)| {
                let cal = calibrate(&group);
                EstimateRow {
                    key,
                    counts: cal.counts,
                    typical_factor: cal.typical_factor,
                }
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn est(subject: &str, declared_us: Option<i64>, lo: Option<i64>, hi: Option<i64>) -> Estimate {
        Estimate {
            scope: "task_start".into(),
            subject: subject.into(),
            declared_us,
            lo_us: lo,
            hi_us: hi,
            source: EstimateSource::Heuristic,
        }
    }

    fn act(subject: &str, elapsed_us: Option<i64>) -> Actual {
        Actual {
            subject: subject.into(),
            elapsed_us,
            wall_uncertain: false,
        }
    }

    /// C-T3 — a seeded estimator that never declares MUST NOT score a zero
    /// error; it is excluded from `n` and leaves `typical_factor` unknown.
    #[test]
    fn unknown_estimate_is_not_zero_error() {
        let pairs = vec![
            (
                est("never-declares", None, None, None),
                act("never-declares", Some(5_000)),
            ),
            (
                est("declares", Some(1_000), None, None),
                act("declares", Some(2_000)),
            ),
        ];
        let c = count(&pairs);
        assert_eq!(c.scored, 1, "only the declared estimate scores");
        assert_eq!(c.unknown, 1);
        let cal = calibrate(&pairs);
        // mean over the one scored pair: |ln(2000/1000)| = ln 2.
        let mean = cal.mean_abs_log_err.expect("one scored sample");
        assert!((mean - std::f64::consts::LN_2).abs() < 1e-12, "{mean}");
        // The unknown pair did NOT pull the mean toward zero.
        assert!(mean > 0.69 && mean < 0.70, "{mean}");
    }

    #[test]
    fn nothing_scored_is_unknown_not_one() {
        let pairs = vec![(est("a", None, None, None), act("a", None))];
        let cal = calibrate(&pairs);
        assert_eq!(cal.counts.scored, 0);
        assert_eq!(cal.typical_factor, None, "unknown, never 1.0");
        assert_eq!(cal.coverage, None);
    }

    #[test]
    fn wall_uncertain_is_a_separate_unscored_stratum() {
        let mut uncertain = act("resumed", Some(4_000_000));
        uncertain.wall_uncertain = true;
        let pairs = vec![
            (est("resumed", Some(5_000), None, None), uncertain),
            (
                est("fresh", Some(1_000), None, None),
                act("fresh", Some(1_000)),
            ),
        ];
        let strata = calibrate_strata(&pairs);
        let mono = strata.get(&Stratum::Monotonic).expect("monotonic");
        assert_eq!(mono.counts.scored, 1);
        assert_eq!(mono.typical_factor, Some(1.0));
        let wall = strata.get(&Stratum::WallUncertain).expect("wall");
        assert_eq!(wall.counts.scored, 0, "wall-uncertain MUST NOT be scored");
        assert_eq!(wall.counts.wall_uncertain, 1);
        assert_eq!(wall.typical_factor, None);
    }

    #[test]
    fn interval_coverage_is_empirical() {
        let pairs = vec![
            (
                est("in", Some(150), Some(100), Some(200)),
                act("in", Some(150)),
            ),
            (
                est("out", Some(150), Some(100), Some(200)),
                act("out", Some(250)),
            ),
        ];
        let cal = calibrate(&pairs);
        assert_eq!(cal.counts.intervals, 2);
        assert_eq!(cal.counts.covered, 1);
        assert_eq!(cal.coverage, Some(0.5));
    }

    #[test]
    fn typical_factor_is_exp_of_mean_abs_log_err() {
        let pairs = vec![
            (
                est("double", Some(1_000), None, None),
                act("double", Some(2_000)),
            ),
            (
                est("exact", Some(1_000), None, None),
                act("exact", Some(1_000)),
            ),
        ];
        let cal = calibrate(&pairs);
        let expected = (std::f64::consts::LN_2 / 2.0).exp();
        assert!((cal.typical_factor.expect("scored") - expected).abs() < 1e-12);
    }

    fn dev(
        kind: &str,
        key: &str,
        model: &str,
        outcome: &str,
        duration_us: Option<i64>,
        seq: u64,
        wall: Option<i64>,
    ) -> DurationEvent {
        DurationEvent {
            subject_kind: kind.into(),
            subject_key: key.into(),
            model: model.into(),
            outcome_class: outcome.into(),
            duration_us,
            seq,
            wall_unix_ms: wall,
        }
    }

    /// C-T5 — the aggregate key MUST NOT contain wall clock; wall is carried on
    /// the raw event only.
    #[test]
    fn aggregate_keys_exclude_wall_clock() {
        let events = vec![
            dev("tool", "bash", "m", "ok", Some(1_000), 1, Some(111)),
            dev("tool", "bash", "m", "ok", Some(3_000), 2, Some(999)),
        ];
        let json = durations_json(&events).expect("serialize");
        assert!(
            !json.contains("111"),
            "wall clock leaked into output: {json}"
        );
        assert!(
            !json.contains("999"),
            "wall clock leaked into output: {json}"
        );
        let d = rebuild_durations(&events);
        assert_eq!(d.rows.len(), 1);
        assert_eq!(d.rows[0].agg.n, 2);
        assert_eq!(d.rows[0].agg.sum_us, 4_000);
        assert_eq!(d.rows[0].agg.last_us, Some(3_000));
    }

    /// C-T5 — two rebuilds from any input order are byte-identical (no map
    /// iteration order in the output).
    #[test]
    fn rebuild_is_byte_identical_across_input_orders() {
        let mut events = vec![
            dev("tool", "bash", "m", "ok", Some(1_000), 0, Some(1)),
            dev("tool", "read", "m", "ok", Some(2_000), 1, Some(2)),
            dev("task", "t-1", "m", "completed", Some(3_000), 2, Some(3)),
            dev("tool", "bash", "n", "error", Some(4_000), 3, Some(4)),
        ];
        let forward = durations_json(&events).expect("serialize");
        events.reverse();
        let backward = durations_json(&events).expect("serialize");
        assert_eq!(
            forward, backward,
            "rebuild depends on input/iteration order"
        );
        // Rebuilding the same order twice is also identical.
        assert_eq!(
            durations_json(&events).expect("serialize"),
            durations_json(&events).expect("serialize")
        );
    }

    /// Equal `seq` values MUST NOT make `last_us` depend on input order: the
    /// greater duration is the declared, order-stable tie winner.
    #[test]
    fn equal_seq_tie_break_is_order_stable() {
        let a = dev("tool", "bash", "m", "ok", Some(100), 7, None);
        let b = dev("tool", "bash", "m", "ok", Some(300), 7, None);
        let forward = rebuild_durations(&[a.clone(), b.clone()]);
        let backward = rebuild_durations(&[b, a]);
        assert_eq!(
            forward.rows[0].agg.last_us,
            Some(300),
            "greater duration wins"
        );
        assert_eq!(
            serde_json::to_string(&forward).unwrap(),
            serde_json::to_string(&backward).unwrap(),
            "tie result MUST be independent of input order"
        );
    }

    #[test]
    fn unknown_duration_is_not_zero() {
        let events = vec![dev("tool", "bash", "m", "ok", None, 0, Some(1))];
        let d = rebuild_durations(&events);
        assert!(
            d.rows.is_empty(),
            "unknown duration MUST NOT create a 0 row"
        );
    }

    #[test]
    fn estimates_rebuild_is_deterministic() {
        let pairs = vec![
            (est("t-1", Some(1_000), None, None), act("t-1", Some(2_000))),
            (est("t-2", None, None, None), act("t-2", Some(500))),
        ];
        let forward = serde_json::to_string(&rebuild_estimates(&pairs)).expect("serialize");
        let mut rev = pairs.clone();
        rev.reverse();
        let backward = serde_json::to_string(&rebuild_estimates(&rev)).expect("serialize");
        assert_eq!(forward, backward);
    }
}
