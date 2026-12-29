//! `telos-runtime daemon run|status|jobs|decide` (W09 T6; `decide` is UI-DRIVE/T5).
//!
//! Minimal and scriptable: `run` pumps bounded scheduling ticks through the one
//! loop, `status` and `jobs` are read-only folds of the session log (they never
//! open it for append and never trigger restart recovery). No TUI chrome is
//! created — the daemon surface is a summoned view, not persistent chrome
//! (`docs/AESTHETIC.md`, calm law).
//!
//! **`decide` is the one caller `telos_runtime::decision_endpoint` had.** The
//! endpoint is the request → outcome core and binds no socket; a transport is a
//! caller, and this verb is the local one: it reopens the daemon's own record,
//! builds the endpoint from the daemon's credential
//! (`INTENT_DECISION_CREDENTIAL`), this invocation's approval mode and the
//! daemon work dir, and answers [`DECISION_METHOD`] [`DECISION_PATH`] with a
//! body built from its own flags. No socket, no thread, no second loop, and no
//! second route to the seam: the one delivery is still
//! `SessionHost::submit_verdict_for_call` inside the endpoint.
//!
//! **What this surface binds, as `docs/TRUST.md` row 21 requires a surface to
//! name.** The bind is the operator's own filesystem — the work dir and record
//! named by `--work`/`--events` — plus the credential in the environment. That
//! is a local transport, not a network one: a process that can read this
//! operator's environment can present the credential, so the credential check is
//! not a defence against a local caller and is not claimed to be one. It is a
//! **note**, not a contract — nothing here can fail a gate on the bind itself.
//!
//! **What a decision from this verb does.** It is admitted by the endpoint's own
//! rules (credential, posture, idempotency, the `call_id` and target the record
//! shows, the window's arithmetic), written durably to `<work>/decisions.jsonl`,
//! and queued on the host this process opened. This verb executes nothing: the
//! asked call stays owed in the record, and a pump that consumes a queued verdict
//! is a route this file does not bind. That last step is open, named in the
//! hand-back, not claimed here.

use std::path::{Path, PathBuf};

use anyhow::Context;
use serde_json::{json, Value};

use telos_agent::approvals::{mode_for_invocation, NamedMode};
use telos_agent::providers::mock::MockProvider;
use telos_agent::providers::openai_compat::OpenAiCompat;
use telos_agent::providers::{ChatProvider, ModelRef, TurnRequest, TurnResponse};
use telos_agent::types::{exit, ApprovalMode};
use telos_agent::SessionHost;
use telos_runtime::decision_endpoint::{DecisionEndpoint, DECISION_METHOD, DECISION_PATH};
use telos_runtime::{read_jobs, read_status, Daemon, ModeProfile};

/// The environment variable carrying the daemon's own decision credential. It
/// configures the endpoint; the credential a caller **presents** is `--token`,
/// so the two are separate and a wrong one is a wrong one. Absent is a daemon
/// nobody configured, and the endpoint then decides nothing by name
/// (`no_credential`).
const DECISION_CREDENTIAL_ENV: &str = "INTENT_DECISION_CREDENTIAL";

/// Value-taking flags; a missing value is a usage error, never a default.
const VALUE_FLAGS: &[&str] = &[
    "--work",
    "--events",
    "--mock",
    "--model",
    "--max-ticks",
    "--step-us",
    "--session-id",
    "--mode",
    "--decision-id",
    "--call",
    "--target",
    "--token",
    "--window",
    "--reason",
];

