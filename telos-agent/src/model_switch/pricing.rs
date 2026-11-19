//! The priced-break algebra: what broke, what it cost, and the pricers.
//!
//! [`BreakCause`] and [`BreakPrice`] are the labelled counterfactual,
//! [`PriceError`] the typed refusal a construction or an overflow produces, and
//! [`RegistryPricer`] the W20 rate-table pricer behind the real
//! [`super::BreakPricer`] seam. Every public item is re-exported by the parent
//! `model_switch` module, so no path above is changed by the split.

use serde::{Deserialize, Serialize};

use telos_core::memory::events::MemoryUsePrice;
use telos_core::stats::rates::{cost_read, cost_write, RateRegistry, RateTable};

use crate::providers::ModelRef;

use super::BreakPricer;

/// Why a cache prefix broke. W20 owns the full derived classifier
/// (`docs/DIAGNOSTICS.md` §2.5); a model switch is the only cause this wave
/// produces, and it is the classifier's highest-priority cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BreakCause {
    /// The provider/model reference changed.
    ModelSwitch,
}

/// The labelled counterfactual price of one cache break
/// (`docs/DIAGNOSTICS.md` §2.5): `micro_usd = write − read` over the changed
/// suffix at `rate_version`. Every input is stored, so a reader can recompute
/// the number instead of trusting it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BreakPrice {
    pub cause: BreakCause,
    /// Size of the changed suffix, in tokens.
    pub suffix_tokens: u64,
    /// `cost_write(suffix)` in micro-USD integers.
    pub write_micro_usd: i64,
    /// `cost_read(suffix)` in micro-USD integers.
    pub read_micro_usd: i64,
    /// The versioned rate table the two numbers used.
    pub rate_version: String,
}

impl BreakPrice {
    /// The break cost: the write premium minus the read it displaced. Integer
    /// arithmetic only (`docs/DIAGNOSTICS.md` §2.5: never f64).
    pub fn micro_usd(&self) -> i64 {
        self.write_micro_usd - self.read_micro_usd
    }
}
/// A `LocalPricer` construction refusal. The price is the labelled
/// counterfactual `write − read`; a pricer that could price the break negative
/// (or overflow the integer micro-USD domain) is refused at construction, never
/// silently priced (`docs/DIAGNOSTICS.md` §2.5: integer, never a fabricated
/// number, and `unknown != zero` — so a bad rate is an error, not a number).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PriceError {
    /// A rate is negative; micro-USD rates are non-negative.
    NegativeRate { which: &'static str, value: i64 },
    /// `write < read` would make the break price negative.
    RateOrder { write: i64, read: i64 },
    /// `suffix_tokens × rate` does not fit the `i64` micro-USD domain.
    Overflow { suffix_tokens: u64, rate: i64 },
    /// A changed-suffix size the W20 cost engine cannot count: it counts
    /// tokens in `i64`.
    SuffixTokens { suffix_tokens: u64 },
}

impl std::fmt::Display for PriceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PriceError::NegativeRate { which, value } => write!(
                f,
                "price rate `{which}` is negative ({value} micro-USD); rates are non-negative"
            ),
            PriceError::RateOrder { write, read } => write!(
                f,
                "price rate order violates `write >= read` ({write} < {read}); \
                 the break price would be negative"
            ),
            PriceError::Overflow {
                suffix_tokens,
                rate,
            } => write!(
                f,
                "price cost overflows i64: {suffix_tokens} tokens x {rate} micro-USD/1k"
            ),
            PriceError::SuffixTokens { suffix_tokens } => write!(
                f,
                "changed suffix of {suffix_tokens} tokens does not fit the i64 token count"
            ),
        }
    }
}

impl std::error::Error for PriceError {}
/// Environment variable naming the W20 rate-table directory
/// (`rates/<provider>/<model>.json`) a [`RegistryPricer`] is built from.
pub const RATES_DIR_ENV: &str = "INTENT_RATES_DIR";

