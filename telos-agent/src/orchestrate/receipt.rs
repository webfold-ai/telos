//! W27/T3 + W06 — receipts with per-slice scores and additive evaluation fields.
//!
//! A receipt's **hashed core** covers the decision inputs only: round, variant,
//! commit, the raw sample/token hashes. Presentation and annotation fields
//! (`slices`, `predicted_us`/`actual_us`, `feedback_hash`, `m_candidates`,
//! `delta_family`, `fired`, `unexercised`, `endpoints`, `censored`,
//! `served_model`, `usage_semantics`, `strata`) are additive and MUST NOT enter
//! the hash — adding them leaves every existing `receipt_hash` byte-stable
//! (`docs/RECEIPTS.md` additive-fields rule). `readjudicate` still recomputes
//! `S`/`C` and `correctness_rate` from the raw samples/verdicts and refuses on
//! mismatch; these fields are reporting data.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Canonical f64 representation with bit-exact hex round-trip (`docs/RECEIPTS.md`).
#[derive(Clone, Copy, Debug, Default)]
pub struct CanonicalF64(pub f64);

impl CanonicalF64 {
    pub const fn new(val: f64) -> Self {
        Self(val)
    }

    pub fn get(&self) -> f64 {
        self.0
    }

    pub fn to_bits(&self) -> u64 {
        self.0.to_bits()
    }

    pub fn from_bits(bits: u64) -> Self {
        Self(f64::from_bits(bits))
    }

    /// Canonical f64 bit-hex string ("0x...").
    pub fn to_bit_hex(&self) -> String {
        format!("0x{:016x}", self.0.to_bits())
    }

    /// Parse from bit-hex string ("0x..." or raw hex).
    pub fn from_bit_hex(s: &str) -> Result<Self, ParseCanonicalF64Error> {
        let trimmed = s.trim();
        let hex_str = trimmed.strip_prefix("0x").unwrap_or(trimmed);
        let bits = u64::from_str_radix(hex_str, 16).map_err(|_| ParseCanonicalF64Error)?;
        Ok(Self::from_bits(bits))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseCanonicalF64Error;

impl std::fmt::Display for ParseCanonicalF64Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid canonical f64 bit-hex string")
    }
}

impl std::error::Error for ParseCanonicalF64Error {}

impl From<f64> for CanonicalF64 {
    fn from(v: f64) -> Self {
        Self(v)
    }
}

impl From<CanonicalF64> for f64 {
    fn from(c: CanonicalF64) -> Self {
        c.0
    }
}

impl std::ops::Deref for CanonicalF64 {
    type Target = f64;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::fmt::Display for CanonicalF64 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::str::FromStr for CanonicalF64 {
    type Err = ParseCanonicalF64Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        if trimmed.starts_with("0x")
            || (trimmed.len() == 16 && trimmed.chars().all(|c| c.is_ascii_hexdigit()))
        {
            Self::from_bit_hex(trimmed)
        } else {
            trimmed
                .parse::<f64>()
                .map(Self::new)
                .map_err(|_| ParseCanonicalF64Error)
        }
    }
}

impl PartialEq for CanonicalF64 {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
            || (self.0.is_nan() && other.0.is_nan())
            || self.0 == other.0
    }
}

impl Eq for CanonicalF64 {}

impl PartialEq<f64> for CanonicalF64 {
    fn eq(&self, other: &f64) -> bool {
        self.0 == *other || (self.0.is_nan() && other.is_nan())
    }
}

impl PartialEq<CanonicalF64> for f64 {
    fn eq(&self, other: &CanonicalF64) -> bool {
        *self == other.0 || (self.is_nan() && other.is_nan())
    }
}

impl Serialize for CanonicalF64 {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_f64(self.0)
    }
}

