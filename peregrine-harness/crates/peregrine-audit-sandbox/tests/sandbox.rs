//! Contract tests. Policy tests are pure. Enforcement tests run real processes
//! under bubblewrap and need unprivileged user namespaces. Where they are
//! unavailable the enforcement tests FAIL, unless
//! `PTYKTOS_ALLOW_SANDBOX_TEST_SKIP=1` skips them explicitly: a missing sandbox
//! is never a quiet pass.

use std::{
	fs,
	net::TcpListener,
	path::{Path, PathBuf},
	process::Output,
	time::{Duration, Instant},
};

use peregrine_audit_sandbox::{Limits, PolicyError, RESERVED_ENV, SandboxPolicy};

fn dir(name: &str) -> PathBuf {
	let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("sandbox-{name}"));
	let _ = fs::remove_dir_all(&d);
	fs::create_dir_all(&d).unwrap();
	d
}

fn policy(name: &str) -> (SandboxPolicy, PathBuf, PathBuf) {
	let base = dir(name);
	let target = base.join("target");
	let scratch = base.join("scratch");
	fs::create_dir_all(&target).unwrap();
	fs::write(target.join("source.txt"), "TARGET_SOURCE").unwrap();
	let p = SandboxPolicy::new(&target, &scratch, Limits::conservative()).unwrap();
	p.prepare_scratch().unwrap();
	(p, target, scratch)
}

fn run(p: &SandboxPolicy, script: &str) -> Output {
	p.command(&["/usr/bin/bash", "-c", script])
		.unwrap()
		.output()
		.unwrap()
}

fn usable() -> bool {
	let (p, ..) = policy("probe");
	let probe = p
		.command(&["/usr/bin/bash", "-c", "exit 0"])
		.and_then(|mut c| {
			c.output()
				.map_err(|e| PolicyError::SandboxUnavailable(e.to_string()))
		});
	let ok = probe.as_ref().is_ok_and(|o| o.status.success());
	if !ok {
		let why = match &probe {
			Ok(o) => format!("exit {:?}: {}", o.status.code(), String::from_utf8_lossy(&o.stderr)),
			Err(e) => e.to_string(),
		};
		// Fail closed: a sandbox that cannot run must not turn the enforcement tests
		// into passes.
		assert!(
			std::env::var("PTYKTOS_ALLOW_SANDBOX_TEST_SKIP").is_ok(),
			"bubblewrap with unprivileged user namespaces is not usable here ({why}); the \
			 enforcement tests cannot run. Set PTYKTOS_ALLOW_SANDBOX_TEST_SKIP=1 to skip them \
			 explicitly."
		);
		eprintln!("SKIPPED (explicitly allowed): bubblewrap is not usable here");
	}
	ok
}

// ---- policy (pure)
// ------------------------------------------------------------------------------

#[test]
fn a_policy_needs_absolute_disjoint_directories_and_nonzero_limits() {
	let l = Limits::conservative();
	assert!(matches!(SandboxPolicy::new("rel/target", "/s", l), Err(PolicyError::NotAbsolute(_))));
	assert!(matches!(SandboxPolicy::new("/t", "rel/scratch", l), Err(PolicyError::NotAbsolute(_))));
	assert_eq!(SandboxPolicy::new("/t", "/t/scratch", l).unwrap_err(), PolicyError::Overlap);
	assert_eq!(SandboxPolicy::new("/t/inner", "/t", l).unwrap_err(), PolicyError::Overlap);
	assert_eq!(
		SandboxPolicy::new("/t", "/t/../t/s", l).unwrap_err(),
		PolicyError::Overlap,
		"`..` is normalised"
	);
	assert_eq!(SandboxPolicy::new("/t", "/t", l).unwrap_err(), PolicyError::Overlap);
	for (field, limits) in [
		("cpu_seconds", Limits { cpu_seconds: 0, ..l }),
		("memory_bytes", Limits { memory_bytes: 0, ..l }),
		("processes", Limits { processes: 0, ..l }),
		("file_bytes", Limits { file_bytes: 0, ..l }),
		("wall_seconds", Limits { wall_seconds: 0, ..l }),
	] {
		assert_eq!(
			SandboxPolicy::new("/t", "/s", limits).unwrap_err(),
			PolicyError::ZeroLimit(field)
		);
	}
}

