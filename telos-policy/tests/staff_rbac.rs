//! Item 449 step 2: the agent-as-employee principal, groups as roles, and the
//! RBAC decision receipt. The design's named decision-proof lives here
//! (`decision_proof`): `cargo test -p telos-policy --test staff_rbac -- --exact decision_proof --nocapture`.

use std::collections::HashMap;
use telos_policy::{
    ActionProposal, AgentContext, Dec, Decision, PolicyEngine, StaffAction, StaffActionKind,
    StaffGroup, StaffPrincipal, StaffPrincipalKind, StaffResource, StaffRole, ToolCallProposal,
    DEFAULT_PERMIT_CEDAR, MARGIN_CEDAR, STAFF_RBAC_CEDAR, STAFF_RBAC_SCHEMA, UNLIMITED_JDM,
};
use telos_receipt::{
    AuthorizationPrincipalView, AuthorizationReceipt, AuthorizationResourceView, CedarDecisionView,
};
use uuid::Uuid;

const TENANT: &str = "tenant-1";
const ORG: &str = "org-1";
const OWN_FEATURE: &str = "staff.timesheets.manage_own";
const APPROVE_FEATURE: &str = "staff.timesheets.approve";

fn engine() -> PolicyEngine {
    PolicyEngine::from_sources(STAFF_RBAC_CEDAR, UNLIMITED_JDM).expect("staff rbac cedar parses")
}

fn agent() -> StaffPrincipal {
    StaffPrincipal::agent(TENANT, ORG, "user-agent-1")
        .with_subject("nexus:agent-1")
        .with_key_id("key-1")
        .with_staff_member("staff-agent-1")
        .with_feature(OWN_FEATURE)
}

fn human() -> StaffPrincipal {
    StaffPrincipal::human(TENANT, ORG, "user-human-1")
        .with_subject("auth:human-1")
        .with_staff_member("staff-human-1")
        .with_feature(APPROVE_FEATURE)
}

fn entry(owner: &StaffPrincipal) -> StaffResource {
    StaffResource::time_entry("entry-1", ORG, owner, "nexus-work-record")
}

fn write(principal: &StaffPrincipal) -> StaffAction {
    StaffAction::write(TENANT, entry(principal)).with_required_feature(OWN_FEATURE)
}

fn approve(proposer_subject: &str) -> StaffAction {
    StaffAction::approve(TENANT, entry(&agent()))
        .with_required_feature(APPROVE_FEATURE)
        .proposed_by(StaffPrincipalKind::Agent, proposer_subject)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn decision_line(d: &Decision) -> String {
    let versions: serde_json::Map<String, serde_json::Value> = d
        .policy_versions
        .iter()
        .map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone())))
        .collect();
    serde_json::json!({
        "allowed": d.allowed,
        "layer": d.layer.map(|l| l.as_str()),
        "policy_versions": versions,
        "receipt_hash": hex(&d.receipt_hash),
    })
    .to_string()
}

// ── the policy and the schema ────────────────────────────────────────────────

#[test]
fn staff_rbac_cedar_parses() {
    // `from_sources` fails closed on a parse error (mirrors margin_cedar_parse.rs).
    engine();
}

#[test]
fn staff_rbac_schema_is_json_and_the_policy_validates_against_it() {
    serde_json::from_str::<serde_json::Value>(STAFF_RBAC_SCHEMA).expect("schema is JSON");
    engine()
        .validate_staff_rbac()
        .unwrap_or_else(|e| panic!("staff cedar does not validate against the schema: {e}"));
}

#[test]
fn staff_rbac_schema_validates_an_allow_and_a_deny_request() {
    let engine = engine();
    let allow = engine.authorize_staff_action(&agent(), &write(&agent()));
    assert!(allow.allowed, "{}", allow.reason);
    let deny = engine.authorize_staff_action(
        &agent(),
        &write(&agent()).with_required_feature("staff.timesheets.not_granted"),
    );
    assert!(!deny.allowed);
    // Neither is a schema/evaluation error: both are real policy decisions.
    assert!(!allow.reason.contains("eval error"), "{}", allow.reason);
    assert!(!deny.reason.contains("eval error"), "{}", deny.reason);
}

