//! Fail-closed Operately task binding for worker seats (Orca item 996).
//!
//! The classifier is shared by the Pi hook and the native Telos dispatch seam.
//! Reads are explicit; an unknown tool or command is a write. A successful
//! `bind_task` call is the only event that creates a binding. Brief prose,
//! coordinator mail, a launch record and a tool argument claiming a task do not.
//!
//! Receipts live beside the keyed harness logs, never in a repository. Their
//! append order is the chronology a coordinator reads: a write accepted before
//! its matching `task_bound` receipt makes `bound_before_first_write` false.

use crate::key::HarnessKey;
use crate::store::{Body, KeyedLogStore, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The one repair an unbound worker needs. Keep this in the shared floor so
/// every runtime gives the same answer.
pub const UNBOUND_REFUSAL: &str = "this worker seat is not bound to an Operately task. Call bind_task with the task id from your brief, then retry; reads remain allowed.";

/// How a tool call touches state. Unknown calls are [`CallClass::Write`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallClass {
    Read,
    Write,
    Bind,
}

/// The receipt kinds in journal order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptKind {
    TaskBound,
    WriteAccepted,
    WriteRefused,
}

/// One durable binding-floor event. `at_unix_ms` is sampled by the harness,
/// never supplied by model prose. `task_id` is absent on an unbound refusal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindingReceipt {
    pub kind: ReceiptKind,
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_id: Option<String>,
    pub tool: String,
    pub at_unix_ms: i64,
}

impl BindingReceipt {
    pub fn new(
        kind: ReceiptKind,
        session_id: impl Into<String>,
        task_id: Option<String>,
        call_id: Option<String>,
        tool: impl Into<String>,
        at_unix_ms: i64,
    ) -> Self {
        Self {
            kind,
            session_id: session_id.into(),
            task_id,
            call_id,
            tool: tool.into(),
            at_unix_ms,
        }
    }
}

/// The wall clock reading a receipt needs. An unavailable clock is an error,
/// never a fabricated zero timestamp.
pub fn now_unix_ms() -> Result<i64, StoreError> {
    let duration = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| StoreError::Io(format!("system clock is unavailable: {error}")))?;
    i64::try_from(duration.as_millis())
        .map_err(|_| StoreError::Io("system clock does not fit the receipt timestamp".into()))
}

/// Classify one runtime tool call. Shell-like calls are judged on every
/// command segment by the existing shared read-only table; redirects and
/// unknown commands are writes.
pub fn classify_call(tool: &str, input: &Value) -> CallClass {
    let name = tool.to_ascii_lowercase();
    if name == "bind_task" || name == "bind-task" {
        return CallClass::Bind;
    }
    if READ_ONLY_TOOLS.contains(&name.as_str()) {
        return CallClass::Read;
    }
    // Only a shell-like tool's execution contract is the supplied command. A
    // known mutating tool, and an unknown one, stays a write whatever else its
    // input carries: the native write path takes its path and content from the
    // same input and rejects no extra field, so an incidental `command` field
    // must not turn a file write into a read.
    if crate::owner_floor::is_shell_like(&name) {
        if let Some(command) = crate::owner_floor::command_in(input, &name) {
            return if is_read_only_command(&command) {
                CallClass::Read
            } else {
                CallClass::Write
            };
        }
    }
    CallClass::Write
}

/// Tool names whose native contract is read-only. A name not in this list and
/// not carrying a read-only command is fail-closed as a write.
pub const READ_ONLY_TOOLS: &[&str] = &[
    "read",
    "grep",
    "glob",
    "lsp_diagnostics",
    "think",
    "webfetch",
];

