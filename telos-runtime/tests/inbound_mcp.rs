//! INTENT-MCP-W1-T1 — the inbound MCP surface, against the real process.
//!
//! `telos-runtime-mcp` is reached here through `CARGO_BIN_EXE_telos-runtime-mcp`, so the
//! framing, the catalog, the flags and the exit statuses are exercised over a
//! real pipe and a real child process — not a re-executed test harness and not a
//! mock of the loop (`telos-agent/src/bin/telos-mcp-fixture-server.rs:3-8`
//! states the same reason for the client-side fixture).
//!
//! **The control that matters here is the one that can fail.** The positive
//! assertion is that `tools/call intent_state` answers with the fixture's task
//! id and its lease generation, and the source-bound assertion beside it is
//! that the `events.jsonl` bytes are identical before and after the call. A read
//! tool that wrote would pass the first assertion and fail the second, so the
//! pair is the weight. The mutation that turns the second red — making
//! `intent_state` append a ledger row — is run against a throwaway copy of this
//! file's server, never the tree under test; the receipt records it.
//!
//! **What is deliberately absent.** `intent_run` and `intent_integrate` are not
//! tools here, and a test says so. `intent_return` IS a tool, but it is not a
//! tool this file tests: it writes, so its controls live in
//! `tests/inbound_mcp_return.rs` against a ledger seeded with a real `taken`
//! row. The forged-lease control that belongs to `intent_run` is reserved for
//! that wave and is not faked: with no such tool there is no launch to forge a
//! lease against.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use telos_agent::types::exit;
use serde_json::{json, Value};

/// A fixture fleet state with one approved task under lease generation 7.
const FIXTURE_STATE: &str = "\
[fleet]
target_active = 3
floor_active = 1
tick_ms = 15000
stale_after_secs = 900
refill = true