impl<'de> Deserialize<'de> for CanonicalF64 {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        // NOT `deserialize_any`. serde_json's `arbitrary_precision` feature —
        // ON in this workspace because zen-engine turns it on for telos-policy
        // — represents a JSON number as a private one-entry map when the value
        // is read through `deserialize_any`, so a visitor that knows only
        // numbers and strings is handed a MAP and the receipt stops
        // round-tripping. That is not a hypothetical: the receipt contract
        // test fails the moment this crate shares a workspace with the policy
        // engine.
        //
        // Going through serde_json's own `Value` — which understands that
        // representation — keeps the contract (a float number OR a canonical
        // bit-hex string) in both feature settings. The receipt format is JSON
        // (`docs/RECEIPTS.md`), so the JSON value type is the right seam.
        let value = serde_json::Value::deserialize(deserializer)?;
        match value {
            serde_json::Value::Number(number) => number
                .as_f64()
                .map(CanonicalF64)
                .ok_or_else(|| serde::de::Error::custom("a JSON number that is not an f64")),
            serde_json::Value::String(text) => {
                text.parse::<CanonicalF64>().map_err(serde::de::Error::custom)
            }
            other => Err(serde::de::Error::custom(format!(
                "expected a float number or canonical bit-hex string, got {other}"
            ))),
        }
    }
}

/// Terminal mix counts across trials (`docs/RECEIPTS.md` `terminal_mix`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalMix {
    pub completed: u64,
    pub ceiling: u64,
    pub agent_error: u64,
    pub infra: u64,
}

impl From<telos_core::eval::TerminalMix> for TerminalMix {
    fn from(m: telos_core::eval::TerminalMix) -> Self {
        Self {
            completed: m.completed as u64,
            ceiling: m.ceiling as u64,
            agent_error: m.agent_error as u64,
            infra: m.infra as u64,
        }
    }
}

/// Evaluation endpoints (`docs/RECEIPTS.md` `endpoints`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Endpoints {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correctness_rate: Option<f64>,
    pub terminal_mix: TerminalMix,
    pub ceiling_hits: u64,
    pub p90_wall_us: u64,
    pub tool_calls_median: u64,
}

/// Censored trial breakdown (`docs/RECEIPTS.md` `censored`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CensoredSplit {
    pub time_censored: u64,
    pub destroyed: u64,
}

pub type Censored = CensoredSplit;

impl From<telos_core::eval::CensoredSplit> for CensoredSplit {
    fn from(s: telos_core::eval::CensoredSplit) -> Self {
        Self {
            time_censored: s.time_censored as u64,
            destroyed: s.destroyed as u64,
        }
    }
}

impl CensoredSplit {
    pub const fn new(time_censored: u64, destroyed: u64) -> Self {
        Self {
            time_censored,
            destroyed,
        }
    }
}

/// Stratum performance row (`docs/RECEIPTS.md` `strata`).
#[allow(non_snake_case)]
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StratumRow {
    #[serde(alias = "s")]
    #[allow(non_snake_case)]
    pub S: f64,
    #[serde(alias = "c")]
    #[allow(non_snake_case)]
    pub C: f64,
    pub n: u64,
    pub n_censored: u64,
}

impl StratumRow {
    pub const fn new(s: f64, c: f64, n: u64, n_censored: u64) -> Self {
        Self {
            S: s,
            C: c,
            n,
            n_censored,
        }
    }

    pub fn s(&self) -> f64 {
        self.S
    }

    pub fn c(&self) -> f64 {
        self.C
    }
}

/// Raw per-trial verdict feeding readjudicate recomputation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrialVerdict {
    Pass,
    Fail,
    /// Time-censored trial; excluded from correctness denominator.
    TimeCensored,
    /// Time-censored trial whose patch passed oracle grading.
    TimeCensoredPass,
    /// Destroyed or crashed trial; missing = 0 with full denominator.
    Destroyed,
}

impl From<&telos_core::eval::Trial> for TrialVerdict {
    fn from(t: &telos_core::eval::Trial) -> Self {
        if t.terminal.is_destroyed() {
            TrialVerdict::Destroyed
        } else if t.terminal.is_ceiling() {
            if t.graded == Some(true) {
                TrialVerdict::TimeCensoredPass
            } else {
                TrialVerdict::TimeCensored
            }
        } else if t.graded == Some(true) {
            TrialVerdict::Pass
        } else {
            TrialVerdict::Fail
        }
    }
}

impl From<telos_core::eval::Trial> for TrialVerdict {
    fn from(t: telos_core::eval::Trial) -> Self {
        Self::from(&t)
    }
}

