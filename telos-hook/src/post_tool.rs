//! The post-tool phase: every tool result is redacted before the model context
//! or the transcript writer sees it.
//!
//! The pre-tool gate ([`crate::harness::gate`], `harness check --runtime pi`)
//! decides whether a call may run. This is the other half of the same seam: once
//! it has run, its result - bash stdout/stderr, a file read, codemode's answer,
//! an MCP tool's output - is text that no policy has looked at yet, and a CLI
//! that printed a token puts it in the transcript and in the model's context.
//! So the result passes through [`conduit_redact::redact_output_auto`], the one
//! function every output seam calls, before anything downstream reads it.
//!
//! # The payload
//!
//! JSON on stdin. Every string field of the envelope is redacted, recursively -
//! `result`, `content`, `stderr`, `error`, `metadata`, `structuredContent`, a
//! truncation tail, and any field added later:
//!
//! ```json
//! {"tool_name":"bash","is_error":false,"result":[{"type":"text","text":"$ env\nTOKEN=..."}]}
//! ```
//!
//! `result` may be a string, an array of content blocks, or an object (an MCP
//! output). Every string leaf is redacted on its own, so JSON structure and
//! field names survive. The answer is the same envelope redacted, with a
//! `redactions` count added:
//!
//! ```json
//! {"tool_name":"bash","is_error":false,"result":[{"type":"text","text":"$ env\nTOKEN=[REDACTED]"}],"redactions":1}
//! ```
//!
//! The harness wiring replaces the tool result with `result` before it appends
//! it to the session transcript and before the model's next request is built;
//! the peregrine-governance Pi extension does that in its `tool_result` handler,
//! and the codex and claude hooks call the same command from their post-tool
//! event. Nothing in the hook names a harness.
//!
//! # Failing closed
//!
//! There is no pass-through case. Unparseable input is still text, so it takes
//! the flat redaction pass and comes back as a string result; a read error
//! returns a placeholder, never the bytes. The command exits 0 when it produced
//! a redacted result and 2 when it could not read its input at all.

use std::io::Read;
use std::process::ExitCode;

use conduit_redact::{redact_output_auto, Redacted};
use serde_json::{json, Value};

/// The marker a redacted span is replaced with, re-exported so a caller that
/// greps for it does not spell the literal twice.
pub const MARKER: &str = conduit_redact::PLACEHOLDER;

/// What one envelope redaction measured: the envelope to write back, and how
/// many spans were replaced.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub envelope: Value,
    pub redactions: u32,
}

/// Redact one post-tool envelope, given as the raw JSON text the harness sent.
///
/// Never fails: text that is not JSON is a tool result too, and is redacted as
/// one string.
pub fn redact_payload(input: &str) -> Outcome {
    redact_payload_with(input, &redact_output_auto)
}

/// [`redact_payload`] with the redactor as a parameter, so a test can run the
/// same fixture through the identity function (the mutation that disables the
/// seam) and show that its assertions go red. There is deliberately no
/// environment switch that reaches this: a seam that can be turned off in
/// production is not a seam.
pub fn redact_payload_with(input: &str, redactor: &dyn Fn(&str) -> Redacted) -> Outcome {
    match serde_json::from_str::<Value>(input) {
        Ok(mut envelope) => {
            let mut redactions = 0;
            redact_in_place(&mut envelope, redactor, &mut redactions);
            // The count is written after the walk, so it is never itself walked
            // (and a harness-supplied field of that name cannot survive stale).
            if let Value::Object(map) = &mut envelope {
                map.insert("redactions".to_string(), json!(redactions));
            }
            Outcome {
                envelope,
                redactions,
            }
        }
        // Not JSON: prose, a log, a fragment. Redact it flat.
        Err(_) => {
            let out = redactor(input);
            let redactions = out.counts.total();
            Outcome {
                envelope: json!({"result": out.text, "redactions": redactions}),
                redactions,
            }
        }
    }
}

/// Redact every string leaf of a value, in place, counting the replacements.
///
/// Field names are left alone (they are the envelope's structure, not its
/// content); a string is redacted on its own, so an escaped leaf stays valid
/// JSON and an object keeps its keys. Numbers, booleans and null carry no text
/// and pass.
fn redact_in_place(value: &mut Value, redactor: &dyn Fn(&str) -> Redacted, redactions: &mut u32) {
    match value {
        Value::String(text) => {
            let out = redactor(text);
            *redactions += out.counts.total();
            *text = out.text;
        }
        Value::Array(items) => {
            for item in items {
                redact_in_place(item, redactor, redactions);
            }
        }
        Value::Object(map) => {
            for child in map.values_mut() {
                redact_in_place(child, redactor, redactions);
            }
        }
        _ => {}
    }
}

