//! The sandbox transform: one [`SandboxPolicy`], applied between validation and
//! execution for **shell spawn only** (`CodeAction::Bash`). File tools are
//! contained by the path jail instead; the transform is not a blanket wrapper
//! around every tool (`docs/ARCHITECTURE.md` §6, `docs/TRUST.md` #4).
//!
//! W02 implements `None` (identity, the default) and `Namespace` (a `bwrap`
//! namespace around shell commands). `Evaluation` uses a narrower `bwrap` view
//! with one writable trial directory and a scrubbed environment. `Landlock`
//! and `Seatbelt` are declared policy values but are not implemented here:
//! they fail closed at the transform instead of silently executing
//! unsandboxed. The syscall layer is a named trust boundary — tested, not
//! proved (`docs/PROOF.md` §3).
//!
//! The transform runs on the resolved action BEFORE the executor sees it, so a
//! shell command can never run outside the policy. The `INTENT_SANDBOX` marker
//! is set inside the namespace so the transform is observable in tests.
//!
//! **One root policy governs the shell too** (`docs/ROADMAP.md`:643). The shell
//! namespace mounts the filesystem read-only and re-binds every root the policy
//! attaches writable, so the shell's writable set is the file tools' writable
//! set and not the work directory alone. Binding only the work directory left
//! an attached root readable but read-only in shell while the file tools wrote
//! it, and that divergence is silent: the mount is read-only, the write fails
//! with `EROFS`, and the command still exits 0.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use agent_loop::action::CodeAction;

/// The HOME the evaluation namespace exports (a private tmpfs directory). The preflight of the
/// evaluation namespace compares against it, so the value has one source of truth here.
pub const EVALUATION_HOME: &str = "/home/user";

/// The sandbox policy for a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SandboxPolicy {
    /// No sandbox. The default so the workspace suite is unaffected.
    #[default]
    None,
    /// `bwrap`/`unshare` namespace around shell commands.
    Namespace,
    /// Restricted `bwrap` view for untrusted evaluation processes.
    Evaluation,
    /// Declared, not implemented at W02 (fails closed).
    Landlock,
    /// Declared, not implemented at W02 (fails closed).
    Seatbelt,
}

/// The roots the shell may WRITE, as one value.
///
/// `docs/ROADMAP.md`:643 requires one root policy to govern file tools, search
/// and shell alike, so the shell's writable set is the policy's ATTACHED ROOTS
/// — the same roots the path jail contains — rather than the work directory
/// alone. [`WritableRoots::new`] is the shape the session root policy's one
/// constructor produces (`RootPolicy::new` attaches the cwd and nothing else), so
/// the single-root shell view and the file tools' view are one value, not two
/// policies that happen to agree today.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WritableRoots {
    cwd: PathBuf,
    roots: Vec<PathBuf>,
}

impl WritableRoots {
    /// The policy's attached roots, deduplicated with the cwd first. A set the
    /// sandbox cannot express as written is refused, never narrowed: a shell
    /// that mounted fewer roots than the policy names would be the silent
    /// `EROFS` this type exists to remove.
    ///
    /// The one-root call is `new(work_dir, &[work_dir])`, which is the shape the
    /// session root policy's own constructor produces (`RootPolicy::new` attaches
    /// the cwd and nothing else).
    pub(crate) fn new(cwd: &Path, roots: &[PathBuf]) -> Result<Self, String> {
        if roots.is_empty() {
            return Err(
                "sandbox root policy attaches no root; refusing to run with no writable root"
                    .into(),
            );
        }
        if !roots.iter().any(|root| root == cwd) {
            return Err(format!(
                "sandbox root policy attaches {} root(s) but not the cwd {}; \
                 refusing to start a shell in a directory it may not write",
                roots.len(),
                cwd.display()
            ));
        }
        // The cwd is the first root by the check above, so the mount list starts
        // where the shell starts and the two never disagree about order.
        let mut ordered: Vec<PathBuf> = Vec::with_capacity(roots.len());
        ordered.push(cwd.to_path_buf());
        for root in roots {
            if !ordered.contains(root) {
                ordered.push(root.clone());
            }
        }
        Ok(Self {
            cwd: cwd.to_path_buf(),
            roots: ordered,
        })
    }