/// The changed-suffix size [`RegistryPricer`] prices when the call site has no
/// measured prefix length. It is the same 1,000-token span [`super::LocalPricer`]
/// labels, and it is recorded on the event as `suffix_tokens`, so a reader can
/// recompute the price from the record (`docs/DIAGNOSTICS.md` §0.2). W27, which
/// owns the loop's measured prefix length, replaces this with the measurement.
pub const DEFAULT_BREAK_SUFFIX_TOKENS: u64 = 1_000;

/// The W20 rate-table pricer: the real [`BreakPricer`] behind
/// `telos_core::stats::rates::RateRegistry` (the W25 merge point recorded in
/// `docs/waves/w25-closure.md` and `docs/ROADMAP.md` W25 residual).
///
/// Both numbers come from the W20 cost engine — [`cost_write`] and
/// [`cost_read`] over the same table — at the **previous** `rate_version`:
/// the table of the model being switched *away from*, which is the rate the
/// record was written under (`docs/DIAGNOSTICS.md` §2.5). The event's
/// `rate_version` is that table's own `version`, so a switch priced here is
/// stamped with a vendor table version rather than a local label.
///
/// A model with no table in the registry is **not priced** (`None`), never
/// priced zero: unknown ≠ zero. [`RegistryPricer::unpriced`] names the model
/// and the reason so an operator sees why a switch carried no price.
#[derive(Clone, Debug)]
pub struct RegistryPricer {
    registry: RateRegistry,
    /// The `rate_version` to price at. `None` resolves the greatest version the
    /// registry holds for the model, which for ISO-dated versions
    /// (`ds-2026-09-01`) is the latest.
    version: Option<String>,
    suffix_tokens: u64,
}

impl RegistryPricer {
    /// Build a pricer over an already-loaded registry, pricing at the latest
    /// table each model carries. `suffix_tokens` must fit `i64` because the W20
    /// engine counts tokens in `i64`.
    pub fn new(registry: RateRegistry, suffix_tokens: u64) -> Result<Self, PriceError> {
        if suffix_tokens > i64::MAX as u64 {
            return Err(PriceError::SuffixTokens { suffix_tokens });
        }
        Ok(Self {
            registry,
            version: None,
            suffix_tokens,
        })
    }

    /// As [`RegistryPricer::new`], pinned to one `rate_version`. A model with no
    /// table at that version is unpriced; a model with a table at *another*
    /// version is unpriced too, rather than silently re-versioned.
    pub fn pinned(
        registry: RateRegistry,
        version: impl Into<String>,
        suffix_tokens: u64,
    ) -> Result<Self, PriceError> {
        let mut pricer = Self::new(registry, suffix_tokens)?;
        pricer.version = Some(version.into());
        Ok(pricer)
    }

    /// Build from a rate-table directory. `None` falls back to the directory in
    /// [`RATES_DIR_ENV`]; when neither names a directory the registry is empty,
    /// so every switch is unpriced (never zero-priced).
    ///
    /// A named directory that cannot be read or parsed REFUSES: a broken rate
    /// set is an error the operator must see, not a silently empty registry.
    pub fn from_rates_dir(dir: Option<&std::path::Path>) -> anyhow::Result<Self> {
        let dir = match dir {
            Some(dir) => Some(dir.to_path_buf()),
            None => std::env::var_os(RATES_DIR_ENV).map(std::path::PathBuf::from),
        };
        let registry = match dir.as_deref() {
            Some(dir) => RateRegistry::load_dir(dir)
                .map_err(|e| anyhow::anyhow!("load rate tables from {}: {e}", dir.display()))?,
            None => RateRegistry::new(),
        };
        Ok(Self::new(registry, DEFAULT_BREAK_SUFFIX_TOKENS)?)
    }

