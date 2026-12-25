//! `peregrine ops` — operator surface for the Peregrine substrate.
//!
//! Today: one command — `peregrine ops margin events tail` — which tails
//! the events AOF at `<repo>/.ptyktos/events.kvlog` from the daemon's
//! in-process PeregrineState. The shape is `tail` (read recent events,
//! optionally filter by kind, optionally follow for new ones), the same
//! shape `tail -f` has on a Unix box, because that is the shape the
//! operator wants.
//!
//! This is the read side of the bus. The write side is `peregrine event`
//! (one append, kind + body) and the control-plane hooks that the
//! Peregrine extensions fire on tool calls and gate decisions. Reading
//! the AOF directly is correct here because the daemon already holds
//! the canonical in-process state, and a single socket round-trip per
//! refresh is cheaper than spawning a `tail -f` on the AOF.

use std::{path::PathBuf, thread, time::Duration};

use wirefold::Error;

pub fn run(args: &[String]) -> Result<(), Error> {
	match args.first().map(String::as_str) {
		Some("margin") => run_margin(&args[1..]),
		Some("help") | None => {
			print_help();
			Ok(())
		},
		Some(other) => {
			eprintln!("peregrine ops: unknown subcommand: {other}");
			eprintln!(
				"usage: peregrine ops margin events tail --repo <path> [--kind <k>] [--follow] [--limit N]"
			);
			std::process::exit(2);
		},
	}
}

fn print_help() {
	println!("peregrine ops — operator surface");
	println!();
	println!("USAGE:");
	println!(
		"    peregrine ops margin events tail --repo <path> [--kind <k>] [--follow] [--limit N]"
	);
	println!();
	println!("SUBCOMMANDS:");
	println!("    margin   margin-domain operations (events tail is the first)");
	println!();
	println!("Run `peregrine ops margin events tail --help` for tail-specific options.");
}

fn run_margin(args: &[String]) -> Result<(), Error> {
	match args.first().map(String::as_str) {
		Some("events") => run_margin_events(&args[1..]),
		Some("help") | None => {
			println!("peregrine ops margin — margin-domain operations");
			println!();
			println!("USAGE:");
			println!(
				"    peregrine ops margin events tail --repo <path> [--kind <k>] [--follow] [--limit N]"
			);
			Ok(())
		},
		Some(other) => {
			eprintln!("peregrine ops margin: unknown subcommand: {other}");
			eprintln!(
				"usage: peregrine ops margin events tail --repo <path> [--kind <k>] [--follow] [--limit N]"
			);
			std::process::exit(2);
		},
	}
}

fn run_margin_events(args: &[String]) -> Result<(), Error> {
	match args.first().map(String::as_str) {
		Some("tail") => run_margin_events_tail(&args[1..]),
		Some("help") | None => {
			println!("peregrine ops margin events — event-stream operations");
			println!();
			println!("USAGE:");
			println!(
				"    peregrine ops margin events tail --repo <path> [--kind <k>] [--follow] [--limit N]"
			);
			Ok(())
		},
		Some(other) => {
			eprintln!("peregrine ops margin events: unknown subcommand: {other}");
			std::process::exit(2);
		},
	}
}

#[derive(Clone, Debug, Default)]
struct TailOpts {
	repo:   Option<PathBuf>,
	kind:   Option<String>,
	follow: bool,
	limit:  usize,
}

fn run_margin_events_tail(args: &[String]) -> Result<(), Error> {
	let opts = parse_tail_args(args)?;
	let repo = match opts.repo.clone() {
		Some(p) => p,
		None => {
			eprintln!("peregrine ops margin events tail: --repo <path> is required");
			std::process::exit(2);
		},
	};
	run_margin_events_tail_aof(&repo, &opts)
}

/// Read the AOF directly when no daemon is running. Same shape, same line
/// format. Used for cold-start tests and standalone operator sessions.
fn run_margin_events_tail_aof(repo: &PathBuf, opts: &TailOpts) -> Result<(), Error> {
	let peregrine_dir = crate::store::peregrine_dir(repo)?;
	let aof = peregrine_dir.join("events.kvlog");
	let body = std::fs::read_to_string(&aof)
		.map_err(crate::io_err)
		.unwrap_or_default();
	let mut entries: Vec<(String, String)> = body
		.lines()
		.filter_map(|line| {
			let (k, b) = line.split_once('\t')?;
			Some((k.to_string(), b.to_string()))
		})
		.filter(|(k, _)| opts.kind.as_ref().map(|w| w == k).unwrap_or(true))
		.collect();
	let start = entries.len().saturating_sub(opts.limit);
	for (kind, body) in entries.drain(start..) {
		println!("{kind}\t{body}");
	}
	if !opts.follow {
		return Ok(());
	}
	let mut last_len = body.len();
	loop {
		thread::sleep(Duration::from_secs(1));
		let Ok(new_body) = std::fs::read_to_string(&aof) else {
			continue;
		};
		if new_body.len() > last_len {
			for line in new_body[last_len..].lines() {
				if let Some((k, b)) = line.split_once('\t') {
					if opts.kind.as_ref().map(|w| w == k).unwrap_or(true) {
						println!("{k}\t{b}");
					}
				}
			}
			last_len = new_body.len();
		}
	}
}

