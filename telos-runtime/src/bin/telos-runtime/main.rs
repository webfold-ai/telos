//! `telos-runtime` — the operator CLI.
//!
//! ```text
//!   telos-runtime agent -p "task" [--model provider/model] [--agent ROLE] [--mode sovereign|guarded|plan]
//!              [--work DIR] [--events FILE] [--mock FIXTURE] [--allow-auth-json]
//!              [--format human|json] [--log-level LEVEL] [--print-logs]
//!              [--file PATH]... [--thinking]
//!              [-c | --session ID]
//!   telos-runtime run --suite domains/tiny --out runs/tiny [--k 2]
//!   telos-runtime round --suite domains/tiny --out runs/round [--k 1] [--round 0]
//!               [--history FILE] [--drafts DIR] [--held-out IDS] [--config FILE]
//!   telos-runtime status --run runs/tiny
//!   telos-runtime check [--root DIR]
//!   telos-runtime fleet check --state <absolute/fleet.toml> [--json]
//! ```
//!
//! The console (`telos-runtime` with no command, `telos-runtime tui`), `telos-runtime ui`, `telos-runtime
//! harness` and `telos-runtime context` belong to intent-tui, intent-harness and
//! intent-context. Those were not moved to telos (see MIGRATION.md), so this
//! binary reports them as unavailable.
//!
//! `telos-runtime resume --authorize <claim-id> --author <who>` is the only action that
//! records an author for a claim a dead process left unacked
//! (`docs/reviews/opencode-lifecycle-postmortem.md` §3 rule 2). `telos-runtime resume
//! --last` and any `-c` / `--session` continuation REPORT a recorded author and
//! grant nothing: an authorization names one claim for the daemon drain.
//!
//! `telos-runtime agent` contract (frozen, W01 T5):
//! - exit 0: run completed; stdout is EXACTLY the final assistant message
//!   plus one trailing newline. Everything else goes to stderr.
//! - exit 1: the run failed (provider failure after retries, turn error/cap,
//!   log failure). Diagnostics on stderr, stdout empty.
//! - exit 2: usage error.
//!
//! `--format json` is the one mode that replaces that stdout: it carries the
//! record's own events, one JSON object per line in record order, and a run that
//! does not exit 0 ends with exactly one `error` row (see `drive.rs`). Usage
//! errors still write nothing to stdout.
//!
//! `-c` / `--session ID` is the continuation contract: the record at
//! `--events` is verified by the SAME fold/digest-chain check as
//! `telos-runtime resume --last`, then re-opened through the append seam
//! ([`telos_agent::SessionHost::reopen`]) and the new turn is driven onto it. A continued
//! run never truncates the record and never writes a second `session_started`,
//! so the prior turns and their digest chain stay intact.
//!
//! `--log-level` names the `[log] level` vocabulary (`error|warn|info|debug|
//! trace`), overridable by `INTENT_LOG_LEVEL` and then by `[log] level` in the
//! config; a name outside it is a usage error from any source, never a silent
//! default. It selects which record rows `--print-logs` writes to stderr.
//!
//! `--file PATH` (repeatable, `-f`) appends a file's path and UTF-8 body to the
//! prompt as the user part, and an unreadable attachment is a usage error (2)
//! before the work dir or record exists; `--thinking` appends the reasoning
//! directive. See [`drive::user_part_text`].
//!
//! `--agent ROLE` names one of the finite model roles of `[model.roles]`
//! ([`telos_core::settings::ROLE_NAMES`]) and runs on the `provider/model` the
//! merged config gives it — the registry `telos-runtime model switch` admits against, so
//! the invoked entry point selects a model the same finite way. A role outside
//! the registry is a usage error (2) naming the known roles, refused before the
//! record is opened and before any provider is dialed; it is never a fallback
//! model. `--model` names a `provider/model` directly and overrides the role.

use std::path::{Path, PathBuf};