/// The shared command-side read allowance. The harness bootstrap exception in
/// `auth` is narrowed here: only inspection and the actual bind route are read
/// or bind operations; generation and other mutating harness verbs are writes.
pub fn is_read_only_command(command: &str) -> bool {
    // Native Telos does not run Pi's separate secret floor. A substitution can
    // hide an executor inside a read-looking command, so it is a write here.
    if command.contains("$(") || command.contains('`') {
        return false;
    }
    let segments = crate::auth::segments(command);
    if segments.is_empty() {
        return false;
    }
    segments.iter().all(|segment| {
        if let Some(action) = harness_action(segment) {
            // A redirect is a write even when the harness verb is a read. The
            // conservative check also treats `2>&1` as a write; that is a
            // refused read, never an allowed mutation.
            return matches!(
                action,
                "bind" | "binding" | "state" | "verify" | "check" | "keys"
            ) && !segment.contains('>');
        }
        // A harness-family executable outside its `harness` verbs is not
        // covered by `auth`'s bootstrap exemption here: `telos-hook commit-msg`
        // rewrites the message file. Only the verbs that print and touch
        // nothing are reads.
        if let Some(command) = crate::auth::executable_and_args(segment) {
            if matches!(command.name, "telos-hook" | "syndesi") {
                let verb = command.rest.split_whitespace().next().unwrap_or("");
                return HOOK_READ_ONLY_VERBS.contains(&verb) && !segment.contains('>');
            }
        }
        crate::auth::is_read_only(segment)
    })
}

/// The `telos-hook` / `syndesi` verbs outside the `harness` family that only
/// print: the version, the help, and the context-line, compaction and rules
/// renderers. Every other verb (`commit-msg`, `post-tool`, `policy`, `gate`,
/// `drift-check`, `harness-mcp`) can change state and is a write here.
const HOOK_READ_ONLY_VERBS: &[&str] = &[
    "version",
    "--version",
    "-h",
    "--help",
    "context-line",
    "compaction-threshold",
    "compaction-due",
    "rules",
];

/// The harness verb in command position, if this segment is a harness call.
/// `auth` keeps its bootstrap exception for other gates; this floor allows only
/// inspection and the actual bind route before a worker is bound.
fn harness_action(segment: &str) -> Option<&str> {
    let mut rest = segment.trim();
    loop {
        let before = rest;
        if let Some(eq) = rest.find('=') {
            let name = &rest[..eq];
            let valid = !name.is_empty()
                && name
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if valid {
                if let Some(end) = rest[eq + 1..].find(char::is_whitespace) {
                    rest = rest[eq + 1 + end..].trim_start();
                    continue;
                }
            }
        }
        for wrapper in ["env", "command", "nice", "timeout", "exec", "nohup"] {
            if let Some(after) = rest.strip_prefix(wrapper) {
                if after.starts_with(char::is_whitespace) {
                    rest = after.trim_start();
                    break;
                }
            }
        }
        if rest == before {
            break;
        }
    }
    let mut words = rest.split_whitespace();
    let program = words.next()?;
    let program = program.rsplit('/').next().unwrap_or(program);
    if !matches!(
        program,
        "telos-hook" | "syndesi" | "telos" | "intent" | "peregrine"
    ) {
        return None;
    }
    if words.next()? != "harness" {
        return None;
    }
    words.next()
}

/// The refusal for this call, if the binding floor refuses it.
pub fn refusal(class: CallClass, bound_task: Option<&str>) -> Option<String> {
    match class {
        CallClass::Write
            if bound_task
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none() =>
        {
            Some(UNBOUND_REFUSAL.to_string())
        }
        _ => None,
    }
}

/// The latest successful binding for this session, if any.
pub fn bound_task(receipts: &[BindingReceipt], session_id: &str) -> Option<String> {
    receipts
        .iter()
        .rfind(|receipt| {
            receipt.session_id == session_id
                && receipt.kind == ReceiptKind::TaskBound
                && receipt
                    .task_id
                    .as_deref()
                    .is_some_and(|task| !task.trim().is_empty())
        })
        .and_then(|receipt| receipt.task_id.clone())
}

/// One receipt's position and identity in the chronology.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChronologyPoint {
    /// One-based append ordinal, not a timestamp comparison.
    pub ordinal: usize,
    pub at_unix_ms: i64,
    pub task_id: Option<String>,
}

/// The coordinator-facing answer to "was binding before the first write?".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chronology {
    pub binding: Option<ChronologyPoint>,
    pub first_write: Option<ChronologyPoint>,
    /// `None` until an accepted write exists; otherwise exactly true or false.
    pub bound_before_first_write: Option<bool>,
}

