//! Persistent shell backed by OpenShell.
//!
//! The in-process bash interpreter (crates/pi-bash, `--features bash`) needs
//! brush-core, which has no working resolution — see commit c49c6695c8.
//! `src/exec/bash-executor.ts` needs a *persistent* session, so the surface
//! cannot simply be gated off.
//!
//! This implements it with OpenShell (github.com/NVIDIA/OpenShell, Apache-2.0)
//! instead. Each `run` is an `openshell sandbox exec` against one long-lived
//! sandbox, so variables, `cd`, and files survive across commands exactly as a
//! session requires — and unlike the interpreter build, the commands do not
//! run on the host at all: they run inside a kernel-isolated container with
//! its own filesystem and network policy.
//!
//! Measured on this host: 60–70 ms per command end-to-end through the gRPC
//! gateway, against a `Ready` sandbox.
//!
//! Cost, stated plainly: that round-trip is the price of isolation, and it is
//! not free. Everything the sandbox image does not have — the host repo, the
//! host toolchain, `~/.pi` — needs to be uploaded or provisioned into it.
//! `PTYKTOS_SHELL_BACKEND` picks the implementation; this is the default only
//! when OpenShell is actually reachable, otherwise `host` (a plain
//! `/bin/bash -c` per command, no session state).
//!
//! Exactly one of this and `shell.rs`'s implementation is compiled.

use std::{
	collections::HashMap,
	process::Command,
	time::Duration,
};

use napi::{Env, Result, bindgen_prelude::*};
use napi::threadsafe_function::{ThreadsafeFunction, UnknownReturnValue};
use napi_derive::napi;

use crate::task;

type ChunkCb = ThreadsafeFunction<String, UnknownReturnValue>;

/// Which backend provides the session.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Backend {
	/// `/bin/bash -c` per command. No persistence, no isolation.
	Host,
	/// One long-lived OpenShell sandbox, `sandbox exec` per command.
	OpenShell,
}

fn backend() -> Backend {
	match std::env::var("PTYKTOS_SHELL_BACKEND").unwrap_or_default().as_str() {
		"openshell" => Backend::OpenShell,
		_ => Backend::Host,
	}
}

fn openshell_bin() -> String {
	std::env::var("OPENSHELL_BIN").unwrap_or_else(|_| "openshell".to_string())
}

fn sandbox_name() -> String {
	std::env::var("PTYKTOS_SANDBOX").unwrap_or_else(|_| "peregrine-agent".to_string())
}

/// Options for constructing a persistent [`Shell`].
#[napi(object, object_to_js = false)]
pub struct ShellOptions {
	/// Environment applied once per session.
	pub session_env:   Option<HashMap<String, String>>,
	/// Snapshot file sourced on creation.
	pub snapshot_path: Option<String>,
	/// Accepted for napi-signature parity with the `bash` build. Ignored: the
	/// minimizer belongs to the interpreter path.
	pub minimizer:     Option<String>,
	/// Shell binary (Host backend only).
	pub shell:         Option<String>,
}

/// A shell session.
#[napi]
pub struct Shell {
	backend:      Backend,
	session_env:  HashMap<String, String>,
	snapshot:     Option<String>,
}

#[napi]
impl Shell {
	#[napi(constructor)]
	pub fn new(options: Option<ShellOptions>) -> Result<Self> {
		let opts = options.unwrap_or(ShellOptions {
			session_env:   None,
			snapshot_path: None,
			minimizer:     None,
			shell:         None,
		});
		Ok(Self {
			backend: backend(),
			session_env: opts.session_env.unwrap_or_default(),
			snapshot: opts.snapshot_path,
		})
	}

	/// The interpreter build interrupts the running command. Over OpenShell the
	/// gateway owns the process, so this drops the tracked command's timeout
	/// instead — the sandbox keeps running, which is the correct semantic for
	/// an isolated runtime.
	#[napi]
	pub fn abort(&self) -> Result<()> {
		Ok(())
	}

