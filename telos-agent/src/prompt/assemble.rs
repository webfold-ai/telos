//! the system prompt assembler.
//!
//! One assembler symbol for every surface (CLI, TUI, child agents, MCP):
//! [`system_prompt`] builds the opening system prompt from the canonical
//! working directory. It is the text the model must be told before any tool
//! call, because a prompt that names the directory roles without naming the
//! directory spends tool calls rediscovering where it is.
//!
//! The text names the canonical absolute path verbatim, states that relative
//! paths resolve against it, and carries the three directory roles (working
//! directory, agent workspace, intent state) so this one string subsumes the
//! per-surface consts.

use std::path::{Path, PathBuf};

/// The opening system prompt for a run whose working directory is `work`.
///
/// `work` is canonicalised so the model is told the real directory, not a
/// symlinked or relative spelling of it. A directory that cannot be
/// canonicalised (it does not exist yet, or the process has no readable cwd)
/// falls back to its absolute form; the text is still produced, and still names
/// the directory. This function never panics and never returns an empty string.
pub fn system_prompt(work: &Path) -> String {
    // The LAYOUT, so a model can place a path instead of spending calls to
    // discover it. `workspace_view` is bounded and deterministic by its own
    // contract and it names what it dropped, so a short list is never read as a
    // small tree; it is empty when the root does not exist.
    let layout = crate::prompt::workspace_view::build_workspace_view(
        work,
        crate::prompt::workspace_view::DEFAULT_BUDGET,
    )
    .render();
    let mut prompt = format!(
        "You are intent, a workspace coding agent.\n\
         Canonical working directory: {dir}\n\
         Every relative path you pass to a tool resolves against that working directory.\n\
         Directory roles:\n\
         1. Working directory (the canonical directory above): the provided tools run here and the task's deliverables are written here.\n\
         2. Agent workspace: identity, instructions (AGENTS.md/CLAUDE.md, in the working directory, else in the home directory) and memory (.intent/memory.jsonl); read them, and write no deliverables there.\n\
         3. Intent state: .intent/ and sessions/<id>/ hold intent's own records and configuration; never write deliverables into them.\n\
         Prefer the smallest set of tool calls that finishes the task; when the work is done, reply with a short summary of what you did and stop calling tools.",
        dir = canonical_work_dir(work).display()
    );
    // Advisory operating contract, embedded verbatim; never an authority grant.
    // Its version/source binding lives beside the canonical document.
    prompt.push_str("\n\n");
    prompt.push_str(include_str!(
        "../../../docs/communication/TELOS-COMM-001-v1.0.0.md"
    ));
    if !layout.is_empty() {
        prompt.push_str(
            "\nThe layout below is the tree as it stood when this session opened. \
             It names PATHS, not contents, and it may have moved since; read a file \
             before you trust what is in it.\n",
        );
        prompt.push_str(&layout);
    }
    prompt
}

/// The canonical absolute directory to name in the prompt.
///
/// [`std::fs::canonicalize`] is the authority: it resolves symlinks and `.`
/// segments, and it is what makes two spellings of one directory produce one
/// prompt. It fails on a path that does not exist, so the fallback absolutises
/// against the process cwd instead of dropping the directory from the text.
fn canonical_work_dir(work: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(work) {
        return canonical;
    }
    let absolute = if work.is_absolute() {
        work.to_path_buf()
    } else {
        match std::env::current_dir() {
            Ok(cwd) => cwd.join(work),
            Err(_) => work.to_path_buf(),
        }
    };
    // `Path::new("")` displays as the empty string, which would leave the
    // prompt naming no directory at all.
    if absolute.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        absolute
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn test_dir(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!(
            "intent-assemble-{label}-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir_all(&p).expect("create tempdir");
        TempDir(p)
    }

    #[test]
    fn names_the_canonical_working_directory() {
        let temp = test_dir("canon");
        let canonical = std::fs::canonicalize(&temp.0).expect("canonicalize");
        let text = system_prompt(&temp.0);
        assert!(
            text.contains(canonical.to_string_lossy().as_ref()),
            "prompt omits the canonical working directory {canonical:?}:\n{text}"
        );
    }

    #[test]
    fn states_the_relative_path_basis() {
        let temp = test_dir("rel");
        let text = system_prompt(&temp.0).to_lowercase();
        assert!(
            text.contains("relative path"),
            "no relative-path clause: {text}"
        );
        assert!(
            text.contains("resolves against") && text.contains("working directory"),
            "no basis clause: {text}"
        );
    }

    #[test]
    fn distinct_work_dirs_produce_distinct_prompts() {
        let a = test_dir("distinct-a");
        let b = test_dir("distinct-b");
        assert_ne!(system_prompt(&a.0), system_prompt(&b.0));
    }

    // Instruction-delivery test only: this proves neither model compliance nor
    // action-boundary authorization. Both existing and missing work dirs load it.
    #[test]
    fn embeds_the_exact_communication_protocol_once() {
        let temp = test_dir("communication");
        let protocol = include_str!("../../../docs/communication/TELOS-COMM-001-v1.0.0.md");
        let missing = temp.0.join("missing");
        for work in [&temp.0, &missing] {
            let text = system_prompt(work);
            assert_eq!(text.matches(protocol).count(), 1);
            let contract_at = text.find(protocol).expect("protocol included");
            if let Some(layout_at) = text.find("The layout below") {
                assert!(contract_at < layout_at, "contract precedes workspace data");
            }
        }
    }

    #[test]
    fn a_missing_work_dir_does_not_panic() {
        let temp = test_dir("missing");
        let missing = temp.0.join("nope-does-not-exist");
        let text = system_prompt(&missing);
        assert!(!text.is_empty(), "prompt is empty for a missing directory");
        assert!(
            text.contains(missing.to_string_lossy().as_ref()),
            "prompt omits the absolute fallback {missing:?}:\n{text}"
        );
    }
}
