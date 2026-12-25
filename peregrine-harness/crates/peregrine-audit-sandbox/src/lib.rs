//! Sandbox policy for running target-controlled code during a security audit.
//!
//! Source inspection is read-only. A target-controlled build, test, process,
//! browser, fuzzer or fixture runs only inside an OS-enforced sandbox that
//! provides all of:
//!
//! * **no external network** (a fresh network namespace; only its own loopback
//!   exists);
//! * an **empty environment** filled from an explicit allowlist, with
//!   scratch-local `HOME`, temporary directory and caches (the ambient
//!   environment is never inherited);
//! * a **read-only target and toolchain**; the process writes only inside its
//!   assigned scratch dir;
//! * explicit **CPU, memory, process, file-size and wall-clock limits**.
//!
//! These are the "Universal execution safety" rules of
//! cloudflare/security-audit-skill (MIT); see `NOTICE`. [`SandboxPolicy`]
//! validates the policy and builds the command (`timeout` + `prlimit` +
//! bubblewrap). It fails closed: if the sandbox tools are missing the command
//! is not built, so a target is never run unsandboxed by accident.

#![forbid(unsafe_code)]

use std::{
	fs, io,
	path::{Component, Path, PathBuf},
	process::Command,
};

/// Directories searched for the sandbox tools. Fixed, so a poisoned `PATH`
/// cannot substitute one.
pub const TOOL_DIRS: [&str; 3] = ["/usr/bin", "/bin", "/usr/local/bin"];

/// System directories bound read-only when they exist, so a toolchain installed
/// there can run.
pub const SYSTEM_READONLY: [&str; 5] = ["/usr", "/bin", "/sbin", "/lib", "/lib64"];

/// Names the sandbox always sets itself; a caller cannot allowlist them.
pub const RESERVED_ENV: [&str; 8] = [
	"HOME",
	"TMPDIR",
	"TMP",
	"TEMP",
	"XDG_CACHE_HOME",
	"XDG_CONFIG_HOME",
	"XDG_DATA_HOME",
	"CARGO_HOME",
];

const SECRET_FRAGMENTS: [&str; 9] =
	["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL", "AUTH", "COOKIE", "SESSION"];
const SECRET_PREFIXES: [&str; 5] = ["AWS_", "SSH_", "GH_", "GITHUB_", "GPG_"];

/// Explicit resource limits. Every field must be non-zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
	pub cpu_seconds:  u64,
	pub memory_bytes: u64,
	pub processes:    u64,
	pub file_bytes:   u64,
	pub wall_seconds: u64,
}

