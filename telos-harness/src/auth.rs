//! `authorize_action` — the one policy, in one place.
//!
//! This is the function the old `~/.claude/hooks/harness-gate.sh` header
//! complained was never called: it kept saying the richer Rust
//! `authorize_action` (destructive-command set, machine floor, freshness) should
//! own the decision while the bash hook re-implemented "its own read-only
//! allowlist, its own upward walk". Then `syndesi harness auth` was deleted
//! outright and the hook's bash classifier became the *only* implementation, with
//! a comment saying it "belongs back in the engine". This is it, in the engine.
//!
//! The decision order is the order the working gate used, because the order is
//! the policy:
//!
//! 1. **The machine floor.** A target whose path trips a rank-0 floor pattern is
//!    refused outright — no harness, phase or task changes that.
//! 2. **The destructive floor.** A destructive command is refused outright.
//! 3. **Reads.** A command that is entirely read-only is allowed with no harness
//!    at all, and so is the harness CLI itself. Both exemptions exist because
//!    without them the loop cannot start: an agent cannot describe a task it is
//!    not allowed to read the repo for, and cannot generate a harness through a
//!    gate that demands one.
//! 4. **Freshness.** Absent or STALE is refused. This is the engine's own
//!    verdict, relayed — not a second copy of the rule.
//! 5. **Everything else is allowed**, because a FRESH harness is exactly the
//!    authorisation to mutate.

use crate::policy_tables::{self, DestructiveClass};
use crate::record::Freshness;

/// The destructive-command classes compiled into the binary: the bootstrap tables, what the floor reads when
/// no policy is deployed (`policy_tables`). The same ten classes `policy/harness-policy.toml` carries under
/// `[destructive_commands]`; a deployed artefact's copy replaces them for the process.
pub const BOOTSTRAP_DESTRUCTIVE: &[DestructiveClass] = &[
    DestructiveClass {
        id: "fork bomb",
        markers: &[":(){:|:&};:", ":(){"],
        ..DestructiveClass::empty("fork bomb")
    },
    DestructiveClass {
        id: "sudo",
        programs: &["sudo"],
        ..DestructiveClass::empty("sudo")
    },
    DestructiveClass {
        id: "power (shutdown, reboot, halt, poweroff)",
        programs: &["shutdown", "reboot", "halt", "poweroff"],
        ..DestructiveClass::empty("power (shutdown, reboot, halt, poweroff)")
    },
    DestructiveClass {
        id: "disk or account destruction",
        programs: &["fdisk", "parted", "wipefs", "userdel"],
        ..DestructiveClass::empty("disk or account destruction")
    },
    DestructiveClass {
        id: "mkfs",
        program_prefix: Some("mkfs"),
        ..DestructiveClass::empty("mkfs")
    },
    DestructiveClass {
        id: "dd",
        programs: &["dd"],
        // The device targets, and any `if=` at all: the TypeScript half refused a dd reading
        // from a file image too, and a dd that reads an arbitrary file can overwrite one.
        any_argument_prefix: &["of=/dev/", "if=/dev/", "if="],
        ..DestructiveClass::empty("dd")
    },
    DestructiveClass {
        id: "world-writable root",
        programs: &["chmod"],
        any_argument: &["-R", "-r"],
        all_arguments: &["777"],
        ..DestructiveClass::empty("world-writable root")
    },
    DestructiveClass {
        id: "recursive-force-delete of a root",
        programs: &["rm"],
        recursive_short_cluster_letters: &["r", "f"],
        recursive_long_flags: &["--recursive", "--force"],
        root_targets: &["", "~", "$HOME", "*"],
        ..DestructiveClass::empty("recursive-force-delete of a root")
    },
    DestructiveClass {
        // The TypeScript half's first alternative: a recursive delete of ANY target, force or
        // not (`rm -rf build`, `rm -r notes`, `rm --recursive x`). A class with recursive flags
        // and no root targets is the any-target rule: `root_targets` empty means every target.
        id: "recursive-delete",
        programs: &["rm"],
        recursive_short_cluster_letters: &["r"],
        recursive_long_flags: &["--recursive"],
        root_targets: &[],
        ..DestructiveClass::empty("recursive-delete")
    },
    DestructiveClass {
        // 777 on anything, chmod or chown, with or without -R (the TypeScript half's
        // `\b(chmod|chown)\b.*\b777\b`). The root class above stays the more specific id.
        id: "world-writable",
        programs: &["chmod", "chown"],
        all_arguments: &["777"],
        ..DestructiveClass::empty("world-writable")
    },
    DestructiveClass {
        // The filesystem check tool: it can repair (write) a mounted filesystem.
        id: "filesystem-check",
        programs: &["fsck"],
        ..DestructiveClass::empty("filesystem-check")
    },
    DestructiveClass {
        id: "force-push",
        programs: &["git"],
        all_arguments: &["push"],
        any_argument: &["--force", "-f", "--mirror", "--force-with-lease"],
        any_argument_prefix: &["+refs/"],
        ..DestructiveClass::empty("force-push")
    },
    DestructiveClass {
        id: "disk write",
        redirects: &[">", ">>"],
        target_prefixes: &["/dev/sd", "/dev/nvme"],
        ..DestructiveClass::empty("disk write")
    },
];

/// The only two directions a refusal can point, and the target it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// `Edit` / `Write` / `NotebookEdit`, with the file path.
    Edit { path: String },
    /// A shell command.
    Bash { command: String },
}

impl Action {
    pub fn kind(&self) -> &'static str {
        match self {
            Action::Edit { .. } => "edit",
            Action::Bash { .. } => "bash",
        }
    }

}

