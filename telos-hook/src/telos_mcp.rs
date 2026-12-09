//! `telos-mcp` — the one MCP surface per agent session (Orca item 187).
//!
//! One front process, no async runtime, nothing loaded at start. It serves:
//!
//! * the telos harness tools in-process (`harness_state|generate|phase|verify|authorize`), the same `HarnessServer`
//!   that `telos-hook harness-mcp` serves;
//! * the conduit session tools (`sessions_list`, `sessions_timeline`, `session_get`, `usage_summary`,
//!   `events_summary`), forwarded to `conduit-sessions serve`, which opens its store per call;
//! * the webfold search tools (`webfold_folder_search`, `webfold_index_file_search`, `webfold_index_stats`),
//!   forwarded to `webfold-mcp` after a path policy check. `webfold_index_update` is NOT forwarded: it needs a `seed_url` (a crawl), and no crawl or download runs on the workstation.
//!
//! A forwarded server is spawned on the first call that needs it, never at `initialize` or `tools/list` (the tool
//! schemas below are static), so an idle session costs only this process. This replaces `memoryfold-mcp`, which replayed
//! its whole kvlog into RAM per session.
//!
//! Environment: `TELOS_MCP_SESSIONS_BIN` (default `conduit-sessions`) and `TELOS_MCP_WEBFOLD_BIN` (default
//! `webfold-mcp`) name the child programs; both are resolved through `PATH`. Children inherit this process's whole
//! environment (nothing is added or removed). Each child is driven by one `Mutex`, so calls to the same child are
//! serialised: a slow call blocks the next one to that child. Every forwarded tool is read-only, so a call that times
//! out (120 s) drops the child (the next call starts a fresh one) without leaving a half-written store.

#[path = "memory_tools.rs"]
mod memory_tools;

use std::collections::BTreeMap;
use std::sync::Mutex;

use conduit_mcp::client::{McpTransport, StdioSession, StdioSpec};
use conduit_mcp::{serve_stdio, CallError, Describe, Handler, ServerInfo, Tool, ToolResult};
use serde_json::{json, Map, Value};
use telos_hook::harness::mcp::HarnessServer;

/// Which child owns a forwarded tool.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Child {
    Sessions,
    Webfold,
}