    /// Where the shell starts, and the first writable root.
    pub(crate) fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// Every attached root, deduplicated, in policy order.
    pub(crate) fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// Every root must exist NOW. `bwrap --bind` of an absent path leaves the
    /// mount missing, so a write under it fails on the PARENT's mount — the
    /// same read-only divergence with a different message. Refusing here gives
    /// the refusal a policy-shaped reason instead of `bwrap`'s.
    fn check_present(&self) -> Result<(), String> {
        for root in self.roots() {
            if !root.is_dir() {
                return Err(format!(
                    "sandbox root policy attaches {}, which is not a directory; \
                     refusing to run with a root the sandbox cannot bind",
                    root.display()
                ));
            }
        }
        Ok(())
    }
}

/// Transform a validated action under the policy. An unavailable policy is a
/// typed refusal, never an unsandboxed execution.
///
/// `work_dir` is the cwd AND the only attached root, which is what the session
/// root policy seeds today. [`prepare_with_roots`] is the same transform over a
/// policy that has attached more than one root.
pub(crate) fn prepare(
    action: &CodeAction,
    policy: SandboxPolicy,
    work_dir: &Path,
) -> Result<CodeAction, String> {
    let attached = [work_dir.to_path_buf()];
    // Cannot refuse: the work directory is both the cwd and the attached root.
    // The same constructor the host uses for a wider policy builds this one, so
    // the single-root shell view is a RootPolicy-shaped value rather than a
    // second policy that happens to agree.
    let roots = WritableRoots::new(work_dir, &attached).map_err(|error| {
        format!("sandbox could not adopt the work directory as its only root: {error}")
    })?;
    prepare_with_roots(action, policy, &roots)
}

/// Transform a validated action under the policy AND the shell's own root
/// policy. The caller hands over the roots the file tools already govern, so the
/// shell cannot be narrower than the file tools — the divergence
/// `docs/ROADMAP.md`:643 forbids.
pub(crate) fn prepare_with_roots(
    action: &CodeAction,
    policy: SandboxPolicy,
    roots: &WritableRoots,
) -> Result<CodeAction, String> {
    match action {
        CodeAction::Bash { command } => {
            let wrapped = wrap_shell(command, policy, roots)?;
            Ok(CodeAction::Bash { command: wrapped })
        }
        // The sandbox governs process spawn (TRUST #5). File tools are
        // contained by the path jail, so non-shell actions pass through.
        other => Ok(other.clone()),
    }
}

/// Wrap a shell command under the policy. Pure and total over the policy.
pub(crate) fn wrap_shell(
    command: &str,
    policy: SandboxPolicy,
    roots: &WritableRoots,
) -> Result<String, String> {
    match policy {
        SandboxPolicy::None => Ok(command.to_string()),
        SandboxPolicy::Namespace => {
            let argv = namespace_argv(command, roots)?;
            Ok(argv.join(" "))
        }
        // The evaluation namespace is the UNTRUSTED candidate's view, not the
        // agent's own workspace: it deliberately mounts ONE tree at `/work` and
        // keeps `/tmp` and HOME on tmpfs. Attached roots stay out of it by
        // design, so the work directory is the cwd — unchanged from before.
        SandboxPolicy::Evaluation => {
            let argv = evaluation_argv(
                roots.cwd(),
                None,
                SourceMount::ReadWrite,
                "sh",
                &["-c", command],
            )?;
            let mut words = vec!["bwrap".to_string()];
            words.extend(argv.iter().map(|word| quote(&word.to_string_lossy())));
            Ok(words.join(" "))
        }
        SandboxPolicy::Landlock => Err(
            "sandbox policy Landlock is not implemented at W02; refusing to run unsandboxed".into(),
        ),
        SandboxPolicy::Seatbelt => Err(
            "sandbox policy Seatbelt is only available on macOS; refusing to run unsandboxed"
                .into(),
        ),
    }
}