/// Why the engine said no — and which rule said it, so a refusal can be argued
/// with instead of guessed at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow { reason: String },
    Refuse { rule: Rule, detail: String },
}

/// The rule that refused. `MachineFloor` and `Destructive` are absolute;
/// `Absent` and `Stale` are the loop saying HARNESS comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    MachineFloor,
    Destructive,
    Absent,
    Stale,
}

impl Rule {
    pub fn name(&self) -> &'static str {
        match self {
            Rule::MachineFloor => "machine-floor",
            Rule::Destructive => "destructive-command",
            Rule::Absent => "no-harness",
            Rule::Stale => "stale-harness",
        }
    }
}

impl Verdict {
    pub fn allowed(&self) -> bool {
        matches!(self, Verdict::Allow { .. })
    }

    /// Claude Code's PreToolUse contract: 0 allows, 2 blocks and shows stderr to
    /// the model.
    pub fn exit_code(&self) -> i32 {
        if self.allowed() {
            0
        } else {
            2
        }
    }

    /// The line a hook prints. Empty when allowed, so a passing gate is silent.
    pub fn message(&self) -> String {
        match self {
            Verdict::Allow { .. } => String::new(),
            Verdict::Refuse { rule, detail } => {
                format!("[harness] blocked ({}): {detail}", rule.name())
            }
        }
    }
}

/// The decision for one action, given the freshness of the harness that owns the
/// repository the action runs in.
pub fn authorize(freshness: &Freshness, action: &Action) -> Verdict {
    match action {
        Action::Edit { path } => {
            if let Some((needle, text)) = floor_trip(path) {
                return Verdict::Refuse {
                    rule: Rule::MachineFloor,
                    detail: format!("{text} — the target is `{path}` (pattern `{needle}`). Rank 0: no harness authorises this."),
                };
            }
        }
        Action::Bash { command } => {
            if let Some(rule) = destructive(command) {
                return Verdict::Refuse {
                    rule: Rule::Destructive,
                    detail: format!(
                        "`{rule}` is a destructive command and is never run (rank 0 floor)."
                    ),
                };
            }
            if is_read_only(command) {
                return Verdict::Allow {
                    reason: "read-only".into(),
                };
            }
        }
    }
    match freshness {
        Freshness::Fresh => Verdict::Allow { reason: "fresh harness".into() },
        Freshness::Absent => Verdict::Refuse {
            rule: Rule::Absent,
            detail: format!(
                "no harness for this key, and {} is not read-only. The loop starts at HARNESS:\
                 \n  telos-hook harness generate \"<task>\" --task-id <task-id> --repo <repo>",
                what_is_gated(action)
            ),
        },
        Freshness::Stale { reason } => Verdict::Refuse {
            rule: Rule::Stale,
            detail: format!(
                "the harness is STALE or belongs to a different task — {reason}. Re-generate it for this task:\
                 \n  telos-hook harness generate \"<task>\" --task-id <task-id> --repo <repo>"
            ),
        },
    }
}

/// What a refusal should name: the segment that is actually gated, not the first word of
/// the line. `cd /repo && cargo build` is refused for the `cargo`, and saying "`cd` is
/// not read-only" would send an agent to argue with the wrong half of its command.
fn what_is_gated(action: &Action) -> String {
    match action {
        Action::Edit { path } => format!("`{path}`"),
        Action::Bash { command } => {
            for seg in segments(command) {
                if writes_via_redirect(&seg) {
                    return "a shell redirection".to_string();
                }
                if !segment_is_read_only(&seg) {
                    let word = seg.split_whitespace().next().unwrap_or("");
                    let name = word.rsplit('/').next().unwrap_or(word);
                    return format!("`{name}`");
                }
            }
            "this command".to_string()
        }
    }
}

/// The machine floor. Only `.git` uses component/resolved-path matching;
/// every other needle retains its original whole-string substring semantics.
/// Relative edit paths are OS paths relative to this process's working directory
/// (not shell expressions). Resolution errors refuse, including dangling links.
/// Security precondition: cwd, prefixes and symlinks must stay stable through
/// the eventual write. Missing suffixes are prospective only; no filesystem
/// identity is held and concurrent replacement/hard-link aliases are not covered.
pub fn floor_trip(path: &str) -> Option<(&'static str, &'static str)> {
    let mut unresolved = None;
    for &(needle, text) in crate::compile::MACHINE_FLOOR {
        if needle == ".git" {
            match git_path_trip(path) {
                Ok(true) => return Some((needle, text)),
                Ok(false) => {}
                // An error is a refusal, but must not hide an existing later
                // substring floor's reason (e.g. `.claude` in a malformed path).
                Err(_) => unresolved = Some((needle, text)),
            }
        } else if path.contains(needle) {
            return Some((needle, text));
        }
    }
    unresolved
}

fn has_git_component(path: &std::path::Path) -> bool {
    path.components()
        .any(|c| c == std::path::Component::Normal(std::ffi::OsStr::new(".git")))
}