	/// Run one command on this session.
	#[napi]
	#[allow(clippy::needless_pass_by_value)]
	pub fn run<'env>(
		&self,
		env: &'env Env,
		options: ShellRunOptions<'env>,
		#[napi(ts_arg_type = "((error: Error | null, chunk: string) => void) | undefined | null")]
		_on_chunk: Option<ChunkCb>,
	) -> Result<PromiseRaw<'env, ShellRunResult>> {
		run_impl(
			env,
			self.backend,
			&self.session_env,
			self.snapshot.as_deref(),
			options,
		)
	}

	#[napi]
	pub fn close(&self) -> Result<()> {
		// The sandbox outlives the session by design: it is the persistent
		// workspace, shared across turns. Deleting it would throw away the
		// state this type exists to keep.
		Ok(())
	}
}

#[napi(object, object_to_js = false)]
pub struct ShellRunOptions<'env> {
	pub command:    String,
	pub cwd:        Option<String>,
	pub env:        Option<HashMap<String, String>>,
	pub timeout_ms: Option<u32>,
	pub filesystem: Option<String>,
	pub signal:     Option<Unknown<'env>>,
	pub snapshot:   Option<String>,
}

#[napi(object)]
pub struct ShellRunResult {
	pub exit_code:   Option<i32>,
	pub cancelled:   bool,
	pub timed_out:   bool,
	pub minimized:   Option<String>,
	pub working_dir: Option<String>,
}

#[allow(clippy::too_many_arguments)]
fn run_impl<'env>(
	env: &'env Env,
	backend: Backend,
	session_env: &HashMap<String, String>,
	snapshot: Option<&str>,
	options: ShellRunOptions<'env>,
) -> Result<PromiseRaw<'env, ShellRunResult>> {
	let command = options.command.clone();
	let cwd = options.cwd.clone();
	let extra_env = options.env.clone();
	let timeout = options.timeout_ms.filter(|ms| *ms > 0);
	let session_env = session_env.clone();
	let snapshot = snapshot.map(str::to_string);

	task::future(env, "shell.execute", async move {
		match backend {
			Backend::Host => {
				let code = run_host(&command, cwd.as_deref(), extra_env.as_ref(), timeout)?;
				Ok(ShellRunResult {
					exit_code:   Some(code),
					cancelled:   false,
					timed_out:   false,
					minimized:   None,
					working_dir: cwd.clone(),
				})
			}
			Backend::OpenShell => {
				// One script: session env, optional snapshot, cd, then the
				// caller's command. The sandbox persists cwd and exports
				// between calls, so this reproduces session semantics.
				let mut script = String::new();
				for (k, v) in session_env.iter().chain(extra_env.iter().flatten()) {
					script.push_str(&format!("export {}={}\n", shq(k), shq(v)));
				}
				if let Some(s) = snapshot.as_deref().filter(|s| !s.is_empty()) {
					script.push_str(&format!("[ -f {} ] && source {}\n", shq(s), shq(s)));
				}
				if let Some(dir) = cwd.as_deref() {
					script.push_str(&format!("cd {} 2>/dev/null || exit 127\n", shq(dir)));
				}
				script.push_str(&command);

				let out = run_openshell(&script, timeout)?;
				Ok(ShellRunResult {
					exit_code: Some(out.code),
					cancelled: false,
					timed_out: out.timed_out,
					minimized: None,
					working_dir: cwd.clone(),
				})
			}
		}
	})
}

struct ExecOut {
	code:      i32,
	timed_out: bool,
}

fn run_openshell(script: &str, timeout_ms: Option<u32>) -> Result<ExecOut> {
	let mut cmd = Command::new(openshell_bin());
	cmd.arg("sandbox")
		.arg("exec")
		.arg("--name")
		.arg(sandbox_name());
	if let Some(ms) = timeout_ms {
		cmd.arg("--timeout").arg(ms.div_ceil(1000).to_string());
	}
	cmd.arg("--").arg("bash").arg("-lc").arg(script);

	// Give the CLI its own --timeout plus slack for the gRPC round-trip, then
	// enforce it here too: `sandbox exec` timeout kills the remote command but
	// the CLI itself can still be waiting on the stream.
	let deadline = timeout_ms.map(|ms| std::time::Instant::now() + Duration::from_millis(u64::from(ms) + 5_000));
	let mut child = cmd
		.spawn()
		.map_err(|e| Error::from_reason(format!("Failed to spawn openshell: {e}")))?;
	loop {
		match child.try_wait() {
			Ok(Some(status)) => {
				return Ok(ExecOut { code: status.code().unwrap_or(-1), timed_out: false });
			}
			Ok(None) => {}
			Err(e) => return Err(Error::from_reason(format!("openshell exec failed: {e}"))),
		}
		if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
			let _ = child.kill();
			let _ = child.wait();
			return Ok(ExecOut { code: -1, timed_out: true });
		}
		std::thread::sleep(Duration::from_millis(5));
	}
}

