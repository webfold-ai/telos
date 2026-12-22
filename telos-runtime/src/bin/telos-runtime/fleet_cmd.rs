//! `telos-runtime fleet check --state <absolute>` — `INTENT-SUP-W1-T3`
//! (`docs/SWARM.md` §8). The fold of one state file into a verdict.
//!
//! One read-only subcommand, `check`. It launches nothing, reserves nothing and
//! writes nothing: the state file (`telos-runtime::fleet`) is the input, the
//! exit status is the output. `telos-runtime check` is `tooling::command::check_cmd`
//! (`main.rs:92`), so the verdict lives under the new `fleet` subcommand and
//! never as a bare `check`.
//!
//! The second subcommand, `tick` (`INTENT-SUP-W2-T1`), reserves leases in the
//! state file and appends every decision it takes to the `--events` ledger
//! beside it. The third, `supervise` (`INTENT-SUP-W2-T5`), is the recurring
//! form of the same tick: it holds workers active without a lead turn by
//! re-reading the state, noticing a completed lease on the next tick and
//! refilling the freed capacity from the eligible set
//! (`telos_runtime::fleet::supervise`). It re-derives nothing — every iteration
//! is one `tick_with_ledger`. What follows describes `check`.
//!
//! The verdict answers one question — *may the tick launch, and if not, which
//! named cause forbids it* — from the durable record alone:
//!
//! | figure | source |
//! |---|---|
//! | `active` | tasks in `leased` or `running` ([`FleetState::active`]) |
//! | `capacity` | `target_active − active`, saturating |
//! | `eligible` | approved ∧ `pending` ∧ every dependency verified ∧ no owned path held by another live lease |
//! | refusals | `lease_conflict`, `accepted_without_receipt`, `state_invalid` |
//! | blockers | `dispatch_disabled` |
//! | per-task causes | `not_approved`, `in_flight`, `dependency_unverified`, `path_leased` |
//!
//! **The fold moved down.** [`fold`], [`Cause`], [`Finding`], [`LeaseHold`],
//! [`Verdict`] and [`check`] are `telos_runtime::fleet`'s
//! (`telos-runtime/src/fleet/fold.rs`), because an inbound reader in that
//! crate has to answer the same eligibility question and the dependency
//! direction is strictly downward (`docs/ARCHITECTURE.md:46`). This module
//! names [`check`] and [`Verdict`] and nothing else of it; the CLI's exit
//! status and its printed lines are unchanged.
//!
//! Three properties the fold encodes rather than assumes.
//!
//! - **Expiry is never recovery.** [`Verdict::recovery_permitted`] is
//!   unconditionally `false`: recovery needs the previous writer *observed
//!   stopped* (`/proc` liveness and no process naming its paths,
//!   `docs/SWARM.md` §8 Open), and a state file carries no observation.
//!   `stale_after_secs` is a quarantine threshold, so an old lease is reported
//!   as held and is never a recovery candidate.
//! - **A receipt is not acceptance.** A `receipt` is a completion artifact; the
//!   state is what records acceptance. A dependent unlocks on `integrated`
//!   *with* a named receipt, and `integrated` without one is the refusal
//!   `accepted_without_receipt` — the file may not claim acceptance it cannot
//!   point at.
//! - **Every refusal is a `Result`.** [`check`] returns
//!   `Result<Verdict, StateError>`; [`run`] maps the typed error to an exit
//!   code and prints the diagnostic. A relative `--state` is the daemon's usage
//!   error (`daemon_cmd.rs:19`) and exits 2; an unreadable or off-schema file
//!   exits 1. Nothing panics, and no refusal is silent.
//!
//! Cost of [`fold`]: one pass over `tasks` building the id index and the
//! path→holders map, then one pass testing every task's dependencies and
//! owned paths against those two maps. O(tasks · (depends_on + owned_paths))
//! comparisons and O(lease-holding owned_paths) records — for the 150-task
//! acceptance population, a few thousand map/btree lookups per tick. The
//! duplicate-id scan inside [`FleetState::validate`] is O(tasks²) and is the
//! larger term; it is the committed state module's, not this fold's.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use telos_agent::eventlog::EventLog;
use telos_agent::types::exit;
use telos_runtime::fleet::{Control, FleetState, LaunchRequest, StateError};
use telos_runtime::opencode::LaunchRoute;