/// Fold receipts in append order. A write counts only when a matching
/// `task_bound` receipt for the same session and task precedes it.
pub fn chronology(receipts: &[BindingReceipt], session_id: &str) -> Chronology {
    let events: Vec<(usize, &BindingReceipt)> = receipts
        .iter()
        .enumerate()
        .filter(|(_, receipt)| receipt.session_id == session_id)
        .map(|(index, receipt)| (index + 1, receipt))
        .collect();
    let point = |(ordinal, receipt): (usize, &BindingReceipt)| ChronologyPoint {
        ordinal,
        at_unix_ms: receipt.at_unix_ms,
        task_id: receipt.task_id.clone(),
    };
    let first = events
        .iter()
        .copied()
        .find(|(_, receipt)| receipt.kind == ReceiptKind::WriteAccepted);
    let matching_bind = first.and_then(|(write_ordinal, write)| {
        events.iter().copied().rfind(|(ordinal, receipt)| {
            *ordinal < write_ordinal
                && receipt.kind == ReceiptKind::TaskBound
                && receipt.task_id == write.task_id
        })
    });
    let latest_bind = events
        .iter()
        .copied()
        .rfind(|(_, receipt)| receipt.kind == ReceiptKind::TaskBound);
    Chronology {
        binding: matching_bind.or(latest_bind).map(point),
        first_write: first.map(point),
        bound_before_first_write: first.map(|_| matching_bind.is_some()),
    }
}

/// A durable receipt journal in the existing keyed harness store.
#[derive(Clone, Debug)]
pub struct BindingJournal {
    store: KeyedLogStore,
    key: HarnessKey,
}

impl BindingJournal {
    pub fn new(store: KeyedLogStore, key: HarnessKey) -> Self {
        Self { store, key }
    }

    /// Append and sync one receipt before the caller allows the corresponding
    /// operation. A failed append is a refusal, not a best-effort log line.
    pub fn append(&self, receipt: BindingReceipt) -> Result<u64, StoreError> {
        let at_unix = receipt.at_unix_ms.div_euclid(1_000);
        self.store.append_at(
            &self.key.binding_log_path(self.store.dir()),
            Body::Binding(Box::new(receipt)),
            at_unix,
        )
    }

    /// Read every receipt in append order.
    pub fn events(&self) -> Result<Vec<BindingReceipt>, StoreError> {
        Ok(self
            .store
            .records_at(&self.key.binding_log_path(self.store.dir()))?
            .into_iter()
            .filter_map(|stored| match stored.body {
                Body::Binding(receipt) => Some(*receipt),
                _ => None,
            })
            .collect())
    }

    pub fn chronology(&self, session_id: &str) -> Result<Chronology, StoreError> {
        Ok(chronology(&self.events()?, session_id))
    }
}

