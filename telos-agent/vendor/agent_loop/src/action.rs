//! action — the tool-call vocabulary and its native (filesystem/shell) executor.
//!
//! Moved close to verbatim from `syndesi/src/agent.rs`'s `pub mod coder`
//! (2026-09-21, TIM-SPEC.md T9) — this half of that module had **zero**
//! coupling to syndesi's TUI `State`, `Gate`, or `Guardrail` types already;
//! it was a self-contained action-definition + native-executor pair. Two
//! small seams were added, both because the original code called directly
//! into syndesi-specific helpers that don't belong in a reusable crate:
//!
//! - Image preview in `Read` (`is_image_path`/`describe` in the original)
//!   is now the [`ImagePreview`] trait, installed once via
//!   [`set_image_preview`]. A caller that never installs one gets the
//!   pre-existing safe default: every file is treated as non-image (the
//!   original behavior when `crate::meta::imageview` wasn't wired at all).
//! - `action_from_native`'s JSON string-field extraction used syndesi's
//!   `crate::meta::json::read_str_value` — a small, self-contained,
//!   zero-dependency scanner (no external crate, tolerant of the kind of
//!   partial/pretty-printed JSON model providers actually emit). Copied
//!   verbatim as [`read_str_value`] rather than reimplemented against
//!   `serde_json`, specifically to keep `action_from_native`'s parsing
//!   behavior byte-for-byte identical to what syndesi already shipped and
//!   has tests pinning (whitespace tolerance, `\uXXXX` escapes, etc).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Instant;

// Deadline-bounded shell execution lives in its own file: `action.rs` is at its
// size budget, and the spawn-gate / drain / reap invariants plus their gates are
// one self-contained concern. `#[path]` keeps `process_deadline` a child of this
// module, so it can use this module's `failed`/`bash_result`/`truncate`.
#[path = "process_deadline.rs"]
mod process_deadline;

