//! `telos-runtime agent` — one shot through the real loop: its argv, its `--log-level`
//! resolution ladder, and the record recovery a `-c` / `--session` run needs.
//!
//! The frozen W01 T5 exit contract is stated in the binary's own crate
//! documentation (`main.rs`). This module owns everything on the way in to the
//! drive and back out of it: [`crate::agent_args::parse_agent_args`] rejects an
//! unknown argument and a dangling value flag before any session, record or
//! provider is touched, and [`recover_continuation`] performs the one
//! fold/digest-chain verify that `telos-runtime resume --last` also performs
//! ([`verify_record`]) before a continuation may append. The drive itself is
//! [`crate::drive`]; this module never opens a session by another route.

use std::path::{Path, PathBuf};

use anyhow::Context;
use telos_agent::types::{exit, AgentError, LogLevel};
use telos_agent::{model_loop, providers, SessionHost};

use crate::agent_args;
use crate::{drive, drive_session_titled, drive_turn, load_effective, run_config};

/// The level the merged config asks for, or the refusal to read it: the same
/// [`crate::load_effective`] every other config-reading surface uses.
fn config_log_level(work: &Path) -> Result<LogLevel, String> {
    let effective = load_effective(work, &[])?;
    telos_core::settings::resolve_log_level(&effective).map_err(|e| e.to_string())
}

/// The `provider/model` the model role `--agent` names, or the refusal to read
/// it: the same [`load_effective`] layer stack and the same finite registry
/// ([`telos_core::settings::resolve_role`]) `telos-runtime model switch` admits
/// against, so the invoked entry point cannot name a model the seam would refuse.
/// A name outside the registry carries the known list and is never a fallback.
fn config_role_model(work: &Path, role: &str) -> Result<String, String> {
    let effective = load_effective(work, &[])?;
    telos_core::settings::resolve_role(&effective, role).map_err(|e| e.to_string())
}

/// `telos-runtime agent` — one shot through the real loop. Returns the process exit
/// code (the frozen contract above). A typed `AgentError::Usage` anywhere in
/// the error chain (bad `--model`, unknown provider) is a usage error (2);
/// provider/log/I/O failures stay 1.
pub fn run(args: &[String]) -> i32 {
    match agent_run(args) {
        Ok(code) => code,
        Err(e) => {
            let usage = e
                .chain()
                .any(|c| matches!(c.downcast_ref::<AgentError>(), Some(AgentError::Usage(_))));
            eprintln!("telos-runtime: {e:#}");
            if usage {
                exit::USAGE
            } else {
                exit::FAILURE
            }
        }
    }
}

