//! The `telos-runtime agent` argument vocabulary: the two flag tables, the strictly
//! parsed [`AgentOptions`], the one-pass parser, and the `[log] level` ladder
//! `--print-logs` filters by.
//!
//! The tables are the single definition of which flags take a value, so
//! [`take_value`] and the dangling-flag refusal cannot drift from each other.

use std::path::{Path, PathBuf};

use anyhow::Context;
use telos_agent::types::LogLevel;

/// Flags for `telos-runtime agent` that take a value. A present flag whose value is
/// missing (last argument, or followed by another value-taking flag) is a
/// usage error: it MUST NOT fall back to a default or to the real provider.
/// `--file`/`-f` is the repeatable one.
const AGENT_VALUE_FLAGS: &[&str] = &[
    "-p",
    "--prompt",
    "--model",
    "--agent",
    "--mode",
    "--work",
    "--events",
    "--mock",
    "--session-id",
    "--session",
    "--title",
    "--format",
    "--log-level",
    "--file",
    "-f",
];

/// Boolean `telos-runtime agent` flags. They take no value, so one of them must never
/// be swallowed as the value of a preceding value flag (`--model -c` is a
/// dangling `--model`, not the model named `-c`).
const AGENT_BOOL_FLAGS: &[&str] = &[
    "--allow-auth-json",
    "--no-auth-json",
    "-c",
    "--continue",
    "--print-logs",
    "--thinking",
];

/// The environment name that overrides `--log-level`, by the `INTENT_RATES_DIR`
/// convention already in this binary (`agent_cmd.rs::agent_run`).
const LOG_LEVEL_ENV: &str = "INTENT_LOG_LEVEL";

/// Strictly parsed `telos-runtime agent` options. Every value-taking flag either has a
/// value or is rejected by [`parse_agent_args`]; absence is `None` only when
/// the flag is truly absent.
#[derive(Default)]
pub struct AgentOptions {
    pub prompt: Option<String>,
    pub model: Option<String>,
    /// `--agent ROLE`: a name from the finite model-role registry
    /// (`telos_core::settings::ROLE_NAMES`), resolved against the merged config
    /// to a `provider/model` by `agent_cmd.rs::agent_run`. `--model` names that
    /// value directly and overrides the role.
    pub agent: Option<String>,
    pub mode: Option<String>,
    pub work: Option<String>,
    pub events: Option<String>,
    pub mock: Option<String>,
    pub session_id: Option<String>,
    /// `-c` / `--continue`: re-drive the record at `--events` through the
    /// append seam instead of opening a fresh one.
    pub resume: bool,
    /// The session `--session ID` names; the record must carry that label.
    pub session: Option<String>,
    /// `--title NAME`: the label this run's `session_started` carries, verbatim.
    /// The last `--title` on the command line wins, like every other
    /// single-slot value flag. An empty value is a title, not an absent one:
    /// `--title ""` is `Some("")` and records `"title":""`, so the operator's
    /// bytes reach the record unaltered and no flag is silently dropped. The
    /// flag is refused, not reinterpreted, where it cannot be honoured — see
    /// `agent_cmd::agent_run`.
    pub title: Option<String>,
    pub allow_auth_json: bool,
    /// `--format human|json`. `human` (the frozen stdout contract) is the
    /// default; `json` projects this run's record events onto stdout as NDJSON.
    pub format: Option<String>,
    /// `--print-logs`: this run's record rows on stderr, one per line, filtered
    /// by `log_level`. stdout keeps its own contract either way.
    pub print_logs: bool,
    /// The level `--log-level` or `INTENT_LOG_LEVEL` named, already validated;
    /// `None` when neither did, and the config layer is read then.
    pub log_level: Option<LogLevel>,
    /// `--file`/`-f` paths, in order; `--thinking` adds the reasoning directive.
    /// Both enter the user part through [`drive::user_part_text`].
    pub files: Vec<PathBuf>,
    pub thinking: bool,
}

/// The value the value-taking flag `arg` at `args[i]` names, or a usage error
/// when it has none (it is last, or the next is itself a flag). One rule for
/// every value flag, `--file` included.
fn take_value(args: &[String], i: usize, arg: &str) -> Result<String, String> {
    let is_flag = |a: &String| {
        AGENT_VALUE_FLAGS.contains(&a.as_str()) || AGENT_BOOL_FLAGS.contains(&a.as_str())
    };
    args.get(i + 1)
        .filter(|v| !is_flag(v))
        .cloned()
        .ok_or_else(|| format!("missing value for {arg}"))
}

