use anyhow::{Context, Result, bail};
use crossterm::{
	event::{self, Event, KeyCode, KeyEventKind},
	execute,
	terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
	Terminal,
	backend::CrosstermBackend,
	layout::{Constraint, Direction, Layout},
	style::{Color, Modifier, Style},
	text::{Line, Span},
	widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap},
};
use serde_json::Value;
use std::{
	env,
	fs::{self, File},
	io::{self, BufRead, BufReader, Stdout},
	path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
struct Message {
	role: String,
	body: String,
}
#[derive(Debug)]
struct Session {
	id: String,
	source: &'static str,
	timestamp: String,
	title: String,
	path: PathBuf,
	messages: Vec<Message>,
	search: String,
}

fn main() -> Result<()> {
	let args: Vec<_> = env::args().skip(1).collect();
	if args.first().map(String::as_str) != Some("log") {
		bail!("usage: pi log [list | view <id>]");
	}
	let mut sessions = discover()?;
	sessions.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| a.id.cmp(&b.id)));
	match args.get(1).map(String::as_str) {
		None if args.len() == 1 => tui(sessions),
		Some("list") if args.len() == 2 => {
			println!("{:<38} {:<7} {:<20}  TITLE", "ID", "SOURCE", "STARTED");
			for s in sessions {
				println!(
					"{:<38} {:<7} {:<20}  {}",
					s.id,
					s.source,
					s.timestamp.get(..19).unwrap_or(&s.timestamp),
					one_line(&s.title, 90)
				);
			}
			Ok(())
		},
		Some("view") if args.len() == 3 => {
			let id = &args[2];
			let matches: Vec<_> = sessions
				.iter()
				.filter(|s| s.id == *id || s.id.starts_with(id))
				.collect();
			match matches.as_slice() {
				[s] => {
					let s = parse(&s.path, s.source == "codex", true)?;
					println!("{}  {}  {}\n{}\n", s.id, s.source, s.timestamp, s.path.display());
					for m in &s.messages {
						println!("[{}]\n{}\n", m.role, m.body);
					}
					Ok(())
				},
				[] => bail!("session not found: {id}"),
				_ => bail!("ambiguous session id: {id}"),
			}
		},
		_ => bail!("usage: pi log [list | view <id>]"),
	}
}

fn one_line(s: &str, max: usize) -> String {
	let mut out = s.replace(['\r', '\n', '\t'], " ");
	if out.chars().count() > max {
		out = out.chars().take(max.saturating_sub(1)).collect::<String>() + "…";
	}
	out
}

fn discover() -> Result<Vec<Session>> {
	let home = env::var_os("HOME").context("HOME is not set")?;
	let home = PathBuf::from(home);
	let mut files = Vec::new();
	collect(&home.join(".claude/projects"), false, &mut files)?;
	collect(&home.join(".codex/sessions"), true, &mut files)?;
	let mut sessions = Vec::new();
	for (path, codex) in files {
		match parse(&path, codex, false) {
			Ok(s) => sessions.push(s),
			Err(e) => eprintln!("pi log: {}: {e:#}", path.display()),
		}
	}
	Ok(sessions)
}

fn collect(dir: &Path, codex: bool, files: &mut Vec<(PathBuf, bool)>) -> Result<()> {
	let entries = match fs::read_dir(dir) {
		Ok(e) => e,
		Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
		Err(e) => return Err(e).with_context(|| dir.display().to_string()),
	};
	for entry in entries {
		let entry = entry?;
		let ty = entry.file_type()?;
		let path = entry.path();
		if ty.is_dir() {
			collect(&path, codex, files)?;
		} else if ty.is_file()
			&& path.extension().is_some_and(|e| e == "jsonl")
			&& (!codex
				|| path
					.file_name()
					.is_some_and(|n| n.to_string_lossy().starts_with("rollout-")))
		{
			files.push((path, codex));
		}
	}
	Ok(())
}

