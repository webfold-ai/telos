//! `intent_launch` — INTENT-LAUNCH-HOST-W1-T1: the deploy group's shared fixture
//! and its throwaway OpenCode.
//!
//! Moved out of the root of this target by W00/T5, for the 1200-line per-file
//! cap (`scripts/gates.py` failure #12). It holds no `#[test]` of its own: the
//! six deploy tests are the `tests` child below, and that nesting is what lets
//! every item here stay private — a private item is visible to its module's
//! DESCENDANTS, and `tests` is one. Splitting the fixtures out as a sibling
//! instead would have cost a visibility annotation on the type, its fields and
//! each method.
//!
//! The root's shared fixtures (`Fixture`, `Server`, `sha256_hex`) are reached
//! through `use super::*`.

use super::*;

// ---------------------------------------------------------------------------
// `intent_launch` — INTENT-LAUNCH-HOST-W1-T1
// ---------------------------------------------------------------------------

/// A fixture fleet for the deploy: one task **pending, approved, unleased** with
/// an owned path that exists on disk, plus one task that is not approved and one
/// that already holds a lease. The three are the three admissions, and a test
/// that only had an approvable task could not tell the refusals apart.
const LAUNCH_STATE: &str = "\
[fleet]
target_active = 4
floor_active = 1
tick_ms = 15000
stale_after_secs = 900
refill = true

