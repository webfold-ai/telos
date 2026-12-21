//! Native ATIF v2.0 emission and trace export over Telos event logs.
//!
//! Emits both streaming ATIF v2.0 event logs (`.atif-e.jsonl`,
//! `document_type: "events"`) and consolidated ATIF v2.0 trajectory documents
//! (`.atif.jsonl`, `document_type: "trajectories"`) conforming to
//! `ATIF-v2.0` (`harbor-framework/atif`).
//!
//! Key guarantees:
//! - Hyphenated reverse-DNS extension namespaces (`ai.webfold.telos` and
//!   `org.opentelemetry.trace`) — never underscores in DNS labels.
//! - OpenTelemetry trace correlation (`trace_id`, `span_id`, `parent_span_id`)
//!   is written to the *inner* `extensions` of `trajectory`, `step`, and
//!   `action` records so correlation survives consolidation.
//! - Optional redaction runs over string payloads *before* canonical overlays
//!   are derived, recording redacted paths in both native `modified_fields` and
//!   `ai.webfold.telos.modified_fields`.
//! - Inclusive token accounting is enforced on `StepMetrics` and `FinalMetrics`
//!   so `input_tokens >= cache_read_tokens + cache_write_tokens` and
//!   `output_tokens >= reasoning_tokens`; raw provider values are stashed in
//!   `metrics.extensions["ai.webfold.telos"]` when adjusted.

#[path = "atif_v2_consolidate.rs"]
mod consolidate;
#[path = "atif_v2_stream.rs"]
mod stream;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};
use telos_core::stats::prefix::Provenance;

use crate::eventlog::ChainHead;
use crate::types::{
    AgentError, ApprovalDenied, ApprovalMode, CensorReason, CompactionEvent, CompactionStrategy,
    CompactionTrigger, Event, RequestEvent, ResponseEvent, SessionOutcome, SessionStarted, Toolset,
    TurnFinish, TurnInput, EVENT_SCHEMA_VERSION,
};

pub use consolidate::events_to_atif_consolidated;
pub use stream::{events_to_atif_events, AtifEventWriter};

/// ATIF v2.0 schema version identifier written on line 1 `meta`.
pub const ATIF_SCHEMA_VERSION: &str = "ATIF-v2.0";

/// Reverse-DNS namespace carrying Telos governance, integrity, and provenance metadata.
pub const TELOS_EXTENSION_NAMESPACE: &str = "ai.webfold.telos";

/// Reverse-DNS namespace carrying OpenTelemetry trace correlation identifiers.
pub const OTEL_EXTENSION_NAMESPACE: &str = "org.opentelemetry.trace";

/// Default agent name when callers do not supply [`AtifExportOptions::agent_name`].
const DEFAULT_AGENT_NAME: &str = "telos";

/// Default session/trajectory identifier when an event log lacks `SessionStarted`.
const DEFAULT_SESSION_ID: &str = "telos-session";

/// Result of running a caller-supplied redactor on one string field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedactionResult {
    /// Transformed string value (unchanged when nothing was redacted).
    pub value: String,
    /// Number of redactions performed on this value (`0` means unchanged).
    pub count: u32,
    /// ATIF `RedactionInfo.strategy` (e.g. `"masked"`, `"omitted"`, `"hashed"`).
    pub strategy: Option<String>,
    /// ATIF `RedactionInfo.reason` (e.g. `"secret"`, `"pii"`, `"policy"`, `"other"`).
    pub reason: Option<String>,
    /// Optional detector/rule code (e.g. `"bearer_token"`).
    pub code: Option<String>,
}

impl RedactionResult {
    /// Return an unmodified value (`count == 0`).
    pub fn unchanged(value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            count: 0,
            strategy: None,
            reason: None,
            code: None,
        }
    }

    /// Return a masked value with default strategy `"masked"` and reason `"secret"`.
    pub fn masked(value: impl Into<String>, count: u32, code: Option<&str>) -> Self {
        Self {
            value: value.into(),
            count,
            strategy: Some("masked".to_string()),
            reason: Some("secret".to_string()),
            code: code.map(str::to_string),
        }
    }
}

/// Optional redactor callback: `(field_path, raw_value) -> RedactionResult`.
pub type RedactorFn = Arc<dyn Fn(&str, &str) -> RedactionResult + Send + Sync>;

/// Options controlling ATIF v2.0 emission.
#[derive(Clone, Default)]
pub struct AtifExportOptions {
    pub agent_name: Option<String>,
    pub agent_version: Option<String>,
    /// 32 lowercase hex characters (non-zero) for OpenTelemetry `trace_id`.
    pub trace_id: Option<String>,
    /// 16 lowercase hex characters (non-zero) for OpenTelemetry `span_id`.
    pub span_id: Option<String>,
    /// 16 lowercase hex characters (non-zero) for OpenTelemetry `parent_span_id`.
    pub parent_span_id: Option<String>,
    /// Optional redactor invoked on string payloads prior to overlay extraction.
    pub redactor: Option<RedactorFn>,
    /// Optional digest-chain checkpoint from the event log `.chain` sidecar.
    pub chain_head: Option<ChainHead>,
    /// Optional explicit RFC 3339 UTC timestamp for `meta.create_time`.
    pub create_time: Option<String>,
}

