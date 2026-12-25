//! Rendering. Pure projection: every string on screen comes from a receipt the
//! gate wrote, and every string passes [`sanitize`] first.
//!
//! Sanitization is not decoration. A receipt's `outputs.reason` is the decision
//! engine's own text and its `state_observed.args_summary` is caller-supplied;
//! both can carry control bytes (`telos-gate-core`'s own `TestDecider` produces
//! `"cedar policy denies\u{7}"`). Written straight to the terminal, those bytes
//! move the cursor, clear the screen and forge rows, so a control byte is
//! replaced with `·` and a newline with a space before anything is drawn.

use ratatui::{
	Frame,
	layout::{Constraint, Direction, Layout, Rect},
	style::{Color, Modifier, Style},
	text::{Line, Span},
	widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap},
};

use crate::{
	model::{Filter, Screen},
	receipt::{Body, Decision, Entry, Row},
};

/// How often the log is polled. The gate fsyncs each line before answering, so
/// a decision exists on disk within one write of being made; 250 ms is the
/// resolution at which a human cannot tell the view from live.
pub const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);

/// Replace every byte that would move the cursor or the screen.
pub fn sanitize(s: &str) -> String {
	s.chars()
		.map(|c| match c {
			'\n' | '\r' | '\t' => ' ',
			c if c.is_control() => '·',
			c => c,
		})
		.collect()
}

fn short(s: &str, max: usize) -> String {
	let mut out: String = s.chars().take(max).collect();
	if s.chars().count() > max {
		out.push('…');
	}
	out
}

/// `2026-11-27T15:09:22.418Z` -> `15:09:22`. A timestamp of another shape is
/// shown as written rather than guessed at.
fn clock_of(emitted_at: &str) -> &str {
	emitted_at.get(11..19).unwrap_or(emitted_at)
}

fn style_of(decision: &Decision) -> Style {
	match decision {
		Decision::Allow => Style::new().fg(Color::Green),
		Decision::Deny => Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
		Decision::Other(_) => Style::new().fg(Color::Yellow),
	}
}

fn unreadable_style() -> Style {
	Style::new().fg(Color::Magenta)
}

/// One row of the stream, as text. Fixed columns so the list reads as a table
/// at any terminal width; the reason takes whatever is left and is clipped at
/// the pane edge.
pub fn list_line(entry: &Entry) -> String {
	match &entry.body {
		Body::Receipt(row) => format!(
			"{:>6} {:>8} {:>5} {:<16} {:<11}  {}",
			entry.line_no,
			clock_of(&row.emitted_at),
			row.decision.label(),
			short(&sanitize(&row.tool), 16),
			short(&sanitize(&row.caller), 11),
			sanitize(&row.reason),
		),
		Body::Unreadable { why, .. } => format!(
			"{:>6} {:>8} {:>5} {:<16} {:<11}  unreadable: {}",
			entry.line_no,
			"--:--:--",
			"?????",
			"-",
			"-",
			sanitize(why),
		),
	}
}

fn style_of_entry(entry: &Entry) -> Style {
	match &entry.body {
		Body::Receipt(row) => style_of(&row.decision),
		Body::Unreadable { .. } => unreadable_style(),
	}
}

/// The selected decision in full: what was asked, what was answered, by which
/// layer, and why. Plain lines so the terminal pane and the non-interactive
/// dump cannot drift apart.
pub fn detail_lines(entry: &Entry) -> Vec<String> {
	match &entry.body {
		Body::Receipt(row) => receipt_detail(row),
		Body::Unreadable { raw, why } => vec![
			format!("line {}  unreadable: {}", entry.line_no, sanitize(why)),
			format!("raw   {}", sanitize(raw)),
		],
	}
}

