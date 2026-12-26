//! The harness key: `(task_id, repo)`.
//!
//! The defect this replaces: the harness was ONE slot per repo root,
//! `<repo>/.harness/harness.json`. Every task in that checkout wrote the same
//! file, `generate` had no owner check, and a merge that carried its own
//! `.harness/` left two divergent harness states on `main` (peregrine-agent
//! holds `.harness/` and a stale `.harness.merged/` to this day).
//!
//! Two properties are load-bearing here:
//!
//! 1. **The key is the identity, not the location.** The repo half is the
//!    repository's *origin identity* (`owner/name`), not its path, so a task in a
//!    linked worktree and the same task in the main checkout name the same repo
//!    — and two different tasks in that repo name different keys.
//! 2. **The key is the file path.** Every key maps to exactly one durable log
//!    (`<store>/<repo-slug>-<repo-hash>/<task-part>.log`), so two concurrent
//!    tasks never share a file, an inode, an offset or a lock. Isolation is
//!    structural, not enforced by a check that can be skipped.
//!
//! Nothing here writes inside the repository. That is the point.

use std::path::{Path, PathBuf};
use telos_pure_core::hash::sha256;

/// Who a harness belongs to: one task (or one session, when the runtime has no
/// task id) in one repository.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HarnessKey {
    /// The repository identity: `owner/name` from `remote.origin.url`, else the
    /// repository's toplevel path. Never a bare worktree path when the origin is
    /// known, so worktrees of one repo agree on the repo half.
    pub repo: String,
    /// The task (Operately task id, work order id) or, with no task id, the
    /// session id. This is the half that keeps two concurrent tasks apart.
    pub task: String,
}

impl HarnessKey {
    pub fn new(repo: impl Into<String>, task: impl Into<String>) -> Self {
        Self {
            repo: repo.into(),
            task: task.into(),
        }
    }

    /// The key as one string, for messages and for the MCP surface:
    /// `telos-harness://<repo>/<task>`.
    pub fn uri(&self) -> String {
        format!("telos-harness://{}/{}", self.repo, self.task)
    }

    /// The repo half of the on-disk path: `<slug>-<hash8>`. The hash makes two
    /// repositories whose slugs collide (`a/b` and `a-b`) distinct directories,
    /// and the slug keeps the directory readable when a human has to look.
    pub fn repo_dir(&self) -> String {
        let digest = sha256(self.repo.as_bytes());
        format!("{}-{}", slug(&self.repo), hex8(&digest))
    }

    /// The file half of the on-disk path: `<task>`, or `<sanitized>-<hash8>` when
    /// sanitising changed the id (so two ids that sanitise alike stay apart).
    pub fn task_file(&self) -> String {
        task_file(&self.task)
    }

    /// The durable log this key owns, under a store directory.
    pub fn log_path(&self, store: &Path) -> PathBuf {
        store
            .join(self.repo_dir())
            .join(format!("{}.log", self.task_file()))
    }

    /// The vent log beside the harness log (`<task>.vents.log`), under the same
    /// store directory. A sibling file, not a record in the harness log: a vent
    /// must leave the harness state (phase, receipts, record count) byte-identical.
    pub fn vents_log_path(&self, store: &Path) -> PathBuf {
        store
            .join(self.repo_dir())
            .join(format!("{}.vents.log", self.task_file()))
    }

    /// The binding-floor receipt log beside the harness and vent logs. The
    /// `.binding` extension keeps it out of the harness-key listing.
    pub fn binding_log_path(&self, store: &Path) -> PathBuf {
        store
            .join(self.repo_dir())
            .join(format!("{}.binding", self.task_file()))
    }
}

/// The file half of a key's path, from the task id alone. Exposed so a reader
/// that has a task id (the fleet status pass) can find the key's files without
/// knowing the repository half, which is only a directory name.
pub fn task_file(task: &str) -> String {
    let clean = slug(task);
    if clean == task && !clean.is_empty() {
        clean
    } else {
        let digest = sha256(task.as_bytes());
        format!("{}-{}", clean, hex8(&digest))
    }
}

/// The canonical lane key, used by the vent tool's write and by every test of
/// the coordinator's read: the fleet task id when the lane carries one, else
/// the session id.
///
/// There is exactly one spelling. The fleet status pass looks a lane up by the
/// task id string in `fleet.toml`; the vent tool files under the same string
/// (from the launch environment) so the two cannot disagree about which lane a
/// vent belongs to. The session id is the fallback only when no task id was
/// exported, and a record always carries the session beside it.
pub fn lane_key(repo: impl Into<String>, task: Option<&str>, session: &str) -> HarnessKey {
    HarnessKey::new(repo, task.unwrap_or(session))
}

fn hex8(digest: &[u8]) -> String {
    digest[..4].iter().map(|b| format!("{b:02x}")).collect()
}

