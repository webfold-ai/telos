//! Step 4 of the completion loop: "the system turns an approved intent into
//! a spec. The spec MUST use RFC 2119 keywords for every requirement it
//! states." (agent-completion-governance-intent.md §4, §3's "Spec"
//! definition). `Rfc2119Keyword` gives every `Requirement` a keyword at the
//! type level -- a requirement cannot be recorded without one, which is the
//! same "no third category" discipline claim-verification-loop.md §1 cites
//! from hashtrinity.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rfc2119Keyword {
    Must,
    MustNot,
    Should,
    ShouldNot,
    May,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Requirement {
    pub keyword: Rfc2119Keyword,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Spec {
    pub id: Uuid,
    pub intent_id: Uuid,
    pub requirements: Vec<Requirement>,
}

impl Spec {
    pub fn new(intent_id: Uuid) -> Self {
        Self {
            id: Uuid::new_v4(),
            intent_id,
            requirements: Vec::new(),
        }
    }

    pub fn require(mut self, keyword: Rfc2119Keyword, text: impl Into<String>) -> Self {
        self.requirements.push(Requirement {
            keyword,
            text: text.into(),
        });
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_appends_a_keyworded_requirement() {
        let intent_id = Uuid::new_v4();
        let spec = Spec::new(intent_id)
            .require(Rfc2119Keyword::Must, "telos-core MUST compile")
            .require(
                Rfc2119Keyword::MustNot,
                "telos-core MUST NOT re-implement Cedar",
            );

        assert_eq!(spec.intent_id, intent_id);
        assert_eq!(spec.requirements.len(), 2);
        assert_eq!(spec.requirements[0].keyword, Rfc2119Keyword::Must);
        assert_eq!(spec.requirements[1].keyword, Rfc2119Keyword::MustNot);
    }
}
