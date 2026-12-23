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
//! # The failure modes (item 637 review, G1)
//!
//! pi's runner logs a handler that THROWS and leaves the tool result unmodified, so the handler must fail closed on
//! everything, inside one guarded path: the spawn, the exit status, the stdout read, the JSON parse, the shape of
//! the answer. Six rows, each with a stand-in hook on `TELOS_HOOK_BIN` and the expected record class: the hook
//! absent (`hook-absent`), exits 1 (`hook-exit-1`), prints nothing on stdout and exits 0 (`hook-empty` - the
//! installed 2026-12-13 telos-hook's answer to `post-tool`: usage on stderr, exit 0), prints non-JSON
//! (`hook-non-json`), prints JSON without the redaction fields (`hook-no-fields`), and a hook that does not answer
//! within the handler's timeout (`hook-timeout`). Each must REPLACE the result with the refusal marker - the token
//! absent from the model-visible result and the transcript, the marker present in both - and write one record
//! line naming the cause. With `TELOS_HOOK_OLD` naming a copy of the installed 2026-12-13 binary, that real binary
//! is run as a seventh row (the fixture's own shape, not a stand-in); the row is skipped without it. Against the
//! handler before the fix (which parsed outside its try) the empty, non-JSON and no-fields rows leak the token:
//! they were red before the fix and are green after it.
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
const MARKER: &str = "[REDACTED]";

struct Profile {
    dir: tempfile::TempDir,
    capture: PathBuf,
    audit: PathBuf,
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
        // The record's path is the harness's own state root (item 824 S2): no caller selects it.
        let audit = dir.path().join("harness/audit.jsonl");
        std::fs::write(
            dir.path().join("work").join(TOKEN_FIXTURE),
            format!("TOKEN={TOKEN_A}{TOKEN_B}\n"),
        )
        .unwrap();
        Self {
            dir,
            capture,
            audit,
        }
    }

    /// Run pi in print mode on this profile with the seam handler loaded beside the fake model. `hook` replaces
    /// `TELOS_HOOK_BIN` (a stand-in or an old binary); `mode` is the stand-in's `HOOK_MODE`.
    fn run_seam(&self, hook: Option<&Path>, mode: Option<&str>) -> (i32, String, String) {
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
                "-e",
                &format!("{}/extensions/telos-post-tool-seam/index.ts", PROFILE),
            ])
            .current_dir(self.dir.path().join("work"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path().join("home"))
            .env("TELOS_HOOK_BIN", hook.unwrap_or(&hook_bin()))
            .env("TELOS_HARNESS_DIR", self.dir.path().join("harness"))
            .env("PI_FAKE_CAPTURE", &self.capture)
            .env("PI_FAKE_FIXTURE", TOKEN_FIXTURE)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(mode) = mode {
            cmd.env("HOOK_MODE", mode);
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

    /// Run pi WITHOUT the seam handler: the mutation control.
    fn run_control(&self) -> (i32, String, String) {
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
            .env("TELOS_HARNESS_DIR", self.dir.path().join("harness"))
            .env("PI_FAKE_CAPTURE", &self.capture)
            .env("PI_FAKE_FIXTURE", TOKEN_FIXTURE)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let out = cmd.output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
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

    /// The refusal records the handler wrote, parsed.
    fn records(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.audit)
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).expect("every audit line is JSON"))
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

/// A stand-in hook that fails one way, chosen by `HOOK_MODE`. Written as an executable beside the profile.
fn stand_in(profile: &Profile) -> PathBuf {
    let path = profile.dir.path().join("stand-in-hook");
    std::fs::write(
        &path,
        r#"#!/bin/sh
# a telos-hook that does not answer a redaction; the mode names the failure
case "$HOOK_MODE" in
  exit-1) echo "stand-in: boom" >&2; exit 1 ;;
  empty) echo "usage: telos-hook <command>" >&2; exit 0 ;;
  garbage) echo "this is not json"; exit 0 ;;
  no-fields) echo '{"ok":true}'; exit 0 ;;
  timeout) sleep 8; echo '{"result":"late","redactions":0}'; exit 0 ;;
  *) echo "stand-in: unknown mode" >&2; exit 2 ;;
