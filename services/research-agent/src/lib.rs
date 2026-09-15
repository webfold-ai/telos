//! Margin Research Agent — per `docs/RESEARCH_AGENT_SPEC.md`.
//!
//! One-shot research agent that runs 6 self-contained scenarios, each producing
//! a named output file.  Quality bar: cited evidence for every claim.
//! Blocked scenarios write `.BLOCKED.md` with the blocking reason.
//!
//! ## Scenarios
//!
//! | # | Scenario | Key Question | Output |
//! |---|----------|--------------|--------|
//! | 1 | Operately API audit | What can we reach via the API today? | `01-operately-audit.json` |
//! | 2 | Syndesi review | Is syndesi MCP currently functional for our use? | `02-syndesi-review.md` |
//! | 3 | Webfold benchmark | Can we run headless browser tasks? | `03-webfold-benchmark.json` |
//! | 4 | Kleis audit | Are kv/fold/seal stubs real or stubs? | `04-kleis-audit.md` |
//! | 5 | Qwen persona probes | Does Qwen3.8-max show the expected persona? | `05-qwen-probes.json` |
//! | 6 | A/B trace review | What does the A/B run tell us about arm A vs B? | `06-trace-review.md` |
//!
//! ## Usage
//!
//! ```sh
//! cargo run --release -p margin-research -- --scenario operately --output /tmp/
//! cargo run --release -p margin-research -- --all --output /tmp/
//! ```

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use thiserror::Error;

pub mod scenarios;

// ── Public API ────────────────────────────────────────────────────────────────

/// Run a single named scenario and write its output to `output_dir / <outfile>`.
pub fn run_one(scenario: &str, output_dir: PathBuf) -> Result<ScenarioResult, ResearchError> {
    scenarios::run_scenario(scenario, output_dir)
}

/// Run all 6 scenarios in sequence.
pub fn run_all(output_dir: PathBuf) -> Vec<(String, Result<ScenarioResult, ResearchError>)> {
    scenarios::ALL.iter().map(|s| (s.to_string(), run_one(s, output_dir.clone()))).collect()
}

/// A completed scenario result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioResult {
    pub scenario: String,
    pub outfile: String,
    pub blocked: bool,
    pub blocked_reason: Option<String>,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub findings: Option<serde_json::Value>,
    /// SHA-256 of the output file content.
    pub content_hash: String,
}

// ── Error types ──────────────────────────────────────────────────────────────

#[derive(Debug, Error)]
pub enum ResearchError {
    #[error("scenario not found: {0}")]
    ScenarioNotFound(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("subprocess error: {0}")]
    Subprocess(String),

    #[error("blocked: {0}")]
    Blocked(String),
}
