//! The approvals matrix (asserted at the execution boundary — T3).
//!
//! The model loop never checks modes; [`crate::seam::dispatch`] does, once,
//! on the only path a tool call can take. Denials are data with a reason.
//!
//! The matrix is split in two: [`decide_core`] is the closed decision —
//! `mode × danger → [PolicyVerdict]`, three closed enums, no string, no
//! allocation, no iterator — and [`decide`] is the encoding layer that turns a
//! tool *name* into a danger class and attaches the rule text the loop reads
//! back. The split is what puts the decision inside the extractable cone
//! (`docs/PROOF.md` §2, W16): a `String` match and a `format!` are encoding,
//! and the reason text is a free diagnostic, never part of the answer.

use crate::types::{ApprovalMode, Danger};
use telos_policy::StaffPrincipalKind;
use telos_pure_core::pure_core;

/// Policy decision at the boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny(String),
    /// The policy has no standing answer: an approver decides. The seam
    /// appends the `guard_trip` cut-in and blocks on
    /// [`Approver::verdict`]; nothing runs before that answer.
    Ask {
        rule: String,
    },
    /// Plan mode: nothing may execute, and the record is a **proposal**, not a
    /// refusal. The seam appends `plan_proposed` carrying the model's own plan
    /// output and settles the call without running it — see
    /// [`crate::seam::dispatch`]. No approver is consulted, because there is no
    /// question: the mode has already answered.
    Propose {
        rule: String,
    },
}

/// One question put to an approver: the exact policy text that fired and the
/// call it blocked. `args` is the model's own argument value, verbatim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalRequest {
    pub turn: u64,
    pub call_id: String,
    pub name: String,
    pub args: serde_json::Value,
    pub rule: String,
    /// What the policy demands of the answer to this question. The seam fills
    /// it from [`Approver::requirement`] before the approver is called, so an
    /// approver that performs a side effect for its answer applies the
    /// requirement first. [`HumanRequirement::Any`] is the permissive default;
    /// the seam's [`admit`] is the enforcement either way.
    pub requirement: HumanRequirement,
}

/// An approver's answer to an [`ApprovalRequest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Deny(String),
}

/// The surface an approval answer came from. Closed: a new surface is a new
/// variant, never a free string, so a receipt can name it exhaustively.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnswerSurface {
    /// No approver is attached: the absent verdict.
    #[default]
    Absent,
    /// The session's in-process operator channel.
    OperatorChannel,
    /// The durable answer source a second process reads and writes.
    AnswerSource,
    /// A scripted or fixed approver (tests, automation).
    Scripted,
    /// The agent's own tool surface.
    AgentTool,
}

impl AnswerSurface {
    /// The stable spelling a receipt records.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::OperatorChannel => "operator_channel",
            Self::AnswerSource => "answer_source",
            Self::Scripted => "scripted",
            Self::AgentTool => "agent_tool",
        }
    }
}

/// Who answered an [`ApprovalRequest`]: which principal, from which surface.
///
/// Absence is the safe default. An approver that cannot PROVE a human answered
/// answers as an agent ([`StaffPrincipalKind::Agent`], surface
/// [`AnswerSurface::Absent`]), so a policy that demands a human refuses it and
/// fail-closed behaviour is the default rather than an opt-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnsweredBy {
    principal: StaffPrincipalKind,
    surface: AnswerSurface,
}

impl Default for AnsweredBy {
    fn default() -> Self {
        Self {
            principal: StaffPrincipalKind::Agent,
            surface: AnswerSurface::Absent,
        }
    }
}

impl AnsweredBy {
    /// An answer a human gave, on `surface`.
    pub const fn human(surface: AnswerSurface) -> Self {
        Self {
            principal: StaffPrincipalKind::Human,
            surface,
        }
    }

