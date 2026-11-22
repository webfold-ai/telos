//! `POST /v1/gate` documents, version 1.
//!
//! Request:  `{"version":1,"tool","side_effect","integration","args_summary","caller","investigation_id"?}`
//! Response: `{"decision":"allow"|"deny"|"needs_approval","reason"?,"ticket"?,"receipt"?:{"id","hash"?}}`
//!
//! `args_summary` is already redacted and bounded by the caller; this service never sees raw
//! arguments and must not be sent any. Unknown request fields are rejected so a typo cannot
//! silently drop a field the policy depends on.

use serde::{Deserialize, Serialize};

/// The wire version this crate speaks.
pub const WIRE_VERSION: u32 = 1;
/// Largest `args_summary` accepted, in characters.
pub const MAX_ARGS_SUMMARY_CHARS: usize = 2048;

/// What is asked.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GateRequest {
    pub version: u32,
    pub tool: String,
    pub side_effect: String,
    pub integration: String,
    pub args_summary: String,
    pub caller: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub investigation_id: Option<String>,
}

/// The receipt that backs a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptRef {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateResponse {
    pub decision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<ReceiptRef>,
}

/// Side effects accepted, least to most dangerous.
pub const SIDE_EFFECTS: [&str; 4] = ["read_only", "write_local", "write_external", "destructive"];

/// An identifier: 1..=128 of `[A-Za-z0-9._:-]`.
pub fn valid_identity(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
}

/// A tool name: `[a-z][a-z0-9_]{0,63}`.
pub fn valid_tool(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(x) if x.is_ascii_lowercase())
        && s.len() <= 64
        && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '_')
}

impl GateRequest {
    /// Why this request is malformed, if it is. The message names fields, never values.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != WIRE_VERSION {
            return Err("unsupported version");
        }
        if !valid_tool(&self.tool) {
            return Err("invalid tool");
        }
        if !SIDE_EFFECTS.contains(&self.side_effect.as_str()) {
            return Err("invalid side_effect");
        }
        if !valid_identity(&self.integration) {
            return Err("invalid integration");
        }
        if !valid_identity(&self.caller) {
            return Err("invalid caller");
        }
        if let Some(id) = &self.investigation_id {
            if !valid_identity(id) {
                return Err("invalid investigation_id");
            }
        }
        if self.args_summary.chars().count() > MAX_ARGS_SUMMARY_CHARS {
            return Err("args_summary too long");
        }
        Ok(())
    }
}

/// The `Capability::side_effects` tags for a side effect, in the vocabulary telos'
/// own capabilities use (and conduit's annotation gate sends): `tool_call` always;
/// `write` for any mutation; `external_state` for external writes and destructive
/// calls; `irreversible` for destructive. `write_local` stays local.
pub fn side_effect_tags(side_effect: &str) -> Vec<&'static str> {
    match side_effect {
        "write_local" => vec!["tool_call", "write"],
        "write_external" => vec!["tool_call", "write", "external_state"],
        "destructive" => vec!["tool_call", "write", "external_state", "irreversible"],
        _ => vec!["tool_call"],
    }
}

/// Fixtures shared by this crate's tests, and copied verbatim into sre-core's gate tests
/// (`sre/src/gate.rs`): keep the two in step.
#[cfg(test)]
pub(crate) mod tests_support {
    pub const FIXTURE_REQUEST: &str = r#"{"version":1,"tool":"argocd_sync","side_effect":"destructive","integration":"argocd","args_summary":"{\"name\":\"api\"}","caller":"sre-mcp","investigation_id":"inv_5f0c"}"#;
    pub const FIXTURE_ALLOW: &str =
        r#"{"decision":"allow","receipt":{"id":"rcpt-1","hash":"0xabc123"}}"#;
    pub const FIXTURE_DENY: &str = r#"{"decision":"deny","reason":"change freeze"}"#;
    pub const FIXTURE_APPROVAL: &str = r#"{"decision":"needs_approval","ticket":"appr_9a1b"}"#;
}

#[cfg(test)]
mod tests {
    use super::tests_support::*;
    use super::*;

    #[test]
    fn the_fixtures_parse_and_round_trip() {
        let r: GateRequest = serde_json::from_str(FIXTURE_REQUEST).unwrap();
        assert!(r.validate().is_ok());
        assert_eq!(r.investigation_id.as_deref(), Some("inv_5f0c"));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&serde_json::to_string(&r).unwrap()).unwrap(),
            serde_json::from_str::<serde_json::Value>(FIXTURE_REQUEST).unwrap()
        );
        let a: GateResponse = serde_json::from_str(FIXTURE_ALLOW).unwrap();
        assert_eq!(a.receipt.unwrap().hash.as_deref(), Some("0xabc123"));
        let d: GateResponse = serde_json::from_str(FIXTURE_DENY).unwrap();
        assert_eq!(d.reason.as_deref(), Some("change freeze"));
        let n: GateResponse = serde_json::from_str(FIXTURE_APPROVAL).unwrap();
        assert_eq!(n.ticket.as_deref(), Some("appr_9a1b"));
    }

    fn base() -> GateRequest {
        serde_json::from_str(FIXTURE_REQUEST).unwrap()
    }

    #[test]
    fn validation_names_fields_never_values() {
        let mut r = base();
        r.version = 2;
        assert_eq!(r.validate(), Err("unsupported version"));
        let mut r = base();
        r.tool = "Bad Tool".into();
        assert_eq!(r.validate(), Err("invalid tool"));
        let mut r = base();
        r.side_effect = "maybe".into();
        assert_eq!(r.validate(), Err("invalid side_effect"));
        let mut r = base();
        r.integration = "a b".into();
        assert_eq!(r.validate(), Err("invalid integration"));
        let mut r = base();
        r.caller = String::new();
        assert_eq!(r.validate(), Err("invalid caller"));
        let mut r = base();
        r.investigation_id = Some("x/y".into());
        assert_eq!(r.validate(), Err("invalid investigation_id"));
        let mut r = base();
        r.args_summary = "a".repeat(MAX_ARGS_SUMMARY_CHARS + 1);
        assert_eq!(r.validate(), Err("args_summary too long"));
        let mut r = base();
        r.args_summary = "é".repeat(MAX_ARGS_SUMMARY_CHARS);
        assert!(r.validate().is_ok(), "the limit counts characters");
    }

    #[test]
    fn unknown_request_fields_are_rejected() {
        let with_extra = FIXTURE_REQUEST.replace("\"caller\"", "\"tenant\":\"x\",\"caller\"");
        assert!(serde_json::from_str::<GateRequest>(&with_extra).is_err());
        assert!(serde_json::from_str::<GateRequest>(r#"{"version":1}"#).is_err());
    }

    #[test]
    fn side_effect_tags_match_the_conduit_annotation_vocabulary() {
        assert_eq!(side_effect_tags("read_only"), vec!["tool_call"]);
        assert_eq!(side_effect_tags("write_local"), vec!["tool_call", "write"]);
        assert_eq!(
            side_effect_tags("write_external"),
            vec!["tool_call", "write", "external_state"]
        );
        assert_eq!(
            side_effect_tags("destructive"),
            vec!["tool_call", "write", "external_state", "irreversible"]
        );
        assert_eq!(side_effect_tags("unknown"), vec!["tool_call"]);
    }
}