impl std::fmt::Debug for AtifExportOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AtifExportOptions")
            .field("agent_name", &self.agent_name)
            .field("agent_version", &self.agent_version)
            .field("trace_id", &self.trace_id)
            .field("span_id", &self.span_id)
            .field("parent_span_id", &self.parent_span_id)
            .field("redactor", &self.redactor.as_ref().map(|_| "<fn>"))
            .field("chain_head", &self.chain_head)
            .field("create_time", &self.create_time)
            .finish()
    }
}

impl AtifExportOptions {
    /// Attach a redactor closure.
    pub fn with_redactor<F>(mut self, f: F) -> Self
    where
        F: Fn(&str, &str) -> RedactionResult + Send + Sync + 'static,
    {
        self.redactor = Some(Arc::new(f));
        self
    }

    /// Validate supplied trace/span identifiers and agent metadata.
    pub fn validate(&self) -> Result<(), AgentError> {
        if let Some(trace_id) = &self.trace_id {
            validate_trace_id(trace_id)?;
        }
        if let Some(span_id) = &self.span_id {
            validate_span_id(span_id)?;
        }
        if let Some(parent_span_id) = &self.parent_span_id {
            validate_span_id(parent_span_id)?;
        }
        if let Some(name) = &self.agent_name {
            if name.trim().is_empty() {
                return Err(AgentError::Usage("agent_name must not be empty".into()));
            }
        }
        if let Some(version) = &self.agent_version {
            if version.trim().is_empty() {
                return Err(AgentError::Usage("agent_version must not be empty".into()));
            }
        }
        Ok(())
    }

    pub(crate) fn effective_agent_name(&self) -> &str {
        self.agent_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(DEFAULT_AGENT_NAME)
    }

    pub(crate) fn effective_agent_version(&self) -> &str {
        self.agent_version
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(env!("CARGO_PKG_VERSION"))
    }
}

fn is_lower_nonzero_hex(id: &str, expected_len: usize) -> bool {
    id.len() == expected_len
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && !id.bytes().all(|b| b == b'0')
}

/// Validate a 32-character lowercase hexadecimal OpenTelemetry `trace_id` (non-zero).
pub fn validate_trace_id(id: &str) -> Result<(), AgentError> {
    if !is_lower_nonzero_hex(id, 32) {
        return Err(AgentError::Usage(format!(
            "invalid trace_id {id:?}: expected 32 non-zero lowercase hex characters"
        )));
    }
    Ok(())
}

/// Validate a 16-character lowercase hexadecimal OpenTelemetry `span_id` (non-zero).
pub fn validate_span_id(id: &str) -> Result<(), AgentError> {
    if !is_lower_nonzero_hex(id, 16) {
        return Err(AgentError::Usage(format!(
            "invalid span_id {id:?}: expected 16 non-zero lowercase hex characters"
        )));
    }
    Ok(())
}

/// Format Unix epoch milliseconds as an RFC 3339 UTC timestamp string.
pub fn format_rfc3339_utc_ms(unix_ms: i64) -> String {
    let secs = unix_ms.div_euclid(1_000);
    let millis = unix_ms.rem_euclid(1_000);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let hour = sod.div_euclid(3_600);
    let minute = sod.div_euclid(60).rem_euclid(60);
    let second = sod.rem_euclid(60);
    let (year, month, day) = civil_from_days(days);
    if millis == 0 {
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
    } else {
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
    }
}

fn now_rfc3339_utc() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(0))
        .unwrap_or(0);
    format_rfc3339_utc_ms(ms)
}

/// Days since 1970-01-01 to proleptic Gregorian `(year, month, day)`.
/// Howard Hinnant's integer algorithm (no floating point).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn is_lower_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn parse_model_ref(raw: &str) -> Value {
    let mut obj = Map::new();
    if let Some((provider, model)) = raw.split_once('/') {
        if !model.is_empty() {
            obj.insert("name".into(), Value::String(model.to_string()));
            if !provider.is_empty() {
                obj.insert("provider".into(), Value::String(provider.to_string()));
            }
            return Value::Object(obj);
        }
    }
    obj.insert("name".into(), Value::String(raw.to_string()));
    Value::Object(obj)
}

pub(crate) fn otel_extension(opts: &AtifExportOptions) -> Option<Value> {
    let mut obj = Map::new();
    if let Some(id) = &opts.trace_id {
        obj.insert("trace_id".into(), Value::String(id.clone()));
    }
    if let Some(id) = &opts.span_id {
        obj.insert("span_id".into(), Value::String(id.clone()));
    }
    if let Some(id) = &opts.parent_span_id {
        obj.insert("parent_span_id".into(), Value::String(id.clone()));
    }
    (!obj.is_empty()).then_some(Value::Object(obj))
}

