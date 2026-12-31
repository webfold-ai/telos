//! The managed-session contract core, over the native record.
//!
//! **No model provider is involved in any of these.** The contract core admits
//! an input into the native write-ahead claim and reads the record back; it
//! never drives a turn, so a mock provider would prove nothing this module
//! claims. Every assertion below is about the native journal: the rows it
//! holds, the digest chain over them, and the fold this module derives from
//! them.

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

static N: AtomicU64 = AtomicU64::new(0);

const CREDENTIAL: &str = "session-endpoint-credential";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "telos-session-endpoint-{label}-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).unwrap();
    Dir(path)
}

fn endpoint(dir: &Dir) -> SessionEndpoint {
    SessionEndpoint::new(&dir.0, Some(CREDENTIAL.to_string()), ApprovalMode::Guarded)
}

fn request<'a>(method: &'a str, path: &'a str, body: &'a str) -> Request<'a> {
    Request {
        method,
        path,
        query: "",
        body: body.as_bytes(),
        credential: Some(CREDENTIAL),
    }
}

fn post<'a>(path: &'a str, body: &'a str) -> Request<'a> {
    request("POST", path, body)
}

fn get<'a>(path: &'a str) -> Request<'a> {
    request("GET", path, "")
}

/// Create a session and return its canonical id.
fn create(endpoint: &SessionEndpoint) -> String {
    let (status, body) = endpoint.respond(&post("/v1/sessions", "{}"));
    assert_eq!(status, 201, "{body}");
    body["session"]["id"]
        .as_str()
        .expect("the create answer names the session")
        .to_string()
}

fn session_path(id: &str) -> String {
    format!("/v1/sessions/{id}")
}

fn inputs_path(id: &str) -> String {
    format!("/v1/sessions/{id}/inputs")
}

fn events_path(id: &str) -> String {
    format!("/v1/sessions/{id}/events")
}

/// The record's own events, read through the native resume.
fn record_events(dir: &Dir, id: &str) -> Vec<Event> {
    let record = dir.0.join(SESSIONS_SUBDIR).join(id).join(RECORD_NAME);
    telos_agent::eventlog::resume(&record)
        .expect("the record resumes")
        .events
}

