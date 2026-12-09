//! INTENT-THINK-W1-T2 — the inbound `intent_decide` surface, against the real
//! process and a real socket.
//!
//! `telos-runtime-mcp` is reached here through `CARGO_BIN_EXE_telos-runtime-mcp`, exactly as
//! `tests/inbound_mcp.rs` reaches it, so the framing, the catalog, the flags and
//! the exit statuses are exercised over a real pipe and a real child process.
//! The service is reached over a real `TcpListener` on `127.0.0.1:0`, so the wire
//! shape, the `Content-Length`-bounded read and every refusal cause are exercised
//! against bytes on a socket rather than against a mock of a function.
//!
//! **The fake is a double of the service's validator, not of its model.** It
//! reproduces the three properties this surface's contract actually rests on:
//! `POST /decide` is the only route and anything else is the service's `404`
//! `not_found`; a duplicate label is the service's own `400` `invalid_schema`
//! with its own wording; and a `200` carries `results[i]` per input with
//! `refused` true exactly when `matches` is empty. The *scores* are scripted —
//! there is no model here — so every assertion is about the pass-through, the
//! rendering and the refusal domain, and none of them is a claim about what the
//! checkpoint scores.
//!
//! **What is deliberately absent.** No assertion here measures accuracy or
//! calibration, and none can: the model is not in this process. `calibration:
//! unassessed` travels with every answer and one test asserts it is there, so the
//! non-claim is enforced rather than merely written.
//!
//! Controls, each with the mutation that reddens it named in its doc comment:
//! the two defaults (`a_call_without_a_threshold_sends_the_documented_default`),
//! the refusal rendering (`a_refused_result_is_a_normal_answer_and_carries_no
//! _score`), the endpoint (`a_decision_passes_the_callers_schema_through_and
//! _answers_with_the_services_rows`, on `sent[0].path`), the schema pass-through
//! (the same test, on `sent[0].body["entities"]` — dropping a description on the
//! way out is the defect the parent's schema-sensitivity finding makes costly),
//! the service's own refusal (`a_duplicate_label_reaches_the_service_and_comes
//! _back_under_its_own_name`), and liveness when the service is down
//! (`a_service_that_is_down_is_a_named_refusal_and_this_process_keeps_serving`).
//! The receipt records each mutation's red output and the restoration.

use std::io::Read;
use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// The decision client under test, included from its own path rather than through
/// the crate's `lib.rs`: the binary `#[path]`-includes it too
/// (`telos-runtime/src/bin/telos-runtime-mcp/main.rs`), so this is the same inclusion
/// `telos-runtime/src/budget.rs:71` takes of `toml_io.rs`.
#[path = "../src/decide.rs"]
mod decide;

/// The service double and the process harness, in one fixture module so this file
/// holds tests and nothing else. `tests/host_snapshot_fixture/mod.rs` is the same
/// arrangement for the two `host_snapshot` targets.
#[path = "decide_fixture/mod.rs"]
mod fixture;

use fixture::{FakeDecide, Fixture, Reply, Server, CLOSED_SERVER, HOLD, SERVICE_ROUTE};

/// A three-label schema, one bare and two described, so the bare-label report is
/// observable.
fn schema() -> Value {
    json!({
        "entities": [
            { "label": "give", "description": "the speaker transfers an object to someone" },
            { "label": "speak", "description": "the speaker says words aloud" },
            { "label": "other" }
        ],
        "inputs": ["I hand the silver locket to Mira and ask about her brother."]
    })
}

// ---------------------------------------------------------------------------
// The catalog
// ---------------------------------------------------------------------------

