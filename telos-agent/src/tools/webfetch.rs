//! `webfetch` — one bounded HTTP GET, with the status carried on failure.
//!
//! The argument shape, the scheme check, the per-format `Accept` negotiation,
//! the 30 s default with a 120 s ceiling, and the 5 MB response cap are ported
//! from OpenCode `tool/webfetch.ts` (read at
//! `opencode/packages/opencode/src/tool/webfetch.ts:13-22,35-37,50,96-104`).
//! Four behaviours there are **not** ported, and are named rather than faked:
//! the `cf-mitigated` 403 retry, the HTML-to-markdown/text conversion (this
//! tree vendors no HTML parser, so `format` negotiates the representation and
//! the tool returns the bytes the server sent), the image-attachment path, and
//! the browser `User-Agent` that source sends — this tool identifies itself.
//!
//! The load-bearing property is the last one in the first paragraph of the
//! control: **a non-2xx response is a typed error carrying its status.** It is
//! never an empty success, because a model that reads `data: ""` cannot tell
//! "the server refused" from "the page was blank". [`status_error`] is the one
//! place that mapping lives.
//!
//! Complexity, per the definition: `run` is O(B) in the bytes returned, bounded
//! by [`MAX_RESPONSE_BYTES`] in both space and time, so it is O(1) in the size
//! of the page and the read stops one byte past the cap
//! (`Read::take`). Cost is one HTTP round trip, up to `content-length` bytes of
//! socket reads. It touches no file in the work dir, so the path jail has
//! nothing to resolve.

use std::io::Read;
use std::time::Duration;

use agent_loop::action::ActionResult;
use serde_json::Value;

/// The response cap. Checked against the declared `content-length` and again on
/// the bytes actually read, so a missing or lying header cannot grow the buffer
/// without bound (`webfetch.ts:9,96-104`).
pub const MAX_RESPONSE_BYTES: usize = 5 * 1024 * 1024;

/// Default and ceiling on the caller's timeout, in seconds
/// (`webfetch.ts:10-11,50`). A larger request is clamped down, not refused; a
/// non-positive or non-numeric one is a typed refusal.
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;
pub const MAX_TIMEOUT_SECS: u64 = 120;

/// This agent identifies itself. OpenCode sends a browser identity
/// (`webfetch.ts:71`); a server that filters on that header then sees the real
/// client.
const USER_AGENT: &str = concat!("intent/", env!("CARGO_PKG_VERSION"));

/// The representation the caller asked for. Each carries one `Accept`
/// negotiation (`webfetch.ts:54-68`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchFormat {
    Markdown,
    Text,
    Html,
}