[[task]]
id = \"T-RUN\"
depends_on = []
owned_paths = [\"@ROOT@/owned/T-RUN\"]
base_revision = \"abc1234\"
approved = true
state = \"pending\"
lease = 0

[[task]]
id = \"T-UNAPPROVED\"
depends_on = []
owned_paths = [\"@ROOT@/owned/T-UNAPPROVED\"]
base_revision = \"abc1234\"
approved = false
state = \"pending\"
lease = 0

[[task]]
id = \"T-LEASED\"
depends_on = []
owned_paths = [\"@ROOT@/owned/T-LEASED\"]
base_revision = \"abc1234\"
approved = true
state = \"leased\"
lease = 7
";

/// A launch fixture: the state file above with the owned path substituted, an
/// existing directory for that path, an empty ledger, and a budget account with
/// a 10 USD monthly limit.
struct LaunchFixture {
    root: PathBuf,
    /// The host-capacity gate's sample root, **outside** the `/tmp` tmpfs.
    ///
    /// `launch_policy`'s byte floor is 64 GiB free on the sampled root, and the
    /// `/tmp` tmpfs on this host holds ~31 GB free (`AGENTS.md` §10: disposable
    /// copies live under `/home/socol/oc-tmp`), so a gate root under `/tmp`
    /// refuses every launch with `bytes_below_floor` — a fact about the tmpfs,
    /// not about the deploy. `$HOME` is the same filesystem as the tree.
    gate_root: PathBuf,
    state: PathBuf,
    events: PathBuf,
    account: PathBuf,
    owned: PathBuf,
}

impl LaunchFixture {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("intent-launch-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // One directory per task, each named in the task's `owned_paths`: two
        // tasks naming one path is a `lease_conflict` in the fold, which is a
        // correct refusal of a fixture that meant to test something else.
        let owned = root.join("owned/T-RUN");
        for task in ["T-RUN", "T-UNAPPROVED", "T-LEASED"] {
            std::fs::create_dir_all(root.join(format!("owned/{task}"))).expect("owned directory");
        }
        let state = root.join("fleet.toml");
        std::fs::write(
            &state,
            LAUNCH_STATE.replace("@ROOT@", &root.display().to_string()),
        )
        .expect("state");
        let events = root.join("events.jsonl");
        let account = root.join("budget.toml");
        let mut account_record = telos_runtime::budget::authority_record(&account, "acct-mcp");
        account_record.header.monthly_limit = telos_runtime::budget::MicroUsd::new(10_000_000);
        account_record.header.protected_reserve = telos_runtime::budget::MicroUsd::new(1_000_000);
        account_record.save().expect("account");
        let gate_root = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| root.clone())
            .join(format!("intent-launch-gate-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&gate_root);
        std::fs::create_dir_all(&gate_root).expect("gate root");
        Self {
            root,
            gate_root,
            state,
            events,
            account,
            owned,
        }
    }

    /// `--state`, `--events`, `--account` and `--launch-root`: the paths
    /// `intent_launch` needs.
    ///
    /// `--launch-root` is the host-capacity admission's sample root, and the
    /// fixture needs it for the same reason `supervisor_supervise.rs` builds a
    /// `HostSampler` over a fixture: the gate is a real refusal and would make
    /// this test a measurement of the machine it runs on. It is not a gate
    /// removed — `LaunchGate::new(sampler, policy)` is the injection point the
    /// crate already publishes, the default is `/`, and
    /// `intent_launch_refuses_a_launch_the_host_admission_refuses` keeps the
    /// refusal arm under test here.
    fn args(&self) -> Vec<String> {
        vec![
            "--state".to_string(),
            self.state.display().to_string(),
            "--events".to_string(),
            self.events.display().to_string(),
            "--account".to_string(),
            self.account.display().to_string(),
            "--launch-root".to_string(),
            self.gate_root.display().to_string(),
            "--no-sessions".to_string(),
        ]
    }
}

impl Drop for LaunchFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
        let _ = std::fs::remove_dir_all(&self.gate_root);
    }
}

/// A throwaway OpenCode: a `TcpListener` answering the four routes the deploy
/// uses, recording every `(method, path, authorization)` it saw.
///
/// **It is a fake on purpose.** The point of this file's positive is the
/// *sequence and the recorded requests*, not the real server's answer: the real
/// server's answer is measured in the receipt and is that
/// `session.prompt` returns before the run ends while
/// `experimental.session.wait` blocks for it. A fake lets the test assert that
/// the wait was **called at all**, which is the claim that can silently rot into
/// a fire-and-forget dispatch.
struct FakeOpenCode {
    address: String,
    seen: std::sync::Arc<std::sync::Mutex<Vec<(String, String, bool)>>>,
}

impl FakeOpenCode {
    /// The ids `agent.list` reports, as measured on opencode 2.0.22
    /// (`127.0.0.1:49374`): lower-case, and each row's display `name` is the id
    /// with its first letter upper-cased (`build` → `Build`) — the `sol` and
    /// `space-bunny` rows carry the id in both fields. The fixture reproduces
    /// the case trap deliberately: `General` must be refused and `general` must
    /// run, exactly as measured.
    const AGENTS: [&'static str; 5] = ["build", "general", "explore", "sol", "space-bunny"];

    fn start() -> Self {
        Self::start_with(&Self::AGENTS)
    }

    /// A fake whose `agent.list` names **exactly** `ids`. The control needs a
    /// list that omits the agent the caller asked for, which is the whole
    /// finding: the name is valid, the list does not hold it.
    fn start_with(ids: &[&str]) -> Self {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake opencode");
        let address = listener.local_addr().expect("local addr").to_string();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorder = std::sync::Arc::clone(&seen);
        let agents: Vec<String> = ids.iter().map(|id| (*id).to_string()).collect();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(match stream.try_clone() {
                    Ok(clone) => clone,
                    Err(_) => continue,
                });
                let mut request_line = String::new();
                if reader.read_line(&mut request_line).is_err() || request_line.is_empty() {
                    continue;
                }
                let mut authorized = false;
                let mut content_length = 0usize;
                loop {
                    let mut header = String::new();
                    match reader.read_line(&mut header) {
                        Ok(0) => break,
                        Ok(_) => {}
                        Err(_) => break,
                    }
                    if header.trim().is_empty() {
                        break;
                    }
                    let lower = header.to_ascii_lowercase();
                    if lower.starts_with("authorization: basic ") {
                        authorized = true;
                    }
                    if let Some(value) = lower.strip_prefix("content-length:") {
                        content_length = value.trim().parse().unwrap_or(0);
                    }
                }
                if content_length > 0 {
                    let mut body = vec![0u8; content_length];
                    use std::io::Read;
                    let _ = reader.read_exact(&mut body);
                }
                let mut parts = request_line.split_whitespace();
                let method = parts.next().unwrap_or_default().to_string();
                let path = parts.next().unwrap_or_default().to_string();
                if let Ok(mut seen) = recorder.lock() {
                    seen.push((method.clone(), path.clone(), authorized));
                }
                let (status, body) = answer_fake(&method, &path, &agents);
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
                let _ = stream.flush();
            }
        });
        Self { address, seen }
    }

    /// The `(method, path)` pairs served so far, in order.
    fn paths(&self) -> Vec<String> {
        self.seen
            .lock()
            .expect("recorder lock")
            .iter()
            .map(|(method, path, _)| format!("{method} {path}"))
            .collect()
    }

    /// Whether every served request carried an HTTP Basic credential.
    fn all_authorized(&self) -> bool {
        self.seen
            .lock()
            .expect("recorder lock")
            .iter()
            .all(|(_, _, authorized)| *authorized)
    }
}

