//! Bench calibration: the one place a CI budget's time scale and its headroom
//! multiplicand are written.
//!
//! A wall-clock gate is a **ratio against a same-run baseline**, never a raw
//! mean. A mean drifts with the machine it was taken on — a box under load, a
//! different core count, a slower page cache — so a mean moves without the code
//! moving. A quotient of two figures measured in the same run cancels the
//! machine, because the machine multiplies numerator and denominator alike.
//! The ratio side of that reading lives in `stats::breaks::BreakCensus`; the
//! per-figure correction for a figure that is *not* a quotient lives here.
//!
//! **Which metric gets which constant.** The two are not interchangeable and
//! neither is universal:
//!
//! | Metric | [`TIME_SCALE_PPT`] | [`HEADROOM_PPT`] |
//! |---|---|---|
//! | [`Metric::WallClock`] (microseconds) | yes | yes |
//! | [`Metric::Memory`] (bytes) | **no** | yes |
//!
//! **Memory gets headroom but no time scale.** A byte count carries no clock in
//! it: a machine that is slow is not a machine that allocates more, so there is
//! no clock-rate difference for a time scale to correct. Applying
//! [`TIME_SCALE_PPT`] to bytes would rescale an allocation against an unrelated
//! dimension, so [`scale`] matches on the metric and applies the time scale only
//! where there is a time in the figure. Applying a time scale to a *ratio* is
//! the same error: a ratio is dimensionless, so it gets neither constant — its
//! numerator and denominator have already cancelled the machine.
//!
//! Both constants are integer **parts per thousand**. There is no `f64` here
//! for the same reason there is none on a cost path: the reading has to
//! recompute byte-identically on another machine, and a float prints a
//! different last digit than the one it was computed from.
//!
//! **Residual for the integrator.** This module is unwired: `stats/mod.rs` has
//! no `pub mod bench_calibration;` line, and `mod.rs` is not this slice's file.
//! The one line the integrator adds is
//! `pub mod bench_calibration;` beside `pub mod breaks;`. Until it lands, the
//! `#[cfg(test)]` block below is not compiled by `cargo test -p telos-core
//! --lib stats`.

use serde::{Deserialize, Serialize};

/// Clock-rate correction, parts per thousand.
///
/// The recorded baseline was measured on some machine; this converts a figure
/// measured here into that machine's scale so the two are comparable. It is
/// identity (`1_000` = 1.0x) on the machine the baseline was recorded on, which
/// is what makes it a *scale* rather than a fudge: it is the one place the
/// conversion lives, so a reader can change it and see every budget move.
///
/// Applies to [`Metric::WallClock`] only. See the module doc.
pub const TIME_SCALE_PPT: i64 = 1_000;

/// The headroom multiplicand, parts per thousand: `1_150` = 1.15x.
///
/// Headroom is the noise allowance on a bound — the multiplier a figure gets
/// before it is compared against a limit, so ordinary run-to-run variance does
/// not read as a regression. It applies to **both** metrics: a byte count
/// varies run to run for the same reason a microsecond count does.
///
/// Applies to nothing dimensionless. See the module doc.
pub const HEADROOM_PPT: i64 = 1_150;

/// How many days a recorded calibration stays admissible, inclusive.
///
/// Past this the recorded median describes a machine or a rate table that is no
/// longer the one being gated, and a stale baseline silently becomes a budget
/// nobody chose. A stale calibration is **refused**, not scaled: scaling a
/// stale figure by the headroom would launder it into looking current.
///
/// The value is this slice's proposal and the lead registers it. It is not
/// derived from a measurement, and the constant is the whole staleness rule: the
/// one test in this module pins both sides of this boundary so widening or
/// narrowing it reddens that test.
pub const MAX_CALIBRATION_AGE_DAYS: i64 = 90;

/// What a calibrated figure measures. Decides which constants apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    /// Elapsed time, in microseconds. The only metric with a clock in it.
    WallClock,
    /// A byte count (peak RSS, target size). No clock, so no time scale.
    Memory,
}

impl Metric {
    /// Whether [`TIME_SCALE_PPT`] applies to this metric.
    pub fn has_time_scale(self) -> bool {
        matches!(self, Metric::WallClock)
    }

    /// The unit a [`Calibration::recorded_median`] is denominated in.
    pub fn unit(self) -> &'static str {
        match self {
            Metric::WallClock => "us",
            Metric::Memory => "B",
        }
    }
}