#[derive(Default)]
struct Options {
    work: Option<String>,
    events: Option<String>,
    mock: Option<String>,
    model: Option<String>,
    max_ticks: Option<String>,
    step_us: Option<String>,
    session_id: Option<String>,
    mode: Option<String>,
    allow_auth_json: bool,
    // `decide`: the decision's own fields. Nothing here is read by `run`,
    // `status` or `jobs`, and nothing there is read by `decide`.
    decision_id: Option<String>,
    call: Option<String>,
    target: Option<String>,
    token: Option<String>,
    window: Option<String>,
    reason: Option<String>,
    allow: bool,
    deny: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut opts = Options::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--allow-auth-json" {
            opts.allow_auth_json = true;
            i += 1;
            continue;
        }
        if arg == "--allow" {
            opts.allow = true;
            i += 1;
            continue;
        }
        if arg == "--deny" {
            opts.deny = true;
            i += 1;
            continue;
        }
        let slot: &mut Option<String> = match arg {
            "--work" => &mut opts.work,
            "--events" => &mut opts.events,
            "--mock" => &mut opts.mock,
            "--model" => &mut opts.model,
            "--max-ticks" => &mut opts.max_ticks,
            "--step-us" => &mut opts.step_us,
            "--session-id" => &mut opts.session_id,
            "--mode" => &mut opts.mode,
            "--decision-id" => &mut opts.decision_id,
            "--call" => &mut opts.call,
            "--target" => &mut opts.target,
            "--token" => &mut opts.token,
            "--window" => &mut opts.window,
            "--reason" => &mut opts.reason,
            other => return Err(format!("unknown argument {other}")),
        };
        match args.get(i + 1) {
            Some(v) if !VALUE_FLAGS.contains(&v.as_str()) => {
                *slot = Some(v.clone());
                i += 2;
            }
            _ => return Err(format!("missing value for {arg}")),
        }
    }
    Ok(opts)
}

fn events_path(opts: &Options) -> PathBuf {
    match &opts.events {
        Some(p) => PathBuf::from(p),
        None => work(opts).join("events.jsonl"),
    }
}

fn work(opts: &Options) -> PathBuf {
    PathBuf::from(opts.work.clone().unwrap_or_else(|| ".".into()))
}

/// The approval mode this invocation named, as `NamedMode`. Naming nothing
/// resolves `Guarded` through [`mode_for_invocation`], so neither `run` nor
/// `decide` can recover a wider mode from a recorded `session_started.approval`
/// that is what makes the one `NamedMode` here the posture the endpoint is
/// constructed with.
fn named_mode(opts: &Options) -> Result<NamedMode, String> {
    match opts.mode.as_deref() {
        None => Ok(NamedMode::default()),
        Some("sovereign") => Ok(NamedMode::new(Some(ApprovalMode::Sovereign))),
        Some("guarded") => Ok(NamedMode::new(Some(ApprovalMode::Guarded))),
        Some("plan") => Ok(NamedMode::new(Some(ApprovalMode::Plan))),
        Some(other) => Err(format!("unknown --mode {other:?} (sovereign|guarded|plan)")),
    }
}

/// `telos-runtime daemon <sub> …`. Returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    let Some(sub) = args.first().map(String::as_str) else {
        eprintln!("telos-runtime daemon run|status|jobs|decide");
        return exit::USAGE;
    };
    let rest = &args[1..];
    match sub {
        "run" => run_cmd(rest),
        "status" => status_cmd(rest),
        "jobs" => jobs_cmd(rest),
        "decide" => decide_cmd(rest),
        "help" | "--help" | "-h" => {
            eprintln!(
                "telos-runtime daemon run [--work DIR] [--events FILE] [--mock FIXTURE] [--model m] \
                 [--max-ticks N] [--step-us N] [--session-id S] [--mode MODE]\n\
                 telos-runtime daemon status [--work DIR] [--events FILE]\n\
                 telos-runtime daemon jobs [--work DIR] [--events FILE]\n\
                 telos-runtime daemon decide --decision-id ID --call CALL_ID --token T \
                 (--allow | --window N | --deny [--reason TEXT]) [--target TEXT] \
                 [--work DIR] [--events FILE] [--mode MODE]"
            );
            exit::OK
        }
        other => {
            eprintln!("telos-runtime: unknown daemon subcommand {other:?}");
            exit::USAGE
        }
    }
}

/// The two provider shapes the daemon drives, exactly as `telos-runtime agent` does.
enum Provider {
    Mock(MockProvider),
    Real(OpenAiCompat),
}

impl ChatProvider for Provider {
    fn stream_turn(
        &mut self,
        req: &TurnRequest,
    ) -> Result<TurnResponse, telos_agent::providers::retry::ProviderError> {
        match self {
            Provider::Mock(p) => p.stream_turn(req),
            Provider::Real(p) => p.stream_turn(req),
        }
    }
}