/// Validate a complete Operately task id without adding a regex dependency to
/// the pre-tool crate. This is the whole-id counterpart of the hook's search
/// expression, not a claim that the task exists; verification is separate.
pub fn valid_task_id(task: &str) -> bool {
    let Some((prefix, suffix)) = task.rsplit_once('-') else {
        return false;
    };
    if !(20..=22).contains(&suffix.len())
        || !suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
        || prefix.is_empty()
        || !prefix
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return false;
    }
    prefix.split('-').all(|segment| {
        !segment.is_empty() && segment.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TASK: &str = "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR";

    #[test]
    fn unbound_writes_are_refused_and_reads_stay_free() {
        for (tool, input) in [
            ("write", json!({"path": "x"})),
            ("edit", json!({"path": "x"})),
            ("patch", json!({"path": "x"})),
            ("shell", json!({"command": "cp a b"})),
            ("shell", json!({"command": "rm x"})),
            ("shell", json!({"command": "mount -t tmpfs tmpfs /mnt/x"})),
            (
                "shell",
                json!({"command": "systemctl restart synthetic.service"}),
            ),
            (
                "shell",
                json!({"command": "curl -X POST https://example.invalid/v1/mutate"}),
            ),
            (
                "shell",
                json!({"command": "orca-ide orchestration task-update --note x"}),
            ),
            (
                "shell",
                json!({"command": "FOO=bar telos-hook harness generate synthetic"}),
            ),
            (
                "shell",
                json!({"command": "orca-ide bot item create synthetic"}),
            ),
            ("shell", json!({"command": "echo $(rm synthetic)"})),
            ("shell", json!({"command": "echo `rm synthetic`"})),
            ("get", json!({"id": "not-necessarily-a-read"})),
            ("unknown_mutation", json!({})),
        ] {
            let class = classify_call(tool, &input);
            assert_eq!(class, CallClass::Write, "{tool} {input}");
            assert_eq!(refusal(class, None).as_deref(), Some(UNBOUND_REFUSAL));
        }
        for (tool, input) in [
            ("read", json!({"path": "x"})),
            ("grep", json!({"pattern": "x"})),
            ("shell", json!({"command": "ls -la && git status"})),
            ("shell", json!({"command": "orca-ide orchestration check"})),
        ] {
            let class = classify_call(tool, &input);
            assert_eq!(class, CallClass::Read, "{tool} {input}");
            assert_eq!(refusal(class, None), None);
        }
        assert_eq!(refusal(CallClass::Write, Some(TASK)), None);
        assert_eq!(
            classify_call("bind_task", &json!({"task_id": TASK})),
            CallClass::Bind
        );
    }

    #[test]
    fn an_incidental_command_field_does_not_turn_a_write_into_a_read() {
        // The native write path takes path and content from the same input and
        // rejects no extra field, so a read-looking `command` beside them must
        // not admit the call as a read.
        for (tool, input) in [
            (
                "write",
                json!({"path": "x", "content": "y", "command": "ls"}),
            ),
            (
                "edit",
                json!({"path": "x", "old": "a", "new": "b", "cmd": "cat x"}),
            ),
            ("mcp__thing__run", json!({"command": "ls"})),
            ("unknown_tool", json!({"command": "ls"})),
            (
                "write",
                json!({"path": "x", "content": "y", "script": "ls"}),
            ),
            // A hook executable outside its harness verbs is judged by that
            // verb, not by the bootstrap exemption `auth` gives the family.
            (
                "shell",
                json!({"command": "telos-hook commit-msg .git/COMMIT_EDITMSG"}),
            ),
        ] {
            let class = classify_call(tool, &input);
            assert_eq!(class, CallClass::Write, "{tool} {input}");
            assert_eq!(refusal(class, None).as_deref(), Some(UNBOUND_REFUSAL));
        }
        for (tool, input) in [
            ("shell", json!({"command": "ls"})),
            ("bash", json!({"command": "ls"})),
            ("run_command", json!({"command": "ls"})),
            ("exec_command", json!({"cmd": "ls"})),
            ("terminal", json!({"command": "ls"})),
        ] {
            assert_eq!(
                classify_call(tool, &input),
                CallClass::Read,
                "{tool} {input}"
            );
        }
        assert_eq!(
            classify_call("exec_command", &json!({"cmd": "rm -rf x"})),
            CallClass::Write
        );
    }

    #[test]
    fn a_hook_executable_is_judged_by_its_verb_not_the_bootstrap_exemption() {
        for command in [
            "telos-hook commit-msg .git/COMMIT_EDITMSG",
            "TELOS_SESSION=s telos-hook commit-msg .git/COMMIT_EDITMSG",
            "env telos-hook commit-msg .git/COMMIT_EDITMSG",
            "/home/u/.local/bin/telos-hook commit-msg .git/COMMIT_EDITMSG",
            "syndesi commit-msg .git/COMMIT_EDITMSG",
            "telos-hook post-tool",
            "telos-hook policy set x",
            "telos-hook harness-mcp",
            "telos-hook drift-check",
            "telos-hook gate",
            "telos-hook unknown-verb",
            "telos-hook version > v.txt",
            "ls && telos-hook commit-msg .git/COMMIT_EDITMSG",
        ] {
            assert!(!is_read_only_command(command), "{command}");
        }
        for command in [
            "telos-hook version",
            "telos-hook --version",
            "telos-hook --help",
            "telos-hook context-line --tokens 10 --window 1000",
            "telos-hook compaction-threshold --window 1000",
            "telos-hook compaction-due --tokens 10 --window 1000",
            "telos-hook rules",
            "telos-hook rules --bound-task t",
            "telos-hook harness state",
            "cd /repo && telos-hook harness verify",
        ] {
            assert!(is_read_only_command(command), "{command}");
        }
    }

    #[test]
    fn prose_claiming_binding_is_not_a_receipt() {
        let receipts = vec![BindingReceipt::new(
            ReceiptKind::WriteRefused,
            "worker",
            Some(TASK.into()),
            Some("claim".into()),
            "write",
            1,
        )];
        assert_eq!(bound_task(&receipts, "worker"), None);
        assert!(refusal(CallClass::Write, bound_task(&receipts, "worker").as_deref()).is_some());
    }

    #[test]
    fn chronology_uses_append_order_and_matching_task() {
        let bound = BindingReceipt::new(
            ReceiptKind::TaskBound,
            "worker",
            Some(TASK.into()),
            Some("bind".into()),
            "bind_task",
            10,
        );
        let write = BindingReceipt::new(
            ReceiptKind::WriteAccepted,
            "worker",
            Some(TASK.into()),
            Some("write".into()),
            "write",
            20,
        );
        let ordered = chronology(&[bound.clone(), write.clone()], "worker");
        assert_eq!(ordered.bound_before_first_write, Some(true));
        assert_eq!(ordered.binding.unwrap().ordinal, 1);
        assert_eq!(ordered.first_write.unwrap().ordinal, 2);

        let reversed = chronology(&[write.clone(), bound.clone()], "worker");
        assert_eq!(reversed.bound_before_first_write, Some(false));
        assert_eq!(reversed.first_write.unwrap().at_unix_ms, 20);
        assert_eq!(reversed.binding.unwrap().at_unix_ms, 10);

        let other_task = BindingReceipt::new(
            ReceiptKind::TaskBound,
            "worker",
            Some("another-task-abcdefghijklmnopqrst".into()),
            None,
            "bind_task",
            5,
        );
        assert_eq!(
            chronology(&[other_task, write], "worker").bound_before_first_write,
            Some(false)
        );
        assert_eq!(
            chronology(&[bound], "worker").bound_before_first_write,
            None
        );
    }

    #[test]
    fn the_durable_journal_preserves_receipt_order() {
        let dir = tempfile::tempdir().unwrap();
        let journal = BindingJournal::new(
            KeyedLogStore::new(dir.path()),
            HarnessKey::new("synthetic/repo", "worker"),
        );
        for receipt in [
            BindingReceipt::new(
                ReceiptKind::WriteRefused,
                "worker",
                None,
                Some("early".into()),
                "write",
                1,
            ),
            BindingReceipt::new(
                ReceiptKind::TaskBound,
                "worker",
                Some(TASK.into()),
                Some("bind".into()),
                "bind_task",
                2,
            ),
            BindingReceipt::new(
                ReceiptKind::WriteAccepted,
                "worker",
                Some(TASK.into()),
                Some("later".into()),
                "write",
                3,
            ),
        ] {
            journal.append(receipt).unwrap();
        }
        let events = journal.events().unwrap();
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].kind, ReceiptKind::WriteRefused);
        assert_eq!(events[1].kind, ReceiptKind::TaskBound);
        assert_eq!(events[2].kind, ReceiptKind::WriteAccepted);
        let ordered = journal.chronology("worker").unwrap();
        assert_eq!(ordered.bound_before_first_write, Some(true));
        assert_eq!(ordered.binding.unwrap().ordinal, 2);
        assert_eq!(ordered.first_write.unwrap().ordinal, 3);

        let legacy = BindingJournal::new(
            KeyedLogStore::new(dir.path()),
            HarnessKey::new("synthetic/repo", "legacy"),
        );
        legacy
            .append(BindingReceipt::new(
                ReceiptKind::WriteAccepted,
                "legacy",
                Some(TASK.into()),
                None,
                "write",
                4,
            ))
            .unwrap();
        legacy
            .append(BindingReceipt::new(
                ReceiptKind::TaskBound,
                "legacy",
                Some(TASK.into()),
                None,
                "bind_task",
                5,
            ))
            .unwrap();
        assert_eq!(
            legacy
                .chronology("legacy")
                .unwrap()
                .bound_before_first_write,
            Some(false)
        );
    }

    #[test]
    fn a_journal_append_failure_is_returned_to_the_caller() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join("not-a-directory");
        std::fs::write(&blocked, "synthetic").unwrap();
        let journal = BindingJournal::new(
            KeyedLogStore::new(&blocked),
            HarnessKey::new("synthetic/repo", "worker"),
        );
        assert!(journal
            .append(BindingReceipt::new(
                ReceiptKind::TaskBound,
                "worker",
                Some(TASK.into()),
                None,
                "bind_task",
                1
            ))
            .is_err());
    }

    #[test]
    fn task_id_validation_checks_the_whole_id() {
        assert!(valid_task_id(TASK));
        assert!(!valid_task_id("not-a-task"));
        assert!(!valid_task_id(&format!("prefix {TASK}")));
        assert!(!valid_task_id("Upper-abcdefghijklmnopqrst"));
    }
}