mod agent_args;
mod agent_cmd;
mod config_cmd;
mod daemon_cmd;
mod drive;
mod evaluation;
mod fleet_cmd;
mod fork_cmd;
mod prompt_cmd;
mod resume_cmd;
mod round_cmd;
mod session_cmd;
mod stats_cmd;
mod suite_cmd;
mod tooling;
mod trace_cmd;

use anyhow::Context;
use telos_agent::types::exit;

// The one drive seam: `pub(crate) use drive::{drive_session, drive_session_titled,
// drive_turn, run_config}`. `suite_cmd` takes `drive_session` from it; `agent_cmd`
// takes `drive_session_titled`, `drive_turn` and `run_config`. `drive_session`
// delegates to `drive_session_titled` (`drive.rs:210`), so both surfaces converge.
pub(crate) use drive::{drive_session, drive_session_titled, drive_turn, run_config};

// The one fold/digest-chain verify, shared with `intent resume_cmd`.
pub(crate) use agent_cmd::verify_record;

fn main() {
    // The project's own environment, before ANY credential is resolved: an
    // operator keeps `DEEPSEEK_API_KEY` in `.env`, and a harness that cannot see
    // it makes them export it by hand, then read a refusal instead of an answer.
    load_dotenv();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    match cmd {
        // `telos-runtime` with no argument is the CONSOLE, not a request for usage text.
        // It opens the session in the present directory, starting one when the
        // directory has none. There is no "do you trust this directory" step:
        // the operator named the directory by running the command in it, which is
        // the whole authorization, and a prompt that guards nothing is theatre.
        // A bare `telos-runtime` prints the usage text. The console that used to open
        // here is intent-tui, which was not moved to telos (see MIGRATION.md).
        "" => {
            if let Err(e) = real_main() {
                eprintln!("telos-runtime: {e:#}");
                std::process::exit(1);
            }
        }
        "tui" => {
            eprintln!(
                "telos-runtime tui: the console is not in this binary; intent-tui was not moved to telos (see MIGRATION.md)"
            );
            std::process::exit(1);
        }
        // The usage text, and the only way to ask for it: a bare `telos-runtime` opens
        // the console instead.
        "--help" | "-h" | "help" => {
            if let Err(e) = real_main() {
                eprintln!("telos-runtime: {e:#}");
                std::process::exit(1);
            }
        }
        "agent" => std::process::exit(agent_cmd::run(&args[1..])),
        "resume" => std::process::exit(resume_cmd::run(&args[1..])),
        "fork" => std::process::exit(fork_cmd::run(&args[1..])),
"session" => std::process::exit(session_cmd::run(&args[1..])),
        "config" => std::process::exit(config_cmd::run(&args[1..])),
        "harness" | "context" | "ui" => {
            eprintln!(
                "telos-runtime {cmd}: not in this binary; intent-harness, intent-context and intent-tui were not moved to telos (see MIGRATION.md)"
            );
            std::process::exit(1);
        }
        "daemon" => std::process::exit(daemon_cmd::run(&args[1..])),
        "fleet" => std::process::exit(fleet_cmd::run(&args[1..])),
        "stats" => std::process::exit(stats_cmd::run(&args[1..])),
        "prompt" => std::process::exit(prompt_cmd::run(&args[1..])),
        "trace" => std::process::exit(trace_cmd::run(&args[1..])),
        "round" => std::process::exit(round_cmd::run(&args[1..])),
        "model" => std::process::exit(model_cmd(&args[1..])),
        "check" => std::process::exit(tooling::command::check_cmd(&args[1..])),
        "controls" => std::process::exit(tooling::command::controls_cmd(&args[1..])),
        "guard" => std::process::exit(tooling::command::guard_cmd(&args[1..])),
        "proof" => std::process::exit(tooling::command::proof_cmd(&args[1..])),
        "suite" => std::process::exit(tooling::command::suite_cmd(&args[1..])),
        "run" | "compare-suite" | "status" => {
            if let Err(e) = real_main() {
                eprintln!("telos-runtime: {e:#}");
                std::process::exit(1);
            }
        }
        // Any other first argument is a ONE-SHOT prompt: `telos-runtime summarise this
        // repo` is `telos-runtime agent -p "summarise this repo"`. A flag the console
        // does not know is still a usage error, never a run.
        other if !other.starts_with('-') => {
            std::process::exit(agent_cmd::run(&["-p".to_string(), args.join(" ")]));
        }
        other => {
            eprintln!("telos-runtime: unknown argument {other}");
            eprintln!("  `telos-runtime` opens the console here; `telos-runtime --help` lists the commands.");
            std::process::exit(exit::USAGE);
        }
    }
}

