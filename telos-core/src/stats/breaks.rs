//! Priced cache breaks (`docs/DIAGNOSTICS.md` §2.5 "Priced break").
//!
//! `break_cost = cost_write(changed_suffix) − cost_read(changed_suffix)` at the
//! *previous* rate version — a counterfactual, labelled
//! [`Provenance::Counterfactual`]. All money is integer micro-USD.
//!
//! **The census is read as a ratio, not as a mean.** [`BreakCensus`] counts and
//! prices every category of one run, and [`BreakCensus::scaling_cost`] reads one
//! category's scaling against another *from the same census*. The two figures
//! were measured by the same run on the same machine, so a machine that is
//! uniformly `k` times slower — or a rate table that is `k` times dearer —
//! cancels in the quotient. A raw mean has no such cancellation: it moves with
//! the machine without the code moving. See
//! `telos-core/src/stats/bench_calibration.rs` for the two constants that
//! do the equivalent job for a figure that is *not* a quotient; neither applies
//! to a ratio, which is dimensionless.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::stats::prefix::Provenance;
use crate::stats::rates::{cost_read, cost_write, RateTable};
use crate::stats::shape::BreakCause;
use crate::stats::StatsError;

/// Every cause, in the normative priority order of `docs/DIAGNOSTICS.md` §2.5.
/// The census seeds all of them so a category that did not occur reads as a
/// measured zero rather than an absent key.
pub const ALL_CAUSES: [BreakCause; 7] = [
    BreakCause::ModelSwitch,
    BreakCause::ToolsChanged,
    BreakCause::SystemChanged,
    BreakCause::InstructionsChanged,
    BreakCause::Compaction,
    BreakCause::RewriteVersionChanged,
    BreakCause::ContentAppended,
];

/// One priced break: cause, the changed suffix, and what preserving the prefix
/// would have saved at the previous rates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PricedBreak {
    pub cause: BreakCause,
    /// Shared prefix length with the previous request.
    pub shared_prefix_len: usize,
    /// Tokens in the suffix that had to be rewritten.
    pub changed_suffix_tokens: i64,
    /// The counterfactual extra cost in micro-USD (write vs read).
    pub cost_micro_usd: i64,
    /// The rate version the counterfactual was priced at.
    pub rate_version: String,
    /// Always `counterfactual` — the label the display must carry.
    pub provenance: Provenance,
    /// What one turn of a preserved prefix would have saved, micro-USD.
    pub per_turn_cache_read_saving_micro_usd: i64,
    /// `ceil(premium / per-turn saving)`; `None` when there is no saving to
    /// amortize against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns_to_amortize: Option<i64>,
}

impl PricedBreak {
    /// The one constructor: price from a rate table and label the
    /// counterfactual.
    pub fn price(
        table: &RateTable,
        cause: BreakCause,
        shared_prefix_len: usize,
        changed_suffix_tokens: i64,
    ) -> Result<Self, StatsError> {
        let write = cost_write(table, changed_suffix_tokens)?;
        let read = cost_read(table, changed_suffix_tokens)?;
        let premium = write - read;
        let saving = read;
        let turns = ceil_div(premium, saving);
        Ok(Self {
            cause,
            shared_prefix_len,
            changed_suffix_tokens,
            cost_micro_usd: premium,
            rate_version: table.version.clone(),
            provenance: Provenance::Counterfactual,
            per_turn_cache_read_saving_micro_usd: saving,
            turns_to_amortize: turns,
        })
    }

    /// "Burned by avoidable breaks": sum only Intent-side causes.
    pub fn is_avoidable(&self) -> bool {
        self.cause.is_intent_side()
    }
}

/// Ceiling division that returns `None` for a non-positive divisor, so a
/// meaningless amortization is absent rather than infinite.
fn ceil_div(num: i64, den: i64) -> Option<i64> {
    if den <= 0 {
        return None;
    }
    let q = num / den;
    let r = num % den;
    if r > 0 {
        Some(q + 1)
    } else {
        Some(q)
    }
}

/// Sum the priced breaks whose cause was an Intent-side change.
pub fn avoidable_break_cost(breaks: &[PricedBreak]) -> i64 {
    breaks
        .iter()
        .filter(|b| b.is_avoidable())
        .map(|b| b.cost_micro_usd)
        .sum()
}

// ══════════════════════════════════════════════════════════════════════
// The per-category census, and the ratio-friendly reading of it
// ══════════════════════════════════════════════════════════════════════

/// One category's scaling against another **in the same run**.
///
/// The quotient is the point: `cost_ppt` divides two figures the same run
/// measured, so a machine or a rate table that scales both leaves `cost_ppt`
/// untouched. Both inputs are carried, so a printed reading shows the figures it
/// divided rather than only the answer — a ratio nobody can audit is the same
/// failure as a mean nobody can re-run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scaling {
    pub numerator: BreakCause,
    pub denominator: BreakCause,
    pub numerator_cost_micro_usd: i64,
    pub denominator_cost_micro_usd: i64,
    /// `numerator / denominator`, in parts per thousand. Integer, like every
    /// other figure on this path.
    pub cost_ppt: i64,
}