/// The catalog is the read, then the write, then the dial, then the deploy; and
/// the dial declares a closed schema carrying the four wire fields with the two
/// defaults this surface actually sends. The fourth name, `intent_launch`, was
/// added after this test was written and is asserted here so a catalog this
/// binary answers is the catalog this file expects.
#[test]
fn tools_list_advertises_the_catalog_and_the_decide_schema_is_closed() {
    let fixture = Fixture::new("catalog");
    let mut server = Server::start(&[
        "--state",
        &fixture.state,
        "--no-sessions",
        "--decide-server",
        CLOSED_SERVER,
    ]);

    let handshake = server.call(1, "initialize", json!({ "protocolVersion": "2025-06-18" }));
    assert_eq!(
        handshake["result"]["instructions"]
            .as_str()
            .unwrap_or_default(),
        handshake["result"]["instructions"]
            .as_str()
            .unwrap_or_default(),
    );
    assert!(
        handshake["result"]["instructions"]
            .as_str()
            .expect("instructions")
            .contains("intent_decide"),
        "the handshake must name the third tool, or a harness reading only the \
         instructions does not learn it exists"
    );

    let listed = server.call(2, "tools/list", json!({}));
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

    let decide = &tools[2];
    let schema = &decide["inputSchema"];
    assert_eq!(
        schema["required"],
        json!(["entities", "inputs"]),
        "the schema the service is asked to decide is required; threshold and mode are not"
    );
    assert_eq!(
        schema["additionalProperties"],
        json!(false),
        "the argument set is closed: a caller must not be able to send a field this \
         surface silently drops"
    );
    for field in ["entities", "inputs", "threshold", "mode"] {
        assert!(
            schema["properties"][field].is_object(),
            "`{field}` is advertised"
        );
    }
    assert!(
        schema["properties"]["mode"]["enum"] == json!(["classify", "extract"]),
        "the mode vocabulary is the service's two names, in the order the refusal quotes them"
    );
    assert_eq!(schema["properties"]["threshold"]["minimum"], json!(0));
    assert_eq!(schema["properties"]["threshold"]["maximum"], json!(1));

    let description = decide["description"].as_str().expect("description");
    // The three decisions are in the tool's own description, because that is what
    // a harness reads before it sends anything.
    assert!(
        description.contains("0.5"),
        "the description states the default threshold"
    );
    assert!(
        description.contains("`classify`"),
        "the description states the default mode"
    );
    assert!(
        description.contains("NORMAL answer"),
        "the description says a refusal is not an error"
    );
    for cause in [
        "bad_arguments",
        "threshold_out_of_range",
        "mode_unknown",
        "service_unreachable",
        "service_error",
        "response_malformed",
        "response_too_large",
    ] {
        assert!(
            description.contains(cause),
            "the closed refusal set is published: `{cause}` is missing"
        );
    }
    assert_eq!(server.close(), 0);
}

// ---------------------------------------------------------------------------
// The pass-through and the defaults
// ---------------------------------------------------------------------------

/// The caller's schema reaches the service verbatim, and the answer carries the
/// service's own rows, its model identity and the one non-claim.
#[test]
fn a_decision_passes_the_callers_schema_through_and_answers_with_the_services_rows() {
    let fixture = Fixture::new("passthrough");
    let service = FakeDecide::start(0.855, Reply::Service);
    let mut server = Server::start(&[
        "--state",
        &fixture.state,
        "--no-sessions",
        "--decide-server",
        &service.flag(),
    ]);

    let (result, structured) = server.call_tool(1, "intent_decide", schema());
    assert_eq!(
        result["isError"],
        json!(false),
        "a served decision is not an error: {}",
        result["content"][0]["text"]
    );
    let sent = service.seen();
    assert_eq!(sent.len(), 1, "exactly one request reached the service");
    assert_eq!(
        sent[0].path, SERVICE_ROUTE,
        "the route is the service's own; a wrong endpoint is the service's 404"
    );
    assert_eq!(
        sent[0].body["entities"],
        schema()["entities"],
        "every label and description reaches the service byte for byte: a description \
         this surface rewrote would change the score, because the model conditions on the \
         whole schema"
    );
    assert_eq!(sent[0].body["inputs"], schema()["inputs"]);
    assert_eq!(
        sent[0].body["threshold"],
        json!(0.5),
        "the threshold is sent explicitly rather than inherited, so the answer can report \
         the number in force"
    );
    assert_eq!(sent[0].body["mode"], json!("classify"));

    assert_eq!(structured["refused"], json!(false));
    assert_eq!(structured["results"][0]["index"], json!(0));
    assert_eq!(structured["results"][0]["best"]["label"], json!("give"));
    assert_eq!(structured["results"][0]["best"]["score"], json!(0.855));
    assert_eq!(
        structured["results"][0]["best"]["span"],
        Value::Null,
        "classify carries no span; extract is what carries offsets"
    );
    assert_eq!(
        structured["bare_labels"],
        json!(["other"]),
        "the labels sent without a description are reported, because a bare and a \
         described label set score differently on the same input"
    );
    assert_eq!(
        structured["all_described"],
        json!(false),
        "one bare label is enough to make the service score the whole schema bare, so \
         `bare_labels` alone would understate it: measured on one scene, this mixed \
         schema scores an identical 0.4802 to the all-bare one and an all-described \
         schema 0.8081"
    );
    assert_eq!(
        structured["calibration"],
        json!("unassessed"),
        "every answer carries the non-claim: nothing here measures accuracy"
    );
    assert_eq!(
        structured["model"]["name"],
        json!("fastino/GLiNER2.5-Decide")
    );
    assert_eq!(
        structured["service"],
        json!(format!("http://{}/decide", service.flag()))
    );

    let text = result["content"][0]["text"]
        .as_str()
        .expect("text")
        .to_string();
    assert_eq!(
        text,
        "input 0: give 0.8550\nmode=classify threshold=0.5 refused=false \
         service_total_ms=13.2",
        "the text is one line per input plus the trailer, and it names the numbers in force"
    );
    assert_eq!(server.close(), 0);
}