// ═══════════════════════════════════════════════
// CodeAction — file and shell operations
// ═══════════════════════════════════════════════

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeAction {
    Read {
        paths: Vec<String>,
    },
    Write {
        path: String,
        content: String,
    },
    Edit {
        path: String,
        old_string: String,
        new_string: String,
    },
    Glob {
        pattern: String,
        root: String,
    },
    Grep {
        pattern: String,
        include: Option<String>,
        /// Where to search. Defaults to `.`, which is the caller's cwd.
        root: String,
    },
    Bash {
        command: String,
    },
    Think {
        thought: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolPermissionCategory {
    ReadOnly,
    RequiresApproval,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolSchemaParam {
    pub name: &'static str,
    pub param_type: &'static str,
    pub description: &'static str,
    pub required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolSchema {
    pub name: &'static str,
    pub description: &'static str,
    pub params: &'static [ToolSchemaParam],
    pub danger: ToolPermissionCategory,
}

const READ_PARAMS: &[ToolSchemaParam] = &[ToolSchemaParam {
    name: "paths",
    param_type: "array:string",
    description: "One or more paths to read",
    required: true,
}];

const WRITE_PARAMS: &[ToolSchemaParam] = &[
    ToolSchemaParam {
        name: "path",
        param_type: "string",
        description: "Path to write",
        required: true,
    },
    ToolSchemaParam {
        name: "content",
        param_type: "string",
        description: "Full file content to write",
        required: true,
    },
];

const EDIT_PARAMS: &[ToolSchemaParam] = &[
    ToolSchemaParam {
        name: "path",
        param_type: "string",
        description: "Path to edit",
        required: true,
    },
    ToolSchemaParam {
        name: "old_string",
        param_type: "string",
        description: "Exact text to replace",
        required: true,
    },
    ToolSchemaParam {
        name: "new_string",
        param_type: "string",
        description: "Replacement text",
        required: true,
    },
];

const GLOB_PARAMS: &[ToolSchemaParam] = &[
    ToolSchemaParam {
        name: "pattern",
        param_type: "string",
        description: "Glob pattern, e.g. *.rs or src/**/*.ts",
        required: true,
    },
    ToolSchemaParam {
        name: "root",
        param_type: "string",
        description: "Directory to search from (default .)",
        required: false,
    },
];

const GREP_PARAMS: &[ToolSchemaParam] = &[
    ToolSchemaParam {
        name: "pattern",
        param_type: "string",
        description: "Pattern to search for",
        required: true,
    },
    ToolSchemaParam {
        name: "include",
        param_type: "string",
        description: "Optional file extension filter, e.g. rs",
        required: false,
    },
    ToolSchemaParam {
        name: "root",
        param_type: "string",
        description: "Directory to search from (default .)",
        required: false,
    },
];

const BASH_PARAMS: &[ToolSchemaParam] = &[ToolSchemaParam {
    name: "command",
    param_type: "string",
    description: "The shell command to execute",
    required: true,
}];

const THINK_PARAMS: &[ToolSchemaParam] = &[ToolSchemaParam {
    name: "thought",
    param_type: "string",
    description: "The reasoning to record",
    required: true,
}];

const TOOL_SCHEMAS: &[ToolSchema] = &[
    ToolSchema {
        name: "read",
        description: "Read the contents of a file. Returns the text (images are described).",
        params: READ_PARAMS,
        danger: ToolPermissionCategory::ReadOnly,
    },
    ToolSchema {
        name: "write",
        description: "Write (create or overwrite) a file with the given content.",
        params: WRITE_PARAMS,
        danger: ToolPermissionCategory::RequiresApproval,
    },
    ToolSchema {
        name: "edit",
        description: "Replace an exact substring in a file with new text.",
        params: EDIT_PARAMS,
        danger: ToolPermissionCategory::RequiresApproval,
    },
    ToolSchema {
        name: "glob",
        description: "List files matching a glob pattern under a root directory.",
        params: GLOB_PARAMS,
        danger: ToolPermissionCategory::ReadOnly,
    },
    ToolSchema {
        name: "grep",
        description: "Search file contents for a regex/text pattern.",
        params: GREP_PARAMS,
        danger: ToolPermissionCategory::ReadOnly,
    },
    ToolSchema {
        name: "bash",
        description: "Run a shell command and return its output.",
        params: BASH_PARAMS,
        danger: ToolPermissionCategory::RequiresApproval,
    },
    ToolSchema {
        name: "think",
        description: "Record a private reasoning note. Does not affect the filesystem.",
        params: THINK_PARAMS,
        danger: ToolPermissionCategory::ReadOnly,
    },
];

pub struct ActionResult {
    pub ok: bool,
    pub data: String,
    pub error: Option<String>,
}

// ═══════════════════════════════════════════════
// Permissions — what the agent may do
// ═══════════════════════════════════════════════

pub struct Permissions {
    pub allowed_commands: Vec<String>,
    pub allowed_paths: Vec<String>,
    pub allowed_domains: Vec<String>,
}

impl Permissions {
    pub fn allow_all() -> Self {
        Self {
            allowed_commands: vec!["*".into()],
            allowed_paths: vec!["*".into()],
            allowed_domains: vec!["*".into()],
        }
    }

    pub fn allow_read_workspace() -> Self {
        Self {
            allowed_commands: Vec::new(),
            allowed_paths: vec![".".into()],
            allowed_domains: Vec::new(),
        }
    }

    fn allows_path(&self, path: &Path) -> bool {
        if self.allowed_paths.iter().any(|p| p == "*") {
            return true;
        }
        let Ok(cwd) = std::env::current_dir() else {
            return false;
        };
        let abs = absolutize(path, &cwd);
        self.allowed_paths.iter().any(|allowed| {
            let allowed_path = absolutize(Path::new(allowed), &cwd);
            abs.starts_with(allowed_path)
        })
    }

    fn allows_command(&self, command: &str) -> bool {
        if self.allowed_commands.iter().any(|c| c == "*") {
            return true;
        }
        let head = command.split_whitespace().next().unwrap_or("");
        !head.is_empty()
            && self
                .allowed_commands
                .iter()
                .any(|allowed| allowed == head || command.starts_with(allowed))
    }
}

// ═══════════════════════════════════════════════
// ImagePreview — the one syndesi-specific behavior pulled out as a seam
// ═══════════════════════════════════════════════

/// Describes image files during a `Read` instead of dumping raw bytes. A
/// text-only model can't see pixels, so a real implementation (syndesi's
/// `crate::meta::imageview`) returns dimensions + an ASCII preview.
pub trait ImagePreview: Send + Sync {
    fn is_image_path(&self, path: &str) -> bool;
    fn describe(&self, bytes: &[u8], max_w: u32, max_h: u32) -> Result<String, String>;
}

struct NoImagePreview;
impl ImagePreview for NoImagePreview {
    fn is_image_path(&self, _path: &str) -> bool {
        false
    }
    fn describe(&self, bytes: &[u8], _max_w: u32, _max_h: u32) -> Result<String, String> {
        Err(format!(
            "no image preview installed ({} bytes)",
            bytes.len()
        ))
    }
}

static NO_IMAGE_PREVIEW: NoImagePreview = NoImagePreview;
static IMAGE_PREVIEW: OnceLock<Box<dyn ImagePreview>> = OnceLock::new();

/// Install a real image-preview backend once, at process startup. Calling it
/// more than once is a no-op (the first install wins) — same one-shot shape
/// as this crate's other process-wide seams.
pub fn set_image_preview(backend: Box<dyn ImagePreview>) {
    let _ = IMAGE_PREVIEW.set(backend);
}

fn image_preview() -> &'static dyn ImagePreview {
    IMAGE_PREVIEW
        .get()
        .map(|b| b.as_ref())
        .unwrap_or(&NO_IMAGE_PREVIEW)
}

// ═══════════════════════════════════════════════
// ToolRunner — execute a code action
// ═══════════════════════════════════════════════

pub struct ToolRunner;

impl ToolRunner {
    pub fn run(action: &CodeAction) -> ActionResult {
        Self::run_with_permissions(action, &Permissions::allow_all())
    }

    pub fn run_with_permissions(action: &CodeAction, permissions: &Permissions) -> ActionResult {
        Self::run_with_deadline(action, permissions, None)
    }

    /// D12/D2 CAPABILITY SCAFFOLD — the deadline-aware twin of
    /// [`ToolRunner::run_with_permissions`]. `deadline` is the run's ABSOLUTE
    /// wall-clock bound: a shell exec is killed, together with its whole process
    /// group, at it. `None` keeps the historical unbounded behaviour, and
    /// non-shell actions ignore the bound.
    ///
    /// Scaffold only: Intent's `host::run_tool_once` funnel does not call this
    /// yet, so no integrated tool deadline exists until that wiring lands.
    pub fn run_with_deadline(
        action: &CodeAction,
        permissions: &Permissions,
        deadline: Option<Instant>,
    ) -> ActionResult {
        match action {
            CodeAction::Think { thought } => ActionResult {
                ok: true,
                data: thought.clone(),
                error: None,
            },
            CodeAction::Read { paths } => read_paths(paths, permissions),
            CodeAction::Write { path, content } => write_path(path, content, permissions),
            CodeAction::Edit {
                path,
                old_string,
                new_string,
            } => edit_path(path, old_string, new_string, permissions),
            CodeAction::Glob { pattern, root } => glob_paths(pattern, root, permissions),
            CodeAction::Grep {
                pattern,
                include,
                root,
            } => grep_paths(pattern, include, root, permissions),
            CodeAction::Bash { command } => bash(command, permissions, deadline),
        }
    }
}

pub fn tool_call_prompt() -> &'static str {
    concat!(
        "You have real tools: read, write, edit, glob, grep, bash, think. ",
        "These are NATIVE function-calls — invoke them directly through your ",
        "function-calling API to act on the filesystem; do not just describe them. ",
        "If (and only if) native function-calling is unavailable to you, you may ",
        "fall back to this text-block form, emitting ONE block and no other prose:\n",
        "<tool_call name=\"read\">\npath=src/main.rs\n</tool_call>\n",
        "Fallback fields: read path=... or paths=a,b; write path=... content=...; ",
        "edit path=... old=... new=...; glob root=. pattern=*.rs; ",
        "grep pattern=... include=rs; bash command=...; think thought=..."
    )
}

pub fn parse_tool_call(text: &str) -> Option<CodeAction> {
    let start = text.find("<tool_call")?;
    let after = &text[start..];
    let header_end = after.find('>')?;
    let header = &after[..header_end + 1];
    let close = after.find("</tool_call>")?;
    let body = &after[header_end + 1..close];
    let name = attr(header, "name").or_else(|| field(body, "tool"))?;
    match name.as_str() {
        "read" => {
            let paths = field(body, "paths")
                .map(|s| split_list(&s))
                .or_else(|| field(body, "path").map(|s| vec![s]))?;
            Some(CodeAction::Read { paths })
        }
        "write" => Some(CodeAction::Write {
            path: field(body, "path").or_else(|| field(body, "file_path"))?,
            content: field(body, "content").unwrap_or_default(),
        }),
        "edit" => Some(CodeAction::Edit {
            path: field(body, "path").or_else(|| field(body, "file_path"))?,
            old_string: field(body, "old").unwrap_or_default(),
            new_string: field(body, "new").unwrap_or_default(),
        }),
        "glob" => Some(CodeAction::Glob {
            pattern: field(body, "pattern")?,
            root: field(body, "root")
                .or_else(|| field(body, "path"))
                .unwrap_or_else(|| ".".into()),
        }),
        "grep" => Some(CodeAction::Grep {
            pattern: field(body, "pattern")?,
            include: field(body, "include"),
            root: field(body, "root")
                .or_else(|| field(body, "path"))
                .unwrap_or_else(|| ".".into()),
        }),
        "bash" => Some(CodeAction::Bash {
            command: field(body, "command")?,
        }),
        "think" => Some(CodeAction::Think {
            thought: field(body, "thought").unwrap_or_else(|| body.trim().to_string()),
        }),
        _ => None,
    }
}

/// Map a NATIVE tool call — `(name, arguments-JSON)` from the model's trained
/// function-calling — onto a `CodeAction`. This is the native twin of
/// `parse_tool_call`; both feed the same execution path.
pub fn action_from_native(name: &str, args_json: &str) -> Option<CodeAction> {
    let s = |key: &str| read_str_value(args_json, key);
    match name {
        "read" => {
            let paths = s("paths")
                .map(|v| split_list(&v))
                .or_else(|| s("path").map(|p| vec![p]))?;
            Some(CodeAction::Read { paths })
        }
        "write" => Some(CodeAction::Write {
            path: s("path").or_else(|| s("file_path"))?,
            content: s("content").unwrap_or_default(),
        }),
        "edit" => Some(CodeAction::Edit {
            path: s("path").or_else(|| s("file_path"))?,
            old_string: s("old_string").or_else(|| s("old")).unwrap_or_default(),
            new_string: s("new_string").or_else(|| s("new")).unwrap_or_default(),
        }),
        "glob" => Some(CodeAction::Glob {
            pattern: s("pattern")?,
            root: s("root")
                .or_else(|| s("path"))
                .unwrap_or_else(|| ".".into()),
        }),
        "grep" => Some(CodeAction::Grep {
            pattern: s("pattern")?,
            include: s("include"),
            root: s("root")
                .or_else(|| s("path"))
                .unwrap_or_else(|| ".".into()),
        }),
        "bash" => Some(CodeAction::Bash {
            command: s("command")?,
        }),
        "think" => Some(CodeAction::Think {
            thought: s("thought").unwrap_or_default(),
        }),
        _ => None,
    }
}

/// A small, self-contained (no external JSON crate) string-field scanner —
/// copied verbatim from `syndesi::meta::json::read_str_value` so
/// `action_from_native`'s parsing stays byte-for-byte identical to what
/// syndesi already ships and tests. Tolerant of the partial/pretty-printed
/// JSON real model providers emit (whitespace after `:`, escaped quotes).
pub fn read_str_value(s: &str, field: &str) -> Option<String> {
    let needle = format!("\"{field}\"");
    let mut search_from = 0;
    while let Some(rel) = s[search_from..].find(&needle) {
        let after = search_from + rel + needle.len();
        let mut chars = s[after..].chars();
        // optional whitespace, then ':'
        let mut c = chars.next();
        while matches!(c, Some(ch) if ch.is_whitespace()) {
            c = chars.next();
        }
        if c != Some(':') {
            search_from = after;
            continue; // `"field"` was a value, not a key — keep looking
        }
        // optional whitespace, then the opening '"'
        c = chars.next();
        while matches!(c, Some(ch) if ch.is_whitespace()) {
            c = chars.next();
        }
        if c != Some('"') {
            search_from = after;
            continue;
        }
        // read the escaped string body
        let mut out = String::new();
        while let Some(ch) = chars.next() {
            match ch {
                '"' => return Some(out),
                '\\' => match chars.next()? {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'b' => out.push('\u{0008}'),
                    'f' => out.push('\u{000C}'),
                    'u' => {
                        let hex: String = (0..4).filter_map(|_| chars.next()).collect();
                        if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                        {
                            out.push(c);
                        }
                    }
                    other => out.push(other),
                },
                _ => out.push(ch),
            }
        }
        return None; // unterminated
    }
    None
}

pub fn action_name(action: &CodeAction) -> &'static str {
    match action {
        CodeAction::Read { .. } => "read",
        CodeAction::Write { .. } => "write",
        CodeAction::Edit { .. } => "edit",
        CodeAction::Glob { .. } => "glob",
        CodeAction::Grep { .. } => "grep",
        CodeAction::Bash { .. } => "bash",
        CodeAction::Think { .. } => "think",
    }
}

pub fn code_action_tool_schemas() -> &'static [ToolSchema] {
    TOOL_SCHEMAS
}