fn real_main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    match cmd {
        "run" => suite_cmd::run(&args[1..]),
        "compare-suite" => evaluation::archive_cmd::run(&args[1..]),
        "status" => status(&args[1..]),
        _ => {
            println!(
                "telos-runtime — Rust-native RRSI\n\n  telos-runtime \"a task\"                  one-shot: run a task, print the answer\n  telos-runtime --help                   this list\n\n  telos-runtime agent -p \"task\" [--model m] [--agent ROLE] [--mode sovereign|guarded|plan] \
                 [--work DIR] [--events FILE] [--mock FIXTURE] [--format human|json] \
                 [--log-level error|warn|info|debug|trace] [--print-logs] \
                 [--file PATH]... [--thinking] [-c | --session ID]\n  \
                 telos-runtime resume --last [--events FILE] [--work DIR]\n  \
                 telos-runtime resume --authorize <claim-id> --author <who> [--events FILE] [--work DIR]\n  \
                 telos-runtime fork --from N [--events FILE] [--out FILE] [--work DIR] [--session-id S]\n  \
                 telos-runtime session open [--title T] [--agent ROLE] [--mode sovereign|guarded|plan] [--work DIR] [--mock F]\n  \
                 telos-runtime session send ID \"text\" [--events FILE] [--mock F] [--until approval|settle] [--work DIR]\n  \
                 telos-runtime session events ID [--after N] [--follow] [--work DIR]\n  \
                 telos-runtime session answer ID --call CALL_ID (--allow [--window N] | --deny [REASON]) [--work DIR]\n  \
                 telos-runtime session status ID [--work DIR] [--json]\n  \
                 telos-runtime session close ID [--work DIR] [--json]\n  \
                 telos-runtime run --suite <dir> --out <dir> [--k N] [--model m] [--allow-auth-json]\n  \
                 telos-runtime round --suite <dir> --out <dir> [--k N] [--round N] [--history FILE] [--drafts DIR] [--held-out IDS] [--config FILE]\n  \
                 telos-runtime status --run <dir>\n  \
                 telos-runtime stats [rebuild|cost|cache|prompt|breaks] [--events FILE] [--json]\n  \
                 telos-runtime prompt inspect --events FILE [--work DIR] [--turn N | --all] [--check] [--json]\n  \
                 telos-runtime model list [--work DIR] [--json]\n  \
                 telos-runtime model switch <role> [--to provider/model] [--events FILE] [--reason R]\n  \
                 telos-runtime trace coverage|show|watch|export [--events FILE] [--json] [--format atif|atif-events] [--out FILE]\n  \
                 telos-runtime daemon run|status|jobs [--work DIR] [--events FILE] [--mock FIXTURE]\n  \
                 telos-runtime fleet check --state <absolute/fleet.toml> [--json]\n  \
                 telos-runtime check [--root DIR]\n  \
                 telos-runtime controls [--root DIR] [--control ID] [--group NAME|--all] [--budget-seconds N]\n  \
                 telos-runtime guard [--root DIR] [--control shuffle] [--requests N] [--tail N] [--print-threshold]\n  \
                 telos-runtime proof [--root DIR]\n  \
                 telos-runtime suite [--suite DIR] [--check|--write|--solvable]"
            );
            Ok(())
        }
    }
}