fn field_modification_value(res: &RedactionResult) -> Value {
    let mut info = Map::new();
    let strategy = res
        .strategy
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("masked");
    let reason = res
        .reason
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("secret");
    info.insert("strategy".into(), Value::String(strategy.to_string()));
    info.insert("reason".into(), Value::String(reason.to_string()));
    if let Some(code) = res.code.as_deref().filter(|s| !s.is_empty()) {
        info.insert("code".into(), Value::String(code.to_string()));
    }
    info.insert("count".into(), json!(res.count.max(1)));
    json!({ "redactions": [Value::Object(info)] })
}

fn record_modified(all_modified: &mut BTreeMap<String, Value>, path: &str, fm: &Value) {
    if let Some(existing) = all_modified.get_mut(path) {
        if let (Some(dst), Some(src)) = (
            existing.get_mut("redactions").and_then(Value::as_array_mut),
            fm.get("redactions").and_then(Value::as_array),
        ) {
            if let (Some(d0), Some(s0)) = (dst.first_mut(), src.first()) {
                let same_meta = d0.get("strategy") == s0.get("strategy")
                    && d0.get("reason") == s0.get("reason")
                    && d0.get("code") == s0.get("code");
                if same_meta {
                    let prev = d0.get("count").and_then(Value::as_u64).unwrap_or(1);
                    let add = s0.get("count").and_then(Value::as_u64).unwrap_or(1);
                    if let Some(obj) = d0.as_object_mut() {
                        obj.insert("count".into(), json!(prev.saturating_add(add)));
                    }
                    return;
                }
            }
            dst.extend(src.iter().cloned());
            return;
        }
    }
    all_modified.insert(path.to_string(), fm.clone());
}

pub(crate) fn redact_str(
    opts: &AtifExportOptions,
    field_path: &str,
    raw: &str,
    all_modified: &mut BTreeMap<String, Value>,
) -> (String, Option<Value>) {
    let Some(redactor) = &opts.redactor else {
        return (raw.to_string(), None);
    };
    let res = redactor(field_path, raw);
    if res.count > 0 || res.value != raw {
        let fm = field_modification_value(&res);
        record_modified(all_modified, field_path, &fm);
        (res.value, Some(fm))
    } else {
        (res.value, None)
    }
}

pub(crate) fn redact_json_value(
    opts: &AtifExportOptions,
    prefix: &str,
    value: &Value,
    mods: &mut Map<String, Value>,
    all_modified: &mut BTreeMap<String, Value>,
) -> Value {
    if opts.redactor.is_none() {
        return value.clone();
    }
    match value {
        Value::String(s) => {
            let (out, fm) = redact_str(opts, prefix, s, all_modified);
            if let Some(fm) = fm {
                mods.insert(prefix.to_string(), fm);
            }
            Value::String(out)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    redact_json_value(opts, &format!("{prefix}[{i}]"), item, mods, all_modified)
                })
                .collect(),
        ),
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                let path = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                out.insert(
                    k.clone(),
                    redact_json_value(opts, &path, v, mods, all_modified),
                );
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

pub(crate) fn normalize_arguments_object(args: &Value) -> Option<Value> {
    match args {
        Value::Null => None,
        Value::Object(_) => Some(args.clone()),
        other => Some(json!({ "value": other })),
    }
}

fn count_lines(text: &str) -> u64 {
    if text.is_empty() {
        return 0;
    }
    let count = text.bytes().filter(|&b| b == b'\n').count() as u64;
    count + u64::from(!text.ends_with('\n'))
}

fn non_empty_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn build_file_read_overlay(path: &str, args: &Value) -> Value {
    let mut inner = Map::new();
    inner.insert("scope".into(), Value::String("workspace".into()));
    inner.insert("path".into(), Value::String(path.to_string()));
    if let Some(offset) = args.get("offset").and_then(Value::as_u64) {
        let start = offset.saturating_add(1);
        inner.insert("line_start".into(), json!(start));
        if let Some(limit) = args.get("limit").and_then(Value::as_u64).filter(|&l| l > 0) {
            inner.insert("line_end".into(), json!(start.saturating_add(limit - 1)));
        }
    }
    json!({ "type": "file_read", "file_read": Value::Object(inner) })
}