/// Resolve each existing prefix *before* processing `..`: normalizing first
/// could erase a symlink into `.git`. A missing normal suffix is a prospective
/// new target, but `..` across a missing prefix is unresolvable and fails closed.
/// SECURITY PRECONDITION: the caller must keep the path namespace (including
/// cwd, existing prefixes and symlinks) stable from this check through the write.
/// A missing suffix is only a prospective-create decision under that condition;
/// it is not bound to any future inode. This preflight holds no filesystem
/// identity, is not a race-safe write jail, and does not identify hard links.
fn git_path_trip(path: &str) -> std::io::Result<bool> {
    use std::io::{Error, ErrorKind};
    use std::path::{Component, Path, PathBuf};

    let invalid = || Error::new(ErrorKind::InvalidInput, "unresolvable edit path");
    if path.is_empty() || path.contains('\0') {
        return Err(invalid());
    }
    let target = Path::new(path);
    if has_git_component(target) {
        return Ok(true);
    }
    let absolute = if target.is_absolute() {
        target.to_path_buf()
    } else {
        std::env::current_dir()?.join(target)
    };
    if !absolute.is_absolute() {
        return Err(invalid());
    }
    if has_git_component(&absolute) {
        return Ok(true);
    }
    let mut resolved = PathBuf::new();
    let mut missing = false;
    let mut directory = true;
    for component in absolute.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => resolved.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if missing || !directory {
                    return Err(invalid());
                }
                resolved.pop(); // At a filesystem root, `..` stays at that root.
            }
            Component::Normal(name) => {
                if !directory {
                    return Err(invalid());
                }
                resolved.push(name);
                if missing {
                    continue;
                }
                match std::fs::symlink_metadata(&resolved) {
                    Ok(_) => {
                        resolved = resolved.canonicalize()?;
                        if has_git_component(&resolved) {
                            return Ok(true);
                        }
                        directory = std::fs::metadata(&resolved)?.is_dir();
                    }
                    Err(e) if e.kind() == ErrorKind::NotFound => missing = true,
                    Err(e) => return Err(e),
                }
            }
        }
    }
    // Components discard a final slash or `/.`, but the OS requires a directory.
    if !missing && !directory && (path.ends_with(std::path::MAIN_SEPARATOR) || path.ends_with("/."))
    {
        return Err(invalid());
    }
    Ok(false)
}

/// The destructive-command floor, judged against the classes in force (`policy_tables::tables().destructive`:
/// the deployed artefact's, else the compiled-in bootstrap ones). Matched against the **command position** of
/// each segment — the program being run — not against the raw text, because a command that merely *mentions* a
/// destructive program (a document being written about `sudo`, a grep for `shutdown`) is not a destructive
/// command, and a gate that refuses those is the pressure that produces a bypass.
pub fn destructive(command: &str) -> Option<&'static str> {
    destructive_by(&policy_tables::tables().destructive, command)
}

/// [`destructive`] over an explicit class table. Each class is asked in turn; the first that fires names the
/// command. A class with `markers` is judged on the whole command; every other class on the command position of
/// each segment, then on its argument conditions.
pub fn destructive_by(classes: &[DestructiveClass], command: &str) -> Option<&'static str> {
    // A marker has no command position worth speaking of (a fork bomb).
    let flattened = command.replace(' ', "");
    for class in classes {
        if class.markers.iter().any(|m| flattened.contains(*m)) {
            return Some(class.id);
        }
    }
    for seg in segments(command) {
        let trimmed = strip_prefixes(&seg);
        let words: Vec<&str> = trimmed.split_whitespace().collect();
        let Some(first) = words.first() else { continue };
        let program = first.rsplit('/').next().unwrap_or(first);
        for class in classes {
            if class.markers.is_empty() && class.redirects.is_empty() && !class.names(program) {
                continue;
            }
            if class.fires(program, &words) {
                return Some(class.id);
            }
        }
    }
    None
}

impl DestructiveClass {
    /// Does this class name this program?
    fn names(&self, program: &str) -> bool {
        self.programs.contains(&program)
            || self.program_prefix.is_some_and(|p| program.starts_with(p))
    }

    /// Do the segment's words (the program first) satisfy this class's conditions? A class that names no
    /// program and judges no redirection fires nothing; one that names the program fires when every condition
    /// it carries holds.
    fn fires(&self, program: &str, words: &[&str]) -> bool {
        let named = !self.programs.is_empty() || self.program_prefix.is_some();
        let args = if words.first() == Some(&program) {
            &words[1..]
        } else {
            words
        };
        if named {
            if !self.names(program) {
                return false;
            }
            // `any_argument` and `any_argument_prefix` are one pool of alternatives (a force-push is `--force`,
            // `-f`, `--mirror` OR a `+refs/` refspec); `all_arguments` below is the conjunction.
            let any = !self.any_argument.is_empty() || !self.any_argument_prefix.is_empty();
            if any
                && !args.iter().any(|w| {
                    self.any_argument.contains(w)
                        || self.any_argument_prefix.iter().any(|p| w.starts_with(p))
                })
            {
                return false;
            }
            if !self.all_arguments.is_empty()
                && !self.all_arguments.iter().all(|a| args.contains(a))
            {
                return false;
            }
            if (!self.recursive_short_cluster_letters.is_empty()
                || !self.recursive_long_flags.is_empty())
                && !recursive_delete_by(self, args)
            {
                return false;
            }
            return true;
        }
        // A redirection into a target the class names (a raw disk device).
        for (i, w) in args.iter().enumerate() {
            if self.redirects.contains(w)
                && args
                    .get(i + 1)
                    .is_some_and(|t| self.target_prefixes.iter().any(|p| t.starts_with(p)))
            {
                return true;
            }
        }
        false
    }
}

/// A recursive force delete aimed at a filesystem root, `~`, `$HOME` or `/*` — the delete a human cannot undo.
/// The flags and the literal roots come from the class; an absolute path of depth one or less is a root by
/// construction, whichever the table lists.
fn recursive_delete_by(class: &DestructiveClass, args: &[&str]) -> bool {
    let recursive = args.iter().any(|w| {
        w.starts_with('-')
            && !w.starts_with("--")
            && class
                .recursive_short_cluster_letters
                .iter()
                .all(|l| w.contains(*l))
    }) || class.recursive_long_flags.iter().any(|f| args.contains(f));
    if !recursive {
        return false;
    }
    if class.root_targets.is_empty() {
        return true; // the any-target rule
    }
    args.iter().filter(|w| !w.starts_with('-')).any(|target| {
        let t = target.trim_end_matches('/');
        let depth = t.split('/').filter(|c| !c.is_empty()).count();
        class.root_targets.contains(&t) || (t.starts_with('/') && depth <= 1)
    })
}

