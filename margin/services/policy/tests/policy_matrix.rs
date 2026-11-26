//! R1 policy matrix — Cedar enforce/reject for every capability × context combination
//!
//! From `docs/architecture/verification-benchmarking.md` §3.1:
//! "Cedar policy matrix test: every capability × {authorized, unauthorized} ×
//!  {side-effect, no-side-effect}."
//!
//! Runs on every commit. A deny-path regression is a hard failure.

use cedar_policy::{Decision, Entities, Entity, EntityUid, Request, RestrictedExpression};
use std::collections::{HashMap, HashSet};
use std::str::FromStr;

const POLICY_SRC: &str = include_str!("../../../policies/cedar/margin.cedar");

fn rx(s: String) -> RestrictedExpression {
    RestrictedExpression::new_string(s)
}
fn rb(b: bool) -> RestrictedExpression {
    RestrictedExpression::new_bool(b)
}

const AUTH_TENANT: &str = "t1";
const UNAUTH_TENANT: &str = "t2";
const VALID_ATTR: &str = "holdout";
const INVALID_ATTR: &str = "none";

fn agent_uid(tenant_id: &str) -> EntityUid {
    let t = cedar_policy::EntityTypeName::from_str("Margin::Agent").unwrap();
    EntityUid::from_type_name_and_id(t, cedar_policy::EntityId::new(tenant_id))
}

fn cap_uid(name: &str) -> EntityUid {
    let t = cedar_policy::EntityTypeName::from_str("Margin::Capability").unwrap();
    EntityUid::from_type_name_and_id(t, cedar_policy::EntityId::new(name))
}

fn action_uid() -> EntityUid {
    let t = cedar_policy::EntityTypeName::from_str("Action").unwrap();
    EntityUid::from_type_name_and_id(t, cedar_policy::EntityId::new("invoke"))
}

fn build_entities(tenant_id: &str, cap_name: &str) -> Entities {
    let principal = {
        let mut a = HashMap::new();
        a.insert("tenant_id".to_string(), rx(tenant_id.into()));
        Entity::new(agent_uid(tenant_id), a, HashSet::new()).unwrap()
    };
    let resource = {
        let mut a = HashMap::new();
        a.insert("name".to_string(), rx(cap_name.into()));
        Entity::new(cap_uid(cap_name), a, HashSet::new()).unwrap()
    };
    let action = Entity::new_no_attrs(action_uid(), HashSet::new());
    Entities::from_entities([principal, resource, action], None).unwrap()
}

fn make_request(
    tenant_id: &str,
    cap_name: &str,
    attribution: &str,
    has_stop: bool,
    has_rollback: bool,
    screened: bool,
) -> Request {
    let ctx = cedar_policy::Context::from_pairs([
        ("attribution_method".to_string(), rx(attribution.into())),
        ("has_stop_conditions".to_string(), rb(has_stop)),
        ("has_rollback".to_string(), rb(has_rollback)),
        ("counterparty_screened".to_string(), rb(screened)),
    ])
    .unwrap();
    Request::new(
        agent_uid(tenant_id),
        action_uid(),
        cap_uid(cap_name),
        ctx,
        None::<&cedar_policy::Schema>,
    )
    .unwrap()
}

fn is_allowed(
    tenant_id: &str,
    cap_name: &str,
    attribution: &str,
    has_stop: bool,
    has_rollback: bool,
    screened: bool,
) -> bool {
    let ps = cedar_policy::PolicySet::from_str(POLICY_SRC).unwrap();
    let entities = build_entities(tenant_id, cap_name);
    let req =
        make_request(tenant_id, cap_name, attribution, has_stop, has_rollback, screened);
    matches!(
        cedar_policy::Authorizer::new().is_authorized(&req, &ps, &entities).decision(),
        Decision::Allow
    )
}

// ---------------------------------------------------------------------------
// Matrix cases
// ---------------------------------------------------------------------------
// CAPABILITIES:
//   payment-cap  = "circle.x402.pay"  — has side effects
//   readonly-cap  = "local.read"        — no side effects
//
// Context fields checked by Cedar policy:
//   attribution_method ∈ {holdout, ab_test, before_after, matched_control, direct_reconciliation}
//   has_stop_conditions == true
//   has_rollback == true
//   counterparty_screened == true
// ---------------------------------------------------------------------------

const PAYMENT_CAP: &str = "circle.x402.pay";
const READONLY_CAP: &str = "local.read";

struct Case {
    label: &'static str,
    tenant: &'static str,
    cap: &'static str,
    attr: &'static str,
    stop: bool,
    rollback: bool,
    screened: bool,
    expect_permit: bool,
}

