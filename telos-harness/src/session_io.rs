//! The session-transcript I/O floor: an agent never reads, watches or walks a chat transcript
//! from the filesystem.
//!
//! Why this is a floor and not a lint. A transcript tree is large and every agent wants the same
//! one: on this machine `~/.codex/sessions` is 2.9 GiB in 322 files, `~/.claude/projects` is
//! 1.7 GiB in 576, `~/.pi/agent/sessions` is 1.5 GiB in 938. When several agents read the same
//! transcripts at once, the files are cold, the reads are repeated, and the host pays for it in
//! reclaim and page-cache thrash — the failure this module exists to make impossible.
//!
//! The transcripts are served read-only by agentvfs (`webfold-ai/agentvfs`), one mount per
//! family, with parsed views (`raw.jsonl`, `messages.jsonl`, `tool_use.jsonl`,
//! `thinking.jsonl`), and are searchable through webfold. That is the only way in.
//!
//! This module decides *whether* a path is a transcript path and *what to do instead*;
//! [`crate::read_floor`] applies it to the tools. The refusal always names the replacement, so
//! an agent that is refused is never left without a route: a family with no mount is not refused
//! here at all.
//!
//! Policy, so it lives here in Rust; `telos-hook gate` and `telos-hook harness check` are thin
//! bindings over [`crate::read_floor::check`].

use std::path::Path;

/// One agent family whose transcripts live under the user's home.
pub struct Root {
    /// The family name, as it appears in a refusal.
    pub family: &'static str,
    /// The path under the user's home that holds the family's transcripts.
    pub rel: &'static str,
    /// The agentvfs mount spec that serves this family read-only. Empty when the family has no
    /// mount, in which case `alternative` names another route.
    pub mount: &'static str,
    /// The supported route, for a family with no mount.
    pub alternative: &'static str,
}

/// The transcript trees this floor knows about.
///
/// A family appears here only when there is a working replacement for it: the agentvfs mount
/// named in `mount`, or the route named in `alternative`. A tree with no replacement is not
/// refused — refusing would dead-end the agent rather than help it.
pub const ROOTS: &[Root] = &[
    Root {
        family: "claude",
        rel: ".claude/projects",
        mount: "claude",
        alternative: "",
    },
    Root {
        family: "codex",
        rel: ".codex/sessions",
        mount: "codex",
        alternative: "",
    },
    Root {
        family: "pi",
        rel: ".pi/agent/sessions",
        mount: "pi",
        alternative: "",
    },
    Root {
        family: "orca agent session",
        rel: ".config/orca/agent-session-domain.db",
        mount: "",
        alternative: "read it with `orca-ide agent read <session-id>`, or find it with `orca-ide search \"<phrase>\"`",
    },
    Root {
        family: "orca agent session attachment",
        rel: ".config/orca/agent-session-attachments",
        mount: "",
        alternative: "read it with `orca-ide agent read <session-id>`",
    },
];

/// The family whose transcript tree holds `path`, if any.
///
/// Component-wise: `~/.claude/projects-backup` is not `~/.claude/projects`, and a repository
/// that happens to be called `sessions` is not a transcript tree.
pub fn classify(path: &Path, home: &Path) -> Option<&'static str> {
    ROOTS.iter().find_map(|r| {
        let root = home.join(r.rel);
        if path.starts_with(&root) {
            Some(r.family)
        } else {
            None
        }
    })
}

/// The supported route to the same information, for a refusal message.
///
/// It names the routes that exist on this host — the session index (`orca-ide search`), the
/// transcript reader (`orca-ide agent read`) and the read-only agentvfs mount — so the agent that
/// is refused knows exactly what to do next instead of trying the filesystem again.
pub fn alternative(family: &str) -> String {
    match ROOTS.iter().find(|r| r.family == family) {
        Some(r) if !r.mount.is_empty() => format!(
            "Read it through the tools instead: find it with `orca-ide search \"<phrase>\"` (the session \
             index covers this agent), read the whole transcript with `orca-ide agent read <session-id>`, or \
             mount the family read-only through agentvfs (mount spec `{mount}`, or `{mount}:<root>`), which \
             serves `raw.jsonl`, `messages.jsonl`, `tool_use.jsonl` and `thinking.jsonl`. Opening the \
             transcript from the filesystem is not authorised",
            mount = r.mount,
        ),
        Some(r) => format!("{}", r.alternative),
        None => "use webfold's search".to_owned(),
    }
}

/// Text that names a transcript tree without being a path: an interpreter's script text, a
/// command string, a glob. The needle is the part of the tree's path that identifies it, so a
/// repository that merely contains the word `sessions` does not match.
const NEEDLES: &[(&str, &str)] = &[
    (".claude/projects", "claude"),
    (".codex/sessions", "codex"),
    (".pi/agent/sessions", "pi"),
    ("agent-session-domain.db", "orca agent session"),
    ("agent-session-attachments", "orca agent session attachment"),
];

/// The family whose transcript tree the text names, if any.
pub fn needle_in(text: &str) -> Option<&'static str> {
    let t = text.to_ascii_lowercase();
    NEEDLES
        .iter()
        .find(|(needle, _)| t.contains(needle))
        .map(|(_, family)| *family)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn home() -> PathBuf {
        PathBuf::from("/home/u")
    }

    #[test]
    fn a_path_inside_a_tree_is_classified() {
        assert_eq!(
            classify(Path::new("/home/u/.claude/projects/p/s.jsonl"), &home()),
            Some("claude")
        );
        assert_eq!(
            classify(
                Path::new("/home/u/.codex/sessions/2026/09/27/r.jsonl"),
                &home()
            ),
            Some("codex")
        );
        assert_eq!(
            classify(
                Path::new("/home/u/.pi/agent/sessions/proj/s.jsonl"),
                &home()
            ),
            Some("pi")
        );
    }

    #[test]
    fn the_tree_root_itself_is_classified() {
        assert_eq!(
            classify(Path::new("/home/u/.claude/projects"), &home()),
            Some("claude")
        );
    }

    #[test]
    fn a_similarly_named_sibling_is_not_classified() {
        // The negative control: these look like transcript trees but are not.
        for ok in [
            "/home/u/.claude/projects-backup/p/s.jsonl",
            "/home/u/.codex/sessions-old/r.jsonl",
            "/home/u/.pi/agent/sessions-old/s.jsonl",
            "/home/u/projects/sessions/s.jsonl",
            "/home/u/work/repo/src/sessions.rs",
            "/home/u/.claude/settings.json",
        ] {
            assert_eq!(classify(Path::new(ok), &home()), None, "{ok}");
        }
    }

    #[test]
    fn every_family_has_a_route() {
        for r in ROOTS {
            assert!(
                !r.mount.is_empty() || !r.alternative.is_empty(),
                "{} has no replacement",
                r.family
            );
            assert!(!alternative(r.family).is_empty());
        }
    }

    #[test]
    fn the_route_names_the_tools_that_exist_on_this_host() {
        // The session index and the transcript reader are installed and working here, so every
        // refusal must name one of them: a refusal that names only a mount that is not running
        // would dead-end the agent.
        for r in ROOTS {
            let a = alternative(r.family);
            assert!(
                a.contains("orca-ide search") || a.contains("orca-ide agent read"),
                "{}: {a}",
                r.family
            );
        }
    }
}
