//! Read-only LSP diagnostics.
//!
//! The client is deliberately one-directional and allow-listed: it may issue
//! `textDocument/diagnostic` requests and parse `publishDiagnostics`-shaped
//! responses, and it MUST refuse every other method — code actions and writes
//! are out of scope (`docs/ARCHITECTURE.md` §9 defers full LSP; the W02 brief
//! says "diagnostics only"). A down or unconfigured server degrades to an empty
//! diagnostic set with a notice, never a failed turn.

use std::path::Path;

use agent_loop::action::ActionResult;
use serde_json::Value;

use super::path_jail;

/// The only method the read-only client may issue.
pub const DIAGNOSTIC_METHOD: &str = "textDocument/diagnostic";

/// One parsed diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: u64,
    pub character: u64,
    pub severity: String,
    pub message: String,
    pub source: Option<String>,
}

/// The transport under the client. Real LSP framing is later work; the v0
/// contract is a request/response pair so the read-only rule is testable.
pub trait LspTransport: Send {
    fn request(&mut self, method: &str, params: &Value) -> Result<Value, String>;
}

/// The default transport: no server configured. Used so a session without an
/// LSP server still answers diagnostics gracefully.
pub struct DownTransport;

impl LspTransport for DownTransport {
    fn request(&mut self, _method: &str, _params: &Value) -> Result<Value, String> {
        Err("no LSP server configured".into())
    }
}

/// A read-only LSP client. The allow-list is the whole safety property for W02.
pub struct LspClient<T: LspTransport> {
    transport: T,
}

impl<T: LspTransport> LspClient<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    /// Issue one request. Any method outside the read-only allow-list is
    /// refused here, before the transport ever sees it.
    pub fn request(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        request_read_only(&mut self.transport, method, params)
    }

    /// Fetch diagnostics for a document.
    pub fn diagnostics(&mut self, path: &Path) -> Result<Vec<Diagnostic>, String> {
        let response = self.request(DIAGNOSTIC_METHOD, &diagnostic_params(path))?;
        parse_diagnostics(&response)
    }
}

/// The read-only allow-list, enforced before the transport sees a method.
pub(crate) fn request_read_only(
    transport: &mut dyn LspTransport,
    method: &str,
    params: &Value,
) -> Result<Value, String> {
    if method != DIAGNOSTIC_METHOD {
        return Err(format!(
            "lsp: refusing {method:?}: this client is read-only (diagnostics only)"
        ));
    }
    transport.request(method, params)
}

fn diagnostic_params(path: &Path) -> Value {
    serde_json::json!({
        "textDocument": {"uri": format!("file://{}", path.display())}
    })
}

/// Parse an LSP diagnostic payload. Accepts both the `publishDiagnostics` shape
/// (`{"diagnostics": [...]}`) and the pull shape (`{"items": [...]}`).
pub(crate) fn parse_diagnostics(value: &Value) -> Result<Vec<Diagnostic>, String> {
    let items = value
        .get("diagnostics")
        .or_else(|| value.get("items"))
        .and_then(Value::as_array)
        .ok_or_else(|| "lsp: response has no diagnostics array".to_string())?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let start = item
            .pointer("/range/start")
            .ok_or_else(|| "lsp: diagnostic missing range.start".to_string())?;
        let line = start.get("line").and_then(Value::as_u64).unwrap_or(0);
        let character = start.get("character").and_then(Value::as_u64).unwrap_or(0);
        let message = item
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let severity = severity_name(item.get("severity"));
        let source = item
            .get("source")
            .and_then(Value::as_str)
            .map(str::to_string);
        out.push(Diagnostic {
            line,
            character,
            severity,
            message,
            source,
        });
    }
    Ok(out)
}

fn severity_name(value: Option<&Value>) -> String {
    match value {
        Some(Value::Number(n)) => match n.as_u64() {
            Some(1) => "error",
            Some(2) => "warning",
            Some(3) => "info",
            Some(4) => "hint",
            _ => "unknown",
        }
        .to_string(),
        Some(Value::String(s)) => s.clone(),
        _ => "unknown".to_string(),
    }
}

/// Validated `lsp_diagnostics` arguments.
#[derive(Debug)]
pub struct LspRequest {
    pub path: String,
}

impl LspRequest {
    pub fn parse(args: &Value) -> Result<Self, String> {
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                "invalid arguments for lsp_diagnostics: missing string field \"path\"".to_string()
            })?
            .to_string();
        Ok(Self { path })
    }
}

/// Run the tool: resolve the path, ask the client, and degrade gracefully when
/// no server answers.
pub(crate) fn run(
    req: &LspRequest,
    work_dir: &Path,
    transport: &mut dyn LspTransport,
) -> ActionResult {
    let path = match path_jail::resolve_within(work_dir, &req.path) {
        Ok(path) => path,
        Err(reason) => return failed(reason),
    };
    let params = diagnostic_params(&path);
    // Transport failure (no server / broken pipe) degrades to a notice; a
    // response we cannot parse is a typed error, never a success (TRUST #6).
    let response = match request_read_only(transport, DIAGNOSTIC_METHOD, &params) {
        Ok(response) => response,
        Err(reason) => return ok(format!("no diagnostics ({reason})")),
    };
    match parse_diagnostics(&response) {
        Ok(diagnostics) => ok(format_diagnostics(&req.path, &diagnostics)),
        Err(reason) => failed(format!("lsp: malformed diagnostics response: {reason}")),
    }
}

fn format_diagnostics(path: &str, diagnostics: &[Diagnostic]) -> String {
    if diagnostics.is_empty() {
        return format!("{path}: no diagnostics");
    }
    let mut out = String::new();
    for d in diagnostics {
        out.push_str(&format!(
            "{}:{}:{}: {}: {}",
            path,
            d.line + 1,
            d.character + 1,
            d.severity,
            d.message
        ));
        if let Some(source) = &d.source {
            out.push_str(&format!(" ({source})"));
        }
        out.push('\n');
    }
    out.pop();
    out
}

fn ok(data: String) -> ActionResult {
    ActionResult {
        ok: true,
        data,
        error: None,
    }
}

fn failed(error: String) -> ActionResult {
    ActionResult {
        ok: false,
        data: String::new(),
        error: Some(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo(Value);

    impl LspTransport for Echo {
        fn request(&mut self, _method: &str, _params: &Value) -> Result<Value, String> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn parses_the_publish_diagnostics_shape() {
        let value = serde_json::json!({
            "diagnostics": [
                {"range": {"start": {"line": 3, "character": 7},
                           "end": {"line": 3, "character": 9}},
                 "severity": 1, "message": "unused variable", "source": "rustc"}
            ]
        });
        let diags = parse_diagnostics(&value).expect("parse");
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].line, 3);
        assert_eq!(diags[0].severity, "error");
        assert!(
            format_diagnostics("a.rs", &diags).contains("a.rs:4:8: error: unused variable (rustc)")
        );
    }

    #[test]
    fn code_actions_are_refused_by_the_read_only_client() {
        let mut client = LspClient::new(Echo(serde_json::json!({"ok": true})));
        let err = client
            .request("textDocument/codeAction", &serde_json::json!({}))
            .expect_err("code actions MUST be refused");
        assert!(err.contains("read-only"), "{err}");
    }

    #[test]
    fn malformed_response_is_a_typed_error() {
        let err = parse_diagnostics(&serde_json::json!({"nope": true})).expect_err("must fail");
        assert!(err.contains("diagnostics array"), "{err}");
    }
}