fn build_provider(opts: &Options, work: &std::path::Path) -> anyhow::Result<Provider> {
    if let Some(fixture) = &opts.mock {
        let provider = MockProvider::from_fixture(std::path::Path::new(fixture))
            .map_err(|e| anyhow::anyhow!("--mock {fixture}: {e}"))?
            .for_every_step();
        return Ok(Provider::Mock(provider));
    }
    let model_arg = opts
        .model
        .clone()
        .ok_or_else(|| anyhow::anyhow!("--model is required for real provider dispatch"))?;
    let model = ModelRef::parse(&model_arg)?;
    let endpoint_ctx = telos_agent::providers::EndpointCtx {
        google_project: std::env::var("GOOGLE_CLOUD_PROJECT").ok(),
        google_location: std::env::var("GOOGLE_CLOUD_LOCATION").ok(),
        xiaomi_base_url: std::env::var("XIAOMI_BASE_URL").ok(),
        gateway_base_url: None,
    };
    let opt_in = telos_agent::providers::credentials::ResolverOptIn {
        allow_auth_json: opts.allow_auth_json,
        intent_toml: work
            .join("intent.toml")
            .is_file()
            .then(|| work.join("intent.toml")),
    };
    let (client, _provenance) = OpenAiCompat::connect(&model, &endpoint_ctx, &opt_in)
        .with_context(|| format!("connect {model_arg}"))?;
    Ok(Provider::Real(client))
}

fn run_cmd(args: &[String]) -> i32 {
    let opts = match parse(args) {
        Ok(o) => o,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            return exit::USAGE;
        }
    };
    let events = events_path(&opts);
    let work = work(&opts);
    let session_id = opts
        .session_id
        .clone()
        .unwrap_or_else(|| "ses-daemon".into());
    let max_ticks: u32 = match opts.max_ticks.as_deref().map(str::parse) {
        Some(Ok(n)) => n,
        Some(Err(_)) => {
            eprintln!("telos-runtime: --max-ticks must be a non-negative integer");
            return exit::USAGE;
        }
        None => 8,
    };
    let step_us: i64 = match opts.step_us.as_deref().map(str::parse) {
        Some(Ok(n)) => n,
        Some(Err(_)) => {
            eprintln!("telos-runtime: --step-us must be an integer");
            return exit::USAGE;
        }
        None => 1_000_000,
    };
    // The daemon's approval mode is this invocation's own `--mode` flag. Naming
    // nothing resolves `Guarded` (`approvals::mode_for_invocation`), so a daemon
    // that restarts over its own log cannot recover a wider mode from that log.
    let named = match named_mode(&opts) {
        Ok(named) => named,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            return exit::USAGE;
        }
    };
    if opts.mock.is_none() && opts.model.is_none() {
        eprintln!("telos-runtime: --model is required for real provider dispatch");
        return exit::USAGE;
    }
    let model = match opts.model.as_deref() {
        Some(m) => match ModelRef::parse(m) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("telos-runtime: {e}");
                return exit::USAGE;
            }
        },
        None => ModelRef {
            provider: "mock".into(),
            model: "recorded".into(),
        },
    };
    let mut provider = match build_provider(&opts, &work) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("telos-runtime: {e:#}");
            return exit::FAILURE;
        }
    };
    let mut daemon = match Daemon::open(
        ModeProfile::companion(),
        named,
        &events,
        &work,
        model,
        &session_id,
    ) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("telos-runtime: {e:#}");
            return exit::FAILURE;
        }
    };
    let now_us = now_us();
    match daemon.run_bounded(&mut provider, max_ticks, now_us, step_us) {
        Ok(outcomes) => {
            let mut admitted = 0usize;
            for (i, tick) in outcomes.iter().enumerate() {
                for id in &tick.admitted {
                    println!("tick {i}: admitted {id}");
                    admitted += 1;
                }
            }
            println!(
                "daemon: session={} ticks={} admitted={admitted}",
                daemon.session(),
                outcomes.len()
            );
            exit::OK
        }
        Err(e) => {
            eprintln!("telos-runtime: {e:#}");
            exit::FAILURE
        }
    }
}

