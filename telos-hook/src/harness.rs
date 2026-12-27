//! The harness surface: `telos-hook harness <command>`, the PreToolUse `gate`,
//! and the stdio MCP server (`telos-hook harness-mcp`).
//!
//! One engine, three faces, no second copy of the policy:
//!
//! * the CLI is what a human or an agent types;
//! * `gate` is what `~/.claude/settings.json` runs on PreToolUse — it reads the
//!   hook payload and calls [`telos_harness::authorize`], the same function the
//!   CLI's `auth` and the MCP tool `harness_authorize` call;
//! * `harness-mcp` is what `conduit` federates, so claude / pi / codex / opencode
//!   all read and update *their own* harness through the same API.
//!
//! The old gate was a 418-line bash script re-implementing a read-only allowlist
//! because the engine's `authorize_action` had been deleted; its own header said
//! the classifier "belongs back in the engine". That is this file.

use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use telos_harness::{
    auth::{floor_trip, Action, Verdict},
    compile, Freshness, HarnessKey, HarnessStore, KeyedLogStore, Receipt,
};
use telos_harness::policy_tables::{Provenance, RefusalRecord, UNKNOWN};
use telos_harness::read_floor::Floor;

use crate::policy_reader::{self, Loaded};

pub mod binding;
mod completion;
pub mod drift_check;
pub mod mcp;
mod pi_floors;
mod review;

const USAGE: &str = "\
telos-hook harness <command> — the per-task harness, keyed by (task, repo), stored in iotadb-log.

  generate \"<task>\" [--repo <path>] [--task-id <id>] [--session-id <s>] [--phase <label>] [--store <dir>]
        compile the constraint list for this task and file it under its key
  state   [--repo <path>] [--task-id <id>] [--session-id <s>] [--store <dir>] [--json]
        the key, the phase, the counts and FRESH|STALE|ABSENT
  phase <label> [same flags]        move this task's phase (a record, not an edit)
  bind-review --binding <file> [same flags]        bind this task and checkout branch to its review
  resume-review [same flags]        retry delivery of the previously checked revision
  verify  [same flags] [--json]     run this task's verification steps, truthfully
  auth <edit|bash> <target> [same flags]
        the engine's decision for one action: exit 0 allows, exit 2 refuses
  render  [same flags]              the markdown twin of the record (what .harness/HARNESS.md held)
  keys    [--store <dir>]           every key this store holds

  completion bind --binding <json> [same flags]
        persist this task/repo's owner-approved PRs and acceptance criteria through conduit
  completion reconcile [same flags]
        backfill current GitHub state through the same lifecycle reconciliation path

  version                           the build identity (the install step compares this)
  check --runtime pi --tool T --input JSON
        the read floor for one Pi tool call: prints a JSON decision, allow or deny
  pi-floor --tool T --input JSON
        the Pi adapter's pre-tool phase: check plus the workflow floors (binding, write
        boundary, lane, commit, completion claim, read-only allowance)
  bind --task <id> --session <s> [--cwd <dir>] [--call-id <id>]
        verify and bind this session, with a durable task_bound receipt
  binding [--session <s>] [--cwd <dir>]
        the confirmed binding and bound-before-first-write chronology, as JSON
  verdict --text \"<verdict>\" --rounds <n>
        parse one critic verdict (accept / refine with rounds left / discard); exit 2 if malformed,
        and an exhausted round budget is written to the audit log
  gate                              the PreToolUse gate: read the hook payload on stdin
  harness-mcp                       the stdio MCP server (conduit federates it)

The identity comes from --task-id, else $TELOS_TASK_ID / $OPERATELY_TASK_ID, else
--session-id / $TELOS_SESSION_ID / $PI_SESSION_ID / $CLAUDE_SESSION_ID / $CODEX_SESSION_ID.
A harness MUST be keyed: generating without one would recreate the shared slot this replaces.

Nothing is ever written inside a repository. The store is $TELOS_HARNESS_DIR, else
$XDG_STATE_HOME/telos/harness, else ~/.local/state/telos/harness, one durable log per key.";

/// `telos-hook harness …`
pub fn run(argv: &[String]) -> ExitCode {
    // The policy in force is read before any subcommand judges or delivers: `generate` and `render` deliver the
    // deployed rule texts through `constraints`, `auth` and `verdict` judge by the deployed tables, and every
    // record names the policy in force (G2 of the item 637 review: the tables were installed by the gate and the
    // Pi seam only, so every other process delivered the compiled-in texts).
    let policy = policy_reader::load();
    run_with_policy(argv, &policy)
}