esac
"#,
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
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
    let (code, out, err) = profile.run_seam(None, None);
    eprintln!("pi (print mode, scratch profile, with the seam): exit {code} in {:?}\nstdout: {out}\nstderr: {err}", start.elapsed());
    assert_eq!(code, 0, "pi did not finish: {err}");
    assert!(
        out.contains("the command ran"),
        "the fake model's final answer is missing: {out}"
    );

    let token = token();
    // The model-visible result: what the second request carried as the tool result.
    let requests = profile.requests();
    let visible = model_visible_tool_result(&requests);
    assert!(
        !visible.contains(&token),
        "the token reached the model-visible tool result: {visible}"
    );
    assert!(
        visible.contains(MARKER),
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
    assert!(transcript.contains(MARKER), "no marker in the transcript");
    // The seam ran through the real binary and answered: one call, one result, one answer, no refusal record.
    assert!(
        requests.len() == 2,
        "one call, one result, one answer: {} requests",
        requests.len()
    );
    assert!(
        profile.records().is_empty(),
        "a working hook writes no refusal record: {:?}",
        profile.records()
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
    let (code, out, err) = profile.run_control();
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

/// One failure row: run the seam against a hook that fails `mode`'s way (or, for `absent`, no hook at all) and
/// assert the result was REPLACED and the cause recorded.
fn assert_fail_closed(profile: &Profile, hook: Option<&Path>, mode: Option<&str>, class: &str) {
    let (code, out, err) = profile.run_seam(hook, mode);
    eprintln!(
        "pi (scratch profile, hook failing as {class}): exit {code}\nstderr tail: {}",
        err.lines().rev().take(3).collect::<Vec<_>>().join(" | ")
    );
    assert_eq!(code, 0, "pi did not finish: {out}\n{err}");
    let token = token();
    let visible = model_visible_tool_result(&profile.requests());
    assert!(
        !visible.contains(&token),
        "{class}: the token reached the model-visible tool result: {visible}"
    );
    assert!(
        visible.contains(&format!("{MARKER} the tool result could not be redacted:")),
        "{class}: no refusal marker in the model-visible tool result: {visible}"
    );
    let transcript = profile.transcript();
    assert_eq!(
        transcript.matches(&token).count(),
        0,
        "{class}: the token reached the transcript"
    );
    assert!(
        transcript.contains(MARKER),
        "{class}: no marker in the transcript"
    );
    let records = profile.records();
    let ours: Vec<&Value> = records
        .iter()
        .filter(|r| r["rule"] == "output-redaction")
        .collect();
    assert_eq!(
        ours.len(),
        1,
        "{class}: one refusal record, got {}: {records:?}",
        ours.len()
    );
    assert_eq!(
        ours[0]["class"], class,
        "{class}: the record names the cause: {ours:?}"
    );
    assert_eq!(ours[0]["tag"], "[output-redaction]");
    assert_eq!(ours[0]["tool"], "bash");
    assert!(
        ours[0]["detail"].as_str().is_some_and(|d| !d.is_empty()),
        "{class}: the record carries a detail: {ours:?}"
    );
}

#[test]
fn a_hook_that_is_absent_exits_non_zero_prints_nothing_or_garbage_or_json_without_the_fields_or_times_out_fails_closed(
) {
    if !available() {
        eprintln!(
            "SKIP: TELOS_NODE and TELOS_PI_CLI are not set, so no scratch Pi profile can run here"
        );
        return;
    }
    let stand_in_profile = Profile::new("stand-in");
    let stand_in = stand_in(&stand_in_profile);
    let absent = PathBuf::from("/nonexistent/telos-hook");
    for (hook, mode, class) in [
        (Some(absent.as_path()), None, "hook-absent"),
        (Some(stand_in.as_path()), Some("exit-1"), "hook-exit-1"),
        (Some(stand_in.as_path()), Some("empty"), "hook-empty"),
        (Some(stand_in.as_path()), Some("garbage"), "hook-non-json"),
        (
            Some(stand_in.as_path()),
            Some("no-fields"),
            "hook-no-fields",
        ),
        (Some(stand_in.as_path()), Some("timeout"), "hook-timeout"),
    ] {
        let profile = Profile::new(class);
        assert_fail_closed(&profile, hook, mode, class);
    }
}

#[test]
fn the_installed_old_hook_that_answers_post_tool_with_usage_and_exit_0_is_the_fixture_for_failing_closed(
) {
    let Some(old) = std::env::var_os("TELOS_HOOK_OLD") else {
        eprintln!("SKIP: TELOS_HOOK_OLD is not set (a copy of the installed 2026-12-13 telos-hook, which has no post-tool phase)");
        return;
    };
    if !available() {
        eprintln!(
            "SKIP: TELOS_NODE and TELOS_PI_CLI are not set, so no scratch Pi profile can run here"
        );
        return;
    }
    let old = PathBuf::from(old);
    // The fixture's own shape, measured: usage on stderr, nothing on stdout, exit 0.
    let out = Command::new(&old)
        .arg("post-tool")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "the installed old hook exits 0 for post-tool"
    );
    assert!(
        out.stdout.is_empty(),
        "the installed old hook prints nothing on stdout"
    );
    assert!(
        !out.stderr.is_empty(),
        "the installed old hook prints usage on stderr"
    );
    let profile = Profile::new("installed-old");
    assert_fail_closed(&profile, Some(old.as_path()), None, "hook-empty");
}