fn status_cmd(args: &[String]) -> i32 {
    let opts = match parse(args) {
        Ok(o) => o,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            return exit::USAGE;
        }
    };
    let events = events_path(&opts);
    match read_status(&events) {
        Ok(status) => {
            println!(
                "daemon: session={} mode={:?} jobs={} pending_inbox={}",
                status.session,
                status.mode,
                status.jobs.len(),
                status.pending_inbox
            );
            exit::OK
        }
        Err(e) => {
            eprintln!("telos-runtime: {e:#}");
            exit::FAILURE
        }
    }
}

fn jobs_cmd(args: &[String]) -> i32 {
    let opts = match parse(args) {
        Ok(o) => o,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            return exit::USAGE;
        }
    };
    let events = events_path(&opts);
    match read_jobs(&events) {
        Ok(jobs) => {
            for job in &jobs {
                println!(
                    "{} {} {:?} schedule={:?} prompt={:?}",
                    job.id,
                    job.class.as_str(),
                    job.state,
                    job.schedule,
                    job.prompt
                );
            }
            exit::OK
        }
        Err(e) => {
            eprintln!("telos-runtime: {e:#}");
            exit::FAILURE
        }
    }
}

/// `telos-runtime daemon decide --decision-id ID --call CALL_ID --token T
/// (--allow | --window N | --deny [--reason TEXT])` — the CLI transport over
/// [`DecisionEndpoint::respond`].
///
/// The order is the order the work happens in and each step is refused before
/// the next: the flags name a body this build can express, the mode is this
/// invocation's own, the record must exist (a decision needs a question), and
/// only then is the endpoint constructed and asked. Nothing is written by this
/// function — the one durable write is the endpoint's own ledger row, and it
/// writes that only for an admitted decision.
fn decide_cmd(args: &[String]) -> i32 {
    let opts = match parse(args) {
        Ok(o) => o,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            return exit::USAGE;
        }
    };
    let body = match decision_body(&opts) {
        Ok(body) => body,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            return exit::USAGE;
        }
    };
    let named = match named_mode(&opts) {
        Ok(named) => named,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            return exit::USAGE;
        }
    };
    let events = events_path(&opts);
    let work = work(&opts);
    if !events.is_file() {
        eprintln!(
            "telos-runtime: {} is not a daemon record: a decision answers a question the record shows",
            events.display()
        );
        return exit::FAILURE;
    }
    // The posture is this invocation's, resolved the one way the host itself
    // resolves it — a recorded `session_started.approval` is not authority.
    let posture = mode_for_invocation(ApprovalMode::default(), named);
    let host = match open_daemon_record(&events, &work, named) {
        Ok(host) => host,
        Err(e) => {
            eprintln!("telos-runtime: reopen {}: {e:#}", events.display());
            return exit::FAILURE;
        }
    };
    let (status, outcome) =
        decide_over(&host, daemon_credential(), posture, &work, body.as_bytes());
    println!("decision: status={status} {outcome}");
    // A refusal is a failed decision, and the refusal's own name is in `outcome`.
    if status == 200 {
        exit::OK
    } else {
        exit::FAILURE
    }
}

/// The daemon's own credential, from the environment, or `None` for a daemon
/// nobody configured. Read once, here, and only for the endpoint's own
/// configuration: the credential a caller **presents** is `--token`, carried in
/// the body, so presenting the wrong one is possible by construction.
fn daemon_credential() -> Option<String> {
    std::env::var(DECISION_CREDENTIAL_ENV).ok()
}

/// The daemon's own host, reopened over its record: the same log `run` writes
/// and the same toolset its profile carries, and **no second `session_started`**
/// a decision is a question about the record, not a new session. A record that
/// is absent or unverified is an error, never a silent re-create
/// (`SessionHost::reopen`).
fn open_daemon_record(
    events: &Path,
    work_dir: &Path,
    named: NamedMode,
) -> anyhow::Result<SessionHost> {
    SessionHost::reopen(
        events,
        work_dir,
        named,
        ModeProfile::companion().toolset,
        Box::new(telos_core::clock::OsClock::new()),
    )
}