    /// An answer an agent gave, on `surface`. Also what an approver that cannot
    /// prove otherwise answers with.
    pub const fn agent(surface: AnswerSurface) -> Self {
        Self {
            principal: StaffPrincipalKind::Agent,
            surface,
        }
    }

    /// The principal that answered.
    pub const fn principal(&self) -> StaffPrincipalKind {
        self.principal
    }

    /// The surface that produced the answer.
    pub const fn surface(&self) -> AnswerSurface {
        self.surface
    }

    /// Whether the answer is human-provenanced. Only an explicit
    /// [`AnsweredBy::human`] is; nothing is inferred from a verdict.
    pub const fn is_human(&self) -> bool {
        matches!(self.principal, StaffPrincipalKind::Human)
    }

    /// The answer's provenance as a surface renders it, e.g.
    /// `human on operator_channel`.
    pub fn describe(&self) -> String {
        format!("{} on {}", self.principal, self.surface.as_str())
    }
}

/// One approver's answer: the closed [`Verdict`], and who gave it.
///
/// The verdict stays the closed enum the seam matches on; the provenance is a
/// field beside it, never folded into the reason text. A denial keeps its free
/// diagnostic string, which is why the provenance is the only thing a reader can
/// trust about WHO refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalAnswer {
    pub verdict: Verdict,
    pub answered_by: AnsweredBy,
}

impl ApprovalAnswer {
    /// `verdict`, answered by `answered_by`.
    pub const fn new(verdict: Verdict, answered_by: AnsweredBy) -> Self {
        Self {
            verdict,
            answered_by,
        }
    }

    /// An allowance from `answered_by`.
    pub const fn allow(answered_by: AnsweredBy) -> Self {
        Self::new(Verdict::Allow, answered_by)
    }

    /// A refusal from `answered_by`, with `reason` as the diagnostic.
    pub fn deny(reason: impl Into<String>, answered_by: AnsweredBy) -> Self {
        Self::new(Verdict::Deny(reason.into()), answered_by)
    }

    /// Whether the answer is human-provenanced.
    pub const fn is_human(&self) -> bool {
        self.answered_by.is_human()
    }
}

/// What a policy demands of the principal that answers an asked call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HumanRequirement {
    /// Any principal may answer; the answer still records which.
    #[default]
    Any,
    /// Only a human-provenanced answer may authorize the call.
    Human,
}

impl HumanRequirement {
    /// Whether only a human may answer.
    pub const fn requires_human(self) -> bool {
        matches!(self, Self::Human)
    }
}

/// The answer after the policy's human requirement: the answer's own verdict
/// when it is admissible, and a refusal naming the rule and the principal
/// otherwise.
///
/// Fail-closed in the same shape [`NoApprover`] uses: a refusal carrying a
/// reason, never a silent allow. A refusal the approver already gave is passed
/// through unchanged, because a denial is safe whatever its provenance.
pub fn admit(
    request: &ApprovalRequest,
    answer: ApprovalAnswer,
    requirement: HumanRequirement,
) -> Verdict {
    if let Some(reason) = human_refusal(request, &answer.answered_by, requirement) {
        return Verdict::Deny(reason);
    }
    answer.verdict
}

/// The refusal an answer earns when a policy demands a human and the answer is
/// not human-provenanced, or `None` when the answer is admissible. The one
/// wording, shared by [`admit`] and by an approver that must apply the
/// requirement before its own side effects.
pub fn human_refusal(
    request: &ApprovalRequest,
    answered_by: &AnsweredBy,
    requirement: HumanRequirement,
) -> Option<String> {
    if requirement.requires_human() && !answered_by.is_human() {
        Some(format!(
            "{rule} and the answer came from {who}; this call requires a human approval",
            rule = request.rule,
            who = answered_by.describe()
        ))
    } else {
        None
    }
}

/// Who answers a [`Decision::Ask`]. The seam calls [`Approver::verdict`] once
/// per asked call, after the cut-in is on the log, so the operator sees the
/// question before the answer decides the call.
pub trait Approver {
    fn verdict(&mut self, request: &ApprovalRequest) -> ApprovalAnswer;

