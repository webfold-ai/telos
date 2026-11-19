//! The conservative allocation figure for one unsent request
//! (`docs/waves/w38-provider-enforcement.md` T5) and the cache-savings forecast
//! beside it (T7).
//!
//! Two figures, one frozen card, and they are not interchangeable.
//!
//! - [`allocation_figure`] is what a reservation draws BEFORE the request is
//!   sent. It is priced for a **cache miss**: a prompt token the provider is
//!   expected to serve from cache is charged the full `input` rate, because on a
//!   miss that is what the token costs, and only an expected cache *write* earns
//!   the write premium. It is never below what the same turn costs on a miss,
//!   which is the property "conservative" names.
//! - [`CacheSavingsForecast`] is the read saving that *would* apply at the
//!   recorded rate version, carried beside the charge and never inside it.
//!   [`Provenance::Counterfactual`] labels it, and it is not a member of the type
//!   the debit reads: `Usage` is `Known { requests, input_ktok, output_ktok } |
//!   Unknown` (`telos-runtime/src/budget.rs:133`) and `settle`
//!   (`telos-runtime/src/budget.rs:956`) prices it from the frozen
//!   `RateCard`, whose only members are `per_request`, `per_ktok_in` and
//!   `per_ktok_out`. A forecast has no member to be debited through.
//!
//! Rates are integers per [`RATE_UNIT_TOKENS`] tokens, the composition is summed
//! in `i128` and rounded half away from zero by [`round_div`]. There is no `f64`
//! on this path (`rates.rs`).
//!
//! **Tier selection is not delegated to [`RateTable::effective`].** `effective`
//! (`telos-core/src/stats/rates.rs:91`) overwrites its choice on every
//! matching tier, so it returns the *last* match in list order: reverse one
//! table's `tiers` array and it prices the same request at different rates. A
//! price that depends on the order of the JSON is not conservative under any
//! table ordering. [`select_tier`] scans for the largest `over_tokens` at most the
//! expected total prompt tokens, which is order-independent.

use telos_pure_core::pure_core;
use serde::{Deserialize, Serialize};

use crate::stats::prefix::Provenance;
use crate::stats::rates::{
    cost_read, round_div, EffectiveRates, RateTable, Tier, RATE_UNIT_TOKENS,
};
use crate::stats::StatsError;

/// The prompt of one request as it is expected to arrive, in the disjoint
/// buckets of [`crate::stats::rates::TokenCounts`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpectedPrompt {
    /// Tokens the provider is expected to serve as uncached input.
    pub input_tokens: i64,
    /// Tokens it is expected to serve from its prompt cache.
    pub cache_read_tokens: i64,
    /// Tokens it must write into that cache before it can serve the request.
    pub cache_write_tokens: i64,
}

impl ExpectedPrompt {
    /// The three prompt buckets of a settlement-side [`TokenCounts`], so the
    /// total below has one definition rather than two that can drift.
    ///
    /// [`TokenCounts`]: crate::stats::rates::TokenCounts
    pub fn from_token_counts(tokens: &crate::stats::rates::TokenCounts) -> Self {
        Self {
            input_tokens: tokens.input,
            cache_read_tokens: tokens.cache_read,
            cache_write_tokens: tokens.cache_write,
        }
    }

    /// Total prompt tokens — the tier-select key, and the same
    /// `input + cache_read + cache_write` that
    /// [`TokenCounts::prompt_total`](crate::stats::rates::TokenCounts::prompt_total)
    /// counts. Checked, because the key is an `i64` like the thresholds and a
    /// wrapped sum would select a small tier instead of refusing.
    ///
    /// [`TokenCounts::prompt_total`]: crate::stats::rates::TokenCounts::prompt_total
    pub fn total(&self) -> Option<i64> {
        self.input_tokens
            .checked_add(self.cache_read_tokens)?
            .checked_add(self.cache_write_tokens)
    }

    /// The tokens a cache MISS bills as uncached input: the expected uncached
    /// input plus every token expected from the cache, which a miss re-bills at
    /// the full input rate.
    fn miss_input_tokens(&self) -> i64 {
        // `admissible` has already proved both buckets non-negative, so the sum
        // cannot overflow where `total` did not.
        self.input_tokens + self.cache_read_tokens
    }

