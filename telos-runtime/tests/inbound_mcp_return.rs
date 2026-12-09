//! INTENT-MCP-W2-T1 — `intent_return`, the first write on the inbound MCP
//! surface, against the real process.
//!
//! Reached through `CARGO_BIN_EXE_telos-runtime-mcp` and a real pipe, for the same
//! reason `tests/inbound_mcp.rs` uses it: the framing, the flags and the exit
//! statuses are properties of the process, not of a re-executed harness.
//!
//! **The fixture seeds a real `taken` row, and the pre-condition says so.** The
//! wave-1 receipt records the lesson: that slice's headline byte-identity
//! control passed over a read that destroyed the record, because the fixture's
//! ledger was empty and an empty file truncated is still empty
//! (`inbound_mcp.rs:84-96`). Here the hazard is the mirror image — a fixture
//! with no `taken` row makes every success path vacuous and makes the
//! no-taken-row refusal the only thing that can fire. So:
//!
//! - [`Fixture::requested`] seeds `Ledger::request` and **no** outcome. It is
//!   the "cut before the launch's outcome" shape, and it is the refusal fixture.
//! - [`Fixture::taken`] seeds `Ledger::request` **and** [`Ledger::taken`] with a
//!   session, written through the real `Ledger` API so the digest sidecar
//!   exists and `EventLog::open` verifies a record a supervisor could have
//!   written. It is the success fixture.
//!
//! Every control that compares bytes asserts the ledger is **non-empty** before
//! it compares, so no control in this file is void on an empty ledger.
//!
//! **What is duplicated from `tests/inbound_mcp.rs` and why.** The `Server` and
//! `Fixture` harness below is a near-copy of that file's. Integration test
//! binaries cannot share code without a `mod`, and moving wave-1's harness into
//! one would make this wave's diff a rewrite of the slice that owns it — a
//! reviewer diffing W1→W2 would see the harness move rather than see the two
//! catalog assertions change. `sha256_hex` is deliberately *not* copied: byte
//! equality is the stronger assertion and the digest is computed by the shell
//! into the receipt.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use telos_agent::eventlog::EventLog;
use telos_agent::types::{EventKind, FleetTaskEvent};
use telos_runtime::fleet::{BlockerCause, LaunchRequest};
use telos_runtime::fleet_ledger::{fold_ledger, Ledger};
use serde_json::{json, Value};

/// The receipt path a successful return stores. Non-existent on disk: a
/// receipt row names a path, and no code here reads through it.
const RECEIPT: &str = "/tmp/intent-mcp-return-fixture/receipts/T-MINE.md";

/// The session the seeded `taken` row names, so the answer's task↔session
/// correlation has a value to carry and the test can assert it was *reported*
/// rather than accepted from the caller.
const SEED_SESSION: &str = "ses_seed_0001";

/// A task id no fixture carries.
const UNKNOWN_TASK: &str = "T-NOT-A-TASK";

