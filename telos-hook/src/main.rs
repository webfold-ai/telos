//! `telos-hook`: git hooks for the agent loop.
//!
//! One verb today: `commit-msg`, which appends the session that produced a commit to the commit
//! message as trailing `Session-Id:` / `Agent:` lines. That is the join Entire calls a checkpoint -
//! a commit that says which agent session wrote it - and we have both halves already (the pi
//! transcripts and the gate that sees every commit) with nothing tying them together.
//!
//! Why a git hook and not a coding-agent extension: a hook is one seam for every runtime. Pi,
//! Claude Code, Codex and a human at a terminal all commit through git, so one hook covers the fleet
//! and no TypeScript decides anything - the law.
//!
//! Deliberate properties:
//! - **Never fails a commit.** Any error (unreadable file, unwritable file, no session) exits 0 and
//!   prints to stderr. A hook that blocks a commit because telemetry is missing is worse than the
//!   missing trailer.
//! - **Idempotent.** Running it twice, or over a message that already names the same session, leaves
//!   the message unchanged, so `git commit --amend` cannot stack trailers.
//! - **No dependencies.** std only, so it builds in seconds and cannot be blocked by the heavy
//!   policy dependencies the rest of this workspace carries.
//!
//! Install, in a repository's `.git/hooks/commit-msg` (mode 0755):
//!
//! ```text
//! #!/bin/sh
//! exec telos-hook commit-msg "$1"
//! ```
//!
//! The session is taken from the environment, first match wins: `TELOS_SESSION_ID` (`Agent: telos`),
//! `PI_SESSION_ID` (`Agent: pi`), `CLAUDE_SESSION_ID` (`Agent: claude-code`),
//! `CODEX_SESSION_ID` (`Agent: codex`).

use std::io::Write;
use std::path::Path;

/// The trailer's field names. One place, so the hook and any reader agree.
pub const SESSION_FIELD: &str = "Session-Id";
pub const AGENT_FIELD: &str = "Agent";

/// The session that produced this commit, as (id, runtime name).
///
/// The lookup is a parameter so the rule is testable without racing the process environment.
pub fn session_from(env: impl Fn(&str) -> Option<String>) -> Option<(String, &'static str)> {
    const SOURCES: &[(&str, &str)] = &[
        ("TELOS_SESSION_ID", "telos"),
        ("PI_SESSION_ID", "pi"),
        ("CLAUDE_SESSION_ID", "claude-code"),
        ("CODEX_SESSION_ID", "codex"),
    ];
    for (var, runtime) in SOURCES {
        if let Some(id) = env(var) {
            let id = id.trim();
            if !id.is_empty() {
                return Some((id.to_string(), runtime));
            }
        }
    }
    None
}

/// The message with the trailer appended, or unchanged when it already names this session.
///
/// Trailing whitespace is normalised to exactly one blank line before the trailer, so a message that
/// ends in newlines does not grow a wider gap each time it is amended.
pub fn with_trailer(message: &str, session_id: &str, runtime: &str) -> String {
    let session_id = session_id.trim();
    if session_id.is_empty() {
        // No session id is not a trailer with an empty value; it is no trailer.
        return message.to_string();
    }
    let body = message.trim_end();
    if body.is_empty() {
        // An empty message is refused by git itself; do not invent one.
        return message.to_string();
    }
    let already = body
        .lines()
        .any(|line| line.trim() == format!("{SESSION_FIELD}: {session_id}"));
    if already {
        return message.to_string();
    }
    format!("{body}\n\n{SESSION_FIELD}: {session_id}\n{AGENT_FIELD}: {runtime}\n")
}

