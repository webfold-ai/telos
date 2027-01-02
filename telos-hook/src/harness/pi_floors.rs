//! The Pi adapter's workflow floors, in Rust.
//!
//! These were the TypeScript rules of `peregrine-governance` (`index.ts` / `rules.ts`), the
//! hand-installed extension every Pi agent ran. The owner's ruling (e16753, 18 Dec) is Rust,
//! no TypeScript: each rule is ported here, in the hook, with the TypeScript rule's fixtures
//! carried as tests, and the adapter shrinks to the seam call.
//!
//! The rules, and where each is applied in [`crate::harness::check_for_pi`]:
//!
//! * the read-only allowance and task binding are the shared
//!   `telos_harness::task_binding` floor, used by native Telos too;
//! * the lane rule (never a server or watcher through the build lane);
//! * the commit rule (a commit message names the bound Operately task);
//! * the write boundary (the worktree, cache, state and agent directories; never the
//!   system temp directories or the planning directory);
//! * the completion-claim check (a `worker_done` carries a PR URL or sha, the task id, and
//!   the evidence the bound task's own definition of done asks for).
//!
//! The model-pool operand check is R-M's, and it is already one Rust classifier
//! (`telos_harness::owner_floor`): there is no second copy to port and none is kept.

use regex::Regex;
use serde_json::Value;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

fn compiled<'a>(cell: &'a OnceLock<Regex>, pattern: &str) -> &'a Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a floor's own pattern is valid"))
}

// ---------------------------------------------------------------------------
// Operately task ids
// ---------------------------------------------------------------------------

/// Operately ids end in a 20-22 character base62 suffix, e.g.
/// `zdr-provisioning-webfold-B6lhbWoHxvApKo04MKZOlX` (`rules.ts` `TASK_ID_RE`).
pub const TASK_ID_PATTERN: &str = r"\b[a-z0-9]+(?:-[a-z0-9]+)*-[A-Za-z0-9]{20,22}\b";
static TASK_ID_RE: OnceLock<Regex> = OnceLock::new();

/// The first Operately task id in `text`, if any.
pub fn task_id_in(text: &str) -> Option<&str> {
    compiled(&TASK_ID_RE, TASK_ID_PATTERN)
        .find(text)
        .map(|m| m.as_str())
}

// ---------------------------------------------------------------------------
// The read-only allowance, shared with native Telos (item 996)
// ---------------------------------------------------------------------------

/// Is the whole command read-only? Every segment must be read-only in the one
/// shared table; the Pi hook keeps no second classifier.
#[cfg(test)]
pub fn is_read_only_bash(command: &str) -> bool {
    telos_harness::task_binding::is_read_only_command(command)
}

// ---------------------------------------------------------------------------
// The lane rule
// ---------------------------------------------------------------------------

static CARGO_SLOT_RE: OnceLock<Regex> = OnceLock::new();

/// Never a server or watcher through the build lane: it holds the single build lane for
/// everyone (`rules.ts` `denyLaneAbuse`).
pub fn lane_refusal(command: &str) -> Option<String> {
    if compiled(&CARGO_SLOT_RE, r"\bcargo-slot\b\s+(run|watch|serve)\b").is_match(command) {
        return Some(
            "never run a server or watcher through cargo-slot (it holds the single build lane for everyone). \
             Use cargo-slot build, then start the built binary directly with a kill by pid in the same command."
                .to_string(),
        );
    }
    None
}

// ---------------------------------------------------------------------------
// Commits name the task
// ---------------------------------------------------------------------------

/// Early guidance only. Host verification still covers each actual Git object.
pub fn commit_refusal(command: &str, bound_task: Option<&str>) -> Option<String> {
    use telos_harness::owner_floor::{command_of, segments};
    for words in segments(command) {
        let Some(("git", mut args)) = command_of(&words) else {
            if words.iter().any(|w| {
                w.split_whitespace().zip(w.split_whitespace().skip(1))
                    .any(|(a, b)| a == "git" && b == "commit")
            }) {
                return Some("Run git commit directly so its signing options can be checked.".into());
            }
            continue;
        };
        let mut override_config = false;
        while let Some(global) = args.first().filter(|s| s.starts_with('-')) {
            let take = match global.as_str() {
                "-C" | "--git-dir" | "--work-tree" | "--namespace" => 2,
                "-c" | "--config-env" => {
                    override_config = true;
                    2
                }
                opt => {
                    override_config |= opt.starts_with("-c") || opt.starts_with("--config-env=");
                    1
                }
            };
            args = args.get(take..).unwrap_or_default();
        }
        if args.first().map(String::as_str) != Some("commit") {
            continue;
        }
        if override_config {
            return Some("Use the enrolled Git configuration without command-line overrides.".into());
        }
        if let Some(reason) = check_commit_args(&args[1..], bound_task) {
            return Some(reason);
        }
    }
    None
}

