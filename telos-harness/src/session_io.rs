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
        alternative: "list the session records with `conduit.sessions_list` and read one with \
                      `conduit.session_get`, or search what a past session said with \
                      the agentvfs mount of the family (telos-mcp refuses a direct folder search of a transcript root); compatibility fallback: read it with \
                      `orca-ide agent read <session-id>`, or find it with `orca-ide search \"<phrase>\"`",
    },
    Root {
        family: "orca agent session attachment",
        rel: ".config/orca/agent-session-attachments",
        mount: "",
        alternative: "list the session records with `conduit.sessions_list` and read one with \
                      `conduit.session_get`, or search what a past session said with \
                      the agentvfs mount of the family (telos-mcp refuses a direct folder search of a transcript root); compatibility fallback: read it with \
                      `orca-ide agent read <session-id>`",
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

/// The route an agent uses instead of a harness's own scattered memory location.
///
/// Our store owns the memory: the harness's history is imported once (normalised into the
/// canonical JSONL transcript shape) and lives in the durable store, where one index and one
/// search serve every harness. Nothing is written back into the scattered directory.
pub fn scatter_route(family: &str) -> String {
    let _ = family;
    "Write it into our store, not into the harness's own directory: import the harness's \
     history with `telos-session import ... --out FILE` then `conduit-sessions ingest FILE` (it normalises every harness into one shape and \
     writes it into the durable store), then read it back with `conduit.session_get` or search a prebuilt index with \
     `webfold_index_file_search` and recall durable notes with the telos memory tool (`memory`, op search); the session records \
     are listed by `conduit.sessions_list`. A harness's own memory directory is not a store"
        .to_owned()
}

/// A harness's own scattered memory location: the files a harness writes its memory into,
/// outside our store.
pub struct Scatter {
    /// The name of the location, as it appears in a refusal.
    pub family: &'static str,
    /// The path under the user's home.
    pub rel: &'static str,
}

/// The scattered memory locations this floor knows about.
///
/// Each one is a place a harness writes its own memory, where our store should be instead: the
/// Antigravity "brain" (markdown an agent wrote), the Gemini CLI history, and OpenCode's storage
/// and state. The refusal names the import tool, so the agent has a route that works.
pub const SCATTER: &[Scatter] = &[
    Scatter {
        family: "antigravity brain",
        rel: ".gemini/antigravity/brain",
    },
    Scatter {
        family: "gemini cli history",
        rel: ".gemini/antigravity-cli/history.jsonl",
    },
    Scatter {
        family: "opencode storage",
        rel: ".local/share/opencode/storage",
    },
    Scatter {
        family: "opencode state",
        rel: ".local/state/opencode",
    },
];

/// The scattered memory location a path is inside, if any.
#[must_use]
pub fn classify_scatter(cand: &Path, home: &Path) -> Option<&'static str> {
    for s in SCATTER {
        let root = home.join(s.rel);
        if cand == root || cand.starts_with(&root) {
            return Some(s.family);
        }
    }
    None
}

/// The supported route to the same information, for a refusal message.
///
/// OUR STACK FIRST. The routes named here are ours, in the order an agent should try them:
/// webfold for search, conduit for the tool catalog, iotadb for the store and the
/// retrieval. Orca's own index is kept only as a compatibility fallback, so an agent that
/// runs where our stack is not installed still has a way in — but our stack is what the floor
/// points at.
///
/// It names the routes that exist on this host — the session index, the transcript reader and
/// the read-only agentvfs mount — so the agent that is refused knows exactly what to do next
/// instead of trying the filesystem again.
pub fn alternative(family: &str) -> String {
    match ROOTS.iter().find(|r| r.family == family) {
        Some(r) if !r.mount.is_empty() => format!(
            "Read it through our tools instead, not from the filesystem: list the session records with `conduit.sessions_list` and read one with `conduit.session_get` \
             (telos-mcp refuses a direct folder search of a transcript root), or search a prebuilt index \
             with `webfold_index_file_search`, or recall what a past session \
             said with the telos memory tool (`memory`, op search); list the session records with `conduit.sessions_list` and read \
             one with `conduit.session_get`; search a folder with `webfold_folder_search` or \
             `webfold_index_file_search`, or reason over it with `ptyktos.tree_search`; and mount the family \
             read-only through agentvfs (mount spec `{mount}`, or `{mount}:<root>`), which serves `raw.jsonl`, \
             `messages.jsonl`, `tool_use.jsonl` and `thinking.jsonl`. Compatibility fallback: `orca-ide search \
             \"<phrase>\"` and `orca-ide agent read <session-id>`. Opening the transcript from the filesystem is not \
             authorised",
            mount = r.mount,
        ),
        Some(r) => format!("{}", r.alternative),
        None => "use our search: `conduit.sessions_list`, `conduit.session_get`".to_owned(),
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

    #[test]
    fn the_route_names_our_stack_first() {
        // Our stack comes first; Orca is the compatibility fallback, not the headline.
        for r in ROOTS {
            let a = alternative(r.family);
            let ours = a.find("webfold_").or_else(|| a.find("conduit.")).or_else(|| a.find("webfold"));
            let orca = a.find("orca-ide");
            assert!(ours.is_some(), "{} names no tool of ours: {a}", r.family);
            if let (Some(o), Some(c)) = (ours, orca) {
                assert!(o < c, "{} names Orca before our stack: {a}", r.family);
            }
            assert!(a.contains("conduit.sessions_list"), "{}: {a}", r.family);
        }
    }
}