fn receipt_detail(row: &Row) -> Vec<String> {
	let mut lines = vec![
		format!(
			"receipt {}  at {}  next {}",
			sanitize(&row.receipt_id),
			sanitize(&row.emitted_at),
			sanitize(&row.next_action),
		),
		format!(
			"verdict {}  layer {}",
			sanitize(row.decision.label()),
			if row.layer.is_empty() {
				"(unnamed)".to_owned()
			} else {
				sanitize(&row.layer)
			},
		),
		format!(
			"request {}  side_effect {}  integration {}  caller {}",
			blank_as(&row.tool, "(unnamed)"),
			blank_as(&row.side_effect, "(unnamed)"),
			blank_as(&row.integration, "(unnamed)"),
			blank_as(&row.caller, "(unnamed)"),
		),
		format!(
			"reason  {}",
			if row.reason.is_empty() {
				"(the receipt records no reason)".to_owned()
			} else {
				sanitize(&row.reason)
			},
		),
	];
	if !row.determining_policies.is_empty() {
		let policies: Vec<String> = row
			.determining_policies
			.iter()
			.map(|p| sanitize(p))
			.collect();
		lines.push(format!("rules   {}", policies.join(", ")));
	}
	if !row.policy_versions.is_empty() {
		let versions: Vec<String> = row
			.policy_versions
			.iter()
			.map(|(k, v)| format!("{k}={}", sanitize(v)))
			.collect();
		lines.push(format!("bundles {}", versions.join(" ")));
	}
	if !row.args_summary.is_empty() {
		lines.push(format!("args    {}", sanitize(&row.args_summary)));
	}
	lines.push(format!(
		"digest  {}  hash {}",
		sanitize(&row.request_digest),
		sanitize(&row.canonical_hash),
	));
	lines
}

fn blank_as(value: &str, fallback: &str) -> String {
	if value.is_empty() {
		fallback.to_owned()
	} else {
		sanitize(value)
	}
}

/// The status line: what is being watched, what the totals are, and how the
/// list is filtered.
pub fn header(screen: &Screen) -> String {
	let counts = screen.counts();
	let mut text = format!(
		"peregrine-tui  {} receipts: {} allow · {} deny · {} unreadable  ",
		counts.total(),
		counts.allow,
		counts.deny,
		counts.unreadable,
	);
	if screen.feed.is_waiting() {
		text.push_str("WAITING for the log to exist  ");
	} else if screen.follow {
		text.push_str("following  ");
	} else {
		text.push_str("paused  ");
	}
	if screen.feed.dropped() > 0 {
		text.push_str(&format!("{} older fell off  ", screen.feed.dropped()));
	}
	if screen.filter != Filter::All {
		text.push_str(&format!("filter={}  ", screen.filter.label()));
	}
	if !screen.query.is_empty() {
		text.push_str(&format!("query=\"{}\"  ", sanitize(&screen.query)));
	}
	text.push_str(&sanitize(&screen.feed.path().display().to_string()));
	text
}

pub fn footer(screen: &Screen) -> &'static str {
	if screen.searching {
		"type to search tool/caller/reason · Enter keep · Esc cancel"
	} else {
		"q quit · / search · a allow · d deny · 0 all · f follow · ↑↓ move · g/G ends"
	}
}

pub fn draw(frame: &mut Frame, screen: &Screen) {
	let area = frame.area();
	let chunks = Layout::default()
		.direction(Direction::Vertical)
		.constraints([
			Constraint::Length(3),
			Constraint::Min(5),
			Constraint::Length(9),
			Constraint::Length(1),
		])
		.split(area);
	frame.render_widget(
		Paragraph::new(header(screen)).block(Block::new().borders(Borders::TOP)),
		chunks[0],
	);
	draw_list(frame, screen, chunks[1]);
	draw_detail(frame, screen, chunks[2]);
	frame.render_widget(Paragraph::new(footer(screen)), chunks[3]);
}

fn draw_list(frame: &mut Frame, screen: &Screen, area: Rect) {
	let visible = screen.visible();
	let items: Vec<ListItem> = visible
		.iter()
		.map(|&index| {
			let entry = &screen.feed.entries()[index];
			ListItem::new(Line::from(Span::styled(list_line(entry), style_of_entry(entry))))
		})
		.collect();
	let title = if visible.is_empty() {
		if screen.feed.entries().is_empty() {
			" no decisions yet "
		} else {
			" nothing matches the filter "
		}
	} else {
		" decisions "
	};
	let mut state = ListState::default().with_selected(if items.is_empty() {
		None
	} else {
		Some(screen.selected)
	});
	frame.render_stateful_widget(
		List::new(items)
			.block(Block::new().borders(Borders::ALL).title(title))
			.highlight_style(Style::new().bg(Color::Blue).fg(Color::White)),
		area,
		&mut state,
	);
}

