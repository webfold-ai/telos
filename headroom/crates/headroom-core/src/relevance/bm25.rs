//! BM25 keyword relevance scorer.
//!
//! **Webfold refactor**: the canonical lexical BM25 implementation lives in
//! `memoryfold::MemoryStore::search_over` (closed-form ridge over a BM25
//! lexical face + 3 other signals). This module is now a thin wrapper that
//! keeps headroom's `RelevanceScorer` API surface (`score`/`score_batch`)
//! but delegates the actual scoring to memoryfold.
//!
//! Why a wrapper rather than a re-implementation:
//!
//! - `memoryfold::FusionModel::with_bm25(weights, k1, b)` controls the BM25
//!   term saturation + length normalization. Passing `Weights::default()` (=
//!   `lexical=1.0, others=0.0`) yields a BM25-only readout that matches
//!   headroom's previous "BM25 tier" behavior.
//! - memoryfold exposes the same `Hit.lexical` value as the BM25 score; we
//!   pass that through unchanged.
//! - The hybrid scorer (see [`crate::relevance::hybrid`]) can combine
//!   memoryfold's lexical hit with the embedding scorer's output via
//!   `FusionModel::fit` (closed-form 5x5 ridge solve over `[lexical,
//!   semantic, entity, temporal, bias]`).
//!
//! What stayed from the previous port:
//!
//! - The `+0.3` long-token bonus on UUIDs / numeric IDs (the original Python
//!   implementation had this, and removing it would change the meaning of
//!   existing pinned fixtures). Implemented as a post-process on the BM25
//!   hit's lexical score.
//! - The `0..=1` clamping via `RelevanceScore::new`.
//! - The `max_score = 10.0` normalization for the long-token bonus math
//!   (post-processed, not a feature of the underlying BM25).


use iotadb::memory::{FusionModel, Hit, MemoryRecord, MemoryStore, Weights};

use super::base::{RelevanceScore, RelevanceScorer};

/// Matched tokens between `query` and `doc` — the sorted intersection of
/// word hashes. Populates `RelevanceScore::matched_terms` so the hybrid
/// fallback (see `crate::relevance::hybrid::boost_bm25_only`) knows the
/// BM25 score is "real" vs a zero-match tie. Same tokenizer memoryfold
/// uses internally (`memoryfold::tokenize`), so the two stacks read the
/// same shape.
fn matched_terms_of(query: &str, doc: &str) -> Vec<String> {
    // EXACT tokenizer memoryfold's internal lexical scorer uses — see
    // `memoryfold::tokenize` (`src/lib.rs`, inline). Length-2+ alphanumeric
    // tokens only: memoryfold's own rule is to drop single-character
    // tokens as noise, so "1" in `{"id": 1}` doesn't match "1" in a
    // user query. Splitting on non-alphanumeric boundaries catches JSON
    // field names (`name`, `alice`) that `split_whitespace` would miss.
    let doc_tokens: std::collections::BTreeSet<String> = doc
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 1)
        .map(str::to_string)
        .collect();
    query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 1)
        .filter(|w| doc_tokens.contains(*w))
        .map(str::to_string)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// BM25 scorer backed by `memoryfold::MemoryStore`.
///
/// On `score_batch(query, docs)` the scorer:
/// 1. Builds a fresh `MemoryStore` containing one `MemoryRecord` per doc.
/// 2. Calls `search_over` with `FusionModel::with_bm25(Weights::default(),
///    self.k1, self.b)` to get BM25-only lexical hits.
/// 3. Applies the long-token bonus on top of the BM25 lexical value.
/// 4. Returns the per-doc scores in input order.
pub struct BM25Scorer {
    pub k1: f64,
    pub b: f64,
    pub normalize_score: bool,
    pub max_score: f64,
}

impl Default for BM25Scorer {
    fn default() -> Self {
        BM25Scorer {
            k1: 1.5,
            b: 0.75,
            normalize_score: true,
            max_score: 10.0,
        }
    }
}

