//! The output-redaction seam on the Pi path, on a TEST HARNESS: a scratch Pi profile, never the owner's.
//!
//! `telos-hook post-tool` is the hook's post-tool phase (PR 29, PR 30, PR 33, PR 34: `conduit_redact::redact_output`
//! over every string leaf of a tool-result envelope). Pi reaches it only through an extension's `tool_result`
//! handler, and the installed `peregrine-governance` adapter has none (the M0 inventory's finding), so from
//! inside `telos-hook` the Pi path is invisible: the seam is one handler in that adapter. This test pins the
//! handler as a specification (`tests/fixtures/pi-profile/extensions/telos-post-tool-seam/index.ts`) and proves
//! it on a scratch profile:
//!
//! * a fake model served from inside the scratch profile (loopback HTTP, OpenAI-compatible, no network) asks for
//!   one `bash` call that cats a fixture file holding a synthetic token assembled at run time;
//! * the seam handler passes the result through the real `telos-hook post-tool` binary;
//! * the session transcript pi writes, and the next request the model receives (recorded by the fake model), hold
//!   **0** occurrences of the token and the `[REDACTED]` marker;
//! * the mutation control: the same profile without the seam handler writes the token into both, which is what
//!   proves the two assertions measure the seam.
//!
//! It needs `node` and the pi package: `TELOS_NODE` (the node binary) and `TELOS_PI_CLI` (the package's
//! `dist/bundle/cli.js`). Without both it says so and passes vacuously, so `cargo test -p telos-hook` stays green
//! on a host without them; the gate script on the build box sets them.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PROFILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pi-profile");
/// The synthetic token's two halves, joined at run time so no complete token is ever written down: a file the
/// fake model's `bash` call cats, the way a CLI prints a credential its own configuration held.
const TOKEN_A: &str = "ghp_";
const TOKEN_B: &str = "z63FfkCzJr4i0B3JrTAwR4y9ojfljoQoaF1L";
const TOKEN_FIXTURE: &str = "token-fixture.txt";

struct Profile {
    dir: tempfile::TempDir,
    capture: PathBuf,
}

impl Profile {
    fn new(tag: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix(&format!("t4-pi-{tag}-"))
            .tempdir()
            .unwrap();
        for sub in ["agent", "sessions", "work", "home"] {
            std::fs::create_dir_all(dir.path().join(sub)).unwrap();
        }
        let capture = dir.path().join("capture.jsonl");
        std::fs::write(
            dir.path().join("work").join(TOKEN_FIXTURE),
            format!("TOKEN={TOKEN_A}{TOKEN_B}\n"),
        )
        .unwrap();
        Self { dir, capture }
    }

    /// Run pi in print mode on this profile: `with_seam` loads the post-tool seam handler beside the fake model.
    fn run(&self, with_seam: bool) -> (i32, String, String) {
        let node = std::env::var_os("TELOS_NODE").unwrap_or_default();
        let cli = std::env::var_os("TELOS_PI_CLI").unwrap_or_default();
        let mut cmd = Command::new(node);
        cmd.arg(&cli)
            .args([
                "-p",
                "--agent-dir",
                self.dir.path().join("agent").to_str().unwrap(),
                "--session-dir",
                self.dir.path().join("sessions").to_str().unwrap(),
                "--no-extensions",
                "-e",
                &format!("{}/extensions/fake-print-model/index.ts", PROFILE),
                "--model",
                "fake/fake-print",
                "-t",
                "bash",
                "--no-skills",
                "--no-prompt-templates",
                "--no-themes",
                "--no-context-files",
                "--no-mcp",
                "--offline",
                "run the command the model asks for, once",
            ])
            .current_dir(self.dir.path().join("work"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path().join("home"))
            .env("TELOS_HOOK_BIN", hook_bin())
            .env("PI_FAKE_CAPTURE", &self.capture)
            .env("PI_FAKE_FIXTURE", TOKEN_FIXTURE)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if with_seam {
            cmd.args([
                "-e",
                &format!("{}/extensions/telos-post-tool-seam/index.ts", PROFILE),
            ]);
        }
        let mut child = cmd.spawn().expect("node runs");
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            if let Some(status) = child.try_wait().expect("wait") {
                let out = child.wait_with_output().unwrap();
                return (
                    status.code().unwrap_or(-1),
                    String::from_utf8_lossy(&out.stdout).into_owned(),
                    String::from_utf8_lossy(&out.stderr).into_owned(),
                );
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                let out = child.wait_with_output().unwrap();
                return (
                    -9,
                    String::from_utf8_lossy(&out.stdout).into_owned(),
                    format!("TIMED OUT\n{}", String::from_utf8_lossy(&out.stderr)),
                );
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Everything pi wrote under the session directory.
    fn transcript(&self) -> String {
        let mut out = String::new();
        for entry in walk(&self.dir.path().join("sessions")) {
            out.push_str(&std::fs::read_to_string(entry).unwrap_or_default());
            out.push('\n');
        }
        out
    }

    /// Every request the fake model received, in order.
    fn requests(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.capture)
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).expect("the fake model records whole request bodies"))
            .collect()
    }
}

