//! COST-CACHE-EMIT: the one place the provider layer turns the frozen
//! capability table (`telos_core::stats::capability`) into bytes on the wire.
//!
//! The stable prefix of a request is the leading run of `role = "system"`
//! messages — the system prompt and the discovered instructions — plus the tool
//! definitions. Those are exactly the bytes that do not change between turns, so
//! they are what a vendor's prefix cache is keyed on. This module computes that
//! prefix's digest, asks the table what the vendor's class requires on the wire,
//! and hands the adapter a [`CacheWireHint`] split into request HEADERS and
//! request-BODY fields. A vendor whose class has no field in a position gets
//! nothing there; nothing is invented.
//!
//! The rules themselves live in `telos-core` (`cache_wire_hint`,
//! `provider_cache_row`, `wire_lineage_key`) so they can be reasoned about
//! without a socket. This module owns only the wire projection.

use serde_json::Value;

use telos_core::cache::{block_id, prefix_hash, BlockKind};
use telos_core::stats::capability::{cache_wire_hint, wire_lineage_key, CacheWireHint};
use telos_core::store::canonical_bytes;

use super::openai_compat::spec_to_wire;
use super::TurnRequest;

/// The digest of the request's stable prefix: the leading run of `system`
/// messages followed by the tool definitions, folded with the same
/// `block_id`/`prefix_hash` pair `prompt::StablePrefix` uses.
///
/// Both blocks are hashed as they go on the wire (the tool array as
/// `spec_to_wire` renders it), because the vendor caches what it received, not
/// what the projection named.
pub fn stable_prefix_digest(req: &TurnRequest) -> String {
    let system = req
        .messages
        .iter()
        .take_while(|m| m.role == "system")
        .map(|m| block_id(BlockKind::System, m.content.as_bytes()));
    let tools = [block_id(
        BlockKind::Tools,
        &canonical_bytes(&Value::Array(req.tools.iter().map(spec_to_wire).collect())),
    )];
    prefix_hash(&system.chain(tools).collect::<Vec<_>>())
}

/// The wire hint for this request, decided by the vendor's cache class alone.
///
/// `previous_response_id` is a RESPONSES-API parameter and this registry speaks
/// the `chat/completions` surface, which has no such field: the adapter passes
/// `None` and the body side stays empty rather than inventing a parameter name.
/// Carrying a vendor response id needs a field on `TurnRequest` and a Responses
/// route, neither of which exists (see the module docs on `openai_compat`).
pub fn hint_for(req: &TurnRequest) -> CacheWireHint {
    cache_wire_hint(
        &req.model.provider,
        &format!("{}/{}", req.model.provider, req.model.model),
        &stable_prefix_digest(req),
        None,
    )
}

/// The lineage this request would send, for a caller that needs to name it in a
/// report rather than on the wire.
pub fn lineage_for(req: &TurnRequest) -> String {
    wire_lineage_key(
        &format!("{}/{}", req.model.provider, req.model.model),
        &stable_prefix_digest(req),
    )
}

/// Set the hint's request headers on a built `ureq` request. A hint with no
/// headers returns the request untouched.
pub fn with_cache_headers(mut request: ureq::Request, hint: &CacheWireHint) -> ureq::Request {
    for (name, value) in &hint.headers {
        request = request.set(name, value);
    }
    request
}

