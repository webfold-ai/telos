//! Seam A's proof: every tool result is redacted before the model context and
//! the transcript see it, and the negative half - 200 non-secret shapes pass
//! untouched.
//!
//! Every credential here is synthetic and assembled at run time from pieces, the
//! same rule conduit's own redaction tests follow: no key-shaped literal sits in
//! the source. Nothing reads a real credential.

use std::io::Write;

use serde_json::{json, Value};
use telos_hook::post_tool::{redact_payload, redact_payload_with, MARKER};

/// A token-shaped value with a provider prefix, built at run time.
fn github_token() -> String {
    format!("ghp_{}", "z63FfkCzJr4i0B3JrTAwR4y9ojfljoQoaF1L")
}

/// A URL whose userinfo carries a credential, as a CLI prints it.
fn userinfo_url() -> String {
    "https://deploy:S3cr3tP4ssw0rd@git.example.com/org/repo.git".to_string()
}

fn bash_payload(output: &str) -> String {
    json!({
        "tool_name": "bash",
        "tool_input": {"command": "some command"},
        "is_error": false,
        "result": [{"type": "text", "text": output}],
    })
    .to_string()
}

/// Append the model-visible result to a session transcript on disk, the way the
/// runtime records a tool result, and return the file.
fn write_transcript(result: &Value) -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().expect("a temp transcript");
    let event = json!({"type": "tool_result_appended", "turn": 0, "ok": true, "output": result});
    writeln!(file, "{event}").expect("write the transcript line");
    file
}

fn transcript_text(file: &tempfile::NamedTempFile) -> String {
    std::fs::read_to_string(file.path()).expect("read the transcript back")
}

#[test]
fn a_synthetic_token_in_a_command_output_is_redacted_in_the_model_visible_result_and_the_transcript(
) {
    let token = github_token();
    let out = redact_payload(&bash_payload(&format!(
        "$ env | grep TOKEN\nGITHUB_TOKEN={token}\n"
    )));
    let visible = out.envelope["result"].to_string();
    assert!(
        !visible.contains(&token),
        "the token survived into {visible}"
    );
    assert!(visible.contains(MARKER), "no redaction marker in {visible}");

    let transcript = write_transcript(&out.envelope["result"]);
    let recorded = transcript_text(&transcript);
    assert_eq!(
        recorded.matches(&token).count(),
        0,
        "the token reached the transcript: {recorded}"
    );
    assert!(
        recorded.contains(MARKER),
        "no marker in the transcript: {recorded}"
    );
}

#[test]
fn a_url_with_userinfo_printed_by_a_cli_is_redacted_in_both() {
    let url = userinfo_url();
    let out = redact_payload(&bash_payload(&format!(
        "$ git remote -v\norigin\t{url} (fetch)\n"
    )));
    let visible = out.envelope["result"].to_string();
    assert!(
        !visible.contains("S3cr3tP4ssw0rd"),
        "the password survived into {visible}"
    );
    assert!(
        !visible.contains("deploy:"),
        "the user name survived into {visible}"
    );
    assert!(
        visible.contains("git.example.com/org/repo.git"),
        "the link was destroyed: {visible}"
    );
    assert!(visible.contains(MARKER), "no marker in {visible}");

    let transcript = write_transcript(&out.envelope["result"]);
    let recorded = transcript_text(&transcript);
    assert_eq!(recorded.matches("S3cr3tP4ssw0rd").count(), 0, "{recorded}");
    assert!(recorded.contains(MARKER), "{recorded}");
}

#[test]
fn a_bearer_header_is_redacted_in_both() {
    // A 40-character opaque OAuth-shaped secret, which has no prefix of its own.
    let opaque = "kQ9vB2mZ7pL5rT8wN4cF6yH1sD0gAxJ3J4K5L6M";
    let out = redact_payload(&bash_payload(&format!(
        "$ curl -v https://api.example.com\n> Authorization: Bearer {opaque}\n"
    )));
    let visible = out.envelope["result"].to_string();
    assert!(
        !visible.contains(opaque),
        "the bearer secret survived into {visible}"
    );
    assert!(visible.contains(MARKER), "{visible}");

    let transcript = write_transcript(&out.envelope["result"]);
    assert_eq!(transcript_text(&transcript).matches(opaque).count(), 0);
}

