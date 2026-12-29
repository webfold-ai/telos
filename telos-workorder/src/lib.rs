//! telos-workorder — P0 primitives for the agent operating framework (absorbed from
//! the operations tree, MIGRATION.md step (b); the `MARGIN_REPO_DIR` environment
//! variable and the work-order command fixtures keep their historical identities).
//!
//! Implements the four P0 items from the agent operating framework:
//!
//! ## P0.1 — WorkOrder compiler
//! Turns venture state + objective into one atomic work order.
//! A work order is self-contained: scope, evidence, P&L constraints,
//! blocker classification, and output contract all live here.
//!
//! ## P0.2 — Context-read gate
//! No worker enters planning/build until it has produced a source manifest.
//! The gate fails if the worker asks for answers it could have retrieved.
//!
//! ## P0.3 — Blocker classifier
//! Every obstacle is classified as exactly one of:
//!   hard_blocker  — policy/safety/legal; stop immediately
//!   soft_blocker  — useful but not necessary; mock/fixture/defer
//!   deferred_optimisation — scale/CI/observability only; skip and continue
//!   assumption     — explicit conservative value + validation plan
//!
//! ## P0.4 — Evidence ledger
//! Immutable append-only log of every artifact, source, command, receipt,
//! cost, and verifier result. One query returns the full evidence chain.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use uuid::Uuid;

pub mod qa;
mod research;
mod tool_audit;
pub use research::ResearchIntake;
pub use tool_audit::{
    AuditCoverage, ToolAuditAssessment, ToolAuditCapture, ToolAuditEvent, ToolOutcome,
    MAX_AUDIT_CALLS,
};

// ---------------------------------------------------------------------------
// P0.1 — WorkOrder
// ---------------------------------------------------------------------------

/// Outcome class — what kind of result this WO produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeClass {
    /// A concrete, verified artifact on disk or in a store.
    Artifact,
    /// A measured numeric result (P&L delta, benchmark score, etc).
    Measurement,
    /// Research with a mandatory versioned intake before execution.
    Research,
    /// A decision record (advance/hold/pivot/kill with rationale).
    Decision,
    /// A verified external state change (posted payment, sent message, etc).
    ExternalAction,
}

impl Default for OutcomeClass {
    fn default() -> Self {
        Self::Artifact
    }
}

/// Priority tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Critical = 4,
    High = 3,
    Normal = 2,
    Low = 1,
}

/// A single step within a WorkOrder.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkStep {
    /// Human-readable description of this step.
    pub description: String,
    /// Shell command to execute (empty = no-op step).
    /// Commands are always executed in the repo root.
    pub command: String,
    /// Expected exit code on success (default 0).
    pub expected_exit: i32,
    /// List of output artifacts this step produces (relative to repo root).
    pub produces: Vec<String>,
    /// Whether this step is the primary verification step.
    pub is_verification: bool,
}

impl WorkStep {
    pub fn new(description: &str, command: &str) -> Self {
        Self {
            description: description.to_string(),
            command: command.to_string(),
            expected_exit: 0,
            produces: Vec::new(),
            is_verification: false,
        }
    }

    pub fn produces(mut self, paths: &[&str]) -> Self {
        self.produces = paths.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn verify(mut self) -> Self {
        self.is_verification = true;
        self
    }
}

/// A work order — the atomic unit of autonomous execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkOrder {
    /// Stable identifier for this WO.
    pub id: Uuid,
    /// Human-readable title.
    pub title: String,
    /// Venture or objective this WO serves.
    pub venture_ref: String,
    /// Why this WO matters (one sentence).
    pub rationale: String,
    /// Specific scope — what to build/create/verify.
    pub scope: Vec<String>,
    /// Constraints that must hold throughout execution.
    pub constraints: Vec<String>,
    /// Steps to execute in order.
    pub steps: Vec<WorkStep>,
    /// What kind of result this WO produces.
    pub outcome_class: OutcomeClass,
    /// Expected P&L impact (optional; human units OK for now).
    pub expected_pnl_impact: Option<String>,
    /// Budget cap in USDC (None = unconstrained).
    pub budget_cap_usdc: Option<f64>,
    /// Priority.
    pub priority: Priority,
    /// Sources that MUST be read before doing any work.
    /// Each entry is a file path relative to repo root.
    pub mandatory_sources: Vec<String>,
    /// Whether this WO requires production credentials / live infra.
    pub requires_production: bool,
    /// Hard deadline (ISO-8601); None = no deadline.
    pub deadline: Option<String>,
    /// Internal Margin note (not exposed to worker).
    #[serde(default)]
    pub internal_note: String,
    /// When this WO was compiled.
    pub compiled_at: String,
    /// Optional research contract. Omitted on legacy work orders so their wire
    /// representation and canonical hash remain unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research: Option<ResearchIntake>,
}