fn agent_run(args: &[String]) -> anyhow::Result<i32> {
    let opts = match agent_args::parse_agent_args(args) {
        Ok(o) => o,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            return Ok(exit::USAGE);
        }
    };
    let prompt = match opts.prompt {
        Some(p) => p,
        None => {
            eprintln!("telos-runtime agent requires -p \"task\"");
            return Ok(exit::USAGE);
        }
    };
    // Assembled BEFORE the work dir exists and long before any record is opened,
    // so an unreadable attachment costs no log and no dial.
    let prompt =
        drive::user_part_text(&prompt, &opts.files, opts.thinking).map_err(AgentError::Usage)?;
    // `--session-id` names the identity a NEW record would carry in its
    // `session_started`; the append seam writes no second one. Naming both is
    // contradictory, so it is a usage error before any side effect — never a
    // silently ignored label.
    if opts.resume && opts.session_id.is_some() {
        eprintln!(
            "telos-runtime: -c/--session continues an existing record and --session-id labels a new one; \
             pass one"
        );
        return Ok(exit::USAGE);
    }
    // `--title` labels a NEW record, exactly as `--session-id` does, and the
    // append seam writes no second `session_started` to carry it. Naming both
    // is the same contradiction, refused the same way and at the same point:
    // a usage error before any side effect, never a title dropped in silence
    // while the operator believes the record was relabelled.
    if opts.resume && opts.title.is_some() {
        eprintln!(
            "telos-runtime: -c/--session continues an existing record and --title labels a new one; \
             pass one"
        );
        return Ok(exit::USAGE);
    }
    // This invocation's own `--mode`; naming none resolves `Guarded` (`mode_for_invocation`).
    let mode = match opts.mode.as_deref() {
        None => telos_agent::types::ApprovalMode::default(),
        Some("sovereign") => telos_agent::types::ApprovalMode::Sovereign,
        Some("guarded") => telos_agent::types::ApprovalMode::Guarded,
        Some("plan") => telos_agent::types::ApprovalMode::Plan,
        Some(other) => {
            eprintln!("unknown --mode {other:?} (sovereign|guarded|plan)");
            return Ok(exit::USAGE);
        }
    };
    let format = drive::Format::parse(opts.format.as_deref());
    let work = PathBuf::from(opts.work.clone().unwrap_or_else(|| ".".into()));
    let events_path = match opts.events.as_deref() {
        Some(p) => PathBuf::from(p),
        None => work.join(".intent/events.jsonl"),
    };
    let session_id = opts.session_id.clone().unwrap_or_else(|| {
        format!(
            "s-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        )
    });
    // The third source for the log level: `--log-level`, `INTENT_LOG_LEVEL`,
    // `[log] level` in the config layer stack, then the schema default. A config
    // this build cannot read — an unrecognised `[log] level` among other causes —
    // is a usage error naming the file, never a silent default, and it is refused
    // before the provider is dialed and before the record is opened.
    let log_level = match opts.log_level {
        Some(level) => level,
        None => match config_log_level(&work) {
            Ok(level) => level,
            Err(message) => {
                eprintln!("telos-runtime: {message}");
                return Ok(exit::USAGE);
            }
        },
    };
    // The model this invocation names, before the record is recovered and long
    // before any provider is dialled: `--model` names a `provider/model`
    // directly, `--agent` names a role and resolves it against the merged
    // config, and `--model` wins when both are present. The role NAME is checked
    // even when `--model` overrides its value, so a flag is never silently
    // ignored; a name outside the registry is a usage error carrying the known
    // roles, never a fallback model.
    let named_model = match opts.agent.as_deref() {
        None => opts.model.clone(),
        Some(role) => {
            let resolved = match config_role_model(&work, role) {
                Ok(model) => model,
                Err(message) => {
                    eprintln!("telos-runtime: {message}");
                    return Ok(exit::USAGE);
                }
            };
            Some(opts.model.clone().unwrap_or(resolved))
        }
    };
    // The continuation is recovered BEFORE any provider dial, so a lost or
    // diverged record costs no network call and no new log.
    let continuation =
        match recover_continuation(&events_path, opts.resume, opts.session.as_deref()) {
            Ok(c) => c,
            Err(ContinuationError(message)) => {
                eprintln!("telos-runtime: {message}");
                return Ok(exit::FAILURE);
            }
        };
    // The record's own `session_started.model` is the session's model: a
    // continued run takes it unless `--model`/`--agent` names the same thing. A
    // different model would leave the record labelling turns by a model it never
    // recorded, so the change goes through the one seam (`telos-runtime model
    // switch`) instead of a silent relabel.
    let record_model = continuation.as_ref().and_then(|c| c.model.as_deref());
    if let (Some(record), Some(requested)) = (record_model, named_model.as_deref()) {
        if requested != record {
            let flag = if opts.model.is_some() {
                "--model"
            } else {
                "--agent"
            };
            eprintln!(
                "telos-runtime: {} records model {record:?}; switch it with \
                 `telos-runtime model switch` or drop {flag} to continue on it",
                events_path.display()
            );
            return Ok(exit::FAILURE);
        }
    }
    let model_arg = named_model
        .or_else(|| record_model.map(str::to_string))
        .unwrap_or_else(|| "deepseek/deepseek-chat".into());
    std::fs::create_dir_all(&work).context("create work dir")?;

    // Provider: recorded-mock (tests, offline) or a real adapter.
    enum Provider {
        Mock(providers::mock::MockProvider),
        Real(providers::openai_compat::OpenAiCompat),
    }
    impl providers::ChatProvider for Provider {
        fn stream_turn(
            &mut self,
            req: &providers::TurnRequest,
        ) -> Result<providers::TurnResponse, providers::retry::ProviderError> {
            match self {
                Provider::Mock(p) => p.stream_turn(req),
                Provider::Real(p) => p.stream_turn(req),
            }
        }
    }
    let (mut provider, provenance, model_str) = if let Some(fixture) = opts.mock {
        let path = Path::new(&fixture);
        // An unusable fixture is a bad argument, not a failed run: usage error.
        match providers::mock::MockProvider::from_fixture(path) {
            Ok(p) => (Provider::Mock(p), None, "mock/recorded".to_string()),
            Err(e) => {
                eprintln!("telos-runtime: --mock {fixture}: {e:#}");
                return Ok(exit::USAGE);
            }
        }
    } else {
        let model = providers::ModelRef::parse(&model_arg)?;
        let allow_auth_json = opts.allow_auth_json;
        let endpoint_ctx = providers::EndpointCtx {
            google_project: std::env::var("GOOGLE_CLOUD_PROJECT").ok(),
            google_location: std::env::var("GOOGLE_CLOUD_LOCATION").ok(),
            xiaomi_base_url: std::env::var("XIAOMI_BASE_URL").ok(),
            gateway_base_url: None,
        };
        let opt_in = providers::credentials::ResolverOptIn {
            allow_auth_json,
            intent_toml: work
                .join("intent.toml")
                .is_file()
                .then(|| work.join("intent.toml")),
        };
        let (client, provenance) =
            providers::openai_compat::OpenAiCompat::connect(&model, &endpoint_ctx, &opt_in)
                .with_context(|| format!("connect {model_arg}"))?;
        (Provider::Real(client), Some(provenance), model_arg.clone())
    };
    if let Some(p) = &provenance {
        eprintln!("telos-runtime: credential {p}");
    }

    let provenance = provenance.map(|source| {
        (
            model_str.split('/').next().unwrap_or("unknown").to_string(),
            source,
        )
    });
    let driven = match &continuation {
        // The append seam: the verified record is re-opened for appending, so
        // this run's events land after the prior turns and the prior digest
        // chain stays exactly where it was.
        Some(c) => {
            let mut host = SessionHost::reopen(
                &events_path,
                &work,
                telos_agent::approvals::NamedMode::new(Some(mode)),
                telos_agent::types::Toolset::Coding,
                Box::new(telos_core::clock::OsClock::new()),
            )
            .context("reopen session")?;
            // INTENT-W43: the continuation re-enters under the same deployment
            // the fresh route installs (`drive_session_titled`), derived by the
            // controller from the running process's own identity — a resumed
            // record is not a narrower contract than the one that wrote it.
            // Cost: one read of the running executable's bytes plus one SHA-256
            // over them, per run (O(|exe|) bytes read, one hash);
            // `ContractIdentity::current` resolves the program component, so this
            // is not O(1) in the program size.
            let (deployment, authority) = telos_agent::host::DeploymentController::current()
                .context("derive the continued session's deployment authority")?;
            host.set_deployment(deployment, authority);
            drive_continuation(
                &mut host,
                &run_config(&model_str, &work),
                c.ordinal(),
                prompt,
                &mut provider,
            )
        }
        None => drive_session_titled(
            &work,
            &events_path,
            &model_str,
            mode,
            &session_id,
            opts.title,
            prompt,
            provenance,
            false,
            &mut provider,
        ),
    }
    .context("run session");
    // A continuation re-opens the record it recovered, so the prior turns are
    // already in it: the stream carries THIS run's rows only.
    let record_before = continuation.as_ref().map_or(0, |c| c.resumed.events.len());
    let stream = format.stream(&events_path, record_before);
    // `--print-logs` puts this run's record rows on stderr, filtered by the
    // resolved level. stdout keeps its own contract: the frozen final message,
    // or the `--format json` stream. Emitted before the stdout projection so a
    // run that fails to serialize its stdout rows still leaves the record on
    // stderr.
    if opts.print_logs {
        agent_args::print_run_logs(&events_path, record_before, log_level)?;
    }
    let (outcome, final_message, turns, events) = match driven {
        Ok(driven) => driven,
        Err(e) => {
            if let Some(s) = &stream {
                // This arm never reached `rows()` below, so the run's own rows
                // are emitted here. A record that cannot be read is an stderr
                // diagnostic, never a silent gap in the stream.
                if let Err(replay) = s.rows() {
                    eprintln!("telos-runtime: {replay:#}");
                }
                s.error(&format!("{e:#}"));
            }
            return Err(e);
        }
    };
    if let Some(s) = &stream {
        s.rows()?;
    }
    // One exit mapping for the run and its unit test (`outcome_exit_code`).
    let code = outcome_exit_code(outcome);
    match outcome {
        telos_agent::types::SessionOutcome::Complete => {
            // In `--format json` stdout IS the stream: the final message is
            // already its last `assistant_message` row, so printing it again
            // would put a non-JSON line in a JSON stream.
            if stream.is_none() {
                println!("{final_message}");
            }
        }
        telos_agent::types::SessionOutcome::Error => {
            let diagnostic =
                format!("run did not complete (outcome=error, turns={turns}, events={events})");
            eprintln!("telos-runtime: {diagnostic}");
            // The terminal row of the stream: exactly one, after the run's own
            // rows, so a consumer reads the run up to the point it stopped.
            if let Some(s) = &stream {
                s.error(&diagnostic);
            }
        }
        telos_agent::types::SessionOutcome::Cancelled => {
            // A user cancel is not a failure: informational stderr only, no
            // error diagnostic. The log already records reason=cancelled.
            // Delivered via SIGINT and/or TurnInput::Cancel.
            eprintln!("telos-runtime: cancelled by user (turns={turns}, events={events})");
        }
    }
    Ok(code)
}

