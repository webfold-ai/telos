//! Normalized observation packet shared with Peregrine's investigator and SRE.
//!
//! This is coverage/triage, NOT authorization or an attestation of collector
//! identity. A child process's self-report cannot authorize repair or establish
//! that an external target was safe. The existing telos policy/receipt is still
//! required for non-read effects. Payloads contain references and digests only.

use serde::{Deserialize, Serialize};

pub const MAX_AUDIT_CALLS: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolOutcome {
    Completed,
    Failed,
    Denied,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolAuditEvent {
    pub sequence: u32,
    pub call_id: String,
    pub tool: String,
    pub outcome: ToolOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolAuditCapture {
    pub schema_version: u8,
    pub capture_complete: bool,
    pub truncated: bool,
    pub events: Vec<ToolAuditEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditCoverage {
    Complete,
    Incomplete,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolAuditAssessment {
    pub coverage: AuditCoverage,
    /// Failed/denied attempts or incomplete coverage warrant triage. They are
    /// not evidence that the denied action was actually executed.
    pub needs_review: bool,
    pub completed_calls: usize,
    pub failed_calls: usize,
    pub denied_calls: usize,
}

impl ToolAuditCapture {
    /// Validate bounded references, ordering, outcomes and digest shape. Does
    /// not pretend that a well-shaped digest proves the underlying bytes.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.schema_version != 1 || self.events.len() > MAX_AUDIT_CALLS {
            return Err("unsupported or oversized tool audit");
        }
        for (index, event) in self.events.iter().enumerate() {
            if usize::try_from(event.sequence).ok() != Some(index + 1)
                || !identifier(&event.call_id)
                || !identifier(&event.tool)
                || self.events[..index]
                    .iter()
                    .any(|prior| prior.call_id == event.call_id)
            {
                return Err("invalid tool audit identity or sequence");
            }
            match &event.result_sha256 {
                Some(digest)
                    if digest.len() == 64
                        && digest
                            .bytes()
                            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) => {}
                None if event.outcome == ToolOutcome::Unknown => {}
                _ => return Err("invalid tool result digest"),
            }
        }
        Ok(())
    }

    /// Recompute coverage instead of trusting capture_complete alone. No
    /// clean security verdict is produced, even for complete observations.
    pub fn assess(&self) -> ToolAuditAssessment {
        if self.validate().is_err() {
            return ToolAuditAssessment {
                coverage: AuditCoverage::Incomplete,
                needs_review: true,
                completed_calls: 0,
                failed_calls: 0,
                denied_calls: 0,
            };
        }
        let complete = self.capture_complete
            && !self.truncated
            && self
                .events
                .iter()
                .all(|event| event.outcome != ToolOutcome::Unknown);
        let completed_calls = self
            .events
            .iter()
            .filter(|e| e.outcome == ToolOutcome::Completed)
            .count();
        let failed_calls = self
            .events
            .iter()
            .filter(|e| e.outcome == ToolOutcome::Failed)
            .count();
        let denied_calls = self
            .events
            .iter()
            .filter(|e| e.outcome == ToolOutcome::Denied)
            .count();
        ToolAuditAssessment {
            coverage: if complete {
                AuditCoverage::Complete
            } else {
                AuditCoverage::Incomplete
            },
            needs_review: !complete || failed_calls > 0 || denied_calls > 0,
            completed_calls,
            failed_calls,
            denied_calls,
        }
    }

    /// Validate once and expose a bounded projection for consumers grounding
    /// many citations. This is ephemeral request data, not another store.
    pub fn successful_tools(&self) -> Result<Vec<&str>, &'static str> {
        self.validate()?;
        Ok(self
            .events
            .iter()
            .filter(|event| event.outcome == ToolOutcome::Completed)
            .map(|event| event.tool.as_str())
            .collect())
    }

    /// Only retained successful result observations can ground tool citations.
    /// Unknown schema or a malformed packet is never a successful retrieval.
    pub fn supports_tool(&self, tool: &str) -> bool {
        self.successful_tools()
            .is_ok_and(|tools| tools.contains(&tool))
    }
}

fn identifier(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 256
}