    /// What this approver's policy demands of the answer to `request`. The
    /// default demands nothing, so an approver that has not thought about
    /// provenance keeps its old behaviour; a policy that needs a human
    /// overrides it (see [`RequireHuman`]).
    fn requirement(&self, _request: &ApprovalRequest) -> HumanRequirement {
        HumanRequirement::Any
    }
}

/// The approver of a run with no operator attached: every question is denied
/// with the absent approver named. This is what [`crate::seam::dispatch`] uses,
/// so the boundary is fail-closed until a host supplies a real approver.
pub struct NoApprover;

impl Approver for NoApprover {
    fn verdict(&mut self, request: &ApprovalRequest) -> ApprovalAnswer {
        ApprovalAnswer::deny(
            format!(
                "{rule} and no approver is connected \
                 (rerun with --mode sovereign to allow it)",
                rule = request.rule
            ),
            AnsweredBy::agent(AnswerSurface::Absent),
        )
    }
}

/// An [`Approver`] that answers from a fixed verdict. Test and scripted
/// callers only; a production host implements [`Approver`] against its own
/// surface.
///
/// Its answer is agent-provenanced on the scripted surface: a script proves
/// nothing about who was at the keyboard, so it never claims a human. A test
/// that needs a human answer states one with [`FixedAnswer`].
pub struct FixedVerdict(pub Verdict);

impl Approver for FixedVerdict {
    fn verdict(&mut self, _request: &ApprovalRequest) -> ApprovalAnswer {
        ApprovalAnswer::new(self.0.clone(), AnsweredBy::agent(AnswerSurface::Scripted))
    }
}

/// An [`Approver`] that answers from a fixed [`ApprovalAnswer`], provenance
/// included. Test and scripted callers only.
pub struct FixedAnswer(pub ApprovalAnswer);

impl Approver for FixedAnswer {
    fn verdict(&mut self, _request: &ApprovalRequest) -> ApprovalAnswer {
        self.0.clone()
    }
}

/// A policy over an approver: every call it answers is authorized only by a
/// human-provenanced answer.
///
/// The wrapped approver still makes the decision; this type only states the
/// requirement, which the seam reads beside the answer ([`admit`]). An agent
/// answer under it stays refused with the rule and the principal named.
pub struct RequireHuman<A> {
    inner: A,
}

impl<A> RequireHuman<A> {
    pub const fn new(inner: A) -> Self {
        Self { inner }
    }
}

impl<A: Approver> Approver for RequireHuman<A> {
    fn verdict(&mut self, request: &ApprovalRequest) -> ApprovalAnswer {
        self.inner.verdict(request)
    }

    fn requirement(&self, _request: &ApprovalRequest) -> HumanRequirement {
        HumanRequirement::Human
    }
}

// The requirement follows the policy through the ask arm's standing-grant
// reads too: a wrapper that only answered `verdict` would drop it at the seam.
impl<A: crate::seam::Operator> crate::seam::Operator for RequireHuman<A> {
    fn standing_grant(&self, request: &ApprovalRequest) -> Option<crate::seam::GrantWindow> {
        self.inner.standing_grant(request)
    }

    fn take_granted(&mut self, request: &ApprovalRequest) -> Option<crate::seam::GrantWindow> {
        self.inner.take_granted(request)
    }
}

/// Which tools mutate state. This is the policy layer's classification of the
/// tool vocabulary (`docs/ARCHITECTURE.md` §6); unknown tools never reach
/// here — the seam rejects them first (fail-closed).
pub fn danger_for(name: &str) -> Danger {
    match name {
        // Read-only tools run in every mode except Plan. `lsp_diagnostics` is
        // diagnostics-only by construction (the client refuses every other
        // method), so it is read-only at the boundary too.
        "read" | "glob" | "grep" | "think" | "lsp_diagnostics" => Danger::ReadOnly,
        _ => Danger::Mutating,
    }
}