/// Value-taking flags; a missing value is a usage error, never a default.
const VALUE_FLAGS: &[&str] = &["--state", "--events", "--wait-ms"];
/// `check` defines no other value flag, so one it does not define is a usage
/// error rather than a silently ignored one.
const CHECK_VALUE_FLAGS: &[&str] = &["--state"];
/// `tick` adds `--ticks` and `--events`.
const TICK_VALUE_FLAGS: &[&str] = &["--state", "--ticks", "--events"];
/// `supervise` takes the same flags as `tick`; `--ticks` is optional and, when
/// absent, the run is the recurring supervisor. `--wait-ms` is the bound on the
/// per-launch completion observation and is `supervise`'s own.
const SUPERVISE_VALUE_FLAGS: &[&str] = &["--state", "--ticks", "--events", "--wait-ms"];

/// `supervise`'s default completion wait: the bound on
/// [`telos_runtime::opencode::OpenCodeRoute::launch_observed`]'s wait, so a
/// supervisor launch is an observed deployment rather than a dispatch whose run
/// nobody watched. The bound is on the observation, not on the launch: a run
/// still going when it expires is reported `observed=false` with the cause, and
/// the lease is not released — the dispatch happened and is durable.
const DEFAULT_WAIT_MS: u64 = 540_000;

/// `--wait-ms 0` is refused rather than read as "do not observe": turning the
/// observation off silently is the fire-and-forget path this bound replaced, so
/// it is a value the caller must state and is not a default. The ceiling is the
/// same one `intent_launch` uses, so both surfaces share one bound.
const MAX_WAIT_MS: u64 = 570_000;
/// Boolean flags.
const BOOL_FLAGS: &[&str] = &["--json"];

const USAGE: &str = "telos-runtime fleet check --state <absolute/fleet.toml> [--json]\n\
                     telos-runtime fleet tick --state <absolute/fleet.toml> \
                     [--events <absolute/events.jsonl>] [--ticks N] [--json]\n\
                     telos-runtime fleet supervise --state <absolute/fleet.toml> \
                     [--events <absolute/events.jsonl>] [--ticks N] [--wait-ms N] \
                     (recurring when `--ticks` is absent; each launch is observed to completion \
                     within `--wait-ms`)\n\
                     telos-runtime fleet --state <absolute/fleet.toml> is not a subcommand: \
                     `check` is required";

/// The ledger `fleet tick` appends to when `--events` is absent: `events.jsonl`
/// beside the state file, which is the fleet's work directory. This is the same
/// `work_dir.join("events.jsonl")` default `telos-runtime stats` and `telos-runtime fork` use
/// (`crates/intent-cli/src/fork_cmd.rs:64`), so one work directory holds one
/// record.
const DEFAULT_EVENTS: &str = "events.jsonl";

use telos_runtime::fleet::{check, Vents, Verdict};

#[derive(Default)]
struct Options {
    state: Option<String>,
    json: bool,
    ticks: Option<u64>,
    /// `--events`: the durable ledger the tick appends its decisions to. `None`
    /// only for `check`, which writes nothing; `tick` resolves the default
    /// beside the state file.
    events: Option<String>,
    /// `--wait-ms`: `supervise`'s bound on the per-launch completion
    /// observation. `None` resolves [`DEFAULT_WAIT_MS`]; never zero.
    wait_ms: Option<u64>,
}