pub fn tool_schema_by_name(name: &str) -> Option<&'static ToolSchema> {
    TOOL_SCHEMAS.iter().find(|schema| schema.name == name)
}

fn read_paths(paths: &[String], permissions: &Permissions) -> ActionResult {
    let mut out = String::new();
    for path in paths {
        let p = Path::new(path);
        if !permissions.allows_path(p) {
            return denied(format!("read denied: {path}"));
        }
        // Images: a text-only model can't see pixels — return dims + ASCII preview.
        if image_preview().is_image_path(path) {
            match std::fs::read(p) {
                Ok(bytes) => {
                    out.push_str(&format!("==> {path} (image) <==\n"));
                    match image_preview().describe(&bytes, 64, 32) {
                        Ok(desc) => out.push_str(&desc),
                        Err(e) => out.push_str(&format!(
                            "(image, {} bytes; decode failed: {e})",
                            bytes.len()
                        )),
                    }
                    out.push('\n');
                }
                Err(err) => return failed(format!("read failed for {path}: {err}")),
            }
            continue;
        }
        match std::fs::read_to_string(p) {
            Ok(content) => {
                out.push_str("==> ");
                out.push_str(path);
                out.push_str(" <==\n");
                out.push_str(&content);
                if !content.ends_with('\n') {
                    out.push('\n');
                }
            }
            // Not UTF-8 → report as binary rather than failing the whole read.
            Err(_) => match std::fs::read(p) {
                Ok(bytes) => out.push_str(&format!(
                    "==> {path} <==\n(binary file · {} bytes)\n",
                    bytes.len()
                )),
                Err(err) => return failed(format!("read failed for {path}: {err}")),
            },
        }
    }
    ok(out)
}