// ── clause 1: reading an agent's time entries ────────────────────────────────

#[test]
fn read_own_time_entry_is_allowed() {
    let a = agent();
    let d = engine().authorize_staff_action(&a, &StaffAction::read(TENANT, entry(&a)));
    assert!(d.allowed, "{}", d.reason);
}

#[test]
fn read_someone_elses_time_entry_is_denied() {
    let a = agent();
    let other = StaffPrincipal::human(TENANT, ORG, "user-human-2")
        .with_subject("auth:human-2")
        .with_staff_member("staff-2");
    let d = engine().authorize_staff_action(&other, &StaffAction::read(TENANT, entry(&a)));
    assert!(!d.allowed);
}

#[test]
fn read_across_organizations_is_denied() {
    let a = agent();
    let action = StaffAction::new(StaffActionKind::Read, TENANT, "org-2", entry(&a));
    let d = engine().authorize_staff_action(&a, &action);
    assert!(!d.allowed);
}

#[test]
fn read_with_manage_all_is_allowed_for_a_human() {
    let a = agent();
    let manager = StaffPrincipal::human(TENANT, ORG, "user-manager-1")
        .with_subject("auth:manager-1")
        .with_staff_member("staff-manager-1")
        .with_feature("staff.timesheets.manage_all");
    let d = engine().authorize_staff_action(&manager, &StaffAction::read(TENANT, entry(&a)));
    assert!(d.allowed, "{}", d.reason);
}

// ── the resource's own organization, not only the request context ───────────

#[test]
fn write_to_a_row_in_another_organization_is_denied_even_when_the_context_matches() {
    // `StaffAction::new` takes the context organization independently of the
    // resource's, so this is the only shape that can diverge them: the context
    // says org-1 (the principal's own org) and the row belongs to org-2. The
    // permit compares the resource, so this is a policy denial, not an error.
    let a = agent();
    let foreign = StaffResource::time_entry("entry-2", "org-2", &a, "nexus-work-record");
    let action = StaffAction::new(StaffActionKind::Write, TENANT, ORG, foreign)
        .with_required_feature(OWN_FEATURE);
    let d = engine().authorize_staff_action(&a, &action);
    assert!(!d.allowed);
    assert_eq!(d.reason, "cedar policy denies");
}

#[test]
fn read_of_a_row_in_another_organization_is_denied_even_with_manage_all() {
    let a = agent();
    let manager = StaffPrincipal::human(TENANT, ORG, "user-manager-1")
        .with_subject("auth:manager-1")
        .with_staff_member("staff-manager-1")
        .with_feature("staff.timesheets.manage_all");
    let foreign = StaffResource::time_entry("entry-2", "org-2", &a, "nexus-work-record");
    let action = StaffAction::new(StaffActionKind::Read, TENANT, ORG, foreign);
    let d = engine().authorize_staff_action(&manager, &action);
    assert!(!d.allowed);
    assert_eq!(d.reason, "cedar policy denies");
}

// ── clause 2: an agent acting inside its scoped role ────────────────────────

#[test]
fn agent_write_with_its_feature_is_allowed() {
    let a = agent();
    let d = engine().authorize_staff_action(&a, &write(&a));
    assert!(d.allowed, "{}", d.reason);
}

#[test]
fn agent_write_without_the_feature_is_denied() {
    let a = agent();
    let d = engine().authorize_staff_action(
        &a,
        &write(&a).with_required_feature("staff.timesheets.manage_all_but_not_granted"),
    );
    assert!(!d.allowed);
}

#[test]
fn agent_write_to_a_locked_entry_is_denied() {
    let a = agent();
    let action =
        StaffAction::write(TENANT, entry(&a).locked(true)).with_required_feature(OWN_FEATURE);
    let d = engine().authorize_staff_action(&a, &action);
    assert!(!d.allowed);
}

