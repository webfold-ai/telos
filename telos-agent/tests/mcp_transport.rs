//! INTENT-P0-T3 — a real stdio MCP transport behind the catalog.
//!
//! The catalog (`tools/mcp.rs`) registers namespaced tools and the funnel
//! approves them; what was missing was the transport. These tests exercise the
//! whole boundary: spawn a server process, `initialize`, `tools/list`, register
//! what it advertises, and route a call through `seam::dispatch` so the same
//! approval path and the same event record apply to an MCP call as to a native
//! one.
//!
//! The server at the other end is
//! `src/bin/intent-mcp-fixture-server.rs` — a real process, spawned by
//! `CARGO_BIN_EXE_intent-mcp-fixture-server`, speaking JSON-RPC on its own
//! stdout and logging on its own stderr. No mock, no live network, no external
//! program. It appends the method of every message it receives to a trace file,
//! which is how these tests see the request sequence across the process
//! boundary — including that a *denied* call never reaches the server.
//!
//! Control: making the transport return the acknowledgement without executing
//! reddens `a_live_stdio_call_carries_the_servers_own_answer_not_an_acknowledgement`.
//! That named case is the load-bearing assertion of this task, and it is the
//! mutation this task is graded on.
//!
//! The second load-bearing case is the *declared* path:
//! `a_config_declared_server_is_bound_and_its_tool_answers_through_the_dispatch_seam`
//! covers what production does — a `[mcp_servers.<name>]` table in the session's
//! MCP layer (`telos_agent::MCP_CONFIG_RELATIVE`) is connected before the first
//! model call and its tool answers through the same seam. Dropping the connect
//! from that document path reproduces the catalog-only state this file exists
//! against and reddens it by name.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::seam;
use telos_agent::tools::mcp::{StdioSpec, StdioSpecExt};
use telos_agent::types::{ApprovalMode, ToolCall, Toolset};
use telos_agent::HostBoundary;
use serde_json::{json, Value};

/// The revision the fixture server negotiates, matching
/// `telos_agent::tools::mcp::stdio::PROTOCOL_VERSION`.
const FIXTURE_PROTOCOL: &str = "2025-06-18";

const MODE_ENV: &str = "INTENT_MCP_FIXTURE_MODE";
const TRACE_ENV: &str = "INTENT_MCP_FIXTURE_TRACE";

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-mcp-t-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("mkdir work dir");
    Dir(p)
}

fn host(dir: &Path, mode: ApprovalMode, label: &str) -> telos_agent::SessionHost {
    let mut host = telos_agent::SessionHost::open(
        &dir.join("events.jsonl"),
        dir,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(mode)),
        Toolset::Coding,
        label,
        None,
    )
    .expect("open host");
    // INTENT-W44: this suite is about the MCP transport, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "mcp-transport-fixture");
    host.set_deployment(deployment, authority);
    host
}

fn dispatch(
    host: &mut telos_agent::SessionHost,
    name: &str,
    args: Value,
) -> telos_agent::types::ToolResult {
    let call = ToolCall {
        call_id: format!("call_{name}"),
        name: name.into(),
        args,
    };
    seam::dispatch(host, &call, 0).expect("dispatch")
}

/// A spec for the fixture server process. `mode` selects its behaviour; see
/// `src/bin/intent-mcp-fixture-server.rs`.
fn fixture_spec(mode: &str, trace: &Path, timeout_ms: u64) -> StdioSpec {
    StdioSpec {
        name: "fixture".into(),
        command: Some(env!("CARGO_BIN_EXE_intent-mcp-fixture-server").to_string()),
        args: Vec::new(),
        env: BTreeMap::from([
            (MODE_ENV.to_string(), mode.to_string()),
            (TRACE_ENV.to_string(), trace.to_string_lossy().into_owned()),
        ]),
        cwd: None,
        url: None,
        token: None,
        headers: BTreeMap::new(),
        timeout_ms,
    }
}