/// The static tool table for the forwarded tools: (child, name, description, JSON Schema properties, required).
fn forwarded() -> Vec<(Child, Tool)> {
    let filters = json!({
        "project": {"type": "string", "description": "Working-directory prefix, or the project tag."},
        "source": {"type": "string", "description": "pi | claude-code | opencode | codex"},
        "since": {"type": "string", "description": "RFC 3339 time or YYYY-MM-DD; keep records active at or after it."},
        "org": {"type": "string"}, "fleet": {"type": "string"}, "device": {"type": "string"},
        "key_id": {"type": "string", "description": "An API key IDENTIFIER, never the key."},
    });
    let with = |extra: Value| {
        let mut p = filters.as_object().cloned().unwrap_or_default();
        p.extend(extra.as_object().cloned().unwrap_or_default());
        Value::Object(p)
    };
    let limit = json!({"limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 50}});
    let top = |d: u64| json!({"type": "integer", "minimum": 1, "maximum": 1000, "default": d});
    vec![
        (Child::Sessions, Tool::new("sessions_list", "List recorded agent sessions, newest activity first: source, project, branch, model, token usage, estimated cost, checkpoints and +/- lines.",
            json!({"type": "object", "properties": with(limit.clone()), "additionalProperties": false}))),
        (Child::Sessions, Tool::new("sessions_timeline", "The Timeline: sessions grouped by UTC day, newest day first, each day with token and cost totals.",
            json!({"type": "object", "properties": with(limit), "additionalProperties": false}))),
        (Child::Sessions, Tool::new("session_get", "One recorded session in full (models, files touched, usage by model/day, cost) with its checkpoints.",
            json!({"type": "object", "properties": {"id": {"type": "string", "description": "`{source}:{session}` from sessions_list"}}, "required": ["id"], "additionalProperties": false}))),
        (Child::Sessions, Tool::new("usage_summary", "Token usage and ESTIMATED cost, grouped by day, model, source, project, org, fleet, device or key_id.",
            json!({"type": "object", "properties": with(json!({"group_by": {"type": "string", "enum": ["day", "model", "source", "project", "org", "fleet", "device", "key_id"], "default": "day"}})), "additionalProperties": false}))),
        (Child::Sessions, Tool::new("events_summary", "Roll up OTel-shaped events by key_id, org, fleet, device, project, agent, name, tool, model or day: count, errors, duration p50/p95, usage, cost.",
            json!({"type": "object", "properties": with(json!({"group_by": {"type": "string", "default": "day"}})), "additionalProperties": false}))),
        (Child::Webfold, Tool::new("webfold_folder_search", "Ranked passage search (BM25) over a local folder: returns path:first-last line ranges with a snippet, a bounded read (skips .git, target, node_modules and symlinks; files over 1 MiB are not read). Point it at agent transcript roots to answer 'what did we decide about X'; it returns matching passages, not turn objects.",
            json!({"type": "object", "properties": {
                "dir": {"type": "string"}, "query": {"type": "string"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 10},
                "semantic": {"type": "boolean", "default": false},
                "regex": {"type": "boolean", "default": false}}, "required": ["dir", "query"]}))),
        (Child::Webfold, Tool::new("webfold_index_file_search", "Search a serialized Webfold index JSONL artifact without recrawling.",
            json!({"type": "object", "properties": {"path": {"type": "string"}, "query": {"type": "string"}, "top": top(10)}, "required": ["path", "query"]}))),
        (Child::Webfold, Tool::new("webfold_index_stats", "Inspect a persistent Webfold index JSONL artifact.",
            json!({"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}))),
    ]
}

/// A child server spawned on first use and kept for the life of this process.
struct Lazy {
    env_var: &'static str,
    default_bin: &'static str,
    args: &'static [&'static str],
    session: Mutex<Option<StdioSession>>,
}

impl Lazy {
    const fn new(env_var: &'static str, default_bin: &'static str, args: &'static [&'static str]) -> Self {
        Self { env_var, default_bin, args, session: Mutex::new(None) }
    }

    fn spec(&self) -> StdioSpec {
        let command = std::env::var(self.env_var)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| self.default_bin.to_string());
        StdioSpec {
            name: self.default_bin.to_string(),
            command: Some(command),
            args: self.args.iter().map(|a| a.to_string()).collect(),
            env: BTreeMap::new(),
            cwd: None,
            url: None,
            token: None,
            headers: BTreeMap::new(),
            timeout_ms: 120_000,
        }
    }

    fn call(&self, tool: &str, arguments: &Value, post: &dyn Fn(String) -> String) -> ToolResult {
        let mut guard = match self.session.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        if guard.is_none() {
            let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("/"));
            match StdioSession::spawn(&self.spec(), &cwd) {
                Ok(mut s) => match s.initialize() {
                    Ok(_) => *guard = Some(s),
                    Err(e) => return ToolResult::error(format!("{}: initialize failed: {e}", self.default_bin)),
                },
                Err(e) => return ToolResult::error(format!("{}: cannot start: {e}", self.default_bin)),
            }
        }
        let Some(session) = guard.as_mut() else {
            return ToolResult::error(format!("{}: no session", self.default_bin));
        };
        match session.call_tool(tool, arguments) {
            Ok(outcome) if outcome.is_error => ToolResult::error(outcome.render()),
            Ok(outcome) => ToolResult::text(post(outcome.render())),
            Err(e) => {
                // A dead or wedged child is dropped so the next call starts a fresh one.
                *guard = None;
                ToolResult::error(format!("{}: {e}", self.default_bin))
            }
        }
    }
}

/// Which paths `webfold_folder_search(dir)`, `webfold_index_file_search(path)` and `webfold_index_stats(path)` may read.
/// The path is resolved (`~`, relative to the working directory, symlinks, `..`) and must lie under an allow root and
/// outside the deny list. It does NOT inspect what an allowed directory contains: webfold searches the files in it.
mod path_policy {
    use std::path::{Path, PathBuf};

    pub struct Policy {
        pub home: PathBuf,
        pub allow_roots: Vec<PathBuf>,
    }

    /// Home-relative trees that are never searched: keys, cloud credentials, and agent session transcripts (those are
    /// read through the session tools, not by folder search).
    const DENY_UNDER_HOME: &[&str] = &[".ssh", ".aws", ".gnupg", ".claude/projects"];

    fn canon(p: &Path) -> PathBuf {
        std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
    }

    impl Policy {
        /// `TELOS_MCP_ALLOW_ROOTS` (colon separated) or, by default, the working directory, `~/orca` and `~/projects`.
        pub fn from_env(cwd: &Path) -> Policy {
            let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
            let roots: Vec<PathBuf> = match std::env::var("TELOS_MCP_ALLOW_ROOTS").ok().filter(|v| !v.trim().is_empty()) {
                Some(list) => list.split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect(),
                None => vec![cwd.to_path_buf(), home.join("orca"), home.join("projects")],
            };
            Policy { home: canon(&home), allow_roots: roots.iter().map(|r| canon(r)).collect() }
        }

        /// The canonical path if it may be searched, else the sentence naming why not.
        pub fn check(&self, raw: &str, cwd: &Path) -> Result<PathBuf, String> {
            let expanded = match raw.strip_prefix("~/") {
                Some(rest) => self.home.join(rest),
                None => PathBuf::from(raw),
            };
            let abs = if expanded.is_absolute() { expanded } else { cwd.join(expanded) };
            let path = std::fs::canonicalize(&abs).map_err(|e| format!("cannot resolve {raw:?}: {e}"))?;
            for d in DENY_UNDER_HOME {
                if path.starts_with(self.home.join(d)) {
                    return Err(format!("{raw:?} is under ~/{d}, which telos-mcp never searches (keys, credentials and session transcripts)."));
                }
            }
            for c in path.components() {
                let name = c.as_os_str().to_string_lossy().to_ascii_lowercase();
                if secret_component(&name) {
                    return Err(format!("{raw:?} names a secret-looking path component ({name:?}); telos-mcp never searches it."));
                }
            }
            if self.allow_roots.iter().any(|r| path.starts_with(r)) {
                Ok(path)
            } else {
                Err(format!("{raw:?} is outside the allowed roots; set TELOS_MCP_ALLOW_ROOTS to widen them."))
            }
        }
    }

    /// A path component that marks a secret: `.env*`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `*credential*`, `*secret*`.
    pub fn secret_component(lower: &str) -> bool {
        lower.starts_with(".env")
            || lower.ends_with(".pem")
            || lower.ends_with(".key")
            || lower.ends_with(".p12")
            || lower.ends_with(".pfx")
            || lower.contains("credential")
            || lower.contains("secret")
    }

    impl Policy {
        /// Lexical deny for a path that webfold REPORTED (relative to the searched directory or absolute): a secret
        /// component, a `.ssh`/`.aws`/`.gnupg` component, or `.claude/projects`.
        fn lexical_denied(&self, raw: &str) -> bool {
            let expanded = match raw.strip_prefix("~/") {
                Some(rest) => self.home.join(rest),
                None => PathBuf::from(raw),
            };
            let comps: Vec<String> = expanded.components().map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase()).collect();
            comps.iter().any(|c| secret_component(c) || matches!(c.as_str(), ".ssh" | ".aws" | ".gnupg"))
                || comps.windows(2).any(|w| w[0] == ".claude" && w[1] == "projects")
        }

        /// Drop result lines whose path is on the deny list, with the continuation lines (indented snippets) that
        /// follow them, and say how many were dropped. A result line starts with `path:first-last` (webfold's folder
        /// search) or a bare path. After a denied result, following lines are dropped until the next line that starts with
        /// a path token (a token with `/` or `.`, optionally `:first-last`): indented AND unindented snippet lines.
        /// LIMIT: the check is on the reported NAME. A symlink with an innocent name that points at a secret, or a secret
        /// whose name looks harmless, is not recognised here (only the starting directory is canonicalised); a secret in
        /// the snippet of an allowed file is not caught either.
        pub fn drop_denied_results(&self, text: &str) -> String {
            let mut out = String::new();
            let mut dropped = 0usize;
            let mut dropping = false;
            for line in text.lines() {
                if line.starts_with(char::is_whitespace) {
                    if !dropping {
                        out.push_str(line);
                        out.push('\n');
                    }
                    continue;
                }
                let token = line.split_whitespace().next().unwrap_or("");
                let path = match token.rfind(':') {
                    Some(i) if token[i + 1..].chars().all(|c| c.is_ascii_digit() || c == '-') => &token[..i],
                    _ => token.trim_end_matches(':'),
                };
                let is_path = path.contains('/') || path.contains('.');
                if is_path && self.lexical_denied(path) {
                    dropping = true;
                    dropped += 1;
                } else if !is_path && dropping {
                    // an unindented snippet line that continues a denied result: dropped with it
                } else {
                    dropping = false;
                    out.push_str(line);
                    out.push('\n');
                }
            }
            if dropped > 0 {
                out.push_str(&format!("[telos-mcp: {dropped} result line(s) dropped: the path matched the secret deny list (.env*, *.pem, *.key, *credential*, *secret*, ~/.ssh, ~/.aws, ~/.gnupg, ~/.claude/projects)]\n"));
            }
            out
        }
    }
}

pub struct TelosMcp {
    harness: HarnessServer,
    sessions: Lazy,
    webfold: Lazy,
    policy: path_policy::Policy,
}

impl TelosMcp {
    pub fn new() -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("/"));
        Self::with_policy(path_policy::Policy::from_env(&cwd))
    }

    fn with_policy(policy: path_policy::Policy) -> Self {
        Self {
            harness: HarnessServer,
            sessions: Lazy::new("TELOS_MCP_SESSIONS_BIN", "conduit-sessions", &["serve"]),
            webfold: Lazy::new("TELOS_MCP_WEBFOLD_BIN", "webfold-mcp", &[]),
            policy,
        }
    }

    /// The argument that names a path for a webfold tool, checked against the path policy and replaced by its
    /// canonical form, so the child never sees an unresolved path.
    fn vet_path(&self, name: &str, args: &mut Value) -> Result<(), String> {
        let key = match name {
            "webfold_folder_search" => "dir",
            "webfold_index_file_search" | "webfold_index_stats" => "path",
            _ => return Ok(()),
        };
        let Some(raw) = args.get(key).and_then(Value::as_str) else { return Ok(()) };
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("/"));
        let canonical = self.policy.check(raw, &cwd)?;
        args[key] = Value::String(canonical.to_string_lossy().into_owned());
        Ok(())
    }
}