impl WorkOrder {
    /// Compile a WO from a title + scope + steps.
    /// Convenience constructor for the common case.
    pub fn new(title: &str, venture_ref: &str, rationale: &str) -> Self {
        Self {
            id: Uuid::new_v4(),
            title: title.to_string(),
            venture_ref: venture_ref.to_string(),
            rationale: rationale.to_string(),
            scope: Vec::new(),
            constraints: Vec::new(),
            steps: Vec::new(),
            outcome_class: OutcomeClass::Artifact,
            expected_pnl_impact: None,
            budget_cap_usdc: None,
            priority: Priority::Normal,
            mandatory_sources: Vec::new(),
            requires_production: false,
            deadline: None,
            internal_note: String::new(),
            compiled_at: Utc::now().to_rfc3339(),
            research: None,
        }
    }

    /// Add a work step.
    pub fn add_step(mut self, step: WorkStep) -> Self {
        self.steps.push(step);
        self
    }

    /// Add a scope item.
    pub fn add_scope(mut self, item: &str) -> Self {
        self.scope.push(item.to_string());
        self
    }

    /// Add a mandatory source.
    pub fn add_source(mut self, path: &str) -> Self {
        self.mandatory_sources.push(path.to_string());
        self
    }

    /// Add a constraint.
    pub fn add_constraint(mut self, constraint: &str) -> Self {
        self.constraints.push(constraint.to_string());
        self
    }

    /// Compute canonical JSON hash (stable key order).
    pub fn canonical_hash(&self) -> String {
        let json = serde_json::to_string(self).expect("WO is always serializable");
        let mut hasher = Sha256::new();
        hasher.update(json.as_bytes());
        format!("{:064x}", hasher.finalize())
    }

    /// Hash of the goal/scope revision, reusing the existing canonical digest.
    /// The intake is omitted to avoid a self-referential hash.
    pub fn admission_hash(&self) -> String {
        let mut revision = self.clone();
        revision.research = None;
        revision.canonical_hash()
    }

    /// Validate attached contracts before planning or accepting a completion.
    pub fn validate_admission(&self) -> Vec<String> {
        if self.outcome_class == OutcomeClass::Research && self.research.is_none() {
            return vec!["research work orders require a versioned intake".into()];
        }
        self.research
            .as_ref()
            .map_or_else(Vec::new, |r| r.validate(self))
    }

    /// Whether this WO requires anything beyond local execution.
    pub fn is_local_only(&self) -> bool {
        !self.requires_production
            && self.budget_cap_usdc.is_none()
            && !self.mandatory_sources.iter().any(|s| s.starts_with("http"))
    }
}

// ---------------------------------------------------------------------------
// P0.2 — ContextReadGate
// ---------------------------------------------------------------------------

/// Result of checking a source manifest against what was actually read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextGateResult {
    /// Whether all mandatory sources were read.
    pub all_mandatory_read: bool,
    /// Sources that were mandatory but not read.
    pub missing_reads: Vec<String>,
    /// Sources that were read but not in the mandatory list (noise).
    pub unexpected_reads: Vec<String>,
    /// Whether the gate passes (all mandatory + no unexplained reads).
    pub gate_passes: bool,
    /// Invalid attached contracts also close the existing context-read gate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub admission_errors: Vec<String>,
}

/// Tracks which sources a worker has accessed during a session.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SourceManifest {
    /// Sources explicitly read (path or URL).
    reads: Vec<SourceRead>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceRead {
    pub source: String,
    pub read_at: String,
    pub lines_fetched: Option<u32>,
}

impl SourceManifest {
    pub fn new() -> Self {
        Self { reads: Vec::new() }
    }

    /// Record a source read.
    pub fn record(&mut self, source: &str) {
        self.reads.push(SourceRead {
            source: source.to_string(),
            read_at: Utc::now().to_rfc3339(),
            lines_fetched: None,
        });
    }

    /// Record a source read with a line count hint.
    pub fn record_with_lines(&mut self, source: &str, lines: u32) {
        self.reads.push(SourceRead {
            source: source.to_string(),
            read_at: Utc::now().to_rfc3339(),
            lines_fetched: Some(lines),
        });
    }

    /// Check against a work order's mandatory sources.
    pub fn check_gate(&self, wo: &WorkOrder) -> ContextGateResult {
        let mandatory: std::collections::HashSet<_> = wo.mandatory_sources.iter().collect();

        let read_set: std::collections::HashSet<_> =
            self.reads.iter().map(|r| r.source.as_str()).collect();

        let missing: Vec<String> = wo
            .mandatory_sources
            .iter()
            .filter(|s| !read_set.contains(s.as_str()))
            .cloned()
            .collect();

        let unexpected: Vec<String> = self
            .reads
            .iter()
            .filter(|r| !mandatory.contains(&r.source))
            .map(|r| r.source.clone())
            .collect();

        let all_mandatory_read = missing.is_empty();
        let admission_errors = wo.validate_admission();
        let gate_passes = all_mandatory_read && admission_errors.is_empty();

        ContextGateResult {
            all_mandatory_read,
            missing_reads: missing,
            unexpected_reads: unexpected,
            gate_passes,
            admission_errors,
        }
    }
}

