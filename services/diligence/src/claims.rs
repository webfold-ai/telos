//! Structured claims: the field registry (typo failsafe #1), confidence,
//! tracked manual overrides (fundlens), fields_not_found honesty.
//!
//! LAW: a claim's value never ships without either (a) verbatim evidence or
//! (b) a tracked override that is DISCLOSED at publish. There is no third
//! option. Unknown fields refuse with an edit-distance suggestion — a typo
//! (`carry_interest`) can never silently create a parallel field.

use crate::store::EvidenceRef;
use margin_ledger::Dec;

/// Per-field extraction confidence (fundlens).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// No confidence was set — used by the verification law to refuse
    /// claims where confidence was not explicitly assigned.
    None,
    High,
    Medium,
    Low,
}

impl Confidence {
    /// Publishable without human review? Low/None-confidence claims need review.
    pub fn publishable(&self) -> bool {
        matches!(self, Confidence::High | Confidence::Medium)
    }
}

/// Value types a diligence field can hold. Enums catch transposition typos;
/// decimals are exact (rust_decimal, never floats).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueType {
    Decimal(Dec),
    Vocab(String),
    Text(String),
    Date(String),
}

/// A registered field: name, allowed vocabulary, identity participation.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FieldSpec {
    pub path: String,
    pub vocab: Vec<String>,
    pub identities: Vec<String>,
    pub overridable: bool,
}

/// A single extracted value with its evidence and confidence.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Claim {
    pub field: String,
    pub value: ValueType,
    pub confidence: Confidence,
    pub evidence: EvidenceRef,
    /// Tracked manual overrides; appended in reverse-chronological order
    /// (most recent last). A claim with overrides still carries its original
    /// evidence. Confidence reflects the extraction; the value is replaced.
    #[serde(default)]
    pub overrides: Vec<ManualOverride>,
}

/// A tracked manual override (fundlens): never silent, always disclosed.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ManualOverride {
    pub field: String,
    pub original_value: String,
    pub override_value: String,
    pub overridden_by: String,
    pub reason: String,
}

impl ManualOverride {
    /// Human-readable disclosure line (fundlens law: overrides are disclosed,
    /// never silent).
    pub fn disclosure_line(&self) -> String {
        format!(
            "OVERRIDE {}: {} -> {} by {} ({})",
            self.field,
            self.original_value,
            self.override_value,
            self.overridden_by,
            self.reason
        )
    }
}

/// Registry of known fields; the typo failsafe. Unknown field → refuse with
/// an edit-distance suggestion, never a silently created parallel field.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct FieldRegistry {
    fields: Vec<FieldSpec>,
}

// ── Damerau-Levenshtein distance (case-insensitive) ─────────────────────────

