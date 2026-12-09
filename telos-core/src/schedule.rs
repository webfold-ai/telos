//! Annealed L0 edit budget, Eq. (anneal):
//!
//! ```text
//!     b_t = ceil( b_min + (b_max - b_min) * 1/2 (1 + cos(pi t / T)) ),  t = 0..T-1
//! ```
//!
//! The cosine is float-based and lives at the **encoding boundary** (`raw_budget`);
//! the frozen decision core is `cores::schedule::{budget_at, clamp_budget}`, which
//! clamps the integer table into `[b_min, b_max]` (`docs/PROOF.md` W15-T2).

use crate::cores::schedule as budget;

/// `b_t` for round `t` (0-indexed) of a `T`-round run. Mirrors `rrsi/schedule.py`.
pub fn edit_budget(t: usize, big_t: usize, b_min: usize, b_max: usize) -> usize {
    if big_t == 0 {
        return b_max;
    }
    let raw = raw_budget(t, big_t, b_min, b_max);
    if b_min <= b_max {
        budget::clamp_budget(raw, b_min as i64, b_max as i64) as usize
    } else {
        // Documented precondition is `b_min <= b_max`; preserve the old value on
        // an inverted band rather than silently reordering it.
        raw as usize
    }
}

/// The float cosine generator (`rrsi/schedule.py`), quantized to an integer.
/// This is the encoding boundary: no `f64` enters the fragment cores.
pub fn raw_budget(t: usize, big_t: usize, b_min: usize, b_max: usize) -> i64 {
    if big_t == 0 {
        return b_max as i64;
    }
    let t = t.min(big_t) as f64;
    let v = b_min as f64
        + (b_max as f64 - b_min as f64)
            * 0.5
            * (1.0 + (std::f64::consts::PI * t / big_t as f64).cos());
    // Guard against 1.0000000002 -> 2 from floating error at t = T.
    (round9(v)).ceil() as i64
}

pub fn budget_table(big_t: usize, b_min: usize, b_max: usize) -> Vec<usize> {
    let raw: Vec<i64> = (0..big_t)
        .map(|t| raw_budget(t, big_t, b_min, b_max))
        .collect();
    (0..big_t)
        .map(|t| budget::clamp_budget(raw[t], b_min as i64, b_max as i64) as usize)
        .collect()
}

fn round9(v: f64) -> f64 {
    (v * 1e9).round() / 1e9
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_match_the_reference() {
        // From rrsi/schedule.py: T=20 ends at 2 (b_min is only reached at t=T), T=3 is [4,4,2].
        assert_eq!(edit_budget(0, 20, 1, 4), 4);
        assert_eq!(edit_budget(19, 20, 1, 4), 2);
        assert_eq!(budget_table(3, 1, 4), vec![4, 4, 2]);
    }

    #[test]
    fn zero_horizon_is_b_max() {
        assert_eq!(edit_budget(0, 0, 1, 3), 3);
    }

    #[test]
    fn the_clamped_budget_stays_in_the_band_and_is_monotone() {
        // T2 acceptance: b_min <= b_t <= b_max and monotonicity where specified.
        for b_min in 0..4usize {
            for b_max in b_min..6usize {
                let table = budget_table(20, b_min, b_max);
                assert!(table.iter().all(|b| (b_min..=b_max).contains(b)));
                for w in table.windows(2) {
                    assert!(w[0] >= w[1], "the anneal budget is non-increasing");
                }
            }
        }
        // Out-of-band raws saturate and stay ordered (the clamp's own fixture).
        assert_eq!(budget::clamp_budget(-5, 1, 4), 1);
        assert_eq!(budget::clamp_budget(9, 1, 4), 4);
        assert!(budget::clamp_budget(-5, 1, 4) <= budget::clamp_budget(0, 1, 4));
        assert!(budget::clamp_budget(0, 1, 4) <= budget::clamp_budget(9, 1, 4));
    }

    #[test]
    fn clamp_saturates_outside_the_band() {
        assert_eq!(budget::clamp_budget(-5, 1, 4), 1);
        assert_eq!(budget::clamp_budget(9, 1, 4), 4);
        assert_eq!(budget::clamp_budget(3, 1, 4), 3);
    }

    #[test]
    fn the_table_lookup_selects_then_clamps() {
        // T2: the boundary selects the entry (t clamped to the last round) and the
        // fragment clamps it into the band.
        let table = budget_table(20, 1, 4);
        assert_eq!(table[0], 4);
        assert_eq!(table[19], 2);
        assert!(table.iter().all(|b| (1..=4).contains(b)));
    }

    #[test]
    fn raw_boundary_is_the_old_behaviour_without_the_clamp() {
        // The encoding boundary keeps the reference's float value; the core only
        // clamps. On the valid band the two agree.
        for t in 0..20usize {
            assert_eq!(
                edit_budget(t, 20, 1, 4),
                budget::clamp_budget(raw_budget(t, 20, 1, 4), 1, 4) as usize
            );
        }
    }
}

#[cfg(test)]
mod w15_boundary_tests {
    use super::*;

    #[test]
    fn raw_boundary_is_monotone_and_saturating() {
        let (b_min, b_max, big_t) = (1usize, 4usize, 20usize);
        let mut prev = raw_budget(0, big_t, b_min, b_max);
        assert_eq!(prev, b_max as i64, "raw table starts at b_max");
        for t in 1..big_t {
            let cur = raw_budget(t, big_t, b_min, b_max);
            assert!(cur <= prev, "raw table MUST be non-increasing");
            assert!(
                (b_min as i64) <= cur && cur <= (b_max as i64),
                "raw value MUST stay in the band"
            );
            prev = cur;
        }
        assert_eq!(raw_budget(big_t, big_t, b_min, b_max), b_min as i64);
        assert_eq!(raw_budget(usize::MAX, big_t, b_min, b_max), b_min as i64);
    }

    #[test]
    fn edit_budget_agrees_with_the_table_on_the_band() {
        let (b_min, b_max, big_t) = (1usize, 4usize, 20usize);
        let table = budget_table(big_t, b_min, b_max);
        for (t, want) in table.iter().enumerate() {
            assert_eq!(edit_budget(t, big_t, b_min, b_max), *want);
        }
    }
}