fn parse(path: &Path, codex: bool, full: bool) -> Result<Session> {
	let file = File::open(path)?;
	let stem = path.file_stem().unwrap_or_default().to_string_lossy();
	let mut s = Session {
		id: if codex {
			stem
				.rsplit('-')
				.take(5)
				.collect::<Vec<_>>()
				.into_iter()
				.rev()
				.collect::<Vec<_>>()
				.join("-")
		} else {
			stem.to_string()
		},
		source: if codex { "codex" } else { "claude" },
		timestamp: String::new(),
		title: String::new(),
		path: path.to_path_buf(),
		messages: Vec::new(),
		search: String::new(),
	};
	for (line_number, line) in BufReader::new(file).lines().enumerate() {
		if !full && line_number >= 80 {
			break;
		}
		let line = line?;
		let Ok(v) = serde_json::from_str::<Value>(&line) else {
			continue;
		};
		if s.timestamp.is_empty() {
			s.timestamp = v
				.get("timestamp")
				.and_then(Value::as_str)
				.unwrap_or("")
				.to_owned();
		}
		if codex {
			parse_codex(&v, &mut s);
		} else {
			parse_claude(&v, &mut s);
		}
	}
	if s.title.is_empty() {
		s.title = s
			.messages
			.iter()
			.find(|m| m.role == "user")
			.map(|m| one_line(&m.body, 100))
			.unwrap_or_default();
	}
	s.search = format!("{} {} {}", s.id, s.source, s.title).to_lowercase();
	if !full {
		s.messages.clear();
	}
	Ok(s)
}

fn push(s: &mut Session, role: &str, body: String) {
	let body = body.trim().to_owned();
	if !body.is_empty() {
		s.messages.push(Message { role: role.to_owned(), body });
	}
}

fn content_blocks(v: &Value) -> Vec<(String, String)> {
	match v {
		Value::String(t) => vec![("text".into(), t.clone())],
		Value::Array(a) => a.iter().flat_map(content_blocks).collect(),
		Value::Object(o) => {
			let kind = o.get("type").and_then(Value::as_str).unwrap_or("text");
			match kind {
				"text" | "input_text" | "output_text" => o
					.get("text")
					.and_then(Value::as_str)
					.map(|t| vec![("text".into(), t.to_owned())])
					.unwrap_or_default(),
				"tool_use" => vec![(
					"tool".into(),
					format!(
						"{} {}",
						o.get("name").and_then(Value::as_str).unwrap_or("tool"),
						o.get("input").map(Value::to_string).unwrap_or_default()
					),
				)],
				"tool_result" => content_blocks(o.get("content").unwrap_or(&Value::Null))
					.into_iter()
					.map(|(_, t)| ("result".into(), t))
					.collect(),
				_ => Vec::new(),
			}
		},
		_ => Vec::new(),
	}
}

fn parse_claude(v: &Value, s: &mut Session) {
	let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
	if kind == "ai-title" {
		if let Some(t) = v.get("aiTitle").and_then(Value::as_str) {
			s.title = t.to_owned();
		}
	}
	if !matches!(kind, "user" | "assistant") {
		return;
	}
	let Some(msg) = v.get("message") else { return };
	for (block_kind, body) in content_blocks(msg.get("content").unwrap_or(&Value::Null)) {
		let role = match block_kind.as_str() {
			"tool" => "tool call",
			"result" => "tool result",
			_ => kind,
		};
		push(s, role, body);
	}
}

fn parse_codex(v: &Value, s: &mut Session) {
	if v.get("type").and_then(Value::as_str) != Some("response_item") {
		return;
	}
	let Some(p) = v.get("payload") else { return };
	match p.get("type").and_then(Value::as_str).unwrap_or("") {
		"message" => {
			let role = p.get("role").and_then(Value::as_str).unwrap_or("message");
			if !matches!(role, "user" | "assistant" | "tool") {
				return;
			}
			for (_, body) in content_blocks(p.get("content").unwrap_or(&Value::Null)) {
				push(s, role, body);
			}
		},
		"function_call" | "custom_tool_call" => push(
			s,
			"tool call",
			format!(
				"{} {}",
				p.get("name").and_then(Value::as_str).unwrap_or("tool"),
				p.get("arguments")
					.or_else(|| p.get("input"))
					.map(|x| x
						.as_str()
						.map(str::to_owned)
						.unwrap_or_else(|| x.to_string()))
					.unwrap_or_default()
			),
		),
		"function_call_output" | "custom_tool_call_output" => push(
			s,
			"tool result",
			p.get("output")
				.map(|x| {
					x.as_str()
						.map(str::to_owned)
						.unwrap_or_else(|| x.to_string())
				})
				.unwrap_or_default(),
		),
		_ => {},
	}
}

fn fuzzy(haystack: &str, needle: &str) -> Option<i32> {
	let mut score = 0;
	let mut pos = 0;
	for c in needle.chars().flat_map(char::to_lowercase) {
		let found = haystack[pos..].find(c)?;
		score += if found == 0 { 3 } else { 1 };
		pos += found + c.len_utf8();
	}
	Some(score)
}

