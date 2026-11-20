//! Versioned rate tables and the micro-USD cost engine (`docs/DIAGNOSTICS.md`
//! §2.5 "Cost engine").
//!
//! Money is integer micro-USD (`1 USD = 1_000_000`); the rate JSON carries
//! micro-USD **per 1_000_000 tokens**, matching how providers quote prices, and
//! the cost is a pure integer rational:
//!
//! ```text
//! cost_micro_usd = round( Σ tokens_i * rate_i / 1_000_000 )
//! ```
//!
//! computed in `i128` and rounded half away from zero. There is no `f64` here:
//! the only float in the crate is the **encoding boundary**
//! [`micro_from_decimal_str`], which parses a decimal price string exactly and
//! is property-tested (`0.1 + 0.2 == 0.3` at micro-USD precision).

use std::collections::BTreeMap;

use telos_pure_core::pure_core;
use serde::{Deserialize, Serialize};

use crate::stats::StatsError;

/// Micro-USD per USD. Formatting happens only at the display edge.
pub const MICRO_PER_USD: i64 = 1_000_000;
/// Rate tables quote micro-USD per this many tokens.
pub const RATE_UNIT_TOKENS: i128 = 1_000_000;
/// The five price fields of a table, in the order a sign refusal names them
/// (`artifacts/m1-demo/report.py` `PRICE_FIELDS` carries the same order).
pub const PRICE_FIELDS: [&str; 5] = ["input", "output", "reasoning", "cache_read", "cache_write"];

/// One versioned price table (`rates/<provider>/<model>.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RateTable {
    /// The `rate_version` stamped onto every receipt and response.
    pub version: String,
    /// Base display currency; USD is the base.
    pub currency: String,
    /// Micro-USD per 1M uncached input tokens.
    pub input: i64,
    /// Micro-USD per 1M output tokens.
    pub output: i64,
    /// Micro-USD per 1M reasoning tokens.
    pub reasoning: i64,
    /// Micro-USD per 1M cache-read tokens.
    pub cache_read: i64,
    /// Micro-USD per 1M cache-write tokens.
    pub cache_write: i64,
    /// Whole-request tier select: the last tier whose `over_tokens` is at most
    /// the request's total prompt tokens wins.
    #[serde(default)]
    pub tiers: Vec<Tier>,
    /// ISO-8601 date the version took effect (display only).
    pub effective_from: String,
}

/// A context-size price tier, in the same units as [`RateTable`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    /// Applies when total prompt tokens exceed this value.
    pub over_tokens: i64,
    pub input: i64,
    pub output: i64,
    pub reasoning: i64,
    pub cache_read: i64,
    pub cache_write: i64,
}

/// The rates in force for one request, after tier selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectiveRates {
    pub input: i64,
    pub output: i64,
    pub reasoning: i64,
    pub cache_read: i64,
    pub cache_write: i64,
}

impl RateTable {
    /// Baseline rates, before tier selection.
    pub fn baseline(&self) -> EffectiveRates {
        EffectiveRates {
            input: self.input,
            output: self.output,
            reasoning: self.reasoning,
            cache_read: self.cache_read,
            cache_write: self.cache_write,
        }
    }

    /// Whole-request tier select on total prompt tokens
    /// (`input + cache_read + cache_write`).
    pub fn effective(&self, total_prompt_tokens: i64) -> EffectiveRates {
        let mut chosen = self.baseline();
        for tier in &self.tiers {
            if total_prompt_tokens >= tier.over_tokens {
                chosen = EffectiveRates {
                    input: tier.input,
                    output: tier.output,
                    reasoning: tier.reasoning,
                    cache_read: tier.cache_read,
                    cache_write: tier.cache_write,
                };
            }
        }
        chosen
    }

    /// The first price field below zero, named; a tier's as `tiers[i].<field>`.
    ///
    /// A negative price has no reading: the cost comes out smaller than the turn
    /// it covers and the deficit is invisible in a total, so it is named rather
    /// than clamped or priced. `over_tokens` is a threshold, not a price, and is
    /// not read here. [`RateRegistry::insert`] and [`RateRegistry::load_dir`]
    /// both refuse on a `Some`.
    ///
    /// The naming edge only: the scan itself is [`Self::negative_price`], which
    /// answers in indices and allocates nothing, so a caller that wants the
    /// position rather than the name does not pay for a `String`.
    pub fn negative_price_field(&self) -> Option<String> {
        let (row, field) = self.negative_price()?;
        let name = PRICE_FIELDS[field];
        if row == 0 {
            Some(name.to_string())
        } else {
            Some(format!("tiers[{}].{name}", row - 1))
        }
    }