/// Returns the Damerau-Levenshtein edit distance between two strings
/// (case-insensitive).  Transpositions count as 1 edit, not 2.
fn damerau_levenshtein(a: &str, b: &str) -> usize {
    let a_lower: Vec<char> = a.to_lowercase().chars().collect();
    let b_lower: Vec<char> = b.to_lowercase().chars().collect();
    let na = a_lower.len();
    let nb = b_lower.len();

    if na == 0 {
        return nb;
    }
    if nb == 0 {
        return na;
    }

    // Clamp to a reasonable maximum to avoid O(na*nb) blow-up on long paths.
    const MAX: usize = 500;
    let na = na.min(MAX);
    let nb = nb.min(MAX);

    // Two-row rolling buffer for O(min(na,nb)) space.
    let mut prev: Vec<usize> = (0..=nb).collect();
    let mut curr: Vec<usize> = vec![0; nb + 1];

    for i in 1..=na {
        curr[0] = i;
        for j in 1..=nb {
            let cost = if a_lower[i - 1] == b_lower[j - 1] { 0 } else { 1 };
            curr[j] = prev[j]
                .saturating_add(1) // deletion
                .min(curr[j - 1].saturating_add(1)) // insertion
                .min(prev[j - 1].saturating_add(cost)); // substitution
            // transposition
            if i > 1 && j > 1 && a_lower[i - 1] == b_lower[j - 2] && a_lower[i - 2] == b_lower[j - 1] {
                curr[j] = curr[j].min(prev[j - 2].saturating_add(1));
            }
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    prev[nb]
}

// ── FieldRegistry ────────────────────────────────────────────────────────────

impl FieldRegistry {
    /// Construct a registry seeded with the full fundlens field set
    /// (dot-paths, vocab, identities).
    pub fn new() -> Self {
        let fields = vec![
            // ── fund_profile ───────────────────────────────────────────────
            FieldSpec {
                path: "fund_profile.name".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
            FieldSpec {
                path: "fund_profile.type".into(),
                vocab: vec![
                    "Hedge Fund".into(),
                    "Private Equity".into(),
                    "Venture Capital".into(),
                    "Real Assets".into(),
                    "Secondaries".into(),
                    "Fund of Funds".into(),
                ],
                identities: vec![],
                overridable: true,
            },
            FieldSpec {
                path: "fund_profile.vintage_year".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
            // ── fee_structure ──────────────────────────────────────────────
            FieldSpec {
                path: "fee_structure.management_fee_rate".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
            FieldSpec {
                path: "fee_structure.carried_interest_rate".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
            FieldSpec {
                path: "fee_structure.management_fee_basis".into(),
                vocab: vec!["committed_capital".into(), "invested_capital".into(), "NAV".into()],
                identities: vec![],
                overridable: true,
            },
            // ── performance_metrics ────────────────────────────────────────
            FieldSpec {
                path: "performance_metrics.irr_net".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
            FieldSpec {
                path: "performance_metrics.irr_gross".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
            FieldSpec {
                path: "performance_metrics.dpi".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
            FieldSpec {
                path: "performance_metrics.rvpi".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
            FieldSpec {
                path: "performance_metrics.tvpi".into(),
                vocab: vec![],
                identities: vec!["dpi_plus_rvpi_eq_tvpi".into()],
                overridable: true,
            },
            // ── capital_activity ────────────────────────────────────────────
            FieldSpec {
                path: "capital_activity.total_commitments".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
            FieldSpec {
                path: "capital_activity.called_capital".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
            FieldSpec {
                path: "capital_activity.uncalled_capital".into(),
                vocab: vec![],
                identities: vec!["called_plus_uncalled_eq_commitments".into()],
                overridable: true,
            },
            // ── liquidity_terms ─────────────────────────────────────────────
            FieldSpec {
                path: "liquidity_terms.lock_up_period".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
            FieldSpec {
                path: "liquidity_terms.redemption_frequency".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
            // ── key_parties ────────────────────────────────────────────────
            FieldSpec {
                path: "key_parties.auditor".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
            FieldSpec {
                path: "key_parties.administrator".into(),
                vocab: vec![],
                identities: vec![],
                overridable: true,
            },
        ];

        Self { fields }
    }

    /// Resolve an attempted field path to a registered FieldSpec (kalsin
    /// VERIFICATION law). Exact match on path first; if none, find the
    /// closest registered path by Damerau-Levenshtein (case-insensitive) and
    /// return it as a suggestion if distance ≤ 2 or ≤ len/3.  A typo like
    /// `fee_structure.carry_interest` must get `carried_interest_rate` as
    /// suggestion and NEVER create a parallel field.
    pub fn resolve(&self, attempted: &str) -> Result<&FieldSpec, UnknownField> {
        // Exact match first
        if let Some(spec) = self.fields.iter().find(|s| s.path == attempted) {
            return Ok(spec);
        }

        // Find best suggestion
        let best = self
            .fields
            .iter()
            .map(|s| {
                let dist = damerau_levenshtein(attempted, &s.path);
                (dist, s)
            })
            .filter(|(dist, _)| {
                *dist <= 2 || *dist <= attempted.len().saturating_sub(1) / 3
            })
            .min_by_key(|(dist, _)| *dist);

        let suggestion = best.map(|(_, s)| s.path.clone());
        Err(UnknownField {
            attempted: attempted.to_string(),
            suggestion,
        })
    }

    /// Register a new field spec (extensibility path). No-op if path already
    /// exists; otherwise appended.
    pub fn register(&mut self, spec: FieldSpec) {
        if !self.fields.iter().any(|s| s.path == spec.path) {
            self.fields.push(spec);
        }
    }

    /// Validate a claim against the registry (kalsin VERIFICATION law).
    /// Checks: field resolves, Vocab values are in spec.vocab, Dec values
    /// are non-negative for _rate / _capital / _commitments fields, and
    /// confidence is set.
    pub fn validate_claim(&self, claim: &Claim) -> Result<(), String> {
        let spec = self
            .resolve(&claim.field)
            .map_err(|uf| format!("unknown field '{}': {:?}", uf.attempted, uf.suggestion))?;

        // Confidence must be set (not some default that slipped through)
        let has_confidence = matches!(
            claim.confidence,
            Confidence::High | Confidence::Medium | Confidence::Low
        );
        if !has_confidence {
            return Err(format!(
                "claim on '{}': confidence must be explicitly set",
                claim.field
            ));
        }

        // Value-type constraints
        match &claim.value {
            ValueType::Vocab(v) => {
                if !spec.vocab.is_empty() && !spec.vocab.contains(v) {
                    return Err(format!(
                        "vocab value '{}' not in allowed set for '{}': {:?}",
                        v, claim.field, spec.vocab
                    ));
                }
            }
            ValueType::Decimal(d) => {
                let neg_check_fields = [
                    "_rate",
                    "_capital",
                    "_commitments",
                ];
                let should_check = neg_check_fields
                    .iter()
                    .any(|suffix| claim.field.ends_with(suffix));
                if should_check && d < &Dec::ZERO {
                    return Err(format!(
                        "negative decimal value {} not allowed for field '{}'",
                        d.to_canonical_string(),
                        claim.field
                    ));
                }
            }
            ValueType::Text(_) | ValueType::Date(_) => {
                // No additional constraints
            }
        }

        Ok(())
    }
}

/// Refusal when a field is not registered (typo failsafe).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UnknownField {
    pub attempted: String,
    pub suggestion: Option<String>,
}

// ── Claim verification against SourceStore ─────────────────────────────────

/// Verify a claim: registry validation + source store evidence verification.
/// LAW (kalsin): a claim without byte-matching evidence is REFUSED.
pub fn verify_claim(claim: &Claim, store: &crate::store::SourceStore) -> Result<(), String> {
    // 1. Registry validation
    let registry = FieldRegistry::new();
    registry.validate_claim(claim)?;

    // 2. Evidence must byte-match the source document
    store
        .verify_ref(&claim.evidence)
        .map_err(|e| format!("evidence verification failed for claim '{}': {}", claim.field, e))?;

    Ok(())
}

// ── Override application ────────────────────────────────────────────────────

/// Apply a manual override to a claim (fundlens law: overrides are tracked,
/// never silent). The registry must confirm the field is overridable.
/// The new claim keeps original evidence and confidence; value is replaced;
/// override is appended to `overrides` Vec.
pub fn apply_override(
    mut claim: Claim,
    override_: ManualOverride,
    registry: &FieldRegistry,
) -> Result<Claim, String> {
    // Registry must confirm the field is overridable
    let spec = registry
        .resolve(&claim.field)
        .map_err(|uf| format!("cannot override unknown field '{}'", uf.attempted))?;

    if !spec.overridable {
        return Err(format!(
            "field '{}' is marked non-overridable",
            claim.field
        ));
    }

    // Record the original value (serialise the current value)
    let original_value_str = value_to_string(&claim.value);
    let mut updated_claim = claim;
    // Update override's original_value to match what we observed (defensive)
    let mut ov = override_;
    ov.original_value = original_value_str;
    // Replace the value BEFORE recording the override (ov moves into the vec)
    updated_claim.value = ValueType::Text(ov.override_value.clone());
    updated_claim.overrides.push(ov);

    Ok(updated_claim)
}

/// Serialise a ValueType to a display string for override recording.
fn value_to_string(v: &ValueType) -> String {
    match v {
        ValueType::Decimal(d) => d.to_canonical_string(),
        ValueType::Vocab(s) => s.clone(),
        ValueType::Text(s) => s.clone(),
        ValueType::Date(s) => s.clone(),
    }
}