/// One approved task under lease generation 7, plus a second unleased one.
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
owned_paths = [\"/tmp/intent-mcp-return-fixture/owned/T-MINE\"]
base_revision = \"abc1234\"
approved = true
state = \"leased\"
lease = 7

[[task]]
id = \"T-OTHER\"
depends_on = [\"T-MINE\"]
owned_paths = [\"/tmp/intent-mcp-return-fixture/owned/T-OTHER\"]
base_revision = \"abc1234\"
approved = false
state = \"pending\"
lease = 0
";

fn fleet_task_row(task: &str, generation: u64) -> EventKind {
    EventKind::FleetTask(Box::new(FleetTaskEvent {
        task: task.to_string(),
        generation,
        paths: vec![format!("/tmp/intent-mcp-return-fixture/owned/{task}")],
        base_revision: "abc1234".to_string(),
    }))
}

struct Fixture {
    root: PathBuf,
    state: PathBuf,
    events: PathBuf,
}

impl Fixture {
    /// `fleet_task` only: a launch request whose outcome row is missing, which
    /// `fold_ledger` reports in `open`. The refusal fixture.
    fn requested(tag: &str) -> Self {
        Self::build(tag, vec![fleet_task_row("T-MINE", 7)])
    }

    /// `fleet_task` **and** `Ledger::taken`, through the real ledger API. The
    /// success fixture: `fold_ledger` reads this record with `taken: true` and
    /// no `receipt`, which is exactly the precondition a return needs and
    /// exactly the state a real `telos-runtime fleet tick` leaves behind
    /// (`tick.rs:734,747`).
    fn taken(tag: &str) -> Self {
        let root = Self::root_for(tag);
        let state = root.join("fleet.toml");
        let events = root.join("events.jsonl");
        std::fs::write(&state, FIXTURE_STATE).expect("state");
        let mut log = EventLog::create(&events).expect("ledger");
        {
            let mut ledger = Ledger::new(&mut log);
            ledger
                .request(&LaunchRequest {
                    task: "T-MINE".to_string(),
                    generation: 7,
                    paths: vec![PathBuf::from("/tmp/intent-mcp-return-fixture/owned/T-MINE")],
                    base_revision: "abc1234".to_string(),
                })
                .expect("seed request row");
            ledger
                .taken("T-MINE", 7, Some(SEED_SESSION))
                .expect("seed taken row");
        }
        Self {
            root,
            state,
            events,
        }
    }

    /// A state file and **no** ledger at all.
    fn without_ledger(tag: &str) -> Self {
        let root = Self::root_for(tag);
        let state = root.join("fleet.toml");
        let events = root.join("events.jsonl");
        std::fs::write(&state, FIXTURE_STATE).expect("state");
        Self {
            root,
            state,
            events,
        }
    }

    /// `fleet_task` plus a `refused` outcome, so the refusal message has a
    /// closed-set cause to name rather than "nothing happened".
    ///
    /// The request row is not optional here: `fold_ledger` treats a
    /// `fleet_lease` with no prior `fleet_task` row as malformed and records no
    /// task at all (`fleet_ledger.rs:294-302`), so an outcome row alone would
    /// leave the tool with nothing to refuse about. The same is true of every
    /// fixture here, and it is why the seeding goes through the two real writers
    /// in the order `tick_with_ledger` writes them (`tick.rs:734,747,774`).
    fn refused(tag: &str) -> Self {
        let root = Self::root_for(tag);
        let state = root.join("fleet.toml");
        let events = root.join("events.jsonl");
        std::fs::write(&state, FIXTURE_STATE).expect("state");
        let mut log = EventLog::create(&events).expect("ledger");
        log.append(fleet_task_row("T-MINE", 7))
            .expect("request row");
        {
            let mut ledger = Ledger::new(&mut log);
            ledger
                .refused(
                    "T-MINE",
                    7,
                    &BlockerCause::LeaseConflict,
                    "T-MINE is leased to another writer",
                )
                .expect("seed refused row");
        }
        Self {
            root,
            state,
            events,
        }
    }

    fn root_for(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("intent-return-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("fixture root");
        root
    }

    fn build(tag: &str, seed: Vec<EventKind>) -> Self {
        let root = Self::root_for(tag);
        let state = root.join("fleet.toml");
        let events = root.join("events.jsonl");
        std::fs::write(&state, FIXTURE_STATE).expect("state");
        let mut log = EventLog::create(&events).expect("ledger");
        for kind in &seed {
            log.append(kind.clone()).expect("seed row");
        }
        drop(log);
        Self {
            root,
            state,
            events,
        }
    }

    /// The ledger's bytes, or `None` when the file is absent. `None` is
    /// distinct from `Some(vec![])` on purpose: "absent" and "present and empty"
    /// are different facts and one control below turns on the difference.
    fn bytes(&self) -> Option<Vec<u8>> {
        std::fs::read(&self.events).ok()
    }

    /// The ledger's exact bytes as a string, for the before/after identity
    /// assertion. Panics if the file is absent: every caller seeds a ledger,
    /// and a control that silently compared `None` to `None` would be void.
    fn ledger_bytes(&self) -> String {
        String::from_utf8(self.bytes().expect("the fixture seeds a ledger")).expect("utf-8 ledger")
    }

    /// How many rows of `kind` the ledger holds on disk, counted from the raw
    /// lines. `EventKind` is `#[serde(tag = "type", rename_all = "snake_case")]`
    /// (`types.rs:609-611`), so a row names its kind as `"type":"<kind>"`.
    fn rows_on_disk(&self, kind: &str) -> usize {
        let needle = format!("\"type\":\"{kind}\"");
        self.ledger_bytes()
            .lines()
            .filter(|line| line.contains(&needle))
            .count()
    }

    /// Every row on disk, of any kind. The tool's `rows_before` counts all of
    /// them, and a fixture seeded through `EventLog` also carries the run's
    /// `clock_anchor` (`eventlog.rs:151-162`), so counting only fleet rows here
    /// would under-count by one.
    fn total_rows(&self) -> usize {
        self.ledger_bytes()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .count()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A running `telos-runtime-mcp` child with its pipes taken. The OpenCode credential
/// and server are removed so no fixture read reaches the host's config.
struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Server {
    fn start(args: &[&str]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_telos-runtime-mcp"));
        command
            .args(args)
            .env_remove("INTENT_OPENCODE_PASSWORD")
            .env_remove("INTENT_OPENCODE_SERVER")
            .env_remove("HOME")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().expect("spawn telos-runtime-mcp");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        Self {
            child,
            stdin,
            stdout,
        }
    }

    /// Start against a fixture's `--state`, with sessions off.
    fn for_fixture(fixture: &Fixture) -> Self {
        let state = fixture.state.display().to_string();
        Self::start(&["--state", &state, "--no-sessions"])
    }

    fn call(&mut self, id: i64, method: &str, params: Value) -> Value {
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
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

    /// `tools/call`, returning the result member and the `structuredContent`
    /// the tool answered with. A refusal carries no `structuredContent`, so the
    /// caller gets `Value::Null` there.
    fn call_tool(&mut self, id: i64, name: &str, arguments: Value) -> (Value, Value) {
        let reply = self.call(
            id,
            "tools/call",
            json!({"name": name, "arguments": arguments}),
        );
        let result = reply.get("result").cloned().expect("result member");
        let structured = result
            .get("structuredContent")
            .cloned()
            .unwrap_or(Value::Null);
        (result, structured)
    }

    /// `intent_return` with `task` and `receipt`. The third element is the
    /// answer's text, refusal or not; whether it was a refusal is
    /// `result["isError"]`, asserted by each control that cares.
    fn return_task(&mut self, id: i64, task: &str, receipt: &str) -> (Value, Value, String) {
        let (result, structured) = self.call_tool(
            id,
            "intent_return",
            json!({ "task": task, "receipt": receipt }),
        );
        let text = text_of(&result);
        (result, structured, text)
    }

    fn close(mut self) -> i32 {
        drop(self.stdin);
        let status = self.child.wait().expect("wait");
        status.code().unwrap_or(-1)
    }
}

/// The answer's `text` content member, refusal or not. A success carries the
/// pretty-printed answer; a refusal carries the sentence.
fn text_of(result: &Value) -> String {
    result["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

/// The refusal sentence, with `isError` asserted first. Only for controls that
/// require a refusal, so that a success reaching one of them fails as loudly as
/// a missing sentence would.
fn refusal_text(result: &Value) -> String {
    assert_eq!(
        result["isError"],
        json!(true),
        "expected a refusal, got: {result}"
    );
    text_of(result)
}

/// Every ledger refusal starts with this: `StateError::Ledger`'s `Display`
/// prefix (`fleet.rs:271`) followed by the row kind. Asserting it is what makes
/// "the ledger's exact error" a checked string rather than a resemblance.
const LEDGER_ERROR_PREFIX: &str = "fleet ledger: fleet_receipt: ";

// ---------------------------------------------------------------------------
// Control 1 — the append rule. A return may only follow a taken row.
// ---------------------------------------------------------------------------

/// **Control 1.** A return naming a task with no `taken` row is refused with the
/// ledger's exact error and the ledger is byte-identical afterwards.
///
/// The fixture's ledger is asserted non-empty *before* the comparison, so this
/// control cannot pass over an absent or empty record — the wave-1 false green
/// (`inbound_mcp.rs:84-96`).
#[test]
fn a_return_for_a_task_with_no_taken_row_is_refused_and_writes_nothing() {
    let fixture = Fixture::requested("notaken");
    let before = fixture.ledger_bytes();
    assert!(
        !before.is_empty(),
        "pre-condition: this control is void on an empty ledger"
    );
    assert_eq!(
        fixture.rows_on_disk("fleet_task"),
        1,
        "pre-condition: the fixture holds a request row"
    );
    assert_eq!(
        fixture.rows_on_disk("fleet_lease"),
        0,
        "pre-condition: and no outcome row, so nothing took this task"
    );

    let mut server = Server::for_fixture(&fixture);
    let (result, structured, _text) = server.return_task(1, "T-MINE", RECEIPT);
    let text = refusal_text(&result);

    assert!(
        text.starts_with(LEDGER_ERROR_PREFIX),
        "the refusal must be the ledger's own error rendering, got: {text}"
    );
    assert!(
        text.contains("`T-MINE` never ran"),
        "the refusal must name the task and the fact, got: {text}"
    );
    assert!(
        text.contains("no outcome row"),
        "the refusal must name the missing outcome, got: {text}"
    );
    assert!(
        structured.is_null(),
        "a refusal carries no structuredContent, so nothing can read it as a record"
    );
    assert!(
        !result.to_string().contains(RECEIPT),
        "a refused return must not echo the receipt it refused to store"
    );

    assert_eq!(
        fixture.ledger_bytes(),
        before,
        "a refused return must leave the ledger byte-identical"
    );
    assert_eq!(
        fixture.rows_on_disk("fleet_receipt"),
        0,
        "a refused return appends no row"
    );
    assert_eq!(server.close(), 0);
}

/// **Control 1, second arm.** A task the ledger has never heard of is refused on
/// the same terms, and writes nothing. `fold_ledger` would *manufacture* a
/// `taken: true` record for this receipt with no paths and no base revision
/// (`fleet_ledger.rs:344-361`), which is the durable falsehood the gate exists
/// to prevent.
#[test]
fn a_return_for_an_unknown_task_is_refused_and_writes_nothing() {
    let fixture = Fixture::taken("unknown");
    let before = fixture.ledger_bytes();
    assert!(!before.is_empty(), "pre-condition: a non-empty ledger");

    let mut server = Server::for_fixture(&fixture);
    let (result, _structured, _text) = server.return_task(1, UNKNOWN_TASK, RECEIPT);
    let text = refusal_text(&result);

    assert!(
        text.starts_with(LEDGER_ERROR_PREFIX),
        "the refusal must be the ledger's own error rendering, got: {text}"
    );
    assert!(
        text.contains(&format!("no ledger record for `{UNKNOWN_TASK}`")),
        "the refusal must name the unknown task, got: {text}"
    );
    assert_eq!(
        fixture.ledger_bytes(),
        before,
        "a refused return must leave the ledger byte-identical"
    );
    assert_eq!(server.close(), 0);
}

/// A request whose outcome was a *refusal* is also not a `taken` row, and the
/// message names the closed-set cause the fold already holds. The tool reads the
/// cause rather than reporting a generic "did not run".
#[test]
fn a_return_for_a_task_whose_launch_was_refused_names_the_closed_set_cause() {
    let fixture = Fixture::refused("refusedlaunch");
    let before = fixture.ledger_bytes();
    let mut server = Server::for_fixture(&fixture);
    let (result, _structured, _text) = server.return_task(1, "T-MINE", RECEIPT);
    let text = refusal_text(&result);

    assert!(
        text.starts_with(LEDGER_ERROR_PREFIX),
        "the refusal must be the ledger's own error rendering, got: {text}"
    );
    assert!(
        text.contains("was refused, not taken"),
        "the refusal must distinguish a refusal from a crash, got: {text}"
    );
    assert!(
        text.contains(&BlockerCause::LeaseConflict.as_str()),
        "the refusal must name the cause the fold holds, got: {text}"
    );
    assert_eq!(fixture.ledger_bytes(), before, "no row is appended");
    assert_eq!(server.close(), 0);
}

// ---------------------------------------------------------------------------
// Control 2 — a valid return appends exactly one row; a second is refused by
// the rule the ledger's fold already states.
// ---------------------------------------------------------------------------

/// **Control 2, first half.** A return for a task the ledger records as `taken`
/// appends exactly one `fleet_receipt` row, and the row is durable: the file on
/// disk re-opens, its digest chain verifies, and the fold reads the receipt
/// back.
///
/// Also asserts the write is *only* the receipt: the `fleet_lease` row count is
/// unchanged, so a return took no lease. `Ledger::taken` is the writer of the
/// row the gate reads; this tool never calls it, because a returned task does
/// not launch.
#[test]
fn a_valid_return_appends_exactly_one_durable_row_and_takes_no_lease() {
    let fixture = Fixture::taken("valid");
    let leases_before = fixture.rows_on_disk("fleet_lease");
    let receipts_before = fixture.rows_on_disk("fleet_receipt");
    let total_before = fixture.total_rows();
    assert_eq!(leases_before, 1, "pre-condition: one seeded taken row");
    assert_eq!(receipts_before, 0, "pre-condition: no receipt yet");
    assert_eq!(
        total_before, 3,
        "pre-condition: the run marker, the request row and the taken row"
    );

    let mut server = Server::for_fixture(&fixture);
    let (result, structured, _text) = server.return_task(1, "T-MINE", RECEIPT);

    assert_eq!(
        result["isError"],
        json!(false),
        "a return for a taken task is not a refusal: {result}"
    );
    assert_eq!(structured["task"], json!("T-MINE"));
    assert_eq!(
        structured["generation"],
        json!(7),
        "the generation is the ledger's own, from the row it already holds"
    );
    assert_eq!(structured["receipt"], json!(RECEIPT));
    assert_eq!(
        structured["session"],
        json!(SEED_SESSION),
        "the task-session correlation is reported from the taken row, not accepted from the caller"
    );
    assert_eq!(
        structured["rows_before"],
        json!(total_before),
        "rows_before counts every row the log holds, the run marker included"
    );
    assert_eq!(
        structured["receipt_rows_appended"],
        json!(1),
        "exactly one fleet_receipt row: the claim is about the receipt, not the total"
    );
    assert_eq!(
        structured["clock_anchor_rows_appended"],
        json!(1),
        "pre-condition: this is the first append by a fresh process, so exactly one run marker"
    );
    assert_eq!(
        structured["rows_appended"].as_u64().unwrap(),
        structured["receipt_rows_appended"].as_u64().unwrap()
            + structured["clock_anchor_rows_appended"].as_u64().unwrap(),
        "the total must be the receipt row plus the run marker EventLog::append writes lazily on \
         the first append after an open (eventlog.rs:151-162), or one of the three is wrong"
    );
    assert_eq!(
        structured["rows_after"],
        json!(
            structured["rows_before"].as_u64().unwrap()
                + structured["rows_appended"].as_u64().unwrap()
        )
    );
    assert_eq!(structured["record"]["taken"], json!(true));
    assert_eq!(structured["record"]["receipt"], json!(RECEIPT));

    // Durability: counted from the bytes on disk, then read back through the
    // ledger's own open-and-fold path.
    assert_eq!(
        fixture.rows_on_disk("fleet_receipt"),
        1,
        "the ledger holds exactly one receipt row"
    );
    assert_eq!(
        fixture.rows_on_disk("fleet_lease"),
        leases_before,
        "a return appends no fleet_lease row: it does not take a lease"
    );
    let reopened = EventLog::open(&fixture.events).expect("the appended log re-opens");
    let fold = fold_ledger(reopened.events());
    let record = fold
        .record("T-MINE")
        .expect("the record survives the round trip");
    assert!(record.taken);
    assert_eq!(record.receipt.as_deref(), Some(RECEIPT));
    assert_eq!(record.generation, 7);
    assert_eq!(record.session.as_deref(), Some(SEED_SESSION));
    assert!(
        fold.malformed.is_empty(),
        "a return for a taken task writes a row the fold accepts: {:?}",
        fold.malformed
    );
    assert_eq!(server.close(), 0);
}

/// **Control 2, second half.** A second identical return is refused, and the
/// ledger still holds exactly one receipt row.
///
/// **Which rule fires, stated exactly.** Not an idempotence key: the ledger has
/// none. `EventLog::write_at` assigns `seq` and flushes with no dedup
/// (`eventlog.rs:176-203`) and `Ledger::receipt` takes no claim id, unlike
/// `EventLog::claim`, which *is* idempotent by claim id. The rule that fires is
/// this tool's precondition read from the fold's own `LedgerRecord::receipt`:
/// a record that already names a receipt describes a task that has returned.
/// The test below proves the ledger would not have stopped it — see the receipt
/// for the mutation that removed this precondition and appended a second row.
#[test]
fn a_second_identical_return_is_refused_and_the_ledger_holds_one_row() {
    let fixture = Fixture::taken("second");
    let mut server = Server::for_fixture(&fixture);

    let (first, _structured, _text) = server.return_task(1, "T-MINE", RECEIPT);
    assert_eq!(
        first["isError"],
        json!(false),
        "the first return must succeed for this control to mean anything: {first}"
    );
    let after_first = fixture.ledger_bytes();
    assert_eq!(fixture.rows_on_disk("fleet_receipt"), 1);

    let (second, structured, _text) = server.return_task(2, "T-MINE", RECEIPT);
    let text = refusal_text(&second);
    assert!(
        text.starts_with(LEDGER_ERROR_PREFIX),
        "the refusal must be the ledger's own error rendering, got: {text}"
    );
    assert!(
        text.contains("`T-MINE` already returned"),
        "the refusal must name the task and that it has returned, got: {text}"
    );
    assert!(
        text.contains(RECEIPT),
        "the refusal must name the receipt already on the record, got: {text}"
    );
    assert!(
        text.contains("does not supersede"),
        "the refusal must say the ledger has no superseding rule, got: {text}"
    );
    assert!(
        structured.is_null(),
        "the second refusal carries no structuredContent"
    );

    assert_eq!(
        fixture.ledger_bytes(),
        after_first,
        "the refused second return must leave the ledger byte-identical"
    );
    assert_eq!(
        fixture.rows_on_disk("fleet_receipt"),
        1,
        "one return is one row: the ledger holds exactly one receipt row"
    );
    assert_eq!(server.close(), 0);
}

// ---------------------------------------------------------------------------
// Control 3 — the read tool still writes nothing, over the same ledger.
// ---------------------------------------------------------------------------

/// **Control 3.** After a return has been recorded, `intent_state` still writes
/// nothing: the ledger is byte-identical across the read, and the read reports
/// the receipt the write recorded. Adding a write tool to the surface must not
/// have made the read tool a writer.
#[test]
fn the_read_tool_writes_nothing_after_a_return_has_been_recorded() {
    let fixture = Fixture::taken("readonly");
    let mut server = Server::for_fixture(&fixture);

    let (written, _structured, _text) = server.return_task(1, "T-MINE", RECEIPT);
    assert_eq!(
        written["isError"],
        json!(false),
        "the return must be recorded first: {written}"
    );
    let after_return = fixture.ledger_bytes();
    let state_after_return = std::fs::read(&fixture.state).expect("state");

    let (result, structured) = server.call_tool(2, "intent_state", json!({}));
    assert_eq!(result["isError"], json!(false), "the read must answer");
    assert_eq!(
        structured["ledger"]["records"][0]["receipt"],
        json!(RECEIPT),
        "the read must report the receipt the write recorded"
    );

    assert_eq!(
        fixture.ledger_bytes(),
        after_return,
        "intent_state must leave the ledger byte-identical, write tool or no"
    );
    assert_eq!(
        std::fs::read(&fixture.state).expect("state"),
        state_after_return,
        "intent_state must leave the state file byte-identical"
    );
    assert_eq!(fixture.rows_on_disk("fleet_receipt"), 1);
    assert_eq!(server.close(), 0);
}

// ---------------------------------------------------------------------------
// The write discipline around the append
// ---------------------------------------------------------------------------

/// The ledger is never created. A return that made the record it appends to
/// would be the only fleet row in a file no supervisor ever wrote, so an absent
/// ledger is a refusal — and the file is still absent afterwards.
#[test]
fn an_absent_ledger_is_refused_and_is_not_created() {
    let fixture = Fixture::without_ledger("absent");
    assert!(
        fixture.bytes().is_none(),
        "pre-condition: the fixture has no ledger"
    );
    let mut server = Server::for_fixture(&fixture);
    let (result, _structured, _text) = server.return_task(1, "T-MINE", RECEIPT);
    let text = refusal_text(&result);

    assert!(
        text.starts_with(LEDGER_ERROR_PREFIX),
        "the refusal must be the ledger's own error rendering, got: {text}"
    );
    assert!(
        text.contains("no ledger at") && text.contains("creates no fleet record"),
        "the refusal must name the absence and the no-create rule, got: {text}"
    );
    assert!(
        fixture.bytes().is_none(),
        "intent_return must not create a ledger at {}",
        fixture.events.display()
    );
    assert_eq!(server.close(), 0);
}

/// Argument refusals come before the append gate, and none of them writes. Four
/// shapes: a missing field, a blank field, a non-string field, and a blank
/// receipt. The blank-receipt arm is the load-bearing one — `fold_ledger`
/// rejects a receipt whose path is `None` (`fleet_ledger.rs:364-368`) and
/// accepts `Some("")` silently, so storing a blank would put a row in the
/// record that no reader can reject.
#[test]
fn a_missing_blank_or_non_string_argument_is_refused_and_writes_nothing() {
    let cases: Vec<(i64, Value, &str)> = vec![
        (1, json!({ "receipt": RECEIPT }), "needs `task`"),
        (2, json!({ "task": "T-MINE" }), "needs `receipt`"),
        (
            3,
            json!({ "task": "T-MINE", "receipt": "   " }),
            "`receipt` must not be empty",
        ),
        (
            4,
            json!({ "task": "T-MINE", "receipt": RECEIPT, "generation": 7 }),
            "`generation` is not an argument of this tool",
        ),
        (
            5,
            json!({ "task": "", "receipt": RECEIPT }),
            "`task` must not be empty",
        ),
    ];
    // `generation` is deliberately not an argument, so a caller that supplies
    // one is refused rather than having it ignored. This runs against the
    // `taken` fixture so it also proves argument validation precedes the
    // append gate — otherwise the gate's refusal would mask it.
    for (id, arguments, expected) in cases {
        let fixture = Fixture::taken("args");
        let before = fixture.ledger_bytes();
        let mut server = Server::for_fixture(&fixture);
        let (_result, _structured, text) = {
            let (result, structured) = server.call_tool(id, "intent_return", arguments.clone());
            let text = refusal_text(&result);
            (result, structured, text)
        };
        assert!(
            text.contains(expected),
            "case {id} ({arguments}) must be refused naming `{expected}`, got: {text}"
        );
        assert!(
            !text.starts_with(LEDGER_ERROR_PREFIX),
            "case {id} is an argument refusal, not the append gate: {text}"
        );
        assert_eq!(fixture.ledger_bytes(), before, "case {id} must not append");
        assert_eq!(server.close(), 0);
    }
}

/// The ledger is the authority for a return, not the state file. A task that
/// returned under a previous supervisor has a receipt and no request row here,
/// and may not appear in the current `fleet.toml` at all
/// (`fleet_ledger.rs:339-343`). Pointing `--state` at a path that does not exist
/// proves the tool never reads it: `intent_state` refuses that same path, and
/// `intent_return` does not.
#[test]
fn a_return_needs_no_state_file_and_reads_none() {
    let fixture = Fixture::taken("nostate");
    let missing = fixture.root.join("no-such-fleet.toml");
    assert!(!missing.exists(), "pre-condition: the state path is absent");
    let state = missing.display().to_string();
    let mut server = Server::start(&["--state", &state, "--no-sessions"]);

    let (read, _structured) = server.call_tool(1, "intent_state", json!({}));
    assert!(
        read["isError"] == json!(true),
        "pre-condition: the read tool refuses an absent state file, so the two tools differ"
    );
    let read_text = read["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        read_text.contains("no-such-fleet.toml") || read_text.contains("fleet state"),
        "the read refusal names the state file, got: {read_text}"
    );

    let (result, structured, refusal) = server.return_task(2, "T-MINE", RECEIPT);
    assert_eq!(
        result["isError"],
        json!(false),
        "a return reads the ledger, not the state file: {result} / {refusal}"
    );
    assert_eq!(structured["task"], json!("T-MINE"));
    assert_eq!(fixture.rows_on_disk("fleet_receipt"), 1);
    assert_eq!(server.close(), 0);
}

/// `--events` still selects the ledger, and a return writes the file the flag
/// names rather than the default beside `--state`.
#[test]
fn the_events_flag_selects_the_ledger_a_return_appends_to() {
    let fixture = Fixture::taken("eventsflag");
    let elsewhere = fixture.root.join("other-events.jsonl");
    let mut log = EventLog::create(&elsewhere).expect("second ledger");
    {
        let mut ledger = Ledger::new(&mut log);
        ledger
            .request(&LaunchRequest {
                task: "T-MINE".to_string(),
                generation: 7,
                paths: vec![PathBuf::from("/tmp/intent-mcp-return-fixture/owned/T-MINE")],
                base_revision: "abc1234".to_string(),
            })
            .expect("request row");
        ledger.taken("T-MINE", 7, None).expect("taken row");
    }
    drop(log);
    let default_before = fixture.ledger_bytes();
    let flag = elsewhere.display().to_string();
    let mut server = Server::start(&[
        "--state",
        &fixture.state.display().to_string(),
        "--events",
        &flag,
        "--no-sessions",
    ]);

    let (result, structured, refusal) = server.return_task(1, "T-MINE", RECEIPT);
    assert_eq!(
        result["isError"],
        json!(false),
        "the return must append to the named ledger: {result} / {refusal}"
    );
    assert_eq!(structured["events_path"], json!(flag));
    assert_eq!(
        fixture.ledger_bytes(),
        default_before,
        "the default ledger beside --state must be untouched"
    );
    let raw = std::fs::read_to_string(&elsewhere).expect("the named ledger");
    assert_eq!(
        raw.matches("\"type\":\"fleet_receipt\"").count(),
        1,
        "the named ledger holds exactly one receipt row"
    );
    assert_eq!(server.close(), 0);
}