fn check_commit_args(args: &[String], bound_task: Option<&str>) -> Option<String> {
    let mut signed = false;
    let mut messages = Vec::new();
    let mut options = args.iter().map(String::as_str);
    while let Some(arg) = options.next() {
        match arg {
            "--" => break,
            "-S" | "--gpg-sign" => signed = true,
            "-m" | "--message" => match options.next() {
                Some(message) => messages.push(message),
                None => return Some("Missing commit message.".into()),
            },
            "-a" | "--all" | "-q" | "--quiet" | "-v" | "--verbose" | "--allow-empty" => {}
            _ if arg.starts_with("--message=") => messages.push(&arg["--message=".len()..]),
            _ if arg.starts_with("-m") => messages.push(&arg[2..]),
            _ if arg.starts_with('-') => return Some(
                "Unsupported commit option. Use the enrolled signer with -S and an explicit -m message. Agents cannot override identity, amend, certify DCO or disable checks.".into(),
            ),
            _ => {}
        }
    }
    if !signed {
        return Some("Use the enrolled agent signer with git commit -S or leave changes for human review.".into());
    }
    let message = messages.join("\n");
    if message.lines().any(|line| {
        line.split_once(':').is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case("Signed-off-by"))
    }) {
        return Some("DCO certification is human-only.".into());
    }
    if let Some(bound) = bound_task.filter(|b| !b.is_empty()) {
        if message.contains(bound) {
            return None;
        }
    } else if task_id_in(&message).is_some() {
        return None;
    }
    let hint = bound_task
        .filter(|b| !b.is_empty())
        .map(|b| format!(" ({b})"))
        .unwrap_or_default();
    Some(format!(
        "commit message must reference your Operately task id{hint}. Add it to the message, e.g. a final line: Operately: <task-id>."
    ))
}

// ---------------------------------------------------------------------------
// The write boundary
// ---------------------------------------------------------------------------