    /// The first price below zero, as `(row, field)`: `row = 0` is the table's
    /// own five prices and `row = k + 1` is `tiers[k]`; `field` indexes
    /// [`PRICE_FIELDS`], which is the order this scan reads in, so the answer is
    /// the lowest `(row, field)` pair in that order and not merely some
    /// offender. `over_tokens` is a threshold and is not read.
    ///
    /// `None` when every price is at least zero. Two integers out, no `String`,
    /// no allocation and no formatting, so the predicate is integer-only and
    /// [`Self::negative_price_field`] is the display edge above it.
    #[pure_core]
    pub fn negative_price(&self) -> Option<(usize, usize)> {
        for (field, value) in [
            self.input,
            self.output,
            self.reasoning,
            self.cache_read,
            self.cache_write,
        ]
        .iter()
        .enumerate()
        {
            if *value < 0 {
                return Some((0, field));
            }
        }
        for (index, tier) in self.tiers.iter().enumerate() {
            for (field, value) in [
                tier.input,
                tier.output,
                tier.reasoning,
                tier.cache_read,
                tier.cache_write,
            ]
            .iter()
            .enumerate()
            {
                if *value < 0 {
                    return Some((index + 1, field));
                }
            }
        }
        None
    }
}

/// Raw token counts for one response. All fields are disjoint buckets
/// (`docs/DIAGNOSTICS.md` §0 "Disjoint sums").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenCounts {
    /// Uncached input tokens.
    pub input: i64,
    pub output: i64,
    pub reasoning: i64,
    pub cache_read: i64,
    pub cache_write: i64,
}

impl TokenCounts {
    pub fn prompt_total(&self) -> i64 {
        self.input + self.cache_read + self.cache_write
    }
}

/// Round `num / den` half away from zero in `i128`, then narrow to `i64`.
pub fn round_div(num: i128, den: i128) -> Result<i64, StatsError> {
    debug_assert!(den > 0);
    let neg = num < 0;
    let n = num.unsigned_abs();
    let d = den as u128;
    let q = (n + d / 2) / d;
    let signed = if neg {
        i128::try_from(q)
            .map_err(|_| StatsError::CostOverflow)?
            .wrapping_neg()
    } else {
        i128::try_from(q).map_err(|_| StatsError::CostOverflow)?
    };
    i64::try_from(signed).map_err(|_| StatsError::CostOverflow)
}

/// Cost in micro-USD for `tokens` under `table` — a pure integer function.
pub fn cost(table: &RateTable, tokens: &TokenCounts) -> Result<i64, StatsError> {
    let r = table.effective(tokens.prompt_total());
    let num = (tokens.input as i128) * (r.input as i128)
        + (tokens.output as i128) * (r.output as i128)
        + (tokens.reasoning as i128) * (r.reasoning as i128)
        + (tokens.cache_read as i128) * (r.cache_read as i128)
        + (tokens.cache_write as i128) * (r.cache_write as i128);
    round_div(num, RATE_UNIT_TOKENS)
}

/// Cost of only the cache-write tokens (the write premium's numerator).
pub fn cost_write(table: &RateTable, tokens: i64) -> Result<i64, StatsError> {
    round_div(
        (tokens as i128) * (table.baseline().cache_write as i128),
        RATE_UNIT_TOKENS,
    )
}

/// Cost of only the cache-read tokens (the read saving's numerator).
pub fn cost_read(table: &RateTable, tokens: i64) -> Result<i64, StatsError> {
    round_div(
        (tokens as i128) * (table.baseline().cache_read as i128),
        RATE_UNIT_TOKENS,
    )
}

