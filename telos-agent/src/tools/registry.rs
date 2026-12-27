//! The tool registry: the specs offered to the model and the `(name, args)`
//! validator. This is the pipeline's *validate* stage for tool shape; policy
//! and execution live above it in `host.rs`/`seam.rs`.
//!
//! The advertised vocabulary is [`ORDER`] for the coding toolset and
//! [`COMPANION_ORDER`] for the companion one, plus the MCP tools registered by
//! [`crate::tools::mcp`]. `bash` is accepted as an alias of `shell` so the W01
//! scripted vocabulary and recorded fixtures keep working; aliases are
//! registry-only and MUST NOT enter the wire array
//! (`docs/ARCHITECTURE.md` §12).

use agent_loop::action::{code_action_tool_schemas, CodeAction, ToolSchema};

use crate::types::{ToolCall, ToolSpec, Toolset};

use super::grep::GrepRequest;
use super::patch::PatchRequest;
use super::{Plan, SHELL_TOOL};

/// Fixed registration order (cache stability, `docs/ARCHITECTURE.md` §12).
const ORDER: &[&str] = &[
    "read",
    "write",
    "edit",
    "patch",
    "glob",
    "grep",
    "lsp_diagnostics",
    "shell",
    "think",
    "spawn",
    "notes",
    "memory",
    "webfetch",
    "vent",
    "bind_task",
];

/// The companion toolset adds the scheduler surface (`docs/ARCHITECTURE.md` §3)
/// **and the memory surface**: `ModeProfile::companion` sets
/// `context.memory_sources = true`, so a companion session's frozen prefix
/// carries the live memory block and its recall is priced through the W32 T6
/// break path. A recall a profile cannot name a tool for is not a recall, so
/// `memory` is advertised here and the wire schema carries it.
///
/// The order is fixed. The two lists agree through `notes` and `memory`, then
/// part company — `schedule` is companion-only, `webfetch` trails both — so
/// adding a name at the tail leaves every earlier index where it was.
const COMPANION_ORDER: &[&str] = &[
    "read",
    "write",
    "edit",
    "patch",
    "glob",
    "grep",
    "lsp_diagnostics",
    "shell",
    "think",
    "spawn",
    "notes",
    "memory",
    "schedule",
    "webfetch",
    "bind_task",
];

fn order_for(toolset: Toolset) -> &'static [&'static str] {
    match toolset {
        Toolset::Coding => ORDER,
        Toolset::Companion => COMPANION_ORDER,
    }
}

/// Map a model-facing name to its canonical tool name. The only alias is
/// `bash` → `shell` (the W01 vocabulary kept, `docs/waves/w02-tools-pipeline.md`).
pub(crate) fn canonical_name(name: &str) -> &str {
    match name {
        "bash" => SHELL_TOOL,
        other => other,
    }
}

/// True when `name` is one of the native wire names ([`ORDER`]). MCP
/// registration uses this to reject a `server_tool` that happens to spell a
/// native name (`lsp` + `diagnostics` → `lsp_diagnostics`); see finding 4 of
/// `design/reviews/w02-xiaomi.md`.
pub(crate) fn is_native_name(name: &str) -> bool {
    ORDER.contains(&name) || COMPANION_ORDER.contains(&name)
}

/// The canonical tool specs for a toolset, in registration order.
pub(crate) fn native_specs(toolset: Toolset) -> Vec<ToolSpec> {
    let order = order_for(toolset);
    let mut out = Vec::with_capacity(order.len());
    for name in order {
        let spec = match *name {
            "read" => read_spec(toolset),
            "bind_task" => bind_task_spec(toolset),
            "edit" => edit_spec(toolset),
            "patch" => patch_spec(toolset),
            "shell" => shell_spec(toolset),
            "lsp_diagnostics" => lsp_spec(toolset),
            "spawn" => spawn_spec(toolset),
            "notes" => super::notes::spec(toolset),
            "schedule" => super::schedule::spec(toolset),
            "memory" => super::memory::spec(toolset),
            "webfetch" => super::webfetch::spec(toolset),
            "vent" => vent_spec(toolset),
            other => schema_spec(other, toolset),
        };
        out.push(spec);
    }
    out
}