    /// The registry's own view of a model, at the pinned version or the latest
    /// version the registry holds for it.
    ///
    /// Cost: one `RateRegistry::versions()` enumeration per call — `O(#tables)`
    /// time and one allocation of that many keys — because `versions()` is the
    /// only public key accessor (`tables` is private to `telos-core`). A switch
    /// is one operator action, not a per-token path, and the rate tables are one
    /// JSON file per model, so the scan is off every request path. It closes on
    /// the loop over the key list, which has no other iteration.
    fn table(&self, model: &ModelRef) -> Option<&RateTable> {
        if let Some(version) = &self.version {
            return self.registry.get(&model.provider, &model.model, version);
        }
        self.registry
            .versions()
            .into_iter()
            .rfind(|(provider, m, _)| provider == &model.provider && m == &model.model)
            .and_then(|(provider, m, version)| self.registry.get(&provider, &m, &version))
    }

    /// Why a switch to `new` from `old` carries no price: the model named in
    /// the message, and whether the registry simply has no table for it.
    /// `None` means the break is priced, or that no prefix changed (no break
    /// exists at all, which is a different statement).
    pub fn unpriced(&self, old: &ModelRef, new: &ModelRef) -> Option<String> {
        if old == new {
            return None;
        }
        match self.table(old) {
            None => Some(format!(
                "no rate table for {}/{} in the registry at rate_version {}",
                old.provider,
                old.model,
                self.version.as_deref().unwrap_or("<latest>")
            )),
            Some(table) if table.cache_write < table.cache_read => Some(format!(
                "rate table {} for {}/{} has cache_write {} < cache_read {}; \
                 the break price would be negative",
                table.version, old.provider, old.model, table.cache_write, table.cache_read
            )),
            Some(_) => None,
        }
    }
}

impl BreakPricer for RegistryPricer {
    fn price_model_switch(&self, old: &ModelRef, new: &ModelRef) -> Option<BreakPrice> {
        // No prefix change is no break; the `None` here is the no-break case
        // (`LocalPricer` above carries the identical guard the pricing control
        // `ctrl-w25-break-pricing` mutates).
        if old == new {
            return None;
        }
        let table = self.table(old)?;
        let (write_micro_usd, read_micro_usd) = price_table(table, self.suffix_tokens)?;
        Some(BreakPrice {
            cause: BreakCause::ModelSwitch,
            suffix_tokens: self.suffix_tokens,
            write_micro_usd,
            read_micro_usd,
            rate_version: table.version.clone(),
        })
    }
}

/// The one integer counterfactual: `cost_write(tokens) - cost_read(tokens)` at
/// `table`. `None` when the engine refuses (an uncountable suffix, or a table
/// whose write rate is below its read rate, which would price the break
/// negative). The model switch and the recall both go through here, so there is
/// exactly one break formula; the callers differ only in which table they pass.
fn price_table(table: &RateTable, tokens: u64) -> Option<(i64, i64)> {
    let tokens = i64::try_from(tokens).ok()?;
    let write = cost_write(table, tokens).ok()?;
    let read = cost_read(table, tokens).ok()?;
    if write < read {
        return None;
    }
    Some((write, read))
}

impl RegistryPricer {
    /// W32 T6 — price one recall's changed memory block at the model's rate
    /// table through the same break path a switch prices: the
    /// `cost_write - cost_read` counterfactual over `tokens` at that table's
    /// `rate_version`. A model with no table (or an empty block, which has no
    /// write to price) is unpriced (`None`), never zero.
    pub fn price_recall_block(&self, model: &ModelRef, tokens: u64) -> Option<MemoryUsePrice> {
        if tokens == 0 {
            return None;
        }
        let table = self.table(model)?;
        let (write_micro_usd, read_micro_usd) = price_table(table, tokens)?;
        Some(MemoryUsePrice {
            suffix_tokens: tokens,
            write_micro_usd,
            read_micro_usd,
            rate_version: table.version.clone(),
        })
    }
}