#[test]
fn reading_a_locked_entry_is_still_allowed() {
    // The locked forbid exempts reads (`action != Action::"read"`).
    let a = agent();
    let d = engine().authorize_staff_action(&a, &StaffAction::read(TENANT, entry(&a).locked(true)));
    assert!(d.allowed, "{}", d.reason);
}

#[test]
fn human_write_is_denied() {
    // Clause 2 is the agent's scoped-role path; a human writes through another
    // surface, not this one.
    let h = human();
    let action = StaffAction::write(TENANT, entry(&h)).with_required_feature(APPROVE_FEATURE);
    let d = engine().authorize_staff_action(&h, &action);
    assert!(!d.allowed);
}

// ── clause 3: four-eyes approval ─────────────────────────────────────────────

#[test]
fn human_approving_an_agent_proposal_is_allowed() {
    let h = human();
    let d = engine().authorize_staff_action(&h, &approve("nexus:agent-1"));
    assert!(d.allowed, "{}", d.reason);
}

#[test]
fn agent_approving_is_denied() {
    let a = agent().with_feature(APPROVE_FEATURE);
    let d = engine().authorize_staff_action(&a, &approve("nexus:other-agent"));
    assert!(!d.allowed);
}

#[test]
fn self_approval_is_denied() {
    let h = human().with_subject("nexus:agent-1");
    let d = engine().authorize_staff_action(&h, &approve("nexus:agent-1"));
    assert!(!d.allowed);
}

#[test]
fn human_approving_a_human_proposal_is_denied() {
    // Clause 3 is "a human approving an AGENT-proposed record": a human
    // proposal is not this path, whoever holds the approve feature.
    let h = human();
    let action = StaffAction::approve(TENANT, entry(&agent()))
        .with_required_feature(APPROVE_FEATURE)
        .proposed_by(StaffPrincipalKind::Human, "auth:human-2");
    let d = engine().authorize_staff_action(&h, &action);
    assert!(!d.allowed);
    assert_eq!(d.reason, "cedar policy denies");
}

#[test]
fn approving_a_proposal_with_no_proposer_subject_is_denied() {
    // Four-eyes compares subjects; a proposal that carries none can never be
    // approved, so a producer that writes an empty subject fails closed.
    let h = human();
    let action = StaffAction::approve(TENANT, entry(&agent()))
        .with_required_feature(APPROVE_FEATURE)
        .proposed_by(StaffPrincipalKind::Agent, "");
    let d = engine().authorize_staff_action(&h, &action);
    assert!(!d.allowed);
    assert_eq!(d.reason, "cedar policy denies");
}

// ── the principal's subject ─────────────────────────────────────────────────

#[test]
fn an_empty_subject_cannot_pass_authorization() {
    let a = agent().with_subject("");
    assert!(!a.has_subject());
    let action = write(&a);
    // No decision at all: the request is malformed.
    let err = engine()
        .evaluate_staff_action(&a, &action)
        .expect_err("an empty subject must not produce a decision");
    assert!(err.contains("subject"), "{err}");
    // ... and the fail-closed entry point turns it into a denial.
    let d = engine().authorize_staff_action(&a, &action);
    assert!(!d.allowed);
}

#[test]
fn a_whitespace_only_subject_cannot_pass_authorization() {
    let a = agent().with_subject("   ");
    assert!(!a.has_subject());
    let d = engine().authorize_staff_action(&a, &write(&a));
    assert!(!d.allowed);
}

// ── clause 4: hard forbids ──────────────────────────────────────────────────

#[test]
fn cross_tenant_is_denied() {
    let a = agent();
    let action = StaffAction::write("tenant-2", entry(&a)).with_required_feature(OWN_FEATURE);
    let d = engine().authorize_staff_action(&a, &action);
    assert!(!d.allowed);
}

#[test]
fn agent_with_manage_all_is_denied_even_on_a_read() {
    let a = agent().with_feature("staff.timesheets.manage_all");
    let d = engine().authorize_staff_action(&a, &StaffAction::read(TENANT, entry(&a)));
    assert!(!d.allowed);
}