fn write_path(path: &str, content: &str, permissions: &Permissions) -> ActionResult {
    let p = Path::new(path);
    if !permissions.allows_path(p) {
        return denied(format!("write denied: {path}"));
    }
    if let Some(parent) = p.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(err) = std::fs::create_dir_all(parent) {
                return failed(format!("mkdir failed for {}: {err}", parent.display()));
            }
        }
    }
    match std::fs::write(p, content) {
        Ok(()) => ok(format!("wrote {} bytes to {path}", content.len())),
        Err(err) => failed(format!("write failed for {path}: {err}")),
    }
}

fn edit_path(path: &str, old: &str, new: &str, permissions: &Permissions) -> ActionResult {
    let p = Path::new(path);
    if !permissions.allows_path(p) {
        return denied(format!("edit denied: {path}"));
    }
    let Ok(content) = std::fs::read_to_string(p) else {
        return failed(format!("edit failed: could not read {path}"));
    };
    if old.is_empty() {
        return failed("edit failed: old string is empty".into());
    }
    let count = content.matches(old).count();
    if count != 1 {
        return failed(format!("edit failed: old string matched {count} times"));
    }
    let replaced = content.replacen(old, new, 1);
    match std::fs::write(p, replaced) {
        Ok(()) => ok(format!("edited {path}")),
        Err(err) => failed(format!("edit failed for {path}: {err}")),
    }
}

