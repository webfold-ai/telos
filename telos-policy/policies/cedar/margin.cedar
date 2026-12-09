// Margin — Cedar policy (default-deny).
// Layer 2 of the control hierarchy: may this agent identity invoke this
// capability on this resource in this context. Forbids override permits.
// Never the only control — the on-chain contract (layer 1) and P&L gates
// (layer 4, exact rust_decimal arithmetic in services/policy/src/engine.rs)
// sit outside this file.
//
// Cedar 4.x note: this file is POLICIES ONLY (no namespace/type declarations —
// those are schema syntax and do not parse in a PolicySet). Entity types are
// asserted with `is` guards against the UIDs the engine constructs:
//   Margin::Agent::"agent-{tenant_id}" · Margin::Capability::"{name}" · Action::"invoke"
// Money is deliberately NOT compared here: Cedar has no decimal type and
// string comparison would be lexicographic. All USDC arithmetic is layer 4,
// in Rust, on rust_decimal::Dec.

// Permit only when the identity is the tenant's agent, the action is a
// capability invocation, and the evidence/shape obligations hold.
permit (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::Capability
)
when {
  // attribution plan is mandatory for paid actions
  // (`in` is entity-membership in Cedar 4.x schema-less eval and type-errors
  //  on strings — use list.contains() for value membership)
  ["holdout", "ab_test", "before_after", "matched_control", "direct_reconciliation"].contains(context.attribution_method) &&
  context.has_stop_conditions == true &&
  context.has_rollback == true
};

// Hard denials — no permit may override these.

// Never act through an unscreened counterparty.
forbid (principal, action, resource)
when { context.counterparty_screened == false };

// Never act without stop conditions or a rollback path.
forbid (principal, action, resource)
when { !(context.has_stop_conditions == true && context.has_rollback == true) };

// Never allow the agent to widen its own authority.
forbid (principal, action, resource)
when {
  resource.name == "policy.edit" ||
  resource.name == "cedar.edit" ||
  resource.name == "contract.upgrade_without_timelock"
};

// ---------------------------------------------------------------------------
// Layer 5: publish action (diligence/claims integrity).
// The integrity engine (services/diligence/src/integrity.rs) is the primary
// publish gate; this section is its Cedar mirror for Action::"publish" on
// Margin::Capability::"diligence.publish". Money NEVER appears here — only
// the integrity booleans: has_overrides, discloses_overrides,
// all_evidence_verified. Identity/tenant binding is layer 2's concern.
// ---------------------------------------------------------------------------

// Publish only when every claim byte-verified AND overrides are disclosed.
permit (
  principal is Margin::Agent,
  action == Action::"publish",
  resource is Margin::Capability
)
when {
  context.all_evidence_verified == true &&
  context.discloses_overrides == true
};

// Hard denial: silent overrides can never publish (fundlens: overrides are
// disclosed, never silent).
forbid (
  principal is Margin::Agent,
  action == Action::"publish",
  resource is Margin::Capability
)
when {
  context.has_overrides == true &&
  !(context.discloses_overrides == true)
};

// Hard denial: unverified evidence can never publish (kalsin: a claim
// without evidence is refuse).
forbid (
  principal is Margin::Agent,
  action == Action::"publish",
  resource is Margin::Capability
)
when {
  context.all_evidence_verified == false
};
