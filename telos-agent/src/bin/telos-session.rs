//! `telos-session` — one canonical transcript, imported from and exported to every harness.
//!
//! Three harnesses keep their own session store, all three append-only and all three shaped
//! differently: pi writes a JSONL tree of `{type: message|compaction|model_change}` records with
//! `id`/`parentId`; Claude Code writes a JSONL of `{type: user|assistant}` records with
//! `uuid`/`parentUuid`; opencode writes one JSON file per message under `storage/message/<ses>/`
//! with the content in `storage/part/<msg>/`. None of them can read another's, so a conversation
//! started in one is invisible to the next.
//!
//! This maps all three onto ONE canonical record and back:
//!
//! ```text
//! { "schema":"telos.session.v1", "seq":12, "source":"pi", "role":"assistant",
//!   "kind":"text|tool_call|tool_result|compaction|meta", "text":"…", "tool_name":"bash",
//!   "call_id":"…", "args":"…", "ts":"2026-11-07T09:18:03.509Z", "id":"…", "parent":"…" }
//! ```
//!
//! Why a canonical transcript and not the event log: the event log is telos's own record with a
//! digest chain and typed payloads, and an imported pi turn did not happen under telos's
//! supervision. Writing it in would claim provenance it does not have. The canonical transcript
//! carries `source` and `source_path` on every record instead, so a reader always knows whose
//! clock and whose words it is looking at.
//!
//! Verbs:
//!
//! ```text
//! telos-session discover                       list the sessions the three stores hold
//! telos-session import  --from pi|claude-code|opencode|codex (--file F | --dir D) [--out O]
//! telos-session export  --to pi|claude-code --file O.canonical.jsonl [--out O] [--session-id S]
//! telos-session find    --file O.canonical.jsonl <needle>   grep a transcript, user/assistant only
//! ```
//!
//! Every command reads and writes JSONL; `--out -` means stdout.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SCHEMA: &str = "telos.session.v1";

/// One canonical record. Flat on purpose: a transcript is a sequence of things said and done, and
/// every field that a harness needs in order to rebuild its own file is carried verbatim.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub schema: String,
    pub seq: u64,
    /// `pi` | `claude-code` | `opencode` | `codex`
    pub source: String,
    /// `user` | `assistant` | `system` | `tool`
    pub role: String,
    /// `text` | `tool_call` | `tool_result` | `compaction` | `meta`
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tool_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub call_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub args: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ts: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parent: String,
    /// The session this record came from, in the source harness's own id space.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_path: String,
    /// The working directory the session was started in, when the store records it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    /// Model id, when the record names one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The git branch the session was on, when the store records it (Claude Code does, per line).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub branch: String,
    /// Token usage of ONE model response, carried only by a `meta` record whose text is `usage`
    /// (one per response, never repeated per content block). Additive: absent on every record
    /// written before this field existed, and ignored by both exporters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

/// Tokens of one model response, in the four counters every harness reports. `reasoning` is
/// informational and already counted inside `output` by every provider that reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    #[serde(default)]
    pub reasoning: u64,
}

impl Usage {
    fn is_zero(&self) -> bool {
        self.input == 0 && self.output == 0 && self.cache_read == 0 && self.cache_write == 0
    }
}

/// Read a `usage` object in either harness's spelling. pi writes `input/output/cacheRead/
/// cacheWrite/reasoning`; Claude Code writes `input_tokens/output_tokens/cache_read_input_tokens/
/// cache_creation_input_tokens` and the thinking count under `output_tokens_details`. An all-zero
/// usage (an aborted pi turn) is no usage.
fn usage_of(u: &Value) -> Option<Usage> {
    let n = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| u.get(*k).and_then(Value::as_u64))
            .unwrap_or(0)
    };
    let usage = Usage {
        input: n(&["input", "input_tokens"]),
        output: n(&["output", "output_tokens"]),
        cache_read: n(&["cacheRead", "cache_read_input_tokens"]),
        cache_write: n(&["cacheWrite", "cache_creation_input_tokens"]),
        reasoning: u
            .get("reasoning")
            .and_then(Value::as_u64)
            .or_else(|| {
                u.get("output_tokens_details")
                    .and_then(|d| d.get("thinking_tokens"))
                    .and_then(Value::as_u64)
            })
            .unwrap_or(0),
    };
    (!usage.is_zero()).then_some(usage)
}

impl Record {
    fn new(source: &str, session: &str, path: &Path, seq: u64) -> Self {
        Record {
            schema: SCHEMA.to_string(),
            seq,
            source: source.to_string(),
            role: String::new(),
            kind: String::new(),
            text: String::new(),
            tool_name: String::new(),
            call_id: String::new(),
            args: String::new(),
            ts: String::new(),
            id: String::new(),
            parent: String::new(),
            session: session.to_string(),
            source_path: path.display().to_string(),
            cwd: String::new(),
            model: String::new(),
            branch: String::new(),
            usage: None,
        }
    }

    /// The one-per-response usage record: `meta`, role `system`, text `usage`, id = the response's id.
    fn usage_record(source: &str, session: &str, path: &Path, id: &str, ts: &str, model: &str, usage: Usage) -> Self {
        let mut r = Record::new(source, session, path, 0);
        r.kind = "meta".into();
        r.role = "system".into();
        r.text = "usage".into();
        r.id = id.into();
        r.ts = ts.into();
        r.model = model.into();
        r.usage = Some(usage);
        r
    }

    fn keep(&self) -> bool {
        // A record with nothing to say is not a transcript line: pi emits empty assistant frames
        // (aborted turns, usage-only blocks) and they would otherwise become noise in every import.
        self.kind == "meta" || !self.text.is_empty() || !self.args.is_empty()
    }
}

// ═══════════════════════════════════════════════
// Content blocks, shared by pi and Claude Code
// ═══════════════════════════════════════════════

