//! Debug: which clause of the full repo policy denies the happy path?
//! Mirrors engine.rs entity construction exactly, then isolates each forbid.
use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use cedar_policy::{Entities, Entity, EntityUid, Request, RestrictedExpression};

#[test]
fn isolate_deny() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let policy_path = manifest_dir.join("../../policies/cedar/margin.cedar");
    let full_policy = std::fs::read_to_string(&policy_path)
        .unwrap_or_else(|_| panic!("Failed to read cedar policy from {:?}", policy_path));

    let rx = |s: String| RestrictedExpression::new_string(s);

    // --- entities, exactly as engine.rs builds them ---
    let ptype = "Margin::Agent".parse::<cedar_policy::EntityTypeName>().unwrap();
    let puid = EntityUid::from_type_name_and_id(ptype, cedar_policy::EntityId::new("agent-t1"));
    let mut p_attrs: HashMap<String, RestrictedExpression> = HashMap::new();
    p_attrs.insert("tenant_id".into(), rx("t1".into()));
    let principal = Entity::new(puid.clone(), p_attrs, HashSet::new()).unwrap();

    let rtype = "Margin::Capability".parse::<cedar_policy::EntityTypeName>().unwrap();
    let ruid = EntityUid::from_type_name_and_id(rtype, cedar_policy::EntityId::new("circle.x402.pay"));
    let mut r_attrs: HashMap<String, RestrictedExpression> = HashMap::new();
    r_attrs.insert("name".into(), rx("circle.x402.pay".into()));
    let resource = Entity::new(ruid.clone(), r_attrs, HashSet::new()).unwrap();

    let atype = "Action".parse::<cedar_policy::EntityTypeName>().unwrap();
    let action_uid = EntityUid::from_type_name_and_id(atype, cedar_policy::EntityId::new("invoke"));
    let action = Entity::new_no_attrs(action_uid.clone(), HashSet::new());

    let entities = Entities::from_entities([principal, resource, action], None).unwrap();

    let ctx = cedar_policy::Context::from_pairs([
        ("has_stop_conditions".to_string(), RestrictedExpression::new_bool(true)),
        ("has_rollback".to_string(), RestrictedExpression::new_bool(true)),
        ("counterparty_screened".to_string(), RestrictedExpression::new_bool(true)),
        ("attribution_method".to_string(), rx("holdout".into())),
    ])
    .unwrap();

    let req = Request::new(puid, action_uid, ruid, ctx, None::<&cedar_policy::Schema>).unwrap();

    let eval = |label: &str, src: &str| {
        let ps = cedar_policy::PolicySet::from_str(src).unwrap();
        let ans = cedar_policy::Authorizer::new().is_authorized(&req, &ps, &entities);
        let errs: Vec<String> = ans.diagnostics().errors().map(|e| e.to_string()).collect();
        println!("{label}: {:?}  errors: {:?}", ans.decision(), errs);
    };

    // permit alone
    eval(
        "permit-only",
        r#"
permit (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::Capability
)
when {
  context.attribution_method in ["holdout", "ab_test", "before_after", "matched_control", "direct_reconciliation"] &&
  context.has_stop_conditions == true &&
  context.has_rollback == true
};
"#,
    );

    // permit + each forbid
    let forbids: [(&str, &str); 3] = [
        ("+forbid-unscreend", "forbid (principal, action, resource)\nwhen { context.counterparty_screened == false };"),
        ("+forbid-no-stops", "forbid (principal, action, resource)\nwhen { !(context.has_stop_conditions == true && context.has_rollback == true) };"),
        ("+forbid-auth-widen", "forbid (principal, action, resource)\nwhen { resource.name == \"policy.edit\" || resource.name == \"cedar.edit\" || resource.name == \"contract.upgrade_without_timelock\" };"),
    ];
    for (label, f) in &forbids {
        let src = format!(
            "permit (principal is Margin::Agent, action == Action::\"invoke\", resource is Margin::Capability) when {{ context.attribution_method == \"holdout\" && context.has_stop_conditions == true && context.has_rollback == true }};\n{f}"
        );
        eval(label, &src);
    }

    // variant: contains() instead of `in` for string-list membership
    eval(
        "permit-contains",
        r#"
permit (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::Capability
)
when {
  ["holdout", "ab_test", "before_after", "matched_control", "direct_reconciliation"].contains(context.attribution_method) &&
  context.has_stop_conditions == true &&
  context.has_rollback == true
};
"#,
    );

    // the whole repo file
    eval("full-repo-file", &full_policy);
}