impl Scaling {
    /// Whether this run's ratio exceeded a budget expressed the same way — the
    /// same-run form of "did this regress", with no absolute figure to drift.
    pub fn exceeds(&self, budget_ppt: i64) -> bool {
        self.cost_ppt > budget_ppt
    }
}

/// The per-category census of one run: how many breaks landed in each cause and
/// what each category priced at.
///
/// Every cause in [`ALL_CAUSES`] is present in both maps. A cause that did not
/// occur is a **measured zero**, not an absent key, so "zero tools_changed" is
/// visible as a zero instead of reading as "not looked at". The ratio side of
/// this census — the reading that does not drift with the machine — is
/// [`BreakCensus::scaling_cost`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BreakCensus {
    /// Per-cause break count.
    pub count: BTreeMap<BreakCause, u64>,
    /// Per-cause priced cost, micro-USD, summed over that cause's breaks.
    pub cost_micro_usd: BTreeMap<BreakCause, i64>,
    /// The Intent-side total. Equals [`avoidable_break_cost`] on the same slice;
    /// the census carries it so a reader never has to re-derive it from a rate
    /// table to check the two agree.
    pub avoidable_cost_micro_usd: i64,
}

impl BreakCensus {
    /// The census of one run's priced breaks.
    pub fn of(breaks: &[PricedBreak]) -> Self {
        let mut census = Self {
            avoidable_cost_micro_usd: avoidable_break_cost(breaks),
            ..Self::default()
        };
        for cause in ALL_CAUSES {
            census.count.insert(cause, 0);
            census.cost_micro_usd.insert(cause, 0);
        }
        for b in breaks {
            *census.count.entry(b.cause).or_insert(0) += 1;
            let slot = census.cost_micro_usd.entry(b.cause).or_insert(0);
            *slot = slot
                .checked_add(b.cost_micro_usd)
                .expect("i64 micro-USD sum over one run's breaks");
        }
        census
    }

