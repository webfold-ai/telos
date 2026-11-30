use std::path::{Path, PathBuf};

use telos_runtime::budget::MicroUsd;

use crate::decide;

/// `--events` default beside `--state`, matching `telos-runtime fleet tick`
/// (`fleet_cmd.rs:94`).
const DEFAULT_EVENTS: &str = "events.jsonl";

pub(crate) const USAGE: &str = "usage: telos-runtime-mcp --state <absolute> [--events <absolute>] \
                      [--account <absolute>] [--allowance-usd <n>] \
                      [--launch-root <absolute>] \
                      [--decide-server <host:port>] [--no-sessions]";

/// `--allowance-usd` default: one US dollar reserved per launch.
const DEFAULT_ALLOWANCE_USD: f64 = 1.00;

/// The bound `intent_launch` refuses above, on `--allowance-usd`. A launch that
/// reserves an unbounded envelope is not a launch this surface authorises.
const MAX_ALLOWANCE_USD: f64 = 1_000.0;

/// What the process answers with, resolved once from the flags.
pub(crate) struct Options {
    /// The fleet state file. Absolute by construction.
    pub(crate) state: PathBuf,
    /// The ledger. Read-only: opened for append-never, created never.
    pub(crate) events: PathBuf,
    /// Whether to ask OpenCode for `session.active`.
    pub(crate) sessions: bool,
    /// The decision service `intent_decide` dials, as `host:port`. Resolved once
    /// here so every call in the process dials the same address and the answer
    /// can report which one it reached.
    pub(crate) decide_server: String,
    /// The monthly budget `intent_launch` reserves against. Absent means the
    /// launch tool refuses every launch by name; the flag is required for
    /// deploying, not for reading.
    pub(crate) account: Option<PathBuf>,
    /// The per-launch reservation, in US dollars, converted once to micro-USD.
    pub(crate) allowance: MicroUsd,
    /// The root the launch's host-capacity admission samples. `/` in
    /// production; a fixture root only where a test must drive the gate's
    /// decision without this machine's real `/proc` reading.
    pub(crate) launch_root: PathBuf,
}

/// Parse the flags. Every refusal is a usage error with the sentence that names
/// it — the daemon's flag discipline (`daemon_cmd.rs:19`), not a default path.
pub(crate) fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut state: Option<PathBuf> = None;
    let mut events: Option<PathBuf> = None;
    let mut account: Option<PathBuf> = None;
    let mut allowance_usd: Option<f64> = None;
    let mut launch_root: Option<PathBuf> = None;
    let mut server: Option<String> = None;
    let mut sessions = true;
    let mut index = 0usize;
    while index < args.len() {
        let arg = args[index].as_str();
        let value = |index: &mut usize| -> Result<String, String> {
            *index += 1;
            args.get(*index)
                .cloned()
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg {
            "--state" => state = Some(PathBuf::from(value(&mut index)?)),
            "--events" => events = Some(PathBuf::from(value(&mut index)?)),
            "--decide-server" => server = Some(value(&mut index)?),
            "--account" => account = Some(PathBuf::from(value(&mut index)?)),
            "--allowance-usd" => {
                let raw = value(&mut index)?;
                let parsed: f64 = raw
                    .parse()
                    .map_err(|_| format!("--allowance-usd `{raw}` is not a number"))?;
                if !parsed.is_finite() || !(0.0..=MAX_ALLOWANCE_USD).contains(&parsed) {
                    return Err(format!(
                        "--allowance-usd `{raw}` is outside [0, {MAX_ALLOWANCE_USD}]"
                    ));
                }
                allowance_usd = Some(parsed);
            }
            "--no-sessions" => sessions = false,
            // The host-capacity admission's sample root. `LaunchGate::host(root)`
            // joins every `/proc` and cgroup path onto it, so this is the
            // injection point `LaunchGate::new(sampler, policy)` already exists
            // for; the default is `/` and no other value changes production
            // behaviour. It exists because the gate is a real refusal — measured
            // on this host at `pressure.cpu some.avg10 = 3056/100% > 2000/100%` —
            // and a test that could not substitute a fixture would have no
            // positive for the deploy at all on a busy box.
            "--launch-root" => {
                let root = PathBuf::from(value(&mut index)?);
                if !root.is_absolute() {
                    return Err(format!(
                        "--launch-root `{}` is not an absolute path",
                        root.display()
                    ));
                }
                launch_root = Some(root);
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
        index += 1;
    }
    let Some(state) = state else {
        return Err("telos-runtime-mcp requires --state <absolute path>".to_string());
    };
    if !state.is_absolute() {
        return Err(format!(
            "--state `{}` is not an absolute path",
            state.display()
        ));
    }
    let events = match events {
        Some(events) => events,
        None => state
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(DEFAULT_EVENTS),
    };
    if !events.is_absolute() {
        return Err(format!(
            "--events `{}` is not an absolute path",
            events.display()
        ));
    }
    // The same absolute rule as `--state` and `--events`: a budget account
    // resolved against a working directory is a different envelope per
    // directory, and two envelopes reserve against the same monthly limit.
    if let Some(account) = &account {
        if !account.is_absolute() {
            return Err(format!(
                "--account `{}` is not an absolute path",
                account.display()
            ));
        }
    }
    // The flag wins, then the environment, then the service's own bind default —
    // the same order `OpenCodeRoute::from_env` resolves its server in. A value
    // with no `host:port` is a usage error rather than a dial that fails later,
    // and it is refused here so a typo never reaches the transport as an
    // unresolvable address.
    let decide_server = match server {
        Some(server) => server,
        None => std::env::var("INTENT_DECIDE_SERVER")
            .unwrap_or_else(|_| decide::DEFAULT_SERVER.to_string()),
    };
    if !decide_server.contains(':') {
        return Err(format!(
            "--decide-server `{decide_server}` is not a host:port address"
        ));
    }
    // Rounded once, here, so the reservation is an integer number of micro-USD
    // and a decimal `--allowance-usd` never carries a fraction into the account.
    let allowance = MicroUsd::new(
        (allowance_usd.unwrap_or(DEFAULT_ALLOWANCE_USD) * 1_000_000.0).round() as u64,
    );
    Ok(Options {
        state,
        events,
        sessions,
        decide_server,
        account,
        allowance,
        launch_root: launch_root.unwrap_or_else(|| PathBuf::from("/")),
    })
}