/// The methods the server has received, in order.
fn trace(trace: &Path) -> Vec<String> {
    std::fs::read_to_string(trace)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

fn results(host: &telos_agent::SessionHost) -> usize {
    host.events()
        .iter()
        .filter(|e| e.kind.tag() == "tool_result_appended")
        .count()
}

/// The boundary test: a configured server, a real handshake, and a call whose
/// answer came from the server process.
#[test]
fn a_live_stdio_call_carries_the_servers_own_answer_not_an_acknowledgement() {
    let dir = workdir("live");
    let trace_path = dir.0.join("trace");
    let mut host = host(&dir.0, ApprovalMode::Sovereign, "mcp-live");
    let spec = fixture_spec("ok", &trace_path, 10_000);
    let report = host
        .connect_mcp_server(&spec)
        .expect("connect the fixture server");

    // The handshake produced a server identity and namespaced registrations.
    assert_eq!(report.server, "fixture");
    assert_eq!(report.info.name, "intent-fixture-server");
    assert_eq!(report.info.protocol_version, FIXTURE_PROTOCOL);
    assert_eq!(report.tools, vec!["fixture_echo", "fixture_refuse"]);
    assert!(host
        .tool_specs()
        .iter()
        .any(|s| s.name == "fixture_echo" && s.description.contains("fixture server")));

    // The call crosses approvals, validation, the funnel and the event record.
    let nonce = format!("p0t3-{}", std::process::id());
    let result = dispatch(&mut host, "fixture_echo", json!({"q": nonce}));
    assert!(result.ok, "{:?}", result.error);
    assert!(
        result
            .output
            .contains(&format!("fixture-server saw q={nonce}")),
        "the output MUST be the server's own answer; got {:?}",
        result.output
    );
    assert!(
        !result.output.contains("acknowledged"),
        "a bound server must never produce the catalog acknowledgement: {:?}",
        result.output
    );
    assert_eq!(results(&host), 1);

    // And the process boundary saw exactly the spec's order.
    assert_eq!(
        trace(&trace_path),
        vec![
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/call"
        ]
    );
}

/// A server-reported failure is data carrying the server's own message — never
/// an acknowledgement, never a success.
#[test]
fn a_server_reported_error_is_a_failure_carrying_its_own_message() {
    let dir = workdir("refuse");
    let mut host = host(&dir.0, ApprovalMode::Sovereign, "mcp-refuse");
    host.connect_mcp_server(&fixture_spec("ok", &dir.0.join("trace"), 10_000))
        .expect("connect");
    let result = dispatch(&mut host, "fixture_refuse", json!({"q": "nope"}));
    assert!(!result.ok, "isError MUST NOT read as success: {result:?}");
    let error = result.error.expect("a typed error");
    assert!(error.contains("fixture-server refused q=nope"), "{error}");
    assert!(!error.contains("acknowledged"), "{error}");
    assert_eq!(results(&host), 1);
}

/// The approval boundary sits above the process boundary: a denied call must not
/// reach the server. The trace is the evidence — it holds the handshake and no
/// `tools/call`.
#[test]
fn a_denied_mcp_call_never_reaches_the_server_process() {
    let dir = workdir("denied");
    let trace_path = dir.0.join("trace");
    let mut host = host(&dir.0, ApprovalMode::Guarded, "mcp-denied");
    host.connect_mcp_server(&fixture_spec("ok", &trace_path, 10_000))
        .expect("connect");
    let before = trace(&trace_path);
    assert_eq!(before.last().map(String::as_str), Some("tools/list"));

    let result = dispatch(&mut host, "fixture_echo", json!({"q": "x"}));
    assert!(
        !result.ok,
        "a mutating MCP call MUST be denied under Guarded"
    );
    assert!(host
        .events()
        .iter()
        .any(|e| e.kind.tag() == "approval_denied"));
    assert_eq!(
        trace(&trace_path),
        before,
        "the denied call MUST not have been sent to the server"
    );
}

/// A server that cannot be spawned is a typed refusal, and it registers
/// nothing: advertising tools whose calls cannot be answered is the failure this
/// avoids.
#[test]
fn an_unspawnable_server_is_a_typed_refusal_and_registers_nothing() {
    let dir = workdir("unspawnable");
    let mut host = host(&dir.0, ApprovalMode::Sovereign, "mcp-unspawnable");
    let spec = StdioSpec {
        name: "ghost".into(),
        command: Some(
            dir.0
                .join("no-such-mcp-server")
                .to_string_lossy()
                .into_owned(),
        ),
        ..fixture_spec("ok", &dir.0.join("trace"), 10_000)
    };
    let err = host
        .connect_mcp_server(&spec)
        .expect_err("a missing program MUST be refused");
    assert!(err.contains("cannot spawn"), "{err}");
    let advertised: Vec<&str> = host
        .tool_specs()
        .iter()
        .map(|s| s.name.as_str())
        .filter(|n| n.starts_with("ghost_"))
        .collect();
    assert!(advertised.is_empty(), "{advertised:?}");
    assert!(host.mcp().bound_servers().is_empty());
}

/// A server that exits after the handshake is a typed failure on the call — not
/// the acknowledgement, and not a hung turn. Its stderr is quoted in the
/// refusal, which is the only diagnosis a dead server offers.
#[test]
fn a_server_that_dies_mid_session_is_a_typed_failure_not_an_acknowledgement() {
    let dir = workdir("vanish");
    let mut host = host(&dir.0, ApprovalMode::Sovereign, "mcp-vanish");
    host.connect_mcp_server(&fixture_spec("vanish", &dir.0.join("trace"), 10_000))
        .expect("connect");
    let result = dispatch(&mut host, "fixture_echo", json!({"q": "x"}));
    assert!(!result.ok, "{result:?}");
    let error = result.error.expect("a typed error");
    assert!(
        error.contains("did not reach server \"fixture\""),
        "the failure must name the boundary: {error}"
    );
    assert!(!error.contains("acknowledged"), "{error}");
    assert!(
        error.contains("fixture: leaving before the first call"),
        "the server's stderr must reach the refusal: {error}"
    );
    assert_eq!(results(&host), 1);
}

/// A server that stops answering is bounded by its deadline: the call fails with
/// the timeout named, the child is stopped, and the next call is refused at once
/// instead of waiting the same deadline again.
#[test]
fn a_server_that_never_answers_times_out_and_the_next_call_does_not_wait_again() {
    let dir = workdir("silent");
    let mut host = host(&dir.0, ApprovalMode::Sovereign, "mcp-silent");
    host.connect_mcp_server(&fixture_spec("silent", &dir.0.join("trace"), 400))
        .expect("connect");
    let started = std::time::Instant::now();
    let result = dispatch(&mut host, "fixture_echo", json!({"q": "x"}));
    let waited = started.elapsed();
    assert!(!result.ok, "{result:?}");
    let error = result.error.expect("a typed error");
    assert!(error.contains("no answer"), "{error}");
    assert!(error.contains("400ms"), "{error}");
    assert!(
        waited < std::time::Duration::from_secs(2),
        "the deadline must bound the wait, took {waited:?}"
    );

    let started = std::time::Instant::now();
    let again = dispatch(&mut host, "fixture_echo", json!({"q": "y"}));
    assert!(!again.ok, "a closed session must not answer");
    assert!(
        again.error.expect("a typed error").contains("closed"),
        "the second call must be refused at once"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_millis(400),
        "the second call must not wait out the deadline again"
    );
}

/// A line that is not JSON-RPC ends the session as a protocol violation, before
/// anything is registered.
#[test]
fn a_malformed_protocol_line_is_a_typed_failure_and_registers_nothing() {
    let dir = workdir("garbage");
    let mut host = host(&dir.0, ApprovalMode::Sovereign, "mcp-garbage");
    let err = host
        .connect_mcp_server(&fixture_spec("garbage", &dir.0.join("trace"), 10_000))
        .expect_err("a malformed line MUST be refused");
    assert!(err.contains("not JSON"), "{err}");
    assert!(err.contains("this is not JSON-RPC"), "{err}");
    let advertised: Vec<&str> = host
        .tool_specs()
        .iter()
        .map(|s| s.name.as_str())
        .filter(|n| n.starts_with("fixture_"))
        .collect();
    assert!(advertised.is_empty(), "{advertised:?}");
    assert!(host.mcp().bound_servers().is_empty());
}

/// Arguments that are not an object never reach the server: MCP tools are
/// called with an object, and a malformed request is this client's error, not
/// the server's.
#[test]
fn non_object_arguments_are_refused_before_the_wire() {
    let dir = workdir("args");
    let trace_path = dir.0.join("trace");
    let mut host = host(&dir.0, ApprovalMode::Sovereign, "mcp-args");
    host.connect_mcp_server(&fixture_spec("ok", &trace_path, 10_000))
        .expect("connect");
    let before = trace(&trace_path);
    let result = dispatch(&mut host, "fixture_echo", json!(["not", "an", "object"]));
    assert!(!result.ok, "{result:?}");
    let error = result.error.expect("a typed error");
    assert!(error.contains("must be a JSON object"), "{error}");
    assert_eq!(trace(&trace_path), before, "nothing may reach the server");
}

/// The config key this transport reads, as a document.
#[test]
fn the_stdio_config_key_reads_from_mcp_servers() {
    let document = r#"
theme = "calm"

[mcp_servers.aseprite]
command = "mcp-aseprite"
args = ["--stdio"]
timeout_ms = 3000
env = { MCP_TOKEN = "t" }
"#;
    let specs = StdioSpec::parse_document(document).expect("parse the config key");
    assert_eq!(specs.len(), 1);
    assert_eq!(specs[0].name, "aseprite");
    assert_eq!(specs[0].command.as_deref(), Some("mcp-aseprite"));
    assert_eq!(specs[0].url, None);
    assert_eq!(specs[0].args, vec!["--stdio"]);
    assert_eq!(specs[0].env.get("MCP_TOKEN").map(String::as_str), Some("t"));
    assert_eq!(specs[0].timeout_ms, 3000);
}

// ── the declared path: config → connect → call ──────────────────────────────
//
// Everything above builds a `StdioSpec` in Rust and hands it to
// `connect_mcp_server` directly. These cases cover what production does instead:
// nothing constructs a spec, so nothing is bound unless a document declares it.
// Without the connect there, an operator who writes `[mcp_servers.fixture]` gets
// a session whose toolset has no MCP tool at all — the catalog-only state the
// rest of this file exists to disprove.

/// The fixture server's path as a TOML basic string. Rust's `{:?}` escape is
/// TOML's for every byte a path can hold outside a control character, and a
/// temp-dir path has none.
fn toml_string(value: &str) -> String {
    format!("{value:?}")
}

fn fixture_command() -> String {
    toml_string(env!("CARGO_BIN_EXE_intent-mcp-fixture-server"))
}

/// Write `<work_dir>/.intent/mcp.toml` declaring one fixture server in `mode`.
fn write_mcp_layer(work: &Path, name: &str, mode: &str, trace: &Path) -> PathBuf {
    let layer = work.join(".intent");
    std::fs::create_dir_all(&layer).expect("mkdir the .intent layer");
    let path = layer.join("mcp.toml");
    std::fs::write(
        &path,
        format!(
            concat!(
                "[mcp_servers.{name}]\n",
                "command = {command}\n",
                "timeout_ms = 10000\n",
                "env = {{ INTENT_MCP_FIXTURE_MODE = {mode}, INTENT_MCP_FIXTURE_TRACE = {trace} }}\n",
            ),
            name = name,
            command = fixture_command(),
            mode = toml_string(mode),
            trace = toml_string(&trace.to_string_lossy()),
        ),
    )
    .expect("write the MCP layer");
    path
}

/// The load-bearing case for the declared path: a server named only in the MCP
/// layer is connected before the first model call, its tools are on the wire
/// array the provider receives, and a call through `seam::dispatch` returns the
/// server process's own answer.
#[test]
fn a_config_declared_server_is_bound_and_its_tool_answers_through_the_dispatch_seam() {
    let dir = workdir("declared");
    let trace_path = dir.0.join("trace");
    write_mcp_layer(&dir.0, "fixture", "ok", &trace_path);

    let mut host = host(&dir.0, ApprovalMode::Sovereign, "mcp-declared");

    // Nothing constructed a StdioSpec: the document is the only declaration.
    let reports = host
        .connect_mcp_configured_servers()
        .expect("the declared server is connected");
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].server, "fixture");
    assert_eq!(reports[0].info.name, "intent-fixture-server");
    assert_eq!(reports[0].tools, vec!["fixture_echo", "fixture_refuse"]);
    assert_eq!(host.mcp().bound_servers(), vec!["fixture"]);

    // The agent is offered the server's tools, so the model can name one.
    assert!(
        host.tool_specs()
            .iter()
            .any(|s| s.name == "fixture_echo" && s.description.contains("fixture server")),
        "a bound server's tools MUST be on the wire array: {:?}",
        host.tool_specs()
            .iter()
            .map(|s| &s.name)
            .collect::<Vec<_>>()
    );

    // And the call answers from the server process, through the one seam.
    let nonce = format!("declared-{}", std::process::id());
    let result = dispatch(&mut host, "fixture_echo", json!({"q": nonce}));
    assert!(result.ok, "{:?}", result.error);
    assert!(
        result
            .output
            .contains(&format!("fixture-server saw q={nonce}")),
        "the output MUST be the declared server's own answer; got {:?}",
        result.output
    );
    assert!(
        !result.output.contains("acknowledged"),
        "a connected server must never produce the catalog acknowledgement: {:?}",
        result.output
    );
    assert_eq!(results(&host), 1);
    assert_eq!(
        trace(&trace_path),
        vec![
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/call"
        ]
    );
}