/// The one decision this verb makes: construct the endpoint from the daemon's
/// own credential, posture and work dir, and answer the daemon's route with
/// `body`. The method and the path are the endpoint's own constants, so this
/// verb cannot drift onto a route the endpoint does not answer.
///
/// Returns the status and the outcome body verbatim — the transport does not
/// re-read, re-map or soften either.
fn decide_over(
    host: &SessionHost,
    credential: Option<String>,
    posture: ApprovalMode,
    work_dir: &Path,
    body: &[u8],
) -> (u16, Value) {
    DecisionEndpoint::new(credential, posture, work_dir).respond(
        host,
        DECISION_METHOD,
        DECISION_PATH,
        body,
    )
}

/// The wire body for one decision, in the endpoint's own spelling
/// (`decision_endpoint::parse_request`): the three fields a decision is bound by,
/// an optional narrowing `target`, and the choice carrying exactly the keys its
/// variant needs — `allow_window` carries `turns`, `deny` carries `reason` only
/// when one was named.
///
/// Exactly one choice, or a usage error: the verb has no default decision, and a
/// default here would be a decision the operator never made.
fn decision_body(opts: &Options) -> Result<String, String> {
    let required = |value: &Option<String>, flag: &str| {
        value
            .clone()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| format!("{flag} is required and must not be empty"))
    };
    let decision_id = required(&opts.decision_id, "--decision-id")?;
    let call_id = required(&opts.call, "--call")?;
    let token = required(&opts.token, "--token")?;
    if opts.reason.is_some() && !opts.deny {
        return Err("--reason is a denial's text and needs --deny".into());
    }
    let choice = match (opts.allow, opts.deny, &opts.window) {
        (true, false, None) => json!({"kind": "allow_once"}),
        (false, true, None) => match &opts.reason {
            Some(reason) => json!({"kind": "deny", "reason": reason}),
            None => json!({"kind": "deny"}),
        },
        (false, false, Some(turns)) => {
            let turns: u64 = turns
                .parse()
                .map_err(|_| "--window must be a non-negative integer".to_string())?;
            json!({"kind": "allow_window", "turns": turns})
        }
        _ => return Err("name exactly one of --allow, --window N or --deny".into()),
    };
    serde_json::to_string(&json!({
        "decision_id": decision_id,
        "call_id": call_id,
        "token": token,
        "target": opts.target.clone(),
        "choice": choice,
    }))
    .map_err(|e| format!("encode the decision body: {e}"))
}

