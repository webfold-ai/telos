//! Operator-configured Worktrunk compatibility backend. The host chooses the allowed
//! roots and supplies the task identity. A mutation must pass the keyed Telos harness
//! before it reaches Worktrunk. Worktrunk owns Git checkout and merge semantics.
//! Derived from webfold-ai/conduit, copyright 2026 TWN Group Pty Ltd, Apache-2.0.

use crate::{authorize, key, Action, HarnessKey, KeyedLogStore};
use std::io::{Read, Seek};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use worktrunk::{config::UserConfig, git::Repository};

use serde_json::Value;

pub struct Worktrunk {
    pub bin: PathBuf,
    pub roots: Vec<PathBuf>,
    pub timeout: Duration,
}

pub fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 200
        && !n.starts_with('-')
        && !n.starts_with('/')
        && !n.contains("..")
        && !n.ends_with('/')
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'))
}

impl Worktrunk {
    /// `WT_BIN` (default `wt`) and `CONDUIT_WORKTREE_ROOTS`. No roots configured means every call is refused.
    pub fn from_env() -> Self {
        Self {
            bin: std::env::var_os("WT_BIN")
                .map(PathBuf::from)
                .unwrap_or_else(|| "wt".into()),
            roots: std::env::var("CONDUIT_WORKTREE_ROOTS")
                .unwrap_or_default()
                .split(':')
                .filter(|s| !s.is_empty())
                .filter_map(|s| std::fs::canonicalize(s).ok())
                .collect(),
            timeout: Duration::from_secs(120),
        }
    }

    fn confine(&self, p: &str) -> Result<PathBuf, String> {
        let c = std::fs::canonicalize(p).map_err(|_| "path does not exist".to_string())?;
        if self.roots.iter().any(|r| c.starts_with(r)) {
            Ok(c)
        } else {
            Err("path is outside CONDUIT_WORKTREE_ROOTS".into())
        }
    }

    fn confined_target(&self, path: &Path) -> Result<PathBuf, String> {
        if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
            return Err("invalid worktree target".into());
        }
        // Worktrunk templates can name new nested directories. Resolve the existing
        // prefix, including symlinks, before passing an explicit destination to wt.
        for prefix in path.ancestors() {
            match std::fs::symlink_metadata(prefix) {
                Ok(_) => {
                    let base = prefix.canonicalize().map_err(|e| e.to_string())?;
                    let suffix = path.strip_prefix(prefix).map_err(|e| e.to_string())?;
                    let target = if suffix.as_os_str().is_empty() {
                        base
                    } else {
                        base.join(suffix)
                    };
                    return self
                        .roots
                        .iter()
                        .any(|r| target.starts_with(r))
                        .then_some(target)
                        .ok_or_else(|| "worktree target is outside configured roots".into());
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            }
        }
        Err("cannot resolve worktree target".into())
    }

    fn checkout(&self, path: &str) -> Result<(PathBuf, PathBuf, PathBuf), String> {
        let dir = self.confine(path)?;
        let top = key::toplevel(&dir).ok_or("a Git checkout is required")?;
        let common = key::git_common_dir(&top)
            .and_then(|path| path.canonicalize().ok())
            .ok_or("cannot resolve the Git repository")?;
        self.confined_target(&top)?;
        self.confined_target(&common)?;
        Ok((dir, top, common))
    }

    fn write_context(&self, path: &str) -> Result<(PathBuf, HarnessKey), String> {
        let (dir, top, common) = self.checkout(path)?;
        // A fresh task harness cannot grant a multi-ref operation on behalf of
        // the managed symbol coordinator, which currently fences a single root.
        if std::env::var_os("TELOS_WORKSPACE_DIR").is_some() {
            return Err("managed worktree mutation requires a coordinated ref transition".into());
        }
        let task = key::task_from_env()
            .or_else(key::session_from_env)
            .ok_or("worktree mutation requires a host-bound Telos task or session")?;
        // A linked worktree of a local repository has no origin slug. Bind it to
        // the primary checkout's key, just as when creating it from that checkout.
        let identity_root = if common.file_name() == Some(std::ffi::OsStr::new(".git")) {
            common.parent().unwrap_or(&top)
        } else {
            &top
        };
        let key = HarnessKey::new(key::repo_identity(identity_root), task);
        self.authorize_target(&key, &top)?;
        Ok((dir, key))
    }