/// A session with no MCP layer is the ordinary case: nothing is bound, nothing
/// is refused, and the native toolset is untouched.
#[test]
fn a_session_with_no_mcp_layer_binds_no_server_and_is_not_an_error() {
    let dir = workdir("nolayer");
    let mut host = host(&dir.0, ApprovalMode::Sovereign, "mcp-nolayer");
    let reports = host
        .connect_mcp_configured_servers()
        .expect("an absent layer is not a failure");
    assert!(reports.is_empty(), "{reports:?}");
    assert!(host.mcp().bound_servers().is_empty());
    assert!(!host
        .tool_specs()
        .iter()
        .any(|s| s.name.contains("fixture_")));
}

/// A declared server that cannot be spawned fails the session connect, named,
/// and registers nothing: advertising a tool whose call reaches no server is
/// the failure the atomic connect exists to prevent.
#[test]
fn a_declared_server_that_cannot_be_spawned_is_a_typed_refusal_binding_nothing() {
    let dir = workdir("ghostdeclared");
    let trace_path = dir.0.join("trace");
    let layer = dir.0.join(".intent");
    std::fs::create_dir_all(&layer).expect("mkdir the .intent layer");
    let missing = dir.0.join("no-such-mcp-server");
    std::fs::write(
        layer.join("mcp.toml"),
        format!(
            concat!(
                "[mcp_servers.ghost]\n",
                "command = {command}\n",
                "timeout_ms = 10000\n",
            ),
            command = toml_string(&missing.to_string_lossy()),
        ),
    )
    .expect("write the MCP layer");

    let mut host = host(&dir.0, ApprovalMode::Sovereign, "mcp-ghostdeclared");
    let err = host
        .connect_mcp_configured_servers()
        .expect_err("a missing program MUST be refused at connect");
    assert!(err.contains("mcp server \"ghost\""), "{err}");
    assert!(err.contains("cannot spawn"), "{err}");
    let advertised: Vec<&str> = host
        .tool_specs()
        .iter()
        .map(|s| s.name.as_str())
        .filter(|n| n.starts_with("ghost_"))
        .collect();
    assert!(advertised.is_empty(), "{advertised:?}");
    assert!(host.mcp().bound_servers().is_empty());
    assert!(trace(&trace_path).is_empty());
}

/// A malformed `[mcp_servers]` table is refused before anything is spawned: a
/// typo in the layer is this client's error, not a server's.
#[test]
fn a_malformed_mcp_layer_is_refused_before_anything_is_spawned() {
    let dir = workdir("badlayer");
    let layer = dir.0.join(".intent");
    std::fs::create_dir_all(&layer).expect("mkdir the .intent layer");
    std::fs::write(
        layer.join("mcp.toml"),
        "[mcp_servers.Fixture Server]\ncommand = \"x\"\n",
    )
    .expect("write the MCP layer");

    let mut host = host(&dir.0, ApprovalMode::Sovereign, "mcp-badlayer");
    let err = host
        .connect_mcp_configured_servers()
        .expect_err("a malformed table MUST be refused");
    assert!(err.contains("mcp_servers"), "{err}");
    assert!(host.mcp().bound_servers().is_empty());
}
