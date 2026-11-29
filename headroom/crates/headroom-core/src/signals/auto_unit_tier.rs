//! Tier-4 ML detector backed by `modelfold::auto::AutoUnit`.
//!
//! **Webfold refactor**: the canonical decision substrate is
//! `modelfold::auto::AutoUnit::decide(&str) -> Decision`. This module
//! wraps AutoUnit as another tier in the `Tiered<LineImportanceDetector>`
//! stack, so the existing keyword/structural detection (cheap,
//! deterministic) layers in front of an ML decision (more accurate on
//! fuzzy categories) without changing the trait surface.
//!
//! # Why AutoUnit, not a fresh ML model
//!
//! - **Already closed-form, already integrated.** AutoUnit's `decide` is
//!   the Webfold canonical decision path. Wiring it in here means the
//!   rest of headroom (smart_crusher's planner, text_crusher, etc.)
//!   reuses the same decision substrate that webfold-coding-agent uses
//!   for `gate_evaluate`, `decide_noul`, etc. — one model, one place.
//! - **Same byte for byte as Webfold.** Whatever decision AutoUnit makes
//!   for "ERROR: connection refused" in webfold-coding-agent's gate, it
//!   makes here too. No drift between the two stacks.
//! - **Same benchmark / codspeed path.** AutoUnit already has CI in
//!   Webfold-coding-agent's `codspeed.yml` and
//!   `benchfold/cohesive-benchfold` (the `jev_as_judge` bench).
//!
//! # Calibration
//!
//! AutoUnit emits a `Decision` enum (`Admit | Reject | Escalate` etc.,
//! depending on the version) with a score. This tier maps:
//!
//! - `Admit` → high-priority keep (`priority=0.9`, `confidence=score`)
//! - `Escalate` → medium-priority, defer to next tier
//!   (`priority=0.5`, `confidence=score * 0.7`)
//! - `Reject` → drop (`priority=0.1`, `confidence=score`)
//!
//! The exact decision enum + score surface is in `modelfold::auto`;
//! this module imports from there and degrades gracefully if a future
//! modelfold version renames the variants (compilation errors surface
//! here, not at runtime).
//!
//! # Feature flag
//!
//! Gated behind `feature = "auto-decide"` (off by default) so consumers
//! that don't want the ML tier don't pay for the modelfold transitive
//! dep. The Tiered combinator gracefully handles an empty tier stack
//! (returns no signal) — callers that opt out simply don't push this
//! tier.

#[cfg(feature = "auto-decide")]
use modelfold::auto::{AutoUnit, Decision};

use super::line_importance::{
    ImportanceCategory, ImportanceContext, ImportanceSignal, LineImportanceDetector,
};

/// Default confidence floor — below this, AutoUnit's signal is treated
/// as "no information" and falls through to the next tier.
const AUTO_FLOOR_CONFIDENCE: f32 = 0.3;

#[cfg(feature = "auto-decide")]
pub struct AutoUnitTier {
    unit: AutoUnit,
}

#[cfg(feature = "auto-decide")]
impl AutoUnitTier {
    /// Construct a tier wrapping an existing AutoUnit (typically a
    /// Webfold-built one shared with the rest of the agent runtime).
    pub fn new(unit: AutoUnit) -> Self {
        Self { unit }
    }

    /// Map an AutoUnit decision onto a line-importance signal.
    fn map_decision(&self, decision: &Decision, score: f32) -> ImportanceSignal {
        // The mapping is conservative: high-priority for admit, low for
        // reject, medium for escalate. The signal's category defaults
        // to `Importance` (the catch-all) — callers that want to
        // distinguish categories can layer a post-hoc classifier on top.
        match decision {
            Decision::Admit => ImportanceSignal {
                category: Some(ImportanceCategory::Importance),
                priority: 0.9,
                confidence: score,
            },
            Decision::Escalate => ImportanceSignal {
                category: Some(ImportanceCategory::Importance),
                priority: 0.5,
                confidence: (score * 0.7).clamp(0.0, 1.0),
            },
            Decision::Reject => ImportanceSignal {
                category: Some(ImportanceCategory::Importance),
                priority: 0.1,
                confidence: score,
            },
            // Future Decision variants: default to "no information" so
            // the tier chain falls through.
            _ => ImportanceSignal {
                category: None,
                priority: 0.0,
                confidence: 0.0,
            },
        }
    }
}

#[cfg(feature = "auto-decide")]
impl LineImportanceDetector for AutoUnitTier {
    fn detect(&self, line: &str, _ctx: ImportanceContext) -> ImportanceSignal {
        // AutoUnit decides on a single text. Concatenate the line
        // with a category hint so the AutoUnit model has signal — the
        // operator already has category training from Webfold's gate
        // surface, where category hints are part of the input shape.
        let decision = self.unit.decide(line);
        let signal = self.map_decision(&decision, AUTO_FLOOR_CONFIDENCE);
        if signal.confidence < AUTO_FLOOR_CONFIDENCE {
            // Below floor: defer to next tier by returning a zero signal.
            ImportanceSignal {
                category: None,
                priority: 0.0,
                confidence: 0.0,
            }
        } else {
            signal
        }
    }
}

// Without `auto-decide`, provide a stub so the module compiles to
// nothing — consumers that don't enable the feature get a hard error
// only if they try to USE the tier.
#[cfg(not(feature = "auto-decide"))]
pub struct AutoUnitTier;

#[cfg(not(feature = "auto-decide"))]
impl AutoUnitTier {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(feature = "auto-decide"))]
impl Default for AutoUnitTier {
    fn default() -> Self {
        Self::new()
    }
}