impl Describe for TelosMcp {
    fn info(&self) -> ServerInfo {
        let mut info = ServerInfo::new("telos-mcp", env!("CARGO_PKG_VERSION"));
        info.instructions = self.harness.info().instructions;
        info
    }

    fn tools(&self) -> Vec<Tool> {
        let mut tools = self.harness.tools();
        tools.extend(forwarded().into_iter().map(|(_, t)| t));
        tools.extend(memory_tools::specs());
        tools
    }
}

impl Handler for TelosMcp {
    fn call(&self, name: &str, arguments: Value) -> Result<ToolResult, CallError> {
        if memory_tools::is_memory_tool(name) {
            return Ok(memory_tools::call(name, &arguments));
        }
        if let Some((child, _)) = forwarded().into_iter().find(|(_, t)| t.name == name) {
            let mut args: Value = Value::Object(arguments.as_object().cloned().unwrap_or_else(Map::new));
            return Ok(match child {
                Child::Sessions => self.sessions.call(name, &args, &|s| s),
                Child::Webfold => match self.vet_path(name, &mut args) {
                    Ok(()) => self.webfold.call(name, &args, &|s| self.policy.drop_denied_results(&s)),
                    Err(why) => ToolResult::error(format!("refused: {why}")),
                },
            });
        }
        self.harness.call(name, arguments)
    }
}