fn parse(args: &[String], value_flags: &[&str]) -> Result<Options, String> {
    let mut opts = Options::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if BOOL_FLAGS.contains(&arg) {
            opts.json = true;
            i += 1;
            continue;
        }
        if !value_flags.contains(&arg) {
            return Err(format!("unknown argument {arg}"));
        }
        match args.get(i + 1) {
            // A following known flag means THIS flag had no value; a repeated
            // flag is refused rather than silently shadowing the first value.
            Some(value)
                if !BOOL_FLAGS.contains(&value.as_str())
                    && !VALUE_FLAGS.contains(&value.as_str()) =>
            {
                if arg == "--state" {
                    if opts.state.is_some() {
                        return Err(format!("repeated {arg}"));
                    }
                    opts.state = Some(value.clone());
                } else if arg == "--events" {
                    if opts.events.is_some() {
                        return Err(format!("repeated {arg}"));
                    }
                    opts.events = Some(value.clone());
                } else if arg == "--wait-ms" {
                    if opts.wait_ms.is_some() {
                        return Err(format!("repeated {arg}"));
                    }
                    let millis: u64 = value
                        .parse()
                        .map_err(|_| format!("{arg} wants milliseconds, found `{value}`"))?;
                    if millis == 0 || millis > MAX_WAIT_MS {
                        return Err(format!(
                            "{arg} {millis} is outside (0, {MAX_WAIT_MS}]: a completion wait with \
                             no bound is an observation this supervisor does not make"
                        ));
                    }
                    opts.wait_ms = Some(millis);
                } else {
                    if opts.ticks.is_some() {
                        return Err(format!("repeated {arg}"));
                    }
                    opts.ticks = Some(
                        value
                            .parse()
                            .map_err(|_| format!("{arg} wants a count, found `{value}`"))?,
                    );
                }
                i += 2;
            }
            _ => return Err(format!("missing value for {arg}")),
        }
    }
    Ok(opts)
}

/// `telos-runtime fleet <sub> …`. Returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    let Some(sub) = args.first().map(String::as_str) else {
        eprintln!("{USAGE}");
        return exit::USAGE;
    };
    match sub {
        "check" => check_cmd(&args[1..]),
        "tick" => tick_cmd(&args[1..]),
        "supervise" => supervise_cmd(&args[1..]),
        "help" | "--help" | "-h" => {
            eprintln!("{USAGE}");
            exit::OK
        }
        other => {
            eprintln!(
                "telos-runtime: unknown fleet subcommand {other:?}; `check`, `tick` and `supervise` are \
                 the three"
            );
            exit::USAGE
        }
    }
}

fn check_cmd(args: &[String]) -> i32 {
    let opts = match parse(args, CHECK_VALUE_FLAGS) {
        Ok(opts) => opts,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            eprintln!("{USAGE}");
            return exit::USAGE;
        }
    };
    let Some(state) = opts.state else {
        eprintln!("telos-runtime: fleet check requires --state <absolute path>");
        eprintln!("{USAGE}");
        return exit::USAGE;
    };
    let verdict = match check(Path::new(&state)) {
        Ok(verdict) => verdict,
        Err(error) => {
            // A relative `--state` is a usage error (the state module owns that
            // rule, `daemon_cmd.rs:19`); an unreadable or off-schema file is a
            // failure of the world, not of the syntax.
            eprintln!("telos-runtime: fleet check: {error}");
            return match error {
                StateError::NotAbsolute { .. } => exit::USAGE,
                _ => exit::FAILURE,
            };
        }
    };
    // The advisory vent read: each lane's vents, printed AFTER the verdict.
    // It is not a Finding and it never reaches the exit status below.
    let vents = read_vents(&verdict);
    if opts.json {
        let mut value = verdict.to_json();
        value["vents"] = vents.to_json();
        println!(
            "{}",
            serde_json::to_string(&value)
                .unwrap_or_else(|error| format!("{{\"error\":\"{error}\"}}"))
        );
    } else {
        report(&verdict);
        for line in vents.lines() {
            println!("{line}");
        }
    }
    if verdict.ok() {
        exit::OK
    } else {
        exit::FAILURE
    }
}

/// Read the vents for every lane the verdict names, from the keyed harness
/// store. A read failure is advisory: it prints a warning and changes no
/// verdict, because a vent must never be able to turn a green fleet red (or a
/// red one green).
fn read_vents(verdict: &Verdict) -> Vents {
    let store = telos_harness::KeyedLogStore::default_store();
    let mut vents = Vents::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut add = |task: &str| {
        if !seen.insert(task.to_string()) {
            return;
        }
        match store.vents_for_task(task) {
            Ok(found) => vents.attach(task, found),
            Err(error) => eprintln!("fleet: vents for task `{task}` unreadable: {error}"),
        }
    };
    for lease in &verdict.leases {
        add(&lease.task);
    }
    for task in &verdict.eligible {
        add(task);
    }
    for finding in verdict
        .not_launchable
        .iter()
        .chain(&verdict.refusals)
        .chain(&verdict.blockers)
    {
        if let Some(task) = &finding.task {
            add(task);
        }
    }
    vents
}