[[task]]
id = \"T-MINE\"
depends_on = []
owned_paths = [\"/tmp/intent-mcp-fixture/owned/T-MINE\"]
base_revision = \"abc1234\"
approved = true
state = \"leased\"
lease = 7
";

/// A second, unleased task, so a filtered read and an unfiltered read differ.
const FIXTURE_STATE_SECOND: &str = "\n\
[[task]]
id = \"T-OTHER\"
depends_on = [\"T-MINE\"]
owned_paths = [\"/tmp/intent-mcp-fixture/owned/T-OTHER\"]
base_revision = \"abc1234\"
approved = false
state = \"pending\"
lease = 0
";

/// A fleet task id that no fixture carries.
const UNKNOWN_TASK: &str = "T-NOT-A-TASK";

/// A port nothing listens on (`tcpmux`), so the `session.active` arm is a
/// deterministic refusal rather than a host-dependent one.
const CLOSED_SERVER: &str = "127.0.0.1:1";

/// One `fleet_task` row: the launch request `Ledger::request` appends.
fn fleet_task_row(task: &str, generation: u64) -> telos_agent::types::EventKind {
    telos_agent::types::EventKind::FleetTask(Box::new(telos_agent::types::FleetTaskEvent {
        task: task.to_string(),
        generation,
        paths: vec![format!("/tmp/intent-mcp-fixture/owned/{task}")],
        base_revision: "abc1234".to_string(),
    }))
}

struct Fixture {
    root: PathBuf,
    state: PathBuf,
    events: PathBuf,
}

impl Fixture {
    /// A temp directory holding the fixture state and a ledger carrying ONE
    /// `fleet_task` row for `T-MINE` generation 7.
    ///
    /// The row is not decoration. It is what gives the byte-identity control its
    /// weight: an earlier version of this fixture used an EMPTY ledger, and a
    /// mutation that swapped `EventLog::open` for the truncating
    /// `EventLog::create` left the file byte-identical (an empty file truncated
    /// is still empty) — so the headline control passed over a read that
    /// destroys the record. A ledger with content is what makes that mutation
    /// observable here and not only in the fold assertion. The row is written
    /// through [`telos_agent::eventlog::EventLog`] so the digest sidecar exists
    /// and `EventLog::open` verifies a record a real supervisor could have
    /// written.
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("intent-mcp-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("fixture root");
        let state = root.join("fleet.toml");
        let events = root.join("events.jsonl");
        std::fs::write(&state, format!("{FIXTURE_STATE}{FIXTURE_STATE_SECOND}")).expect("state");
        let mut log = telos_agent::eventlog::EventLog::create(&events).expect("ledger");
        log.append(fleet_task_row("T-MINE", 7)).expect("seed row");
        drop(log);
        Self {
            root,
            state,
            events,
        }
    }

    /// The same root with no ledger at all.
    fn without_ledger(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("intent-mcp-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("fixture root");
        let state = root.join("fleet.toml");
        let events = root.join("events.jsonl");
        std::fs::write(&state, format!("{FIXTURE_STATE}{FIXTURE_STATE_SECOND}")).expect("state");
        Self {
            root,
            state,
            events,
        }
    }

    /// Every file's bytes, for the identity comparison a read must preserve.
    fn digest(&self) -> Vec<(PathBuf, String)> {
        [self.state.clone(), self.events.clone()]
            .into_iter()
            .map(|path| {
                let sha = sha256_hex(&std::fs::read(&path).unwrap_or_default());
                (path, sha)
            })
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A running `telos-runtime-mcp` child with its pipes taken.
struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Server {
    /// Start with `args` and a scrubbed environment: the OpenCode credential and
    /// server are removed so a fixture read never depends on the host's
    /// `~/.config/opencode/service.json`.
    fn start(args: &[&str]) -> Self {
        Self::spawn(args, |_| {})
    }

    /// Start with `args` and then `configure` applied to the child, for the
    /// tests that must point `intent_launch` at a throwaway OpenCode rather than
    /// at whatever the host has running.
    fn spawn(args: &[&str], configure: impl FnOnce(&mut Command)) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_telos-runtime-mcp"));
        command
            .args(args)
            .env_remove("INTENT_OPENCODE_PASSWORD")
            .env_remove("INTENT_OPENCODE_SERVER")
            .env_remove("HOME")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        configure(&mut command);
        let mut child = command.spawn().expect("spawn telos-runtime-mcp");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        Self {
            child,
            stdin,
            stdout,
        }
    }

    /// Send one request and read the reply carrying the same id.
    fn call(&mut self, id: i64, method: &str, params: Value) -> Value {
        let request = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        writeln!(self.stdin, "{request}").expect("write request");
        self.stdin.flush().expect("flush request");
        loop {
            let mut line = String::new();
            let read = self.stdout.read_line(&mut line).expect("read reply");
            assert!(
                read > 0,
                "the server closed stdout before answering id {id}"
            );
            let value: Value = serde_json::from_str(line.trim()).expect("reply is JSON");
            if value.get("id").and_then(Value::as_i64) == Some(id) {
                return value;
            }
        }
    }

    /// `tools/call` and the `structuredContent` the tool answered with.
    fn call_tool(&mut self, id: i64, name: &str, arguments: Value) -> (Value, Value) {
        let reply = self.call(
            id,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        );
        let result = reply.get("result").cloned().expect("result");
        let structured = result
            .get("structuredContent")
            .cloned()
            .unwrap_or(Value::Null);
        (result, structured)
    }

    fn close(mut self) -> i32 {
        drop(self.stdin);
        let status = self.child.wait().expect("wait");
        status.code().unwrap_or(-1)
    }
}

/// sha256 of some bytes. Implemented here rather than pulled from `sha2`, which
/// is `telos-agent`'s dependency and not this crate's, so the control adds no
/// edge to the workspace.
fn sha256_hex(bytes: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut message = bytes.to_vec();
    let bits = (bytes.len() as u64) * 8;
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bits.to_be_bytes());
    for block in message.chunks(64) {
        let mut w = [0u32; 64];
        for (index, chunk) in block.chunks(4).enumerate() {
            w[index] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for index in 16..64 {
            let s0 = w[index - 15].rotate_right(7)
                ^ w[index - 15].rotate_right(18)
                ^ (w[index - 15] >> 3);
            let s1 = w[index - 2].rotate_right(17)
                ^ w[index - 2].rotate_right(19)
                ^ (w[index - 2] >> 10);
            w[index] = w[index - 16]
                .wrapping_add(s0)
                .wrapping_add(w[index - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[index])
                .wrapping_add(w[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(value);
        }
    }
    state.iter().map(|word| format!("{word:08x}")).collect()
}

// ---------------------------------------------------------------------------
// Test groups
// ---------------------------------------------------------------------------

// Each group below is a module of this one target, not a target of its own: a
// file under `tests/inbound_mcp/` that this crate root names with `#[path]` is
// compiled into this target, so `--test inbound_mcp` still runs every `#[test]`
// in all six files. `#[path]` is required because a module declared by a crate
// root resolves against the crate root's own directory (`tests/`), not against a
// directory named after the crate root; this is the wiring `host_snapshot.rs:29`
// and `inbound_mcp_decide.rs:55` already use for their fixture directories.
//
// The split exists for the 1200-line per-file cap (`scripts/gates.py` failure
// #12) and moved nothing else: the fixtures at the top of this file are shared
// unchanged, and each group reaches them through `use super::*`. Lines 1-306
// keep their original line numbers, so the citations
// `tests/inbound_mcp.rs:68` (`decide_fixture/mod.rs:63`) and
// `inbound_mcp.rs:84-96` (`inbound_mcp_return.rs:12`) still resolve.
#[path = "inbound_mcp/catalog.rs"]
mod catalog;
#[path = "inbound_mcp/launch.rs"]
mod launch;
#[path = "inbound_mcp/read.rs"]
mod read;
#[path = "inbound_mcp/state.rs"]
mod state;