/// The fake's answers: `agent.list` and the four routes a deployment uses, plus
/// the two routes a deployment reads back.
fn answer_fake(method: &str, path: &str, agents: &[String]) -> (u16, String) {
    match (method, path) {
        // `agent.list`. The query is the document's own deepObject parameter and
        // is answered with the ids this fake was started with, so the
        // pre-flight's input is what the test varies.
        ("GET", p) if p.starts_with("/api/agent?") => (
            200,
            json!({"location": {"directory": "/fake"},
                   "data": agents.iter().map(|id| json!({
                       "id": id,
                       "name": display_name(id),
                       "mode": "subagent",
                       "hidden": false
                   })).collect::<Vec<Value>>()})
            .to_string(),
        ),
        ("POST", "/api/session") => (
            200,
            json!({"data": {
                "id": "ses_fake00000000000000000000",
                "projectID": "p",
                "title": "T-RUN",
                "time": {"created": 1, "updated": 1},
                "cost": 0,
                "tokens": {"input": 0, "output": 0, "reasoning": 0}
            }})
            .to_string(),
        ),
        ("POST", p) if p.ends_with("/prompt") => (
            200,
            json!({"data": {
                "id": "msg_fake00000000000000000000",
                "sessionID": "ses_fake00000000000000000000",
                "time": {"created": 1},
                "type": "user",
                "delivery": "steer"
            }})
            .to_string(),
        ),
        ("POST", p) if p.ends_with("/wait") => (204, String::new()),
        ("GET", p) if p.contains("/message") => (
            200,
            json!({"data": [{"type": "assistant", "content": [
                {"type": "text", "text": "OK"}
            ]}]})
            .to_string(),
        ),
        ("GET", p) if p.starts_with("/api/session/") => (
            200,
            json!({"data": {
                "id": "ses_fake00000000000000000000",
                "outcome": "succeeded",
                "time": {"created": 1, "updated": 2, "idle": 2},
                "cost": 0,
                "tokens": {"input": 11, "output": 22, "reasoning": 33}
            }})
            .to_string(),
        ),
        _ => (404, json!({"_tag": "NotFoundError"}).to_string()),
    }
}

/// The display name `agent.list` pairs with an id, as opencode 2.0.22 does: the
/// first letter upper-cased, the rest untouched. `build` → `Build`,
/// `space-bunny` → `Space-bunny`. This is the field a caller mistakes for the
/// selector, so the fixture carries it.
fn display_name(id: &str) -> String {
    let mut chars = id.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

/// O(n) over one short query value: percent-decode, so a pre-flight's
/// `location.directory` can be compared against the directory the launch named
/// without assuming the path needed no encoding.
fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&value[index + 1..index + 3], 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------
// The six `intent_launch` tests
// ---------------------------------------------------------------------------

#[path = "launch_tests.rs"]
mod tests;
