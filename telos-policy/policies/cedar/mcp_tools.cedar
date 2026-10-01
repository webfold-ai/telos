// Ptyktos/mcp_tools.cedar — Cedar policy for MCP tool calls (Phase 5.2 +
// Slice 6 of swot-pageindex.md).
//
// Gates every `mcp.tool.*` invocation against:
// - tenant identity (a customer can't invoke another tenant's tools)
// - tool name (destructive tools require approval; read tools are free)
// - argument shape (raw-payload size cap; PII redaction verified)
// - depth (for tree_search, max tree-walk depth per call)
//
// Layer 2 of the control hierarchy: layer 1 is the on-chain contract;
// layer 3 is the OTel audit row (ptyktos.agent_usage.v1); layer 4 is
// the exact-decimal P&L arithmetic in Rust. Cedar is the policy layer;
// none of the other layers depend on it.
//
// Cedar 4.x note: this file is POLICIES ONLY. Entity types are asserted
// with `is` guards against the UIDs the engine constructs:
//   Mcp::Agent::"agent-{tenant_id}" · Mcp::Tool::"{server}.{tool}" · Action::"invoke"

// ============================================================================
// PERMITS — every MCP tool call needs at least one of these to fire.
// ============================================================================

// Read-only tools are free for any verified tenant agent. The list
// matches `conduit::federation::annotation:readOnlyHint=true`.
permit (
  principal is Mcp::Agent,
  action == Action::"invoke",
  resource is Mcp::Tool
)
when {
  resource.name in [
    "ptyktos-webfold_search", "ptyktos-webfold_list",
    "ptyktos-pii-svc_detect", "ptyktos-pii-svc_redact",
    "ptyktos-fold_query", "ptyktos-fold_read"
  ] &&
  context.tenant_id == principal.tenant_id
};

// Tree-search (Slice 5 of swot-pageindex.md — the Ptyktos-native
// vectorless tree-reasoning MCP tool). Default permit for verified
// tenant agents with a depth cap; deeper walks require approval.
permit (
  principal is Mcp::Agent,
  action == Action::"invoke",
  resource is Mcp::Tool
)
when {
  resource.name == "ptyktos.tree_search" &&
  context.tenant_id == principal.tenant_id &&
  context.max_depth <= 8 &&
  context.raw_payload_bytes <= 1048576  // 1 MiB hard cap
};

// Ptyktos-native memory tools (fold_native, fold_add) — append-only.
permit (
  principal is Mcp::Agent,
  action == Action::"invoke",
  resource is Mcp::Tool
)
when {
  resource.name in ["ptyktos-fold_add", "ptyktos-fold_native"] &&
  context.tenant_id == principal.tenant_id &&
  context.raw_payload_bytes <= 65536  // 64 KiB cap on memory append
};

// ============================================================================
// APPROVAL REQUIRED — destructive tools + deep tree walks.
// ============================================================================

// Destructive tools (delete, archive, override). Default: require
// human approval; only agents with `may_act.granted=true` skip.
permit (
  principal is Mcp::Agent,
  action == Action::"invoke",
  resource is Mcp::Tool
)
when {
  resource.name in [
    "ptyktos-webfold_delete", "ptyktos-webfold_archive",
    "ptyktos-fold_delete", "ptyktos-webfold_override"
  ] &&
  context.tenant_id == principal.tenant_id &&
  context.may_act_granted == true
};

// Deep tree walks (depth > 8). The cost ceiling from `conduit::tools
// ::tree_search::TreeSearchInput.max_depth` plus the consumer's LLM
// budget gates these.
permit (
  principal is Mcp::Agent,
  action == Action::"invoke",
  resource is Mcp::Tool
)
when {
  resource.name == "ptyktos.tree_search" &&
  context.tenant_id == principal.tenant_id &&
  context.max_depth <= 32 &&
  context.max_depth > 8 &&
  context.may_act_granted == true &&
  context.raw_payload_bytes <= 4194304  // 4 MiB cap on deep walks
};

// ============================================================================
// HARD FORBIDS — no permit may override.
// ============================================================================

// Cross-tenant access. Even if `may_act_granted=true`, an agent can
// never invoke a tool on a different tenant's data.
forbid (principal, action, resource)
when { principal.tenant_id != context.tenant_id };

// Tool calls with empty tenant context. The audit row's `tenant_id`
// MUST be present; a missing tenant is a logging bug, not a free
// pass.
forbid (principal, action, resource)
when { context.tenant_id == "" };

// Tool calls that bypass PII redaction. The `ptyktos-redact` crate is
// the redaction primitive; a tool call that says `redacted=false`
// against a known-PII arg shape is denied.
forbid (principal, action, resource)
when {
  context.contains_pii == true &&
  context.redacted == false
};

// Tree-walk depth > 32 — the cost ceiling is hard, regardless of
// `may_act_granted`. Beyond this depth, the LLM cost is unbounded.
forbid (principal, action, resource)
when {
  resource.name == "ptyktos.tree_search" &&
  context.max_depth > 32
};

// Tool calls above the raw-payload size cap. The cap is per-tool;
// the rule is the most permissive (read tools: 1 MiB; deep walks: 4 MiB;
// memory append: 64 KiB). Above the highest cap, deny.
forbid (principal, action, resource)
when { context.raw_payload_bytes > 4194304 };