/// Strip `VAR=value`, `env`, `command`, `nice` and the like so the command
/// position is the program the segment will actually run.
fn strip_prefixes(seg: &str) -> String {
    let mut s = seg.trim().to_string();
    loop {
        let before = s.clone();
        if let Some(rest) = strip_assignment(&s) {
            s = rest.trim().to_string();
            continue;
        }
        for wrapper in ["env", "command", "nice", "timeout", "exec", "nohup"] {
            if let Some(rest) = strip_wrapper(&s, wrapper) {
                s = rest.trim().to_string();
                break;
            }
        }
        if s == before {
            return s;
        }
    }
}

/// The read-only commands the loop may always run. Deliberately a list of names,
/// not a pattern: an unknown command is mutating here, because the failure this
/// exists for was a gate that fell through to `exit 0`.
pub const READ_ONLY_COMMANDS: &[&str] = &[
    "ls",
    "cat",
    "head",
    "tail",
    "wc",
    "grep",
    "rg",
    "egrep",
    "fgrep",
    "find",
    "fd",
    "file",
    "stat",
    "du",
    "df",
    "pwd",
    "echo",
    "printf",
    "which",
    "command",
    "type",
    "date",
    "uname",
    "hostname",
    "env",
    "ps",
    "top",
    "uptime",
    "jq",
    "sed",
    "awk",
    "sort",
    "uniq",
    "cut",
    "tr",
    "diff",
    "realpath",
    "dirname",
    "basename",
    "readlink",
    "true",
    "test",
    "nproc",
    "free",
    "id",
    "whoami",
    "column",
    "less",
    "more",
    "xxd",
    "od",
    "strings",
    "nl",
    "tar",
    "unzip",
    "sha256sum",
    "cmp",
    // `cd` changes the shell's own working directory and nothing else, so it is a read in
    // the sense this gate cares about. It has to be here: `cd <dir> && telos-hook harness
    // generate …` is how an agent bootstraps a harness from another directory, and judging
    // it a mutation made the command need the harness it was about to create.
    "cd",
];

/// The `git` subcommands that cannot write.
const GIT_READ_ONLY: &[&str] = &[
    "status",
    "log",
    "diff",
    "show",
    "rev-parse",
    "ls-files",
    "ls-tree",
    "describe",
    "blame",
    "cat-file",
    "grep",
    "shortlog",
    "merge-base",
];

/// The `orca` (the agent-orchestrator IDE CLI) subcommands that cannot write, as
/// `(group, actions)`: `orca orchestration check|inbox`, `orca worktree ps`,
/// `orca bot list|item|work|chats|connectors`, `orca terminal list|read` and
/// `orca repo list`. These are how an agent finds out what it is supposed to be doing, so
/// they must work with no harness at all — the same reason reads are allowed at all.
/// Everything else under `orca` (send, create, kill, remove) mutates and is gated.
const ORCA_READ_ONLY: &[(&str, &[&str])] = &[
    ("orchestration", &["check", "inbox"]),
    ("worktree", &["ps", "list"]),
    ("bot", &["list", "item", "work", "chats", "connectors"]),
    ("terminal", &["list", "read"]),
    ("repo", &["list"]),
];

/// Is the whole command read-only? Every segment of a compound command must be,
/// so `ls && rm -rf x` is judged on the `rm`.
/// One command segment split into its executable and arguments.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Command<'a> {
    /// The executable's basename.
    pub name: &'a str,
    /// Everything after the executable.
    pub rest: &'a str,
    /// The segment after the wrappers were stripped, lowercased.
    pub lower: String,
}

/// The executable and arguments of one command segment, after leading
/// `VAR=value` assignments and the `env` / `command` / `nice` / `timeout`
/// wrappers. `None` for an empty segment. The binding floor uses it to judge a
/// harness-family executable by its own subcommand instead of inheriting the
/// bootstrap exemption `segment_is_read_only` gives that family.
pub(crate) fn executable_and_args(seg: &str) -> Option<Command<'_>> {
    let mut seg = seg.trim();
    loop {
        let before = seg;
        seg = seg.trim_start();
        if let Some(rest) = strip_assignment(seg) {
            seg = rest;
            continue;
        }
        for wrapper in ["env", "command", "nice", "timeout"] {
            if let Some(rest) = strip_wrapper(seg, wrapper) {
                seg = rest;
                break;
            }
        }
        if seg == before {
            break;
        }
    }
    let word = seg.split_whitespace().next()?;
    let name = word.rsplit('/').next().unwrap_or(word);
    let rest = seg[word.len().min(seg.len())..].trim();
    Some(Command {
        name,
        rest,
        lower: seg.to_ascii_lowercase(),
    })
}

pub fn is_read_only(command: &str) -> bool {
    let segments = segments(command);
    if segments.is_empty() {
        return false;
    }
    // A redirection makes any command a writer, whatever its name: `grep x f > out`
    // is not a read. `2>&1` and `-e '->'` style arrows do not trip this.
    for seg in &segments {
        if writes_via_redirect(seg) {
            return false;
        }
        if !segment_is_read_only(seg) {
            return false;
        }
    }
    true
}