// Search transcripts on demand so opening the browser does not retain the
// user's entire Claude and Codex history in memory.
fn matches_transcript(session: &Session, query: &str) -> bool {
	let Ok(file) = File::open(&session.path) else { return false };
	let mut probe = Session {
		id: String::new(),
		source: session.source,
		timestamp: String::new(),
		title: String::new(),
		path: PathBuf::new(),
		messages: Vec::new(),
		search: String::new(),
	};
	for line in BufReader::new(file).lines() {
		let Ok(line) = line else { continue };
		let Ok(value) = serde_json::from_str::<Value>(&line) else { continue };
		if session.source == "codex" {
			parse_codex(&value, &mut probe);
		} else {
			parse_claude(&value, &mut probe);
		}
		if probe.messages.iter().any(|m| fuzzy(&m.body.to_lowercase(), query).is_some()) {
			return true;
		}
		probe.messages.clear();
	}
	false
}

struct App {
	sessions: Vec<Session>,
	matches: Vec<usize>,
	selected: usize,
	query: String,
	last_query: String,
	detail: bool,
	scroll: u16,
}
impl App {
	fn new(sessions: Vec<Session>) -> Self {
		let matches = (0..sessions.len()).collect();
		Self { sessions, matches, selected: 0, query: String::new(), last_query: String::new(), detail: false, scroll: 0 }
	}
	fn filter(&mut self) {
		let query = self.query.trim().to_lowercase();
		let previous = query.starts_with(&self.last_query) && !self.last_query.is_empty();
		let candidates: Vec<usize> = if previous { self.matches.clone() } else { (0..self.sessions.len()).collect() };
		let mut ranked: Vec<_> = candidates
			.iter()
			.filter_map(|&i| {
				let s = &self.sessions[i];
				if query.is_empty() {
					Some((i, 0))
				} else {
					fuzzy(&s.search, &query)
						.map(|score| (i, score))
						.or_else(|| matches_transcript(s, &query).then_some((i, 0)))
				}
			})
			.collect();
		if !query.is_empty() {
			ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
		}
		self.matches = ranked.into_iter().map(|(i, _)| i).collect();
		self.last_query = query;
		self.selected = 0;
	}
}