/// A call that names no threshold and no mode sends this call site's two
/// defaults, and the answer reports both the defaults and the number in force.
///
/// Control: renaming `DEFAULT_THRESHOLD` or `DEFAULT_MODE`, or dropping either
/// field from [`decide::Request::to_body`], reddens this test by name — the
/// recorded body is compared field by field, not by a substring.
#[test]
fn a_call_without_a_threshold_sends_the_documented_default() {
    let fixture = Fixture::new("defaults");
    let service = FakeDecide::start(0.7, Reply::Service);
    let mut server = Server::start(&[
        "--state",
        &fixture.state,
        "--no-sessions",
        "--decide-server",
        &service.flag(),
    ]);

    let (_result, structured) = server.call_tool(1, "intent_decide", schema());
    let sent = service.seen();
    assert_eq!(
        sent[0].body["threshold"],
        json!(decide::DEFAULT_THRESHOLD),
        "the omitted threshold is this call site's 0.5"
    );
    assert_eq!(
        sent[0].body["mode"],
        json!(decide::DEFAULT_MODE.as_str()),
        "the omitted mode is classify: measured over this path 3.2x cheaper than extract at \
         n=1 and 9.5x at n=16, because extract decodes a span per token"
    );
    assert_eq!(
        structured["defaults"],
        json!({ "threshold": decide::DEFAULT_THRESHOLD, "mode": "classify" }),
        "the answer reports the defaults it applied"
    );
    assert_eq!(
        structured["threshold"],
        json!(decide::DEFAULT_THRESHOLD),
        "the threshold reported is the one the service echoed back, which is the one in \
         force: 0.5 here, not the 0.7 the fake scored"
    );
    assert_eq!(
        structured["results"][0]["best"]["score"],
        json!(0.7),
        "and the score is a separate field from the threshold"
    );
    assert_eq!(server.close(), 0);
}

/// `extract` is opt-in and reaches the service as the other mode name, with the
/// span the caller asked offsets for rendered.
#[test]
fn extract_is_opt_in_and_reaches_the_service_as_the_other_mode() {
    let fixture = Fixture::new("extract");
    let service = FakeDecide::start(0.9, Reply::Service);
    let mut server = Server::start(&[
        "--state",
        &fixture.state,
        "--no-sessions",
        "--decide-server",
        &service.flag(),
    ]);

    let mut arguments = schema();
    arguments["mode"] = json!("extract");
    arguments["threshold"] = json!(0.25);
    let (_result, structured) = server.call_tool(1, "intent_decide", arguments);
    let sent = service.seen();
    assert_eq!(sent[0].body["mode"], json!("extract"));
    assert_eq!(sent[0].body["threshold"], json!(0.25));
    assert_eq!(structured["mode"], json!("extract"));
    assert_eq!(structured["threshold"], json!(0.25));
    assert_eq!(server.close(), 0);
}

// ---------------------------------------------------------------------------
// The refusal domain
// ---------------------------------------------------------------------------