impl From<(telos_core::eval::Terminal, Option<bool>)> for TrialVerdict {
    fn from((terminal, graded): (telos_core::eval::Terminal, Option<bool>)) -> Self {
        match terminal {
            telos_core::eval::Terminal::Infra => TrialVerdict::Destroyed,
            telos_core::eval::Terminal::Ceiling => {
                if graded == Some(true) {
                    TrialVerdict::TimeCensoredPass
                } else {
                    TrialVerdict::TimeCensored
                }
            }
            _ => {
                if graded == Some(true) {
                    TrialVerdict::Pass
                } else {
                    TrialVerdict::Fail
                }
            }
        }
    }
}

impl From<bool> for TrialVerdict {
    fn from(passed: bool) -> Self {
        if passed {
            TrialVerdict::Pass
        } else {
            TrialVerdict::Fail
        }
    }
}

/// Compute `correctness_rate` from raw per-trial verdicts.
///
/// Time-censored trials are excluded from the denominator (MUST NOT fold into zero),
/// while destroyed trials count as `missing = 0` with the full denominator.
pub fn compute_correctness_rate(verdicts: &[TrialVerdict]) -> Option<f64> {
    let mut numerator: u64 = 0;
    let mut denominator: u64 = 0;
    for v in verdicts {
        match v {
            TrialVerdict::Pass => {
                numerator += 1;
                denominator += 1;
            }
            TrialVerdict::Fail => {
                denominator += 1;
            }
            TrialVerdict::TimeCensored => {
                // Excluded from denominator; MUST NOT fold into zero correctness.
            }
            TrialVerdict::TimeCensoredPass => {
                numerator += 1;
                denominator += 1;
            }
            TrialVerdict::Destroyed => {
                // Missing = 0 with full denominator.
                denominator += 1;
            }
        }
    }
    if denominator == 0 {
        None
    } else {
        Some(numerator as f64 / denominator as f64)
    }
}

/// Recompute error when stored rate diverges from raw trial verdicts.
#[derive(Clone, Debug, PartialEq)]
pub enum RecomputeError {
    RateMismatch {
        expected: Option<f64>,
        computed: Option<f64>,
    },
}

impl std::fmt::Display for RecomputeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RateMismatch { expected, computed } => {
                write!(
                    f,
                    "correctness rate mismatch: expected {expected:?}, computed {computed:?}"
                )
            }
        }
    }
}

impl std::error::Error for RecomputeError {}

/// Standalone recompute function refusing on correctness rate mismatch.
pub fn recompute_correctness(
    expected: Option<f64>,
    verdicts: &[TrialVerdict],
) -> Result<Option<f64>, RecomputeError> {
    let computed = compute_correctness_rate(verdicts);
    match (expected, computed) {
        (None, None) => Ok(None),
        (Some(exp), Some(comp)) if (exp - comp).abs() < 1e-9 || exp.to_bits() == comp.to_bits() => {
            Ok(Some(comp))
        }
        _ => Err(RecomputeError::RateMismatch { expected, computed }),
    }
}

/// Alias for readjudicate style.
pub fn readjudicate_correctness(
    expected: Option<f64>,
    verdicts: &[TrialVerdict],
) -> Result<Option<f64>, RecomputeError> {
    recompute_correctness(expected, verdicts)
}

/// One component-kind's score/cost pairs (`docs/RECEIPTS.md` `slices`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SliceScore {
    pub s: f64,
    pub c: f64,
}

/// The fields that enter the hash chain. Everything else is presentation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptCore {
    pub round: u64,
    pub variant: String,
    pub commit: String,
    /// Hash over the raw evaluation inputs (prompts/tasks).
    pub inputs_hash: String,
    /// Hash over the raw per-trial rewards, canonical order.
    pub samples_hash: String,
    /// Hash over the raw per-trial token counts.
    pub tokens_hash: String,
}

impl ReceiptCore {
    /// Deterministic canonical bytes over the core only. Field order is fixed
    /// and there is no map iteration, so the encoding is stable.
    pub fn canonical(&self) -> String {
        format!(
            "round={}\nvariant={}\ncommit={}\ninputs_hash={}\nsamples_hash={}\ntokens_hash={}\n",
            self.round,
            self.variant,
            self.commit,
            self.inputs_hash,
            self.samples_hash,
            self.tokens_hash
        )
    }