fn opt(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

/// Print a usage diagnostic and exit 2 (the frozen usage code).
pub(crate) fn fail_usage(message: &str) -> ! {
    eprintln!("telos-runtime: {message}");
    std::process::exit(exit::USAGE);
}

/// Validate a subcommand's argv against its known flags: an unrecognized flag,
/// an unexpected positional, or a value flag with no value is a usage error.
/// This runs BEFORE any side effect, so a typo like `--mdoe guarded` cannot
/// silently downgrade a run to Sovereign.
fn validate_flags(
    args: &[String],
    value_flags: &[&str],
    bool_flags: &[&str],
) -> Result<(), String> {
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if value_flags.contains(&arg) {
            match args.get(i + 1) {
                Some(v) if !value_flags.contains(&v.as_str()) => {
                    i += 2;
                    continue;
                }
                _ => return Err(format!("missing value for {arg}")),
            }
        }
        if bool_flags.contains(&arg) {
            i += 1;
            continue;
        }
        if arg.starts_with('-') {
            return Err(format!("unknown argument {arg}"));
        }
        return Err(format!("unexpected argument {arg}"));
    }
    Ok(())
}

fn status(args: &[String]) -> anyhow::Result<()> {
    if let Err(message) = validate_flags(args, &["--run"], &[]) {
        fail_usage(&message);
    }
    let run = PathBuf::from(opt(args, "--run").context("--run is required")?);
    let eval: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(run.join("eval.json"))?)?;
    println!(
        "S = {}  k = {}  missing = {}",
        eval["S"], eval["k"], eval["missing"]
    );
    if let Some(per) = eval["per_task"].as_object() {
        for (task, v) in per {
            println!("  {task:>24}  {}", v["mean"]);
        }
    }
    Ok(())
}

/// Load `<cwd>/.env` and `~/.intent/.env` into the process environment. A
/// variable ALREADY set wins, so an explicit `export` is never overridden by a
/// file. Names are set, never printed.
fn load_dotenv() {
    let _ = telos_core::dotenv::load_here();
}

/// The record a directory's console session lives in: `<work>/.intent/events.jsonl`.
/// ONE definition, so the console's own default, the one-shot path and `telos-runtime ui
/// shot` cannot drift. It sits under `.intent/` beside the project's config, so a
/// stray `events.jsonl` left in a repository root is never adopted as this
/// directory's session.
pub(crate) fn session_record(work: &Path) -> PathBuf {
    work.join(".intent/events.jsonl")
}

// ═══════════════════════════════════════════════
// W25 — `telos-runtime model list|switch`
// ═══════════════════════════════════════════════

/// Parsed `telos-runtime model …` options. Unknown flags are hard usage errors; a
/// value flag at the end of argv is a usage error, never a silent default.
#[derive(Default)]
struct ModelOptions {
    work: Option<String>,
    events: Option<String>,
    to: Option<String>,
    reason: Option<String>,
    /// W20 rate-table directory (`rates/<provider>/<model>.json`) that prices
    /// the break, as on `telos-runtime stats --rates`.
    rates: Option<String>,
    json: bool,
    sets: Vec<String>,
    positionals: Vec<String>,
}

fn parse_model_args(args: &[String]) -> Result<ModelOptions, String> {
    let mut opts = ModelOptions::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => opts.json = true,
            flag @ ("--work" | "--events" | "--to" | "--reason" | "--rates" | "--set") => {
                let Some(value) = args.get(i + 1) else {
                    return Err(format!("missing value for {flag}"));
                };
                if value.starts_with("--") {
                    return Err(format!("missing value for {flag}"));
                }
                match flag {
                    "--work" => opts.work = Some(value.clone()),
                    "--events" => opts.events = Some(value.clone()),
                    "--to" => opts.to = Some(value.clone()),
                    "--reason" => opts.reason = Some(value.clone()),
                    "--rates" => opts.rates = Some(value.clone()),
                    _ => opts.sets.push(value.clone()),
                }
                i += 2;
                continue;
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown argument {other}"));
            }
            other => opts.positionals.push(other.to_string()),
        }
        i += 1;
    }
    Ok(opts)
}