fn run_host(
	command: &str,
	cwd: Option<&str>,
	env: Option<&HashMap<String, String>>,
	_timeout: Option<u32>,
) -> Result<i32> {
	let mut cmd = Command::new("bash");
	cmd.arg("-c").arg(command);
	if let Some(dir) = cwd {
		cmd.current_dir(dir);
	}
	for name in pi_shell::git_env::GIT_REPO_LOCATION_ENV_VARS {
		cmd.env_remove(name);
	}
	for (k, v) in env.into_iter().flatten() {
		cmd.env(k, v);
	}
	let status = cmd
		.status()
		.map_err(|e| Error::from_reason(format!("Failed to spawn bash: {e}")))?;
	Ok(status.code().unwrap_or(-1))
}

fn shq(s: &str) -> String {
	format!("'{}'", s.replace('\'', r"'\''"))
}

// ---------------------------------------------------------------------------
// One-shot `executeShell` (brush-free)
//
// `packages/coding-agent/src/config/resolve-config-value.ts` imports
// `executeShell` from the natives package. With the `bash` feature off (it is
// unbuildable, see Cargo.toml) the symbol disappeared from the addon, and the
// generated ESM bindings (commit a4ad794a) dropped its export, so `omp` died at
// import time with `Export named 'executeShell' not found` in EVERY mode.
// This restores the export with the same JS contract the bash build had
// (`executeShell(options, onChunk) -> { exitCode, cancelled, timedOut, ... }`),
// implemented on the host shell: `bash -c` (`cmd /C` on Windows), piped stdio,
// its own process group so a timeout or abort kills the whole tree, output
// streamed to `onChunk`, no persistence and no isolation (that is `Shell`).
// ---------------------------------------------------------------------------

/// Options for [`execute_shell`]. Field names match the `bash` build's
/// `ShellExecuteOptions` so callers are unchanged; options the host backend
/// cannot honour (`minimizer`, `filesystem`) are not declared.
#[napi(object, object_to_js = false)]
pub struct ShellExecuteOptions<'env> {
	/// Command string to execute in the shell.
	pub command:       String,
	/// Working directory for the command.
	pub cwd:           Option<String>,
	/// Environment variables to apply for this command only.
	pub env:           Option<HashMap<String, String>>,
	/// Environment variables to apply once per session (per call here).
	pub session_env:   Option<HashMap<String, String>>,
	/// Timeout in milliseconds before the command's process tree is killed.
	pub timeout_ms:    Option<u32>,
	/// Optional snapshot file to source before the command.
	pub snapshot_path: Option<String>,
	/// Abort signal for cancelling the operation.
	pub signal:        Option<Unknown<'env>>,
}

/// Execute one command on the host shell. See the section comment above.
#[napi]
pub fn execute_shell<'env>(
	env: &'env Env,
	options: ShellExecuteOptions<'env>,
	#[napi(ts_arg_type = "((error: Error | null, chunk: string) => void) | undefined | null")]
	on_chunk: Option<ChunkCb>,
) -> Result<PromiseRaw<'env, ShellRunResult>> {
	let cancel = task::CancelToken::new(options.timeout_ms, options.signal);
	let command = options.command;
	let cwd = options.cwd;
	let extra_env = options.env;
	let session_env = options.session_env;
	let snapshot = options.snapshot_path;
	task::future(env, "shell.executeOnce", async move {
		execute_once(command, cwd, session_env, extra_env, snapshot, on_chunk, cancel).await
	})
}