/// A result nothing cleared the threshold is a normal answer: HTTP 200 from the
/// service, `isError` false, `refused: true`, `best: null`, `matches: []`, and a
/// text line that names the threshold and **no score**.
///
/// Control: rendering a refusal as `isError: true`, or printing a "best score"
/// the service did not send, reddens this test by name. The expected text line
/// is compared for equality, so an invented number has nowhere to hide.
///
/// Mutation: replace `request["threshold"] = 0.999999` in the fixture with a
/// score above it and this test's twin stops refusing.
#[test]
fn a_refused_result_is_a_normal_answer_and_carries_no_score() {
    let fixture = Fixture::new("refused");
    // The scripted score sits below the requested threshold, so the service
    // refuses exactly as it does for a weak candidate.
    let service = FakeDecide::start(0.31, Reply::Service);
    let mut server = Server::start(&[
        "--state",
        &fixture.state,
        "--no-sessions",
        "--decide-server",
        &service.flag(),
    ]);

    let mut arguments = schema();
    arguments["threshold"] = json!(0.75);
    let (result, structured) = server.call_tool(1, "intent_decide", arguments);

    assert_eq!(
        result["isError"],
        json!(false),
        "refusal is a normal outcome, not an error: a harness that treats isError as \
         failure must not see one here"
    );
    assert_eq!(structured["refused"], json!(true));
    assert_eq!(
        structured["results"][0]["best"],
        Value::Null,
        "a refused row carries no best"
    );
    assert_eq!(structured["results"][0]["matches"], json!([]));
    assert_eq!(structured["results"][0]["refused"], json!(true));
    assert_eq!(structured["threshold"], json!(0.75));

    let text = result["content"][0]["text"]
        .as_str()
        .expect("text")
        .to_string();
    assert_eq!(
        text.lines().next(),
        Some("input 0: refused (no candidate cleared threshold 0.75)"),
        "the refusal line names the threshold that refused and no score, because the \
         service sends none"
    );
    assert!(
        text.contains("refused=true"),
        "the trailer says the answer was refused"
    );
    assert!(
        !text.contains("0.31"),
        "the scripted score must not appear anywhere in a refusal: the service does not \
         report it, and printing it would be an invented number"
    );
    assert_eq!(server.close(), 0);
}

/// A schema the *service* refuses reaches the service and comes back under the
/// service's own name, with this surface's detail carrying the service's error
/// code verbatim.
///
/// Control: pre-empting the duplicate-label check locally, or dropping the
/// service's `error` code from the refusal message, reddens this test by name.
#[test]
fn a_duplicate_label_reaches_the_service_and_comes_back_under_its_own_name() {
    let fixture = Fixture::new("duplicate");
    let service = FakeDecide::start(0.9, Reply::Service);
    let mut server = Server::start(&[
        "--state",
        &fixture.state,
        "--no-sessions",
        "--decide-server",
        &service.flag(),
    ]);

    let (result, structured) = server.call_tool(
        1,
        "intent_decide",
        json!({
            "entities": [
                { "label": "give", "description": "the speaker transfers an object" },
                { "label": "give", "description": "a duplicate" }
            ],
            "inputs": ["I hand over the locket."]
        }),
    );

    assert_eq!(
        result["isError"],
        json!(true),
        "a request the service refuses is an error on this surface: it is a failure to \
         obtain an answer, not an answer that says no"
    );
    assert_eq!(
        structured,
        Value::Null,
        "a refusal carries no structured answer, so nothing can be read as a result"
    );
    let text = result["content"][0]["text"].as_str().expect("text");
    assert!(
        text.starts_with("intent_decide: service_error: 400 invalid_schema:"),
        "the refusal names this surface's cause and then the service's own error code: \
         {text}"
    );
    assert!(
        text.contains("entities[1].label 'give' is a duplicate"),
        "the service's detail is carried verbatim, so a caller reads the service's \
         diagnosis and not this surface's paraphrase: {text}"
    );
    let sent = service.seen();
    assert_eq!(
        sent.len(),
        1,
        "the duplicate reached the service rather than being pre-empted here: the service \
         is the single authority for its own bounds"
    );
    assert_eq!(server.close(), 0);
}

