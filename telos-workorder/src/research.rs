//! Bounded research intake at the existing WorkOrder/context-read boundary.
//!
//! These are declarative requirements, not commands or authorization. Runtime
//! budgets still belong to the executor. The eight answer slots preserve owner
//! wording: this module does not generate answers or silently choose a catechism.
//! BND-1/BND-4: reject invalid intake before admitting work; identity on valid input.
//! No new store, scheduler, digest, model invocation or mathematical primitive.

use serde::{Deserialize, Serialize};

use crate::WorkOrder;

/// Version 1 research intake, attached to an existing work order.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResearchIntake {
    pub schema_version: u8,
    /// Eight owner-specified questions, in the order in the task's source spec.
    pub answers: [String; 8],
    pub baseline: String,
    pub held_out_partition: String,
    pub negative_control: String,
    pub acceptance: String,
    /// Positive admitted caps; the runtime must enforce them while executing.
    pub max_tool_calls: u64,
    pub max_wall_clock_ms: u64,
    /// Fixed-point spend cap in the executor's declared millionths of currency.
    pub max_cost_microunits: u64,
    /// References to mandatory sources, not a parallel document store.
    pub sources: Vec<String>,
    /// Existing WorkOrder hash with the optional intake omitted. A goal/scope
    /// change requires a new admission instead of silently carrying the old one.
    pub bound_work_order_hash: String,
}

impl ResearchIntake {
    pub(crate) fn validate(&self, wo: &WorkOrder) -> Vec<String> {
        let mut errors = Vec::new();
        if self.schema_version != 1 {
            errors.push("research.schema_version must be 1".into());
        }
        for (i, answer) in self.answers.iter().enumerate() {
            if !bounded_text(answer) {
                errors.push(format!(
                    "research.answers[{}] must contain 1..=8192 bytes",
                    i
                ));
            }
        }
        for (name, value) in [
            ("baseline", self.baseline.as_str()),
            ("held_out_partition", self.held_out_partition.as_str()),
            ("negative_control", self.negative_control.as_str()),
            ("acceptance", self.acceptance.as_str()),
        ] {
            if !bounded_text(value) {
                errors.push(format!("research.{name} must contain 1..=8192 bytes"));
            }
        }
        if self.max_tool_calls == 0 || self.max_wall_clock_ms == 0 || self.max_cost_microunits == 0
        {
            errors.push("research requires positive tool, time and spend caps".into());
        }
        if self.sources.is_empty() || self.sources.len() > 64 {
            errors.push("research.sources must contain 1..=64 required references".into());
        }
        if self
            .sources
            .iter()
            .any(|s| !bounded_text(s) || !wo.mandatory_sources.contains(s))
        {
            errors.push("research sources must be bounded, mandatory WorkOrder sources".into());
        }
        if self.bound_work_order_hash != wo.admission_hash() {
            errors.push("research admission belongs to a different WorkOrder revision".into());
        }
        errors
    }
}

fn bounded_text(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 8192
}