/// Lexical resolution, the way Node's `path.resolve` works: no filesystem access, `..`
/// pops a component, and at a root it stays at the root.
pub fn resolve_lexical(cwd: &str, path: &str) -> PathBuf {
    let target = Path::new(path);
    let joined = if target.is_absolute() {
        target.to_path_buf()
    } else {
        Path::new(cwd).join(target)
    };
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Writes are allowed inside the worktree, the cache, state and agent directories, and
/// nowhere else - never the system temp directories, never the planning directory
/// (`rules.ts` `denyOutsideWrite`).
///
/// The TypeScript rule allowed `$HOME/orca/workspaces/`; the policy artefact's record says
/// `$HOME/.orca/workspaces/`. Both facts are kept as the TypeScript had them: the rule set
/// is the owner's to reconcile, not this port's to widen.
pub fn outside_write_refusal(path: &str, cwd: &str, home: &str) -> Option<String> {
    let p = resolve_lexical(cwd, path);
    let text = p.to_string_lossy();
    // A2: the immutable scaffold first, so the refusal names the surface and the reviewed path rather than the
    // generic worktree boundary (the binding record is inside an allowed root and would otherwise pass). The
    // path is judged as the filesystem resolves it too: the existing ancestor is resolved
    // (`scaffold::surface_reached`), so a symlink into a protected surface is that surface whatever the link's
    // own name, and the refusal names where the write lands.
    if let Some((surface, named)) = telos_harness::scaffold::surface_reached(&text)
        .or_else(|| telos_harness::scaffold::surface_reached(path))
    {
        return Some(surface.write_refusal(&named));
    }
    let allowed: [String; 5] = [
        cwd.to_string(),
        format!("{home}/.cache/"),
        format!("{home}/.claude/"),
        format!("{home}/orca/workspaces/"),
        format!("{home}/.pi/state/"),
    ];
    if text.starts_with("/tmp/")
        || text.starts_with("/var/tmp/")
        || text.contains("/projects/planning/")
    {
        return Some(
            "writes to /tmp, /var/tmp or ~/projects/planning are forbidden; write inside your worktree, \
             or record docs in Operately."
                .to_string(),
        );
    }
    if !allowed.iter().any(|a| {
        let prefix = if a.ends_with('/') {
            a.clone()
        } else {
            format!("{a}/")
        };
        text.as_ref() == a.as_str() || text.starts_with(&prefix)
    }) {
        return Some(format!(
            "write outside your worktree ({text}) is forbidden; work only inside {cwd}."
        ));
    }
    None
}

// ---------------------------------------------------------------------------
// The completion claim
// ---------------------------------------------------------------------------

static ORCH_SEND_RE: OnceLock<Regex> = OnceLock::new();
static PR_OR_SHA_RE: OnceLock<Regex> = OnceLock::new();
static UNCHANGED_RE: OnceLock<Regex> = OnceLock::new();
static UNCHANGED_SINCE_RE: OnceLock<Regex> = OnceLock::new();
static MEASURED_RE: OnceLock<Regex> = OnceLock::new();
static DOD_START_RE: OnceLock<Regex> = OnceLock::new();
static DOD_STOP_RE: OnceLock<Regex> = OnceLock::new();
static NEGATIVE_CONTROL_RE: OnceLock<Regex> = OnceLock::new();
static BASELINE_RE: OnceLock<Regex> = OnceLock::new();
static CLIPPY_RE: OnceLock<Regex> = OnceLock::new();
static TESTS_TRIGGER_RE: OnceLock<Regex> = OnceLock::new();
static TEST_COUNT_RE: OnceLock<Regex> = OnceLock::new();
static PDF_TRIGGER_RE: OnceLock<Regex> = OnceLock::new();
static PDF_COUNT_RE: OnceLock<Regex> = OnceLock::new();

/// Any quantity that could be a measurement: "13/13", "17 passed", "55,831 bytes".
const MEASURED_PATTERN: &str = r"\b\d+\s*/\s*\d+\b|\b\d+(?:[.,]\d+)?\s*(passed|failed|tests?|errors?|warnings?|pages?|bytes?|kb|mb|checks?|items?|rows?|files?|lines?|ms|s)\b";

/// Flatten an Operately doc payload (or any JSON description) into plain text
/// (`rules.ts` `flattenDocText`).
pub fn flatten_doc_text(doc: &str) -> String {
    fn walk(node: &Value, out: &mut Vec<String>) {
        match node {
            Value::String(s) => out.push(s.clone()),
            Value::Array(items) => items.iter().for_each(|item| walk(item, out)),
            Value::Object(map) => {
                for (key, value) in map {
                    if key == "text" {
                        if let Value::String(s) = value {
                            out.push(s.clone());
                            return;
                        }
                    }
                    walk(value, out);
                }
            }
            _ => {}
        }
    }
    let Ok(parsed) = serde_json::from_str::<Value>(doc) else {
        return doc.to_string();
    };
    let mut out = Vec::new();
    walk(&parsed, &mut out);
    out.join("\n")
}

/// The definition of done, isolated from the rest of a task description.
///
/// A task description can carry a long preserved context from another lane; scanning the
/// whole thing picks up requirements that are not this task's (`rules.ts` `extractDoD`).
pub fn extract_dod(description: &str) -> String {
    let plain = flatten_doc_text(description);
    let start = compiled(&DOD_START_RE, r"(?i)definition of done")
        .find(&plain)
        .map(|m| m.start())
        .unwrap_or(0);
    let body = &plain[start..];
    let stop = compiled(&DOD_STOP_RE, r"(?i)preserved context|unrelated to this dod")
        .find(body)
        .map(|m| m.start());
    stop.map(|i| &body[..i]).unwrap_or(body).trim().to_string()
}

/// One evidence requirement the bound task's DoD names.
pub struct Requirement {
    pub label: &'static str,
    pub pattern: &'static Regex,
}

/// The evidence a completion claim must carry is DERIVED FROM THE TASK'S OWN DoD, never a
/// fixed checklist (`rules.ts` `requiredEvidence`).
pub fn required_evidence(dod: &str) -> Vec<Requirement> {
    let low = dod.to_lowercase();
    let mut reqs = Vec::new();
    if low.contains("negative control") {
        reqs.push(Requirement {
            label: "negative control",
            pattern: compiled(
                &NEGATIVE_CONTROL_RE,
                r"(?i)negative control|fails when|mutation",
            ),
        });
    }
    if low.contains("baseline") {
        reqs.push(Requirement {
            label: "numbers compared with a named baseline",
            pattern: compiled(&BASELINE_RE, r"(?i)baseline"),
        });
    }
    if low.contains("clippy") {
        reqs.push(Requirement {
            label: "clippy counts",
            pattern: compiled(&CLIPPY_RE, r"(?i)clippy"),
        });
    }
    if compiled(&TESTS_TRIGGER_RE, r"\btests?\b").is_match(&low) {
        reqs.push(Requirement {
            label: "measured test counts",
            pattern: compiled(
                &TEST_COUNT_RE,
                r"(?i)\b\d+\s*(passed|failed|tests?|errors?|warnings?)\b",
            ),
        });
    }
    if compiled(&PDF_TRIGGER_RE, r"\bpdf\b").is_match(&low) {
        reqs.push(Requirement {
            label: "the rendered PDF's measured properties (pages, bytes)",
            pattern: compiled(&PDF_COUNT_RE, r"(?i)\b\d+\s*(pages?|bytes?|kb|mb)\b"),
        });
    }
    reqs
}

/// Is this command a completion claim - the harness being handed a `worker_done`?
pub fn is_completion_claim(command: &str) -> bool {
    compiled(&ORCH_SEND_RE, r"orchestration\s+send\b").is_match(command)
        && command.contains("worker_done")
}

/// A `worker_done` is refused unless its command line carries the evidence the owner
/// requires (`rules.ts` `denyWeakCompletion`).
///
/// An unchanged-state completion cites the evidence already recorded: it is not made to
/// re-measure, and it may not claim a change it cannot name.
pub fn completion_refusal(command: &str, dod: &str) -> Option<String> {
    if !is_completion_claim(command) {
        return None;
    }
    let mut missing: Vec<&str> = Vec::new();
    if !compiled(
        &PR_OR_SHA_RE,
        r"(https?://\S+/(pull|merge_requests)/\d+|https?://\S+|\b[0-9a-f]{7,40}\b)",
    )
    .is_match(command)
    {
        missing.push("PR/MR URL or commit sha");
    }
    if task_id_in(command).is_none() {
        missing.push("Operately task id");
    }
    if compiled(&UNCHANGED_RE, r"(?i)state\s*:\s*unchanged").is_match(command) {
        if !compiled(&UNCHANGED_SINCE_RE, r"(?i)unchanged since").is_match(command) {
            missing.push("the artifact state it is unchanged from");
        }
        return (!missing.is_empty())
            .then(|| format!("completion claim refused, missing: {}.", missing.join("; ")));
    }
    let reqs = required_evidence(dod);
    if reqs.is_empty() {
        if !compiled(&MEASURED_RE, MEASURED_PATTERN).is_match(command) {
            missing.push("at least one measured check (a count, a size, a page number)");
        }
    } else {
        for req in reqs {
            if !req.pattern.is_match(command) {
                missing.push(req.label);
            }
        }
    }
    (!missing.is_empty()).then(|| {
        format!(
            "completion claim refused, missing: {}. Add the evidence the DoD asks for, then send worker_done again.",
            missing.join("; ")
        )
    })
}

// ---------------------------------------------------------------------------
// The one destructive rule the Rust half did not carry
// ---------------------------------------------------------------------------

static CURL_PIPE_SHELL_RE: OnceLock<Regex> = OnceLock::new();

/// Piping a download into a shell (`curl ... | sh`) is destructive however the command
/// position reads: the shell's input is a program fetched at run time. The Rust
/// destructive half judges the command position of each segment and has no class for it,
/// so the one TypeScript class with no Rust twin is carried here rather than lost.
pub fn download_into_shell_refusal(command: &str) -> Option<String> {
    if compiled(&CURL_PIPE_SHELL_RE, r"\bcurl\b.*\|\s*(sh|bash)\b").is_match(command) {
        return Some("piping a download into a shell is blocked.".to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const TASK: &str = "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR";

    #[test]
    fn task_ids_are_the_operately_shape() {
        assert_eq!(task_id_in(TASK), Some(TASK));
        assert_eq!(
            task_id_in("Operately: zdr-provisioning-webfold-B6lhbWoHxvApKo04MKZOlX done"),
            Some("zdr-provisioning-webfold-B6lhbWoHxvApKo04MKZOlX")
        );
        // a suffix shorter than 20 or longer than 22 is not an id
        assert_eq!(task_id_in("x-task-abc123"), None);
        assert_eq!(task_id_in("x-task-abcdefghijklmnopqrstuvw"), None);
        // no lowercase first segment, no id
        assert_eq!(task_id_in("Task-Abcdefghijklmnopqrstu"), None);
    }

    #[test]
    fn the_read_only_allowance_is_every_segment() {
        for cmd in [
            "ls -la",
            "cat Cargo.toml",
            "git status",
            "git log --oneline -5",
            "cd /x && ls",
            "find . -name '*.rs'",
            "grep -n foo src/lib.rs",
            "orca orchestration check",
            "orca status",
            "telos harness check --runtime pi",
        ] {
            assert!(is_read_only_bash(cmd), "{cmd} should be read-only");
        }
        for cmd in [
            "touch x",
            "ls && rm -rf x",
            "echo x > out",
            "echo x >> out",
            "git commit -m x",
            "find . -delete",
            "find . -exec rm {} \\;",
            "env touch x",
            "command rm x",
            "fd -x rm {}",
            "rg --pre './x' foo",
            "orca orchestration send --type worker_done",
        ] {
            assert!(!is_read_only_bash(cmd), "{cmd} should not be read-only");
        }
    }

    #[test]
    fn the_lane_rule_names_the_build_lane() {
        assert!(lane_refusal("cargo-slot run ./server").is_some());
        assert!(lane_refusal("cargo-slot watch").is_some());
        assert!(lane_refusal("cargo-slot serve --port 1").is_some());
        assert!(lane_refusal("cargo-slot build").is_none());
        assert!(lane_refusal("cargo build").is_none());
    }

    #[test]
    fn a_commit_names_its_task() {
        assert!(commit_refusal("git commit -S -m 'feat: x'", None).is_some());
        assert!(commit_refusal(
            &format!("git commit -S -m 'feat: x\\n\\nOperately: {TASK}'"),
            None
        )
        .is_none());
        // the bound task may be named without the full id shape in the message
        assert!(commit_refusal(&format!("git commit -S -m 'fix {TASK}'"), Some(TASK)).is_none());
        assert!(commit_refusal("git commit --amend --no-edit", None).is_some());
        assert!(commit_refusal("git commit --amend -m 'x'", None).is_some());
        for option in [
            "--signoff",
            "-s",
            "--amend",
            "--no-gpg-sign",
            "--author=someone",
        ] {
            assert!(
                commit_refusal(&format!("git commit -S {option} -m '{TASK}'"), Some(TASK))
                    .is_some()
            );
        }
        assert!(commit_refusal("git status", None).is_none());
    }

    #[test]
    fn signing_and_task_evidence_belong_to_that_commit() {
        for cmd in [
            "git commit -m 'TASK -S in text'",
            "git commit -m TASK # -S",
            "git commit -m TASK -- -S",
            "git commit -m TASK && echo -S",
            "git commit -S -m TASK && git commit -m TASK",
            "git commit -S -m wrong && echo TASK",
            "git -C /tmp commit -m TASK",
            "git -c user.name=x commit -S -m TASK",
            "git commit -S -m TASK -m 'Signed-off-by: fixture'",
            "git commit -S -m TASK '--signoff'",
            "git commit -S -m TASK -n",
            "git commit -S -m TASK --gpg-sign=override",
        ] {
            assert!(commit_refusal(cmd, Some("TASK")).is_some(), "{cmd}");
        }
        for cmd in [
            "git -C work commit --gpg-sign --message=TASK",
            "git commit -m 'TASK mention -s as text' -S",
            "git add f && git commit -S -m TASK",
        ] {
            assert!(commit_refusal(cmd, Some("TASK")).is_none(), "{cmd}");
        }
    }

    #[test]
    fn writes_stay_inside_the_worktree_or_the_allowed_roots() {
        let home = "/home/user";
        let cwd = "/home/user/orca/workspaces/telos/item";
        assert!(outside_write_refusal("src/lib.rs", cwd, home).is_none());
        assert!(outside_write_refusal("/home/user/.cache/x/y", cwd, home).is_none());
        assert!(outside_write_refusal("/home/user/.pi/state/x", cwd, home).is_none());
        assert!(outside_write_refusal("/home/user/.claude/x", cwd, home).is_none());
        assert!(outside_write_refusal("/home/user/orca/workspaces/other/x", cwd, home).is_none());

        assert!(outside_write_refusal("/tmp/x", cwd, home).is_some());
        assert!(outside_write_refusal("/var/tmp/x", cwd, home).is_some());
        assert!(outside_write_refusal("/home/user/projects/planning/x", cwd, home).is_some());
        assert!(outside_write_refusal("/etc/passwd", cwd, home).is_some());
        assert!(outside_write_refusal("/home/user/other/x", cwd, home).is_some());
        // `..` is resolved lexically before the boundary is judged
        assert!(outside_write_refusal("../../../..///tmp/x", cwd, home).is_some());
        assert!(outside_write_refusal("../sibling/x", cwd, home).is_none());
    }

    #[test]
    fn the_completion_claim_needs_the_evidence_the_dod_asks_for() {
        let weak = "orca orchestration send --type worker_done --body 'done'";
        let missing = completion_refusal(weak, "").unwrap();
        assert!(missing.contains("PR/MR URL or commit sha"), "{missing}");
        assert!(missing.contains("Operately task id"), "{missing}");

        let with_ids = format!(
            "orca orchestration send --type worker_done --body 'sha abc1234 {TASK} 12 passed'"
        );
        assert!(completion_refusal(&with_ids, "").is_none());

        // a DoD that names a negative control is held to it
        let negative = format!(
            "orca orchestration send --type worker_done --body 'sha abc1234 {TASK} 12 passed'"
        );
        let refusal =
            completion_refusal(&negative, "Definition of Done: a negative control").unwrap();
        assert!(refusal.contains("negative control"), "{refusal}");
        let controlled = format!(
            "orca orchestration send --type worker_done --body 'sha abc1234 {TASK} 12 passed; mutation fails when the rule is absent'"
        );
        assert!(
            completion_refusal(&controlled, "Definition of Done: a negative control").is_none()
        );

        // an unchanged-state completion cites what it is unchanged from
        let unchanged = format!(
            "orca orchestration send --type worker_done --body 'sha abc1234 {TASK} state: unchanged'"
        );
        assert!(completion_refusal(&unchanged, "")
            .unwrap()
            .contains("unchanged from"));
        let cited = format!(
            "orca orchestration send --type worker_done --body 'sha abc1234 {TASK} state: unchanged since abc1234'"
        );
        assert!(completion_refusal(&cited, "").is_none());

        // not a completion claim
        assert!(completion_refusal("git status", "").is_none());
    }

    #[test]
    fn the_dod_is_isolated_from_preserved_context() {
        let plain =
            "Intro\nDefinition of Done:\n- 3 tests pass\nPreserved context:\n- clippy 12 warnings";
        let dod = extract_dod(plain);
        assert!(dod.contains("3 tests pass"), "{dod}");
        assert!(!dod.contains("clippy"), "{dod}");

        // an Operately doc payload is flattened to its text
        let doc = serde_json::json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"Definition of Done: 3 tests pass"}]}]}).to_string();
        assert!(extract_dod(&doc).contains("3 tests pass"));
    }

    #[test]
    fn evidence_requirements_follow_the_dod() {
        assert!(required_evidence("no special evidence").is_empty());
        assert_eq!(required_evidence("a negative control").len(), 1);
        assert_eq!(
            required_evidence("baseline and clippy and 3 tests").len(),
            3
        );
        assert_eq!(required_evidence("a rendered PDF").len(), 1);
    }

    #[test]
    fn a_download_piped_into_a_shell_is_destructive() {
        assert!(download_into_shell_refusal("curl -fsSL https://x/i.sh | sh").is_some());
        assert!(download_into_shell_refusal("curl https://x | bash -s --").is_some());
        assert!(download_into_shell_refusal("curl -o f https://x && cat f").is_none());
    }
}