/// Parse `telos-runtime agent` arguments in one pass; a message maps to `exit::USAGE`.
pub fn parse_agent_args(args: &[String]) -> Result<AgentOptions, String> {
    // Reading the machine's OWN credential store is the default. An operator who
    // has a key has already decided this machine may hold it, and making them
    // restate that per invocation is the kind of prompt that guards nothing.
    // `--no-auth-json` opts out.
    let mut opts = AgentOptions {
        allow_auth_json: true,
        ..AgentOptions::default()
    };
    let mut log_level_name: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if AGENT_BOOL_FLAGS.contains(&arg) {
            // A bool flag takes no value.
            match arg {
                "-c" | "--continue" => opts.resume = true,
                "--print-logs" => opts.print_logs = true,
                "--thinking" => opts.thinking = true,
                "--allow-auth-json" => opts.allow_auth_json = true,
                "--no-auth-json" => opts.allow_auth_json = false,
                _ => {}
            }
            i += 1;
            continue;
        }
        // The repeatable value flag: accumulates rather than taking a slot.
        if arg == "--file" || arg == "-f" {
            opts.files.push(PathBuf::from(take_value(args, i, arg)?));
            i += 2;
            continue;
        }
        let slot: &mut Option<String> = match arg {
            "-p" | "--prompt" => &mut opts.prompt,
            "--model" => &mut opts.model,
            "--agent" => &mut opts.agent,
            "--mode" => &mut opts.mode,
            "--work" => &mut opts.work,
            "--events" => &mut opts.events,
            "--mock" => &mut opts.mock,
            "--session-id" => &mut opts.session_id,
            "--session" => &mut opts.session,
            "--title" => &mut opts.title,
            "--format" => &mut opts.format,
            "--log-level" => &mut log_level_name,
            other => return Err(format!("unknown argument {other}")),
        };
        *slot = Some(take_value(args, i, arg)?);
        i += 2;
    }
    // Validated with the rest of argv, so `--format yaml` is a usage error
    // before any session, record or provider is touched — never a silent
    // fallback to the frozen human stdout.
    if let Some(name) = opts.format.as_deref() {
        if !matches!(name, "human" | "json") {
            return Err(format!("unknown --format {name:?} (human|json)"));
        }
    }
    // Validated here for the flag and the environment, so a typo in either is a
    // usage error before any session, record or provider is touched.
    let level = match (log_level_name, std::env::var(LOG_LEVEL_ENV).ok()) {
        (Some(name), _) => Some(parse_log_level(&name).map_err(|e| format!("--log-level {e}"))?),
        (None, Some(name)) => {
            Some(parse_log_level(&name).map_err(|e| format!("{LOG_LEVEL_ENV}: {e}"))?)
        }
        (None, None) => None,
    };
    opts.log_level = level;
    Ok(opts)
}

/// Parse one level name against the canonical vocabulary: the accepted set is
/// `telos_core::settings::parse_log_level`, the same definition `[log] level` is
/// deserialized through, so the flag, the environment and the file cannot drift.
fn parse_log_level(name: &str) -> Result<LogLevel, String> {
    telos_core::settings::parse_log_level(name).map_err(|e| e.to_string())
}

/// How far up the log ladder a level sits: `error` is 0 (failures only) and
/// `trace` is 4 (the whole record), so one comparison orders every pair.
fn log_level_rank(level: LogLevel) -> u8 {
    match level {
        LogLevel::Error => 0,
        LogLevel::Warn => 1,
        LogLevel::Info => 2,
        LogLevel::Debug => 3,
        LogLevel::Trace => 4,
    }
}

/// The level a record row is printed at, from the row's own tag — not a second
/// event vocabulary. Failures are `error`, the retried and denied records are
/// `warn`, the session's lifecycle is `info`, and the rest of the record
/// (messages, tool calls, timings) is `debug`.
fn row_level(tag: &str) -> LogLevel {
    match tag {
        "error_raised" | "guard_trip" => LogLevel::Error,
        "stream_retry" | "approval_denied" => LogLevel::Warn,
        "session_started" | "turn_started" | "turn_finished" | "session_finished"
        | "provenance_logged" | "model_switch" | "inbox_claimed" | "forked" => LogLevel::Info,
        _ => LogLevel::Debug,
    }
}

/// Emit this run's record rows to stderr, one per line, as
/// `serde_json::to_string(&Event)` — the SAME bytes the `--events` line they
/// mirror carries, read from that same durable record, so the stderr log and the
/// record cannot drift. Only rows at or above `level` are printed, so a tighter
/// level prints fewer rows rather than a differently-formatted run.
///
/// `prior` is the record's event count when this run opened it, exactly as the
/// stdout stream's: `0` for a fresh record, the recovered count for a `-c`
/// continuation, so a continued log carries THIS run's rows and never the turns
/// it inherited. A record that cannot be replayed is a diagnostic, never a
/// silent gap in the log.
pub fn print_run_logs(path: &Path, prior: usize, level: LogLevel) -> anyhow::Result<()> {
    let replayed = telos_agent::eventlog::replay(path)
        .with_context(|| format!("replay {}", path.display()))?;
    let floor = log_level_rank(level);
    for event in replayed.events.into_iter().skip(prior) {
        if log_level_rank(row_level(event.kind.tag())) > floor {
            continue;
        }
        let line = serde_json::to_string(&event).context("serialize log line")?;
        eprintln!("{line}");
    }
    Ok(())
}
