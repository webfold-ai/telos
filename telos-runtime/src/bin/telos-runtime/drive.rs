//! The `telos-runtime agent` drive: claim one input, run the loop to completion, then
//! project the run onto stdout in the requested format.
//!
//! Two output projections share one run:
//! - [`Format::Human`] is the frozen W01 T5 contract — stdout is EXACTLY the
//!   final assistant message plus one trailing newline, everything else on
//!   stderr.
//! - [`Format::Json`] replaces stdout with the record's own events, one JSON
//!   object per line in record order, and closes a non-zero run with exactly
//!   one `error` row.
//!
//! The stream is read back from the durable record rather than from a second
//! writer: every event line is flushed as it is appended, and the line is
//! `serde_json::to_string` of the same [`Event`], so a stdout row and the
//! `events.jsonl` line it mirrors are byte-identical and the two cannot drift.

use std::path::{Path, PathBuf};

use anyhow::Context;
use telos_agent::providers::ChatProvider;
use telos_agent::types::{Event, Toolset};
use telos_agent::{model_loop, providers, SessionHost};

/// How a run's stdout is projected.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Format {
    /// stdout is exactly the final assistant message (the frozen contract).
    #[default]
    Human,
    /// stdout is the record's events as NDJSON, one JSON object per line.
    Json,
}

impl Format {
    /// Resolve `--format`. The value is validated by [`parse_agent_args`], so an
    /// unrecognized name is a usage error there, not a silent `Human` here.
    pub fn parse(name: Option<&str>) -> Self {
        match name {
            Some("json") => Format::Json,
            _ => Format::Human,
        }
    }

    /// The stream this run projects onto stdout, or `None` when stdout is the
    /// frozen final message and must carry nothing else.
    pub fn stream(self, path: &Path, prior: usize) -> Option<Stream> {
        match self {
            Format::Human => None,
            Format::Json => Some(Stream {
                path: path.to_path_buf(),
                prior,
            }),
        }
    }
}

/// The terminal failure row's `type` tag. Deliberately NOT an
/// [`telos_agent::types::EventKind`] tag: a failure raised before the record
/// existed has no `seq` and no `v` to carry, and reusing `error_raised` would
/// claim a record line that was never written.
const ERROR_TAG: &str = "error";

/// One run's NDJSON stream, read from the durable record.
///
/// `prior` is the record's event count when this run opened it: `0` for a fresh
/// record, the recovered count for a `-c` continuation re-opened through
/// [`SessionHost::reopen`]. The stream therefore carries THIS run's rows, never
/// the turns a continuation inherited.
pub struct Stream {
    path: PathBuf,
    prior: usize,
}

impl Stream {
    /// Emit this run's rows, in record order. Returns an error when the record
    /// cannot be replayed — a stream that silently skipped rows would be
    /// indistinguishable from a short run.
    pub fn rows(&self) -> anyhow::Result<()> {
        for row in self.run_rows()? {
            print(&row)?;
        }
        Ok(())
    }

    /// Emit exactly one terminal `error` row. The run's own rows precede it, so
    /// a consumer reads the run up to the point it failed. The row is written
    /// on its own: a serialization failure of the diagnostic must not turn one
    /// failure into zero failures.
    /// Emit exactly ONE terminal `error` row, and nothing else: the run's own
    /// rows are [`Stream::rows`]' job, and a stream that emitted them twice
    /// would replay a run to a consumer. The row is written even if serializing
    /// it fails — one failure must not become zero.
    pub fn error(&self, message: &str) {
        let row = serde_json::json!({"type": ERROR_TAG, "message": message});
        if let Err(e) = print(&row) {
            eprintln!("telos-runtime: serialize error row: {e}");
        }
    }

    /// This run's rows: the record past `prior`, in the order the record has
    /// them. A record that cannot be replayed yields no rows rather than a
    /// guessed set.
    fn run_rows(&self) -> anyhow::Result<Vec<Event>> {
        let replayed = telos_agent::eventlog::replay(&self.path)
            .with_context(|| format!("replay {}", self.path.display()))?;
        Ok(replayed.events.into_iter().skip(self.prior).collect())
    }
}

/// One JSON object per line on stdout. Generic over the row type so an event
/// row is the record's own `serde_json::to_string(&Event)` — byte-identical to
/// the `events.jsonl` line it mirrors, not a re-serialized copy.
fn print(row: &impl serde::Serialize) -> anyhow::Result<()> {
    let line = serde_json::to_string(row).context("serialize event row")?;
    println!("{line}");
    Ok(())
}