#[test]
fn the_created_session_is_named_by_the_record_itself() {
    let dir = workdir("create");
    let endpoint = endpoint(&dir);
    let (status, body) = endpoint.respond(&post("/v1/sessions", r#"{"title":"t"}"#));
    assert_eq!(status, 201, "{body}");
    let id = body["session"]["id"].as_str().unwrap().to_string();
    assert!(
        id.starts_with("s-"),
        "the canonical id is server-issued: {id}"
    );
    // The record names the id: this is what makes it server-verified.
    let events = record_events(&dir, &id);
    let recorded = events.iter().find_map(|event| match &event.kind {
        EventKind::SessionStarted(started) => Some(started.session_id.clone()),
        _ => None,
    });
    assert_eq!(recorded.as_deref(), Some(id.as_str()));
    // And the status read resolves the same id to the same session.
    let (status, body) = endpoint.respond(&get(&session_path(&id)));
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["session"]["id"], id);
    assert_eq!(body["session"]["state"], "ready");
    assert_eq!(body["session"]["generation"], 1);
}

#[test]
fn two_mints_in_the_same_second_are_different_ids() {
    // The old shape (`s-<seconds>-<pid>`) collided inside one process inside
    // one second, so a long-lived server refused its own second session.
    let first = mint_session_id();
    let second = mint_session_id();
    assert_ne!(first, second, "a canonical id cannot collide");
    assert!(first.starts_with("s-") && second.starts_with("s-"));
}

#[test]
fn an_unknown_session_is_refused_by_name() {
    let dir = workdir("unknown");
    let endpoint = endpoint(&dir);
    let (status, body) = endpoint.respond(&get("/v1/sessions/s-nope"));
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"], "unknown_session");
}

#[test]
fn a_rewritten_record_is_refused_before_the_id_is_compared() {
    let dir = workdir("mismatch");
    let endpoint = endpoint(&dir);
    let id = create(&endpoint);
    // A record whose rows were rewritten is a record whose digest chain does
    // not verify, so it is refused as a record before anything else is read.
    let record = dir.0.join(SESSIONS_SUBDIR).join(&id).join(RECORD_NAME);
    let text = std::fs::read_to_string(&record).unwrap();
    let mut rewritten = Vec::new();
    for line in text.lines() {
        let mut value: Value = serde_json::from_str(line).unwrap();
        if let Some(started) = value.get_mut("session_id") {
            *started = Value::String("s-other".to_string());
        }
        rewritten.push(value.to_string());
    }
    std::fs::write(&record, format!("{}\n", rewritten.join("\n"))).unwrap();
    let (status, body) = endpoint.respond(&get(&session_path(&id)));
    assert_eq!(status, 500, "{body}");
    assert_eq!(body["error"], "record");
}

#[test]
fn the_event_cursor_is_exclusive_and_never_repeats_itself() {
    let dir = workdir("cursor");
    let endpoint = endpoint(&dir);
    let id = create(&endpoint);
    let (status, body) = endpoint.respond(&post(
        &inputs_path(&id),
        r#"{"input_id":"i-1","text":"hello"}"#,
    ));
    assert_eq!(status, 200, "{body}");

    let (status, body) = endpoint.respond(&get(&events_path(&id)));
    assert_eq!(status, 200, "{body}");
    let rows = body["events"].as_array().unwrap();
    assert!(rows.len() >= 3, "the record's rows are all here: {rows:?}");
    let first = rows[0]["rev"].as_u64().unwrap();
    assert_eq!(
        first, 1,
        "the wire revision is counted from one, so `after=0` reads everything"
    );
    let next = body["next_cursor"].as_u64().unwrap();
    assert_eq!(next, rows[rows.len() - 1]["rev"].as_u64().unwrap());

    // Feeding the cursor back reads nothing twice.
    let (_, body) = endpoint.respond(&Request {
        method: "GET",
        path: &events_path(&id),
        query: &format!("after={next}"),
        body: &[],
        credential: Some(CREDENTIAL),
    });
    assert_eq!(body["events"].as_array().unwrap().len(), 0);
    assert_eq!(body["next_cursor"].as_u64().unwrap(), next);
}

#[test]
fn a_cursor_past_the_record_is_refused_by_name() {
    let dir = workdir("cursor-past");
    let endpoint = endpoint(&dir);
    let id = create(&endpoint);
    let (_, body) = endpoint.respond(&Request {
        method: "GET",
        path: &events_path(&id),
        query: "after=9999",
        body: &[],
        credential: Some(CREDENTIAL),
    });
    assert_eq!(body["error"], "unknown_cursor");
}

#[test]
fn an_input_is_idempotent_by_the_callers_own_id() {
    let dir = workdir("idempotent");
    let endpoint = endpoint(&dir);
    let id = create(&endpoint);
    let body = r#"{"input_id":"i-1","text":"hello"}"#;

    let (status, first) = endpoint.respond(&post(&inputs_path(&id), body));
    assert_eq!(status, 200, "{first}");
    assert_eq!(first["replayed"], false);
    let rev = first["input_rev"].as_u64().unwrap();

    // The redelivery is answered from the record: the same revision, and
    // nothing written.
    let (status, second) = endpoint.respond(&post(&inputs_path(&id), body));
    assert_eq!(status, 200, "{second}");
    assert_eq!(second["replayed"], true);
    assert_eq!(second["input_rev"].as_u64().unwrap(), rev);

    // The record carries exactly one claim row for that id.
    let claims = record_events(&dir, &id)
        .iter()
        .filter(|event| matches!(event.kind, EventKind::InboxClaimed(_)))
        .count();
    assert_eq!(claims, 1, "a redelivery admits nothing");
}

#[test]
fn the_same_input_id_with_another_body_is_a_conflict() {
    let dir = workdir("conflict");
    let endpoint = endpoint(&dir);
    let id = create(&endpoint);
    let (status, _) = endpoint.respond(&post(
        &inputs_path(&id),
        r#"{"input_id":"i-1","text":"hello"}"#,
    ));
    assert_eq!(status, 200);
    let (status, body) = endpoint.respond(&post(
        &inputs_path(&id),
        r#"{"input_id":"i-1","text":"something else"}"#,
    ));
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["error"], "input_id_conflict");
}

#[test]
fn a_stale_generation_is_refused_and_a_future_one_too() {
    let dir = workdir("generation");
    let endpoint = endpoint(&dir);
    let id = create(&endpoint);
    let (_, body) = endpoint.respond(&get(&session_path(&id)));
    let generation = body["session"]["generation"].as_u64().unwrap();
    assert_eq!(generation, 1);

    // A write advances the generation: the record has been written by a
    // second run.
    let (status, body) = endpoint.respond(&post(
        &inputs_path(&id),
        r#"{"input_id":"i-1","text":"hello"}"#,
    ));
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["generation"].as_u64().unwrap(), 2);

    // The generation the caller read is now behind the record.
    let (status, body) = endpoint.respond(&post(
        &inputs_path(&id),
        r#"{"input_id":"i-2","text":"late","generation":1}"#,
    ));
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["error"], "stale_generation");

    // And a generation the record has not reached is refused too.
    let (status, body) = endpoint.respond(&post(
        &inputs_path(&id),
        r#"{"input_id":"i-3","text":"early","generation":99}"#,
    ));
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["error"], "unknown_generation");
}

