//! peregrine native module — the FFI surface that pi loads in-process.
//!
//! ATTR: shadows (subset of) upstream/packages/natives/native/index.d.ts
//!       (3,412 LOC). Peregrine surface is ~270 LOC exporting 7 #[napi]
//!       functions instead of the upstream's full napi-rs surface. Only
//!       the Peregrine-substrate-relevant subset is exposed:
//!         - ping / memory_remember / memory_recall
//!         - gate_evaluate / event_append / ont_session_start / capture_create
//! Peregrine substrate: memoryfold (capture), wirefold::Table (memory),
//!   iotadb::ontology::OntologyStore (ontology), verdict::Choice (gate), kleis AOF
//!   (events), iotadb::memory::git_history (capture refs).
//! Per the user's direction: 'given the fact that we have such a large
//! ecosystem of rust in our work, we should be moving as much as possible out
//! of pi's ts code'. This is the FFI layer that lets pi drop into the Peregrine
//! substrate directly — no daemon socket, no CLI process spawn, no shim TS that
//! round-trips through a child_process. pi's extension code becomes a 5-line
//! `require('peregrine')`.
//!
//! The state is a `OnceLock<PeregrineState>` — the in-process substrate the
//! recursive daemon (commit `c851147`) holds. Each `#[napi]` function is one
//! fold dispatch into that state, O(1) hashtable op on wirefold's `Table`
//! per the user's "O(1) streaming + fold" direction. The full lifecycle —
//! cold_start, replay, fold-on-request — lives in the Rust side; JS gets a
//! stateless function surface.

use std::path::PathBuf;

// Snapcompact frame rendering (lifted from crates/pi-natives/src/snapcompact.rs).
pub mod js;
pub mod snapcompact;
pub mod task;
pub mod prof;
use std::sync::{Mutex, OnceLock};

use napi::bindgen_prelude::*;
use napi_derive::napi;

use peregrine::PeregrineState;

fn str_err<E: Into<String>>(e: E) -> napi::Error {
    let msg: String = e.into();
    #[derive(Debug)]
    struct Msg(String);
    impl std::fmt::Display for Msg {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "{}", self.0)
        }
    }
    impl std::error::Error for Msg {}
    napi::Error::from_reason(Msg(msg).to_string())
}

static STATE: OnceLock<Mutex<PeregrineState>> = OnceLock::new();

fn state() -> &'static Mutex<PeregrineState> {
    STATE.get_or_init(|| Mutex::new(PeregrineState::new()))
}

fn to_napi<E: std::fmt::Display>(e: E) -> napi::Error {
    napi::Error::from_reason(format!("{e}"))
}

/// Peregrine hit — one row of a memory_recall response. `score` is the
/// ontology-walk intersection count (the folded scoring is the "ontology
/// replaces BM25" point — one fold dispatch per query token, no linear scan).
#[napi(object)]
pub struct Hit {
    pub id: String,
    pub score: u32,
    pub text: String,
    pub source_id: Option<String>,
}

/// Peregrine checkpoint — the durable ref + bounded metadata returned by
/// `peregrine checkpoint create`. Mirrors iotadb::memory::git_history::Checkpoint.
#[napi(object)]
pub struct Checkpoint {
    pub commit: String,
    pub created_at: String,
    pub changed_files: u32,
    pub sessions: u32,
}

/// Memory ops — one fold-dispatch per call into the in-process PeregrineState.
#[napi]
pub fn memory_remember(
    repo: String,
    text: String,
    session: u32,
    source: Option<String>,
) -> Result<String> {
    let mut s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    s.memory_remember(&PathBuf::from(repo), &text, session as usize, source.as_deref())
        .map_err(to_napi)
}

#[napi]
pub fn memory_recall(repo: String, query: String, k: u32) -> Result<Vec<Hit>> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    let hits = s.memory_recall(&PathBuf::from(repo), &query, k as usize);
    Ok(hits
        .into_iter()
        .map(|(id, score, text)| Hit {
            id,
            score: score as u32,
            text,
            source_id: None, // (Phase 2: surface source_id from the ontology row)
        })
        .collect())
}

/// Gate — structural classification plus any configured deny patterns.
/// Returns `{ allowed: true }` or `{ allowed: false, reason: "..." }`.
#[napi(object)]
pub struct GateResult {
    pub allowed: bool,
    pub reason: Option<String>,
}