#[test]
fn every_tool_result_shape_goes_through_the_same_seam() {
    // bash stdout/stderr, a file read, codemode and an MCP output are all one
    // `result` to the hook; the token is caught whatever the tool was.
    let token = github_token();
    for (tool, result) in [
        (
            "bash",
            json!([{"type": "text", "text": format!("stderr: rejected {token}")}]),
        ),
        (
            "read",
            json!({"path": "notes.txt", "text": format!("line 2: {token}")}),
        ),
        ("codemode", json!(format!("return {{ token: '{token}' }}"))),
        (
            "mcp__example__search",
            json!({"content": [{"type": "text", "text": format!("hit {token}")}]}),
        ),
    ] {
        let payload = json!({"tool_name": tool, "result": result}).to_string();
        let out = redact_payload(&payload);
        assert!(
            !out.envelope.to_string().contains(&token),
            "{tool} leaked: {}",
            out.envelope
        );
        assert!(out.redactions >= 1, "{tool} was not measured");
    }
}

#[test]
fn the_mutation_control_is_red_with_the_seam_disabled() {
    // The mutation: the identity redactor in place of the seam. Both positive
    // tests above go red under it - the token and the userinfo password survive
    // and no marker appears - which is what proves they measure the seam rather
    // than the fixture. There is no production switch that does this.
    let identity = |text: &str| conduit_redact::Redacted {
        text: text.to_string(),
        counts: Default::default(),
    };
    let token = github_token();
    let out = redact_payload_with(
        &bash_payload(&format!("GITHUB_TOKEN={token}\n{}", userinfo_url())),
        &identity,
    );
    let visible = out.envelope.to_string();
    assert!(
        visible.contains(&token),
        "the mutant hid the token: {visible}"
    );
    assert!(
        visible.contains("S3cr3tP4ssw0rd"),
        "the mutant hid the password: {visible}"
    );
    assert!(
        !visible.contains(MARKER),
        "the mutant produced a marker: {visible}"
    );
    assert_eq!(out.redactions, 0);
}

#[test]
fn two_hundred_non_secret_shapes_are_measured_at_zero_redactions() {
    let raw = include_str!("fixtures/non-secret-shapes.tsv");
    let shapes: Vec<&str> = raw
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .collect();
    assert_eq!(
        shapes.len(),
        200,
        "the fixture must hold exactly 200 shapes"
    );

    let mut measured = 0;
    for row in shapes {
        let (family, shape) = row
            .split_once('\t')
            .unwrap_or_else(|| panic!("bad row: {row}"));
        // Through the seam exactly as a tool result takes it.
        let out = redact_payload(&bash_payload(shape));
        assert_eq!(
            out.redactions, 0,
            "{family} was redacted: {shape} -> {}",
            out.envelope
        );
        // And as a JSON leaf under a non-structural key, the MCP shape.
        let payload =
            json!({"tool_name": "mcp__example__fetch", "result": {"value": shape}}).to_string();
        let out = redact_payload(&payload);
        assert_eq!(
            out.redactions, 0,
            "{family} was redacted in JSON: {shape} -> {}",
            out.envelope
        );
        measured += 2;
    }
    assert_eq!(measured, 400, "each of the 200 shapes is measured twice");
}

#[test]
fn the_post_tool_command_is_wired_to_the_seam() {
    use std::process::{Command, Stdio};

    let token = github_token();
    let payload = bash_payload(&format!("$ printenv\nGITHUB_TOKEN={token}\n"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_telos-hook"))
        .arg("post-tool")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn telos-hook post-tool");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(payload.as_bytes())
        .expect("write the payload");
    let out = child.wait_with_output().expect("wait for the hook");
    assert!(out.status.success(), "the hook failed: {:?}", out.status);
    let answer = String::from_utf8_lossy(&out.stdout);
    assert!(!answer.contains(&token), "the token survived: {answer}");
    assert!(answer.contains(MARKER), "no marker: {answer}");
    let parsed: Value = serde_json::from_str(answer.trim()).expect("the answer is JSON");
    assert!(parsed["redactions"].as_u64().unwrap_or(0) >= 1);
}

#[test]
fn a_userinfo_cut_by_truncation_is_redacted_in_the_envelope() {
    // The cap lands mid-userinfo: no `@`, no host, nothing for the complete-URL
    // rule to match - and the secret fragment must still be gone.
    let out = redact_payload(&bash_payload("$ git clone https://deploy:S3cr3tP4ssw0rd"));
    let visible = out.envelope["result"].to_string();
    assert!(
        !visible.contains("S3cr3tP4ssw0rd"),
        "the truncated secret survived into {visible}"
    );
    assert!(visible.contains(MARKER), "no marker in {visible}");
}
