//! Isolate which Cedar 4.12 syntax form the repo policy needs.
//! Run: cargo test -p margin-policy --test cedar_variants -- --nocapture
use std::str::FromStr;

fn try_parse(name: &str, src: &str) {
    match cedar_policy::PolicySet::from_str(src) {
        Ok(_) => println!("{name}: OK"),
        Err(e) => println!("{name}: FAIL — {e}"),
    }
}

#[test]
fn cedar_syntax_variants() {
    // A: current repo style — namespace + `type` decls + Action::Name
    try_parse("A ns+type+ActionName", r#"
namespace Margin {
  type Agent { tenant_id: String };
  type Capability { name: String };
}
permit (principal: Margin::Agent, action in [Action::Name("invoke")], resource: Margin::Capability) when { true };
"#);
    // B: namespace + entity decls + namespaced action uid
    try_parse("B ns+entity+uid", r#"
namespace Margin {
  entity Agent { tenant_id: String };
  entity Capability { name: String };
}
permit (principal: Margin::Agent, action in [Margin::Action::"invoke"], resource: Margin::Capability) when { true };
"#);
    // C: plain entities, no namespace
    try_parse("C plain", r#"
entity Agent { tenant_id: String };
entity Capability { name: String };
permit (principal: Agent, action in [Action::"invoke"], resource: Capability) when { true };
"#);
    // D: current repo file verbatim (the actual failure)
    let src = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../policies/cedar/margin.cedar")
    ).unwrap();
    try_parse("D repo file verbatim", &src);
}

#[test]
fn policies_only_parse() {
    // E: declarations stripped — permit/forbid only, qualified type refs
    try_parse("E policies-only", r#"
permit (principal: Margin::Agent, action in [Action::Name("invoke")], resource: Margin::Capability)
when { context.has_stop_conditions == true };
"#);
}

#[test]
fn entity_uid_forms() {
    // F: entity-uid equality, Action::Name (3.x-style action id)
    try_parse("F uid==+ActionName", r#"
permit (principal == Margin::Agent::"t1", action == Action::Name("invoke"), resource == Margin::Capability::"circle.x402.pay")
when { context.has_stop_conditions == true };
"#);
    // G: entity-uid equality, plain-string action id
    try_parse("G uid==+ActionStr", r#"
permit (principal == Margin::Agent::"t1", action == Action::"invoke", resource == Margin::Capability::"circle.x402.pay")
when { context.has_stop_conditions == true };
"#);
    // H: `in` forms for action group / resource hierarchy
    try_parse("H in-forms", r#"
permit (principal in Margin::Agent::"all", action in [Action::Name("invoke")], resource in Margin::Capability::"gateway")
when { context.has_stop_conditions == true };
"#);
}
#[test]
fn money_comparisons() {
    // I: decimal-string comparisons via builtin less/le — Cedar has no decimal literals
    try_parse("I money-as-strings", r#"
forbid (principal, action, resource)
when { context.lower_bound_profit == "0.00" };
"#);
    // J: ip/builtin ops for completeness
    try_parse("J free-principal", r#"
permit (principal, action, resource)
when { context.counterparty_screened == true };
"#);
}

#[test]
fn is_type_guards() {
    // K: `is` type constraints on free principal/resource (schema-less type safety)
    try_parse("K is-guards", r#"
permit (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::Capability
)
when { context.has_stop_conditions == true && context.attribution_method in ["holdout", "direct_reconciliation"] };

forbid (principal, action, resource)
when { resource.name == "policy.edit" };
"#);
}