#[napi]
pub fn gate_evaluate(tool: String, command: String) -> Result<GateResult> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    Ok(match s.gate_evaluate(&tool, &command) {
        Ok(()) => GateResult { allowed: true, reason: None },
        Err(reason) => GateResult {
            allowed: false,
            reason: Some(reason),
        },
    })
}

/// Gate — structural risk classification. Returns the tier, score, and contributing findings.
///
/// The TS extension used to carry its own copy of this logic, which meant two implementations
/// of the same policy in two languages with nothing keeping them in sync — the same three regexes
/// had already been copy-pasted between `state.rs` and `extensions/peregrine-gate.ts`, which is how
/// the same substring bug existed in both places at once. The classifier now lives once, in
/// `gate_risk`, and this binding is how the extension reaches it in-process.
#[napi(object)]
pub struct GateFinding {
    pub rule: String,
    pub reason: String,
    pub weight: u32,
}

#[napi(object)]
pub struct GateVerdict {
    /// "allow" | "ask" | "approve"
    pub tier: String,
    pub score: u32,
    pub findings: Vec<GateFinding>,
}

#[napi]
pub fn gate_classify(command: String) -> GateVerdict {
    let v = peregrine::gate_risk::classify(&command);
    GateVerdict {
        tier: match v.tier {
            peregrine::gate_risk::Tier::Allow => "allow".to_string(),
            peregrine::gate_risk::Tier::Ask => "ask".to_string(),
            peregrine::gate_risk::Tier::Approve => "approve".to_string(),
        },
        score: v.score,
        findings: v
            .findings
            .into_iter()
            .map(|f| GateFinding {
                rule: f.rule,
                reason: f.reason,
                weight: f.weight,
            })
            .collect(),
    }
}

/// Event — append to the per-repo event AOF. One fold-dispatch.
#[napi]
pub fn event_append(repo: String, kind: String, body: String) -> Result<()> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    s.event_append(&PathBuf::from(repo), &kind, &body)
        .map_err(to_napi)
}

/// Ontology — project a session into the iotaDB-backed ontology. One
/// hashtable op (iotaDB's OntologyStore::put_row) per call.
#[napi]
pub fn ont_session_start(repo: String, provider: String, session_id: String) -> Result<()> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    s.ont_session_start(&PathBuf::from(repo), &provider, &session_id)
        .map_err(to_napi)
}

/// Capture — write a Peregrine checkpoint ref (iotadb::memory::git_history hashes
/// the JSON blob to refs/memoryfold/checkpoints/<commit>).
#[napi]
pub fn capture_create(
    repo: String,
    inventory: String,
    asserted: Vec<String>,
) -> Result<Checkpoint> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    let inventory_owned = inventory;
    let asserted_ref: Vec<String> = asserted;
    let c = s
        .capture_create(&PathBuf::from(repo), &inventory_owned, &asserted_ref)
        .map_err(to_napi)?;
    Ok(Checkpoint {
        commit: c.commit,
        created_at: c.created_at,
        changed_files: c.changed_files.len() as u32,
        sessions: c.sessions.len() as u32,
    })
}

/// Ping — verifies the native module is loaded and the in-process state is
/// reachable. Returns `"peregrine-recursive"`. Used by the pi extension smoke
/// test to confirm the FFI is wired.
#[napi]
pub fn ping() -> &'static str {
    "peregrine-recursive"
}

/// Event entry — one row of an `event_list` response.
#[napi(object)]
pub struct EventEntry {
    pub kind: String,
    pub body: String,
    pub at: String,
}

/// Read the per-repo event AOF. Replaces
/// `upstream/packages/coding-agent/src/session/agent-session-events.ts`
/// (77 LOC) which streamed events over MCP-JSON. Peregrine's kleis AOF is
/// closed-form: one line per event, O(1) per read after a single fs::read
/// at cold start.
#[napi]
pub fn event_list(repo: String, kind: Option<String>, limit: u32) -> Result<Vec<EventEntry>> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    s.event_list(&PathBuf::from(repo), kind.as_deref(), limit as usize)
        .map(|v| v.into_iter().map(|e| EventEntry { kind: e.kind, body: e.body, at: e.at }).collect())
        .map_err(to_napi)
}

/// One Peregrine session row — what the upstream's `peregrine_session` table
/// would have held. Peregrine's session storage is closed-form: in-process
/// `OnceLock<Mutex<>>` with the `peregrine_dir/.ptyktos/VERSION` schema.
#[napi(object)]
pub struct SessionInfo {
    pub session_id: String,
    pub provider: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub n_events: u32,
}