impl Limits {
	/// Low defaults for a single check: 1 minute CPU, 2 GiB, 256 processes, 64
	/// MiB files, 2 minutes wall.
	pub const fn conservative() -> Self {
		Self {
			cpu_seconds:  60,
			memory_bytes: 2 * 1024 * 1024 * 1024,
			processes:    256,
			file_bytes:   64 * 1024 * 1024,
			wall_seconds: 120,
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyError {
	NotAbsolute(PathBuf),
	/// The scratch directory is inside the target, or the target inside scratch,
	/// or they are equal.
	Overlap,
	ScratchIsSymlink(PathBuf),
	ZeroLimit(&'static str),
	BadEnvName(String),
	/// Looks like a credential (`*TOKEN*`, `*KEY*`, `AWS_*`, `SSH_AUTH_SOCK`,
	/// ...).
	SecretLikeEnvName(String),
	/// The sandbox sets this one itself.
	ReservedEnvName(String),
	BadEnvValue(String),
	BadPathEntry(String),
	EmptyCommand,
	/// A sandbox tool is missing. The command is not built: never run
	/// unsandboxed.
	SandboxUnavailable(String),
}

impl std::fmt::Display for PolicyError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::NotAbsolute(p) => write!(f, "path {p:?} must be absolute"),
			Self::Overlap => f.write_str("scratch and target must be disjoint directories"),
			Self::ScratchIsSymlink(p) => write!(f, "scratch {p:?} must not be a symlink"),
			Self::ZeroLimit(n) => write!(f, "limit {n} must be non-zero"),
			Self::BadEnvName(n) => write!(f, "invalid environment variable name {n:?}"),
			Self::SecretLikeEnvName(n) => {
				write!(f, "{n:?} looks like a credential and cannot be allowlisted")
			},
			Self::ReservedEnvName(n) => write!(f, "{n:?} is set by the sandbox itself"),
			Self::BadEnvValue(n) => write!(f, "invalid value for {n:?}"),
			Self::BadPathEntry(p) => write!(f, "PATH entry {p:?} must be an absolute directory"),
			Self::EmptyCommand => f.write_str("empty command"),
			Self::SandboxUnavailable(tool) => {
				write!(
					f,
					"sandbox tool {tool:?} not found in {TOOL_DIRS:?}; refusing to run unsandboxed"
				)
			},
		}
	}
}

impl std::error::Error for PolicyError {}

fn normalized(p: &Path) -> Option<PathBuf> {
	if !p.is_absolute() {
		return None;
	}
	let mut out = PathBuf::new();
	for c in p.components() {
		match c {
			Component::RootDir => out.push("/"),
			Component::Normal(n) => out.push(n),
			Component::CurDir => {},
			Component::ParentDir => {
				out.pop();
			},
			Component::Prefix(_) => return None,
		}
	}
	Some(out)
}

/// How many tasks (processes and threads: `RLIMIT_NPROC` counts both) the
/// current user already runs, from `/proc`. 0 when `/proc` is unreadable (the
/// limit is then the bare allowance, which a loaded host may refuse: it fails
/// closed).
pub fn user_process_count() -> u64 {
	use std::os::unix::fs::MetadataExt;
	let Ok(own) = fs::metadata("/proc/self") else {
		return 0;
	};
	let uid = own.uid();
	let Ok(entries) = fs::read_dir("/proc") else {
		return 0;
	};
	entries
		.filter_map(Result::ok)
		.filter(|e| {
			e.file_name()
				.to_string_lossy()
				.chars()
				.all(|c| c.is_ascii_digit())
		})
		.filter(|e| e.metadata().is_ok_and(|m| m.uid() == uid))
		.map(|e| fs::read_dir(e.path().join("task")).map_or(1, |t| t.count() as u64))
		.sum()
}

fn valid_env_name(name: &str) -> bool {
	let mut chars = name.chars();
	matches!(chars.next(), Some(c) if c == '_' || c.is_ascii_alphabetic())
		&& chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

/// The policy for one sandboxed run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxPolicy {
	target:         PathBuf,
	scratch:        PathBuf,
	readonly_extra: Vec<PathBuf>,
	env:            Vec<(String, String)>,
	limits:         Limits,
}

impl SandboxPolicy {
	/// `target` is mounted read-only; `scratch` is the only writable directory.
	/// Both absolute and disjoint. `scratch` need not exist yet
	/// ([`Self::prepare_scratch`] creates it).
	pub fn new(
		target: impl Into<PathBuf>,
		scratch: impl Into<PathBuf>,
		limits: Limits,
	) -> Result<Self, PolicyError> {
		let target = target.into();
		let scratch = scratch.into();
		let t = normalized(&target).ok_or_else(|| PolicyError::NotAbsolute(target.clone()))?;
		let s = normalized(&scratch).ok_or_else(|| PolicyError::NotAbsolute(scratch.clone()))?;
		if t.starts_with(&s) || s.starts_with(&t) {
			return Err(PolicyError::Overlap);
		}
		for (name, v) in [
			("cpu_seconds", limits.cpu_seconds),
			("memory_bytes", limits.memory_bytes),
			("processes", limits.processes),
			("file_bytes", limits.file_bytes),
			("wall_seconds", limits.wall_seconds),
		] {
			if v == 0 {
				return Err(PolicyError::ZeroLimit(name));
			}
		}
		Ok(Self { target: t, scratch: s, readonly_extra: Vec::new(), env: Vec::new(), limits })
	}