impl BM25Scorer {
    /// Build a `FusionModel` configured for BM25-only lexical readout.
    /// memoryfold expects f32; we round-trip through the standard conversion.
    fn fusion(&self) -> FusionModel {
        FusionModel::with_bm25(Weights::default(), self.k1 as f32, self.b as f32)
    }

    /// Apply the long-token bonus on top of a memoryfold BM25 lexical hit.
    /// Matches the previous Python + Rust port's bonus rules (UUID / numeric
    /// ID presence → +0.3, capped at 1.0).
    fn apply_long_token_bonus(&self, text: &str, raw_lexical: f32) -> f32 {
        if !self.normalize_score {
            return raw_lexical;
        }
        // Normalize the raw BM25 value into [0, 1] first.
        let normalized = (raw_lexical as f64 / self.max_score).clamp(0.0, 1.0);
        let has_long_token = bm25_internal::has_long_token(text);
        let boosted = if has_long_token {
            (normalized + 0.3).min(1.0)
        } else {
            normalized
        };
        boosted as f32
    }
}

impl RelevanceScorer for BM25Scorer {
    fn score(&self, item: &str, context: &str) -> RelevanceScore {
        // Single-document scoring: build a one-record MemoryStore.
        let fusion = self.fusion();
        let records = vec![MemoryRecord::from_text(0, 0, 0, None, false, context)];
        let store = MemoryStore::from_records(records);
        let hits: Vec<Hit> = store.search_over(&[0], context, 0, 1, &fusion);
        let raw_lexical = hits.first().map(|h| h.lexical).unwrap_or(0.0);
        let mt = matched_terms_of(context, item);
        // Zero out the score when no tokens matched: the honest statement is
        // "no statement" rather than "BM25 of a near-miss is 0.086". This is
        // what the hybrid fallback keys off (`matched_terms.is_empty()`),
        // and what BM25 of a properly-built corpus also gives.
        if mt.is_empty() {
            return RelevanceScore::new(0.0, "bm25 (no match)", Vec::new());
        }
        let final_score = self.apply_long_token_bonus(context, raw_lexical);
        RelevanceScore::new(final_score as f64, "bm25", mt)
    }

    fn score_batch(&self, items: &[&str], context: &str) -> Vec<RelevanceScore> {
        if items.is_empty() {
            return Vec::new();
        }
        let fusion = self.fusion();
        let records: Vec<MemoryRecord> = items.iter().enumerate().map(|(i, doc)| MemoryRecord::from_text(i, 0, 0, None, false, *doc)).collect();
        let store = MemoryStore::from_records(records);
        let candidate_ids: Vec<usize> = (0..items.len()).collect();
        let hits = store.search_over(&candidate_ids, context, 0, items.len(), &fusion);
        // Re-order by input position (search_over returns ranked hits).
        let mut by_id = vec![0.0_f32; items.len()];
        for h in &hits {
            if h.id < by_id.len() {
                by_id[h.id] = h.lexical;
            }
        }
        items.iter().zip(by_id.iter()).map(|(doc, &lex)| {
                let mt = matched_terms_of(context, doc);
                if mt.is_empty() {
                    // Same honesty rule as `score`: no statement when no
                    // tokens matched. Zero score, no boost, no near-miss
                    // noise riding through the threshold.
                    return RelevanceScore::new(0.0, "bm25 (no match)", Vec::new());
                }
                let s = self.apply_long_token_bonus(doc, lex);
                RelevanceScore::new(s as f64, "bm25", mt)
            }).collect()
    }
}

/// Internal helpers shared with the hybrid scorer (long-token detection).
pub mod bm25_internal {
    use regex::Regex;
    use std::sync::LazyLock;

    static LONG_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        // UUID (8-4-4-4-12 hex) OR a digit-run of 8+ chars.
        // Same pattern as the previous port; kept verbatim so pinned fixtures stay stable.
        Regex::new(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}|\b\d{8,}\b")
            .expect("long-token regex must compile")
    });

    pub fn has_long_token(text: &str) -> bool {
        LONG_TOKEN.is_match(text)
    }
}