fn draw_detail(frame: &mut Frame, screen: &Screen, area: Rect) {
	let lines: Vec<Line> = match screen.current() {
		None => vec![Line::from("no decision selected")],
		Some(entry) => {
			let verdict_style = style_of_entry(entry);
			detail_lines(entry)
				.into_iter()
				.enumerate()
				.map(|(index, text)| {
					// Only the verdict line is coloured: a denial's red is the one
					// piece of emphasis the pane needs.
					let style = if index == 1 {
						verdict_style
					} else {
						Style::new()
					};
					Line::from(Span::styled(text, style))
				})
				.collect()
		},
	};
	frame.render_widget(
		Paragraph::new(lines)
			.wrap(Wrap { trim: false })
			.block(Block::new().borders(Borders::ALL).title(" why ")),
		area,
	);
}

#[cfg(test)]
mod tests {
	use ratatui::{Terminal, backend::TestBackend};

	use super::*;
	use crate::{
		feed::{DEFAULT_LIMIT, Feed},
		model::Screen,
	};

	fn receipt(tool: &str, decision: &str, reason: &str) -> String {
		serde_json::json!({
			"receipt_id": "6f1b0c9e-3a4d-4f7a-9b71-2c8f0d5e1a10",
			"action_id": "9a7e1d44-5b02-4c8f-8d3e-1f6a2b9c7d55",
			"tenant_id": "3c9f7a12-8e45-4b6d-a0c3-5d1e8f2b4a77",
			"cycle_id": "telos_a1b2c3d4",
			"emitted_at": "2026-11-27T15:09:22.418Z",
			"state_observed": {
				"tool": tool,
				"side_effect": "destructive",
				"integration": "argocd",
				"caller": "sre-mcp",
				"args_summary": "{\"name\":\"api\"}"
			},
			"alternatives_considered": [],
			"forecast": {"mean": "0", "lower_bound": "0", "upper_bound": "0"},
			"rule_versions": {"cedar_policy_version": "7f3a91c"},
			"cedar_decision": {
				"decision": decision,
				"request_digest": "5f2c8e1d",
				"determining_policies": ["freeze-window"]
			},
			"wallet_contract_checks": [],
			"tools_invoked": [],
			"outputs": {"reason": reason, "layer": "cedar"},
			"external_verification": [],
			"accounting_entries": [],
			"next_action": "halt",
			"canonical_hash": "0xabc"
		})
		.to_string()
	}

	fn screen(lines: &[String]) -> (tempfile::TempDir, Screen) {
		let dir = tempfile::tempdir().expect("temp dir");
		let path = dir.path().join("receipts.jsonl");
		let mut text = String::new();
		for line in lines {
			text.push_str(line);
			text.push('\n');
		}
		std::fs::write(&path, text).expect("write log");
		let mut feed = Feed::new(&path, DEFAULT_LIMIT);
		feed.poll().expect("poll");
		(dir, Screen::new(feed))
	}

	fn render(screen: &Screen, width: u16, height: u16) -> String {
		let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
		terminal.draw(|frame| draw(frame, screen)).expect("draw");
		let buffer = terminal.backend().buffer().clone();
		let mut out = String::new();
		for y in 0..buffer.area.height {
			for x in 0..buffer.area.width {
				out.push_str(buffer[(x, y)].symbol());
			}
			out.push('\n');
		}
		out
	}