#[test]
fn deny_wins_over_a_permit() {
    // The agent holds the feature the write clause needs, but the entry is
    // locked: the forbid wins over the permit.
    let a = agent();
    let action =
        StaffAction::write(TENANT, entry(&a).locked(true)).with_required_feature(OWN_FEATURE);
    let d = engine().authorize_staff_action(&a, &action);
    assert!(!d.allowed);
    assert_eq!(d.reason, "cedar policy denies");
}

// ── the brief's named cases ─────────────────────────────────────────────────

#[test]
fn agent_principal_links_to_staff() {
    let a = agent();
    assert!(a.is_agent());
    assert!(a.has_staff_link());
    assert_eq!(a.staff_member_id.as_deref(), Some("staff-agent-1"));
    // ... and the link is what makes an employee action possible at all.
    assert!(engine().authorize_staff_action(&a, &write(&a)).allowed);
}

#[test]
fn principal_without_the_staff_link_cannot_take_an_employee_action() {
    let a = StaffPrincipal::agent(TENANT, ORG, "user-agent-2")
        .with_subject("nexus:agent-2")
        .with_feature(OWN_FEATURE);
    assert!(!a.has_staff_link());
    let d = engine().authorize_staff_action(&a, &write(&a));
    assert!(!d.allowed);
    assert_eq!(d.reason, "cedar policy denies");
}

#[test]
fn group_membership_grants_a_role() {
    let catalog = [StaffRole::new("timesheet-approver")
        .with_feature(APPROVE_FEATURE)
        .in_organization(ORG)];
    let mut h = StaffPrincipal::human(TENANT, ORG, "user-human-1")
        .with_staff_member("staff-human-1")
        .in_group(StaffGroup::new("finance", "Finance").with_role("timesheet-approver"));
    h.project_group_roles(&catalog);
    assert!(h.roles.contains("timesheet-approver"));
    assert!(h.features.contains(APPROVE_FEATURE));
}

#[test]
fn role_grants_an_action() {
    let catalog = [StaffRole::new("timesheet-approver")
        .with_feature(APPROVE_FEATURE)
        .in_organization(ORG)];
    let h = StaffPrincipal::human(TENANT, ORG, "user-human-3")
        .with_subject("auth:human-3")
        .with_staff_member("staff-human-3")
        .in_group(StaffGroup::new("finance", "Finance").with_role("timesheet-approver"))
        .with_group_roles(&catalog);
    // No direct feature: the only grant is the group's role.
    assert_eq!(h.features.len(), 1);
    let d = engine().authorize_staff_action(&h, &approve("nexus:agent-1"));
    assert!(d.allowed, "{}", d.reason);
}

#[test]
fn a_group_role_the_catalog_does_not_know_grants_nothing() {
    let mut h = StaffPrincipal::human(TENANT, ORG, "user-human-1")
        .with_staff_member("staff-human-1")
        .in_group(StaffGroup::new("finance", "Finance").with_role("ghost-role"));
    h.project_group_roles(&[]);
    assert!(h.roles.contains("ghost-role"));
    assert!(!h.features.contains(APPROVE_FEATURE));
}

#[test]
fn a_role_pinned_to_another_organization_grants_nothing() {
    let catalog = [StaffRole::new("timesheet-approver")
        .with_feature(APPROVE_FEATURE)
        .in_organization("org-2")];
    let h = StaffPrincipal::human(TENANT, ORG, "user-human-4")
        .with_subject("auth:human-4")
        .with_staff_member("staff-human-4")
        .in_group(StaffGroup::new("finance", "Finance").with_role("timesheet-approver"))
        .with_group_roles(&catalog);
    // The role is pinned to org-2 and the principal is in org-1: it is not
    // projected at all, so it grants neither the feature nor the role name.
    assert!(!h.features.contains(APPROVE_FEATURE));
    assert!(!h.roles.contains("timesheet-approver"));
    let d = engine().authorize_staff_action(&h, &approve("nexus:agent-1"));
    assert!(!d.allowed);
}

