//! The approval receipt: what an answered guarded call leaves behind.
//!
//! A [`crate::Verdict`](crate::receipt) is not enough to audit an approval: an
//! allowance and a refusal both read as a verdict, and the reason text is a
//! free diagnostic. This receipt is the record a decision can be replayed
//! from: the exact call, the policy rule that fired, the decision, and WHO
//! answered it (a principal kind and a surface, both closed vocabularies).
//!
//! It is a third schema beside `decision-receipt.schema.json` (margin's) and
//! `authorization-receipt.schema.json` (the RBAC decision), not a widening of
//! either: an approval is not a money decision and not a staff authorization.
//! It hashes with the crate's one rule, keccak256 over the canonical JSON with
//! the hash field removed.

use serde::{Deserialize, Serialize};

use crate::receipt::canonical_hash_of_value;

/// The principal that answered, as the approval vocabulary spells it. Closed:
/// a new kind is a new variant, never a free string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApproverKind {
    Human,
    Agent,
}

impl ApproverKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Agent => "agent",
        }
    }

    /// Whether this is a human principal.
    pub const fn is_human(self) -> bool {
        matches!(self, Self::Human)
    }
}

/// The surface the answer came from. Closed for the same reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalSurface {
    /// The session's in-process operator channel.
    OperatorChannel,
    /// The durable answer source a second process reads and writes.
    AnswerSource,
    /// A scripted or fixed approver.
    Scripted,
    /// The agent's own tool surface.
    AgentTool,
    /// No approver: the absent verdict.
    Absent,
}

impl ApprovalSurface {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OperatorChannel => "operator_channel",
            Self::AnswerSource => "answer_source",
            Self::Scripted => "scripted",
            Self::AgentTool => "agent_tool",
            Self::Absent => "absent",
        }
    }
}

/// Who answered: the principal and the surface, as one validated pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApproverView {
    pub kind: ApproverKind,
    pub surface: ApprovalSurface,
}

impl ApproverView {
    pub const fn new(kind: ApproverKind, surface: ApprovalSurface) -> Self {
        Self { kind, surface }
    }

    /// Whether a human answered.
    pub const fn is_human(self) -> bool {
        self.kind.is_human()
    }
}

/// What the approval decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    /// The call ran, for itself alone.
    Allow,
    /// The call ran and a standing window is in force.
    Grant,
    /// The call ran, but no standing window is in force.
    AllowWithoutStandingWindow,
    /// The call did not run.
    Deny,
}

impl ApprovalDecision {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Grant => "grant",
            Self::AllowWithoutStandingWindow => "allow_without_standing_window",
            Self::Deny => "deny",
        }
    }
}

/// One answered guarded call, auditable after the fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalReceipt {
    /// The recorded call this decision settled.
    pub call_id: String,
    /// The turn it settled on.
    pub turn: u64,
    /// The policy text that fired, verbatim.
    pub rule: String,
    /// The decision taken.
    pub decision: ApprovalDecision,
    /// Who answered.
    pub approver: ApproverView,
    /// keccak256 over the canonical JSON of this receipt minus this field.
    pub canonical_hash: String,
}

impl ApprovalReceipt {
    /// The receipt of one decision, unsealed: call [`Self::sealed`] to fill
    /// `canonical_hash`.
    pub fn new(
        call_id: impl Into<String>,
        turn: u64,
        rule: impl Into<String>,
        decision: ApprovalDecision,
        approver: ApproverView,
    ) -> Self {
        Self {
            call_id: call_id.into(),
            turn,
            rule: rule.into(),
            decision,
            approver,
            canonical_hash: String::new(),
        }
    }

    /// keccak256 over the canonical JSON of this receipt minus `canonical_hash`.
    pub fn hash(&self) -> String {
        canonical_hash_of_value(&serde_json::to_value(self).expect("approval receipt serializes"))
    }

    /// Fill in `canonical_hash`.
    #[must_use]
    pub fn sealed(mut self) -> Self {
        self.canonical_hash = self.hash();
        self
    }
}

#[cfg(test)]
mod approval_tests {
    use super::*;

    fn receipt() -> ApprovalReceipt {
        ApprovalReceipt::new(
            "call_w",
            7,
            "guarded: write mutates state and needs an approval verdict",
            ApprovalDecision::Allow,
            ApproverView::new(ApproverKind::Human, ApprovalSurface::OperatorChannel),
        )
        .sealed()
    }

    /// The receipt validates against its committed schema: the audit record is
    /// the shape the schema names, field for field.
    #[test]
    fn approval_receipt_validates_against_its_schema() {
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../schemas/approval-receipt.schema.json")).unwrap();
        let instance = serde_json::to_value(receipt()).unwrap();
        let result = jsonschema::validate(&schema, &instance);
        assert!(result.is_ok(), "schema validation failed: {result:?}");
    }