/// Build an ATIF v2.0 strict canonical action overlay from the raw tool name
/// and *already-redacted* tool arguments. Returns `None` for unmapped tools or
/// when required canonical fields are missing.
pub(crate) fn build_canonical_action(raw_name: &str, args: &Value) -> Option<Value> {
    match raw_name {
        "shell" | "bash" => {
            let command = args.get("command").and_then(Value::as_str)?;
            let mut inner = Map::new();
            inner.insert("command".into(), Value::String(command.to_string()));
            if let Some(cwd) = non_empty_str(args, "cwd") {
                inner.insert("cwd".into(), Value::String(cwd.to_string()));
            }
            if let Some(t) = args
                .get("timeout_sec")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite() && *v >= 0.0)
            {
                inner.insert("timeout_sec".into(), json!(t));
            }
            Some(json!({ "type": "shell_command", "shell_command": Value::Object(inner) }))
        }
        "read" => {
            if let Some(list) = args.get("paths").and_then(Value::as_array) {
                let paths: Vec<&str> = list
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .collect();
                match paths.as_slice() {
                    [] => None,
                    [single] => Some(build_file_read_overlay(single, args)),
                    many => {
                        let actions: Vec<Value> = many
                            .iter()
                            .map(|p| build_file_read_overlay(p, args))
                            .collect();
                        Some(json!({ "type": "multi", "multi": { "actions": actions } }))
                    }
                }
            } else {
                let path = non_empty_str(args, "path")?;
                Some(build_file_read_overlay(path, args))
            }
        }
        "write" => {
            let path = non_empty_str(args, "path")?;
            let mut inner = Map::new();
            inner.insert("scope".into(), Value::String("workspace".into()));
            inner.insert("path".into(), Value::String(path.to_string()));
            inner.insert("operation".into(), Value::String("create".into()));
            if let Some(content) = args.get("content").and_then(Value::as_str) {
                inner.insert("lines_added".into(), json!(count_lines(content)));
            }
            Some(json!({ "type": "file_write", "file_write": Value::Object(inner) }))
        }
        "edit" | "patch" => {
            let path = non_empty_str(args, "path")?;
            let mut inner = Map::new();
            inner.insert("scope".into(), Value::String("workspace".into()));
            inner.insert("path".into(), Value::String(path.to_string()));
            inner.insert("operation".into(), Value::String("edit".into()));
            if let Some(anchor) = non_empty_str(args, "anchor").filter(|s| is_lower_sha256_hex(s)) {
                inner.insert(
                    "before_digest".into(),
                    Value::String(format!("urn:sha256:{anchor}")),
                );
            }
            if raw_name == "edit" {
                if let Some(old) = args.get("old_string").and_then(Value::as_str) {
                    inner.insert("lines_deleted".into(), json!(count_lines(old)));
                }
                if let Some(new_s) = args.get("new_string").and_then(Value::as_str) {
                    inner.insert("lines_added".into(), json!(count_lines(new_s)));
                }
            } else if let Some(edits) = args.get("edits").and_then(Value::as_array) {
                let (mut added, mut deleted) = (0u64, 0u64);
                for hunk in edits {
                    if let Some(old) = hunk.get("old_string").and_then(Value::as_str) {
                        deleted = deleted.saturating_add(count_lines(old));
                    }
                    if let Some(new_s) = hunk.get("new_string").and_then(Value::as_str) {
                        added = added.saturating_add(count_lines(new_s));
                    }
                }
                inner.insert("lines_deleted".into(), json!(deleted));
                inner.insert("lines_added".into(), json!(added));
            }
            Some(json!({ "type": "file_write", "file_write": Value::Object(inner) }))
        }
        "grep" => {
            let query = args.get("pattern").and_then(Value::as_str)?;
            let mut inner = Map::new();
            inner.insert("scope".into(), Value::String("workspace".into()));
            inner.insert("query".into(), Value::String(query.to_string()));
            if let Some(root) = non_empty_str(args, "root") {
                inner.insert("directory".into(), Value::String(root.to_string()));
            }
            Some(json!({ "type": "file_search", "file_search": Value::Object(inner) }))
        }
        "glob" => {
            let directory = non_empty_str(args, "root").unwrap_or(".");
            let mut inner = Map::new();
            inner.insert("scope".into(), Value::String("workspace".into()));
            inner.insert("directory".into(), Value::String(directory.to_string()));
            if let Some(pattern) = non_empty_str(args, "pattern") {
                inner.insert("glob_pattern".into(), Value::String(pattern.to_string()));
            }
            inner.insert("recurse".into(), Value::Bool(true));
            Some(json!({ "type": "file_list", "file_list": Value::Object(inner) }))
        }
        "webfetch" => {
            let url = non_empty_str(args, "url")?;
            Some(json!({
                "type": "web_fetch",
                "web_fetch": { "method": "GET", "url": url }
            }))
        }
        "web_search" | "websearch" => {
            let query = args.get("query").and_then(Value::as_str)?;
            Some(json!({
                "type": "search",
                "search": { "query": query, "source": "web" }
            }))
        }
        "spawn" => {
            let mut inner = Map::new();
            if let Some(task) = args.get("task").and_then(Value::as_str) {
                inner.insert("prompt".into(), Value::String(task.to_string()));
            }
            Some(json!({ "type": "subagent", "subagent": Value::Object(inner) }))
        }
        _ => None,
    }
}