/// [`run`] with the policy already read (the MCP server and the tests read it once and call this).
pub fn run_with_policy(argv: &[String], policy: &Loaded) -> ExitCode {
    let Some(command) = argv.first().map(String::as_str) else {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    };
    match command {
        "--help" | "-h" | "help" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        "generate" => {
            let args = &argv[1..];
            let task = positionals(
                args,
                &["--repo", "--task-id", "--session-id", "--store", "--phase"],
            )
            .first()
            .cloned()
            .unwrap_or_default();
            let task = task.trim().to_string();
            if task.is_empty() || task.starts_with('-') {
                eprintln!(
                    "telos-hook harness generate: the task text `{task}` is empty or looks like a flag.\n\
                     Usage: telos-hook harness generate \"<task>\" [--task-id <id>] [--repo <path>]"
                );
                return ExitCode::from(2);
            }
            with_ctx(args, |ctx| {
                let phase = flag(args, "--phase");
                let v = do_generate(ctx, &task, phase.as_deref())?;
                println!("harness written: {}", v["key"].as_str().unwrap_or(""));
                println!("status: FRESH (offset {})", v["offset"]);
                println!(
                    "constraints: {} · steps: {} · task_hash {}",
                    v["constraints"],
                    v["steps"],
                    v["task_hash"].as_str().unwrap_or("")
                );
                println!("store: {}", v["log"].as_str().unwrap_or(""));
                Ok(())
            })
        }
        "state" => {
            let args = &argv[1..];
            with_ctx(args, |ctx| {
                let v = do_state(ctx)?;
                if has(args, "--json") {
                    println!("{v}");
                } else {
                    let status = v["status"].as_str().unwrap_or("ABSENT");
                    if let Some(s) = v.get("state").filter(|s| !s.is_null()) {
                        println!("key: {}", v["key"].as_str().unwrap_or(""));
                        println!("phase: {}", s["phase"].as_str().unwrap_or(""));
                        println!("task: {}", s["task"].as_str().unwrap_or(""));
                        println!(
                            "constraints: {} · steps: {} · receipts: {} · records: {}",
                            s["constraints"], s["steps"], s["receipts"], s["records"]
                        );
                    } else {
                        println!("no harness for {}", v["key"].as_str().unwrap_or(""));
                    }
                    println!("status: {status}");
                }
                if status_is_fresh(&v) {
                    Ok(())
                } else {
                    Err(ExitCode::from(1))
                }
            })
        }
        "phase" => {
            let args = &argv[1..];
            let label = positionals(args, &["--repo", "--task-id", "--session-id", "--store"])
                .first()
                .cloned()
                .unwrap_or_default();
            if label.trim().is_empty() {
                eprintln!("telos-hook harness phase: a phase label is required");
                return ExitCode::from(2);
            }
            with_ctx(args, |ctx| {
                let v = do_phase(ctx, label.trim())?;
                if has(args, "--json") {
                    println!("{v}");
                } else {
                    println!("phase: {} (offset {})", label.trim(), v["offset"]);
                }
                Ok(())
            })
        }
        "verify" => {
            let args = &argv[1..];
            with_ctx(args, |ctx| {
                let v = do_verify(ctx, false)?;
                if has(args, "--json") {
                    println!("{v}");
                }
                if v["failed"].as_u64().unwrap_or(0) > 0 {
                    Err(ExitCode::from(1))
                } else {
                    Ok(())
                }
            })
        }
        "resume-review" => with_ctx(&argv[1..], |ctx| {
            let bound = review::before(ctx, &ctx.root).map_err(review::error)?
                .ok_or_else(|| review::error("no independent review binding"))?;
            let result = bound.handoff(ctx, review::Qualification::PreviouslyVerified).map_err(review::error)?;
            println!("{result}");
            Ok(())
        }),
        "bind-review" => {
            let args = &argv[1..];
            with_ctx(args, |ctx| {
                let path =
                    flag(args, "--binding").ok_or_else(|| review::error("missing --binding"))?;
                review::bind(ctx, Path::new(&path)).map_err(review::error)?;
                println!("review binding recorded");
                Ok(())
            })
        }
        "completion" => {
            let args = &argv[1..];
            with_ctx(args, |ctx| {
                let command = args.first().map(String::as_str).unwrap_or("");
                let v = completion::invoke(ctx, command, flag(args, "--binding").as_deref())?;
                println!("{v}");
                Ok(())
            })
        }
        "version" => {
            println!("{}", version_line());
            ExitCode::SUCCESS
        }
        "check" => check_for_pi(&argv[1..], policy),
        "pi-floor" => pi_floor(&argv[1..], policy),
        "bind" => bind_command(&argv[1..]),
        "binding" => binding_command(&argv[1..]),
        "verdict" => verdict_command(&argv[1..]),
        "auth" => {
            let args = &argv[1..];
            let pos = positionals(args, &["--repo", "--task-id", "--session-id", "--store"]);
            let (Some(kind), Some(target)) = (pos.first(), pos.get(1)) else {
                eprintln!(
                    "telos-hook harness auth: needs a kind (edit|bash) and a target\n\n{USAGE}"
                );
                return ExitCode::from(2);
            };
            with_ctx(args, |ctx| {
                let v = do_authorize(ctx, kind, target)?;
                if v["allowed"].as_bool().unwrap_or(false) {
                    println!("ALLOW {}", v["reason"].as_str().unwrap_or(""));
                    Ok(())
                } else {
                    eprintln!(
                        "REFUSE [{}] {}",
                        v["rule"].as_str().unwrap_or(""),
                        v["detail"].as_str().unwrap_or("")
                    );
                    Err(ExitCode::from(2))
                }
            })
        }
        "render" => {
            let args = &argv[1..];
            with_ctx(args, |ctx| {
                let s = ctx.store.state(&ctx.key).map_err(io_err)?.ok_or_else(|| {
                    eprintln!(
                        "telos-hook harness render: no harness for {}",
                        ctx.key.uri()
                    );
                    ExitCode::from(1)
                })?;
                print!("{}", compile::render_markdown(&s.harness));
                Ok(())
            })
        }
        "keys" => {
            let store = store_for(&argv[1..]);
            match store.keys() {
                Ok(keys) => {
                    for k in keys {
                        println!("{}", k.uri());
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("telos-hook harness keys: {e}");
                    ExitCode::from(1)
                }
            }
        }
        other => {
            eprintln!("telos-hook harness: unknown command `{other}`\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn status_is_fresh(v: &Value) -> bool {
    v["status"].as_str() == Some("FRESH")
}

fn io_err(e: telos_harness::StoreError) -> ExitCode {
    eprintln!("telos-hook harness: {e}");
    ExitCode::from(1)
}

/// Resolve the context, run, and turn an error into the right exit code.
fn with_ctx(args: &[String], f: impl FnOnce(&Ctx) -> Result<(), ExitCode>) -> ExitCode {
    match ctx_for(args, None) {
        Ok(ctx) => match f(&ctx) {
            Ok(()) => ExitCode::SUCCESS,
            Err(code) => code,
        },
        Err(e) => {
            eprintln!("telos-hook harness: {e}");
            ExitCode::from(2)
        }
    }
}

// ---------------------------------------------------------------------------
// Argument and context resolution
// ---------------------------------------------------------------------------

pub(crate) fn flag(args: &[String], name: &str) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == name {
            return args.get(i + 1).cloned();
        }
        if let Some(v) = args[i].strip_prefix(&format!("{name}=")) {
            return Some(v.to_string());
        }
        i += 1;
    }
    None
}

fn has(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

/// Every argument that is not a flag or a flag's value.
fn positionals(args: &[String], _value_flags: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a.starts_with("--") {
            let takes_value = !a.contains('=')
                && matches!(
                    a.as_str(),
                    "--repo" | "--task-id" | "--session-id" | "--store" | "--phase"
                );
            i += if takes_value { 2 } else { 1 };
            continue;
        }
        out.push(a.clone());
        i += 1;
    }
    out
}

pub(crate) use telos_harness::key::{session_from_env, task_from_env};

/// A resolved key, the repository root it was resolved in, and the store.
pub(crate) struct Ctx {
    pub key: HarnessKey,
    pub root: PathBuf,
    pub session: Option<String>,
    pub store: KeyedLogStore,
}

pub(crate) fn store_for(args: &[String]) -> KeyedLogStore {
    match flag(args, "--store") {
        Some(dir) => KeyedLogStore::new(dir),
        None => KeyedLogStore::default_store(),
    }
}

/// Resolve `--repo` (default: the toplevel of `$PWD`, else `$PWD`) and the identity.
pub(crate) fn ctx_for(args: &[String], root: Option<PathBuf>) -> Result<Ctx, String> {
    let root = match root {
        Some(r) => r,
        None => {
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let given = flag(args, "--repo")
                .map(PathBuf::from)
                .unwrap_or_else(|| cwd.clone());
            let abs = if given.is_absolute() {
                given
            } else {
                cwd.join(given)
            };
            telos_harness::key::toplevel(&abs).unwrap_or(abs)
        }
    };
    let session = flag(args, "--session-id").or_else(session_from_env);
    let task = flag(args, "--task-id")
        .or_else(task_from_env)
        .or_else(|| session.clone())
        .ok_or_else(|| {
            "no task id and no session id. A harness is keyed by one of them — pass --task-id <id> \
             (or set TELOS_TASK_ID / OPERATELY_TASK_ID), or run inside a session that exports one. \
             An unkeyed harness is the shared slot this replaces."
                .to_string()
        })?;
    let key = HarnessKey::new(telos_harness::repo_identity(&root), task);
    Ok(Ctx {
        key,
        root,
        session,
        store: store_for(args),
    })
}

// ---------------------------------------------------------------------------
// The operations, shared by the CLI and the MCP tools
// ---------------------------------------------------------------------------

/// Compile and file a harness. Returns the JSON the CLI and the MCP tool print.
pub(crate) fn do_generate(ctx: &Ctx, task: &str, phase: Option<&str>) -> Result<Value, ExitCode> {
    if let Some(path) = std::env::var_os("TELOS_REVIEW_BINDING") {
        review::bind(ctx, Path::new(&path)).map_err(review::error)?;
    }
    let mut harness = compile::generate(&ctx.key, &ctx.root, task, ctx.session.as_deref(), now());
    if let Some(phase) = phase {
        harness.phase = phase.to_string();
    }
    let offset = ctx.store.put_harness(&ctx.key, &harness).map_err(io_err)?;
    Ok(json!({
        "key": ctx.key.uri(),
        "repo": ctx.key.repo,
        "task": ctx.key.task,
        "status": "FRESH",
        "offset": offset,
        "constraints": harness.constraints.len(),
        "steps": harness.steps.len(),
        "task_hash": harness.task_hash,
        "log": ctx.key.log_path(ctx.store.dir()).display().to_string(),
    }))
}

pub(crate) fn do_state(ctx: &Ctx) -> Result<Value, ExitCode> {
    let state = ctx.store.state(&ctx.key).map_err(io_err)?;
    let status = match &state {
        Some(s) => s.harness.freshness(),
        None => Freshness::Absent,
    };
    let detail = state.as_ref().map(|s| {
        let reasons = match &status {
            Freshness::Stale { reason } => Some(reason.clone()),
            _ => None,
        };
        json!({
            "phase": s.phase,
            "task": s.harness.task,
            "constraints": s.harness.constraints.len(),
            "steps": s.harness.steps.len(),
            "task_hash": s.harness.task_hash,
            "records": s.records,
            "last_offset": s.last_offset,
            "receipts": s.receipts.len(),
            "created_unix": s.harness.created_unix,
            "updated_unix": s.updated_unix,
            "stale_reason": reasons,
            "repo_root": s.harness.repo_root,
        })
    });
    Ok(json!({
        "key": ctx.key.uri(),
        "repo": ctx.key.repo,
        "task": ctx.key.task,
        "status": status.verdict_word(),
        "state": detail,
    }))
}

pub(crate) fn do_phase(ctx: &Ctx, label: &str) -> Result<Value, ExitCode> {
    match ctx.store.state(&ctx.key) {
        Ok(Some(_)) => {}
        Ok(None) => {
            eprintln!(
                "telos-hook harness phase: no harness for {} — move a phase only after generate",
                ctx.key.uri()
            );
            return Err(ExitCode::from(1));
        }
        Err(e) => return Err(io_err(e)),
    }
    let offset = ctx.store.set_phase(&ctx.key, label).map_err(io_err)?;
    // CLI and MCP both pass here. A phase claim is a wakeup, not proof of delivery.
    let completion = completion::lifecycle(ctx)?;
    Ok(json!({"key": ctx.key.uri(), "phase": label, "offset": offset, "completion": completion}))
}

/// Run every executable verification step and record a receipt for each. The
/// output is a claim about what ran, never a claim that something passed without
/// running it.
pub(crate) fn do_verify(ctx: &Ctx, quiet: bool) -> Result<Value, ExitCode> {
    let state = match ctx.store.state(&ctx.key) {
        Ok(Some(s)) => s,
        Ok(None) => {
            eprintln!(
                "telos-hook harness verify: no harness for {}",
                ctx.key.uri()
            );
            return Err(ExitCode::from(1));
        }
        Err(e) => return Err(io_err(e)),
    };
    let review = review::before(ctx, Path::new(&state.harness.repo_root)).map_err(review::error)?;
    let mut results = Vec::new();
    let mut failed = 0usize;
    for step in &state.harness.steps {
        let Some(command) = &step.command else {
            if !quiet {
                println!("SKIP  {} — {}", step.id, step.text);
            }
            results.push(json!({"step": step.id, "skipped": true, "text": step.text}));
            continue;
        };
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(command)
            .current_dir(&state.harness.repo_root)
            .output();
        let (exit_code, text, passed) = match out {
            Ok(o) => {
                let mut combined = String::from_utf8_lossy(&o.stdout).to_string();
                combined.push_str(&String::from_utf8_lossy(&o.stderr));
                (
                    o.status.code().unwrap_or(-1),
                    tail(&combined, 2000),
                    o.status.success(),
                )
            }
            Err(e) => (-1, format!("could not run: {e}"), false),
        };
        if !passed {
            failed += 1;
        }
        let receipt = Receipt {
            step_id: step.id.clone(),
            command: command.clone(),
            exit_code,
            passed,
            at_unix: now(),
            output_tail: text.clone(),
        };
        ctx.store.put_receipt(&ctx.key, receipt).map_err(io_err)?;
        if !quiet {
            println!(
                "{}  {} — `{command}` (exit {exit_code})",
                if passed { "PASS" } else { "FAIL" },
                step.id
            );
            if !passed && !text.trim().is_empty() {
                println!("      {}", text.trim().replace('\n', "\n      "));
            }
        }
        results.push(json!({"step": step.id, "command": command, "exit": exit_code, "passed": passed, "output": text}));
    }
    if state.harness.steps.is_empty() && !quiet {
        println!("no executable verification steps for this repo root");
    }
    let review = match review {
        Some(bound) if failed == 0 => {
            if !results.iter().any(|step| step["passed"] == true) {
                return Err(review::error(
                    "bound review needs at least one executed check",
                ));
            }
            bound.handoff(ctx, review::Qualification::VerifiedNow).map_err(review::error)?
        }
        _ => Value::Null,
    };
    let completion = if failed == 0 {
        completion::lifecycle(ctx)?
    } else {
        Value::Null
    };
    let mut result =
        json!({"key": ctx.key.uri(), "failed": failed, "steps": results, "completion": completion});
    if !review.is_null() {
        result["review"] = review;
    }
    Ok(result)
}

pub(crate) fn do_authorize(ctx: &Ctx, kind: &str, target: &str) -> Result<Value, ExitCode> {
    let action = match kind {
        "edit" | "write" | "notebook-edit" => Action::Edit {
            path: target.to_string(),
        },
        "bash" | "command" => Action::Bash {
            command: target.to_string(),
        },
        other => {
            eprintln!("telos-hook harness auth: unknown kind `{other}` (edit|bash)");
            return Err(ExitCode::from(2));
        }
    };
    let verdict = telos_harness::authorize(&ctx.store, &ctx.key, &action).map_err(io_err)?;
    Ok(match verdict {
        Verdict::Allow { reason } => {
            json!({"allowed": true, "reason": reason, "key": ctx.key.uri()})
        }
        Verdict::Refuse { rule, detail } => {
            json!({"allowed": false, "rule": rule.name(), "detail": detail, "key": ctx.key.uri()})
        }
    })
}

pub(crate) fn now() -> i64 {
    telos_harness::store::now_unix()
}

fn tail(s: &str, n: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= n {
        return s.to_string();
    }
    chars[chars.len() - n..].iter().collect()
}

// ---------------------------------------------------------------------------
// The PreToolUse gate
// ---------------------------------------------------------------------------

/// The refusal record: every refusal, every floor, is one JSONL line (`RefusalRecord`): the rule, the floor's tag,
/// the class, the tool, the provenance (dispatch, task, lane, host) and the policy in force (the deployed artefact's
/// digest and the receipt of its apply, or the bootstrap tables). R-X lines carry their structured fields too
/// (`event`, `loop`, `rounds`), as they always have. The record never carries a message or a path of the refused
/// call: a refusal's text is for the agent, and the sweep that counts refusals per 100 tool calls needs the rule and
/// the policy, never the content (the M0 inventory found only R-X recording; T10's count was not computable).
///
/// The path is the harness's own state root: `$TELOS_HARNESS_DIR` when the harness is configured with one, else
/// `<home of the uid the kernel reports>/.local/state/telos/harness/audit.jsonl`, the home read from the root-owned
/// `/etc/passwd`. `$HOME`, `$XDG_STATE_HOME` and `$TELOS_AUDIT_PATH` never select it: no caller-supplied value does,
/// which is why there is no owner exemption left to wear - a process that clears or forges `TELOS_LANE` /
/// `TELOS_DISPATCH_ID` finds the record exactly where a lane does. `$TELOS_AUDIT_PATH` set by any caller is refused
/// (its value is never used) and the attempt is itself recorded. `$TELOS_HARNESS_DIR` is the harness's own state
/// configuration, not an audit selector: a caller who sets it moves all harness state, and removing that last knob
/// needs the store itself out of the lane's reach (item 824's C3 control, a later slice).
///
/// The write is append-only (`OpenOptions::append`), the contract conduit's hook audit log keeps (`conduit::hooks::
/// HookSink::Jsonl`, `examples::audit_log`); telos-hook does not link conduit (a separate workspace with its own
/// heavy graph), so this is that same append-only contract in the record telos-hook already owns.
///
/// Best effort by design: the refusal stands whatever the log does, and a failed write is reported on stderr rather
/// than swallowed.
fn audit_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TELOS_HARNESS_DIR") {
        return PathBuf::from(dir);
    }
    match passwd_home(telos_harness::owner_floor::current_uid()) {
        Some(home) => home.join(".local/state/telos/harness"),
        // A uid with no passwd entry: its home is all that is left. Stated, not hidden.
        None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
            .join(".local/state/telos/harness"),
    }
}