/// Drive one `-c` / `--session` turn onto an already-reopened record, by the
/// route the record's newest slice earns.
///
/// A slice that ended CENSORED is continued: the seed is
/// [`model_loop::project_continuation`] — the standing task, the last body and
/// every settled effect — spent against a [`model_loop::SliceGrant`] taken on
/// THIS record, which [`model_loop::run_slice`] re-checks (session id and event
/// count) before the first request. A slice that finished, or a record that never
/// finished one, is a RESUME and not a continuation: [`model_loop::SliceGrant::issue`]
/// refuses it, the seed stays [`model_loop::project_prior_turns`] — byte-for-byte
/// what it was — and the refusal is named on stderr rather than swallowed.
///
/// Both routes keep [`drive_turn`]'s ordering: write-ahead claim (W04 T2), then
/// the SIGINT hook, then the loop, and the same
/// `(outcome, final_message, turns, events)` result. `run_slice` is never called
/// from the loop, so a ceiling inside it still censors and returns; continuing is
/// this run's decision, against this run's allowance.
///
/// `ordinal` is [`Continuation::ordinal`], the VERIFIED event count, and it is
/// also the write-ahead claim id — so a record that moved between the recovery
/// verify and this append seam is refused here, before the claim and before any
/// request. O(1) in the number of events: one length comparison, one claim, one
/// projection (`O(b)` over the record's bytes `b`) and one loop run.
fn drive_continuation<P: providers::ChatProvider>(
    host: &mut SessionHost,
    config: &model_loop::RunConfig,
    ordinal: u64,
    prompt: String,
    provider: &mut P,
) -> anyhow::Result<(telos_agent::types::SessionOutcome, String, u64, usize)> {
    if host.events().len() as u64 != ordinal {
        anyhow::bail!(
            "continuation: {} events were verified and the append seam re-opened {}; the \
             record moved, so re-read it and re-authorise",
            ordinal,
            host.events().len()
        );
    }
    let input = telos_agent::types::TurnInput::User { text: prompt };
    host.claim(ordinal, &input).context("claim input")?;
    // Taken against the record as it stands: the verified read plus this run's own
    // claim row. Pre-claiming would bind a count `run_slice` refuses, and the
    // claim is what makes the run recoverable if the loop never acks it.
    let allowance = model_loop::LoopLimits::from_env();
    match model_loop::SliceGrant::issue(host.events(), allowance) {
        Ok(grant) => {
            let cancel_handle = host.cancel_handle();
            let _sigint = signal_hook::flag::register(signal_hook::consts::SIGINT, cancel_handle);
            let result =
                model_loop::run_slice(host, provider, input, config, &grant, &Default::default())
                    .context("run continuation slice")?;
            Ok((
                result.outcome,
                result.final_message,
                result.turns,
                host.events().len(),
            ))
        }
        Err(refusal) => {
            eprintln!("telos-runtime: resume, not continuation: {refusal:#}");
            let prior = model_loop::project_prior_turns(host.events())?;
            let telos_agent::types::TurnInput::User { text: prompt } = input else {
                unreachable!("drive_continuation builds the User input it passes on")
            };
            // The claim above already took this ordinal; re-claiming is a no-op by
            // claim id, so the resume appends nothing extra.
            drive_turn(host, config, ordinal, &prior, prompt, provider)
        }
    }
}