    /// The hash-chain entry over the core. Adding presentation data MUST NOT
    /// change this value.
    pub fn hash(&self) -> String {
        let digest = telos_core::store::hash::sha256_hex(self.canonical().as_bytes());
        format!("sha256:{digest}")
    }
}

/// A full receipt: the hashed core plus additive presentation data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    #[serde(flatten)]
    pub core: ReceiptCore,
    /// Per-component-kind scores (additive, not hashed).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub slices: BTreeMap<String, SliceScore>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicted_us: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_us: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub m_candidates: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta_family: Option<CanonicalF64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fired: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unexercised: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoints: Option<Endpoints>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub censored: Option<CensoredSplit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub served_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_semantics: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub strata: BTreeMap<String, StratumRow>,
}

impl Receipt {
    pub fn new(core: ReceiptCore) -> Self {
        Self {
            core,
            slices: BTreeMap::new(),
            predicted_us: None,
            actual_us: None,
            feedback_hash: None,
            m_candidates: None,
            delta_family: None,
            fired: BTreeMap::new(),
            unexercised: Vec::new(),
            endpoints: None,
            censored: None,
            served_model: None,
            usage_semantics: None,
            strata: BTreeMap::new(),
        }
    }

    /// The hash covers the core, never the presentation fields.
    pub fn receipt_hash(&self) -> String {
        self.core.hash()
    }