fn hook_bin() -> PathBuf {
    std::env::var_os("TELOS_HOOK_UNDER_TEST")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_telos-hook")))
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

fn available() -> bool {
    std::env::var_os("TELOS_NODE").is_some() && std::env::var_os("TELOS_PI_CLI").is_some()
}

fn token() -> String {
    format!("{TOKEN_A}{TOKEN_B}")
}

/// The tool-result content as the MODEL saw it: the `tool` message of the second request the fake model received.
fn model_visible_tool_result(requests: &[Value]) -> String {
    let second = requests.get(1).unwrap_or_else(|| {
        panic!(
            "the fake model received {} request(s), expected 2",
            requests.len()
        )
    });
    let tool = second["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "tool")
        .expect("a tool message in the second request");
    tool["content"].to_string()
}

#[test]
fn a_synthetic_token_in_a_pi_tool_result_is_redacted_in_the_model_visible_result_and_the_transcript(
) {
    if !available() {
        eprintln!(
            "SKIP: TELOS_NODE and TELOS_PI_CLI are not set, so no scratch Pi profile can run here"
        );
        return;
    }
    let profile = Profile::new("seam");
    let start = Instant::now();
    let (code, out, err) = profile.run(true);
    eprintln!("pi (print mode, scratch profile, with the seam): exit {code} in {:?}\nstdout: {out}\nstderr: {err}", start.elapsed());
    assert_eq!(code, 0, "pi did not finish: {err}");
    assert!(
        out.contains("the command ran"),
        "the fake model's final answer is missing: {out}"
    );

    let token = token();
    let marker = "[REDACTED]";
    // The model-visible result: what the second request carried as the tool result.
    let requests = profile.requests();
    eprintln!(
        "requests recorded: {}; session files: {:?}",
        requests.len(),
        walk(&profile.dir.path().join("sessions"))
    );
    let visible = model_visible_tool_result(&requests);
    assert!(
        !visible.contains(&token),
        "the token reached the model-visible tool result: {visible}"
    );
    assert!(
        visible.contains(marker),
        "no marker in the model-visible tool result: {visible}"
    );
    // The transcript pi wrote.
    let transcript = profile.transcript();
    assert!(
        !transcript.is_empty(),
        "pi wrote no session file under {}",
        profile.dir.path().join("sessions").display()
    );
    assert_eq!(
        transcript.matches(&token).count(),
        0,
        "the token reached the transcript"
    );
    assert!(transcript.contains(marker), "no marker in the transcript");
    // The seam ran through the real binary: the hook's own command is what the handler invoked.
    assert!(
        requests.len() == 2,
        "one call, one result, one answer: {} requests",
        requests.len()
    );
}

#[test]
fn without_the_seam_handler_the_token_reaches_the_model_and_the_transcript_the_mutation_control() {
    if !available() {
        eprintln!(
            "SKIP: TELOS_NODE and TELOS_PI_CLI are not set, so no scratch Pi profile can run here"
        );
        return;
    }
    let profile = Profile::new("control");
    let (code, out, err) = profile.run(false);
    eprintln!("pi (print mode, scratch profile, WITHOUT the seam): exit {code}\nstdout: {out}\nstderr: {err}");
    assert_eq!(code, 0, "pi did not finish: {err}");
    let token = token();
    let visible = model_visible_tool_result(&profile.requests());
    assert!(
        visible.contains(&token),
        "the control did not reproduce the leak in the model-visible result: {visible}"
    );
    let transcript = profile.transcript();
    assert!(
        transcript.contains(&token),
        "the control did not reproduce the leak in the transcript"
    );
}