struct Screen(Terminal<CrosstermBackend<Stdout>>);
impl Drop for Screen {
	fn drop(&mut self) {
		let _ = terminal::disable_raw_mode();
		let _ = execute!(self.0.backend_mut(), LeaveAlternateScreen);
		let _ = self.0.show_cursor();
	}
}
fn tui(sessions: Vec<Session>) -> Result<()> {
	if !std::io::IsTerminal::is_terminal(&io::stdin())
		|| !std::io::IsTerminal::is_terminal(&io::stdout())
	{
		bail!("pi log needs a terminal; use `pi log list` or `pi log view <id>`");
	}
	terminal::enable_raw_mode()?;
	let mut stdout = io::stdout();
	if let Err(e) = execute!(stdout, EnterAlternateScreen) {
		let _ = terminal::disable_raw_mode();
		return Err(e.into());
	}
	let mut screen = Screen(Terminal::new(CrosstermBackend::new(stdout))?);
	let mut app = App::new(sessions);
	loop {
		screen.0.draw(|f| {
			let chunks = Layout::default()
				.direction(Direction::Vertical)
				.constraints([Constraint::Length(3), Constraint::Min(1), Constraint::Length(1)])
				.split(f.area());
			let title = if app.detail {
				format!(
					"pi log • {}",
					app.matches
						.get(app.selected)
						.map(|&i| app.sessions[i].id.as_str())
						.unwrap_or("")
				)
			} else {
				format!("pi log • {} sessions • search: {}", app.matches.len(), app.query)
			};
			f.render_widget(
				Paragraph::new(title).block(Block::default().borders(Borders::ALL)),
				chunks[0],
			);
			if app.detail {
				if let Some(&i) = app.matches.get(app.selected) {
					let s = &app.sessions[i];
					let lines: Vec<Line> = s
						.messages
						.iter()
						.flat_map(|m| {
							let color = match m.role.as_str() {
								"user" => Color::Cyan,
								"tool call" => Color::Yellow,
								"tool result" => Color::DarkGray,
								_ => Color::Green,
							};
							let mut lines = vec![Line::from(Span::styled(
								format!("[{}]", m.role),
								Style::default().fg(color).add_modifier(Modifier::BOLD),
							))];
							lines.extend(m.body.lines().map(|l| Line::raw(l.to_owned())));
							lines.push(Line::raw(""));
							lines
						})
						.collect();
					f.render_widget(
						Paragraph::new(lines)
							.wrap(Wrap { trim: false })
							.scroll((app.scroll, 0))
							.block(
								Block::default()
									.borders(Borders::ALL)
									.title(one_line(&s.title, 80)),
							),
						chunks[1],
					);
				}
			} else {
				let items: Vec<ListItem> = app
					.matches
					.iter()
					.map(|&i| {
						let s = &app.sessions[i];
						ListItem::new(format!(
							"{}  {:<6} {:<36} {}",
							s.timestamp.get(..16).unwrap_or(&s.timestamp),
							s.source,
							s.id,
							one_line(&s.title, 100)
						))
					})
					.collect();
				let mut state = ListState::default().with_selected(if items.is_empty() {
					None
				} else {
					Some(app.selected)
				});
				f.render_stateful_widget(
					List::new(items)
						.block(Block::default().borders(Borders::ALL))
						.highlight_style(Style::default().bg(Color::Blue).fg(Color::White)),
					chunks[1],
					&mut state,
				);
			}
			f.render_widget(
				Paragraph::new(if app.detail {
					"Esc back • ↑↓/PgUp/PgDn scroll • q quit"
				} else {
					"Type to fuzzy search messages • Enter view • ↑↓ select • Esc clear • q quit"
				}),
				chunks[2],
			);
		})?;
		if let Event::Key(k) = event::read()? {
			if k.kind != KeyEventKind::Press {
				continue;
			}
			match k.code {
				KeyCode::Char('q') if app.detail || app.query.is_empty() => break,
				KeyCode::Esc if app.detail => {
					app.detail = false;
					app.scroll = 0;
				},
				KeyCode::Esc => {
					app.query.clear();
					app.filter();
				},
				KeyCode::Up if app.detail => app.scroll = app.scroll.saturating_sub(1),
				KeyCode::Down if app.detail => app.scroll = app.scroll.saturating_add(1),
				KeyCode::PageUp if app.detail => app.scroll = app.scroll.saturating_sub(20),
				KeyCode::PageDown if app.detail => app.scroll = app.scroll.saturating_add(20),
				KeyCode::Up => app.selected = app.selected.saturating_sub(1),
				KeyCode::Down => {
					if app.selected + 1 < app.matches.len() {
						app.selected += 1;
					}
				},
				KeyCode::Enter if !app.detail && !app.matches.is_empty() => {
					let i = app.matches[app.selected];
					if let Ok(session) =
						parse(&app.sessions[i].path, app.sessions[i].source == "codex", true)
					{
						app.sessions[i] = session;
						app.detail = true;
						app.scroll = 0;
					}
				},
				KeyCode::Backspace if !app.detail => {
					app.query.pop();
					app.filter();
				},
				KeyCode::Char(c) if !app.detail => {
					app.query.push(c);
					app.filter();
				},
				_ => {},
			}
		}
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	fn session() -> Session {
		Session {
			id: "test".into(),
			source: "codex",
			timestamp: String::new(),
			title: String::new(),
			path: PathBuf::new(),
			messages: Vec::new(),
			search: String::new(),
		}
	}

	#[test]
	fn claude_messages_and_tool_calls() {
		let mut s = session();
		parse_claude(
			&serde_json::json!({"type":"assistant","message":{"content":[{"type":"text","text":"Working"},{"type":"tool_use","name":"Bash","input":{"command":"pwd"}}]}}),
			&mut s,
		);
		parse_claude(
			&serde_json::json!({"type":"user","message":{"content":[{"type":"tool_result","content":"/tmp"}]}}),
			&mut s,
		);
		assert_eq!(
			s.messages
				.iter()
				.map(|m| m.role.as_str())
				.collect::<Vec<_>>(),
			["assistant", "tool call", "tool result"]
		);
		assert!(s.messages[1].body.contains("pwd"));
	}

	#[test]
	fn codex_messages_and_tool_calls() {
		let mut s = session();
		parse_codex(
			&serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Find logs"}]}}),
			&mut s,
		);
		parse_codex(
			&serde_json::json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"pwd\"}"}}),
			&mut s,
		);
		parse_codex(
			&serde_json::json!({"type":"response_item","payload":{"type":"function_call_output","output":"/tmp"}}),
			&mut s,
		);
		assert_eq!(
			s.messages
				.iter()
				.map(|m| m.role.as_str())
				.collect::<Vec<_>>(),
			["user", "tool call", "tool result"]
		);
		assert!(fuzzy("find logs from a session", "flogs").is_some());
	}

	#[test]
	fn search_finds_late_tool_call_without_loading_transcript() {
		let path = env::temp_dir().join(format!(
			"pi-log-search-{}-{}.jsonl",
			std::process::id(),
			std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.unwrap()
				.as_nanos()
		));
		let mut lines = vec!["{}".to_owned(); 80];
		lines.push(serde_json::json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"unique-search-needle\"}"}}).to_string());
		fs::write(&path, lines.join("\n")).unwrap();
		let mut s = session();
		s.path = path.clone();
		assert!(matches_transcript(&s, "usneedle"));
		fs::remove_file(path).unwrap();
	}
}