#[test]
fn credential_like_reserved_and_malformed_environment_is_refused() {
	let p = SandboxPolicy::new("/t", "/s", Limits::conservative()).unwrap();
	for name in [
		"GITHUB_TOKEN",
		"AWS_ACCESS_KEY_ID",
		"SSH_AUTH_SOCK",
		"API_KEY",
		"DB_PASSWORD",
		"MY_SECRET",
		"SESSION_ID",
	] {
		assert_eq!(
			p.clone().allow_env(name, "x").unwrap_err(),
			PolicyError::SecretLikeEnvName(name.to_owned()),
			"{name}"
		);
	}
	for name in RESERVED_ENV {
		assert_eq!(
			p.clone().allow_env(name, "/x").unwrap_err(),
			PolicyError::ReservedEnvName(name.to_owned())
		);
	}
	assert!(matches!(p.clone().allow_env("1BAD", "x"), Err(PolicyError::BadEnvName(_))));
	assert!(matches!(p.clone().allow_env("A-B", "x"), Err(PolicyError::BadEnvName(_))));
	assert!(matches!(p.clone().allow_env("LANG", "a\nb"), Err(PolicyError::BadEnvValue(_))));
	assert!(matches!(
		p.clone().allow_env("PATH", "/usr/bin:relative/bin"),
		Err(PolicyError::BadPathEntry(_))
	));
	assert!(p.allow_env("LANG", "C").is_ok());
}

#[test]
fn the_environment_is_scratch_local_and_allowlist_only() {
	let p = SandboxPolicy::new("/t", "/s", Limits::conservative())
		.unwrap()
		.allow_env("LANG", "C")
		.unwrap();
	let env = p.environment();
	let names: Vec<&str> = env.iter().map(|(n, _)| n.as_str()).collect();
	assert_eq!(names, [
		"HOME",
		"TMPDIR",
		"TMP",
		"TEMP",
		"XDG_CACHE_HOME",
		"XDG_CONFIG_HOME",
		"XDG_DATA_HOME",
		"CARGO_HOME",
		"PATH",
		"LANG"
	]);
	for (n, v) in &env {
		if RESERVED_ENV.contains(&n.as_str()) {
			assert!(v.starts_with("/s/"), "{n}={v} is not scratch-local");
		}
	}
}

#[test]
fn the_command_line_has_every_isolation_flag_and_no_loophole() {
	let p = SandboxPolicy::new("/t", "/s", Limits::conservative()).unwrap();
	let argv = p
		.argv(&["/usr/bin/true"], "/usr/bin/timeout", "/usr/bin/prlimit", "/usr/bin/bwrap", 1000)
		.unwrap();
	let line = argv.join(" ");
	for needle in [
		"--signal=KILL 120s",
		"--cpu=60",
		"--as=2147483648",
		"--nproc=1256", // baseline 1000 + 256 the target may add
		"--fsize=67108864",
		"--unshare-all",
		"--die-with-parent",
		"--clearenv",
		"--ro-bind /t /t",
		"--bind /s /s",
		"--chdir /s",
	] {
		assert!(line.contains(needle), "missing {needle:?} in {line}");
	}
	assert!(!line.contains("--share-net"), "network must not be shared");
	assert!(!line.contains("--bind /t"), "the target must not be bound writable");
	assert_eq!(argv.last().map(String::as_str), Some("/usr/bin/true"));
	assert_eq!(p.argv(&[], "t", "p", "b", 0).unwrap_err(), PolicyError::EmptyCommand);
}

#[test]
fn a_missing_sandbox_tool_means_no_command_at_all() {
	let p = SandboxPolicy::new("/t", "/s", Limits::conservative()).unwrap();
	assert_eq!(
		p.command_in(&["/nonexistent-dir"], &["/usr/bin/true"])
			.unwrap_err(),
		PolicyError::SandboxUnavailable("timeout".to_owned())
	);
}

// ---- enforcement (real processes)
// ---------------------------------------------------------------

#[test]
fn the_target_is_read_only_and_scratch_is_the_only_writable_place() {
	if !usable() {
		return;
	}
	let (p, target, scratch) = policy("rw");
	let read = run(&p, &format!("cat {}/source.txt", target.display()));
	assert_eq!(String::from_utf8_lossy(&read.stdout), "TARGET_SOURCE", "the target is readable");
	let write_target = run(&p, &format!("echo x > {}/new.txt", target.display()));
	assert!(!write_target.status.success(), "writing into the target must fail");
	assert!(!target.join("new.txt").exists());
	let overwrite = run(&p, &format!("echo x > {}/source.txt", target.display()));
	assert!(!overwrite.status.success());
	assert_eq!(fs::read_to_string(target.join("source.txt")).unwrap(), "TARGET_SOURCE");
	let write_scratch = run(&p, "echo kept > artifacts/result.txt && echo kept > \"$HOME/h.txt\"");
	assert!(write_scratch.status.success(), "{}", String::from_utf8_lossy(&write_scratch.stderr));
	assert_eq!(
		fs::read_to_string(scratch.join("artifacts/result.txt"))
			.unwrap()
			.trim(),
		"kept"
	);
	assert!(scratch.join("home/h.txt").exists(), "HOME is scratch-local");
	let write_system = run(&p, "echo x > /usr/pwned");
	assert!(!write_system.status.success(), "system directories are read-only");
	let write_tmp = run(&p, "echo x > /tmp/pwned 2>&1");
	assert!(!write_tmp.status.success(), "there is no host /tmp inside the sandbox");
}