/// Open the fleet's ledger at `path` for appending. An existing record is
/// [`EventLog::open`], which re-verifies the digest chain and refuses a lost or
/// diverged tail rather than appending onto a broken record; an absent one is
/// [`EventLog::create`].
///
/// Never truncates a record that already exists. `EventLog::create` writes an
/// empty file and resets the chain head, so a second tick that used it would
/// erase the first tick's decisions — the ledger's whole property is that a
/// refusal survives a crash, and a truncation does not survive anything. The
/// record's absence is the only case that creates; its presence is the only case
/// that appends.
fn open_ledger(path: &Path) -> Result<EventLog, String> {
    if path.exists() {
        EventLog::open(path)
    } else {
        EventLog::create(path)
    }
    .map_err(|error| format!("the ledger {}: {error}", path.display()))
}

/// `telos-runtime fleet tick --state <absolute> [--events <absolute>] [--ticks N]` —
/// one or more reconcile ticks (`INTENT-SUP-W2-T1`).
///
/// **Host capacity is consulted before the first reservation.** Each tick runs
/// [`telos_runtime::fleet::tick_with_ledger`] over [`LaunchGate`], which samples
/// this machine once and admits it under
/// [`telos_runtime::fleet::launch_policy`]:
/// memory, CPU and pressure at `host::admit`'s defaults, the sampled filesystem
/// at 64 GiB free and 100_000 free inodes. A refused tick launches nothing,
/// reserves nothing and reports `host_refused: <reason>` against every eligible
/// task — `bytes_below_floor` and `inodes_below_floor` among them
/// (`docs/DIAGNOSTICS.md` §7.5, `docs/reviews/opencode-storage-postmortem.md`
/// §2). Nothing is purged to make room.
///
/// **The same call carries the ledger.** One [`tick_with_ledger`] call with
/// `Some(&gate)` *and* `Some(&mut ledger)` — not two calls, and not a gate-only
/// tick plus a separate write — so the row and the decision it records are
/// produced by the same decision core, in that order. Every decision the tick
/// takes is appended to `--events` (default `events.jsonl` beside `--state`):
/// the launch request after its reservation is durable and before the launch
/// runs, the outcome (`taken`, or `refused` with the closed-set cause), one
/// blocker row per recorded blocker, and the receipt of every task already
/// `integrated` with a named receipt. A gated refusal is therefore a durable
/// `host_refused: <reason_name>` row, and
/// [`fold_ledger`](telos_runtime::fleet_ledger::fold_ledger) reads it back as
/// that cause rather than `malformed` — the closed set is enforced on the read
/// as well as the write.
///
/// **The record is opened for append, never truncated.** An existing
/// `events.jsonl` is [`EventLog::open`], which re-verifies the digest chain and
/// refuses a lost or diverged tail instead of appending onto a broken record; an
/// absent one is [`EventLog::create`]. A tick that cannot open or append to its
/// ledger is a refused tick — exit 1 and a typed diagnostic — never a tick that
/// proceeds without the record (`StateError::Ledger`).
///
/// **No launch route is wired.** `docs/FLEET-SUPERVISOR.md` records the
/// OpenCode schema read as a 401 behind authentication, so this subcommand
/// injects a route that refuses, and every refusal *of the route itself* it
/// records is `opencode_unavailable`. That is the honest current state of the
/// transport, not a stubbed success: the gate, the tick, the reserve and the
/// release under test are the shipped ones, and the missing piece is named in
/// the output.
///
/// Every tick is a `Result`; a refused tick is a typed diagnostic and exit 1,
/// never a panic and never a silent pass. Exit 0 requires that the last tick
/// launched nothing only because it had nothing to launch.
fn tick_cmd(args: &[String]) -> i32 {
    let opts = match parse(args, TICK_VALUE_FLAGS) {
        Ok(opts) => opts,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            eprintln!("{USAGE}");
            return exit::USAGE;
        }
    };
    let Some(state) = opts.state else {
        eprintln!("telos-runtime: fleet tick requires --state <absolute path>");
        eprintln!("{USAGE}");
        return exit::USAGE;
    };
    let ticks = opts.ticks.unwrap_or(1);
    let path = PathBuf::from(&state);
    let mut fleet = match FleetState::load(&path) {
        Ok(fleet) => fleet,
        Err(error) => {
            eprintln!("telos-runtime: fleet tick: {error}");
            return match error {
                StateError::NotAbsolute { .. } => exit::USAGE,
                _ => exit::FAILURE,
            };
        }
    };
    // The ledger, before any tick: the record a refusal must survive a crash
    // into. A relative path is the same usage error a relative `--state` is, so
    // the tick never writes a record into whatever directory it was run from.
    let log_path = match opts.events {
        Some(events) => PathBuf::from(events),
        None => path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(DEFAULT_EVENTS),
    };
    if !log_path.is_absolute() {
        eprintln!(
            "telos-runtime: fleet tick: --events {} is not an absolute path",
            log_path.display()
        );
        eprintln!("{USAGE}");
        return exit::USAGE;
    }
    let mut log = match open_ledger(&log_path) {
        Ok(log) => log,
        Err(message) => {
            eprintln!("telos-runtime: fleet tick: {message}");
            return exit::FAILURE;
        }
    };
    println!("fleet: ledger: {}", log_path.display());
    let mut ledger = telos_runtime::fleet_ledger::Ledger::new(&mut log);
    // The host reading is taken once, here, and every tick below is admitted
    // under it: one machine, one admission policy, one place the floors live.
    let gate = telos_runtime::fleet::LaunchGate::host("/");
    let mut launch = |request: &telos_runtime::fleet::LaunchRequest| {
        Err(telos_runtime::fleet::LaunchError::Unavailable(format!(
            "no launch route is wired for `{}`: the OpenCode schema read is 401 \
             (docs/FLEET-SUPERVISOR.md)",
            request.task
        )))
    };
    let mut last = None;
    for index in 0..ticks.max(1) {
        match telos_runtime::fleet::tick_with_ledger(
            &mut fleet,
            &mut launch,
            Some(&gate),
            Some(&mut ledger),
        ) {
            Ok(outcome) => {
                println!(
                    "fleet: tick {index}: active={} capacity={} urgent={} next_tick_ms={} \
                     launched={} blocker(s)={}",
                    outcome.active,
                    outcome.capacity,
                    outcome.urgent,
                    outcome.next_tick_ms,
                    outcome.launched.len(),
                    outcome.blockers.len()
                );
                for blocker in &outcome.blockers {
                    println!("fleet: {}", blocker.line());
                }
                last = Some(outcome);
            }
            Err(error) => {
                eprintln!("telos-runtime: fleet tick {index}: {error}");
                return match error {
                    StateError::NotAbsolute { .. } => exit::USAGE,
                    _ => exit::FAILURE,
                };
            }
        }
    }
    match last {
        Some(outcome) if !outcome.blockers.is_empty() => exit::FAILURE,
        Some(_) => exit::OK,
        None => exit::FAILURE,
    }
}
/// The text surface: the figures, then every lease, then every per-task cause,
/// then every refusal and blocker, then the verdict. Cause codes are printed
/// verbatim so a reader greps the same string `--json` carries.
fn report(verdict: &Verdict) {
    println!(
        "fleet: state={} active={} target_active={} capacity={} eligible={} leases={}",
        verdict.state.display(),
        verdict.active,
        verdict.target_active,
        verdict.capacity,
        verdict.eligible.len(),
        verdict.leases.len()
    );
    for id in &verdict.eligible {
        println!("fleet: eligible: {id}");
    }
    for finding in &verdict.not_launchable {
        println!("fleet: not launchable: {}", finding.line());
    }
    for lease in &verdict.leases {
        let paths: Vec<String> = lease
            .paths
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        println!(
            "fleet: lease: task `{}` generation {} on {}",
            lease.task,
            lease.generation,
            paths.join(", ")
        );
    }
    println!(
        "fleet: recovery: {} (expiry is not recovery; the previous writer must be observed stopped)",
        if verdict.recovery_permitted() {
            "permitted"
        } else {
            "not permitted from this record"
        }
    );
    for finding in &verdict.refusals {
        println!("fleet: refusal: {}", finding.line());
    }
    for finding in &verdict.blockers {
        println!("fleet: blocker: {}", finding.line());
    }
    if verdict.ok() {
        println!("fleet: ok");
    } else {
        println!(
            "fleet: refused ({} refusal(s), {} blocker(s))",
            verdict.refusals.len(),
            verdict.blockers.len()
        );
    }
}

