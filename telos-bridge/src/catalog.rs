//! The whole tool surface: five named tools, each with its schema, its side
//! effect and the code path that runs it. A tool that is not in this table is
//! not callable, whatever a policy says.

use conduit_mcp::Tool;
use serde_json::{json, Value};

/// Where a tool's work happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Forwarded to the `telos-mcp` stdio server (memory).
    Memory,
    /// The bridge's own Cedar decision, returned as data.
    PolicyCheck,
    /// The bridge's receipt log.
    ReceiptList,
    /// One fixed, read-only Orca command.
    OrcaStatus,
}

/// One tool.
#[derive(Clone, Copy, Debug)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub kind: Kind,
    /// `read_only`, `write_local`, ... (the gate's vocabulary).
    pub side_effect: &'static str,
}

impl ToolSpec {
    /// The Cedar resource name this tool is authorized as.
    #[must_use]
    pub fn cedar_resource(&self) -> String {
        format!("mcp.tool.{}", self.name)
    }

    /// The MCP descriptor.
    #[must_use]
    pub fn tool(&self) -> Tool {
        Tool::new(self.name, self.description, self.schema())
    }

    fn schema(&self) -> Value {
        match self.kind {
            Kind::Memory => match self.name {
                "memory_recall" => json!({
                    "type": "object",
                    "properties": {
                        "query": {"type": "string", "maxLength": 512},
                        "scope": {"type": "string", "maxLength": 128},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 20}
                    },
                    "required": ["query"],
                    "additionalProperties": false
                }),
                _ => json!({
                    "type": "object",
                    "properties": {
                        "text": {"type": "string", "maxLength": 8192},
                        "scope": {"type": "string", "maxLength": 128},
                        "source": {"type": "string", "maxLength": 256}
                    },
                    "required": ["text"],
                    "additionalProperties": false
                }),
            },
            Kind::PolicyCheck => json!({
                "type": "object",
                "properties": {
                    "tool": {"type": "string", "description": "An MCP tool name to ask about, e.g. memory_recall."}
                },
                "required": ["tool"],
                "additionalProperties": false
            }),
            Kind::ReceiptList => json!({
                "type": "object",
                "properties": {
                    "limit": {"type": "integer", "minimum": 1, "maximum": 50, "default": 10}
                },
                "additionalProperties": false
            }),
            Kind::OrcaStatus => json!({"type": "object", "properties": {}, "additionalProperties": false}),
        }
    }
}

/// The catalogue, in the order `tools/list` reports it.
pub const TOOLS: &[ToolSpec] = &[
    ToolSpec {
        name: "memory_recall",
        description: "Recall Telos memories by keyword (BM25 over the shared iotaDB memory instance). Read-only.",
        kind: Kind::Memory,
        side_effect: "read_only",
    },
    ToolSpec {
        name: "memory_record",
        description: "Store one durable memory in the shared iotaDB memory instance. The only writing tool on this bridge; Cedar-gated.",
        kind: Kind::Memory,
        side_effect: "write_local",
    },
    ToolSpec {
        name: "policy_check",
        description: "Ask the bridge's Cedar allowlist what it would decide for a named MCP tool, without running it.",
        kind: Kind::PolicyCheck,
        side_effect: "read_only",
    },
    ToolSpec {
        name: "receipt_list",
        description: "The bridge's most recent decision receipts (one JSON document per line), newest last.",
        kind: Kind::ReceiptList,
        side_effect: "read_only",
    },
    ToolSpec {
        name: "orca_status",
        description: "Read-only Orca coordination: the output of `orca status` on this workstation.",
        kind: Kind::OrcaStatus,
        side_effect: "read_only",
    },
];

/// Look one up by exact name.
#[must_use]
pub fn find(name: &str) -> Option<&'static ToolSpec> {
    TOOLS.iter().find(|t| t.name == name)
}

/// Every descriptor for `tools/list`.
#[must_use]
pub fn descriptors() -> Vec<Tool> {
    TOOLS.iter().map(ToolSpec::tool).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_valid_gate_tools() {
        let mut seen = std::collections::HashSet::new();
        for t in TOOLS {
            assert!(seen.insert(t.name), "duplicate tool {}", t.name);
            assert!(
                crate::policy::valid_tool_name(t.name),
                "{} is not a valid tool name",
                t.name
            );
            assert_eq!(t.cedar_resource(), format!("mcp.tool.{}", t.name));
        }
        assert!(find("memory_forget").is_none(), "the delete tool is not exposed");
    }

    #[test]
    fn every_descriptor_has_a_schema() {
        for tool in descriptors() {
            assert_eq!(tool.input_schema["type"], "object");
        }
    }
}
