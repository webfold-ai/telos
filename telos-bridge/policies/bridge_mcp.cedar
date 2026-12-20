// telos-bridge: the Cedar allowlist for the MCP bridge (Orca item 694,
// Operately orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR).
//
// Shape: the bridge builds the same request telos-gate does.
//   principal  Margin::Agent::"agent-{tenant}"
//   action     Action::"invoke"
//   resource   Margin::Capability::"mcp.tool.{name}"   (resource.name == that string)
//   context    the margin P&L fields of a zero-cost proposal (UNLIMITED_JDM)
//
// This is an ALLOWLIST. Cedar's default is deny, so a tool with no permit below
// is refused, including a tool that exists in the bridge's catalogue but was
// not added here. There is deliberately no permit-all.

// Read-only tools.
permit (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::Capability
)
when {
  resource.name == "mcp.tool.memory_recall" ||
  resource.name == "mcp.tool.policy_check" ||
  resource.name == "mcp.tool.receipt_list" ||
  resource.name == "mcp.tool.orca_status"
};

// The one writing tool. Named explicitly: adding another write means editing
// this line and the catalogue together, on purpose.
permit (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::Capability
)
when {
  resource.name == "mcp.tool.memory_record"
};

// Belt and braces for the destructive memory tool: it is not in the
// catalogue, and this forbid keeps it out even if a catalogue mistake adds it.
forbid (principal, action, resource)
when { resource.name == "mcp.tool.memory_forget" };