#[test]
fn the_ambient_environment_does_not_reach_the_target() {
	if !usable() {
		return;
	}
	let (p, ..) = policy("env");
	let p = p.allow_env("LANG", "C").unwrap();
	let mut cmd = p.command(&["/usr/bin/env"]).unwrap();
	cmd.env("AMBIENT_TOKEN", "leak-me")
		.env("HOME", "/home/real")
		.env("SSH_AUTH_SOCK", "/run/agent");
	let out = cmd.output().unwrap();
	let text = String::from_utf8_lossy(&out.stdout).into_owned();
	let mut seen: Vec<&str> = text
		.lines()
		.filter_map(|l| l.split_once('=').map(|(n, _)| n))
		.collect();
	seen.sort_unstable();
	let mut want: Vec<String> = p.environment().into_iter().map(|(n, _)| n).collect();
	// bubblewrap adds PWD for its --chdir (the assigned directory); it carries no
	// host data.
	want.push("PWD".to_owned());
	want.sort_unstable();
	assert_eq!(seen, want, "exactly the allowlisted and scratch-local variables: {text}");
	assert!(
		!text.contains("leak-me") && !text.contains("/home/real") && !text.contains("/run/agent")
	);
}

#[test]
fn there_is_no_network_not_even_the_hosts_loopback() {
	if !usable() {
		return;
	}
	let (p, ..) = policy("net");
	let listener = TcpListener::bind("127.0.0.1:0").unwrap();
	let port = listener.local_addr().unwrap().port();
	// control: the same connection from outside the sandbox works
	let host = std::process::Command::new("/usr/bin/bash")
		.args(["-c", &format!("exec 3<>/dev/tcp/127.0.0.1/{port}")])
		.status()
		.unwrap();
	assert!(host.success(), "control: the listener is reachable from the host");
	let inside = run(&p, &format!("exec 3<>/dev/tcp/127.0.0.1/{port}"));
	assert!(!inside.status.success(), "the host loopback must be unreachable from the sandbox");
	let external = run(&p, "exec 3<>/dev/tcp/1.1.1.1/53");
	assert!(!external.status.success(), "no external network");
	let alive = run(&p, "echo still-runs");
	assert!(alive.status.success(), "control: the sandbox itself runs");
}

#[test]
fn wall_clock_and_file_size_limits_are_enforced() {
	if !usable() {
		return;
	}
	let base = dir("limits");
	let target = base.join("target");
	fs::create_dir_all(&target).unwrap();
	let limits = Limits { wall_seconds: 1, file_bytes: 1024, ..Limits::conservative() };
	let p = SandboxPolicy::new(&target, base.join("scratch"), limits).unwrap();
	p.prepare_scratch().unwrap();
	let started = Instant::now();
	let slow = run(&p, "sleep 30");
	assert!(!slow.status.success());
	assert!(started.elapsed() < Duration::from_secs(15), "the wall-clock limit killed it");
	let big = run(&p, "head -c 100000 /dev/zero > artifacts/big.bin");
	assert!(!big.status.success(), "writing past the file-size limit must fail");
	let size = fs::metadata(base.join("scratch/artifacts/big.bin"))
		.map(|m| m.len())
		.unwrap_or(0);
	assert!(size <= 1024, "{size} bytes written past a 1024 byte limit");
}

#[test]
fn a_symlinked_scratch_directory_is_refused() {
	let base = dir("symlink-scratch");
	let real = base.join("real");
	fs::create_dir_all(&real).unwrap();
	let link = base.join("link");
	std::os::unix::fs::symlink(&real, &link).unwrap();
	let target = base.join("target");
	fs::create_dir_all(&target).unwrap();
	let p = SandboxPolicy::new(&target, &link, Limits::conservative()).unwrap();
	let err = p.prepare_scratch().unwrap_err();
	assert!(err.to_string().contains("must not be a symlink"), "{err}");
	assert!(!real.join("home").exists(), "nothing was created behind the link");
}