/// End-of-session summary. Replaces the upstream's `peregrine_session.ended_at`
/// + `n_events` aggregation logic that lives at
/// `upstream/packages/coding-agent/src/session/agent-session-events.ts:62`
/// (one of the 89 files in `session/`, ~77 LOC for the event log + the
/// aggregation that Peregrine collapses into one Rust fold-dispatch).
#[napi]
pub fn session_end(
    repo: String,
    session_id: String,
    ended_at_unix: i64,
) -> Result<SessionInfo> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    let r = s.session_end(&PathBuf::from(repo), &session_id, ended_at_unix as u64)
        .map_err(to_napi)?;
    Ok(SessionInfo {
        session_id: r.session_id,
        provider: r.provider,
        started_at: r.started_at,
        ended_at: r.ended_at,
        n_events: r.n_events,
    })
}

/// One Peregrine compaction result — when RRSI selection runs against the
/// session, this returns whether the new harness candidate is admissible.
/// Replaces the per-provider compaction dispatch in
/// `upstream/packages/agent/src/compaction/{openai,anthropic,branch-summarization,pruning,shake}.ts`
/// (6,706 LOC) with one Peregrine fold-dispatch over the RRSI selection
/// substrate in `iotadb::memory::auto::rrsi::selection`.
#[napi(object)]
pub struct CompactionDecision {
    pub admissible: bool,
    pub reason: String,
    pub delta_s: f64,
    pub delta_c: f64,
    pub nu: f64,
}

#[napi]
pub fn compaction_select(
    repo: String,
    candidate_s: f64,
    candidate_c: Option<f64>,
    incumbent_s: f64,
    delta: f64,
) -> Result<CompactionDecision> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    let d = s.compaction_select(
        &PathBuf::from(repo),
        candidate_s,
        candidate_c,
        incumbent_s,
        delta,
    )
    .map_err(to_napi)?;
    Ok(CompactionDecision {
        admissible: d.admissible,
        reason: d.reason,
        delta_s: d.delta_s,
        delta_c: d.delta_c,
        nu: d.nu,
    })
}

/// Wirefold featurize — text → fixed-length feature vector. Replaces
/// `upstream/packages/agent/src/compaction/utils.ts:featurize()` (line 48)
/// and the related feature extraction in
/// `upstream/packages/coding-agent/src/mnemopi/src/mcp-tools.ts:featurize()`.
/// The modelfold substrate does this closed-form (fnv1a hash mod buckets,
/// O(N) where N is the word count).
#[napi]
pub fn featurize(text: String, n_buckets: u32) -> Result<Vec<f64>> {
    Ok(peregrine::PeregrineState::featurize(&text, n_buckets as usize))
}

/// One Peregrine AutoUnit decision — closed-form classify(text). Replaces
/// `upstream/packages/agent/src/agent-loop.ts:decide_dispatch()` (one
/// line in the 3,808 LOC loop file). The `unit_b64` is the bytes of a
/// previously-distilled AutoUnit (from `AutoUnit::to_bytes()`); if empty,
/// the call short-circuits with `Decision::Deopt`.
#[napi(object)]
pub struct DecideOutput {
    pub kind: String,
    pub class: u32,
    pub proba: f64,
    pub score: f64,
    pub confidence: f64,
}

#[napi]
pub fn decide(unit_b64: String, text: String) -> Result<DecideOutput> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    let r = s.decide(unit_b64, &text).map_err(to_napi)?;
    Ok(DecideOutput {
        kind: r.kind,
        class: r.class,
        proba: r.proba,
        score: r.score,
        confidence: r.confidence,
    })
}

/// TypeSafe `Score` primitive.
#[napi(object)]
pub struct ScoreOutput {
    pub score: f64,
    pub confidence: f64,
}

#[napi]
pub fn decide_score(unit_b64: String, text: String) -> Result<ScoreOutput> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    let r = s.decide_score(unit_b64, &text).map_err(to_napi)?;
    Ok(ScoreOutput { score: r.score, confidence: r.confidence })
}

/// TypeSafe `Noul` primitive.
#[napi(object)]
pub struct NoulOutput {
    pub proba: f64,
}

#[napi]
pub fn decide_noul(unit_b64: String, text: String) -> Result<NoulOutput> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    let r = s.decide_noul(unit_b64, &text).map_err(to_napi)?;
    Ok(NoulOutput { proba: r.proba })
}