fn audit_path() -> PathBuf {
    audit_dir().join("audit.jsonl")
}

/// The home `/etc/passwd` (root-owned) gives `uid`. The kernel's uid decides, not an environment variable.
fn passwd_home(uid: u32) -> Option<PathBuf> {
    let text = std::fs::read_to_string("/etc/passwd").ok()?;
    for line in text.lines() {
        let mut fields = line.split(':');
        let _name = fields.next();
        let _password = fields.next();
        let id = fields.next().and_then(|f| f.parse::<u32>().ok());
        let _gid = fields.next();
        let _gecos = fields.next();
        let home = fields.next();
        if id == Some(uid) {
            return home.filter(|h| !h.is_empty()).map(PathBuf::from);
        }
    }
    None
}

/// The session this process runs as, as the binding record keys it: the launcher's Orca
/// session when it exports one, else the session id the adapter passes (the same list the
/// usage names). This is the key [`binding::load`] matches the record with, so a signed
/// record another session left in a shared home is not read as this lane's own.
fn current_session() -> Option<String> {
    for name in [
        "ORCA_SESSION_ID",
        "TELOS_SESSION_ID",
        "PI_SESSION_ID",
        "CLAUDE_SESSION_ID",
        "CODEX_SESSION_ID",
    ] {
        if let Ok(value) = std::env::var(name) {
            let trimmed = value.trim().to_string();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

/// Who is refused and where, from the harness's own facts only:
///
/// * `host` - `/etc/hostname`, a root-owned fact.
/// * `task` - the hook's own session binding (`harness::binding`), the record the task-binding floor decides from,
///   never a tool argument and never `TELOS_TASK_ID`.
/// * `dispatch`, `lane` - `unknown`. No harness-side fact establishes them today: the dispatch is known only to the
///   Orca launcher that exports it and the harness establishes no lane identity of its own. Item 824 S3 issues the
///   principal that will, and until then the values `TELOS_DISPATCH_ID` / `TELOS_LANE` carry are the caller's claim
///   and are not recorded.
fn provenance() -> Provenance {
    let key = binding::read_key_from(&binding::home());
    let binding = binding::load(current_session().as_deref());
    Provenance {
        dispatch: UNKNOWN.to_owned(),
        task: binding
            .as_ref()
            .map(|r| r.task_id.clone())
            .unwrap_or_else(|| UNKNOWN.to_owned()),
        // Only a signed record whose mac verifies under the store's key establishes a lane
        // identity; an unsigned (migration) record, or one that verifies under no key,
        // establishes nothing, as before.
        lane: binding
            .as_ref()
            .and_then(|r| binding::lane_identity(r, key.as_ref()))
            .unwrap_or_else(|| UNKNOWN.to_owned()),
        host: telos_harness::owner_floor::own_hostname(),
    }
}

/// Append one refusal record, and first the record of any attempt to choose the record's own path.
fn append_audit(record: RefusalRecord) {
    let path = audit_path();
    if let Some(attempted) = std::env::var_os("TELOS_AUDIT_PATH").map(PathBuf::from) {
        write_audit_line(
            &path,
            &RefusalRecord {
                rule: "audit-path".to_owned(),
                tag: "[evidence]".to_owned(),
                class: Some("redirect".to_owned()),
                event: None,
                loop_phrase: None,
                rounds: None,
                tool: record.tool.clone(),
                provenance: record.provenance.clone(),
                attempted: Some(attempted.display().to_string()),
                policy: record.policy.clone(),
            },
        );
    }
    write_audit_line(&path, &record);
}


/// Append one record to `path`, append-only, creating the parent directory. A failure is reported, never swallowed.
fn write_audit_line(path: &Path, record: &RefusalRecord) {
    let line = record.jsonl(telos_harness::owner_floor::now_unix());
    let append = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
        std::io::Write::write_all(&mut f, format!("{line}\n").as_bytes())
    };
    if let Err(e) = append() {
        eprintln!(
            "[refusal-record] the audit line could not be written to {}: {e}",
            path.display()
        );
    }
}

fn policy_record() -> serde_json::Value {
    policy_reader::record_in_force()
}

/// Record an owner-floor refusal: every rule, R-X's structured fields included.
fn audit_refusal(r: &telos_harness::owner_floor::Refusal, tool: &str) {
    append_audit(RefusalRecord {
        rule: r.rule.to_owned(),
        tag: format!("[owner-floor {}]", r.rule),
        class: None,
        event: r.audit.as_ref().map(|a| a.event.to_owned()),
        loop_phrase: r.audit.as_ref().map(|a| a.loop_phrase.clone()),
        rounds: r.audit.as_ref().and_then(|a| a.rounds),
        tool: tool.to_owned(),
        provenance: provenance(),
        attempted: None,
        policy: policy_record(),
    });
}

/// Record a read-floor refusal: the floor as the rule, its class.
fn audit_read_floor(r: &telos_harness::read_floor::Refusal, tool: &str) {
    let (rule, tag) = match r.floor {
        Floor::Secrets => ("secrets-floor", "[secrets-floor]"),
        Floor::SessionTranscript => ("session-io-floor", "[session-io-floor]"),
        Floor::MemoryScatter => ("memory-floor", "[memory-floor]"),
    };
    append_audit(RefusalRecord {
        rule: rule.to_owned(),
        tag: tag.to_owned(),
        class: Some(r.rule.to_owned()),
        event: None,
        loop_phrase: None,
        rounds: None,
        tool: tool.to_owned(),
        provenance: provenance(),
        attempted: None,
        policy: policy_record(),
    });
}

/// Record a read-floor refusal the floor itself did not produce (a payload that could not be read or parsed):
/// the read floor's tag and rule, the class `unparseable`.
fn audit_secrets_floor(class: &str, tool: &str) {
    append_audit(RefusalRecord {
        rule: "secrets-floor".to_owned(),
        tag: "[secrets-floor]".to_owned(),
        class: Some(class.to_owned()),
        event: None,
        loop_phrase: None,
        rounds: None,
        tool: tool.to_owned(),
        provenance: provenance(),
        attempted: None,
        policy: policy_record(),
    });
}

/// Record a refusal of the harness half: the destructive-command floor, the machine floor, freshness, a preflight,
/// or a policy deployment that cannot be verified. `rule` is the floor, `class` what tripped.
fn audit_harness(rule: &str, class: &str, tool: &str) {
    append_audit(RefusalRecord {
        rule: rule.to_owned(),
        tag: "[harness]".to_owned(),
        class: Some(class.to_owned()),
        event: None,
        loop_phrase: None,
        rounds: None,
        tool: tool.to_owned(),
        provenance: provenance(),
        attempted: None,
        policy: policy_record(),
    });
}

/// Does a closed policy refuse this call? A deployment that exists and cannot be verified refuses every call the
/// floors judge - an edit or write, or any tool carrying a command - and lets a pure read through (it carries no
/// text the floors judge; the read floor has already had its say).
fn closed_refusal(policy: &Loaded, tool: &str, input: &Value) -> Option<String> {
    let closed = policy.closed()?;
    let name = tool.to_ascii_lowercase();
    let is_edit = matches!(
        name.as_str(),
        "edit" | "write" | "notebookedit" | "apply_patch" | "multiedit"
    );
    let judged = is_edit || telos_harness::owner_floor::command_in(input, &name).is_some();
    judged.then(|| closed.message())
}

/// `telos-hook gate` — the PreToolUse hook. Exit 0 allows, exit 2 blocks and
/// shows stderr to the model.
///
/// Two abstentions, both inherited deliberately from the gate this replaces,
/// because a gate that guesses is worse than one that abstains:
/// * a payload it cannot classify has no tool name, so there is nothing to
///   authorise;
/// * a target outside every git repository has no repository harness to protect
///   (other hooks own where files may be written).
pub fn gate() -> ExitCode {
    let mut payload = String::new();
    let read_ok = std::io::stdin().read_to_string(&mut payload).is_ok();
    let parsed = serde_json::from_str::<Value>(&payload).ok();
    // The policy in force is read before anything else in this process judges: the deployed, signed artefact is
    // verified and its tables installed (R-P and R-C read them when the host is built below), or the compiled-in
    // bootstrap tables stay, or the deployment is CLOSED and every judged call is refused.
    let policy = policy_reader::load();
    // The read floor runs FIRST and is not behind `TELOS_HARNESS_GATE=off`, a repository, a task key or a
    // read-only allowance: a secret is refused whatever the harness says. An unreadable or unparseable
    // payload is refused too (fail closed).
    match (&parsed, read_ok) {
        (Some(v), true) => {
            let tool = v.get("tool_name").and_then(Value::as_str).unwrap_or("");
            if let Some(refusal) = read_floor_verdict(v) {
                audit_read_floor(&refusal, tool);
                eprintln!("{}", refusal.message());
                return ExitCode::from(2);
            }
            if let Some(reason) = closed_refusal(&policy, tool, v.get("tool_input").unwrap_or(&Value::Null)) {
                audit_harness("policy", "closed", tool);
                eprintln!("{reason}");
                return ExitCode::from(2);
            }
            // The Rust destructive half, always on (T4): the command position, like `authorize` below judges it,
            // but not behind the task key or TELOS_HARNESS_GATE - the ordering the read floor has.
            let input = v.get("tool_input").cloned().unwrap_or(Value::Null);
            if let Some(command) = telos_harness::owner_floor::command_in(&input, tool) {
                if let Some(class) = telos_harness::auth::destructive(&command) {
                    audit_harness("destructive-command", class, tool);
                    eprintln!(
                        "[harness] blocked (destructive-command): `{class}` is a destructive command and is never run (rank 0 floor). {}",
                        policy.in_force()
                    );
                    return ExitCode::from(2);
                }
            }
        }
        _ => {
            audit_secrets_floor("unparseable", "");
            eprintln!(
                "[secrets-floor] blocked (unparseable): the hook payload could not be read; refused fail-closed."
            );
            return ExitCode::from(2);
        }
    }
    if let Some(v) = parsed.as_ref() {
        let tool = v.get("tool_name").and_then(Value::as_str).unwrap_or("");
        let input = v.get("tool_input").unwrap_or(&Value::Null);
        // The owner floor (item 189) is always on, like the read floor: not behind a task key or TELOS_HARNESS_GATE.
        if let Err(r) = telos_harness::owner_floor::check_payload(v, &telos_harness::owner_floor::Host::from_env()) {
            audit_refusal(&r, tool);
            eprintln!("{}", r.message);
            return ExitCode::from(2);
        }
        // Advisory mode allows the local build but still prints the sanctioned remote route.
        for advisory in telos_harness::owner_floor::advisories() {
            eprintln!("{advisory}");
        }
        if let Err(reason) = workspace_preflight(tool, input) {
            audit_harness("workspace", "preflight", tool);
            eprintln!("{reason}");
            return ExitCode::from(2);
        }
        if let Err(reason) = worktree_preflight(tool, input) {
            audit_harness("worktree", "preflight", tool);
            eprintln!("{reason}");
            return ExitCode::from(2);
        }
    }
    match std::env::var("TELOS_HARNESS_GATE").or_else(|_| std::env::var("SYNDESI_HARNESS_GATE")) {
        Ok(v) if v.eq_ignore_ascii_case("off") => return ExitCode::SUCCESS,
        _ => {}
    }
    let Some(v) = parsed else {
        return ExitCode::SUCCESS;
    };
    let tool = v
        .get("tool_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if tool.is_empty() {
        return ExitCode::SUCCESS;
    }
    let cwd = v.get("cwd").and_then(Value::as_str).map(PathBuf::from);
    let payload_session = v
        .get("session_id")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let store = KeyedLogStore::default_store();

    let (action, root) = match tool.as_str() {
        "Edit" | "Write" | "NotebookEdit" => {
            let path = match checked_edit_target(
                EditRuntime::Claude,
                &tool,
                v.get("tool_input"),
                v.get("cwd"),
            ) {
                Ok(path) => path,
                Err(reason) => {
                    audit_harness("machine-floor", "edit-target", &tool);
                    eprintln!("{reason}");
                    return ExitCode::from(2);
                }
            };
            // Edits are authorised against the repository that OWNS the file.
            let dir = Path::new(&path)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."));
            let home = std::env::var("HOME").unwrap_or_default();
            if !home.is_empty() && path.starts_with(&format!("{home}/.claude")) {
                return ExitCode::SUCCESS;
            }
            (Action::Edit { path }, telos_harness::key::toplevel(&dir))
        }
        "Bash" => {
            let command = v
                .get("tool_input")
                .and_then(|t| t.get("command"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if command.trim().is_empty() {
                return ExitCode::SUCCESS;
            }
            (
                Action::Bash {
                    command: command.clone(),
                },
                bash_root(&command, cwd.as_deref()),
            )
        }
        _ => return ExitCode::SUCCESS,
    };

    let Some(root) = root else {
        // No repository: nothing to protect, and nothing to authorise against.
        return ExitCode::SUCCESS;
    };
    let Some(task) = task_from_env()
        .or(payload_session)
        .or_else(session_from_env)
    else {
        eprintln!(
            "[harness] not checked: this session exports no task id and the payload carries no session id, so the \
             action cannot be keyed to a harness. Set TELOS_TASK_ID (the Operately task) in the environment that \
             launches the agent."
        );
        return ExitCode::SUCCESS;
    };
    let key = HarnessKey::new(telos_harness::repo_identity(&root), task);
    let verdict = match telos_harness::authorize(&store, &key, &action) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[harness] not checked: the store failed: {e}");
            return ExitCode::SUCCESS;
        }
    };
    if verdict.allowed() {
        return ExitCode::SUCCESS;
    }
    if let Verdict::Refuse { rule, .. } = &verdict {
        audit_harness("harness", rule.name(), &tool);
    }
    eprintln!("{}", verdict.message());
    eprintln!("(key {})", key.uri());
    if verdict.exit_code() == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}

/// The read floor for one hook payload (`tool_name`, `tool_input`, `cwd`). `None` = not a secret read.
fn read_floor_verdict(v: &Value) -> Option<telos_harness::read_floor::Refusal> {
    let tool = v.get("tool_name").and_then(Value::as_str).unwrap_or("");
    if tool.is_empty() {
        return None;
    }
    let input = v.get("tool_input").cloned().unwrap_or(Value::Null);
    let cwd = v
        .get("cwd")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"));
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/".into()));
    telos_harness::read_floor::check(tool, &input, &cwd, &home).err()
}

/// The one canonical version line: `telos-hook version` and `telos-hook harness version` both print it, and the
/// install step compares it between the new and the live binary.
/// The one canonical version line: `telos-hook version` and `telos-hook harness version` both print it, and the
/// install step compares it between the new and the live binary. `policy-reader 1` names the build that reads the
/// deployed policy (T4): one that prints only `read-floor 1` predates it and embeds its tables.
pub fn version_line() -> String {
    format!(
        "telos-hook {} (read-floor 1, policy-reader 1)",
        env!("CARGO_PKG_VERSION")
    )
}

#[derive(Clone, Copy)]
enum EditRuntime {
    Claude,
    Pi,
}

/// The production edit adapter, including tool-specific target selection.
/// Claude Edit/Write require file_path; NotebookEdit requires notebook_path.
/// Pi edit/write accept path OR file_path. Exactly one recognized target key
/// may be present: wrong keys or competing aliases refuse, even if values agree.
/// Resolve against the request's authoritative tool cwd, never process cwd.
/// Absolute targets need no base; relative targets require an explicit absolute,
/// existing directory. Joining deliberately applies ALL existing substring
/// floors to the full target: a protected cwd can deny an ordinary relative leaf,
/// unlike an absolute target outside that cwd. No other floor is loosened.
/// The stable-tree precondition of `floor_trip` also applies to this preflight.
fn checked_edit_target(
    runtime: EditRuntime,
    tool: &str,
    input: Option<&Value>,
    cwd: Option<&Value>,
) -> Result<String, String> {
    let invalid = || {
        "[harness] blocked (machine-floor): missing/malformed/conflicting edit target or ambiguous tool cwd; refused fail-closed."
            .to_string()
    };
    let fields: &[&str] = match (runtime, tool) {
        (EditRuntime::Claude, "Edit" | "Write") => &["file_path"],
        (EditRuntime::Claude, "NotebookEdit") => &["notebook_path"],
        (EditRuntime::Pi, t)
            if t.eq_ignore_ascii_case("edit") || t.eq_ignore_ascii_case("write") =>
        {
            &["path", "file_path"]
        }
        _ => return Err(invalid()),
    };
    let input = input.ok_or_else(invalid)?;
    let mut supplied = ["path", "file_path", "notebook_path"]
        .into_iter()
        .filter_map(|field| input.get(field).map(|value| (field, value)));
    let (field, value) = supplied.next().ok_or_else(invalid)?;
    if supplied.next().is_some() || !fields.contains(&field) {
        return Err(invalid());
    }
    let raw = value
        .as_str()
        .filter(|p| !p.is_empty() && !p.contains('\0'))
        .ok_or_else(invalid)?;
    let target = Path::new(raw);
    let absolute = if target.is_absolute() {
        target.to_path_buf()
    } else {
        let base = cwd.and_then(Value::as_str).ok_or_else(invalid)?;
        let base = Path::new(base);
        if !base.is_absolute() || !base.is_dir() {
            return Err(invalid());
        }
        base.join(target)
    };
    let path = absolute.to_str().ok_or_else(invalid)?.to_string();
    if let Some((needle, text)) = floor_trip(&path) {
        return Err(format!(
            "[harness] blocked (machine-floor): {text} — the target is `{path}` (pattern `{needle}`). Rank 0: no harness authorises this."
        ));
    }
    Ok(path)
}

/// `telos-hook harness verdict --text "<verdict>" --rounds <n>`: the three-way critic verdict as a typed contract.
/// Prints `{"verdict":"accept|refine|discard","rounds_used":..,"rounds_left":..}` and exits 0; a malformed verdict
/// exits 2, and an exhausted budget writes its audit line first.
fn verdict_command(args: &[String]) -> ExitCode {
    use telos_harness::owner_floor::{parse_verdict, Verdict};
    let text = flag(args, "--text").unwrap_or_default();
    let rounds: u32 = flag(args, "--rounds").and_then(|r| r.parse().ok()).unwrap_or(0);
    match parse_verdict(&text, rounds) {
        Ok(v) => {
            let (used, left) = match &v {
                Verdict::Refine { rounds_used, rounds_left, .. } => (Some(*rounds_used), Some(*rounds_left)),
                _ => (None, None),
            };
            println!("{}", json!({"verdict": v.label(), "rounds_used": used, "rounds_left": left}));
            ExitCode::SUCCESS
        }
        Err(e) => {
            if let Some(event) = e.audit.as_ref() {
                append_audit(RefusalRecord {
                    rule: "R-X".to_owned(),
                    tag: "[owner-floor R-X]".to_owned(),
                    class: None,
                    event: Some(event.event.to_owned()),
                    loop_phrase: Some(event.loop_phrase.clone()),
                    rounds: event.rounds,
                    tool: "verdict".to_owned(),
                    provenance: provenance(),
                    attempted: None,
                    policy: policy_record(),
                });
            }
            eprintln!("{}", e.message);
            ExitCode::from(2)
        }
    }
}

/// `telos-hook harness check --runtime pi --tool T --input JSON` — the seam peregrine-governance calls for
/// every Pi tool call. Prints `{"decision":"allow|deny","reason":...}` and exits 0; an input that does not
/// parse is a deny. Pi spells the tools `read`/`grep`/`bash`/`write`/`edit`; the floor is the same.
///
/// The ordering is the `gate`'s (T4): the read floor FIRST, then the policy in force (a deployment that cannot be
/// verified refuses every judged call), then the Rust destructive half — always on, judged on the command position
/// like the gate's `authorize`, which the Pi path never reached before — then the owner floor, the preflights and
/// the edit target. Every refusal is recorded.
fn check_for_pi(args: &[String], policy: &Loaded) -> ExitCode {
    check_for_pi_with(args, policy, false)
}

/// The repository a binding journal is keyed by: the worktree or repository
/// toplevel of `cwd`, so a session that `cd`s into a package keeps the journal
/// it bound under. A directory outside every repository is its own identity.
fn journal_repo_dir(cwd: &Path) -> PathBuf {
    telos_harness::key::toplevel(cwd).unwrap_or_else(|| cwd.to_path_buf())
}

/// The receipt journal for one session and repository, in the same harness
/// state root as the refusal audit. The launch identity never selects a task.
fn binding_journal(
    cwd: &Path,
    session: Option<&str>,
) -> telos_harness::task_binding::BindingJournal {
    let session_id = session
        .filter(|session| !session.trim().is_empty())
        .unwrap_or(UNKNOWN);
    let key = HarnessKey::new(
        telos_harness::key::repo_identity(&journal_repo_dir(cwd)),
        session_id,
    );
    telos_harness::task_binding::BindingJournal::new(KeyedLogStore::new(audit_dir()), key)
}

/// Append a binding-floor receipt or return the error that must refuse the
/// operation. Receipts are required evidence, not best-effort audit lines.
fn record_binding_receipt(
    cwd: &Path,
    session: Option<&str>,
    kind: telos_harness::task_binding::ReceiptKind,
    task_id: Option<String>,
    call_id: Option<String>,
    tool: &str,
) -> Result<(), String> {
    use telos_harness::task_binding::{now_unix_ms, BindingReceipt};
    let at_unix_ms = now_unix_ms().map_err(|error| error.to_string())?;
    let receipt = BindingReceipt::new(
        kind,
        session.unwrap_or(""),
        task_id,
        call_id,
        tool,
        at_unix_ms,
    );
    binding_journal(cwd, session)
        .append(receipt)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Does the durable journal confirm this exact session and task? A verified
/// record without its `task_bound` receipt is not enough to admit a write.
fn receipt_confirms(cwd: &Path, session: Option<&str>, task: &str) -> Result<bool, String> {
    let events = binding_journal(cwd, session)
        .events()
        .map_err(|error| error.to_string())?;
    Ok(
        telos_harness::task_binding::bound_task(&events, session.unwrap_or("")).as_deref()
            == Some(task),
    )
}

fn receipt_call_id(input: &Value) -> Option<String> {
    input
        .get("call_id")
        .or_else(|| input.get("tool_call_id"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// `telos-hook harness pi-floor ...` - the Pi adapter's pre-tool phase: [`check_for_pi`] plus
/// the adapter's workflow floors (the shared task binding and read allowance, plus the write
/// boundary, lane, commit and completion rules). The adapter calls this one command;
/// `check` stays the policy seam alone, which is what the floor tables drive.
fn pi_floor(args: &[String], policy: &Loaded) -> ExitCode {
    check_for_pi_with(args, policy, true)
}

fn check_for_pi_with(args: &[String], policy: &Loaded, workflow: bool) -> ExitCode {
    let tool = flag(args, "--tool").unwrap_or_default();
    let input = flag(args, "--input").unwrap_or_default();
    let deny = |reason: String| {
        println!("{}", json!({"decision": "deny", "reason": reason}));
        // The exit code mirrors the decision, so a caller that reads only the exit code fails closed.
        ExitCode::from(2)
    };
    let Ok(input) = serde_json::from_str::<Value>(&input) else {
        audit_secrets_floor("unparseable", &tool);
        return deny("[secrets-floor] the tool input could not be parsed; refused fail-closed.".into());
    };
    let cwd = input
        .get("cwd")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"));
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/".into()));
    // 1. The read floor, first.
    if let Err(r) = telos_harness::read_floor::check(&tool, &input, &cwd, &home) {
        audit_read_floor(&r, &tool);
        return deny(r.message());
    }
    // 2. The shared worker-binding floor (item 996). It runs before every
    // mutating floor so an unbound write always names the one repair. Reads
    // and the bind_task call itself stay free.
    let session = input
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|session| !session.trim().is_empty());
    let class = telos_harness::task_binding::classify_call(&tool, &input);
    let bound = if workflow {
        let recorded = match binding::bound_task(&input, session) {
            Ok(bound) => bound,
            Err(reason) => {
                audit_harness("task-binding", "claimed-not-recorded", &tool);
                return deny(reason);
            }
        };
        match recorded {
            Some(task) => match receipt_confirms(&cwd, session, &task) {
                Ok(true) => Some(task),
                Ok(false) => None,
                Err(error) if class == telos_harness::task_binding::CallClass::Write => {
                    audit_harness("task-binding", "receipt-unavailable", &tool);
                    return deny(format!(
                        "{} The binding chronology could not be read: {error}",
                        telos_harness::task_binding::UNBOUND_REFUSAL
                    ));
                }
                Err(_) => None,
            },
            None => None,
        }
    } else {
        None
    };
    if workflow {
        if let Some(reason) = telos_harness::task_binding::refusal(class, bound.as_deref()) {
            if let Err(error) = record_binding_receipt(
                &cwd,
                session,
                telos_harness::task_binding::ReceiptKind::WriteRefused,
                None,
                receipt_call_id(&input),
                &tool,
            ) {
                audit_harness("task-binding", "receipt-unavailable", &tool);
                return deny(format!(
                    "{reason} The refusal receipt could not be written: {error}"
                ));
            }
            audit_harness("task-binding", "unbound-write", &tool);
            return deny(reason);
        }
    }
    // 3. The policy in force.
    if let Some(reason) = closed_refusal(policy, &tool, &input) {
        audit_harness("policy", "closed", &tool);
        return deny(reason);
    }
    // 4. The Rust destructive half: the command position of each segment, never the raw text (the Pi adapter's
    //    own regular expression over the whole command is the copy that refused a status body for the word it
    //    treated as a power command and a file read for a file name; this half exempts both by construction).
    //    Where the gate runs it: before the owner floor, so both seams refuse the same call by the same rule.
    if let Some(command) = telos_harness::owner_floor::command_in(&input, &tool) {
        if let Some(class) = telos_harness::auth::destructive(&command) {
            audit_harness("destructive-command", class, &tool);
            return deny(format!(
                "[harness] blocked (destructive-command): `{class}` is a destructive command and is never run (rank 0 floor). {}",
                policy.in_force()
            ));
        }
    }
    // 5. The owner floor.
    if let Err(r) = telos_harness::owner_floor::check_payload(
        &json!({"tool_name": tool, "tool_input": input}),
        &telos_harness::owner_floor::Host::from_env(),
    ) {
        audit_refusal(&r, &tool);
        return deny(r.message);
    }
    for advisory in telos_harness::owner_floor::advisories() {
        eprintln!("{advisory}");
    }
    // 6. The preflights and the edit target.
    if let Err(reason) = workspace_preflight(&tool, &input) {
        audit_harness("workspace", "preflight", &tool);
        return deny(reason);
    }
    if let Err(reason) = worktree_preflight(&tool, &input) {
        audit_harness("worktree", "preflight", &tool);
        return deny(reason);
    }
    if matches!(tool.to_ascii_lowercase().as_str(), "write" | "edit") {
        if let Err(reason) = checked_edit_target(EditRuntime::Pi, &tool, Some(&input), input.get("cwd")) {
            audit_harness("machine-floor", "edit-target", &tool);
            return deny(reason);
        }
    }
    if workflow {
        // 7. The remaining Pi workflow floors: the lane rule, completion
        //    claims, commits and the write boundary. Task binding and its
        //    chronology are the shared floor in step 2, not a Pi-only copy.
        if let Some(command) = telos_harness::owner_floor::command_in(&input, &tool) {
            if let Some(reason) = pi_floors::download_into_shell_refusal(&command) {
                audit_harness("destructive-command", "download-into-shell", &tool);
                return deny(reason);
            }
            if let Some(reason) = pi_floors::lane_refusal(&command) {
                audit_harness("lane", "cargo-slot-server", &tool);
                return deny(reason);
            }
            // The DoD is read only for a completion claim, and cached on the binding: one
            // fetch per binding, never one per bash call. A DoD that cannot be read refuses
            // the claim - it is never judged against nothing.
            if pi_floors::is_completion_claim(&command) {
                let dod = match bound.as_deref() {
                    Some(task) => match binding::dod_for_claim(task, session) {
                        Ok(dod) => dod,
                        Err(cause) => {
                            audit_harness("completion-claim", "dod-unavailable", &tool);
                            return deny(format!(
                                "completion claim refused: the bound task's definition of done could not be read ({cause}); refusing rather than judging it against nothing."
                            ));
                        }
                    },
                    None => String::new(),
                };
                if let Some(reason) = pi_floors::completion_refusal(&command, &dod) {
                    audit_harness("completion-claim", "missing-evidence", &tool);
                    return deny(reason);
                }
            }
            if let Some(reason) = pi_floors::commit_refusal(&command, bound.as_deref()) {
                audit_harness("task-binding", "commit-without-task", &tool);
                return deny(reason);
            }
        }
        if matches!(tool.to_ascii_lowercase().as_str(), "write" | "edit") {
            if let Some(path) = input
                .get("path")
                .or_else(|| input.get("file_path"))
                .and_then(Value::as_str)
            {
                if let Some(reason) = pi_floors::outside_write_refusal(
                    path,
                    &cwd.to_string_lossy(),
                    &home.to_string_lossy(),
                ) {
                    audit_harness("write-boundary", "outside-worktree", &tool);
                    return deny(reason);
                }
            }
        }
    }
    if workflow && class == telos_harness::task_binding::CallClass::Write {
        if let Err(error) = record_binding_receipt(
            &cwd,
            session,
            telos_harness::task_binding::ReceiptKind::WriteAccepted,
            bound.clone(),
            receipt_call_id(&input),
            &tool,
        ) {
            audit_harness("task-binding", "receipt-unavailable", &tool);
            return deny(format!(
                "write refused: the binding chronology could not be recorded: {error}"
            ));
        }
    }
    println!("{}", json!({"decision": "allow"}));
    ExitCode::SUCCESS
}

/// `telos-hook harness bind --task <id> --session <s> [--cwd <dir>]`:
/// verify the task against Operately, persist the session's signed record and
/// append its `task_bound` receipt. Unverified brief auto-binds are refused.
fn bind_command(args: &[String]) -> ExitCode {
    let task = flag(args, "--task").unwrap_or_default();
    let session = flag(args, "--session")
        .filter(|session| !session.trim().is_empty())
        .or_else(current_session);
    let cwd = flag(args, "--cwd").unwrap_or_else(|| {
        std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    });
    if !telos_harness::task_binding::valid_task_id(&task) {
        eprintln!("telos-hook harness bind: not an Operately task id: {task}");
        return ExitCode::from(2);
    }
    let Some(session) = session else {
        eprintln!(
            "NOT bound: a stable session id is required; call bind_task from the worker session."
        );
        return ExitCode::from(2);
    };
    if args.iter().any(|arg| arg == "--unverified") {
        eprintln!("NOT bound: an unverified brief auto-bind is not a bind; call bind_task with the task id from your brief.");
        return ExitCode::from(2);
    }
    let dod = match binding::verify(&task) {
        Ok(dod) => Some(dod),
        Err(problem) => {
            eprintln!("NOT bound: {problem}");
            return ExitCode::from(2);
        }
    };
    let record = {
        let mut record = binding::record(&task, Some(&session), &cwd, true, dod);
        record.orca_session = flag(args, "--orca-session").or_else(|| {
            std::env::var("ORCA_SESSION_ID")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        });
        record
    };
    if let Err(error) = binding::persist(&record) {
        eprintln!(
            "NOT bound: the binding could not be persisted to {}: {error}",
            binding::binding_path().display()
        );
        return ExitCode::from(2);
    }
    if let Err(error) = record_binding_receipt(
        Path::new(&cwd),
        Some(&session),
        telos_harness::task_binding::ReceiptKind::TaskBound,
        Some(task.clone()),
        flag(args, "--call-id"),
        "bind_task",
    ) {
        eprintln!("NOT bound: the task_bound receipt could not be written: {error}");
        return ExitCode::from(2);
    }
    println!(
        "{}",
        json!({"bound": true, "task": task, "verified": true, "dod": record.dod.is_some(), "bound_at": record.at})
    );
    ExitCode::SUCCESS
}

/// `telos-hook harness binding [--session <s>] [--cwd <dir>]`: the confirmed
/// binding and its coordinator-readable chronology, as JSON.
fn binding_command(args: &[String]) -> ExitCode {
    let session = flag(args, "--session").filter(|session| !session.trim().is_empty());
    let cwd = flag(args, "--cwd").unwrap_or_else(|| {
        std::env::current_dir()
            .map(|path| path.display().to_string())
            .unwrap_or_default()
    });
    let record = session
        .as_deref()
        .and_then(|session| binding::load(Some(session)))
        .filter(|record| record.verified);
    match record {
        Some(record) => {
            let confirmed = receipt_confirms(Path::new(&cwd), session.as_deref(), &record.task_id);
            let chronology = binding_journal(Path::new(&cwd), session.as_deref())
                .chronology(session.as_deref().unwrap_or(""))
                .map_err(|error| error.to_string());
            match (confirmed, chronology) {
                (Ok(true), Ok(chronology)) => println!(
                    "{}",
                    json!({
                        "bound": true,
                        "task": record.task_id,
                        "verified": true,
                        "dod": record.dod.is_some(),
                        "session_id": record.session_id,
                        "cwd": record.cwd,
                        "bound_at": record.at,
                        "chronology": chronology,
                    })
                ),
                (confirmed, chronology) => println!(
                    "{}",
                    json!({
                        "bound": false,
                        "task": record.task_id,
                        "verified": true,
                        "confirmation_error": confirmed.err(),
                        "chronology_error": chronology.err(),
                    })
                ),
            }
        }
        None => println!("{}", json!({"bound": false})),
    }
    ExitCode::SUCCESS
}

/// Managed coordination is deliberately fail-closed for direct writes: a hook
/// cannot keep a lease locked while another process performs the write. Clients
/// must route mutations through Coordinator::edit (or its JSON adapter), not
/// treat a successful PreToolUse check as a durable mutation capability.
/// This guard runs even with TELOS_HARNESS_GATE=off. The service, not an agent,
/// owns the environment and state directory in a managed workflow.
fn workspace_preflight(tool: &str, input: &Value) -> Result<(), String> {
    if std::env::var_os("TELOS_WORKSPACE_DIR").is_none() { return Ok(()); }
    workspace_tool_policy(tool, input)
}
#[cfg(test)]
mod workspace_tests {
    use super::*;
    #[test]
    fn managed_tools_cannot_bypass_atomic_edit_authority() {
        for tool in ["edit", "write", "Edit", "Write", "NotebookEdit", "apply_patch"] {
            assert!(workspace_tool_policy(tool, &json!({"path":"lib.rs"})).is_err(), "{tool}");
        }
        assert!(workspace_tool_policy("bash", &json!({"command":"printf x > lib.rs"})).is_err());
        assert!(workspace_tool_policy("bash", &json!({"command":"ls -la"})).is_ok());
        assert!(workspace_tool_policy("read", &json!({"path":"lib.rs"})).is_ok());
    }
}

/// The worktree boundary (item 491): worktrunk is the one worktree manager and
/// grit the one parallel-run coordinator. It runs even with `TELOS_HARNESS_GATE=off`:
/// a route that bypasses the managed checkout is not a preference.
fn worktree_preflight(tool: &str, input: &Value) -> Result<(), String> {
    let name = tool.to_ascii_lowercase();
    if !matches!(name.as_str(), "bash" | "shell" | "exec") {
        return Ok(());
    }
    let command = input.get("command").and_then(Value::as_str).unwrap_or("");
    if command.is_empty() || !telos_harness::worktree_policy::is_worktree_command(command) {
        return Ok(());
    }
    let cwd = input
        .get("cwd")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default();
    let context = telos_harness::worktree_policy::context(&cwd);
    telos_harness::worktree_policy::check(command, &context)
}

#[cfg(test)]
mod worktree_tests {
    use super::*;

    #[test]
    fn the_gate_refuses_raw_git_and_allows_worktrunk() {
        let raw = json!({"command": "git worktree add ../topic"});
        assert!(worktree_preflight("bash", &raw).is_err());
        let orca = json!({"command": "orca worktree create --name topic"});
        assert!(worktree_preflight("bash", &orca).is_err());
        let managed = json!({"command": "wt list"});
        assert!(worktree_preflight("bash", &managed).is_ok());
        // A non-shell tool is not a command and has no worktree route to police.
        assert!(worktree_preflight("read", &raw).is_ok());
    }
}

fn workspace_tool_policy(tool: &str, input: &Value) -> Result<(), String> {
    let name = tool.to_ascii_lowercase();
    if matches!(name.as_str(), "edit" | "write" | "notebookedit" | "apply_patch") {
        return Err("[workspace] direct mutation refused: route through telos_harness::workspace::Coordinator::edit with the task/agent ticket; a preflight is not a lease guard".into());
    }
    if matches!(name.as_str(), "bash" | "shell" | "exec") {
        let command = input.get("command").and_then(Value::as_str).unwrap_or("");
        // No shell mutation can bypass the native authority seam. Existing
        // read-only classification remains shared with the harness, not copied.
        if command.is_empty() || !telos_harness::auth::is_read_only(command) {
            return Err("[workspace] unguarded shell mutation refused; use the governed workspace API".into());
        }
    }
    Ok(())
}

/// The repository a bash command will run in: its `cwd`, adjusted by a leading
/// `cd DIR` or a `git -C DIR`, because PreToolUse reports the cwd as of *before*
/// the command runs.
fn bash_root(command: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let base = match cwd {
        Some(c) => c.to_path_buf(),
        None => std::env::current_dir().ok()?,
    };
    let trimmed = command.trim_start();
    let dir = if let Some(rest) = trimmed.strip_prefix("git -C ") {
        rest.split_whitespace().next().map(PathBuf::from)
    } else if let Some(rest) = trimmed.strip_prefix("cd ") {
        let head = rest.split("&&").next().unwrap_or(rest);
        let head = head.split(';').next().unwrap_or(head).trim();
        let head = head.trim_matches(|c| c == '"' || c == '\'').trim();
        if head.is_empty() {
            None
        } else {
            Some(PathBuf::from(head))
        }
    } else {
        None
    };
    let target = match dir {
        Some(d) if d.is_absolute() => d,
        Some(d) => base.join(d),
        None => base,
    };
    telos_harness::key::toplevel(&target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_journal_identity_follows_the_repository_not_the_subdirectory() {
        // `repo_identity` reads `.git` only under the directory it is given, so
        // a session that bound at the root and then `cd`s into a package must
        // be keyed by the toplevel, or its later receipts cannot find the bind.
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join(".git")).unwrap();
        let package = root.path().join("crates/thing/src");
        std::fs::create_dir_all(&package).unwrap();
        let from_root = journal_repo_dir(root.path());
        let from_package = journal_repo_dir(&package);
        assert_eq!(from_root, from_package);
        assert_eq!(
            telos_harness::key::repo_identity(&from_package),
            telos_harness::key::repo_identity(root.path())
        );
        // Outside every repository the directory itself is the identity. The
        // sandbox's TMPDIR may sit under a repository (a home directory that is
        // one), so the loose directory is made where no ancestor holds `.git`.
        let loose = tempfile::tempdir_in("/tmp").unwrap();
        assert_eq!(
            journal_repo_dir(loose.path()).canonicalize().unwrap(),
            loose.path().canonicalize().unwrap()
        );
        // A directory under a repository that is not itself a worktree root is
        // keyed by that repository, as a session that starts in a plain folder
        // under the home repository expects.
        let under_home = tempfile::tempdir().unwrap();
        assert_eq!(
            journal_repo_dir(under_home.path()),
            telos_harness::key::toplevel(under_home.path()).unwrap()
        );
    }

    #[test]
    fn a_leading_cd_moves_the_repository_the_command_is_judged_in() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        for d in [a.path(), b.path()] {
            std::fs::create_dir_all(d.join(".git")).unwrap();
            std::fs::write(d.join(".git/config"), "[core]\n").unwrap();
        }
        let got = bash_root(&format!("cd {} && ls", b.path().display()), Some(a.path())).unwrap();
        assert_eq!(got, b.path().canonicalize().unwrap());
        let got = bash_root("ls", Some(a.path())).unwrap();
        assert_eq!(got, a.path().canonicalize().unwrap());
        let outside = tempfile::tempdir().unwrap();
        // TMPDIR may have a repository ancestor (e.g. a home dotfiles repo).
        assert_eq!(
            bash_root("ls", Some(outside.path())),
            telos_harness::key::toplevel(outside.path().parent().unwrap())
        );
    }

    #[test]
    fn a_git_dash_c_moves_the_repository_too() {
        let repo = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(repo.path().join(".git")).unwrap();
        let other = tempfile::tempdir().unwrap();
        let got = bash_root(
            &format!("git -C {} status", repo.path().display()),
            Some(other.path()),
        )
        .unwrap();
        assert_eq!(got, repo.path().canonicalize().unwrap());
    }

    #[test]
    fn positionals_do_not_eat_flag_values() {
        let args: Vec<String> = ["a task", "--repo", "/x", "--task-id=t1", "--json"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(positionals(&args, &[]), vec!["a task"]);
        assert_eq!(flag(&args, "--repo").as_deref(), Some("/x"));
        assert_eq!(flag(&args, "--task-id").as_deref(), Some("t1"));
        assert!(has(&args, "--json"));
    }

    #[test]
    fn the_usage_names_the_store_rather_than_a_repo_slot() {
        assert!(USAGE.contains("Nothing is ever written inside a repository"));
        assert!(USAGE.contains("iotadb-log"));
    }
}

#[cfg(test)]
mod edit_target_tests {
    use super::*;

    fn fixture() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("edit-target-fixture-")
            .tempdir_in(std::env::current_dir().unwrap())
            .unwrap()
    }

    fn pi(tool: &str, input: Value) -> ExitCode {
        // These tests judge the edit-target selection; the workflow floors have their own
        // suite in tests/pi_floors.rs. The binding is the hook's record - set in-process here,
        // because the unit test has no scratch HOME - never a tool argument.
        let record = binding::record(
            "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR",
            None,
            "/",
            true,
            None,
        );
        binding::with_test_binding(Some(record), || {
            check_for_pi(
                &[
                    "--runtime".into(),
                    "pi".into(),
                    "--tool".into(),
                    tool.into(),
                    "--input".into(),
                    input.to_string(),
                ],
                &Loaded::Bootstrap { looked: Vec::new() },
            )
        })
    }

    // Exercise the production adapter's tool-specific selection without
    // replacing global stdin or reading/writing a real harness store.
    fn claude(tool: &str, payload: Value) -> Result<String, String> {
        checked_edit_target(
            EditRuntime::Claude,
            tool,
            payload.get("tool_input"),
            payload.get("cwd"),
        )
    }

    #[test]
    fn absolute_github_targets_need_no_cwd_in_either_edit_entrypoint() {
        let f = fixture();
        let path = f.path().join(".github/workflows/ci.yml");
        assert_eq!(pi("edit", json!({"path": path})), ExitCode::SUCCESS);
        assert_eq!(pi("write", json!({"file_path": path})), ExitCode::SUCCESS);
        for tool in ["Edit", "Write"] {
            assert_eq!(
                claude(tool, json!({"tool_input": {"file_path": path}})).unwrap(),
                path.to_str().unwrap()
            );
        }
    }

    #[test]
    fn relative_edits_require_an_explicit_unambiguous_request_base() {
        let f = fixture();
        let file = f.path().join("not-a-directory");
        std::fs::write(&file, "public fixture").unwrap();
        for cwd in [
            Value::Null,
            json!(""),
            json!("relative-base"),
            json!(17),
            json!(f.path().join("absent")),
            json!(file),
        ] {
            assert_eq!(
                pi("edit", json!({"path": "ordinary", "cwd": cwd})),
                ExitCode::from(2)
            );
            assert!(claude(
                "Edit",
                json!({"tool_input": {"file_path": "ordinary"}, "cwd": cwd})
            )
            .is_err());
        }
        assert_eq!(pi("write", json!({"path": "ordinary"})), ExitCode::from(2));
        assert!(claude("Write", json!({"tool_input": {"file_path": "ordinary"}})).is_err());
    }

    #[test]
    fn absent_empty_and_malformed_edit_targets_refuse_instead_of_abstaining() {
        let f = fixture();
        for value in [json!(""), Value::Null, json!(42), json!("invalid\0name")] {
            for field in ["path", "file_path"] {
                let mut input = json!({"cwd": f.path()});
                input[field] = value.clone();
                for tool in ["edit", "write"] {
                    assert_eq!(pi(tool, input.clone()), ExitCode::from(2));
                }
            }
            for (tool, field) in [
                ("Edit", "file_path"),
                ("Write", "file_path"),
                ("NotebookEdit", "notebook_path"),
            ] {
                let mut input = json!({});
                input[field] = value.clone();
                assert!(claude(tool, json!({"tool_input": input, "cwd": f.path()})).is_err());
            }
        }
        for tool in ["Edit", "Write", "NotebookEdit"] {
            assert!(claude(tool, json!({"cwd": f.path()})).is_err());
            assert!(claude(tool, json!({"tool_input": {}, "cwd": f.path()})).is_err());
        }
        assert_eq!(pi("edit", json!({"cwd": f.path()})), ExitCode::from(2));
        assert_eq!(pi("edit", Value::Null), ExitCode::from(2));
    }

    #[test]
    fn valid_relative_github_and_notebook_targets_use_the_request_base() {
        let f = fixture();
        assert_ne!(std::env::current_dir().unwrap(), f.path());
        let relative = ".github/workflows/ci.yml";
        assert_eq!(
            pi("write", json!({"path": relative, "cwd": f.path()})),
            ExitCode::SUCCESS
        );
        let expected = f.path().join(relative);
        assert_eq!(
            claude(
                "Edit",
                json!({"tool_input": {"file_path": relative}, "cwd": f.path()})
            )
            .unwrap(),
            expected.to_str().unwrap()
        );
        assert_eq!(
            claude(
                "NotebookEdit",
                json!({"tool_input": {"notebook_path": "new.ipynb"}, "cwd": f.path()})
            )
            .unwrap(),
            f.path().join("new.ipynb").to_str().unwrap()
        );
        assert!(claude(
            "NotebookEdit",
            json!({"tool_input": {"notebook_path": ".git/config"}, "cwd": f.path()})
        )
        .is_err());
    }

    #[cfg(unix)]
    #[test]
    fn different_process_and_tool_cwd_cannot_hide_git_aliases() {
        let f = fixture();
        let git = f.path().join("private-repo/.git");
        std::fs::create_dir_all(git.join("hooks")).unwrap();
        std::os::unix::fs::symlink(&git, f.path().join("request-alias")).unwrap();
        assert_ne!(std::env::current_dir().unwrap(), f.path());
        for path in [
            "request-alias/config",
            "request-alias/hooks/new",
            "request-alias/../config",
        ] {
            assert_eq!(
                pi("edit", json!({"path": path, "cwd": f.path()})),
                ExitCode::from(2)
            );
            assert!(claude(
                "Edit",
                json!({"tool_input": {"file_path": path}, "cwd": f.path()})
            )
            .is_err());
        }
    }

    #[test]
    fn caller_contract_keeps_other_floors_and_unresolvable_paths_closed() {
        let f = fixture();
        for path in [
            ".env.local",
            "ordinary.pem",
            ".claude/config",
            "missing/../ordinary",
        ] {
            assert_eq!(
                pi("write", json!({"path": path, "cwd": f.path()})),
                ExitCode::from(2)
            );
            assert!(claude(
                "Write",
                json!({"tool_input": {"file_path": path}, "cwd": f.path()})
            )
            .is_err());
        }
    }

    #[test]
    fn claude_tools_require_their_authoritative_field_and_reject_competing_keys() {
        let f = fixture();
        for (tool, authoritative) in [
            ("Edit", "file_path"),
            ("Write", "file_path"),
            ("NotebookEdit", "notebook_path"),
        ] {
            let mut ordinary = json!({});
            ordinary[authoritative] = json!("ordinary");
            assert!(claude(tool, json!({"tool_input": ordinary, "cwd": f.path()})).is_ok());
            for wrong in ["path", "file_path", "notebook_path"] {
                if wrong == authoritative {
                    continue;
                }
                let mut input = json!({});
                input[wrong] = json!("ordinary");
                let error =
                    claude(tool, json!({"tool_input": input, "cwd": f.path()})).unwrap_err();
                assert!(
                    error.contains("conflicting edit target"),
                    "{tool}/{wrong}: {error}"
                );
                for competing in ["ordinary", ".git/config"] {
                    let mut input = json!({});
                    input[authoritative] = json!("ordinary");
                    input[wrong] = json!(competing);
                    let error =
                        claude(tool, json!({"tool_input": input, "cwd": f.path()})).unwrap_err();
                    assert!(
                        error.contains("conflicting edit target"),
                        "{tool}/{wrong}: {error}"
                    );
                }
            }
        }
    }

    #[test]
    fn pi_aliases_are_supported_exclusively_and_wrong_or_competing_keys_refuse() {
        let f = fixture();
        for tool in ["edit", "write", "EDIT", "Write"] {
            for field in ["path", "file_path"] {
                let mut input = json!({"cwd": f.path()});
                input[field] = json!("ordinary");
                assert_eq!(pi(tool, input.clone()), ExitCode::SUCCESS);
                input["notebook_path"] = json!("ordinary");
                assert_eq!(pi(tool, input), ExitCode::from(2));
            }
            assert_eq!(
                pi(tool, json!({"notebook_path": "ordinary", "cwd": f.path()})),
                ExitCode::from(2)
            );
            for other in [json!("ordinary"), json!(".git/config"), Value::Null] {
                assert_eq!(
                    pi(
                        tool,
                        json!({"path": "ordinary", "file_path": other, "cwd": f.path()})
                    ),
                    ExitCode::from(2)
                );
            }
        }
    }

    #[test]
    fn protected_cwd_substrings_apply_to_relative_leaves_but_not_outside_absolute_targets() {
        let f = fixture();
        for (name, needle) in [
            (".env-owned", ".env"),
            ("ordinary.key-owned", ".key"),
            (".claude-owned", ".claude"),
        ] {
            let cwd = f.path().join(name);
            std::fs::create_dir(&cwd).unwrap();
            for leaf in ["ordinary", ".github/workflows/ci.yml"] {
                assert_eq!(
                    pi("edit", json!({"path": leaf, "cwd": cwd})),
                    ExitCode::from(2)
                );
                for tool in ["Edit", "Write"] {
                    let error =
                        claude(tool, json!({"tool_input": {"file_path": leaf}, "cwd": cwd}))
                            .unwrap_err();
                    assert!(error.contains(&format!("pattern `{needle}`")), "{error}");
                }
                let error = claude(
                    "NotebookEdit",
                    json!({"tool_input": {"notebook_path": leaf}, "cwd": cwd}),
                )
                .unwrap_err();
                assert!(error.contains(&format!("pattern `{needle}`")), "{error}");
            }
            let outside = f.path().join("ordinary");
            // The request base here is the worktree, as the adapter sends it (the session
            // cwd): the absolute target outside the protected directory is not tripped by
            // the protected substring, and the write boundary sees a write inside the
            // worktree. With the protected directory as the base it would be outside it,
            // which is the boundary's own (correct) refusal, not the machine floor's.
            assert_eq!(
                pi("write", json!({"path": outside, "cwd": f.path()})),
                ExitCode::SUCCESS
            );
            assert!(claude(
                "Edit",
                json!({"tool_input": {"file_path": outside}, "cwd": cwd})
            )
            .is_ok());
        }
    }
}