/// The one fold/digest-chain verify, shared by `telos-runtime resume --last` and the
/// `-c` / `--session` re-drive: replay the record, require a verified digest
/// chain, fold to the canonical recovery. A missing, lost or diverged record is
/// a typed refusal — never a truncate and never a silent re-create.
pub(crate) fn verify_record(path: &Path) -> Result<telos_agent::eventlog::Resumed, AgentError> {
    telos_agent::eventlog::resume(path)
        .map_err(|e| AgentError::Log(format!("{}: {e}", path.display())))
}

/// The record a `-c` / `--session <id>` run continues. It exists only after
/// [`verify_record`] passed, so the re-drive cannot start on a lost or diverged
/// tail, and it carries the record's own `session_started` model — the identity
/// the append seam will not write a second time.
struct Continuation {
    resumed: telos_agent::eventlog::Resumed,
    model: Option<String>,
}

impl Continuation {
    /// The write-ahead claim ordinal for this run's input. The record's event
    /// count is strictly greater than any ordinal an earlier run claimed, so a
    /// repeated prompt text is still a NEW claim: the fold keeps exactly one
    /// entry per acked input and no ack is left unclaimed.
    fn ordinal(&self) -> u64 {
        self.resumed.events.len() as u64
    }
}

/// Why a continuation could not be recovered. Every case here is a record that
/// cannot carry the run (missing, lost, diverged, or a different session), so
/// it maps to the failure code, never to usage.
struct ContinuationError(String);