/// The mode one invocation named for itself.
///
/// This is the whole of the per-invocation rule. The only argument is what
/// *this* invocation's own arguments named, and the type carries no
/// `Serialize`/`Deserialize` impl, is no field of an event payload and is no
/// field of the runtime `ModeProfile`, so a mode an earlier run chose has no
/// representation here to be read back into. The absent case is the
/// [`Default`], and it is the safe one: it resolves to the default mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NamedMode(Option<ApprovalMode>);

impl NamedMode {
    /// The named mode, or `None` when this invocation named none.
    pub const fn new(named: Option<ApprovalMode>) -> Self {
        Self(named)
    }

    /// Whether this invocation named a mode. The absent case is not a mode and
    /// carries no authority.
    pub const fn is_named(self) -> bool {
        self.0.is_some()
    }

    /// The named mode, or `None`.
    pub const fn get(self) -> Option<ApprovalMode> {
        self.0
    }
}

/// Which mode an invocation may run under: the entry rule, and the reason
/// [`ApprovalMode::Guarded`] is the default.
///
/// | this invocation named | recorded mode | runs under |
/// |---|---|---|
/// | nothing | any, `Sovereign` included | [`ApprovalMode::default`] = `Guarded` |
/// | `Sovereign` | any | `Sovereign` |
/// | `Guarded` or `Plan` | any | that mode |
///
/// `recorded` is an argument so every call site states what it holds; it is
/// never read. Authority comes from this invocation's own flag or it does not
/// exist, so a fresh run and a reopen resolve alike and a crash widens nothing:
/// the flag that granted `Sovereign` died with its process, and a record's own
/// `session_started.approval` states what a past run did, not what this one may.
pub fn mode_for_invocation(_recorded: ApprovalMode, named: NamedMode) -> ApprovalMode {
    named.get().unwrap_or_default()
}

/// The closed verdict of the mode × danger matrix: what the boundary must do
/// with a call, and nothing else.
///
/// No payload. The rule text a denial or a proposal carries is a diagnostic the
/// loop reads back, and it is built by [`decide`] after the decision is made;
/// a verdict that carried its own reason would make the answer a string, and a
/// string is not decidable by a machine.
///
/// `Deny` is deliberately not an arm: under the matrix no (mode, danger) pair
/// answers a refusal. A denial is the *approver's* answer
/// ([`Verdict::Deny`]) or the seam's missing-authority refusal, both of which
/// sit after this decision and are recorded through [`Decision::Deny`]. The
/// absence is the property: `Propose` is never an execution path, and nothing
/// here can execute without an `Allow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyVerdict {
    Allow,
    Ask,
    Propose,
}

/// The mode matrix (total over mode × danger), as the closed decision alone.
///
/// | mode       | read-only            | mutating                              |
/// |------------|----------------------|---------------------------------------|
/// | Sovereign  | allow                | allow                                 |
/// | Guarded    | allow                | ask (`Ask { rule }`)                  |
/// | Plan       | propose (plan mode)  | propose (plan mode)                   |
///
/// The mode handed to `decide` is [`mode_for_invocation`]'s answer, which is
/// `Guarded` unless the invocation named one.
///
/// `Guarded` + mutating is an ask, not a denial: the operator is the missing
/// decision, and the cut-in is on the log before the seam asks. The answer
/// decides; an unanswered ask denies (see [`NoApprover`]), so the boundary is
/// fail-closed either way. `Plan` proposes for every danger, because the mode's
/// answer does not depend on what the call would touch: nothing executes under
/// Plan, so every call yields the model's plan on the log (`Propose`) instead of
/// a denial.
///
/// Total by construction: the match has an arm for each of the three modes and
/// each of the two dangers, so no input is unhandled. [`danger_for`] is the only
/// `String` match in the policy, and it classifies the tool vocabulary rather
/// than deciding anything — an unknown name is `Mutating`, which is the
/// fail-closed class.
#[pure_core]
pub const fn decide_core(mode: ApprovalMode, danger: Danger) -> PolicyVerdict {
    match mode {
        ApprovalMode::Sovereign => PolicyVerdict::Allow,
        ApprovalMode::Guarded => match danger {
            Danger::ReadOnly => PolicyVerdict::Allow,
            Danger::Mutating => PolicyVerdict::Ask,
        },
        ApprovalMode::Plan => PolicyVerdict::Propose,
    }
}