    /// The approver is part of the receipt, not a rendering: the same decision
    /// by a different principal is a different record.
    #[test]
    fn the_hash_changes_with_the_approver() {
        let human = receipt();
        let agent = ApprovalReceipt {
            approver: ApproverView::new(ApproverKind::Agent, ApprovalSurface::AgentTool),
            canonical_hash: String::new(),
            ..human.clone()
        }
        .sealed();
        assert_eq!(human.call_id, agent.call_id);
        assert_ne!(
            human.canonical_hash, agent.canonical_hash,
            "who answered is part of what was decided"
        );
    }

    /// A human answer and an agent answer are distinguishable by the receipt
    /// alone, which is the whole point of carrying the principal.
    #[test]
    fn the_receipt_says_who_answered() {
        let human = receipt();
        assert!(human.approver.is_human());
        let agent = ApprovalReceipt {
            approver: ApproverView::new(ApproverKind::Agent, ApprovalSurface::Absent),
            canonical_hash: String::new(),
            ..human
        };
        assert!(!agent.approver.is_human());
        assert_eq!(agent.approver.surface.as_str(), "absent");
    }

    /// The receipt round-trips through JSON, so a stored one replays.
    #[test]
    fn approval_receipt_round_trips() {
        let r = receipt();
        let json = serde_json::to_string(&r).unwrap();
        let parsed: ApprovalReceipt = serde_json::from_str(&json).unwrap();
        assert_eq!(r, parsed);
        assert_eq!(parsed.hash(), r.canonical_hash);
    }
}

impl ApprovalReceipt {
    /// Called on a receipt read from the trusted operator log, never on an agent claim.
    /// A matching digest establishes integrity only. Nexus supplies the authenticated
    /// reviewer and current workspace authority separately.
    pub fn publication_hash(&self, subject: &str, challenge: &str) -> Option<&str> {
        let digest = |s: &str| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                && s.bytes().any(|b| b != b'0')
        };
        (digest(subject)
            && digest(challenge)
            && self.call_id == format!("git-publication-v1-{subject}-{challenge}")
            && self.rule == "caretaker.git-publication.v1"
            && self.approver.is_human()
            && matches!(
                self.approver.surface,
                ApprovalSurface::OperatorChannel | ApprovalSurface::AnswerSource
            )
            && matches!(
                self.decision,
                ApprovalDecision::Allow | ApprovalDecision::AllowWithoutStandingWindow
            )
            && self.hash() == self.canonical_hash)
            .then_some(self.canonical_hash.as_str())
    }
}

#[test]
fn publication_is_one_exact_human_call() {
    let subject = "a".repeat(64);
    let nonce = "b".repeat(64);
    let receipt = ApprovalReceipt::new(
        format!("git-publication-v1-{subject}-{nonce}"),
        1,
        "caretaker.git-publication.v1",
        ApprovalDecision::AllowWithoutStandingWindow,
        ApproverView::new(ApproverKind::Human, ApprovalSurface::OperatorChannel),
    )
    .sealed();
    assert_eq!(
        receipt.publication_hash(&subject, &nonce),
        Some(receipt.canonical_hash.as_str())
    );
    assert_eq!(receipt.publication_hash(&nonce, &subject), None);
    for invalid in ["", " user", "user ", "operator\nother", "a b", "u#fragment"] {
        assert!(receipt.publication_review(invalid, "ws", &subject, &nonce).is_none());
        assert!(receipt.publication_review("user", invalid, &subject, &nonce).is_none());
    }
    let mut bad = receipt.clone();
    bad.turn += 1;
    assert_eq!(bad.publication_hash(&subject, &nonce), None);
    for approver in [
        ApproverView::new(ApproverKind::Human, ApprovalSurface::Scripted),
        ApproverView::new(ApproverKind::Agent, ApprovalSurface::OperatorChannel),
        ApproverView::new(ApproverKind::Human, ApprovalSurface::Absent),
    ] {
        let r = ApprovalReceipt {
            approver,
            ..receipt.clone()
        }
        .sealed();
        assert_eq!(r.publication_hash(&subject, &nonce), None);
    }
    for decision in [ApprovalDecision::Deny, ApprovalDecision::Grant] {
        let r = ApprovalReceipt {
            decision,
            ..receipt.clone()
        }
        .sealed();
        assert_eq!(r.publication_hash(&subject, &nonce), None);
    }
}

/// A trusted controller attaches the identity of the answering Nexus session.
/// This record is an input to the issuer, never a bearer credential.
#[derive(Serialize)]
pub struct PublicationReview<'a> {
    pub reviewer: &'a str,
    pub workspace: &'a str,
    pub subject: &'a str,
    pub challenge: &'a str,
    pub receipt_hash: &'a str,
}

impl ApprovalReceipt {
    pub fn publication_review<'a>(
        &'a self, reviewer: &'a str, workspace: &'a str, subject: &'a str, challenge: &'a str,
    ) -> Option<PublicationReview<'a>> {
        // Enforce the same stable identifiers as the Caretaker evidence verifier.
        let identifier = |s: &str| {
            (1..=256).contains(&s.len())
                && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.:/@".contains(&c))
        };
        if !identifier(reviewer) || !identifier(workspace) {
            return None;
        }
        Some(PublicationReview {
            reviewer, workspace, subject, challenge,
            receipt_hash: self.publication_hash(subject, challenge)?,
        })
    }
}