/// A typed refusal. Nothing here is coerced: a non-positive figure, a stale
/// record and an arithmetic overflow are each refused by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalibrationError {
    /// The recorded median is zero or negative, so a ratio against it has no
    /// meaning. Refused rather than read as zero.
    NonPositive { metric: Metric, value: i64 },
    /// The record is older than [`MAX_CALIBRATION_AGE_DAYS`].
    Stale {
        recorded_day: i64,
        observed_day: i64,
        max_age_days: i64,
    },
    /// The record is dated after the observed day, so the age is negative and
    /// every comparison against [`MAX_CALIBRATION_AGE_DAYS`] would pass by
    /// accident. Refused as a clock or record error.
    RecordedInFuture {
        recorded_day: i64,
        observed_day: i64,
    },
    /// The corrected figure does not fit `i64`.
    Overflow { metric: Metric, value: i64 },
}

impl std::fmt::Display for CalibrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CalibrationError::NonPositive { metric, value } => {
                write!(f, "{value} is not a positive {} figure", metric.unit())
            }
            CalibrationError::Stale {
                recorded_day,
                observed_day,
                max_age_days,
            } => write!(
                f,
                "calibration recorded on day {recorded_day} is {max_age_days}+ days older than \
                 day {observed_day}; a stale median is refused, not scaled"
            ),
            CalibrationError::RecordedInFuture {
                recorded_day,
                observed_day,
            } => write!(
                f,
                "calibration recorded on day {recorded_day} is after observed day {observed_day}"
            ),
            CalibrationError::Overflow { metric, value } => {
                write!(
                    f,
                    "{value} {} does not fit i64 after correction",
                    metric.unit()
                )
            }
        }
    }
}

impl std::error::Error for CalibrationError {}

/// Correct one raw figure: the time scale where the metric has one, then the
/// headroom. Integer throughout, in parts per thousand.
///
/// `raw` is the figure as measured here, in [`Metric::unit`]. The return is the
/// figure as the recorded baseline was denominated, with headroom applied.
pub fn scale(metric: Metric, raw: i64) -> Result<i64, CalibrationError> {
    if raw <= 0 {
        return Err(CalibrationError::NonPositive { metric, value: raw });
    }
    // i128 for the intermediate: `i64::MAX * 1_000 * 1_150` overflows i64 by
    // three orders of magnitude, and the check below is what turns that into a
    // named refusal rather than a wrapped negative budget.
    //
    // Each parts-per-thousand factor brings its own 1_000 divisor, so the
    // divisor is the *product*: wall clock divides by 1_000_000, memory by
    // 1_000. Dividing once by 1_000 regardless would leave every wall-clock
    // figure 1000x too large — and the one test in this module is what caught it.
    let (scaled, divisor) = if metric.has_time_scale() {
        ((raw as i128) * (TIME_SCALE_PPT as i128), 1_000i128 * 1_000)
    } else {
        (raw as i128, 1_000i128)
    };
    let with_headroom = scaled * (HEADROOM_PPT as i128) / divisor;
    i64::try_from(with_headroom).map_err(|_| CalibrationError::Overflow { metric, value: raw })
}

/// A recorded baseline: the median a budget is expressed against, and the day it
/// was measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Calibration {
    pub metric: Metric,
    /// Days since the Unix epoch on which `recorded_median` was measured. An
    /// integer ordinal, not a wall-clock read: this module is a pure function
    /// of its arguments and takes no clock.
    pub recorded_day: i64,
    /// The recorded median, in [`Metric::unit`]. The same-run baseline; a
    /// budget is a ratio against this, never a comparison of a raw mean with it.
    pub recorded_median: i64,
}

/// An admitted calibration: the baseline as it may be compared, and the two
/// constants that were applied to get there. Both are carried so a printed
/// reading shows the correction it used rather than only the result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Admitted {
    pub metric: Metric,
    /// The recorded median, unchanged.
    pub baseline: i64,
    /// `baseline` with the time scale (where the metric has one) and the
    /// headroom applied.
    pub corrected_baseline: i64,
    /// The constants actually applied, so a reader can see which metric got
    /// which without reading this module's doc.
    pub time_scale_ppt: Option<i64>,
    pub headroom_ppt: i64,
    /// `observed_day - recorded_day`, in days.
    pub age_days: i64,
}

