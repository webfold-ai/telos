//! Agent sessions for the fleet list and the agent panels, read through
//! `telos-session`.
//!
//! Nothing here reads a harness transcript. `telos-session discover` names
//! the sessions a store holds and `telos-session import` turns one of them
//! into canonical `telos.session.v1` records; this module maps that output
//! onto the types the canvas draws. Discovery reads directories only and runs
//! on every refresh. A transcript is imported for a session that is opened.
//! `TELOS_SESSION_BIN` overrides the binary, in the style of
//! `TELOS_HARNESS_BIN`.

mod fold;
mod model;
mod provider;
mod record;
mod tools;

use std::{
	fs,
	path::Path,
	process::{Command as ProcessCommand, Stdio},
	time::{Duration, SystemTime},
};

use chrono::{DateTime, Utc};
pub use model::{
	ActivityAgent, ActivityEvent, ActivitySession, ActivityTool, WorkspaceSessionMeta,
};
pub use provider::Provider;
use record::format_ts;

/// Overrides the `telos-session` binary.
const SESSION_BIN: &str = "TELOS_SESSION_BIN";
const DEFAULT_SESSION_BIN: &str = "telos-session";
/// How many sessions one provider adds to the fleet list.
const MAX_SESSIONS: usize = 64;
/// How long after its last write a session counts as live.
const LIVE_WINDOW: Duration = Duration::from_secs(5 * 60);
const LIVE: &str = "live";
const REPLAY: &str = "replay";

/// The session inventory for one provider: newest first, at most
/// [`MAX_SESSIONS`] entries.
///
/// # Errors
/// When `telos-session` cannot be run, or prints something other than sessions.
pub fn workspace_metadata(provider: Provider) -> Result<Vec<WorkspaceSessionMeta>, String> {
	Ok(discover(provider)?
		.into_iter()
		.map(|(meta, _)| meta)
		.take(MAX_SESSIONS)
		.collect())
}

/// One opened session's activity: the transcript `telos-session` holds for it,
/// folded for the panel.
///
/// # Errors
/// When `telos-session` cannot be run, fails, or no longer lists the session.
pub fn session_activity(provider: Provider, session_id: &str) -> Result<ActivitySession, String> {
	let (meta, _) = discover(provider)?
		.into_iter()
		.find(|(meta, _)| meta.id == session_id)
		.ok_or_else(|| format!("session {}:{session_id} is no longer available", provider.name()))?;
	let args = [
		"import",
		"--from",
		provider.source(),
		provider.import_flag(),
		meta.source_path.as_str(),
		"--out",
		"-",
	];
	let stdout = run_program(&session_bin(), &args)?;
	let live = meta.status == LIVE;
	Ok(fold::fold(meta, live, record::parse(&stdout)?))
}

/// Every session a provider's store holds, newest first.
fn discover(provider: Provider) -> Result<Vec<(WorkspaceSessionMeta, Option<SystemTime>)>, String> {
	let stdout = run_program(&session_bin(), &["discover", "--json"])?;
	Ok(newest_first(stamped(provider, &parse_found(&stdout)?)))
}

/// One session as `telos-session discover --json` names it. `bytes` is not
/// read.
#[derive(Debug, serde::Deserialize)]
struct Found {
	source: String,
	path:   String,
}

/// Read `discover` output. A line that is not a session is an error: the
/// fleet would otherwise quietly be shorter than the store.
fn parse_found(stdout: &[u8]) -> Result<Vec<Found>, String> {
	String::from_utf8_lossy(stdout)
		.lines()
		.filter(|line| !line.trim().is_empty())
		.enumerate()
		.map(|(index, line)| {
			serde_json::from_str::<Found>(line).map_err(|error| {
				format!("line {} of telos-session discover is not a session: {error}", index + 1)
			})
		})
		.collect()
}

/// The provider's sessions among those `discover` named, each stamped with
/// the time its store last wrote it. A path that cannot be read now is still
/// listed, without a time.
fn stamped(provider: Provider, found: &[Found]) -> Vec<(WorkspaceSessionMeta, Option<SystemTime>)> {
	found
		.iter()
		.filter(|found| found.source == provider.source())
		.map(|found| {
			let path = Path::new(&found.path);
			let modified = fs::metadata(path)
				.and_then(|metadata| metadata.modified())
				.ok();
			let meta = WorkspaceSessionMeta {
				id:          provider.session_id(path),
				provider:    provider.name().to_owned(),
				title:       provider.fallback_title().to_owned(),
				directory:   provider.directory_from_path(path),
				source_path: found.path.clone(),
				updated_at:  modified.map(format_time),
				status:      status_of(modified).to_owned(),
			};
			(meta, modified)
		})
		.collect()
}

/// Newest first. A session with no readable time sorts last.
fn newest_first(
	mut sessions: Vec<(WorkspaceSessionMeta, Option<SystemTime>)>,
) -> Vec<(WorkspaceSessionMeta, Option<SystemTime>)> {
	sessions.sort_by(|(a, a_time), (b, b_time)| b_time.cmp(a_time).then_with(|| a.id.cmp(&b.id)));
	sessions
}