fn glob_paths(pattern: &str, root: &str, permissions: &Permissions) -> ActionResult {
    let root_path = Path::new(root);
    if !permissions.allows_path(root_path) {
        return denied(format!("glob denied: {root}"));
    }
    let mut hits = Vec::new();
    walk(root_path, &mut |path| {
        let s = path.to_string_lossy().replace('\\', "/");
        if wildcard_match(pattern, &s)
            || path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| wildcard_match(pattern, n))
                .unwrap_or(false)
        {
            hits.push(s);
        }
        hits.len() < 300
    });
    ok(hits.join("\n"))
}

fn grep_paths(
    pattern: &str,
    include: &Option<String>,
    root: &str,
    permissions: &Permissions,
) -> ActionResult {
    let root = Path::new(root);
    if !permissions.allows_path(root) {
        return denied(format!("grep denied: {}", root.display()));
    }
    let needle = pattern.to_lowercase();
    let mut hits = Vec::new();
    walk(root, &mut |path| {
        if let Some(inc) = include {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext != inc.trim_start_matches("*.") && !path.to_string_lossy().contains(inc) {
                return hits.len() < 300;
            }
        }
        let Ok(content) = std::fs::read_to_string(path) else {
            return hits.len() < 300;
        };
        for (idx, line) in content.lines().enumerate() {
            if line.to_lowercase().contains(&needle) {
                hits.push(format!("{}:{}: {}", path.display(), idx + 1, line.trim()));
                if hits.len() >= 300 {
                    return false;
                }
            }
        }
        true
    });
    ok(hits.join("\n"))
}