/// Distill an AutoUnit from a witness corpus. Replaces
/// `upstream/packages/coding-agent/src/mnemopi/src/mcp-tools.ts:distill()`.
#[napi]
pub fn distill(witnesses_json: String, cfg_json: String) -> Result<String> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    s.distill(witnesses_json, cfg_json).map_err(to_napi)
}

/// Token estimate — chars/4 heuristic. Replaces
/// `upstream/packages/agent/src/compaction/utils.ts:transcript_tokens`.
#[napi]
pub fn token_estimate(text: String) -> Result<u32> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    s.token_estimate(&text).map_err(to_napi)
}

/// Session fork — multi-agent fan-out. Replaces
/// `upstream/packages/coding-agent/src/session/turn-recovery.ts:2931`.
#[napi(object)]
pub struct ForkOutput {
    pub parent_session_id: String,
    pub fork_id: String,
    pub n_events: u32,
}

#[napi]
pub fn session_fork(repo: String, parent_session_id: String) -> Result<ForkOutput> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    let repo_path = PathBuf::from(&repo);
    let fork_id = s
        .session_fork(&repo_path, parent_session_id.clone())
        .map_err(to_napi)?;
    let n_events = s
        .event_list(&repo_path, None, usize::MAX)
        .map(|v| v.len() as u32)
        .unwrap_or(0);
    Ok(ForkOutput { parent_session_id, fork_id, n_events })
}

/// Telemetry event — structured append. Replaces
/// `upstream/packages/agent/src/telemetry.ts` (2,114 LOC of OTel).
#[napi]
pub fn telemetry_event(
    repo: String,
    kind: String,
    body: String,
    attrs_json: Option<String>,
) -> Result<()> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    s.telemetry_event(&PathBuf::from(repo), kind, body, attrs_json)
        .map_err(to_napi)
}

/// Peregrine threat scan — regex-based secrets + PII redaction. Replaces
/// `upstream/packages/coding-agent/src/security/security-scan.ts` (~290 LOC
/// of TS) and the syndesi `SecretLaw`+`PiiLaw` patterns. The full syndesi
/// threat gate is 3,311 LOC; this is the closed-form Peregrine subset of
/// the most common patterns (AWS keys, GitHub PATs, Stripe keys, OpenAI
/// keys, Slack tokens, emails, US phones, SSN, credit-card). Returns a
/// JSON array of findings `[{"law","kind","start","end","redaction"}]`.
#[napi]
pub fn threat_scan(text: String) -> Result<String> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    s.threat_scan(&text).map_err(to_napi)
}

/// Peregrine credential store — minimal in-memory store. Replaces
/// `upstream/packages/ai/src/auth/sqlite-credential-store.ts` (2,043 LOC
/// of TS) with one Rust map. Actions: store, load, delete, list.
#[napi(object)]
pub struct CredentialOutput {
    pub action: String,
    pub key: String,
    pub found: bool,
    pub value: String,
}

#[napi]
pub fn credential_store(
    action: String,
    key: String,
    value: String,
) -> Result<CredentialOutput> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    let r = s.credential_store(action, key, value).map_err(to_napi)?;
    Ok(CredentialOutput {
        action: r.action,
        key: r.key,
        found: r.found,
        value: r.value,
    })
}


// ── artifact publish (conduit artifact server) ─────────────────────────────
//
// Publishes content to the conduit artifact server (Plannotator-compatible,
// kleis::kvlog-backed) via the Plannotator staged-upload REST flow:
//   POST /v1/artifacts/uploads (create, by projectId)
//   POST /v1/artifacts/uploads/<id>/bytes/0 (base64 body)
//   POST /v1/artifacts/uploads/<id>/commit (immutable version)
//
// In-process `conduit::artifact::call_json` would drag the axum catalog-server
// graph into the .node bundle for what is network I/O either way — so this
// drives the same REST calls through curl (present on every host that runs
// the catalog server). Bodies go via `--data-binary @tempfile`: multi-MB
// base64 payloads blow the argv limit.
//
// Env: $CONDUIT_SERVICE_TOKEN (bearer), $PTYKTOS_ARTIFACT_URL (default
// http://127.0.0.1:8181), $PTYKTOS_ARTIFACT_PROJECT (project NAME, resolved
// by listing /projects and created if absent).

#[napi(object)]
pub struct ArtifactPublishOutput {
    pub ok: bool,
    pub artifact_id: String,
    pub error: String,
}