pub(crate) fn approval_mode_str(mode: ApprovalMode) -> &'static str {
    match mode {
        ApprovalMode::Guarded => "guarded",
        ApprovalMode::Sovereign => "sovereign",
        ApprovalMode::Plan => "plan",
    }
}

pub(crate) fn toolset_str(toolset: Toolset) -> &'static str {
    match toolset {
        Toolset::Coding => "coding",
        Toolset::Companion => "companion",
    }
}

pub(crate) fn map_finish_reason(raw: &str) -> &'static str {
    match raw {
        "tool_calls" | "tool_use" | "tools" => "tools",
        "stop" | "end_turn" | "completed" => "completed",
        "length" | "max_tokens" => "max_tokens",
        "cancelled" | "canceled" => "cancelled",
        "content_filter" | "refusal" | "refused" => "refused",
        "timeout" | "timed_out" => "timed_out",
        "context_limit" => "context_limit",
        "error" | "errored" => "errored",
        _ => "completed",
    }
}

pub(crate) fn map_compaction(c: &CompactionEvent) -> Value {
    let trigger = match c.trigger {
        CompactionTrigger::Auto => "limit",
        CompactionTrigger::Manual => "manual",
        CompactionTrigger::Checkpoint => "pruning",
    };
    let boundary = match c.strategy {
        CompactionStrategy::DropToolResults => "truncate",
        CompactionStrategy::DigestOldest | CompactionStrategy::SummarizeOldest => "replace",
    };
    let mut telos = Map::new();
    telos.insert("boundary_id".into(), Value::String(c.boundary_id.clone()));
    if let Some(prev) = &c.prev_boundary_id {
        telos.insert("prev_boundary_id".into(), Value::String(prev.clone()));
    }
    telos.insert("trigger".into(), Value::String(c.trigger.as_str().into()));
    telos.insert("strategy".into(), Value::String(c.strategy.as_str().into()));
    telos.insert("saved".into(), json!(c.saved));
    if let Some(cause) = c.cache_break {
        telos.insert("cache_break".into(), json!(cause));
    }
    json!({
        "trigger": trigger,
        "boundary": boundary,
        "tokens_before": c.tokens_before,
        "tokens_after": c.tokens_after,
        "extensions": { TELOS_EXTENSION_NAMESPACE: Value::Object(telos) }
    })
}

pub(crate) fn turn_input_content(
    input: &TurnInput,
    opts: &AtifExportOptions,
    all_modified: &mut BTreeMap<String, Value>,
) -> (&'static str, Vec<Value>, Map<String, Value>) {
    let (source, path, raw_text) = match input {
        TurnInput::User { text } | TurnInput::Steer { text } => {
            ("user", "step.content[0].text", text.clone())
        }
        TurnInput::ChildEvent { child, payload } => {
            let body = serde_json::to_string(payload).unwrap_or_default();
            (
                "system",
                "step.content[0].text",
                format!("[child:{child}] {body}"),
            )
        }
        TurnInput::ModelSwitch { model } => (
            "system",
            "step.content[0].text",
            format!("[model_switch] {model}"),
        ),
        TurnInput::Cancel => ("system", "step.content[0].text", "[cancel]".to_string()),
        TurnInput::Scheduled { job } => (
            "system",
            "step.content[0].text",
            format!("[scheduled] {job}"),
        ),
    };
    let (text, fm) = redact_str(opts, path, &raw_text, all_modified);
    let mut part = Map::new();
    part.insert("type".into(), Value::String("text".into()));
    part.insert("text".into(), Value::String(text));
    let mut step_mods = Map::new();
    if let Some(fm) = fm {
        part.insert("modified_fields".into(), json!({ "text": fm.clone() }));
        step_mods.insert(path.into(), fm);
    }
    (source, vec![Value::Object(part)], step_mods)
}

#[derive(Default)]
pub(crate) struct NormalizedMetrics {
    pub(crate) value: Value,
    pub(crate) input_tokens: Option<u64>,
    pub(crate) output_tokens: Option<u64>,
    pub(crate) cache_read_tokens: Option<u64>,
    pub(crate) cache_write_tokens: Option<u64>,
    pub(crate) reasoning_tokens: Option<u64>,
    pub(crate) cost_usd: Option<f64>,
    pub(crate) cost_source: Option<&'static str>,
    pub(crate) duration_ms: Option<f64>,
}