/// D12/D2: stable marker a wall-clock-killed shell result carries. The typed
/// cause is the `deadline_exceeded` prefix, never a generic command failure.
pub const BASH_DEADLINE_EXCEEDED: &str = "deadline_exceeded";

/// D12/D2: typed cause for a `Some(deadline)` request this build cannot bound.
/// The deadline executor is Linux-only, so any other target — and any pipe that
/// cannot be put into non-blocking mode — is REFUSED here and its owned process
/// group reaped, never run unbounded in place of the requested deadline.
pub const BASH_DEADLINE_REFUSED: &str = "deadline_refused";

fn bash(command: &str, permissions: &Permissions, deadline: Option<Instant>) -> ActionResult {
    if !permissions.allows_command(command) {
        return denied(format!("bash denied: {command}"));
    }
    match deadline {
        Some(deadline) => process_deadline::bash_bounded(command, deadline),
        None => bash_unbounded(command),
    }
}

fn bash_unbounded(command: &str) -> ActionResult {
    match Command::new("sh").arg("-lc").arg(command).output() {
        Ok(output) => bash_result(&output.status, &output.stdout, &output.stderr),
        Err(err) => failed(format!("bash failed: {err}")),
    }
}

fn bash_result(status: &std::process::ExitStatus, stdout: &[u8], stderr: &[u8]) -> ActionResult {
    let mut data = String::new();
    data.push_str(&String::from_utf8_lossy(stdout));
    data.push_str(&String::from_utf8_lossy(stderr));
    if status.success() {
        ok(truncate(&data, 16_000))
    } else {
        failed(format!("exit {status}:\n{}", truncate(&data, 16_000)))
    }
}