impl FetchFormat {
    fn parse(s: &str) -> Result<Self, String> {
        match s {
            "markdown" => Ok(Self::Markdown),
            "text" => Ok(Self::Text),
            "html" => Ok(Self::Html),
            other => Err(format!(
                "invalid arguments for webfetch: unknown format {other:?}: expected \
                 markdown|text|html"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Markdown => "markdown",
            Self::Text => "text",
            Self::Html => "html",
        }
    }

    fn accept(self) -> &'static str {
        match self {
            Self::Markdown => {
                "text/markdown;q=1.0, text/x-markdown;q=0.9, text/plain;q=0.8, \
                              text/html;q=0.7, */*;q=0.1"
            }
            Self::Text => "text/plain;q=1.0, text/markdown;q=0.9, text/html;q=0.8, */*;q=0.1",
            Self::Html => {
                "text/html;q=1.0, application/xhtml+xml;q=0.9, text/plain;q=0.8, \
                           text/markdown;q=0.7, */*;q=0.1"
            }
        }
    }
}

/// A validated `webfetch` call. The URL has already passed the scheme check, so
/// the transport never has to re-derive one.
#[derive(Clone, Debug)]
pub struct FetchRequest {
    pub url: String,
    pub format: FetchFormat,
    pub timeout: Duration,
}

impl FetchRequest {
    pub fn parse(args: &Value) -> Result<Self, String> {
        let url = args
            .get("url")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                "invalid arguments for webfetch: missing string field \"url\"".to_string()
            })?;
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err(format!(
                "invalid arguments for webfetch: the URL must start with http:// or https://, \
                 got {url:?}"
            ));
        }
        let format = match args.get("format") {
            None | Some(Value::Null) => FetchFormat::Markdown,
            Some(Value::String(s)) => FetchFormat::parse(s)?,
            Some(_) => {
                return Err("invalid arguments for webfetch: \"format\" must be a string".into())
            }
        };
        let timeout_ms = match args.get("timeout") {
            None | Some(Value::Null) => DEFAULT_TIMEOUT_SECS * 1000,
            Some(Value::Number(n)) => {
                let secs = n.as_f64().unwrap_or(f64::NAN);
                if !secs.is_finite() || secs <= 0.0 {
                    return Err(format!(
                        "invalid arguments for webfetch: timeout must be a positive number of \
                         seconds, got {n}"
                    ));
                }
                // Clamped at the ceiling, floored at one millisecond so a
                // sub-second request is still bounded.
                ((secs * 1000.0).round() as u64).clamp(1, MAX_TIMEOUT_SECS.saturating_mul(1000))
            }
            Some(_) => {
                return Err("invalid arguments for webfetch: timeout must be a number".into())
            }
        };
        Ok(Self {
            url: url.to_string(),
            format,
            timeout: Duration::from_millis(timeout_ms),
        })
    }
}

/// Fetch `url` once. Every failure is a typed error string carrying why, and a
/// non-2xx carries its status.
pub fn run(req: &FetchRequest) -> ActionResult {
    match fetch(req) {
        Ok(data) => ActionResult {
            ok: true,
            data,
            error: None,
        },
        Err(reason) => ActionResult {
            ok: false,
            data: String::new(),
            error: Some(reason),
        },
    }
}

fn fetch(req: &FetchRequest) -> Result<String, String> {
    let response = ureq::get(&req.url)
        // Absolute over connect and body reads, so a server that dribbles one
        // byte per interval is still cut at the bound.
        .timeout(req.timeout)
        .set("User-Agent", USER_AGENT)
        .set("Accept", req.format.accept())
        .set("Accept-Language", "en-US,en;q=0.9")
        .call()
        .map_err(status_error)?;
    if let Some(len) = response
        .header("content-length")
        .and_then(|declared| declared.trim().parse::<u64>().ok())
    {
        if len > MAX_RESPONSE_BYTES as u64 {
            return Err(too_large());
        }
    }
    // A header value cannot carry CR/LF, and this line is the only place the
    // server's own framing reaches the model.
    let content_type: String = response
        .header("content-type")
        .unwrap_or("no content-type")
        .chars()
        .take(120)
        .collect();
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_RESPONSE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("webfetch: body read failed: {e}"))?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(too_large());
    }
    Ok(format!(
        "[webfetch] {} ({content_type}, {} bytes)\n{}",
        req.url,
        bytes.len(),
        String::from_utf8_lossy(&bytes)
    ))
}

fn too_large() -> String {
    format!("webfetch: response too large (exceeds the {MAX_RESPONSE_BYTES}-byte cap)")
}

/// The typed error for a call that did not return a body.
///
/// `Error::Status` is the arm the row's control is about: a non-2xx becomes a
/// failure naming its code, with the server's own text kept as a truncated
/// diagnostic. `ureq::Error` is exhaustive, so this match has no fallback arm
/// to reach by accident.
fn status_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, resp) => {
            let snippet: String = resp
                .into_string()
                .unwrap_or_default()
                .chars()
                .take(200)
                .collect();
            if snippet.trim().is_empty() {
                format!("webfetch: HTTP {code} (no body)")
            } else {
                format!("webfetch: HTTP {code}: {snippet}")
            }
        }
        ureq::Error::Transport(t) => format!("webfetch: transport failure: {t}"),
    }
}

