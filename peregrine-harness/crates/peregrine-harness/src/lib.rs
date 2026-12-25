//! `syndesi harness` — the constraint-harness engine, as a library.
//!
//! Extracted from `src/main.rs` (see that file's own header for WHY this
//! engine exists at all — the short version: `~/.local/bin/syndesi` used to
//! be a 501-byte fake shim that answered FRESH/ok to everything). This
//! split changes NOTHING about behavior: every `pub` item here is byte-for-
//! byte the same code that was already in `main.rs`, just made callable
//! without shelling out to the `syndesi` binary. `main.rs` is now a thin
//! CLI wrapper over this crate.
//!
//! **Known limitation, not fixed in this pass**: `cmd_generate`/`cmd_state`/
//! `cmd_verify`/`cmd_phase` still `println!`/`eprintln!` directly (that's
//! what the CLI needs, and preserving exact CLI output was the point of
//! this split) — a caller that wants the result WITHOUT console output
//! (e.g. `tim/verdict-companion`'s risk gate wanting a `Doc` back silently)
//! should use [`load`]/[`save`]/[`freshness`] directly instead of the
//! `cmd_*` functions, or a future pass should split "compute" from "print."
//!
//! Zero dependencies, unchanged from `main.rs` — see this crate's
//! `Cargo.toml` for why that's deliberate.

use std::collections::BTreeSet;
use std::env;
use std::fmt::Write as FmtWrite;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------- json ----