/// Normalize Telos `RequestEvent`/`ResponseEvent` metrics into ATIF v2.0
/// inclusive token accounting. Any adjusted or unpromotable raw counter is
/// recorded in `metrics.extensions["ai.webfold.telos"]`.
pub(crate) fn normalize_step_metrics(
    req: Option<&RequestEvent>,
    resp: &ResponseEvent,
    retries_seen: u64,
    response_id: Option<&str>,
) -> NormalizedMetrics {
    let mut m = Map::new();
    let mut telos = Map::new();
    let (cache_read, cache_write) = (resp.cache_read_tokens, resp.cache_write_tokens);
    let cache_sum = cache_read
        .unwrap_or(0)
        .saturating_add(cache_write.unwrap_or(0));

    let (mut norm_in, mut norm_cr, mut norm_cw) = (None, None, None);
    if let Some(inp) = resp.in_tokens {
        let adjusted = if (cache_read.is_some() || cache_write.is_some()) && inp < cache_sum {
            telos.insert("raw_in_tokens".into(), json!(inp));
            telos.insert("input_tokens_adjusted".into(), Value::Bool(true));
            inp.saturating_add(cache_sum)
        } else {
            inp
        };
        norm_in = Some(adjusted);
        m.insert("input_tokens".into(), json!(adjusted));
        if let Some(cr) = cache_read {
            norm_cr = Some(cr);
            m.insert("cache_read_tokens".into(), json!(cr));
        }
        if let Some(cw) = cache_write {
            norm_cw = Some(cw);
            m.insert("cache_write_tokens".into(), json!(cw));
        }
    } else {
        if let Some(cr) = cache_read {
            telos.insert("unpromoted_cache_read_tokens".into(), json!(cr));
        }
        if let Some(cw) = cache_write {
            telos.insert("unpromoted_cache_write_tokens".into(), json!(cw));
        }
    }

    let (mut norm_out, mut norm_reas) = (None, None);
    if let Some(out) = resp.out_tokens {
        let adjusted = match resp.reasoning_tokens {
            Some(r) if out < r => {
                telos.insert("raw_out_tokens".into(), json!(out));
                telos.insert("output_tokens_adjusted".into(), Value::Bool(true));
                out.saturating_add(r)
            }
            _ => out,
        };
        norm_out = Some(adjusted);
        m.insert("output_tokens".into(), json!(adjusted));
        if let Some(r) = resp.reasoning_tokens {
            norm_reas = Some(r);
            m.insert("reasoning_tokens".into(), json!(r));
        }
    } else if let Some(r) = resp.reasoning_tokens {
        telos.insert("unpromoted_reasoning_tokens".into(), json!(r));
    }

    let cost_usd = resp.cost.as_ref().and_then(|c| {
        c.usd
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
    });
    let mut cost_source = None;
    if let Some(usd) = cost_usd {
        let src = match resp.source {
            Provenance::ProviderReported => "reported",
            Provenance::Estimated | Provenance::Counterfactual => "estimated",
        };
        cost_source = Some(src);
        m.insert("cost_usd".into(), json!(usd));
        m.insert("cost_source".into(), Value::String(src.into()));
        if let Some(cost) = &resp.cost {
            telos.insert(
                "rate_version".into(),
                Value::String(cost.rate_version.clone()),
            );
            if let Some(aud) = &cost.aud {
                telos.insert("cost_aud".into(), Value::String(aud.clone()));
            }
        }
    }

    let retries = req.and_then(|r| r.retries).unwrap_or(0).max(retries_seen);
    if retries > 0 {
        m.insert("retry_count".into(), json!(retries));
    }
    if let Some(ttft) = resp.ttft_ms.or_else(|| req.and_then(|r| r.ttft_ms)) {
        m.insert("time_to_first_token_ms".into(), json!(ttft as f64));
    }
    let duration_ms = resp
        .stream_ms
        .or_else(|| req.and_then(|r| r.stream_ms))
        .map(|d| d as f64);
    if let Some(dur) = duration_ms {
        m.insert("duration_ms".into(), json!(dur));
    }
    if let Some(rid) = response_id {
        m.insert("response_id".into(), Value::String(rid.to_string()));
    }
    telos.insert(
        "usage_source".into(),
        Value::String(resp.source.as_str().into()),
    );
    m.insert(
        "extensions".into(),
        json!({ TELOS_EXTENSION_NAMESPACE: Value::Object(telos) }),
    );

    NormalizedMetrics {
        value: Value::Object(m),
        input_tokens: norm_in,
        output_tokens: norm_out,
        cache_read_tokens: norm_cr,
        cache_write_tokens: norm_cw,
        reasoning_tokens: norm_reas,
        cost_usd,
        cost_source,
        duration_ms,
    }
}

pub(crate) fn inner_extensions(
    opts: &AtifExportOptions,
    telos_data: Map<String, Value>,
) -> Option<Value> {
    let mut ext = Map::new();
    if !telos_data.is_empty() {
        ext.insert(TELOS_EXTENSION_NAMESPACE.into(), Value::Object(telos_data));
    }
    if let Some(otel) = otel_extension(opts) {
        ext.insert(OTEL_EXTENSION_NAMESPACE.into(), otel);
    }
    (!ext.is_empty()).then_some(Value::Object(ext))
}