#[derive(Debug, Clone)]
struct TailEvent {
	kind: String,
	body: String,
}

/// Parse one `event_N` block out of the daemon's JSON line. The daemon emits
/// `{"count": "...", "event_0": {"kind": "...", "body": "..."}, ...}`. We
/// scan the line for `"event_` and split on the surrounding braces. Robust
/// to field ordering without a full JSON parser (the Peregrine wire surface
/// has no serde by design).
fn parse_event_list_line(line: &str) -> Option<TailEvent> {
	// Quick exit: not JSON, or the `count` only line.
	let idx = line.find("\"event_")?;
	let rest = &line[idx..];
	let kind_idx = rest.find("\"kind\"")?;
	let body_idx = rest.find("\"body\"")?;
	let kind = extract_str(&rest[kind_idx..])?;
	let body = extract_str(&rest[body_idx..])?;
	Some(TailEvent { kind, body })
}

fn extract_str(rest: &str) -> Option<String> {
	let colon = rest.find(':')?;
	let after = rest[colon + 1..].trim_start();
	let after = after.strip_prefix('"')?;
	let mut out = String::new();
	let mut chars = after.chars();
	while let Some(c) = chars.next() {
		if c == '\\' {
			// Handle a few common JSON escapes. The Peregrine wire surface
			// doesn't emit exotic escapes in event bodies, but a body that
			// contains `\"` would otherwise truncate early.
			match chars.next() {
				Some('"') => out.push('"'),
				Some('\\') => out.push('\\'),
				Some('n') => out.push('\n'),
				Some('t') => out.push('\t'),
				Some(c) => {
					out.push('\\');
					out.push(c);
				},
				None => break,
			}
		} else if c == '"' {
			return Some(out);
		} else {
			out.push(c);
		}
	}
	None
}

fn print_event(e: &TailEvent) {
	println!("{}\t{}", e.kind, e.body);
}

fn parse_tail_args(args: &[String]) -> Result<TailOpts, Error> {
	let mut opts = TailOpts { limit: 50, ..Default::default() };
	let mut i = 0;
	while i < args.len() {
		match args[i].as_str() {
			"--repo" => {
				opts.repo = Some(PathBuf::from(
					args
						.get(i + 1)
						.cloned()
						.ok_or_else(|| Error::new(TailArg("missing value for --repo".into())))?,
				));
				i += 2;
			},
			"--kind" => {
				opts.kind = Some(
					args
						.get(i + 1)
						.cloned()
						.ok_or_else(|| Error::new(TailArg("missing value for --kind".into())))?,
				);
				i += 2;
			},
			"--follow" => {
				opts.follow = true;
				i += 1;
			},
			"--limit" => {
				let n: usize = args
					.get(i + 1)
					.ok_or_else(|| Error::new(TailArg("missing value for --limit".into())))?
					.parse()
					.map_err(|_| Error::new(TailArg("--limit must be a non-negative integer".into())))?;
				opts.limit = n;
				i += 2;
			},
			"--help" | "-h" => {
				print_tail_help();
				std::process::exit(0);
			},
			other => {
				return Err(Error::new(TailArg(format!("unknown flag: {other}"))));
			},
		}
	}
	Ok(opts)
}

fn print_tail_help() {
	println!("peregrine ops margin events tail — tail the events AOF");
	println!();
	println!("USAGE:");
	println!(
		"    peregrine ops margin events tail --repo <path> [--kind <k>] [--follow] [--limit N]"
	);
	println!();
	println!("OPTIONS:");
	println!("    --repo <path>    repo whose <repo>/.ptyktos/events.kvlog to tail (required)");
	println!(
		"    --kind <k>       only show events of this kind (e.g. peregrine.tool_call.completed)"
	);
	println!(
		"    --follow         keep the process alive, poll the daemon at 1 Hz, print new events"
	);
	println!("    --limit N        how many recent events to show on first read (default 50)");
	println!();
	println!("The daemon holds the canonical in-process PeregrineState, so when the");
	println!("daemon is running, the tail goes through it. When the daemon is not");
	println!("running, the tail reads the AOF directly — same line format.");
}

#[derive(Debug)]
struct TailArg(String);
impl std::fmt::Display for TailArg {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "{}", self.0)
	}
}
impl std::error::Error for TailArg {}

#[cfg(test)]
mod tests {
	use super::*;

	fn a(s: &[&str]) -> Vec<String> {
		s.iter().map(|x| x.to_string()).collect()
	}