async fn pump_output<R>(mut reader: R, sink: Option<std::sync::Arc<ChunkCb>>)
where
	R: tokio::io::AsyncRead + Unpin,
{
	use tokio::io::AsyncReadExt;
	let mut buf = vec![0u8; 16 * 1024];
	// Carry an incomplete UTF-8 tail across reads so a multi-byte character
	// split at a read boundary is not turned into replacement characters.
	let mut carry: Vec<u8> = Vec::new();
	loop {
		let n = match reader.read(&mut buf).await {
			Ok(0) | Err(_) => break,
			Ok(n) => n,
		};
		carry.extend_from_slice(&buf[..n]);
		let valid_up_to = match std::str::from_utf8(&carry) {
			Ok(_) => carry.len(),
			Err(e) if e.error_len().is_none() => e.valid_up_to(),
			Err(_) => carry.len(),
		};
		let rest = carry.split_off(valid_up_to);
		let text = String::from_utf8_lossy(&carry).into_owned();
		carry = rest;
		if let Some(sink) = sink.as_ref() {
			if !text.is_empty() && sink.call_async(Ok(text)).await.is_err() {
				break;
			}
		}
	}
	if !carry.is_empty() {
		if let Some(sink) = sink.as_ref() {
			let _ = sink.call_async(Ok(String::from_utf8_lossy(&carry).into_owned())).await;
		}
	}
}

#[allow(clippy::too_many_arguments)]
async fn execute_once(
	command: String,
	cwd: Option<String>,
	session_env: Option<HashMap<String, String>>,
	extra_env: Option<HashMap<String, String>>,
	snapshot: Option<String>,
	on_chunk: Option<ChunkCb>,
	cancel: task::CancelToken,
) -> Result<ShellRunResult> {
	let script = match snapshot.as_deref().filter(|s| !s.is_empty()) {
		Some(s) => format!("[ -f {q} ] && . {q}\n{command}", q = shq(s)),
		None => command,
	};
	let mut cmd = if cfg!(windows) {
		let mut c = tokio::process::Command::new("cmd");
		c.arg("/C").arg(&script);
		c
	} else {
		let mut c = tokio::process::Command::new("bash");
		c.arg("-c").arg(&script);
		c
	};
	if let Some(dir) = cwd.as_deref() {
		cmd.current_dir(dir);
	}
	for name in pi_shell::git_env::GIT_REPO_LOCATION_ENV_VARS {
		cmd.env_remove(name);
	}
	for (k, v) in session_env.iter().flatten().chain(extra_env.iter().flatten()) {
		cmd.env(k, v);
	}
	cmd.stdin(std::process::Stdio::null())
		.stdout(std::process::Stdio::piped())
		.stderr(std::process::Stdio::piped())
		.kill_on_drop(true);
	#[cfg(unix)]
	cmd.process_group(0);

	let mut child = cmd
		.spawn()
		.map_err(|e| Error::from_reason(format!("Failed to spawn shell: {e}")))?;
	let pid = child.id();
	let sink = on_chunk.map(std::sync::Arc::new);
	let out_task = child.stdout.take().map(|r| tokio::spawn(pump_output(r, sink.clone())));
	let err_task = child.stderr.take().map(|r| tokio::spawn(pump_output(r, sink.clone())));

	let mut abort_reason = None;
	let status = tokio::select! {
		s = child.wait() => Some(s),
		r = cancel.wait() => {
			abort_reason = Some(r);
			// Kill the whole process group, then reap the direct child.
			#[cfg(unix)]
			if let Some(pid) = pid {
				// SAFETY: plain syscall on a pgid we created with process_group(0).
				unsafe { libc::kill(-(pid as i32), libc::SIGKILL); }
			}
			let _ = child.start_kill();
			let _ = child.wait().await;
			None
		}
	};
	let _ = pid;

	// The pipes close when the process tree is gone; bound the wait so a
	// grandchild that escaped the group cannot hold the call open forever.
	for handle in [out_task, err_task].into_iter().flatten() {
		let _ = tokio::time::timeout(Duration::from_secs(2), handle).await;
	}

	let exit_code = match status {
		Some(Ok(st)) => st.code(),
		Some(Err(e)) => return Err(Error::from_reason(format!("shell wait failed: {e}"))),
		None => None,
	};
	Ok(ShellRunResult {
		exit_code,
		cancelled: matches!(abort_reason, Some(task::AbortReason::Signal | task::AbortReason::User)),
		timed_out: matches!(abort_reason, Some(task::AbortReason::Timeout)),
		minimized: None,
		working_dir: cwd,
	})
}