pub(crate) fn write_ndjson_line<W: Write>(writer: &mut W, value: &Value) -> Result<(), AgentError> {
    let line = serde_json::to_string(value)
        .map_err(|e| AgentError::Log(format!("serialize ATIF record: {e}")))?;
    writeln!(writer, "{line}").map_err(|e| AgentError::Io(format!("write ATIF record: {e}")))
}

pub(crate) fn meta_record(
    document_type: &str,
    opts: &AtifExportOptions,
    manifest: Option<Value>,
) -> Value {
    let mut meta = Map::new();
    meta.insert(
        "schema_version".into(),
        Value::String(ATIF_SCHEMA_VERSION.into()),
    );
    meta.insert("document_type".into(), Value::String(document_type.into()));
    meta.insert(
        "create_time".into(),
        Value::String(opts.create_time.clone().unwrap_or_else(now_rfc3339_utc)),
    );
    if let Some(manifest) = manifest {
        meta.insert("manifest".into(), manifest);
    }
    if let Some(chain) = &opts.chain_head {
        meta.insert(
            "extensions".into(),
            json!({
                TELOS_EXTENSION_NAMESPACE: {
                    "event_schema_version": EVENT_SCHEMA_VERSION,
                    "chain_head": chain.head,
                    "chain_count": chain.count,
                }
            }),
        );
    }
    json!({ "type": "meta", "meta": Value::Object(meta) })
}

#[derive(Default)]
pub(crate) struct TraceAccumulator {
    pub(crate) session_id: Option<String>,
    pub(crate) title: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) approval: Option<ApprovalMode>,
    pub(crate) toolset: Option<Toolset>,
    pub(crate) seq_min: Option<u64>,
    pub(crate) seq_max: Option<u64>,
    pub(crate) event_count: u64,
    pub(crate) last_wall_ms: Option<i64>,
    pub(crate) first_wall_ms: Option<i64>,
    pub(crate) session_outcome: Option<SessionOutcome>,
    pub(crate) last_turn_finish: Option<TurnFinish>,
    pub(crate) last_censor: Option<CensorReason>,
    pub(crate) last_error: Option<(String, String)>,
    pub(crate) approval_denials: Vec<Value>,
    pub(crate) model_switches: Vec<Value>,
    pub(crate) compactions: Vec<Value>,
    pub(crate) provenance: Vec<Value>,
    pub(crate) modified_fields: BTreeMap<String, Value>,
    seen_action_ids: BTreeSet<String>,
    open_actions: BTreeMap<String, Vec<String>>,
    next_action_ordinal: u64,
    next_response_ordinal: u64,
}

impl TraceAccumulator {
    pub(crate) fn observe(&mut self, event: &Event) -> i64 {
        self.event_count += 1;
        self.seq_min = Some(self.seq_min.map_or(event.seq, |m| m.min(event.seq)));
        self.seq_max = Some(self.seq_max.map_or(event.seq, |m| m.max(event.seq)));
        let wall = match (self.last_wall_ms, event.wall_unix_ms) {
            (Some(prev), Some(curr)) => prev.max(curr),
            (Some(prev), None) => prev,
            (None, Some(curr)) => curr,
            (None, None) => 0,
        };
        if self.first_wall_ms.is_none() {
            self.first_wall_ms = Some(wall);
        }
        self.last_wall_ms = Some(wall);
        wall
    }

    pub(crate) fn record_session_started(&mut self, s: &SessionStarted, opts: &AtifExportOptions) {
        self.session_id = Some(s.session_id.clone());
        self.model = Some(s.model.clone());
        self.approval = Some(s.approval);
        self.toolset = Some(s.toolset);
        self.title = s
            .title
            .as_deref()
            .map(|t| redact_str(opts, "session.title", t, &mut self.modified_fields).0);
    }