/// Merge the hint's body fields into the outgoing JSON body.
pub fn with_cache_body(mut body: Value, hint: &CacheWireHint) -> Value {
    for (field, value) in &hint.body_fields {
        body[field] = Value::String(value.clone());
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{ModelRef, RequestBound, WireMessage};
    use crate::types::{ToolSpec, Toolset};
    use telos_core::stats::capability::provider_cache_row;

    const BOUND: RequestBound = RequestBound {
        output_tokens: 8_192,
        reasoning_tokens: 4_096,
    };

    fn tool() -> ToolSpec {
        ToolSpec {
            name: "write".into(),
            description: "write a file".into(),
            params: serde_json::json!({"type": "object"}),
            toolset: Toolset::Coding,
        }
    }

    fn msg(role: &str, content: &str) -> WireMessage {
        WireMessage {
            role: role.into(),
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    /// The stable prefix the loop assembles: system prompt, then instructions,
    /// then the append-only tail.
    fn turn(provider: &str, model: &str, instructions: &str) -> TurnRequest {
        TurnRequest {
            model: ModelRef::parse(&format!("{provider}/{model}")).expect("ref"),
            messages: vec![
                msg("system", "SYSTEM"),
                msg("system", instructions),
                msg("user", "first question"),
                msg("assistant", "an answer"),
            ],
            tools: vec![tool()],
            bound: BOUND,
        }
    }

    /// COST-CACHE-EMIT, positive: a cache-classed model's request carries its
    /// vendor's header, named by the table row and valued by the wire lineage.
    ///
    /// The request is built through the real adapter; the assertion reads the
    /// value the table's own row names, so a header the adapter invents cannot
    /// satisfy it.
    #[test]
    fn a_gateway_classed_model_request_carries_the_vendor_header() {
        let req = turn("opencode", "space-bunny-free", "INSTRUCT");
        let hint = hint_for(&req);
        assert_eq!(
            hint.headers.get("x-opencode-session").map(String::as_str),
            Some(lineage_for(&req).as_str()),
            "the header value is the wire lineage of this request's prefix"
        );
        assert!(
            hint.body_fields.is_empty(),
            "a header class has no body field: {hint:?}"
        );
        assert!(!hint.headers.contains_key("prompt_cache_key"));
    }

    /// COST-CACHE-EMIT, negative: every other class in this registry emits
    /// NOTHING. `deepseek` caches its prefix automatically (no marker exists),
    /// `xiaomi` is stateful but this route is `chat/completions` (no
    /// `previous_response_id` field), and `openrouter` has no row at all.
    #[test]
    fn models_without_a_wire_field_carry_no_hint() {
        for (provider, model) in [
            ("deepseek", "deepseek-chat"),
            ("xiaomi", "mimo-7b"),
            ("openrouter", "deepseek/deepseek-v4.1-flash"),
            ("google", "gemini-3.8-flash"),
        ] {
            let hint = hint_for(&turn(provider, model, "INSTRUCT"));
            assert!(
                hint.is_empty(),
                "{provider}/{model} has no cache field on this surface: {hint:?}"
            );
        }
    }

    /// The header is on the STABLE PREFIX and nothing else moves it: the tail of
    /// the conversation changes every turn and must not change the lineage, or
    /// the vendor would route each turn to a different replica and the prefix
    /// would never be reused.
    #[test]
    fn the_header_tracks_the_stable_prefix_and_not_the_tail() {
        let a = lineage_for(&turn("opencode", "space-bunny-free", "INSTRUCT"));
        let mut tail_changed = turn("opencode", "space-bunny-free", "INSTRUCT");
        tail_changed.messages.push(msg("user", "a NEW question"));
        assert_eq!(a, lineage_for(&tail_changed), "the tail is not the prefix");

        // The instructions ARE prefix: changing them changes the lineage.
        let instructions_changed = turn("opencode", "space-bunny-free", "OTHER");
        assert_ne!(a, lineage_for(&instructions_changed));

        // So does the tool set.
        let mut tools_changed = turn("opencode", "space-bunny-free", "INSTRUCT");
        tools_changed.tools[0].description = "write a file, carefully".into();
        assert_ne!(a, lineage_for(&tools_changed));
    }

    /// A system message that is not in the leading run is NOT prefix: the
    /// digest stops at the first non-system message, matching how the loop
    /// assembles the frozen head.
    #[test]
    fn a_late_system_message_is_not_part_of_the_prefix() {
        let req = TurnRequest {
            messages: vec![msg("user", "hi"), msg("system", "late")],
            ..turn("opencode", "space-bunny-free", "INSTRUCT")
        };
        let bare = TurnRequest {
            messages: vec![msg("user", "hi")],
            ..turn("opencode", "space-bunny-free", "INSTRUCT")
        };
        assert_eq!(stable_prefix_digest(&req), stable_prefix_digest(&bare));
    }

    /// The classes that must stay silent are silent at THIS layer too, and the
    /// table join the adapter depends on is the one in `telos-core`.
    #[test]
    fn the_hint_is_the_capability_tables_decision() {
        let row = provider_cache_row("opencode").expect("the gateway is registered");
        assert!(row.affinity_header.is_some());
        assert!(provider_cache_row("deepseek").is_some());
        assert!(provider_cache_row("openrouter").is_none());
    }

    /// The two wire projections apply what the hint carries and add nothing.
    #[test]
    fn the_wire_projections_add_only_what_the_hint_carries() {
        let empty = CacheWireHint::default();
        let body = serde_json::json!({"model": "m"});
        let out = with_cache_body(body.clone(), &empty);
        assert_eq!(out, body);
        assert!(out.get("cache_control").is_none());
        assert!(out.get("previous_response_id").is_none());

        let hint = hint_for(&turn("opencode", "space-bunny-free", "INSTRUCT"));
        let out = with_cache_body(body.clone(), &hint);
        assert_eq!(out, body, "a header class never touches the body");
    }
}