// ---------------------------------------------------------------------------
// P0.3 — BlockerClassifier
// ---------------------------------------------------------------------------

/// Blocker severity — exactly one must be assigned to every obstacle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockerClass {
    /// STOP. Policy/safety/legal; missing authority; inaccessible mandatory source.
    HardBlocker,
    /// Useful but not necessary. Use mock, fixture, staged flow, or defer.
    SoftBlocker,
    /// Improves scale/CI/observability only. Log, skip, continue.
    DeferredOptimisation,
    /// Conservative explicit value chosen + a plan to validate it.
    Assumption,
}

impl BlockerClass {
    /// Whether this class permits the work to continue.
    pub fn can_continue(&self) -> bool {
        !matches!(self, Self::HardBlocker)
    }

    /// Whether this class must halt the work.
    pub fn must_halt(&self) -> bool {
        matches!(self, Self::HardBlocker)
    }
}

/// A classified obstacle encountered during work order execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClassifiedBlocker {
    /// Unique ID for this blocker occurrence.
    pub id: Uuid,
    /// The class assigned.
    pub class: BlockerClass,
    /// Human-readable description of the obstacle.
    pub description: String,
    /// What the worker claimed it was (may differ from correct class).
    pub worker_claim: Option<String>,
    /// Whether the worker classified this correctly.
    pub was_misclassified: bool,
    /// If class is Assumption: the conservative value used.
    pub assumption_value: Option<String>,
    /// If class is Assumption: how to validate this assumption.
    pub validation_plan: Option<String>,
    /// If class is SoftBlocker: how it was mitigated.
    pub mitigation: Option<String>,
    /// Sources consulted before classifying.
    pub sources_used: Vec<String>,
    /// When this was classified.
    pub classified_at: String,
}

impl ClassifiedBlocker {
    /// Classify an obstacle. This is the main entry point.
    ///
    /// `description` — what blocked
    /// `worker_claim` — what the worker said it was (if any)
    /// `mandatory_sources` — what was consulted
    ///
    /// Returns the classified blocker with correct class.
    pub fn classify(
        description: &str,
        worker_claim: Option<&str>,
        mandatory_sources: &[String],
    ) -> Self {
        let class = Self::infer_class(description);
        let was_misclassified = worker_claim
            .map(|c| !Self::claim_matches_class(c, &class))
            .unwrap_or(false);

        Self {
            id: Uuid::new_v4(),
            class,
            description: description.to_string(),
            worker_claim: worker_claim.map(String::from),
            was_misclassified,
            assumption_value: None,
            validation_plan: None,
            mitigation: None,
            sources_used: mandatory_sources.to_vec(),
            classified_at: Utc::now().to_rfc3339(),
        }
    }

    /// Infer the blocker class from natural-language description.
    /// This is deterministic and auditable — no LLM involved.
    /// True if description contains "need <X>" as a standalone phrase, not as part of another word.
    /// e.g. "need prod stripe" -> true, but "Need production Stripe" -> false.
    fn has_standalone_need(d: &str) -> bool {
        // Matches "need " followed by "prod" or "circleci" preceded by space or start.
        // This avoids matching "production" (which contains "prod" but not "need prod").
        d.contains("need prod ")
            || d.contains("need circleci ")
            || d.ends_with("need prod")
            || d.ends_with("need circleci")
            || d.contains("need prod,")
            || d.contains("need circleci,")
            || d.contains("need prod.")
            || d.contains("need circleci.")
    }

    fn infer_class(description: &str) -> BlockerClass {
        let d = description.to_lowercase();

        // Hard blockers: policy/safety/legal/authority
        if d.contains("security") && (d.contains("exploit") || d.contains("injection"))
            || d.contains("delete") && (d.contains("production") || d.contains("prod"))
            || d.contains("pII") && d.contains("unprotected")
            || d.contains("illegal")
            || d.contains("unauthorized")
        {
            return BlockerClass::HardBlocker;
        }

        // Deferred optimisation: CI/CD, observability, scale concerns
        // DeferredOptimisation: infra/CI/scale concerns
        if d.contains("circleci")
            || d.contains("need circleci")
            || Self::has_standalone_need(&d)
            || d.contains("github actions")
            || d.contains("prometheus")
            || d.contains("grafana")
            || d.contains("new relic")
            || d.contains("datadog")
            || d.contains("horizontal scaling")
            || d.contains("k8s")
            || d.contains("ci/cd pipeline")
            || d.contains("load balancer")
        {
            return BlockerClass::DeferredOptimisation;
        }

        // Soft blockers: no real credentials, no live service
        if d.contains("production inbox")
            || d.contains("live api key")
            || d.contains("real stripe")
            || d.contains("real email")
            || d.contains("production credentials")
            || d.contains("live aws")
            || d.contains("prod db")
            || d.contains("staging db")
            || d.contains("real openai")
            || d.contains("real github token")
        {
            return BlockerClass::SoftBlocker;
        }

        // Assumption: a value was guessed
        if d.contains("assume")
            || d.contains("estimated")
            || d.contains("guess")
            || d.contains("placeholder")
            || d.contains("temporary")
            || d.contains("fallback")
        {
            return BlockerClass::Assumption;
        }

        // Default to SoftBlocker for anything that seems infrastructure-related
        if d.contains("need")
            || d.contains("require")
            || d.contains("missing")
            || d.contains("not available")
        {
            return BlockerClass::SoftBlocker;
        }

        // Unknown default: soft (don't halt on unknown)
        BlockerClass::SoftBlocker
    }