	/// Allow one environment variable with a safe, non-secret value.
	pub fn allow_env(mut self, name: &str, value: &str) -> Result<Self, PolicyError> {
		if !valid_env_name(name) {
			return Err(PolicyError::BadEnvName(name.to_owned()));
		}
		let upper = name.to_ascii_uppercase();
		if RESERVED_ENV.contains(&upper.as_str()) {
			return Err(PolicyError::ReservedEnvName(name.to_owned()));
		}
		if SECRET_FRAGMENTS.iter().any(|f| upper.contains(f))
			|| SECRET_PREFIXES.iter().any(|p| upper.starts_with(p))
		{
			return Err(PolicyError::SecretLikeEnvName(name.to_owned()));
		}
		if value.contains('\0') || value.contains('\n') {
			return Err(PolicyError::BadEnvValue(name.to_owned()));
		}
		if upper == "PATH" {
			for entry in value.split(':') {
				if !entry.starts_with('/') {
					return Err(PolicyError::BadPathEntry(entry.to_owned()));
				}
			}
		}
		self.env.retain(|(n, _)| n != name);
		self.env.push((name.to_owned(), value.to_owned()));
		Ok(self)
	}

	/// Bind one more directory read-only (a toolchain outside the system
	/// directories).
	pub fn allow_readonly(mut self, path: impl Into<PathBuf>) -> Result<Self, PolicyError> {
		let p = path.into();
		let n = normalized(&p).ok_or(PolicyError::NotAbsolute(p))?;
		if n.starts_with(&self.scratch) || self.scratch.starts_with(&n) {
			return Err(PolicyError::Overlap);
		}
		self.readonly_extra.push(n);
		Ok(self)
	}

	pub fn target(&self) -> &Path {
		&self.target
	}

	pub fn scratch(&self) -> &Path {
		&self.scratch
	}

	pub fn limits(&self) -> Limits {
		self.limits
	}

	/// The complete environment the target-controlled process sees. Nothing
	/// else: the ambient environment is never consulted.
	pub fn environment(&self) -> Vec<(String, String)> {
		let s = &self.scratch;
		let at = |sub: &str| s.join(sub).to_string_lossy().into_owned();
		let mut out: Vec<(String, String)> = vec![
			("HOME".into(), at("home")),
			("TMPDIR".into(), at("tmp")),
			("TMP".into(), at("tmp")),
			("TEMP".into(), at("tmp")),
			("XDG_CACHE_HOME".into(), at("cache")),
			("XDG_CONFIG_HOME".into(), at("config")),
			("XDG_DATA_HOME".into(), at("data")),
			("CARGO_HOME".into(), at("cargo")),
		];
		if !self.env.iter().any(|(n, _)| n.eq_ignore_ascii_case("PATH")) {
			out.push(("PATH".into(), "/usr/bin:/bin".into()));
		}
		out.extend(self.env.iter().cloned());
		out
	}

	/// Create the scratch directory tree. Refuses a symlinked scratch.
	pub fn prepare_scratch(&self) -> io::Result<()> {
		if let Ok(meta) = fs::symlink_metadata(&self.scratch)
			&& meta.file_type().is_symlink()
		{
			return Err(io::Error::other(
				PolicyError::ScratchIsSymlink(self.scratch.clone()).to_string(),
			));
		}
		for sub in ["home", "tmp", "cache", "config", "data", "cargo", "artifacts"] {
			fs::create_dir_all(self.scratch.join(sub))?;
		}
		Ok(())
	}