    /// Recompute `correctness_rate` from raw per-trial verdicts and refuse on mismatch.
    pub fn recompute_correctness(
        &self,
        verdicts: &[TrialVerdict],
    ) -> Result<Option<f64>, RecomputeError> {
        let expected = self.endpoints.as_ref().and_then(|e| e.correctness_rate);
        recompute_correctness(expected, verdicts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core() -> ReceiptCore {
        ReceiptCore {
            round: 7,
            variant: "B".into(),
            commit: "abc123".into(),
            inputs_hash: "sha256:in".into(),
            samples_hash: "sha256:sam".into(),
            tokens_hash: "sha256:tok".into(),
        }
    }

    /// T3: additive receipt presentation fields leave the hashed core byte-stable.
    #[test]
    fn presentation_fields_do_not_change_the_receipt_hash() {
        let bare = Receipt::new(core());
        let before = bare.receipt_hash();

        let mut decorated = bare.clone();
        decorated.slices.insert(
            "prompt".into(),
            SliceScore {
                s: 0.81,
                c: 41_210.5,
            },
        );
        decorated.slices.insert(
            "tools".into(),
            SliceScore {
                s: 0.80,
                c: 40_000.0,
            },
        );
        decorated.predicted_us = Some(1_000);
        decorated.actual_us = Some(1_500);
        decorated.feedback_hash = Some("sha256:fb".into());

        // W06 additive presentation/evidence fields.
        decorated.m_candidates = Some(4);
        decorated.delta_family = Some(CanonicalF64::new(0.0066));
        decorated.fired.insert("compaction".into(), 12);
        decorated.fired.insert("cap_binding".into(), 4);
        decorated.unexercised.push("unexercised_knob".into());
        decorated.endpoints = Some(Endpoints {
            correctness_rate: Some(0.8123),
            terminal_mix: TerminalMix {
                completed: 18,
                ceiling: 2,
                agent_error: 0,
                infra: 0,
            },
            ceiling_hits: 2,
            p90_wall_us: 450_000_000,
            tool_calls_median: 14,
        });
        decorated.censored = Some(CensoredSplit {
            time_censored: 2,
            destroyed: 0,
        });
        decorated.served_model = Some("claude-opus-4-8@20260901:pinned-route".into());
        decorated.usage_semantics = Some("observed usage; billed ordering unresolved".into());
        decorated
            .strata
            .insert("completed".into(), StratumRow::new(0.8333, 40_500.0, 18, 0));
        decorated.strata.insert(
            "time_censored".into(),
            StratumRow::new(0.6250, 47_600.0, 2, 2),
        );

        assert_eq!(
            decorated.receipt_hash(),
            before,
            "presentation fields MUST NOT enter the hashed core"
        );
    }

    /// And the core itself still changes the hash: the property is not vacuous.
    #[test]
    fn a_core_change_changes_the_receipt_hash() {
        let a = Receipt::new(core());
        let mut other_core = core();
        other_core.commit = "def456".into();
        let b = Receipt::new(other_core);
        assert_ne!(a.receipt_hash(), b.receipt_hash());
    }

    /// W06 contract fields round-trip cleanly through serde JSON.
    #[test]
    fn receipt_contract_fields_round_trip() {
        let mut r = Receipt::new(core());
        r.m_candidates = Some(4);
        r.delta_family = Some(CanonicalF64::new(0.0066));
        r.fired.insert("compaction".into(), 12);
        r.fired.insert("cap_binding".into(), 4);
        r.unexercised = vec!["unexercised_knob".into()];
        r.endpoints = Some(Endpoints {
            correctness_rate: Some(0.8123),
            terminal_mix: TerminalMix {
                completed: 18,
                ceiling: 2,
                agent_error: 0,
                infra: 0,
            },
            ceiling_hits: 2,
            p90_wall_us: 450_000_000,
            tool_calls_median: 14,
        });
        r.censored = Some(CensoredSplit::new(2, 0));
        r.served_model = Some("claude-opus-4-8@20260901:pinned-route".into());
        r.usage_semantics = Some("observed usage; billed ordering unresolved".into());
        r.strata
            .insert("completed".into(), StratumRow::new(0.8333, 40_500.0, 18, 0));
        r.strata.insert(
            "time_censored".into(),
            StratumRow::new(0.6250, 47_600.0, 2, 2),
        );

        let json = serde_json::to_string_pretty(&r).expect("serialize");
        let parsed: Receipt = serde_json::from_str(&json).expect("deserialize");

        assert_eq!(r, parsed);
        assert_eq!(parsed.m_candidates, Some(4));
        assert_eq!(parsed.delta_family, Some(CanonicalF64::new(0.0066)));
        assert_eq!(parsed.fired.get("compaction"), Some(&12));
        assert_eq!(parsed.unexercised, vec!["unexercised_knob".to_string()]);
        assert_eq!(parsed.endpoints.unwrap().ceiling_hits, 2);
        assert_eq!(parsed.censored.unwrap().time_censored, 2);
        assert_eq!(
            parsed.served_model.as_deref(),
            Some("claude-opus-4-8@20260901:pinned-route")
        );
        assert_eq!(
            parsed.usage_semantics.as_deref(),
            Some("observed usage; billed ordering unresolved")
        );
        let comp_stratum = parsed.strata.get("completed").unwrap();
        assert_eq!(comp_stratum.S, 0.8333);
        assert_eq!(comp_stratum.C, 40_500.0);
        assert_eq!(comp_stratum.n, 18);
        assert_eq!(comp_stratum.n_censored, 0);
    }

    /// `terminal_mix` keys are exactly the four contract names.
    #[test]
    fn terminal_mix_keys_are_exactly_the_four_names() {
        let mix = TerminalMix {
            completed: 18,
            ceiling: 2,
            agent_error: 0,
            infra: 0,
        };
        let val = serde_json::to_value(mix).expect("serialize");
        let obj = val.as_object().expect("object");
        let mut keys: Vec<String> = obj.keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            vec![
                "agent_error".to_string(),
                "ceiling".to_string(),
                "completed".to_string(),
                "infra".to_string()
            ]
        );
    }

    /// A time-censored trial is excluded from the correctness denominator;
    /// a destroyed trial is `missing = 0` with the full denominator.
    #[test]
    fn censoring_and_destroyed_correctness_denominator() {
        // 1 pass + 1 time-censored trial:
        // Time-censored MUST NOT fold into zero correctness; denominator is 1.
        let trials_with_censored = vec![TrialVerdict::Pass, TrialVerdict::TimeCensored];
        let rate_censored = compute_correctness_rate(&trials_with_censored);
        assert_eq!(rate_censored, Some(1.0));

        // 1 pass + 1 destroyed trial:
        // Destroyed is missing = 0 with full denominator; denominator is 2, numerator is 1.
        let trials_with_destroyed = vec![TrialVerdict::Pass, TrialVerdict::Destroyed];
        let rate_destroyed = compute_correctness_rate(&trials_with_destroyed);
        assert_eq!(rate_destroyed, Some(0.5));

        // Mixed: 1 pass, 1 fail, 1 time-censored, 1 destroyed.
        // Numerator = 1 (Pass).
        // Denominator = 3 (Pass, Fail, Destroyed; TimeCensored excluded).
        let mixed = vec![
            TrialVerdict::Pass,
            TrialVerdict::Fail,
            TrialVerdict::TimeCensored,
            TrialVerdict::Destroyed,
        ];
        let rate_mixed = compute_correctness_rate(&mixed).unwrap();
        assert!((rate_mixed - (1.0 / 3.0)).abs() < 1e-9);

        // Ceiling trial with oracle pass contributes to both numerator and denominator.
        let with_oracle_pass = vec![TrialVerdict::TimeCensoredPass, TrialVerdict::Fail];
        assert_eq!(compute_correctness_rate(&with_oracle_pass), Some(0.5));
    }

    /// Recompute verifies the stored rate against raw verdicts and refuses on any mutation.
    #[test]
    fn recompute_refuses_on_mutated_raw_verdict() {
        let raw = vec![
            TrialVerdict::Pass,
            TrialVerdict::Pass,
            TrialVerdict::Fail,
            TrialVerdict::TimeCensored,
            TrialVerdict::Destroyed,
        ];
        // 2 passes, 1 fail, 1 destroyed => numerator = 2, denominator = 4 => rate = 0.5.
        let expected_rate = compute_correctness_rate(&raw);
        assert_eq!(expected_rate, Some(0.5));

        let mut r = Receipt::new(core());
        r.endpoints = Some(Endpoints {
            correctness_rate: expected_rate,
            terminal_mix: TerminalMix::default(),
            ceiling_hits: 1,
            p90_wall_us: 100_000,
            tool_calls_median: 5,
        });

        // Exact match passes.
        assert_eq!(r.recompute_correctness(&raw), Ok(Some(0.5)));

        // Mutating any trial to fail/pass causes refusal.
        let mut mutated1 = raw.clone();
        mutated1[0] = TrialVerdict::Fail;
        assert!(matches!(
            r.recompute_correctness(&mutated1),
            Err(RecomputeError::RateMismatch { .. })
        ));

        // Mutating a pass to destroyed causes refusal.
        let mut mutated2 = raw.clone();
        mutated2[1] = TrialVerdict::Destroyed;
        assert!(matches!(
            r.recompute_correctness(&mutated2),
            Err(RecomputeError::RateMismatch { .. })
        ));

        // Mutating fail to pass causes refusal.
        let mut mutated3 = raw.clone();
        mutated3[2] = TrialVerdict::Pass;
        assert!(matches!(
            r.recompute_correctness(&mutated3),
            Err(RecomputeError::RateMismatch { .. })
        ));

        // Mutating time-censored to destroyed changes denominator and causes refusal.
        let mut mutated4 = raw.clone();
        mutated4[3] = TrialVerdict::Destroyed;
        assert!(matches!(
            r.recompute_correctness(&mutated4),
            Err(RecomputeError::RateMismatch { .. })
        ));
    }

    /// Canonical f64 bit-hex representation round-trips bit-exact.
    #[test]
    fn canonical_f64_bit_hex_round_trip() {
        let test_values = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.0066,
            0.8123,
            1e-15,
            std::f64::consts::PI,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MAX,
            f64::MIN_POSITIVE,
        ];
        for &val in &test_values {
            let c = CanonicalF64::new(val);
            let hex = c.to_bit_hex();
            let parsed = CanonicalF64::from_bit_hex(&hex).expect("parse bit hex");
            assert_eq!(
                c.to_bits(),
                parsed.to_bits(),
                "bit-hex round-trip failed for {val}"
            );

            // Also test deserializing from bit-hex string.
            let json_hex = format!("\"{hex}\"");
            let from_json_hex: CanonicalF64 =
                serde_json::from_str(&json_hex).expect("from json hex");
            assert_eq!(
                c.to_bits(),
                from_json_hex.to_bits(),
                "serde json hex round-trip failed for {val}"
            );
        }
    }
}
