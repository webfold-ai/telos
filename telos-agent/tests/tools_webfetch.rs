//! INTENT-P2-T4a — `webfetch` (C8), through the one dispatch seam.
//!
//! The same seam the file-tool cases in `tools_core.rs` cross, over a loopback
//! socket instead of a fixture file: no network egress, and the read-side bound
//! is exercised against a server that lies about its body. The seam helpers are
//! in `tests/common/mod.rs`.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};

use common::{dispatch, host, reason, workdir};

mod common;

/// One canned HTTP/1.1 response on a loopback port, so the fetch transport is
/// exercised with no network egress. `TcpListener::bind("127.0.0.1:0")` is the
/// in-tree fixture pattern (`providers/openai_compat.rs:363`).
///
/// `declared` overrides the advertised `Content-Length`: that is how a server
/// which lies about its body is tested against the read-side bound.
fn serve_response(status_line: &'static str, body: Vec<u8>, declared: Option<usize>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut head = [0u8; 2048];
        let _ = stream.read(&mut head);
        let head = format!(
            "HTTP/1.1 {status_line}\r\nContent-Type: text/plain; charset=utf-8\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n",
            declared.unwrap_or(body.len())
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body);
        let _ = stream.flush();
    });
    addr
}

#[test]
fn webfetch_returns_the_body_and_names_the_source() {
    let dir = workdir("webfetch-ok");
    let addr = serve_response("200 OK", b"# title\n\nbody text\n".to_vec(), None);
    let mut host = host(&dir.0);
    let result = dispatch(
        &mut host,
        "webfetch",
        serde_json::json!({"url": format!("http://{addr}/page"), "format": "text"}),
    );
    assert!(result.ok, "{}", reason(&result));
    // The header line names the URL and the content type, so the model can tell
    // which fetch produced a body.
    let head = &result.output[..result.output.len().min(200)];
    assert!(
        head.contains(&format!("[webfetch] http://{addr}/page")),
        "{head}"
    );
    assert!(head.contains("text/plain"), "{head}");
    assert!(result.output.contains("body text"), "{}", result.output);
}

/// CONTROL — a non-2xx response is a typed error naming its status, never an
/// empty success. Dropping the `Error::Status` arm turns this red: the call then
/// comes back `ok: true` with an empty body, indistinguishable from a blank page.
#[test]
fn webfetch_non_2xx_is_a_typed_error_naming_the_status_never_an_empty_success() {
    let dir = workdir("webfetch-status");
    let mut host = host(&dir.0);
    for (status_line, code) in [
        ("404 Not Found", "404"),
        ("403 Forbidden", "403"),
        ("500 Internal Server Error", "500"),
        ("503 Service Unavailable", "503"),
    ] {
        let addr = serve_response(status_line, b"server said no".to_vec(), None);
        let result = dispatch(
            &mut host,
            "webfetch",
            serde_json::json!({"url": format!("http://{addr}/x")}),
        );
        assert!(
            !result.ok,
            "{code} MUST NOT be an empty success: {result:?}"
        );
        let error = reason(&result);
        assert!(
            error.contains(code),
            "{code}: the status must be typed: {error}"
        );
        assert!(
            !result.output.contains("server said no"),
            "{code}: the refusal body is a diagnostic, not a page: {}",
            result.output
        );
    }
}

#[test]
fn webfetch_refuses_a_bad_argument_before_any_socket_opens() {
    let dir = workdir("webfetch-args");
    let mut host = host(&dir.0);
    // Each is refused at the validate stage, so no port is dialled.
    for (label, args, expected) in [
        ("url", serde_json::json!({}), "missing string field \"url\""),
        (
            "scheme",
            serde_json::json!({"url": "file:///etc/passwd"}),
            "must start with http://",
        ),
        (
            "format",
            serde_json::json!({"url": "http://h/", "format": "pdf"}),
            "unknown format",
        ),
        (
            "timeout",
            serde_json::json!({"url": "http://h/", "timeout": 0}),
            "must be a positive",
        ),
    ] {
        let result = dispatch(&mut host, "webfetch", args);
        assert!(!result.ok, "{label} MUST be refused: {result:?}");
        let error = reason(&result);
        assert!(error.contains(expected), "{label}: {error}");
    }
}

/// The cap is enforced twice, because a server may declare one length and send
/// another: against the advertised `content-length`, then against the bytes
/// actually read.
#[test]
fn webfetch_refuses_a_body_over_the_cap_whether_or_not_it_is_declared() {
    let cap = telos_agent::tools::webfetch::MAX_RESPONSE_BYTES;
    let dir = workdir("webfetch-cap");
    let mut host = host(&dir.0);
    for (label, body, declared) in [
        ("declared over the cap", b"small".to_vec(), Some(cap + 1)),
        ("undeclared, body over the cap", vec![b'z'; cap + 1], None),
    ] {
        let addr = serve_response("200 OK", body, declared);
        let result = dispatch(
            &mut host,
            "webfetch",
            serde_json::json!({"url": format!("http://{addr}/x")}),
        );
        assert!(!result.ok, "{label} MUST be refused: {result:?}");
        let error = reason(&result);
        assert!(error.contains("response too large"), "{label}: {error}");
    }
}