fn walk(path: &Path, visit: &mut impl FnMut(&Path) -> bool) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if matches!(name, ".git" | "target" | ".scratch") {
        return true;
    }
    if path.is_file() {
        return visit(path);
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return true;
    };
    for entry in entries.flatten() {
        if !walk(&entry.path(), visit) {
            return false;
        }
    }
    true
}

/// `pub` (not just crate-internal) because syndesi's existing test suite
/// exercises glob matching directly against this exact function — kept
/// public rather than duplicating the logic behind a second name.
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return text == pattern;
    }
    let mut rest = text;
    for (idx, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if idx == 0 && !rest.starts_with(part) {
            return false;
        }
        let Some(pos) = rest.find(part) else {
            return false;
        };
        rest = &rest[pos + part.len()..];
    }
    pattern.ends_with('*') || rest.is_empty()
}

fn attr(header: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = header.find(&needle)? + needle.len();
    let end = header[start..].find('"')?;
    Some(header[start..start + end].trim().to_string())
}

fn field(body: &str, name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(value) = trimmed.strip_prefix(&prefix) {
            return Some(value.trim().to_string());
        }
    }
    None
}

fn split_list(s: &str) -> Vec<String> {
    s.split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn absolutize(path: &Path, cwd: &Path) -> PathBuf {
    if path.is_absolute() {
        normalize(path)
    } else {
        normalize(&cwd.join(path))
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            _ => out.push(part.as_os_str()),
        }
    }
    out
}

fn ok(data: String) -> ActionResult {
    ActionResult {
        ok: true,
        data,
        error: None,
    }
}

fn denied(error: String) -> ActionResult {
    ActionResult {
        ok: false,
        data: String::new(),
        error: Some(error),
    }
}