/// [`decide_core`] plus the encoding the seam consumes: the tool name becomes a
/// danger class ([`danger_for`]) and the verdict becomes a [`Decision`] carrying
/// the rule text the loop reads back.
///
/// The `rule` strings are the W01/W16 wording verbatim — the model reads them
/// back, so they are a wire contract, not a diagnostic to reword.
pub fn decide(mode: ApprovalMode, name: &str) -> Decision {
    match decide_core(mode, danger_for(name)) {
        PolicyVerdict::Allow => Decision::Allow,
        PolicyVerdict::Ask => Decision::Ask {
            rule: format!("guarded: {name} mutates state and needs an approval verdict"),
        },
        PolicyVerdict::Propose => Decision::Propose {
            rule: format!("plan mode: execution of {name} is disabled; present a plan instead"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sovereign_allows_everything() {
        for tool in ["read", "write", "edit", "bash", "think", "glob", "grep"] {
            assert_eq!(decide(ApprovalMode::Sovereign, tool), Decision::Allow);
        }
    }

    #[test]
    fn guarded_allows_read_only_and_asks_for_mutating() {
        for tool in ["read", "glob", "grep", "think"] {
            assert_eq!(
                decide(ApprovalMode::Guarded, tool),
                Decision::Allow,
                "{tool}"
            );
        }
        for tool in ["write", "edit", "bash"] {
            match decide(ApprovalMode::Guarded, tool) {
                Decision::Ask { rule } => {
                    assert!(rule.contains("guarded"), "{rule}");
                    assert!(rule.contains(tool), "{rule}");
                }
                other => panic!("{tool} must be asked under Guarded, got {other:?}"),
            }
        }
    }

    /// The matrix stays total: every mode answers every tool with one of the
    /// four arms, only `Guarded` + mutating asks, and only `Plan` proposes.
    #[test]
    fn the_matrix_is_total_and_only_guarded_mutating_asks() {
        for mode in [
            ApprovalMode::Sovereign,
            ApprovalMode::Guarded,
            ApprovalMode::Plan,
        ] {
            for tool in ["read", "write", "shell", "surprise"] {
                let asked = matches!(decide(mode, tool), Decision::Ask { .. });
                let proposed = matches!(decide(mode, tool), Decision::Propose { .. });
                assert_eq!(
                    asked,
                    mode == ApprovalMode::Guarded && danger_for(tool) == Danger::Mutating,
                    "{mode:?} {tool}"
                );
                assert_eq!(proposed, mode == ApprovalMode::Plan, "{mode:?} {tool}");
            }
        }
    }

    /// No approver attached is a denial with the reason, never a silent allow.
    #[test]
    fn an_unanswered_ask_denies_and_names_the_missing_approver() {
        let request = match decide(ApprovalMode::Guarded, "write") {
            Decision::Ask { rule } => ApprovalRequest {
                turn: 4,
                call_id: "call_w".into(),
                name: "write".into(),
                args: serde_json::json!({"path": "secret.txt"}),
                rule,
                requirement: HumanRequirement::Any,
            },
            other => panic!("guarded write must ask, got {other:?}"),
        };
        match NoApprover.verdict(&request).verdict {
            Verdict::Deny(reason) => {
                assert!(reason.contains("guarded"), "{reason}");
                assert!(reason.contains("no approver is connected"), "{reason}");
                assert!(reason.contains("--mode sovereign"), "{reason}");
            }
            other => panic!("an unanswered ask must deny, got {other:?}"),
        }
    }

    /// Plan mode has no `Deny` arm left: every call proposes, whatever its
    /// danger, because the mode refuses execution for reasons that are not the
    /// call's — and the rule is the plan-mode text the model reads back.
    #[test]
    fn plan_proposes_instead_of_denying() {
        for tool in ["read", "write", "bash"] {
            match decide(ApprovalMode::Plan, tool) {
                Decision::Propose { rule } => {
                    assert!(rule.contains("plan mode"), "{rule}");
                    assert!(rule.contains("present a plan instead"), "{rule}");
                    assert!(rule.contains(tool), "{rule}");
                }
                other => panic!("{tool} must be proposed under Plan, got {other:?}"),
            }
        }
        // No other mode proposes, so `Propose` cannot become a second route to
        // `Allow`: it is never an execution path.
        for mode in [ApprovalMode::Sovereign, ApprovalMode::Guarded] {
            for tool in ["read", "write"] {
                assert!(
                    !matches!(decide(mode, tool), Decision::Propose { .. }),
                    "{mode:?} {tool} does not propose"
                );
            }
        }
    }

    /// The closed matrix itself, over all six cells, with no rule text in the
    /// way: the table above, read as data. `decide`'s tests below read the same
    /// six cells through the encoding layer; this one is the differential
    /// fixture's Rust half, and it is what the Lean theorems state.
    #[test]
    fn the_closed_matrix_is_total_and_reads_as_the_table() {
        let allow = PolicyVerdict::Allow;
        let ask = PolicyVerdict::Ask;
        let propose = PolicyVerdict::Propose;
        assert_eq!(
            decide_core(ApprovalMode::Sovereign, Danger::ReadOnly),
            allow
        );
        assert_eq!(
            decide_core(ApprovalMode::Sovereign, Danger::Mutating),
            allow
        );
        assert_eq!(decide_core(ApprovalMode::Guarded, Danger::ReadOnly), allow);
        assert_eq!(decide_core(ApprovalMode::Guarded, Danger::Mutating), ask);
        assert_eq!(decide_core(ApprovalMode::Plan, Danger::ReadOnly), propose);
        assert_eq!(decide_core(ApprovalMode::Plan, Danger::Mutating), propose);
    }

    /// No (mode, danger) pair yields `Allow` twice or a verdict the enum does
    /// not name: `Allow` is the only execution path, and it is reachable only
    /// under Sovereign or for a read-only call under Guarded.
    #[test]
    fn only_plan_proposes_and_only_guarded_mutating_asks() {
        for mode in [
            ApprovalMode::Sovereign,
            ApprovalMode::Guarded,
            ApprovalMode::Plan,
        ] {
            for danger in [Danger::ReadOnly, Danger::Mutating] {
                assert_eq!(
                    decide_core(mode, danger) == PolicyVerdict::Ask,
                    mode == ApprovalMode::Guarded && danger == Danger::Mutating,
                    "{mode:?} {danger:?}"
                );
                assert_eq!(
                    decide_core(mode, danger) == PolicyVerdict::Propose,
                    mode == ApprovalMode::Plan,
                    "{mode:?} {danger:?}"
                );
            }
        }
    }

    /// An unclassified tool asks under `Guarded` (mutating is the default
    /// class), and the seam never reaches here for one: validation rejects
    /// unknown names before policy.
    #[test]
    fn unknown_tools_classify_mutating_and_ask() {
        assert_eq!(danger_for("surprise"), Danger::Mutating);
        assert!(matches!(
            decide(ApprovalMode::Guarded, "surprise"),
            Decision::Ask { .. }
        ));
        assert!(matches!(
            decide(ApprovalMode::Sovereign, "surprise"),
            Decision::Allow
        ));
    }
}
