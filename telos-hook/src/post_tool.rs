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
//! JSON on stdin. `result` (or `content`) carries the tool result and is the
//! only field that is redacted; the rest of the envelope is echoed back:
//!
//! ```json
//! {"tool_name":"bash","is_error":false,"result":[{"type":"text","text":"$ env\nTOKEN=..."}]}
//! ```
//!
//! `result` may be a string, an array of content blocks, or an object (an MCP
//! output). A JSON object or array is walked leaf by leaf so its structure
//! survives; a string is redacted flat. The answer is the same envelope with
//! `result` replaced and `redactions` added:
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
        Ok(mut envelope) if envelope.is_object() => {
            let field = if envelope.get("result").is_some() {
                "result"
            } else if envelope.get("content").is_some() {
                "content"
            } else {
                // No named result field: the whole envelope is the result.
                let out = redact_value(&envelope, redactor);
                envelope = out.0;
                return Outcome {
                    envelope,
                    redactions: out.1,
                };
            };
            let value = envelope.get(field).cloned().unwrap_or(Value::Null);
            let (redacted, redactions) = redact_value(&value, redactor);
            envelope[field] = redacted;
            envelope["redactions"] = json!(redactions);
            Outcome {
                envelope,
                redactions,
            }
        }
        // Not an object: prose, a log, a fragment of JSON. Redact it flat.
        _ => {
            let out = redactor(input);
            let redactions = out.counts.total();
            Outcome {
                envelope: json!({"result": out.text, "redactions": redactions}),
                redactions,
            }
        }
    }
}

/// Redact one `result` value: a string flat, an object or array through the
/// JSON-aware walk (so field names and structure survive), anything else as its
/// serialised text.
fn redact_value(value: &Value, redactor: &dyn Fn(&str) -> Redacted) -> (Value, u32) {
    match value {
        Value::String(text) => {
            let out = redactor(text);
            (Value::String(out.text), out.counts.total())
        }
        Value::Object(_) | Value::Array(_) => {
            let serialized = serde_json::to_string(value).unwrap_or_default();
            let out = redactor(&serialized);
            let redacted =
                serde_json::from_str(&out.text).unwrap_or_else(|_| Value::String(out.text.clone()));
            (redacted, out.counts.total())
        }
        other => (other.clone(), 0),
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