fn http_json(
    method: &str,
    url: &str,
    token: &str,
    body: Option<&str>,
) -> std::result::Result<String, String> {
    use std::io::Write;
    use std::process::Command;
    let tmp = std::env::temp_dir().join(format!("peregrine-art-{}", std::process::id()));
    let mut cmd = Command::new("curl");
    cmd.arg("-s").arg("-m").arg("120");
    match body {
        Some(b) => {
            let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
            f.write_all(b.as_bytes()).map_err(|e| e.to_string())?;
            cmd.arg("-X").arg(method)
                .arg("-H").arg(format!("Authorization: Bearer {token}"))
                .arg("-H").arg("Content-Type: application/json")
                .arg("--data-binary").arg(format!("@{}", tmp.display()));
        }
        None => {
            cmd.arg("-H").arg(format!("Authorization: Bearer {token}"));
        }
    }
    cmd.arg(url);
    let out = cmd.output().map_err(|e| format!("curl spawn: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let _ = std::fs::remove_file(&tmp);
    // An HTTP error body still exits 0 through curl — check the JSON envelope.
    let v: serde_json::Value = serde_json::from_str(stdout.trim())
        .map_err(|_| format!("non-JSON reply from {url}: {}", stdout.trim_end().chars().take(200).collect::<String>()))?;
    if let Some(e) = v.get("error").and_then(|e| e.as_str()) {
        return Err(format!("{url}: {e}"));
    }
    Ok(stdout)
}

#[napi]
pub fn artifact_publish(
    name: String,
    content: String,
    tags: Option<Vec<String>>,
) -> Result<ArtifactPublishOutput> {
    let token = std::env::var("CONDUIT_SERVICE_TOKEN").unwrap_or_default();
    if token.is_empty() {
        return Ok(ArtifactPublishOutput {
            ok: false,
            artifact_id: String::new(),
            error: "CONDUIT_SERVICE_TOKEN not set".into(),
        });
    }
    let server = std::env::var("PTYKTOS_ARTIFACT_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:8181".into())
        .trim_end_matches('/')
        .to_string();
    let project = std::env::var("PTYKTOS_ARTIFACT_PROJECT")
        .unwrap_or_else(|_| "peregrine-agents".into());
    let tags = tags.unwrap_or_default();
    let tags_json = serde_json::to_string(&tags).unwrap_or_else(|_| "[]".into());

    let publish = |project_id: &str| -> std::result::Result<String, String> {
        let bytes = content.as_bytes();
        let sha256 = wirefold::crypto::to_hex(&wirefold::crypto::sha256(bytes));
        // create
        let create_body = serde_json::json!({
            "projectId": project_id,
            "entryPath": name,
            "files": [{"path": name, "size": bytes.len(), "sha256": sha256,
                       "mediaType": "text/plain"}],
        })
        .to_string();
        let create = http_json("POST", &format!("{server}/v1/artifacts/uploads"), &token, Some(&create_body))?;
        let upload_id = serde_json::from_str::<serde_json::Value>(&create)
            .ok()
            .and_then(|v| v.pointer("/commit/uploadId").and_then(|s| s.as_str()).map(String::from))
            .ok_or_else(|| "create reply missing commit.uploadId".to_string())?;
        // bytes
        use wirefold::base64::Engine as _;
        let bytes_body = serde_json::json!({
            "data": wirefold::base64::engine::general_purpose::STANDARD.encode(bytes),
        })
        .to_string();
        http_json("POST", &format!("{server}/v1/artifacts/uploads/{upload_id}/bytes/0"), &token, Some(&bytes_body))?;
        // commit
        let commit_body = serde_json::json!({
            "uploadId": upload_id,
            "idempotencyKey": sha256,
            "target": {"kind": "new_artifact", "name": name, "tags": tags},
        })
        .to_string();
        let commit = http_json("POST", &format!("{server}/v1/artifacts/uploads/{upload_id}/commit"), &token, Some(&commit_body))?;
        let artifact_id = serde_json::from_str::<serde_json::Value>(&commit)
            .ok()
            .and_then(|v| {
                v.pointer("/artifact/current/artifactId")
                    .or_else(|| v.pointer("/artifact/id"))
                    .and_then(|s| s.as_str()).map(String::from)
            })
            .unwrap_or_default();
        Ok(artifact_id)
    };

    // Resolve the project by name (list, then create); retry the flow once on
    // a create race.
    let resolve = |name: &str| -> std::result::Result<String, String> {
        let list = http_json("GET", &format!("{server}/v1/artifacts/projects"), &token, None)?;
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&list) {
            if let Some(id) = v.get("projects").and_then(|p| p.as_array()).and_then(|arr| {
                arr.iter().find(|p| p.get("name").and_then(|n| n.as_str()) == Some(name))
                    .and_then(|p| p.get("id").and_then(|i| i.as_str()).map(String::from))
            }) {
                return Ok(id);
            }
        }
        let create = http_json("POST", &format!("{server}/v1/artifacts/projects"), &token,
            Some(&serde_json::json!({"name": name}).to_string()))?;
        serde_json::from_str::<serde_json::Value>(&create)
            .ok()
            .and_then(|v| v.pointer("/project/id").and_then(|s| s.as_str()).map(String::from))
            .ok_or_else(|| "project create reply missing project.id".to_string())
    };

    match resolve(&project).and_then(|pid| publish(&pid)) {
        Ok(artifact_id) => Ok(ArtifactPublishOutput { ok: true, artifact_id, error: String::new() }),
        Err(e) => Ok(ArtifactPublishOutput { ok: false, artifact_id: String::new(), error: e }),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Conformal-on-everything (guardfold) — Peregrine substrate's split-conformal
// admission guard exposed via napi. Every Peregrine extension can opt in to
// calibrated statistical decisions on its outputs by calling:
//   1. `conformal_calibrate(witnesses_json, alpha_milli)` once at startup
//   2. `conformal_admit(handle, text)` on every text-shaped output
//   3. `conformal_threshold(handle)` to introspect the calibrated threshold
//
// The handle is an opaque string (a monotonic u64 under the hood). The guard
// is held in a per-handle map inside PeregrineState; the handle is a key into
// that map. Guards are dropped on `conformal_drop(handle)` or Peregrine exit.
// ─────────────────────────────────────────────────────────────────────────────

/// Calibrate a split-conformal guard from a list of witness strings.
/// `witnesses_json` is a JSON array of strings (e.g. `["Alice lives in Berlin",
/// "Bob is the CEO of Acme"]`). `alpha_milli` is the miscoverage level in
/// milli-units (e.g. `100` = 10% — admits with probability ≥ 90% for in-
/// distribution inputs). Returns the handle (opaque string) used to query
/// `conformal_admit` later.
#[napi]
pub fn conformal_calibrate(witnesses_json: String, alpha_milli: u32) -> Result<String> {
    let witnesses: Vec<String> = serde_json::from_str(&witnesses_json)
        .map_err(|e| to_napi(format!("conformal_calibrate: parse witnesses JSON: {e}")))?;
    let sketches: Vec<guardfold::guard::Sketch> = witnesses
        .iter()
        .map(|w| guardfold::guard::Sketch::of(w))
        .collect();
    let guard = guardfold::guard::Guard::calibrate(sketches, alpha_milli);
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    Ok(s.conformal_insert(guard))
}

/// Test whether `text` is admitted by the guard identified by `handle`.
/// Returns `true` if the Jaccard distance to the nearest witness is within
/// the calibrated threshold; `false` otherwise (deopt to the next layer).
/// A handle that doesn't exist is a 0-distance error: returns `Ok(false)`.
#[napi]
pub fn conformal_admit(handle: String, text: String) -> Result<bool> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    let sketch = guardfold::guard::Sketch::of(&text);
    Ok(s.conformal_admit(&handle, &sketch))
}

/// Return the calibrated Jaccard distance threshold (the k-th smallest
/// leave-one-out distance from calibration, per ADR-0014's split-conformal
/// rule). Useful for the agent to introspect when it wants to know how
/// tight the guard is.
#[napi]
pub fn conformal_threshold(handle: String) -> Result<f64> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    Ok(s.conformal_threshold(&handle))
}

/// Drop a guard. Idempotent — dropping a non-existent handle is a no-op.
#[napi]
pub fn conformal_drop(handle: String) -> Result<()> {
    let mut s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    s.conformal_drop(&handle);
    Ok(())
}

/// Number of witnesses the guard at `handle` was calibrated on.
#[napi]
pub fn conformal_witness_count(handle: String) -> Result<u32> {
    let s = state().lock().map_err(|e| to_napi(format!("lock: {e}")))?;
    Ok(s.conformal_witness_count(&handle) as u32)
}