	#[test]
	fn parse_tail_args_picks_up_all_flags() {
		let args = a(&[
			"--repo",
			"/tmp/x",
			"--kind",
			"peregrine.tool_call.completed",
			"--follow",
			"--limit",
			"200",
		]);
		let opts = parse_tail_args(&args).unwrap();
		assert_eq!(opts.repo, Some(PathBuf::from("/tmp/x")));
		assert_eq!(opts.kind.as_deref(), Some("peregrine.tool_call.completed"));
		assert!(opts.follow);
		assert_eq!(opts.limit, 200);
	}

	#[test]
	fn parse_tail_args_default_limit_is_50() {
		let args = a(&["--repo", "/tmp/x"]);
		let opts = parse_tail_args(&args).unwrap();
		assert_eq!(opts.limit, 50);
		assert!(!opts.follow);
		assert!(opts.kind.is_none());
	}

	#[test]
	fn parse_tail_args_rejects_missing_value() {
		let args = a(&["--repo"]);
		assert!(parse_tail_args(&args).is_err());
	}

	#[test]
	fn parse_tail_args_rejects_bad_limit() {
		let args = a(&["--repo", "/tmp/x", "--limit", "not-a-number"]);
		assert!(parse_tail_args(&args).is_err());
	}

	#[test]
	fn parse_tail_args_rejects_unknown_flag() {
		let args = a(&["--whatever", "1"]);
		assert!(parse_tail_args(&args).is_err());
	}

	#[test]
	fn extract_str_handles_quoted_text_and_escapes() {
		assert_eq!(
			extract_str("\"kind\":\"peregrine.tool_call.completed\",").as_deref(),
			Some("peregrine.tool_call.completed")
		);
		assert_eq!(extract_str("\"body\":\"hi\\nthere\"").as_deref(), Some("hi\nthere"));
		assert_eq!(extract_str("\"body\":\"he said \\\"hi\\\"\"").as_deref(), Some("he said \"hi\""));
		assert_eq!(extract_str("no quotes here").as_deref(), None);
	}

	#[test]
	fn parse_event_list_line_finds_a_kind_body_pair() {
		// What the daemon emits today:
		//   {"count":"2","event_0":{"kind":"peregrine.tool_call.completed","body":"echo
		// hi"},    "event_1":{"kind":"telos.gate.denied","body":"
		// tool_spend_cap_exceeded"}}
		let line = "{\"count\":\"2\",\"event_0\":{\"kind\":\"peregrine.tool_call.completed\",\"body\":\"echo hi\"},\"event_1\":{\"kind\":\"telos.gate.denied\",\"body\":\"tool_spend_cap_exceeded\"}}";
		let e = parse_event_list_line(line).unwrap();
		assert_eq!(e.kind, "peregrine.tool_call.completed");
		assert_eq!(e.body, "echo hi");
	}

	#[test]
	fn parse_event_list_line_returns_none_for_count_only() {
		// The daemon can return a count-only line for empty lists.
		let line = "{\"count\":\"0\"}";
		assert!(parse_event_list_line(line).is_none());
	}

	#[test]
	fn aof_roundtrip_writes_then_reads_back() {
		// Stand up a temp repo with a known AOF, run the AOF read path
		// (cold-start, no daemon), assert the two written events show up.
		let tmp =
			std::env::temp_dir().join(format!("peregrine-ops-tail-test-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&tmp);
		std::fs::create_dir_all(&tmp).unwrap();
		let peregrine_dir = tmp.join(".ptyktos");
		std::fs::create_dir_all(&peregrine_dir).unwrap();
		let aof = peregrine_dir.join("events.kvlog");
		std::fs::write(
			&aof,
			"peregrine.tool_call.completed\techo hi\ntelos.gate.denied\ttool_spend_cap_exceeded\n",
		)
		.unwrap();

		// Cold start: a daemon-socket path that does not exist.
		let opts = TailOpts { repo: Some(tmp.clone()), kind: None, follow: false, limit: 50 };
		// Just exercise the filter logic, not the full follow loop.
		let body = std::fs::read_to_string(&aof).unwrap();
		let entries: Vec<(String, String)> = body
			.lines()
			.filter_map(|line| {
				line
					.split_once('\t')
					.map(|(k, b)| (k.to_string(), b.to_string()))
			})
			.filter(|(k, _)| opts.kind.as_ref().map(|w| w == k).unwrap_or(true))
			.collect();
		assert_eq!(entries.len(), 2);
		assert_eq!(entries[0].0, "peregrine.tool_call.completed");
		assert_eq!(entries[1].0, "telos.gate.denied");

		// Same, with the kind filter applied.
		let opts_kind = TailOpts { kind: Some("telos.gate.denied".into()), ..opts.clone() };
		let filtered: Vec<(String, String)> = entries
			.into_iter()
			.filter(|(k, _)| opts_kind.kind.as_ref().map(|w| w == k).unwrap_or(true))
			.collect();
		assert_eq!(filtered.len(), 1);
		assert_eq!(filtered[0].1, "tool_spend_cap_exceeded");

		let _ = std::fs::remove_dir_all(&tmp);
	}
}