fn writes_via_redirect(seg: &str) -> bool {
    let bytes: Vec<char> = seg.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '>' {
            let mut j = i + 1;
            if j < bytes.len() && bytes[j] == '>' {
                j += 1;
            }
            // `> file` and `>file` are both writes; `2>&1` and `>&2` are not.
            while j < bytes.len() && bytes[j].is_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] != '&' {
                return true;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    false
}

fn segment_is_read_only(seg: &str) -> bool {
    let Some(command) = executable_and_args(seg) else {
        return false;
    };
    let Command {
        name,
        rest,
        ref lower,
    } = command;

    // The harness CLI itself: gating it deadlocks the HARNESS rung.
    if matches!(name, "telos-hook" | "syndesi") {
        return true;
    }
    if name == "git" {
        let sub = rest.split_whitespace().next().unwrap_or("");
        return match sub {
            "branch" => git_branch_is_read_only(rest),
            "remote" => git_remote_is_read_only(rest),
            "worktree" => rest.trim_start_matches("worktree").trim() == "list",
            _ => GIT_READ_ONLY.contains(&sub) && !rest.contains("--output"),
        };
    }
    if matches!(name, "orca" | "orca-ide") {
        return orca_segment_is_read_only(rest);
    }
    if name == "gh" {
        return gh_segment_is_read_only(rest);
    }
    if !READ_ONLY_COMMANDS.contains(&name) {
        return false;
    }
    match name {
        // `sed -i` writes in place.
        "sed" => !(lower.contains(" -i") || lower.contains("--in-place")),
        // `awk` writes with `print > "file"`.
        "awk" | "gawk" | "mawk" => !rest.contains('>'),
        // `find` writes with these primaries; the plain read is a find.
        "find" | "fd" => ![
            "-delete",
            "-exec",
            "-execdir",
            "--exec",
            "--exec-batch",
            "-ok",
            "-okdir",
            "-fprint",
            "-fprintf",
            "-fls",
            "-x",
            "-X",
        ]
        .iter()
        .any(|flag| rest.split_whitespace().any(|w| w == *flag)),
        // `rg --pre COMMAND` executes a command for every match.
        "rg" => !rest.split_whitespace().any(|word| word == "--pre"),
        // `tar` writes with `-c`/`-x`, `unzip` writes by existing.
        "tar" => {
            let flags = rest.trim_start_matches('-');
            flags.starts_with('t') || (!flags.starts_with('c') && !flags.starts_with('x'))
        }
        "unzip" => rest
            .split_whitespace()
            .next()
            .map(|a| a == "-l" || a == "-t")
            .unwrap_or(false),
        _ => true,
    }
}

fn git_branch_is_read_only(rest: &str) -> bool {
    let args = rest.trim_start_matches("branch").trim();
    args.is_empty()
        || args.split_whitespace().all(|word| {
            matches!(
                word,
                "-a" | "-r"
                    | "-vv"
                    | "--list"
                    | "--all"
                    | "--remotes"
                    | "--verbose"
                    | "--show-current"
                    | "--no-color"
            )
        })
}

fn git_remote_is_read_only(rest: &str) -> bool {
    let args = rest.trim_start_matches("remote").trim();
    args.is_empty()
        || matches!(
            args.split_whitespace().next(),
            Some("show" | "get-url" | "-v")
        )
}

fn orca_segment_is_read_only(rest: &str) -> bool {
    let mut words = rest.split_whitespace();
    let group = words.next().unwrap_or("");
    let action = words.next().unwrap_or("");
    let detail = words.next();
    if group == "status" {
        return action.is_empty();
    }
    if group == "bot" && action == "item" {
        return !matches!(
            detail,
            Some(
                "add"
                    | "create"
                    | "set"
                    | "edit"
                    | "update"
                    | "delete"
                    | "remove"
                    | "done"
                    | "cancel"
                    | "link"
                    | "reassign"
                    | "comment"
            )
        );
    }
    if group == "orchestration" {
        return matches!(
            action,
            "check" | "inbox" | "task-list" | "dispatch-show" | "worker-show" | "worker-read"
        );
    }
    if group == "agent" {
        return action == "read";
    }
    if group == "skills" {
        return action == "get";
    }
    ORCA_READ_ONLY
        .iter()
        .any(|(g, acts)| *g == group && acts.contains(&action))
}

fn gh_segment_is_read_only(rest: &str) -> bool {
    let mut words = rest.split_whitespace();
    let group = words.next().unwrap_or("");
    let action = words.next().unwrap_or("");
    if group != "api" {
        return matches!(
            (group, action),
            ("pr", "view" | "checks" | "diff" | "list")
                | ("repo", "view" | "list")
                | ("run", "list" | "view")
                | ("release", "view" | "list")
        );
    }
    gh_api_args_are_read_only(rest)
}

/// The arguments of `gh api`, judged in every option form gh accepts. gh
/// switches the request to POST as soon as one body parameter is present
/// (`--field`, `--raw-field`, `--input`; long or short, `--flag=value`,
/// `-fvalue` or `-f value`), so each of them is a write whatever the method
/// says. A method other than GET is a write. Every other flag is known and
/// read-safe or the call is a write: an unrecognised option never earns the
/// read allowance. The value of a flag is skipped, so a value that merely
/// looks like an option is never judged.
fn gh_api_args_are_read_only(rest: &str) -> bool {
    let args: Vec<&str> = rest.split_whitespace().skip(1).collect();
    let mut index = 0;
    while index < args.len() {
        let word = args[index];
        index += 1;
        if word == "--" {
            return true;
        }
        if let Some(long) = word.strip_prefix("--") {
            let (name, attached) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (long, None),
            };
            match name {
                "field" | "raw-field" | "input" => return false,
                "method" => {
                    let method = attached.or_else(|| args.get(index).copied());
                    if !method.is_some_and(|method| method.eq_ignore_ascii_case("GET")) {
                        return false;
                    }
                    if attached.is_none() {
                        index += 1;
                    }
                }
                "hostname" | "cache" | "header" | "jq" | "template" => {
                    if attached.is_none() {
                        index += 1;
                    }
                }
                "include" | "silent" | "verbose" | "paginate" | "slurp" | "help" => {}
                _ => return false,
            }
            continue;
        }
        if word.len() > 1 && word.starts_with('-') {
            let letters: Vec<char> = word[1..].chars().collect();
            let mut position = 0;
            while position < letters.len() {
                let letter = letters[position];
                position += 1;
                let attached = (position < letters.len())
                    .then(|| letters[position..].iter().collect::<String>());
                match letter {
                    'f' | 'F' => return false,
                    'X' => {
                        let method = attached.as_deref().or_else(|| args.get(index).copied());
                        if !method.is_some_and(|method| method.eq_ignore_ascii_case("GET")) {
                            return false;
                        }
                        if attached.is_none() {
                            index += 1;
                        }
                        break;
                    }
                    'H' | 'q' | 't' => {
                        if attached.is_none() {
                            index += 1;
                        }
                        break;
                    }
                    'i' | 's' | 'v' | 'h' => {}
                    _ => return false,
                }
            }
        }
    }
    true
}