#[test]
fn an_unpinned_role_grants_in_every_organization() {
    let catalog = [StaffRole::new("timesheet-approver").with_feature(APPROVE_FEATURE)];
    let h = StaffPrincipal::human(TENANT, ORG, "user-human-5")
        .with_subject("auth:human-5")
        .with_staff_member("staff-human-5")
        .in_group(StaffGroup::new("finance", "Finance").with_role("timesheet-approver"))
        .with_group_roles(&catalog);
    assert!(h.features.contains(APPROVE_FEATURE));
    let d = engine().authorize_staff_action(&h, &approve("nexus:agent-1"));
    assert!(d.allowed, "{}", d.reason);
}

// ── the receipt ────────────────────────────────────────────────────────────

fn receipt_for(
    principal: &StaffPrincipal,
    action: &StaffAction,
    decision: &Decision,
) -> AuthorizationReceipt {
    let mut rule_versions = HashMap::new();
    for (k, v) in decision.policy_versions.iter() {
        rule_versions.insert(k.clone(), v.clone());
    }
    let hash = hex(&decision.receipt_hash);
    AuthorizationReceipt {
        receipt_id: Uuid::new_v4(),
        emitted_at: "2026-12-11T00:00:00Z".into(),
        tenant_id: principal.tenant_id.clone(),
        organization_id: principal.org_id.clone(),
        principal: AuthorizationPrincipalView {
            kind: principal.kind.as_str().into(),
            user_id: principal.user_id.clone(),
            subject: principal.subject.clone(),
            key_id: principal.key_id.clone(),
            staff_member_id: principal.staff_member_id.clone().unwrap_or_default(),
            features: principal.features.iter().cloned().collect(),
        },
        resource: AuthorizationResourceView {
            resource_type: action.resource.resource_type.clone(),
            id: action.resource.id.clone(),
            owner_principal: action.resource.owner_principal.clone(),
            source: action.resource.source.clone(),
            locked: action.resource.locked,
        },
        action: action.kind.as_str().into(),
        required_feature: action.required_feature.clone(),
        cedar_decision: CedarDecisionView {
            decision: if decision.allowed { "ALLOW" } else { "DENY" }.into(),
            request_digest: hash.clone(),
            determining_policies: vec![],
        },
        rule_versions,
        decision_receipt_hash: hash,
        work_order_id: None,
        command: None,
        canonical_hash: String::new(),
    }
    .sealed()
}

#[test]
fn receipt_is_written_for_every_decision() {
    let a = agent();
    let h = human();
    let cases: Vec<(&StaffPrincipal, StaffAction)> = vec![
        (&a, StaffAction::read(TENANT, entry(&a))),
        (&a, write(&a)),
        (
            &a,
            write(&a).with_required_feature("staff.timesheets.not_granted"),
        ),
        (
            &a,
            StaffAction::write(TENANT, entry(&a).locked(true)).with_required_feature(OWN_FEATURE),
        ),
        (&h, approve("nexus:agent-1")),
        (&h, approve("auth:human-1")),
    ];
    let engine = engine();
    let mut written = 0;
    for (principal, action) in &cases {
        let decision = engine.authorize_staff_action(principal, action);
        let receipt = receipt_for(principal, action, &decision);
        assert_eq!(receipt.decision_receipt_hash, hex(&decision.receipt_hash));
        assert_eq!(
            receipt.cedar_decision.decision,
            if decision.allowed { "ALLOW" } else { "DENY" }
        );
        assert_eq!(receipt.canonical_hash.len(), 66);
        assert!(receipt.canonical_hash.starts_with("0x"));
        assert!(receipt.canonical_hash[2..]
            .chars()
            .all(|c| c.is_ascii_hexdigit()));
        written += 1;
    }
    assert_eq!(written, cases.len(), "one receipt per decision");
}

// ── the two older entry points are unchanged ───────────────────────────────

