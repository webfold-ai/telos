//! The project's own `.env`, loaded the way every operator expects.
//!
//! A harness that cannot see the `.env` sitting in the project root makes the
//! operator export their keys by hand, and then they get it wrong once and read
//! a refusal instead of an answer. We load it. The rule is the standard one: a
//! variable ALREADY present in the process environment WINS, so an explicit
//! `export` is never silently overridden by a file on disk.
//!
//! Two files, in order: `<work>/.env` (the project's), then `~/.intent/.env`
//! (the operator's own, for keys that are not project-specific).
//!
//! Values are read and set, never printed: [`load`] returns the NAMES it set so
//! a caller can say *what* it found without a secret reaching a log.

use std::path::{Path, PathBuf};

/// Load the project's `.env` and the operator's, returning the variable names
/// that were set. A name already present in the process environment is left
/// alone and is NOT returned.
pub fn load(work: &Path, home: &Path) -> Vec<String> {
    let mut set = Vec::new();
    for path in [work.join(".env"), home.join(".intent/.env")] {
        set.extend(load_file(&path));
    }
    set
}

/// [`load`] for the present directory and the operator's home — the pair every
/// binary actually wants, so each one does not re-derive it.
pub fn load_here() -> Vec<String> {
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
    let work = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    load(&work, &home)
}

/// Every `KEY=value` in one file that the environment does not already carry.
fn load_file(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut set = Vec::new();
    for line in text.lines() {
        let Some((key, value)) = parse_line(line) else {
            continue;
        };
        if std::env::var_os(&key).is_none() {
            std::env::set_var(&key, &value);
            set.push(key);
        }
    }
    set
}

/// One line of a `.env`: an optional `export `, `KEY=value`, `#` comments and
/// blank lines skipped. A quoted value keeps its spaces and its `#`; an
/// unquoted one ends at a ` #` comment. A line without a usable `KEY=` is not a
/// variable, and is skipped rather than guessed at.
fn parse_line(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
    let (key, value) = line.split_once('=')?;
    let key = key.trim();
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let value = value.trim();
    let value = if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        &value[1..value.len() - 1]
    } else {
        value.split(" #").next().unwrap_or(value).trim_end()
    };
    Some((key.to_string(), value.to_string()))
}

#[cfg(test)]
mod tests {
    use super::parse_line;

    #[test]
    fn a_plain_pair_parses_and_comments_and_blanks_do_not() {
        assert_eq!(
            parse_line("DEEPSEEK_API_KEY=sk-abc"),
            Some(("DEEPSEEK_API_KEY".to_string(), "sk-abc".to_string()))
        );
        assert_eq!(parse_line("# a comment"), None);
        assert_eq!(parse_line("   "), None);
        assert_eq!(parse_line("NO_EQUALS_HERE"), None);
    }

    #[test]
    fn export_prefix_and_quoting_are_honoured() {
        assert_eq!(
            parse_line("export DEEPSEEK_API_KEY='sk with spaces'"),
            Some(("DEEPSEEK_API_KEY".to_string(), "sk with spaces".to_string()))
        );
        assert_eq!(
            parse_line("K=\"v#not-a-comment\""),
            Some(("K".to_string(), "v#not-a-comment".to_string()))
        );
        assert_eq!(
            parse_line("K=value # trailing note"),
            Some(("K".to_string(), "value".to_string()))
        );
    }
}