    /// Every bucket non-negative and the total an `i64`. A negative count is a
    /// refusal, not a figure that rounds to a cheap one.
    fn admissible(&self) -> Result<(), StatsError> {
        for (name, value) in [
            ("input_tokens", self.input_tokens),
            ("cache_read_tokens", self.cache_read_tokens),
            ("cache_write_tokens", self.cache_write_tokens),
        ] {
            if value < 0 {
                return Err(StatsError::TokenCount(format!("{name} is {value}")));
            }
        }
        if self.total().is_none() {
            return Err(StatsError::CostOverflow);
        }
        Ok(())
    }
}

/// The output and reasoning ceilings declared on a request (T1). No `Default`:
/// a defaulted cap is a cap nobody declared, and T1's zero-bound case is a
/// refusal at the boundary rather than an uncharged turn here.
///
/// `telos-core` sits below `telos-agent` in the dependency order
/// (`telos-runtime/Cargo.toml` lists both), so this carries the same two
/// figures as `telos_agent::providers::RequestBound` without naming that type:
/// `output_tokens` and `reasoning_tokens` field for field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeclaredCaps {
    /// The declared output ceiling, charged in full before the request is sent.
    pub output_tokens: i64,
    /// The declared reasoning ceiling, charged in full. `0` where the route
    /// declares no reasoning budget.
    pub reasoning_tokens: i64,
}

impl DeclaredCaps {
    fn admissible(&self) -> Result<(), StatsError> {
        for (name, value) in [
            ("output_tokens", self.output_tokens),
            ("reasoning_tokens", self.reasoning_tokens),
        ] {
            if value < 0 {
                return Err(StatsError::TokenCount(format!("cap {name} is {value}")));
            }
        }
        Ok(())
    }
}

/// The rates in force for a request of `expected_total_prompt_tokens` tokens:
/// the tier with the largest `over_tokens` at most that total, or the baseline
/// when no tier matches.
///
/// Order-independent by construction — the scan keeps the largest threshold it
/// has seen, so the answer does not depend on where a tier sits in the JSON.
/// Two tiers sharing one `over_tokens` resolve to the first of them in list
/// order; that is a defect in the table rather than a selection rule, and
/// `duplicate_threshold_resolves_to_the_first_in_list_order` pins what it does
/// here rather than leaving it unspecified.
///
/// Cost: O(tiers) threshold comparisons and at most one `Tier` copy, no
/// allocation; the caller's rate figures are in hand when this returns.
#[pure_core]
pub fn select_tier(table: &RateTable, expected_total_prompt_tokens: i64) -> EffectiveRates {
    let mut chosen: Option<&Tier> = None;
    for tier in &table.tiers {
        let larger = match chosen {
            None => true,
            Some(current) => tier.over_tokens > current.over_tokens,
        };
        if larger && tier.over_tokens <= expected_total_prompt_tokens {
            chosen = Some(tier);
        }
    }
    match chosen {
        None => table.baseline(),
        Some(tier) => EffectiveRates {
            input: tier.input,
            output: tier.output,
            reasoning: tier.reasoning,
            cache_read: tier.cache_read,
            cache_write: tier.cache_write,
        },
    }
}

/// The micro-USD a reservation draws for one request that has not been sent,
/// priced for a cache miss at the tier selected for the expected total prompt
/// tokens:
/// `round( ((input + cache_read) * input_rate + cache_write * cache_write_rate
/// + output_cap * output_rate + reasoning_cap * reasoning_rate) / 1e6 )`.
///
/// A cache-read token receives no credit, which is what makes the figure a miss
/// figure rather than a hit figure, and the caps are charged as declared rather
/// than as expected, because the reservation precedes the provider's report.
///
/// Cost: one O(tiers) threshold scan in [`select_tier`] plus four `i128`
/// products and three additions, rounded once by [`round_div`]. Four products,
/// not five: the cache-read term is a sum into the miss bucket rather than a
/// product of its own, so the composition below is what it is sized for.
#[pure_core]
pub fn allocation_figure(
    table: &RateTable,
    prompt: &ExpectedPrompt,
    caps: &DeclaredCaps,
) -> Result<i64, StatsError> {
    prompt.admissible()?;
    caps.admissible()?;
    let total = prompt.total().ok_or(StatsError::CostOverflow)?;
    let rates = select_tier(table, total);
    let num = (prompt.miss_input_tokens() as i128) * (rates.input as i128)
        + (prompt.cache_write_tokens as i128) * (rates.cache_write as i128)
        + (caps.output_tokens as i128) * (rates.output as i128)
        + (caps.reasoning_tokens as i128) * (rates.reasoning as i128);
    round_div(num, RATE_UNIT_TOKENS)
}