/// The shell namespace as a word list, so a test can read the mount set
/// without parsing quoted text.
///
/// The filesystem is mounted READ-ONLY and then every attached root is
/// re-bound WRITABLE at its own path. `bwrap` applies mount operations in
/// order, so each `--bind` overrides the `--ro-bind / /` beneath it at the same
/// destination: that is what makes a write into an attached root succeed where
/// the file tools allow one, while every other path stays read-only. `--chdir`
/// comes after the binds so the shell starts in a writable directory.
fn namespace_argv(command: &str, roots: &WritableRoots) -> Result<Vec<String>, String> {
    roots.check_present()?;
    let mut argv = vec![
        "bwrap".to_string(),
        "--ro-bind".to_string(),
        "/".to_string(),
        "/".to_string(),
    ];
    for root in roots.roots() {
        let root = quote(&root.to_string_lossy());
        argv.extend(["--bind".to_string(), root.clone(), root.to_string()]);
    }
    argv.extend([
        "--chdir".to_string(),
        quote(&roots.cwd().to_string_lossy()),
        "--unshare-all".to_string(),
        "--die-with-parent".to_string(),
        "--setenv".to_string(),
        "INTENT_SANDBOX".to_string(),
        "namespace".to_string(),
        "--".to_string(),
        "sh".to_string(),
        "-lc".to_string(),
        quote(command),
    ]);
    Ok(argv)
}

/// How the candidate tree is mounted into the evaluation namespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceMount {
    /// The model's editing sandbox: `work` is host-backed writable storage.
    ReadWrite,
    /// Grading: the source tree is bound read-only so the graded bytes cannot
    /// be rewritten by the process they are being graded by.
    ReadOnly,
}

/// Construct a process inside the evaluation namespace. The namespace exposes
/// `/usr` read-only, a minimal device and proc view, `/tmp` and HOME as tmpfs,
/// and only `work` as host-backed writable storage. `--unshare-all` isolates
/// network, IPC, PID and user namespaces; `--die-with-parent` kills the entire
/// sandbox process family with its owner.
pub fn evaluation_command(work: &Path, program: &str, args: &[&str]) -> Result<Command, String> {
    let argv = evaluation_argv(work, None, SourceMount::ReadWrite, program, args)?;
    let mut command = Command::new("bwrap");
    command.args(argv);
    Ok(command)
}

/// Construct the grading process for a candidate. It shares the evaluation
/// namespace and the writable `/tmp` and HOME tmpfs mounts, but binds the
/// graded source tree read-only: a candidate import cannot rewrite the bytes
/// the oracle grades, and cannot persist state into its own source directory.
/// Scratch and temp remain writable, so harmless candidate artifacts still run.
pub fn grading_command(work: &Path, program: &str, args: &[&str]) -> Result<Command, String> {
    let argv = evaluation_argv(work, None, SourceMount::ReadOnly, program, args)?;
    let mut command = Command::new("bwrap");
    command.args(argv);
    Ok(command)
}

/// Like [`grading_command`], but also binds the task's READ-ONLY asset directory
/// at the deterministic `/grader` and exports `TASK_DIR=/grader`. A legacy
/// grader can then read its task assets without the host tree (and without the
/// enclosing repository) ever becoming visible. No fallback: a missing
/// `assets` directory is an error, exactly as for `work`.
pub fn grading_command_with_assets(
    work: &Path,
    assets: &Path,
    program: &str,
    args: &[&str],
) -> Result<Command, String> {
    if !assets.is_dir() {
        return Err(format!(
            "grading asset directory is unavailable: {}",
            assets.display()
        ));
    }
    let argv = evaluation_argv(work, Some(assets), SourceMount::ReadOnly, program, args)?;
    let mut command = Command::new("bwrap");
    command.args(argv);
    Ok(command)
}