fn schema_spec(name: &str, toolset: Toolset) -> ToolSpec {
    match code_action_tool_schemas().iter().find(|s| s.name == name) {
        Some(schema) => ToolSpec {
            name: name.to_string(),
            description: schema.description.to_string(),
            params: params_schema(schema),
            toolset,
        },
        // Unreachable while ORDER ⊆ the vendored schema names; a change to one
        // without the other is caught by `every_advertised_tool_has_a_spec`.
        None => ToolSpec {
            name: name.to_string(),
            description: String::new(),
            params: serde_json::json!({"type": "object", "properties": {}, "required": []}),
            toolset,
        },
    }
}

fn read_spec(toolset: Toolset) -> ToolSpec {
    ToolSpec {
        name: "read".into(),
        description: "Read files (text; images/binary are described), one `line: content` per \
                      line. Each header carries `sha256:<hash>`, the anchor an edit or patch \
                      call must pass. Page with offset/limit; a truncated body names the offset \
                      that continues it."
            .into(),
        params: serde_json::json!({
            "type": "object",
            "properties": {
                "paths": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "One or more paths to read"
                },
                "offset": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "First line to emit, 0-based (default 0). At or past the last \
                                    line the read is empty, never the whole file"
                },
                "limit": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Maximum lines to emit (default 2000). Each file's body is also \
                                    capped at 51200 bytes"
                }
            },
            "required": ["paths"],
        }),
        toolset,
    }
}

fn bind_task_spec(toolset: Toolset) -> ToolSpec {
    ToolSpec {
        name: "bind_task".into(),
        description: "Verify and bind this worker seat to its Operately task. Required before any write or mutating command; reads remain allowed.".into(),
        params: serde_json::json!({
            "type": "object",
            "properties": {
                "task_id": {"type": "string", "description": "Complete Operately task id from the worker brief"}
            },
            "required": ["task_id"],
            "additionalProperties": false
        }),
        toolset,
    }
}

fn edit_spec(toolset: Toolset) -> ToolSpec {
    ToolSpec {
        name: "edit".into(),
        description: "Replace one substring in a file, guarded by the whole-file content \
                      hash from read. A stale anchor is rejected before anything is matched, \
                      never fuzzy-applied. When old_string is not byte-exact, a \
                      whitespace-only difference (indentation, line-ending style, spacing \
                      between words) is normalised and re-matched; more than one candidate is \
                      a refusal asking for more context, not a guess. new_string is written \
                      verbatim."
            .into(),
        params: serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "File to edit"},
                "anchor": {
                    "type": "string",
                    "description": "sha256 of the whole file as last read (from read's header)"
                },
                "old_string": {"type": "string", "description": "Text to replace; it must match the file up to whitespace"},
                "new_string": {"type": "string", "description": "Replacement text, written verbatim"}
            },
            "required": ["path", "anchor", "old_string", "new_string"],
        }),
        toolset,
    }
}

fn shell_spec(toolset: Toolset) -> ToolSpec {
    ToolSpec {
        name: SHELL_TOOL.to_string(),
        description: "Run a shell command in the session work dir and return its output.".into(),
        params: serde_json::json!({
            "type": "object",
            "properties": {
                "command": {"type": "string", "description": "The shell command to execute"}
            },
            "required": ["command"],
        }),
        toolset,
    }
}

fn lsp_spec(toolset: Toolset) -> ToolSpec {
    ToolSpec {
        name: "lsp_diagnostics".into(),
        description: "Read-only diagnostics for one file (no code actions, no writes).".into(),
        params: serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "File to diagnose"}
            },
            "required": ["path"],
        }),
        toolset,
    }
}

fn spawn_spec(toolset: Toolset) -> ToolSpec {
    ToolSpec {
        name: "spawn".into(),
        description:
            "Spawn a child session with a task and return a receipt; the parent continues.".into(),
        params: serde_json::json!({
            "type": "object",
            "properties": {
                "task": {"type": "string", "description": "The child's task"}
            },
            "required": ["task"],
        }),
        toolset,
    }
}