#[test]
fn existing_entry_points_unchanged() {
    // `Decision::receipt_hash` is content-addressed over
    // (allowed, layer, reason, policy_versions), so these golden hashes pin the
    // entity construction of the two entry points that predate the staff path.
    // Any edit to `eval_cedar` / `eval_cedar_tool_call` changes them.
    let tool_engine =
        PolicyEngine::from_sources(DEFAULT_PERMIT_CEDAR, UNLIMITED_JDM).expect("tool cedar parses");
    let tools = [
        ToolCallProposal::shell_command("ls -la"),
        ToolCallProposal::file_read("/etc/passwd"),
        ToolCallProposal::web_fetch("https://example.com"),
    ];
    let tool_actual: Vec<String> = tools
        .iter()
        .map(|tool| {
            hex(&tool_engine
                .authorize_tool_call(&AgentContext::no_budget(TENANT), tool)
                .receipt_hash)
        })
        .collect();
    let tool_expected = vec![
        "2c6f8ee828fd16c6c11a9729a53011a1064485fa1dd020bc158aef5a2279b6fb",
        "0a5059c765ce987dc2c48a271500419117b37b94ffee4cae044a8eeefddb5959",
        "2c6f8ee828fd16c6c11a9729a53011a1064485fa1dd020bc158aef5a2279b6fb",
    ];
    assert_eq!(tool_actual, tool_expected, "tool-call decisions changed");

    let margin = PolicyEngine::margin().expect("margin cedar parses");
    // Funded, with an attribution method margin.cedar permits, so the three
    // cases reach different layers instead of all stopping at Cedar's
    // default-deny: research is over its ZEN cap, marketing allows, tooling is
    // over its cap.
    let funded = AgentContext {
        tenant_id: TENANT.into(),
        earned_budget_available: Dec::from_strict("100.00").unwrap(),
        bootstrap_budget_remaining: Dec::from_strict("100.00").unwrap(),
    };
    let proposal = |purpose: &str, cost: &str| {
        let mut p = ActionProposal::zero_cost(purpose);
        p.estimated_cost_worst_case = Dec::from_strict(cost).unwrap();
        p.attribution_method = "holdout".into();
        p
    };
    let proposals = [
        proposal("research", "0.60"),
        proposal("marketing", "1.50"),
        proposal("tooling", "6.00"),
    ];
    let margin_actual: Vec<String> = proposals
        .iter()
        .map(|proposal| hex(&margin.authorize_blocking(&funded, proposal).receipt_hash))
        .collect();
    let margin_expected = vec![
        "4dae1585fd2a7be48c292e87a37184935264d3e4ff183de493a9b1e9461eac61",
        "63068d10881bbc0abf907b16c59a53901310130dd6c5589b76c5451cf4f77bb2",
        "a882c10431bb6364e1253f5878ca38e3b32658c641f86fcb60b2d35b7422cab0",
    ];
    assert_eq!(margin_actual, margin_expected, "margin decisions changed");
    // The staff entry point did not change the margin policy source either.
    assert!(MARGIN_CEDAR.contains("Margin::Agent"));
}

// ── the decision proof ────────────────────────────────────────────────────

#[test]
fn decision_proof() {
    let engine = engine();
    let a = agent();

    let allow = engine.authorize_staff_action(&a, &write(&a));
    println!("{}", decision_line(&allow));

    let deny = engine.authorize_staff_action(
        &a,
        &write(&a).with_required_feature("staff.timesheets.not_granted"),
    );
    println!("{}", decision_line(&deny));

    // Malformed: an employee action with no required feature cannot be
    // granted by any policy, so it is an error and no decision at all.
    let malformed = engine.evaluate_staff_action(&a, &StaffAction::write(TENANT, entry(&a)));
    match malformed {
        Err(e) => println!("{}", serde_json::json!({ "error": e })),
        Ok(d) => panic!("a malformed request must not produce a decision: {d:?}"),
    }

    assert!(allow.allowed);
    assert!(!deny.allowed);
}