/// The loop's per-run configuration. A model label the parser rejects falls back
/// to the recorded mock pair, so the run is a typed refusal at the provider
/// rather than a panic.
pub fn run_config(model_str: &str, work: &Path) -> model_loop::RunConfig {
    model_loop::RunConfig {
        model: providers::ModelRef::parse(model_str).unwrap_or_else(|_| providers::ModelRef {
            provider: "mock".into(),
            model: "recorded".into(),
        }),
        // The ONE assembler. A private copy of this text shipped here, a second
        // shipped in the MCP mirror, and a third literal lived in the test that
        // compared them - so the workspace layout, the directory roles and the
        // instruction ladder reached the model only through whichever copy
        // happened to be current. `prompt::system_prompt` is that text.
        system_prompt: Some(telos_agent::prompt::system_prompt(work)),
    }
}

/// Claim one input write-ahead, then drive the single loop to completion over
/// an already-open host. Every `telos-runtime agent` path — a fresh record, a continued
/// record — and the evaluation trial go through here, so there is one claim, one
/// SIGINT hook and one `run_session` call in this binary.
///
/// Returns `(outcome, final_message, turns, events_written)`. The claim
/// precedes the ack (`TurnStarted` appended by the loop): a crash after the
/// claim and before the ack leaves recoverable pending work rather than a lost
/// input (W04 T2). `ordinal` is 0 for a fresh record and the record's event
/// count for a continuation (`Continuation::ordinal`).
///
/// `prior` seeds the model's wire context with the record's earlier turns
/// ([`model_loop::project_prior_turns`]); a fresh record passes `&[]`, which
/// leaves the request payload byte-identical to the unseeded shape.
pub fn drive_turn<P: ChatProvider>(
    host: &mut SessionHost,
    config: &model_loop::RunConfig,
    ordinal: u64,
    prior: &[providers::WireMessage],
    prompt: String,
    provider: &mut P,
) -> anyhow::Result<(telos_agent::types::SessionOutcome, String, u64, usize)> {
    let input = telos_agent::types::TurnInput::User { text: prompt };
    host.claim(ordinal, &input).context("claim input")?;
    let cancel_handle = host.cancel_handle();
    let _sigint = signal_hook::flag::register(signal_hook::consts::SIGINT, cancel_handle);
    let result = model_loop::run_session_with_prior_turns(
        host,
        provider,
        input,
        config,
        &model_loop::LoopLimits::from_env(),
        &Default::default(),
        prior,
    )
    .context("run session")?;
    Ok((
        result.outcome,
        result.final_message,
        result.turns,
        host.events().len(),
    ))
}

/// Open a FRESH record for one input and drive it: [`SessionHost::open`]
/// truncates, writes `session_started`, and this is the path `telos-runtime agent`
/// (no `-c`) and `telos-runtime run --model` (one trial) take. The caller owns provider
/// construction, so the recorded-mock path is unchanged.
///
/// A continuation does not come through here — it opens the record with
/// [`SessionHost::reopen`] and calls [`drive_turn`] directly.
///
/// A caller that names no title uses this one; it records `title: None` and
/// writes the same bytes as before. A caller that does name one uses
/// [`drive_session_titled`], which is the same drive with the title carried
/// onto `session_started`.
// The session's identity, mode, input and provenance are all part of the
// contract; a parameter struct would only move the same fields one level down.
#[allow(clippy::too_many_arguments)]
pub fn drive_session<P: ChatProvider>(
    work: &Path,
    events_path: &Path,
    model_str: &str,
    mode: telos_agent::types::ApprovalMode,
    session_id: &str,
    prompt: String,
    provenance: Option<(String, String)>,
    evaluation: bool,
    provider: &mut P,
) -> anyhow::Result<(telos_agent::types::SessionOutcome, String, u64, usize)> {
    drive_session_titled(
        work,
        events_path,
        model_str,
        mode,
        session_id,
        None,
        prompt,
        provenance,
        evaluation,
        provider,
    )
}