/// The tool spec offered to the model (additive registration).
pub(crate) fn spec(toolset: crate::types::Toolset) -> crate::types::ToolSpec {
    crate::types::ToolSpec {
        name: "webfetch".into(),
        description: "Fetch one URL over http/https and return the body. The status is part of \
                      the result: a non-2xx response is an error naming its code, never an empty \
                      page. `format` negotiates the representation (markdown, text or html) and \
                      the body is returned as the server sent it — there is no HTML-to-markdown \
                      conversion here. Nothing is written to the work dir."
            .into(),
        params: serde_json::json!({
            "type": "object",
            "properties": {
                "url": {
                    "type": "string",
                    "description": "The URL to fetch; must start with http:// or https://"
                },
                "format": {
                    "type": "string",
                    "enum": ["markdown", "text", "html"],
                    "description": "Representation to ask for (default markdown)"
                },
                "timeout": {
                    "type": "number",
                    "minimum": 0,
                    "description": "Seconds to wait, at most 120 (default 30). Above the ceiling \
                                    the call is clamped, not refused"
                }
            },
            "required": ["url"],
        }),
        toolset,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: Value) -> Value {
        v
    }

    #[test]
    fn parse_requires_an_http_url() {
        for bad in [
            serde_json::json!({}),
            serde_json::json!({"url": ""}),
            serde_json::json!({"url": "ftp://example.com/x"}),
            serde_json::json!({"url": "file:///etc/passwd"}),
            serde_json::json!({"url": "example.com"}),
        ] {
            assert!(
                FetchRequest::parse(&args(bad.clone())).is_err(),
                "{bad} MUST be refused"
            );
        }
    }

    #[test]
    fn format_defaults_to_markdown_and_rejects_an_unknown_one() {
        let d = FetchRequest::parse(&args(serde_json::json!({"url": "http://x/"}))).expect("parse");
        assert_eq!(d.format, FetchFormat::Markdown);
        assert_eq!(d.timeout, Duration::from_secs(DEFAULT_TIMEOUT_SECS));
        let t = FetchRequest::parse(&args(serde_json::json!({
            "url": "http://x/", "format": "text"
        })))
        .expect("parse");
        assert_eq!(t.format, FetchFormat::Text);
        assert!(t.format.accept().starts_with("text/plain"));
        assert!(FetchRequest::parse(&args(serde_json::json!({
            "url": "http://x/", "format": "pdf"
        })))
        .is_err());
    }

    #[test]
    fn timeout_clamps_at_the_ceiling_and_refuses_a_non_positive_one() {
        let long = FetchRequest::parse(&args(serde_json::json!({
            "url": "http://x/", "timeout": 600
        })))
        .expect("parse");
        assert_eq!(long.timeout, Duration::from_secs(MAX_TIMEOUT_SECS));
        let short = FetchRequest::parse(&args(serde_json::json!({
            "url": "http://x/", "timeout": 0.25
        })))
        .expect("parse");
        assert_eq!(short.timeout, Duration::from_millis(250));
        for bad in [
            serde_json::json!({"url": "http://x/", "timeout": 0}),
            serde_json::json!({"url": "http://x/", "timeout": -1}),
            serde_json::json!({"url": "http://x/", "timeout": "30"}),
        ] {
            assert!(
                FetchRequest::parse(&args(bad.clone())).is_err(),
                "{bad} MUST be refused, not clamped"
            );
        }
    }

    #[test]
    fn spec_is_offered_with_a_required_url() {
        let spec = spec(crate::types::Toolset::Coding);
        assert_eq!(spec.name, "webfetch");
        assert_eq!(spec.params["type"], "object");
        let required = spec.params["required"].as_array().expect("required array");
        assert!(required.iter().any(|v| v == "url"), "{}", spec.params);
        assert!(spec.params["properties"]["format"]["enum"]
            .as_array()
            .expect("enum")
            .contains(&serde_json::json!("html")));
    }
}