fn patch_spec(toolset: Toolset) -> ToolSpec {
    ToolSpec {
        name: "patch".into(),
        description: "Apply ordered hunks to one file, guarded by a content-hash anchor.".into(),
        params: serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "File to patch"},
                "anchor": {
                    "type": "string",
                    "description": "SHA-256 content hash of the whole file as last read"
                },
                "edits": {
                    "type": "array",
                    "description": "Ordered hunks; each old_string must match exactly once",
                    "items": {
                        "type": "object",
                        "properties": {
                            "old_string": {"type": "string"},
                            "new_string": {"type": "string"}
                        },
                        "required": ["old_string", "new_string"]
                    }
                }
            },
            "required": ["path", "anchor", "edits"],
        }),
        toolset,
    }
}

/// The vent tool's wire schema: the bounded payload of item 810's spec, with
/// the four field bounds stated so a model reads the real cap.
fn vent_spec(toolset: Toolset) -> ToolSpec {
    let field = || {
        serde_json::json!({
            "type": "string",
            "minLength": 1,
            "maxLength": telos_harness::VENT_FIELD_MAX_CHARS,
        })
    };
    ToolSpec {
        name: "vent".into(),
        description: "Record a friction report for your coordinator. Use it when you are stuck on \
                      something that is not solvable with the tools you have, or when a tool or \
                      platform behaviour is blocking you and no answer is needed to continue. \
                      This is NOT a question: nothing answers it and it never wakes anyone. If \
                      you need an answer to proceed, use worker ask / orchestration ask instead. \
                      At most one vent per turn; it never affects your verdict or review."
            .into(),
        params: serde_json::json!({
            "type": "object",
            "properties": {
                "blocked_on": field(),
                "uncertain_about": field(),
                "frustrated_by": field(),
                "suspected_defect": field(),
            },
            "additionalProperties": false,
            "minProperties": 1,
        }),
        toolset,
    }
}

fn params_schema(schema: &ToolSchema) -> serde_json::Value {
    let mut properties = serde_json::Map::new();
    let mut required = Vec::new();
    for param in schema.params {
        properties.insert(
            param.name.to_string(),
            serde_json::json!({
                "type": param.param_type,
                "description": param.description,
            }),
        );
        if param.required {
            required.push(param.name);
        }
    }
    serde_json::json!({
        "type": "object",
        "properties": properties,
        "required": required,
    })
}

/// Validated arguments. Missing/invalid fields are typed errors, never panics.
fn str_field(args: &serde_json::Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| format!("invalid arguments: missing string field {key:?}"))
}

fn opt_str(args: &serde_json::Value, key: &str) -> Option<String> {
    args.get(key).and_then(|v| v.as_str()).map(str::to_string)
}