#[test]
fn a_turn_left_open_by_a_gone_run_reads_outcome_unknown() {
    let dir = workdir("restart");
    let endpoint = endpoint(&dir);
    let id = create(&endpoint);
    let record = dir.0.join(SESSIONS_SUBDIR).join(&id).join(RECORD_NAME);

    // A run opens a turn and never closes it: the process is gone.
    let mut log = EventLog::open(&record).unwrap();
    log.append(EventKind::TurnStarted(telos_agent::types::TurnStarted {
        turn: 1,
        input: TurnInput::User {
            text: "work".into(),
        },
    }))
    .unwrap();
    drop(log);

    let (status, body) = endpoint.respond(&get(&session_path(&id)));
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["session"]["state"], "running");

    // The next run opens the record: the turn is now owned by a run that is
    // gone, so its outcome was never observed.
    let (status, body) = endpoint.respond(&post(
        &inputs_path(&id),
        r#"{"input_id":"i-1","text":"hello"}"#,
    ));
    assert_eq!(status, 200, "{body}");
    let (status, body) = endpoint.respond(&get(&session_path(&id)));
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["session"]["state"], "outcome_unknown");
}

#[test]
fn the_decision_route_answers_with_the_native_decision_names() {
    let dir = workdir("decision");
    let endpoint = endpoint(&dir);
    let id = create(&endpoint);
    // The record asks no call, so the native decision seam refuses by its own
    // name: there is no question to answer.
    let (status, body) = endpoint.respond(&post(
        &format!("/v1/sessions/{id}/interactions/call-1/decision"),
        r#"{"decision":"approve","request_id":"r-1"}"#,
    ));
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["error"], "no_pending_question");
}

#[test]
fn an_unknown_path_is_refused_by_name() {
    let dir = workdir("path");
    let endpoint = endpoint(&dir);
    let (status, body) = endpoint.respond(&get("/v1/nope"));
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"], "not_found");
}

#[test]
fn a_body_over_the_bound_is_refused_whole() {
    let dir = workdir("body");
    let endpoint = endpoint(&dir);
    let body = "x".repeat(MAX_BODY_BYTES + 1);
    let (status, answer) = endpoint.respond(&post("/v1/sessions", &body));
    assert_eq!(status, 413, "{answer}");
    assert_eq!(answer["error"], "body_too_large");
}

#[test]
fn an_unknown_field_in_the_body_is_refused_rather_than_ignored() {
    let dir = workdir("unknown-field");
    let endpoint = endpoint(&dir);
    let (status, body) = endpoint.respond(&post("/v1/sessions", r#"{"nope":1}"#));
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], "malformed");
}

#[test]
fn the_session_list_names_the_sessions_this_work_directory_holds() {
    let dir = workdir("list");
    let endpoint = endpoint(&dir);
    let id = create(&endpoint);
    let (status, body) = endpoint.respond(&get("/v1/sessions"));
    assert_eq!(status, 200, "{body}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0], id);
}

#[test]
fn managed_authority_and_posture_are_required() {
    let dir = workdir("managed-auth");
    let endpoint = endpoint(&dir);
    let mut request = post("/v1/sessions", "{}");
    request.credential = None;
    assert_eq!(endpoint.respond(&request).0, 401);
    assert_eq!(
        endpoint
            .respond(&post("/v1/sessions", r#"{"mode":"sovereign"}"#))
            .0,
        403
    );
    assert!(!endpoint.sessions().exists());
    let id = create(&endpoint);
    let path = session_path(&id);
    let mut request = get(&path);
    request.credential = Some("wrong");
    assert_eq!(endpoint.respond(&request).0, 401);
}

#[test]
fn replay_precedes_generation_fence_but_new_input_cannot_overtake() {
    let dir = workdir("managed-replay");
    let endpoint = endpoint(&dir);
    let id = create(&endpoint);
    let path = inputs_path(&id);
    let body = r#"{"input_id":"first","text":"hello","generation":1}"#;
    assert_eq!(endpoint.respond(&post(&path, body)).0, 200);
    let (code, replay) = endpoint.respond(&post(&path, body));
    assert_eq!(code, 200);
    assert_eq!(replay["replayed"], true);
    let (code, refused) = endpoint.respond(&post(
        &path,
        r#"{"input_id":"second","text":"hello","generation":2}"#,
    ));
    assert_eq!(code, 409);
    assert_eq!(refused["error"], "input_pending");
    assert_eq!(
        telos_agent::eventlog::pending_claims(&record_events(&dir, &id)).len(),
        1
    );
}

#[test]
fn admission_uses_the_same_writer_exclusion_as_execution() {
    let dir = workdir("managed-lock");
    let endpoint = endpoint(&dir);
    let id = create(&endpoint);
    let session = endpoint.sessions().join(&id);
    let guard = crate::session_writer::SessionWriter::take(&session).unwrap();
    let path = inputs_path(&id);
    let body = r#"{"input_id":"first","text":"hello"}"#;
    let (code, refused) = endpoint.respond(&post(&path, body));
    assert_eq!(code, 409);
    assert_eq!(refused["error"], "session_locked");
    drop(guard);
    assert_eq!(endpoint.respond(&post(&path, body)).0, 200);
}