	/// The contract the tool exists for: looking at the screen after a denial
	/// shows the tool, the verdict, the layer and the reason, at the smallest
	/// supported terminal.
	#[test]
	fn the_screen_shows_a_denial_with_its_reason_at_80x24() {
		let (_dir, s) = screen(&[
			receipt("kubectl_get", "ALLOW", "all layers permit"),
			receipt("argocd_sync", "DENY", "change freeze in effect"),
		]);
		let text = render(&s, 80, 24);
		assert!(text.contains("argocd_sync"), "{text}");
		assert!(text.contains("deny"), "{text}");
		assert!(text.contains("cedar"), "{text}");
		assert!(text.contains("change freeze in effect"), "{text}");
		assert!(text.contains("2 receipts: 1 allow · 1 deny · 0 unreadable"), "{text}");
	}

	/// A control byte in the engine's reason must not reach the terminal: it is
	/// replaced, and the row after it is still a row of the stream.
	#[test]
	fn a_control_byte_in_the_reason_is_replaced_not_written() {
		let (_dir, s) = screen(&[
			receipt("rm_everything", "DENY", "cedar policy denies\u{7}\tthen more"),
			receipt("kubectl_get", "ALLOW", "all layers permit"),
		]);
		let text = render(&s, 80, 24);
		assert!(!text.contains('\u{7}'), "a BEL byte reached the terminal");
		assert!(!text.contains('\t'), "a tab reached the terminal");
		assert!(text.contains("cedar policy denies· then more"), "{text}");
	}

	#[test]
	fn sanitize_replaces_control_and_layout_bytes_and_keeps_text() {
		assert_eq!(sanitize("a\u{7}b\tc\nd\re"), "a·b c d e");
		assert_eq!(sanitize("change freeze"), "change freeze");
		assert_eq!(sanitize("héllo"), "héllo");
	}

	/// A foreign document is listed and named, not silently skipped: the row the
	/// operator cannot read is exactly the row they need to know about.
	#[test]
	fn an_unreadable_line_is_listed_and_explained() {
		let (_dir, s) = screen(&[r#"{"kind":"margin-cycle","cycle":7}"#.to_owned()]);
		let text = render(&s, 80, 24);
		assert!(text.contains("unreadable"), "{text}");
		assert!(text.contains("missing field"), "{text}");
		assert!(text.contains("1 receipts: 0 allow · 0 deny · 1 unreadable"), "{text}");
	}

	/// An empty log is a legible state, not a blank screen: the operator must be
	/// able to tell "nothing decided yet" from "the filter hid everything".
	#[test]
	fn an_empty_log_says_so_and_a_hidden_list_says_which() {
		let (_dir, s) = screen(&[]);
		let text = render(&s, 80, 24);
		assert!(text.contains("no decisions yet"), "{text}");

		let (_dir2, mut s2) = screen(&[receipt("kubectl_get", "ALLOW", "all layers permit")]);
		s2.set_filter(Filter::Deny);
		let text = render(&s2, 80, 24);
		assert!(text.contains("nothing matches the filter"), "{text}");
	}

	/// A long reason wraps in the detail pane instead of being cut into a
	/// fragment, because the reason is the answer to "why".
	#[test]
	fn a_long_reason_wraps_in_the_detail_pane_at_120x40() {
		let reason = "change freeze cf-2026-11 covers every write_external call until the window \
		              closes at 18:00Z";
		let (_dir, s) = screen(&[receipt("argocd_sync", "DENY", reason)]);
		let text = render(&s, 120, 40);
		for word in ["change", "freeze", "write_external", "18:00Z"] {
			assert!(text.contains(word), "{word} missing from:\n{text}");
		}
	}

	/// The waiting state is reachable in the real workflow (start the view, then
	/// the gate) and must name the file it is waiting for. Rendered wide so the
	/// assertion is about the state, not about where a narrow clip lands.
	#[test]
	fn a_missing_log_renders_a_waiting_state_with_the_path() {
		let dir = tempfile::tempdir().expect("temp dir");
		let path = dir.path().join("not-yet.jsonl");
		let mut feed = Feed::new(&path, DEFAULT_LIMIT);
		feed.poll().expect("poll");
		let s = Screen::new(feed);
		let text = render(&s, 200, 24);
		assert!(text.contains("WAITING"), "{text}");
		assert!(text.contains("not-yet.jsonl"), "{text}");
	}
}