    pub(crate) fn effective_session_id(&self) -> String {
        self.session_id
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_SESSION_ID.into())
    }

    pub(crate) fn effective_trajectory_id(&self) -> String {
        format!("traj-{}", self.effective_session_id())
    }

    pub(crate) fn alloc_response_id(&mut self) -> String {
        self.next_response_ordinal += 1;
        format!("resp-{}", self.next_response_ordinal)
    }

    pub(crate) fn alloc_action_id(&mut self, call_id: &str) -> String {
        let base = if call_id.is_empty() {
            self.next_action_ordinal += 1;
            format!("action-{}", self.next_action_ordinal)
        } else {
            call_id.to_string()
        };
        let aid = if self.seen_action_ids.insert(base.clone()) {
            base
        } else {
            let mut n = 2u64;
            loop {
                let candidate = format!("{base}-{n}");
                if self.seen_action_ids.insert(candidate.clone()) {
                    break candidate;
                }
                n += 1;
            }
        };
        self.open_actions
            .entry(call_id.to_string())
            .or_default()
            .push(aid.clone());
        aid
    }

    pub(crate) fn lookup_action_id(&self, call_id: &str) -> Option<String> {
        self.open_actions
            .get(call_id)
            .and_then(|stack| stack.last().cloned())
    }

    pub(crate) fn resolved_status(&self) -> &'static str {
        if let Some(outcome) = self.session_outcome {
            return match outcome {
                SessionOutcome::Complete => "completed",
                SessionOutcome::Error => "failed",
                SessionOutcome::Cancelled => "cancelled",
            };
        }
        if let Some(reason) = self.last_censor {
            return match reason {
                CensorReason::ManualCancel => "cancelled",
                CensorReason::ModelCallCeiling => "max_steps",
                CensorReason::WallClockDeadline => "failed",
            };
        }
        if let Some(finish) = self.last_turn_finish {
            return match finish {
                TurnFinish::Complete => "completed",
                TurnFinish::Cancelled => "cancelled",
                TurnFinish::Error => "failed",
                TurnFinish::Cap => "max_steps",
            };
        }
        if self.last_error.is_some() {
            "failed"
        } else {
            "completed"
        }
    }

    pub(crate) fn build_environments(&self) -> Option<Value> {
        self.approval
            .map(|mode| json!([{ "sandbox": { "approval_mode": approval_mode_str(mode) } }]))
    }

    pub(crate) fn trajectory_modified_fields(&self) -> Option<Value> {
        if self.modified_fields.is_empty() {
            return None;
        }
        let mut mf = Map::new();
        for (path, fm) in &self.modified_fields {
            mf.insert(path.clone(), fm.clone());
        }
        Some(Value::Object(mf))
    }

    pub(crate) fn trajectory_telos_ext(&self, opts: &AtifExportOptions) -> Map<String, Value> {
        let mut telos = Map::new();
        telos.insert("event_schema_version".into(), json!(EVENT_SCHEMA_VERSION));
        if let Some(toolset) = self.toolset {
            telos.insert("toolset".into(), Value::String(toolset_str(toolset).into()));
        }
        if let Some(mode) = self.approval {
            telos.insert(
                "approval_mode".into(),
                Value::String(approval_mode_str(mode).into()),
            );
        }
        if let Some(min) = self.seq_min {
            telos.insert("seq_min".into(), json!(min));
        }
        if let Some(max) = self.seq_max {
            telos.insert("seq_max".into(), json!(max));
        }
        telos.insert("event_count".into(), json!(self.event_count));
        if let Some(chain) = &opts.chain_head {
            telos.insert("chain_head".into(), Value::String(chain.head.clone()));
            telos.insert("chain_count".into(), json!(chain.count));
        }
        if !self.approval_denials.is_empty() {
            telos.insert(
                "approval_denials".into(),
                Value::Array(self.approval_denials.clone()),
            );
        }
        if !self.model_switches.is_empty() {
            telos.insert(
                "model_switches".into(),
                Value::Array(self.model_switches.clone()),
            );
        }
        if !self.compactions.is_empty() {
            telos.insert("compactions".into(), Value::Array(self.compactions.clone()));
        }
        if !self.provenance.is_empty() {
            telos.insert("provenance".into(), Value::Array(self.provenance.clone()));
        }
        if !self.modified_fields.is_empty() {
            let paths: Vec<Value> = self
                .modified_fields
                .keys()
                .map(|p| Value::String(p.clone()))
                .collect();
            telos.insert("modified_fields".into(), Value::Array(paths));
        }
        telos
    }

    pub(crate) fn build_agent_metadata(&self, opts: &AtifExportOptions) -> Value {
        let mut agent = Map::new();
        agent.insert(
            "name".into(),
            Value::String(opts.effective_agent_name().to_string()),
        );
        agent.insert(
            "version".into(),
            Value::String(opts.effective_agent_version().to_string()),
        );
        if let Some(model) = &self.model {
            agent.insert("model".into(), parse_model_ref(model));
        }
        Value::Object(agent)
    }

    pub(crate) fn record_denial(
        &mut self,
        seq: u64,
        d: &ApprovalDenied,
        redacted_reason: &str,
    ) -> Value {
        let mut obj = Map::new();
        obj.insert("seq".into(), json!(seq));
        obj.insert("turn".into(), json!(d.turn));
        obj.insert("call_id".into(), Value::String(d.call_id.clone()));
        obj.insert("name".into(), Value::String(d.name.clone()));
        obj.insert(
            "mode".into(),
            Value::String(approval_mode_str(d.mode()).into()),
        );
        obj.insert("reason".into(), Value::String(redacted_reason.to_string()));
        if let Some(cause) = &d.cause {
            obj.insert("cause".into(), json!(cause));
        }
        let val = Value::Object(obj);
        self.approval_denials.push(val.clone());
        val
    }
}

#[cfg(test)]
#[path = "atif_v2_tests.rs"]
mod tests;