/// [`drive_session`] with the `--title` label the operator named, recorded
/// verbatim on this run's `session_started` through
/// [`SessionHost::open_titled`]. `title` is `Option<String>` and is NOT
/// normalised: `Some("")` is an operator naming the empty string and records
/// `"title":""`, distinct from `None`, which omits the key. `None` is
/// `drive_session`'s exact behaviour.
///
/// A continuation cannot reach here: `-c` re-opens the record through
/// [`SessionHost::reopen`], which appends no second `session_started`, so
/// `agent_cmd` refuses `--title` beside `-c` rather than dropping it.
// The session's identity, title, mode, input and provenance are all part of the
// contract; a parameter struct would only move the same fields one level down.
#[allow(clippy::too_many_arguments)]
pub fn drive_session_titled<P: ChatProvider>(
    work: &Path,
    events_path: &Path,
    model_str: &str,
    mode: telos_agent::types::ApprovalMode,
    session_id: &str,
    title: Option<String>,
    prompt: String,
    provenance: Option<(String, String)>,
    evaluation: bool,
    provider: &mut P,
) -> anyhow::Result<(telos_agent::types::SessionOutcome, String, u64, usize)> {
    let mut host = SessionHost::open_titled(
        events_path,
        work,
        model_str,
        telos_agent::approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        session_id,
        title,
        provenance,
    )
    .context("open session")?;
    // INTENT-W43: the production route installs the controller-derived pair —
    // `DeploymentController::current`, the same route
    // `run_scripted_with_sandbox` uses — so `telos-runtime agent`, `telos-runtime run` and
    // `telos-runtime suite` all execute instead of recording a denial for want of a
    // current deployment. Cost: one read of the running executable's bytes plus
    // one SHA-256 over them, per fresh record (O(|exe|) bytes read, one hash);
    // `ContractIdentity::current` resolves the program component, so this is not
    // O(1) in the program size.
    let (deployment, authority) = telos_agent::host::DeploymentController::current()
        .context("derive the session's deployment authority")?;
    host.set_deployment(deployment, authority);
    // Every server the MCP layer declares is bound before the first model call,
    // so the wire array the provider receives already carries its tools and each
    // of them answers over its live session. A declared server that cannot be
    // connected fails this run here, named, instead of surfacing later as a
    // tool call that reaches no server. No layer, no servers, no output.
    for report in host
        .connect_mcp_configured_servers()
        .map_err(anyhow::Error::msg)
        .context("connect the MCP layer")?
    {
        eprintln!(
            "telos-runtime: mcp {} bound {} tool(s): {}",
            report.server,
            report.tools.len(),
            report.tools.join(", ")
        );
    }
    if evaluation {
        host.set_sandbox(telos_agent::tools::sandbox::SandboxPolicy::Evaluation);
    }
    // A fresh record owns no history: `&[]` keeps the request payload exactly
    // what it was before the prior-turn seed existed.
    drive_turn(
        &mut host,
        &run_config(model_str, work),
        0,
        &[],
        prompt,
        provider,
    )
}

/// The `--thinking` directive, appended verbatim to the user part. The wire
/// request carries no reasoning knob, so the flag is a stated instruction in
/// the prompt rather than a silent no-op.
const THINKING_DIRECTIVE: &str =
    "Reason before you answer: state the steps you took, then the result.";

/// The header line one `--file` attachment introduces, naming the path the
/// operator passed so the model can attribute the body it reads.
fn attachment_header(path: &Path) -> String {
    format!("--- attached file: {} ---", path.display())
}

/// Compose the text of the user part from the prompt, the `--file` attachments
/// and the `--thinking` directive, in that order: prompt, directive, then one
/// header-and-body block per attachment in the order the flags were given.
/// Exactly one `\n` separates the prompt, the directive and each block; a body
/// is otherwise verbatim, so a file that ends in a newline is followed by a
/// blank line before the next header.
///
/// An attachment that cannot be read as UTF-8 text is a bad argument, not a
/// failed run: the error names the flag and the path, and `telos-runtime agent` maps
/// it to `exit::USAGE` before any record exists. The cost is one read per
/// attachment plus the concatenation, both linear in the total attached size
/// (counted in bytes read and bytes copied once).
pub fn user_part_text(prompt: &str, files: &[PathBuf], thinking: bool) -> Result<String, String> {
    let mut text = String::from(prompt);
    if thinking {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(THINKING_DIRECTIVE);
    }
    for file in files {
        let body =
            std::fs::read_to_string(file).map_err(|e| format!("--file {}: {e}", file.display()))?;
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&attachment_header(file));
        text.push('\n');
        text.push_str(&body);
    }
    Ok(text)
}