/// `telos-hook post-tool`: the command the harness's post-tool event runs.
pub fn run() -> ExitCode {
    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        // The bytes could not be read, so they cannot be redacted; the result is
        // destroyed rather than passed through, and the reason is the message.
        println!(
            "{}",
            json!({"result": "[REDACTED] the tool result could not be read for redaction", "redactions": 1})
        );
        return ExitCode::from(2);
    }
    let outcome = redact_payload(&input);
    println!("{}", outcome.envelope);
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Assembled at runtime: no complete token literal lives in the source.
    fn github_token() -> String {
        format!("ghp_{}", "z63FfkCzJr4i0B3JrTAwR4y9ojfljoQoaF1L")
    }

    #[test]
    fn a_token_in_a_text_block_is_redacted() {
        let token = github_token();
        let payload = json!({
            "tool_name": "bash",
            "result": [{"type": "text", "text": format!("export TOKEN={token}\n")}],
        })
        .to_string();
        let out = redact_payload(&payload);
        let text = out.envelope.to_string();
        assert!(!text.contains(&token), "the token survived: {text}");
        assert!(text.contains(MARKER), "no marker: {text}");
        assert!(out.redactions >= 1);
    }

    #[test]
    fn a_url_with_userinfo_keeps_its_host_and_loses_its_userinfo() {
        let payload = json!({
            "tool_name": "bash",
            "result": "$ git clone https://deploy:S3cr3tP4ss@git.example.com/org/repo.git\n",
        })
        .to_string();
        let out = redact_payload(&payload);
        let text = out.envelope["result"].as_str().unwrap();
        assert!(!text.contains("S3cr3tP4ss"), "{text}");
        assert!(!text.contains("deploy:"), "{text}");
        assert!(text.contains("git.example.com/org/repo.git"), "{text}");
        assert!(text.contains(MARKER), "{text}");
    }

    #[test]
    fn the_mutation_control_is_red_when_the_seam_is_the_identity() {
        // The mutation: the same envelope through a redactor that does nothing.
        // Both assertions of the two tests above go red, which is what proves
        // they measure the seam and not the fixture.
        let token = github_token();
        let payload = json!({"tool_name": "bash", "result": format!("TOKEN={token}")}).to_string();
        let out = redact_payload_with(&payload, &|text| Redacted {
            text: text.to_string(),
            counts: Default::default(),
        });
        let text = out.envelope.to_string();
        assert!(text.contains(&token));
        assert!(!text.contains(MARKER));
        assert_eq!(out.redactions, 0);
    }

    #[test]
    fn an_mcp_output_object_is_walked_and_its_structure_survives() {
        let token = github_token();
        let payload = json!({
            "tool_name": "mcp__example__fetch",
            "result": {"content": [{"type": "text", "text": format!("fetched with {token}")}], "isError": false},
        })
        .to_string();
        let out = redact_payload(&payload);
        assert!(out.envelope["result"]["content"].is_array());
        assert_eq!(out.envelope["result"]["isError"], json!(false));
        assert!(!out.envelope.to_string().contains(&token));
    }

    #[test]
    fn unparseable_input_is_redacted_as_text_never_passed_through() {
        let token = github_token();
        let out = redact_payload(&format!("half a line with {token}"));
        assert!(!out.envelope.to_string().contains(&token));
        assert!(out.envelope["result"].as_str().unwrap().contains(MARKER));
    }
}

#[cfg(test)]
mod totality_tests {
    use super::*;

    /// Every field of an envelope is content, not only `result`: a tool result
    /// carries an error string beside its output, an MCP server its
    /// `structuredContent`, a truncating harness its tail. Each shape here has
    /// a synthetic token in one of those fields.
    #[test]
    fn every_envelope_field_is_redacted_not_only_the_result() {
        let token = |n: usize| format!("ghp_z63FfkCzJr4i0B3JrTAwR4y9ojfljoQoa{n:02}");
        let cases: Vec<(&str, Value, String)> = vec![
            (
                "error beside result",
                json!({"tool_name":"bash","result":"exit 0"}),
                "error".into(),
            ),
            (
                "stderr beside result",
                json!({"tool_name":"bash","result":"ok"}),
                "stderr".into(),
            ),
            (
                "content beside result",
                json!({"tool_name":"bash","result":"ok"}),
                "content".into(),
            ),
            (
                "metadata",
                json!({"tool_name":"bash","result":"ok","metadata":{}}),
                "metadata".into(),
            ),
            (
                "structuredContent",
                json!({"tool_name":"mcp","result":{"content":[]}}),
                "structuredContent".into(),
            ),
            (
                "truncation tail",
                json!({"tool_name":"bash","result":"ok"}),
                "truncated".into(),
            ),
        ];
        for (i, (name, mut envelope, field)) in cases.into_iter().enumerate() {
            let secret = token(i);
            match field.as_str() {
                "metadata" => envelope["metadata"] = json!({"env": format!("TOKEN={secret}")}),
                "structuredContent" => envelope["structuredContent"] = json!({"token": secret}),
                _ => envelope[field.as_str()] = json!(format!("TOKEN={secret}")),
            }
            let out = redact_payload(&envelope.to_string());
            let text = out.envelope.to_string();
            assert!(!text.contains(&secret), "{name} leaked the token: {text}");
            assert!(text.contains(MARKER), "{name} produced no marker: {text}");
            assert!(out.redactions >= 1, "{name} was not measured");
        }
    }

    #[test]
    fn a_null_result_does_not_hide_a_content_sibling() {
        let secret = format!("ghp_{}", "z63FfkCzJr4i0B3JrTAwR4y9ojfljoQoaF1L");
        let payload = json!({"tool_name":"bash","result":null,"content":format!("TOKEN={secret}")});
        let out = redact_payload(&payload.to_string());
        assert!(!out.envelope.to_string().contains(&secret));
        assert_eq!(out.envelope["result"], Value::Null);
    }

    #[test]
    fn a_nested_array_leaf_is_walked() {
        let secret = format!("ghp_{}", "z63FfkCzJr4i0B3JrTAwR4y9ojfljoQoaF1L");
        let payload = json!({"result":{"items":[{"b":format!("TOKEN={secret}")}]}});
        let out = redact_payload(&payload.to_string());
        assert!(!out.envelope.to_string().contains(&secret));
        assert!(out.envelope["result"]["items"].is_array());
    }
}