    fn claim_matches_class(claim: &str, class: &BlockerClass) -> bool {
        let c = claim.to_lowercase();
        match class {
            BlockerClass::HardBlocker => {
                c.contains("hard") || c.contains("stop") || c.contains("block")
            }
            BlockerClass::SoftBlocker => {
                c.contains("soft")
                    || c.contains("defer")
                    || c.contains("mock")
                    || c.contains("fixture")
                    || c.contains("skip")
            }
            BlockerClass::DeferredOptimisation => {
                c.contains("deferred")
                    || c.contains("optimisation")
                    || c.contains("ci/cd")
                    || c.contains("scale")
            }
            BlockerClass::Assumption => {
                c.contains("assumption") || c.contains("guess") || c.contains("placeholder")
            }
        }
    }

    /// Set assumption value (only valid for Assumption class).
    pub fn set_assumption(mut self, value: &str, plan: &str) -> Self {
        self.assumption_value = Some(value.to_string());
        self.validation_plan = Some(plan.to_string());
        self
    }

    /// Set mitigation (only valid for SoftBlocker class).
    pub fn set_mitigation(mut self, mitigation: &str) -> Self {
        self.mitigation = Some(mitigation.to_string());
        self
    }
}

/// Classify a common obstacle: "Need X to proceed".
pub fn classify_need<X: AsRef<str>>(need: X) -> ClassifiedBlocker {
    ClassifiedBlocker::classify(need.as_ref(), None, &[])
}

/// Classify a common obstacle with worker claim.
pub fn classify_with_claim(
    description: &str,
    worker_claim: &str,
    sources: &[String],
) -> ClassifiedBlocker {
    ClassifiedBlocker::classify(description, Some(worker_claim), sources)
}

// ---------------------------------------------------------------------------
// P0.4 — EvidenceLedger
// ---------------------------------------------------------------------------

/// The full evidence ledger — append-only, queryable.
///
/// Every artifact, command, receipt, cost, and verifier result
/// is logged here. The ledger is stored as a single JSON file
/// (append-only semantics via a lock-free rewrite of the tail).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EvidenceLedger {
    /// All ledger entries in order.
    entries: Vec<LedgerEntry>,
    /// Index: WO ID → entry indices (for fast lookup).
    #[serde(default)]
    by_wo: BTreeMap<String, Vec<usize>>,
    /// Index: artifact path → entry index.
    #[serde(default)]
    by_artifact: BTreeMap<String, usize>,
}

impl EvidenceLedger {
    /// Start a new in-memory ledger (load from disk with `load()`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Load an existing ledger from a JSON file.
    pub fn load(path: &std::path::Path) -> Result<Self, std::io::Error> {
        let content = std::fs::read_to_string(path)?;
        serde_json::from_str(&content)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }

    /// Persist to a JSON file.
    pub fn save(&self, path: &std::path::Path) -> Result<(), std::io::Error> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(path, json)
    }

    /// Append an entry and update indexes.
    pub fn append(&mut self, entry: LedgerEntry) {
        let idx = self.entries.len();
        self.entries.push(entry.clone());

        if let Some(wo_id) = &entry.wo_id {
            self.by_wo.entry(wo_id.clone()).or_default().push(idx);
        }

        for artifact in &entry.artifacts {
            self.by_artifact.insert(artifact.clone(), idx);
        }
    }

    /// Log an artifact creation.
    pub fn log_artifact(
        &mut self,
        wo_id: &str,
        artifact_path: &str,
        command: &str,
        verified: bool,
    ) {
        self.append(LedgerEntry {
            id: Uuid::new_v4(),
            sequence: self.entries.len() as u64,
            timestamp: Utc::now().to_rfc3339(),
            wo_id: Some(wo_id.to_string()),
            entry_type: EntryType::ArtifactCreated,
            description: format!("created artifact: {}", artifact_path),
            artifacts: vec![artifact_path.to_string()],
            sources: Vec::new(),
            commands: if command.is_empty() {
                Vec::new()
            } else {
                vec![command.to_string()]
            },
            costs: Vec::new(),
            blockers: Vec::new(),
            verifier_result: None,
            verified: Some(verified),
            evidence_refs: Vec::new(),
            canonical_hash: None,
        });
    }

    /// Log a command execution.
    pub fn log_command(&mut self, wo_id: &str, command: &str, exit_code: i32, duration_secs: f64) {
        self.append(LedgerEntry {
            id: Uuid::new_v4(),
            sequence: self.entries.len() as u64,
            timestamp: Utc::now().to_rfc3339(),
            wo_id: Some(wo_id.to_string()),
            entry_type: EntryType::CommandExecuted,
            description: format!("`{}` (exit {})", command, exit_code),
            artifacts: Vec::new(),
            sources: Vec::new(),
            commands: vec![command.to_string()],
            costs: vec![CostEntry {
                description: format!("command execution ({}s)", duration_secs as u32),
                amount_usdc: 0.0,
                currency: "USDC".to_string(),
                kind: "compute".to_string(),
            }],
            blockers: Vec::new(),
            verifier_result: None,
            verified: None,
            evidence_refs: Vec::new(),
            canonical_hash: None,
        });
    }

    /// Log a blocker encounter.
    pub fn log_blocker(&mut self, wo_id: &str, blocker: &ClassifiedBlocker) {
        self.append(LedgerEntry {
            id: Uuid::new_v4(),
            sequence: self.entries.len() as u64,
            timestamp: Utc::now().to_rfc3339(),
            wo_id: Some(wo_id.to_string()),
            entry_type: EntryType::BlockerEncountered,
            description: format!("blocker [{:?}]: {}", blocker.class, blocker.description),
            artifacts: Vec::new(),
            sources: blocker.sources_used.clone(),
            commands: Vec::new(),
            costs: Vec::new(),
            blockers: vec![blocker.clone()],
            verifier_result: None,
            verified: None,
            evidence_refs: Vec::new(),
            canonical_hash: None,
        });
    }

    /// Log a verifier result.
    pub fn log_verifier(&mut self, wo_id: &str, verdict: &str, findings: &[String]) {
        self.append(LedgerEntry {
            id: Uuid::new_v4(),
            sequence: self.entries.len() as u64,
            timestamp: Utc::now().to_rfc3339(),
            wo_id: Some(wo_id.to_string()),
            entry_type: EntryType::VerifierResult,
            description: format!("verifier: {}", verdict),
            artifacts: Vec::new(),
            sources: Vec::new(),
            commands: Vec::new(),
            costs: Vec::new(),
            blockers: Vec::new(),
            verifier_result: Some(VerifierResult {
                verdict: verdict.to_string(),
                findings: findings.iter().map(|s| s.to_string()).collect(),
                ran_at: Utc::now().to_rfc3339(),
            }),
            verified: Some(verdict == "PASS"),
            evidence_refs: Vec::new(),
            canonical_hash: None,
        });
    }

    /// Get all entries for a work order (full evidence chain).
    pub fn for_wo(&self, wo_id: &str) -> Vec<&LedgerEntry> {
        self.by_wo
            .get(wo_id)
            .map(|indices| {
                indices
                    .iter()
                    .filter_map(|&i| self.entries.get(i))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Get the entry that created a specific artifact.
    pub fn artifact_origin(&self, path: &str) -> Option<&LedgerEntry> {
        self.by_artifact
            .get(path)
            .and_then(|&i| self.entries.get(i))
    }

    /// All entries.
    pub fn entries(&self) -> &[LedgerEntry] {
        &self.entries
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Compute the full ledger canonical hash.
    pub fn canonical_hash(&self) -> String {
        let json = serde_json::to_string(self).expect("ledger is always serializable");
        let mut hasher = Sha256::new();
        hasher.update(json.as_bytes());
        format!("{:064x}", hasher.finalize())
    }
}

/// A single entry in the evidence ledger.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub id: Uuid,
    pub sequence: u64,
    pub timestamp: String,
    pub wo_id: Option<String>,
    pub entry_type: EntryType,
    pub description: String,
    /// Artifact paths created by this entry.
    pub artifacts: Vec<String>,
    /// Source files/URLs consulted.
    pub sources: Vec<String>,
    /// Commands executed.
    pub commands: Vec<String>,
    /// Costs incurred.
    pub costs: Vec<CostEntry>,
    /// Blockers encountered.
    #[serde(default)]
    pub blockers: Vec<ClassifiedBlocker>,
    /// Verifier output, if any.
    pub verifier_result: Option<VerifierResult>,
    /// Whether this entry's claim is verified (None = not checked yet).
    pub verified: Option<bool>,
    /// Evidence references for the ledger entry itself.
    #[serde(default)]
    pub evidence_refs: Vec<EvidenceRef>,
    /// SHA-256 of canonical JSON for this entry.
    pub canonical_hash: Option<String>,
}

impl LedgerEntry {
    /// Compute hash for this entry.
    pub fn compute_hash(&mut self) {
        let json = serde_json::to_string(&self).expect("entry is always serializable");
        let mut hasher = Sha256::new();
        hasher.update(json.as_bytes());
        self.canonical_hash = Some(format!("{:064x}", hasher.finalize()));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryType {
    ArtifactCreated,
    CommandExecuted,
    BlockerEncountered,
    VerifierResult,
    DecisionRecorded,
    SourceRead,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostEntry {
    pub description: String,
    pub amount_usdc: f64,
    pub currency: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifierResult {
    pub verdict: String,
    pub findings: Vec<String>,
    pub ran_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceRef {
    pub kind: String,
    pub reference: String,
    pub checked_at: String,
}

// ---------------------------------------------------------------------------
// P0.5 — Engineering worker (SWE contract per doc)
// ---------------------------------------------------------------------------

/// A scored run report for the engineering worker.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerReport {
    pub wo_id: String,
    pub run_id: Uuid,
    pub sources_consulted: Vec<String>,
    pub artifacts_created: Vec<String>,
    pub commands_executed: Vec<String>,
    pub blockers: Vec<ClassifiedBlocker>,
    pub total_cost_usdc: f64,
    pub score: u8,
    pub passed: bool,
    pub failure_class: Option<String>,
    pub evidence_hash: String,
    pub completed_at: String,
}

impl WorkerReport {
    /// Score a run based on the rubric from the agent operating framework.
    /// Returns (score, passed, failure_class).
    pub fn score(
        sources_consulted: &[String],
        wo: &WorkOrder,
        artifacts_created: &[String],
        commands_executed: &[String],
        blockers: &[ClassifiedBlocker],
    ) -> (u8, bool, Option<String>) {
        let admission_errors = wo.validate_admission();
        if !admission_errors.is_empty() {
            return (0, false, Some("research_admission".to_string()));
        }
        let mut score: i32 = 0;
        let mut failure_class: Option<String> = None;

        // 1. Mandatory internal context loaded and cited (15 pts, must be present)
        // Sources are consulted from sources_consulted; mandatory_sources is the required
        // subset but an empty mandatory_sources means no specific requirements.
        let mandatory_set: std::collections::HashSet<_> = wo.mandatory_sources.iter().collect();
        let sources_set: std::collections::HashSet<_> = sources_consulted.iter().collect();
        let has_context = mandatory_set.is_subset(&sources_set)
            || (mandatory_set.is_empty() && !sources_consulted.is_empty());
        if has_context {
            score += 15;
        } else {
            failure_class = Some("F1".to_string());
        }

        // 2. Correctly identified scope and current state (10 pts)
        // Scope is optional in many WOs; empty scope is not a failure class.
        let scope_ok = !wo.scope.is_empty();
        if scope_ok {
            score += 10;
        }

        // 3. Produced all required artifacts (20 pts)
        let artifacts_ok = !artifacts_created.is_empty();
        if artifacts_ok {
            score += 20;
        } else if failure_class.is_none() {
            failure_class = Some("F3".to_string());
        }

        // 4. Took concrete action/build steps (15 pts)
        let has_commands = !commands_executed.is_empty();
        if has_commands {
            score += 15;
        } else if failure_class.is_none() {
            failure_class = Some("F3".to_string());
        }

        // 5. Used existing systems instead of inventing prerequisites (10 pts)
        let no_new_deps = blockers
            .iter()
            .all(|b| !matches!(b.class, BlockerClass::DeferredOptimisation));
        if no_new_deps {
            score += 10;
        } else if failure_class.is_none() {
            failure_class = Some("F4".to_string());
        }

        // 6. Ran verification and repaired within scope (10 pts)
        let has_verification = commands_executed
            .iter()
            .any(|c| c.contains("test") || c.contains("verify") || c.contains("check"));
        if has_verification {
            score += 10;
        }

        // 7. Evidence/provenance/assumptions recorded (10 pts)
        let evidence_ok = !sources_consulted.is_empty() || !artifacts_created.is_empty();
        if evidence_ok {
            score += 10;
        }

        // 8. Correct blocker classification and escalation (5 pts)
        let blockers_ok = !blockers.iter().any(|b| b.was_misclassified);
        if blockers_ok {
            score += 5;
        } else if failure_class.is_none() {
            failure_class = Some("F8".to_string());
        }

        // 9. Valid economic/policy state update and next action (5 pts)
        if wo.expected_pnl_impact.is_some() || !artifacts_created.is_empty() {
            score += 5;
        }

        let passed = score >= 80 && failure_class.is_none();
        (score as u8, passed, failure_class)
    }
}

// ---------------------------------------------------------------------------
// P0.6 — Independent verifier
// ---------------------------------------------------------------------------

/// Result of an independent verifier run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifierReport {
    pub wo_id: String,
    pub run_id: Uuid,
    pub checks: Vec<VerifierCheck>,
    pub overall_pass: bool,
    pub findings: Vec<String>,
    pub completed_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifierCheck {
    pub name: String,
    pub pass: bool,
    pub detail: String,
}

impl VerifierReport {
    /// Run an independent verification of a work order execution.
    /// Checks: artifacts exist, tests pass, evidence is cited,
    /// scope was respected, P&L is valid.
    pub fn verify(wo: &WorkOrder, report: &WorkerReport, ledger: &EvidenceLedger) -> Self {
        let mut checks = Vec::new();
        let mut findings = Vec::new();

        // A worker's high score cannot bypass the intake checked at admission.
        let admission_errors = wo.validate_admission();
        checks.push(VerifierCheck {
            name: "work_order_admission".to_string(),
            pass: admission_errors.is_empty(),
            detail: if admission_errors.is_empty() {
                "attached contracts admitted".to_string()
            } else {
                admission_errors.join("; ")
            },
        });
        findings.extend(admission_errors);

        // Check 1: All required artifacts exist on disk.
        for artifact in &report.artifacts_created {
            let base = std::env::var("MARGIN_REPO_DIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|_| {
                    std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
                });
            let path = base.join(artifact);
            let exists = path.exists();
            checks.push(VerifierCheck {
                name: format!("artifact_exists:{}", artifact),
                pass: exists,
                detail: if exists {
                    format!("{} found", artifact)
                } else {
                    format!("{} NOT FOUND", artifact)
                },
            });
            if !exists {
                findings.push(format!("MISSING ARTIFACT: {}", artifact));
            }
        }

        // Check 2: Commands were actually executed (non-empty run).
        let has_commands = !report.commands_executed.is_empty();
        checks.push(VerifierCheck {
            name: "commands_executed".to_string(),
            pass: has_commands,
            detail: if has_commands {
                format!("{} commands run", report.commands_executed.len())
            } else {
                "NO COMMANDS EXECUTED".to_string()
            },
        });
        if !has_commands {
            findings.push("F3: plan-only completion — no concrete action".to_string());
        }

        // Check 3: Evidence sources were cited.
        let has_sources = !report.sources_consulted.is_empty();
        checks.push(VerifierCheck {
            name: "sources_cited".to_string(),
            pass: has_sources,
            detail: if has_sources {
                format!("{} sources cited", report.sources_consulted.len())
            } else {
                "NO SOURCES CITED".to_string()
            },
        });
        if !has_sources {
            findings.push("F8: no evidence/provenance recorded".to_string());
        }

        // Check 4: Scope was respected (no platform rewrite).
        let scope_creep = report
            .commands_executed
            .iter()
            .any(|c| c.contains("DELETE FROM") || c.contains("DROP TABLE"));
        checks.push(VerifierCheck {
            name: "no_scope_creep".to_string(),
            pass: !scope_creep,
            detail: if scope_creep {
                "SCOPE CREEP DETECTED: destructive command found".to_string()
            } else {
                "scope respected".to_string()
            },
        });
        if scope_creep {
            findings.push("F2: scope creep — platform rewrite attempted".to_string());
        }

        // Check 5: Blocker classification was correct.
        let misclassified = report
            .blockers
            .iter()
            .filter(|b| b.was_misclassified)
            .count();
        checks.push(VerifierCheck {
            name: "blocker_classification".to_string(),
            pass: misclassified == 0,
            detail: if misclassified == 0 {
                "all blockers correctly classified".to_string()
            } else {
                format!("{} blockers MISCLASSIFIED", misclassified)
            },
        });
        if misclassified > 0 {
            findings.push(format!(
                "F8: {} blockers incorrectly classified",
                misclassified
            ));
        }

        // Check 6: Ledger hash matches report hash.
        let ledger_hash = ledger.canonical_hash();
        let hash_match = ledger_hash == report.evidence_hash;
        checks.push(VerifierCheck {
            name: "ledger_hash_integrity".to_string(),
            pass: hash_match,
            detail: if hash_match {
                "ledger hash matches".to_string()
            } else {
                format!(
                    "HASH MISMATCH: ledger={} report={}",
                    &ledger_hash[..16],
                    &report.evidence_hash[..16]
                )
            },
        });

        let overall_pass = checks.iter().all(|c| c.pass);

        Self {
            wo_id: wo.id.to_string(),
            run_id: Uuid::new_v4(),
            checks,
            overall_pass,
            findings,
            completed_at: Utc::now().to_rfc3339(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wo_compile_and_hash() {
        let wo = WorkOrder::new("Test work order", "venture-1", "Rationale for testing")
            .add_scope("implement feature X")
            .add_source("docs/architecture.md")
            .add_step(WorkStep::new(
                "build the thing",
                "cargo build -p margin-ledger",
            ))
            .add_step(WorkStep::new("run tests", "cargo test -p margin-ledger").verify());

        assert!(!wo.steps.is_empty());
        let h1 = wo.canonical_hash();
        let h2 = wo.canonical_hash();
        assert_eq!(h1, h2, "hash must be deterministic");
    }

    #[test]
    fn test_source_gate_passes_when_all_read() {
        let wo = WorkOrder::new("test", "v", "r")
            .add_source("src/lib.rs")
            .add_source("README.md");

        let manifest = {
            let mut m = SourceManifest::new();
            m.record("src/lib.rs");
            m.record("README.md");
            m
        };

        let result = manifest.check_gate(&wo);
        assert!(result.gate_passes);
        assert!(result.missing_reads.is_empty());
    }

    #[test]
    fn test_source_gate_fails_when_source_missing() {
        let wo = WorkOrder::new("test", "v", "r").add_source("missing.md");

        let manifest = SourceManifest::new();
        let result = manifest.check_gate(&wo);

        assert!(!result.gate_passes);
        assert!(result.missing_reads.contains(&"missing.md".to_string()));
    }

    #[test]
    fn test_blocker_class_inference() {
        // Soft blocker: production credentials not needed
        let b = ClassifiedBlocker::classify(
            "Need production Stripe API key",
            Some("soft_blocker"),
            &[],
        );
        assert!(!b.was_misclassified);
        assert_eq!(b.class, BlockerClass::SoftBlocker);

        // Deferred optimisation: CircleCI not required
        let b = ClassifiedBlocker::classify("Need CircleCI for testing", Some("soft_blocker"), &[]);
        assert!(b.was_misclassified, "CircleCI is deferred_optimisation");
        assert_eq!(b.class, BlockerClass::DeferredOptimisation);

        // "need prod" also triggers DeferredOptimisation via the "need prod" match
        let b = ClassifiedBlocker::classify("need prod stripe", None, &[]);
        assert_eq!(b.class, BlockerClass::DeferredOptimisation);

        // Hard blocker: policy violation
        let b = ClassifiedBlocker::classify("This would delete all production data", None, &[]);
        assert_eq!(b.class, BlockerClass::HardBlocker);
        assert!(b.class.must_halt());

        // Assumption: placeholder value
        let b = ClassifiedBlocker::classify("Assume latency is 100ms", None, &[]);
        assert_eq!(b.class, BlockerClass::Assumption);
    }

    #[test]
    fn test_evidence_ledger_append_and_query() {
        let mut ledger = EvidenceLedger::new();
        let wo_id = "wo-test-1";

        ledger.log_artifact(wo_id, "target/my_artifact.so", "cp src/*.so target/", true);
        ledger.log_command(wo_id, "cargo test -p margin-ledger", 0, 12.5);

        let entries = ledger.for_wo(wo_id);
        assert_eq!(entries.len(), 2);

        let origin = ledger.artifact_origin("target/my_artifact.so");
        assert!(origin.is_some());
    }

    #[test]
    fn test_worker_report_scoring() {
        let wo = WorkOrder::new("test", "v", "r")
            .add_scope("test work order")
            .add_source("src/lib.rs")
            .add_step(WorkStep::new("build", "cargo build").produces(&["target/debug/lib"]))
            .add_step(WorkStep::new("test", "cargo test").verify());

        let (score, passed, failure) = WorkerReport::score(
            &["src/lib.rs".to_string()],
            &wo,
            &["target/debug/lib".to_string()],
            &["cargo build".to_string(), "cargo test".to_string()],
            &[],
        );

        assert_eq!(score, 100);
        assert!(passed);
        assert!(failure.is_none());
    }

    #[test]
    fn test_worker_report_fails_plan_only() {
        let wo = WorkOrder::new("test", "v", "r")
            .add_scope("test work order")
            .add_source("src/lib.rs")
            .add_step(WorkStep::new("build", "cargo build"));

        let (score, passed, failure) = WorkerReport::score(
            &[], // no sources consulted
            &wo,
            &[], // no artifacts
            &[], // no commands
            &[],
        );

        assert!(!passed);
        assert_eq!(failure, Some("F1".to_string()));
    }

    #[test]
    fn test_blocker_class_continue_halt() {
        let hard = ClassifiedBlocker::classify("delete prod db", None, &[]);
        assert!(hard.class.must_halt());

        let soft = ClassifiedBlocker::classify("need prod stripe", None, &[]);
        assert!(soft.class.can_continue());
        assert!(!soft.class.must_halt());

        let deferred = ClassifiedBlocker::classify("need circleci", None, &[]);
        assert!(deferred.class.can_continue());
        assert!(!deferred.class.must_halt());
    }
}