fn main() -> std::process::ExitCode {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    match serve_stdio(&TelosMcp::new(), stdin.lock(), &mut out) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("telos-mcp: stdio: {e}");
            std::process::ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use conduit_mcp::{handle_line, LATEST_PROTOCOL};

    fn rpc(server: &TelosMcp, req: Value) -> Value {
        serde_json::from_str(&handle_line(server, &req.to_string()).expect("a response")).expect("json")
    }

    fn names(server: &TelosMcp) -> Vec<String> {
        let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":LATEST_PROTOCOL,"capabilities":{},"clientInfo":{"name":"t","version":"0"}}});
        let _ = rpc(server, init);
        let r = rpc(server, json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
        r["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn lists_harness_session_and_search_tools_without_spawning_a_child() {
        // A child that cannot exist: listing must not touch it.
        let server = TelosMcp::new();
        let n = names(&server);
        for want in [
            "harness_state", "harness_generate", "harness_phase", "harness_verify", "harness_authorize",
            "sessions_list", "sessions_timeline", "session_get", "usage_summary", "events_summary",
            "webfold_folder_search", "webfold_index_file_search", "webfold_index_stats",
            "memory_record", "memory_recall", "memory_forget",
        ] {
            assert!(n.iter().any(|x| x == want), "missing {want}: {n:?}");
        }
        assert!(server.sessions.session.lock().unwrap().is_none());
        assert!(server.webfold.session.lock().unwrap().is_none());
    }

    #[test]
    fn a_forwarded_tool_whose_child_is_missing_is_a_tool_error_not_a_crash() {
        std::env::set_var("TELOS_MCP_SESSIONS_BIN", "/nonexistent/telos-mcp-test-child");
        let server = TelosMcp::new();
        let r = rpc(&server, json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"sessions_list","arguments":{}}}));
        assert_eq!(r["result"]["isError"], json!(true), "{r}");
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("cannot start"));
    }

    #[test]
    fn an_unknown_tool_is_a_protocol_error() {
        let server = TelosMcp::new();
        let r = rpc(&server, json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"claim_add","arguments":{}}}));
        assert!(r.get("error").is_some(), "{r}");
    }

    // ---- review fixes (#82 F1/F2) ----

    fn policy_in(home: &std::path::Path, roots: &[&std::path::Path]) -> path_policy::Policy {
        path_policy::Policy {
            home: std::fs::canonicalize(home).unwrap(),
            allow_roots: roots.iter().map(|r| std::fs::canonicalize(r).unwrap()).collect(),
        }
    }

    #[test]
    fn f2_the_path_policy_allows_roots_and_refuses_secrets_transcripts_and_escapes() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let proj = home.join("proj");
        for sub in ["proj/src", ".ssh", ".aws", ".gnupg", ".claude/projects/p", "proj/secrets", "proj/.envs", "outside"] {
            std::fs::create_dir_all(if sub == "outside" { d.path().join(sub) } else { home.join(sub) }).unwrap();
        }
        for f in ["proj/server.pem", "proj/my_credentials.json", "proj/id.key", "proj/.env.local"] {
            std::fs::write(home.join(f), "x").unwrap();
        }
        std::os::unix::fs::symlink(d.path().join("outside"), proj.join("link")).unwrap();
        // the allow root contains the whole home so the deny list is what decides inside it
        let p = policy_in(&home, &[&home]);
        let cwd = proj.clone();
        assert!(p.check(proj.join("src").to_str().unwrap(), &cwd).is_ok());
        assert!(p.check("src", &cwd).is_ok(), "relative to the working directory");
        for bad in [".ssh", ".aws", ".gnupg", ".claude/projects", ".claude/projects/p", "proj/secrets", "proj/.envs", "proj/server.pem", "proj/my_credentials.json", "proj/id.key", "proj/.env.local"] {
            let e = p.check(home.join(bad).to_str().unwrap(), &cwd).unwrap_err();
            assert!(e.contains("never searches"), "{bad}: {e}");
        }
        let p2 = policy_in(&home, &[&proj]);
        assert!(p2.check(d.path().join("outside").to_str().unwrap(), &cwd).unwrap_err().contains("outside the allowed roots"));
        assert!(p2.check("link", &cwd).unwrap_err().contains("outside the allowed roots"), "a symlink out of the root is resolved first");
        assert!(p2.check("../../outside", &cwd).is_err(), ".. traversal");
        assert!(p2.check("/etc", &cwd).is_err());
        assert!(p2.check("nonexistent", &cwd).unwrap_err().contains("cannot resolve"));
    }

    #[test]
    fn f2_a_refused_path_never_reaches_the_child_and_index_update_is_not_offered() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        // a child that would fail loudly if it were ever started
        std::env::set_var("TELOS_MCP_WEBFOLD_BIN", "/nonexistent/webfold-must-not-start");
        let server = TelosMcp::with_policy(policy_in(&root, &[&root]));
        for (tool, key) in [("webfold_folder_search", "dir"), ("webfold_index_file_search", "path"), ("webfold_index_stats", "path")] {
            let r = rpc(&server, json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":tool,"arguments":{key:"/etc","query":"x"}}}));
            assert_eq!(r["result"]["isError"], json!(true), "{tool}: {r}");
            let text = r["result"]["content"][0]["text"].as_str().unwrap();
            assert!(text.starts_with("refused:") && text.contains("outside the allowed roots"), "{text}");
        }
        assert!(server.webfold.session.lock().unwrap().is_none());
        let r = rpc(&server, json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"webfold_index_update","arguments":{"path":"x","seed_url":"https://example.org"}}}));
        assert!(r.get("error").is_some(), "no crawl is forwarded: {r}");
        assert!(!names(&server).iter().any(|n| n == "webfold_index_update"));
    }

    // ---- re-check residual R4: results are filtered too ----

    #[test]
    fn r4_denied_paths_are_dropped_from_results_with_a_count() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let p = policy_in(&home, &[&home]);
        let raw = "proj/.env:3-5 API_KEY=abc\n  KEY=abc snippet\nAPI_KEY=abc\nunindented continuation line\nproj/src/lib.rs:10-12 fn main\n  fn ok\n\
                   /home/u/.ssh/id_rsa:1-2 x\nserver.pem:1-1 y\nconfig/credentials.json:1-1 z\nsecrets/a.txt:1 q\n  more secret text\n\
                   ~/.claude/projects/p/t.jsonl:9-9 transcript\nREADME.md:1-2 hello\n";
        let out = p.drop_denied_results(raw);
        assert!(out.contains("proj/src/lib.rs:10-12 fn main") && out.contains("  fn ok") && out.contains("README.md:1-2 hello"), "{out}");
        for gone in ["API_KEY", "KEY=abc", "unindented continuation", ".ssh", "server.pem", "credentials", "secrets/a.txt", "more secret text", "t.jsonl"] {
            assert!(!out.contains(gone) || out.contains("[telos-mcp:") && !out.lines().any(|l| l.contains(gone) && !l.starts_with("[telos-mcp:")), "{gone} leaked: {out}");
        }
        assert!(out.contains("[telos-mcp: 6 result line(s) dropped"), "{out}");
        assert_eq!(p.drop_denied_results("a/b.rs:1-2 x\n"), "a/b.rs:1-2 x\n", "nothing dropped, no note");
    }

    #[test]
    fn r4_end_to_end_a_proj_env_file_inside_an_allowed_root_never_reaches_the_model() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        std::fs::create_dir_all(root.join("proj/src")).unwrap();
        std::fs::write(root.join("proj/.env"), "API_KEY=abc").unwrap();
        // a stand-in for webfold-mcp that answers every tools/call with a canned result naming proj/.env
        let script = d.path().join("fake-webfold.sh");
        std::fs::write(&script, "#!/bin/sh\nwhile IFS= read -r line; do\n  id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n  case \"$line\" in\n    *'\"method\":\"initialize\"'*) printf '{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{\"tools\":{}},\"serverInfo\":{\"name\":\"fake\",\"version\":\"0\"}}}\\n' \"$id\";;\n    *'\"method\":\"tools/call\"'*) printf '{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"%s\"}]}}\\n' \"$id\" \"$FAKE_REPLY\";;\n  esac\ndone\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::env::set_var("TELOS_MCP_WEBFOLD_BIN", &script);
        std::env::set_var("FAKE_REPLY", "proj/.env:1-1 API_KEY=abc\\n  API_KEY=abc\\nproj/src/lib.rs:1-1 fn ok");
        let server = TelosMcp::with_policy(policy_in(&root, &[&root]));
        let r = rpc(&server, json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"webfold_folder_search","arguments":{"dir": root.join("proj").to_str().unwrap(),"query":"API_KEY"}}}));
        let text = r["result"]["content"][0]["text"].as_str().unwrap_or("").to_string();
        assert!(r["result"]["isError"] != json!(true), "{r}");
        assert!(text.contains("proj/src/lib.rs:1-1 fn ok"), "{text}");
        assert!(!text.contains("API_KEY") && !text.contains("proj/.env"), "the secret reached the model: {text}");
        assert!(text.contains("1 result line(s) dropped"), "{text}");
    }
}