    /// How far `numerator` scaled against `denominator` in this run.
    ///
    /// Both figures come from this one census, so this is the machine-invariant
    /// reading: multiply every cost in the run by `k` and `cost_ppt` does not
    /// move. It is also dimensionless, so neither of the two bench-calibration
    /// constants applies to it — a time scale on a ratio would rescale a number
    /// that had already cancelled the clock.
    ///
    /// `None` when the denominator category priced at zero: there is no ratio
    /// then, and an absent denominator is **unknown, never zero** — returning an
    /// infinite or an arbitrary `k` here would be the one reading in this module
    /// that invents its own baseline. A zero *numerator* is a real measurement
    /// (this category cost nothing this run) and reads as `Some(cost_ppt == 0)`.
    pub fn scaling_cost(&self, numerator: BreakCause, denominator: BreakCause) -> Option<Scaling> {
        let num = *self.cost_micro_usd.get(&numerator)?;
        let den = *self.cost_micro_usd.get(&denominator)?;
        if den <= 0 {
            return None;
        }
        // i128 for the intermediate: the quotient of two i64 micro-USD sums can
        // exceed i64 by orders of magnitude before the /1000, and a wrapped
        // negative `cost_ppt` would read as a regression.
        let ppt = (num as i128) * 1_000 / (den as i128);
        Some(Scaling {
            numerator,
            denominator,
            numerator_cost_micro_usd: num,
            denominator_cost_micro_usd: den,
            cost_ppt: i64::try_from(ppt).unwrap_or(i64::MAX),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> RateTable {
        RateTable {
            version: "v1".into(),
            currency: "USD".into(),
            input: 1_000_000, // $1 / 1M
            output: 2_000_000,
            reasoning: 2_000_000,
            cache_read: 100_000,    // $0.10 / 1M
            cache_write: 1_250_000, // 1.25x write premium
            tiers: vec![],
            effective_from: "2026-09-01".into(),
        }
    }

    #[test]
    fn break_pricing_is_the_write_minus_read_counterfactual() {
        // 1M suffix tokens: write 1_250_000 - read 100_000 = 1_150_000 micro.
        let b = PricedBreak::price(&table(), BreakCause::ToolsChanged, 3, 1_000_000).unwrap();
        assert_eq!(b.cost_micro_usd, 1_150_000);
        assert_eq!(b.per_turn_cache_read_saving_micro_usd, 100_000);
        // 1_150_000 / 100_000 -> 12 turns.
        assert_eq!(b.turns_to_amortize, Some(12));
        assert_eq!(b.provenance, Provenance::Counterfactual);
        assert!(b.is_avoidable());
    }

    #[test]
    fn only_intent_side_causes_are_avoidable() {
        let made = |cause| PricedBreak::price(&table(), cause, 0, 1000).unwrap();
        let breaks = vec![
            made(BreakCause::ToolsChanged),
            made(BreakCause::InstructionsChanged),
            made(BreakCause::ModelSwitch),
            made(BreakCause::Compaction),
        ];
        assert_eq!(
            avoidable_break_cost(&breaks),
            breaks[0].cost_micro_usd + breaks[1].cost_micro_usd
        );
    }

    #[test]
    fn no_saving_means_no_amortization() {
        let mut t = table();
        t.cache_read = 0;
        let b = PricedBreak::price(&t, BreakCause::SystemChanged, 0, 10).unwrap();
        assert_eq!(b.turns_to_amortize, None);
    }

    #[test]
    fn the_census_counts_every_category_and_agrees_with_the_avoidable_total() {
        let made = |cause, tokens| PricedBreak::price(&table(), cause, 0, tokens).unwrap();
        let breaks = vec![
            made(BreakCause::ToolsChanged, 1_000_000),
            made(BreakCause::ToolsChanged, 500_000),
            made(BreakCause::SystemChanged, 1_000_000),
            made(BreakCause::ModelSwitch, 1_000_000),
            made(BreakCause::ContentAppended, 1_000_000),
        ];
        let census = BreakCensus::of(&breaks);

        // Every cause is keyed, so a category that did not occur is a visible
        // zero rather than an absent entry.
        assert_eq!(census.count.len(), ALL_CAUSES.len());
        for cause in ALL_CAUSES {
            assert!(
                census.count.contains_key(&cause),
                "{} uncounted",
                cause.as_str()
            );
            assert!(
                census.cost_micro_usd.contains_key(&cause),
                "{} unpriced",
                cause.as_str()
            );
        }

        assert_eq!(census.count[&BreakCause::ToolsChanged], 2);
        assert_eq!(census.count[&BreakCause::Compaction], 0);
        assert_eq!(
            census.cost_micro_usd[&BreakCause::ToolsChanged],
            1_150_000 + 575_000
        );
        assert_eq!(
            census.avoidable_cost_micro_usd,
            avoidable_break_cost(&breaks),
            "the census total is the avoidable total, not a second derivation"
        );
        // A tail append is priced but never avoidable.
        assert!(census.cost_micro_usd[&BreakCause::ContentAppended] > 0);
        assert_eq!(
            census.avoidable_cost_micro_usd,
            1_150_000 + 575_000 + 1_150_000
        );
    }

    /// **The falsifiable control for the ratio reading.** If
    /// [`BreakCensus::scaling_cost`] returned a raw figure instead of a
    /// quotient, multiplying every break in the run by `k` would move the
    /// reading and this test reddens. A raw mean has exactly that defect, which
    /// is why the census is read as a ratio.
    #[test]
    fn the_scaling_ratio_is_read_from_one_run_so_the_machine_cancels() {
        let made = |cause, tokens| PricedBreak::price(&table(), cause, 0, tokens).unwrap();
        let breaks = vec![
            made(BreakCause::ToolsChanged, 3_000_000),
            made(BreakCause::SystemChanged, 1_000_000),
        ];
        let census = BreakCensus::of(&breaks);

        let slow = census
            .scaling_cost(BreakCause::ToolsChanged, BreakCause::SystemChanged)
            .expect("both categories priced above zero");
        // 3_450_000 / 1_150_000 = 3.0 exactly.
        assert_eq!(slow.cost_ppt, 3_000);
        assert_eq!(slow.numerator_cost_micro_usd, 3_450_000);
        assert_eq!(slow.denominator_cost_micro_usd, 1_150_000);
        assert!(slow.exceeds(2_999), "3.0x is over a 2.999x budget");
        assert!(!slow.exceeds(3_000), "the bound is not strict");

        // Same run, uniformly `k` slower: a cheaper rate table multiplies every
        // cost in the census by the same factor, and the quotient does not move.
        let cheap = RateTable {
            input: 2_000_000,
            output: 4_000_000,
            reasoning: 4_000_000,
            cache_read: 200_000,
            cache_write: 2_500_000,
            ..table()
        };
        let on_a_slower_machine: Vec<PricedBreak> = breaks
            .iter()
            .map(|b| {
                PricedBreak::price(
                    &cheap,
                    b.cause,
                    b.shared_prefix_len,
                    b.changed_suffix_tokens,
                )
                .unwrap()
            })
            .collect();
        let again = BreakCensus::of(&on_a_slower_machine)
            .scaling_cost(BreakCause::ToolsChanged, BreakCause::SystemChanged)
            .expect("both categories priced above zero");
        assert_eq!(again.cost_ppt, slow.cost_ppt, "the machine must cancel");
        assert_eq!(
            again.numerator_cost_micro_usd,
            2 * slow.numerator_cost_micro_usd,
            "and it really was 2x slower, so the control is not vacuous"
        );

        // An absent denominator is unknown, never zero: no ratio, not an
        // invented baseline.
        assert_eq!(
            census.scaling_cost(BreakCause::ToolsChanged, BreakCause::Compaction),
            None
        );
        // A zero numerator is a measurement, and reads as zero.
        assert_eq!(
            census
                .scaling_cost(BreakCause::Compaction, BreakCause::SystemChanged)
                .map(|s| s.cost_ppt),
            Some(0)
        );
    }
}