/// Apply the trailer to the file in place. Errors are returned, never printed, so the caller decides
/// the policy (which is: warn and exit 0).
fn apply_to_file(path: &Path, session_id: &str, runtime: &str) -> std::io::Result<bool> {
    let original = std::fs::read_to_string(path)?;
    let updated = with_trailer(&original, session_id, runtime);
    if updated == original {
        return Ok(false);
    }
    // Write beside the file and rename, so a failed write cannot truncate a commit message.
    let tmp = path.with_extension("telos-hook-tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(updated.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(true)
}

fn usage() -> &'static str {
    "telos-hook: git hooks for the agent loop

Usage:
  telos-hook commit-msg <message-file>   append the producing session to a commit message
  telos-hook --help

The session comes from the environment: TELOS_SESSION_ID, PI_SESSION_ID, CLAUDE_SESSION_ID or
CODEX_SESSION_ID (first non-empty wins). With none set, the message is left alone. Exits 0 always:
a hook must not block a commit over a missing trailer."
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--help") | Some("-h") | None => {
            println!("{}", usage());
        }
        Some("commit-msg") => {
            let Some(file) = args.get(1) else {
                eprintln!("telos-hook commit-msg: no message file given\n{}", usage());
                return std::process::ExitCode::SUCCESS;
            };
            let session = session_from(|name| std::env::var(name).ok());
            let Some((id, runtime)) = session else {
                // No session in this environment: a human committing, or an agent that exports none.
                return std::process::ExitCode::SUCCESS;
            };
            match apply_to_file(Path::new(file), &id, runtime) {
                Ok(true) => eprintln!(
                    "telos-hook: recorded {SESSION_FIELD}: {id} ({AGENT_FIELD}: {runtime})"
                ),
                Ok(false) => {}
                Err(e) => eprintln!("telos-hook: could not read or write {file}: {e}"),
            }
        }
        Some(other) => {
            eprintln!("telos-hook: unknown command {other}\n{}", usage());
        }
    }
    // A commit-msg hook that fails blocks the commit. This one never does.
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn no_session_means_no_trailer() {
        let msg = "feat: a thing\n";
        assert_eq!(with_trailer(msg, "", "pi"), msg);
        assert!(session_from(env(&[])).is_none());
    }

    #[test]
    fn each_runtime_is_named() {
        assert_eq!(
            session_from(env(&[("PI_SESSION_ID", "abc")])),
            Some(("abc".into(), "pi"))
        );
        assert_eq!(
            session_from(env(&[("CLAUDE_SESSION_ID", "abc")])),
            Some(("abc".into(), "claude-code"))
        );
        assert_eq!(
            session_from(env(&[("CODEX_SESSION_ID", "abc")])),
            Some(("abc".into(), "codex"))
        );
        assert_eq!(
            session_from(env(&[("TELOS_SESSION_ID", "abc")])),
            Some(("abc".into(), "telos"))
        );
        // An empty value is not a session.
        assert!(session_from(env(&[("PI_SESSION_ID", "   ")])).is_none());
    }

    #[test]
    fn the_trailer_is_appended_once_with_one_blank_line() {
        let out = with_trailer("feat: a thing\n\nbody\n\n\n", "abc", "pi");
        assert_eq!(out, "feat: a thing\n\nbody\n\nSession-Id: abc\nAgent: pi\n");
    }

    #[test]
    fn a_second_run_changes_nothing() {
        let once = with_trailer("feat: a thing\n", "abc", "pi");
        let twice = with_trailer(&once, "abc", "pi");
        assert_eq!(once, twice);
        assert_eq!(twice.matches("Session-Id: abc").count(), 1);
    }

    #[test]
    fn a_different_session_is_added_alongside() {
        // Amending in another session is a new fact, not a duplicate: both are recorded.
        let first = with_trailer("feat: a thing\n", "abc", "pi");
        let second = with_trailer(&first, "def", "claude-code");
        assert!(second.contains("Session-Id: abc"));
        assert!(second.contains("Session-Id: def"));
    }

    #[test]
    fn an_empty_message_is_left_alone() {
        assert_eq!(with_trailer("", "abc", "pi"), "");
        assert_eq!(with_trailer("   \n\n", "abc", "pi"), "   \n\n");
    }

    #[test]
    fn the_file_round_trip_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("telos-hook-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("COMMIT_EDITMSG");
        std::fs::write(&path, "feat: a thing\n").unwrap();
        assert!(apply_to_file(&path, "abc", "pi").unwrap());
        assert!(!apply_to_file(&path, "abc", "pi").unwrap());
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("Session-Id: abc").count(), 1);
        assert!(text.starts_with("feat: a thing\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