/// Recover the record a `-c` / `--session <id>` run continues: the same verify
/// `telos-runtime resume --last` performs, plus the named-session check. `None` when
/// neither flag was passed — a fresh run owns no record to recover.
fn recover_continuation(
    path: &Path,
    resume: bool,
    named: Option<&str>,
) -> Result<Option<Continuation>, ContinuationError> {
    if !resume && named.is_none() {
        return Ok(None);
    }
    let resumed = verify_record(path).map_err(|e| ContinuationError(format!("{e:#}")))?;
    let label = telos_agent::orchestrate::tasks::session_id(&resumed.events);
    // A named session the record does not carry is a refusal, not a relabel:
    // the id selects the record, and this record is a different one.
    if let Some(named) = named {
        match label.as_deref() {
            Some(record) if record == named => {}
            Some(record) => {
                return Err(ContinuationError(format!(
                    "{} records session {record:?}, not {named:?}",
                    path.display()
                )));
            }
            None => {
                return Err(ContinuationError(format!(
                    "{} has no session_started event to continue session {named:?}",
                    path.display()
                )));
            }
        }
    }
    let model = resumed.events.iter().find_map(|e| match &e.kind {
        telos_agent::EventKind::SessionStarted(s) => Some(s.model.clone()),
        _ => None,
    });
    // A continuation is not claim-scoped, so it carries no authorization: a
    // recorded author names ONE claim for the daemon drain, and a `-c` /
    // `--session` run is not that drain. The count is named so a continuation
    // over an authorized record is never silent about it.
    let authorized = telos_runtime::daemon::pending_resumes_of(&resumed.events)
        .into_iter()
        .filter(|p| p.author.is_some())
        .count();
    // stdout is the frozen final message, so the recovery receipt is stderr.
    eprintln!(
        "telos-runtime: continue session {} events={} inputs={} pending={} authorized_claims={} fold={}",
        label.as_deref().unwrap_or("<unlabelled>"),
        resumed.events.len(),
        resumed.recovered.fold.acked.len(),
        resumed.recovered.fold.pending.len(),
        authorized,
        resumed.recovered.fold_hash,
    );
    Ok(Some(Continuation { resumed, model }))
}