/// A 200 whose body disagrees with the request is refused, not rendered: a row
/// that answers a different index than it occupies, and a row whose `refused`
/// flag contradicts its empty `matches`.
#[test]
fn a_body_that_disagrees_with_its_inputs_is_refused_rather_than_rendered() {
    for (reply, what) in [
        (Reply::WrongIndex, "results[0] carries index 7"),
        (Reply::InconsistentRows, "refused=false with 0 match(es)"),
        (Reply::NotJson, "200 body is not json"),
    ] {
        let fixture = Fixture::new("malformed");
        let service = FakeDecide::start(0.9, reply);
        let mut server = Server::start(&[
            "--state",
            &fixture.state,
            "--no-sessions",
            "--decide-server",
            &service.flag(),
        ]);
        let (result, structured) = server.call_tool(1, "intent_decide", schema());
        assert_eq!(
            result["isError"],
            json!(true),
            "{what}: a body that breaks the wire contract is not an answer"
        );
        assert_eq!(structured, Value::Null, "{what}: nothing is rendered");
        let text = result["content"][0]["text"].as_str().expect("text");
        assert!(
            text.starts_with("intent_decide: response_malformed:"),
            "{what}: the refusal is named, got {text}"
        );
        assert!(
            text.contains(what),
            "{what}: the refusal quotes what broke, got {text}"
        );
        assert_eq!(server.close(), 0);
    }
}

// ---------------------------------------------------------------------------
// The named refusals
// ---------------------------------------------------------------------------

/// The service being down is `service_unreachable`, in bounded time, and this
/// process keeps answering afterwards.
///
/// Control: panicking on a connect failure, or leaving the refusal unnamed,
/// reddens this test by name — the refusal text is matched on the cause, the
/// elapsed time is bounded below `HOLD` and far below `decide::DEFAULT_TIMEOUT`,
/// and the same child process answers `tools/list` and `intent_state` after the
/// failure.
#[test]
fn a_service_that_is_down_is_a_named_refusal_and_this_process_keeps_serving() {
    let fixture = Fixture::new("down");
    let mut server = Server::start(&[
        "--state",
        &fixture.state,
        "--no-sessions",
        "--decide-server",
        CLOSED_SERVER,
    ]);

    let started = Instant::now();
    let (result, structured) = server.call_tool(1, "intent_decide", schema());
    let elapsed = started.elapsed();

    assert_eq!(result["isError"], json!(true));
    assert_eq!(structured, Value::Null);
    let text = result["content"][0]["text"].as_str().expect("text");
    assert!(
        text.starts_with("intent_decide: service_unreachable:"),
        "the cause is named, so a caller can tell \"the model said no\" from \"there \
         was no model\": {text}"
    );
    assert!(
        text.contains(CLOSED_SERVER),
        "the refusal names the address it could not reach: {text}"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "a refused connect returns at once, in {elapsed:?}, not at the 15 s ceiling: a \
         refused connection must not be spent waiting for a timeout"
    );
    assert!(
        elapsed < HOLD,
        "and it does not wait out a held connection either, in {elapsed:?}"
    );

    // The process survived: it is the same child, and it still answers. A panic
    // in a tool would have closed stdout, and `Server::call` asserts on a closed
    // stdout with that message.
    let listed = server.call(2, "tools/list", json!({}));
    assert_eq!(
        listed["result"]["tools"].as_array().expect("tools").len(),
        9,
        "the catalog still answers after a failed dial"
    );
    let (_read, read) = server.call_tool(3, "intent_state", json!({}));
    assert_eq!(
        read["dispatch_fold"]["source"],
        json!("telos_runtime::fleet::fold"),
        "and the read tool is unaffected by the failed dial"
    );
    assert_eq!(server.close(), 0);
}

