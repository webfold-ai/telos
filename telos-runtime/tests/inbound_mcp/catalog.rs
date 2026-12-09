//! Framing and catalog: the handshake, `ping`, `tools/list`, a malformed frame,
//! an unknown method, and the later-wave tool names that must be refusals rather
//! than stubs.
//!
//! Moved out of the root of this target by W00/T5, for the 1200-line per-file
//! cap (`scripts/gates.py` failure #12). The shared [`super::Fixture`] and
//! [`super::Server`] stay in the root, so these tests drive the same binary over
//! the same pipe as before the split.

use super::*;

// ---------------------------------------------------------------------------
// Framing and catalog
// ---------------------------------------------------------------------------

/// The catalog is exactly the read tool, then the write tool, then the dial, the
/// deploy, and only the read tool answers without arguments.
///
/// **The fourth name is INTENT-LAUNCH-HOST-W1-T1's `intent_launch`**, which
/// deploys one agent request over OpenCode's own session API
/// (`session.create` → `session.prompt` → `experimental.session.wait` →
/// `session.get`) and observes the run. This assertion was three names long and
/// became four; nothing else about it moved. The tool's own contract — the
/// reserve-before-launch admission, the refusal set, and the completion
/// observation over a throwaway OpenCode — is in `intent_launch_admits_a_task_and_refuses_everything_else`
/// below, which drives the same binary over the same pipe.
#[test]
fn tools_list_advertises_the_fleet_tools_then_intent_decide() {
    let fixture = Fixture::new("catalog");
    let state = fixture.state.display().to_string();
    let mut server = Server::start(&["--state", &state, "--no-sessions"]);

    let handshake = server.call(1, "initialize", json!({ "protocolVersion": "2025-06-18" }));
    assert_eq!(handshake["result"]["protocolVersion"], json!("2025-06-18"));
    assert_eq!(
        handshake["result"]["serverInfo"]["name"],
        json!("intent-mcp"),
        "the handshake must name this server"
    );
    let ping = server.call(2, "ping", json!({}));
    assert_eq!(ping["result"], json!({}));

    let listed = server.call(3, "tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name"))
        .collect();
    assert_eq!(
        names,
        vec![
            "intent_state",
            "intent_return",
            "intent_decide",
            "intent_launch",
            "session_open",
            "session_send",
            "session_events",
            "session_answer",
            "session_status"
        ],
        "the catalog is the read, then the write, then the dial, then the deploy, then the five \
         conversation tools, and nothing else"
    );
    assert_eq!(
        tools[0]["inputSchema"]["required"],
        json!([]),
        "intent_state answers without arguments"
    );
    assert_eq!(tools[0]["inputSchema"]["type"], json!("object"));
    assert!(
        tools[0]["inputSchema"]["properties"]["task_id"].is_object(),
        "the task_id narrowing argument is advertised"
    );
    assert_eq!(
        tools[1]["inputSchema"]["required"],
        json!(["task", "receipt"]),
        "a receipt row with neither field is not reconstructible, so both are required"
    );
    for field in ["task", "receipt"] {
        assert!(
            tools[1]["inputSchema"]["properties"][field].is_object(),
            "intent_return advertises {field}"
        );
    }
    // The deploy's two required arguments are the ones a call cannot be made
    // without: which approved task, and what it is to do.
    assert_eq!(
        tools[3]["inputSchema"]["required"],
        json!(["task", "prompt"]),
        "a deployment names a task and a text; neither is reconstructible"
    );
    assert_eq!(
        tools[3]["inputSchema"]["additionalProperties"],
        json!(false),
        "a tool that spends a reservation does not ignore arguments it was sent"
    );
    for field in [
        "owned_paths",
        "directory",
        "agent",
        "parent_session",
        "wait",
        "wait_timeout_ms",
    ] {
        assert!(
            tools[3]["inputSchema"]["properties"][field].is_object(),
            "intent_launch advertises {field}"
        );
    }

    assert_eq!(server.close(), 0, "stdin closing is a clean exit");
}

/// An orchestration tool from a later wave is a refusal, not a stub: the harness
/// is told the name does not exist here rather than answered with an empty
/// success that could read as "nothing to run". `intent_return` is NOT in this
/// list — it is a tool now, and refusing it would be a false claim. Its
/// behaviour is in `tests/inbound_mcp_return.rs`.
#[test]
fn the_later_wave_tools_are_unknown_and_answer_nothing() {
    for tool in ["intent_run", "intent_integrate"] {
        let fixture = Fixture::new("later");
        let state = fixture.state.display().to_string();
        let mut server = Server::start(&["--state", &state, "--no-sessions"]);
        let reply = server.call(
            1,
            "tools/call",
            json!({"name": tool, "arguments": {"task_id": "T-MINE"}}),
        );
        assert_eq!(
            reply["error"]["code"],
            json!(-32602),
            "{tool} must be refused, not stubbed"
        );
        let message = reply["error"]["message"].as_str().unwrap_or_default();
        assert!(
            message.contains(tool) && message.contains("unknown tool"),
            "the refusal must name the tool: {message}"
        );
        assert!(
            reply.get("result").is_none(),
            "{tool} must carry no result at all"
        );
        assert_eq!(server.close(), 0);
    }
}

/// A malformed frame and an unknown method are answered with the JSON-RPC codes
/// rather than dropping the connection.
#[test]
fn a_malformed_frame_and_an_unknown_method_are_answered_not_dropped() {
    let fixture = Fixture::new("frames");
    let state = fixture.state.display().to_string();
    let mut server = Server::start(&["--state", &state, "--no-sessions"]);

    writeln!(server.stdin, "this is not JSON-RPC").expect("write garbage");
    server.stdin.flush().expect("flush");
    let mut line = String::new();
    server
        .stdout
        .read_line(&mut line)
        .expect("read parse error");
    let parse: Value = serde_json::from_str(line.trim()).expect("JSON");
    assert_eq!(parse["error"]["code"], json!(-32700));

    // A notification carries no id and is not answered; the next request must
    // still be correlated.
    writeln!(
        server.stdin,
        "{}",
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    )
    .expect("write notification");
    server.stdin.flush().expect("flush");

    let unknown = server.call(7, "nope/not-a-method", json!({}));
    assert_eq!(unknown["error"]["code"], json!(-32601));
    assert_eq!(server.close(), 0);
}