/// Exact micro-USD parse of a decimal string (`"0.1"` → `100_000`). This is
/// the one float-shaped encoding boundary; it never goes through `f64`.
pub fn micro_from_decimal_str(s: &str) -> Result<i64, StatsError> {
    let s = s.trim();
    let (neg, body) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    if body.is_empty() {
        return Err(StatsError::MoneyEncoding(format!("empty value {s:?}")));
    }
    let mut parts = body.splitn(2, '.');
    let int_part = parts.next().unwrap_or("");
    let frac_part = parts.next().unwrap_or("");
    if int_part.is_empty() && frac_part.is_empty() {
        return Err(StatsError::MoneyEncoding(format!("empty value {s:?}")));
    }
    if !int_part.chars().all(|c| c.is_ascii_digit()) {
        return Err(StatsError::MoneyEncoding(format!("bad integer part {s:?}")));
    }
    if !frac_part.chars().all(|c| c.is_ascii_digit()) {
        return Err(StatsError::MoneyEncoding(format!("bad fraction {s:?}")));
    }
    if frac_part.len() > 6 {
        // More precision than micro-USD can represent: refuse rather than
        // round silently.
        return Err(StatsError::MoneyEncoding(format!(
            "{s:?} has sub-micro precision"
        )));
    }
    let int: i128 = if int_part.is_empty() {
        0
    } else {
        int_part
            .parse()
            .map_err(|_| StatsError::MoneyEncoding(format!("integer overflow {s:?}")))?
    };
    let mut frac_digits = frac_part.to_string();
    while frac_digits.len() < 6 {
        frac_digits.push('0');
    }
    let frac: i128 = if frac_digits.is_empty() {
        0
    } else {
        frac_digits
            .parse()
            .map_err(|_| StatsError::MoneyEncoding(format!("fraction overflow {s:?}")))?
    };
    let micro = int
        .checked_mul(MICRO_PER_USD as i128)
        .and_then(|v| v.checked_add(frac))
        .ok_or_else(|| StatsError::MoneyEncoding(format!("overflow {s:?}")))?;
    let signed = if neg { -micro } else { micro };
    i64::try_from(signed).map_err(|_| StatsError::MoneyEncoding(format!("overflow {s:?}")))
}

/// Versioned registry keyed by `(provider, model, version)`.
#[derive(Clone, Debug, Default)]
pub struct RateRegistry {
    tables: BTreeMap<(String, String, String), RateTable>,
}