fn failed(error: String) -> ActionResult {
    ActionResult {
        ok: false,
        data: String::new(),
        error: Some(error),
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &s[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn action_name_covers_every_variant() {
        assert_eq!(action_name(&CodeAction::Read { paths: vec![] }), "read");
        assert_eq!(
            action_name(&CodeAction::Write {
                path: "x".into(),
                content: "y".into()
            }),
            "write"
        );
        assert_eq!(
            action_name(&CodeAction::Think {
                thought: "t".into()
            }),
            "think"
        );
    }

    #[test]
    fn parse_tool_call_reads_read_action() {
        let text = "<tool_call name=\"read\">\npath=src/main.rs\n</tool_call>";
        let action = parse_tool_call(text).expect("parses");
        assert_eq!(
            action,
            CodeAction::Read {
                paths: vec!["src/main.rs".into()]
            }
        );
    }

    #[test]
    fn action_from_native_parses_bash() {
        let action = action_from_native("bash", r#"{"command": "ls -la"}"#);
        assert_eq!(
            action,
            Some(CodeAction::Bash {
                command: "ls -la".into()
            })
        );
    }

    #[test]
    fn action_from_native_tolerates_space_after_colon() {
        // DeepSeek &c. emit pretty args with a space: `"path": "..."`.
        let args = r#"{"path": "/tmp/x.png"}"#;
        assert_eq!(read_str_value(args, "path").unwrap(), "/tmp/x.png");
    }

    #[test]
    fn read_str_value_unescapes_and_stops_at_quote() {
        let s = r#"x "name":"he said \"hi\"\nbye" y"#;
        assert_eq!(read_str_value(s, "name").unwrap(), "he said \"hi\"\nbye");
    }

    #[test]
    fn tool_runner_write_then_read_round_trips() {
        let dir = std::env::temp_dir().join(format!("agent-loop-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hello.txt").to_string_lossy().to_string();
        let write = ToolRunner::run(&CodeAction::Write {
            path: path.clone(),
            content: "hello world".into(),
        });
        assert!(write.ok, "write failed: {:?}", write.error);
        let read = ToolRunner::run(&CodeAction::Read {
            paths: vec![path.clone()],
        });
        assert!(read.ok, "read failed: {:?}", read.error);
        assert!(read.data.contains("hello world"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn permissions_deny_outside_allowed_paths() {
        let perms = Permissions {
            allowed_commands: vec![],
            allowed_paths: vec!["/definitely/not/here".into()],
            allowed_domains: vec![],
        };
        let result = ToolRunner::run_with_permissions(
            &CodeAction::Read {
                paths: vec!["/etc/hosts".into()],
            },
            &perms,
        );
        assert!(!result.ok);
        assert!(result.error.unwrap().contains("denied"));
    }

    #[test]
    fn no_image_preview_by_default() {
        // Without `set_image_preview` ever called, every path is non-image —
        // matches the pre-extraction behavior of a caller that never wired
        // `crate::meta::imageview` in at all.
        assert!(!image_preview().is_image_path("photo.png"));
    }

    #[test]
    fn code_action_tool_schemas_has_all_seven() {
        assert_eq!(code_action_tool_schemas().len(), 7);
        assert!(tool_schema_by_name("bash").is_some());
        assert!(tool_schema_by_name("nonexistent").is_none());
    }

    /// D12/D2 gate (b): a `sleep` tool is killed at the deadline and `pgrep`
    /// finds no survivor in its process group.
    ///
    /// Falsifier: if the kill signalled only the direct `sh` child instead of the
    /// process group, the `sleep` grandchild survives and `assert_group_gone`
    /// panics with the survivor PIDs.
    #[test]
    fn deadline_kills_the_process_group_and_leaves_no_survivors() {
        let start = Instant::now();
        let result = ToolRunner::run_with_deadline(
            &CodeAction::Bash {
                // `& wait` forces a real parent/child tree: bash does NOT `exec`
                // a lone command, so the `sleep` descendant exists separately and
                // only a process-group kill reaches it.
                command: "sleep 6079 & wait".into(),
            },
            &Permissions::allow_all(),
            Some(Instant::now() + Duration::from_millis(300)),
        );
        assert!(!result.ok, "the deadline must fail the call");
        let error = result.error.clone().unwrap_or_default();
        assert!(error.contains(BASH_DEADLINE_EXCEEDED), "{error}");
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the cut must land near the deadline, took {:?}",
            start.elapsed()
        );
        assert_group_gone(parse_pgid(&error));
    }

    /// A deadline OUTSIDE the command's runtime must not disturb normal output.
    #[test]
    fn a_distant_deadline_still_returns_normal_output() {
        let result = ToolRunner::run_with_deadline(
            &CodeAction::Bash {
                command: "printf hi".into(),
            },
            &Permissions::allow_all(),
            Some(Instant::now() + Duration::from_secs(30)),
        );
        assert!(result.ok, "{:?}", result.error);
        assert_eq!(result.data, "hi");
    }

    fn parse_pgid(error: &str) -> i32 {
        error
            .split("process group ")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|n| n.parse().ok())
            .expect("the deadline error must report the killed process group id")
    }

    /// The measurement instrument: `pgrep -g <pgid>` must list no member of the
    /// killed group. A missing `pgrep` is a test error, never a pass.
    fn assert_group_gone(pgid: i32) {
        let limit = Instant::now() + Duration::from_secs(3);
        loop {
            let output = Command::new("pgrep")
                .arg("-g")
                .arg(pgid.to_string())
                .output()
                .expect("pgrep must be installed for this gate");
            let survivors: Vec<String> = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(ToOwned::to_owned)
                .collect();
            if survivors.is_empty() {
                return;
            }
            assert!(
                Instant::now() < limit,
                "process group {pgid} still has descendants: {survivors:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