    fn authorize_target(&self, key: &HarnessKey, path: &Path) -> Result<PathBuf, String> {
        let path = self.confined_target(path)?;
        let action = Action::Edit {
            path: path.to_string_lossy().into_owned(),
        };
        let verdict =
            authorize(&KeyedLogStore::default_store(), key, &action).map_err(|e| e.to_string())?;
        if !verdict.allowed() {
            return Err(verdict.message());
        }
        Ok(path)
    }

    fn authorize_branch(&self, dir: &Path, key: &HarnessKey, branch: &str) -> Result<(), String> {
        let repo = Repository::at(dir).map_err(|e| e.to_string())?;
        let target = repo
            .worktree_for_branch(branch)
            .map_err(|e| e.to_string())?
            .ok_or("target branch needs a registered checkout")?;
        self.authorize_target(key, &target)?;
        Ok(())
    }

    fn run(&self, dir: &Path, args: &[&str]) -> Result<String, String> {
        self.run_program(&self.bin, dir, args, Stdio::null())
    }

    fn run_program(
        &self,
        bin: &Path,
        dir: &Path,
        args: &[&str],
        stdin: Stdio,
    ) -> Result<String, String> {
        // Draining pipes after waiting deadlocks on a large list or diagnostic.
        let mut stdout = tempfile::tempfile().map_err(|e| e.to_string())?;
        let mut stderr = tempfile::tempfile().map_err(|e| e.to_string())?;
        let mut child = Command::new(bin)
            .arg("-C")
            .arg(dir)
            .args(args)
            .stdin(stdin)
            .stdout(stdout.try_clone().map_err(|e| e.to_string())?)
            .stderr(stderr.try_clone().map_err(|e| e.to_string())?)
            .spawn()
            .map_err(|e| format!("cannot run {}: {e}", bin.display()))?;
        let start = Instant::now();
        let status = loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => break status,
                None if start.elapsed() > self.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "worktree command timed out after {}s",
                        self.timeout.as_secs()
                    ));
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        let source = if status.success() {
            &mut stdout
        } else {
            &mut stderr
        };
        source.rewind().map_err(|e| e.to_string())?;
        let mut output = Vec::new();
        source.read_to_end(&mut output).map_err(|e| e.to_string())?;
        let output = String::from_utf8_lossy(&output);
        if status.success() {
            Ok(output.into_owned())
        } else {
            Err(format!("worktree command failed: {}", output.trim()))
        }
    }

    /// `wt list --format=json`, verbatim.
    pub fn list(&self, repo: &str) -> Result<Value, String> {
        let (dir, _, _) = self.checkout(repo)?;
        let out = self.run(&dir, &["list", "--format=json"])?;
        serde_json::from_str(&out).map_err(|e| format!("wt list did not return JSON: {e}"))
    }

    pub fn create(&self, repo: &str, branch: &str) -> Result<Value, String> {
        self.create_with_scope(repo, branch, None)
    }

    /// Only a trusted host supplies a complete closure and its Git commit.
    /// Unknown dependencies retain full checkout. Worktrunk creates the
    /// checkout first. Failure leaves it for explicit inspection and cleanup.
    #[cfg(feature = "plan-graph")]
    pub fn create_for_task(
        &self,
        repo: &str,
        branch: &str,
        task: &crate::workspace::plan_graph::TaskSpec,
        closure: Option<(&str, &[String])>,
    ) -> Result<Value, String> {
        let Some((commit, deps)) = closure else {
            return self.create(repo, branch);
        };
        let Some(cones) = task.checkout_cones(Some(deps)).map_err(|e| e.to_string())? else {
            return self.create(repo, branch);
        };
        if !matches!(commit.len(), 40 | 64) || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid dependency commit".into());
        }
        self.create_with_scope(repo, branch, Some((commit, cones)))
    }

    fn sparse_checkout(
        &self,
        target: &Path,
        branch: &str,
        commit: &str,
        cones: &[String],
    ) -> Result<(), String> {
        use std::io::Write;
        let git = Path::new("git");
        let check = || -> Result<(), String> {
            let head = self.run_program(
                git,
                target,
                &["rev-parse", "--verify", "HEAD"],
                Stdio::null(),
            )?;
            let name = self.run_program(git, target, &["symbolic-ref", "HEAD"], Stdio::null())?;
            if head.trim() != commit || name.trim() != format!("refs/heads/{branch}") {
                return Err("stale dependency closure or wrong branch".into());
            }
            Ok(())
        };
        check()?;
        let mut input = tempfile::tempfile().map_err(|e| e.to_string())?;
        for dir in cones {
            writeln!(input, "{dir}").map_err(|e| e.to_string())?;
        }
        input.rewind().map_err(|e| e.to_string())?;
        self.run_program(
            git,
            target,
            &[
                "-c",
                "core.hooksPath=/dev/null",
                "sparse-checkout",
                "set",
                "--cone",
                "--sparse-index",
                "--stdin",
            ],
            input.into(),
        )?;
        check()
    }

    fn create_with_scope(
        &self,
        repo: &str,
        branch: &str,
        scope: Option<(&str, Vec<String>)>,
    ) -> Result<Value, String> {
        if !valid_name(branch) {
            return Err("invalid branch name".into());
        }
        let (dir, key) = self.write_context(repo)?;
        let repository = Repository::at(&dir).map_err(|e| e.to_string())?;
        let expected = UserConfig::load()
            .map_err(|e| e.to_string())?
            .expected_worktree_path(&repository, branch)
            .map_err(|e| e.to_string())?;
        let target = self.authorize_target(&key, &expected)?;
        if scope.is_some() && target.try_exists().map_err(|e| e.to_string())? {
            return Err("sparse target must be new".into());
        }
        self.run(
            &dir,
            &[
                "switch",
                "--create",
                branch,
                "--path",
                target.to_str().ok_or("invalid UTF-8 in worktree path")?,
                "--no-cd",
                "--yes",
                "--no-hooks",
            ],
        )?;
        if let Some((commit, cones)) = scope {
            let (_, top, common) =
                self.checkout(target.to_str().ok_or("invalid worktree path")?)?;
            if top != target
                || common != self.checkout(repo)?.2
                || self.authorize_target(&key, &top)? != target
            {
                return Err("worktree target changed".into());
            }
            self.sparse_checkout(&target, branch, commit, &cones)?;
        }
        self.list(repo)
    }

    /// Merge the branch checked out at `path` into `target` and remove its worktree (wt's default).
    pub fn merge(&self, path: &str, target: &str) -> Result<Value, String> {
        if !valid_name(target) {
            return Err("invalid target name".into());
        }
        let (dir, key) = self.write_context(path)?;
        self.authorize_branch(&dir, &key, target)?;
        self.run(&dir, &["merge", target, "--yes", "--no-hooks"])?;
        Ok(serde_json::json!({ "merged_into": target }))
    }

    pub fn remove(&self, repo: &str, branch: &str) -> Result<Value, String> {
        if !valid_name(branch) {
            return Err("invalid branch name".into());
        }
        let (dir, key) = self.write_context(repo)?;
        self.authorize_branch(&dir, &key, branch)?;
        self.run(
            &dir,
            &["remove", branch, "--yes", "--no-hooks", "--foreground"],
        )?;
        self.list(repo)
    }
}