/// Validate one call into a [`Plan`]. Native names are matched first; a
/// registered MCP `server_tool` is matched second; anything else is unknown.
pub(crate) fn plan(call: &ToolCall, mcp: &super::mcp::McpCatalog) -> Result<Plan, String> {
    let name = canonical_name(&call.name);
    let args = &call.args;
    match name {
        "bind_task" => Ok(Plan::BindTask(
            crate::tools::bind_task::BindTaskRequest::parse(args)?,
        )),
        "read" => Ok(Plan::Read(crate::tools::read::ReadRequest::parse(args)?)),
        "write" => Ok(Plan::Action(CodeAction::Write {
            path: str_field(args, "path")?,
            content: opt_str(args, "content").unwrap_or_default(),
        })),
        "edit" => Ok(Plan::Edit(crate::tools::edit::EditRequest::parse(args)?)),
        "patch" => Ok(Plan::Patch(PatchRequest::parse(args)?)),
        "glob" => Ok(Plan::Action(CodeAction::Glob {
            pattern: str_field(args, "pattern")?,
            root: opt_str(args, "root").unwrap_or_else(|| ".".into()),
        })),
        "grep" => Ok(Plan::Grep(GrepRequest::parse(args)?)),
        "lsp_diagnostics" => Ok(Plan::Lsp(crate::tools::lsp::LspRequest::parse(args)?)),
        SHELL_TOOL => Ok(Plan::Action(CodeAction::Bash {
            command: str_field(args, "command")?,
        })),
        "think" => Ok(Plan::Action(CodeAction::Think {
            thought: opt_str(args, "thought").unwrap_or_default(),
        })),
        "spawn" => Ok(Plan::Spawn(crate::tools::subagent::SpawnRequest::parse(
            args,
        )?)),
        "notes" => Ok(Plan::Note(crate::tools::notes::NotesRequest::parse(args)?)),
        "schedule" => Ok(Plan::Schedule(
            crate::tools::schedule::ScheduleRequest::parse(args)?,
        )),
        "memory" => Ok(Plan::Memory(crate::tools::memory::MemoryRequest::parse(
            args,
        )?)),
        "vent" => Ok(Plan::Vent(crate::tools::vent::VentRequest::parse(args)?)),
        "webfetch" => Ok(Plan::WebFetch(crate::tools::webfetch::FetchRequest::parse(
            args,
        )?)),
        _ => match mcp.plan(call) {
            Some(mcp_call) => Ok(Plan::Mcp(mcp_call)),
            None => Err(format!("unknown tool {name:?} for this toolset")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Host;

    fn call(name: &str, args: serde_json::Value) -> ToolCall {
        ToolCall {
            call_id: "c".into(),
            name: name.into(),
            args,
        }
    }

    #[test]
    fn advertised_vocabulary_is_the_canonical_order() {
        let specs = native_specs(Toolset::Coding);
        let names: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "read",
                "write",
                "edit",
                "patch",
                "glob",
                "grep",
                "lsp_diagnostics",
                "shell",
                "think",
                "spawn",
                "notes",
                "memory",
                "webfetch",
                "vent",
                "bind_task"
            ]
        );
    }

    #[test]
    fn every_advertised_tool_has_a_spec_and_vice_versa() {
        for spec in native_specs(Toolset::Coding) {
            assert!(ORDER.contains(&spec.name.as_str()), "{}", spec.name);
            assert_eq!(spec.params["type"], "object", "{}", spec.name);
        }
        for name in ORDER {
            assert!(
                native_specs(Toolset::Coding)
                    .iter()
                    .any(|s| s.name == *name),
                "{name} advertised without a spec"
            );
        }
    }

    /// The vent schema is the bounded payload, closed and with no required
    /// field: a model reads the real cap and that one field is enough.
    #[test]
    fn vent_spec_is_bounded_closed_and_never_an_answer() {
        let vent = native_specs(Toolset::Coding)
            .into_iter()
            .find(|s| s.name == "vent")
            .expect("the worker vocabulary advertises vent");
        assert!(
            vent.description.contains("NOT a question"),
            "{}",
            vent.description
        );
        assert!(vent.description.contains("ask"), "{}", vent.description);
        assert!(
            vent.description.contains("one vent per turn"),
            "{}",
            vent.description
        );
        assert_eq!(vent.params["additionalProperties"], false);
        assert_eq!(vent.params["minProperties"], 1);
        assert!(vent.params.get("required").is_none(), "{}", vent.params);
        for field in [
            "blocked_on",
            "uncertain_about",
            "frustrated_by",
            "suspected_defect",
        ] {
            assert_eq!(
                vent.params["properties"][field]["maxLength"],
                telos_harness::VENT_FIELD_MAX_CHARS,
                "{field}: {}",
                vent.params
            );
        }
        assert_eq!(
            vent.params["properties"]
                .as_object()
                .map(|fields| fields.len()),
            Some(4),
            "the payload is four fields and no more: {}",
            vent.params
        );
    }

    #[test]
    fn bash_is_an_alias_of_shell_but_not_advertised() {
        assert_eq!(canonical_name("bash"), "shell");
        assert!(matches!(
            plan(
                &call("bash", serde_json::json!({"command": "true"})),
                &crate::tools::mcp::McpCatalog::new()
            ),
            Ok(Plan::Action(CodeAction::Bash { .. }))
        ));
        assert!(!native_specs(Toolset::Coding)
            .iter()
            .any(|s| s.name == "bash"));
    }

    #[test]
    fn edit_and_read_specs_advertise_the_content_hash_anchor() {
        let specs = native_specs(Toolset::Coding);
        let edit = specs.iter().find(|s| s.name == "edit").expect("edit spec");
        let required = edit.params["required"].as_array().expect("required array");
        assert!(required.iter().any(|v| v == "anchor"), "{}", edit.params);
        assert!(
            edit.params["properties"]["anchor"]["description"]
                .as_str()
                .unwrap_or_default()
                .contains("sha256"),
            "{}",
            edit.params
        );
        let read = specs.iter().find(|s| s.name == "read").expect("read spec");
        assert!(read.description.contains("sha256"), "{}", read.description);
        assert!(
            read.description.contains("offset/limit"),
            "{}",
            read.description
        );
        for key in ["paths", "offset", "limit"] {
            assert!(
                read.params["properties"].get(key).is_some(),
                "read spec must advertise {key}: {}",
                read.params
            );
        }
        assert_eq!(read.params["properties"]["offset"]["type"], "integer");
        assert_eq!(read.params["properties"]["limit"]["type"], "integer");
    }

    /// The advertised limit and cap must name the constants `read.rs` enforces,
    /// so a model that reads the spec is told the real numbers.
    #[test]
    fn read_spec_quotes_the_enforced_default_limit_and_cap() {
        let read = native_specs(Toolset::Coding)
            .into_iter()
            .find(|s| s.name == "read")
            .expect("read spec");
        let limit = read.params["properties"]["limit"]["description"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        assert!(
            limit.contains(&super::super::read::DEFAULT_LIMIT_LINES.to_string()),
            "{limit}"
        );
        assert!(
            limit.contains(&super::super::read::READ_OUTPUT_CAP_BYTES.to_string()),
            "{limit}"
        );
    }

    /// INTENT-P0-T2: the tolerance is advertised *and* the anchor gate is still
    /// described as preceding it, so a model cannot read the spec as "unanchored".
    #[test]
    fn edit_spec_advertises_the_whitespace_tolerance_behind_the_anchor_gate() {
        let edit = native_specs(Toolset::Coding)
            .into_iter()
            .find(|s| s.name == "edit")
            .expect("edit spec");
        assert!(
            edit.description.contains("whitespace"),
            "{}",
            edit.description
        );
        assert!(
            edit.description.contains("before anything is matched"),
            "{}",
            edit.description
        );
        assert!(
            edit.description.contains("not a guess"),
            "the ambiguity refusal must be advertised: {}",
            edit.description
        );
        let required = edit.params["required"].as_array().expect("required array");
        assert!(
            required.iter().any(|v| v == "anchor"),
            "the anchor stays required: {}",
            edit.params
        );
        assert!(
            edit.params["properties"]["old_string"]["description"]
                .as_str()
                .unwrap_or_default()
                .contains("up to whitespace"),
            "{}",
            edit.params
        );
    }

    #[test]
    fn unknown_tool_and_missing_argument_are_typed_errors() {
        let mcp = crate::tools::mcp::McpCatalog::new();
        assert!(plan(&call("rm_rf", serde_json::json!({})), &mcp).is_err());
        assert!(plan(&call("write", serde_json::json!({"content": "x"})), &mcp).is_err());
        // an unregistered server_tool is unknown, not silently accepted
        assert!(plan(&call("unknown_list", serde_json::json!({})), &mcp).is_err());
    }

    /// The companion profile advertises recall: `memory` is in the companion
    /// wire schema with the full op set and provenance rules, and a recall
    /// dispatched under `Toolset::Companion` reaches the same seam, names the
    /// memories it used and carries the priced break.
    ///
    /// This is the W32 T6 claim read off the companion profile: `memory_sources
    /// = true` puts the live memory block in a companion's frozen prefix, so a
    /// schema without `memory` advertises a prefix it cannot recall from.
    #[test]
    fn the_companion_schema_advertises_the_memory_tool_and_can_recall() {
        let specs = native_specs(Toolset::Companion);
        let names: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
        let memory = specs
            .iter()
            .find(|s| s.name == "memory")
            .expect("the companion profile MUST advertise `memory`");
        assert_eq!(
            names,
            vec![
                "read",
                "write",
                "edit",
                "patch",
                "glob",
                "grep",
                "lsp_diagnostics",
                "shell",
                "think",
                "spawn",
                "notes",
                "memory",
                "schedule",
                "webfetch",
                "bind_task"
            ],
            "the companion vocabulary is fixed"
        );
        // The wire schema is the memory tool's own, not a shell: the op set and
        // the derived-provenance rule are what a model reads.
        let ops = memory.params["properties"]["op"]["enum"]
            .as_array()
            .expect("op enum");
        assert_eq!(
            ops,
            &vec![
                serde_json::json!("search"),
                serde_json::json!("add"),
                serde_json::json!("supersede"),
                serde_json::json!("retract"),
            ],
            "{}",
            memory.params
        );
        for absent in ["class", "origin", "author", "body_hash"] {
            assert!(
                memory.params["properties"].get(absent).is_none(),
                "provenance is derived, never an argument: {absent} in {}",
                memory.params
            );
        }

        // The advertised schema and the dispatch seam agree: a recall under
        // Toolset::Companion names its memories and prices the break.
        let dir =
            std::env::temp_dir().join(format!("intent-companion-recall-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let rates = dir.join("rates/deepseek");
        std::fs::create_dir_all(&rates).expect("rates dir");
        std::fs::write(
            rates.join("deepseek-chat.json"),
            serde_json::json!({
                "version": "ds-companion-1",
                "currency": "USD",
                "input": 140_000, "output": 280_000, "reasoning": 280_000,
                "cache_read": 14_000, "cache_write": 140_000,
                "tiers": [], "effective_from": "2026-09-01"
            })
            .to_string(),
        )
        .expect("write rate table");
        let previous = std::env::var_os(crate::model_switch::RATES_DIR_ENV);
        std::env::set_var(crate::model_switch::RATES_DIR_ENV, dir.join("rates"));

        let mut host = crate::host::SessionHost::open(
            &dir.join("events.jsonl"),
            &dir,
            "deepseek/deepseek-chat",
            crate::approvals::NamedMode::new(Some(crate::types::ApprovalMode::Sovereign)),
            Toolset::Companion,
            "ses_companion",
            None,
        )
        .expect("open a companion host");
        let added = host.execute(&call(
            "memory",
            serde_json::json!({
                "op": "add", "session": "ses_companion", "receipt_id": "rcpt_c",
                "kind": "fact", "scope": "global", "body": "the companion recalls"
            }),
        ));
        assert!(added.ok, "{:?}", added.error);
        let memory_id = host
            .events()
            .iter()
            .rev()
            .find_map(|event| match &event.kind {
                crate::types::EventKind::Memory(m) => m.memory_id.clone(),
                _ => None,
            })
            .expect("the add MUST record the memory id");
        let recalled = host.execute(&call(
            "memory",
            serde_json::json!({"op": "search", "session": "ses_other", "query": "recalls"}),
        ));
        assert!(recalled.ok, "{:?}", recalled.error);
        let recall = host
            .events()
            .iter()
            .rev()
            .find_map(|event| match &event.kind {
                crate::types::EventKind::MemoryUse(payload) => Some(payload.as_ref()),
                _ => None,
            })
            .expect("the companion recall MUST emit memory_use");
        assert_eq!(
            recall.memory_ids,
            vec![memory_id],
            "the companion recall MUST name the memories it used"
        );
        let price = recall.price.as_ref().expect("a priced companion recall");
        assert!(price.micro_usd() > 0, "a write premium is positive");

        match previous {
            Some(value) => std::env::set_var(crate::model_switch::RATES_DIR_ENV, value),
            None => std::env::remove_var(crate::model_switch::RATES_DIR_ENV),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