	/// The bubblewrap argument list (without the program name). Pure: no I/O, no
	/// ambient state.
	pub fn bwrap_args(&self, command: &[&str]) -> Result<Vec<String>, PolicyError> {
		if command.is_empty() || command[0].is_empty() {
			return Err(PolicyError::EmptyCommand);
		}
		let lossy = |p: &Path| p.to_string_lossy().into_owned();
		let mut a: Vec<String> = vec![
			"--unshare-all".into(), // user, ipc, pid, uts, cgroup and network namespaces
			"--die-with-parent".into(),
			"--new-session".into(),
			"--clearenv".into(),
		];
		for dir in SYSTEM_READONLY {
			a.extend(["--ro-bind-try".into(), dir.into(), dir.into()]);
		}
		for extra in &self.readonly_extra {
			a.extend(["--ro-bind".into(), lossy(extra), lossy(extra)]);
		}
		a.extend(["--ro-bind".into(), lossy(&self.target), lossy(&self.target)]);
		a.extend(["--bind".into(), lossy(&self.scratch), lossy(&self.scratch)]);
		a.extend(["--proc".into(), "/proc".into(), "--dev".into(), "/dev".into()]);
		for (name, value) in self.environment() {
			a.extend(["--setenv".into(), name, value]);
		}
		a.extend(["--chdir".into(), lossy(&self.scratch), "--".into()]);
		a.extend(command.iter().map(|s| (*s).to_owned()));
		Ok(a)
	}

	/// The full argument vector: `timeout`, `prlimit` and bubblewrap, programs
	/// given by absolute path.
	///
	/// `baseline_processes` is how many processes the current user already runs:
	/// `RLIMIT_NPROC` counts every process of the user, so the cap handed to
	/// `prlimit` is that baseline plus [`Limits::processes`] (the processes the
	/// target may add). A bare `--nproc=N` below the baseline makes the sandbox
	/// itself fail to start.
	pub fn argv(
		&self,
		command: &[&str],
		timeout: &str,
		prlimit: &str,
		bwrap: &str,
		baseline_processes: u64,
	) -> Result<Vec<String>, PolicyError> {
		let l = &self.limits;
		let mut v: Vec<String> = vec![
			timeout.into(),
			"--signal=KILL".into(),
			format!("{}s", l.wall_seconds),
			prlimit.into(),
			format!("--cpu={}", l.cpu_seconds),
			format!("--as={}", l.memory_bytes),
			format!("--nproc={}", baseline_processes.saturating_add(l.processes)),
			format!("--fsize={}", l.file_bytes),
			"--".into(),
			bwrap.into(),
		];
		v.extend(self.bwrap_args(command)?);
		Ok(v)
	}

	/// A ready-to-spawn command, with the *host* environment cleared. Fails
	/// closed when a sandbox tool is missing.
	pub fn command(&self, command: &[&str]) -> Result<Command, PolicyError> {
		self.command_in(&TOOL_DIRS, command)
	}

	/// As [`Self::command`], looking for the tools in `dirs`.
	pub fn command_in(&self, dirs: &[&str], command: &[&str]) -> Result<Command, PolicyError> {
		let find = |tool: &str| -> Result<String, PolicyError> {
			dirs
				.iter()
				.map(|d| Path::new(d).join(tool))
				.find(|p| p.is_file())
				.map(|p| p.to_string_lossy().into_owned())
				.ok_or_else(|| PolicyError::SandboxUnavailable(tool.to_owned()))
		};
		self.command_with(
			command,
			&find("timeout")?,
			&find("prlimit")?,
			&find("bwrap")?,
			user_process_count(),
		)
	}

	/// As [`Self::command`] with the tool paths and the process baseline given
	/// (tests, or a distribution with other paths).
	pub fn command_with(
		&self,
		command: &[&str],
		timeout: &str,
		prlimit: &str,
		bwrap: &str,
		baseline_processes: u64,
	) -> Result<Command, PolicyError> {
		let argv = self.argv(command, timeout, prlimit, bwrap, baseline_processes)?;
		let mut c = Command::new(&argv[0]);
		c.args(&argv[1..]).env_clear().current_dir("/");
		Ok(c)
	}
}
