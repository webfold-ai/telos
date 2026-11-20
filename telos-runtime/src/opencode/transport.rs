//! The transport under the OpenCode dispatch: one `HTTP/1.1` request over a
//! fresh connection, the chunked-transfer decode, the diagnostic preview, the
//! percent-encoding of a task id, and the §8 HTTP Basic credential.
//!
//! Trust boundary: this is a tested transport, not a proved one (`docs/TRUST.md`
//! #7). A connect, read or parse failure is a `String` refusal; it never panics
//! and never hangs past the timeout. `http` reads one response to EOF (the
//! request sends `Connection: close`).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

use super::SERVICE_JSON;

/// The HTTP Basic credential value for a password, user `opencode`. Exposed so
/// a test can build an [`OpenCodeRoute`] without the environment.
pub fn basic_auth(password: &str) -> String {
    base64(format!("opencode:{password}").as_bytes())
}

/// One `HTTP/1.1` request over a fresh connection, read to EOF (`Connection:
/// close`), transfer-decoded when the response is chunked. Non-blocking
/// transports are out of scope: a connect or read failure is a `String`
/// refusal, never a hang past the timeout.
pub(crate) fn http(
    server: &str,
    method: &str,
    path: &str,
    auth: Option<&str>,
    body: Option<(&str, &[u8])>,
    timeout: Duration,
) -> Result<(u16, Vec<u8>), String> {
    let mut stream =
        TcpStream::connect(server).map_err(|error| format!("connect {server}: {error}"))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|error| format!("set read timeout: {error}"))?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|error| format!("set write timeout: {error}"))?;
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {server}\r\nConnection: close\r\nAccept: \
         application/json\r\n"
    );
    if let Some(creds) = auth {
        head.push_str(&format!("Authorization: Basic {creds}\r\n"));
    }
    if let Some((content_type, payload)) = body {
        head.push_str(&format!(
            "Content-Type: {content_type}\r\nContent-Length: {}\r\n",
            payload.len()
        ));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(|error| format!("write head: {error}"))?;
    if let Some((_, payload)) = body {
        stream
            .write_all(payload)
            .map_err(|error| format!("write body: {error}"))?;
    }
    stream.flush().map_err(|error| format!("flush: {error}"))?;

    let mut raw = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(error) => {
                if raw.is_empty() {
                    return Err(format!("read {server}: {error}"));
                }
                break;
            }
        }
    }
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| format!("no header terminator in response: {}", preview(&raw)))?;
    let head_text = String::from_utf8_lossy(&raw[..split]);
    let mut lines = head_text.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|token| token.parse().ok())
        .ok_or_else(|| format!("no status in {status_line:?}"))?;
    let mut chunked = false;
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            if key.trim().eq_ignore_ascii_case("transfer-encoding")
                && value.trim().eq_ignore_ascii_case("chunked")
            {
                chunked = true;
            }
        }
    }
    let body_bytes = &raw[split + 4..];
    let body = if chunked {
        dechunk(body_bytes)
    } else {
        body_bytes.to_vec()
    };
    Ok((status, body))
}

/// O(body bytes): one pass over the chunk-size headers, concatenating payloads.
fn dechunk(body: &[u8]) -> Vec<u8> {
    if body.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0usize;
    while i < body.len() {
        let mut j = i;
        while j < body.len() && body[j] != b'\n' {
            j += 1;
        }
        let header = String::from_utf8_lossy(&body[i..j]).to_string();
        let hex = header.split(';').next().unwrap_or("").trim().to_string();
        let size = usize::from_str_radix(&hex, 16).unwrap_or(0);
        i = j + 1;
        if size == 0 {
            break;
        }
        let end = i.saturating_add(size).min(body.len());
        out.extend_from_slice(&body[i..end]);
        i = end.saturating_add(2);
    }
    out
}

/// O(bytes): the first 200 bytes, UTF-8 lossy, for a diagnostic.
pub(crate) fn preview(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).chars().take(200).collect()
}

/// O(n) over a short ASCII task id: percent-encode everything outside the
/// unreserved set, so a task id with a space or `&` cannot break the query.
pub(crate) fn url_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The §8 credential: `$INTENT_OPENCODE_PASSWORD`, else
/// `$HOME/.config/opencode/service.json` (`{"password": …}`), as HTTP Basic,
/// user `opencode`. The password is never echoed.
pub(crate) fn credential() -> Result<String, String> {
    if let Ok(password) = std::env::var("INTENT_OPENCODE_PASSWORD") {
        return Ok(basic_auth(&password));
    }
    let home = std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?;
    let path = Path::new(&home).join(SERVICE_JSON);
    let raw =
        std::fs::read(&path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let value: serde_json::Value = serde_json::from_slice(&raw)
        .map_err(|error| format!("{} is not json: {error}", path.display()))?;
    let password = value
        .get("password")
        .and_then(|password| password.as_str())
        .ok_or_else(|| format!("{} has no `password` string", path.display()))?;
    Ok(basic_auth(password))
}

/// O(n) over one short ASCII string; standard Base64 alphabet.
fn base64(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let bytes = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((bytes[0] as u32) << 16) | ((bytes[1] as u32) << 8) | bytes[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
