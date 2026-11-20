//! Secrets by reference (W30 T1/T3, `docs/TRUST.md` no-silent-trust).
//!
//! A config value MAY name a secret source; it MUST NOT contain a secret
//! (`design/settings-design.md` §5). This module owns the three rules:
//!
//! 1. a *resolved* secret is never echoed — [`REDACTED`] replaces it in events,
//!    receipts and output;
//! 2. a *literal* secret in a file is a hard error naming the key and the
//!    reference form to use instead;
//! 3. a reference field (source/name/provider/path/opt_in) is not itself secret.

use std::path::Path;

use super::ConfigError;

/// The only representation of a secret that may cross a boundary.
pub const REDACTED: &str = "••••";

/// Leaf names that denote secret material when they hold a bare string.
const SECRET_KEYS: &[&str] = &[
    "api_key",
    "apikey",
    "api_secret",
    "access_token",
    "refresh_token",
    "private_key",
    "password",
    "passwd",
    "secret",
    "secret_key",
    "token",
];

/// Tables whose children named in [`SECRET_KEYS`] are secret material.
const SECRET_TABLES: &[&str] = &["providers", "credentials", "mcp", "service"];

fn segments(path: &str) -> Vec<&str> {
    path.split('.').collect()
}

/// True when the path names secret material: a `credentials.<name>` value, or a
/// [`SECRET_KEYS`] leaf under any secret-bearing table anywhere in the path
/// (`providers.<n>.api_key` included). One predicate for redaction and refusal.
fn secret_path(path: &str) -> bool {
    let segs = segments(path);
    if segs.first() == Some(&"credentials") && segs.len() <= 2 {
        return true;
    }
    let last = segs.last().copied().unwrap_or("");
    SECRET_KEYS.contains(&last) && segs.iter().any(|s| SECRET_TABLES.contains(s))
}

/// True when the path names a resolved-secret value (redacted in every surface).
pub fn is_secret_value_path(path: &str) -> bool {
    secret_path(path)
}

/// The name of a configuration key that denotes secret material, for importers
/// that must label a source key without reading its value. Case- and
/// separator-insensitive, so `api_key`/`apiKey`/`key` behave identically across
/// every importer.
pub fn is_secret_name(name: &str) -> bool {
    let n = name.to_lowercase().replace('-', "_");
    SECRET_KEYS.contains(&n.as_str())
        || n.contains("key")
        || n.contains("token")
        || n.contains("password")
        || n.contains("passwd")
        || n.contains("secret")
}

/// Heuristic for a value that *looks* like live credential material.
pub fn looks_like_secret(value: &str) -> bool {
    let v = value.trim();
    const PREFIXES: &[&str] = &[
        "sk-",
        "sk_",
        "ghp_",
        "gho_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "AKIA",
        "AIza",
        "-----BEGIN",
        "ya29.",
    ];
    v.len() >= 12 && PREFIXES.iter().any(|p| v.starts_with(p))
}

/// Render a value for any human surface, redacting secrets.
pub fn redact(path: &str, value: &str) -> String {
    if is_secret_value_path(path) || looks_like_secret(value) {
        REDACTED.to_string()
    } else {
        value.to_string()
    }
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())]
        .bytes()
        .filter(|b| *b == b'\n')
        .count()
        + 1
}

fn is_literal_secret(path: &str, value: &str) -> bool {
    if value.trim().is_empty() {
        return false;
    }
    // A secret-named key anywhere under a secret-bearing table (which covers a
    // bare `credentials.<name>` value), or a value that looks live. `keybinds.key`
    // is not a false hit because `key` is not a secret leaf name.
    secret_path(path) || looks_like_secret(value)
}

/// Walk a parsed root table and return one error per literal secret found, in
/// document order. Pure over its inputs.
pub fn scan_literal_secrets(table: &toml_edit::Table, text: &str, file: &Path) -> Vec<ConfigError> {
    let mut found = Vec::new();
    for (key, item) in table.iter() {
        let line = table
            .key(key)
            .and_then(|k| k.span())
            .map(|s| line_of(text, s.start));
        walk(key, item, line, text, file, &mut found);
    }
    found
}

fn walk(
    path: &str,
    item: &toml_edit::Item,
    line: Option<usize>,
    text: &str,
    file: &Path,
    out: &mut Vec<ConfigError>,
) {
    match item {
        toml_edit::Item::Table(table) => {
            for (key, child) in table.iter() {
                let child_path = format!("{path}.{key}");
                let child_line = table
                    .key(key)
                    .and_then(|k| k.span())
                    .map(|s| line_of(text, s.start))
                    .or(line);
                walk(&child_path, child, child_line, text, file, out);
            }
        }
        toml_edit::Item::Value(toml_edit::Value::InlineTable(table)) => {
            for (key, value) in table.iter() {
                let child_path = format!("{path}.{key}");
                walk_value(&child_path, value, line, file, out);
            }
        }
        toml_edit::Item::Value(value) => walk_value(path, value, line, file, out),
        toml_edit::Item::ArrayOfTables(tables) => {
            for table in tables.iter() {
                for (key, child) in table.iter() {
                    let child_path = format!("{path}.{key}");
                    walk(&child_path, child, line, text, file, out);
                }
            }
        }
        toml_edit::Item::None => {}
    }
}

fn walk_value(
    path: &str,
    value: &toml_edit::Value,
    line: Option<usize>,
    file: &Path,
    out: &mut Vec<ConfigError>,
) {
    match value {
        toml_edit::Value::String(s) if is_literal_secret(path, s.value()) => {
            out.push(ConfigError::literal_secret(path, file, line));
        }
        toml_edit::Value::Array(array) => {
            for elem in array.iter() {
                walk_value(path, elem, line, file, out);
            }
        }
        toml_edit::Value::InlineTable(table) => {
            for (key, child) in table.iter() {
                let child_path = format!("{path}.{key}");
                walk_value(&child_path, child, line, file, out);
            }
        }
        _ => {}
    }
}
