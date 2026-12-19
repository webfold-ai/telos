//! The real backends: the installed `telos-mcp` for memory, and one fixed
//! `orca status` for coordination. Both are bounded; neither takes a
//! caller-chosen program, argument or environment.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use conduit_mcp::client::{McpTransport, StdioSession, StdioSpec};
use serde_json::Value;

use crate::bridge::Backends;

/// How long one `orca status` may take, and how much of its output is kept.
pub const ORCA_TIMEOUT: Duration = Duration::from_secs(10);
/// The output cap for a child command.
pub const CHILD_OUTPUT_CAP: usize = 64 * 1024;

/// The workstation's own processes.
pub struct LocalBackends {
    memory: Mutex<Option<StdioSession>>,
    memory_bin: PathBuf,
    memory_timeout_ms: u64,
    orca_bin: PathBuf,
    work_dir: PathBuf,
}

impl LocalBackends {
    #[must_use]
    pub fn new(memory_bin: PathBuf, orca_bin: PathBuf, work_dir: PathBuf) -> Self {
        Self {
            memory: Mutex::new(None),
            memory_bin,
            memory_timeout_ms: 120_000,
            orca_bin,
            work_dir,
        }
    }

    fn memory_spec(&self) -> StdioSpec {
        StdioSpec {
            name: "telos-mcp".into(),
            command: Some(self.memory_bin.to_string_lossy().into_owned()),
            args: vec![],
            // The child inherits the unit's environment (which names the iotaDB
            // endpoint and key FILE, never a key); nothing is added here.
            env: BTreeMap::new(),
            cwd: None,
            url: None,
            token: None,
            headers: BTreeMap::new(),
            timeout_ms: self.memory_timeout_ms,
        }
    }
}

impl Backends for LocalBackends {
    fn memory(&self, tool: &str, args: &Value) -> Result<String, String> {
        let mut guard = self.memory.lock().unwrap_or_else(|p| p.into_inner());
        if guard.is_none() {
            let mut session = StdioSession::spawn(&self.memory_spec(), &self.work_dir)
                .map_err(|e| format!("cannot start telos-mcp: {e}"))?;
            session
                .initialize()
                .map_err(|e| format!("telos-mcp initialize failed: {e}"))?;
            *guard = Some(session);
        }
        let session = guard.as_mut().ok_or("no memory session")?;
        match session.call_tool(tool, args) {
            Ok(outcome) if outcome.is_error => Err(outcome.render()),
            Ok(outcome) => Ok(outcome.render()),
            Err(e) => {
                // A dead or wedged child is dropped; the next call starts a fresh one.
                *guard = None;
                Err(format!("telos-mcp: {e}"))
            }
        }
    }

    fn orca_status(&self) -> Result<String, String> {
        let mut command = Command::new(&self.orca_bin);
        command
            .arg("status")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_clear();
        for name in ["PATH", "HOME", "XDG_RUNTIME_DIR", "USER", "LOGNAME"] {
            if let Some(v) = std::env::var_os(name) {
                command.env(name, v);
            }
        }
        let output = run_bounded(command, ORCA_TIMEOUT)?;
        if !output.status.success() {
            return Err(format!(
                "`orca status` exited with {}: {}",
                output.status,
                tail(&output.stderr)
            ));
        }
        Ok(cap(String::from_utf8_lossy(&output.stdout).into_owned()))
    }
}

fn cap(mut s: String) -> String {
    if s.len() > CHILD_OUTPUT_CAP {
        let mut cut = CHILD_OUTPUT_CAP;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
        s.push_str("\n[output truncated]");
    }
    s
}

fn tail(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    let s = s.trim();
    let mut out: String = s.chars().rev().take(500).collect::<Vec<_>>().into_iter().rev().collect();
    if out.is_empty() {
        out = "(no stderr)".into();
    }
    out
}

/// Run a child with a hard deadline. `try_wait` polls, so a wedged child is
/// killed rather than waited on forever.
fn run_bounded(mut command: Command, timeout: Duration) -> Result<std::process::Output, String> {
    let mut child = command.spawn().map_err(|e| format!("cannot start: {e}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("timed out after {}s", timeout.as_secs()));
            }
            Err(e) => return Err(format!("wait failed: {e}")),
        }
    }
    child
        .wait_with_output()
        .map_err(|e| format!("cannot read the child's output: {e}"))
}

/// A directory that exists, for the child's working directory.
#[must_use]
pub fn work_dir_or_home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| Path::new("/").to_path_buf(), PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_orca_is_an_error_not_a_panic() {
        let b = LocalBackends::new(
            PathBuf::from("/nonexistent/telos-mcp"),
            PathBuf::from("/nonexistent/orca"),
            std::env::temp_dir(),
        );
        let e = b.orca_status().unwrap_err();
        assert!(e.contains("cannot start"), "{e}");
    }

    #[test]
    fn a_slow_child_is_killed_at_the_deadline() {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", "sleep 30"]).stdin(Stdio::null()).stdout(Stdio::piped());
        let start = Instant::now();
        let e = run_bounded(c, Duration::from_millis(150)).unwrap_err();
        assert!(e.contains("timed out"), "{e}");
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn output_is_capped_and_stderr_tailed() {
        assert!(cap("x".repeat(CHILD_OUTPUT_CAP + 10)).len() <= CHILD_OUTPUT_CAP + 20);
        assert!(tail(b"").contains("no stderr"));
    }
}