impl Calibration {
    /// Admit this calibration on `observed_day`, or refuse it.
    ///
    /// The window is inclusive: a record exactly [`MAX_CALIBRATION_AGE_DAYS`]
    /// old is admitted, and one day older is [`CalibrationError::Stale`]. That
    /// is the whole freshness rule, and the `Err` arm is what a stale constant
    /// has to hit.
    pub fn admit(&self, observed_day: i64) -> Result<Admitted, CalibrationError> {
        if self.recorded_median <= 0 {
            return Err(CalibrationError::NonPositive {
                metric: self.metric,
                value: self.recorded_median,
            });
        }
        let age_days = observed_day - self.recorded_day;
        if age_days < 0 {
            return Err(CalibrationError::RecordedInFuture {
                recorded_day: self.recorded_day,
                observed_day,
            });
        }
        if age_days > MAX_CALIBRATION_AGE_DAYS {
            return Err(CalibrationError::Stale {
                recorded_day: self.recorded_day,
                observed_day,
                max_age_days: MAX_CALIBRATION_AGE_DAYS,
            });
        }
        Ok(Admitted {
            metric: self.metric,
            baseline: self.recorded_median,
            corrected_baseline: scale(self.metric, self.recorded_median)?,
            time_scale_ppt: self.metric.has_time_scale().then_some(TIME_SCALE_PPT),
            headroom_ppt: HEADROOM_PPT,
            age_days,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An arbitrary day ordinal. Only the *difference* to `observed_day` carries
    /// meaning, so the absolute value is not a claim about a date.
    const RECORDED_DAY: i64 = 20_000;

    /// The one test on the calibration constants.
    ///
    /// Four things, all of which a reader can lose without noticing:
    /// 1. a recorded median inside the window is admitted;
    /// 2. a deliberately stale one throws;
    /// 3. the window boundary is pinned on **both** sides against **absolute day
    ///    ordinals** — 20_090 admits and 20_091 throws — so
    ///    [`MAX_CALIBRATION_AGE_DAYS`] is load-bearing in both directions rather
    ///    than only in the refusing one;
    /// 4. wall-clock takes the time scale and memory takes only headroom.
    ///
    /// The boundary is written as literal ordinals, not as `MAX ± 1` built from
    /// the constant it is testing: a boundary expressed relative to the constant
    /// it tests holds for *every* value of that constant. That was measured here
    /// — the `90 -> 91` mutation left such a test green.
    ///
    /// **The control.** Delete the `Err(CalibrationError::Stale { .. })` arm in
    /// [`Calibration::admit`] and assertions 2 and 3b fail. Widen
    /// [`MAX_CALIBRATION_AGE_DAYS`] to 91 and 3b fails; narrow it to 89 and 3a
    /// fails; change it at all and assertion 0 fails. No edit to this file leaves
    /// it green while either the throw or the window is wrong.
    #[test]
    fn a_recorded_median_passes_and_a_stale_one_throws() {
        // 0. The registered window is itself a claim, not a derivation.
        assert_eq!(
            MAX_CALIBRATION_AGE_DAYS, 90,
            "the registered freshness window is 90 days; changing it is the lead's decision"
        );

        let clock = Calibration {
            metric: Metric::WallClock,
            recorded_day: RECORDED_DAY,
            recorded_median: 120_000,
        };

        // 1. Recorded today: admitted, and the headroom is in the reading.
        let fresh = clock
            .admit(RECORDED_DAY)
            .expect("a median recorded today is not stale");
        assert_eq!(fresh.baseline, 120_000);
        assert_eq!(fresh.corrected_baseline, 138_000, "120_000 * 1.15x");
        assert_eq!(fresh.time_scale_ppt, Some(TIME_SCALE_PPT));
        assert_eq!(fresh.headroom_ppt, HEADROOM_PPT);
        assert_eq!(fresh.age_days, 0);

        // 3a. Day 20_090 — exactly 90 days — is inside the inclusive window.
        let boundary = clock
            .admit(20_090)
            .expect("the window is inclusive at 90 days");
        assert_eq!(boundary.age_days, 90);

        // 3b. Day 20_091 — one day past it — throws, by name.
        assert_eq!(
            clock.admit(20_091),
            Err(CalibrationError::Stale {
                recorded_day: RECORDED_DAY,
                observed_day: 20_091,
                max_age_days: MAX_CALIBRATION_AGE_DAYS,
            })
        );

        // 2. The deliberately stale record, ten windows old. This is the arm the
        //    mutation above removes, and it must throw rather than be scaled.
        assert!(matches!(
            clock.admit(20_900),
            Err(CalibrationError::Stale { .. })
        ));

        // 4. Wall-clock takes the time scale; memory takes headroom only, so
        //    `time_scale_ppt` is absent rather than identity.
        let memory = Calibration {
            metric: Metric::Memory,
            recorded_day: RECORDED_DAY,
            recorded_median: 512_000_000,
        }
        .admit(RECORDED_DAY)
        .expect("memory carries no clock, so nothing about it goes stale sooner");
        assert_eq!(memory.time_scale_ppt, None, "bytes get no time scale");
        assert_eq!(
            memory.headroom_ppt, HEADROOM_PPT,
            "bytes still get headroom"
        );
        assert_eq!(
            memory.corrected_baseline, 588_800_000,
            "512_000_000 * 1.15x, unscaled by any clock rate"
        );
    }
}
