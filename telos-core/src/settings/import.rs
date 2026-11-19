//! Import from the incumbents (W30 T2, `design/settings-design.md` §9).
//!
//! Dry-run first: a stable, ordered diff with one row per source key and an
//! explicit verdict (`exact`, `mapped <rule>`, `ignored <reason>`,
//! `needs-secret-reference`). No source key is silently dropped and no secret
//! value is ever read into a row (only names/structure).

use std::path::{Path, PathBuf};

use super::merge::LeafVal;
use super::secret::is_secret_name;
use super::ConfigError;

/// Which incumbent to import from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportTool {
    Opencode,
    ClaudeCode,
    Codex,
}

impl ImportTool {
    pub fn parse(name: &str) -> Option<ImportTool> {
        match name {
            "opencode" => Some(ImportTool::Opencode),
            "claude-code" | "claude" => Some(ImportTool::ClaudeCode),
            "codex" => Some(ImportTool::Codex),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ImportTool::Opencode => "opencode",
            ImportTool::ClaudeCode => "claude-code",
            ImportTool::Codex => "codex",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Exact,
    Mapped(String),
    Ignored(String),
    NeedsSecretReference(String),
}

impl std::fmt::Display for Verdict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Verdict::Exact => write!(f, "exact"),
            Verdict::Mapped(rule) => write!(f, "mapped {rule}"),
            Verdict::Ignored(reason) => write!(f, "ignored {reason}"),
            Verdict::NeedsSecretReference(reason) => write!(f, "needs-secret-reference {reason}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImportRow {
    pub source_file: String,
    pub source_key: String,
    pub target_key: Option<String>,
    pub value: String,
    pub verdict: Verdict,
    /// The typed value to write on `--apply`; `None` for ignored/secret rows.
    pub apply_value: Option<LeafVal>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImportDiff {
    pub tool: ImportTool,
    pub root: PathBuf,
    pub rows: Vec<ImportRow>,
}

impl ImportDiff {
    /// Stable, ordered rendering. Byte-identical for the same input tree
    /// (control C7): rows sort by target key, then source file, then source key.
    pub fn render(&self) -> String {
        let mut rows = self.rows.clone();
        rows.sort_by(|a, b| {
            (a.target_key.is_none(), &a.target_key)
                .cmp(&(b.target_key.is_none(), &b.target_key))
                .then_with(|| a.source_file.cmp(&b.source_file))
                .then_with(|| a.source_key.cmp(&b.source_key))
        });
        let mut out = format!(
            "import {} from {}\n",
            self.tool.as_str(),
            self.root.display()
        );
        for row in &rows {
            let target = row.target_key.as_deref().unwrap_or("—");
            // A secret-looking value is redacted even at a non-secret key: the
            // dry-run never echoes credential material (W30 recheck R1).
            let shown: String = if crate::settings::secret::looks_like_secret(&row.value) {
                "••••".into()
            } else {
                row.value.clone()
            };
            out.push_str(&format!(
                "{} · {} · {} · {} · {}\n",
                row.source_file, row.source_key, target, shown, row.verdict
            ));
        }
        out
    }

    /// Rows that `--apply` would write, in the same stable order.
    pub fn writable(&self) -> Vec<&ImportRow> {
        let mut rows: Vec<&ImportRow> = self
            .rows
            .iter()
            .filter(|r| {
                r.apply_value.is_some() && matches!(r.verdict, Verdict::Exact | Verdict::Mapped(_))
            })
            .collect();
        rows.sort_by(|a, b| a.target_key.cmp(&b.target_key));
        rows
    }
}

fn row(
    file: &str,
    key: &str,
    target: Option<&str>,
    value: String,
    verdict: Verdict,
    apply_value: Option<LeafVal>,
) -> ImportRow {
    ImportRow {
        source_file: file.to_string(),
        source_key: key.to_string(),
        target_key: target.map(str::to_string),
        value,
        verdict,
        apply_value,
    }
}

/// Build the dry-run diff for a tool rooted at `root` (a home or config dir).
pub fn import(tool: ImportTool, root: &Path) -> Result<ImportDiff, ConfigError> {
    let mut rows = match tool {
        ImportTool::Opencode => import_opencode(root)?,
        ImportTool::ClaudeCode => import_claude_code(root)?,
        ImportTool::Codex => import_codex(root)?,
    };
    rows.sort_by(|a, b| {
        (a.target_key.is_none(), &a.target_key)
            .cmp(&(b.target_key.is_none(), &b.target_key))
            .then_with(|| a.source_file.cmp(&b.source_file))
            .then_with(|| a.source_key.cmp(&b.source_key))
    });
    Ok(ImportDiff {
        tool,
        root: root.to_path_buf(),
        rows,
    })
}

fn read_opt(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn import_opencode(root: &Path) -> Result<Vec<ImportRow>, ConfigError> {
    let dir = root.join(".config/opencode");
    let mut rows = Vec::new();
    for file in ["opencode.jsonc", "cli.json", "tui.json"] {
        let Some(text) = read_opt(&dir.join(file)) else {
            continue;
        };
        let stripped = strip_jsonc(&text);
        let parsed: serde_json::Value = match serde_json::from_str(&stripped) {
            Ok(v) => v,
            Err(e) => {
                return Err(ConfigError::semantic(format!(
                    "{}: invalid JSONC: {e}",
                    dir.join(file).display()
                )))
            }
        };
        let Some(object) = parsed.as_object() else {
            continue;
        };
        for (key, value) in object {
            if key == "$schema" {
                rows.push(row(
                    file,
                    key,
                    None,
                    "—".into(),
                    ignored("editor schema hint"),
                    None,
                ));
                continue;
            }
            if matches!(key.as_str(), "plugin" | "plugins") {
                rows.push(row(
                    file,
                    key,
                    None,
                    "—".into(),
                    ignored("plugin registry has no W30 schema target"),
                    None,
                ));
                continue;
            }
            if matches!(key.as_str(), "mcp") {
                rows.push(row(
                    file,
                    key,
                    None,
                    "—".into(),
                    ignored("MCP servers are not modelled in the W30 core"),
                    None,
                ));
                continue;
            }
            if matches!(key.as_str(), "provider" | "providers") {
                if let Some(providers) = value.as_object() {
                    for (provider, config) in providers {
                        let endpoint = config
                            .get("options")
                            .and_then(|o| o.get("baseURL").or_else(|| o.get("base_url")))
                            .and_then(|v| v.as_str());
                        if let Some(endpoint) = endpoint {
                            rows.push(row(
                                file,
                                &format!("{key}.{provider}.options.baseURL"),
                                Some(&format!("providers.{provider}.endpoint")),
                                endpoint.to_string(),
                                Verdict::Mapped("provider endpoint".into()),
                                Some(LeafVal::Str(endpoint.to_string())),
                            ));
                        } else {
                            rows.push(row(
                                file,
                                &format!("{key}.{provider}"),
                                Some(&format!("credentials.{provider}")),
                                "—".into(),
                                Verdict::NeedsSecretReference(
                                    "declare {source=…, opt_in=…}, never a value".into(),
                                ),
                                None,
                            ));
                        }
                    }
                }
                continue;
            }
            if is_secret_name(key) {
                rows.push(row(
                    file,
                    key,
                    Some(&format!("credentials.{}", key.to_lowercase())),
                    "—".into(),
                    Verdict::NeedsSecretReference("record a reference, never the value".into()),
                    None,
                ));
            } else {
                rows.push(row(
                    file,
                    key,
                    None,
                    "—".into(),
                    ignored("accepted-but-inert or unmapped in Intent"),
                    None,
                ));
            }
        }
    }
    // auth.json: provider *names* only; the key bytes never enter a row.
    let auth = root.join(".local/share/opencode/auth.json");
    if let Some(text) = read_opt(&auth) {
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&text)
        {
            for name in map.keys() {
                rows.push(row(
                    "auth.json",
                    name,
                    Some(&format!("credentials.{name}")),
                    "—".into(),
                    Verdict::NeedsSecretReference(
                        "source = \"opencode-auth\", opt_in = true".into(),
                    ),
                    None,
                ));
            }
        }
    }
    Ok(rows)
}

fn import_claude_code(root: &Path) -> Result<Vec<ImportRow>, ConfigError> {
    let path = root.join(".claude/settings.json");
    let mut rows = Vec::new();
    let Some(text) = read_opt(&path) else {
        return Ok(rows);
    };
    let parsed: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| ConfigError::semantic(format!("{}: invalid JSON: {e}", path.display())))?;
    let Some(object) = parsed.as_object() else {
        return Ok(rows);
    };
    for (key, value) in object {
        if is_secret_name(key) {
            rows.push(row(
                "./.claude/settings.json",
                key,
                Some(&format!("credentials.{}", key.to_lowercase())),
                "—".into(),
                Verdict::NeedsSecretReference("record a reference, never the value".into()),
                None,
            ));
        } else if key == "theme" {
            let theme = value.as_str().unwrap_or("").to_lowercase();
            rows.push(row(
                "./.claude/settings.json",
                key,
                Some("theme"),
                theme.clone(),
                Verdict::Mapped("theme name".into()),
                Some(LeafVal::Str(theme)),
            ));
        } else if key == "permissions" {
            rows.push(row(
                "./.claude/settings.json",
                key,
                None,
                "—".into(),
                ignored("incumbent permission model differs; re-declare explicitly"),
                None,
            ));
        } else {
            rows.push(row(
                "./.claude/settings.json",
                key,
                None,
                "—".into(),
                ignored("no W30 schema target"),
                None,
            ));
        }
    }
    Ok(rows)
}

fn import_codex(root: &Path) -> Result<Vec<ImportRow>, ConfigError> {
    let path = root.join(".codex/config.toml");
    let mut rows = Vec::new();
    let Some(text) = read_opt(&path) else {
        return Ok(rows);
    };
    let parsed: toml::Value = toml::from_str(&text).map_err(|e| {
        ConfigError::semantic(format!("{}: invalid TOML: {}", path.display(), e.message()))
    })?;
    let Some(table) = parsed.as_table() else {
        return Ok(rows);
    };
    for (key, value) in table {
        match key.as_str() {
            "model" => {
                if let Some(model) = value.as_str() {
                    // Only a value that satisfies the target invariant is
                    // writable; anything else is reported honestly instead of
                    // promising a mapping `--apply` would refuse.
                    if super::model::role_error("policy", model).is_some() {
                        rows.push(row(
                            ".codex/config.toml",
                            key,
                            None,
                            "—".into(),
                            ignored("codex model must be `provider/model`; re-declare explicitly"),
                            None,
                        ));
                    } else {
                        rows.push(row(
                            ".codex/config.toml",
                            key,
                            Some("model.roles.policy"),
                            model.to_string(),
                            Verdict::Mapped("codex model → policy role".into()),
                            Some(LeafVal::Str(model.to_string())),
                        ));
                    }
                }
            }
            "mcp_servers" => rows.push(row(
                ".codex/config.toml",
                key,
                None,
                "—".into(),
                ignored("MCP servers are not modelled in the W30 core"),
                None,
            )),
            "approvals_reviewer" => rows.push(row(
                ".codex/config.toml",
                key,
                None,
                "—".into(),
                ignored("approval review semantics differ"),
                None,
            )),
            other => {
                if is_secret_name(other) {
                    rows.push(row(
                        ".codex/config.toml",
                        other,
                        None,
                        "—".into(),
                        Verdict::NeedsSecretReference("record a reference, never the value".into()),
                        None,
                    ));
                } else {
                    rows.push(row(
                        ".codex/config.toml",
                        other,
                        None,
                        "—".into(),
                        ignored("no W30 schema target"),
                        None,
                    ));
                }
            }
        }
    }
    Ok(rows)
}

fn ignored(reason: &str) -> Verdict {
    Verdict::Ignored(reason.to_string())
}

/// Remove `//` and `/* */` comments and trailing commas from a JSONC document,
/// leaving string contents untouched. Pure.
pub fn strip_jsonc(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_string = false;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        out.push(c);
        i += 1;
    }
    remove_trailing_commas(&out)
}

fn remove_trailing_commas(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut in_string = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

#[cfg(test)]
mod recheck_tests {
    use super::*;

    #[test]
    fn dry_run_never_echoes_a_secret_looking_value() {
        let diff = ImportDiff {
            tool: ImportTool::Opencode,
            root: PathBuf::from("/tmp/x"),
            rows: vec![ImportRow {
                source_file: "config.json".into(),
                source_key: "theme".into(),
                target_key: Some("theme".into()),
                value: "sk-abcdefghijklmnopqrstuvwxyz".into(),
                verdict: Verdict::Mapped("theme".into()),
                apply_value: None,
            }],
        };
        let text = diff.render();
        assert!(
            text.contains("••••"),
            "secret-looking value MUST be redacted: {text}"
        );
        assert!(
            !text.contains("sk-abcdefghijklmnopqrstuvwxyz"),
            "the dry-run MUST NOT echo credential material"
        );
    }
}