fn strip_assignment(s: &str) -> Option<&str> {
    let eq = s.find('=')?;
    let name = &s[..eq];
    let ok = !name.is_empty()
        && name
            .chars()
            .next()
            .map(|c| c.is_ascii_alphabetic() || c == '_')
            .unwrap_or(false)
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok {
        return None;
    }
    let rest = &s[eq + 1..];
    // Only a prefix when the value ends at whitespace.
    match rest.find(char::is_whitespace) {
        Some(i) => Some(&rest[i..]),
        None => Some(""),
    }
}

fn strip_wrapper<'a>(s: &'a str, wrapper: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(wrapper)?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim_start())
}

/// Split a command into its simple-command segments, respecting single and
/// double quotes, `2>&1` style redirections, and heredoc bodies.
///
/// A heredoc body is data, not commands: `cat <<'PY' … PY` passes its body to
/// another program as text, so a line in it that reads like `sudo …` is not a
/// sudo. Skipping the body is what keeps this classifier from refusing the
/// common `cat <<'EOF' > notes.md` shape.
pub fn segments(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut pending: Option<String> = None;
    for line in command.split('\n') {
        if let Some(delim) = &pending {
            if line.trim() == delim {
                pending = None;
            }
            continue;
        }
        out.extend(split_separators(line));
        if let Some(delim) = heredoc_delim(line) {
            pending = Some(delim);
        }
    }
    out.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn heredoc_delim(line: &str) -> Option<String> {
    let idx = line.find("<<")?;
    let rest = &line[idx + 2..];
    if rest.starts_with('<') {
        return None;
    }
    let rest = rest.trim_start_matches('-').trim_start();
    let word: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
    let word = word.trim_matches(|c| c == '\'' || c == '"').to_string();
    if word.is_empty() {
        None
    } else {
        Some(word)
    }
}

fn split_separators(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let (mut in_single, mut in_double) = (false, false);
    while let Some(c) = chars.next() {
        if in_single {
            cur.push(c);
            if c == '\'' {
                in_single = false;
            }
            continue;
        }
        if in_double {
            cur.push(c);
            if c == '"' {
                in_double = false;
            }
            continue;
        }
        match c {
            '\'' => {
                in_single = true;
                cur.push(c);
            }
            '"' => {
                in_double = true;
                cur.push(c);
            }
            '&' | '|' => {
                // `2>&1` / `>&2` is a redirection, not a separator.
                if cur.ends_with('>') {
                    cur.push(c);
                    continue;
                }
                if chars.peek() == Some(&c) {
                    chars.next();
                }
                out.push(std::mem::take(&mut cur));
            }
            ';' => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bash(c: &str) -> Action {
        Action::Bash { command: c.into() }
    }
    fn edit(p: &str) -> Action {
        Action::Edit { path: p.into() }
    }

    #[test]
    fn a_floor_path_is_refused_even_with_a_fresh_harness() {
        let v = authorize(&Freshness::Fresh, &edit("/repo/.env.local"));
        assert!(!v.allowed());
        assert!(v.message().contains("machine-floor"), "{}", v.message());
        assert_eq!(v.exit_code(), 2);
    }

    #[test]
    fn the_floor_cannot_be_edited_into_a_fresh_harness() {
        for path in [
            ".git/config",
            "deploy/.ssh/id_ed25519",
            "a/credentials.json",
            "x/secrets/y",
        ] {
            assert!(
                !authorize(&Freshness::Fresh, &edit(path)).allowed(),
                "{path}"
            );
        }
    }

    #[test]
    fn a_normal_edit_needs_a_fresh_harness() {
        assert!(authorize(&Freshness::Fresh, &edit("src/lib.rs")).allowed());
        let absent = authorize(&Freshness::Absent, &edit("src/lib.rs"));
        assert_eq!(absent.exit_code(), 2);
        assert!(
            absent.message().contains("no-harness"),
            "{}",
            absent.message()
        );
        let stale = authorize(
            &Freshness::Stale {
                reason: "AGENTS.md (edited)".into(),
            },
            &edit("src/lib.rs"),
        );
        assert!(!stale.allowed());
        assert!(stale.message().contains("AGENTS.md"), "{}", stale.message());
    }

    #[test]
    fn reads_are_always_allowed_so_the_loop_can_start() {
        for cmd in [
            "ls -la",
            "cat AGENTS.md",
            "rg -n foo src",
            "git status --porcelain",
            "git log --oneline -3",
            "jq . x.json",
        ] {
            let v = authorize(&Freshness::Absent, &bash(cmd));
            assert!(v.allowed(), "{cmd} must be read-only: {}", v.message());
        }
    }

    #[test]
    fn the_orca_read_side_is_allowed_without_a_harness() {
        // Reported from a live session: an agent could not ask what it was supposed to be
        // doing, because the gate demanded a harness first.
        for cmd in [
            "orca orchestration check --from orca_session_id:abc",
            "orca orchestration inbox --json",
            "orca worktree ps",
            "orca bot list",
            "orca bot item msg_123",
            "orca bot work",
            "orca bot chats",
            "orca bot connectors",
            "orca terminal list",
            "orca terminal read term_abc --tail 40",
            "orca repo list",
        ] {
            let v = authorize(&Freshness::Absent, &bash(cmd));
            assert!(v.allowed(), "{cmd} must be read-only: {}", v.message());
        }
        // ... and everything that mutates is still gated.
        for cmd in [
            "orca orchestration send --type worker_done",
            "orca terminal send term_abc --body hi",
            "orca worktree create --name x",
            "orca terminal kill term_abc",
        ] {
            assert!(
                !authorize(&Freshness::Absent, &bash(cmd)).allowed(),
                "{cmd} must be gated"
            );
        }
    }

    #[test]
    fn a_refusal_names_the_segment_that_is_gated() {
        // `cd` is read-only now, so naming it in a refusal sends the agent to argue with the
        // wrong half of its command.
        let v = authorize(&Freshness::Absent, &bash("cd /repo && cargo build --release"));
        assert!(v.message().contains("`cargo`"), "{}", v.message());
        assert!(!v.message().contains("`cd`"), "{}", v.message());
        let v = authorize(&Freshness::Absent, &bash("grep x f > out"));
        assert!(v.message().contains("a shell redirection"), "{}", v.message());
        let v = authorize(&Freshness::Absent, &edit("src/lib.rs"));
        assert!(v.message().contains("`src/lib.rs`"), "{}", v.message());
    }

    #[test]
    fn the_bootstrap_command_survives_a_leading_cd() {
        // The deadlock: `cd <dir> && telos-hook harness generate …` is how an agent
        // bootstraps a harness in another directory, and judging the `cd` a mutation made
        // the command need the harness it was about to create.
        for cmd in [
            "cd /repo && telos-hook harness generate \"a task\" --task-id t",
            "cd /repo && /home/user/.local/bin/telos-hook harness generate \"a task\" --repo /repo",
            "cd /repo && telos-hook harness state",
        ] {
            let v = authorize(&Freshness::Absent, &bash(cmd));
            assert!(v.allowed(), "{cmd} must survive the bootstrap: {}", v.message());
        }
        // A `cd` does not launder the mutation that follows it.
        assert!(!authorize(
            &Freshness::Absent,
            &bash("cd /repo && cargo build --release")
        )
        .allowed());
        assert!(!authorize(
            &Freshness::Absent,
            &bash("cd /repo && orca terminal send term_abc --body hi")
        )
        .allowed());
    }

    #[test]
    fn the_harness_cli_is_never_gated_by_the_harness() {
        for cmd in [
            "telos-hook harness generate \"a task\" --task-id t --repo .",
            "telos-hook harness state --repo .",
            "telos-hook harness verify --repo .",
        ] {
            assert!(authorize(&Freshness::Absent, &bash(cmd)).allowed(), "{cmd}");
        }
    }

    #[test]
    fn a_mutating_command_needs_a_fresh_harness() {
        let absent = authorize(&Freshness::Absent, &bash("cargo build --release"));
        assert!(!absent.allowed());
        assert!(authorize(&Freshness::Fresh, &bash("cargo build --release")).allowed());
    }

    #[test]
    fn one_mutating_segment_makes_a_compound_command_mutating() {
        assert!(!authorize(&Freshness::Absent, &bash("ls -la && rm -rf target")).allowed());
        assert!(authorize(&Freshness::Absent, &bash("ls -la && cat Cargo.toml")).allowed());
    }

    #[test]
    fn a_redirection_is_a_write_even_when_the_command_is_a_reader() {
        assert!(!authorize(&Freshness::Absent, &bash("grep x file > out")).allowed());
        assert!(!authorize(&Freshness::Absent, &bash("echo hi >> notes")).allowed());
        assert!(
            !authorize(&Freshness::Absent, &bash("make 2>&1")).allowed(),
            "`make` is not a reader"
        );
        assert!(authorize(&Freshness::Absent, &bash("ls 2>&1")).allowed());
    }

    #[test]
    fn the_readers_that_can_write_are_not_read_only() {
        for cmd in [
            "sed -i 's/a/b/' f",
            "awk '{print > \"f\"}' x",
            "find . -delete",
            "find . -exec rm {} ;",
        ] {
            assert!(!is_read_only(cmd), "{cmd}");
        }
        assert!(is_read_only("sed -n '1,5p' f"));
        assert!(is_read_only("find . -name x"));
    }

    #[test]
    fn destructive_commands_are_refused_whatever_the_harness_says() {
        for cmd in [
            "sudo rm -rf /",
            "git push --force origin main",
            "mkfs.ext4 /dev/sdb1",
            "dd if=/dev/zero of=/dev/sda",
            "shutdown -h now",
            "rm -rf /",
        ] {
            let v = authorize(&Freshness::Fresh, &bash(cmd));
            assert!(!v.allowed(), "{cmd} must be refused");
            assert!(
                v.message().contains("destructive-command"),
                "{cmd}: {}",
                v.message()
            );
        }
    }

    #[test]
    fn the_typescript_destructive_classes_all_have_a_rust_counterpart() {
        // Each fixture is the TypeScript half's own pattern example (rules.ts:58-68, kept as data
        // in the deployed artefact's raw_patterns). Red: with no classes the command passes.
        // Green: in force it is refused. The near misses stay allowed, so each rule is not a
        // blanket.
        let refused: &[&str] = &[
            "rm -rf build",
            "rm -r notes",
            "rm -fr x",
            "rm --recursive x",
            "chmod 777 file",
            "chown 777 file",
            "fsck /dev/sda1",
            "dd if=image.iso of=disk.img",
            "git push --force-with-lease origin main",
        ];
        for cmd in refused {
            assert!(
                destructive_by(&[], cmd).is_none(),
                "red (rule absent) but refused: {cmd}"
            );
            assert!(
                destructive(cmd).is_some(),
                "green (rule in force) but allowed: {cmd}"
            );
        }
        for cmd in [
            "rm file",
            "chmod 644 file",
            "dd of=disk.img",
            "git push origin main",
        ] {
            assert!(destructive(cmd).is_none(), "near miss refused: {cmd}");
        }
    }

    #[test]
    fn a_quoted_or_mentioned_destructive_word_is_not_a_destructive_command() {
        // Writing a document that names `sudo`, or grepping for it, is not running it.
        for cmd in [
            "grep -rn sudo docs/",
            "cat <<'EOF' > notes.md\nsudo rm -rf / is refused\nEOF",
            "rg -n 'shutdown' ~/.claude/hooks",
        ] {
            assert!(
                destructive(cmd).is_none(),
                "{cmd} must not be classified destructive"
            );
        }
    }

    #[test]
    fn a_heredoc_body_is_data_not_commands() {
        let cmd = "cat <<'EOF' > notes.md\nsudo rm -rf / is refused\nEOF\necho done";
        assert_eq!(
            segments(cmd),
            vec!["cat <<'EOF' > notes.md", "echo done"],
            "{cmd}"
        );
        assert!(
            destructive(cmd).is_none(),
            "a heredoc body must not be classified destructive"
        );
    }

    #[test]
    fn a_quoted_separator_is_not_a_segment_boundary() {
        assert_eq!(segments("echo 'a;b' && ls"), vec!["echo 'a;b'", "ls"]);
        assert_eq!(
            segments("grep -e 'a|b' f | wc -l"),
            vec!["grep -e 'a|b' f", "wc -l"]
        );
    }

    #[test]
    fn an_assignment_prefix_does_not_hide_a_reader() {
        assert!(!is_read_only("RUST_LOG=debug cargo-unrelated-nonsense"));
        assert!(is_read_only("FOO=1 ls -la"));
        assert!(is_read_only("env FOO=1 ls -la"));
    }

    #[test]
    fn an_unknown_command_is_mutating_and_not_guessed_at() {
        assert!(!is_read_only("frobnicate --all"));
        assert!(!is_read_only(""));
    }

    #[test]
    fn gh_api_is_a_read_only_without_a_body_or_a_method() {
        for rest in [
            "api /repos/o/r",
            "api /repos/o/r --jq .name",
            "api /repos/o/r --jq '.[] | .name'",
            "api /repos/o/r -H 'Accept: application/vnd.github+json'",
            "api /repos/o/r --header 'Accept: application/vnd.github+json'",
            "api /repos/o/r --hostname github.com --cache 1h",
            "api --paginate --slurp /repos/o/r/issues",
            "api -X GET /repos/o/r",
            "api -XGET /repos/o/r",
            "api --method GET /repos/o/r",
            "api --method=GET /repos/o/r",
            "api /repos/o/r -i -s -v",
            "api /repos/o/r --template '{{.name}}'",
            "api /repos/o/r -t '{{.name}}'",
            "api /repos/o/r -- -f",
        ] {
            assert!(is_read_only(&format!("gh {rest}")), "gh {rest}");
        }
    }

    #[test]
    fn gh_api_with_a_body_or_a_method_is_a_write_in_every_option_form() {
        for rest in [
            "api /repos/o/r -f title=x",
            "api /repos/o/r -ftitle=x",
            "api /repos/o/r -F body=@f",
            "api /repos/o/r -Fbody=@f",
            "api /repos/o/r --field title=x",
            "api /repos/o/r --field=title=x",
            "api /repos/o/r --raw-field title=x",
            "api /repos/o/r --raw-field=title=x",
            "api /repos/o/r --input body.json",
            "api /repos/o/r --input=body.json",
            "api /repos/o/r --slurp --input body.json",
            "api /repos/o/r --method GET --field title=x",
            "api -X POST /repos/o/r",
            "api -XPOST /repos/o/r",
            "api --method POST /repos/o/r",
            "api --method=POST /repos/o/r",
            "api --method DELETE /repos/o/r",
            "api /repos/o/r --unknown-flag",
            "api /repos/o/r -z",
            "api /repos/o/r --unknown-flag=value",
        ] {
            assert!(!is_read_only(&format!("gh {rest}")), "gh {rest}");
        }
    }

    #[test]
    fn the_executable_is_found_behind_assignments_and_wrappers() {
        let command = executable_and_args("FOO=bar env /usr/bin/telos-hook commit-msg f").unwrap();
        assert_eq!(command.name, "telos-hook");
        assert_eq!(command.rest, "commit-msg f");
        assert_eq!(
            executable_and_args("  \t "),
            None,
            "an empty segment has no executable"
        );
    }
}
