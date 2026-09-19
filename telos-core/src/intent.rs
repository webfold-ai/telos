//! Step 2 of the completion loop (agent-completion-governance-intent.md §4):
//! "a short, structured statement of what the agent is about to try, made
//! before any tool call. An intent has an actor, a target, and a stated
//! reason." (§3)

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// `sondera_flagged`: §5.4 -- "a session already flagged unsafe by Sondera
/// SHOULD fail Telos's gate too." Telos-core does not read `~/.sondera/`
/// itself (that is a caller-side signal, wired at the policy-gate layer);
/// this field is where a caller records that signal onto the intent record
/// before the gate runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Intent {
    pub id: Uuid,
    pub actor: String,
    pub target: String,
    pub reason: String,
    pub stated_at: DateTime<Utc>,
    pub sondera_flagged: bool,
}

impl Intent {
    pub fn new(
        actor: impl Into<String>,
        target: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            actor: actor.into(),
            target: target.into(),
            reason: reason.into(),
            stated_at: Utc::now(),
            sondera_flagged: false,
        }
    }

    pub fn flagged_by_sondera(mut self) -> Self {
        self.sondera_flagged = true;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_intent_is_not_flagged_by_default() {
        let i = Intent::new("agent-a", "repo:telos", "add telos-core");
        assert!(!i.sondera_flagged);
        assert_eq!(i.actor, "agent-a");
    }

    #[test]
    fn flagged_by_sondera_sets_the_flag() {
        let i = Intent::new("agent-a", "repo:telos", "add telos-core").flagged_by_sondera();
        assert!(i.sondera_flagged);
    }
}