/// `live` while the store wrote the session within [`LIVE_WINDOW`], else
/// `replay`.
fn status_of(modified: Option<SystemTime>) -> &'static str {
	// A time ahead of the clock cannot age, so it counts as live.
	let live =
		modified.is_some_and(|modified| modified.elapsed().map_or(true, |age| age <= LIVE_WINDOW));
	if live { LIVE } else { REPLAY }
}

fn format_time(time: SystemTime) -> String {
	format_ts(DateTime::<Utc>::from(time))
}

/// Run `telos-session` and return what it wrote to stdout.
fn run_program(program: &str, args: &[&str]) -> Result<Vec<u8>, String> {
	let output = ProcessCommand::new(program)
		.args(args)
		.stdin(Stdio::null())
		.output()
		.map_err(|error| match error.kind() {
			std::io::ErrorKind::NotFound => {
				format!("{program} is not on PATH; set {SESSION_BIN} to point at it")
			},
			_ => format!("cannot run {program}: {error}"),
		})?;
	if output.status.success() {
		return Ok(output.stdout);
	}
	let stderr = String::from_utf8_lossy(&output.stderr);
	Err(format!("{} {} failed: {}", program, args.join(" "), stderr.trim()))
}

/// The `telos-session` binary: `TELOS_SESSION_BIN`, else `telos-session` on
/// PATH.
fn session_bin() -> String {
	std::env::var(SESSION_BIN)
		.ok()
		.filter(|value| !value.is_empty())
		.unwrap_or_else(|| DEFAULT_SESSION_BIN.to_owned())
}

#[cfg(test)]
mod tests {
	use super::*;

	/// A directory that removes itself when the test ends.
	struct Store(std::path::PathBuf);

	impl Store {
		fn new(tag: &str) -> Self {
			let dir = std::env::temp_dir().join(format!("void-sessions-{tag}-{}", std::process::id()));
			fs::create_dir_all(&dir).expect("the test store is created");
			Store(dir)
		}

		/// Write a session file with the given modification time and return the
		/// `discover` line that names it.
		fn session(&self, name: &str, source: &str, modified: SystemTime) -> String {
			let path = self.0.join(name);
			let file = fs::File::create(&path).expect("the session file is created");
			file
				.set_modified(modified)
				.expect("the session file is stamped");
			serde_json::json!({ "source": source, "bytes": 1, "path": path }).to_string() + "\n"
		}
	}

	impl Drop for Store {
		fn drop(&mut self) {
			let _ = fs::remove_dir_all(&self.0);
		}
	}

	const HOUR: Duration = Duration::from_secs(60 * 60);
	const MINUTE: Duration = Duration::from_secs(60);

	fn listed(stdout: &str) -> Vec<(WorkspaceSessionMeta, Option<SystemTime>)> {
		newest_first(stamped(Provider::Claude, &parse_found(stdout.as_bytes()).unwrap()))
	}

	#[test]
	fn a_missing_binary_is_an_error_naming_the_override() {
		let error = run_program("/nonexistent/telos-session", &["discover", "--json"]).unwrap_err();
		assert!(error.contains(SESSION_BIN), "{error}");
	}

	#[test]
	fn discover_output_that_is_not_sessions_is_an_error_naming_the_line() {
		let error = parse_found(b"{\"source\":\"pi\",\"path\":\"/x\"}\nnot json\n").unwrap_err();
		assert!(error.starts_with("line 2 of telos-session discover is not a session"), "{error}");
	}

	#[test]
	fn the_inventory_lists_only_the_provider_s_sessions_newest_first() {
		let store = Store::new("order");
		let now = SystemTime::now();
		let stdout = format!(
			"{}{}{}",
			store.session("older.jsonl", "claude-code", now - HOUR),
			store.session("newer.jsonl", "claude-code", now - 2 * HOUR),
			store.session("rollout-x.jsonl", "codex", now),
		);
		let sessions = listed(&stdout);
		let ids: Vec<&str> = sessions.iter().map(|(meta, _)| meta.id.as_str()).collect();
		assert_eq!(ids, ["older", "newer"]);
		let first = &sessions[0].0;
		assert_eq!(first.provider, "claude");
		assert_eq!(first.title, "Claude Code session");
		assert_eq!(first.source_path, store.0.join("older.jsonl").display().to_string());
	}

	#[test]
	fn a_session_written_within_five_minutes_is_live_and_an_older_one_is_replay() {
		let store = Store::new("live");
		let now = SystemTime::now();
		let stdout = format!(
			"{}{}{}",
			store.session("fresh.jsonl", "claude-code", now - MINUTE),
			store.session("stale.jsonl", "claude-code", now - HOUR),
			"{\"source\":\"claude-code\",\"path\":\"/no/such/session.jsonl\"}\n",
		);
		let sessions = listed(&stdout);
		let statuses: Vec<(&str, &str, bool)> = sessions
			.iter()
			.map(|(meta, _)| (meta.id.as_str(), meta.status.as_str(), meta.updated_at.is_some()))
			.collect();
		assert_eq!(statuses, [
			("fresh", "live", true),
			("stale", "replay", true),
			("session", "replay", false)
		]);
	}
}