/// `telos-runtime fleet supervise --state <absolute> [--events <absolute>] [--ticks N]`
/// the recurring reconcile tick (`INTENT-SUP-W2-T5`, `docs/SWARM.md` §8).
///
/// The supervisor holds workers active without a lead turn. It is the committed
/// [`telos_runtime::fleet::tick_with_ledger`] repeated on the `[fleet] tick_ms`
/// period: each iteration re-reads the state, so a worker that returned is seen
/// on the next read — its integrator has written `integrated` with a receipt —
/// and the freed slot is refilled from the eligible set. Nothing is re-derived:
/// `capacity`, the eligible set, the reserve-before-launch ordering and the
/// closed-set blockers are the tick's.
///
/// **Durable decisions.** Every iteration appends its rows to `--events`
/// (default `events.jsonl` beside `--state`) through the same `Ledger` the
/// `tick` subcommand uses, so a supervisor that dies mid-run leaves a record a
/// later [`telos_runtime::fleet_ledger::fold_ledger`] reads back. Nothing
/// durable lives in this loop's memory.
///
/// **Dispatch.** The launch route is the §8 OpenCode dispatch: `session.list`
/// resolves the worker session, `session.prompt` dispatches, and a task with no
/// session titled by its id is deployed with `session.create`
/// (`POST /api/session`, read authenticated in `docs/SWARM.md` §8). The returned
/// session id is written to the durable ledger as the task↔session correlation.
/// A create the server refuses, or a route that cannot be reached, is a named
/// refusal — never a fabricated session. The route is built once, before the
/// first tick, so a credential failure is a start-up line rather than one
/// refused launch per task.
///
/// **Stop.** `--ticks N` bounds the run for a script or a test; without it the
/// supervisor runs until `SIGINT`/`SIGTERM`. `next_tick_ms == 0` (below
/// `[fleet] floor_active`) re-ticks at once, so an under-floor fleet is not
/// left waiting a full period.
///
/// Exit 0 requires that the run launched nothing only because it had nothing to
/// launch; any recorded blocker is exit 1, exactly as `tick`.
fn supervise_cmd(args: &[String]) -> i32 {
    let opts = match parse(args, SUPERVISE_VALUE_FLAGS) {
        Ok(opts) => opts,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            eprintln!("{USAGE}");
            return exit::USAGE;
        }
    };
    let Some(state) = opts.state else {
        eprintln!("telos-runtime: fleet supervise requires --state <absolute path>");
        eprintln!("{USAGE}");
        return exit::USAGE;
    };
    let path = PathBuf::from(&state);
    let mut fleet = match FleetState::load(&path) {
        Ok(fleet) => fleet,
        Err(error) => {
            eprintln!("telos-runtime: fleet supervise: {error}");
            return match error {
                StateError::NotAbsolute { .. } => exit::USAGE,
                _ => exit::FAILURE,
            };
        }
    };
    let log_path = match opts.events {
        Some(events) => PathBuf::from(events),
        None => path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(DEFAULT_EVENTS),
    };
    if !log_path.is_absolute() {
        eprintln!(
            "telos-runtime: fleet supervise: --events {} is not an absolute path",
            log_path.display()
        );
        eprintln!("{USAGE}");
        return exit::USAGE;
    }
    let mut log = match open_ledger(&log_path) {
        Ok(log) => log,
        Err(message) => {
            eprintln!("telos-runtime: fleet supervise: {message}");
            return exit::FAILURE;
        }
    };
    println!("fleet: ledger: {}", log_path.display());
    let mut ledger = telos_runtime::fleet_ledger::Ledger::new(&mut log);
    let gate = telos_runtime::fleet::LaunchGate::host("/");
    let mut route = LaunchRoute::from_env();
    if let LaunchRoute::OpenCode(client) = &route {
        println!("fleet: opencode: {}", client.describe());
        println!(
            "fleet: opencode: each launch observed to completion within wait_ms={}",
            opts.wait_ms.unwrap_or(DEFAULT_WAIT_MS)
        );
        match client.active() {
            Ok(active) => println!("fleet: opencode: {} running session(s)", active.len()),
            Err(why) => println!("fleet: opencode: status unavailable: {why}"),
        }
    } else if let LaunchRoute::Orca(client) = &route {
        println!("fleet: orca: {}", client.describe());
    } else if let LaunchRoute::Refused(why) = &route {
        println!("fleet: route refused: {why}");
    }
    let stop = Arc::new(AtomicBool::new(false));
    let _sigint = signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&stop));
    let _sigterm = signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&stop));
    // The §8 event stream is the `Wake` source; wiring it is a follow-up wave,
    // so the shipped supervisor wakes on its bounded period only and never spins.
    let mut control = {
        let stop = Arc::clone(&stop);
        move || {
            if stop.load(Ordering::Relaxed) {
                Control::Stop
            } else {
                Control::Continue
            }
        }
    };
    let mut sleeper = telos_runtime::wake::RealSleeper;
    // **The launch observes its run.** `launch_observed` is the §8 dispatch
    // order unchanged — resolve the session titled with the task, create one
    // when none is titled, prompt with `dispatch_text` — and then blocks on
    // `POST /api/experimental/session/{id}/wait` until the agent loop is idle
    // and reads `Session.Info.outcome` once. The closure's signature is the
    // tick's own (`Result<Option<String>, LaunchError>`), so nothing about the
    // reserve-before-launch order moves and
    // `tests/fleet/supervisor_supervise.rs` still substitutes its launch fn.
    //
    // The observation is reported here, per launch, because the tick records
    // only the session id in `Launched` and a `fleet_lease` row names no
    // outcome: without this line a supervisor's ledger row claims a run nobody
    // watched.
    let wait_timeout = std::time::Duration::from_millis(opts.wait_ms.unwrap_or(DEFAULT_WAIT_MS));
    let directory = path
        .parent()
        .unwrap_or_else(|| Path::new("/"))
        .display()
        .to_string();
    let mut launch = |request: &LaunchRequest| match &mut route {
        LaunchRoute::OpenCode(client) => client
            .launch_observed(request, &directory, wait_timeout)
            .map(|observed| {
                println!("{}", observed.line(&request.task));
                Some(observed.session)
            }),
        // Supervised Orca workers: the route dispatches through `orca` and names the worker it started.
        // `INTENT_FLEET_ROUTE=orca` selects it, and this arm was missing, so the `telos-runtime` binary did not
        // compile.
        LaunchRoute::Orca(orca) => orca.launch(request),
        LaunchRoute::Refused(why) => {
            Err(telos_runtime::fleet::LaunchError::Unavailable(why.clone()))
        }
    };
    let supervision = match telos_runtime::fleet::supervise(
        &mut fleet,
        &mut launch,
        Some(&gate),
        Some(&mut ledger),
        &mut sleeper,
        &mut control,
        opts.ticks,
    ) {
        Ok(supervision) => supervision,
        Err(error) => {
            eprintln!("telos-runtime: fleet supervise: {error}");
            return match error {
                StateError::NotAbsolute { .. } => exit::USAGE,
                _ => exit::FAILURE,
            };
        }
    };
    let mut any_blockers = false;
    for (index, outcome) in supervision.ticks.iter().enumerate() {
        println!(
            "fleet: supervise tick {index}: active={} capacity={} urgent={} next_tick_ms={} \
             launched={} blocker(s)={}",
            outcome.active,
            outcome.capacity,
            outcome.urgent,
            outcome.next_tick_ms,
            outcome.launched.len(),
            outcome.blockers.len()
        );
        for blocker in &outcome.blockers {
            println!("fleet: {}", blocker.line());
        }
        any_blockers |= !outcome.blockers.is_empty();
    }
    println!(
        "fleet: supervise ended={} ticks={}",
        supervision.ended.as_str(),
        supervision.ticks.len()
    );
    if any_blockers {
        exit::FAILURE
    } else {
        exit::OK
    }
}