/// The read saving that would apply at the recorded rate version — a
/// counterfactual figure carried beside the charge and debited by nothing.
///
/// The saving is [`cost_read`] over the expected cache-read tokens at the
/// `rate_version` this table carries, so it is a property of that pinned table
/// and not of the table current at display time. Note the rate source, which the
/// two named functions fix independently: `cost_read`
/// (`telos-core/src/stats/rates.rs:163`) quotes `baseline().cache_read`,
/// so on a table WITH tiers the forecast and [`allocation_figure`] are quoted at
/// different rates. On a table without tiers they agree exactly, which
/// `forecast_agrees_with_cost_read_without_tiers` pins.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheSavingsForecast {
    /// What the expected cache read would have saved, micro-USD.
    pub micro_usd: i64,
    /// The rate version the counterfactual was priced at.
    pub rate_version: String,
    /// The cache-read tokens it was computed from.
    pub cache_read_tokens: i64,
    /// Always `counterfactual` — the label the display must carry
    /// (`docs/DIAGNOSTICS.md` §0 "Provenance").
    pub provenance: Provenance,
}

impl CacheSavingsForecast {
    /// The one constructor: [`cost_read`] over the expected cache-read tokens at
    /// `table`'s version, labelled counterfactual.
    pub fn price(table: &RateTable, prompt: &ExpectedPrompt) -> Result<Self, StatsError> {
        prompt.admissible()?;
        Ok(Self {
            micro_usd: cost_read(table, prompt.cache_read_tokens)?,
            rate_version: table.version.clone(),
            cache_read_tokens: prompt.cache_read_tokens,
            provenance: Provenance::Counterfactual,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Baseline $0.14/$0.28 per 1M with a 10x-cheaper cache read, and two tiers
    /// whose thresholds are deliberately NOT in ascending list order.
    fn table() -> RateTable {
        RateTable {
            version: "ds-2026-09-01".into(),
            currency: "USD".into(),
            input: 140_000,
            output: 280_000,
            reasoning: 280_000,
            cache_read: 14_000,
            cache_write: 210_000,
            tiers: vec![tier_a(), tier_b()],
            effective_from: "2026-09-01".into(),
        }
    }

    /// `over_tokens` 200_000, the 2x tier.
    fn tier_a() -> Tier {
        Tier {
            over_tokens: 200_000,
            input: 280_000,
            output: 560_000,
            reasoning: 560_000,
            cache_read: 28_000,
            cache_write: 280_000,
        }
    }

    /// `over_tokens` 50_000, the 1.5x tier. Listed second on purpose.
    fn tier_b() -> Tier {
        Tier {
            over_tokens: 50_000,
            input: 210_000,
            output: 420_000,
            reasoning: 420_000,
            cache_read: 21_000,
            cache_write: 210_000,
        }
    }

    fn prompt(input: i64, cache_read: i64, cache_write: i64) -> ExpectedPrompt {
        ExpectedPrompt {
            input_tokens: input,
            cache_read_tokens: cache_read,
            cache_write_tokens: cache_write,
        }
    }

    fn caps(output: i64, reasoning: i64) -> DeclaredCaps {
        DeclaredCaps {
            output_tokens: output,
            reasoning_tokens: reasoning,
        }
    }

    /// Hand-computed: 250_000 uncached input at the 2x tier's $0.28 is
    /// 70_000_000_000, plus 10_000 output at $0.56 is 5_600_000_000; over
    /// 1_000_000 that is exactly 75_600 micro-USD.
    #[test]
    fn allocation_figure_is_the_miss_composition_at_the_selected_tier() {
        let t = table();
        let figure = allocation_figure(&t, &prompt(250_000, 0, 0), &caps(10_000, 0)).unwrap();
        assert_eq!(
            figure, 75_600,
            "250k miss input at 0.28 plus 10k output at 0.56"
        );
    }

    /// A cache-read token is re-billed at the input rate on a miss, so a request
    /// that expects 100_000 of them reserves exactly what the same request costs
    /// when those tokens arrive uncached.
    #[test]
    fn a_cache_read_earns_no_credit_and_a_cache_write_earns_the_premium() {
        let t = table();
        let uncached = allocation_figure(&t, &prompt(300_000, 0, 0), &caps(0, 0)).unwrap();
        let cached = allocation_figure(&t, &prompt(200_000, 100_000, 0), &caps(0, 0)).unwrap();
        assert_eq!(
            uncached, cached,
            "a miss re-bills the expected cache read at the input rate"
        );
        // 300_000 * 0.28 at the 2x tier = 84_000 micro-USD.
        assert_eq!(uncached, 84_000);
        // 100_000 written at the tier's $0.28 write premium = 28_000, on top of
        // 100_000 uncached at $0.28 = 28_000; 56_000 in total.
        let written = allocation_figure(&t, &prompt(100_000, 0, 100_000), &caps(0, 0)).unwrap();
        assert_eq!(written, 56_000, "a write is charged the write premium");
    }

    /// The declared caps are charged as ceilings before the provider reports.
    #[test]
    fn declared_caps_are_charged_as_declared() {
        let t = table();
        let none = allocation_figure(&t, &prompt(250_000, 0, 0), &caps(0, 0)).unwrap();
        let capped = allocation_figure(&t, &prompt(250_000, 0, 0), &caps(10_000, 5_000)).unwrap();
        // 70_000 for the prompt, 5_600 for output, 2_800 for reasoning.
        assert_eq!((none, capped), (70_000, 78_400));
    }

    /// No tier matched (40_000 < 50_000), so the baseline figures apply.
    #[test]
    fn below_every_threshold_the_baseline_is_in_force() {
        let t = table();
        // 40_000 * 0.14 = 5_600 plus 1_000 output at 0.28 = 280.
        assert_eq!(
            allocation_figure(&t, &prompt(40_000, 0, 0), &caps(1_000, 0)).unwrap(),
            5_880
        );
        assert_eq!(
            select_tier(&t, 40_000),
            t.baseline(),
            "no threshold at most 40_000 matches"
        );
        // Exactly at a threshold the tier applies (`<=`, not `<`).
        assert_eq!(select_tier(&t, 50_000).input, tier_b().input);
    }

    /// Leg 3, `ctrl-w38-tier-baseline-above-threshold`. Above a threshold the
    /// figure is the tier's and not the baseline's, and the same table with its
    /// tiers reversed selects the same tier and the same figure.
    ///
    /// `RateTable::effective` fails the second half, which is why this file does
    /// not delegate to it: forward it returns the LAST match in list order
    /// (tier B, 56_700 here) and reversed it returns tier A. Same table, same
    /// request, two figures.
    #[test]
    fn ctrl_w38_tier_baseline_above_threshold() {
        let t = table();
        let expected = 75_600;

        // (a) above the threshold, the tier's rates are in force
        let p = prompt(250_000, 0, 0);
        let declared = caps(10_000, 0);
        assert_eq!(
            allocation_figure(&t, &p, &declared).unwrap(),
            expected,
            "250k prompt is above the 200_000 threshold, so the 2x tier applies"
        );

        // (b) and not the baseline's: the same request against a table with no
        // tier to match is 250_000*0.14 + 10_000*0.28 = 37_800
        let mut untiered = t.clone();
        untiered.tiers = vec![];
        let at_baseline = allocation_figure(&untiered, &p, &declared).unwrap();
        assert_eq!(at_baseline, 37_800);
        assert_ne!(
            allocation_figure(&t, &p, &declared).unwrap(),
            at_baseline,
            "above the threshold the figure is the tier's, not the baseline's"
        );

        // (c) reversing `tiers` changes the answer of `effective` …
        let mut reversed = t.clone();
        reversed.tiers.reverse();
        assert_ne!(
            t.effective(250_000),
            reversed.effective(250_000),
            "effective is last-match-in-list-order, which is why it is not used"
        );
        // … and changes nothing here.
        for table in [&t, &reversed] {
            assert_eq!(
                allocation_figure(table, &prompt(250_000, 0, 0), &caps(10_000, 0)).unwrap(),
                expected,
                "tier selection is order-independent"
            );
            assert_eq!(select_tier(table, 250_000), select_tier(&t, 250_000));
        }
    }

    /// Leg 4, `ctrl-w38-forecast-never-debited`. Two requests of the same total
    /// prompt size, one of them served entirely from cache: the forecast rises
    /// and the reserved charge does not move, because a cache read is credited
    /// nothing by the figure and everything by the forecast.
    #[test]
    fn ctrl_w38_forecast_never_debited() {
        let mut t = table();
        t.tiers = vec![]; // single tier, so only the cache rule can move a figure
        let declared = caps(1_000, 0);

        let miss = prompt(100_000, 0, 0);
        let hit = prompt(0, 100_000, 0);

        let miss_charge = allocation_figure(&t, &miss, &declared).unwrap();
        let hit_charge = allocation_figure(&t, &hit, &declared).unwrap();
        assert_eq!(
            miss_charge, hit_charge,
            "the reserved charge does not move with the cache read"
        );
        assert_eq!(
            miss_charge, 14_280,
            "100k miss input at 0.14 plus 1k output at 0.28"
        );

        let miss_forecast = CacheSavingsForecast::price(&t, &miss).unwrap();
        let hit_forecast = CacheSavingsForecast::price(&t, &hit).unwrap();
        assert_eq!(miss_forecast.micro_usd, 0);
        assert_eq!(hit_forecast.micro_usd, 1_400, "100k read at 0.014 = 1_400");
        assert!(
            hit_forecast.micro_usd > miss_forecast.micro_usd,
            "the forecast rises with the cache read"
        );
        assert_eq!(hit_forecast.provenance, Provenance::Counterfactual);
        assert_eq!(hit_forecast.rate_version, t.version);
    }

    /// The forecast is `cost_read` at the pinned version, which on a table with
    /// no tiers is the same figure `cost_read` computes on its own.
    #[test]
    fn forecast_agrees_with_cost_read_without_tiers() {
        let mut t = table();
        t.tiers = vec![];
        let p = prompt(10_000, 200_000, 0);
        let forecast = CacheSavingsForecast::price(&t, &p).unwrap();
        assert_eq!(forecast.micro_usd, cost_read(&t, 200_000).unwrap());
        assert_eq!(forecast.cache_read_tokens, 200_000);
    }

    /// A negative bucket or cap is refused rather than priced: a negative figure
    /// would round to a charge smaller than the turn it covers.
    #[test]
    fn negative_buckets_and_caps_are_refused_not_priced() {
        let t = table();
        for p in [prompt(-1, 0, 0), prompt(0, -1, 0), prompt(0, 0, -1)] {
            assert!(
                matches!(
                    allocation_figure(&t, &p, &caps(0, 0)),
                    Err(StatsError::TokenCount(_))
                ),
                "{p:?} is refused"
            );
        }
        for c in [caps(-1, 0), caps(0, -1)] {
            assert!(matches!(
                allocation_figure(&t, &prompt(1_000, 0, 0), &c),
                Err(StatsError::TokenCount(_))
            ));
        }
        assert!(matches!(
            CacheSavingsForecast::price(&t, &prompt(0, -1, 0)),
            Err(StatsError::TokenCount(_))
        ));
    }

    /// A bucket sum past `i64` is refused rather than wrapped into a small tier.
    #[test]
    fn an_overflowing_prompt_total_is_refused() {
        let t = table();
        assert!(matches!(
            allocation_figure(&t, &prompt(i64::MAX, 1, 0), &caps(0, 0)),
            Err(StatsError::CostOverflow)
        ));
        assert!(matches!(
            CacheSavingsForecast::price(&t, &prompt(i64::MAX, 1, 0)),
            Err(StatsError::CostOverflow)
        ));
    }

    /// Pins the one residual order dependence: two tiers at one threshold are a
    /// table defect, and the first in list order wins here. A table that carries
    /// distinct thresholds — every table in `rates/` does — is unaffected.
    #[test]
    fn duplicate_threshold_resolves_to_the_first_in_list_order() {
        let mut t = table();
        let tie_b = Tier {
            over_tokens: 200_000,
            ..tier_b()
        };
        t.tiers = vec![tie_b.clone(), tier_a()];
        assert_eq!(
            select_tier(&t, 250_000).input,
            tie_b.input,
            "the first of two tiers at one threshold wins"
        );
        let mut reversed = t.clone();
        reversed.tiers.reverse();
        assert_eq!(
            select_tier(&reversed, 250_000).input,
            tier_a().input,
            "which is the residual: the tie, and only the tie, is order-dependent"
        );
        // Distinct thresholds, any order: the same answer.
        let mut distinct = table();
        distinct.tiers = vec![tier_b(), tier_a()];
        assert_eq!(
            select_tier(&distinct, 250_000),
            select_tier(&table(), 250_000)
        );
    }

    /// The rule itself: the tier with the LARGEST `over_tokens` at most the
    /// expected total, or the baseline when none matches — over all six orders
    /// of three distinct thresholds. Taking the last match in list order (what
    /// `RateTable::effective` does) reddens five of the six; taking the first
    /// match rather than the largest reddens every order whose first entry is
    /// not the largest; ignoring the threshold bound reddens the arms where a
    /// bigger tier sits above the total.
    #[test]
    fn select_tier_takes_the_largest_threshold_at_most_the_total() {
        let three = [tier_a(), tier_b(), tier_c()];
        for (i, j, k) in [
            (0, 1, 2),
            (0, 2, 1),
            (1, 0, 2),
            (1, 2, 0),
            (2, 0, 1),
            (2, 1, 0),
        ] {
            let mut t = table();
            t.tiers = vec![three[i].clone(), three[j].clone(), three[k].clone()];
            let order = format!("{i}{j}{k}");
            // 250_000 is under `tier_a` (200_000) and `tier_c` (500_000): the
            // largest threshold at most the total wins whatever the order.
            assert_eq!(
                select_tier(&t, 250_000),
                rates_of(&three[0]),
                "order {order}"
            );
            // The bound is inclusive at the threshold …
            assert_eq!(
                select_tier(&t, 200_000),
                rates_of(&three[0]),
                "order {order}"
            );
            assert_eq!(
                select_tier(&t, 199_999),
                rates_of(&three[1]),
                "order {order}"
            );
            assert_eq!(
                select_tier(&t, 50_000),
                rates_of(&three[1]),
                "order {order}"
            );
            assert_eq!(select_tier(&t, 49_999), t.baseline(), "order {order}");
            // … and a threshold above the total is not a match.
            assert_eq!(
                select_tier(&t, 500_000),
                rates_of(&three[2]),
                "order {order}"
            );
        }
    }

    /// The figure is `round_div` of the miss composition at the SELECTED tier,
    /// recomputed here from the same table, over prompts that straddle every
    /// threshold. A figure priced at the baseline, or one crediting the expected
    /// cache read, reddens.
    #[test]
    fn allocation_figure_is_the_round_div_of_the_miss_composition() {
        let t = table();
        for (input, read, write) in [
            (0, 0, 0),
            (1, 0, 0),
            (49_999, 0, 0),
            (50_000, 0, 0),
            (199_999, 0, 0),
            (200_000, 0, 0),
            (250_000, 0, 0),
            (100_000, 100_000, 0),
            (120_000, 30_000, 10_000),
        ] {
            let p = prompt(input, read, write);
            let declared = caps(7_000, 3_000);
            let r = select_tier(&t, input + read + write);
            let num = ((input + read) as i128) * (r.input as i128)
                + (write as i128) * (r.cache_write as i128)
                + (declared.output_tokens as i128) * (r.output as i128)
                + (declared.reasoning_tokens as i128) * (r.reasoning as i128);
            assert_eq!(
                allocation_figure(&t, &p, &declared).unwrap(),
                round_div(num, RATE_UNIT_TOKENS).unwrap(),
                "{input}/{read}/{write} at the selected tier"
            );
        }
    }

    /// `over_tokens` 500_000, above every other threshold: the tier that only
    /// applies to a very large request.
    fn tier_c() -> Tier {
        Tier {
            over_tokens: 500_000,
            input: 420_000,
            output: 840_000,
            reasoning: 840_000,
            cache_read: 42_000,
            cache_write: 420_000,
        }
    }

    /// The rates of one tier, as [`select_tier`] returns them.
    fn rates_of(tier: &Tier) -> EffectiveRates {
        EffectiveRates {
            input: tier.input,
            output: tier.output,
            reasoning: tier.reasoning,
            cache_read: tier.cache_read,
            cache_write: tier.cache_write,
        }
    }
}