/// The daemon's monotonic reading (µs). Wall is never differenced for durations
/// (`docs/ARCHITECTURE.md` §10).
fn now_us() -> i64 {
    use telos_core::clock::ClockSource;
    let clock = telos_core::clock::OsClock::new();
    clock.sample().map(|t| t.mono_us).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    use telos_agent::seam::dispatch_gated;
    use telos_agent::types::{ToolCall, Toolset};
    use telos_runtime::decision_endpoint::asked;
    use std::sync::atomic::{AtomicU64, Ordering};

    static N: AtomicU64 = AtomicU64::new(0);

    const TOKEN: &str = "daemon-credential";
    const CALL: &str = "call_a";

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn workdir(label: &str) -> Dir {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "intent-daemon-decide-{label}-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Dir(path)
    }

    /// A daemon record that owes a decision: a real host over a real log, the
    /// asked `write` dispatched with no answer queued, so the seam refuses it
    /// and the record is left owing the decision. This is the build path, not a
    /// hand-written row — a hand-written row would not survive the digest chain
    /// `SessionHost::reopen` verifies.
    fn record_owing_a_decision(dir: &Dir) {
        let mut host = SessionHost::open(
            &dir.0.join("events.jsonl"),
            &dir.0,
            "mock/recorded",
            NamedMode::new(Some(ApprovalMode::Guarded)),
            Toolset::Companion,
            "ses-decide",
            None,
        )
        .unwrap();
        // The seam's authority gate (W44) refuses every call before it reaches
        // the approvals boundary, so the fixture names a current deployment.
        let (deployment, authority) = telos_agent::host::stub_deployment(7, "daemon-decide");
        host.set_deployment(deployment, authority);
        let call = ToolCall {
            call_id: CALL.to_string(),
            name: "write".to_string(),
            args: json!({"path": "secret.txt", "content": "x"}),
        };
        let mut operator = host.operator();
        let result = dispatch_gated(&mut host, &call, 7, &mut operator).unwrap();
        assert!(!result.ok, "a call with no verdict queued must not run");
    }

    /// The flags of one decision, parsed off a command line the way the verb
    /// parses them: the parse is part of what this test covers.
    fn decide_args(token: &str, extra: &[&str]) -> Vec<String> {
        let mut args: Vec<String> = vec![
            "--work".into(),
            "WORK".into(),
            "--decision-id".into(),
            "d-1".into(),
            "--call".into(),
            CALL.into(),
            "--token".into(),
            token.into(),
        ];
        args.extend(extra.iter().map(|flag| (*flag).to_string()));
        args
    }

    /// The daemon's host over the fixture record, reopened exactly as the verb
    /// reopens it, with the posture the verb constructs the endpoint with.
    fn daemon_host(dir: &Dir, opts: &Options) -> (SessionHost, ApprovalMode) {
        let named = named_mode(opts).unwrap();
        let posture = mode_for_invocation(ApprovalMode::default(), named);
        let host = open_daemon_record(&dir.0.join("events.jsonl"), &dir.0, named).unwrap();
        (host, posture)
    }

    fn ledger_rows(dir: &Dir) -> Vec<String> {
        std::fs::read_to_string(dir.0.join("decisions.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// The control. A decision presented through the CLI with a credential that
    /// is not the daemon's is refused **by name** and submits nothing: no ledger
    /// row, no queued verdict, the record still owing the question. The same
    /// verb, the same body, the daemon's own credential: accepted, one row, one
    /// verdict queued on the host the verb opened.
    #[test]
    fn the_cli_refuses_a_credential_that_is_not_the_daemons() {
        let dir = workdir("unauthorised");
        record_owing_a_decision(&dir);
        let opts = parse(&decide_args("not-the-daemons-credential", &["--allow"])).unwrap();
        let body = decision_body(&opts).unwrap();
        let (host, posture) = daemon_host(&dir, &opts);

        let (status, outcome) = decide_over(
            &host,
            Some(TOKEN.to_string()),
            posture,
            &dir.0,
            body.as_bytes(),
        );
        assert_eq!(status, 401, "a wrong credential is 401: {outcome}");
        assert_eq!(outcome["outcome"], "refused", "{outcome}");
        assert_eq!(outcome["refusal"], "unauthorized", "{outcome}");
        assert_eq!(outcome["decision_id"], Value::Null, "{outcome}");
        assert!(
            ledger_rows(&dir).is_empty(),
            "a refusal writes no ledger row"
        );
        assert_eq!(host.pending_verdicts(), 0, "a refusal queues no verdict");
        assert!(
            asked(host.events()).is_some(),
            "the record still owes the decision after a refusal"
        );

        // The same decision with the daemon's own credential is accepted, and
        // only then is there a row and a verdict.
        let opts = parse(&decide_args(TOKEN, &["--allow"])).unwrap();
        let body = decision_body(&opts).unwrap();
        let (status, outcome) = decide_over(
            &host,
            Some(TOKEN.to_string()),
            posture,
            &dir.0,
            body.as_bytes(),
        );
        assert_eq!(
            status, 200,
            "the daemon's own credential is accepted: {outcome}"
        );
        assert_eq!(outcome["outcome"], "accepted", "{outcome}");
        assert_eq!(outcome["decision_id"], "d-1", "{outcome}");
        assert_eq!(outcome["call_id"], CALL, "{outcome}");
        assert_eq!(outcome["choice"]["kind"], "allow_once", "{outcome}");
        assert_eq!(ledger_rows(&dir).len(), 1, "{outcome}");
        assert_eq!(host.pending_verdicts(), 1, "one verdict, bound to the call");
    }

    /// The verb's flags reach the endpoint's own body parser: the three fields
    /// a decision is bound by, a narrowing target, and one choice carrying
    /// exactly the keys its variant needs. The CLI never writes a fourth key and
    /// never defaults a missing one.
    #[test]
    fn the_cli_names_one_choice_in_the_endpoints_own_spelling() {
        let opts = parse(&decide_args(TOKEN, &["--window", "3"])).unwrap();
        let body: Value = serde_json::from_str(&decision_body(&opts).unwrap()).unwrap();
        assert_eq!(body["decision_id"], "d-1");
        assert_eq!(body["call_id"], CALL);
        assert_eq!(body["token"], TOKEN);
        assert_eq!(body["target"], Value::Null, "no target narrows nothing");
        assert_eq!(body["choice"], json!({"kind": "allow_window", "turns": 3}));
        assert_eq!(body.as_object().unwrap().len(), 5, "five fields, no more");

        let opts = parse(&decide_args(
            TOKEN,
            &["--allow", "--target", "write secret.txt"],
        ))
        .unwrap();
        let body: Value = serde_json::from_str(&decision_body(&opts).unwrap()).unwrap();
        assert_eq!(body["target"], "write secret.txt");
        assert_eq!(body["choice"], json!({"kind": "allow_once"}));

        let opts = parse(&decide_args(TOKEN, &["--deny"])).unwrap();
        let body: Value = serde_json::from_str(&decision_body(&opts).unwrap()).unwrap();
        assert_eq!(body["choice"], json!({"kind": "deny"}));

        let opts = parse(&decide_args(
            TOKEN,
            &["--deny", "--reason", "not this file"],
        ))
        .unwrap();
        let body: Value = serde_json::from_str(&decision_body(&opts).unwrap()).unwrap();
        assert_eq!(
            body["choice"],
            json!({"kind": "deny", "reason": "not this file"})
        );
    }

    /// A decision the CLI cannot express is a usage error and nothing is
    /// constructed: no choice, two choices, a missing binding field, an
    /// empty one, a window that is not a count, and a denial reason without a
    /// denial.
    #[test]
    fn a_decision_the_cli_cannot_express_is_a_usage_error() {
        let refused = [
            decide_args(TOKEN, &[]),
            decide_args(TOKEN, &["--allow", "--deny"]),
            decide_args(TOKEN, &["--window", "2", "--allow"]),
            decide_args(TOKEN, &["--window", "-1"]),
            decide_args(TOKEN, &["--window", "two"]),
            decide_args(TOKEN, &["--allow", "--reason", "because"]),
        ];
        for args in refused {
            let opts = parse(&args).unwrap();
            assert!(
                decision_body(&opts).is_err(),
                "{args:?} is not one decision and must not build a body"
            );
        }
        // The three binding fields are required and must not be empty.
        for field in ["--decision-id", "--call", "--token"] {
            let mut args = decide_args(TOKEN, &["--allow"]);
            args.push(field.to_string());
            assert!(
                parse(&args).is_err(),
                "{field} with no value is a usage error, not an empty default"
            );
            let mut args = decide_args(TOKEN, &["--allow"]);
            let at = args.iter().position(|a| a == field).unwrap();
            args[at + 1] = "  ".into();
            let opts = parse(&args).unwrap();
            assert!(
                decision_body(&opts).is_err(),
                "a blank {field} binds nothing"
            );
        }
    }

    /// `--mode` reaches the endpoint's posture, and the posture answers before
    /// the record: under `Plan` an allow through this CLI is refused by name
    /// (`plan_mode`) and writes nothing, and the same deny is answered. This is
    /// `mode_for_invocation` on the verb's own `--mode`, not a mode read back
    /// from the record.
    #[test]
    fn the_clis_mode_is_the_posture_the_endpoint_admits_against() {
        let dir = workdir("posture");
        record_owing_a_decision(&dir);
        let opts = parse(&decide_args(TOKEN, &["--allow", "--mode", "plan"])).unwrap();
        let (host, posture) = daemon_host(&dir, &opts);
        assert_eq!(posture, ApprovalMode::Plan, "--mode names this posture");

        let body = decision_body(&opts).unwrap();
        let (status, outcome) = decide_over(
            &host,
            Some(TOKEN.to_string()),
            posture,
            &dir.0,
            body.as_bytes(),
        );
        assert_eq!(status, 403, "{outcome}");
        assert_eq!(outcome["refusal"], "plan_mode", "{outcome}");
        assert!(ledger_rows(&dir).is_empty(), "{outcome}");
        assert_eq!(host.pending_verdicts(), 0, "{outcome}");

        let opts = parse(&decide_args(TOKEN, &["--deny", "--mode", "plan"])).unwrap();
        let body = decision_body(&opts).unwrap();
        let (status, outcome) = decide_over(
            &host,
            Some(TOKEN.to_string()),
            posture,
            &dir.0,
            body.as_bytes(),
        );
        assert_eq!(
            status, 200,
            "a denial is safe in either direction: {outcome}"
        );
        assert_eq!(outcome["choice"]["kind"], "deny", "{outcome}");
        assert_eq!(host.pending_verdicts(), 1, "{outcome}");
    }

    /// A daemon nobody configured decides nothing: with no credential the
    /// endpoint refuses by name and submits nothing, even for the daemon's own
    /// record and the daemon's own posture. Fail-closed, not permissive.
    #[test]
    fn a_daemon_with_no_credential_decides_nothing_through_the_cli() {
        let dir = workdir("no-credential");
        record_owing_a_decision(&dir);
        let opts = parse(&decide_args(TOKEN, &["--allow"])).unwrap();
        let body = decision_body(&opts).unwrap();
        let (host, posture) = daemon_host(&dir, &opts);

        let (status, outcome) = decide_over(&host, None, posture, &dir.0, body.as_bytes());
        assert_eq!(status, 503, "{outcome}");
        assert_eq!(outcome["refusal"], "no_credential", "{outcome}");
        assert!(ledger_rows(&dir).is_empty(), "{outcome}");
        assert_eq!(host.pending_verdicts(), 0, "{outcome}");
    }

    /// A decision bound to another call is refused naming both, through this
    /// CLI: the record's own fold is the authority, and the verb is not a way
    /// around it.
    #[test]
    fn the_cli_cannot_decide_a_call_the_record_did_not_ask() {
        let dir = workdir("other-call");
        record_owing_a_decision(&dir);
        let opts = parse(&decide_args(TOKEN, &["--allow"])).unwrap();
        let (host, posture) = daemon_host(&dir, &opts);

        let mut body: Value = serde_json::from_str(&decision_body(&opts).unwrap()).unwrap();
        body["call_id"] = json!("call_somewhere_else");
        let (status, outcome) = decide_over(
            &host,
            Some(TOKEN.to_string()),
            posture,
            &dir.0,
            body.to_string().as_bytes(),
        );
        assert_eq!(status, 409, "{outcome}");
        assert_eq!(outcome["refusal"], "call_mismatch", "{outcome}");
        assert_eq!(outcome["message"], format!(
            "decision names call call_somewhere_else, the record's pending decision is owed on {CALL}"
        ));
        assert!(ledger_rows(&dir).is_empty(), "{outcome}");
        assert_eq!(host.pending_verdicts(), 0, "{outcome}");
    }

    /// The verb's own refusal to answer an absent record: no record, no
    /// decision, and the usage error says which file is missing.
    #[test]
    fn a_decision_with_no_record_is_refused_before_the_endpoint_is_built() {
        let dir = workdir("no-record");
        let args = {
            let mut args = decide_args(TOKEN, &["--allow"]);
            args[1] = dir.0.display().to_string();
            args
        };
        let opts = parse(&args).unwrap();
        assert!(
            !events_path(&opts).is_file(),
            "the fixture owes no record: {}",
            events_path(&opts).display()
        );
        assert!(
            decision_body(&opts).is_ok(),
            "the flags name a decision this verb can express"
        );
        assert!(
            open_daemon_record(&events_path(&opts), &dir.0, named_mode(&opts).unwrap()).is_err()
        );
    }
}