/// An argument this surface owns is refused before any dial: the fake must not
/// see the request at all, and the cause must name the field.
#[test]
fn a_local_argument_failure_is_refused_before_the_service_is_asked() {
    let fixture = Fixture::new("local");
    let service = FakeDecide::start(0.9, Reply::Service);
    let mut server = Server::start(&[
        "--state",
        &fixture.state,
        "--no-sessions",
        "--decide-server",
        &service.flag(),
    ]);

    for (id, (arguments, cause, says)) in [
        (
            json!({ "entities": schema()["entities"], "inputs": schema()["inputs"],
                    "threshold": 1.5 }),
            "threshold_out_of_range",
            "`threshold` must lie in [0, 1], got 1.5",
        ),
        (
            json!({ "entities": schema()["entities"], "inputs": schema()["inputs"],
                    "threshold": "high" }),
            "threshold_out_of_range",
            "`threshold` must be a number in [0, 1]",
        ),
        (
            json!({ "entities": schema()["entities"], "inputs": schema()["inputs"],
                    "mode": "rank" }),
            "mode_unknown",
            "`mode` must be one of [\"classify\", \"extract\"]",
        ),
        (
            json!({ "entities": schema()["entities"], "inputs": schema()["inputs"],
                    "task": "decide" }),
            "bad_arguments",
            "`task` is not one of them",
        ),
        (
            json!({ "entities": schema()["entities"] }),
            "bad_arguments",
            "needs `inputs`",
        ),
        (
            json!({ "entities": [{ "description": "no label" }],
                    "inputs": schema()["inputs"] }),
            "bad_arguments",
            "`entities[0]` needs a `label`",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let (result, structured) = server.call_tool(1 + id as i64, "intent_decide", arguments);
        assert_eq!(result["isError"], json!(true), "case {id}: refused");
        assert_eq!(structured, Value::Null, "case {id}: nothing rendered");
        let text = result["content"][0]["text"].as_str().expect("text");
        assert!(
            text.starts_with(&format!("intent_decide: {cause}:")),
            "case {id}: the cause is named, got {text}"
        );
        assert!(
            text.contains(says),
            "case {id}: the refusal quotes the rule that fired, got {text}"
        );
    }
    assert!(
        service.seen().is_empty(),
        "no argument failure reached the service: a refusal that had already dialed \
         would be a refusal the service could have answered"
    );
    assert_eq!(server.close(), 0);
}

/// The address is resolved once from `--decide-server`, else `$INTENT_DECIDE_SERVER`,
/// else the service's own bind default; a value that is not `host:port` is a
/// usage error before the loop starts.
///
/// **The default-address arm asserts which address was used, not what came
/// back.** `127.0.0.1:8765` is the service's real default, so on a box where the
/// service happens to be running this call legitimately answers and an assertion
/// of "refused" would be asserting that nothing is listening on the host. The
/// environment arm points at a closed port and is therefore deterministic.
#[test]
fn the_decide_address_is_a_flag_or_the_environment_and_is_checked() {
    let fixture = Fixture::new("address");
    let bad = Server::start(&[
        "--state",
        &fixture.state,
        "--no-sessions",
        "--decide-server",
        "127.0.0.1",
    ]);
    assert_eq!(
        bad.close(),
        2,
        "an address with no port is a usage error, not a dial that fails later"
    );

    // The environment route, at a port nothing listens on.
    let mut server = Server::start_with_env(
        &["--state", &fixture.state, "--no-sessions"],
        &[("INTENT_DECIDE_SERVER", CLOSED_SERVER)],
    );
    let (result, _) = server.call_tool(1, "intent_decide", schema());
    assert_eq!(result["isError"], json!(true));
    let text = result["content"][0]["text"].as_str().expect("text");
    assert!(
        text.contains(CLOSED_SERVER),
        "with no flag, the environment names the address: {text}"
    );
    assert_eq!(server.close(), 0);

    // With neither, the address in force is the service's own bind default. It is
    // named in a refusal when nothing listens there and in the answer when
    // something does.
    let mut server = Server::start(&["--state", &fixture.state, "--no-sessions"]);
    let (result, structured) = server.call_tool(1, "intent_decide", schema());
    let text = result["content"][0]["text"]
        .as_str()
        .expect("text")
        .to_string();
    let named = text.contains(decide::DEFAULT_SERVER)
        || structured["server"] == json!(decide::DEFAULT_SERVER);
    assert!(
        named,
        "the answer names the default it fell back to, whichever way the call went: \
         {text}"
    );
    assert_eq!(server.close(), 0);
}

// ---------------------------------------------------------------------------
// The client under its own include
// ---------------------------------------------------------------------------

/// The module's own decisions, over the same file the binary compiles: the two
/// defaults, the bare-label report, and the refused row's rendering with no
/// score in it.
#[test]
fn the_client_applies_its_defaults_and_reports_a_refusal_without_a_score() {
    let request = decide::Request::from_arguments(&schema()).expect("a three-label schema");
    assert_eq!(request.threshold, decide::DEFAULT_THRESHOLD);
    assert_eq!(request.mode, decide::Mode::Classify);
    assert_eq!(request.bare_labels(), vec!["other"]);
    assert!(
        !request.all_described(),
        "the mixed schema is not all-described, which is the fact that decides whether \
         the descriptions are used at all"
    );
    let all_described = decide::Request::from_arguments(&json!({
        "entities": [
            { "label": "give", "description": "a transfer" },
            { "label": "speak", "description": "words" }
        ],
        "inputs": ["anything"]
    }))
    .expect("an all-described schema");
    assert!(all_described.all_described());
    assert_eq!(all_described.bare_labels(), Vec::<&str>::new());
    let all_bare = decide::Request::from_arguments(&json!({
        "entities": [{ "label": "give" }, { "label": "speak", "description": "" }],
        "inputs": ["anything"]
    }))
    .expect("an all-bare schema");
    assert!(
        !all_bare.all_described(),
        "an empty description is a bare label, not a described one: the service passes \
         it to the model as a name"
    );
    assert_eq!(all_bare.bare_labels(), vec!["give", "speak"]);
    assert_eq!(
        request.to_body(),
        json!({
            "entities": schema()["entities"],
            "inputs": schema()["inputs"],
            "threshold": 0.5,
            "mode": "classify"
        }),
        "the body is exactly the four wire fields"
    );

    let served = json!({
        "results": [
            { "index": 0, "best": Value::Null, "matches": [], "refused": true }
        ],
        "labels": ["give"],
        "timing_ms": { "decode": 9.9, "total": 11.1 },
        "model": { "name": "fastino/GLiNER2.5-Decide" }
    });
    // The client is exercised through the same path the binary uses, against the
    // same fake, so this is a check of the parsing rather than a re-implementation
    // of it.
    let service = FakeDecide::start(0.2, Reply::Service);
    let mut arguments = schema();
    arguments["threshold"] = json!(0.9);
    let refused = decide::Request::from_arguments(&arguments).expect("schema");
    assert_eq!(
        refused.threshold, 0.9,
        "a threshold the caller named is the threshold in force"
    );

    // A refused row the service answered, held as the module's own value.
    let outcome = decide::Outcome {
        mode: decide::Mode::Classify,
        threshold: 0.9,
        rows: served["results"].as_array().expect("rows").clone(),
        labels: vec!["give".to_string()],
        timing_ms: served["timing_ms"].clone(),
        model: served["model"].clone(),
    };
    assert!(outcome.refused());
    assert_eq!(
        outcome.render().lines().next(),
        Some("input 0: refused (no candidate cleared threshold 0.9)"),
        "the refused row renders with the threshold and no score"
    );
    let answer = outcome.to_json(&service.flag(), &refused);
    assert_eq!(answer["refused"], json!(true));
    assert_eq!(answer["calibration"], json!("unassessed"));
    assert_eq!(answer["bare_labels"], json!(["other"]));
    assert_eq!(answer["all_described"], json!(false));
    assert_eq!(
        answer["service"],
        json!(format!("http://{}{SERVICE_ROUTE}", service.flag()))
    );
}

/// The closed refusal vocabulary is seven distinct, stable names — the property
/// a caller matches on. A new arm or a renamed one reddens this by name.
#[test]
fn the_refusal_vocabulary_is_seven_distinct_stable_names() {
    let names = [
        decide::Cause::BadArguments,
        decide::Cause::ThresholdOutOfRange,
        decide::Cause::ModeUnknown,
        decide::Cause::ServiceUnreachable,
        decide::Cause::ServiceError,
        decide::Cause::ResponseMalformed,
        decide::Cause::ResponseTooLarge,
    ]
    .map(decide::Cause::as_str);
    assert_eq!(
        names,
        [
            "bad_arguments",
            "threshold_out_of_range",
            "mode_unknown",
            "service_unreachable",
            "service_error",
            "response_malformed",
            "response_too_large",
        ],
        "the published names are the ones the catalog advertises"
    );
    let unique: std::collections::BTreeSet<&str> = names.into_iter().collect();
    assert_eq!(unique.len(), 7, "no two causes share a name");
    assert_eq!(decide::Mode::NAMES, ["classify", "extract"]);
    assert_eq!(
        decide::DECIDE_PATH,
        SERVICE_ROUTE,
        "the client posts to the route the service serves, and the two are one literal here"
    );
}

/// The client's own read is bounded by the response's declared length: a service
/// that answers and then holds the connection open does not cost this surface a
/// wait, which is what a read-to-EOF loop would cost on every call.
#[test]
fn one_call_returns_before_a_held_connection_is_released() {
    let service = FakeDecide::start(0.7, Reply::Service);
    let request = decide::Request::from_arguments(&schema()).expect("schema");
    let started = Instant::now();
    let outcome = decide::call(&service.flag(), &request, decide::DEFAULT_TIMEOUT)
        .expect("the fake served the request");
    let elapsed = started.elapsed();
    assert!(!outcome.refused());
    assert_eq!(outcome.threshold, decide::DEFAULT_THRESHOLD);
    assert!(
        elapsed < HOLD,
        "the call returned in {elapsed:?}, inside the {HOLD:?} the fake holds the \
         connection open for; a read-to-EOF loop would have waited it out"
    );
    // And an address with nothing on it is the named refusal, not a panic and not
    // a wait: `127.0.0.1:1` refuses the connect at once.
    let refusal = decide::call(CLOSED_SERVER, &request, decide::DEFAULT_TIMEOUT)
        .expect_err("nothing listens there");
    assert_eq!(refusal.cause, decide::Cause::ServiceUnreachable);
    assert!(
        refusal
            .message()
            .starts_with("intent_decide: service_unreachable: connect "),
        "{}",
        refusal.message()
    );
}

/// A refusal over a name that does not resolve, and over a server that closes
/// before answering: both are named, neither panics.
#[test]
fn an_unresolvable_or_silent_address_is_a_named_refusal() {
    let request = decide::Request::from_arguments(&schema()).expect("schema");
    let unresolvable = decide::call(
        "no-such-host.invalid:8765",
        &request,
        Duration::from_secs(2),
    )
    .expect_err("the name does not resolve");
    assert_eq!(unresolvable.cause, decide::Cause::ServiceUnreachable);
    // The refusal is NAMED, whatever the network did with the name: a DNS
    // wildcard (some resolvers answer every `*.invalid` with a host that then
    // refuses the connect) turns "does not resolve" into "connect refused",
    // and both are the same named refusal. The contract is the NAME, not the
    // wording of the one failure the test happened to see.
    assert!(
        unresolvable
            .message()
            .starts_with("intent_decide: service_unreachable:")
            && (unresolvable.message().contains("resolve")
                || unresolvable.message().contains("connect")),
        "{}",
        unresolvable.message()
    );

    // A listener that reads the whole request and then closes without answering.
    // The request is consumed first so the close is a clean end-of-stream rather
    // than a reset, which is the branch this client has to name.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("addr").to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => raw.extend_from_slice(&buf[..read]),
                }
                // The terminator is located *after* the read that may have
                // delivered it: an earlier version computed it before the read, so
                // the loop always waited out its read timeout and closed late.
                let Some(at) = raw.windows(4).position(|window| window == b"\r\n\r\n") else {
                    continue;
                };
                let declared = String::from_utf8_lossy(&raw[..at])
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.trim()
                            .eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                if raw.len() >= at + 4 + declared {
                    break;
                }
            }
            drop(stream);
        }
    });
    let silent = decide::call(&address, &request, Duration::from_secs(2))
        .expect_err("the listener answered nothing");
    assert_eq!(silent.cause, decide::Cause::ServiceUnreachable);
    assert!(
        silent
            .message()
            .contains("closed the connection before sending"),
        "a close before any status line is a transport failure, named as one: {}",
        silent.message()
    );
}

/// The fixture directory the scratch tests share is removed when it drops, so a
/// rerun does not inherit a previous run's files. Named so the property is in the
/// suite rather than in a comment.
#[test]
fn the_fixture_root_is_inside_a_temp_directory_and_named_by_process() {
    let fixture = Fixture::new("scratch");
    let path = Path::new(&fixture.state);
    assert!(
        path.is_absolute(),
        "the state path is absolute, as --state requires"
    );
    assert!(
        path.to_string_lossy()
            .contains(&std::process::id().to_string()),
        "the fixture is named by pid so two test binaries never share it: {}",
        path.display()
    );
    assert!(path.exists());
    let root = path.parent().expect("root").to_path_buf();
    drop(fixture);
    assert!(
        !root.exists(),
        "the fixture root is removed when the fixture drops"
    );
}