fn evaluation_argv(
    work: &Path,
    assets: Option<&Path>,
    mount: SourceMount,
    program: &str,
    args: &[&str],
) -> Result<Vec<OsString>, String> {
    if !work.is_dir() {
        return Err(format!(
            "evaluation work directory is unavailable: {}",
            work.display()
        ));
    }
    let mut argv = vec![
        OsString::from("--die-with-parent"),
        OsString::from("--unshare-all"),
        OsString::from("--ro-bind"),
        OsString::from("/usr"),
        OsString::from("/usr"),
        OsString::from("--symlink"),
        OsString::from("usr/bin"),
        OsString::from("/bin"),
        OsString::from("--symlink"),
        OsString::from("usr/lib"),
        OsString::from("/lib"),
        OsString::from("--symlink"),
        OsString::from("usr/lib64"),
        OsString::from("/lib64"),
        OsString::from("--dev"),
        OsString::from("/dev"),
        OsString::from("--proc"),
        OsString::from("/proc"),
        OsString::from("--tmpfs"),
        OsString::from("/tmp"),
        OsString::from("--dir"),
        OsString::from("/home"),
        OsString::from("--tmpfs"),
        OsString::from("/home"),
        OsString::from("--dir"),
        OsString::from(EVALUATION_HOME),
        OsString::from("--dir"),
        OsString::from("/etc"),
    ];
    // The dynamic loader may consult this cache. It contains library paths,
    // not credentials or user configuration, and is mounted read-only.
    if Path::new("/etc/ld.so.cache").is_file() {
        argv.extend(["--ro-bind", "/etc/ld.so.cache", "/etc/ld.so.cache"].map(OsString::from));
    }
    if let Some(assets) = assets {
        argv.extend([
            OsString::from("--ro-bind"),
            assets.as_os_str().to_owned(),
            OsString::from("/grader"),
        ]);
    }
    let source_binding = match mount {
        SourceMount::ReadWrite => "--bind",
        SourceMount::ReadOnly => "--ro-bind",
    };
    argv.extend([
        OsString::from(source_binding),
        work.as_os_str().to_owned(),
        OsString::from("/work"),
        OsString::from("--chdir"),
        OsString::from("/work"),
        OsString::from("--clearenv"),
        OsString::from("--setenv"),
        OsString::from("PATH"),
        OsString::from("/usr/bin:/bin"),
        OsString::from("--setenv"),
        OsString::from("HOME"),
        OsString::from(EVALUATION_HOME),
        OsString::from("--setenv"),
        OsString::from("TMPDIR"),
        OsString::from("/tmp"),
        OsString::from("--setenv"),
        OsString::from("INTENT_SANDBOX"),
        OsString::from("evaluation"),
    ]);
    if assets.is_some() {
        argv.extend([
            OsString::from("--setenv"),
            OsString::from("TASK_DIR"),
            OsString::from("/grader"),
        ]);
    }
    argv.push(OsString::from("--"));
    argv.push(OsString::from(program));
    argv.extend(args.iter().map(OsString::from));
    Ok(argv)
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    /// A private directory under the system temp directory, removed on drop, so
    /// a namespace test never writes into a shared path.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "intent-sandbox-{label}-{}-{}",
                std::process::id(),
                NEXT_DIR.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create scratch directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn join(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A cwd plus two further attached roots, all real directories, so the
    /// namespace is exercised on a mount set that exists.
    fn three_roots(label: &str) -> (Scratch, Scratch, Scratch) {
        let cwd = Scratch::new(&format!("{label}-cwd"));
        let a = Scratch::new(&format!("{label}-a"));
        let b = Scratch::new(&format!("{label}-b"));
        (cwd, a, b)
    }

    /// The one-root policy, which is what `RootPolicy::new(cwd)` produces.
    fn single(work_dir: &Path) -> WritableRoots {
        WritableRoots::new(work_dir, &[work_dir.to_path_buf()])
            .expect("the work directory is its own attached root")
    }

    fn policy_of(cwd: &Path, attached: &[&Path]) -> WritableRoots {
        let roots = std::iter::once(cwd.to_path_buf())
            .chain(attached.iter().map(|p| (*p).to_path_buf()))
            .collect::<Vec<_>>();
        WritableRoots::new(cwd, &roots).expect("policy")
    }

    /// Whether the shell namespace can be entered on THIS host, probed through
    /// the transform itself. No skip: an absent runtime is a refusal with an
    /// attributable diagnostic, the rule
    /// `crates/intent-cli/tests/platform_namespace.rs` already follows.
    fn namespace_available(cwd: &Path) -> Result<(), String> {
        let command = wrap_shell(
            "printf namespace-ok",
            SandboxPolicy::Namespace,
            &policy_of(cwd, &[]),
        )
        .map_err(|error| format!("could not build the shell namespace: {error}"))?;
        let output = std::process::Command::new("sh")
            .arg("-c")
            .arg(&command)
            .output()
            .map_err(|error| format!("`bwrap` is not executable on this host: {error}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "`bwrap` could not create an isolated namespace (status {}): {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
                    .lines()
                    .filter(|line| !line.contains("Permission denied"))
                    .collect::<Vec<_>>()
                    .join("; ")
            ))
        }
    }

    #[test]
    fn none_is_the_identity() {
        let cmd =
            wrap_shell("echo hi", SandboxPolicy::None, &single(Path::new("/w"))).expect("wrap");
        assert_eq!(cmd, "echo hi");
    }

    #[test]
    fn namespace_wraps_with_bwrap_and_the_work_dir() {
        let work = std::env::temp_dir();
        let cmd = wrap_shell(
            "echo $INTENT_SANDBOX",
            SandboxPolicy::Namespace,
            &single(&work),
        )
        .expect("wrap");
        assert!(cmd.starts_with("bwrap "), "{cmd}");
        assert!(cmd.contains(&quote(&work.to_string_lossy())), "{cmd}");
        assert!(cmd.contains("--unshare-all"), "{cmd}");
        assert!(cmd.contains("INTENT_SANDBOX namespace"), "{cmd}");
    }

    #[test]
    fn evaluation_policy_uses_the_restricted_mount_view() {
        let work = std::env::temp_dir();
        let cmd =
            wrap_shell("printf safe", SandboxPolicy::Evaluation, &single(&work)).expect("wrap");
        assert!(cmd.starts_with("bwrap "), "{cmd}");
        assert!(cmd.contains("--clearenv"), "{cmd}");
        assert!(cmd.contains("--unshare-all"), "{cmd}");
        assert!(cmd.contains("'--tmpfs' '/home'"), "{cmd}");
        // The bind SOURCE is the work directory, so the expectation is derived
        // from the same path: naming `/tmp` as a literal would only hold when
        // TMPDIR is unset. `quote` is the transform's own word quoting, so the
        // expected word matches however the path spells itself.
        let expected = format!("'--bind' {} '/work'", quote(&work.to_string_lossy()));
        assert!(cmd.contains(&expected), "expected {expected}: {cmd}");
        assert!(!cmd.contains("'--ro-bind' '/' '/'"), "{cmd}");
    }

    /// **The row's mount-set control.** Every attached root gets its OWN
    /// `--bind src dst` triple, and the read-only `/` mount appears exactly
    /// once. Drops to red if the loop over the roots is removed, or if a root is
    /// bound read-only, or if the base mount is widened.
    #[test]
    fn every_attached_root_is_bound_writable_over_one_read_only_filesystem() {
        let (cwd, a, b) = three_roots("argv");
        let policy = policy_of(cwd.path(), &[a.path(), b.path()]);
        let argv = namespace_argv("true", &policy).expect("argv");

        let writable = |root: &Path| {
            let quoted = quote(&root.to_string_lossy());
            argv.windows(3)
                .any(|triple| triple[0] == "--bind" && triple[1] == quoted && triple[2] == quoted)
        };
        for root in [cwd.path(), a.path(), b.path()] {
            assert!(
                writable(root),
                "{} is not bound writable: {argv:?}",
                root.display()
            );
        }
        let binds = argv.iter().filter(|word| word.as_str() == "--bind").count();
        assert_eq!(binds, 3, "one writable bind per attached root: {argv:?}");
        assert_eq!(
            argv.windows(3)
                .filter(|triple| *triple == ["--ro-bind", "/", "/"])
                .count(),
            1,
            "exactly one read-only filesystem mount: {argv:?}"
        );
        // The shell starts in a root it may write, after every bind is placed.
        let chdir = argv
            .iter()
            .position(|word| word == "--chdir")
            .expect("--chdir");
        assert!(
            chdir
                > argv
                    .iter()
                    .rposition(|word| word == "--bind")
                    .expect("--bind"),
            "the chdir must follow the binds: {argv:?}"
        );
        assert_eq!(&argv[chdir + 1], &quote(&cwd.path().to_string_lossy()));
    }

    /// A duplicated root is bound once, so the mount set stays a faithful image
    /// of the policy rather than a count that drifts from it.
    #[test]
    fn a_repeated_root_is_bound_once() {
        let (cwd, a, _b) = three_roots("dup");
        let policy = WritableRoots::new(
            cwd.path(),
            &[
                cwd.path().to_path_buf(),
                a.path().to_path_buf(),
                a.path().to_path_buf(),
            ],
        )
        .expect("policy");
        let argv = namespace_argv("true", &policy).expect("argv");
        assert_eq!(policy.roots().len(), 2, "{:?}", policy.roots());
        assert_eq!(
            argv.iter().filter(|word| word.as_str() == "--bind").count(),
            2
        );
    }

    /// **The row's end-to-end test.** A write into EACH attached root through the
    /// shell SUCCEEDS — the file exists on the host afterwards — while a write
    /// into a directory no root attaches FAILS. The second half is what keeps the
    /// first honest: a mount set that made the whole filesystem writable would
    /// satisfy "the attached write worked" too.
    #[test]
    fn a_write_into_an_attached_root_through_the_shell_succeeds_and_one_outside_does_not() {
        let (cwd, a, b) = three_roots("rw");
        let outside = Scratch::new("rw-outside");
        if let Err(reason) = namespace_available(cwd.path()) {
            panic!("{reason}");
        }
        let policy = policy_of(cwd.path(), &[a.path(), b.path()]);

        let script = format!(
            "printf cwd > '{}'; printf a > '{}'; printf b > '{}'; printf x > '{}'; printf done",
            cwd.join("cwd.txt").display(),
            a.join("a.txt").display(),
            b.join("b.txt").display(),
            outside.join("x.txt").display(),
        );
        let command = wrap_shell(&script, SandboxPolicy::Namespace, &policy).expect("wrap");
        let output = std::process::Command::new("sh")
            .arg("-c")
            .arg(&command)
            .output()
            .expect("run the wrapped command");

        assert!(
            output.status.success(),
            "the wrapped command failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        // A missing file is the whole failure mode this row exists to catch, and
        // on its own it says only "nothing was written". The shell's own stderr
        // carries the CAUSE (`Read-only file system`) that a bare assertion would
        // throw away, so the diagnostic quotes it.
        let shell_stderr = String::from_utf8_lossy(&output.stderr)
            .lines()
            .filter(|line| !line.contains("/dev/null"))
            .collect::<Vec<_>>()
            .join("; ");
        for (root, name, body) in [
            (cwd.path(), "cwd.txt", "cwd"),
            (a.path(), "a.txt", "a"),
            (b.path(), "b.txt", "b"),
        ] {
            let written = root.join(name);
            assert_eq!(
                std::fs::read_to_string(&written).unwrap_or_else(|error| {
                    panic!(
                        "{}: a write the file tools allow must succeed in shell: {error}; \
                         the shell said: {shell_stderr}",
                        written.display()
                    )
                }),
                body,
                "{} holds the wrong bytes",
                written.display()
            );
        }
        assert!(
            !outside.join("x.txt").exists(),
            "a directory no root attaches must stay read-only in shell"
        );
    }

    /// An attached root the sandbox cannot mount is refused by name. Each case
    /// is a policy the transform cannot express as written; narrowing it instead
    /// would put back the silent read-only mount.
    #[test]
    fn a_policy_the_sandbox_cannot_express_is_refused_by_name() {
        let (cwd, a, _b) = three_roots("refuse");
        let missing = cwd.join("not-there");

        let empty = WritableRoots::new(cwd.path(), &[]);
        let refusal = empty.expect_err("a policy with no attached root is refused");
        assert_eq!(
            refusal,
            "sandbox root policy attaches no root; refusing to run with no writable root"
        );

        let detached = WritableRoots::new(a.path(), &[cwd.path().to_path_buf()]);
        let refusal = detached.expect_err("a cwd outside the attached roots is refused");
        assert!(
            refusal.contains("not the cwd") && refusal.contains(&a.path().display().to_string()),
            "the refusal names the cause and the cwd: {refusal}"
        );

        let absent = WritableRoots::new(cwd.path(), &[cwd.path().to_path_buf(), missing.clone()])
            .expect("policy with a missing root is constructible");
        let refusal = wrap_shell("echo hi", SandboxPolicy::Namespace, &absent)
            .expect_err("a root that does not exist is refused");
        assert!(
            refusal.contains("not a directory") && refusal.contains(&missing.display().to_string()),
            "the refusal names the root it cannot bind: {refusal}"
        );
    }

    #[test]
    fn grading_command_binds_the_source_read_only_and_keeps_scratch_writable() {
        let work = std::env::temp_dir();
        let argv =
            evaluation_argv(&work, None, SourceMount::ReadOnly, "python3", &[]).expect("argv");
        let words: Vec<String> = argv
            .iter()
            .map(|word| word.to_string_lossy().into_owned())
            .collect();
        let source = work.to_string_lossy().into_owned();
        assert!(
            words
                .windows(3)
                .any(|triple| triple == ["--ro-bind", source.as_str(), "/work"]),
            "grading must bind the source read-only: {words:?}"
        );
        assert!(
            !words
                .windows(3)
                .any(|triple| triple == ["--bind", source.as_str(), "/work"]),
            "grading must not bind the source read-write: {words:?}"
        );
        assert!(
            words.windows(2).any(|pair| pair == ["--tmpfs", "/tmp"]),
            "private temp must stay writable: {words:?}"
        );
        assert!(
            words
                .windows(3)
                .any(|triple| triple == ["--setenv", "TMPDIR", "/tmp"]),
            "TMPDIR must stay writable: {words:?}"
        );
    }

    #[test]
    fn unimplemented_policies_fail_closed() {
        for policy in [SandboxPolicy::Landlock, SandboxPolicy::Seatbelt] {
            assert!(wrap_shell("echo hi", policy, &single(Path::new("/w"))).is_err());
        }
    }

    #[test]
    fn grading_command_with_assets_binds_them_read_only_at_grader() {
        let work = std::env::temp_dir();
        let assets = std::env::temp_dir();
        let command =
            grading_command_with_assets(&work, &assets, "sh", &["-c", "true"]).expect("command");
        let joined = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(joined.contains("--ro-bind"), "{joined}");
        assert!(joined.contains("/grader"), "{joined}");
        assert!(
            joined.contains("TASK_DIR /grader"),
            "TASK_DIR must be exported at /grader: {joined}"
        );
    }
}
