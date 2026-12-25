//! `peregrine-tui <receipts.jsonl>` — watch the policy gate decide.
//!
//! The view is read-only by construction: this binary opens the receipt log for
//! reading and never for writing, and holds no state the gate does not own.

use std::{
	env,
	io::{self, IsTerminal},
	path::PathBuf,
	process::ExitCode,
};

use anyhow::{Context, Result, bail};
use crossterm::{
	cursor,
	event::{self, Event, KeyCode, KeyEvent, KeyEventKind},
	execute,
	terminal::{self as cterm, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{Terminal, backend::CrosstermBackend};
use peregrine_tui::{
	DEFAULT_LIMIT, Feed, Filter, Screen,
	ui::{self, POLL_INTERVAL},
};

const USAGE: &str = "\
peregrine-tui — read-only view over telos' decision stream (the gate's receipt log)

USAGE:
    peregrine-tui <receipts.jsonl> [--limit N] [--no-follow] [--dump]

ARGS:
    <receipts.jsonl>    the file telos-gate writes with `--receipts`
                        (falls back to $TELOS_RECEIPTS)

OPTIONS:
    --limit N           keep the newest N receipts in the window (default 10000)
    --no-follow         open paused instead of following the tail
    --dump              print what the view would show and exit (automatic when
                        stdout is not a terminal)
    -h, --help          this text

KEYS:
    q quit     / search    a allow-only   d deny-only   0 all
    f follow   ↑↓ move     g first        G last        Esc clear search
";

#[derive(Debug, PartialEq, Eq)]
struct Args {
	path:   PathBuf,
	limit:  usize,
	follow: bool,
	dump:   bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Parsed {
	Help,
	Run(Args),
}

/// Parse the command line. `env_receipts` is `$TELOS_RECEIPTS`, passed in
/// rather than read from the process so the parsing is testable without
/// mutating the environment.
fn parse_args(args: &[String], env_receipts: Option<&str>) -> Result<Parsed> {
	let mut path: Option<PathBuf> = None;
	let mut limit = DEFAULT_LIMIT;
	let mut follow = true;
	let mut dump = false;
	let mut index = 0;
	while index < args.len() {
		let arg = args[index].as_str();
		index += 1;
		match arg {
			"-h" | "--help" => return Ok(Parsed::Help),
			"--no-follow" => follow = false,
			"--dump" => dump = true,
			"--limit" => {
				let value = args.get(index).with_context(|| "--limit needs a count")?;
				index += 1;
				limit = value
					.parse::<usize>()
					.with_context(|| format!("--limit must be a positive number, got {value:?}"))?;
				if limit == 0 {
					bail!("--limit must be at least 1");
				}
			},
			other if other.starts_with("--") => bail!("unknown option {other:?}\n\n{USAGE}"),
			other => {
				if path.is_some() {
					bail!("only one receipt log can be watched at a time\n\n{USAGE}");
				}
				path = Some(PathBuf::from(other));
			},
		}
	}
	let path = match path {
		Some(path) => path,
		None => match env_receipts {
			Some(value) if !value.is_empty() => PathBuf::from(value),
			_ => bail!(
				"no receipt log named\n\nGive the file telos-gate writes with --receipts, or set \
				 $TELOS_RECEIPTS.\n\n{USAGE}"
			),
		},
	};
	Ok(Parsed::Run(Args { path, limit, follow, dump }))
}

fn main() -> ExitCode {
	match run() {
		Ok(()) => ExitCode::SUCCESS,
		Err(error) => {
			eprintln!("peregrine-tui: {error:#}");
			ExitCode::from(2)
		},
	}
}

fn run() -> Result<()> {
	let args: Vec<String> = env::args().skip(1).collect();
	let env_receipts = env::var("TELOS_RECEIPTS").ok();
	let args = match parse_args(&args, env_receipts.as_deref())? {
		Parsed::Help => {
			print!("{USAGE}");
			return Ok(());
		},
		Parsed::Run(args) => args,
	};
	let mut feed = Feed::new(&args.path, args.limit);
	feed
		.poll()
		.with_context(|| format!("cannot read {}", args.path.display()))?;
	let mut screen = Screen::new(feed);
	screen.follow = args.follow;
	if args.follow {
		screen.to_end();
	}
	if args.dump || !io::stdout().is_terminal() {
		dump(&screen);
		return Ok(());
	}
	interactive(screen)
}

/// Print the list once and exit. Same formatter as the terminal view, so a
/// script and an operator read the same columns.
fn dump(screen: &Screen) {
	println!("{}", ui::header(screen));
	for entry in screen
		.visible()
		.iter()
		.map(|&index| &screen.feed.entries()[index])
	{
		println!("{}", ui::list_line(entry));
	}
}

fn interactive(mut screen: Screen) -> Result<()> {
	cterm::enable_raw_mode().context("cannot put the terminal in raw mode")?;
	let mut stdout = io::stdout();
	if let Err(error) = execute!(stdout, EnterAlternateScreen) {
		let _ = cterm::disable_raw_mode();
		return Err(error).context("cannot enter the alternate screen");
	}
	let mut terminal = match Terminal::new(CrosstermBackend::new(stdout)) {
		Ok(terminal) => terminal,
		Err(error) => {
			let _ = cterm::disable_raw_mode();
			return Err(error).context("cannot start the terminal");
		},
	};
	let result = event_loop(&mut terminal, &mut screen);
	// Restore before reporting: an error printed onto the alternate screen and
	// then torn down is an error nobody reads.
	let _ = cterm::disable_raw_mode();
	let mut stdout = io::stdout();
	let _ = execute!(stdout, LeaveAlternateScreen, cursor::Show);
	result
}

fn event_loop(
	terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
	screen: &mut Screen,
) -> Result<()> {
	loop {
		// Cheap: a metadata call and whatever bytes the gate appended since the
		// last pass. A read error must not kill the view — the file can be
		// replaced mid-read by a rotation — so it is retried on the next tick.
		let _ = screen.poll();
		terminal.draw(|frame| ui::draw(frame, screen))?;
		if !event::poll(POLL_INTERVAL)? {
			continue;
		}
		let Event::Key(key) = event::read()? else {
			continue;
		};
		if key.kind != KeyEventKind::Press {
			continue;
		}
		if handle_key(screen, key) {
			return Ok(());
		}
	}
}

/// Apply one keystroke. Returns true when the view should close.
fn handle_key(screen: &mut Screen, key: KeyEvent) -> bool {
	if screen.searching {
		match key.code {
			KeyCode::Enter => screen.searching = false,
			KeyCode::Esc => {
				screen.clear_query();
				screen.searching = false;
			},
			KeyCode::Backspace => screen.pop_query(),
			KeyCode::Char(c) => screen.push_query(c),
			_ => {},
		}
		return false;
	}
	match key.code {
		KeyCode::Char('q') => return true,
		KeyCode::Char('/') => screen.searching = true,
		KeyCode::Char('a') => screen.set_filter(Filter::Allow),
		KeyCode::Char('d') => screen.set_filter(Filter::Deny),
		KeyCode::Char('0') => screen.set_filter(Filter::All),
		KeyCode::Char('f') => {
			screen.follow = !screen.follow;
			if screen.follow {
				screen.to_end();
			}
		},
		KeyCode::Char('g') => screen.to_start(),
		KeyCode::Char('G') => screen.to_end(),
		KeyCode::Down | KeyCode::Char('j') => screen.shift(1),
		KeyCode::Up | KeyCode::Char('k') => screen.shift(-1),
		KeyCode::PageDown => screen.shift(10),
		KeyCode::PageUp => screen.shift(-10),
		KeyCode::Esc => {
			screen.clear_query();
			screen.set_filter(Filter::All);
		},
		_ => {},
	}
	false
}

#[cfg(test)]
mod tests {
	use super::*;

	fn args(list: &[&str]) -> Vec<String> {
		list.iter().map(|s| (*s).to_owned()).collect()
	}

	#[test]
	fn a_path_and_a_limit_are_read() {
		let parsed = parse_args(&args(&["/var/log/receipts.jsonl", "--limit", "50"]), None).unwrap();
		assert_eq!(
			parsed,
			Parsed::Run(Args {
				path:   PathBuf::from("/var/log/receipts.jsonl"),
				limit:  50,
				follow: true,
				dump:   false,
			})
		);
	}

	/// The environment is the documented fallback, because a gate started with
	/// `--receipts` has no other way to tell a viewer where its log is.
	#[test]
	fn the_environment_supplies_the_path_when_none_is_given() {
		let parsed = parse_args(&args(&["--no-follow"]), Some("/run/telos/receipts.jsonl")).unwrap();
		let Parsed::Run(run) = parsed else {
			panic!("expected a run");
		};
		assert_eq!(run.path, PathBuf::from("/run/telos/receipts.jsonl"));
		assert!(!run.follow);
	}

	/// Guessing a path would open an empty view and look like a gate that
	/// decided nothing; no path is an error that says what to pass.
	#[test]
	fn no_path_and_no_environment_is_an_error_that_names_the_gate_flag() {
		let error = parse_args(&args(&[]), None).unwrap_err();
		let message = format!("{error:#}");
		assert!(message.contains("--receipts"), "{message}");
		assert!(message.contains("TELOS_RECEIPTS"), "{message}");
	}

	#[test]
	fn a_zero_or_missing_limit_is_refused() {
		assert!(parse_args(&args(&["p", "--limit", "0"]), None).is_err());
		assert!(parse_args(&args(&["p", "--limit"]), None).is_err());
		assert!(parse_args(&args(&["p", "--limit", "ten"]), None).is_err());
	}

	#[test]
	fn two_logs_and_unknown_options_are_refused() {
		assert!(parse_args(&args(&["a.jsonl", "b.jsonl"]), None).is_err());
		assert!(parse_args(&args(&["--wat"]), None).is_err());
		assert_eq!(parse_args(&args(&["-h"]), None).unwrap(), Parsed::Help);
	}

	/// The keys an operator is told about must be the keys that are bound: `d`
	/// filters to denials, `a` to allows, `0` clears back to the whole stream.
	#[test]
	fn the_filter_keys_narrow_and_clear_the_list() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("receipts.jsonl");
		let line = |decision: &str, tool: &str| {
			serde_json::json!({
				"receipt_id": "6f1b0c9e-3a4d-4f7a-9b71-2c8f0d5e1a10",
				"action_id": "9a7e1d44-5b02-4c8f-8d3e-1f6a2b9c7d55",
				"tenant_id": "3c9f7a12-8e45-4b6d-a0c3-5d1e8f2b4a77",
				"cycle_id": "telos_a1b2c3d4",
				"emitted_at": "2026-11-27T15:09:22.418Z",
				"state_observed": {"tool": tool},
				"alternatives_considered": [],
				"forecast": {"mean": "0", "lower_bound": "0", "upper_bound": "0"},
				"rule_versions": {},
				"cedar_decision": {"decision": decision, "request_digest": "d", "determining_policies": []},
				"wallet_contract_checks": [],
				"tools_invoked": [],
				"outputs": {"reason": "because", "layer": "cedar"},
				"external_verification": [],
				"accounting_entries": [],
				"next_action": "halt",
				"canonical_hash": "0xabc"
			})
			.to_string()
		};
		std::fs::write(
			&path,
			format!("{}\n{}\n", line("ALLOW", "kubectl_get"), line("DENY", "argocd_sync")),
		)
		.unwrap();
		let mut feed = Feed::new(&path, DEFAULT_LIMIT);
		feed.poll().unwrap();
		let mut screen = Screen::new(feed);

		handle_key(&mut screen, KeyEvent::from(KeyCode::Char('d')));
		assert_eq!(screen.visible().len(), 1);
		assert_eq!(screen.current().unwrap().row().unwrap().tool, "argocd_sync");
		handle_key(&mut screen, KeyEvent::from(KeyCode::Char('a')));
		assert_eq!(screen.visible().len(), 1);
		assert_eq!(screen.current().unwrap().row().unwrap().tool, "kubectl_get");
		handle_key(&mut screen, KeyEvent::from(KeyCode::Char('0')));
		assert_eq!(screen.visible().len(), 2);
		assert!(handle_key(&mut screen, KeyEvent::from(KeyCode::Char('q'))), "q closes the view");
	}

	/// While searching, letter keys are text, not commands: `a`, `d` and `q`
	/// must all reach the query instead of filtering or quitting under the
	/// typist.
	#[test]
	fn typing_a_query_does_not_trigger_the_filter_shortcuts() {
		let dir = tempfile::tempdir().unwrap();
		let mut feed = Feed::new(dir.path().join("empty.jsonl"), DEFAULT_LIMIT);
		feed.poll().unwrap();
		let mut screen = Screen::new(feed);
		handle_key(&mut screen, KeyEvent::from(KeyCode::Char('/')));
		assert!(screen.searching);
		for c in ['q', 'd', 'a'] {
			assert!(!handle_key(&mut screen, KeyEvent::from(KeyCode::Char(c))));
		}
		assert_eq!(screen.query, "qda");
		assert_eq!(screen.filter, Filter::All, "no filter fired mid-query");
	}
}