/// A harness `content` field is either a string or an array of blocks; both shapes appear in both
/// stores, so one function reads both.
fn blocks(content: &Value) -> Vec<(String, String, String)> {
    // (kind, text_or_args, call_id) — kind is text|tool_call|tool_result
    let mut out = Vec::new();
    match content {
        Value::String(s) => {
            if !s.trim().is_empty() {
                out.push(("text".to_string(), s.clone(), String::new()));
            }
        }
        Value::Array(items) => {
            for b in items {
                let ty = b.get("type").and_then(Value::as_str).unwrap_or("");
                match ty {
                    "text" => {
                        if let Some(t) = b.get("text").and_then(Value::as_str) {
                            if !t.trim().is_empty() {
                                out.push(("text".to_string(), t.to_string(), String::new()));
                            }
                        }
                    }
                    "tool_use" | "toolCall" | "tool-call" => {
                        let name = b.get("name").and_then(Value::as_str).unwrap_or("");
                        let id = b.get("id").and_then(Value::as_str).unwrap_or("");
                        let args = b.get("input").or_else(|| b.get("arguments"));
                        let args = args
                            .map(|v| serde_json::to_string(v).unwrap_or_default())
                            .unwrap_or_default();
                        out.push(("tool_call".to_string(), format!("{name}\u{1f}{args}"), id.to_string()));
                    }
                    "tool_result" | "toolResult" | "tool-result" => {
                        let id = b.get("tool_use_id").or_else(|| b.get("toolCallId"));
                        let id = id.and_then(Value::as_str).unwrap_or("");
                        let text = match b.get("content") {
                            Some(Value::String(s)) => s.clone(),
                            Some(v) => serde_json::to_string(v).unwrap_or_default(),
                            None => String::new(),
                        };
                        out.push(("tool_result".to_string(), text, id.to_string()));
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    out
}

// ═══════════════════════════════════════════════
// pi
// ═══════════════════════════════════════════════

fn import_pi(path: &Path, text: &str) -> Vec<Record> {
    let mut out: Vec<Record> = Vec::new();
    let mut session = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("pi-session")
        .to_string();
    let mut cwd = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
        let id = v.get("id").and_then(Value::as_str).unwrap_or("");
        let parent = v.get("parentId").and_then(Value::as_str).unwrap_or("");
        let ts = v.get("timestamp").and_then(Value::as_str).unwrap_or("");
        let mut push = |r: Record| {
            let mut r = r;
            r.seq = out.len() as u64;
            if r.keep() {
                out.push(r);
            }
        };
        match ty {
            "session" => {
                if let Some(s) = v.get("id").and_then(Value::as_str) {
                    session = s.to_string();
                }
                cwd = v.get("cwd").and_then(Value::as_str).unwrap_or("").to_string();
                let mut r = Record::new("pi", &session, path, 0);
                r.kind = "meta".into();
                r.role = "system".into();
                r.ts = ts.into();
                r.cwd = cwd.clone();
                r.text = "session start".into();
                push(r);
            }
            "model_change" => {
                let provider = v.get("provider").and_then(Value::as_str).unwrap_or("");
                let model = v.get("modelId").and_then(Value::as_str).unwrap_or("");
                let mut r = Record::new("pi", &session, path, 0);
                r.kind = "meta".into();
                r.role = "system".into();
                r.ts = ts.into();
                r.model = model.to_string();
                r.text = format!("model {provider}/{model}");
                push(r);
            }
            "compaction" => {
                let mut r = Record::new("pi", &session, path, 0);
                r.kind = "compaction".into();
                r.role = "system".into();
                r.ts = ts.into();
                r.id = id.into();
                r.parent = parent.into();
                r.text = v
                    .get("summary")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                push(r);
            }
            "message" => {
                let msg = v.get("message").cloned().unwrap_or(Value::Null);
                let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
                let model = msg.get("model").and_then(Value::as_str).unwrap_or("");
                let content = msg.get("content").cloned().unwrap_or(Value::Null);
                for (kind, payload, call_id) in blocks(&content) {
                    let mut r = Record::new("pi", &session, path, 0);
                    let tool_msg = role == "toolResult";
                    r.role = if tool_msg { "tool".into() } else { role.to_string() };
                    // pi writes a tool result's payload as a `text` block, so the block type
                    // alone would re-import as an assistant sentence. The message role wins.
                    r.kind = if tool_msg { "tool_result".into() } else { kind.clone() };
                    r.ts = ts.into();
                    r.id = id.into();
                    r.parent = parent.into();
                    r.cwd = cwd.clone();
                    r.model = model.to_string();
                    match kind.as_str() {
                        "tool_call" => {
                            let (name, args) = payload.split_once('\u{1f}').unwrap_or((&payload, ""));
                            r.tool_name = name.to_string();
                            r.args = args.to_string();
                            r.call_id = call_id;
                        }
                        "tool_result" => {
                            r.call_id = call_id;
                            r.role = "tool".into();
                            r.text = payload;
                        }
                        _ => r.text = payload,
                    }
                    push(r);
                }
                if role == "assistant" {
                    if let Some(u) = msg.get("usage").and_then(usage_of) {
                        push(Record::usage_record("pi", &session, path, id, ts, model, u));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

// ═══════════════════════════════════════════════
// Claude Code
// ═══════════════════════════════════════════════

fn import_claude(path: &Path, text: &str) -> Vec<Record> {
    let mut out: Vec<Record> = Vec::new();
    let mut session = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("claude-session")
        .to_string();
    let mut cwd = String::new();
    // A Claude Code response is written as one line per content block, every line repeating the same
    // `message.id` and a `usage` that grows while it streams. One usage record per response: the
    // index of the one already pushed, replaced by the later line (last write wins, as the final
    // line carries the final output count).
    let mut usage_at: BTreeMap<String, usize> = BTreeMap::new();
    let mut branch = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
        if let Some(s) = v.get("sessionId").and_then(Value::as_str) {
            session = s.to_string();
        }
        if let Some(c) = v.get("cwd").and_then(Value::as_str) {
            cwd = c.to_string();
        }
        if let Some(b) = v.get("gitBranch").and_then(Value::as_str) {
            branch = b.to_string();
        }
        let id = v
            .get("uuid")
            .and_then(Value::as_str)
            .or_else(|| v.get("leafUuid").and_then(Value::as_str))
            .unwrap_or("");
        let parent = v.get("parentUuid").and_then(Value::as_str).unwrap_or("");
        let ts = v.get("timestamp").and_then(Value::as_str).unwrap_or("");
        let mut push = |r: Record| {
            let mut r = r;
            r.seq = out.len() as u64;
            if r.keep() {
                out.push(r);
            }
        };
        match ty {
            "user" | "assistant" => {
                let msg = v.get("message").cloned().unwrap_or(Value::Null);
                let model = msg.get("model").and_then(Value::as_str).unwrap_or("");
                let content = msg.get("content").cloned().unwrap_or(Value::Null);
                let model = model.to_string();
                for (kind, payload, call_id) in blocks(&content) {
                    let mut r = Record::new("claude-code", &session, path, 0);
                    r.role = if kind == "tool_result" { "tool".into() } else { ty.to_string() };
                    r.kind = kind.clone();
                    r.ts = ts.into();
                    r.id = id.into();
                    r.parent = parent.into();
                    r.cwd = cwd.clone();
                    r.model = model.clone();
                    r.branch = branch.clone();
                    match kind.as_str() {
                        "tool_call" => {
                            let (name, args) = payload.split_once('\u{1f}').unwrap_or((&payload, ""));
                            r.tool_name = name.to_string();
                            r.args = args.to_string();
                            r.call_id = call_id;
                        }
                        "tool_result" => {
                            r.call_id = call_id;
                            r.text = payload;
                        }
                        _ => r.text = payload,
                    }
                    push(r);
                }
                if ty == "assistant" {
                    let key = msg
                        .get("id")
                        .and_then(Value::as_str)
                        .or_else(|| v.get("requestId").and_then(Value::as_str))
                        .unwrap_or(id)
                        .to_string();
                    if let Some(u) = msg.get("usage").and_then(usage_of) {
                        if let Some(&at) = usage_at.get(&key) {
                            out[at].usage = Some(u);
                        } else {
                            let mut r = Record::usage_record("claude-code", &session, path, &key, ts, &model, u);
                            r.branch = branch.clone();
                            usage_at.insert(key, out.len());
                            r.seq = out.len() as u64;
                            out.push(r);
                        }
                    }
                }
            }
            "summary" => {
                let mut r = Record::new("claude-code", &session, path, 0);
                r.kind = "compaction".into();
                r.role = "system".into();
                r.ts = ts.into();
                r.text = v
                    .get("summary")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                push(r);
            }
            "system" => {
                let mut r = Record::new("claude-code", &session, path, 0);
                r.kind = "meta".into();
                r.role = "system".into();
                r.ts = ts.into();
                r.text = v
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("system")
                    .to_string();
                push(r);
            }
            _ => {}
        }
    }
    out
}

// ═══════════════════════════════════════════════
// Codex — `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl`
// ═══════════════════════════════════════════════

fn codex_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Codex writes `{timestamp, type, payload}` lines. `payload.type` `message` carries user/assistant text
/// (`developer` is the injected instructions and is skipped); `function_call`/`custom_tool_call` and their
/// `*_output` carry tools; `turn_context` names the model and cwd. Usage comes from `token_usage_record` lines
/// (one record per distinct `response_id`); a rollout with none falls back to its `event_msg`/`token_count` events'
/// `last_token_usage` (one per response; a repeat of the same running total is skipped; the running
/// `total_token_usage` is never summed), which would otherwise count every response twice. OpenAI counts cached tokens inside `input_tokens`;
/// they are split out here (`input` = uncached, `cache_read` = cached) so the four counters mean what they
/// mean for the other harnesses.
fn import_codex(path: &Path, text: &str) -> Vec<Record> {
    let mut out: Vec<Record> = Vec::new();
    let mut session = path.file_stem().and_then(|s| s.to_str()).unwrap_or("codex-session").to_string();
    let (mut cwd, mut model) = (String::new(), String::new());
    let mut seen = std::collections::BTreeSet::new();
    let mut last_total: Option<u64> = None;
    let mut counted = 0u64;
    // A rollout that carries `token_usage_record` lines (112 of 249 on this machine) writes the same responses
    // again as `token_count` events: those lines are the usage, and `token_count` is only the fallback for the
    // rollouts without them (the other 137), so a response is never counted twice.
    let has_usage_records = text.contains("\"token_usage_record\"");
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
        let ts = v.get("timestamp").and_then(Value::as_str).unwrap_or("");
        let p = v.get("payload").cloned().unwrap_or(Value::Null);
        let pty = p.get("type").and_then(Value::as_str).unwrap_or("");
        let mut push = |r: Record| {
            let mut r = r;
            r.seq = out.len() as u64;
            if r.keep() {
                out.push(r);
            }
        };
        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "session_meta" => {
                if let Some(s) = p.get("id").and_then(Value::as_str) {
                    session = s.to_string();
                }
                cwd = p.get("cwd").and_then(Value::as_str).unwrap_or("").to_string();
                let mut r = Record::new("codex", &session, path, 0);
                r.kind = "meta".into();
                r.role = "system".into();
                r.ts = ts.into();
                r.cwd = cwd.clone();
                r.text = "session start".into();
                push(r);
            }
            "turn_context" => {
                if let Some(m) = p.get("model").and_then(Value::as_str) {
                    model = m.to_string();
                }
                if let Some(c) = p.get("cwd").and_then(Value::as_str) {
                    cwd = c.to_string();
                }
            }
            "response_item" => {
                let mut r = Record::new("codex", &session, path, 0);
                r.ts = ts.into();
                r.cwd = cwd.clone();
                r.model = model.clone();
                r.id = p.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                match pty {
                    "message" => {
                        let role = p.get("role").and_then(Value::as_str).unwrap_or("");
                        if role != "user" && role != "assistant" {
                            continue;
                        }
                        r.role = role.into();
                        r.kind = "text".into();
                        r.text = codex_text(p.get("content").unwrap_or(&Value::Null));
                    }
                    "function_call" | "custom_tool_call" => {
                        r.role = "assistant".into();
                        r.kind = "tool_call".into();
                        r.tool_name = p.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                        r.call_id = p.get("call_id").and_then(Value::as_str).unwrap_or("").to_string();
                        r.args = match p.get("arguments").or_else(|| p.get("input")) {
                            Some(Value::String(s)) => s.clone(),
                            Some(o) => o.to_string(),
                            None => String::new(),
                        };
                    }
                    "function_call_output" | "custom_tool_call_output" => {
                        r.role = "tool".into();
                        r.kind = "tool_result".into();
                        r.call_id = p.get("call_id").and_then(Value::as_str).unwrap_or("").to_string();
                        r.text = match p.get("output") {
                            Some(Value::String(s)) => s.clone(),
                            Some(o) => o.to_string(),
                            None => String::new(),
                        };
                    }
                    _ => continue,
                }
                push(r);
            }
            "token_usage_record" => {
                let rid = p.get("response_id").and_then(Value::as_str).unwrap_or("");
                if rid.is_empty() || !seen.insert(rid.to_string()) {
                    continue;
                }
                let Some(t) = p.get("usage") else { continue };
                let g = |k: &str| t.get(k).and_then(Value::as_u64).unwrap_or(0);
                let u = Usage {
                    input: g("input_tokens").saturating_sub(g("cached_input_tokens")),
                    output: g("output_tokens"),
                    cache_read: g("cached_input_tokens"),
                    cache_write: g("cache_write_input_tokens"),
                    reasoning: g("reasoning_output_tokens"),
                };
                if !u.is_zero() {
                    push(Record::usage_record("codex", &session, path, rid, ts, &model, u));
                }
            }
            // The fallback for rollouts without `token_usage_record` lines (137 of 249 here, 16k events in all):
            // `event_msg`/`token_count`, one per model response, carrying that
            // response's own `last_token_usage` beside the running `total_token_usage`. The same event is
            // often written twice with the total unmoved, so a repeat of the previous total is skipped.
            // `info` is null before the first response.
            "event_msg" if pty == "token_count" && !has_usage_records => {
                let Some(info) = p.get("info").filter(|i| i.is_object()) else { continue };
                let Some(last) = info.get("last_token_usage") else { continue };
                let total = info.get("total_token_usage").and_then(|t| t.get("total_tokens")).and_then(Value::as_u64);
                if total.is_some() && total == last_total {
                    continue;
                }
                last_total = total.or(last_total);
                let g = |k: &str| last.get(k).and_then(Value::as_u64).unwrap_or(0);
                let u = Usage {
                    input: g("input_tokens").saturating_sub(g("cached_input_tokens")),
                    output: g("output_tokens"),
                    cache_read: g("cached_input_tokens"),
                    cache_write: g("cache_write_input_tokens"),
                    reasoning: g("reasoning_output_tokens"),
                };
                if !u.is_zero() {
                    counted += 1;
                    let rid = format!("{session}#tc{counted}");
                    push(Record::usage_record("codex", &session, path, &rid, ts, &model, u));
                }
            }
            _ => {}
        }
    }
    out
}

// ═══════════════════════════════════════════════
// opencode — one JSON file per message, content in `storage/part/<msg>/`
// ═══════════════════════════════════════════════

///
/// `dir` is the storage root (every session under it) or one `storage/message/<ses>` directory, which is what
/// `discover` reports: then only that session is read, with the parts from the storage root two levels up.
fn import_opencode(dir: &Path) -> Vec<Record> {
    let (dir, only) = match (dir.join("message").is_dir(), dir.parent()) {
        (false, Some(p)) if p.file_name().and_then(|n| n.to_str()) == Some("message") => (
            p.parent().unwrap_or(p),
            dir.file_name().and_then(|n| n.to_str()).map(String::from),
        ),
        _ => (dir, None),
    };
    let mut out: Vec<Record> = Vec::new();
    // storage/message/<ses>/<msg>.json, plus storage/part/<msg>/<part>.json beside it.
    let msg_root = dir.join("message");
    let part_root = dir.join("part");
    let Ok(sessions) = std::fs::read_dir(&msg_root) else {
        return out;
    };
    let mut ses: Vec<PathBuf> = sessions.filter_map(|e| e.ok().map(|e| e.path())).collect();
    ses.sort();
    for ses_dir in ses {
        let session = ses_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        if only.as_deref().is_some_and(|o| o != session) {
            continue;
        }
        let mut msgs: Vec<PathBuf> = std::fs::read_dir(&ses_dir)
            .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).collect())
            .unwrap_or_default();
        // Message order is `time.created` (milliseconds), not the filename.
        msgs.sort_by_key(|p| {
            std::fs::read_to_string(p)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| v.get("time").and_then(|t| t.get("created")).and_then(Value::as_u64))
                .unwrap_or(0)
        });
        for m in msgs {
            let Ok(t) = std::fs::read_to_string(&m) else { continue };
            let Ok(v) = serde_json::from_str::<Value>(&t) else { continue };
            let id = v.get("id").and_then(Value::as_str).unwrap_or("");
            let role = v.get("role").and_then(Value::as_str).unwrap_or("user");
            let ts_ms = v
                .get("time")
                .and_then(|t| t.get("created"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            // A user message names its model under `model.modelID`; an assistant message (the one that
            // carries `tokens`, `cost` and `path`) has `modelID` at the top.
            let model = v
                .get("model")
                .and_then(|m| m.get("modelID"))
                .or_else(|| v.get("modelID"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let cwd = v.get("path").and_then(|p| p.get("cwd")).and_then(Value::as_str).unwrap_or("").to_string();
            let ts = iso_from_ms(ts_ms);
            let mut push = |r: Record| {
                let mut r = r;
                r.seq = out.len() as u64;
                if r.keep() {
                    out.push(r);
                }
            };
            // Parts carry the words: text, tool, or tool result.
            let mut parts: Vec<PathBuf> = std::fs::read_dir(part_root.join(id))
                .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).collect())
                .unwrap_or_default();
            parts.sort();
            for p in parts {
                let Ok(pt) = std::fs::read_to_string(&p) else { continue };
                let Ok(pv) = serde_json::from_str::<Value>(&pt) else { continue };
                let ty = pv.get("type").and_then(Value::as_str).unwrap_or("");
                let mut r = Record::new("opencode", &session, &m, 0);
                r.role = role.to_string();
                r.ts = ts.clone();
                r.id = id.to_string();
                r.model = model.clone();
                r.cwd = cwd.clone();
                match ty {
                    "text" => {
                        r.kind = "text".into();
                        r.text = pv.get("text").and_then(Value::as_str).unwrap_or("").to_string();
                    }
                    "tool" => {
                        r.kind = "tool_call".into();
                        r.tool_name = pv.get("tool").and_then(Value::as_str).unwrap_or("").to_string();
                        let call = pv.get("callID").and_then(Value::as_str).unwrap_or("");
                        r.call_id = call.to_string();
                        let state = pv.get("state").cloned().unwrap_or(Value::Null);
                        r.args = state
                            .get("input")
                            .map(|v| serde_json::to_string(v).unwrap_or_default())
                            .unwrap_or_default();
                        push(r);
                        // The result rides on the same part: `state.status == "completed"`.
                        if state.get("status").and_then(Value::as_str) == Some("completed") {
                            let mut rr = Record::new("opencode", &session, &m, 0);
                            rr.role = "tool".into();
                            rr.kind = "tool_result".into();
                            rr.ts = ts.clone();
                            rr.id = id.to_string();
                            rr.call_id = call.to_string();
                            rr.text = state
                                .get("output")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            push(rr);
                        }
                        continue;
                    }
                    _ => continue,
                }
                push(r);
            }
            // The assistant message carries what the response cost in tokens (`tokens.input/output/
            // reasoning/cache.read/cache.write`; `cost` is money and is left to the service's price
            // list). One usage record per assistant message, id = the message id.
            if role == "assistant" {
                if let Some(t) = v.get("tokens") {
                    let g = |k: &str| t.get(k).and_then(Value::as_u64).unwrap_or(0);
                    let c = |k: &str| t.get("cache").and_then(|c| c.get(k)).and_then(Value::as_u64).unwrap_or(0);
                    let u = Usage { input: g("input"), output: g("output"), cache_read: c("read"), cache_write: c("write"), reasoning: g("reasoning") };
                    if !u.is_zero() {
                        let mut ur = Record::usage_record("opencode", &session, &m, id, &ts, &model, u);
                        ur.cwd = cwd.clone();
                        push(ur);
                    }
                }
            }
        }
    }
    out
}

/// `2026-11-07T09:18:03.509Z` from milliseconds, without a date crate (the store only needs a
/// stable string and a human-readable one; both harnesses compare by position, not by parse).
fn iso_from_ms(ms: u64) -> String {
    if ms == 0 {
        return String::new();
    }
    let secs = ms / 1000;
    let millis = ms % 1000;
    // Days since the epoch → civil date (Howard Hinnant's algorithm).
    let z = (secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let sod = secs % 86_400;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        sod / 3600,
        (sod % 3600) / 60,
        sod % 60
    )
}

// ═══════════════════════════════════════════════
// Export
// ═══════════════════════════════════════════════

/// Build a harness-shaped JSONL from the canonical records. Both targets want a parent-linked
/// chain, so the exporter renumbers the records it writes: a canonical file may be a merge of
/// several sessions and the target store wants one chain.
pub fn export(records: &[Record], to: &str, session_id: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut prev: Option<String> = None;
    let mut n = 0u64;
    let stamp = records
        .iter()
        .find(|r| !r.ts.is_empty())
        .map(|r| r.ts.clone())
        .unwrap_or_default();
    match to {
        "pi" => {
            let cwd = records
                .iter()
                .find(|r| !r.cwd.is_empty())
                .map(|r| r.cwd.clone())
                .unwrap_or_default();
            let head = serde_json::json!({
                "type": "session", "version": 3, "id": session_id,
                "timestamp": stamp, "cwd": cwd,
            });
            writeln!(out, "{head}").map_err(|e| e.to_string())?;
            for r in records.iter().filter(|r| r.kind != "meta") {
                n += 1;
                let id = format!("{session_id}-{n}");
                let parent = prev.clone();
                let msg = match r.kind.as_str() {
                    _ if r.role == "tool" => serde_json::json!({
                        "role": "toolResult",
                        "content": [{ "type": "tool_result", "tool_use_id": r.call_id, "content": r.text }],
                    }),
                    "tool_call" => serde_json::json!({
                        "role": r.role,
                        "content": [{ "type": "tool_use", "id": r.call_id, "name": r.tool_name,
                                      "input": serde_json::from_str::<Value>(&r.args).unwrap_or(Value::Null) }],
                    }),
                    "tool_result" => serde_json::json!({
                        "role": "toolResult",
                        "content": [{ "type": "tool_result", "tool_use_id": r.call_id, "content": r.text }],
                    }),
                    "compaction" => {
                        let rec = serde_json::json!({
                            "type": "compaction", "id": id, "parentId": parent,
                            "timestamp": r.ts, "summary": r.text,
                        });
                        writeln!(out, "{rec}").map_err(|e| e.to_string())?;
                        prev = Some(id);
                        continue;
                    }
                    _ => serde_json::json!({
                        "role": r.role,
                        "content": [{ "type": "text", "text": r.text }],
                    }),
                };
                let rec = serde_json::json!({
                    "type": "message", "id": id, "parentId": parent,
                    "timestamp": r.ts, "message": msg,
                });
                writeln!(out, "{rec}").map_err(|e| e.to_string())?;
                prev = Some(id);
            }
        }
        "claude-code" => {
            let cwd = records
                .iter()
                .find(|r| !r.cwd.is_empty())
                .map(|r| r.cwd.clone())
                .unwrap_or_default();
            for r in records.iter().filter(|r| r.kind != "meta") {
                n += 1;
                let uuid = format!("{session_id}-{n}");
                let ty = if r.role == "assistant" { "assistant" } else { "user" };
                if r.kind == "compaction" {
                    let rec = serde_json::json!({
                        "type": "summary", "summary": r.text, "leafUuid": uuid,
                        "timestamp": r.ts, "sessionId": session_id, "cwd": cwd,
                    });
                    writeln!(out, "{rec}").map_err(|e| e.to_string())?;
                    continue;
                }
                let content = match r.kind.as_str() {
                    _ if r.role == "tool" => serde_json::json!([{
                        "type": "tool_result", "tool_use_id": r.call_id, "content": r.text,
                    }]),
                    "tool_call" => serde_json::json!([{
                        "type": "tool_use", "id": r.call_id, "name": r.tool_name,
                        "input": serde_json::from_str::<Value>(&r.args).unwrap_or(Value::Null),
                    }]),
                    "tool_result" => serde_json::json!([{
                        "type": "tool_result", "tool_use_id": r.call_id, "content": r.text,
                    }]),
                    _ => serde_json::json!([{ "type": "text", "text": r.text }]),
                };
                let rec = serde_json::json!({
                    "type": ty,
                    "uuid": uuid,
                    "parentUuid": prev,
                    "timestamp": r.ts,
                    "sessionId": session_id,
                    "cwd": cwd,
                    "message": { "role": ty, "content": content },
                });
                writeln!(out, "{rec}").map_err(|e| e.to_string())?;
                prev = Some(uuid);
            }
        }
        other => return Err(format!("cannot export to {other:?} (known: pi, claude-code)")),
    }
    Ok(out)
}

// ═══════════════════════════════════════════════
// Discovery
// ═══════════════════════════════════════════════

#[derive(Clone, Debug, Serialize)]
pub struct Found {
    pub source: String,
    pub bytes: u64,
    pub path: String,
}

/// Every session file the three stores hold on this machine, newest first.
pub fn discover() -> Vec<Found> {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut out = Vec::new();
    let mut add_dir = |source: &str, dir: PathBuf, want: &dyn Fn(&Path) -> bool| {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if want(&p) {
                    let bytes = e.metadata().map(|m| m.len()).unwrap_or(0);
                    out.push(Found {
                        source: source.to_string(),
                        bytes,
                        path: p.display().to_string(),
                    });
                }
            }
        }
    };
    let is_jsonl = |p: &Path| p.extension().and_then(|e| e.to_str()) == Some("jsonl");
    // pi: ~/.pi/agent/sessions/<workspace-slug>/*.jsonl
    let pi = PathBuf::from(&home).join(".pi/agent/sessions");
    if let Ok(ws) = std::fs::read_dir(&pi) {
        for w in ws.flatten() {
            add_dir("pi", w.path(), &is_jsonl);
        }
    }
    // Claude Code: ~/.claude/projects/<slug>/*.jsonl
    let cc = PathBuf::from(&home).join(".claude/projects");
    if let Ok(ps) = std::fs::read_dir(&cc) {
        for p in ps.flatten() {
            add_dir("claude-code", p.path(), &is_jsonl);
        }
    }
    // Codex: ~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl
    let cx = PathBuf::from(&home).join(".codex/sessions");
    if let Ok(ys) = std::fs::read_dir(&cx) {
        for y in ys.flatten() {
            if let Ok(ms) = std::fs::read_dir(y.path()) {
                for m in ms.flatten() {
                    if let Ok(ds) = std::fs::read_dir(m.path()) {
                        for d in ds.flatten() {
                            add_dir("codex", d.path(), &is_jsonl);
                        }
                    }
                }
            }
        }
    }
    // opencode: .../storage/message/<ses>/ — one directory per session.
    let oc = PathBuf::from(&home).join(".local/share/opencode/storage/message");
    if let Ok(ses) = std::fs::read_dir(&oc) {
        for s in ses.flatten() {
            let p = s.path();
            let bytes = std::fs::read_dir(&p)
                .map(|rd| {
                    rd.flatten()
                        .filter_map(|e| e.metadata().ok().map(|m| m.len()))
                        .sum()
                })
                .unwrap_or(0);
            out.push(Found {
                source: "opencode".into(),
                bytes,
                path: p.display().to_string(),
            });
        }
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.bytes));
    out
}

// ═══════════════════════════════════════════════
// CLI
// ═══════════════════════════════════════════════

fn usage() -> String {
    [
        "telos-session — one canonical transcript, imported from and exported to every harness",
        "",
        "  telos-session discover [--json]",
        "  telos-session import --from pi|claude-code|opencode|codex (--file F | --dir D) [--out O]",
        "  telos-session export --to pi|claude-code --file F [--out O] [--session-id S]",
        "  telos-session find --file F <needle>",
        "",
        "`--out -` writes to stdout. The canonical schema is telos.session.v1.",
    ]
    .join("\n")
}

pub fn run(args: &[String]) -> Result<(), String> {
    let arg = |name: &str| -> Option<String> {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let cmd = args.first().map(String::as_str).unwrap_or("");
    match cmd {
        "discover" => {
            let found = discover();
            if args.iter().any(|a| a == "--json") {
                for f in &found {
                    println!("{}", serde_json::to_string(f).map_err(|e| e.to_string())?);
                }
            } else {
                for f in &found {
                    println!("{:>10}  {:<12} {}", f.bytes, f.source, f.path);
                }
                eprintln!("{} sessions", found.len());
            }
            Ok(())
        }
        "import" => {
            let from = arg("--from").ok_or("import needs --from pi|claude-code|opencode")?;
            if !matches!(from.as_str(), "pi" | "claude-code" | "opencode" | "codex") {
                // Named before anything is read, so a typo is a typo and not a file error.
                return Err(format!(
                    "unknown source {from:?} (pi, claude-code, opencode, codex)"
                ));
            }
            let records = if let Some(dir) = arg("--dir") {
                match from.as_str() {
                    "opencode" => import_opencode(Path::new(&dir)),
                    other => return Err(format!("{other} imports a file, not a directory")),
                }
            } else {
                let file = arg("--file").ok_or("import needs --file <path> or --dir <path>")?;
                let path = Path::new(&file);
                let text = std::fs::read_to_string(path).map_err(|e| format!("{file}: {e}"))?;
                match from.as_str() {
                    "pi" => import_pi(path, &text),
                    "claude-code" => import_claude(path, &text),
                    "codex" => import_codex(path, &text),
                    other => return Err(format!("unknown source {other:?} (pi, claude-code, opencode, codex)")),
                }
            };
            let mut out = String::new();
            for r in &records {
                writeln!(out, "{}", serde_json::to_string(r).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            }
            write_out(arg("--out"), &out)?;
            eprintln!("{} records", records.len());
            Ok(())
        }
        "export" => {
            let to = arg("--to").ok_or("export needs --to pi|claude-code")?;
            let file = arg("--file").ok_or("export needs --file <canonical.jsonl>")?;
            let text = std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
            let mut records = Vec::new();
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                records.push(serde_json::from_str::<Record>(line).map_err(|e| e.to_string())?);
            }
            let sid = arg("--session-id").unwrap_or_else(|| "telos-export".into());
            let out = export(&records, &to, &sid)?;
            write_out(arg("--out"), &out)?;
            Ok(())
        }
        "find" => {
            let file = arg("--file").ok_or("find needs --file <canonical.jsonl>")?;
            let needle = args
                .iter()
                .skip_while(|a| a.as_str() != "--file")
                .skip(2)
                .find(|a| !a.starts_with("--"))
                .cloned()
                .ok_or("find needs a needle")?;
            let text = std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
            let needle_l = needle.to_lowercase();
            let mut hits: BTreeMap<String, u32> = BTreeMap::new();
            for line in text.lines() {
                let Ok(r) = serde_json::from_str::<Record>(line) else { continue };
                let hay = format!("{} {} {}", r.text, r.tool_name, r.args).to_lowercase();
                if hay.contains(&needle_l) {
                    *hits.entry(r.session.clone()).or_default() += 1;
                    println!("[{}] {} {}: {}", r.session, r.role, r.kind, truncate(&r.text, 160));
                }
            }
            eprintln!("{} hits", hits.values().sum::<u32>());
            Ok(())
        }
        "-h" | "--help" | "" => {
            println!("{}", usage());
            Ok(())
        }
        other => Err(format!("unknown command {other}\n{}", usage())),
    }
}

fn truncate(s: &str, n: usize) -> String {
    let s: String = s.chars().take(n).collect();
    s.replace('\n', " ⏎ ")
}

fn write_out(out: Option<String>, body: &str) -> Result<(), String> {
    match out.as_deref() {
        Some("-") | None => {
            print!("{body}");
            Ok(())
        }
        Some(path) => {
            // Write beside and rename: a half-written transcript is not a transcript.
            let tmp = format!("{path}.tmp");
            std::fs::write(&tmp, body).map_err(|e| format!("{tmp}: {e}"))?;
            std::fs::rename(&tmp, path).map_err(|e| format!("{path}: {e}"))
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("telos-session: {e}");
        std::process::exit(2);
    }
}

// ═══════════════════════════════════════════════
// Tests — fixtures are the real shapes, trimmed
// ═══════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    const PI: &str = r###"{"type":"session","version":3,"id":"01a1b549","timestamp":"2026-11-07T09:13:52.876Z","cwd":"/home/ctown/projects"}
{"type":"model_change","id":"51fe884a","parentId":null,"timestamp":"2026-11-07T09:13:53.067Z","provider":"minimax","modelId":"MiniMax-M3"}
{"type":"message","id":"974b0867","parentId":"080f62ec","timestamp":"2026-11-07T09:18:02.122Z","message":{"role":"user","content":[{"type":"text","text":"alright use orca cli check other running claude agents"}]}}
{"type":"message","id":"a16bc25a","parentId":"974b0867","timestamp":"2026-11-07T09:18:03.509Z","message":{"role":"assistant","content":[{"type":"text","text":"Checking."},{"type":"tool_use","id":"t1","name":"bash","input":{"command":"orca-ide app list"}}],"provider":"minimax","model":"MiniMax-M3"}}
{"type":"message","id":"b16bc25b","parentId":"a16bc25a","timestamp":"2026-11-07T09:18:04.000Z","message":{"role":"toolResult","content":[{"type":"tool_result","tool_use_id":"t1","content":"app-1\napp-2"}]}}
{"type":"compaction","id":"f68bbcf1","parentId":"b16bc25b","timestamp":"2026-11-08T06:50:17.481Z","summary":"## Goal\n- Document the SRE map"}
{"type":"message","id":"c16bc25c","parentId":"f68bbcf1","timestamp":"2026-11-08T06:50:20.000Z","message":{"role":"assistant","content":[]}}"###;

    const CLAUDE: &str = r###"{"type":"user","uuid":"u1","parentUuid":null,"timestamp":"2026-11-07T09:18:02.122Z","sessionId":"a48cc772","cwd":"/home/ctown/projects","message":{"role":"user","content":"alright use orca cli"}}
{"type":"assistant","uuid":"u2","parentUuid":"u1","timestamp":"2026-11-07T09:18:03.509Z","sessionId":"a48cc772","cwd":"/home/ctown/projects","message":{"role":"assistant","model":"gpt-6","content":[{"type":"text","text":"Checking."},{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}
{"type":"user","uuid":"u3","parentUuid":"u2","timestamp":"2026-11-07T09:18:04.000Z","sessionId":"a48cc772","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"a.txt"}]}}
{"type":"summary","summary":"Earlier turns","leafUuid":"u4","sessionId":"a48cc772"}"###;

    #[test]
    fn pi_imports_the_tree_and_keeps_every_turn() {
        let recs = import_pi(Path::new("/tmp/x/01a1b549.jsonl"), PI);
        // meta(session) + meta(model) + user + text + tool_call + tool_result + compaction
        // (the empty assistant frame at the end is dropped)
        assert_eq!(recs.len(), 7, "{recs:#?}");
        assert_eq!(recs[0].kind, "meta");
        assert_eq!(recs[0].cwd, "/home/ctown/projects");
        assert_eq!(recs[2].role, "user");
        assert!(recs[2].text.contains("orca cli"));
        assert_eq!(recs[4].kind, "tool_call");
        assert_eq!(recs[4].tool_name, "bash");
        assert!(recs[4].args.contains("orca-ide app list"));
        assert_eq!(recs[5].kind, "tool_result");
        assert!(recs[5].text.contains("app-1"));
        assert_eq!(recs[6].kind, "compaction");
        // parents are the harness's own ids, so the tree survives the import
        assert_eq!(recs[4].parent, "974b0867");
        assert_eq!(recs[4].source, "pi");
    }

    #[test]
    fn claude_code_imports_blocks_and_tool_results() {
        let recs = import_claude(Path::new("/tmp/x/a48cc772.jsonl"), CLAUDE);
        assert_eq!(recs.len(), 5, "{recs:#?}");
        assert_eq!(recs[0].role, "user");
        assert_eq!(recs[1].id, "u2");
        assert_eq!(recs[2].kind, "tool_call");
        assert_eq!(recs[2].tool_name, "Bash");
        assert_eq!(recs[3].kind, "tool_result");
        assert_eq!(recs[3].role, "tool");
        assert_eq!(recs[4].kind, "compaction");
    }

    #[test]
    fn a_pi_transcript_exports_as_claude_code_and_survives_a_round_trip() {
        let recs = import_pi(Path::new("/tmp/x/s.jsonl"), PI);
        let out = export(&recs, "claude-code", "sess-1").expect("export");
        assert_eq!(out.lines().count(), 5, "{out}");
        // The exported file is one parent-linked chain in Claude Code's own shape.
        let first: Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
        assert_eq!(first["type"], "user");
        assert_eq!(first["sessionId"], "sess-1");
        assert_eq!(first["cwd"], "/home/ctown/projects");
        // and it imports back as claude-code with the same words
        let back = import_claude(Path::new("/tmp/x/export.jsonl"), &out);
        assert!(back.iter().any(|r| r.text.contains("orca cli")), "{back:#?}");
        assert!(back.iter().any(|r| r.kind == "tool_call" && r.tool_name == "bash"));
        assert!(back.iter().any(|r| r.kind == "compaction"));
    }

    #[test]
    fn a_claude_transcript_exports_as_pi_and_keeps_tool_calls() {
        let recs = import_claude(Path::new("/tmp/x/c.jsonl"), CLAUDE);
        let out = export(&recs, "pi", "sess-2").expect("export");
        let head: Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
        assert_eq!(head["type"], "session");
        assert_eq!(head["id"], "sess-2");
        let back = import_pi(Path::new("/tmp/x/export.jsonl"), &out);
        assert!(back.iter().any(|r| r.tool_name == "Bash"), "{back:#?}");
    }

    #[test]
    fn an_unknown_target_is_an_error_not_a_silent_skip() {
        let err = export(&[], "cursor", "s").unwrap_err();
        assert!(err.contains("cannot export"), "{err}");
    }

    #[test]
    fn milliseconds_become_the_iso_stamp_the_stores_use() {
        // 2026-11-07T09:18:02.122Z, the timestamp pi's own record carries
        assert_eq!(iso_from_ms(1_794_043_082_122), "2026-11-07T09:18:02.122Z");
        assert_eq!(iso_from_ms(0), "");
    }

    #[test]
    fn an_opencode_store_reads_its_messages_and_parts() {
        let root = std::env::temp_dir().join(format!("tse-{}", std::process::id()));
        let ses = root.join("message").join("ses_abc");
        let part = root.join("part").join("msg_1");
        std::fs::create_dir_all(&ses).unwrap();
        std::fs::create_dir_all(&part).unwrap();
        std::fs::write(
            ses.join("msg_1.json"),
            r#"{"id":"msg_1","sessionID":"ses_abc","role":"user","time":{"created":1794043082122},"model":{"providerID":"kimi","modelID":"k2p5"}}"#,
        )
        .unwrap();
        std::fs::write(
            part.join("prt_1.json"),
            r#"{"type":"text","text":"hello from opencode"}"#,
        )
        .unwrap();
        std::fs::write(
            part.join("prt_2.json"),
            r#"{"type":"tool","tool":"bash","callID":"c1","state":{"status":"completed","input":{"command":"ls"},"output":"a.txt"}}"#,
        )
        .unwrap();
        let recs = import_opencode(&root);
        assert_eq!(recs.len(), 3, "{recs:#?}");
        assert_eq!(recs[0].text, "hello from opencode");
        assert_eq!(recs[0].ts, "2026-11-07T09:18:02.122Z");
        assert_eq!(recs[1].kind, "tool_call");
        assert_eq!(recs[1].tool_name, "bash");
        assert_eq!(recs[2].kind, "tool_result");
        assert_eq!(recs[2].text, "a.txt");
        std::fs::remove_dir_all(&root).ok();
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn discover_lists_the_three_stores_without_inventing_one() {
        // It must never panic on a machine that has none of them, and every row it does emit
        // names a real source.
        let found = discover();
        for f in &found {
            assert!(
                matches!(f.source.as_str(), "pi" | "claude-code" | "opencode" | "codex"),
                "{f:?}"
            );
            assert!(!f.path.is_empty());
        }
    }

    #[test]
    fn an_unknown_source_is_refused_by_name() {
        let err = run(&args(&["import", "--from", "cursor", "--file", "x"])).unwrap_err();
        assert!(err.contains("unknown source"), "{err}");
    }

    #[test]
    fn the_help_names_every_verb() {
        let h = usage();
        for v in ["discover", "import", "export", "find"] {
            assert!(h.contains(v), "{h}");
        }
    }
}

#[cfg(test)]
mod usage_tests {
    use super::*;

    // SYNTHETIC fixtures: hand-written lines in the shape each harness writes, not captured from a
    // real session. Their job is to pin the dedupe and the zero rule, not to claim real numbers.
    const CLAUDE: &str = r#"{"type":"user","uuid":"u1","sessionId":"s1","cwd":"/w","gitBranch":"feat/x","timestamp":"2026-01-01T00:00:00Z","message":{"role":"user","content":"hello"}}
{"type":"assistant","uuid":"a1","parentUuid":"u1","sessionId":"s1","gitBranch":"feat/x","timestamp":"2026-01-01T00:00:01Z","message":{"id":"msg_1","model":"m-1","role":"assistant","content":[{"type":"text","text":"hi"}],"usage":{"input_tokens":10,"output_tokens":1,"cache_read_input_tokens":100,"cache_creation_input_tokens":5}}}
{"type":"assistant","uuid":"a2","parentUuid":"a1","sessionId":"s1","gitBranch":"feat/x","timestamp":"2026-01-01T00:00:02Z","message":{"id":"msg_1","model":"m-1","role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}],"usage":{"input_tokens":10,"output_tokens":40,"cache_read_input_tokens":100,"cache_creation_input_tokens":5,"output_tokens_details":{"thinking_tokens":7}}}}
"#;

    const PI: &str = r#"{"type":"session","id":"p1","cwd":"/w","timestamp":"2026-01-01T00:00:00.000Z"}
{"type":"message","id":"e1","parentId":null,"timestamp":"2026-01-01T00:00:01.000Z","message":{"role":"assistant","model":"m-2","content":[{"type":"text","text":"ok"}],"usage":{"input":3,"output":4,"cacheRead":5,"cacheWrite":6,"reasoning":2}}}
{"type":"message","id":"e2","parentId":"e1","timestamp":"2026-01-01T00:00:02.000Z","message":{"role":"assistant","model":"m-2","content":[],"usage":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0}}}
"#;

    fn usages(recs: &[Record]) -> Vec<&Record> {
        recs.iter().filter(|r| r.usage.is_some()).collect()
    }

    #[test]
    fn a_claude_response_written_as_two_lines_is_one_usage_and_the_last_line_wins() {
        let recs = import_claude(Path::new("s1.jsonl"), CLAUDE);
        let u = usages(&recs);
        assert_eq!(u.len(), 1, "one response, one usage record: {u:?}");
        assert_eq!(u[0].id, "msg_1");
        assert_eq!(u[0].model, "m-1");
        assert_eq!(
            u[0].usage,
            Some(Usage { input: 10, output: 40, cache_read: 100, cache_write: 5, reasoning: 7 })
        );
        assert!(recs.iter().all(|r| r.branch == "feat/x"));
    }

    #[test]
    fn a_pi_usage_is_read_and_an_all_zero_aborted_turn_is_no_usage() {
        let recs = import_pi(Path::new("p1.jsonl"), PI);
        let u = usages(&recs);
        assert_eq!(u.len(), 1, "{u:?}");
        assert_eq!(
            u[0].usage,
            Some(Usage { input: 3, output: 4, cache_read: 5, cache_write: 6, reasoning: 2 })
        );
    }

    #[test]
    fn usage_never_reaches_an_exported_harness_file() {
        let recs = import_claude(Path::new("s1.jsonl"), CLAUDE);
        let pi = export(&recs, "pi", "s1").unwrap();
        assert!(!pi.contains("usage"), "{pi}");
        let back = import_pi(Path::new("s1.jsonl"), &pi);
        assert!(usages(&back).is_empty());
    }
}

#[cfg(test)]
mod codex_tests {
    use super::*;

    // SYNTHETIC: hand-written in the shape Codex writes: a repeated token_usage_record and a cumulative
    // token_count that must not be summed.
    const CODEX: &str = r#"{"timestamp":"2026-01-01T00:00:00.000Z","type":"session_meta","payload":{"id":"cx-1","cwd":"/w"}}
{"timestamp":"2026-01-01T00:00:01.000Z","type":"turn_context","payload":{"model":"gpt-x","cwd":"/w"}}
{"timestamp":"2026-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"injected instructions"}]}}
{"timestamp":"2026-01-01T00:00:03.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"fix it"}]}}
{"timestamp":"2026-01-01T00:00:04.000Z","type":"response_item","payload":{"type":"function_call","name":"shell","call_id":"c1","arguments":"{\"cmd\":\"ls\"}"}}
{"timestamp":"2026-01-01T00:00:05.000Z","type":"response_item","payload":{"type":"function_call_output","call_id":"c1","output":"a b"}}
{"timestamp":"2026-01-01T00:00:06.000Z","type":"token_usage_record","payload":{"response_id":"r1","usage":{"input_tokens":100,"cached_input_tokens":60,"cache_write_input_tokens":0,"output_tokens":10,"reasoning_output_tokens":4}}}
{"timestamp":"2026-01-01T00:00:07.000Z","type":"token_usage_record","payload":{"response_id":"r1","usage":{"input_tokens":100,"cached_input_tokens":60,"cache_write_input_tokens":0,"output_tokens":10,"reasoning_output_tokens":4}}}
{"timestamp":"2026-01-01T00:00:08.000Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1,"cached_input_tokens":0,"cache_write_input_tokens":0,"output_tokens":1,"reasoning_output_tokens":0}}}}
{"timestamp":"2026-01-01T00:00:09.000Z","type":"token_usage_record","payload":{"response_id":"r2","usage":{"input_tokens":150,"cached_input_tokens":140,"cache_write_input_tokens":0,"output_tokens":20,"reasoning_output_tokens":5}}}
"#;

    #[test]
    fn codex_imports_text_tools_and_one_usage_per_response_id() {
        let recs = import_codex(Path::new("rollout.jsonl"), CODEX);
        assert!(recs.iter().all(|r| r.source == "codex" && r.session == "cx-1"));
        assert!(!recs.iter().any(|r| r.text.contains("injected")), "developer text is not transcript");
        assert_eq!(recs.iter().filter(|r| r.kind == "text").count(), 1);
        let call = recs.iter().find(|r| r.kind == "tool_call").unwrap();
        assert_eq!((call.tool_name.as_str(), call.call_id.as_str()), ("shell", "c1"));
        assert_eq!(recs.iter().find(|r| r.kind == "tool_result").unwrap().text, "a b");
        let u: Vec<Usage> = recs.iter().filter_map(|r| r.usage).collect();
        // One per response id (r1 is repeated), the cumulative token_count is ignored, cached is split out of input.
        assert_eq!(
            u,
            vec![
                Usage { input: 40, output: 10, cache_read: 60, cache_write: 0, reasoning: 4 },
                Usage { input: 10, output: 20, cache_read: 140, cache_write: 0, reasoning: 5 },
            ]
        );
        assert!(recs.iter().filter(|r| r.usage.is_some()).all(|r| r.model == "gpt-x"));
    }
}

#[cfg(test)]
mod real_format_tests {
    use super::*;

    // SYNTHETIC fixtures, hand-written in the shape this machine's real files have (field names checked against
    // real rollouts and real opencode message files; every value is invented). They pin the usage rules, not real numbers.

    /// Codex as it is really written: usage rides on `event_msg`/`token_count` (`info` null before the first
    /// response), the same event is written twice, and `total_token_usage` is cumulative.
    const CODEX_REAL: &str = r#"{"timestamp":"2026-01-01T00:00:00.000Z","type":"session_meta","payload":{"id":"cx-2","cwd":"/w"}}
{"timestamp":"2026-01-01T00:00:01.000Z","type":"turn_context","payload":{"model":"gpt-x","cwd":"/w"}}
{"timestamp":"2026-01-01T00:00:02.000Z","type":"event_msg","payload":{"type":"token_count","info":null}}
{"timestamp":"2026-01-01T00:00:03.000Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":1000,"cached_input_tokens":400,"cache_write_input_tokens":0,"output_tokens":50,"reasoning_output_tokens":10,"total_tokens":1050},"total_token_usage":{"input_tokens":1000,"cached_input_tokens":400,"cache_write_input_tokens":0,"output_tokens":50,"reasoning_output_tokens":10,"total_tokens":1050},"model_context_window":1}}}
{"timestamp":"2026-01-01T00:00:03.500Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":1000,"cached_input_tokens":400,"cache_write_input_tokens":0,"output_tokens":50,"reasoning_output_tokens":10,"total_tokens":1050},"total_token_usage":{"input_tokens":1000,"cached_input_tokens":400,"cache_write_input_tokens":0,"output_tokens":50,"reasoning_output_tokens":10,"total_tokens":1050},"model_context_window":1}}}
{"timestamp":"2026-01-01T00:00:04.000Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":2000,"cached_input_tokens":1500,"cache_write_input_tokens":0,"output_tokens":70,"reasoning_output_tokens":0,"total_tokens":2070},"total_token_usage":{"input_tokens":3000,"cached_input_tokens":1900,"cache_write_input_tokens":0,"output_tokens":120,"reasoning_output_tokens":10,"total_tokens":3120},"model_context_window":1}}}
"#;

    #[test]
    fn codex_real_token_count_is_one_usage_per_response_and_never_the_cumulative_total() {
        let recs = import_codex(Path::new("rollout-cx-2.jsonl"), CODEX_REAL);
        let u: Vec<(&str, Usage)> = recs.iter().filter_map(|r| r.usage.map(|u| (r.id.as_str(), u))).collect();
        assert_eq!(
            u,
            vec![
                ("cx-2#tc1", Usage { input: 600, output: 50, cache_read: 400, cache_write: 0, reasoning: 10 }),
                ("cx-2#tc2", Usage { input: 500, output: 70, cache_read: 1500, cache_write: 0, reasoning: 0 }),
            ],
            "null info is skipped, the repeated event is not counted twice, the total is not summed"
        );
        assert!(recs.iter().filter(|r| r.usage.is_some()).all(|r| r.model == "gpt-x" && r.session == "cx-2"));
    }

    #[test]
    fn codex_rollout_with_usage_records_does_not_count_its_token_count_repeats() {
        // SYNTHETIC: the same two responses written as both token_usage_record and token_count.
        let both = format!(
            "{}{}",
            CODEX_REAL,
            r#"{"timestamp":"2026-01-01T00:00:05.000Z","type":"token_usage_record","payload":{"response_id":"rA","usage":{"input_tokens":1000,"cached_input_tokens":400,"cache_write_input_tokens":0,"output_tokens":50,"reasoning_output_tokens":10}}}
"#
        );
        let recs = import_codex(Path::new("rollout-cx-2.jsonl"), &both);
        let u: Vec<&str> = recs.iter().filter(|r| r.usage.is_some()).map(|r| r.id.as_str()).collect();
        assert_eq!(u, vec!["rA"], "token_usage_record is the usage; token_count is not added on top");
    }

    fn tree(name: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("target/oc-fixture-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["message/ses_a", "message/ses_b", "part/msg_u1", "part/msg_a1", "part/msg_b1"] {
            std::fs::create_dir_all(root.join("storage").join(d)).unwrap();
        }
        let w = |rel: &str, body: &str| std::fs::write(root.join("storage").join(rel), body).unwrap();
        // The assistant message is older in the filename order but newer by time.created: order is by time.
        w("message/ses_a/msg_a1.json", r#"{"id":"msg_a1","sessionID":"ses_a","role":"assistant","time":{"created":1767225602000,"completed":1767225603000},"modelID":"m-oc","providerID":"p","path":{"cwd":"/w","root":"/w"},"cost":0,"tokens":{"input":13,"output":5,"reasoning":2,"cache":{"read":18,"write":1}},"finish":"stop"}"#);
        w("message/ses_a/msg_u1.json", r#"{"id":"msg_u1","sessionID":"ses_a","role":"user","time":{"created":1767225601000},"model":{"providerID":"p","modelID":"m-oc"}}"#);
        w("message/ses_b/msg_b1.json", r#"{"id":"msg_b1","sessionID":"ses_b","role":"user","time":{"created":1767225700000},"model":{"providerID":"p","modelID":"m-oc"}}"#);
        w("part/msg_b1/prt_1.json", r#"{"id":"prt_1","type":"text","text":"synthetic other session"}"#);
        w("part/msg_u1/prt_1.json", r#"{"id":"prt_1","type":"text","text":"synthetic prompt"}"#);
        w("part/msg_a1/prt_1.json", r#"{"id":"prt_1","type":"text","text":"synthetic answer"}"#);
        w("part/msg_a1/prt_2.json", r#"{"id":"prt_2","type":"tool","tool":"bash","callID":"c1","state":{"status":"completed","input":{"command":"ls"},"output":"a b"}}"#);
        root.join("storage")
    }

    #[test]
    fn opencode_reads_assistant_usage_model_cwd_and_orders_by_time() {
        let storage = tree("root");
        let recs = import_opencode(&storage);
        let a: Vec<&Record> = recs.iter().filter(|r| r.session == "ses_a").collect();
        let order: Vec<&str> = a.iter().map(|r| r.role.as_str()).collect();
        assert_eq!(order[0], "user", "{order:?}");
        let u: Vec<&&Record> = a.iter().filter(|r| r.usage.is_some()).collect();
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].usage, Some(Usage { input: 13, output: 5, cache_read: 18, cache_write: 1, reasoning: 2 }));
        assert_eq!((u[0].model.as_str(), u[0].cwd.as_str(), u[0].id.as_str()), ("m-oc", "/w", "msg_a1"));
        assert!(a.iter().any(|r| r.kind == "tool_result" && r.text == "a b"));
        assert!(recs.iter().any(|r| r.session == "ses_b"));
    }

    #[test]
    fn opencode_discover_path_one_session_directory_imports_only_that_session() {
        let storage = tree("one");
        let recs = import_opencode(&storage.join("message/ses_b"));
        assert!(!recs.is_empty());
        assert!(recs.iter().all(|r| r.session == "ses_b"), "only ses_b");
        let recs = import_opencode(&storage.join("message/ses_a"));
        assert!(recs.iter().all(|r| r.session == "ses_a") && recs.iter().any(|r| r.usage.is_some()));
    }
}
