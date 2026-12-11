// Telos - staff RBAC: the agent-as-employee principal (item 449 step 2).
//
// This is the third entry point's policy (`PolicyEngine::authorize_staff_action`).
// The other two rulesets in this directory are untouched: margin.cedar is the
// money stack (`authorize`) and default-permit.cedar is the tool-call gate
// (`authorize_tool_call`). Here the principal is a subject - a human or an
// agent, with attributes, groups and features - and the resource is a staff
// row, not a capability.
//
// Entity model (schemas/staff-rbac.cedarschema.json):
//   Staff::Principal  attrs tenant_id, org_id, kind, subject, key_id,
//                     principal_id, staff_member_id, features; parents: Groups
//   Staff::Group      attrs name, roles
//   Staff::Role       attrs name, features, organizations
//   Staff::Resource   attrs type, org_id, owner_principal, source, locked,
//                     staff_member_id
//   Action::"read" | "write" | "approve" | "propose"
//
// The rule below is the design's four clauses. Every permit is also bounded by
// the hard forbids at the bottom, which no permit can override.
//
// Every permit compares the RESOURCE's own organization with the principal's,
// not only the request context: a caller that builds the context from its own
// session must not be able to reach a row that belongs to another
// organization. Four-eyes compares subjects, so clause 3 also refuses a
// proposal that carries no proposer subject at all.

// 1. Who reads an agent's time entries: the owner, or someone with the
//    all-timesheets feature.
permit (
  principal is Staff::Principal,
  action == Action::"read",
  resource is Staff::Resource
)
when {
  resource.type == "time_entry" &&
  context.tenant_id == principal.tenant_id &&
  context.org_id == principal.org_id &&
  resource.org_id == principal.org_id &&
  ( resource.owner_principal == principal.principal_id
    || principal.features.contains("staff.timesheets.manage_all") )
};

// 2. An agent acting inside its scoped role: the feature it needs is in its
//    effective set, the row is an unlocked nexus work record.
permit (
  principal is Staff::Principal,
  action == Action::"write",
  resource is Staff::Resource
)
when {
  principal.kind == "agent" &&
  context.tenant_id == principal.tenant_id &&
  context.org_id == principal.org_id &&
  resource.org_id == principal.org_id &&
  context.required_feature != "" &&
  principal.features.contains(context.required_feature) &&
  resource.source == "nexus-work-record" &&
  resource.locked == false
};

// 3. A human approving an agent-proposed record (the inbox_ops pattern),
//    four-eyes: the proposer cannot approve its own proposal.
permit (
  principal is Staff::Principal,
  action == Action::"approve",
  resource is Staff::Resource
)
when {
  principal.kind == "human" &&
  context.tenant_id == principal.tenant_id &&
  context.org_id == principal.org_id &&
  resource.org_id == principal.org_id &&
  context.required_feature != "" &&
  principal.features.contains(context.required_feature) &&
  context.proposed_by_kind == "agent" &&
  context.proposed_by_principal != "" &&
  context.proposed_by_principal != principal.subject
};

// 4. Hard forbids. No permit above can override these.

// Cross-tenant is never a decision the policy makes.
forbid (principal, action, resource)
when { principal.tenant_id != context.tenant_id };

// An agent never approves. Approval is a human, four-eyes action.
forbid (principal is Staff::Principal, action == Action::"approve", resource)
when { principal.kind == "agent" };

// A locked report is read-only, for everyone but a read.
forbid (principal is Staff::Principal, action, resource is Staff::Resource)
when { resource.locked == true && action != Action::"read" };

// Belt-and-braces: the agent role must never be provisioned with manage_all,
// and the policy says so even if a provisioning bug grants it.
forbid (principal is Staff::Principal, action, resource)
when { principal.kind == "agent" && principal.features.contains("staff.timesheets.manage_all") };

// "Agents are employees" is the staff link. A principal with no staff row may
// not take an employee action, whatever features it holds.
forbid (principal is Staff::Principal, action, resource)
when {
  principal.staff_member_id == "" &&
  ( action == Action::"write" ||
    action == Action::"approve" ||
    action == Action::"propose" )
};