/// `telos-runtime model <list|switch>`. Returns the process exit code.
fn model_cmd(args: &[String]) -> i32 {
    let Some(sub) = args.first().map(String::as_str) else {
        eprintln!("telos-runtime model <list|switch>");
        return exit::USAGE;
    };
    let rest = &args[1..];
    match sub {
        "list" => model_list(rest),
        "switch" => model_switch(rest),
        "help" | "--help" | "-h" => {
            eprintln!(
                "telos-runtime model list [--work DIR] [--set k=v]… [--json]\n\
                 telos-runtime model switch <role> [--to provider/model] [--work DIR] \
                 [--events FILE] [--reason R] [--rates DIR] [--json]"
            );
            exit::OK
        }
        other => {
            eprintln!("telos-runtime: unknown model subcommand {other:?}");
            exit::USAGE
        }
    }
}

/// The `[log] level` layer stack every config-reading surface resolves through:
/// the work directory, `$HOME`, `--set` overrides, then the schema default.
pub(crate) fn load_effective(
    work: &Path,
    sets: &[String],
) -> Result<telos_core::settings::Effective, String> {
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
    telos_core::settings::load_layers(&telos_core::settings::LoadOptions {
        workdir: work.to_path_buf(),
        home,
        sets: sets.to_vec(),
    })
    .map_err(|e| e.to_string())
}

/// `telos-runtime model list` — every registry role and its configured `provider/model`.
fn model_list(args: &[String]) -> i32 {
    let opts = match parse_model_args(args) {
        Ok(o) => o,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            return exit::USAGE;
        }
    };
    let work = PathBuf::from(opts.work.clone().unwrap_or_else(|| ".".into()));
    let effective = match load_effective(&work, &opts.sets) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("telos-runtime: {e}");
            return exit::FAILURE;
        }
    };
    let mut rows = Vec::new();
    for role in telos_core::settings::ROLE_NAMES {
        match telos_core::settings::resolve_role(&effective, role) {
            Ok(model) => rows.push((role, model)),
            Err(e) => {
                eprintln!("telos-runtime: {e}");
                return exit::FAILURE;
            }
        }
    }
    if opts.json {
        let values: Vec<serde_json::Value> = rows
            .iter()
            .map(|(role, model)| serde_json::json!({"role": role, "model": model}))
            .collect();
        println!("{}", serde_json::json!({"roles": values}));
    } else {
        for (role, model) in &rows {
            println!("{role} = {model}");
        }
    }
    exit::OK
}