/// A JSON value. Small enough to own outright; see Cargo.toml on why not serde.
#[derive(Debug, Clone)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(kvs) => kvs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a.as_slice()),
            _ => None,
        }
    }
    fn as_u64(&self) -> Option<u64> {
        match self {
            Json::Num(n) => Some(*n as u64),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && (self.b[self.i] as char).is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn lit(&mut self, s: &str) -> Result<(), String> {
        if self.b[self.i..].starts_with(s.as_bytes()) {
            self.i += s.len();
            Ok(())
        } else {
            Err(format!("expected `{}` at byte {}", s, self.i))
        }
    }

    fn string(&mut self) -> Result<String, String> {
        // caller guarantees b[i] == '"'
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            match self.b[self.i] {
                b'"' => {
                    self.i += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.i += 1;
                    if self.i >= self.b.len() {
                        return Err("unterminated escape".into());
                    }
                    let c = self.b[self.i];
                    self.i += 1;
                    match c {
                        b'n' => out.push('\n'),
                        b't' => out.push('\t'),
                        b'r' => out.push('\r'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'u' => {
                            if self.i + 4 > self.b.len() {
                                return Err("short \\u escape".into());
                            }
                            let hex = std::str::from_utf8(&self.b[self.i..self.i + 4])
                                .map_err(|e| e.to_string())?;
                            let cp = u32::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
                            self.i += 4;
                            out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                        }
                        other => out.push(other as char),
                    }
                }
                _ => {
                    // Walk the whole UTF-8 sequence, not one byte.
                    let start = self.i;
                    let len = utf8_len(self.b[self.i]);
                    self.i += len;
                    if self.i > self.b.len() {
                        return Err("truncated utf-8".into());
                    }
                    out.push_str(
                        std::str::from_utf8(&self.b[start..self.i]).map_err(|e| e.to_string())?,
                    );
                }
            }
        }
        Err("unterminated string".into())
    }

    fn value(&mut self) -> Result<Json, String> {
        self.ws();
        if self.i >= self.b.len() {
            return Err("unexpected end of input".into());
        }
        match self.b[self.i] {
            b'{' => {
                self.i += 1;
                let mut kvs = Vec::new();
                loop {
                    self.ws();
                    if self.i >= self.b.len() {
                        return Err("unterminated object".into());
                    }
                    if self.b[self.i] == b'}' {
                        self.i += 1;
                        return Ok(Json::Obj(kvs));
                    }
                    if self.b[self.i] == b',' {
                        self.i += 1;
                        continue;
                    }
                    if self.b[self.i] != b'"' {
                        return Err(format!("expected key at byte {}", self.i));
                    }
                    let k = self.string()?;
                    self.ws();
                    self.lit(":")?;
                    let v = self.value()?;
                    kvs.push((k, v));
                }
            }
            b'[' => {
                self.i += 1;
                let mut items = Vec::new();
                loop {
                    self.ws();
                    if self.i >= self.b.len() {
                        return Err("unterminated array".into());
                    }
                    if self.b[self.i] == b']' {
                        self.i += 1;
                        return Ok(Json::Arr(items));
                    }
                    if self.b[self.i] == b',' {
                        self.i += 1;
                        continue;
                    }
                    items.push(self.value()?);
                }
            }
            b'"' => Ok(Json::Str(self.string()?)),
            b't' => {
                self.lit("true")?;
                Ok(Json::Bool(true))
            }
            b'f' => {
                self.lit("false")?;
                Ok(Json::Bool(false))
            }
            b'n' => {
                self.lit("null")?;
                Ok(Json::Null)
            }
            _ => {
                let start = self.i;
                while self.i < self.b.len()
                    && matches!(
                        self.b[self.i],
                        b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
                    )
                {
                    self.i += 1;
                }
                let s = std::str::from_utf8(&self.b[start..self.i]).map_err(|e| e.to_string())?;
                s.parse::<f64>()
                    .map(Json::Num)
                    .map_err(|e| format!("bad number `{}`: {}", s, e))
            }
        }
    }
}

fn utf8_len(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first >> 5 == 0b110 {
        2
    } else if first >> 4 == 0b1110 {
        3
    } else {
        4
    }
}

fn json_parse(s: &str) -> Result<Json, String> {
    let mut p = Parser {
        b: s.as_bytes(),
        i: 0,
    };
    p.value()
}

fn json_escape(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn json_write(v: &Json, indent: usize, out: &mut String) {
    let pad = "  ".repeat(indent);
    let pad1 = "  ".repeat(indent + 1);
    match v {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Num(n) => {
            if n.fract() == 0.0 && n.abs() < 9e15 {
                let _ = write!(out, "{}", *n as i64);
            } else {
                let _ = write!(out, "{}", n);
            }
        }
        Json::Str(s) => json_escape(s, out),
        Json::Arr(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (idx, it) in items.iter().enumerate() {
                out.push_str(&pad1);
                json_write(it, indent + 1, out);
                if idx + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&pad);
            out.push(']');
        }
        Json::Obj(kvs) => {
            if kvs.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (idx, (k, val)) in kvs.iter().enumerate() {
                out.push_str(&pad1);
                json_escape(k, out);
                out.push_str(": ");
                json_write(val, indent + 1, out);
                if idx + 1 < kvs.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&pad);
            out.push('}');
        }
    }
}

// ---------------------------------------------------------------- hash ----

/// FNV-1a 64. Chosen to match the 16-hex-char digests the previous engine wrote.
/// Not cryptographic — this detects drift in a local file, nothing adversarial.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn hex16(v: u64) -> String {
    format!("{:016x}", v)
}

// ----------------------------------------------------------- the model ----

#[derive(Debug, Clone)]
pub struct Constraint {
    pub id: String,
    pub rank: u8,
    pub source: String,
    pub text: String,
    pub check: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Step {
    pub id: String,
    pub title: String,
    pub cmd: String,
    pub blocking: bool,
}

#[derive(Debug, Clone)]
pub struct Doc {
    pub task: String,
    pub repo_root: String,
    pub created_by: String,
    pub phase: String,
    pub constraints: Vec<Constraint>,
    pub steps: Vec<Step>,
    pub created_unix: u64,
    pub task_hash: String,
    pub sources: Vec<(String, String)>,
}

/// Paths whose contents define the constraint set. Recorded with their hashes so
/// `state` can answer FRESH vs STALE without being told the task again: if any of
/// these drifted since generation, the compiled constraints no longer reflect them.
fn source_files(repo: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(home) = env::var_os("HOME") {
        let home = PathBuf::from(home);
        v.push(home.join(".config/opencode/AGENTS.md"));
        v.push(home.join(".claude/CLAUDE.md"));
    }
    v.push(repo.join("AGENTS.md"));
    v.push(repo.join("CLAUDE.md"));
    v.retain(|p| p.is_file());
    v
}

const FLOOR: &[&str] = &[
    ".env",
    ".pem",
    ".key",
    ".p12",
    ".pfx",
    "credentials",
    "secrets/",
    ".ssh/",
    ".aws/",
    ".gnupg/",
    ".git/",
    ".claude/",
    ".agents/",
    ".config/opencode",
];

fn floor_constraints() -> Vec<Constraint> {
    FLOOR
        .iter()
        .map(|pat| Constraint {
            id: "FLOOR".to_string(),
            rank: 0,
            source: "machine floor".to_string(),
            text: format!("Never edit/write anything whose path contains `{}`", pat),
            check: Some(format!("path:{}", pat.trim_end_matches('/'))),
        })
        .collect()
}

/// Rank a directive line. Absent any of these markers the line is prose, not a
/// constraint, and is dropped — a constraint list padded with narration is how
/// C-ids stop being cited.
fn rank_of(line: &str) -> Option<u8> {
    let l = line.to_lowercase();
    if l.contains("never") || l.contains("must not") || l.contains("forbidden") {
        Some(0)
    } else if l.contains("must ") || l.contains("always ") {
        Some(1)
    } else if l.contains("do not") || l.contains("don't") || l.contains("avoid ") {
        Some(2)
    } else {
        None
    }
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_constraints(
    path: &Path,
    next_id: &mut u32,
    seen: &mut BTreeSet<String>,
) -> Vec<Constraint> {
    let body = match fs::read_to_string(path) {
        Ok(b) => b,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    let mut in_fence = false;
    for raw in body.lines() {
        let line = raw.trim();
        if line.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || line.len() < 12 {
            continue;
        }
        let Some(rank) = rank_of(line) else { continue };
        let mut text = collapse_ws(line.trim_start_matches(['-', '*', '#', '>', ' ']));
        if text.len() > 200 {
            let cut = text
                .char_indices()
                .take_while(|(i, _)| *i < 197)
                .last()
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0);
            text.truncate(cut);
            text.push_str("...");
        }
        if text.is_empty() || !seen.insert(text.clone()) {
            continue;
        }
        out.push(Constraint {
            id: format!("C{}", *next_id),
            rank,
            source: path.display().to_string(),
            text,
            check: None,
        });
        *next_id += 1;
    }
    out
}

/// Verification steps are only emitted when there is something real to run at the
/// repo root. A monorepo root with no manifest yields zero steps — and `verify`
/// then says so rather than inventing a pass, which is precisely the failure this
/// engine replaces.
fn default_steps(repo: &Path) -> Vec<Step> {
    let mut steps = Vec::new();
    if repo.join("Cargo.toml").is_file() {
        steps.push(Step {
            id: "V1".into(),
            title: "rustfmt clean".into(),
            cmd: "cargo fmt --all -- --check".into(),
            blocking: false,
        });
        steps.push(Step {
            id: "V2".into(),
            title: "clippy clean".into(),
            cmd: "cargo clippy --all-targets -- -D warnings".into(),
            blocking: false,
        });
        steps.push(Step {
            id: "V3".into(),
            title: "tests pass".into(),
            cmd: "cargo test --quiet".into(),
            blocking: true,
        });
    } else if repo.join("package.json").is_file() {
        // Only emit a step for a script that actually exists. A blocking step that
        // fails because the script was never defined is worse than no step at all:
        // it reports red forever and deadlocks the loop on a fiction. (Caught by
        // this engine's own first `verify` run against a monorepo root whose
        // package.json defines neither `lint` nor `test`.)
        let mgr = if repo.join("bun.lock").is_file() || repo.join("bun.lockb").is_file() {
            "bun run"
        } else {
            "npm run"
        };
        let scripts: BTreeSet<String> = fs::read_to_string(repo.join("package.json"))
            .ok()
            .and_then(|b| json_parse(&b).ok())
            .and_then(|j| match j.get("scripts") {
                Some(Json::Obj(kvs)) => Some(kvs.iter().map(|(k, _)| k.clone()).collect()),
                _ => None,
            })
            .unwrap_or_default();
        let mut n = 1;
        for (name, blocking) in [("lint", false), ("test", true)] {
            if scripts.contains(name) {
                steps.push(Step {
                    id: format!("V{}", n),
                    title: format!("{} clean", name),
                    cmd: format!("{} {}", mgr, name),
                    blocking,
                });
                n += 1;
            }
        }
    }
    steps
}

fn doc_to_json(d: &Doc) -> Json {
    Json::Obj(vec![
        ("task".into(), Json::Str(d.task.clone())),
        ("repo_root".into(), Json::Str(d.repo_root.clone())),
        ("created_by".into(), Json::Str(d.created_by.clone())),
        ("phase".into(), Json::Str(d.phase.clone())),
        (
            "constraints".into(),
            Json::Arr(
                d.constraints
                    .iter()
                    .map(|c| {
                        Json::Obj(vec![
                            ("id".into(), Json::Str(c.id.clone())),
                            ("rank".into(), Json::Num(c.rank as f64)),
                            ("source".into(), Json::Str(c.source.clone())),
                            ("text".into(), Json::Str(c.text.clone())),
                            (
                                "check".into(),
                                match &c.check {
                                    Some(s) => Json::Str(s.clone()),
                                    None => Json::Null,
                                },
                            ),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "steps".into(),
            Json::Arr(
                d.steps
                    .iter()
                    .map(|s| {
                        Json::Obj(vec![
                            ("id".into(), Json::Str(s.id.clone())),
                            ("title".into(), Json::Str(s.title.clone())),
                            ("cmd".into(), Json::Str(s.cmd.clone())),
                            ("blocking".into(), Json::Bool(s.blocking)),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("created_unix".into(), Json::Num(d.created_unix as f64)),
        ("task_hash".into(), Json::Str(d.task_hash.clone())),
        (
            "sources".into(),
            Json::Arr(
                d.sources
                    .iter()
                    .map(|(p, h)| {
                        Json::Obj(vec![
                            ("path".into(), Json::Str(p.clone())),
                            ("hash".into(), Json::Str(h.clone())),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

fn doc_from_json(j: &Json) -> Result<Doc, String> {
    let s = |k: &str| j.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let constraints = j
        .get("constraints")
        .and_then(|v| v.as_arr())
        .unwrap_or(&[])
        .iter()
        .map(|c| Constraint {
            id: c
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("?")
                .to_string(),
            rank: c.get("rank").and_then(|v| v.as_u64()).unwrap_or(2) as u8,
            source: c
                .get("source")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            text: c
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            check: c
                .get("check")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        })
        .collect();
    let steps = j
        .get("steps")
        .and_then(|v| v.as_arr())
        .unwrap_or(&[])
        .iter()
        .map(|s| Step {
            id: s
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("?")
                .to_string(),
            title: s
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            cmd: s
                .get("cmd")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            blocking: s.get("blocking").and_then(|v| v.as_bool()).unwrap_or(true),
        })
        .collect();
    let sources = j
        .get("sources")
        .and_then(|v| v.as_arr())
        .unwrap_or(&[])
        .iter()
        .filter_map(|e| {
            Some((
                e.get("path")?.as_str()?.to_string(),
                e.get("hash")?.as_str()?.to_string(),
            ))
        })
        .collect();
    Ok(Doc {
        task: s("task"),
        repo_root: s("repo_root"),
        created_by: s("created_by"),
        phase: s("phase"),
        constraints,
        steps,
        created_unix: j.get("created_unix").and_then(|v| v.as_u64()).unwrap_or(0),
        task_hash: s("task_hash"),
        sources,
    })
}

/// Render a `Doc` as the same Markdown written to `HARNESS.md`.
pub fn render_md(d: &Doc) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Harness — {}\n", d.task);
    let _ = writeln!(out, "repo: {} · phase: {}\n", d.repo_root, d.phase);
    let _ = writeln!(out, "status: **{}**\n", freshness(d).label());
    let _ = writeln!(
        out,
        "## Constraints (numbered, prioritized — rank 0 is a refusal)\n"
    );
    let mut ordered: Vec<&Constraint> = d.constraints.iter().collect();
    ordered.sort_by_key(|c| c.rank);
    for c in ordered {
        let _ = writeln!(
            out,
            "- **{}** (rank {}) [{}] {}",
            c.id, c.rank, c.source, c.text
        );
    }
    let _ = writeln!(out, "\n## Verification steps\n");
    if d.steps.is_empty() {
        let _ = writeln!(
            out,
            "_No executable steps were derived for this repo root (no Cargo.toml or\
             package.json). `verify` will report that nothing was verified — it will\
             not report a pass._"
        );
    } else {
        for s in &d.steps {
            let _ = writeln!(
                out,
                "- **{}** [{}] {} — `{}`",
                s.id,
                if s.blocking { "blocking" } else { "advisory" },
                s.title,
                s.cmd
            );
        }
    }
    out
}

// ------------------------------------------------------------ freshness ----

#[derive(Debug, Clone)]
pub enum Fresh {
    Fresh,
    Stale(String),
}

impl Fresh {
    pub fn label(&self) -> &str {
        match self {
            Fresh::Fresh => "FRESH",
            Fresh::Stale(_) => "STALE",
        }
    }
}

pub fn freshness(d: &Doc) -> Fresh {
    for (path, recorded) in &d.sources {
        match fs::read(path) {
            Ok(bytes) => {
                let now = hex16(fnv1a64(&bytes));
                if &now != recorded {
                    return Fresh::Stale(format!("{} changed since generation", path));
                }
            }
            Err(_) => return Fresh::Stale(format!("{} is no longer readable", path)),
        }
    }
    Fresh::Fresh
}

// -------------------------------------------------------------- driver ----

pub fn harness_dir(repo: &Path) -> PathBuf {
    repo.join(".harness")
}

pub fn load(repo: &Path) -> Result<Option<Doc>, String> {
    let p = harness_dir(repo).join("harness.json");
    if !p.is_file() {
        return Ok(None);
    }
    let body = fs::read_to_string(&p).map_err(|e| format!("{}: {}", p.display(), e))?;
    let j = json_parse(&body).map_err(|e| format!("{}: {}", p.display(), e))?;
    doc_from_json(&j).map(Some)
}

pub fn save(repo: &Path, d: &Doc) -> Result<(), String> {
    let dir = harness_dir(repo);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {}", dir.display(), e))?;
    let mut body = String::new();
    json_write(&doc_to_json(d), 0, &mut body);
    body.push('\n');
    fs::write(dir.join("harness.json"), body).map_err(|e| e.to_string())?;
    fs::write(dir.join("HARNESS.md"), render_md(d)).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn cmd_generate(repo: &Path, task: &str) -> Result<(), String> {
    if task.trim().is_empty() {
        return Err(
            "generate needs a task description: syndesi harness generate \"<task>\"".into(),
        );
    }
    let mut constraints = floor_constraints();
    let mut next_id = 1u32;
    let mut seen = BTreeSet::new();
    let mut sources = Vec::new();
    for path in source_files(repo) {
        constraints.extend(extract_constraints(&path, &mut next_id, &mut seen));
        if let Ok(bytes) = fs::read(&path) {
            sources.push((path.display().to_string(), hex16(fnv1a64(&bytes))));
        }
    }
    let doc = Doc {
        task: task.to_string(),
        repo_root: repo.display().to_string(),
        created_by: "syndesi harness".to_string(),
        phase: "Planning".to_string(),
        constraints,
        steps: default_steps(repo),
        created_unix: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        task_hash: hex16(fnv1a64(task.as_bytes())),
        sources,
    };
    save(repo, &doc)?;
    println!(
        "harness written: {} constraints · {} steps → {}",
        doc.constraints.len(),
        doc.steps.len(),
        harness_dir(repo).join("harness.json").display()
    );
    if doc.steps.is_empty() {
        println!(
            "note: no executable verification steps for this repo root — `verify` will\n\
             report that nothing was verified, not a pass."
        );
    }
    Ok(())
}

pub fn cmd_state(repo: &Path) -> Result<i32, String> {
    let Some(doc) = load(repo)? else {
        println!("no harness for {}", repo.display());
        return Ok(1);
    };
    let f = freshness(&doc);
    println!("phase: {}", doc.phase);
    println!("task: {}", doc.task);
    println!(
        "constraints: {} · steps: {}",
        doc.constraints.len(),
        doc.steps.len()
    );
    match &f {
        Fresh::Fresh => {
            println!("status: FRESH");
            Ok(0)
        }
        Fresh::Stale(why) => {
            println!("status: STALE ({})", why);
            Ok(1)
        }
    }
}

pub fn cmd_verify(repo: &Path) -> Result<i32, String> {
    let Some(doc) = load(repo)? else {
        println!("no harness for {}", repo.display());
        return Ok(2);
    };
    if doc.steps.is_empty() {
        // The shim printed "verify: 6/6 ok" here, against zero steps.
        println!("verify: 0 steps defined — NOTHING WAS VERIFIED (this is not a pass)");
        return Ok(0);
    }
    let mut passed = 0usize;
    let mut blocking_failed = 0usize;
    for s in &doc.steps {
        let status = Command::new("sh")
            .arg("-c")
            .arg(&s.cmd)
            .current_dir(repo)
            .status();
        let ok = matches!(&status, Ok(st) if st.success());
        let tag = if ok {
            passed += 1;
            "ok"
        } else if s.blocking {
            blocking_failed += 1;
            "FAILED (blocking)"
        } else {
            "failed (advisory)"
        };
        if let Err(e) = &status {
            println!("  {} {} — could not run: {}", s.id, s.title, e);
        } else {
            println!("  {} {} — {}", s.id, s.title, tag);
        }
    }
    println!("verify: {}/{} ok", passed, doc.steps.len());
    if blocking_failed > 0 {
        println!(
            "a blocking step is red — REPLAN, do not continue over it ({} failing)",
            blocking_failed
        );
        return Ok(2);
    }
    Ok(0)
}

pub fn cmd_phase(repo: &Path, label: &str) -> Result<(), String> {
    let Some(mut doc) = load(repo)? else {
        return Err(format!("no harness for {}", repo.display()));
    };
    doc.phase = label.to_string();
    save(repo, &doc)?;
    println!("phase: {}", label);
    Ok(())
}

pub fn usage() -> String {
    "\
syndesi harness <command>

  generate \"<task>\" [--repo <path>]   compile the constraint list for a task
  state               [--repo <path>]   phase/task/counts and FRESH|STALE
  verify              [--repo <path>]   run the verification steps, truthfully
  phase <label>       [--repo <path>]   set the current phase

This binary implements the `harness` family only. Anything else is an error,
never a silent success."
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_roundtrips_nested_and_escaped() {
        let src = r#"{"a":[1,2,{"b":"x\"y\n"}],"c":null,"d":true}"#;
        let v = json_parse(src).expect("parse");
        let mut out = String::new();
        json_write(&v, 0, &mut out);
        let again = json_parse(&out).expect("reparse");
        assert_eq!(again.get("a").unwrap().as_arr().unwrap().len(), 3);
        assert_eq!(
            again.get("a").unwrap().as_arr().unwrap()[2]
                .get("b")
                .unwrap()
                .as_str()
                .unwrap(),
            "x\"y\n"
        );
        assert!(again.get("d").unwrap().as_bool().unwrap());
    }

    #[test]
    fn json_handles_multibyte() {
        let v = json_parse(r#"{"k":"héllo — ok"}"#).expect("parse");
        assert_eq!(v.get("k").unwrap().as_str().unwrap(), "héllo — ok");
    }

    #[test]
    fn rank_prefers_refusals() {
        assert_eq!(rank_of("Never force-push to main"), Some(0));
        assert_eq!(rank_of("You MUST cite a C-id"), Some(1));
        assert_eq!(rank_of("Do not cycle through speculative fixes"), Some(2));
        assert_eq!(rank_of("This sentence is narration."), None);
    }

    #[test]
    fn doc_survives_a_roundtrip() {
        let d = Doc {
            task: "t".into(),
            repo_root: "/tmp/x".into(),
            created_by: "syndesi harness".into(),
            phase: "Planning".into(),
            constraints: floor_constraints(),
            steps: vec![Step {
                id: "V1".into(),
                title: "tests".into(),
                cmd: "cargo test".into(),
                blocking: true,
            }],
            created_unix: 42,
            task_hash: hex16(fnv1a64(b"t")),
            sources: vec![("/a".into(), "0".repeat(16))],
        };
        let mut s = String::new();
        json_write(&doc_to_json(&d), 0, &mut s);
        let back = doc_from_json(&json_parse(&s).unwrap()).unwrap();
        assert_eq!(back.task, "t");
        assert_eq!(back.constraints.len(), FLOOR.len());
        assert!(back.steps[0].blocking);
        assert_eq!(back.created_unix, 42);
    }

    #[test]
    fn missing_source_file_is_stale_not_fresh() {
        let d = Doc {
            task: "t".into(),
            repo_root: "/tmp/x".into(),
            created_by: "syndesi harness".into(),
            phase: "Planning".into(),
            constraints: vec![],
            steps: vec![],
            created_unix: 0,
            task_hash: String::new(),
            sources: vec![("/definitely/not/here.md".into(), "0".repeat(16))],
        };
        assert!(matches!(freshness(&d), Fresh::Stale(_)));
    }

    /// New test proving the lib split itself: a caller can build a `Doc`
    /// programmatically (no CLI, no subprocess) and round-trip it through
    /// `save`/`load` -- the actual "reusable dynamic harness helper" contract.
    #[test]
    fn a_library_caller_can_build_and_persist_a_doc_without_the_cli() {
        let tmp = std::env::temp_dir().join(format!("harness-lib-test-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let doc = Doc {
            task: "library caller task".into(),
            repo_root: tmp.display().to_string(),
            created_by: "verdict-companion".into(),
            phase: "Planning".into(),
            constraints: floor_constraints(),
            steps: vec![],
            created_unix: 1_800_000_000,
            task_hash: hex16(fnv1a64(b"library caller task")),
            sources: vec![],
        };
        save(&tmp, &doc).unwrap();
        let loaded = load(&tmp).unwrap().expect("doc was just saved");
        assert_eq!(loaded.task, "library caller task");
        assert!(matches!(freshness(&loaded), Fresh::Fresh));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