/// The CLI exit code for a finished session (the frozen contract):
/// `Complete → 0`, `Error → 1`, `Cancelled → 130` (a user cancel is not a
/// failure; Unix `128 + SIGINT`). Extracted so the mapping — including the
/// currently-unreachable `Cancelled` arm, whose signal path is W26's — is
/// unit-testable without a live signal.
fn outcome_exit_code(outcome: telos_agent::types::SessionOutcome) -> i32 {
    use telos_agent::types::SessionOutcome;
    match outcome {
        SessionOutcome::Complete => exit::OK,
        SessionOutcome::Error => exit::FAILURE,
        SessionOutcome::Cancelled => exit::CANCELLED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use telos_agent::types::{SessionOutcome, ToolCall, TurnInput};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    /// The CLI half of the W01-deferred cancel item: the exit mapping is
    /// complete and pinned, including the `Cancelled → 130` arm. The signal /
    /// input path that *reaches* `Cancelled` is W26's (see the TODO in
    /// `agent_run`); this test is the hook that keeps the mapping honest until
    /// then.
    #[test]
    fn cli_exit_mapping_includes_cancel_130() {
        assert_eq!(outcome_exit_code(SessionOutcome::Complete), exit::OK);
        assert_eq!(outcome_exit_code(SessionOutcome::Error), exit::FAILURE);
        assert_eq!(
            outcome_exit_code(SessionOutcome::Cancelled),
            exit::CANCELLED
        );
        assert_eq!(outcome_exit_code(SessionOutcome::Cancelled), 130);
        assert_ne!(
            outcome_exit_code(SessionOutcome::Cancelled),
            exit::FAILURE,
            "a user cancel is not a failure"
        );
    }

    // ------------------------------------------------------------ continuation
    //
    // The `-c` / `--session` route. Grade `tested` (`intent/AGENTS.md` §5): every
    // case drives the production `drive_continuation` over a real `SessionHost`
    // record and reads the seed back out of the request the loop actually built,
    // so the assertion is on the wire array and not on a reconstruction.

    /// The fact slice 1 discovers and slice 2 settles an answer for. Named so a
    /// seed that carries neither the task nor the settled effect is attributable.
    const WIRE_FACT: &str = "OK-4471";
    const WIRE_READ: &str = "call_wire_read";
    const WIRE_WRITE: &str = "call_wire_write";

    /// Filler slices between the discovery and the censor, the same count
    /// `telos-agent`'s lane fixture uses: the bounded prior-turn window keeps
    /// `PRIOR_TURN_MESSAGE_CAP` messages, the discovery slice contributes four and
    /// each filler two, so the plain seed has to discard the discovery and the
    /// repair is observable rather than structural.
    const FILLER_SLICES: usize = 10;

    static WORKDIRS: AtomicU64 = AtomicU64::new(0);

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn workdir(label: &str) -> Dir {
        let n = WORKDIRS.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("intent-wire-{label}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).expect("create the work dir");
        Dir(path)
    }

    fn log_path(dir: &Path) -> PathBuf {
        dir.join("events.jsonl")
    }

    fn config() -> model_loop::RunConfig {
        model_loop::RunConfig {
            model: providers::ModelRef::parse("mock/recorded").expect("the model label parses"),
            system_prompt: Some("SYSTEM-PREFIX".into()),
        }
    }

    fn open_host(dir: &Path) -> SessionHost {
        let mut host = SessionHost::open(
            &log_path(dir),
            dir,
            "mock/recorded",
            telos_agent::approvals::NamedMode::new(Some(
                telos_agent::types::ApprovalMode::Sovereign,
            )),
            telos_agent::types::Toolset::Coding,
            "ses_wire",
            None,
        )
        .expect("open a fresh record");
        // INTENT-W44: the helper is not the authority suite; name a current
        // deployment so the seam gate does not refuse the wire under test.
        // Gate refusals live in `seam_tests.rs`.
        let (deployment, authority) = telos_agent::host::stub_deployment(7, "agent-cmd-open");
        host.set_deployment(deployment, authority);
        host
    }

    fn reopen_host(dir: &Path) -> SessionHost {
        let mut host = SessionHost::reopen(
            &log_path(dir),
            dir,
            telos_agent::approvals::NamedMode::new(Some(
                telos_agent::types::ApprovalMode::Sovereign,
            )),
            telos_agent::types::Toolset::Coding,
            Box::new(telos_core::clock::OsClock::new()),
        )
        .expect("reopen the record for append");
        // INTENT-W44: the helper is not the authority suite; name a current
        // deployment so the seam gate does not refuse the continuation under
        // test. Gate refusals live in `seam_tests.rs`.
        let (deployment, authority) = telos_agent::host::stub_deployment(7, "agent-cmd-reopen");
        host.set_deployment(deployment, authority);
        host
    }

    /// A provider scripted by request ordinal that keeps every request, so a case
    /// asserts on the payload the loop actually built. Later requests fall through
    /// to `SCRIPT-EXHAUSTED`, so a slice that had to redo work still finishes.
    struct Scripted {
        requests: Vec<providers::TurnRequest>,
        script: Vec<providers::TurnResponse>,
    }

    impl Scripted {
        fn new(script: Vec<providers::TurnResponse>) -> Self {
            Self {
                requests: Vec::new(),
                script,
            }
        }

        fn request(&self, index: usize) -> &providers::TurnRequest {
            self.requests
                .get(index)
                .unwrap_or_else(|| panic!("the loop issued fewer than {} requests", index + 1))
        }
    }

    impl providers::ChatProvider for Scripted {
        fn stream_turn(
            &mut self,
            request: &providers::TurnRequest,
        ) -> Result<providers::TurnResponse, providers::retry::ProviderError> {
            self.requests.push(request.clone());
            let index = self.requests.len() - 1;
            Ok(self
                .script
                .get(index)
                .cloned()
                .unwrap_or_else(|| text("SCRIPT-EXHAUSTED")))
        }
    }

    fn text(content: &str) -> providers::TurnResponse {
        providers::TurnResponse {
            content: content.into(),
            finish: "stop".into(),
            ..providers::TurnResponse::default()
        }
    }

    fn calling(content: &str, call: ToolCall) -> providers::TurnResponse {
        providers::TurnResponse {
            content: content.into(),
            tool_calls: vec![call],
            finish: "tool_calls".into(),
            ..providers::TurnResponse::default()
        }
    }

    fn read_call(call_id: &str, path: &str) -> ToolCall {
        ToolCall {
            call_id: call_id.into(),
            name: "read".into(),
            args: serde_json::json!({ "paths": [path] }),
        }
    }

    fn write_call(call_id: &str, path: &str, content: &str) -> ToolCall {
        ToolCall {
            call_id: call_id.into(),
            name: "write".into(),
            args: serde_json::json!({ "path": path, "content": content }),
        }
    }

    fn texts(messages: &[providers::WireMessage]) -> String {
        messages
            .iter()
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Slice 1: `read` returns [`WIRE_FACT`], the reply names it, and the slice
    /// FINISHES. The host is dropped so the record is flushed for the next slice.
    fn slice_one(dir: &Path) {
        std::fs::write(dir.join("probe.txt"), format!("{WIRE_FACT}\n"))
            .expect("write the probe file");
        let mut host = open_host(dir);
        let mut provider = Scripted::new(vec![
            calling("READING", read_call(WIRE_READ, "probe.txt")),
            text(&format!("PROBE-SAYS {WIRE_FACT}")),
        ]);
        let done = model_loop::run_session(
            &mut host,
            &mut provider,
            TurnInput::User {
                text: "READ-THE-PROBE".into(),
            },
            &config(),
            &model_loop::LoopLimits::default(),
        )
        .expect("the discovery slice runs");
        assert_eq!(done.outcome, SessionOutcome::Complete);
    }

    /// Slice 1 plus [`FILLER_SLICES`] cheap slices plus one CENSORED slice: the
    /// fillers push the discovery out of the bounded prior-turn window, and slice 2
    /// spends its single model call settling `write#<WIRE_WRITE>` before the
    /// ceiling refuses the next request. The newest finished slice is therefore
    /// not `Complete` — which is what earns the continuation route over the resume
    /// route.
    fn censored_record(dir: &Path) {
        slice_one(dir);
        let mut host = reopen_host(dir);
        for index in 0..FILLER_SLICES {
            let mut provider = Scripted::new(vec![text(&format!("FILLER-{index}"))]);
            let filler = model_loop::run_session(
                &mut host,
                &mut provider,
                TurnInput::User {
                    text: format!("FILLER-PROMPT-{index}"),
                },
                &config(),
                &model_loop::LoopLimits {
                    max_model_calls: 1,
                    ..model_loop::LoopLimits::default()
                },
            )
            .expect("a filler slice runs");
            assert_eq!(filler.outcome, SessionOutcome::Complete);
        }
        let mut provider = Scripted::new(vec![calling(
            "WRITING",
            write_call(WIRE_WRITE, "answer.txt", WIRE_FACT),
        )]);
        let censored = model_loop::run_session(
            &mut host,
            &mut provider,
            TurnInput::User {
                text: "WRITE-THE-ANSWER".into(),
            },
            &config(),
            &model_loop::LoopLimits {
                max_model_calls: 1,
                ..model_loop::LoopLimits::default()
            },
        )
        .expect("the censored slice runs");
        assert_eq!(
            censored.outcome,
            SessionOutcome::Error,
            "the ceiling censors the slice rather than completing it"
        );
        assert_eq!(
            provider.requests.len(),
            1,
            "the ceiling refuses the second request; the loop does not retry it"
        );
    }

    /// A provider whose FIRST move is a function of the payload: a request that
    /// carries `fact` is answered with `carries`, one that does not with
    /// `missing`. The continuation cases use it so the outcome follows the carried
    /// state rather than the test's expectations. Later requests answer
    /// `SCRIPT-EXHAUSTED`, so a slice that had to redo work still finishes.
    struct Gated {
        requests: Vec<providers::TurnRequest>,
        fact: String,
        carries: providers::TurnResponse,
        missing: providers::TurnResponse,
    }

    impl providers::ChatProvider for Gated {
        fn stream_turn(
            &mut self,
            request: &providers::TurnRequest,
        ) -> Result<providers::TurnResponse, providers::retry::ProviderError> {
            self.requests.push(request.clone());
            if self.requests.len() == 1 {
                return Ok(if texts(&request.messages).contains(&self.fact) {
                    self.carries.clone()
                } else {
                    self.missing.clone()
                });
            }
            Ok(text("SCRIPT-EXHAUSTED"))
        }
    }

    /// The number of `ToolCallRequested` rows for `name` naming `path`, whether the
    /// tool takes it as `path` (`write`) or in `paths` (`read`).
    fn calls_to(events: &[telos_agent::types::Event], name: &str, path: &str) -> usize {
        events
            .iter()
            .filter(|event| match &event.kind {
                telos_agent::types::EventKind::ToolCallRequested(call) => {
                    call.name == name
                        && (call.args.get("path").and_then(|v| v.as_str()) == Some(path)
                            || call
                                .args
                                .get("paths")
                                .and_then(|v| v.as_array())
                                .is_some_and(|list| list.iter().any(|p| p.as_str() == Some(path))))
                }
                _ => false,
            })
            .count()
    }

    /// The named case. `-c` on a record whose newest slice was censored spends a
    /// grant and seeds `project_continuation`, so the request carries the standing
    /// task and every settled effect — including the ones the bounded prior-turn
    /// window has already discarded — and the slice completes without redoing a
    /// settled effect.
    #[test]
    fn a_continued_run_seeds_the_task_state_a_censored_slice_lost() {
        let dir = workdir("cont");
        censored_record(&dir.0);
        let record = verify_record(&log_path(&dir.0))
            .expect("the record verifies")
            .events;

        // Precondition, measured on the record: the plain prior-turn seed — what
        // the append seam took before this wiring — has discarded the discovery and
        // says only how many messages went.
        let plain = model_loop::project_prior_turns(&record).expect("project the prior turns");
        assert!(
            plain[0].content.starts_with("[compacted: "),
            "the fixture must over-run the bounded window, else nothing was discarded: {:?}",
            plain[0].content
        );
        assert!(
            !texts(&plain).contains(WIRE_FACT),
            "the bounded window dropped the discovered fact, which is the failure the \
             continuation repairs: {}",
            texts(&plain)
        );
        let seed = model_loop::project_continuation(&record).expect("project the continuation");

        let mut host = reopen_host(&dir.0);
        let mut provider = Gated {
            requests: Vec::new(),
            fact: WIRE_FACT.into(),
            carries: text(&format!("ANSWER {WIRE_FACT}")),
            // Without the carried state the model has not seen the fact, so it
            // settles the completed effect again, under the completed call's id.
            missing: calling("REDOING", write_call(WIRE_WRITE, "answer.txt", WIRE_FACT)),
        };
        let (outcome, _, _, _) = drive_continuation(
            &mut host,
            &config(),
            record.len() as u64,
            "CONTINUE-THE-LANE".into(),
            &mut provider,
        )
        .expect("the continuation slice runs");

        assert_eq!(outcome, SessionOutcome::Complete);
        assert_eq!(provider.requests.len(), 1, "no re-derivation is needed");
        // The seed the request carries IS the production projection of the record.
        assert_eq!(
            &provider.requests[0].messages[1..1 + seed.len()],
            &seed[..],
            "the continuation route must seed project_continuation"
        );
        let carried = texts(&provider.requests[0].messages);
        assert!(
            carried.contains("at the model-call ceiling"),
            "the seed names where the last slice stopped: {carried}"
        );
        assert!(
            carried.contains("task: WRITE-THE-ANSWER"),
            "the seed carries the censored slice's standing task: {carried}"
        );
        assert!(
            carried.contains(&format!("write#{WIRE_WRITE} ok")),
            "the seed names the effect the censored slice already settled: {carried}"
        );
        assert!(
            carried.contains(&format!("read#{WIRE_READ} ok")),
            "the seed carries the effect slice 1 settled, past the window's cut: {carried}"
        );
        drop(host);
        let after = verify_record(&log_path(&dir.0))
            .expect("the record verifies")
            .events;
        assert_eq!(
            calls_to(&after, "write", "answer.txt"),
            1,
            "the completed effect is settled once over the whole record"
        );
        assert_eq!(calls_to(&after, "read", "probe.txt"), 1);
    }

    /// The fresh/resume half. `-c` on a record whose newest slice FINISHED is a
    /// resume, not a continuation: no grant is issued, so the seed stays
    /// `project_prior_turns` — byte-for-byte what this path carried before the
    /// wiring — and the request carries no continuation block.
    #[test]
    fn a_resume_of_a_finished_slice_keeps_the_prior_turn_seed() {
        let dir = workdir("resume");
        slice_one(&dir.0);
        let record = verify_record(&log_path(&dir.0))
            .expect("the record verifies")
            .events;
        let plain = model_loop::project_prior_turns(&record).expect("project the prior turns");

        let mut host = reopen_host(&dir.0);
        let mut provider = Scripted::new(vec![text("RESUMED")]);
        let (outcome, _, _, _) = drive_continuation(
            &mut host,
            &config(),
            record.len() as u64,
            "GO-ON".into(),
            &mut provider,
        )
        .expect("the resume runs");

        assert_eq!(outcome, SessionOutcome::Complete);
        assert_eq!(
            &provider.request(0).messages[1..1 + plain.len()],
            &plain[..],
            "the resume route must keep seeding project_prior_turns"
        );
        assert!(
            !texts(&provider.request(0).messages).contains("[continuation:"),
            "a finished slice is a resume, not a continuation"
        );
    }

    /// A record that moved between the recovery verify and the append seam is
    /// refused before the claim and before any request: the write-ahead claim id
    /// is the verified event count, so a claim taken against a count the record
    /// no longer holds is a grant against work that was never authorised.
    #[test]
    fn a_record_that_moved_is_refused_before_any_request() {
        let dir = workdir("stale");
        censored_record(&dir.0);
        let verified = verify_record(&log_path(&dir.0))
            .expect("the record verifies")
            .events
            .len() as u64;
        // Another writer claims an input on the same record between the verify
        // and this run's append seam.
        drop(reopen_host(&dir.0).claim(
            verified,
            &TurnInput::User {
                text: "OTHER-WRITER".into(),
            },
        ));

        let mut host = reopen_host(&dir.0);
        let mut provider = Scripted::new(vec![text("UNREACHABLE")]);
        let refusal = drive_continuation(
            &mut host,
            &config(),
            verified,
            "CONTINUE-THE-LANE".into(),
            &mut provider,
        )
        .expect_err("a record that moved must be refused");
        assert_eq!(
            provider.requests.len(),
            0,
            "a moved record is refused before any model request"
        );
        assert!(
            format!("{refusal:#}").contains("the record moved"),
            "the refusal names the moved record: {refusal:#}"
        );
    }
}