/// Keep `[A-Za-z0-9._-]`, replace every run of anything else with one `_`.
fn slug(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_dash = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' {
            out.push(ch);
            last_dash = false;
        } else if ch == '-' {
            out.push('-');
            last_dash = false;
        } else if !last_dash {
            out.push('_');
            last_dash = true;
        }
    }
    out.trim_matches('_').to_string()
}

fn env_first(names: &[&str]) -> Option<String> {
    for n in names {
        if let Ok(v) = std::env::var(n) {
            let v = v.trim().to_string();
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// The session id the runtime exports, if any.
pub fn session_from_env() -> Option<String> {
    env_first(&[
        "TELOS_SESSION_ID",
        "PI_SESSION_ID",
        "CLAUDE_SESSION_ID",
        "CODEX_SESSION_ID",
    ])
}

pub fn task_from_env() -> Option<String> {
    env_first(&["TELOS_TASK_ID", "OPERATELY_TASK_ID", "TELOS_WORKORDER_ID"])
}

/// The repository identity for a directory: `owner/name` from the origin URL
/// when git knows one, else the absolute toplevel path.
///
/// Reads `.git` directly (a directory, or the `gitdir:` file a linked worktree
/// has, plus its `commondir`) instead of spawning `git`: this runs inside
/// PreToolUse, and a gate that costs a subprocess per tool call is a gate people
/// turn off.
pub fn repo_identity(dir: &Path) -> String {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    match origin_slug(&dir) {
        Some(slug) => slug,
        None => dir.display().to_string(),
    }
}

fn origin_slug(dir: &Path) -> Option<String> {
    let git = git_common_dir(dir)?;
    let config = std::fs::read_to_string(git.join("config")).ok()?;
    let url = origin_url(&config)?;
    normalise_remote(&url)
}

/// The repository toplevel for a directory inside it: the nearest ancestor that
/// holds a `.git` (a directory, or the file a linked worktree has).
pub fn toplevel(dir: &Path) -> Option<PathBuf> {
    let start = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    ancestor_with_git(&start, |d| d.join(".git").exists())
}

fn ancestor_with_git(start: &Path, has_marker: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|d| has_marker(d))
        .map(Path::to_path_buf)
}

/// The repository's common git directory: `.git` as a directory, or the
/// `gitdir:` a worktree/codespace has, following its `commondir`.
pub fn git_common_dir(dir: &Path) -> Option<PathBuf> {
    let dot = dir.join(".git");
    let meta = std::fs::metadata(&dot).ok()?;
    let git_dir = if meta.is_dir() {
        dot
    } else {
        let text = std::fs::read_to_string(&dot).ok()?;
        let path = text
            .lines()
            .find_map(|l| l.trim().strip_prefix("gitdir:"))?
            .trim();
        let p = Path::new(path);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            dir.join(p)
        }
    };
    let common = git_dir.join("commondir");
    if let Ok(rel) = std::fs::read_to_string(&common) {
        let rel = rel.trim();
        return Some(if Path::new(rel).is_absolute() {
            Path::new(rel).to_path_buf()
        } else {
            git_dir
                .join(rel)
                .canonicalize()
                .unwrap_or_else(|_| git_dir.join(rel))
        });
    }
    Some(git_dir)
}

/// The `url` of `[remote "origin"]` in a git config file, or `None`.
fn origin_url(config: &str) -> Option<String> {
    let mut in_origin = false;
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            let header = line.trim_start_matches('[').trim_end_matches(']');
            in_origin = header.eq_ignore_ascii_case("remote \"origin\"")
                || header.replace(' ', "") == "remote\"origin\"";
            continue;
        }
        if !in_origin {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if k.trim().eq_ignore_ascii_case("url") {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

/// `git@github.com:webfold-ai/telos.git` and
/// `https://github.com/webfold-ai/telos` are the same repository.
pub fn normalise_remote(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/');
    let path = if let Some(rest) = url.strip_prefix("git@") {
        rest.split_once(':').map(|(_, p)| p)?
    } else if let Some(rest) = url.split_once("://").map(|(_, r)| r) {
        rest.split_once('/').map(|(_, p)| p)?
    } else if let Some(rest) = url.split_once(':') {
        // `host:owner/name` scp syntax without a user.
        rest.1
    } else {
        url
    };
    let path = path.trim_end_matches('/').trim_end_matches(".git");
    let mut parts = path.rsplitn(3, '/');
    let name = parts.next()?;
    let owner = parts.next().unwrap_or("");
    if name.is_empty() {
        return None;
    }
    Some(if owner.is_empty() {
        name.to_string()
    } else {
        format!("{owner}/{name}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_halves_of_the_key_are_both_written_down() {
        let k = HarnessKey::new("webfold-ai/telos", "retire-harness");
        assert_eq!(k.uri(), "telos-harness://webfold-ai/telos/retire-harness");
        let p = k.log_path(Path::new("/store"));
        assert_eq!(p.parent().unwrap().parent().unwrap(), Path::new("/store"));
        let dir = p
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        assert!(dir.starts_with("webfold-ai_telos-"), "{dir}");
        assert_eq!(p.file_name().unwrap(), "retire-harness.log");
    }

    #[test]
    fn two_tasks_in_one_repo_are_two_files() {
        let a = HarnessKey::new("webfold-ai/telos", "task-a");
        let b = HarnessKey::new("webfold-ai/telos", "task-b");
        let store = Path::new("/store");
        assert_eq!(a.log_path(store).parent(), b.log_path(store).parent());
        assert_ne!(a.log_path(store), b.log_path(store));
    }

    #[test]
    fn one_task_in_two_repos_is_two_files() {
        let store = Path::new("/store");
        let a = HarnessKey::new("webfold-ai/telos", "task-a");
        let b = HarnessKey::new("webfold-ai/peregrine-agent", "task-a");
        assert_ne!(a.log_path(store), b.log_path(store));
    }

    #[test]
    fn ids_that_sanitise_alike_do_not_collide() {
        let a = HarnessKey::new("r", "task/one");
        let b = HarnessKey::new("r", "task_one");
        assert_ne!(a.task_file(), b.task_file());
        assert!(a.task_file().starts_with("task_one-"));
        // A plain id keeps its own name, so the store stays legible.
        assert_eq!(HarnessKey::new("r", "task-one").task_file(), "task-one");
    }

    #[test]
    fn the_same_repository_is_one_repo_half_however_it_is_spelled() {
        for url in [
            "git@github.com:webfold-ai/telos.git",
            "https://github.com/webfold-ai/telos",
            "https://github.com/webfold-ai/telos.git",
            "ssh://git@github.com/webfold-ai/telos.git",
        ] {
            assert_eq!(
                normalise_remote(url).as_deref(),
                Some("webfold-ai/telos"),
                "{url}"
            );
        }
    }

    #[test]
    fn origin_is_found_in_a_git_config() {
        let config = "[core]\n\tbare = false\n[remote \"origin\"]\n\turl = git@github.com:webfold-ai/telos.git\n[remote \"upstream\"]\n\turl = git@github.com:x/y.git\n";
        assert_eq!(
            origin_url(config).as_deref(),
            Some("git@github.com:webfold-ai/telos.git")
        );
        assert_eq!(origin_url("[remote \"upstream\"]\n\turl = a\n"), None);
    }

    #[test]
    fn a_directory_with_no_origin_is_keyed_by_its_path() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".git")).unwrap();
        std::fs::write(dir.path().join(".git/config"), "[core]\n\tbare = false\n").unwrap();
        let id = repo_identity(dir.path());
        assert!(id.starts_with('/'), "{id}");
        assert_eq!(id, dir.path().canonicalize().unwrap().display().to_string());
    }

    #[test]
    fn the_toplevel_is_the_nearest_ancestor_with_a_git_entry() {
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("a/b/c");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(root.path().join(".git")).unwrap();
        assert_eq!(
            toplevel(&nested).unwrap(),
            root.path().canonicalize().unwrap()
        );
        let none = tempfile::tempdir().unwrap();
        // The configured temp directory may itself be inside a checkout (for
        // example a home-directory dotfiles repo). No marker in this fixture
        // means inherit its parent's answer, not necessarily no repository.
        assert_eq!(
            toplevel(none.path()),
            toplevel(none.path().parent().unwrap())
        );
    }

    #[test]
    fn discovery_with_no_repository_in_the_entire_fixture_namespace_is_none() {
        // Controlled marker namespace: independent of home dotfiles/TMPDIR.
        let start = Path::new("/fixture/outer/inner");
        assert_eq!(ancestor_with_git(start, |_| false), None);
        assert_eq!(
            ancestor_with_git(start, |d| d == Path::new("/fixture/outer")
                || d == Path::new("/fixture")),
            Some(PathBuf::from("/fixture/outer"))
        );
    }

    #[test]
    fn a_worktree_key_reads_the_same_origin_as_the_main_checkout() {
        let main = tempfile::tempdir().unwrap();
        let gitdir = main.path().join(".git");
        std::fs::create_dir_all(gitdir.join("worktrees/wt")).unwrap();
        std::fs::write(
            gitdir.join("config"),
            "[remote \"origin\"]\n\turl = git@github.com:webfold-ai/telos.git\n",
        )
        .unwrap();
        std::fs::write(gitdir.join("worktrees/wt/commondir"), "../..\n").unwrap();
        let wt = tempfile::tempdir().unwrap();
        std::fs::write(
            wt.path().join(".git"),
            format!("gitdir: {}\n", gitdir.join("worktrees/wt").display()),
        )
        .unwrap();
        assert_eq!(repo_identity(main.path()), "webfold-ai/telos");
        assert_eq!(repo_identity(wt.path()), repo_identity(main.path()));
    }
}