impl RateRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert one table under `(provider, model, version)`, refusing a table
    /// whose price field is below zero. The programmatic path carries the same
    /// sign refusal as [`RateRegistry::load_dir`]: the loader names the file,
    /// this names the registry key it would have been filed under.
    pub fn insert(
        &mut self,
        provider: &str,
        model: &str,
        table: RateTable,
    ) -> Result<(), StatsError> {
        if let Some(field) = table.negative_price_field() {
            return Err(StatsError::RateTable {
                path: format!("{provider}/{model}/{}", table.version),
                field,
            });
        }
        self.tables.insert(
            (provider.into(), model.into(), table.version.clone()),
            table,
        );
        Ok(())
    }

    pub fn get(&self, provider: &str, model: &str, version: &str) -> Option<&RateTable> {
        self.tables
            .get(&(provider.into(), model.into(), version.into()))
    }

    /// Cost a response, refusing when the version is absent or unknown
    /// (`docs/DIAGNOSTICS.md` §2.5: "a missing `rate_version` MUST refuse").
    pub fn cost(
        &self,
        provider: &str,
        model: &str,
        session: &str,
        turn: u64,
        version: Option<&str>,
        tokens: &TokenCounts,
    ) -> Result<i64, StatsError> {
        let version = version.ok_or_else(|| StatsError::MissingRateVersion {
            session: session.into(),
            turn,
        })?;
        let table = self
            .get(provider, model, version)
            .ok_or_else(|| StatsError::UnknownModel {
                provider: provider.into(),
                model: model.into(),
                version: version.into(),
            })?;
        cost(table, tokens)
    }

    /// Every version known to the registry, sorted — the deterministic
    /// enumeration a rebuild uses.
    pub fn versions(&self) -> Vec<(String, String, String)> {
        self.tables.keys().cloned().collect()
    }

    /// Load `*.json` rate tables from a directory tree (one file per table).
    pub fn load_dir(root: &std::path::Path) -> anyhow::Result<Self> {
        let mut registry = Self::new();
        let mut stack = vec![root.to_path_buf()];
        let mut files = Vec::new();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().and_then(|e| e.to_str()) == Some("json") {
                    files.push(path);
                }
            }
        }
        files.sort();
        for path in files {
            let text = std::fs::read_to_string(&path)?;
            let table: RateTable = serde_json::from_str(&text)
                .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
            if let Some(field) = table.negative_price_field() {
                anyhow::bail!("{}: rate table: negative price for {field}", path.display());
            }
            let rel = path.strip_prefix(root).unwrap_or(&path);
            let mut parts: Vec<String> = rel
                .components()
                .filter_map(|component| match component {
                    std::path::Component::Normal(name) => name.to_str().map(str::to_string),
                    _ => None,
                })
                .collect();
            if parts.len() < 2 {
                anyhow::bail!("{}: expected rates/<provider>/<model>.json", path.display());
            }
            // The provider is the first segment; the model is the remaining segments
            // joined by '/', so a namespaced id
            // (`rates/openrouter/stealth/space-bunny-alpha.json` ->
            // `openrouter/stealth/space-bunny-alpha`) keys the table by the id the
            // events actually carry, not by the file's parent directory.
            let provider = parts.remove(0);
            let last = parts.last_mut().expect("a model segment");
            if let Some(stripped) = last.strip_suffix(".json") {
                *last = stripped.to_string();
            }
            let model = parts.join("/");
            registry.insert(&provider, &model, table)?;
        }
        Ok(registry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> RateTable {
        RateTable {
            version: "ds-2026-09-01".into(),
            currency: "USD".into(),
            input: 140_000,  // $0.14 / 1M
            output: 280_000, // $0.28 / 1M
            reasoning: 280_000,
            cache_read: 14_000, // $0.014 / 1M
            cache_write: 140_000,
            tiers: vec![],
            effective_from: "2026-09-01".into(),
        }
    }

    /// Hand-computed fixture (`docs/DIAGNOSTICS.md` §4 control 1): 1M input at
    /// $0.14 plus 1M output at $0.28 is exactly $0.42.
    #[test]
    fn hand_computed_cost_fixture() {
        let t = table();
        let tokens = TokenCounts {
            input: 1_000_000,
            output: 1_000_000,
            ..Default::default()
        };
        assert_eq!(cost(&t, &tokens).unwrap(), 420_000, "USD micro");
        // Perturbed table ⇒ red: this is the seeded control's anchor.
        let mut perturbed = table();
        perturbed.input = 141_000;
        assert_ne!(cost(&perturbed, &tokens).unwrap(), 420_000);
    }

    /// Cost is the sum of its disjoint buckets; the 0.1 + 0.2 class proves no
    /// f64 is on the path.
    #[test]
    fn cost_is_bucket_additive_and_integer() {
        let t = table();
        let a = TokenCounts {
            input: 3,
            ..Default::default()
        };
        let b = TokenCounts {
            input: 7,
            ..Default::default()
        };
        let both = TokenCounts {
            input: 10,
            ..Default::default()
        };
        assert_eq!(
            cost(&t, &a).unwrap() + cost(&t, &b).unwrap(),
            cost(&t, &both).unwrap()
        );
    }

    #[test]
    fn decimal_encoding_boundary_is_exact() {
        assert_eq!(micro_from_decimal_str("0.1").unwrap(), 100_000);
        assert_eq!(micro_from_decimal_str("0.2").unwrap(), 200_000);
        assert_eq!(micro_from_decimal_str("0.3").unwrap(), 300_000);
        assert_eq!(
            micro_from_decimal_str("0.1").unwrap() + micro_from_decimal_str("0.2").unwrap(),
            micro_from_decimal_str("0.3").unwrap()
        );
        assert_eq!(micro_from_decimal_str("1").unwrap(), 1_000_000);
        assert_eq!(micro_from_decimal_str("1.000001").unwrap(), 1_000_001);
        assert_eq!(micro_from_decimal_str("-2.5").unwrap(), -2_500_000);
        // sub-micro precision refuses rather than silently truncating
        assert!(micro_from_decimal_str("0.0000001").is_err());
        assert!(micro_from_decimal_str("abc").is_err());
    }

    #[test]
    fn tier_select_is_whole_request() {
        let mut t = table();
        t.tiers = vec![Tier {
            over_tokens: 200_000,
            input: 280_000,
            output: 560_000,
            reasoning: 560_000,
            cache_read: 28_000,
            cache_write: 280_000,
        }];
        let small = TokenCounts {
            input: 100_000,
            output: 0,
            ..Default::default()
        };
        let large = TokenCounts {
            input: 200_001,
            output: 0,
            ..Default::default()
        };
        assert_eq!(cost(&t, &small).unwrap(), 14_000);
        assert_eq!(cost(&t, &large).unwrap(), 56_000);
    }

    #[test]
    fn missing_or_unknown_rate_version_refuses() {
        let mut reg = RateRegistry::new();
        reg.insert("deepseek", "deepseek-chat", table())
            .expect("the fixture table carries no negative price");
        let tokens = TokenCounts {
            input: 1,
            ..Default::default()
        };
        assert!(matches!(
            reg.cost("deepseek", "deepseek-chat", "s", 0, None, &tokens),
            Err(StatsError::MissingRateVersion { .. })
        ));
        assert!(matches!(
            reg.cost("deepseek", "deepseek-chat", "s", 0, Some("nope"), &tokens),
            Err(StatsError::UnknownModel { .. })
        ));
        assert!(reg
            .cost(
                "deepseek",
                "deepseek-chat",
                "s",
                0,
                Some("ds-2026-09-01"),
                &tokens
            )
            .is_ok());
    }

    /// A namespaced model id keys by the id the events carry: the provider is the
    /// first segment under the rates root and the model is the remaining segments
    /// joined by '/'. Deriving the provider from the file's parent directory (the
    /// old behaviour) keys this table as provider `stealth`, which no event names,
    /// and reddens the second assertion.
    #[test]
    fn namespaced_model_id_keys_by_the_full_model() {
        let root = std::env::temp_dir().join(format!("intent-rate-ns-{}", std::process::id()));
        let dir = root.join("openrouter").join("stealth");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("space-bunny-alpha.json"), PEAK_ROW).unwrap();
        let reg = RateRegistry::load_dir(&root).expect("namespaced table loads");
        std::fs::remove_dir_all(&root).ok();
        assert!(
            reg.get(
                "openrouter",
                "stealth/space-bunny-alpha",
                "ds-2026-10-04-peak"
            )
            .is_some(),
            "the key is (openrouter, stealth/space-bunny-alpha)"
        );
        assert!(
            reg.get("stealth", "space-bunny-alpha", "ds-2026-10-04-peak")
                .is_none(),
            "the parent directory is not the provider"
        );
    }

    /// A scratch `rates/<provider>/<model>.json` carrying `json`, read by the
    /// loader exactly as a committed table is. `label` keeps two cases in one
    /// test binary off each other's directory.
    fn load_scratch(label: &str, json: &str) -> anyhow::Result<RateRegistry> {
        let root =
            std::env::temp_dir().join(format!("intent-rate-sign-{}-{label}", std::process::id()));
        let dir = root.join("scratch");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("model.json"), json).unwrap();
        let verdict = RateRegistry::load_dir(&root);
        std::fs::remove_dir_all(&root).ok();
        verdict
    }

    /// The peak row both DeepSeek tables carry, verbatim.
    const PEAK_ROW: &str = r#"{
  "version": "ds-2026-10-04-peak",
  "currency": "USD",
  "input": 300000,
  "output": 1200000,
  "reasoning": 1200000,
  "cache_read": 6000,
  "cache_write": 300000,
  "tiers": [],
  "effective_from": "2026-09-10"
}
"#;

    /// The peak row with price `field` set to `value`, so a case can seed any of
    /// the five by name.
    fn peak_table(field: &str, value: i64) -> String {
        let needle = format!("\"{field}\": {}", price_of(field));
        assert!(
            PEAK_ROW.contains(&needle),
            "the peak row carries {field}: {needle}"
        );
        PEAK_ROW.replace(&needle, &format!("\"{field}\": {value}"))
    }

    fn price_of(field: &str) -> i64 {
        match field {
            "input" => 300_000,
            "output" | "reasoning" => 1_200_000,
            "cache_read" => 6_000,
            "cache_write" => 300_000,
            other => panic!("{other} is not a price field"),
        }
    }

    /// The sign defect (`rates/deepseek/README.md`): `input: -300000` used to be
    /// accepted and priced a 1,000,000-input fixture at 1,214,100 instead of
    /// 1,814,700 micro-USD, a silent 600,000 deficit. The loader names the field
    /// now, for each of the five in turn.
    #[test]
    fn negative_price_is_refused_by_name() {
        for field in PRICE_FIELDS {
            let refusal = load_scratch(field, &peak_table(field, -300_000))
                .err()
                .map(|error| format!("{error:#}"))
                .unwrap_or_default();
            assert_eq!(
                refusal.rsplit("rate table: negative price for ").next(),
                Some(field),
                "{field} at -300000 must be refused by name, got {refusal:?}"
            );
        }
        // A tier's price is named with its index, so the offending tier is not a guess.
        let tiered = PEAK_ROW.replace(
            r#""tiers": []"#,
            r#""tiers": [{"over_tokens": 1000, "input": 1, "output": 1, "reasoning": 1, "cache_read": 1, "cache_write": -1}]"#,
        );
        assert!(load_scratch("tier", &tiered).is_err());
        assert_eq!(
            load_scratch("tier", &tiered)
                .err()
                .map(|error| format!("{error:#}"))
                .unwrap_or_default()
                .rsplit("rate table: negative price for ")
                .next(),
            Some("tiers[0].cache_write")
        );
        // The control's other arm: the same path with every sign restored is accepted.
        assert!(load_scratch("restored", PEAK_ROW).is_ok());
    }

    /// The predicate on its own, so the refusal is not the only thing that names
    /// the field, and the order it reads them in is pinned (`PRICE_FIELDS`).
    #[test]
    fn negative_price_field_names_the_first_offender() {
        let mut t = table();
        assert_eq!(t.negative_price_field(), None);
        t.tiers = vec![Tier {
            over_tokens: 200_000,
            input: 280_000,
            output: 560_000,
            reasoning: 560_000,
            cache_read: 28_000,
            cache_write: 280_000,
        }];
        t.tiers.push(Tier {
            over_tokens: -1,
            input: 1,
            output: 1,
            reasoning: 1,
            cache_read: 1,
            cache_write: -7,
        });
        assert_eq!(
            t.negative_price_field().as_deref(),
            Some("tiers[1].cache_write")
        );
        // A threshold is not a price: `over_tokens: -1` alone reads as no offender.
        t.tiers[1].cache_write = 0;
        assert_eq!(t.negative_price_field(), None);
        // `input` precedes `cache_read`, so the earlier field is the one named.
        t.cache_read = -1;
        t.input = -1;
        assert_eq!(t.negative_price_field().as_deref(), Some("input"));
    }

    /// The scan answers in indices; the name is formatted outside it, so the
    /// position of the offender is readable without a `String`. The pairs are
    /// pinned in [`PRICE_FIELDS`] order (`input` 0 … `cache_write` 4) with the
    /// table's own prices on row 0 and `tiers[k]` on row `k + 1`, so reading
    /// the tiers first, or dropping the fifth field from either scan, reddens
    /// this.
    #[test]
    fn negative_price_reports_the_scan_position() {
        let mut t = table();
        assert_eq!(t.negative_price(), None, "no negative price, no offender");
        t.input = -1;
        t.cache_read = -1;
        assert_eq!(t.negative_price(), Some((0, 0)), "`input` is read first");
        t.input = 0;
        assert_eq!(t.negative_price(), Some((0, 3)), "`cache_read` is next");
        t.cache_read = 0;
        // The fifth field is read: only `cache_write` below zero names field 4.
        t.cache_write = -1;
        assert_eq!(t.negative_price(), Some((0, 4)));
        assert_eq!(
            t.negative_price_field().as_deref(),
            Some("cache_write"),
            "the index and the name are one offender"
        );
        // A tier's row is offset by one, and the table's own prices are read
        // before any tier's: `cache_write` on row 0 outranks `input` on row 1.
        t.tiers = vec![Tier {
            over_tokens: 0,
            input: -1,
            output: 0,
            reasoning: 0,
            cache_read: 0,
            cache_write: 0,
        }];
        assert_eq!(t.negative_price(), Some((0, 4)), "row 0 before row 1");
        t.cache_write = 0;
        assert_eq!(t.negative_price(), Some((1, 0)));
        assert_eq!(t.negative_price_field().as_deref(), Some("tiers[0].input"));
        // A threshold is not a price: `over_tokens: -1` alone is no offender.
        t.tiers[0].input = 0;
        t.tiers[0].over_tokens = -1;
        assert_eq!(t.negative_price(), None);
        assert_eq!(t.negative_price_field(), None);
    }

    /// The control for [`RateRegistry::insert`]: the programmatic path refuses
    /// the same table the loader refuses, by the same predicate, and names the
    /// field. The fixture table has no negative price, so the arm that reaches
    /// the store is exercised on every other test; a refusal here cannot be a
    /// broken table.
    #[test]
    fn insert_refuses_a_negative_price_by_name() {
        for field in PRICE_FIELDS {
            let mut reg = RateRegistry::new();
            let mut negative = table();
            match field {
                "input" => negative.input = -1,
                "output" => negative.output = -1,
                "reasoning" => negative.reasoning = -1,
                "cache_read" => negative.cache_read = -1,
                "cache_write" => negative.cache_write = -1,
                other => panic!("{other} is not a price field"),
            }
            let refusal = reg
                .insert("deepseek", "deepseek-chat", negative)
                .expect_err("a negative price is refused");
            let StatsError::RateTable { path, field: named } = &refusal else {
                panic!("the refusal names a table price, got {refusal:?}");
            };
            assert_eq!(*named, field, "the refusal names the offending field");
            assert_eq!(
                refusal.to_string(),
                format!(
                    "deepseek/deepseek-chat/{}: rate table: negative price for {field}",
                    table().version
                ),
                "the refusal names the key it would have been filed under"
            );
            assert!(
                path.starts_with("deepseek/deepseek-chat/"),
                "the key is the registry key, not a guess: {path}"
            );
            assert!(
                reg.get("deepseek", "deepseek-chat", &table().version)
                    .is_none(),
                "a refused table is not stored"
            );
        }
        // A tier's price is named with its index, so the offending tier is not a
        // guess.
        let mut tiered = table();
        tiered.tiers = vec![Tier {
            over_tokens: 1000,
            input: 1,
            output: 1,
            reasoning: 1,
            cache_read: 1,
            cache_write: -1,
        }];
        let mut reg = RateRegistry::new();
        assert_eq!(
            reg.insert("deepseek", "tiered", tiered)
                .expect_err("a tier price is refused"),
            StatsError::RateTable {
                path: "deepseek/tiered/ds-2026-09-01".into(),
                field: "tiers[0].cache_write".into(),
            }
        );
        // The control's other arm: the same path with every sign restored is
        // accepted and the table is priced from the registry.
        let tokens = TokenCounts {
            input: 1_000_000,
            ..Default::default()
        };
        reg.insert("deepseek", "deepseek-chat", table())
            .expect("no sign defect");
        assert_eq!(
            reg.cost(
                "deepseek",
                "deepseek-chat",
                "s",
                0,
                Some("ds-2026-09-01"),
                &tokens
            )
            .expect("priced"),
            140_000,
            "USD micro"
        );
    }

    /// One fixture whose every bucket is a whole number of millions of tokens, so
    /// a one-unit drift in ANY of the five prices moves the total by at least one
    /// micro-USD and the pinned figure cannot hide it.
    fn flash_fixture() -> TokenCounts {
        TokenCounts {
            input: 1_000_000,
            output: 1_000_000,
            reasoning: 1_000_000,
            cache_read: 2_000_000,
            cache_write: 1_000_000,
        }
    }

    /// `deepseek-flash` is the sold SKU and `deepseek-chat` the retired name
    /// billed at the same Flash row, so the two tables MUST price identically:
    /// drift in one is a silently wrong total on whichever name a run used. The
    /// equality and the pinned total are both asserted, so a drift that moved
    /// both files together is caught too.
    #[test]
    fn flash_and_retired_name_price_identically() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../rates");
        let registry = RateRegistry::load_dir(&dir).expect("rates loads");
        let flash = registry
            .get("deepseek", "deepseek-flash", "ds-2026-10-04-peak")
            .expect("the sold SKU has a table");
        let retired = registry
            .get("deepseek", "deepseek-chat", "ds-2026-10-04-peak")
            .expect("the retired name has a table");
        assert_eq!(flash.version, retired.version);
        assert_eq!(flash.currency, retired.currency);
        assert_eq!(flash.effective_from, retired.effective_from);
        assert_eq!(
            flash.baseline(),
            retired.baseline(),
            "the two names carry one price row"
        );
        let fixture = flash_fixture();
        let total = cost(flash, &fixture).unwrap();
        assert_eq!(
            total,
            cost(retired, &fixture).unwrap(),
            "one fixture, one total"
        );
        // Hand-derived from the peak row: 1M x $0.30 + 1M x $1.20 + 1M x $1.20
        // + 2M x $0.006 + 1M x $0.30 = $3.012.
        assert_eq!(total, 3_012_000, "USD micro");
    }
}