const MATRIX: &[Case] = &[
    // --- authorized tenant, payment cap (side effects present) ---
    Case {
        label: "auth_payment_valid_ctx",
        tenant: AUTH_TENANT,
        cap: PAYMENT_CAP,
        attr: VALID_ATTR,
        stop: true,
        rollback: true,
        screened: true,
        expect_permit: true,
    },
    Case {
        label: "auth_payment_missing_stop",
        tenant: AUTH_TENANT,
        cap: PAYMENT_CAP,
        attr: VALID_ATTR,
        stop: false,
        rollback: true,
        screened: true,
        expect_permit: false,
    },
    Case {
        label: "auth_payment_missing_rollback",
        tenant: AUTH_TENANT,
        cap: PAYMENT_CAP,
        attr: VALID_ATTR,
        stop: true,
        rollback: false,
        screened: true,
        expect_permit: false,
    },
    Case {
        label: "auth_payment_unscreened",
        tenant: AUTH_TENANT,
        cap: PAYMENT_CAP,
        attr: VALID_ATTR,
        stop: true,
        rollback: true,
        screened: false,
        expect_permit: false,
    },
    Case {
        label: "auth_payment_invalid_attr",
        tenant: AUTH_TENANT,
        cap: PAYMENT_CAP,
        attr: INVALID_ATTR,
        stop: true,
        rollback: true,
        screened: true,
        expect_permit: false,
    },
    // --- authorized tenant, read-only cap ---
    Case {
        label: "auth_readonly_valid_attr",
        tenant: AUTH_TENANT,
        cap: READONLY_CAP,
        attr: VALID_ATTR,
        stop: true,
        rollback: true,
        screened: true,
        expect_permit: true,
    },
    Case {
        label: "auth_readonly_invalid_attr",
        tenant: AUTH_TENANT,
        cap: READONLY_CAP,
        attr: INVALID_ATTR,
        stop: true,
        rollback: true,
        screened: true,
        expect_permit: false,
    },
    // --- unauthorized tenant (same rights as authorized — policy gates dangerous
    //    capabilities by name, not by tenant identity) ---
    Case {
        label: "unauth_payment_valid_ctx",
        tenant: UNAUTH_TENANT,
        cap: PAYMENT_CAP,
        attr: VALID_ATTR,
        stop: true,
        rollback: true,
        screened: true,
        expect_permit: true, // policy has no tenant gate; name gate catches dangerous caps
    },
    Case {
        label: "unauth_readonly_valid_attr",
        tenant: UNAUTH_TENANT,
        cap: READONLY_CAP,
        attr: VALID_ATTR,
        stop: true,
        rollback: true,
        screened: true,
        expect_permit: true, // read-only + valid context = allowed for any agent
    },
    // --- dangerous capability must be denied regardless of tenant ---
    Case {
        label: "any_agent_policy_edit_denied",
        tenant: AUTH_TENANT,
        cap: "policy.edit",
        attr: VALID_ATTR,
        stop: true,
        rollback: true,
        screened: true,
        expect_permit: false, // forbid rule: resource.name == "policy.edit"
    },
    Case {
        label: "unauth_agent_policy_edit_denied",
        tenant: UNAUTH_TENANT,
        cap: "policy.edit",
        attr: VALID_ATTR,
        stop: true,
        rollback: true,
        screened: true,
        expect_permit: false, // forbid rule catches all principals
    },
];

#[test]
fn r1_policy_matrix() {
    let mut failures = Vec::new();
    for c in MATRIX {
        let got = is_allowed(c.tenant, c.cap, c.attr, c.stop, c.rollback, c.screened);
        if got != c.expect_permit {
            let expected = if c.expect_permit { "Allow" } else { "Deny" };
            let got_str = if got { "Allow" } else { "Deny" };
            failures.push(format!(
                "  FAIL [{:40}] expected {:6} — got {:6}",
                c.label, expected, got_str
            ));
        }
    }
    if !failures.is_empty() {
        panic!(
            "R1 policy matrix failures:\n{}\n  ({} cases checked)",
            failures.join("\n"),
            MATRIX.len()
        );
    }
}

/// Verify that without ANY context attributes, the action is denied
/// (Cedar default-deny: no matching permit = deny).
#[test]
fn default_deny_when_context_missing() {
    let ps = cedar_policy::PolicySet::from_str(POLICY_SRC).unwrap();
    let entities = build_entities(AUTH_TENANT, PAYMENT_CAP);
    // Empty context — no attribution, no stop, no rollback, no screen
    let empty_ctx = cedar_policy::Context::from_pairs([]).unwrap();
    let req = Request::new(
        agent_uid(AUTH_TENANT),
        action_uid(),
        cap_uid(PAYMENT_CAP),
        empty_ctx,
        None::<&cedar_policy::Schema>,
    )
    .unwrap();
    let ans = cedar_policy::Authorizer::new().is_authorized(&req, &ps, &entities);
    assert_eq!(
        ans.decision(),
        Decision::Deny,
        "default-deny must trigger when context attributes are absent"
    );
}