/// `telos-runtime model switch <role>` — resolve the role (or use `--to`), then admit
/// the switch through the one seam, appending one `model_switch` event to the
/// session log. The eval freeze lives in the seam; this surface cannot bypass it.
fn model_switch(args: &[String]) -> i32 {
    let opts = match parse_model_args(args) {
        Ok(o) => o,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            return exit::USAGE;
        }
    };
    let Some(role) = opts.positionals.first().cloned() else {
        eprintln!("telos-runtime model switch requires <role>");
        return exit::USAGE;
    };
    // T1/T3: validate the role against the finite registry BEFORE any other
    // work — including the `--to` path, which never resolves the role from
    // config. An unknown role is a typed usage error naming the known list and
    // MUST NOT append an event.
    if let Err(e) = telos_agent::model_switch::validate_role(&role) {
        eprintln!("telos-runtime: {e}");
        return exit::USAGE;
    }
    let work = PathBuf::from(opts.work.clone().unwrap_or_else(|| ".".into()));
    // The resolved effective config resolves the `--to`-less target and supplies
    // the base model for a non-policy role that has no switch of its own yet.
    let effective = match load_effective(&work, &opts.sets) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("telos-runtime: {e}");
            return exit::FAILURE;
        }
    };
    let target = match &opts.to {
        Some(model) => model.clone(),
        None => match telos_core::settings::resolve_role(&effective, &role) {
            Ok(model) => model,
            Err(e) => {
                eprintln!("telos-runtime: {e}");
                return exit::USAGE;
            }
        },
    };
    let events = opts
        .events
        .map(PathBuf::from)
        .unwrap_or_else(|| work.join("events.jsonl"));
    let mut host = match telos_agent::model_switch::EventHost::open(&events) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("telos-runtime: {e}");
            return exit::FAILURE;
        }
    };
    // Moderate 5: a real `session_started` is required. `current_model` also
    // folds a dangling `model_switch`, so a log carrying only a switch MUST be
    // refused, not switched from.
    if telos_agent::model_switch::session_start_model(host.events()).is_none() {
        eprintln!(
            "telos-runtime: {} has no session_started event to switch from",
            events.display()
        );
        return exit::USAGE;
    }
    // Major 2 / moderate 4: `old` is the current model **for this role**, read
    // from the record, never from the caller. A non-policy role with no switch
    // of its own falls back to its configured model; `session_started.model` is
    // the policy baseline, so a critic switch never moves the policy model.
    let current = match telos_agent::model_switch::current_model_for_role(host.events(), &role) {
        Some(model) => model,
        None => match telos_core::settings::resolve_role(&effective, &role) {
            Ok(model) => model,
            Err(e) => {
                eprintln!("telos-runtime: {e}");
                return exit::FAILURE;
            }
        },
    };
    let reason = opts.reason.clone().unwrap_or_else(|| "cli".into());
    let ctx = telos_agent::model_switch::SwitchCtx::new(&role, &reason);
    // W20 rate tables price the break and stamp the event's `rate_version`
    // (`--rates DIR`, else `INTENT_RATES_DIR`). A named directory that cannot be
    // read refuses; no directory at all means the registry is empty, so the
    // switch is admitted UNPRICED with the reason named below.
    let pricer = match telos_agent::model_switch::RegistryPricer::from_rates_dir(
        opts.rates.as_deref().map(std::path::Path::new),
    ) {
        Ok(pricer) => pricer,
        Err(e) => {
            eprintln!("telos-runtime: {e}");
            return exit::FAILURE;
        }
    };
    match telos_agent::seam::admit_model_switch(&mut host, &current, &target, &ctx, &pricer) {
        Ok(event) => {
            if opts.json {
                match serde_json::to_string(&event) {
                    Ok(json) => println!("{json}"),
                    Err(e) => {
                        eprintln!("telos-runtime: serialize switch: {e}");
                        return exit::FAILURE;
                    }
                }
            } else {
                // An unpriced switch names the model and the reason: an unknown
                // model is never shown as a zero-price break (unknown ≠ zero).
                let unpriced = match (
                    telos_agent::providers::ModelRef::parse(&event.old),
                    telos_agent::providers::ModelRef::parse(&event.new),
                ) {
                    (Ok(old), Ok(new)) => pricer.unpriced(&old, &new),
                    _ => None,
                };
                match &event.price {
                    Some(price) => println!(
                        "switch: {} {} -> {} price={} micro-USD (rate_version={})",
                        event.role,
                        event.old,
                        event.new,
                        price.micro_usd(),
                        price.rate_version
                    ),
                    None => match unpriced {
                        Some(reason) => println!(
                            "switch: {} {} -> {} price=unpriced ({reason})",
                            event.role, event.old, event.new
                        ),
                        None => println!(
                            "switch: {} {} -> {} price=none (no prefix change)",
                            event.role, event.old, event.new
                        ),
                    },
                }
            }
            exit::OK
        }
        Err(
            e @ (telos_agent::model_switch::SwitchError::InvalidModel(_)
            | telos_agent::model_switch::SwitchError::UnknownRole(_)),
        ) => {
            eprintln!("telos-runtime: {e}");
            exit::USAGE
        }
        Err(e) => {
            eprintln!("telos-runtime: {e}");
            exit::FAILURE
        }
    }
}
